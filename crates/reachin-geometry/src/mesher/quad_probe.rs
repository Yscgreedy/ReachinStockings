//! #422: compare face gradients at fixed material addresses. This does not
//! predict pixel differences. The separate A2 report samples the actual
//! production vertex aggregation at the same interior chart points.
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


// Use the actual production vertex aggregation on both *whole* meshes, not
// a per-quad average. For this uncapped ring fixture, require exact source
// AC connectivity and refuse any irregular/extra triangle before switching
// the diagonal. Vertex positions, UVs (including seam copies) and indices
// into the source vertex array remain identical.
fn split_vertex_fields(mesh: &GeneratedMesh, reference: Reference) -> Option<[Vec<[f32; 4]>; 2]> {
    let [u, v] = reference.metres;
    if ![u, v, u * v].iter().all(|n| n.is_finite() && *n > 0.) || mesh.quads.is_empty() {
        return None;
    }
    let mut ac = Vec::new();
    let mut bd = Vec::new();
    for &[a, b, c, d] in &mesh.quads {
        ac.extend([a, b, c, a, c, d]);
        bd.extend([a, b, d, b, c, d]);
    }
    if ac != mesh.indices {
        return None;
    }
    for indices in [&ac, &bd] {
        for &ids in indices.as_chunks::<3>().0 {
            if ids.iter().any(|&i| i as usize >= mesh.vertices.len()) {
                return None;
            }
            let vs = ids.map(|i| mesh.vertices[i as usize]);
            // The production aggregator skips invalid UNIT triangles. Do
            // not let that silently alter contributor sets in this probe.
            for r in [UNIT, reference] {
                triangle(vs.map(|v| v.position.into()), vs.map(|v| v.uv.into()), r)?;
            }
        }
    }
    Some([ac, bd].map(|indices| crate::strain::vertex_metrics(&mesh.vertices, &indices)))
}

// Barycentric interpolation of the production vertex values on the exact
// enclosing triangle, with the same recipe scale as RestField. No raster,
// overlap averaging, texel quantization or fallback is simulated here.
fn interpolated_vertex_metric(
    values: &[[f32; 4]],
    ids: [u32; 4],
    reference: Reference,
    bd: bool,
    [x, y]: [f32; 2],
) -> Option<Vec4> {
    if x == y || x + y == 1. || !(0. < x && x < 1. && 0. < y && y < 1.) {
        return None;
    }
    let (corners, weights) = if bd {
        if x + y < 1. {
            ([0, 1, 3], [1. - x - y, x, y])
        } else {
            ([1, 2, 3], [1. - y, x + y - 1., 1. - x])
        }
    } else if y < x {
        ([0, 1, 2], [1. - x, x - y, y])
    } else {
        ([0, 2, 3], [1. - y, x, y - x])
    };
    let mut result = Vec4::ZERO;
    let [u, v] = reference.metres;
    let units = Vec4::new(u, v, 1., u * v);
    for (corner, weight) in corners.into_iter().zip(weights) {
        let metric = Vec4::from_array(*values.get(ids[corner] as usize)?);
        if !metric.is_finite() || metric.x <= 0. || metric.y <= 0. || metric.w <= 0. {
            return None;
        }
        result += (metric / units) * weight;
    }
    result.is_finite().then_some(result)
}

#[test]
fn vertex_aggregate_affine_and_non_affine_controls() {
    use bytemuck::Zeroable;
    let mut mesh = GeneratedMesh {
        name: "vertex-aggregate-control".into(),
        vertices: UV.map(|v| crate::GarmentVertex {
            position: [2. * v.x, v.y, 0.],
            uv: [0.875 + 0.25 * v.x, v.y],
            ..crate::GarmentVertex::zeroed()
        }).to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        quads: vec![[0, 1, 2, 3]],
        squish_morph_deltas: vec![],
    };
    let reference = Reference { metres: [4., 1.], ..UNIT };
    let fields = split_vertex_fields(&mesh, reference).unwrap();
    for pt in POINTS {
        for (split, field) in fields.iter().enumerate() {
            assert_eq!(
                interpolated_vertex_metric(field, mesh.quads[0], reference, split == 1, pt),
                Some(Vec4::new(2., 1., 0., 2.))
            );
        }
    }
    for (i, v) in mesh.vertices.iter_mut().enumerate() {
        let uv = UV[i];
        v.position = [uv.x * (1. + uv.y), uv.y, 0.];
    }
    let fields = split_vertex_fields(&mesh, reference).unwrap();
    let area = |split: usize, point| interpolated_vertex_metric(
        &fields[split], mesh.quads[0], reference, split == 1, point
    ).unwrap().w;
    assert_eq!([area(0, POINTS[0]), area(1, POINTS[0])], [1.375, 1.375]);
    assert_eq!([area(0, POINTS[1]), area(1, POINTS[1])], [1.375, 1.625]);
    assert!(interpolated_vertex_metric(&fields[0], mesh.quads[0], reference, false, [0.5, 0.5]).is_none());
    mesh.indices.extend([0, 1, 3]);
    assert!(split_vertex_fields(&mesh, reference).is_none());
    mesh.indices.truncate(6);
    mesh.vertices[2].uv = mesh.vertices[1].uv;
    assert!(split_vertex_fields(&mesh, reference).is_none());
}

#[test]
fn parametric_ring_vertex_aggregate_vs_face_gradient_report() {
    let recipe = Recipe::default();
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let reference = Reference::from_recipe(&recipe).unwrap();
    // Same bounded fixture as A1, both diagonal streams over ALL cells.
    let mesh = build_pair_mesh(MeshBuildParams {
        name: "quad-vertex-aggregate-probe",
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
    let fields = split_vertex_fields(&mesh, reference).expect("exact regular AC source and BD alternative");
    let mut sums = [Vec4::ZERO; 6];
    let mut count = 0;
    for &ids in &mesh.quads {
        let vs = ids.map(|i| mesh.vertices[i as usize]);
        for pt in POINTS {
            let [ac, bd, q] = probe(vs.map(|a| a.position.into()), vs.map(|a| a.uv.into()), reference, pt)
                .expect("same interior material point as A1");
            let va = interpolated_vertex_metric(&fields[0], ids, reference, false, pt).expect("valid AC vertex aggregate");
            let vb = interpolated_vertex_metric(&fields[1], ids, reference, true, pt).expect("valid BD vertex aggregate");
            for (sum, delta) in sums.iter_mut().zip([ac-bd, va-vb, va-ac, vb-bd, va-q, vb-q]) {
                *sum += delta.abs();
            }
            count += 1;
        }
    }
    assert_eq!(count, 6_144);
    println!("valid {count}/6144 same material points, no rejected ring points");
    for (label, sum) in ["face AC-BD", "vertex AC-BD", "vertex-face AC", "vertex-face BD", "vertex AC-Q1", "vertex BD-Q1"].into_iter().zip(sums) {
        assert!(sum.is_finite());
        println!("{label}: {:?}", (sum / count as f32).to_array());
    }
}

#[test]
fn default_crop_has_no_authored_diagonal_correspondence() {
    let assets = crate::generate_stocking_assets(&Recipe::default());
    let mesh = &assets.lod0;
    assert!(mesh.quads.is_empty(), "if crop topology changes, this refusal must be revisited");
    assert!(mesh.tri_count() > 0);
    let reference = Reference::from_recipe(&Recipe::default()).unwrap();
    assert!(split_vertex_fields(mesh, reference).is_none());
    println!("default crop: {} source triangles, 0 authored diagonal correspondences; all source triangles outside quad-probe scope", mesh.tri_count());
}

const AGGREGATE_LABELS: [&str; 6] = [
    "face AC-BD",
    "vertex AC-BD",
    "vertex-face AC",
    "vertex-face BD",
    "vertex AC-Q1",
    "vertex BD-Q1",
];

fn build_ring_fixture(body: &dyn BodyProfile, name: &str, rings: usize, segments: usize) -> GeneratedMesh {
    build_pair_mesh(MeshBuildParams {
        name,
        body,
        s_start: 0.25,
        s_end: 0.65,
        rings,
        segments,
        normal_offset: 0.0016,
        squish_s_end: None,
        squish_strength: 0.,
        is_stocking: true,
        cap_closed_toe: false,
    })
}

fn evaluate_aggregate_probe(mesh: &GeneratedMesh, reference: Reference) -> ([Vec4; 6], Vec<[Vec4; 5]>) {
    let fields = split_vertex_fields(mesh, reference)
        .expect("exact regular AC source and BD alternative");
    let mut sums = [Vec4::ZERO; 6];
    let mut samples = Vec::with_capacity(mesh.quads.len() * POINTS.len());
    for &ids in &mesh.quads {
        let vs = ids.map(|i| mesh.vertices[i as usize]);
        let pos = vs.map(|a| a.position.into());
        let uv = vs.map(|a| a.uv.into());
        for pt in POINTS {
            let [ac, bd, q] = probe(pos, uv, reference, pt)
                .expect("every declared interior material point must remain valid");
            let va = interpolated_vertex_metric(&fields[0], ids, reference, false, pt)
                .expect("valid AC vertex aggregate");
            let vb = interpolated_vertex_metric(&fields[1], ids, reference, true, pt)
                .expect("valid BD vertex aggregate");
            for (sum, delta) in sums.iter_mut().zip([ac - bd, va - vb, va - ac, vb - bd, va - q, vb - q]) {
                *sum += delta.abs();
            }
            samples.push([ac, bd, q, va, vb]);
        }
    }
    let total = mesh.quads.len() * POINTS.len();
    assert_eq!(samples.len(), total, "every declared fixed material point must match");
    let means = sums.map(|sum| {
        assert!(sum.is_finite());
        sum / total as f32
    });
    (means, samples)
}

fn skin_mesh_for_pose(
    rest: &GeneratedMesh,
    body: &dyn BodyProfile,
    pose: &reachin_core::PoseParams,
) -> GeneratedMesh {
    let palette = crate::skin_palette::palette_mat4s(&reachin_body::evaluate_pose(
        body.skeleton(),
        pose,
        0.0,
    ));
    let mut posed = rest.clone();
    for v in &mut posed.vertices {
        let p = crate::skin_palette::skin_point(
            Vec3::from_array(v.position),
            &v.joints,
            &v.weights,
            &palette,
        );
        assert!(p.is_finite(), "skinned vertex position must stay finite");
        v.position = p.to_array();
    }
    posed
}

#[test]
fn posed_parametric_ring_vertex_aggregate_report() {
    use reachin_core::{PoseParams, PosePreset};

    let recipe = Recipe::default();
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let reference = Reference::from_recipe(&recipe).unwrap();
    let rest = build_ring_fixture(body.as_ref(), "quad-posed-probe", 24, 32);
    let (rest_means, rest_samples) = evaluate_aggregate_probe(&rest, reference);
    let expected = rest.quads.len() * POINTS.len();
    assert_eq!(expected, 6_144, "24 x 32 dual-leg cells, four fixed samples per cell");

    println!("rest valid {}/{} same material points", rest_samples.len(), expected);
    for (label, mean) in AGGREGATE_LABELS.into_iter().zip(rest_means) {
        println!("  rest {label}: {:?}", mean.to_array());
    }

    let poses = [
        ("neutral_a_pose", PosePreset::APose, false),
        ("walk_stride", PosePreset::WalkStride, true),
        ("seated", PosePreset::Seated, true),
    ];
    for (tag, preset, expect_deform) in poses {
        let pose = PoseParams {
            preset,
            ..Default::default()
        };
        let posed = skin_mesh_for_pose(&rest, body.as_ref(), &pose);
        let max_disp = rest
            .vertices
            .iter()
            .zip(&posed.vertices)
            .map(|(a, b)| Vec3::from_array(b.position).distance(Vec3::from_array(a.position)))
            .fold(0.0f32, f32::max);
        let (means, samples) = evaluate_aggregate_probe(&posed, reference);
        assert_eq!(samples.len(), expected);

        let mut delta_vs_rest = [Vec4::ZERO; 5];
        for (p_s, r_s) in samples.iter().zip(&rest_samples) {
            for ((acc, &pv), &rv) in delta_vs_rest.iter_mut().zip(p_s.iter()).zip(r_s.iter()) {
                *acc += (pv - rv).abs();
            }
        }
        let mean_q1_delta = delta_vs_rest[2] / expected as f32;
        assert!(mean_q1_delta.is_finite());
        if expect_deform {
            assert!(
                max_disp > 1e-4 && mean_q1_delta.max_element() > 1e-6,
                "pose {tag} must induce non-zero deformation relative to rest (max_disp={max_disp}, q1_delta={mean_q1_delta:?})"
            );
        } else {
            assert!(
                max_disp < 1e-4,
                "neutral control {tag} should stay near rest bind pose (max_disp={max_disp})"
            );
        }

        println!(
            "pose {tag} ({preset:?}) valid {}/{expected}, max_disp={max_disp:.5}m, mean|Q1-rest|={:?}",
            samples.len(),
            mean_q1_delta.to_array()
        );
        for (label, mean) in AGGREGATE_LABELS.into_iter().zip(means) {
            assert!(mean.is_finite());
            println!("  {tag} {label}: {:?}", mean.to_array());
        }
    }
}

#[test]
fn cross_resolution_parametric_ring_vertex_aggregate_report() {
    let recipe = Recipe::default();
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let reference = Reference::from_recipe(&recipe).unwrap();

    for (rings, segments) in [(12usize, 16usize), (24, 32), (48, 64)] {
        let mesh = build_ring_fixture(body.as_ref(), "quad-res-probe", rings, segments);
        let expected = 2 * rings * segments * POINTS.len();
        let (means, samples) = evaluate_aggregate_probe(&mesh, reference);
        assert_eq!(mesh.quads.len(), 2 * rings * segments);
        assert_eq!(samples.len(), expected);

        println!("resolution {rings}x{segments} valid {}/{expected}", samples.len());
        for (label, mean) in AGGREGATE_LABELS.into_iter().zip(means) {
            assert!(mean.is_finite());
            println!("  {rings}x{segments} {label}: {:?}", mean.to_array());
        }
    }
}

#[test]
fn posed_degenerate_triangle_is_rejected() {
    use bytemuck::Zeroable;

    let recipe = Recipe::default();
    let reference = Reference::from_recipe(&recipe).unwrap();
    let mut mesh = GeneratedMesh {
        name: "posed-degenerate-control".into(),
        vertices: UV
            .map(|v| crate::GarmentVertex {
                position: [v.x, v.y, 0.],
                uv: [v.x, v.y],
                ..crate::GarmentVertex::zeroed()
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        quads: vec![[0, 1, 2, 3]],
        squish_morph_deltas: vec![],
    };
    assert!(split_vertex_fields(&mesh, reference).is_some());

    // Collapse posed vertices of triangle [0, 1, 2] onto a line.
    mesh.vertices[1].position = mesh.vertices[0].position;
    assert!(split_vertex_fields(&mesh, reference).is_none());
    let pos = mesh.quads[0].map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
    let uv = mesh.quads[0].map(|i| Vec2::from_array(mesh.vertices[i as usize].uv));
    assert!(probe(pos, uv, reference, POINTS[0]).is_none());

    // Verify a zeroing skinning transform is likewise rejected instead of emitting NaN/Inf.
    let collapsed = GeneratedMesh {
        vertices: mesh
            .vertices
            .iter()
            .map(|v| {
                let mut c = *v;
                c.position = [0.0; 3];
                c
            })
            .collect(),
        ..mesh
    };
    assert!(split_vertex_fields(&collapsed, reference).is_none());
}
