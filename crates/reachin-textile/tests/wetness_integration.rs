//! End-to-end CPU wetness chain integration test (#184).
//!
//! Exercises the shared contract across:
//! - `#234` `reachin_core::wetness` (`WetnessSession`, fields, trajectory, reset)
//! - `#235` `reachin_textile::optics::wetness` (`evaluate_wet_optics`)
//! - `#238` `reachin_core::wetness_mechanics` (`WetMechanicsSession`)
//!
//! All data in this suite are explicitly marked `WetnessProvenance::Synthetic`
//! and never claim measured calibration (`#19`).

use reachin_core::thickness::Control;
use reachin_core::wetness::{
    DryingKeyframe, DryingTrajectory, MaterialCoord, SurfaceFilm, WETNESS_SCHEMA_VERSION,
    WetnessDriver, WetnessField, WetnessInstanceState, WetnessProvenance, WetnessRegime,
    WetnessSample, WetnessSession,
};
use reachin_core::wetness_mechanics::{
    WetCouponKind, WetMechanicsChannels, WetMechanicsReceipt, WetMechanicsSession,
};
use reachin_textile::optics::wetness::{
    CapabilityStatus, DryCouponOptics, WetOpticalResponse, WetOpticsChannels,
    WetOpticsResponseTable, evaluate_wet_optics,
};

struct CouponCase {
    name: &'static str,
    dry_optics: DryCouponOptics,
    mech_kind: WetCouponKind,
}

fn coupon_cases() -> [CouponCase; 3] {
    [
        CouponCase {
            name: "thin_silk_20d",
            dry_optics: DryCouponOptics::thin_silk_20d(),
            mech_kind: WetCouponKind::ThinSilk,
        },
        CouponCase {
            name: "plain_cotton",
            dry_optics: DryCouponOptics::plain_cotton(),
            mech_kind: WetCouponKind::PlainCotton,
        },
        CouponCase {
            name: "terry_sole",
            dry_optics: DryCouponOptics::terry_sole(),
            mech_kind: WetCouponKind::TerrySole,
        },
    ]
}

fn seam_local_spot_state(instance_id: &str) -> WetnessInstanceState {
    let saturated = WetnessSample {
        regime: WetnessRegime::Saturated,
        artistic_wetness: Some(1.0),
        moisture_ratio_kg_per_kg: None,
        film: SurfaceFilm {
            coverage: 1.0,
            thickness_m: None,
        },
        provenance: WetnessProvenance::Synthetic,
    };

    WetnessInstanceState {
        version: WETNESS_SCHEMA_VERSION,
        enabled: true,
        instance_id: instance_id.to_string(),
        driver: WetnessDriver::PrescribedTrajectory,
        provenance: WetnessProvenance::Synthetic,
        provenance_note: "synthetic-184-integration-fixture".to_string(),
        // Placed near u = 0.0 / 1.0 so periodic seam pairs sit inside the wet falloff.
        field: WetnessField::LocalSpot {
            center_u: 0.02,
            center_v: 0.50,
            radius_u: 0.14,
            radius_v: 0.18,
            falloff: 0.20,
            inside: saturated,
            outside: WetnessSample::dry(),
        },
        // dry (0s) -> local wet spot (10s) -> saturated (20s) -> drying (40s, 60s)
        trajectory: Some(DryingTrajectory {
            keyframes: vec![
                DryingKeyframe {
                    time_s: 0.0,
                    moisture_scale: 0.0,
                    film_scale: 0.0,
                },
                DryingKeyframe {
                    time_s: 10.0,
                    moisture_scale: 0.65,
                    film_scale: 0.50,
                },
                DryingKeyframe {
                    time_s: 20.0,
                    moisture_scale: 1.0,
                    film_scale: 1.0,
                },
                DryingKeyframe {
                    time_s: 40.0,
                    moisture_scale: 0.55,
                    film_scale: 0.30,
                },
                DryingKeyframe {
                    time_s: 60.0,
                    moisture_scale: 0.15,
                    film_scale: 0.05,
                },
            ],
        }),
    }
}

fn assert_sample_close(a: &WetnessSample, b: &WetnessSample, tol: f64, label: &str) {
    assert_eq!(a.regime, b.regime, "{label}: regime mismatch");
    assert_eq!(a.provenance, b.provenance, "{label}: provenance mismatch");
    assert_eq!(
        a.moisture_ratio_kg_per_kg, b.moisture_ratio_kg_per_kg,
        "{label}: moisture_ratio_kg_per_kg mismatch"
    );
    assert_eq!(
        a.film.thickness_m, b.film.thickness_m,
        "{label}: film.thickness_m mismatch"
    );
    let aw = a.artistic_wetness.expect("artistic_wetness present");
    let bw = b.artistic_wetness.expect("artistic_wetness present");
    assert!(
        (aw - bw).abs() <= tol,
        "{label}: artistic_wetness {aw} vs {bw}"
    );
    assert!(
        (a.film.coverage - b.film.coverage).abs() <= tol,
        "{label}: film.coverage {} vs {}",
        a.film.coverage,
        b.film.coverage
    );
}

fn assert_optical_budget_conserved(resp: &WetOpticalResponse, label: &str) {
    assert_eq!(
        resp.capability,
        CapabilityStatus::Supported,
        "{label}: unexpected unsupported capability"
    );
    assert_eq!(
        resp.provenance,
        WetnessProvenance::Synthetic,
        "{label}: optical provenance must stay Synthetic"
    );
    assert_ne!(
        resp.provenance,
        WetnessProvenance::Measured,
        "{label}: optical provenance must never claim Measured"
    );
    assert!(
        resp.effective_roughness.is_finite()
            && (0.0..=1.0).contains(&resp.effective_roughness),
        "{label}: invalid effective_roughness {}",
        resp.effective_roughness
    );

    let b = &resp.budget;
    let terms = [
        ("hole_direct", b.hole_direct),
        ("hole_through_film", b.hole_through_film),
        ("yarn_through", b.yarn_through),
        ("surface_film_reflected", b.surface_film_reflected),
        ("yarn_reflected", b.yarn_reflected),
        ("fuzz_reflected", b.fuzz_reflected),
        ("residual", b.residual),
    ];
    for (name, rgb) in terms {
        for (c, v) in rgb.into_iter().enumerate() {
            assert!(
                v.is_finite() && v >= 0.0,
                "{label}: {name}[{c}] must be finite and >= 0.0, got {v}"
            );
        }
    }
    for c in 0..3 {
        let sum = b.channel_sum(c);
        assert!(
            (sum - 1.0).abs() <= 1e-6,
            "{label}: channel_sum({c}) = {sum} violates conservation tolerance 1e-6"
        );
    }
}

fn assert_optics_close(a: &WetOpticalResponse, b: &WetOpticalResponse, tol: f64, label: &str) {
    assert_eq!(a.provenance, b.provenance, "{label}: provenance mismatch");
    assert!(
        (a.effective_roughness - b.effective_roughness).abs() <= tol,
        "{label}: effective_roughness {} vs {}",
        a.effective_roughness,
        b.effective_roughness
    );
    let pairs = [
        ("hole_direct", a.budget.hole_direct, b.budget.hole_direct),
        (
            "hole_through_film",
            a.budget.hole_through_film,
            b.budget.hole_through_film,
        ),
        ("yarn_through", a.budget.yarn_through, b.budget.yarn_through),
        (
            "surface_film_reflected",
            a.budget.surface_film_reflected,
            b.budget.surface_film_reflected,
        ),
        (
            "yarn_reflected",
            a.budget.yarn_reflected,
            b.budget.yarn_reflected,
        ),
        (
            "fuzz_reflected",
            a.budget.fuzz_reflected,
            b.budget.fuzz_reflected,
        ),
        ("residual", a.budget.residual, b.budget.residual),
    ];
    for (name, ar, br) in pairs {
        for c in 0..3 {
            assert!(
                (ar[c] - br[c]).abs() <= tol,
                "{label}: {name}[{c}] {} vs {}",
                ar[c],
                br[c]
            );
        }
    }
}

fn assert_mechanics_invariants(
    receipt: &WetMechanicsReceipt,
    expected_dry_mass_kg: f64,
    label: &str,
) {
    assert_eq!(
        receipt.provenance,
        WetnessProvenance::Synthetic,
        "{label}: mechanics provenance must stay Synthetic"
    );
    assert_ne!(
        receipt.provenance,
        WetnessProvenance::Measured,
        "{label}: mechanics provenance must never claim Measured"
    );
    assert!(
        (receipt.dry_mass_kg - expected_dry_mass_kg).abs() == 0.0,
        "{label}: dry_mass_kg drifted from {expected_dry_mass_kg} to {}",
        receipt.dry_mass_kg
    );
    assert!(
        receipt.thickness_m >= receipt.solid_thickness_m,
        "{label}: thickness_m ({}) < solid_thickness_m ({})",
        receipt.thickness_m,
        receipt.solid_thickness_m
    );
    assert!(
        receipt.compression_dissipation_j_m2.is_finite()
            && receipt.compression_dissipation_j_m2 >= 0.0,
        "{label}: negative/non-finite compression_dissipation_j_m2 {}",
        receipt.compression_dissipation_j_m2
    );
    assert!(
        receipt.friction_dissipation_j.is_finite() && receipt.friction_dissipation_j >= 0.0,
        "{label}: negative/non-finite friction_dissipation_j {}",
        receipt.friction_dissipation_j
    );
    assert!(
        receipt.effective_mu_kinetic >= 0.0
            && receipt.effective_mu_static >= receipt.effective_mu_kinetic,
        "{label}: invalid friction order mu_s={}, mu_k={}",
        receipt.effective_mu_static,
        receipt.effective_mu_kinetic
    );
}

#[test]
fn end_to_end_coupon_lifecycle_optics_and_mechanics() {
    let table = WetOpticsResponseTable::synthetic_v1();
    let channels_opt = WetOpticsChannels::all();
    let channels_mech = WetMechanicsChannels::all();
    let spot_coord = MaterialCoord {
        u: 0.0,
        v: 0.50,
        mirrored: false,
    };
    let dry_far_coord = MaterialCoord {
        u: 0.50,
        v: 0.50,
        mirrored: false,
    };
    let stretch = [1.10, 1.15];
    let ndotv = 0.72;
    let backing = Some([0.62, 0.48, 0.40]);

    for case in coupon_cases() {
        let mut session = WetnessSession::new(seam_local_spot_state(case.name)).expect("session");
        let mut mech = WetMechanicsSession::for_coupon(
            case.mech_kind,
            stretch,
            channels_mech,
            session.clone(),
        )
        .expect("mechanics session");

        let baseline_receipt = mech.receipt();
        let dry_mass_kg = baseline_receipt.dry_mass_kg;
        let dry_optics = evaluate_wet_optics(
            &case.dry_optics,
            &WetnessSample::dry(),
            &table,
            channels_opt,
            ndotv,
            backing,
        )
        .expect("dry baseline optics");
        assert_optical_budget_conserved(&dry_optics, &format!("{}/dry_baseline", case.name));

        // Phase 0: t = 0.0 (Dry)
        let s0 = session.sample(spot_coord).expect("sample t=0");
        assert!(s0.is_dry(), "{}: t=0 must be dry", case.name);
        assert_eq!(s0.regime, WetnessRegime::Dry);
        let o0 = evaluate_wet_optics(&case.dry_optics, &s0, &table, channels_opt, ndotv, backing)
            .expect("optics t=0");
        assert_optical_budget_conserved(&o0, &format!("{}/t0", case.name));
        assert_optics_close(&o0, &dry_optics, 1e-12, &format!("{}/t0_vs_dry", case.name));
        let r0 = mech
            .step_compression(0.0, spot_coord, Control::PressurePa(0.0))
            .expect("mech t=0");
        assert_mechanics_invariants(&r0, dry_mass_kg, &format!("{}/t0", case.name));

        // Phase 1: t = 10.0 (Local wet spot inside; far region remains dry)
        session.advance_to(10.0).expect("advance 10s");
        let s1_spot = session.sample(spot_coord).expect("sample spot t=10");
        let s1_far = session.sample(dry_far_coord).expect("sample far t=10");
        assert!(!s1_spot.is_dry(), "{}: spot must be wet at t=10", case.name);
        assert!(s1_far.is_dry(), "{}: far coord must remain dry at t=10", case.name);
        let o1 = evaluate_wet_optics(
            &case.dry_optics,
            &s1_spot,
            &table,
            channels_opt,
            ndotv,
            backing,
        )
        .expect("optics t=10");
        assert_optical_budget_conserved(&o1, &format!("{}/t10", case.name));
        let r1 = mech
            .step_compression(10.0, spot_coord, Control::PressurePa(3_000.0))
            .expect("mech t=10");
        assert_mechanics_invariants(&r1, dry_mass_kg, &format!("{}/t10", case.name));

        // Phase 2: t = 20.0 (Saturated + slip event generating dissipation)
        session.advance_to(20.0).expect("advance 20s");
        let s2 = session.sample(spot_coord).expect("sample t=20");
        assert_eq!(s2.regime, WetnessRegime::Saturated);
        assert_eq!(s2.artistic_wetness, Some(1.0));
        assert_eq!(s2.film.coverage, 1.0);
        assert_eq!(s2.moisture_ratio_kg_per_kg, None);
        assert_eq!(s2.film.thickness_m, None);
        let o2 = evaluate_wet_optics(&case.dry_optics, &s2, &table, channels_opt, ndotv, backing)
            .expect("optics t=20");
        assert_optical_budget_conserved(&o2, &format!("{}/t20", case.name));
        let r2_comp = mech
            .step_compression(20.0, spot_coord, Control::PressurePa(5_500.0))
            .expect("mech comp t=20");
        assert_mechanics_invariants(&r2_comp, dry_mass_kg, &format!("{}/t20_comp", case.name));
        let r2_slip = mech
            .step_contact_slip(20.0, spot_coord, 10.0, 20.0, 0.01)
            .expect("mech slip t=20");
        assert!(r2_slip.slipped_last_step, "{}: expected slip at t=20", case.name);
        assert!(
            r2_slip.friction_dissipation_j > 0.0,
            "{}: expected positive friction dissipation",
            case.name
        );
        assert_mechanics_invariants(&r2_slip, dry_mass_kg, &format!("{}/t20_slip", case.name));

        // Phase 3: t = 40.0 & 60.0 (Prescribed drying; mechanical history preserved)
        let mut prev_comp_diss = r2_slip.compression_dissipation_j_m2;
        let prev_slip = r2_slip.cumulative_slip_m;
        let prev_fric_diss = r2_slip.friction_dissipation_j;
        let prev_residual = r2_slip.residual_m;

        for (idx, t_dry) in [40.0, 60.0].into_iter().enumerate() {
            session.advance_to(t_dry).expect("advance drying");
            let sd = session.sample(spot_coord).expect("sample drying");
            assert_eq!(sd.regime, WetnessRegime::Drying);
            let od = evaluate_wet_optics(
                &case.dry_optics,
                &sd,
                &table,
                channels_opt,
                ndotv,
                backing,
            )
            .expect("optics drying");
            assert_optical_budget_conserved(&od, &format!("{}/t{t_dry}", case.name));

            let rd = mech
                .advance_drying(t_dry, spot_coord)
                .expect("mech advance_drying");
            assert!(rd.history_preserved, "{}: history_preserved flag", case.name);
            assert_eq!(
                rd.cumulative_slip_m, prev_slip,
                "{}: slip history lost at t={t_dry}",
                case.name
            );
            assert_eq!(
                rd.friction_dissipation_j, prev_fric_diss,
                "{}: friction dissipation lost at t={t_dry}",
                case.name
            );
            assert!(
                rd.residual_m >= prev_residual,
                "{}: residual history dropped at t={t_dry}",
                case.name
            );
            assert!(
                rd.compression_dissipation_j_m2 >= prev_comp_diss,
                "{}: compression dissipation dropped at step {idx}",
                case.name
            );
            prev_comp_diss = rd.compression_dissipation_j_m2;
            assert_mechanics_invariants(&rd, dry_mass_kg, &format!("{}/t{t_dry}", case.name));
        }

        // Phase 4: reset() restores exact dry state across both subsystems
        session.reset();
        assert_eq!(session.current_time_s(), 0.0);
        assert_eq!(session.step_count(), 0);
        let s_reset = session.sample(spot_coord).expect("sample after reset");
        assert!(s_reset.is_dry(), "{}: sample after reset must be dry", case.name);
        let o_reset = evaluate_wet_optics(
            &case.dry_optics,
            &s_reset,
            &table,
            channels_opt,
            ndotv,
            backing,
        )
        .expect("optics after reset");
        assert_optics_close(
            &o_reset,
            &dry_optics,
            1e-12,
            &format!("{}/reset_vs_dry", case.name),
        );

        let r_reset = mech.reset().expect("mech reset");
        assert_eq!(r_reset.time_s, 0.0);
        assert_eq!(r_reset.cumulative_slip_m, 0.0);
        assert_eq!(r_reset.friction_dissipation_j, 0.0);
        assert_eq!(r_reset.compression_dissipation_j_m2, 0.0);
        assert!(!r_reset.history_preserved);
        assert_eq!(r_reset.effective_mu_static, baseline_receipt.effective_mu_static);
        assert_eq!(
            r_reset.effective_mu_kinetic,
            baseline_receipt.effective_mu_kinetic
        );
        assert_eq!(r_reset.thickness_m, baseline_receipt.thickness_m);
        assert_mechanics_invariants(&r_reset, dry_mass_kg, &format!("{}/reset", case.name));
    }
}

#[test]
fn periodic_seam_continuity_and_stretch_invariance() {
    let table = WetOpticsResponseTable::synthetic_v1();
    let channels_opt = WetOpticsChannels::all();
    let channels_mech = WetMechanicsChannels::all();
    let ndotv = 0.65;
    let seam_pairs = [
        (
            "seam_0_vs_1",
            MaterialCoord {
                u: 0.0,
                v: 0.50,
                mirrored: false,
            },
            MaterialCoord {
                u: 1.0,
                v: 0.50,
                mirrored: false,
            },
        ),
        (
            "seam_neg005_vs_095",
            MaterialCoord {
                u: -0.05,
                v: 0.50,
                mirrored: false,
            },
            MaterialCoord {
                u: 0.95,
                v: 0.50,
                mirrored: false,
            },
        ),
    ];

    for case in coupon_cases() {
        let mut session = WetnessSession::new(seam_local_spot_state(case.name)).expect("session");
        session.advance_to(10.0).expect("advance to wet spot");

        for (pair_name, a_coord, b_coord) in seam_pairs {
            let sa = session.sample(a_coord).expect("sample a");
            let sb = session.sample(b_coord).expect("sample b");
            assert_sample_close(&sa, &sb, 1e-12, &format!("{}/{pair_name}", case.name));

            let oa = evaluate_wet_optics(&case.dry_optics, &sa, &table, channels_opt, ndotv, None)
                .expect("optics a");
            let ob = evaluate_wet_optics(&case.dry_optics, &sb, &table, channels_opt, ndotv, None)
                .expect("optics b");
            assert_optical_budget_conserved(&oa, &format!("{}/{pair_name}/a", case.name));
            assert_optics_close(&oa, &ob, 1e-12, &format!("{}/{pair_name}/optics", case.name));

            // Mechanics invariance across periodic seam coordinates.
            let mut ma = WetMechanicsSession::for_coupon(
                case.mech_kind,
                [1.0, 1.0],
                channels_mech,
                session.clone(),
            )
            .expect("mech a");
            let mut mb = WetMechanicsSession::for_coupon(
                case.mech_kind,
                [1.0, 1.0],
                channels_mech,
                session.clone(),
            )
            .expect("mech b");
            let ra = ma
                .step_compression(10.0, a_coord, Control::PressurePa(4_000.0))
                .expect("step a");
            let rb = mb
                .step_compression(10.0, b_coord, Control::PressurePa(4_000.0))
                .expect("step b");
            assert!((ra.thickness_m - rb.thickness_m).abs() <= 1e-12);
            assert!((ra.effective_mu_static - rb.effective_mu_static).abs() <= 1e-12);
            assert!((ra.effective_mu_kinetic - rb.effective_mu_kinetic).abs() <= 1e-12);
        }

        // Material-point stretch invariance: optical state depends only on MaterialCoord,
        // while mechanics updates solid_thickness_m at each fixed stretch with constant dry_mass_kg.
        let coord = MaterialCoord {
            u: 0.0,
            v: 0.50,
            mirrored: false,
        };
        let s_ref = session.sample(coord).expect("sample ref");
        let o_ref =
            evaluate_wet_optics(&case.dry_optics, &s_ref, &table, channels_opt, ndotv, None)
                .expect("optics ref");
        let mut m_unstretched = WetMechanicsSession::for_coupon(
            case.mech_kind,
            [1.0, 1.0],
            channels_mech,
            session.clone(),
        )
        .expect("mech unstretched");
        let mut m_stretched = WetMechanicsSession::for_coupon(
            case.mech_kind,
            [1.25, 1.40],
            channels_mech,
            session.clone(),
        )
        .expect("mech stretched");
        let r_un = m_unstretched
            .step_compression(10.0, coord, Control::PressurePa(4_000.0))
            .expect("step unstretched");
        let r_st = m_stretched
            .step_compression(10.0, coord, Control::PressurePa(4_000.0))
            .expect("step stretched");
        assert_mechanics_invariants(&r_un, r_un.dry_mass_kg, &format!("{}/stretch_1", case.name));
        assert_mechanics_invariants(&r_st, r_st.dry_mass_kg, &format!("{}/stretch_2", case.name));
        assert!((r_un.dry_mass_kg - r_st.dry_mass_kg).abs() <= 1e-12);
        assert!(r_st.solid_thickness_m < r_un.solid_thickness_m);
        // Same MaterialCoord produces identical optical output regardless of mechanical stretch.
        let o_after =
            evaluate_wet_optics(&case.dry_optics, &s_ref, &table, channels_opt, ndotv, None)
                .expect("optics after");
        assert_optics_close(&o_ref, &o_after, 0.0, &format!("{}/stretch_inv", case.name));
    }
}

#[test]
fn external_field_band_spot_saturated_and_ablation_parity() {
    let table = WetOpticsResponseTable::synthetic_v1();
    let band_sample = WetnessSample {
        regime: WetnessRegime::LocallyDamp,
        artistic_wetness: Some(0.5),
        moisture_ratio_kg_per_kg: None,
        film: SurfaceFilm {
            coverage: 0.4,
            thickness_m: None,
        },
        provenance: WetnessProvenance::Synthetic,
    };
    let sat_sample = WetnessSample {
        regime: WetnessRegime::Saturated,
        artistic_wetness: Some(1.0),
        moisture_ratio_kg_per_kg: None,
        film: SurfaceFilm {
            coverage: 1.0,
            thickness_m: None,
        },
        provenance: WetnessProvenance::Synthetic,
    };

    let init_state = WetnessInstanceState {
        version: WETNESS_SCHEMA_VERSION,
        enabled: true,
        instance_id: "external-field-cycle".to_string(),
        driver: WetnessDriver::ExternalHost {
            driver_id: "integration-test-driver".to_string(),
        },
        provenance: WetnessProvenance::Synthetic,
        provenance_note: "synthetic-184-external-driver".to_string(),
        field: WetnessField::Dry,
        trajectory: None,
    };

    let mut session = WetnessSession::new(init_state).expect("session");
    let c_band = MaterialCoord {
        u: 0.25,
        v: 0.30,
        mirrored: false,
    };
    assert!(session.sample(c_band).expect("initial dry").is_dry());

    // Apply AxialBand -> Uniform saturated -> reset()
    session
        .apply_external_field(
            5.0,
            WetnessField::AxialBand {
                v_min: 0.20,
                v_max: 0.40,
                transition_v: 0.05,
                inside: band_sample,
                outside: WetnessSample::dry(),
            },
        )
        .expect("apply axial band");
    let s_band = session.sample(c_band).expect("sample band");
    assert_eq!(s_band.regime, WetnessRegime::LocallyDamp);

    session
        .apply_external_field(10.0, WetnessField::Uniform { sample: sat_sample })
        .expect("apply uniform saturated");
    let s_sat = session.sample(c_band).expect("sample sat");
    assert_eq!(s_sat.regime, WetnessRegime::Saturated);

    // Ablation off gives exact dry parity for both optics and mechanics.
    let dry_silk = DryCouponOptics::thin_silk_20d();
    let o_dry = evaluate_wet_optics(
        &dry_silk,
        &WetnessSample::dry(),
        &table,
        WetOpticsChannels::all(),
        0.75,
        None,
    )
    .expect("dry silk optics");
    let o_off = evaluate_wet_optics(
        &dry_silk,
        &s_sat,
        &table,
        WetOpticsChannels::none(),
        0.75,
        None,
    )
    .expect("ablation off optics");
    assert_optics_close(&o_dry, &o_off, 1e-12, "ablation_off_matches_dry");

    let mut mech_off = WetMechanicsSession::for_coupon(
        WetCouponKind::ThinSilk,
        [1.0, 1.0],
        WetMechanicsChannels::none(),
        session.clone(),
    )
    .expect("mech off");
    let r_off = mech_off
        .step_compression(10.0, c_band, Control::PressurePa(0.0))
        .expect("mech off step");
    assert_eq!(r_off.effective_mu_static, 0.28);
    assert_eq!(r_off.effective_mu_kinetic, 0.22);
    assert_eq!(r_off.provenance, WetnessProvenance::Synthetic);

    session.reset();
    assert!(session.sample(c_band).expect("reset dry").is_dry());
}
