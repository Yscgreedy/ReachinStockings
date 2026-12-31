//! #422: compare face gradients at fixed material addresses. This does not
//! estimate vertex-averaged strain or predict pixel differences.
use super::*;
use crate::strain::triangle;
use glam::{Vec2, Vec3, Vec4};
use reachin_core::strain::Reference;

const UNIT: Reference = Reference {
    metres: [1.; 2],
    frequency: [1.; 2],
};

// Local tensor coordinates follow the supplied corner order, including the
// reversed winding on the right leg. Material axes come from the UV Jacobian.
fn probe(p: [Vec3; 4], uv: [Vec2; 4], r: Reference, [x, y]: [f32; 2]) -> Option<[Vec4; 3]> {
    if x == y || x + y == 1. || !(0. < x && x < 1. && 0. < y && y < 1.) {
        return None;
    }
    let metric =
        |pos, chart| triangle(pos, chart, r).map(|s| Vec4::new(s.hoop, s.axial, s.shear, s.area));
    let face = |ids: [usize; 3]| metric(ids.map(|i| p[i]), ids.map(|i| uv[i]));
    let ac = face(if y < x { [0, 1, 2] } else { [0, 2, 3] })?;
    let bd = face(if x + y < 1. { [0, 1, 3] } else { [1, 2, 3] })?;
    // Exact bilinear derivatives. Using a zero origin lets the same CPU
    // strain kernel convert both derivatives to material metres.
    let du = (p[1] - p[0]).lerp(p[2] - p[3], y);
    let dv = (p[3] - p[0]).lerp(p[2] - p[1], x);
    let a = uv[1] - uv[0];
    let b = uv[3] - uv[0];
    // Only affine charts guarantee the same UV address for all three paths.
    if (uv[2] - uv[3] - a).abs().max_element() > 1e-7 {
        return None;
    }
    let q = metric([Vec3::ZERO, du, dv], [Vec2::ZERO, a, b])?;
    Some([ac, bd, q])
}

const UV: [Vec2; 4] = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y];
const POINTS: [[f32; 2]; 4] = [[0.5, 0.25], [0.75, 0.5], [0.5, 0.75], [0.25, 0.5]];

#[test]
fn affine_and_unwrapped_seam_agree() {
    let p = UV.map(|v| Vec3::new(2. * v.x, v.y, 0.));
    let uv = UV.map(|v| Vec2::new(0.875 + v.x * 0.25, v.y));
    for pt in POINTS {
        let values = probe(
            p,
            uv,
            Reference {
                metres: [4., 1.],
                ..UNIT
            },
            pt,
        )
        .unwrap();
        assert_eq!(values, [Vec4::new(2., 1., 0., 2.); 3]);
    }
}

#[test]
fn bilinear_stretch_survives_winding_change() {
    // X = x(1+y), Y = y. At the bottom sample dX/dx = 1.25.
    let p = [Vec3::ZERO, Vec3::X, Vec3::new(2., 1., 0.), Vec3::Y];
    let values = probe(p, UV, UNIT, POINTS[0]).unwrap();
    assert_eq!(values.map(|s| s.w), [1., 1., 1.25]);
    assert_ne!(values[0].z, values[1].z);
    let reverse = [0, 3, 2, 1];
    assert_eq!(
        values,
        probe(
            reverse.map(|i| p[i]),
            reverse.map(|i| UV[i]),
            UNIT,
            [0.25, 0.5]
        )
        .unwrap()
    );
    assert_eq!(
        probe(p, UV, UNIT, POINTS[1]).unwrap().map(|s| s.w),
        [1., 2., 1.5]
    );
}

#[test]
fn reject_ambiguous_or_degenerate_samples() {
    let p = UV.map(|v| v.extend(0.));
    assert!(probe(p, UV, UNIT, [0.5, 0.5]).is_none());
    assert!(probe(p, [Vec2::ZERO; 4], UNIT, POINTS[0]).is_none());
    assert!(probe([Vec3::ZERO; 4], UV, UNIT, POINTS[0]).is_none());
    let mut warped = UV;
    warped[2].x = 0.8;
    assert!(probe(p, warped, UNIT, POINTS[0]).is_none());
}

#[test]
fn parametric_leg_diagonal_report() {
    let recipe = Recipe::default();
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let reference = Reference::from_recipe(&recipe).unwrap();
    // Exercise ring construction explicitly. Default bundled fitting instead
    // clips triangles and has no authored quad correspondence.
    let mesh = build_pair_mesh(MeshBuildParams {
        name: "quad-probe",
        body: body.as_ref(),
        s_start: 0.25,
        s_end: 0.65,
        rings: 24,
        segments: 32,
        normal_offset: 0.0016,
        squish_s_end: None,
        squish_strength: 0.,
        is_stocking: true,
        cap_closed_toe: false,
    });
    let mut sums = [Vec4::ZERO; 3];
    let mut count = 0;
    for quad in &mesh.quads {
        let v = quad.map(|i| mesh.vertices[i as usize]);
        for pt in POINTS {
            let Some([ac, bd, q]) = probe(
                v.map(|a| a.position.into()),
                v.map(|a| a.uv.into()),
                reference,
                pt,
            ) else {
                continue;
            };
            for (sum, delta) in sums.iter_mut().zip([ac - bd, ac - q, bd - q]) {
                *sum += delta.abs();
            }
            count += 1;
        }
    }
    let total = mesh.quads.len() * POINTS.len();
    println!(
        "valid {count}/{total}, rejected {}. Mean absolute differences [hoop, axial, shear, area]",
        total - count
    );
    assert_eq!(total, 6_144, "24 × 32 dual-leg cells, four fixed samples per cell");
    assert_eq!(count, total, "every declared fixed material point must match");
    for (label, sum) in ["AC-BD", "AC-Q1", "BD-Q1"].into_iter().zip(sums) {
        assert!(sum.is_finite() && sum.w > 0.);
        println!("{label}: {:?}", (sum / count as f32).to_array());
    }
}
