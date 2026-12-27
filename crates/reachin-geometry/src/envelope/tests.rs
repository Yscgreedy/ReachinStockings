use super::*;
use reachin_core::{
    BuiltinMannequin, CutType, ExportFitBasis, PosePreset,
    thickness::{Control, ThicknessProfile},
};

const POLICY: Policy = Policy {
    inner_fraction: 0.5,
    air_m: 0.00001,
    buffer_m: 0.0001,
};

#[test]
fn mannequins() {
    let (mut accepted, mut hard_clearance_refusals, mut body_side_refusals) = (0, 0, 0);
    for mannequin in BuiltinMannequin::ALL {
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        recipe.silhouette.cut_type = CutType::KneeHigh;
        recipe.silhouette.open_toe = true;
        recipe.silhouette.s_start = 0.065;
        recipe.silhouette.s_end = 0.48;
        recipe.silhouette.thigh_squish = 0.;
        recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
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
            let reference = Reference::posed(&recipe, LegSide::Left, &pose).unwrap();
            let plate = Plane {
                normal: DVec3::Y,
                offset_m: reference
                    .anchors
                    .iter()
                    .map(|p| p.y)
                    .fold(f64::INFINITY, f64::min)
                    - 0.003,
            };
            for p in ThicknessProfile::coupons(false) {
                let mut session = Session::new(p, [1.; 2]).unwrap();
                let result = reference.build(&session, POLICY, 0.0002, Some(plate));
                let thickness = session.accepted().thickness_m;
                if preset == PosePreset::Squat {
                    assert_eq!(
                        result.as_ref().unwrap_err(),
                        &"unknown or negative body side"
                    );
                } else if thickness <= 0.0006 {
                    assert!(result.is_ok(), "{mannequin:?} {preset:?} {thickness}");
                } else if let Err(reason) = &result {
                    assert_eq!(*reason, "hard body clearance");
                }
                match result.as_ref().err().copied() {
                    None => accepted += 1,
                    Some("hard body clearance") => hard_clearance_refusals += 1,
                    Some("unknown or negative body side") => body_side_refusals += 1,
                    Some(reason) => panic!("unexpected matrix refusal: {reason}"),
                }
                if let Ok(e) = &result {
                    assert!(e.body_gap_m().unwrap().into_iter().all(|d| d >= 0.));
                    assert!(e.plate_gap_m().unwrap().into_iter().all(|d| d >= 0.));
                    assert_eq!(e.faces().len(), reference.chart().2.len());
                    assert!(!e.rim().is_empty());
                }
                eprintln!(
                    "{mannequin:?} {preset:?} {knee_bend} {} {:?}",
                    session.accepted().thickness_m,
                    result.as_ref().map(|e| (e.body_gap_m, e.plate_gap_m))
                );
                if preset == PosePreset::Relaxed
                    && knee_bend == 0.
                    && session.accepted().thickness_m < 0.0002
                {
                    let first = result.unwrap();
                    let again = reference
                        .build(&session, POLICY, 0.0002, Some(plate))
                        .unwrap();
                    assert_eq!(first.middle(), again.middle());
                    for (point, anchor) in first.middle().iter().zip(&reference.anchors) {
                        assert!(
                            (point.distance(*anchor) - 0.0002 - first.offsets().inner_m).abs()
                                < 1e-12
                        );
                    }
                    let before = session.accepted();
                    assert!(
                        reference
                            .compress(
                                &mut session,
                                Control::PressurePa(1000.),
                                POLICY,
                                0.0002,
                                Some(Plane {
                                    offset_m: 2.,
                                    ..plate
                                })
                            )
                            .is_err()
                    );
                    assert_eq!(before, session.accepted());
                    let second = reference
                        .compress(
                            &mut session,
                            Control::PressurePa(1000.),
                            POLICY,
                            0.0002,
                            Some(plate),
                        )
                        .unwrap();
                    assert!(second.offsets().outer_m < first.offsets().outer_m);
                    assert_eq!(second.offsets().material, session.accepted());
                    assert!(reference.build(&session, POLICY, 0.2, None).is_err());
                }
            }
        }
    }
    let total = accepted + hard_clearance_refusals + body_side_refusals;
    assert_eq!(total, 48);
    assert_eq!(body_side_refusals, 12);
    assert!(accepted >= 18);
    // Write directly to stderr: the summary remains visible in captured CI tests.
    use std::io::Write as _;
    writeln!(
        std::io::stderr().lock(),
        "THICKNESS_ENVELOPE_MATRIX total={total} accepted={accepted} hard_clearance_refusals={hard_clearance_refusals} body_side_refusals={body_side_refusals}"
    )
    .expect("write envelope matrix summary");
}
fn flat() -> Surface {
    Surface {
        middle: vec![
            DVec3::ZERO,
            DVec3::X * 0.1,
            DVec3::Y * 0.1,
            DVec3::new(0.1, 0.1, 0.),
        ],
        normal: vec![DVec3::Z; 4],
        faces: vec![[0, 1, 2], [1, 3, 2]],
    }
}
fn tube(r: f64) -> Surface {
    let mut surface = Surface {
        middle: vec![],
        normal: vec![],
        faces: vec![],
    };
    let count = 128;
    for i in 0..count {
        let (y, x) = (std::f64::consts::TAU * i as f64 / count as f64).sin_cos();
        let n = DVec3::new(x, y, 0.);
        for z in [0., 0.01] {
            surface.normal.push(n);
            surface.middle.push(n * r + DVec3::Z * z);
        }
        let a = 2 * i;
        let b = 2 * ((i + 1) % count);
        surface.faces.extend([[a, b, a + 1], [a + 1, b, b + 1]]);
    }
    surface
}
#[test]
fn analytical_offsets_and_clearance() {
    for profile in ThicknessProfile::coupons(false) {
        let mut session = Session::new(profile, [1.; 2]).unwrap();
        for p in [0., 1000., 10000.] {
            let r = session.apply(Control::PressurePa(p)).unwrap();
            let h = Offsets::new(&session, POLICY).unwrap();
            let half = r.thickness_m * 0.5;
            let plane = Plane {
                normal: DVec3::Z,
                offset_m: -half - POLICY.air_m,
            };
            let e = flat().build(h, None, Some(plane)).unwrap();
            assert_eq!(e.rim.len(), 4);
            assert!((e.plate_gap_m.unwrap()[0] - POLICY.air_m).abs() < 1e-12);
            assert!(
                (h.pair_gap_m(&h, POLICY.air_m).unwrap() - r.thickness_m - POLICY.air_m).abs()
                    < 1e-12
            );
            for radius in [0.025, half * 1.2] {
                let e = tube(radius).build(h, None, None).unwrap();
                for (layer, expected) in [(&e.inner, radius - half), (&e.outer, radius + half)] {
                    for v in layer {
                        assert!((v.x.hypot(v.y) - expected).abs() < 1e-12);
                    }
                }
                // Extremum on a straight chord is at its midpoint.
                for face in e.faces() {
                    let [a, b, _] = *face;
                    let midpoint = |v: &[DVec3]| (v[a as usize] + v[b as usize]) * 0.5;
                    let mid = midpoint(e.middle());
                    for (layer, expected) in
                        [(e.inner(), radius - half), (e.outer(), radius + half)]
                    {
                        let point = midpoint(layer);
                        assert!((point.x.hypot(point.y) - expected).abs() < 1e-5);
                        assert!(
                            (point.distance(mid) - half).abs() < 1e-6_f64.min(r.thickness_m * 0.01)
                        );
                    }
                }
                assert_eq!(e.rim.len(), 256);
            }
            assert!(tube(half * 0.99).build(h, None, None).is_err());
        }
    }
}
#[test]
fn invalid_frames_and_midstep_crossing() {
    let session = Session::new(ThicknessProfile::coupons(false)[1].clone(), [1.; 2]).unwrap();
    let h = Offsets::new(
        &session,
        Policy {
            inner_fraction: 0.3,
            ..POLICY
        },
    )
    .unwrap();
    let mut overlap = flat();
    overlap
        .middle
        .extend(flat().middle.into_iter().map(|p| p + DVec3::X * 0.01));
    overlap.normal.extend(flat().normal);
    overlap.faces.extend([[4, 5, 6], [5, 7, 6]]);
    assert_eq!(
        overlap.build(h, None, None).unwrap_err(),
        "shell or boundary intersection"
    );
    let mut bad = flat();
    bad.normal[0] = -DVec3::Z;
    assert!(bad.build(h, None, None).is_err());
    let mut bad = flat();
    bad.faces[1].swap(0, 1);
    assert!(bad.build(h, None, None).is_err());
    let mut bad = flat();
    bad.faces[1][0] = 5;
    assert!(bad.build(h, None, None).is_err());
    let e = flat().build(h, None, None).unwrap();
    let target = [DVec3::ZERO, DVec3::X, DVec3::Y].map(|v| v + DVec3::Z * 0.01);
    assert!(e.certify_translation(DVec3::Z * 0.02, target).is_err());
    e.certify_translation(-DVec3::Z * 0.02, target).unwrap();
    assert!(
        flat()
            .build(
                h,
                None,
                Some(Plane {
                    normal: DVec3::Z,
                    offset_m: 0.
                })
            )
            .is_err()
    );
}
