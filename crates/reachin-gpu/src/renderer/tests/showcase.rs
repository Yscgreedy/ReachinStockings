use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use glam::Vec3;
use reachin_core::{LightingPreset, MannequinFinish, PosePreset, find_preset};

use super::*;
use crate::ViewportState;

#[test]
fn dynamic_preview_and_disabled_fallback() {
    use reachin_core::{dynamics::DynamicConfig, industrial::IndustrialSpec};

    let Some((device, queue)) = request_test_device() else {
        eprintln!("skipping GPU test: no adapter available");
        return;
    };

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    let mut spec =
        IndustrialSpec::parse(include_str!("../../../../../docs/tension-v1.json")).unwrap();
    spec.dynamics = Some(DynamicConfig {
        enabled: false,
        ..Default::default()
    });
    recipe.industrial = spec;
    recipe.pose.transition_duration = 0.0;
    // Disable static contact so varying relaxed_circumference_mm isolates optical invariance on identical normals.
    if let Some(t) = recipe.industrial.tension.as_mut() {
        t.contact = false;
    }

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    let static_frame = render_offscreen(&device, &queue, &mut renderer, 256);
    let static_index_count = renderer.stocking_mesh.as_ref().unwrap().index_count;

    recipe.industrial.dynamics.as_mut().unwrap().enabled = true;
    {
        let mut guard = shared.lock().unwrap();
        guard.set_recipe(recipe.clone());
        guard.play_dynamic_sequence();
    }
    let dyn_frame = render_offscreen(&device, &queue, &mut renderer, 256);
    assert!(dyn_frame.iter().any(|&b| b > 20));
    assert!(!shared.lock().unwrap().dynamic_status.is_empty());

    let mesh = renderer.stocking_mesh.as_ref().unwrap();
    let buffers = (mesh.vertex.clone(), mesh.index.clone());
    let first_tick = shared.lock().unwrap().dynamic_time_sec;
    shared.lock().unwrap().anim_time_sec += 0.05;
    render_offscreen(&device, &queue, &mut renderer, 256);
    let mesh = renderer.stocking_mesh.as_ref().unwrap();
    assert_eq!(mesh.vertex, buffers.0);
    assert_eq!(mesh.index, buffers.1);
    assert_eq!(shared.lock().unwrap().dynamic_time_sec, first_tick + 1. / 60.);

    // Disabling dynamics restores the original static preview path cleanly.
    recipe.industrial.dynamics.as_mut().unwrap().enabled = false;
    {
        let mut guard = shared.lock().unwrap();
        guard.anim_time_sec = 0.0;
        guard.set_recipe(recipe);
    }
    let restored = render_offscreen(&device, &queue, &mut renderer, 256);
    assert_eq!(renderer.stocking_mesh.as_ref().unwrap().index_count, static_index_count);
    for (pa, pb) in restored.as_chunks::<4>().0.iter().zip(static_frame.as_chunks::<4>().0) {
        assert!(pa[3].abs_diff(pb[3]) <= 1, "alpha mask mismatch: {} vs {}", pa[3], pb[3]);
    }
    assert_frames_match(&restored, &static_frame, 4, 64, "dynamics disabled fallback");
}

#[test]
fn renders_silk_reference_triptych() {
    use reachin_core::{
        CutType, PatternType, StyleProfile, WeaveType,
        covered::Hand,
        covered::Process,
        industrial::{Covering, IndustrialSpec, Source, Unit, Yarn},
    };

    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping silk reference triptych test");
        return;
    };

    let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
        material: material.to_owned(),
        linear_density,
        unit,
        filaments,
    };
    let make_scy = |length: f64, core_d: f64, cover_d: f64, filaments: u32, wales: f64, courses: f64, l_mm: f64| IndustrialSpec {
        version: 1,
        tension: Some(reachin_core::tension::default_nominal_profile()),
        dynamics: None,
        fabric_source: Source::Nominal,
        covering: Covering::SCY,
        scy: Some(Process {
            draft: 3.0,
            turns_per_m: 1850.0,
            hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            cover_kg_m3: 1140.0,
        }),
        dcy: None,
        acy: None,
        components: vec![
            yarn("PU", core_d, Unit::D, 1),
            yarn("PA66", cover_d, Unit::D, filaments),
        ],
        relaxed_circumference_mm: 240.0,
        relaxed_length_mm: length,
        wales_per_cm: wales,
        courses_per_cm: courses,
        loop_length_mm: l_mm,
        needle_count: Some(400),
        cylinder_diameter_in: Some(4.0),
    };

    let tile = 512u32;
    let width = tile * 3;
    let mut strip = vec![0u8; (width * tile * 4) as usize];
    let copy_tile = |strip: &mut [u8], tile_idx: u32, pixels: &[u8]| {
        for row in 0..tile {
            let src = (row * tile * 4) as usize;
            let dst = ((row * width + tile_idx * tile) * 4) as usize;
            strip[dst..dst + (tile * 4) as usize]
                .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
        }
    };

    // Ref 1: Dark espresso-brown 34D sheer diamond jacquard + macro micro-glints.
    let mut ref1 = find_preset("sheer_20d_black").unwrap();
    ref1.textile.weave_type = WeaveType::PlainSheerNylon;
    ref1.textile.base_color = [0.062, 0.036, 0.032];
    ref1.textile.denier = 34.0;
    ref1.textile.sheen = 0.78;
    ref1.textile.oiliness = 0.62;
    ref1.textile.stretch_power = 1.40;
    ref1.textile.fiber_relief = 1.35;
    ref1.textile.yarn_variation = 0.30;
    ref1.textile.pattern = PatternType::DiamondJacquard;
    ref1.textile.pattern_scale = 1.6;
    ref1.textile.pattern_opacity = 0.88;
    ref1.style.profile = StyleProfile::PhotorealPbr;
    ref1.style.lighting = LightingPreset::FashionSoftbox;
    ref1.style.macro_dof = 0.35;
    ref1.style.bloom_strength = 0.20;
    ref1.style.flyaway_fuzz = 0.42;
    ref1.pose.transition_duration = 0.0;
    ref1.industrial = make_scy(620.0, 18.0, 15.0, 7, 22.0, 36.0, 1.8);

    let shared = Arc::new(Mutex::new(ViewportState::new(ref1.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    {
        let mut state = shared.lock().unwrap();
        state.camera.set_yarn_closeup(ref1.silhouette.s_start, ref1.silhouette.s_end);
        state.camera.distance = 0.14;
        state.snap_pose();
    }
    let img1 = render_offscreen(&device, &queue, &mut renderer, tile);
    copy_tile(&mut strip, 0, &img1);

    // Verify DiamondJacquard visibly differs from PatternType::None.
    let mut ref1_plain = ref1.clone();
    ref1_plain.textile.pattern = PatternType::None;
    shared.lock().unwrap().set_recipe(ref1_plain);
    let img1_plain = render_offscreen(&device, &queue, &mut renderer, tile);
    let jac_diff = img1
        .iter()
        .zip(&img1_plain)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert!(jac_diff > 2000, "DiamondJacquard should visibly alter macro render (diff={jac_diff})");

    // Ref 2: Luminous ivory-white 28D fine openwork EyeletLace macro against DramaticDark backdrop.
    let mut ref2 = ref1.clone();
    ref2.textile.base_color = [0.98, 0.93, 0.93];
    ref2.textile.skin_color = [0.95, 0.76, 0.70];
    ref2.textile.denier = 28.0;
    ref2.textile.sheen = 0.82;
    ref2.textile.oiliness = 0.12;
    ref2.textile.stretch_power = 1.30;
    ref2.textile.fiber_relief = 1.28;
    ref2.textile.yarn_variation = 0.52;
    ref2.textile.pattern = PatternType::EyeletLace;
    ref2.textile.pattern_scale = 1.35;
    ref2.textile.pattern_opacity = 0.92;
    ref2.style.lighting = LightingPreset::DramaticDark;
    ref2.style.macro_dof = 0.40;
    ref2.style.bloom_strength = 0.24;
    ref2.style.flyaway_fuzz = 0.48;
    ref2.industrial = make_scy(640.0, 20.0, 20.0, 24, 20.0, 34.0, 1.9);
    {
        let mut state = shared.lock().unwrap();
        state.set_recipe(ref2.clone());
        state.camera.set_yarn_closeup(ref2.silhouette.s_start, ref2.silhouette.s_end);
        state.camera.distance = 0.15;
        state.snap_pose();
    }
    let img2 = render_offscreen(&device, &queue, &mut renderer, tile);
    copy_tile(&mut strip, 1, &img2);

    // Verify EyeletLace creates strong local luminance variation (strands vs open pores).
    let center_luma: Vec<f32> = (180..332)
        .flat_map(|y| (180..332).map(move |x| (y, x)))
        .map(|(y, x)| {
            let i = ((y * tile + x) * 4) as usize;
            0.2126 * img2[i] as f32 + 0.7152 * img2[i + 1] as f32 + 0.0722 * img2[i + 2] as f32
        })
        .collect();
    let min_l = center_luma.iter().copied().fold(f32::INFINITY, f32::min);
    let max_l = center_luma.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_l - min_l > 45.0,
        "EyeletLace macro should exhibit clear pore/strand contrast (range={:.1})",
        max_l - min_l
    );

    // Ref 3: StudioCobalt high-cover multifilament DCY pantyhose.
    let mut ref3 = find_preset("sheer_20d_black").unwrap();
    ref3.silhouette.cut_type = CutType::Pantyhose;
    ref3.silhouette.s_end = ref3.default_s_end_for_cut(CutType::Pantyhose);
    ref3.silhouette.thigh_squish = 0.0;
    ref3.textile.base_color = [0.028, 0.026, 0.031];
    ref3.textile.skin_color = [0.93, 0.76, 0.69];
    ref3.textile.denier = 38.0;
    ref3.textile.sheen = 0.30;
    ref3.textile.oiliness = 0.02;
    ref3.textile.stretch_power = 1.65;
    ref3.textile.yarn_variation = 0.16;
    ref3.textile.pattern = PatternType::None;
    ref3.style.profile = StyleProfile::PhotorealPbr;
    ref3.style.lighting = LightingPreset::StudioCobalt;
    ref3.style.rim_strength = 0.10;
    ref3.style.macro_dof = 0.08;
    ref3.style.bloom_strength = 0.08;
    ref3.style.flyaway_fuzz = 0.18;
    ref3.pose.preset = PosePreset::Relaxed;
    ref3.pose.heel_arch = 0.45;
    ref3.pose.knee_bend = 0.10;
    ref3.pose.hip_shift = 0.16;
    ref3.pose.transition_duration = 0.0;
    ref3.industrial = IndustrialSpec {
        version: 1,
        tension: Some(reachin_core::tension::default_nominal_profile()),
        dynamics: None,
        fabric_source: Source::Nominal,
        covering: Covering::DCY,
        scy: None,
        dcy: Some(reachin_core::covered::DcyProcess {
            draft: 2.8,
            inner_turns_per_m: 1400.0,
            inner_hand: Hand::S,
            outer_turns_per_m: 1400.0,
            outer_hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            inner_kg_m3: 1140.0,
            outer_kg_m3: 1140.0,
        }),
        acy: None,
        components: vec![
            yarn("PU", 20.0, Unit::D, 1),
            yarn("PA66", 20.0, Unit::D, 24),
            yarn("PA66", 20.0, Unit::D, 24),
        ],
        relaxed_circumference_mm: 245.0,
        relaxed_length_mm: 800.0,
        wales_per_cm: 30.0,
        courses_per_cm: 48.0,
        loop_length_mm: 1.9,
        needle_count: Some(600),
        cylinder_diameter_in: Some(4.0),
    };
    {
        let mut state = shared.lock().unwrap();
        state.set_recipe(ref3);
        state.camera.target = Vec3::new(0.0, 0.43, 0.02);
        state.camera.distance = 1.28;
        state.camera.yaw = -0.18;
        state.camera.pitch = 0.04;
        state.snap_pose();
    }
    let img3 = render_offscreen(&device, &queue, &mut renderer, tile);
    copy_tile(&mut strip, 2, &img3);

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/verify_silk_triptych.png");
    save_rgba_png(&out_path, width, tile, &strip);
    assert!(out_path.exists(), "verify_silk_triptych.png must be written");
}

#[test]
fn hdr_transmission_shadows_ibl_and_postfx_work() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping HDR/IBL/shadow/postfx test");
        return;
    };

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.pose.transition_duration = 0.0;
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    // 1. All 6 LightingPresets generate valid HDR IBLs and render cleanly.
    for preset in LightingPreset::ALL {
        recipe.style.lighting = preset;
        shared.lock().unwrap().set_recipe(recipe.clone());
        let frame = render_offscreen(&device, &queue, &mut renderer, 256);
        assert!(
            frame.as_chunks::<4>().0.iter().any(|pixel| {
                pixel[..3].iter().zip(&frame[..3]).any(|(&a, &b)| a.abs_diff(b) > 16)
            }),
            "LightingPreset::{preset:?} rendered blank frame"
        );
    }

    // 2. Post-FX (macro DoF + bloom + flyaway fuzz) visibly alters the macro render cleanly.
    recipe.style.lighting = LightingPreset::FashionSoftbox;
    recipe.style.macro_dof = 0.0;
    recipe.style.bloom_strength = 0.0;
    recipe.style.flyaway_fuzz = 0.0;
    {
        let mut state = shared.lock().unwrap();
        state.set_recipe(recipe.clone());
        state.camera.set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
        state.camera.distance = 0.22;
        state.snap_pose();
    }
    let base = render_offscreen(&device, &queue, &mut renderer, 256);

    recipe.style.macro_dof = 0.55;
    recipe.style.bloom_strength = 0.35;
    recipe.style.flyaway_fuzz = 0.65;
    shared.lock().unwrap().set_recipe(recipe);
    let fx = render_offscreen(&device, &queue, &mut renderer, 256);

    let diff = base
        .iter()
        .zip(&fx)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert!(
        diff > 500,
        "HDR post-FX + flyaway shell should visibly alter macro render (diff={diff})"
    );
}

#[test]
fn renders_photo3_editorial_replica() {
    use reachin_core::{
        CutType, PatternType, StyleProfile, WeaveType,
        covered::{DcyProcess, Hand},
        industrial::{Covering, IndustrialSpec, Source, Unit, Yarn},
    };

    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping photo3 replica test");
        return;
    };

    let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
        material: material.to_owned(),
        linear_density,
        unit,
        filaments,
    };

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::Pantyhose);
    recipe.silhouette.thigh_squish = 0.0;
    recipe.textile.weave_type = WeaveType::PlainSheerNylon;
    recipe.textile.base_color = [0.028, 0.026, 0.031];
    recipe.textile.skin_color = [0.93, 0.76, 0.69];
    recipe.textile.denier = 38.0;
    recipe.textile.sheen = 0.30;
    recipe.textile.oiliness = 0.02;
    recipe.textile.stretch_power = 1.65;
    recipe.textile.yarn_variation = 0.16;
    recipe.textile.pattern = PatternType::None;
    recipe.style.profile = StyleProfile::PhotorealPbr;
    recipe.style.lighting = LightingPreset::StudioCobalt;
    recipe.style.rim_strength = 0.10;
    recipe.style.macro_dof = 0.08;
    recipe.style.bloom_strength = 0.08;
    recipe.style.flyaway_fuzz = 0.18;
    recipe.pose.preset = PosePreset::Relaxed;
    recipe.pose.heel_arch = 0.45;
    recipe.pose.knee_bend = 0.10;
    recipe.pose.hip_shift = 0.16;
    recipe.pose.transition_duration = 0.0;
    recipe.industrial = IndustrialSpec {
        version: 1,
        tension: Some(reachin_core::tension::default_nominal_profile()),
        dynamics: None,
        fabric_source: Source::Nominal,
        covering: Covering::DCY,
        scy: None,
        dcy: Some(DcyProcess {
            draft: 2.8,
            inner_turns_per_m: 1400.0,
            inner_hand: Hand::S,
            outer_turns_per_m: 1400.0,
            outer_hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            inner_kg_m3: 1140.0,
            outer_kg_m3: 1140.0,
        }),
        acy: None,
        components: vec![
            yarn("PU", 20.0, Unit::D, 1),
            yarn("PA66", 20.0, Unit::D, 24),
            yarn("PA66", 20.0, Unit::D, 24),
        ],
        relaxed_circumference_mm: 245.0,
        relaxed_length_mm: 800.0,
        wales_per_cm: 30.0,
        courses_per_cm: 48.0,
        loop_length_mm: 1.9,
        needle_count: Some(600),
        cylinder_diameter_in: Some(4.0),
    };

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    {
        let mut state = shared.lock().unwrap();
        state.camera.target = Vec3::new(0.0, 0.43, 0.02);
        state.camera.distance = 1.28;
        state.camera.yaw = -0.18;
        state.camera.pitch = 0.04;
        state.snap_pose();
    }

    let (w, h) = (640u32, 800u32);
    let pixels = render_offscreen_rect(
        &device,
        &queue,
        &mut renderer,
        w,
        h,
        wgpu::TextureFormat::Rgba8Unorm,
    );

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/replica_photo3.png");
    save_rgba_png(&out_path, w, h, &pixels);
    assert!(out_path.exists(), "replica_photo3.png must be written");

    // Compare stretched front thigh center luminance vs denser lower ankle band.
    let band_luma = |y0: u32, y1: u32, x0: u32, x1: u32| -> f32 {
        let mut sum = 0.0f64;
        let mut count = 0u64;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * w + x) * 4) as usize;
                let r = pixels[i] as f64;
                let g = pixels[i + 1] as f64;
                let b = pixels[i + 2] as f64;
                // Skip blue cyclorama backdrop pixels (strongly blue-dominant).
                if b > r + 28.0 && b > g + 22.0 {
                    continue;
                }
                sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
                count += 1;
            }
        }
        if count == 0 {
            0.0
        } else {
            (sum / count as f64) as f32
        }
    };
    let thigh = band_luma(112, 208, 180, 460);
    let calf = band_luma(360, 460, 180, 460);
    let ankle = band_luma(544, 624, 180, 460);
    eprintln!("Photo 3 replica luminance: thigh={thigh:.1}, calf={calf:.1}, ankle={ankle:.1}");
    assert!(
        thigh > calf && calf > ankle,
        "Expected monotonic top-to-bottom darkening: thigh={thigh:.1} > calf={calf:.1} > ankle={ankle:.1}"
    );
}

#[test]
fn renders_photo2_grey_velvet_replica() {
    use reachin_core::{
        CutType, PatternType, StyleProfile, WeaveType,
        covered::AcyProcess,
        industrial::{Covering, IndustrialSpec, Source, Unit, Yarn},
    };

    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping photo2 replica test");
        return;
    };

    let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
        material: material.to_owned(),
        linear_density,
        unit,
        filaments,
    };

    let mut recipe = find_preset("velvet_120d_matte").unwrap();
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::Pantyhose);
    recipe.silhouette.thigh_squish = 0.0;
    recipe.textile.weave_type = WeaveType::OpaqueVelvet;
    recipe.textile.base_color = [0.36, 0.34, 0.35];
    recipe.textile.skin_color = [0.92, 0.77, 0.70];
    recipe.textile.denier = 52.0;
    recipe.textile.sheen = 0.28;
    recipe.textile.oiliness = 0.01;
    recipe.textile.stretch_power = 1.45;
    recipe.textile.yarn_variation = 0.14;
    recipe.textile.pattern = PatternType::None;
    recipe.style.profile = StyleProfile::PhotorealPbr;
    recipe.style.lighting = LightingPreset::HighKey;
    recipe.style.rim_strength = 0.12;
    recipe.style.macro_dof = 0.0;
    recipe.style.bloom_strength = 0.04;
    recipe.style.flyaway_fuzz = 0.16;
    recipe.pose.preset = PosePreset::SeatedCrossed;
    recipe.pose.transition_duration = 0.0;
    recipe.industrial = IndustrialSpec {
        version: 1,
        tension: Some(reachin_core::tension::default_nominal_profile()),
        dynamics: None,
        fabric_source: Source::Nominal,
        covering: Covering::ACY,
        scy: None,
        dcy: None,
        acy: Some(AcyProcess {
            draft: 2.8,
            nips_per_m: 140.0,
            entangle_factor: 0.65,
            reference_mm: 20.0,
            core_kg_m3: 1200.0,
            cover_kg_m3: 1140.0,
        }),
        components: vec![
            yarn("PU", 30.0, Unit::D, 1),
            yarn("PA66", 50.0, Unit::D, 72),
        ],
        relaxed_circumference_mm: 245.0,
        relaxed_length_mm: 800.0,
        wales_per_cm: 28.0,
        courses_per_cm: 48.0,
        loop_length_mm: 1.65,
        needle_count: Some(560),
        cylinder_diameter_in: Some(4.0),
    };

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    {
        let mut state = shared.lock().unwrap();
        state.camera.target = Vec3::new(0.0, 0.36, 0.22);
        state.camera.distance = 1.48;
        state.camera.yaw = 0.88;
        state.camera.pitch = 0.08;
        state.snap_pose();
    }

    let (w, h) = (640u32, 800u32);
    let pixels = render_offscreen_rect(
        &device,
        &queue,
        &mut renderer,
        w,
        h,
        wgpu::TextureFormat::Rgba8Unorm,
    );

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/replica_photo2.png");
    save_rgba_png(&out_path, w, h, &pixels);
    assert!(out_path.exists(), "replica_photo2.png must be written");

    // Top-right corner is clean HighKey studio backdrop.
    let bg_rgb = {
        let mut sum = [0.0f64; 3];
        let mut n = 0u64;
        for y in 20..80 {
            for x in 560..620 {
                let i = ((y * w + x) * 4) as usize;
                for c in 0..3 {
                    sum[c] += pixels[i + c] as f64;
                }
                n += 1;
            }
        }
        sum.map(|v| (v / n as f64) as f32)
    };
    let bg_luma = 0.2126 * bg_rgb[0] + 0.7152 * bg_rgb[1] + 0.0722 * bg_rgb[2];

    let stats = |y0: u32, y1: u32| -> (f32, f32) {
        let mut luma_sum = 0.0f64;
        let mut warm_sum = 0.0f64;
        let mut count = 0u64;
        for y in y0..y1 {
            for x in 120..520 {
                let i = ((y * w + x) * 4) as usize;
                let r = pixels[i] as f64;
                let g = pixels[i + 1] as f64;
                let b = pixels[i + 2] as f64;
                let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                if l > bg_luma as f64 - 14.0 {
                    continue;
                }
                luma_sum += l;
                warm_sum += r - b;
                count += 1;
            }
        }
        if count == 0 {
            (0.0, 0.0)
        } else {
            ((luma_sum / count as f64) as f32, (warm_sum / count as f64) as f32)
        }
    };
    let (thigh_l, thigh_w) = stats(180, 360);
    let (ankle_l, ankle_w) = stats(520, 680);
    eprintln!(
        "Photo 2 replica: bg={bg_luma:.1}, thigh=(luma={thigh_l:.1}, r-b={thigh_w:.1}), ankle=(luma={ankle_l:.1}, r-b={ankle_w:.1})"
    );
    assert!(bg_luma > 215.0, "HighKey backdrop should be bright white (got {bg_luma:.1})");
    assert!(
        bg_luma > thigh_l + 20.0 && bg_luma > ankle_l + 20.0,
        "HighKey backdrop should stay clearly brighter than grey velvet stocking"
    );
    assert!(
        thigh_w > ankle_w + 4.0,
        "Stretched thigh/knee should transmit warmer skin tint than ankle: thigh r-b={thigh_w:.1}, ankle r-b={ankle_w:.1}"
    );
}

#[test]
fn bloom_pyramid_and_pcss_render_cleanly_without_zero_fx_drift() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping bloom pyramid test");
        return;
    };

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.pose.preset = PosePreset::SeatedCrossed;
    recipe.pose.transition_duration = 0.0;
    recipe.style.macro_dof = 0.0;
    recipe.style.bloom_strength = 0.0;
    recipe.style.flyaway_fuzz = 0.0;

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    {
        let mut state = shared.lock().unwrap();
        state.camera.target = Vec3::new(0.0, 0.36, 0.22);
        state.camera.distance = 1.48;
        state.camera.yaw = 0.88;
        state.camera.pitch = 0.08;
        state.snap_pose();
    }

    let zero_fx_a = render_offscreen(&device, &queue, &mut renderer, 256);
    let zero_fx_b = render_offscreen(&device, &queue, &mut renderer, 256);
    assert_frames_match(&zero_fx_a, &zero_fx_b, 0, 0, "zero-FX bloom pyramid determinism");

    recipe.style.bloom_strength = 0.35;
    shared.lock().unwrap().set_recipe(recipe.clone());
    let with_bloom = render_offscreen(&device, &queue, &mut renderer, 256);
    let changed = zero_fx_a
        .iter()
        .zip(&with_bloom)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert!(
        changed > 100,
        "5-level bloom pyramid + finishing should visibly affect frame (changed={changed})"
    );

    // Reallocate targets with bloom active, then switch back without reading stale mips.
    let odd_size = render_offscreen_rect(
        &device, &queue, &mut renderer, 255, 129, wgpu::TextureFormat::Rgba8Unorm,
    );
    assert_eq!(odd_size.len(), 255 * 129 * 4);
    recipe.style.bloom_strength = 0.0;
    shared.lock().unwrap().set_recipe(recipe);
    let zero_fx_after = render_offscreen(&device, &queue, &mut renderer, 256);
    assert_frames_match(&zero_fx_a, &zero_fx_after, 0, 0, "zero FX after bloom and resize");
}

#[test]
fn skin_sss_diffuses_the_same_warm_scene_without_filtering_background() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping skin SSS test");
        return;
    };

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.pose.preset = PosePreset::SeatedCrossed;
    recipe.pose.mannequin_finish = MannequinFinish::NaturalSkin;
    recipe.pose.transition_duration = 0.0;
    recipe.style.lighting = LightingPreset::WarmRim;
    recipe.style.macro_dof = 0.0;
    recipe.style.flyaway_fuzz = 0.0;
    recipe.style.bloom_strength = 0.0;

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    {
        let mut state = shared.lock().unwrap();
        state.camera.target = Vec3::new(0.0, 0.36, 0.22);
        state.camera.distance = 1.48;
        state.camera.yaw = 0.88;
        state.camera.pitch = 0.08;
        state.snap_pose();
    }
    let size = 256;
    let diffused = render_offscreen(&device, &queue, &mut renderer, size);

    let disabled = include_str!("../../shaders/sss.wgsl").replace(
        "let strength = sss.params.w;",
        "let strength = 0.0;",
    );
    renderer.sss_shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("skin_sss_no_diffusion_test"),
        source: wgpu::ShaderSource::Wgsl(disabled.into()),
    }));
    renderer.pipelines = None;
    let control = render_offscreen(&device, &queue, &mut renderer, size);
    let mut changed_inside = 0;
    for (i, (a, b)) in diffused
        .as_chunks::<4>()
        .0
        .iter()
        .zip(control.as_chunks::<4>().0)
        .enumerate()
    {
        let x = i % size as usize;
        if x < 16 || x >= size as usize - 16 {
            assert_eq!(a, b, "background/floor at pixel {i} should not diffuse");
        } else if a != b {
            changed_inside += 1;
        }
    }
    assert!(changed_inside > 0, "turning off SSS should change the same scene");
}

#[test]
fn wrinkle_shading_and_flyaway_have_independent_render_controls() {
    let Some((device, queue)) = request_test_device() else {
        assert!(
            std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
            "No GPU adapter available for the requested wrinkle & flyaway test"
        );
        eprintln!("No GPU adapter available; skipping wrinkle & flyaway test");
        return;
    };

    let mut recipe = find_preset("velvet_120d_matte").unwrap();
    recipe.silhouette.cut_type = reachin_core::CutType::Pantyhose;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(reachin_core::CutType::Pantyhose);
    recipe.pose.preset = PosePreset::APose;
    recipe.pose.transition_duration = 0.0;
    recipe.pose.knee_bend = 0.0;
    recipe.pose.hip_shift = 0.0;
    recipe.pose.heel_arch = 0.0;
    recipe.pose.animate_walk = false;
    recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
    recipe.style.flyaway_fuzz = 0.0;
    recipe.style.bloom_strength = 0.0;
    recipe.style.macro_dof = 0.0;

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    let mut flat_folds = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    flat_folds.prepare(&device, &queue);
    let source = crate::shaders::STOCKING_WGSL;
    let fold = "let fold_ao = select(pose_wr.w, 1.0, pre_posed);";
    assert_eq!(source.matches(fold).count(), 1);
    flat_folds.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("wrinkle_ambient_occlusion_ablation"),
        source: wgpu::ShaderSource::Wgsl(source.replace(fold, "let fold_ao = 1.0;").into()),
    }));
    {
        let mut state = shared.lock().unwrap();
        state.camera.target = Vec3::new(0.0, 0.42, 0.0);
        state.camera.distance = 1.25;
        state.camera.yaw = std::f32::consts::PI - 0.40;
        state.camera.pitch = 0.06;
        state.snap_pose();
    }
    let neutral = render_offscreen(&device, &queue, &mut renderer, 256);
    let neutral_control = render_offscreen(&device, &queue, &mut flat_folds, 256);
    assert_frames_match(&neutral, &neutral_control, 1, 256, "A-pose has no fold AO");

    recipe.pose.preset = PosePreset::Squat;
    {
        let mut state = shared.lock().unwrap();
        state.set_recipe(recipe.clone());
        state.snap_pose();
    }
    let flexed = render_offscreen(&device, &queue, &mut renderer, 256);
    let flexed_control = render_offscreen(&device, &queue, &mut flat_folds, 256);
    let changes = |a: &[u8], b: &[u8]| {
        a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 1).count()
    };
    assert!(
        changes(&flexed, &flexed_control) > 0,
        "fold AO should be visible independently of the pose change"
    );

    recipe.style.flyaway_fuzz = 0.65;
    shared.lock().unwrap().set_recipe(recipe);
    let with_fuzz = render_offscreen(&device, &queue, &mut renderer, 256);
    assert!(
        changes(&flexed, &with_fuzz) > 0,
        "flyaway shells should be visible with pose and lighting held fixed"
    );
}

#[test]
fn external_hdri_loads_rotates_and_falls_back_cleanly() {
    let Some((device, queue)) = request_test_device() else {
        assert!(
            std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
            "No GPU adapter available for the requested external HDRI test"
        );
        eprintln!("No GPU adapter available; skipping external HDRI test");
        return;
    };

    // Build a synthetic Radiance RGBE .hdr with a bright directional softbox on one hemisphere.
    let (w, h) = (32usize, 16usize);
    let mut hdr = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
    for _y in 0..h {
        for x in 0..w {
            let rgb = if x < w / 4 {
                [200u8, 220, 255, 132] // bright cool studio softbox bank (~12-16 linear)
            } else {
                [40u8, 30, 25, 124] // dim warm negative-fill room
            };
            hdr.extend_from_slice(&rgb);
        }
    }
    let tmp = std::env::temp_dir().join(format!("reachin_gpu_external_hdri_{}.hdr", std::process::id()));
    std::fs::write(&tmp, &hdr).unwrap();

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.pose.preset = PosePreset::APose;
    recipe.pose.transition_duration = 0.0;
    recipe.style.lighting = LightingPreset::FashionSoftbox;
    recipe.style.bloom_strength = 0.0;
    recipe.style.macro_dof = 0.0;
    recipe.style.flyaway_fuzz = 0.0;

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    assert_eq!(renderer.resource_qa_snapshot(), None);
    renderer.enable_resource_qa();
    let check_ibl = |renderer: &StockingRenderer, batches: u64| {
        let qa = renderer.resource_qa_snapshot().unwrap();
        assert_eq!(qa.ibl_batches, batches);
        assert_eq!(qa.ibl_write_returns, batches * 6);
        assert_eq!(qa.ibl_bytes, batches * 349_440);
        assert_eq!(qa.prepare_returns, 1);
        assert_eq!(qa.ibl_key.unwrap().local_revision,
            renderer.uploaded_ibl_key.as_ref().unwrap().local_revision);
        qa
    };
    renderer.prepare(&device, &queue);
    check_ibl(&renderer, 1);
    let builtin = render_offscreen(&device, &queue, &mut renderer, 256);
    assert!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision.is_none());
    let base_resources = check_ibl(&renderer, 1);
    assert_eq!(base_resources.paired_mesh_uploads, 1);
    assert_eq!(base_resources.accepted_mesh_uploads, 1);
    assert_eq!(base_resources.mesh_attempts, 1);
    assert!(base_resources.body_tris > 0 && base_resources.stocking_tris > 0);
    assert_eq!(base_resources.input_recipe_revision, renderer.drawn_recipe_revision);

    let image = crate::ibl::ExternalHdri::load(&tmp).unwrap();
    let selection = shared.lock().unwrap().begin_hdri_selection();
    assert!(shared.lock().unwrap().finish_hdri_selection(selection, Some(image)));
    recipe.style.env_hdri_rotation_deg = 0.0;
    recipe.style.env_hdri_exposure = 1.0;
    shared.lock().unwrap().set_recipe(recipe.clone());
    let hdri_0 = render_offscreen(&device, &queue, &mut renderer, 256);
    let first_revision = renderer.uploaded_ibl_key.as_ref().unwrap().local_revision;
    assert!(first_revision.is_some(), "expected external HDRI to be active");
    check_ibl(&renderer, 2);

    recipe.style.env_hdri_rotation_deg = 180.0;
    shared.lock().unwrap().set_recipe(recipe.clone());
    let hdri_180 = render_offscreen(&device, &queue, &mut renderer, 256);
    assert_eq!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision, first_revision);
    assert_eq!(check_ibl(&renderer, 3).ibl_key.unwrap().rotation_bits, 180.0_f32.to_bits());

    let diff_vs_builtin = builtin
        .iter()
        .zip(&hdri_0)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    let diff_rot = hdri_0
        .iter()
        .zip(&hdri_180)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert!(
        diff_vs_builtin > 50,
        "external HDRI should visibly alter reflections/ambient vs built-in IBL (diff={diff_vs_builtin})"
    );
    assert!(
        diff_rot > 20,
        "rotating external HDRI by 180 deg should shift lighting/reflections (diff={diff_rot})"
    );

    // Rewrite and deliberately select the same local file again.
    // No automatic path reopening: only an explicit host selection changes the image.
    let updated = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
    let mut updated = updated;
    for _ in 0..w * h {
        updated.extend_from_slice(&[64, 96, 128, 127]);
    }
    std::fs::write(&tmp, &updated).unwrap();
    let cached = render_offscreen(&device, &queue, &mut renderer, 256);
    assert_frames_match(&hdri_180, &cached, 1, 4, "rendering never reopens a selected file");
    check_ibl(&renderer, 3);
    let selection = shared.lock().unwrap().begin_hdri_selection();
    let image = crate::ibl::ExternalHdri::load(&tmp).unwrap();
    assert!(shared.lock().unwrap().finish_hdri_selection(selection, Some(image)));
    let reloaded = render_offscreen(&device, &queue, &mut renderer, 256);
    assert_ne!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision, first_revision);
    assert_ne!(reloaded, hdri_180, "same-file reselection refreshes the preview");
    check_ibl(&renderer, 4);

    // The chooser can report a selection failure and restore built-in light.
    let _ = std::fs::remove_file(&tmp);
    let selection = shared.lock().unwrap().begin_hdri_selection();
    assert!(crate::ibl::ExternalHdri::load(&tmp).is_err());
    assert!(shared.lock().unwrap().finish_hdri_selection(selection, None));
    let fallback = render_offscreen(&device, &queue, &mut renderer, 256);
    assert!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision.is_none());
    assert_frames_match(&builtin, &fallback, 1, 4, "failed HDRI falls back to built-in IBL");
    let final_resources = check_ibl(&renderer, 5);
    assert_eq!(final_resources.paired_mesh_uploads, base_resources.paired_mesh_uploads);
    assert_eq!(final_resources.accepted_mesh_uploads, base_resources.accepted_mesh_uploads);
    assert_eq!(final_resources.body_tris, base_resources.body_tris);
    assert_eq!(final_resources.stocking_tris, base_resources.stocking_tris);
    assert_eq!(final_resources.mesh_failures, 0);
    assert_eq!(final_resources.stale_mesh_results, 0);
    assert_eq!(final_resources.input_recipe_revision, renderer.drawn_recipe_revision);
}
