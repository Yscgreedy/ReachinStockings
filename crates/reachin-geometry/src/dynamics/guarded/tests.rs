use super::*;
use crate::render_binding::RenderSurfaceBinding;
use DecoupledMotionScenario::*;
use reachin_core::{
    BuiltinMannequin, CutType, ExportFitBasis, dynamics::DynamicRegion, thickness::ThicknessProfile,
};
use std::time::Instant;

mod frozen_replay_audit;
mod resample_audit;
mod response_audit;
mod stack253;

const POLICY: Policy = Policy {
    inner_fraction: 0.5,
    air_m: 0.00001,
    buffer_m: 0.0001,
};
fn recipe(m: BuiltinMannequin) -> Recipe {
    let mut r = Recipe::default();
    r.pose.mannequin = m;
    r.silhouette.cut_type = CutType::KneeHigh;
    r.silhouette.open_toe = true;
    r.silhouette.s_start = 0.065;
    r.silhouette.s_end = 0.48;
    r.silhouette.thigh_squish = 0.;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    r
}
fn layer() -> Layer {
    Layer {
        piece_id: 1,
        side: LegSide::Left,
        session: Session::new(ThicknessProfile::coupons(false)[0].clone(), [1.; 2]).unwrap(),
        policy: POLICY,
        stand_off_m: 0.0002,
    }
}
fn scene(region: DynamicRegion, layers: Vec<Layer>) -> Result<GuardedSolver, String> {
    GuardedSolver::new(
        &recipe(BuiltinMannequin::Cc0FemaleGeneric),
        DynamicConfig {
            enabled: true,
            region,
            substeps: 1,
            ..Default::default()
        },
        layers,
        0.003,
    )
}

#[test]
fn both_sides_and_endpoint_maxima() {
    for profile in ThicknessProfile::coupons(false) {
        let mut s = Session::new(profile, [1.; 2]).unwrap();
        let free = s.accepted().thickness_m;
        for (pa, ratio) in [(0., 1.), (1000., 0.8), (10000., 0.5)] {
            s.apply(Control::PressurePa(pa)).unwrap();
            for fraction in [0.25, 0.5, 0.75] {
                let h = Offsets::new(
                    &s,
                    Policy {
                        inner_fraction: fraction,
                        ..POLICY
                    },
                )
                .unwrap();
                let (hard, soft) = radii(h, h);
                let expected = ratio * free;
                assert!((hard - expected * fraction.max(1. - fraction)).abs() < 1e-12);
                assert!((soft - hard - POLICY.buffer_m).abs() < 1e-12);
                assert!((h.body_gap_m() - expected * fraction - POLICY.air_m).abs() < 1e-12);
                assert!(2. * hard >= h.pair_gap_m(&h, 0.).unwrap());
            }
        }
        let thin = Offsets::new(&s, POLICY).unwrap();
        s.apply(Control::PressurePa(0.)).unwrap();
        let thick = Offsets::new(&s, POLICY).unwrap();
        assert_eq!(radii(thick, thin), radii(thin, thick));
        assert_eq!(radii(thin, thick).0, free / 2.);
    }
}

#[test]
fn layers_and_unsupported_inputs() {
    let a = layer();
    let mut b = a.clone();
    assert!(scene(DynamicRegion::Ankle, vec![a.clone(), b.clone()]).is_err());
    b.piece_id = 2;
    let err = scene(DynamicRegion::Ankle, vec![a.clone(), b.clone()])
        .err()
        .unwrap();
    assert!(err.contains("InterPiece"), "{err}");
    b.stand_off_m = 0.0005;
    let mut s = scene(DynamicRegion::Ankle, vec![b, a]).unwrap();
    let q = s.advance(1. / 120., Stationary, &[]).unwrap();
    assert_eq!(q.report.verdict, Verdict::CertifiedClear);
    assert!(
        q.report
            .candidates
            .iter()
            .any(|c| c.class == contact::Class::InterPiece)
    );
    assert!(
        s.advance(
            1. / 120.,
            Stationary,
            &[
                (1, Control::PressurePa(1000.)),
                (2, Control::PressurePa(f64::NAN))
            ]
        )
        .is_err()
    );
    assert_eq!(s.piece(1).unwrap().1.pressure_pa, 0.);
    let mut closed = recipe(BuiltinMannequin::Cc0FemaleGeneric);
    closed.silhouette.open_toe = false;
    assert!(GuardedSolver::new(&closed, DynamicConfig::default(), vec![layer()], 0.003).is_err());
}

#[test]
fn snapshots_render_budgets_and_reset() {
    let mut s = scene(DynamicRegion::Ankle, vec![layer()]).unwrap();
    let (rest, receipt, initial) = s.piece(1).unwrap();
    let bindings =
        [0, 1, 2].map(|l| RenderSurfaceBinding::bind_subdivision(rest, l, None, None).unwrap());
    let controls = [(1, Control::PressurePa(1000.))];
    let mut reference = None;
    for b in bindings {
        let q = s.advance(1. / 60., AnkleFlex, &controls).unwrap();
        assert!(q.advanced_sec > 0.);
        let (_, r, frame) = s.piece(1).unwrap();
        assert_eq!(r.pressure_pa, 1000.);
        assert!(frame.free_mask.contains(&true));
        b.transfer_frame(&frame, &mut b.rest_template().clone())
            .unwrap();
        let sample = (frame.state_digest_sha256, q.report, q.advanced_sec);
        if let Some(expected) = &reference {
            assert!(&sample == expected);
        } else {
            reference = Some(sample);
        }
        s.reset().unwrap();
        let (_, r, f) = s.piece(1).unwrap();
        assert_eq!(f.state_digest_sha256, initial.state_digest_sha256);
        assert_eq!(r, receipt);
    }
}

fn assert_equal(a: &Piece, b: &Piece) {
    let (x, y) = (&a.solver, &b.solver);
    assert_eq!(a.layer.session.accepted(), b.layer.session.accepted());
    assert_eq!(x.time_sec, y.time_sec);
    assert_eq!(x.total_substeps, y.total_substeps);
    assert_eq!(x.last_palette.matrices, y.last_palette.matrices);
    assert_eq!(x.skin_offset_m, y.skin_offset_m);
    assert_eq!(x.step_penetration, y.step_penetration);
    assert_eq!(x.nodes.len(), y.nodes.len());
    assert_eq!(x.body_verts.len(), y.body_verts.len());
    for (a, b) in x.body_verts.iter().zip(&y.body_verts) {
        assert_eq!(
            (a.prev_pos, a.curr_pos, a.normal),
            (b.prev_pos, b.curr_pos, b.normal)
        );
    }
    for (i, j) in x.nodes.iter().zip(&y.nodes) {
        assert_eq!(
            (
                i.pos,
                i.vel,
                i.prev_pos,
                i.kin_pos,
                i.predicted,
                i.skin_pos,
                i.gap,
                i.penetration,
                i.slip,
                i.initial_tangent,
                i.ref_tri
            ),
            (
                j.pos,
                j.vel,
                j.prev_pos,
                j.kin_pos,
                j.predicted,
                j.skin_pos,
                j.gap,
                j.penetration,
                j.slip,
                j.initial_tangent,
                j.ref_tri
            )
        );
    }
    for (i, j) in x.stretch_edges.iter().zip(&y.stretch_edges) {
        assert_eq!(format!("{:?}", i.history), format!("{:?}", j.history));
    }
}

#[test]
fn wrong_flex_region_rejects_without_mutation() {
    let dt = 1. / 60.;
    for (region, wrong, matched, expected) in [
        (
            DynamicRegion::Knee,
            AnkleFlex,
            KneeFlex,
            "scenario ankle_flex requires ankle region, configured knee",
        ),
        (
            DynamicRegion::Ankle,
            KneeFlex,
            AnkleFlex,
            "scenario knee_flex requires knee region, configured ankle",
        ),
    ] {
        let mut solver = scene(region, vec![layer()]).unwrap();
        let stationary = solver.advance(dt, Stationary, &[]).unwrap();
        assert_eq!(stationary.report.verdict, Verdict::CertifiedClear);
        assert!(stationary.advanced_sec > 0.);

        let before = solver.pieces[0].clone();
        let (_, receipt, frame) = solver.piece(1).unwrap();
        let controls = [(1, Control::PressurePa(1000.))];
        assert_eq!(solver.advance(dt, wrong, &controls).unwrap_err(), expected);
        let (_, after_receipt, after_frame) = solver.piece(1).unwrap();
        assert_eq!(after_receipt, receipt);
        assert_eq!(after_frame.state_digest_sha256, frame.state_digest_sha256);
        assert_equal(&before, &solver.pieces[0]);
        assert_eq!(
            solver.pieces[0].solver.skin_offset_m,
            before.solver.skin_offset_m
        );

        let correct = solver.advance(dt, matched, &controls).unwrap();
        assert_eq!(correct.report.verdict, Verdict::CertifiedClear);
        assert!(correct.advanced_sec > 0.);
        assert_eq!(solver.piece(1).unwrap().1.pressure_pa, 1000.);
    }
}

#[test]
#[ignore = "release motion audit, full scene CCD"]
fn replay() {
    for scenario in [AnkleFlex, Stationary, KneeFlex, CrossedLeg] {
        let region = if scenario == AnkleFlex {
            DynamicRegion::Ankle
        } else {
            DynamicRegion::Knee
        };
        let mut s = scene(region, vec![layer()]).unwrap();
        let mut shortened = 0;
        let mut refused = 0;
        let mut attempts = 0;
        let mut unknown = 0;
        let mut min_gap = f64::INFINITY;
        let mut pairs = 0;
        let mut proofs = 0;
        let start = Instant::now();
        for step in 0..120 {
            let before = s.pieces.clone();
            let q = s.advance(1. / 60., scenario, &[]).unwrap();
            attempts += q.attempts.len();
            unknown += q
                .attempts
                .iter()
                .filter(|&&v| v == Verdict::Unknown)
                .count();
            for c in &q.report.candidates {
                if c.ids[1].piece_id != 0 && c.start.normal.is_some() {
                    min_gap = min_gap.min(c.start.distance_m - c.hard_m);
                }
            }
            pairs += q.report.candidates.len();
            proofs += q.report.certificates;
            if q.advanced_sec == 0. {
                refused += 1;
                assert_equal(&before[0], &s.pieces[0]);
                eprintln!(
                    "blocked {scenario:?} {step} {:?} {:?}",
                    q.attempts,
                    q.report
                        .candidates
                        .iter()
                        .find(|c| c.verdict != Verdict::CertifiedClear)
                );
                break;
            }
            assert_eq!(q.report.verdict, Verdict::CertifiedClear);
            if q.attempts.len() > 1 {
                shortened += 1;
                let accepted = std::mem::replace(&mut s.pieces, before);
                let direct = s.advance(q.advanced_sec as f32, scenario, &[]).unwrap();
                assert_eq!(direct.attempts, [Verdict::CertifiedClear]);
                assert_equal(&accepted[0], &s.pieces[0]);
            }
        }
        let (_, _, f) = s.piece(1).unwrap();
        eprintln!(
            "{scenario:?} advanced {}s steps {} trials {attempts} unknown {unknown} shortened {shortened} refused {refused} min_start_gap_m {min_gap} final pairs {pairs} proofs {proofs} elapsed {:?}",
            f.time_sec,
            f.total_substeps,
            start.elapsed()
        );
        assert!(f.time_sec > 0.25);
        if scenario == AnkleFlex {
            assert!(shortened > 0 && refused > 0);
            assert_ne!(
                f.positions,
                s.initial[0]
                    .solver
                    .capture_physical_frame(&s.initial[0].rest)
                    .unwrap()
                    .positions
            );
        }
    }
}

#[test]
fn unloading_cannot_commit_through_another_layer() {
    let mut a = layer();
    a.session.apply(Control::PressurePa(10000.)).unwrap();
    let mut b = a.clone();
    b.piece_id = 2;
    b.stand_off_m += 0.0001;
    let mut s = scene(DynamicRegion::Ankle, vec![a, b]).unwrap();
    let before = s.pieces.clone();
    let q = s
        .advance(1. / 60., AnkleFlex, &[(1, Control::PressurePa(0.))])
        .unwrap();
    assert_eq!(q.advanced_sec, 0.);
    assert_eq!(
        q.report.verdict,
        Verdict::PotentialContact { toi_lower: 0. }
    );
    for (x, y) in before.iter().zip(&s.pieces) {
        assert_equal(x, y);
    }
}

#[test]
#[ignore = "release audit of the 48 posed envelope controls"]
fn initial_matrix() {
    use crate::envelope::Plane;
    use reachin_core::{PoseParams, PosePreset};
    let mut counts = [0; 5];
    let mut rim_counts = [0; 3];
    for mannequin in BuiltinMannequin::ALL {
        let r = recipe(mannequin);
        for (preset, knee_bend) in [
            (PosePreset::Relaxed, 0.),
            (PosePreset::Relaxed, 0.35),
            (PosePreset::Squat, 0.),
            (PosePreset::HighHeel, 0.),
        ] {
            let pose = PoseParams {
                mannequin,
                preset,
                knee_bend,
                ..Default::default()
            };
            let (reference, body) = Reference::source(&r, LegSide::Left, Some(&pose)).unwrap();
            let original = |i: u32| Vec3::from(body.vertices[i as usize].position).as_dvec3();
            let floor = reference
                .chart()
                .2
                .iter()
                .flat_map(|f| {
                    f.barycentric.map(|w| {
                        let [a, b, c] = f.source_vertices.map(original);
                        (a * w[0] + b * w[1] + c * w[2]).y
                    })
                })
                .fold(f64::INFINITY, f64::min);
            let plate = Plane {
                normal: DVec3::Y,
                offset_m: floor - 0.003,
            };
            let shell = proxy::Proxy::build(&body, 0.003);
            for p in ThicknessProfile::coupons(false) {
                let session = Session::new(p, [1.; 2]).unwrap();
                let tag = format!(
                    "{mannequin:?} {preset:?} {knee_bend} {}mm",
                    session.accepted().thickness_m * 1000.
                );
                let env = match reference.build(&session, POLICY, 0.0002, Some(plate)) {
                    Ok(env) => env,
                    Err(reason) => {
                        counts[match reason {
                            "hard body clearance" => 0,
                            "unknown or negative body side" => 1,
                            _ => panic!("{reason}"),
                        }] += 1;
                        eprintln!("{tag} {reason}");
                        continue;
                    }
                };
                let Ok(proxy) = &shell else {
                    counts[2] += 1;
                    eprintln!("{tag} {:?}", shell.as_ref().err());
                    continue;
                };
                let mut faces = proxy.static_faces(&body, POLICY.air_m).unwrap();
                let (hard_m, activation_m) = radii(env.offsets(), env.offsets());
                for (i, &ids) in env.faces().iter().enumerate() {
                    let x = ids.map(|v| env.middle()[v as usize]);
                    faces.push(Face {
                        id: Id {
                            piece_id: 1,
                            primitive_id: i as u32,
                        },
                        physical_vertex_id: ids,
                        surface: Surface::Cloth,
                        start: x,
                        end: x,
                        hard_m,
                        activation_m,
                    });
                }
                let report = contact::certify_scene(&faces, true);
                // Independent static SAT on the unmodified body and all
                // nonincident cloth pairs. No candidate list from #251.
                if report.verdict == Verdict::CertifiedClear {
                    let skin = crate::conformal_clearance::BodySurface::new(&body);
                    for (i, &ids) in env.faces().iter().enumerate() {
                        let [a, b, c] = ids.map(|v| env.middle()[v as usize]);
                        let tri = [a, b, c, c];
                        assert!(!skin.blocks_step(tri, env.offsets().body_gap_m()));
                        for other in &env.faces()[..i] {
                            if ids.iter().any(|id| other.contains(id)) {
                                continue;
                            }
                            let target = other.map(|v| env.middle()[v as usize]);
                            assert!(!crate::conformal_clearance::within_margin(
                                &tri,
                                &target,
                                2. * hard_m
                            ));
                        }
                    }
                }
                let rim = initial_diagnostic::fixed_rim_clearance(&env).unwrap();
                let fixed: std::collections::BTreeSet<_> =
                    env.rim().iter().flatten().copied().collect();
                assert_eq!(rim.fixed_vertices, fixed.len());
                let rim_faces: Vec<_> = env
                    .faces()
                    .iter()
                    .filter(|face| face.iter().any(|v| fixed.contains(v)))
                    .collect();
                let all_pairs: usize = rim_faces
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        rim_faces[i + 1..]
                            .iter()
                            .filter(|b| !a.iter().any(|v| b.contains(v)))
                            .count()
                    })
                    .sum();
                assert_eq!(rim.boundary_faces, rim_faces.len());
                assert_eq!(rim.nonincident_pairs, all_pairs);
                let mut witnessed = std::collections::BTreeSet::new();
                for w in &rim.violations {
                    assert!(witnessed.insert(w.face_ordinals));
                    assert!(w.face_ordinals[0] < w.face_ordinals[1]);
                    assert_eq!(w.face_ordinals.map(|i| env.faces()[i]), w.physical_vertices);
                    let [a, b] = w.physical_vertices;
                    assert!(!a.iter().any(|v| b.contains(v)));
                    for k in 0..2 {
                        assert!((w.weights[k].iter().sum::<f64>() - 1.).abs() < 1e-12);
                        assert!(w.weights[k].into_iter().all(|v| (0. ..=1.).contains(&v)));
                        for (id, weight) in w.physical_vertices[k].into_iter().zip(w.weights[k]) {
                            assert!(weight == 0. || fixed.contains(&id));
                        }
                        let actual: DVec3 = w.physical_vertices[k]
                            .into_iter()
                            .zip(w.weights[k])
                            .map(|(v, w)| env.middle()[v as usize] * w)
                            .sum();
                        assert_eq!(actual, w.points_m[k]);
                    }
                    assert_eq!(w.hard_m, 2. * hard_m);
                    assert_eq!(w.points_m[0].distance(w.points_m[1]), w.distance_m);
                    assert!(w.distance_m + 1e-10 < w.hard_m);
                }
                let certified =
                    rim.verdict() == initial_diagnostic::FixedRimVerdict::ProvenInfeasible;
                if report.verdict == Verdict::CertifiedClear {
                    assert!(!certified);
                    rim_counts[2] += 1;
                } else {
                    rim_counts[usize::from(!certified)] += 1;
                }
                eprintln!(
                    "FIXED_RIM {tag} hard_mm={} pairs={} blockers={} nearest={:?}",
                    2. * hard_m * 1000.,
                    rim.nonincident_pairs,
                    rim.violations.len(),
                    rim.violations
                        .iter()
                        .min_by(|a, b| a.distance_m.total_cmp(&b.distance_m))
                        .map(|w| (
                            w.face_ordinals,
                            w.physical_vertices,
                            w.weights,
                            w.distance_m * 1000.
                        ))
                );
                let first = report
                    .candidates
                    .iter()
                    .find(|c| c.verdict != Verdict::CertifiedClear);
                counts[if report.verdict == Verdict::CertifiedClear {
                    4
                } else {
                    3
                }] += 1;
                eprintln!(
                    "{tag} {:?} {:?}",
                    report.verdict,
                    first.map(|c| (c.class, c.ids, c.start.distance_m - c.hard_m))
                );
            }
        }
    }
    eprintln!("matrix [gap, side, shell, pair, clear] {counts:?}");
    assert_eq!(counts, [10, 12, 0, 23, 3]);
    eprintln!("FIXED_RIM_MATRIX [certified, unknown, clear_control] {rim_counts:?}");
    assert_eq!(rim_counts, [23, 0, 3]);
}

#[test]
fn repair_requires_budget_and_unknown_never_advances() {
    let mut s = scene(DynamicRegion::Ankle, vec![layer()]).unwrap();
    let body = &s.pieces[0].solver.body_template;
    assert!(s.repair_distance_m() > 0. && s.repair_distance_m() <= 0.003);
    assert!(proxy::Proxy::build(body, 0.).is_err());
    assert!(proxy::Proxy::build(body, 0.001).is_err());
    // Inject a stale face reference behind the private constructor. The
    // identity check must fail every retry, even as dt tends to zero.
    let ids = &mut s.pieces[0].topology[0];
    ids[0] = ids[1];
    let before = s.pieces.clone();
    let result = s
        .advance(1. / 60., Stationary, &[(1, Control::PressurePa(1000.))])
        .unwrap();
    let response = s
        .advance_with_body_contact(1. / 60., Stationary, &[(1, Control::PressurePa(1000.))])
        .unwrap();
    assert!(response.correction.is_none());
    assert_eq!(response.step.attempts, result.attempts);
    assert_eq!(response.step.report, result.report);
    assert_eq!(result.attempts, vec![Verdict::Unknown; 5]);
    assert_eq!(result.advanced_sec, 0.);
    assert_eq!(response.step.advanced_sec, 0.);
    assert_equal(&before[0], &s.pieces[0]);
}

#[test]
fn compressed_shell_tracks_physical_corners_and_reset() {
    let mut l = layer();
    l.policy.inner_fraction = 0.25;
    let mut s = scene(DynamicRegion::Ankle, vec![l]).unwrap();
    assert!(s.envelope(0).is_err());
    let initial = s.envelope(1).unwrap();
    assert!(!initial.rim().is_empty());
    for pa in [1000., 10000., 0.] {
        let step = s
            .advance(1. / 120., AnkleFlex, &[(1, Control::PressurePa(pa))])
            .unwrap();
        assert!(step.advanced_sec > 0.);
        let e = s.envelope(1).unwrap();
        let (_, receipt, frame) = s.piece(1).unwrap();
        assert_eq!(receipt.pressure_pa, pa);
        assert_eq!(e.offsets().material, receipt);
        assert_eq!(e.rim(), initial.rim());
        assert_eq!(e.shell_faces(), initial.shell_faces());
        assert_eq!(e.shell_faces().len(), 2 * (e.faces().len() + e.rim().len()));
        assert_eq!(e.faces().len() * 3, frame.indices.len());
        for (&id, &vertex) in e.faces().iter().flatten().zip(&frame.indices) {
            let i = id as usize;
            let p = Vec3::from(frame.positions[vertex as usize]).as_dvec3();
            assert_eq!(e.middle()[i], p);
            let t = receipt.thickness_m;
            assert!((p.distance(e.inner()[i]) - 0.25 * t).abs() < 1e-12);
            assert!((p.distance(e.outer()[i]) - 0.75 * t).abs() < 1e-12);
            assert!((e.inner()[i].distance(e.outer()[i]) - t).abs() < 1e-12);
        }
    }
    s.reset().unwrap();
    let reset = s.envelope(1).unwrap();
    assert_eq!(initial.inner(), reset.inner());
    assert_eq!(initial.outer(), reset.outer());
}

#[test]
fn shell_sweep_rejects_crossing_between_clear_endpoints() {
    let h = Offsets::new(&layer().session, POLICY).unwrap();
    // Parallel mids never touch. Only the finite skins overlap as the
    // second patch slides through the first between the clear endpoints.
    let pair = |x| {
        let tri = [DVec3::ZERO, DVec3::X * 0.01, DVec3::Y * 0.01];
        let moved = tri.map(|p| p + DVec3::new(x, 0.001, h.inner_m));
        Envelope::deformed([tri, moved].concat(), &[[0, 1, 2], [3, 4, 5]], h).unwrap()
    };
    let start = pair(-0.02);
    start.certify_linear_to(&pair(-0.015)).unwrap();
    assert!(start.certify_linear_to(&pair(0.02)).is_err());
    assert!(Envelope::deformed(vec![DVec3::ZERO; 3], &[[0, 1, 2]], h).is_err());
    assert!(Envelope::deformed(vec![DVec3::ZERO; 3], &[[0, 1, 3]], h).is_err());
}
