use reachin_core::{
    PatternType,
    fabric::Role,
    knit_structure::{Boundary, Pattern, local::*},
    leg_override::LegSide,
    pattern_layer::{
        CraftIntent, Dye, OverlapRule, PatternLayer, PatternLayers, PatternSource, Region,
        Transform2d,
    },
    product::{Asset, AssetRef, Material},
    sizing::{Dimensions, Region as BodyRegion, RestRegion},
    stitch_chart::{ChartIdentity, CourseEnd, StitchChart},
    wardrobe::Scope,
};
use reachin_textile::optics::{
    Filament,
    craft_response::{CraftResponseError as Error, MaterialOptics, OpticalCraftResponse},
    opacity_v1,
};

fn key(id: &str, revision: u32) -> AssetRef {
    AssetRef {
        id: id.into(),
        revision,
    }
}

fn chart() -> StitchChart {
    StitchChart::try_new(
        ChartIdentity {
            piece_id: "sock".into(),
            side: LegSide::Left,
            chart_id: "ankle".into(),
            region: BodyRegion::Ankle,
            mapping_version: 3,
        },
        key("rest", 1),
        RestRegion {
            dimensions: Dimensions {
                region: BodyRegion::Ankle,
                start_mm: 50.,
                length_mm: 6.4,
                circumference_mm: 8.,
            },
            needles: 8.try_into().unwrap(),
            courses: 8.try_into().unwrap(),
        },
        CourseEnd::HalfOpen,
    )
    .unwrap()
}

fn program(decor_rgb: [f64; 3]) -> Program {
    let yarn = |key, yarn_tex, linear_rgb| Asset {
        key,
        data: YarnSlot {
            yarn: (Material::SpunCotton { yarn_tex })
                .fabric_uses()
                .unwrap()
                .remove(0)
                .yarn,
            linear_rgb,
        },
    };
    Program {
        base: Pattern::Jersey,
        ground: yarn(key("ground", 3), 20., [0.04; 3]),
        decoration: Some(yarn(key("decor", 7), 12., decor_rgb)),
        diameter_mm: 0.18,
    }
}

fn layer(id: &str, craft: CraftIntent) -> PatternLayer {
    PatternLayer {
        id: id.into(),
        scope: Scope::Left,
        enabled: true,
        source: PatternSource::Builtin {
            pattern: PatternType::DiamondJacquard,
        },
        region: Region::Full {},
        transform: Transform2d::default(),
        mask_gain: 1.,
        dye: None,
        craft,
        craft_intensity: 1.,
        overlap: OverlapRule::Over,
    }
}

fn print(id: &str, color: [f64; 3]) -> PatternLayer {
    let mut l = layer(id, CraftIntent::Print);
    l.dye = Some(Dye {
        color_linear_rgb: color,
        weight: 1.,
    });
    l
}

fn swatch(
    p: &Program,
    layers: Vec<PatternLayer>,
    mask: impl FnMut(&reachin_core::pattern_layer::MaskRequest) -> Result<f64, String>,
) -> LocalSwatch {
    p.compile(
        &chart(),
        Window {
            start: [0, 0],
            count: [8, 8],
            boundary: Boundary::Periodic,
        },
        &PatternLayers::try_new("sock".into(), Scope::Both, vec![], layers).unwrap(),
        mask,
    )
    .unwrap()
}

fn motif(p: &Program, intent: CraftIntent) -> LocalSwatch {
    swatch(p, vec![layer("motif", intent)], |r| {
        let [u, v] = r.source_uv;
        Ok(if (u - 0.5).abs() + (v - 0.5).abs() < 0.4 {
            1.
        } else {
            0.
        })
    })
}

const GROUND: MaterialOptics = MaterialOptics {
    v1_normal_t: 0.4,
    filament_beer_normal: 0.63,
    ior: 1.52,
    roughness: 0.35,
    longitudinal_spread: 0.08,
};
const DECOR: MaterialOptics = MaterialOptics {
    v1_normal_t: 0.75,
    filament_beer_normal: 0.29,
    ior: 1.4,
    roughness: 0.55,
    longitudinal_spread: 0.12,
};

fn materials(s: &LocalSwatch) -> Vec<Asset<MaterialOptics>> {
    s.slots()
        .iter()
        .enumerate()
        .map(|(i, slot)| Asset {
            key: slot.key.clone(),
            data: if i == 0 { GROUND } else { DECOR },
        })
        .collect()
}

fn compile(s: &LocalSwatch) -> OpticalCraftResponse {
    OpticalCraftResponse::compile(s, &materials(s), None).unwrap()
}

fn ray(angle: f32) -> [f32; 3] {
    let (x, z) = angle.to_radians().sin_cos();
    [x, 0., z]
}

fn close(a: f64, b: f64, tolerance: f64) {
    assert!(
        (a - b).abs() <= tolerance,
        "{a:.17e} != {b:.17e} tolerance {tolerance:e}"
    );
}

#[test]
fn four_actual_local_swatches_keep_roles_geometry_ledger_and_optics() {
    let black = program([0.04; 3]);
    let red = program([0.8, 0.1, 0.08]);
    let base = swatch(&black, vec![], |_| unreachable!());
    let jac = motif(&black, CraftIntent::Jacquard);
    let plate = motif(&red, CraftIntent::Plating);
    let holes = motif(&black, CraftIntent::Eyelet);
    let mut max_packed_delta = 0.0_f64;
    for (name, source, expected_open, expected_thickness, expected_gsm) in [
        ("plain", &base, 0.5078125, 0.548334, 66.392746),
        ("same-color-jacquard", &jac, 0.42578125, 0.857655, 71.987452),
        ("contrast-plating", &plate, 0.466796875, 0.857655, 87.332455),
        ("eyelet", &holes, 0.6923828125, 0.548334, 66.392746),
    ] {
        let r = compile(source);
        let n = r.footprints().len() as f64;
        assert_eq!(r.side(), 128);
        assert_eq!(r.ledger(), &source.geometry().ledger);
        assert_eq!(r.size_mm(), source.geometry().size_mm);
        assert_eq!(r.budget().hole(), expected_open);
        assert_eq!(
            r.budget().geometric(),
            source.geometry().mips.last().unwrap().coverage[0]
        );
        close(r.size_mm()[2], expected_thickness, 1e-6);
        close(r.ledger().retained_gsm.unwrap(), expected_gsm, 1e-6);
        let mut roles = [0.0; 2];
        let mut orientation = [0.0; 2];
        let mut direct_v1 = 0.0;
        for (raw, pixel) in source.footprints().zip(r.footprints()) {
            let b = pixel.budget();
            assert_eq!(b.dynamic() + b.fixed() + b.hole(), 1.0);
            assert_eq!(b.dynamic() + b.equivalent_aperture(), b.geometric());
            assert_eq!(b.fixed(), 0.0);
            if let Some(hit) = raw {
                let visible = pixel.visible().unwrap();
                let i = usize::from(hit.role == Role::Plating);
                assert_eq!(visible.key, source.slots()[i].key);
                assert_eq!(visible.role, hit.role);
                assert_eq!(visible.linear_rgb, hit.linear_rgb);
                assert_eq!(visible.axis_rad, hit.axis_rad);
                assert_eq!(b.dynamic(), hit.coverage);
                assert_eq!(visible.optics, [GROUND, DECOR][i]);
                roles[i] += hit.coverage;
                let (s, c) = (2.0 * hit.axis_rad).sin_cos();
                orientation[0] += hit.coverage * c;
                orientation[1] += hit.coverage * s;
                direct_v1 += hit.coverage * (1.0 - f64::from(visible.optics.v1_normal_t));
            } else {
                assert_eq!(b.geometric(), 0.0);
                assert!(pixel.visible().is_none());
            }
            let v1 = pixel.v1();
            let rgb = v1.linear_channels();
            assert!(rgb[1] <= rgb[0] && rgb[0] + rgb[2] <= 1.0);
            let packed = v1.packed();
            assert!(packed.rgb[1] <= packed.rgb[0]);
            assert_eq!(packed.normal_alpha, packed.rgb[0] - packed.rgb[1]);
            for angle in [0., 30., 60., 75., 89.] {
                let mu = ray(angle)[2];
                let t = raw.map_or(1.0, |hit| {
                    f64::from([GROUND, DECOR][usize::from(hit.role == Role::Plating)].v1_normal_t)
                });
                let expected = raw.map_or(0.0, |hit| hit.coverage)
                    * (1.0 - t.powf(1.0 / f64::from(mu.max(0.09))));
                close(v1.opacity(mu, 1.0).unwrap(), expected, 1e-14);
                let actual = v1.checked_packed_opacity(mu, 1.0).unwrap();
                max_packed_delta = max_packed_delta.max((f64::from(actual) - expected).abs());
                let unpack = packed.rgb.map(|x| f32::from(x) / 255.);
                assert_eq!(actual, opacity_v1(Some(unpack), f32::NAN, mu, 1.0));
            }
        }
        for (i, feed) in r.feeds().iter().enumerate() {
            assert_eq!(feed.key, source.slots()[i].key);
            assert_eq!(feed.role, source.geometry().ledger.feeds[i].role);
            assert_eq!(feed.optics, [GROUND, DECOR][i]);
            assert_eq!(feed.visible_fraction, roles[i] / n);
        }
        assert_eq!(r.budget().dynamic(), roles.iter().sum::<f64>() / n);
        close(
            r.orientation().unwrap()[0],
            orientation[0] / roles.iter().sum::<f64>(),
            1e-12,
        );
        close(
            r.orientation().unwrap()[1],
            orientation[1] / roles.iter().sum::<f64>(),
            1e-12,
        );
        let mut sweep = Vec::new();
        for view_angle in [-75., -50., -25., 0., 25., 50., 75.] {
            let s = r.sample_filament(ray(view_angle), ray(30.)).unwrap();
            close(s.hole + s.yarn + s.reflected + s.residual, 1., 2e-6);
            close(s.hole, expected_open, 1e-7);
            assert!(s.directional.is_finite() && s.directional >= 0.0);
            sweep.push(s.directional);
        }
        if name.contains("jacquard") || name.contains("plating") {
            assert!(r.feeds()[0].visible_fraction > 0.0 && r.feeds()[1].visible_fraction > 0.0);
            assert!(r.ledger().feeds[1].mass.retained_g.unwrap() > 0.0);
        }
        if name.contains("same-color") {
            assert!(
                jac.footprints()
                    .flatten()
                    .all(|p| p.linear_rgb == [0.04; 3])
            );
        }
        if name.contains("contrast") {
            let decor_visible = r
                .footprints()
                .iter()
                .filter_map(|p| p.visible())
                .filter(|v| v.role == Role::Plating);
            assert!(
                decor_visible
                    .into_iter()
                    .all(|v| v.linear_rgb == [0.8, 0.1, 0.08])
            );
        }
        println!(
            "{name} roles={:?} geometry={:.9} effective_hole={:.9} mm={:.6} gsm={:.6} V1_normal={:.9} filament_lobe={sweep:?}",
            roles.map(|x| x / n),
            r.budget().geometric(),
            r.budget().hole(),
            r.size_mm()[2],
            r.ledger().retained_gsm.unwrap(),
            direct_v1 / n
        );
    }
    assert_eq!(base.geometry().routes, holes.geometry().routes);
    assert_eq!(base.geometry().ledger, holes.geometry().ledger);
    assert_eq!(
        base.geometry().ledger.feeds[0],
        plate.geometry().ledger.feeds[0]
    );
    assert!(
        jac.geometry().ledger.feeds[0].mass.retained_g
            < base.geometry().ledger.feeds[0].mass.retained_g
    );
    assert!(max_packed_delta <= 1.0 / 255.0);
    println!(
        "max source-to-packed opacity delta across actual texels/angles={max_packed_delta:.9}"
    );
}

#[test]
fn print_overlap_order_changes_only_tint_and_off_is_exact_baseline() {
    let p = program([0.04; 3]);
    let baseline = swatch(&p, vec![], |_| unreachable!());
    let red = print("red", [1., 0., 0.]);
    let blue = print("blue", [0., 0., 1.]);
    let a = swatch(&p, vec![red.clone(), blue.clone()], |_| Ok(0.5));
    let b = swatch(&p, vec![blue, red.clone()], |_| Ok(0.5));
    let mut inactive = red.clone();
    inactive.enabled = false;
    let off = swatch(&p, vec![inactive], |_| panic!("disabled mask requested"));
    let zero = swatch(&p, vec![red], |_| Ok(0.));
    let base = compile(&baseline);
    let ra = compile(&a);
    let rb = compile(&b);
    for source in [&a, &b, &off, &zero] {
        let r = compile(source);
        assert_eq!(source.geometry().routes, baseline.geometry().routes);
        assert_eq!(r.ledger(), base.ledger());
        assert_eq!(r.budget(), base.budget());
        assert_eq!(r.size_mm(), base.size_mm());
        assert_eq!(r.feeds(), base.feeds());
        assert_eq!(r.orientation(), base.orientation());
        for (reference, out) in base.footprints().iter().zip(r.footprints()) {
            assert_eq!(reference.budget(), out.budget());
            assert_eq!(reference.v1(), out.v1());
            assert_eq!(
                reference
                    .visible()
                    .map(|v| (&v.key, v.role, v.axis_rad, v.optics)),
                out.visible()
                    .map(|v| (&v.key, v.role, v.axis_rad, v.optics))
            );
        }
        for angle in [-75., 0., 75.] {
            assert_eq!(
                r.sample_filament(ray(angle), ray(30.)).unwrap(),
                base.sample_filament(ray(angle), ray(30.)).unwrap()
            );
        }
    }
    for (a, b) in ra
        .mean_linear_tint()
        .unwrap()
        .into_iter()
        .zip([0.26, 0.01, 0.51])
    {
        close(a, b, 1e-12);
    }
    for (a, b) in rb
        .mean_linear_tint()
        .unwrap()
        .into_iter()
        .zip([0.51, 0.01, 0.26])
    {
        close(a, b, 1e-12);
    }
    for r in [compile(&off), compile(&zero)] {
        assert_eq!(r.footprints(), base.footprints());
        assert_eq!(r.mean_linear_tint(), base.mean_linear_tint());
    }
    println!(
        "red/blue order tint {:?} vs {:?}; no optical support/geometry/material change",
        ra.mean_linear_tint(),
        rb.mean_linear_tint()
    );
}

#[test]
fn equivalent_eyelet_is_once_and_full_open_has_no_yarn_response() {
    let p = program([0.04; 3]);
    let run = |mask| swatch(&p, vec![layer("holes", CraftIntent::Eyelet)], |_| Ok(mask));
    let base = run(0.);
    let half = run(0.5);
    let all = run(1.);
    let base_r = compile(&base);
    let half_r = compile(&half);
    let all_r = compile(&all);
    for (source, r) in [(&half, &half_r), (&all, &all_r)] {
        assert_eq!(r.ledger(), base_r.ledger());
        assert_eq!(r.size_mm(), base_r.size_mm());
        assert_eq!(r.budget().geometric(), base_r.budget().geometric());
        assert_eq!(source.geometry().routes, base.geometry().routes);
    }
    assert_eq!(half_r.budget().dynamic(), base_r.budget().dynamic() / 2.);
    assert_eq!(half_r.orientation(), base_r.orientation());
    assert_eq!(all_r.budget().hole(), 1.);
    assert_eq!(all_r.budget().dynamic(), 0.);
    assert_eq!(all_r.orientation(), None);
    assert_eq!(all_r.mean_linear_tint(), None);
    for ((b, h), o) in base_r
        .footprints()
        .iter()
        .zip(half_r.footprints())
        .zip(all_r.footprints())
    {
        assert_eq!(h.budget().dynamic(), b.budget().dynamic() / 2.);
        assert_eq!(o.v1().packed().rgb, [0; 3]);
    }
    for angle in [-75., 0., 75.] {
        let b = base_r.sample_filament(ray(angle), ray(30.)).unwrap();
        let h = half_r.sample_filament(ray(angle), ray(30.)).unwrap();
        let o = all_r.sample_filament(ray(angle), ray(30.)).unwrap();
        assert_eq!(h.yarn, b.yarn / 2.);
        assert_eq!(h.reflected, b.reflected / 2.);
        assert_eq!(h.directional, b.directional / 2.);
        assert_eq!(
            [o.hole, o.yarn, o.reflected, o.residual, o.directional],
            [1., 0., 0., 0., 0.]
        );
    }
    assert_eq!(
        all_r.sample_filament([0.; 3], ray(30.)),
        Err(Error::InvalidAngle)
    );
}

#[test]
fn explicit_material_inputs_are_identity_bound_not_derived_from_tint() {
    let p = program([0.04; 3]);
    let s = motif(&p, CraftIntent::Jacquard);
    let m = materials(&s);
    let baseline = compile(&s);
    let mut reversed = m.clone();
    reversed.reverse();
    let reordered = OpticalCraftResponse::compile(&s, &reversed, None).unwrap();
    assert_eq!(baseline.footprints(), reordered.footprints());
    assert_eq!(baseline.feeds(), reordered.feeds());

    let mut changed_v1 = m.clone();
    changed_v1[0].data.v1_normal_t = 0.85;
    let v1 = OpticalCraftResponse::compile(&s, &changed_v1, None).unwrap();
    let mut changed_filament = m.clone();
    changed_filament[0].data.filament_beer_normal = 0.98;
    changed_filament[0].data.roughness = 0.7;
    let f = OpticalCraftResponse::compile(&s, &changed_filament, None).unwrap();
    assert_eq!(v1.budget(), baseline.budget());
    assert_eq!(f.budget(), baseline.budget());
    assert_eq!(v1.ledger(), baseline.ledger());
    assert_eq!(f.ledger(), baseline.ledger());
    let pixel = baseline
        .footprints()
        .iter()
        .position(|p| p.visible().is_some_and(|y| y.role == Role::Ground))
        .unwrap();
    assert_ne!(
        v1.footprints()[pixel].v1(),
        baseline.footprints()[pixel].v1()
    );
    assert_eq!(
        f.footprints()[pixel].v1(),
        baseline.footprints()[pixel].v1()
    );
    let view = ray(-25.);
    let light = ray(30.);
    assert_eq!(
        v1.sample_filament(view, light).unwrap(),
        baseline.sample_filament(view, light).unwrap()
    );
    assert_ne!(
        f.sample_filament(view, light).unwrap(),
        baseline.sample_filament(view, light).unwrap()
    );
    let h = baseline.footprints()[pixel].visible().unwrap();
    let direct = Filament {
        coverage: 1.,
        beer_normal: h.optics.filament_beer_normal,
        ior: h.optics.ior,
        roughness: h.optics.roughness,
        spread: h.optics.longitudinal_spread,
        axis_rad: Some(h.axis_rad as f32),
    }
    .sample(view, light)
    .unwrap();
    let actual = baseline.footprints()[pixel]
        .sample_filament(view, light)
        .unwrap();
    assert_eq!(actual.yarn, f64::from(direct.view.yarn));
    assert_eq!(actual.directional, f64::from(direct.directional.unwrap()));

    assert_eq!(
        OpticalCraftResponse::compile(&s, &m[..1], None).unwrap_err(),
        Error::MissingMaterial(m[1].key.clone())
    );
    let mut wrong_revision = m.clone();
    wrong_revision[0].key.revision += 1;
    assert_eq!(
        OpticalCraftResponse::compile(&s, &wrong_revision, None).unwrap_err(),
        Error::UnreferencedMaterial(wrong_revision[0].key.clone())
    );
    let mut duplicate = m.clone();
    duplicate.push(m[0].clone());
    assert_eq!(
        OpticalCraftResponse::compile(&s, &duplicate, None).unwrap_err(),
        Error::DuplicateMaterial(m[0].key.clone())
    );
    let mut extra = m.clone();
    extra.push(Asset {
        key: key("unrelated", 1),
        data: GROUND,
    });
    assert_eq!(
        OpticalCraftResponse::compile(&s, &extra, None).unwrap_err(),
        Error::UnreferencedMaterial(extra[2].key.clone())
    );
    for invalid in [
        MaterialOptics {
            v1_normal_t: f32::NAN,
            ..GROUND
        },
        MaterialOptics {
            filament_beer_normal: -0.1,
            ..GROUND
        },
        MaterialOptics { ior: 0.9, ..GROUND },
        MaterialOptics {
            roughness: 1.1,
            ..GROUND
        },
        MaterialOptics {
            longitudinal_spread: f32::INFINITY,
            ..GROUND
        },
    ] {
        let mut invalid_m = m.clone();
        invalid_m[0].data = invalid;
        assert_eq!(
            OpticalCraftResponse::compile(&s, &invalid_m, None).unwrap_err(),
            Error::InvalidMaterial(m[0].key.clone())
        );
    }
}

#[test]
fn static_support_is_disjoint_and_never_a_fabricated_energy_partition() {
    let p = program([0.04; 3]);
    let s = swatch(&p, vec![layer("holes", CraftIntent::Eyelet)], |_| Ok(0.5));
    let m = materials(&s);
    let mut fixed = vec![0.0; s.footprints().len()];
    let yarn = s.footprints().position(|p| p.is_some()).unwrap();
    let hole = s.footprints().position(|p| p.is_none()).unwrap();
    fixed[yarn] = 0.25;
    fixed[hole] = 0.9;
    let r = OpticalCraftResponse::compile(&s, &m, Some(&fixed)).unwrap();
    let mixed = &r.footprints()[yarn];
    let b = mixed.budget();
    assert_eq!(
        [
            b.geometric(),
            b.equivalent_aperture(),
            b.dynamic(),
            b.fixed(),
            b.hole()
        ],
        [1., 0.5, 0.5, 0.25, 0.25]
    );
    let v1 = mixed.v1();
    assert_eq!(
        v1.linear_channels(),
        [0.5, 0.5 * f64::from(GROUND.v1_normal_t), 0.25]
    );
    for mu in [0., 0.5, 1.] {
        close(
            v1.opacity(mu, 1.).unwrap(),
            0.25 + 0.5 * (1.0 - f64::from(GROUND.v1_normal_t).powf(1.0 / f64::from(mu.max(0.09)))),
            1e-14,
        );
        assert!(v1.checked_packed_opacity(mu, 1.).is_ok());
        let static_only = r.footprints()[hole].v1();
        assert_eq!(static_only.linear_channels(), [0., 0., 0.9]);
        assert_eq!(static_only.opacity(mu, 1.).unwrap(), 0.9);
        close(
            f64::from(static_only.checked_packed_opacity(mu, 1.).unwrap()),
            0.9,
            0.5 / 255.0 + 1e-7,
        );
    }
    assert_eq!(
        r.sample_filament(ray(0.), ray(30.)),
        Err(Error::UnknownStaticPartition)
    );
    assert_eq!(
        mixed.sample_filament(ray(0.), ray(30.)),
        Err(Error::UnknownStaticPartition)
    );
    assert_eq!(
        r.footprints()[hole].sample_filament(ray(0.), ray(30.)),
        Err(Error::UnknownStaticPartition)
    );
    let pure = compile(&s);
    let no_yarn = pure.footprints()[hole]
        .sample_filament(ray(0.), ray(30.))
        .unwrap();
    assert_eq!(
        [
            no_yarn.hole,
            no_yarn.yarn,
            no_yarn.reflected,
            no_yarn.residual,
            no_yarn.directional
        ],
        [1., 0., 0., 0., 0.]
    );
    assert_eq!(
        OpticalCraftResponse::compile(&s, &m, Some(&fixed[..1])).unwrap_err(),
        Error::FixedCoverageLength
    );
    for invalid in [0.50001, -0.1, f64::NAN] {
        fixed[yarn] = invalid;
        assert_eq!(
            OpticalCraftResponse::compile(&s, &m, Some(&fixed)).unwrap_err(),
            Error::InvalidSupport { pixel: yarn }
        );
    }
}

#[test]
fn joint_rgb8_packing_has_valid_channels_and_checks_nonlinear_grazing() {
    let p = program([0.04; 3]);
    let s = swatch(&p, vec![layer("hole", CraftIntent::Eyelet)], |_| Ok(0.5));
    let m = materials(&s);
    // Two independently rounded .5 channels would sum to 256. The actual
    // swatch has exactly half-aperture yarn support and permits a half fixed map.
    let fixed = s
        .footprints()
        .map(|p| if p.is_some() { 0.5 } else { 1.0 })
        .collect::<Vec<_>>();
    let r = OpticalCraftResponse::compile(&s, &m, Some(&fixed)).unwrap();
    assert_eq!(r.budget().hole(), 0.0);
    for pixel in r.footprints() {
        let v1 = pixel.v1();
        let a = v1.packed();
        let [c, t, b] = a.rgb;
        assert!(t <= c);
        assert!(u16::from(c) + u16::from(b) <= 255);
        assert_eq!(
            u16::from(c) - u16::from(t) + u16::from(b),
            u16::from(a.normal_alpha)
        );
        for (value, channel) in v1.linear_channels().into_iter().zip(a.rgb) {
            close(value, f64::from(channel) / 255., 1. / 255.);
        }
        close(
            v1.opacity(1., 1.).unwrap(),
            f64::from(a.normal_alpha) / 255.,
            0.5 / 255.,
        );
        assert!(v1.checked_packed_opacity(1., 1.).is_ok());
    }

    let full = swatch(&p, vec![], |_| unreachable!());
    let mut high_t = materials(&full);
    high_t[0].data.v1_normal_t = 0.999;
    let r = OpticalCraftResponse::compile(&full, &high_t, None).unwrap();
    let v1 = r
        .footprints()
        .iter()
        .find(|p| p.visible().is_some())
        .unwrap()
        .v1();
    assert_eq!(v1.packed().rgb, [255, 255, 0]);
    assert!(v1.checked_packed_opacity(1., 1.).is_ok());
    assert!(v1.opacity(0., 1.).unwrap() > 1. / 255.);
    assert_eq!(
        v1.checked_packed_opacity(0., 1.),
        Err(Error::QuantizationLoss)
    );
    assert_eq!(
        v1.checked_packed_opacity(f32::NAN, 1.),
        Err(Error::InvalidAngle)
    );
    assert_eq!(
        v1.checked_packed_opacity(0.5, -1.),
        Err(Error::InvalidAngle)
    );
}

#[test]
fn actual_craft_overlap_is_resolved_before_optics_and_revisions_are_distinct() {
    let mut p = program([0.04; 3]);
    // A stable asset ID can legitimately have two separately selected revisions.
    p.decoration.as_mut().unwrap().key.id = p.ground.key.id.clone();
    let jac = layer("jac", CraftIntent::Jacquard);
    let plate = layer("plate", CraftIntent::Plating);
    let j_then_p = swatch(&p, vec![jac.clone(), plate.clone()], |_| Ok(1.));
    let p_then_j = swatch(&p, vec![plate.clone(), jac.clone()], |_| Ok(1.));
    assert!(
        j_then_p
            .cells()
            .iter()
            .all(|c| c.selection == Selection::Plating)
    );
    assert!(
        p_then_j
            .cells()
            .iter()
            .all(|c| c.selection == Selection::Jacquard)
    );
    assert_eq!(
        p_then_j.geometry().ledger.feeds[0].mass.retained_g,
        Some(0.)
    );
    assert!(j_then_p.geometry().ledger.feeds[0].mass.retained_g.unwrap() > 0.);
    let j = compile(&p_then_j);
    let plate_r = compile(&j_then_p);
    assert_eq!(j.feeds()[0].key.id, j.feeds()[1].key.id);
    assert_ne!(j.feeds()[0].key.revision, j.feeds()[1].key.revision);
    assert_eq!(j.feeds()[0].visible_fraction, 0.);
    // The front carrier fully occludes the ground projection in this coupon,
    // but its retained ground yarn remains in the actual ledger.
    assert_eq!(plate_r.feeds()[0].visible_fraction, 0.);
    assert_eq!(plate_r.feeds()[0].optics, GROUND);
    assert!(plate_r.ledger().feeds[0].mass.retained_g.unwrap() > 0.);
    assert_eq!(j.ledger().feeds[0].mass.retained_g, Some(0.));
    let plate_materials = materials(&j_then_p);
    assert_eq!(
        OpticalCraftResponse::compile(&j_then_p, &plate_materials[1..], None).unwrap_err(),
        Error::MissingMaterial(plate_materials[0].key.clone())
    );
    assert!(
        j.footprints()
            .iter()
            .filter_map(|p| p.visible())
            .all(|y| y.key == j.feeds()[1].key && y.role == Role::Plating && y.optics == DECOR)
    );
    let tied =
        PatternLayers::try_new("sock".into(), Scope::Both, vec![], vec![jac, plate]).unwrap();
    let e = p
        .compile(
            &chart(),
            Window {
                start: [0, 0],
                count: [8, 8],
                boundary: Boundary::Periodic,
            },
            &tied,
            |r| Ok(if r.layer_id == "jac" { 1. } else { 0.5 }),
        )
        .unwrap_err();
    assert!(e.contains("ambiguous"));
}

#[test]
fn positive_support_mean_must_be_representable_before_rounding() {
    let p = program([0.04; 3]);
    let s = swatch(&p, vec![], |_| unreachable!());
    let m = materials(&s);
    let n = s.footprints().len();
    assert_eq!(n, 16384);
    let holes = s
        .footprints()
        .enumerate()
        .filter_map(|(i, p)| p.is_none().then_some(i))
        .take(2)
        .collect::<Vec<_>>();
    let mut fixed = vec![0.0; n];
    for bits in [1, 2, 8191, 8192, 16383] {
        fixed[holes[0]] = f64::from_bits(bits);
        assert_eq!(
            OpticalCraftResponse::compile(&s, &m, Some(&fixed)).unwrap_err(),
            Error::UnrepresentableSupportMean,
            "positive fixed bits {bits}"
        );
    }
    for (bits, mean_bits) in [(0, 0), (16384, 1), (16385, 1), (32768, 2)] {
        fixed[holes[0]] = f64::from_bits(bits);
        let r = OpticalCraftResponse::compile(&s, &m, Some(&fixed)).unwrap();
        assert_eq!(r.footprints()[holes[0]].budget().fixed().to_bits(), bits);
        assert_eq!(r.budget().fixed().to_bits(), mean_bits);
    }
    // Representability applies to the SUM of disjoint support, not to the
    // contributions in isolation. Two half-minimum averages form one minimum.
    fixed[holes[0]] = f64::from_bits(8192);
    fixed[holes[1]] = f64::from_bits(8192);
    let r = OpticalCraftResponse::compile(&s, &m, Some(&fixed)).unwrap();
    assert_eq!(r.budget().fixed().to_bits(), 1);
    fixed[holes[0]] = 0.25;
    fixed[holes[1]] = 0.5;
    let r = OpticalCraftResponse::compile(&s, &m, Some(&fixed)).unwrap();
    assert_eq!(r.budget().fixed(), 0.75 / n as f64);
}

#[test]
fn tiny_aperture_never_becomes_a_closed_filament_hit_or_disappears_from_mean() {
    let p = program([0.04; 3]);
    let s = swatch(&p, vec![layer("tiny", CraftIntent::Eyelet)], |_| {
        Ok(2.0_f64.powi(-30))
    });
    let r = compile(&s);
    let pixel = r
        .footprints()
        .iter()
        .find(|p| p.visible().is_some())
        .unwrap();
    let aperture = 2.0_f64.powi(-30);
    assert_eq!(pixel.budget().equivalent_aperture(), aperture);
    assert_eq!(pixel.budget().hole(), aperture);
    assert_eq!(pixel.budget().dynamic() as f32, 1.);
    assert_eq!(
        pixel.sample_filament(ray(0.), ray(30.)),
        Err(Error::UnrepresentableFilamentCoverage)
    );
    assert_eq!(
        r.sample_filament(ray(0.), ray(30.)),
        Err(Error::UnrepresentableFilamentCoverage)
    );
    // V1 keeps its separate f64 source and byte-step policy.
    assert_eq!(pixel.v1().linear_channels()[0], 1. - aperture);
    assert!(pixel.v1().checked_packed_opacity(1., 1.).is_ok());
    let normal = swatch(&p, vec![layer("normal", CraftIntent::Eyelet)], |_| {
        Ok(2.0_f64.powi(-20))
    });
    let n = compile(&normal);
    let pixel = n
        .footprints()
        .iter()
        .find(|p| p.visible().is_some())
        .unwrap();
    assert_eq!(
        pixel.sample_filament(ray(0.), ray(30.)).unwrap().hole,
        2.0_f64.powi(-20)
    );
    assert!(n.sample_filament(ray(0.), ray(30.)).is_ok());
    let solid = compile(&swatch(&p, vec![], |_| unreachable!()));
    assert_eq!(
        solid
            .footprints()
            .iter()
            .find(|p| p.visible().is_some())
            .unwrap()
            .sample_filament(ray(0.), ray(30.))
            .unwrap()
            .hole,
        0.
    );

    // One needle cell with the smallest actual f64 opening of a geometric
    // hit. Independent total G and C round to the same value, while this
    // direct category remains positive and representable.
    let sparse = swatch(&p, vec![layer("sparse", CraftIntent::Eyelet)], |r| {
        let [u, v] = r.source_uv;
        Ok(if u < 0.125 && v < 0.125 {
            2.0_f64.powi(-53)
        } else {
            0.
        })
    });
    let total = sparse
        .footprints()
        .flatten()
        .map(|hit| 1.0 - hit.coverage)
        .sum::<f64>();
    assert!(total > 0.);
    let r = compile(&sparse);
    assert_eq!(r.budget().geometric(), r.budget().dynamic());
    assert_eq!(
        r.budget().equivalent_aperture(),
        total / r.footprints().len() as f64
    );
    assert!(r.budget().equivalent_aperture() > 0.);
    println!(
        "sparse true aperture mean={:.17e}, G-C subtraction=0",
        r.budget().equivalent_aperture()
    );
}

#[test]
fn tiny_positive_yarn_cannot_be_reported_as_a_fully_open_filament_hit() {
    let p = program([0.04; 3]);
    let run = |aperture| {
        swatch(&p, vec![layer("eyelet", CraftIntent::Eyelet)], |_| {
            Ok(aperture)
        })
    };
    let sample = run(1. - 2.0_f64.powi(-53));
    let r = compile(&sample);
    let pixel = r
        .footprints()
        .iter()
        .find(|f| f.visible().is_some())
        .unwrap();
    let dynamic = 2.0_f64.powi(-53);
    assert_eq!(pixel.budget().dynamic(), dynamic);
    assert_eq!(pixel.budget().hole(), 1. - dynamic);
    let coverage = pixel.budget().dynamic() as f32;
    assert!(coverage > 0.);
    assert_eq!(1.0_f32 - coverage, 1.);
    assert_eq!(
        pixel.sample_filament(ray(0.), ray(30.)),
        Err(Error::UnrepresentableFilamentCoverage)
    );
    assert_eq!(
        r.sample_filament(ray(0.), ray(30.)),
        Err(Error::UnrepresentableFilamentCoverage)
    );
    assert_eq!(pixel.v1().linear_channels()[0], dynamic);
    assert!(pixel.v1().checked_packed_opacity(1., 1.).is_ok());

    for (source_dynamic, expected_hole) in [
        (0., 1.),
        (1., 0.),
        (2.0_f64.powi(-20), 1. - 2.0_f64.powi(-20)),
    ] {
        let s = run(1. - source_dynamic);
        let r = compile(&s);
        let pixel = r
            .footprints()
            .iter()
            .find(|f| f.visible().is_some())
            .unwrap();
        assert_eq!(pixel.budget().dynamic(), source_dynamic);
        let response = pixel.sample_filament(ray(0.), ray(30.)).unwrap();
        assert_eq!(response.hole, expected_hole);
        if source_dynamic == 0. {
            assert_eq!(
                [
                    response.yarn,
                    response.reflected,
                    response.residual,
                    response.directional
                ],
                [0.; 4]
            );
        } else {
            assert!(response.yarn > 0. && response.reflected > 0.);
        }
    }
}

/// Fixed, synthetic #195 hand-off for the opt-in native material coupon.
/// Always checks the full source/packing contract; only writes a new file
/// when explicitly invoked with the export environment variable.
#[test]
fn native_craft_fixture_export() {
    use std::{fmt::Write as _, fs::OpenOptions, io::Write as _};

    let black = program([0.04; 3]);
    let red = program([0.8, 0.1, 0.08]);
    let base = swatch(&black, vec![], |_| unreachable!());
    let dye = swatch(&black, vec![print("dye", [0.8, 0.1, 0.08])], |r| {
        Ok(
            if (r.source_uv[0] - 0.5).abs() + (r.source_uv[1] - 0.5).abs() < 0.4 {
                1.
            } else {
                0.
            },
        )
    });
    let jac = motif(&black, CraftIntent::Jacquard);
    let plate = motif(&red, CraftIntent::Plating);
    let eyelet = motif(&black, CraftIntent::Eyelet);
    let half = swatch(&black, vec![layer("half", CraftIntent::Eyelet)], |_| {
        Ok(0.5)
    });
    let open = swatch(&black, vec![layer("open", CraftIntent::Eyelet)], |_| {
        Ok(1.0)
    });
    let mut inactive = layer("off", CraftIntent::Jacquard);
    inactive.enabled = false;
    let off = swatch(&black, vec![inactive], |_| {
        panic!("disabled craft requested")
    });
    let fixed = half
        .footprints()
        .map(|hit| 1. - hit.map_or(0., |h| h.coverage))
        .collect::<Vec<_>>();

    let mut rows = String::from("reachin-native-craft-fixture-v1\t128\n");
    let original = compile(&base);
    let mut written = 0;
    for (name, source, fixed) in [
        ("plain", &base, None),
        ("print", &dye, None),
        ("same-color-jacquard", &jac, None),
        ("contrast-plating", &plate, None),
        ("equivalent-eyelet", &eyelet, None),
        ("half-aperture", &half, None),
        ("full-aperture", &open, None),
        ("disabled", &off, None),
        ("declared-fixed", &half, Some(fixed.as_slice())),
    ] {
        let r = OpticalCraftResponse::compile(source, &materials(source), fixed).unwrap();
        assert_eq!(r.side(), 128);
        assert_eq!(r.feeds()[0].role, Role::Ground);
        if let Some(feed) = r.feeds().get(1) {
            assert_eq!(feed.role, Role::Plating);
        }
        if matches!(
            name,
            "plain"
                | "print"
                | "equivalent-eyelet"
                | "half-aperture"
                | "full-aperture"
                | "disabled"
                | "declared-fixed"
        ) {
            assert_eq!(source.geometry().routes, base.geometry().routes);
            assert_eq!(r.ledger(), original.ledger());
            assert_eq!(r.size_mm(), original.size_mm());
        }
        if matches!(name, "print" | "disabled") {
            for (old, new) in original.footprints().iter().zip(r.footprints()) {
                assert_eq!(old.budget(), new.budget());
                assert_eq!(old.v1(), new.v1());
                assert_eq!(
                    old.visible()
                        .map(|v| (&v.key, v.role, v.axis_rad, v.optics)),
                    new.visible()
                        .map(|v| (&v.key, v.role, v.axis_rad, v.optics)),
                );
            }
        }
        if name == "print" {
            assert_ne!(r.mean_linear_tint(), original.mean_linear_tint());
        }
        if name == "disabled" {
            assert_eq!(r.footprints(), original.footprints());
        }
        let b = r.budget();
        let [w, h, thickness] = r.size_mm();
        writeln!(
            rows,
            "case\t{name}\t{w}\t{h}\t{thickness}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            r.ledger().retained_gsm.unwrap(),
            b.geometric(),
            b.dynamic(),
            b.fixed(),
            b.hole(),
            r.feeds()[0].visible_fraction,
            r.feeds().get(1).map_or(0., |feed| feed.visible_fraction),
        )
        .unwrap();
        for (idx, pixel) in r.footprints().iter().enumerate() {
            let b = pixel.budget();
            let v1 = pixel.v1();
            let a = v1.packed();
            assert_eq!(b.dynamic() + b.fixed() + b.hole(), 1.);
            assert_eq!(b.dynamic() + b.equivalent_aperture(), b.geometric());
            let [cov, trans, stat] = a.rgb;
            let (role, rgb, axis, t0, roughness) =
                pixel.visible().map_or((0, [0.; 3], 0., 1., 0.5), |y| {
                    let feed = match y.role {
                        Role::Ground => 1,
                        Role::Plating => 2,
                        _ => panic!("unexpected fixture role"),
                    };
                    assert_eq!(y.key, source.slots()[feed - 1].key);
                    (
                        feed,
                        y.linear_rgb,
                        y.axis_rad,
                        f64::from(y.optics.v1_normal_t),
                        f64::from(y.optics.roughness),
                    )
                });
            let [red, green, blue] = rgb;
            let packed_alpha =
                [0., 45., 75.].map(|angle| v1.checked_packed_opacity(ray(angle)[2], 1.0).unwrap());
            writeln!(
                rows,
                "texel\t{idx}\t{}\t{}\t{}\t{}\t{cov}\t{trans}\t{stat}\t{}\t{role}\t{red}\t{green}\t{blue}\t{axis}\t{t0}\t{roughness}\t{}\t{}\t{}",
                b.geometric(), b.dynamic(), b.fixed(), b.hole(), a.normal_alpha,
                packed_alpha[0], packed_alpha[1], packed_alpha[2],
            )
            .unwrap();
        }
        written += 1;
    }
    assert_eq!(written, 9);
    if let Some(path) = std::env::var_os("REACHIN_NATIVE_CRAFT_FIXTURE") {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap();
        file.write_all(rows.as_bytes()).unwrap();
        file.sync_all().unwrap();
        println!(
            "NATIVE_CRAFT_FIXTURE_PASS cases={written} side=128 bytes={}",
            rows.len()
        );
    }
}
