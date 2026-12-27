use super::*;
use crate::{
    conformal_clearance::BodySurface,
    dynamics::{MAX_SPEED_M_S, REF_SUB_DT_SEC, StretchEdge},
};

fn sampled_original_body_clearance(before: &Piece, after: &Piece) {
    let margin = before
        .offsets()
        .body_gap_m()
        .max(after.offsets().body_gap_m());
    let body_faces = before.solver.body_template.indices.as_chunks::<3>().0;
    for t in [0.25, 0.5, 0.75, 1.] {
        let body: Vec<_> = before
            .solver
            .body_verts
            .iter()
            .zip(&after.solver.body_verts)
            .map(|(a, b)| a.curr_pos.as_dvec3().lerp(b.curr_pos.as_dvec3(), t))
            .collect();
        let skin = BodySurface::from_indexed(&body, body_faces);
        for (i, &face) in before.rest.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = face.map(|v| {
                let n = before.solver.vert_to_node[v as usize];
                before.solver.nodes[n]
                    .pos
                    .as_dvec3()
                    .lerp(after.solver.nodes[n].pos.as_dvec3(), t)
            });
            assert!(
                !skin.blocks_step([a, b, c, c], margin),
                "original body SAT, face {i}, sample {t}"
            );
        }
    }
}

fn audit_corrected_step(
    scene: &GuardedSolver,
    before: &[Piece],
    outcome: &Outcome,
    correction: &BodyContactCorrection,
    motion: DecoupledMotionScenario,
) {
    let dt = outcome.advanced_sec as f32;
    let mut uncorrected = before.to_vec();
    uncorrected[0].solver.step_scenario(dt, motion);
    let raw = scene.sweep(before, &uncorrected).unwrap();
    assert!(matches!(raw.verdict, Verdict::PotentialContact { .. }));
    assert!(
        raw.candidates
            .iter()
            .any(|c| c.class == contact::Class::Body
                && c.ids[0].piece_id == 0
                && c.ids[1].piece_id == 1
                && matches!(c.verdict, Verdict::PotentialContact { .. }))
    );
    assert_eq!(scene.sweep(before, &scene.pieces).unwrap(), outcome.report);

    let (old, actual, raw) = (
        &before[0].solver,
        &scene.pieces[0].solver,
        &uncorrected[0].solver,
    );
    assert_eq!(actual.last_palette.matrices, raw.last_palette.matrices);
    assert_eq!(actual.total_substeps, old.total_substeps + 1);
    assert_eq!(actual.time_sec, raw.time_sec);
    assert_eq!(actual.skin_offset_m, raw.skin_offset_m);
    for (a, b) in actual.body_verts.iter().zip(&raw.body_verts) {
        assert_eq!(
            (a.prev_pos, a.curr_pos, a.normal),
            (b.prev_pos, b.curr_pos, b.normal)
        );
    }
    let damp = (1. - actual.config.damping).powf(dt / REF_SUB_DT_SEC);
    let mut max_displacement_m = 0_f64;
    let mut pinned = 0;
    for ((a, b), old) in actual.nodes.iter().zip(&raw.nodes).zip(&old.nodes) {
        assert_eq!(a.prev_pos, old.pos);
        if !a.free {
            pinned += 1;
            assert_eq!((a.pos, a.vel), (b.pos, b.vel));
            continue;
        }
        let mut expected = ((a.pos - old.pos) / dt) * damp;
        let speed = expected.length();
        if speed > MAX_SPEED_M_S {
            expected *= MAX_SPEED_M_S / speed;
        }
        assert_eq!(a.vel, expected);
        max_displacement_m = max_displacement_m.max(a.pos.as_dvec3().distance(b.pos.as_dvec3()));
    }
    assert!(pinned > 0);
    assert_eq!(max_displacement_m, correction.max_displacement_m);
    assert!(max_displacement_m > 0. && max_displacement_m <= 0.0015);
    assert!((1..=4).contains(&correction.passes));

    let profile = old.profile.as_ref().unwrap();
    for (edge, prev) in actual.stretch_edges.iter().zip(&old.stretch_edges) {
        let mut expected = prev.history.clone().unwrap();
        let length = actual.nodes[edge.a].pos.distance(actual.nodes[edge.b].pos);
        StretchEdge::advance(&mut expected, profile, edge.strains(length));
        assert_eq!(
            format!("{expected:?}"),
            format!("{:?}", edge.history.as_ref().unwrap())
        );
    }
    assert_eq!(
        scene.pieces[0].layer.session.accepted(),
        before[0].layer.session.accepted()
    );
    sampled_original_body_clearance(&before[0], &scene.pieces[0]);
}

#[test]
#[ignore = "release same-domain ankle A/B and independent swept samples"]
fn certified_body_contact_extends_ankle_motion() {
    let dt = 1. / 60.;
    let mut solver = scene(DynamicRegion::Ankle, vec![layer()]).unwrap();
    let initial = solver.pieces[0].clone();
    let mut baseline = None;
    for _ in 0..60 {
        let before = solver.pieces[0].clone();
        let step = solver.advance(dt, AnkleFlex, &[]).unwrap();
        if step.advanced_sec == 0. {
            assert_equal(&before, &solver.pieces[0]);
            baseline = Some(before.solver.time_sec);
            break;
        }
    }
    let baseline = baseline.expect("legacy no-response control must block");
    assert!((0.25..0.3).contains(&baseline));
    let baseline_flex = solver.pieces[0].solver.current_pose().heel_arch;
    let mut reference = None;
    for repeat in 0..2 {
        solver.reset().unwrap();
        assert_equal(&initial, &solver.pieces[0]);
        let mut corrections = 0;
        let mut max_displacement_m = 0_f64;
        let mut outcome_trace = Vec::new();
        for _ in 0..60 {
            let before = solver.pieces.clone();
            let outcome = solver
                .advance_with_body_contact(dt, AnkleFlex, &[])
                .unwrap();
            let q = &outcome.step;
            if let Some(correction) = &outcome.correction {
                corrections += 1;
                max_displacement_m = max_displacement_m.max(correction.max_displacement_m);
                if repeat == 0 {
                    audit_corrected_step(&solver, &before, q, correction, AnkleFlex);
                }
            }
            let (_, _, frame) = solver.piece(1).unwrap();
            outcome_trace.push((q.advanced_sec, q.report.verdict, frame.state_digest_sha256));
            if q.advanced_sec == 0. {
                assert!(outcome.correction.is_none());
                assert_ne!(q.report.verdict, Verdict::CertifiedClear);
                assert_equal(&before[0], &solver.pieces[0]);
                break;
            }
            assert_eq!(q.report.verdict, Verdict::CertifiedClear);
            assert!(q.advanced_sec <= f64::from(dt) + 1e-12);
        }
        let advanced = solver.pieces[0].solver.time_sec;
        eprintln!(
            "ankle baseline {baseline:.9}s, response {advanced:.9}s, accepted corrections {corrections}, max correction {max_displacement_m:.9}m"
        );
        assert!(advanced >= baseline + 0.15);
        let flex = solver.pieces[0].solver.current_pose().heel_arch;
        eprintln!("ankle pose fraction {baseline_flex:.9} → {flex:.9}");
        assert!(flex >= baseline_flex + 0.2);
        assert!(corrections >= 5);
        if let Some(expected) = &reference {
            assert_eq!(&outcome_trace, expected);
        } else {
            reference = Some(outcome_trace);
        }
    }
}

#[test]
fn body_response_does_not_fix_cross_piece_unloading() {
    let mut a = layer();
    a.session.apply(Control::PressurePa(10000.)).unwrap();
    let mut b = a.clone();
    b.piece_id = 2;
    b.stand_off_m += 0.0001;
    let mut s = scene(DynamicRegion::Ankle, vec![a, b]).unwrap();
    let before = s.pieces.clone();
    let q = s
        .advance_with_body_contact(1. / 60., AnkleFlex, &[(1, Control::PressurePa(0.))])
        .unwrap();
    assert!(q.correction.is_none());
    assert_eq!(q.step.advanced_sec, 0.);
    assert!(
        q.step
            .report
            .candidates
            .iter()
            .any(|c| c.class == contact::Class::InterPiece && c.verdict != Verdict::CertifiedClear)
    );
    for (old, actual) in before.iter().zip(&s.pieces) {
        assert_equal(old, actual);
    }
}

#[test]
#[ignore = "release moving knee/crossed leg, full scene CCD"]
fn certified_body_contact_extends_other_motion() {
    for (motion, minimum_gain) in [(KneeFlex, 0.03), (CrossedLeg, 0.04)] {
        let dt = 1. / 60.;
        let mut s = scene(DynamicRegion::Knee, vec![layer()]).unwrap();
        let mut result = [0.; 2];
        for (i, respond) in [false, true].into_iter().enumerate() {
            s.reset().unwrap();
            let mut corrections = 0;
            let mut max_move = 0_f64;
            for _ in 0..60 {
                let before = s.pieces.clone();
                let (q, correction) = if respond {
                    let r = s.advance_with_body_contact(dt, motion, &[]).unwrap();
                    (r.step, r.correction)
                } else {
                    (s.advance(dt, motion, &[]).unwrap(), None)
                };
                if let Some(c) = correction {
                    corrections += 1;
                    max_move = max_move.max(c.max_displacement_m);
                    audit_corrected_step(&s, &before, &q, &c, motion);
                }
                if q.advanced_sec == 0. {
                    assert_ne!(q.report.verdict, Verdict::CertifiedClear);
                    assert_equal(&before[0], &s.pieces[0]);
                    break;
                }
                assert_eq!(q.report.verdict, Verdict::CertifiedClear);
            }
            result[i] = s.pieces[0].solver.time_sec;
            eprintln!(
                "{motion:?}, response {respond}: {:.9}s, corrections {corrections}, max correction {max_move:.9}m",
                result[i]
            );
            if respond {
                assert!(corrections >= 2);
            }
        }
        assert!(
            result[1] >= result[0] + minimum_gain,
            "{motion:?}: {result:?}"
        );
    }
}

#[test]
#[ignore = "release unchanged full two-second stationary replay"]
fn body_response_preserves_stationary_trajectory() {
    let mut baseline = scene(DynamicRegion::Ankle, vec![layer()]).unwrap();
    let mut response = scene(DynamicRegion::Ankle, vec![layer()]).unwrap();
    for _ in 0..120 {
        let reference = baseline.advance(1. / 60., Stationary, &[]).unwrap();
        let r = response
            .advance_with_body_contact(1. / 60., Stationary, &[])
            .unwrap();
        assert!(r.correction.is_none());
        assert_eq!(r.step.advanced_sec, reference.advanced_sec);
        assert_eq!(r.step.attempts, reference.attempts);
        assert_eq!(r.step.report, reference.report);
        assert_equal(&baseline.pieces[0], &response.pieces[0]);
    }
    assert_eq!(response.pieces[0].solver.time_sec, 2.);
}
