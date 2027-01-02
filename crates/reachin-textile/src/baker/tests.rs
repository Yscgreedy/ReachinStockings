use super::*;

fn previous_reinforcement(u: f32, v: f32, [toe, heel]: [bool; 2]) -> [f32; 2] {
    let u_wrap = u.rem_euclid(1.0);
    let toe_mask = if toe {
        let toe_s = 1.0 - smoothstep(0.020, 0.056, v);
        let toe_front = 0.45 + 0.55 * smoothstep(-0.35, 0.25, (u_wrap * TAU).cos());
        toe_s * toe_front
    } else {
        0.0
    };
    let heel_mask = if heel {
        let t = ((v - 0.025) / 0.075).clamp(0.0, 1.0);
        let heel_w = 0.16 + (0.075 - 0.16) * t;
        let dx = (u_wrap - 0.5).abs() / heel_w;
        let dy = (v - 0.052) / 0.044;
        let d_heel = (dx * dx + dy * dy).sqrt();
        1.0 - smoothstep(0.62, 1.02, d_heel)
    } else {
        0.0
    };
    [toe_mask, heel_mask].map(|w| if w > 0.001 { w } else { 0.0 })
}

#[test]
fn shared_reinforcement_preserves_512_texel_bakes() {
    let fixture = include_str!("../../../../validation/asset-v1/black.rsk.json");
    let mut recipe = Recipe::from_json(fixture).unwrap();
    let w = recipe.export.macro_resolution;
    assert_eq!(w, 512);
    for (open_toe, enabled) in [
        (false, [true, true]),
        (true, [true, true]),
        (false, [true, false]),
        (false, [false, true]),
        (false, [false, false]),
    ] {
        recipe.silhouette.open_toe = open_toe;
        [recipe.textile.reinforced_toe, recipe.textile.reinforced_heel] = enabled;
        let mut old_optics = vec![0; (w * w * 3) as usize];
        let mut new_optics = old_optics.clone();
        let old = bake_textile_maps_inner::<true>(
            &recipe, |_| 1.35, &mut old_optics, |_, _| {}, previous_reinforcement,
            None, None, None,
        );
        let check_weights = |u, v, enabled| {
            let actual = reinforcement_weights(u, v, enabled);
            assert_eq!(actual.map(f32::to_bits), previous_reinforcement(u, v, enabled).map(f32::to_bits));
            actual
        };
        let new = bake_textile_maps_inner::<true>(
            &recipe, |_| 1.35, &mut new_optics, |_, _| {}, check_weights,
            None, None, None,
        );
        for (a, b) in [
            (&old.base_color, &new.base_color),
            (&old.normal, &new.normal),
            (&old.orm, &new.orm),
            (&old.denier_stretch_alpha, &new.denier_stretch_alpha),
            (&old.body_occlusion_mask, &new.body_occlusion_mask),
            (&old.micro_detail_normal, &new.micro_detail_normal),
        ] {
            assert!(a.pixels == b.pixels, "baked image differs at {open_toe:?} {enabled:?}");
        }
        assert!(old.displacement_u16 == new.displacement_u16);
        assert!(old_optics == new_optics);
    }
}

#[test]
fn strain_equal_area_distinguishes_opening_without_double_stretch() {
    let mut r = clean_optics_recipe(WeaveType::PlainSheerNylon);
    let mut spec = reachin_core::industrial::IndustrialSpec::parse(include_str!(
        "../../../../docs/industrial-v1.json"
    ))
    .unwrap();
    // Resolve 16 x 24 stitches without changing length per unit area.
    spec.relaxed_circumference_mm = 160. / spec.wales_per_cm;
    spec.relaxed_length_mm = 240. / spec.courses_per_cm;
    r.industrial = spec;
    let sample = |recipe: &Recipe, hoop: f32, axial: f32| {
        bake_with_field(
            recipe,
            |_| 2.,
            |_, row| {
                row.fill(Strain {
                    hoop,
                    axial,
                    shear: 0.,
                    area: hoop * axial,
                })
            },
            true,
        )
        .unwrap()
    };
    let (a, oa) = sample(&r, 1.5, 1.);
    let (b, ob) = sample(&r, 1., 1.5);
    assert!(a.normal.pixels != b.normal.pixels);
    let oa = oa.unwrap();
    let ob = ob.unwrap();
    assert!(oa.pixels_rgb != ob.pixels_rgb);
    check_normal_incidence(&a, &oa);
    check_normal_incidence(&b, &ob);
    for (x, y) in a
        .denier_stretch_alpha
        .pixels
        .as_chunks::<4>().0.iter()
        .zip(b.denier_stretch_alpha.pixels.as_chunks::<4>().0)
    {
        assert_eq!(x[1], y[1]);
    }
    let mut loaded = r.clone();
    loaded.industrial.tension =
        reachin_core::industrial::IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap().tension;
    let (first, first_optics) = sample(&loaded, 1.5, 1.);
    check_normal_incidence(&first, &first_optics.unwrap());
    loaded.industrial.tension.as_mut().unwrap().previous_peak = [2.5; 2];
    let (returned, _) = sample(&loaded, 1.5, 1.);
    assert!(first.normal.pixels != returned.normal.pixels);
    assert!(first.orm.pixels != returned.orm.pixels);
    let (again, oc) = sample(&r, 1.5, 1.);
    assert!(again.denier_stretch_alpha.pixels == a.denier_stretch_alpha.pixels);
    assert!(oc.unwrap().pixels_rgb == oa.pixels_rgb);
    let spec = &mut r.industrial;
    spec.components[1].filaments=7;
    let (seven, seven_optics)=sample(&r,1.5,1.);
    assert!(seven.orm.pixels!=a.orm.pixels);
    assert!(seven_optics.unwrap().pixels_rgb!=oa.pixels_rgb);
    r.industrial.scy=None;
    let (legacy, plain)=sample(&r,1.5,1.);
    assert!(legacy.normal.pixels!=seven.normal.pixels);
    check_normal_incidence(&legacy,&plain.unwrap());
}

fn clean_optics_recipe(weave: WeaveType) -> Recipe {
    let mut recipe = Recipe::default();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.silhouette.s_start = 0.0;
    recipe.silhouette.s_end = 1.0;
    recipe.silhouette.open_toe = false;
    recipe.silhouette.back_seam = false;
    recipe.textile.weave_type = weave;
    recipe.industrial.relaxed_circumference_mm = 240.0;
    recipe.textile.yarn_variation = 0.0;
    recipe.textile.reinforced_toe = false;
    recipe.textile.reinforced_heel = false;
    recipe.textile.reinforced_gusset = false;
    recipe.textile.pattern = PatternType::None;
    recipe.textile.damage_runs = 0.0;
    recipe
}

fn evaluate_optics(rgb: [f32; 3], ndotv: f32, beta: f32) -> f32 {
    crate::optics::opacity_v1(Some(rgb), 0.0, ndotv, beta)
}

fn unpack_optics(rgb: [u8; 3]) -> [f32; 3] {
    rgb.map(|c| c as f32 / 255.0)
}

fn check_normal_incidence(maps: &BakedTextureSet, optics: &BakedOpticsV1) {
    assert_eq!(
        [optics.width, optics.height],
        [maps.base_color.width, maps.base_color.height]
    );
    assert_eq!(
        optics.pixels_rgb.len() / 3,
        maps.base_color.pixels.len() / 4
    );
    for ([r, g, b], rgba) in optics
        .pixels_rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(maps.base_color.pixels.as_chunks::<4>().0)
    {
        assert!(g <= r);
        assert!(u16::from(*b) + u16::from(*r) <= 255);
        let opacity = evaluate_optics(unpack_optics([*r, *g, *b]), 1.0, 1.05);
        assert!((opacity * 255.0 - f32::from(rgba[3])).abs() <= 1.0 + 1e-4);
        assert!(
            (i32::from(*b) + i32::from(*r) - i32::from(*g) - i32::from(rgba[3])).abs() <= 1
        );
    }
}

#[test]
fn optics_v1_denier_stretch_angle_are_separate_on_clean_sheer() {
    let mut recipe = clean_optics_recipe(WeaveType::PlainSheerNylon);
    let beta = OpenPbrSurface::from_recipe(&recipe)
        .stocking_ext
        .fresnel_beta;
    let mut normal_opacity = [[0.0; 4]; 3];
    for (row, stretch) in normal_opacity.iter_mut().zip([1.0, 1.5, 2.0]) {
        let mut first_coverage = None;
        for (value, denier) in row.iter_mut().zip([5.0, 20.0, 80.0, 120.0]) {
            recipe.textile.denier = denier;
            let (maps, footprint) =
                bake_textile_maps_with_optics_v1(&recipe, |_| stretch).unwrap();
            check_normal_incidence(&maps, &footprint);
            let mut coverage = Vec::with_capacity(256 * 256);
            let mut sum = 0.0;
            for &encoded in footprint.pixels_rgb.as_chunks::<3>().0 {
                let rgb = unpack_optics(encoded);
                coverage.push(encoded[0]);
                assert_eq!(encoded[2], 0);
                let normal = evaluate_optics(rgb, 1.0, beta);
                let oblique = evaluate_optics(rgb, 0.5, beta);
                let grazing = evaluate_optics(rgb, 0.25, beta);
                assert!(normal <= oblique + 1e-6 && oblique <= grazing + 1e-6);
                assert!(grazing <= rgb[0] + 1e-6);
                sum += normal;
            }
            if let Some(first) = &first_coverage {
                assert_eq!(
                    &coverage, first,
                    "changing denier must not create or fill holes"
                );
            } else {
                first_coverage = Some(coverage);
            }
            *value = sum / (256.0 * 256.0);
        }
    }
    for row in normal_opacity {
        assert!(row.windows(2).all(|pair| pair[0] < pair[1]), "{row:?}");
    }
    for i in 0..4 {
        assert!(normal_opacity[0][i] > normal_opacity[1][i]);
        assert!(normal_opacity[1][i] > normal_opacity[2][i]);
    }
}

#[test]
fn optics_v1_fishnet_holes_and_legacy_overrides_survive_grazing() {
    let mut recipe = clean_optics_recipe(WeaveType::Fishnet);
    recipe.textile.denier = 120.0;
    let (maps, footprint) = bake_textile_maps_with_optics_v1(&recipe, |_| 1.5).unwrap();
    check_normal_incidence(&maps, &footprint);
    let mut empty = 0;
    let mut cord = 0;
    for (&rgb, rgba) in footprint
        .pixels_rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(maps.base_color.pixels.as_chunks::<4>().0)
    {
        assert_eq!(rgb, [rgba[3], 0, 0]);
        let opacity = evaluate_optics(unpack_optics(rgb), 0.25, 0.95);
        assert_eq!(opacity, rgb[0] as f32 / 255.0);
        if rgb[0] == 0 {
            empty += 1;
        } else {
            cord += 1;
        }
    }
    assert!(
        empty > 1000 && cord > 1000,
        "{empty} holes, {cord} cord texels"
    );

    let mut recipe = reachin_core::find_preset("ripped_fishnet_punk").unwrap();
    recipe.silhouette.lace_welt = true;
    recipe.textile.damage_runs = 0.42;
    recipe.textile.damage_seed = 17;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.silhouette.open_toe = true;
    recipe.silhouette.s_start = 0.0;
    let [lo, hi] = recipe.silhouette.coverage_bounds();
    let (maps, footprint) = bake_textile_maps_with_optics_v1(&recipe, |_| 1.3).unwrap();
    check_normal_incidence(&maps, &footprint);
    let mut dynamic = 0;
    let mut fallback = 0;
    for (y, row) in footprint.pixels_rgb.as_chunks::<{ 256 * 3 }>().0.iter().enumerate() {
        let v = 1.0 - (y as f32 + 0.5) / 256.0;
        for (x, &rgb) in row.as_chunks::<3>().0.iter().enumerate() {
            if !(lo..=hi).contains(&v) {
                assert_eq!(rgb, [0, 0, 0]);
            }
            if rgb[2] > 0 {
                assert_eq!(&rgb[..2], &[0, 0]);
                assert_eq!(rgb[2], maps.base_color.pixels[(y * 256 + x) * 4 + 3]);
                assert_eq!(
                    evaluate_optics(unpack_optics(rgb), 0.25, 0.95),
                    unpack_optics(rgb)[2]
                );
                fallback += 1;
            } else if rgb[0] > 0 {
                dynamic += 1;
            }
        }
    }
    assert!(
        fallback > 0 && dynamic > 0,
        "{fallback} static, {dynamic} dynamic texels"
    );
}

#[test]
fn optics_v1_filters_static_alpha_across_holes_and_legacy_zones() {
    // A 2x2 footprint mixing a pure hole, a legacy overlay, thin yarn and opaque cord.
    let texels = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.8],
        [0.4, 0.3, 0.0],
        [0.7, 0.0, 0.0],
    ];
    let sample = std::array::from_fn(|channel| {
        texels.iter().map(|pixel| pixel[channel]).sum::<f32>() * 0.25
    });
    let mean = texels
        .iter()
        .map(|&pixel| evaluate_optics(pixel, 1.0, 1.0))
        .sum::<f32>()
        * 0.25;
    assert!((evaluate_optics(sample, 1.0, 1.0) - mean).abs() < 1e-6);
    let oblique = evaluate_optics(sample, 0.25, 1.0);
    assert!(oblique >= mean && oblique <= sample[0] + sample[2] + 1e-6);
}

#[test]
fn baked_welt_obeys_the_silhouette_cut_and_top_height() {
    use reachin_core::CutType;

    let mut recipe = Recipe::default();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.silhouette.back_seam = false;

    for lace_welt in [false, true] {
        recipe.silhouette.lace_welt = lace_welt;
        for (s_end, expected_welt) in [(0.97, true), (0.98, false), (1.0, false)] {
            recipe.silhouette.s_end = s_end;
            recipe.silhouette.cut_type = CutType::ThighHigh;
            assert_eq!(recipe.silhouette.has_welt(), expected_welt);
            let thigh_high = bake_textile_maps(&recipe);

            // Same trim and textile; pantyhose cuts never add a welt.
            recipe.silhouette.cut_type = CutType::Pantyhose;
            assert!(!recipe.silhouette.has_welt());
            let no_welt = bake_textile_maps(&recipe);

            let alpha_changed = thigh_high
                .base_color
                .pixels
                .iter()
                .skip(3)
                .step_by(4)
                .zip(no_welt.base_color.pixels.iter().skip(3).step_by(4))
                .any(|(a, b)| a != b);
            assert_eq!(alpha_changed, expected_welt, "{s_end}, lace={lace_welt}");
            assert_eq!(
                thigh_high.displacement_u16 != no_welt.displacement_u16,
                expected_welt,
                "{s_end}, lace={lace_welt}"
            );
        }
    }
}

#[test]
fn texture_coverage_uses_the_same_open_toe_and_hem_as_the_mesh() {
    let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
    recipe.silhouette.open_toe = true;
    recipe.silhouette.s_start = 0.0;
    recipe.silhouette.s_end = 0.08;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let [lo, hi] = recipe.silhouette.coverage_bounds();
    let maps = bake_textile_maps(&recipe);
    let size = maps.base_color.width as usize;
    let mut visible = false;
    for (y, row) in maps.base_color.pixels.chunks_exact(size * 4).enumerate() {
        let v = 1.0 - (y as f32 + 0.5) / size as f32;
        for rgba in row.as_chunks::<4>().0 {
            if (lo..=hi).contains(&v) {
                visible |= rgba[3] > 0;
            } else {
                assert_eq!(rgba[3], 0, "coverage outside the cut at v={v}");
            }
        }
    }
    assert!(visible);
}

#[test]
fn stretch_opens_knits_and_narrows_the_gloss_lobe() {
    let mut r = Recipe::default();
    r.export.macro_resolution = 256;
    r.export.micro_resolution = 64;
    r.silhouette.back_seam = false;
    r.textile.yarn_variation = 0.0;
    for weave in [WeaveType::PlainSheerNylon, WeaveType::MicroRib] {
        r.textile.weave_type = weave;
        let mut last = [256.0; 3];
        for ratio in [0.70, 1.0, 1.6] {
            let baked = bake_textile_maps_with_stretch(&r, |_| 1.3 * ratio);
            let mean = |img: &BakedImage, channel: usize| {
                let row = &img.pixels.as_chunks::<4>().0[128 * 256..129 * 256];
                row.iter().map(|p| p[channel] as f32).sum::<f32>() / 256.0
            };
            let values = [
                mean(&baked.base_color, 3),
                mean(&baked.orm, 1),
                mean(&baked.denier_stretch_alpha, 2),
            ];
            assert_eq!(values[0], mean(&baked.denier_stretch_alpha, 3));
            assert!(
                values.iter().zip(last).all(|(&v, prev)| v < prev),
                "{weave:?}, {ratio}: {values:?}"
            );
            last = values;
        }
    }
}

#[test]
fn fractional_weave_scales_join_on_both_axes() {
    for weave in WeaveType::ALL {
        let sample = |x, y| {
            let (a, b, c, d, e, _) =
                eval_micro_weave(weave, x, y, 37.45, Fit::legacy(1.62), 1024, 0.0);
            [a, b, c, d, e]
        };
        for i in 0..50 {
            let t = i as f32 / 50.0;
            for (a, b) in [
                (sample(0.0, t), sample(1.0, t)),
                (sample(t, 0.0), sample(t, 1.0)),
            ] {
                for (x, y) in a.into_iter().zip(b) {
                    assert!((x - y).abs() < 0.0001, "{weave:?}: {x} vs {y}");
                }
            }
        }
    }
}

#[test]
fn custom_dye_relief_and_grain_have_independent_effects() {
    let mut r = Recipe::default();
    r.export.macro_resolution = 256;
    r.export.micro_resolution = 64;
    r.silhouette.s_start = 0.2;
    r.silhouette.s_end = 0.7;
    r.textile.base_color = [1.0, 0.0, 0.0];
    r.textile.top_color = Some([0.0, 0.0, 1.0]);
    r.textile.yarn_variation = 0.0;
    r.textile.fiber_relief = 0.0;
    let flat = bake_textile_maps(&r);
    let pixel = |y: usize| &flat.base_color.pixels[y * 1024..y * 1024 + 3];
    assert_eq!(pixel(204), [255, 0, 0]);
    assert_eq!(pixel(77), [0, 0, 255]);
    assert!(
        flat.micro_detail_normal
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [128, 128, 255, 255])
    );
    r.textile.fiber_relief = 1.5;
    let raised = bake_textile_maps(&r);
    assert_eq!(flat.base_color.pixels, raised.base_color.pixels);
    assert_ne!(flat.normal.pixels, raised.normal.pixels);
    assert_ne!(flat.displacement_u16, raised.displacement_u16);
    r.textile.yarn_variation = 1.0;
    let varied = bake_textile_maps(&r);
    assert_ne!(raised.orm.pixels, varied.orm.pixels);
    assert_ne!(raised.base_color.pixels, varied.base_color.pixels);
    assert!(
        varied
            .orm
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[2] == 0)
    );
    r.textile.pattern = PatternType::PolkaDot;
    r.textile.pattern_color = Some([0.0, 1.0, 0.0]);
    r.textile.pattern_opacity = 1.0;
    let dots = bake_textile_maps(&r);
    assert!(
        dots.base_color
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3] == [0, 255, 0] && p[3] > 0)
    );
    assert_eq!(
        dots.base_color.pixels,
        bake_textile_maps(&r).base_color.pixels
    );
}

#[test]
fn highlight_maps_preserve_optics_and_unrelated_channels() {
    let mut r = Recipe::default();
    r.export.macro_resolution = 256;
    r.export.micro_resolution = 64;
    r.textile.specular_roughness_override = Some(0.4);
    let bake = |r: &Recipe| bake_textile_maps_with_optics_v1(r, |_| 1.1).unwrap();
    let (base, optics) = bake(&r);
    let axis = |m: &BakedTextureSet| m.micro_knit_axis.as_ref().unwrap().pixels.clone();
    for mode in ["rotation", "period", "flat", "uniform", "isotropic"] {
        let mut edited = r.clone();
        match mode {
            "rotation" => edited.textile.axis_rotation_override = Some(0.5),
            "period" => edited.textile.axis_rotation_override = Some(1.0),
            "flat" => edited.textile.micro_normal_override = Some(0.0),
            "uniform" => edited.textile.roughness_variation_override = Some(0.0),
            _ => edited.textile.anisotropy_override = Some(0.0),
        }
        let (m, o) = bake(&edited);
        assert_eq!(o.pixels_rgb, optics.pixels_rgb);
        assert_eq!(m.normal.pixels, base.normal.pixels);
        assert_eq!(m.base_color.pixels, base.base_color.pixels);
        assert_eq!(m.displacement_u16, base.displacement_u16);
        if mode == "rotation" {
            assert_ne!(axis(&m), axis(&base));
            for (a, b) in axis(&m).as_chunks::<4>().0.iter().zip(axis(&base).as_chunks::<4>().0) {
                assert_eq!(a[2..], b[2..]);
                for c in 0..2 {
                    assert!((a[c] as i32 + b[c] as i32 - 256).abs() <= 1);
                }
            }
        } else {
            assert_eq!(axis(&m), axis(&base));
        }
        if mode == "flat" {
            assert!(
                m.micro_detail_normal
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|&p| p == [128, 128, 255, 255])
            );
            assert_ne!(
                m.micro_detail_normal.pixels,
                base.micro_detail_normal.pixels
            );
        } else {
            assert_eq!(
                m.micro_detail_normal.pixels,
                base.micro_detail_normal.pixels
            );
        }
        if mode == "uniform" {
            assert_ne!(m.orm.pixels, base.orm.pixels);
            for (a, b) in m
                .orm
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(base.orm.pixels.as_chunks::<4>().0)
            {
                assert_eq!(*a, [b[0], 102, b[2], b[3]]);
            }
        } else {
            assert_eq!(m.orm.pixels, base.orm.pixels);
        }
    }
}

#[test]
fn bake_produces_expected_sizes_and_normal_flip() {
    let mut r_dx = Recipe::default();
    r_dx.export.macro_resolution = 256;
    r_dx.export.micro_resolution = 64;
    r_dx.export.normal_convention = NormalConvention::DirectX;

    let mut r_gl = r_dx.clone();
    r_gl.export.normal_convention = NormalConvention::OpenGL;

    let b_dx = bake_textile_maps(&r_dx);
    let b_gl = bake_textile_maps(&r_gl);

    assert_eq!(b_dx.base_color.width, 256);
    assert_eq!(b_dx.micro_detail_normal.width, 64);
    let axis = &b_dx.micro_knit_axis.as_ref().unwrap().pixels;
    assert_eq!(axis, &b_gl.micro_knit_axis.as_ref().unwrap().pixels);
    assert_eq!(axis.len(), 64 * 64 * 4);
    assert!(axis.as_chunks::<4>().0.iter().any(|p| p[1].abs_diff(128) > 32));
    assert_eq!(b_dx.body_occlusion_mask.width, 256);
    assert_eq!(b_dx.displacement_width, 256);
    assert_eq!(b_dx.displacement_height, 256);
    assert_eq!(b_dx.displacement_u16.len(), 256 * 256);

    // Find at least one micro-normal pixel where Y differs between DirectX and OpenGL.
    let (dx_chunks, _) = b_dx.micro_detail_normal.pixels.as_chunks::<4>();
    let (gl_chunks, _) = b_gl.micro_detail_normal.pixels.as_chunks::<4>();
    let diff_count = dx_chunks
        .iter()
        .zip(gl_chunks.iter())
        .filter(|(a, b)| a[1] != b[1])
        .count();
    assert!(diff_count > 100, "DirectX and OpenGL normal Y must differ");
}

#[test]
fn fishnet_and_occlusion_mask_have_variation() {
    let mut r = Recipe::default();
    r.export.macro_resolution = 256;
    r.export.micro_resolution = 64;
    r.textile.weave_type = WeaveType::Fishnet;
    let baked = bake_textile_maps(&r);

    let (occ_chunks, _) = baked.body_occlusion_mask.pixels.as_chunks::<4>();
    let has_zero = occ_chunks.iter().any(|p| p[0] == 0);
    let has_solid = occ_chunks.iter().any(|p| p[0] > 200);
    assert!(has_zero && has_solid, "fishnet occlusion mask must contain holes and strands");

    let min_d = baked.displacement_u16.iter().copied().min().unwrap();
    let max_d = baked.displacement_u16.iter().copied().max().unwrap();
    assert!(max_d > min_d + 4000, "displacement must capture knot & lace relief");
}

#[test]
fn patterns_modify_base_color_occlusion_and_displacement() {
    let mut base_recipe = Recipe::default();
    base_recipe.export.macro_resolution = 256;
    base_recipe.export.micro_resolution = 64;
    base_recipe.textile.pattern = PatternType::None;
    let baseline = bake_textile_maps(&base_recipe);

    for pattern in [
        PatternType::TopStripes,
        PatternType::PolkaDot,
        PatternType::Argyle,
        PatternType::HeartMotif,
        PatternType::DiamondJacquard,
        PatternType::EyeletLace,
    ] {
        let mut r = base_recipe.clone();
        r.textile.pattern = pattern;
        r.textile.pattern_scale = 1.25;
        r.textile.pattern_opacity = 0.9;
        let baked = bake_textile_maps(&r);

        let disp_diffs = baseline
            .displacement_u16
            .iter()
            .zip(baked.displacement_u16.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            disp_diffs > 100,
            "{pattern:?} should alter Displacement16 buffer (diffs={disp_diffs})"
        );

        let (occ_base, _) = baseline.body_occlusion_mask.pixels.as_chunks::<4>();
        let (occ_pat, _) = baked.body_occlusion_mask.pixels.as_chunks::<4>();
        let occ_diffs = occ_base
            .iter()
            .zip(occ_pat.iter())
            .filter(|(a, b)| a[0] != b[0])
            .count();
        assert!(
            occ_diffs > 50,
            "{pattern:?} should alter BodyOcclusionMask (diffs={occ_diffs})"
        );

        if pattern == PatternType::EyeletLace {
            let (bc_pat, _) = baked.base_color.pixels.as_chunks::<4>();
            let [s_start, s_end] = r.silhouette.coverage_bounds();
            let mut min_a = 255u8;
            let mut max_a = 0u8;
            for y in 0..256u32 {
                let v = 1.0 - (y as f32 + 0.5) / 256.0;
                if v < s_start + 0.05 || v > s_end - r.silhouette.welt_height - 0.05 {
                    continue;
                }
                for x in 0..256u32 {
                    let a = bc_pat[(y * 256 + x) as usize][3];
                    min_a = min_a.min(a);
                    max_a = max_a.max(a);
                }
            }
            assert!(
                min_a < 64 && max_a > 178,
                "EyeletLace must have open voids (<64) and solid strands (>178), got min={min_a} max={max_a}"
            );
        } else if pattern == PatternType::DiamondJacquard {
            // Tone-on-tone jacquard alters normal/density without forcing contrast dye.
            let (n_base, _) = baseline.normal.pixels.as_chunks::<4>();
            let (n_pat, _) = baked.normal.pixels.as_chunks::<4>();
            let n_diffs = n_base
                .iter()
                .zip(n_pat.iter())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                n_diffs > 500,
                "DiamondJacquard should alter baked normals (diffs={n_diffs})"
            );
        } else {
            let (bc_base, _) = baseline.base_color.pixels.as_chunks::<4>();
            let (bc_pat, _) = baked.base_color.pixels.as_chunks::<4>();
            let bc_diffs = bc_base
                .iter()
                .zip(bc_pat.iter())
                .filter(|(a, b)| a[0] != b[0] || a[1] != b[1] || a[2] != b[2])
                .count();
            assert!(
                bc_diffs > 100,
                "{pattern:?} should alter BaseColor (diffs={bc_diffs})"
            );
        }
    }
}

#[test]
fn damage_runs_carve_occlusion_and_displacement() {
    let mut base_recipe = Recipe::default();
    base_recipe.export.macro_resolution = 256;
    base_recipe.export.micro_resolution = 64;
    base_recipe.textile.denier = 90.0; // high enough opacity so runs visibly drop coverage
    base_recipe.textile.damage_runs = 0.0;
    let baseline = bake_textile_maps(&base_recipe);

    let mut damaged_recipe = base_recipe.clone();
    damaged_recipe.textile.damage_runs = 0.85;
    damaged_recipe.textile.damage_seed = 77;
    let damaged = bake_textile_maps(&damaged_recipe);

    let mut diff_seed_recipe = damaged_recipe.clone();
    diff_seed_recipe.textile.damage_seed = 1234;
    let diff_seed = bake_textile_maps(&diff_seed_recipe);

    let (occ_base, _) = baseline.body_occlusion_mask.pixels.as_chunks::<4>();
    let (occ_dmg, _) = damaged.body_occlusion_mask.pixels.as_chunks::<4>();
    let carved_pixels = occ_base
        .iter()
        .zip(occ_dmg.iter())
        .filter(|(a, b)| b[0].saturating_add(40) < a[0])
        .count();
    assert!(
        carved_pixels > 20,
        "damage runs must carve open holes in BodyOcclusionMask (carved={carved_pixels})"
    );

    let disp_diffs = baseline
        .displacement_u16
        .iter()
        .zip(damaged.displacement_u16.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        disp_diffs > 50,
        "damage runs must alter Displacement16 buffer (diffs={disp_diffs})"
    );

    let seed_diffs = damaged
        .displacement_u16
        .iter()
        .zip(diff_seed.displacement_u16.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        seed_diffs > 50,
        "different damage_seed must shift ladder placement (diffs={seed_diffs})"
    );
}

#[test]
fn industrial_polymer_dpf_and_covering_affect_baked_maps() {
    let mut base = Recipe::default();
    base.export.macro_resolution = 256;
    base.export.micro_resolution = 64;
    let m_base = bake_textile_maps(&base);

    let mut cotton = base.clone();
    cotton.industrial.components[1].material = "Cotton".into();
    let m_cotton = bake_textile_maps(&cotton);
    assert_ne!(m_cotton.orm.pixels, m_base.orm.pixels);

    let mut fine_dpf = base.clone();
    fine_dpf.industrial.components[1].filaments = 72;
    let m_fine = bake_textile_maps(&fine_dpf);
    assert_ne!(
        m_fine.denier_stretch_alpha.pixels,
        m_base.denier_stretch_alpha.pixels
    );
    assert_ne!(m_fine.orm.pixels, m_base.orm.pixels);

    let mut denser = base.clone();
    denser.industrial.wales_per_cm *= 1.6;
    denser.industrial.courses_per_cm *= 1.5;
    let m_dense = bake_textile_maps(&denser);
    assert_ne!(m_dense.base_color.pixels, m_base.base_color.pixels);
}
