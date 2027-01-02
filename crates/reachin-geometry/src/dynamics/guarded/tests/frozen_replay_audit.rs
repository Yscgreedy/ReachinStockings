use super::*;
use crate::dynamics::{Loading, evaluate_loading_palette};
use frozen_replay::FrozenRimReplay;
use reachin_body::{BodySource, pose::evaluate_pose};

fn displacement(a: &[DVec3], b: &[DVec3]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| a.distance(*b))
        .fold(0., f64::max)
}
fn body_positions(b: &GeneratedMesh) -> Vec<DVec3> {
    b.vertices
        .iter()
        .map(|v| Vec3::from(v.position).as_dvec3())
        .collect()
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    time: f32,
    pose: reachin_core::PoseParams,
    body: Vec<DVec3>,
    anchors: Vec<DVec3>,
    middle: Vec<DVec3>,
    inner: Vec<DVec3>,
    outer: Vec<DVec3>,
    dense_faces: Vec<[u32; 3]>,
    rim: Vec<[u32; 2]>,
    identity: frozen_replay::SourceIdentity,
    material: Receipt,
    errors: [[f64; 4]; 4],
}
fn snapshot(s: &FrozenRimReplay) -> Snapshot {
    let f = s.current();
    let g = &f.geometry;
    Snapshot {
        time: f.time_sec,
        pose: f.pose.clone(),
        body: body_positions(f.body()),
        anchors: g.retained_anchors_m.clone(),
        middle: g.envelope.middle().to_vec(),
        inner: g.envelope.inner().to_vec(),
        outer: g.envelope.outer().to_vec(),
        dense_faces: g.envelope.faces().to_vec(),
        rim: g.envelope.rim().to_vec(),
        identity: s.source_identity().clone(),
        material: g.envelope.offsets().material,
        errors: [
            g.max_rim_error_m,
            g.max_patch_error_m,
            g.max_patch_area_relative,
            g.whole_area_relative,
        ],
    }
}

fn verify_anchors(s: &FrozenRimReplay, r: &Recipe, region: DynamicRegion) {
    let f = s.current();
    let (reference, template) = Reference::source(r, LegSide::Left, None).unwrap();
    let profile = BodySource::Bundled(r.pose.mannequin).load().unwrap();
    let (pose, _, palette) = evaluate_loading_palette(
        profile.skeleton(),
        &r.pose,
        region,
        f.time_sec,
        Loading::Direct,
    );
    assert_eq!(f.pose, pose);
    let mats = palette_mat4s(&palette);
    let positions: Vec<_> = template
        .vertices
        .iter()
        .map(|v| skin_point(Vec3::from(v.position), &v.joints, &v.weights, &mats).as_dvec3())
        .collect();
    assert_eq!(positions, body_positions(f.body()));
    // Independent reconstruction and audit of every original source support,
    // including direct source edges of retired points.
    let mut normals = vec![DVec3::ZERO; positions.len()];
    for &t in template.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        for id in t {
            normals[id as usize] += (b - a).cross(c - a);
        }
    }
    let (chart, _, sources, physical) = reference.chart();
    for (&t, source) in chart.indices.as_chunks::<3>().0.iter().zip(sources) {
        for (&v, bary) in t.iter().zip(source.barycentric) {
            let id = physical[v as usize];
            let s = s.supports()[id as usize];
            let key = |ids: [u32; 3], w: [f64; 3]| {
                let mut q: Vec<_> = ids
                    .into_iter()
                    .zip(w)
                    .filter(|(_, w)| *w != 0.)
                    .map(|(i, w)| (i, w.to_bits()))
                    .collect();
                q.sort_unstable();
                q
            };
            assert_eq!(
                key(s.source_vertices, s.barycentric),
                key(source.source_vertices, bary)
            );
        }
    }
    let h = f.geometry.envelope.offsets();
    for (i, &id) in s.frozen().retained_ids.iter().enumerate() {
        let support = s.supports()[id as usize];
        let p: DVec3 = support
            .source_vertices
            .into_iter()
            .zip(support.barycentric)
            .map(|(v, w)| positions[v as usize] * w)
            .sum();
        let n: DVec3 = support
            .source_vertices
            .into_iter()
            .zip(support.barycentric)
            .map(|(v, w)| normals[v as usize].normalize_or_zero() * w)
            .sum::<DVec3>()
            .normalize();
        assert!(p.distance(f.geometry.retained_anchors_m[i]) < 1e-10);
        let q = p + n * (0.0002 + h.inner_m);
        assert!(q.distance(f.geometry.envelope.middle()[i]) < 1e-10);
        assert!((q - n * h.inner_m).distance(f.geometry.envelope.inner()[i]) < 1e-10);
        assert!((q + n * h.outer_m).distance(f.geometry.envelope.outer()[i]) < 1e-10);
    }
    if f.pose.heel_arch > 0.01 || f.pose.knee_bend > 0.01 {
        let preview = palette_mat4s(&evaluate_pose(profile.skeleton(), &pose, 0.));
        let preview_positions: Vec<_> = template
            .vertices
            .iter()
            .map(|v| skin_point(Vec3::from(v.position), &v.joints, &v.weights, &preview).as_dvec3())
            .collect();
        let difference = displacement(&positions, &preview_positions);
        eprintln!(
            "FROZEN_REPLAY_GROUND fixed_vs_preview_mm={:.9}",
            difference * 1000.
        );
        assert!(difference > 0.001);
    }
}
fn verify_identity(s: &FrozenRimReplay, r: &Recipe) {
    let before = snapshot(s);
    let (reference, body) = Reference::source(r, LegSide::Left, None).unwrap();
    let (chart, _, sources, physical) = reference.chart();
    assert!(s.verify_sources(&body, chart, sources, physical).is_ok());
    let mut wrong = body.clone();
    wrong.vertices[0].position[0] += 0.001;
    assert!(s.verify_sources(&wrong, chart, sources, physical).is_err());
    let mut wrong = body.clone();
    wrong.vertices[0].weights[0] += 0.01;
    assert!(s.verify_sources(&wrong, chart, sources, physical).is_err());
    let mut wrong = body.clone();
    wrong.indices.swap(0, 1);
    assert!(s.verify_sources(&wrong, chart, sources, physical).is_err());
    let (_, wrong) = Reference::source(
        &recipe(BuiltinMannequin::Cc0FemaleStandard),
        LegSide::Left,
        None,
    )
    .unwrap();
    assert!(s.verify_sources(&wrong, chart, sources, physical).is_err());
    let mut wrong = chart.clone();
    wrong.vertices[0].uv[0] += 0.001;
    assert!(s.verify_sources(&body, &wrong, sources, physical).is_err());
    let mut wrong = sources.to_vec();
    wrong[0].barycentric[0][0] += 1e-9;
    assert!(s.verify_sources(&body, chart, &wrong, physical).is_err());
    let mut wrong = physical.to_vec();
    wrong[0] ^= 1;
    assert!(s.verify_sources(&body, chart, sources, &wrong).is_err());
    for retired in &s.frozen().retired {
        let source = s.supports()[retired.stable_id as usize];
        assert_eq!(source.barycentric.iter().filter(|&&w| w > 0.).count(), 2);
        eprintln!(
            "FROZEN_REPLAY_RETIRED id={} source={:?} old_to_new={:?}",
            retired.stable_id, source, retired
        );
    }
    assert_eq!(snapshot(s), before);
}

fn audit_original_at_motion_start(
    s: &FrozenRimReplay,
    r: &Recipe,
    l: &Layer,
    region: DynamicRegion,
    bind: &GeneratedMesh,
    old: &crate::envelope::Envelope,
    proxy: &proxy::Proxy,
) {
    let posed = s.current().body();
    let positions = body_positions(posed);
    let profile = BodySource::Bundled(r.pose.mannequin).load().unwrap();
    let (_, _, pal) =
        evaluate_loading_palette(profile.skeleton(), &r.pose, region, 0., Loading::Direct);
    let mats = palette_mat4s(&pal);
    let mut normals = vec![DVec3::ZERO; positions.len()];
    for &tri in posed.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|v| positions[v as usize]);
        for id in tri {
            normals[id as usize] += (b - a).cross(c - a);
        }
    }
    let start_delta = displacement(&body_positions(bind), &positions);
    assert!(start_delta <= 1e-6);
    let h = old.offsets();
    let raw: Vec<_> = s
        .supports()
        .iter()
        .map(|q| {
            let p = q
                .source_vertices
                .into_iter()
                .zip(q.barycentric)
                .map(|(i, w)| positions[i as usize] * w)
                .sum::<DVec3>();
            let n = q
                .source_vertices
                .into_iter()
                .zip(q.barycentric)
                .map(|(i, w)| normals[i as usize].normalize_or_zero() * w)
                .sum::<DVec3>()
                .normalize();
            p + n * (l.stand_off_m + h.inner_m)
        })
        .collect();
    let mut faces = proxy
        .source_sweep(bind, posed, posed, Some(&mats), &mats, l.policy.air_m)
        .unwrap();
    let (hard_m, activation_m) = radii(h, h);
    for (i, &ids) in old.faces().iter().enumerate() {
        let t = ids.map(|v| raw[v as usize]);
        faces.push(Face {
            id: Id {
                piece_id: l.piece_id,
                primitive_id: i as u32,
            },
            physical_vertex_id: ids,
            surface: Surface::Cloth,
            start: t,
            end: t,
            hard_m,
            activation_m,
        });
    }
    let a = contact::certify_scene(&faces, true);
    assert_eq!(a.verdict, Verdict::PotentialContact { toi_lower: 0. });
    let blockers = a
        .candidates
        .iter()
        .filter(|c| c.verdict != Verdict::CertifiedClear)
        .count();
    assert_eq!(blockers, 5);
    eprintln!(
        "FROZEN_REPLAY_A fixed_motion_start old_blockers={blockers} bind_delta_mm={:.9}",
        start_delta * 1000.
    );
}

// Independent reconstruction of the complete original-body proxy and every
// frozen physical face of the last accepted real sweep, including each
// body's conservative per-face error bound at both endpoints.
#[allow(clippy::too_many_arguments)]
fn audit_full_sweep(
    s: &FrozenRimReplay,
    r: &Recipe,
    l: &Layer,
    region: DynamicRegion,
    previous: &Snapshot,
    report: &Report,
    bind: &GeneratedMesh,
    proxy: &proxy::Proxy,
) {
    let profile = BodySource::Bundled(r.pose.mannequin).load().unwrap();
    let palette = |t| {
        palette_mat4s(
            &evaluate_loading_palette(profile.skeleton(), &r.pose, region, t, Loading::Direct).2,
        )
    };
    let a = palette(previous.time);
    let b = palette(s.current().time_sec);
    let mut old_body = bind.clone();
    for (v, p) in old_body.vertices.iter_mut().zip(&previous.body) {
        v.position = p.as_vec3().to_array();
    }
    let new_body = s.current().body();
    let mut faces = proxy
        .source_sweep(bind, &old_body, new_body, Some(&a), &b, l.policy.air_m)
        .unwrap();
    assert_eq!(faces.len(), bind.tri_count());
    let current = body_positions(new_body);
    let mut max_bound = 0_f64;
    for (i, face) in faces.iter().enumerate() {
        let ids = bind.indices.as_chunks::<3>().0[i];
        assert_eq!(
            face.id,
            Id {
                piece_id: 0,
                primitive_id: i as u32
            }
        );
        assert_eq!(face.physical_vertex_id, ids);
        assert_eq!(face.surface, Surface::Body);
        let bound = ids
            .into_iter()
            .enumerate()
            .map(|(j, v)| {
                face.start[j]
                    .distance(previous.body[v as usize])
                    .max(face.end[j].distance(current[v as usize]))
            })
            .fold(0., f64::max);
        max_bound = max_bound.max(bound);
        assert!(bound <= 0.003);
        assert_eq!(face.hard_m, bound + l.policy.air_m);
        assert_eq!(face.activation_m, face.hard_m);
    }
    let env = &s.current().geometry.envelope;
    let (hard_m, activation_m) = radii(env.offsets(), env.offsets());
    for (f, &ids) in s.frozen().faces.iter().zip(env.faces()) {
        faces.push(Face {
            id: Id {
                piece_id: l.piece_id,
                primitive_id: f.stable_id,
            },
            physical_vertex_id: f.stable_vertices,
            surface: Surface::Cloth,
            start: ids.map(|i| previous.middle[i as usize]),
            end: ids.map(|i| env.middle()[i as usize]),
            hard_m,
            activation_m,
        });
    }
    assert_eq!(faces.len(), bind.tri_count() + s.frozen().faces.len());
    assert_eq!(&contact::certify_scene(&faces, true), report);
    assert!(initial_resample::independent_static(env, new_body));
    eprintln!(
        "FROZEN_REPLAY_FULL_SWEEP {region:?} body_faces={} cloth_faces={} max_proxy_bound_mm={:.9} candidates={} certificates={}",
        bind.tri_count(),
        s.frozen().faces.len(),
        max_bound * 1000.,
        report.candidates.len(),
        report.certificates
    );
}

#[test]
#[ignore = "source-driven physical frozen-rim replay audit"]
fn prescribed_frozen_rim_replay() {
    let r = recipe(BuiltinMannequin::Cc0FemaleAthletic);
    let l = layer();
    let (reference, body) = Reference::source(&r, l.side, None).unwrap();
    let env = reference
        .build(&l.session, l.policy, l.stand_off_m, None)
        .unwrap();
    let proxy = proxy::Proxy::build(&body, 0.003).unwrap();
    assert_eq!(
        initial_resample::static_report(&env, &l, &proxy, &body, None)
            .unwrap()
            .verdict,
        Verdict::PotentialContact { toi_lower: 0. }
    );
    let mut proved = 0;
    for region in [DynamicRegion::Ankle, DynamicRegion::Knee] {
        let mut s = FrozenRimReplay::new(&r, l.clone(), region, 0.003, &[]).unwrap();
        let mut repeat = FrozenRimReplay::new(&r, l.clone(), region, 0.003, &[]).unwrap();
        let begin = snapshot(&s);
        assert_eq!(snapshot(&repeat), begin);
        verify_anchors(&s, &r, region);
        verify_identity(&s, &r);
        audit_original_at_motion_start(&s, &r, &l, region, &body, &env, &proxy);
        super::resample_audit::frozen_identity_motion_negative(
            s.frozen(),
            radii(env.offsets(), env.offsets()).0,
        );
        for dt in [f32::NAN, f32::INFINITY, 0., -1. / 60., 0.25] {
            assert!(s.advance(dt).is_err());
            assert_eq!(snapshot(&s), begin);
        }
        eprintln!(
            "FROZEN_REPLAY_BEGIN {region:?} v={} f={} source={:?}",
            s.frozen().retained_ids.len(),
            s.frozen().faces.len(),
            s.source_identity()
        );
        let mut motion_steps = 0;
        let mut last = None;
        let mut blocked = false;
        for _ in 0..100 {
            let before = snapshot(&s);
            let mut result = s.advance(1. / 60.).unwrap();
            assert_eq!(result, repeat.advance(1. / 60.).unwrap());
            let after = snapshot(&s);
            assert_eq!(after, snapshot(&repeat));
            assert_eq!(after.identity, begin.identity);
            assert_eq!(after.dense_faces, begin.dense_faces);
            assert_eq!(after.rim, begin.rim);
            assert_eq!(after.material, begin.material);
            if result.advanced_sec == 0. {
                assert_eq!(after, before);
                assert_eq!(result.attempts.len(), 8);
                assert!(
                    result
                        .attempts
                        .iter()
                        .all(|a| a.verdict != Verdict::CertifiedClear)
                );
                eprintln!(
                    "FROZEN_REPLAY_STOP {region:?} t={} attempts={:?}",
                    s.current().time_sec,
                    result
                        .attempts
                        .iter()
                        .map(|a| (a.target_sec, a.verdict, a.refusal.as_deref()))
                        .collect::<Vec<_>>()
                );
                assert!(result.attempts.iter().all(|a| a.verdict == Verdict::Unknown
                    && a.refusal.as_deref() == Some("same-material rim error budget")));
                blocked = true;
                break;
            }
            assert_eq!(
                result.attempts.last().unwrap().verdict,
                Verdict::CertifiedClear
            );
            assert_eq!(
                result
                    .attempts
                    .last()
                    .unwrap()
                    .report
                    .as_ref()
                    .unwrap()
                    .verdict,
                Verdict::CertifiedClear
            );
            if displacement(&before.middle, &after.middle) > 1e-5 {
                motion_steps += 1;
            }
            let g = &s.current().geometry;
            assert!(g.max_rim_error_m.iter().all(|&x| x <= 0.000015));
            assert!(g.max_patch_error_m.iter().all(|&x| x <= 0.000050));
            assert!(g.max_patch_area_relative.iter().all(|&x| x <= 0.005));
            assert!(g.whole_area_relative.iter().all(|&x| x <= 0.0001));
            last = Some((
                before,
                result.advanced_sec,
                result.attempts.pop().unwrap().report.unwrap(),
            ));
            // We seek an actual refusal, but bound the experiment if the
            // full initial flex window succeeds.
            if s.current().time_sec >= 0.85 {
                break;
            }
        }
        let end = snapshot(&s);
        let f = s.current();
        let body_mm = displacement(&begin.body, &end.body) * 1000.;
        let anchor_mm = displacement(&begin.anchors, &end.anchors) * 1000.;
        let cloth_mm = displacement(&begin.middle, &end.middle) * 1000.;
        eprintln!(
            "FROZEN_REPLAY_RESULT {region:?} t={} motion_steps={} heel={} knee={} body_mm={:.6} anchor_mm={:.6} cloth_mm={:.6} rim_mm={:?} overlay_mm={:?} patch_rel={:?} whole_rel={:?} stopped={blocked}",
            f.time_sec,
            motion_steps,
            f.pose.heel_arch,
            f.pose.knee_bend,
            body_mm,
            anchor_mm,
            cloth_mm,
            f.geometry.max_rim_error_m.map(|e| e * 1000.),
            f.geometry.max_patch_error_m.map(|e| e * 1000.),
            f.geometry.max_patch_area_relative,
            f.geometry.whole_area_relative
        );
        verify_anchors(&s, &r, region);
        if f.time_sec >= 0.30
            && motion_steps >= 3
            && f.pose.heel_arch.max(f.pose.knee_bend) > 0.01
            && body_mm > 0.1
            && anchor_mm > 0.1
            && cloth_mm > 0.1
        {
            proved += 1;
        }
        match region {
            DynamicRegion::Ankle => {
                assert!(!blocked && f.time_sec >= 0.85 && f.pose.heel_arch == 1.);
            }
            DynamicRegion::Knee => {
                assert!(blocked && f.time_sec >= 0.30);
            }
        }
        let (prev, dt, report) = last.expect("accepted real replay");
        audit_full_sweep(&s, &r, &l, region, &prev, &report, &body, &proxy);
        let reverse = s.advance(-dt).unwrap();
        assert!(reverse.advanced_sec < 0.);
        assert_eq!(
            reverse.attempts.last().unwrap().verdict,
            Verdict::CertifiedClear
        );
        assert_eq!(snapshot(&s), prev);
        let forward = s.advance(dt).unwrap();
        assert!(forward.advanced_sec > 0.);
        assert_eq!(snapshot(&s), end);
        eprintln!(
            "FROZEN_REPLAY_REVERSE {region:?} previous={} restored={}",
            prev.time, end.time
        );
        // No control API exists on the replay. A change to a caller's
        // independent material session cannot change its frozen material.
        let mut changed = l.session.clone();
        changed.apply(Control::PressurePa(10000.)).unwrap();
        assert_ne!(changed.accepted(), end.material);
        assert_eq!(snapshot(&s), end);
    }
    assert_eq!(
        proved, 2,
        "both prescribed sequences reach the nonzero target"
    );
}
