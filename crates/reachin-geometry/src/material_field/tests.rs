use super::*;
use crate::{GeneratedMesh, quad_control::extract};
use bytemuck::Zeroable;
use reachin_core::{
    product::AssetRef,
    sizing::{Dimensions, Region, RestRegion},
    stitch_chart::{ChartIdentity, CourseEnd, IndexFraction},
};
const DOMAIN: FaceDomain = FaceDomain {
    chart: 7,
    side: LegSide::Left,
};

fn chart() -> StitchChart {
    StitchChart::try_new(
        ChartIdentity {
            piece_id: "leg".into(),
            side: reachin_core::leg_override::LegSide::Left,
            chart_id: "knee".into(),
            region: Region::Knee,
            mapping_version: 1,
        },
        AssetRef {
            id: "rest".into(),
            revision: 1,
        },
        RestRegion {
            dimensions: Dimensions {
                region: Region::Knee,
                start_mm: 500.,
                length_mm: 80.,
                circumference_mm: 300.,
            },
            needles: 300.try_into().unwrap(),
            courses: 80.try_into().unwrap(),
        },
        CourseEnd::HalfOpen,
    )
    .unwrap()
}

fn point(n: i64, c: u32) -> ReferenceCorner {
    chart()
        .from_indices(
            n,
            0.,
            IndexFraction {
                index: c,
                fraction: 0.,
            },
        )
        .unwrap()
}

fn corners() -> [ReferenceCorner; 4] {
    [point(298, 0), point(302, 0), point(302, 4), point(298, 4)]
}

fn mesh(bd: bool) -> GeneratedMesh {
    let vertices = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
        .map(|[x, y]| GarmentVertex {
            position: [0.004 * x * (1. + y), 0.004 * y, 0.],
            uv: [x, y],
            ..GarmentVertex::zeroed()
        })
        .to_vec();
    GeneratedMesh {
        name: "probe".into(),
        vertices,
        indices: if bd {
            vec![0, 1, 3, 1, 2, 3]
        } else {
            vec![0, 1, 2, 0, 2, 3]
        },
        quads: vec![[0, 1, 2, 3]],
        squish_morph_deltas: vec![],
    }
}

#[test]
fn stable_across_splits_render_uv_and_pose_replay() {
    for m in [mesh(false), mesh(true)] {
        let q = extract(&m, &[DOMAIN; 2]).unwrap().quads[0];
        let mut field = MaterialField::new(chart(), 7, &m);
        field.add_quad(&q, &corners()).unwrap();
        let binding = field.bind(&point(300, 1)).unwrap();
        let mut posed = m.vertices.clone();
        for v in &mut posed {
            v.uv = [f32::NAN; 2];
        }
        let s = binding.evaluate(&posed).unwrap();
        assert!((s.strain.area - 1.25).abs() < 1e-6);
        assert!(s.position_m.distance(DVec3::new(0.0025, 0.001, 0.)) < 1e-8);
        assert!(s.hoop.distance(DVec3::X * 1.25) < 1e-6);
        assert!(s.axial.distance(DVec3::new(0.5, 1., 0.)) < 1e-6);
        for v in &mut posed {
            v.position[0] *= 2.;
        }
        assert!((binding.evaluate(&posed).unwrap().strain.area - 2.5).abs() < 1e-6);
        assert_eq!(
            binding.evaluate(&posed[..3]).unwrap_err(),
            FieldError::InvalidSource
        );
        posed.fill(GarmentVertex::zeroed());
        assert_eq!(
            binding.evaluate(&posed).unwrap_err(),
            FieldError::DegenerateSurface
        );
    }
}

#[test]
fn reject_wrong_identity_turn_nonaffine_and_stale_control() {
    let m = mesh(false);
    let q = extract(&m, &[DOMAIN; 2]).unwrap().quads[0];
    let mut field = MaterialField::new(chart(), 7, &m);
    let mut bad = corners();
    bad[2] = point(303, 4);
    assert_eq!(field.add_quad(&q, &bad), Err(FieldError::NonAffineChart));
    let mut wrong = q;
    wrong.domain.side = LegSide::Right;
    assert_eq!(
        field.add_quad(&wrong, &corners()),
        Err(FieldError::InvalidSource)
    );
    let other = mesh(true);
    assert_eq!(
        MaterialField::new(chart(), 7, &other).add_quad(&q, &corners()),
        Err(FieldError::InvalidSource)
    );
    field.add_quad(&q, &corners()).unwrap();
    assert_eq!(field.bind(&point(0, 1)).unwrap_err(), FieldError::Outside);
    let mut p = point(300, 1);
    p.address.chart.mapping_version += 1;
    assert!(matches!(
        field.bind(&p),
        Err(FieldError::Chart(ChartError::IdentityMismatch))
    ));
}

#[test]
fn fixed_triangle_field_refuses_ambiguous_edge() {
    let mut m = mesh(false);
    m.quads.clear();
    let mut field = MaterialField::new(chart(), 7, &m);
    for (face, ids) in [[0, 1, 2], [0, 2, 3]].into_iter().enumerate() {
        field
            .add_triangle(
                face,
                ids.map(|i| i as u32),
                DOMAIN,
                &TriangleReference {
                    patch: PatchKind::SingleLegRegion,
                    corners: ids.map(|i| corners()[i].clone()),
                },
            )
            .unwrap();
    }
    assert_eq!(
        field.bind(&point(300, 2)).unwrap_err(),
        FieldError::Ambiguous
    );
    let s = field
        .bind(&point(300, 1))
        .unwrap()
        .evaluate(&m.vertices)
        .unwrap();
    assert_eq!(s.source, Source::Triangle(0));
    assert!((s.strain.area - 1.).abs() < 1e-6);
}

#[test]
fn explicit_sparse_reference_on_bundled_triangle_mesh() {
    let assets = crate::generate_stocking_assets(&reachin_core::Recipe::default());
    let m = &assets.lod0;
    assert!(m.quads.is_empty());
    // Synthetic local chart only. Select a nondegenerate left face by bind
    // identity, never by UV, current world position or nearest surface.
    let (face, ids) = m
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .find(|(_, t)| {
            t.iter()
                .all(|&i| crate::mesher::bind_leg(&m.vertices[i as usize]) == Some(LegSide::Left))
        })
        .unwrap();
    let mut field = MaterialField::new(chart(), 7, m);
    field
        .add_triangle(
            face,
            *ids,
            DOMAIN,
            &TriangleReference {
                patch: PatchKind::SingleLegRegion,
                corners: [point(298, 0), point(302, 0), point(298, 4)],
            },
        )
        .unwrap();
    let sample = field
        .bind(&point(299, 1))
        .unwrap()
        .evaluate(&m.vertices)
        .unwrap();
    let [p, q, r] = ids.map(|i| Vec3::from_array(m.vertices[i as usize].position).as_dvec3());
    assert!(sample.position_m.distance(p * 0.5 + (q + r) * 0.25) < 1e-10);
}

#[test]
fn reject_triangle_with_stale_order_or_wrong_owner() {
    let m = mesh(false);
    let mut field = MaterialField::new(chart(), 7, &m);
    let reference = TriangleReference {
        patch: PatchKind::SingleLegRegion,
        corners: [point(298, 0), point(302, 0), point(302, 4)],
    };
    for (ids, domain) in [
        ([1, 2, 0], DOMAIN),
        (
            [0, 1, 2],
            FaceDomain {
                side: LegSide::Right,
                ..DOMAIN
            },
        ),
    ] {
        assert_eq!(
            field.add_triangle(0, ids, domain, &reference),
            Err(FieldError::InvalidSource)
        );
    }
    assert_eq!(field.bind(&point(300, 1)).unwrap_err(), FieldError::Outside);
}


#[test]
fn stale_quad_with_third_diagonal_incidence_is_refused() {
    let mut m = mesh(false);
    let q = extract(&m, &[DOMAIN; 2]).unwrap().quads[0];
    // Keep the original face ordinals, corner IDs and authored quad intact,
    // but add a third face incident on AC. The old public receipt is stale.
    m.indices.extend([2, 0, 3]);
    let current = extract(&m, &[DOMAIN; 3]).unwrap();
    assert!(current.quads.is_empty());
    assert_eq!(current.rejected, vec![(0, crate::quad_control::Rejection::UnmatchedSplit)]);
    let mut field = MaterialField::new(chart(), 7, &m);
    assert_eq!(field.add_quad(&q, &corners()), Err(FieldError::InvalidSource));
    assert_eq!(field.bind(&point(300, 1)).unwrap_err(), FieldError::Outside);
}

#[test]
fn stale_quad_with_folded_extraction_uv_or_geometry_is_refused() {
    for fold_uv in [true, false] {
        let mut m = mesh(false);
        let q = extract(&m, &[DOMAIN; 2]).unwrap().quads[0];
        if fold_uv {
            m.vertices[2].uv = [0., -1.];
        } else {
            m.vertices[2].position = [0., -0.004, 0.];
        }
        let current = extract(&m, &[DOMAIN; 2]).unwrap();
        assert!(current.quads.is_empty());
        assert_eq!(current.rejected, vec![(0, crate::quad_control::Rejection::IrregularPatch)]);
        let mut field = MaterialField::new(chart(), 7, &m);
        assert_eq!(field.add_quad(&q, &corners()), Err(FieldError::InvalidSource));
        assert_eq!(field.bind(&point(300, 1)).unwrap_err(), FieldError::Outside);
    }
}
