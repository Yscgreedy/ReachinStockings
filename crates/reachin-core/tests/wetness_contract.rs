use reachin_core::wetness::{
    DryingKeyframe, DryingTrajectory, MaterialCoord, SurfaceFilm, WETNESS_SCHEMA_VERSION,
    WetnessDriver, WetnessField, WetnessInstanceState, WetnessProvenance, WetnessRegime,
    WetnessSample, WetnessSession, WrapMode,
};

fn approx_eq(a: f64, b: f64, tol: f64) {
    assert!(
        (a - b).abs() <= tol,
        "expected {a} ≈ {b} (diff = {}, tol = {tol})",
        (a - b).abs()
    );
}

fn coord(u: f64, v: f64) -> MaterialCoord {
    MaterialCoord {
        u,
        v,
        mirrored: false,
    }
}

fn sample_damp(artistic: f64, moisture: Option<f64>, coverage: f64, thickness: Option<f64>) -> WetnessSample {
    WetnessSample {
        regime: WetnessRegime::LocallyDamp,
        artistic_wetness: Some(artistic),
        moisture_ratio_kg_per_kg: moisture,
        film: SurfaceFilm {
            coverage,
            thickness_m: thickness,
        },
        provenance: WetnessProvenance::Measured,
    }
}

fn base_state(field: WetnessField, trajectory: Option<DryingTrajectory>) -> WetnessInstanceState {
    WetnessInstanceState {
        version: WETNESS_SCHEMA_VERSION,
        enabled: true,
        instance_id: "inst-left-01".to_string(),
        driver: if trajectory.is_some() {
            WetnessDriver::PrescribedTrajectory
        } else {
            WetnessDriver::Static
        },
        provenance: WetnessProvenance::Synthetic,
        provenance_note: "contract test".to_string(),
        field,
        trajectory,
    }
}

#[test]
fn dry_axial_spot_saturated_film_only_and_session_reset() {
    // Dry field
    let dry_field = WetnessField::Dry;
    assert_eq!(dry_field.sample(coord(0.3, 0.7)).unwrap(), WetnessSample::dry());
    assert!(WetnessSample::dry().is_dry());

    // Saturated uniform
    let saturated = WetnessSample {
        regime: WetnessRegime::Saturated,
        artistic_wetness: Some(1.0),
        moisture_ratio_kg_per_kg: Some(1.4),
        film: SurfaceFilm {
            coverage: 1.0,
            thickness_m: Some(2.5e-5),
        },
        provenance: WetnessProvenance::Measured,
    };
    let sat_field = WetnessField::Uniform { sample: saturated };
    assert_eq!(sat_field.sample(coord(0.5, 0.5)).unwrap(), saturated);

    // Film-only
    let film_only = WetnessSample {
        regime: WetnessRegime::FilmOnly,
        artistic_wetness: Some(0.0),
        moisture_ratio_kg_per_kg: None,
        film: SurfaceFilm {
            coverage: 0.8,
            thickness_m: Some(1.0e-5),
        },
        provenance: WetnessProvenance::Derived,
    };
    let film_field = WetnessField::Uniform { sample: film_only };
    let film_eval = film_field.sample(coord(0.2, 0.4)).unwrap();
    assert_eq!(film_eval.regime, WetnessRegime::FilmOnly);
    assert_eq!(film_eval.moisture_ratio_kg_per_kg, None);

    // Axial band
    let band = WetnessField::AxialBand {
        v_min: 0.25,
        v_max: 0.55,
        transition_v: 0.1,
        inside: saturated,
        outside: WetnessSample::dry(),
    };
    assert_eq!(band.sample(coord(0.1, 0.4)).unwrap(), saturated);
    assert_eq!(band.sample(coord(0.1, 0.05)).unwrap(), WetnessSample::dry());
    let mid = band.sample(coord(0.1, 0.2)).unwrap();
    assert_eq!(mid.regime, WetnessRegime::LocallyDamp);
    assert_eq!(mid.provenance, WetnessProvenance::Synthetic); // conservative merge
    assert_eq!(mid.moisture_ratio_kg_per_kg, None); // outside has None
    assert_eq!(mid.film.thickness_m, None); // outside has None
    approx_eq(mid.artistic_wetness.unwrap(), 0.5, 1e-9);
    approx_eq(mid.film.coverage, 0.5, 1e-9);

    // Local spot
    let spot = WetnessField::LocalSpot {
        center_u: 0.5,
        center_v: 0.5,
        radius_u: 0.1,
        radius_v: 0.1,
        falloff: 0.5,
        inside: sample_damp(0.9, Some(0.8), 0.6, Some(1.5e-5)),
        outside: WetnessSample::dry(),
    };
    assert_eq!(spot.sample(coord(0.5, 0.5)).unwrap().artistic_wetness, Some(0.9));
    assert_eq!(spot.sample(coord(0.9, 0.9)).unwrap(), WetnessSample::dry());

    // Prescribed drying trajectory + session reset round-trip
    let traj = DryingTrajectory {
        keyframes: vec![
            DryingKeyframe {
                time_s: 0.0,
                moisture_scale: 1.0,
                film_scale: 1.0,
            },
            DryingKeyframe {
                time_s: 10.0,
                moisture_scale: 0.5,
                film_scale: 0.2,
            },
            DryingKeyframe {
                time_s: 20.0,
                moisture_scale: 0.0,
                film_scale: 0.0,
            },
        ],
    };
    let mut session = WetnessSession::new(base_state(sat_field.clone(), Some(traj))).unwrap();
    let instance_saturated = WetnessSample {
        provenance: WetnessProvenance::Synthetic,
        ..saturated
    };
    assert_eq!(session.current_time_s(), 0.0);
    assert_eq!(session.step_count(), 0);
    assert_eq!(session.sample(coord(0.5, 0.5)).unwrap(), instance_saturated);

    session.advance_to(10.0).unwrap();
    assert_eq!(session.current_time_s(), 10.0);
    assert_eq!(session.step_count(), 1);
    let mid_dry = session.sample(coord(0.5, 0.5)).unwrap();
    assert_eq!(mid_dry.regime, WetnessRegime::Drying);
    approx_eq(mid_dry.artistic_wetness.unwrap(), 0.5, 1e-12);
    approx_eq(mid_dry.moisture_ratio_kg_per_kg.unwrap(), 0.7, 1e-12);
    approx_eq(mid_dry.film.coverage, 0.2, 1e-12);
    approx_eq(mid_dry.film.thickness_m.unwrap(), 0.5e-5, 1e-12);

    // Apply external field
    session.apply_external_field(15.0, WetnessField::Dry).unwrap();
    assert_eq!(session.step_count(), 2);
    assert_eq!(session.current_field(), &WetnessField::Dry);
    assert!(session.sample(coord(0.5, 0.5)).unwrap().is_dry());

    // Deterministic reset
    session.reset();
    assert_eq!(session.current_time_s(), 0.0);
    assert_eq!(session.step_count(), 0);
    assert_eq!(session.current_field(), &sat_field);
    assert_eq!(session.sample(coord(0.5, 0.5)).unwrap(), instance_saturated);
}

#[test]
fn serde_round_trip_deny_unknown_fields_and_optional_disabled() {
    let state = base_state(
        WetnessField::AxialBand {
            v_min: 0.2,
            v_max: 0.6,
            transition_v: 0.05,
            inside: sample_damp(0.75, Some(0.42), 0.3, None),
            outside: WetnessSample::dry(),
        },
        Some(DryingTrajectory {
            keyframes: vec![
                DryingKeyframe {
                    time_s: 0.0,
                    moisture_scale: 1.0,
                    film_scale: 1.0,
                },
                DryingKeyframe {
                    time_s: 5.0,
                    moisture_scale: 0.0,
                    film_scale: 0.0,
                },
            ],
        }),
    );

    let json = serde_json::to_string_pretty(&state).unwrap();
    let decoded: WetnessInstanceState = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, state);

    // deny_unknown_fields check
    let mut obj: serde_json::Value = serde_json::from_str(&json).unwrap();
    obj["unexpected_field"] = serde_json::json!(true);
    let err = serde_json::from_value::<WetnessInstanceState>(obj).unwrap_err();
    assert!(err.to_string().contains("unknown field"));

    // Missing optional state returns exact WetnessSample::dry()
    assert_eq!(
        WetnessInstanceState::eval_optional(None, coord(0.5, 0.5), 1.0).unwrap(),
        WetnessSample::dry()
    );

    // Disabled state returns exact WetnessSample::dry()
    let mut disabled = state.clone();
    disabled.enabled = false;
    assert_eq!(
        WetnessInstanceState::eval_optional(Some(&disabled), coord(0.5, 0.4), 0.0).unwrap(),
        WetnessSample::dry()
    );
}

#[test]
fn periodic_seam_continuity_mirroring_and_pose_invariance() {
    let spot = WetnessField::LocalSpot {
        center_u: 0.0,
        center_v: 0.5,
        radius_u: 0.15,
        radius_v: 0.15,
        falloff: 0.5,
        inside: sample_damp(0.8, Some(0.5), 0.4, Some(1.0e-5)),
        outside: WetnessSample::dry(),
    };

    // Periodic seam continuity at u = 0.0 vs 1.0 and -0.05 vs 0.95
    let s0 = spot.sample(coord(0.0, 0.5)).unwrap();
    let s1 = spot.sample(coord(1.0, 0.5)).unwrap();
    assert_eq!(s0, s1);

    let sn = spot.sample(coord(-0.05, 0.5)).unwrap();
    let sp = spot.sample(coord(0.95, 0.5)).unwrap();
    assert_eq!(sn, sp);

    // Mirroring maps u -> 1.0 - u before wrap/clamp
    let grid = WetnessField::Grid {
        width: 2,
        height: 1,
        wrap_u: WrapMode::Clamped,
        wrap_v: WrapMode::Clamped,
        cells: vec![
            sample_damp(0.2, Some(0.1), 0.0, None),
            sample_damp(0.8, Some(0.9), 0.0, None),
        ],
    };
    let unmirrored = grid
        .sample(MaterialCoord {
            u: 0.25,
            v: 0.5,
            mirrored: false,
        })
        .unwrap();
    let mirrored = grid
        .sample(MaterialCoord {
            u: 0.75,
            v: 0.5,
            mirrored: true,
        })
        .unwrap();
    assert_eq!(unmirrored, mirrored);

    // Pose/stretch invariance: repeated queries with same material coord produce identical results
    assert_eq!(spot.sample(coord(0.07, 0.5)).unwrap(), spot.sample(coord(0.07, 0.5)).unwrap());
}

#[test]
fn strict_quantity_separation_and_none_preservation() {
    // Artistic wetness does NOT populate moisture_ratio_kg_per_kg
    let artistic_only = WetnessSample {
        regime: WetnessRegime::LocallyDamp,
        artistic_wetness: Some(0.6),
        moisture_ratio_kg_per_kg: None,
        film: SurfaceFilm {
            coverage: 0.2,
            thickness_m: None,
        },
        provenance: WetnessProvenance::Synthetic,
    };
    // Moisture ratio does NOT populate artistic_wetness
    let physical_only = WetnessSample {
        regime: WetnessRegime::LocallyDamp,
        artistic_wetness: None,
        moisture_ratio_kg_per_kg: Some(0.55),
        film: SurfaceFilm {
            coverage: 0.4,
            thickness_m: Some(1.2e-5),
        },
        provenance: WetnessProvenance::Measured,
    };

    let grid = WetnessField::Grid {
        width: 2,
        height: 1,
        wrap_u: WrapMode::Clamped,
        wrap_v: WrapMode::Clamped,
        cells: vec![artistic_only, physical_only],
    };
    let blended = grid.sample(coord(0.5, 0.5)).unwrap();
    assert_eq!(blended.artistic_wetness, None);
    assert_eq!(blended.moisture_ratio_kg_per_kg, None);
    assert_eq!(blended.film.thickness_m, None);
    approx_eq(blended.film.coverage, 0.3, 1e-12);
    assert_eq!(blended.provenance, WetnessProvenance::Synthetic);

    // Drying preserves thickness_m: None and moisture_ratio_kg_per_kg: None
    let traj = DryingTrajectory {
        keyframes: vec![
            DryingKeyframe {
                time_s: 0.0,
                moisture_scale: 1.0,
                film_scale: 1.0,
            },
            DryingKeyframe {
                time_s: 4.0,
                moisture_scale: 0.5,
                film_scale: 0.5,
            },
        ],
    };
    let state = base_state(WetnessField::Uniform { sample: artistic_only }, Some(traj));
    let dried = WetnessInstanceState::eval_optional(Some(&state), coord(0.2, 0.2), 4.0).unwrap();
    assert_eq!(dried.moisture_ratio_kg_per_kg, None);
    assert_eq!(dried.film.thickness_m, None);
    approx_eq(dried.artistic_wetness.unwrap(), 0.3, 1e-12);
    approx_eq(dried.film.coverage, 0.1, 1e-12);
}

#[test]
fn negative_controls_return_errors() {
    // NaN / Inf / negative / > 1.0 on WetnessSample
    let mut s = WetnessSample::dry();
    s.artistic_wetness = Some(f64::NAN);
    assert!(s.validate().is_err());

    s.artistic_wetness = Some(f64::INFINITY);
    assert!(s.validate().is_err());

    s.artistic_wetness = Some(1.01);
    assert!(s.validate().is_err());

    s.artistic_wetness = Some(0.5);
    s.moisture_ratio_kg_per_kg = Some(-0.1);
    assert!(s.validate().is_err());

    s.moisture_ratio_kg_per_kg = Some(0.2);
    s.film.coverage = 1.5;
    assert!(s.validate().is_err());

    s.film.coverage = 0.5;
    s.film.thickness_m = Some(-1e-6);
    assert!(s.validate().is_err());

    // Non-finite MaterialCoord
    let dry_field = WetnessField::Dry;
    let (fallback, err) = dry_field.sample_or_dry(coord(f64::NAN, 0.5));
    assert_eq!(fallback, WetnessSample::dry());
    assert!(err.is_some());

    // Empty / mismatched Grid cells
    assert!(
        WetnessField::Grid {
            width: 0,
            height: 1,
            wrap_u: WrapMode::Clamped,
            wrap_v: WrapMode::Clamped,
            cells: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        WetnessField::Grid {
            width: 2,
            height: 2,
            wrap_u: WrapMode::Clamped,
            wrap_v: WrapMode::Clamped,
            cells: vec![WetnessSample::dry()],
        }
        .validate()
        .is_err()
    );

    // Non-monotonic trajectory keyframes
    assert!(
        DryingTrajectory {
            keyframes: vec![
                DryingKeyframe {
                    time_s: 2.0,
                    moisture_scale: 1.0,
                    film_scale: 1.0,
                },
                DryingKeyframe {
                    time_s: 2.0,
                    moisture_scale: 0.5,
                    film_scale: 0.5,
                },
            ],
        }
        .validate()
        .is_err()
    );

    // Backwards time in WetnessSession::advance_to
    let mut session = WetnessSession::new(base_state(WetnessField::Dry, None)).unwrap();
    session.advance_to(5.0).unwrap();
    assert!(session.advance_to(4.9).is_err());
    assert!(session.advance_to(f64::NAN).is_err());

    // Empty instance_id
    let mut bad_state = base_state(WetnessField::Dry, None);
    bad_state.instance_id = "   ".to_string();
    assert!(bad_state.validate().is_err());

    // Wrong schema version
    let mut bad_ver = base_state(WetnessField::Dry, None);
    bad_ver.version = WETNESS_SCHEMA_VERSION + 1;
    assert!(bad_ver.validate().is_err());

    // Empty ExternalHost driver_id
    let mut bad_driver = base_state(WetnessField::Dry, None);
    bad_driver.driver = WetnessDriver::ExternalHost {
        driver_id: "".to_string(),
    };
    assert!(bad_driver.validate().is_err());
}

#[test]
fn instance_provenance_is_combined_with_field_provenance() {
    use WetnessProvenance::{Derived, Measured, Synthetic};

    // Labels below are controlled inputs, not real measurements.
    for (instance, field, expected) in [
        (Synthetic, Measured, Synthetic),
        (Measured, Synthetic, Synthetic),
        (Derived, Measured, Derived),
        (Measured, Derived, Derived),
        (Measured, Measured, Measured),
    ] {
        let mut state = base_state(
            WetnessField::Uniform {
                sample: WetnessSample {
                    provenance: field,
                    ..sample_damp(0.5, None, 0.2, None)
                },
            },
            None,
        );
        state.provenance = instance;
        let c = coord(0.5, 0.5);
        let optional = WetnessInstanceState::eval_optional(Some(&state), c, 0.0).unwrap();
        let mut session = WetnessSession::new(state).unwrap();
        assert_eq!(optional.provenance, expected);
        assert_eq!(optional, session.sample(c).unwrap());

        session.apply_external_field(1.0, WetnessField::Dry).unwrap();
        assert_eq!(session.sample(c).unwrap(), WetnessSample::dry());
        session.reset();
        assert_eq!(session.sample(c).unwrap(), optional);
    }
}

#[test]
fn extreme_finite_grid_quantities_remain_convex_and_known() {
    let max = f64::MAX;
    let max_sample = WetnessSample {
        regime: WetnessRegime::Saturated,
        artistic_wetness: None,
        moisture_ratio_kg_per_kg: Some(max),
        film: SurfaceFilm {
            coverage: 1.0,
            thickness_m: Some(max),
        },
        provenance: WetnessProvenance::Synthetic,
    };
    let grid = |cells| WetnessField::Grid {
        width: 2,
        height: 2,
        wrap_u: WrapMode::Periodic,
        wrap_v: WrapMode::Clamped,
        cells,
    };
    // The old four-term sum overflowed here despite every input being finite.
    let c = coord(0.005, 0.18);
    let constant = grid(vec![max_sample; 4]);
    let sample = constant.sample(c).unwrap();
    sample.validate().unwrap();
    assert_eq!(sample.moisture_ratio_kg_per_kg, Some(max));
    assert_eq!(sample.film.thickness_m, Some(max));

    let next_down = f64::from_bits(max.to_bits() - 1);
    let mixed = grid(vec![
        max_sample,
        WetnessSample {
            moisture_ratio_kg_per_kg: Some(next_down),
            film: SurfaceFilm {
                thickness_m: Some(next_down),
                ..max_sample.film
            },
            ..max_sample
        },
        max_sample,
        max_sample,
    ]);
    let sample = mixed.sample(c).unwrap();
    sample.validate().unwrap();
    for value in [sample.moisture_ratio_kg_per_kg, sample.film.thickness_m] {
        assert!((next_down..=max).contains(&value.unwrap()));
    }

    let unknown = grid(vec![
        max_sample,
        WetnessSample {
            moisture_ratio_kg_per_kg: None,
            ..max_sample
        },
        WetnessSample {
            film: SurfaceFilm {
                thickness_m: None,
                ..max_sample.film
            },
            ..max_sample
        },
        max_sample,
    ]);
    let sample = unknown.sample(c).unwrap();
    assert_eq!(sample.moisture_ratio_kg_per_kg, None);
    assert_eq!(sample.film.thickness_m, None);
    assert_eq!(unknown.sample(coord(0.0, 0.0)).unwrap(), max_sample);
}
