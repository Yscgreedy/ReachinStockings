use reachin_core::wetness::{SurfaceFilm, WetnessProvenance, WetnessRegime, WetnessSample};
use reachin_textile::optics::wetness::{
    CapabilityStatus, DryCouponOptics, WetOpticsChannels, WetOpticsResponseTable,
    evaluate_wet_optics,
};

fn assert_rgb_close(actual: [f64; 3], expected: [f64; 3], tol: f64, label: &str) {
    for c in 0..3 {
        let diff = (actual[c] - expected[c]).abs();
        assert!(
            diff <= tol,
            "{label}[{c}]: expected {}, got {}, diff {diff} > tol {tol}",
            expected[c],
            actual[c]
        );
    }
}

fn assert_budget_conserved(
    resp: &reachin_textile::optics::wetness::WetOpticalResponse,
    label: &str,
) {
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
            (sum - 1.0).abs() <= 1e-9,
            "{label}: f64 channel_sum({c}) = {sum} deviates from 1.0"
        );
        // Test rounded receipt component accumulation, not a separate f32 optical model.
        let sum_f32 = terms.iter().map(|(_, rgb)| rgb[c] as f32).sum::<f32>();
        assert!(
            (sum_f32 - 1.0_f32).abs() <= 1e-6,
            "{label}: f32 channel_sum({c}) = {sum_f32} deviates from 1.0"
        );
    }
}

fn wet_sample(artistic: f64, film_cov: f64) -> WetnessSample {
    WetnessSample {
        regime: if artistic > 0.0 && film_cov > 0.0 {
            WetnessRegime::LocallyDamp
        } else if film_cov > 0.0 {
            WetnessRegime::FilmOnly
        } else if artistic > 0.0 {
            WetnessRegime::LocallyDamp
        } else {
            WetnessRegime::Dry
        },
        artistic_wetness: Some(artistic),
        moisture_ratio_kg_per_kg: None,
        film: SurfaceFilm {
            coverage: film_cov,
            thickness_m: None,
        },
        provenance: WetnessProvenance::Synthetic,
    }
}

#[test]
fn dry_aba_parity_all_coupons() {
    let table = WetOpticsResponseTable::synthetic_v1();
    let coupons = [
        ("thin_silk_20d", DryCouponOptics::thin_silk_20d()),
        ("plain_cotton", DryCouponOptics::plain_cotton()),
        ("terry_sole", DryCouponOptics::terry_sole()),
    ];
    let dry = WetnessSample::dry();
    let wet = wet_sample(0.85, 0.75);

    for (name, coupon) in coupons {
        for ndotv in [0.15, 0.5, 1.0] {
            let a1 = evaluate_wet_optics(
                &coupon,
                &dry,
                &table,
                WetOpticsChannels::all(),
                ndotv,
                Some([0.8, 0.7, 0.6]),
            )
            .unwrap();
            let b_none = evaluate_wet_optics(
                &coupon,
                &wet,
                &table,
                WetOpticsChannels::none(),
                ndotv,
                Some([0.8, 0.7, 0.6]),
            )
            .unwrap();
            let a2 = evaluate_wet_optics(
                &coupon,
                &dry,
                &table,
                WetOpticsChannels::all(),
                ndotv,
                Some([0.8, 0.7, 0.6]),
            )
            .unwrap();

            assert_eq!(a1.capability, CapabilityStatus::Supported);
            assert_budget_conserved(&a1, name);
            assert_budget_conserved(&b_none, name);

            for (label, resp) in [("dry", &a1), ("channels_none", &b_none), ("dry_repeat", &a2)] {
                assert_rgb_close(
                    resp.budget.surface_film_reflected,
                    [0.0; 3],
                    1e-12,
                    &format!("{name}/{label}/surface_film_reflected"),
                );
                assert_rgb_close(
                    resp.budget.hole_through_film,
                    [0.0; 3],
                    1e-12,
                    &format!("{name}/{label}/hole_through_film"),
                );
                assert_rgb_close(
                    resp.budget.hole_direct,
                    [1.0 - coupon.coverage; 3],
                    1e-12,
                    &format!("{name}/{label}/hole_direct"),
                );
                assert!(
                    (resp.effective_roughness - coupon.roughness).abs() <= 1e-12,
                    "{name}/{label}: effective_roughness mismatch"
                );
            }

            assert_rgb_close(b_none.budget.hole_direct, a1.budget.hole_direct, 1e-12, name);
            assert_rgb_close(
                b_none.budget.hole_through_film,
                a1.budget.hole_through_film,
                1e-12,
                name,
            );
            assert_rgb_close(
                b_none.budget.yarn_through,
                a1.budget.yarn_through,
                1e-12,
                name,
            );
            assert_rgb_close(
                b_none.budget.surface_film_reflected,
                a1.budget.surface_film_reflected,
                1e-12,
                name,
            );
            assert_rgb_close(
                b_none.budget.yarn_reflected,
                a1.budget.yarn_reflected,
                1e-12,
                name,
            );
            assert_rgb_close(
                b_none.budget.fuzz_reflected,
                a1.budget.fuzz_reflected,
                1e-12,
                name,
            );
            assert_rgb_close(b_none.budget.residual, a1.budget.residual, 1e-12, name);
            assert_rgb_close(a2.budget.yarn_through, a1.budget.yarn_through, 1e-12, name);
            assert_rgb_close(
                a2.backing_radiance_rgb.unwrap(),
                a1.backing_radiance_rgb.unwrap(),
                1e-12,
                name,
            );
        }
    }
}

#[test]
fn individual_four_channel_ablation_is_orthogonal() {
    let coupon = DryCouponOptics::plain_cotton();
    let table = WetOpticsResponseTable::synthetic_v1();
    let wet = wet_sample(0.8, 0.7);
    let ndotv = 0.75;

    let dry = evaluate_wet_optics(&coupon, &wet, &table, WetOpticsChannels::none(), ndotv, None)
        .unwrap();

    // 1. body_absorption only
    let body_ch = WetOpticsChannels {
        body_absorption: true,
        ..WetOpticsChannels::none()
    };
    let body = evaluate_wet_optics(&coupon, &wet, &table, body_ch, ndotv, None).unwrap();
    assert_budget_conserved(&body, "body_only");
    assert!(body.budget.yarn_through[0] < dry.budget.yarn_through[0]);
    assert!(body.budget.residual[0] > dry.budget.residual[0]);
    assert_eq!(body.budget.hole_direct, dry.budget.hole_direct);
    assert_eq!(body.budget.hole_through_film, [0.0; 3]);
    assert_eq!(body.budget.surface_film_reflected, [0.0; 3]);
    assert_eq!(body.budget.fuzz_reflected, dry.budget.fuzz_reflected);
    assert_eq!(body.effective_roughness, dry.effective_roughness);

    // 2. surface_film only
    let film_ch = WetOpticsChannels {
        surface_film: true,
        ..WetOpticsChannels::none()
    };
    let film = evaluate_wet_optics(&coupon, &wet, &table, film_ch, ndotv, None).unwrap();
    assert_budget_conserved(&film, "film_only");
    assert!(film.budget.surface_film_reflected[0] > 0.0);
    assert_ne!(film.budget.yarn_through, dry.budget.yarn_through);
    assert_ne!(film.budget.yarn_reflected, dry.budget.yarn_reflected);
    assert_eq!(film.budget.hole_direct, dry.budget.hole_direct);
    assert_eq!(film.budget.hole_through_film, [0.0; 3]);
    assert_eq!(film.budget.fuzz_reflected, dry.budget.fuzz_reflected);
    assert_eq!(film.effective_roughness, dry.effective_roughness);

    // 3. pore_liquid only
    let pore_ch = WetOpticsChannels {
        pore_liquid: true,
        ..WetOpticsChannels::none()
    };
    let pore = evaluate_wet_optics(&coupon, &wet, &table, pore_ch, ndotv, None).unwrap();
    assert_budget_conserved(&pore, "pore_only");
    assert!(pore.budget.hole_direct[0] < dry.budget.hole_direct[0]);
    assert!(pore.budget.hole_through_film[0] > 0.0);
    assert!(pore.budget.residual[0] > dry.budget.residual[0]);
    assert_eq!(pore.budget.surface_film_reflected, [0.0; 3]);
    assert_eq!(pore.budget.yarn_through, dry.budget.yarn_through);
    assert_eq!(pore.budget.yarn_reflected, dry.budget.yarn_reflected);
    assert_eq!(pore.budget.fuzz_reflected, dry.budget.fuzz_reflected);
    assert_eq!(pore.effective_roughness, dry.effective_roughness);

    // 4. fuzz_clumping only
    let fuzz_ch = WetOpticsChannels {
        fuzz_clumping: true,
        ..WetOpticsChannels::none()
    };
    let fuzz = evaluate_wet_optics(&coupon, &wet, &table, fuzz_ch, ndotv, None).unwrap();
    assert_budget_conserved(&fuzz, "fuzz_only");
    assert!(fuzz.budget.fuzz_reflected[0] < dry.budget.fuzz_reflected[0]);
    assert!(fuzz.budget.residual[0] > dry.budget.residual[0]);
    assert!(fuzz.effective_roughness < dry.effective_roughness);
    assert_eq!(fuzz.budget.hole_direct, dry.budget.hole_direct);
    assert_eq!(fuzz.budget.hole_through_film, [0.0; 3]);
    assert_eq!(fuzz.budget.surface_film_reflected, [0.0; 3]);
    assert_eq!(fuzz.budget.yarn_through, dry.budget.yarn_through);
    assert_eq!(fuzz.budget.yarn_reflected, dry.budget.yarn_reflected);
}

#[test]
fn film_only_vs_internal_vs_combined_grazing_and_backgrounds() {
    let coupon = DryCouponOptics::plain_cotton();
    let table = WetOpticsResponseTable::synthetic_v1();
    let black = [0.0, 0.0, 0.0];
    let white = [1.0, 1.0, 1.0];

    let film_only = wet_sample(0.0, 1.0);
    let internal_only = wet_sample(1.0, 0.0);
    let combined = wet_sample(1.0, 1.0);

    let ndotvs = [0.15, 0.25, 0.4, 0.6, 0.8, 1.0];
    for ndotv in ndotvs {
        let r_dry_b = evaluate_wet_optics(
            &coupon,
            &WetnessSample::dry(),
            &table,
            WetOpticsChannels::all(),
            ndotv,
            Some(black),
        )
        .unwrap();
        let r_film_b = evaluate_wet_optics(
            &coupon,
            &film_only,
            &table,
            WetOpticsChannels::all(),
            ndotv,
            Some(black),
        )
        .unwrap();
        let r_int_b = evaluate_wet_optics(
            &coupon,
            &internal_only,
            &table,
            WetOpticsChannels::all(),
            ndotv,
            Some(black),
        )
        .unwrap();
        let r_comb_b = evaluate_wet_optics(
            &coupon,
            &combined,
            &table,
            WetOpticsChannels::all(),
            ndotv,
            Some(black),
        )
        .unwrap();

        let r_dry_w = evaluate_wet_optics(
            &coupon,
            &WetnessSample::dry(),
            &table,
            WetOpticsChannels::all(),
            ndotv,
            Some(white),
        )
        .unwrap();
        let r_int_w = evaluate_wet_optics(
            &coupon,
            &internal_only,
            &table,
            WetOpticsChannels::all(),
            ndotv,
            Some(white),
        )
        .unwrap();

        for r in [&r_dry_b, &r_film_b, &r_int_b, &r_comb_b, &r_dry_w, &r_int_w] {
            assert_budget_conserved(r, "sweep");
        }

        // Internal moisture darkens over white backing (more absorption, lower fuzz reflection).
        assert!(r_int_w.backing_radiance_rgb.unwrap()[0] < r_dry_w.backing_radiance_rgb.unwrap()[0]);

        // Combined differs from both film-only and internal-only.
        assert_ne!(r_comb_b.budget, r_film_b.budget);
        assert_ne!(r_comb_b.budget, r_int_b.budget);
    }

    // Grazing film-only over black backing raises specular film reflection sharply
    // relative to normal incidence and relative to internal-only wetting (proving
    // wetting does not always darken).
    let film_grazing_b = evaluate_wet_optics(
        &coupon,
        &film_only,
        &table,
        WetOpticsChannels::all(),
        0.15,
        Some(black),
    )
    .unwrap();
    let film_normal_b = evaluate_wet_optics(
        &coupon,
        &film_only,
        &table,
        WetOpticsChannels::all(),
        1.0,
        Some(black),
    )
    .unwrap();
    let int_grazing_b = evaluate_wet_optics(
        &coupon,
        &internal_only,
        &table,
        WetOpticsChannels::all(),
        0.15,
        Some(black),
    )
    .unwrap();

    assert!(
        film_grazing_b.budget.surface_film_reflected[0]
            > film_normal_b.budget.surface_film_reflected[0] * 5.0,
        "grazing film Fresnel reflection should rise sharply over normal incidence"
    );
    assert!(
        film_grazing_b.backing_radiance_rgb.unwrap()[0]
            > int_grazing_b.backing_radiance_rgb.unwrap()[0],
        "film-only grazing reflection over black backing must be brighter than internal-only"
    );

    // Over a low-IOR fiber (e.g. yarn_ior = 1.15 < film_ior = 1.333), film-only
    // also strictly brightens relative to dry at grazing incidence over black backing.
    let low_ior_coupon = DryCouponOptics {
        yarn_ior: 1.15,
        ..DryCouponOptics::plain_cotton()
    };
    let low_dry_b = evaluate_wet_optics(
        &low_ior_coupon,
        &WetnessSample::dry(),
        &table,
        WetOpticsChannels::all(),
        0.15,
        Some(black),
    )
    .unwrap();
    let low_film_b = evaluate_wet_optics(
        &low_ior_coupon,
        &film_only,
        &table,
        WetOpticsChannels::all(),
        0.15,
        Some(black),
    )
    .unwrap();
    assert!(
        low_film_b.backing_radiance_rgb.unwrap()[0] > low_dry_b.backing_radiance_rgb.unwrap()[0],
        "film-only at grazing angle over black backing must brighten low-IOR coupon relative to dry"
    );
}

#[test]
fn energy_conservation_grid_over_1000_states() {
    let table = WetOpticsResponseTable::synthetic_v1();
    let coverages = [0.0, 0.25, 0.5, 0.8, 1.0];
    let wetness_vals = [0.0, 0.2, 0.5, 0.8, 1.0];
    let film_covs = [0.0, 0.25, 0.5, 0.75, 1.0];
    let ndotvs = [0.05, 0.15, 0.3, 0.5, 0.75, 0.9, 1.0];
    let beers = [0.0, 0.25, 0.75, 1.0];

    // 5 * 5 * 5 * 7 * 4 = 3,500 valid states (>= 1,000 required).
    let mut count = 0usize;
    for &coverage in &coverages {
        for &beer in &beers {
            let coupon = DryCouponOptics {
                coverage,
                beer_normal_rgb: [beer, beer * 0.8, beer * 0.5],
                yarn_ior: 1.52,
                roughness: 0.45,
                fuzz_fraction: 0.2,
                fuzz_reflectance_rgb: [0.3, 0.25, 0.2],
                provenance: WetnessProvenance::Synthetic,
            };
            for &w in &wetness_vals {
                for &fc in &film_covs {
                    let sample = wet_sample(w, fc);
                    for &ndotv in &ndotvs {
                        let resp = evaluate_wet_optics(
                            &coupon,
                            &sample,
                            &table,
                            WetOpticsChannels::all(),
                            ndotv,
                            Some([0.4, 0.5, 0.6]),
                        )
                        .unwrap();
                        assert_budget_conserved(&resp, "grid");
                        count += 1;
                    }
                }
            }
        }
    }
    assert!(count >= 1000, "expected >= 1000 grid states, ran {count}");
}

#[test]
fn moisture_ratio_not_guessed_without_explicit_scale() {
    let coupon = DryCouponOptics::plain_cotton();
    let sample = WetnessSample {
        regime: WetnessRegime::LocallyDamp,
        artistic_wetness: None,
        moisture_ratio_kg_per_kg: Some(0.6),
        film: SurfaceFilm::dry(),
        provenance: WetnessProvenance::Measured,
    };

    let no_scale_table = WetOpticsResponseTable {
        use_measured_moisture_scale: None,
        provenance: WetnessProvenance::Measured,
        ..WetOpticsResponseTable::synthetic_v1()
    };
    let dry_ref = evaluate_wet_optics(
        &coupon,
        &WetnessSample::dry(),
        &no_scale_table,
        WetOpticsChannels::all(),
        0.8,
        None,
    )
    .unwrap();
    let res_no_scale = evaluate_wet_optics(
        &coupon,
        &sample,
        &no_scale_table,
        WetOpticsChannels::all(),
        0.8,
        None,
    )
    .unwrap();
    assert_eq!(res_no_scale.provenance, WetnessProvenance::Synthetic);
    assert_rgb_close(
        res_no_scale.budget.yarn_through,
        dry_ref.budget.yarn_through,
        1e-12,
        "no_scale/yarn_through",
    );
    assert_rgb_close(
        res_no_scale.budget.fuzz_reflected,
        dry_ref.budget.fuzz_reflected,
        1e-12,
        "no_scale/fuzz_reflected",
    );

    let scaled_table = WetOpticsResponseTable {
        use_measured_moisture_scale: Some(1.0),
        provenance: WetnessProvenance::Derived,
        ..WetOpticsResponseTable::synthetic_v1()
    };
    let res_scaled = evaluate_wet_optics(
        &coupon,
        &sample,
        &scaled_table,
        WetOpticsChannels::all(),
        0.8,
        None,
    )
    .unwrap();
    assert_eq!(res_scaled.provenance, WetnessProvenance::Synthetic);
    assert!(res_scaled.budget.yarn_through[0] < dry_ref.budget.yarn_through[0]);
    assert!(res_scaled.budget.fuzz_reflected[0] < dry_ref.budget.fuzz_reflected[0]);
}

#[test]
fn negative_controls_return_errors() {
    let coupon = DryCouponOptics::plain_cotton();
    let table = WetOpticsResponseTable::synthetic_v1();
    let sample = wet_sample(0.5, 0.5);

    // film_ior < 1.0
    let mut bad_table = table.clone();
    bad_table.film_ior = 0.99;
    assert!(evaluate_wet_optics(&coupon, &sample, &bad_table, WetOpticsChannels::all(), 0.5, None).is_err());

    // out-of-range film_transmission_rgb (0.0 and > 1.0)
    let mut bad_table = table.clone();
    bad_table.film_transmission_rgb = [0.0, 0.5, 0.5];
    assert!(evaluate_wet_optics(&coupon, &sample, &bad_table, WetOpticsChannels::all(), 0.5, None).is_err());
    bad_table.film_transmission_rgb = [1.1, 0.5, 0.5];
    assert!(evaluate_wet_optics(&coupon, &sample, &bad_table, WetOpticsChannels::all(), 0.5, None).is_err());

    // out-of-range pore_liquid_transmission_rgb
    let mut bad_table = table.clone();
    bad_table.pore_liquid_transmission_rgb = [0.5, -0.1, 0.5];
    assert!(evaluate_wet_optics(&coupon, &sample, &bad_table, WetOpticsChannels::all(), 0.5, None).is_err());

    // invalid use_measured_moisture_scale
    let mut bad_table = table.clone();
    bad_table.use_measured_moisture_scale = Some(-0.5);
    assert!(evaluate_wet_optics(&coupon, &sample, &bad_table, WetOpticsChannels::all(), 0.5, None).is_err());
    bad_table.use_measured_moisture_scale = Some(f64::NAN);
    assert!(evaluate_wet_optics(&coupon, &sample, &bad_table, WetOpticsChannels::all(), 0.5, None).is_err());

    // out-of-range coverage
    let mut bad_coupon = coupon;
    bad_coupon.coverage = 1.05;
    assert!(evaluate_wet_optics(&bad_coupon, &sample, &table, WetOpticsChannels::all(), 0.5, None).is_err());
    bad_coupon.coverage = -0.1;
    assert!(evaluate_wet_optics(&bad_coupon, &sample, &table, WetOpticsChannels::all(), 0.5, None).is_err());

    // invalid ndotv
    for bad_ndotv in [0.0, -0.2, 1.01, f64::NAN, f64::INFINITY] {
        assert!(
            evaluate_wet_optics(&coupon, &sample, &table, WetOpticsChannels::all(), bad_ndotv, None).is_err(),
            "expected Err for ndotv = {bad_ndotv}"
        );
    }

    // invalid WetnessSample
    let mut bad_sample = sample;
    bad_sample.artistic_wetness = Some(1.5);
    assert!(evaluate_wet_optics(&coupon, &bad_sample, &table, WetOpticsChannels::all(), 0.5, None).is_err());
    let mut bad_sample = sample;
    bad_sample.film.coverage = -0.01;
    assert!(evaluate_wet_optics(&coupon, &bad_sample, &table, WetOpticsChannels::all(), 0.5, None).is_err());

    // invalid backing_rgb
    for bad_bg in [
        [-0.1, 0.5, 0.5],
        [0.5, 1.2, 0.5],
        [f64::NAN, 0.5, 0.5],
        [f64::INFINITY, 0.5, 0.5],
    ] {
        assert!(
            evaluate_wet_optics(&coupon, &sample, &table, WetOpticsChannels::all(), 0.5, Some(bad_bg)).is_err(),
            "expected Err for backing_rgb = {bad_bg:?}"
        );
    }
}

#[test]
fn optical_provenance_includes_dry_coupon_wet_sample_and_response_table() {
    use WetnessProvenance::{Derived, Measured, Synthetic};
    // Synthetic numerical values with controlled input labels to isolate each contributor.
    for (dry, wet, table, expected) in [
        (Synthetic, Measured, Measured, Synthetic),
        (Measured, Synthetic, Measured, Synthetic),
        (Measured, Measured, Synthetic, Synthetic),
        (Derived, Measured, Measured, Derived),
        (Measured, Derived, Measured, Derived),
        (Measured, Measured, Derived, Derived),
        (Measured, Measured, Measured, Measured),
    ] {
        let coupon = DryCouponOptics {
            provenance: dry,
            ..DryCouponOptics::plain_cotton()
        };
        let table = WetOpticsResponseTable {
            provenance: table,
            ..WetOpticsResponseTable::synthetic_v1()
        };
        for sample in [WetnessSample::dry(), wet_sample(0.5, 0.4)] {
            let sample = WetnessSample {
                provenance: wet,
                ..sample
            };
            let response =
                evaluate_wet_optics(&coupon, &sample, &table, WetOpticsChannels::all(), 0.8, None)
                    .unwrap();
            assert_eq!(response.provenance, expected);
        }
    }
}
