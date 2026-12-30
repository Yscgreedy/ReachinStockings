use reachin_core::thickness::{self, Control};
use reachin_core::wetness::{
    DryingKeyframe, DryingTrajectory, MaterialCoord, SurfaceFilm, WETNESS_SCHEMA_VERSION,
    WetnessDriver, WetnessField, WetnessInstanceState, WetnessProvenance, WetnessRegime,
    WetnessSample, WetnessSession,
};
use reachin_core::wetness_mechanics::{
    WetCompressionTable, WetCouponKind, WetFrictionTable, WetMechanicsChannels,
    WetMechanicsSession,
};

fn coord(u: f64, v: f64) -> MaterialCoord {
    MaterialCoord {
        u,
        v,
        mirrored: false,
    }
}

fn damp_sample(artistic_wetness: f64, film_coverage: f64) -> WetnessSample {
    WetnessSample {
        regime: if artistic_wetness == 0.0 && film_coverage > 0.0 {
            WetnessRegime::FilmOnly
        } else if artistic_wetness >= 1.0 {
            WetnessRegime::Saturated
        } else {
            WetnessRegime::LocallyDamp
        },
        artistic_wetness: Some(artistic_wetness),
        moisture_ratio_kg_per_kg: None,
        film: SurfaceFilm {
            coverage: film_coverage,
            thickness_m: None,
        },
        provenance: WetnessProvenance::Synthetic,
    }
}

fn session_with_field(
    field: WetnessField,
    trajectory: Option<DryingTrajectory>,
    enabled: bool,
) -> WetnessSession {
    let driver = if trajectory.is_some() {
        WetnessDriver::PrescribedTrajectory
    } else {
        WetnessDriver::Static
    };
    WetnessSession::new(WetnessInstanceState {
        version: WETNESS_SCHEMA_VERSION,
        enabled,
        instance_id: "test-wearing-238".to_string(),
        driver,
        provenance: WetnessProvenance::Synthetic,
        provenance_note: "synthetic-test-wetness".to_string(),
        field,
        trajectory,
    })
    .expect("valid wetness session")
}

#[test]
fn three_coupons_compression_cycle_and_slip_threshold() {
    let coupons = [
        WetCouponKind::ThinSilk,
        WetCouponKind::PlainCotton,
        WetCouponKind::TerrySole,
    ];
    let c = coord(0.25, 0.5);

    for kind in coupons {
        let wetness = session_with_field(
            WetnessField::Uniform {
                sample: damp_sample(0.6, 0.0),
            },
            None,
            true,
        );
        let mut session = WetMechanicsSession::for_coupon(
            kind,
            [1.1, 1.15],
            WetMechanicsChannels::all(),
            wetness,
        )
        .expect("coupon session");

        let init = session.receipt();
        let friction = WetFrictionTable::for_coupon(kind);
        let (expected_mu_s, expected_mu_k) = friction
            .evaluate(&damp_sample(0.6, 0.0), true)
            .expect("valid friction");

        // Load -> peak -> unload compression cycle.
        let loaded = session
            .step_compression(1.0, c, Control::PressurePa(4000.0))
            .expect("load step");
        assert!(loaded.closure_m > 0.0);
        assert!(loaded.thickness_m < init.thickness_m);
        assert!(loaded.thickness_m >= init.solid_thickness_m);
        assert_eq!(loaded.dry_mass_kg, init.dry_mass_kg);
        assert_eq!(loaded.solid_thickness_m, init.solid_thickness_m);

        let unloaded = session
            .step_compression(2.0, c, Control::PressurePa(0.0))
            .expect("unload step");
        assert!(unloaded.rebound_m > 0.0);
        assert!(unloaded.residual_m >= 0.0);
        assert!(unloaded.compression_net_work_j_m2 > 0.0);
        assert!(unloaded.thickness_m >= init.solid_thickness_m);
        assert_eq!(unloaded.dry_mass_kg, init.dry_mass_kg);

        // Slip onset threshold: 0.999 * mu_s * N sticks, 1.001 * mu_s * N slips.
        let normal_load_n = 20.0;
        let stick = session
            .step_contact_slip(3.0, c, normal_load_n, 0.999 * expected_mu_s * normal_load_n, 0.01)
            .expect("stick step");
        assert!(!stick.slipped_last_step);
        assert_eq!(stick.cumulative_slip_m, 0.0);
        assert_eq!(stick.friction_dissipation_j, 0.0);
        assert!((stick.effective_mu_static - expected_mu_s).abs() <= 1e-12);
        assert!((stick.effective_mu_kinetic - expected_mu_k).abs() <= 1e-12);

        let slip_disp = 0.015;
        let slip = session
            .step_contact_slip(4.0, c, normal_load_n, 1.001 * expected_mu_s * normal_load_n, slip_disp)
            .expect("slip step");
        assert!(slip.slipped_last_step);
        assert!((slip.cumulative_slip_m - slip_disp).abs() <= 1e-12);
        let expected_diss = expected_mu_k * normal_load_n * slip_disp;
        assert!((slip.friction_dissipation_j - expected_diss).abs() <= 1e-12);
        assert!(slip.friction_dissipation_j > 0.0);
    }
}

#[test]
fn dry_vs_wet_drying_preserves_history_and_reset_restores() {
    let c = coord(0.5, 0.5);
    let kind = WetCouponKind::PlainCotton;
    let trajectory = DryingTrajectory {
        keyframes: vec![
            DryingKeyframe {
                time_s: 0.0,
                moisture_scale: 1.0,
                film_scale: 1.0,
            },
            DryingKeyframe {
                time_s: 10.0,
                moisture_scale: 0.5,
                film_scale: 0.25,
            },
            DryingKeyframe {
                time_s: 20.0,
                moisture_scale: 0.0,
                film_scale: 0.0,
            },
        ],
    };

    let mut dry_session = WetMechanicsSession::for_coupon(
        kind,
        [1.0, 1.0],
        WetMechanicsChannels::all(),
        session_with_field(WetnessField::Dry, None, true),
    )
    .expect("dry session");

    let mut wet_session = WetMechanicsSession::for_coupon(
        kind,
        [1.0, 1.0],
        WetMechanicsChannels::all(),
        session_with_field(
            WetnessField::Uniform {
                sample: damp_sample(0.8, 0.0),
            },
            Some(trajectory),
            true,
        ),
    )
    .expect("wet session");

    let init_wet = wet_session.receipt();
    let dry_load = dry_session
        .step_compression(1.0, c, Control::PressurePa(1000.0))
        .expect("dry load");
    let wet_load = wet_session
        .step_compression(1.0, c, Control::PressurePa(1000.0))
        .expect("wet load");

    // Softened wet coupon closes more at the same pressure.
    assert!(wet_load.closure_m > dry_load.closure_m);
    assert!(wet_load.effective_mu_static > dry_load.effective_mu_static);

    let wet_unload = wet_session
        .step_compression(2.0, c, Control::PressurePa(0.0))
        .expect("wet unload");
    let wet_slip = wet_session
        .step_contact_slip(3.0, c, 15.0, 15.0, 0.02)
        .expect("wet slip");

    assert!(wet_unload.residual_m >= 0.0);
    assert!(wet_unload.compression_net_work_j_m2 > 0.0);
    assert!(wet_slip.cumulative_slip_m > 0.0);
    assert!(wet_slip.friction_dissipation_j > 0.0);

    // Advance along prescribed drying trajectory to complete dryness.
    let mid_dry = wet_session.advance_drying(10.0, c).expect("mid drying");
    assert!(mid_dry.history_preserved);
    assert!(mid_dry.effective_mu_static < wet_slip.effective_mu_static);
    assert_eq!(mid_dry.cumulative_slip_m, wet_slip.cumulative_slip_m);
    assert_eq!(mid_dry.residual_m, wet_unload.residual_m);
    assert_eq!(
        mid_dry.compression_net_work_j_m2,
        wet_unload.compression_net_work_j_m2
    );
    assert_eq!(mid_dry.friction_dissipation_j, wet_slip.friction_dissipation_j);

    let full_dry = wet_session.advance_drying(20.0, c).expect("full drying");
    let table = WetFrictionTable::for_coupon(kind);
    assert!(full_dry.history_preserved);
    assert!((full_dry.effective_mu_static - table.dry_mu_static).abs() <= 1e-12);
    assert!((full_dry.effective_mu_kinetic - table.dry_mu_kinetic).abs() <= 1e-12);
    assert_eq!(full_dry.cumulative_slip_m, wet_slip.cumulative_slip_m);
    assert_eq!(full_dry.residual_m, wet_unload.residual_m);
    assert_eq!(
        full_dry.compression_net_work_j_m2,
        wet_unload.compression_net_work_j_m2
    );
    assert_eq!(full_dry.friction_dissipation_j, wet_slip.friction_dissipation_j);
    assert_eq!(full_dry.dry_mass_kg, init_wet.dry_mass_kg);

    // Explicit reset restores pristine initial state.
    let reset = wet_session.reset().expect("reset");
    assert_eq!(reset.time_s, 0.0);
    assert_eq!(reset.cumulative_slip_m, 0.0);
    assert_eq!(reset.residual_m, 0.0);
    assert_eq!(reset.compression_net_work_j_m2, 0.0);
    assert_eq!(reset.friction_dissipation_j, 0.0);
    assert!(!reset.slipped_last_step);
    assert!(!reset.history_preserved);
    assert_eq!(reset.thickness_m, init_wet.thickness_m);
    assert_eq!(reset.dry_mass_kg, init_wet.dry_mass_kg);
}

#[test]
fn zero_coupling_and_dry_aba_parity_with_thickness_session() {
    let kind = WetCouponKind::TerrySole;
    let stretch = [1.2, 1.1];
    let c = coord(0.1, 0.9);
    let steps = [
        Control::PressurePa(1500.0),
        Control::PressurePa(5000.0),
        Control::PressurePa(1000.0),
        Control::PressurePa(0.0),
    ];

    let mut dry_ref = thickness::Session::new(kind.thickness_profile(), stretch).expect("dry ref");
    let mut disabled = WetMechanicsSession::for_coupon(
        kind,
        stretch,
        WetMechanicsChannels::none(),
        session_with_field(
            WetnessField::Uniform {
                sample: damp_sample(1.0, 1.0),
            },
            None,
            true,
        ),
    )
    .expect("disabled session");
    let mut dry_wetness = WetMechanicsSession::for_coupon(
        kind,
        stretch,
        WetMechanicsChannels::all(),
        session_with_field(WetnessField::Dry, None, true),
    )
    .expect("dry wetness session");
    let table = WetFrictionTable::for_coupon(kind);

    for (idx, control) in steps.into_iter().enumerate() {
        let t = (idx + 1) as f64;
        let r_ref = dry_ref.apply(control).expect("ref step");
        let r_dis = disabled.step_compression(t, c, control).expect("disabled step");
        let r_dry = dry_wetness
            .step_compression(t, c, control)
            .expect("dry wetness step");

        for r in [r_dis, r_dry] {
            assert!((r.thickness_m - r_ref.thickness_m).abs() <= 1e-12);
            assert!((r.closure_m - r_ref.closure_m).abs() <= 1e-12);
            assert!((r.residual_m - r_ref.residual_m).abs() <= 1e-12);
            assert!((r.rebound_m - r_ref.rebound_m).abs() <= 1e-12);
            assert!((r.pressure_pa - r_ref.pressure_pa).abs() <= 1e-12);
            assert!((r.compression_net_work_j_m2 - r_ref.work_j_m2).abs() <= 1e-12);
            assert_eq!(r.effective_mu_static, table.dry_mu_static);
            assert_eq!(r.effective_mu_kinetic, table.dry_mu_kinetic);
        }
    }
}

#[test]
fn strict_invariants_and_film_lubrication_independence() {
    let kind = WetCouponKind::ThinSilk;
    let table = WetFrictionTable::for_coupon(kind);
    let film_only = damp_sample(0.0, 0.5);
    let (mu_s, mu_k) = table.evaluate(&film_only, true).expect("film friction");
    let expected_mul = 1.0 + 0.5 * (table.film_lubrication_factor - 1.0);
    assert!((mu_s - table.dry_mu_static * expected_mul).abs() <= 1e-12);
    assert!((mu_k - table.dry_mu_kinetic * expected_mul).abs() <= 1e-12);
    assert!(mu_k <= mu_s && mu_k >= 0.0);

    let mut session = WetMechanicsSession::for_coupon(
        kind,
        [1.0, 1.3],
        WetMechanicsChannels::all(),
        session_with_field(
            WetnessField::Uniform {
                sample: damp_sample(1.0, 0.8),
            },
            None,
            true,
        ),
    )
    .expect("session");
    let init = session.receipt();
    for step in 1..=8 {
        let p = if step <= 4 {
            step as f64 * 500.0
        } else {
            (8 - step) as f64 * 500.0
        };
        let r = session
            .step_compression(step as f64, coord(0.5, 0.5), Control::PressurePa(p))
            .expect("step");
        assert_eq!(r.dry_mass_kg, init.dry_mass_kg);
        assert_eq!(r.solid_thickness_m, init.solid_thickness_m);
        assert!(r.thickness_m >= r.solid_thickness_m);
        assert!(r.compression_net_work_j_m2.is_finite());
        assert!(r.friction_dissipation_j >= 0.0);
    }
}

#[test]
fn step_refinement_converges_smoothly() {
    let run_with_steps = |n: usize| -> (f64, f64) {
        let trajectory = DryingTrajectory {
            keyframes: vec![
                DryingKeyframe {
                    time_s: 0.0,
                    moisture_scale: 1.0,
                    film_scale: 1.0,
                },
                DryingKeyframe {
                    time_s: 10.0,
                    moisture_scale: 0.0,
                    film_scale: 0.0,
                },
            ],
        };
        let mut session = WetMechanicsSession::for_coupon(
            WetCouponKind::PlainCotton,
            [1.0, 1.0],
            WetMechanicsChannels::all(),
            session_with_field(
                WetnessField::Uniform {
                    sample: damp_sample(0.7, 0.0),
                },
                Some(trajectory),
                true,
            ),
        )
        .expect("session");
        let total_disp = 0.04;
        let dt = 10.0 / n as f64;
        let ddisp = total_disp / n as f64;
        for i in 1..=n {
            let t = i as f64 * dt;
            session
                .step_contact_slip(t, coord(0.5, 0.5), 10.0, 20.0, ddisp)
                .expect("slip step");
        }
        let r = session.receipt();
        (r.cumulative_slip_m, r.friction_dissipation_j)
    };

    let (slip_4, diss_4) = run_with_steps(4);
    let (slip_8, diss_8) = run_with_steps(8);
    let (slip_16, diss_16) = run_with_steps(16);
    assert!((slip_4 - 0.04).abs() <= 1e-12);
    assert!((slip_8 - 0.04).abs() <= 1e-12);
    assert!((slip_16 - 0.04).abs() <= 1e-12);

    let err_coarse = (diss_8 - diss_4).abs();
    let err_fine = (diss_16 - diss_8).abs();
    assert!(err_coarse.is_finite() && err_fine.is_finite());
    assert!(err_fine <= err_coarse + 1e-12);
}

#[test]
fn negative_controls_reject_invalid_inputs() {
    let mut bad_mu = WetFrictionTable::for_coupon(WetCouponKind::PlainCotton);
    bad_mu.dry_mu_static = -0.1;
    assert!(bad_mu.validate().is_err());

    let mut bad_order = WetFrictionTable::for_coupon(WetCouponKind::PlainCotton);
    bad_order.dry_mu_kinetic = bad_order.dry_mu_static + 0.1;
    assert!(bad_order.validate().is_err());

    let mut bad_wet_order = WetFrictionTable::for_coupon(WetCouponKind::PlainCotton);
    bad_wet_order.wet_mu_kinetic_delta = 0.5;
    assert!(bad_wet_order.evaluate(&damp_sample(1.0, 0.0), true).is_err());

    let mut bad_film = WetFrictionTable::for_coupon(WetCouponKind::PlainCotton);
    bad_film.film_lubrication_factor = 0.0;
    assert!(bad_film.validate().is_err());

    let mut bad_domain = WetFrictionTable::for_coupon(WetCouponKind::PlainCotton);
    bad_domain.domain_wetness = [0.1, 1.0];
    assert!(bad_domain.validate().is_err());

    let mut bad_soft = WetCompressionTable::for_coupon(WetCouponKind::PlainCotton);
    bad_soft.softening_factor = 0.9;
    assert!(bad_soft.validate().is_err());

    let mut bad_hyst = WetCompressionTable::for_coupon(WetCouponKind::PlainCotton);
    bad_hyst.hysteresis_retention_delta = -0.01;
    assert!(bad_hyst.validate().is_err());

    // Physical moisture without artistic wetness must not auto-convert.
    let physical_only = WetnessSample {
        regime: WetnessRegime::LocallyDamp,
        artistic_wetness: None,
        moisture_ratio_kg_per_kg: Some(0.4),
        film: SurfaceFilm::dry(),
        provenance: WetnessProvenance::Measured,
    };
    let table = WetFrictionTable::for_coupon(WetCouponKind::PlainCotton);
    assert!(table.evaluate(&physical_only, true).is_err());

    // Session runtime guards: negative normal load, NaN/Inf, backwards time.
    let mut session = WetMechanicsSession::for_coupon(
        WetCouponKind::ThinSilk,
        [1.0, 1.0],
        WetMechanicsChannels::all(),
        session_with_field(WetnessField::Dry, None, true),
    )
    .expect("session");
    let c = coord(0.5, 0.5);
    assert!(session.step_contact_slip(1.0, c, -1.0, 0.0, 0.0).is_err());
    assert!(session.step_contact_slip(1.0, c, f64::NAN, 0.0, 0.0).is_err());
    assert!(session.step_contact_slip(1.0, c, 1.0, f64::INFINITY, 0.0).is_err());
    assert!(session.step_contact_slip(1.0, c, 1.0, 0.0, -0.01).is_err());

    session.advance_drying(2.0, c).expect("advance to 2.0");
    assert!(session.advance_drying(1.5, c).is_err());
    assert!(session.step_compression(1.0, c, Control::PressurePa(100.0)).is_err());
}

#[test]
fn cumulative_contact_overflow_rejects_without_advancing_session() {
    let c = coord(0.5, 0.5);
    let make_session = || {
        WetMechanicsSession::for_coupon(
            WetCouponKind::ThinSilk,
            [1.0, 1.0],
            WetMechanicsChannels::all(),
            session_with_field(WetnessField::Dry, None, true),
        )
        .unwrap()
    };

    for (normal, force, displacement, expected_error) in [
        (1.0, 1.0, 1e308, "cumulative_slip_m"),
        (1e154, 1e154, 5e154, "friction_dissipation_j"),
    ] {
        let mut session = make_session();
        let first = session
            .step_contact_slip(1.0, c, normal, force, displacement)
            .unwrap();
        assert_eq!(first.cumulative_slip_m, displacement);
        assert!(first.friction_dissipation_j.is_finite() && first.friction_dissipation_j > 0.0);
        let mut untouched = session.clone();

        let error = session
            .step_contact_slip(2.0, c, normal, force, displacement)
            .unwrap_err();
        assert!(error.contains(expected_error), "{error}");
        assert_eq!(session.receipt(), first);
        // Time 1.5 is admissible only if time 2.0 was not accepted.
        assert_eq!(
            session.step_contact_slip(1.5, c, 1.0, 0.0, 0.0).unwrap(),
            untouched.step_contact_slip(1.5, c, 1.0, 0.0, 0.0).unwrap(),
        );
    }
}

#[test]
fn compression_control_work_is_preserved_across_wetness_replays() {
    let c = coord(0.5, 0.5);
    let mut session = WetMechanicsSession::for_coupon(
        WetCouponKind::ThinSilk,
        [1.0, 1.0],
        WetMechanicsChannels::all(),
        session_with_field(
            WetnessField::Uniform {
                sample: damp_sample(1.0, 0.0),
            },
            Some(DryingTrajectory {
                keyframes: [(0.0, 0.0), (1.0, 1.0), (2.0, 1.0), (3.0, 0.0)]
                    .into_iter()
                    .map(|(time_s, moisture_scale)| DryingKeyframe {
                        time_s,
                        moisture_scale,
                        film_scale: 0.0,
                    })
                    .collect(),
            }),
            true,
        ),
    )
    .unwrap();
    let apply_held_load = |session: &mut WetMechanicsSession, time_s| {
        session
            .step_compression(time_s, c, Control::PressurePa(1000.0))
            .unwrap()
    };
    let dry = apply_held_load(&mut session, 0.0);
    assert!((dry.compression_net_work_j_m2 - 0.015).abs() <= 1e-12);
    let wet = apply_held_load(&mut session, 1.0);
    assert!(wet.closure_m > dry.closure_m);
    assert_eq!(wet.compression_net_work_j_m2, dry.compression_net_work_j_m2);
    let unchanged_wet = apply_held_load(&mut session, 2.0);
    assert_eq!(
        unchanged_wet.compression_net_work_j_m2,
        dry.compression_net_work_j_m2,
    );
    let dried = apply_held_load(&mut session, 3.0);
    assert!((dried.closure_m - dry.closure_m).abs() <= 1e-12);
    assert_eq!(dried.compression_net_work_j_m2, dry.compression_net_work_j_m2);
    assert_eq!(
        apply_held_load(&mut session, 4.0).compression_net_work_j_m2,
        dry.compression_net_work_j_m2,
    );
}

#[test]
fn elastic_loading_work_is_recoverable_not_dissipation() {
    let kind = WetCouponKind::ThinSilk;
    let mut session = WetMechanicsSession::new(
        thickness::ThicknessProfile::coupons(false)[0].clone(),
        [1.0, 1.0],
        WetFrictionTable::for_coupon(kind),
        WetCompressionTable::for_coupon(kind),
        WetMechanicsChannels::all(),
        session_with_field(WetnessField::Dry, None, true),
    )
    .unwrap();
    let c = coord(0.5, 0.5);
    let loaded = session
        .step_compression(1.0, c, Control::PressurePa(1000.0))
        .unwrap();
    assert!(loaded.compression_net_work_j_m2 > 0.0);
    let unloaded = session
        .step_compression(2.0, c, Control::PressurePa(0.0))
        .unwrap();
    assert!(unloaded.compression_net_work_j_m2.abs() <= 1e-12);
    assert_eq!(unloaded.friction_dissipation_j, 0.0);
}

#[test]
fn mechanics_records_dry_profile_instance_and_history_provenance() {
    use reachin_core::fabric::Source;
    use WetnessProvenance::{Derived, Measured, Synthetic};

    let c = coord(0.5, 0.5);
    let kind = WetCouponKind::ThinSilk;
    let mut friction = WetFrictionTable::for_coupon(kind);
    let mut compression = WetCompressionTable::for_coupon(kind);
    // Test labels only; the mock dry profile and table values stay synthetic controls.
    friction.provenance = Measured;
    compression.provenance = Measured;
    let mut state = session_with_field(
        WetnessField::AxialBand {
            v_min: 0.4,
            v_max: 0.6,
            transition_v: 0.0,
            inside: WetnessSample {
                provenance: Measured,
                ..damp_sample(0.5, 0.0)
            },
            outside: WetnessSample {
                provenance: Synthetic,
                ..damp_sample(0.5, 0.0)
            },
        },
        None,
        true,
    )
    .initial_state()
    .clone();

    for (source, instance, expected) in [
        (Source::Nominal, Measured, Synthetic),
        (Source::Measured, Derived, Derived),
        (Source::Measured, Measured, Measured),
    ] {
        let mut profile = kind.thickness_profile();
        profile.source = source;
        state.provenance = instance;
        let mut session = WetMechanicsSession::new(
            profile,
            [1.0, 1.0],
            friction.clone(),
            compression.clone(),
            WetMechanicsChannels::all(),
            WetnessSession::new(state.clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(session.receipt().provenance, expected);
        let first = session.step_contact_slip(1.0, c, 1.0, 1.0, 0.01).unwrap();
        assert_eq!(first.provenance, expected);
        let outside = session
            .step_contact_slip(2.0, coord(0.5, 0.9), 1.0, 1.0, 0.01)
            .unwrap();
        assert_eq!(outside.provenance, Synthetic);
        assert_eq!(session.advance_drying(3.0, c).unwrap().provenance, Synthetic);
        assert_eq!(session.reset().unwrap().provenance, expected);
    }
}

#[test]
fn remapped_unloading_branch_reports_its_own_residual() {
    let kind = WetCouponKind::ThinSilk;
    let mut profile = kind.thickness_profile();
    profile.curve[0].unload = 0.1;
    let mut session = WetMechanicsSession::new(
        profile,
        [1.0, 1.0],
        WetFrictionTable::for_coupon(kind),
        WetCompressionTable::for_coupon(kind),
        WetMechanicsChannels::all(),
        session_with_field(
            WetnessField::Uniform {
                sample: damp_sample(1.0, 0.0),
            },
            Some(DryingTrajectory {
                keyframes: [(0.0, 1.0), (1.0, 1.0), (2.0, 0.0)]
                    .into_iter()
                    .map(|(time_s, moisture_scale)| DryingKeyframe {
                        time_s,
                        moisture_scale,
                        film_scale: 0.0,
                    })
                    .collect(),
            }),
            true,
        ),
    )
    .unwrap();
    let c = coord(0.5, 0.5);
    session
        .step_compression(0.0, c, Control::PressurePa(1000.0))
        .unwrap();
    let wet = session
        .step_compression(1.0, c, Control::PressurePa(0.0))
        .unwrap();
    assert!((wet.residual_m - 6.176470588235294e-6).abs() <= 1e-12);
    assert_eq!(wet.closure_m, wet.residual_m);

    let remapped = session
        .step_compression(2.0, c, Control::PressurePa(0.0))
        .unwrap();
    assert!((remapped.residual_m - 6e-6).abs() <= 1e-12);
    assert_eq!(remapped.closure_m, remapped.residual_m);
    assert_eq!(
        remapped.compression_net_work_j_m2,
        wet.compression_net_work_j_m2,
    );
    let repeated = session
        .step_compression(3.0, c, Control::PressurePa(0.0))
        .unwrap();
    assert_eq!(repeated.residual_m, remapped.residual_m);
    assert_eq!(repeated.closure_m, remapped.closure_m);
    assert_eq!(
        repeated.compression_net_work_j_m2,
        remapped.compression_net_work_j_m2,
    );
}
