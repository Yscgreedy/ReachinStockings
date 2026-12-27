use super::*;
use crate::{SourceFaceReference, envelope::Envelope};
use initial_resample::PhysicalCandidate;
use std::collections::{BTreeMap, BTreeSet};

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / a.abs()
}
fn unit_bary(w: [f64; 3]) -> bool {
    (w.iter().sum::<f64>() - 1.).abs() <= 1e-9 && w.iter().all(|x| (-1e-9..=1. + 1e-9).contains(x))
}

pub(super) fn frozen_identity_motion_negative(c: &PhysicalCandidate, hard_m: f64) {
    let (i, new) = c
        .faces
        .iter()
        .enumerate()
        .find(|(_, f)| f.overlay.is_some())
        .unwrap();
    let other = c
        .faces
        .iter()
        .find(|f| {
            !f.stable_vertices
                .iter()
                .any(|v| new.stable_vertices.contains(v))
        })
        .unwrap();
    let t = c.envelope.faces()[i].map(|v| c.envelope.middle()[v as usize]);
    let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize();
    let a = Face {
        id: Id {
            piece_id: 1,
            primitive_id: new.stable_id,
        },
        physical_vertex_id: new.stable_vertices,
        surface: Surface::Cloth,
        start: t,
        end: t,
        hard_m,
        activation_m: hard_m,
    };
    let b = Face {
        id: Id {
            piece_id: 1,
            primitive_id: other.stable_id,
        },
        physical_vertex_id: other.stable_vertices,
        surface: Surface::Cloth,
        start: t.map(|p| p + n * 0.002),
        end: t.map(|p| p - n * 0.002),
        hard_m,
        activation_m: hard_m,
    };
    assert_eq!(
        contact::certify(&[a, Face { end: b.start, ..b }]).verdict,
        Verdict::CertifiedClear
    );
    assert_eq!(
        contact::certify(&[a, Face { start: b.end, ..b }]).verdict,
        Verdict::CertifiedClear
    );
    assert_ne!(contact::certify(&[a, b]).verdict, Verdict::CertifiedClear);
    let rev = |f: Face| Face {
        start: f.end,
        end: f.start,
        ..f
    };
    assert_ne!(
        contact::certify(&[rev(a), rev(b)]).verdict,
        Verdict::CertifiedClear
    );
    let mut wrong = b;
    wrong.physical_vertex_id[0] = a.physical_vertex_id[0];
    assert_eq!(contact::certify(&[a, wrong]).verdict, Verdict::Unknown);
}

fn same_source(a: SourceFaceReference, b: SourceFaceReference) {
    assert_eq!(a.source_triangle, b.source_triangle);
    assert_eq!(a.source_vertices, b.source_vertices);
    assert_eq!(a.barycentric, b.barycentric);
}

fn audit_candidate(
    reference: &Reference,
    body: &GeneratedMesh,
    old: &Envelope,
    c: &PhysicalCandidate,
    r: &Recipe,
) {
    let (chart, _, sources, physical) = reference.chart();
    let mut anchors: BTreeMap<u32, DVec3> = BTreeMap::new();
    let mut corners = BTreeMap::new();
    for (fi, tri) in old.faces().iter().enumerate() {
        for (j, &id) in tri.iter().enumerate() {
            let source = sources[fi];
            let p: DVec3 = source
                .source_vertices
                .into_iter()
                .zip(source.barycentric[j])
                .filter(|(_, w)| *w != 0.)
                .map(|(v, w)| Vec3::from_array(body.vertices[v as usize].position).as_dvec3() * w)
                .sum();
            if let Some(prev) = anchors.insert(id, p) {
                assert_eq!(prev, p);
            }
        }
    }
    for (&id, v) in physical.iter().zip(&chart.vertices) {
        corners.entry(id).or_insert(v.uv.map(f64::from));
    }
    let expected: Vec<_> = (0..old.middle().len() as u32)
        .filter(|v| !c.retired.iter().any(|p| p.stable_id == *v))
        .collect();
    assert_eq!(c.retained_ids, expected);
    assert_eq!(c.yarn_mass_kg, None);
    assert_eq!(c.yarn_length_m, None);
    let mut dense = BTreeMap::new();
    for (i, &id) in c.retained_ids.iter().enumerate() {
        dense.insert(id, i);
        assert_eq!(c.retained_anchors_m[i], anchors[&id]);
        assert_eq!(c.envelope.middle()[i], old.middle()[id as usize]);
        assert_eq!(c.envelope.inner()[i], old.inner()[id as usize]);
        assert_eq!(c.envelope.outer()[i], old.outer()[id as usize]);
    }
    let a = old.offsets();
    let b = c.envelope.offsets();
    assert_eq!(a.material, b.material);
    assert_eq!(
        [
            a.inner_m,
            a.outer_m,
            a.air_m,
            a.soft_inner_m,
            a.soft_outer_m
        ],
        [
            b.inner_m,
            b.outer_m,
            b.air_m,
            b.soft_inner_m,
            b.soft_outer_m
        ]
    );
    let stable_boundary: BTreeSet<_> = c
        .envelope
        .rim()
        .iter()
        .map(|e| e.map(|i| c.retained_ids[i as usize]))
        .collect();
    assert!(c.envelope.rim().iter().flatten().all(|&i| {
        r.silhouette
            .coverage_bounds()
            .map(f64::from)
            .contains(&corners[&c.retained_ids[i as usize]][1])
    }));
    let mut retired_sources = Vec::new();
    for retired in &c.retired {
        assert!(stable_boundary.contains(&retired.replacement_edge));
        assert!((0. ..1.).contains(&retired.t) && retired.t != 0.);
        assert!(!dense.contains_key(&retired.stable_id));
        let mut keys = BTreeSet::new();
        for (fi, t) in old.faces().iter().enumerate() {
            if let Some(k) = t.iter().position(|&v| v == retired.stable_id) {
                let mut edge: Vec<_> = sources[fi]
                    .source_vertices
                    .into_iter()
                    .zip(sources[fi].barycentric[k])
                    .filter(|(_, w)| *w > 0.)
                    .map(|(v, _)| v)
                    .collect();
                edge.sort_unstable();
                assert_eq!(edge.len(), 2);
                keys.insert(edge);
            }
        }
        assert_eq!(keys.len(), 1);
        retired_sources.push(keys.into_iter().next().unwrap());
    }
    retired_sources.sort();
    eprintln!("ACCEPTED_CUT_SOURCE_KEYS {retired_sources:?}");
    assert_eq!(retired_sources, vec![vec![1592, 1803], vec![1792, 1803]]);
    let scale = reachin_core::strain::Reference::from_recipe(r)
        .unwrap()
        .metres
        .map(f64::from);
    let area = |coords: [[f64; 2]; 3]| {
        let [a, b, c] = coords;
        let wrap = |x: f64| x - x.round();
        ((wrap(b[0] - a[0]) * (c[1] - a[1]) - wrap(c[0] - a[0]) * (b[1] - a[1]))
            * 0.5
            * scale[0]
            * scale[1])
            .abs()
    };
    let mut covered: BTreeMap<usize, f64> = BTreeMap::new();
    let mut new_multi = 0;
    let mut ids = BTreeSet::new();
    let mut geometric_max = 0_f64;
    for (i, f) in c.faces.iter().enumerate() {
        assert!(ids.insert(f.stable_id));
        assert_eq!(
            c.envelope.faces()[i].map(|i| c.retained_ids[i as usize]),
            f.stable_vertices
        );
        if let Some(s) = f.original_source {
            assert!(f.overlay.is_none());
            assert_eq!(old.faces()[f.stable_id as usize], f.stable_vertices);
            same_source(s, sources[f.stable_id as usize]);
            continue;
        }
        assert!(f.stable_id >= old.faces().len() as u32);
        let overlays = f.overlay.as_ref().unwrap();
        assert!(!overlays.is_empty());
        if overlays
            .iter()
            .map(|o| o.source_triangle)
            .collect::<BTreeSet<_>>()
            .len()
            > 1
        {
            new_multi += 1;
        }
        let expected_area = area(f.stable_vertices.map(|v| corners[&v]));
        assert!(
            rel(
                expected_area,
                overlays.iter().map(|o| o.reference_area_m2).sum()
            ) <= 1e-8
        );
        for o in overlays {
            let old_face = old.faces()[o.old_face];
            let source = sources[o.old_face];
            assert_eq!(source.source_triangle, o.source_triangle);
            assert_eq!(source.source_vertices, o.source_vertices);
            *covered.entry(o.old_face).or_default() += o.reference_area_m2;
            assert!(o.reference_area_m2 > 0.);
            assert_eq!(o.old_weights.len(), o.new_weights.len());
            assert_eq!(o.old_weights.len(), o.source_weights.len());
            for j in 0..o.old_weights.len() {
                let w = o.old_weights[j];
                let v = o.new_weights[j];
                let z = o.source_weights[j];
                assert!(unit_bary(w) && unit_bary(v) && unit_bary(z));
                let source_composed: [f64; 3] =
                    std::array::from_fn(|k| (0..3).map(|i| w[i] * source.barycentric[i][k]).sum());
                assert_eq!(z, source_composed);
                let old_pos: DVec3 = old_face
                    .into_iter()
                    .zip(w)
                    .map(|(id, w)| anchors[&id] * w)
                    .sum();
                let source_pos: DVec3 = o
                    .source_vertices
                    .into_iter()
                    .zip(z)
                    .map(|(id, w)| {
                        Vec3::from_array(body.vertices[id as usize].position).as_dvec3() * w
                    })
                    .sum();
                assert!(old_pos.distance(source_pos) < 1e-10);
                let new_pos: DVec3 = f
                    .stable_vertices
                    .into_iter()
                    .zip(v)
                    .map(|(id, w)| c.retained_anchors_m[dense[&id]] * w)
                    .sum();
                geometric_max = geometric_max.max(old_pos.distance(new_pos));
                for (prior, after) in [
                    (old.middle(), c.envelope.middle()),
                    (old.inner(), c.envelope.inner()),
                    (old.outer(), c.envelope.outer()),
                ] {
                    let p: DVec3 = old_face
                        .into_iter()
                        .zip(w)
                        .map(|(id, w)| prior[id as usize] * w)
                        .sum();
                    let q: DVec3 = f
                        .stable_vertices
                        .into_iter()
                        .zip(v)
                        .map(|(id, w)| after[dense[&id]] * w)
                        .sum();
                    geometric_max = geometric_max.max(p.distance(q));
                }
            }
        }
    }
    assert!(new_multi > 0);
    assert!(geometric_max <= 0.00005);
    for patch in &c.patches {
        assert!(rel(patch.old_reference_area_m2, patch.new_reference_area_m2) <= 1e-8);
        assert!(patch.max_error_m.iter().all(|&e| e <= 0.00005));
        for &i in &patch.old_faces {
            let tri = chart.indices.as_chunks::<3>().0[i];
            let old_a0 = area(tri.map(|i| chart.vertices[i as usize].uv.map(f64::from)));
            assert!(rel(old_a0, covered[&i]) <= 1e-8);
        }
        assert!(
            (0..4).all(
                |i| rel(patch.old_geometry_area_m2[i], patch.new_geometry_area_m2[i]) <= 0.005
            )
        );
    }
    for arc in &c.arcs {
        assert!(arc.max_error_m.iter().all(|&e| e <= 0.000015));
        assert!(
            rel(
                arc.original_reference_length_m,
                arc.replacement_reference_length_m
            ) <= 1e-8
        );
        assert!(
            (0..4).all(
                |i| rel(arc.old_geometry_lengths_m[i], arc.new_geometry_lengths_m[i]) <= 0.003
            )
        );
    }
    assert!(
        c.original_reference_ring_lengths_m
            .iter()
            .zip(&c.replacement_reference_ring_lengths_m)
            .all(|(&a, &b)| rel(a, b) <= 1e-8)
    );
    assert!((0..4).all(|i| rel(
        c.original_geometry_area_m2[i],
        c.candidate_geometry_area_m2[i]
    ) <= 0.0001));
    eprintln!(
        "RESAMPLE_PROOF original_v={} new_v={} original_f={} new_f={} multi_mother_f={} overlay_max_mm={:.9} patch_a0={:?} max_total_area_rel={:.9}",
        old.middle().len(),
        c.envelope.middle().len(),
        old.faces().len(),
        c.faces.len(),
        new_multi,
        geometric_max * 1000.,
        c.patches
            .iter()
            .map(|p| (p.old_reference_area_m2, p.new_reference_area_m2))
            .collect::<Vec<_>>(),
        (0..4)
            .map(|i| rel(
                c.original_geometry_area_m2[i],
                c.candidate_geometry_area_m2[i]
            ))
            .fold(0., f64::max)
    );
    frozen_identity_motion_negative(c, radii(old.offsets(), old.offsets()).0);
}

#[test]
#[ignore = "static neutral physical rim resampling audit"]
fn neutral_rim_resample() {
    for (m, thickness_idx, blockers) in [
        (BuiltinMannequin::Cc0FemaleAthletic, 0, 5),
        (BuiltinMannequin::Cc0FemaleStandard, 0, 5),
        (BuiltinMannequin::Cc0FemaleGeneric, 1, 9),
    ] {
        let r = recipe(m);
        let mut l = layer();
        l.session = Session::new(
            ThicknessProfile::coupons(false)[thickness_idx].clone(),
            [1.; 2],
        )
        .unwrap();
        let result = initial_resample::try_neutral_rim_resample(&r, &l, 0.003, None, &[]).unwrap();
        assert_eq!(
            result.original_verdict,
            Verdict::PotentialContact { toi_lower: 0. }
        );
        assert_eq!(result.original_blockers, blockers);
        assert!(result.attempted_sets > 0);
        eprintln!(
            "RESAMPLE {m:?} {}mm old={:?} blockers={} tried={} refused={:?}",
            l.session.accepted().thickness_m * 1000.,
            result.original_verdict,
            result.original_blockers,
            result.attempted_sets,
            result.refusals
        );
        if m == BuiltinMannequin::Cc0FemaleAthletic {
            let c = result
                .accepted
                .expect("real Athletic thin neutral candidate passes full static gate");
            let (reference, body) = Reference::source(&r, l.side, None).unwrap();
            let old = reference
                .build(&l.session, l.policy, l.stand_off_m, None)
                .unwrap();
            assert_eq!(c.retired.len(), 2);
            audit_candidate(&reference, &body, &old, &c, &r);
            let hard = radii(old.offsets(), old.offsets()).0;
            // Independently rebuild the original and candidate gates again.
            let proxy = proxy::Proxy::build(&body, 0.003).unwrap();
            let scene = |env: &Envelope, proof: Option<&PhysicalCandidate>| {
                let mut faces = proxy.static_faces(&body, l.policy.air_m).unwrap();
                for (i, &ids) in env.faces().iter().enumerate() {
                    let x = ids.map(|v| env.middle()[v as usize]);
                    faces.push(Face {
                        id: Id {
                            piece_id: l.piece_id,
                            primitive_id: proof.map_or(i as u32, |c| c.faces[i].stable_id),
                        },
                        physical_vertex_id: proof
                            .map_or(ids, |c| ids.map(|v| c.retained_ids[v as usize])),
                        surface: Surface::Cloth,
                        start: x,
                        end: x,
                        hard_m: hard,
                        activation_m: hard + l.policy.buffer_m,
                    });
                }
                contact::certify_scene(&faces, true).verdict
            };
            assert_eq!(scene(&old, None), result.original_verdict);
            assert_eq!(scene(&c.envelope, Some(&c)), Verdict::CertifiedClear);
            let protected: Vec<_> = c.retired.iter().map(|v| v.stable_id).collect();
            let refused =
                initial_resample::try_neutral_rim_resample(&r, &l, 0.003, None, &protected)
                    .unwrap();
            assert!(refused.accepted.is_none());
            assert_eq!(refused.original_verdict, result.original_verdict);
            let again = initial_resample::try_neutral_rim_resample(&r, &l, 0.003, None, &[])
                .unwrap()
                .accepted
                .unwrap();
            assert_eq!(c.retained_ids, again.retained_ids);
            assert_eq!(c.envelope.middle(), again.envelope.middle());
            assert_eq!(c.envelope.faces(), again.envelope.faces());
            assert_eq!(
                c.faces
                    .iter()
                    .map(|f| (f.stable_id, f.stable_vertices))
                    .collect::<Vec<_>>(),
                again
                    .faces
                    .iter()
                    .map(|f| (f.stable_id, f.stable_vertices))
                    .collect::<Vec<_>>()
            );
            eprintln!(
                "RESAMPLE_ACCEPTED {m:?} certified=1 retired={} original_blockers={} repeat=exact protected_rejected=1",
                c.retired.len(),
                blockers
            );
        } else {
            assert!(
                result.accepted.is_none(),
                "no unproven or over-budget mesh may escape the guard"
            );
            if m == BuiltinMannequin::Cc0FemaleStandard {
                assert!(result.refusals.contains_key("patch geometry area budget"));
            } else {
                assert!(
                    result
                        .refusals
                        .contains_key("same-material rim error budget")
                );
            }
        }
    }
}
