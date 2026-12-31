use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use glam::Vec3;
use reachin_core::{LightingPreset, MannequinFinish, PosePreset, find_preset};

use super::*;
use crate::ViewportState;

#[test]
fn strain_debug_views_and_rest_parity() {
    use reachin_core::{DebugViewMode, industrial::IndustrialSpec, strain::Reference};
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial =
        IndustrialSpec::parse(include_str!("../../../../../docs/industrial-v1.json")).unwrap();
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let size = 384;
    let row = size as usize * 4;
    let mut strip = vec![0; row * size as usize * 5];
    let mut previous = Vec::new();
    for (i, mode) in [
        DebugViewMode::Shaded,
        DebugViewMode::HoopStretch,
        DebugViewMode::AxialStretch,
        DebugViewMode::Shear,
        DebugViewMode::AreaRatio,
    ]
    .into_iter()
    .enumerate()
    {
        recipe.style.debug_view = mode;
        shared.lock().unwrap().set_recipe(recipe.clone());
        let pixels = render_offscreen(&device, &queue, &mut renderer, size);
        if i > 0 {
            assert!(pixels.iter().zip(&previous).filter(|(a, b)| a != b).count() > 1000);
        }
        for (src, dst) in pixels
            .chunks_exact(row)
            .zip(strip.chunks_exact_mut(row * 5))
        {
            dst[i * row..(i + 1) * row].copy_from_slice(src);
        }
        previous = pixels;
    }
    save_rgba_png(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/strain_views.png"),
        size * 5,
        size,
        &strip,
    );

    // Inject a known rest patch into the fragment varying, leaving the
    // actual derivative, reference, and area/legacy selection intact.
    let reference = Reference::from_recipe(&recipe).unwrap();
    let patch = [
        Vec3::ZERO,
        Vec3::new(0.24, 0., 0.),
        Vec3::new(0.06, 0.48, 0.),
    ];
    let uv = [glam::Vec2::ZERO, glam::Vec2::X, glam::Vec2::Y * 0.5];
    let expected = reachin_geometry::strain::triangle(patch, uv, reference).unwrap();
    let source = crate::shaders::STOCKING_WGSL
        .replace(
            "out.world_pos = posed_pos;",
            "out.world_pos = vec3<f32>(0.24 * in.uv.x + 0.12 * in.uv.y, 0.96 * in.uv.y, 0.0);",
        )
        .replace(
            "out.metric = in.metric;",
            "out.metric = vec4<f32>(0.24, length(vec2<f32>(0.12,0.96)), 0.12403473, 0.2304);",
        )
        .replace(
            "out.rest_pos = in.position;",
            "out.rest_pos = out.world_pos; if (u.flags.z == 6u) { out.world_pos.y *= 1.25; }",
        )
        .replace(
            "// --- Stocking Debug Modes ---",
            "if (debug_view == 7u) { return vec4<f32>(strain.xy / 3.0, stretch / 3.0, 1.0); }
             if (debug_view == 6u) { return vec4<f32>(strain.z / 3.0, strain.y / 3.0, stretch / 3.0, 1.0); }",
        );
    let mut probe = StockingRenderer::new(shared.clone());
    probe.prepare(&device, &queue);
    probe.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("strain_probe"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    }));
    let posed = reachin_geometry::strain::triangle(
        patch.map(|p| p * Vec3::new(1., 1.25, 1.)), uv, reference,
    ).unwrap();
    for (mode, values) in [
        (DebugViewMode::AreaRatio, [expected.hoop, expected.axial, expected.area]),
        (DebugViewMode::Shear, [posed.shear, posed.axial, posed.area]),
    ] {
        recipe.style.debug_view = mode;
        shared.lock().unwrap().set_recipe(recipe.clone());
        let pixels = render_offscreen(&device, &queue, &mut probe, size);
        let target = values.map(|v| (v * 85.).round() as u8);
        let matches = pixels
            .as_chunks::<4>().0.iter()
            .filter(|p| p.iter().zip(target).all(|(a, b)| a.abs_diff(b) <= 2))
            .count();
        assert!(
            matches > 1000,
            "expected {target:?}, got {matches} matching pixels"
        );
    }
}

#[test]
fn knit_stretch_comparison() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping stretch comparison");
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.textile.denier = 45.0;
    recipe.industrial.wales_per_cm = 20.0;
    recipe.textile.oiliness = 0.52;
    recipe.textile.base_color = [0.015, 0.012, 0.022];
    let mut state = ViewportState::new(recipe.clone());
    state
        .camera
        .set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
    let shared = Arc::new(Mutex::new(state));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let size = 512;
    let row = size as usize * 4;
    let mut strip = vec![0; row * size as usize * 3];
    let mut last = 0;
    for (i, ratio) in [0.7, 1.0, 1.6].into_iter().enumerate() {
        recipe.industrial.relaxed_circumference_mm = 240.0 / ratio;
        shared.lock().unwrap().set_recipe(recipe.clone());
        let pixels = render_offscreen(&device, &queue, &mut renderer, size);
        let brightness: u64 = pixels.as_chunks::<4>().0.iter().map(|p| p[0] as u64).sum();
        assert!(
            brightness > last,
            "dark nylon should reveal more skin at {ratio}"
        );
        last = brightness;
        for (src, dst) in pixels
            .chunks_exact(row)
            .zip(strip.chunks_exact_mut(3 * row))
        {
            dst[i * row..(i + 1) * row].copy_from_slice(src);
        }
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/knit_stretch.png");
    save_rgba_png(&path, size * 3, size, &strip);

    recipe.silhouette.cut_type = reachin_core::CutType::Ankle;
    recipe.silhouette.s_end = recipe.silhouette.cut_type.default_s_end();
    {
        let mut state = shared.lock().unwrap();
        state
            .camera
            .set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
        state.set_recipe(recipe.clone());
    }
    let light = render_offscreen(&device, &queue, &mut renderer, 128);
    recipe.industrial.relaxed_circumference_mm = 340.0;
    shared.lock().unwrap().set_recipe(recipe);
    let dark = render_offscreen(&device, &queue, &mut renderer, 128);
    assert!(light.iter().zip(dark).filter(|(a, b)| **a != *b).count() > 1000);
}

#[test]
fn fiber_relief_preserves_optical_coverage_and_transmittance() {
    let Some((device, queue)) = request_test_device() else {
        assert!(
            std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none(),
            "No GPU adapter available for the requested optical regression"
        );
        eprintln!("No GPU adapter available; skipping optical regression");
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.silhouette.cut_type = reachin_core::CutType::ThighHigh;
    recipe.silhouette.s_end = 0.62;
    recipe.silhouette.lace_welt = false;
    recipe.silhouette.back_seam = false;
    recipe.silhouette.thigh_squish = 0.0;
    recipe.textile.pattern = reachin_core::PatternType::None;
    recipe.textile.pattern_opacity = 0.0;
    recipe.textile.top_color = None;
    recipe.textile.pattern_color = None;
    recipe.textile.yarn_variation = 0.0;
    recipe.textile.damage_runs = 0.0;
    recipe.textile.reinforced_toe = false;
    recipe.textile.reinforced_heel = false;
    recipe.textile.reinforced_gusset = false;
    recipe.pose.preset = PosePreset::APose;
    recipe.pose.use_cc0_mannequin = true;
    recipe.pose.knee_bend = 0.0;
    recipe.pose.hip_shift = 0.0;
    recipe.pose.heel_arch = 0.0;
    recipe.pose.animate_walk = false;
    recipe.pose.transition_duration = 0.0;
    // Disable static contact so varying relaxed_circumference_mm isolates optical invariance on identical normals.
    if let Some(t) = recipe.industrial.tension.as_mut() {
        t.contact = false;
    }

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut beauty = StockingRenderer::new(shared.clone());
    let mut optics = StockingRenderer::new(shared.clone());
    optics.prepare(&device, &queue);
    // Read pre-composite optics from the actual fragment, excluding solid cuffs.
    // A negative channel tags garment pixels; normal color outputs are nonnegative.
    let source = crate::shaders::STOCKING_WGSL;
    let output = "return finish_output(lit_composite, final_alpha, encode_srgb);";
    assert_eq!(source.matches(output).count(), 1);
    let instrumented = source.replace(output, &format!(
        "if (!in_solid_region) {{ return vec4<f32>(weave_alpha, transmittance, -ndotv_geo, 1.0); }}\n    {output}"
    ));
    optics.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("stocking_optics_readback"),
        source: wgpu::ShaderSource::Wgsl(instrumented.into()),
    }));

    let read_optics = |renderer: &mut StockingRenderer, recipe: &reachin_core::Recipe| {
        shared.lock().unwrap().set_recipe(recipe.clone());
        render_offscreen_with_format(
            &device,
            &queue,
            renderer,
            768,
            wgpu::TextureFormat::Rgba16Float,
        )
    };
    let read_beauty = |renderer: &mut StockingRenderer, recipe: &reachin_core::Recipe| {
        shared.lock().unwrap().set_recipe(recipe.clone());
        render_offscreen(&device, &queue, renderer, 768)
    };
    let half = |lo, hi| {
        let bits = u16::from_le_bytes([lo, hi]);
        let mantissa = f32::from(bits & 1023);
        let exponent = i32::from((bits >> 10) & 31);
        if exponent == 0 {
            mantissa * 2.0_f32.powi(-24)
        } else {
            (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exponent - 15)
        }
    };

    for distance in [0.18, 1.52] {
        {
            let mut state = shared.lock().unwrap();
            if distance < 1.0 {
                state.camera.set_yarn_closeup(0.0, 0.62);
            } else {
                state.camera.set_front();
            }
            state.camera.distance = distance;
        }
        recipe.textile.fiber_relief = 0.0;
        let light = read_optics(&mut optics, &recipe);
        let base_beauty = read_beauty(&mut beauty, &recipe);
        let mut dense = recipe.clone();
        dense.textile.denier = 45.0;
        let heavy = read_optics(&mut optics, &dense);
        let mut stretched = recipe.clone();
        stretched.industrial.relaxed_circumference_mm = 150.0;
        let taut = read_optics(&mut optics, &stretched);
        for relief in [1.0, 2.0] {
            recipe.textile.fiber_relief = relief;
            let changed = read_optics(&mut optics, &recipe);
            let shade = read_beauty(&mut beauty, &recipe);
            let mut n = [0; 3];
            let mut outside_band_mismatch = 0;
            let mut coverage_changed = [0; 3];
            let mut trans_changed = [0; 3];
            let mut beauty_changed = [0; 3];
            let mut transmission = [[0.0; 3]; 3];
            let mut changed_transmission = [0.0_f64; 3];
            for (i, p) in light.as_chunks::<8>().0.iter().enumerate() {
                let px = i * 8;
                let is_garment = p[5] & 128 != 0;
                assert_eq!(is_garment, changed[px + 5] & 128 != 0);
                if !is_garment {
                    continue;
                }
                let color = i * 4;
                assert_eq!(p[4..6], changed[px + 4..px + 6]);
                let cov_diff = (half(p[0], p[1]) - half(changed[px], changed[px + 1])).abs() > 2e-3;
                let tr_diff = (half(p[2], p[3]) - half(changed[px + 2], changed[px + 3])).abs() > 2e-3;
                let deg = half(p[4], p[5] & 127).acos().to_degrees();
                let bin = match deg {
                    0.0..=10.0 => 0,
                    40.0..=50.0 => 1,
                    70.0..=80.0 => 2,
                    _ => {
                        outside_band_mismatch += u32::from(cov_diff || tr_diff);
                        continue;
                    }
                };
                let ndotv = half(p[4], p[5] & 127);
                assert!((ndotv - half(heavy[px + 4], heavy[px + 5] & 127)).abs() <= 2e-3);
                assert!((ndotv - half(taut[px + 4], taut[px + 5] & 127)).abs() <= 2e-3);
                n[bin] += 1;
                coverage_changed[bin] += u32::from(cov_diff);
                trans_changed[bin] += u32::from(tr_diff);
                beauty_changed[bin] +=
                    u32::from(base_beauty[color..color + 3] != shade[color..color + 3]);
                transmission[bin][0] += f64::from(half(p[2], p[3]));
                changed_transmission[bin] += f64::from(half(changed[px + 2], changed[px + 3]));
                transmission[bin][1] += f64::from(half(heavy[px + 2], heavy[px + 3]));
                transmission[bin][2] += f64::from(half(taut[px + 2], taut[px + 3]));
            }
            let means = std::array::from_fn::<_, 3, _>(|i| {
                transmission[i].map(|x| x / f64::from(n[i]))
            });
            eprintln!(
                "distance={distance} relief={relief} samples={n:?} coverage_delta={coverage_changed:?} transmission_delta={trans_changed:?} beauty_delta={beauty_changed:?} outside_bin_delta={outside_band_mismatch} transmission[20D,45D,1.6x]={means:?}"
            );
            assert!(
                n.iter().all(|&n| n >= 32),
                "missing an incidence-angle band"
            );
            assert!(
                coverage_changed.iter().all(|&c| c <= 32),
                "coverage_changed={coverage_changed:?}"
            );
            assert!(
                trans_changed.iter().all(|&c| c <= 32),
                "trans_changed={trans_changed:?}"
            );
            assert!(
                outside_band_mismatch <= 64,
                "outside_band_mismatch={outside_band_mismatch}"
            );
            for (i, mean) in means.iter().enumerate() {
                let changed_mean = changed_transmission[i] / f64::from(n[i]);
                assert!(
                    (mean[0] - changed_mean).abs() < 1e-4,
                    "bin {i} mean transmission drifted: {} vs {changed_mean}",
                    mean[0]
                );
            }
            assert!(
                beauty_changed.iter().sum::<u32>() > 100,
                "fiber relief no longer affects shading"
            );
            for [base, heavier, tauter] in means {
                assert!(heavier < base && base < tauter);
            }
        }
    }
}

#[test]
fn material_edits_update_the_shaded_view() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping dye preview");
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.textile.denier = 75.0;
    recipe.textile.base_color = [0.012, 0.018, 0.060];
    let mut state = ViewportState::new(recipe.clone());
    state.camera.distance = 0.88;
    state.camera.target = Vec3::new(0.0, 0.40, 0.02);
    state.camera.yaw = 0.25;
    let shared = Arc::new(Mutex::new(state));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let size = 512;
    let mut previous = render_offscreen(&device, &queue, &mut renderer, size);
    for step in 0..4 {
        match step {
            0 => recipe.textile.top_color = Some([0.36, 0.028, 0.11]),
            1 => recipe.textile.fiber_relief = 1.65,
            2 => recipe.textile.yarn_variation = 0.65,
            _ => {
                recipe.textile.pattern = reachin_core::PatternType::PolkaDot;
                recipe.textile.pattern_scale = 1.35;
                recipe.textile.pattern_color = Some([0.95, 0.61, 0.27]);
            }
        }
        shared.lock().unwrap().set_recipe(recipe.clone());
        let pixels = render_offscreen(&device, &queue, &mut renderer, size);
        let changes = pixels.iter().zip(&previous).filter(|(a, b)| a != b).count();
        assert!(
            changes > 500,
            "material edit {step} did not affect the frame"
        );
        previous = pixels;
    }
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/material_preview.png");
    save_rgba_png(&path, size, size, &previous);
}

#[test]
fn renders_showcase_contact_sheet_2x2() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping showcase contact sheet test");
        return;
    };

    let tile = 512u32;
    let grid_size = tile * 2;
    let mut grid = vec![0u8; (grid_size * grid_size * 4) as usize];

    let initial = find_preset("sheer_20d_black").expect("preset exists");
    let shared = Arc::new(Mutex::new(ViewportState::new(initial)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    struct Shot {
        tx: usize,
        ty: usize,
        preset_id: &'static str,
        lighting: LightingPreset,
        yaw: f32,
        pitch: f32,
        dist: f32,
        target_y: f32,
    }

    let shots = [
        // TL: sheer_20d_black (FashionSoftbox, 3/4 view)
        Shot {
            tx: 0,
            ty: 0,
            preset_id: "sheer_20d_black",
            lighting: LightingPreset::FashionSoftbox,
            yaw: 0.36,
            pitch: 0.14,
            dist: 1.50,
            target_y: 0.50,
        },
        // TR: glossy_oil_15d (WarmRim, closer 3/4 view)
        Shot {
            tx: 1,
            ty: 0,
            preset_id: "glossy_oil_15d",
            lighting: LightingPreset::WarmRim,
            yaw: -0.34,
            pitch: 0.12,
            dist: 1.18,
            target_y: 0.56,
        },
        // BL: 95D fishnet (DramaticDark, 3/4 view)
        Shot {
            tx: 0,
            ty: 1,
            preset_id: "ripped_fishnet_punk",
            lighting: LightingPreset::DramaticDark,
            yaw: 0.38,
            pitch: 0.12,
            dist: 1.38,
            target_y: 0.52,
        },
        // BR: 65D ribbed over-knee (AnimeKey, 3/4 view)
        Shot {
            tx: 1,
            ty: 1,
            preset_id: "jk_striped_overknee",
            lighting: LightingPreset::AnimeKey,
            yaw: -0.30,
            pitch: 0.13,
            dist: 1.44,
            target_y: 0.50,
        },
    ];

    for shot in shots {
        let mut r = find_preset(shot.preset_id).expect("preset must exist");
        r.style.lighting = shot.lighting;
        {
            let mut guard = shared.lock().unwrap();
            guard.set_recipe(r);
            guard.camera.yaw = shot.yaw;
            guard.camera.pitch = shot.pitch;
            guard.camera.distance = shot.dist;
            guard.camera.target = Vec3::new(0.0, shot.target_y, 0.02);
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
        }
        let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
        assert_eq!(pixels.len(), (tile * tile * 4) as usize);

        // Copy tile into 2×2 grid.
        for row in 0..tile {
            let src_start = (row * tile * 4) as usize;
            let dst_row = shot.ty as u32 * tile + row;
            let dst_start = ((dst_row * grid_size + shot.tx as u32 * tile) * 4) as usize;
            grid[dst_start..dst_start + (tile * 4) as usize]
                .copy_from_slice(&pixels[src_start..src_start + (tile * 4) as usize]);
        }
    }

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/showcase_grid.png");
    save_rgba_png(&out_path, grid_size, grid_size, &grid);
    assert!(out_path.exists(), "showcase_grid.png must be written");
}

#[test]
fn renders_pose_showcase_2x2() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping pose showcase test");
        return;
    };

    let tile = 512u32;
    let grid_size = tile * 2;
    let mut grid = vec![0u8; (grid_size * grid_size * 4) as usize];

    let initial = find_preset("sheer_20d_black").expect("preset exists");
    let shared = Arc::new(Mutex::new(ViewportState::new(initial)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    struct PoseShot {
        tx: usize,
        ty: usize,
        preset_id: &'static str,
        pose: PosePreset,
        lighting: LightingPreset,
        finish: MannequinFinish,
        yaw: f32,
        pitch: f32,
        dist: f32,
        target_y: f32,
    }

    let shots = [
        PoseShot {
            tx: 0,
            ty: 0,
            preset_id: "sheer_20d_black",
            pose: PosePreset::Contrapposto,
            lighting: LightingPreset::FashionSoftbox,
            finish: MannequinFinish::NaturalSkin,
            yaw: 0.36,
            pitch: 0.14,
            dist: 1.55,
            target_y: 0.50,
        },
        PoseShot {
            tx: 1,
            ty: 0,
            preset_id: "glossy_oil_15d",
            pose: PosePreset::HighHeel,
            lighting: LightingPreset::WarmRim,
            finish: MannequinFinish::StudioClay,
            yaw: -0.38,
            pitch: 0.12,
            dist: 1.48,
            target_y: 0.50,
        },
        PoseShot {
            tx: 0,
            ty: 1,
            preset_id: "ripped_fishnet_punk",
            pose: PosePreset::WalkStride,
            lighting: LightingPreset::DramaticDark,
            finish: MannequinFinish::NaturalSkin,
            yaw: 0.56,
            pitch: 0.14,
            dist: 1.78,
            target_y: 0.46,
        },
        PoseShot {
            tx: 1,
            ty: 1,
            preset_id: "sheer_20d_black",
            pose: PosePreset::Squat,
            lighting: LightingPreset::FashionSoftbox,
            finish: MannequinFinish::NaturalSkin,
            yaw: 0.68,
            pitch: 0.16,
            dist: 1.62,
            target_y: 0.36,
        },
    ];

    for shot in shots {
        let mut r = find_preset(shot.preset_id).expect("preset must exist");
        r.pose.preset = shot.pose;
        r.pose.mannequin_finish = shot.finish;
        r.pose.animate_walk = false;
        r.pose.use_cc0_mannequin = true;
        r.style.lighting = shot.lighting;
        {
            let mut guard = shared.lock().unwrap();
            guard.set_recipe(r);
            guard.snap_pose();
            guard.anim_time_sec = 0.0;
            guard.camera.yaw = shot.yaw;
            guard.camera.pitch = shot.pitch;
            guard.camera.distance = shot.dist;
            guard.camera.target = Vec3::new(0.0, shot.target_y, 0.06);
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
        }
        let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
        assert_eq!(pixels.len(), (tile * tile * 4) as usize);

        for row in 0..tile {
            let src_start = (row * tile * 4) as usize;
            let dst_row = shot.ty as u32 * tile + row;
            let dst_start = ((dst_row * grid_size + shot.tx as u32 * tile) * 4) as usize;
            grid[dst_start..dst_start + (tile * 4) as usize]
                .copy_from_slice(&pixels[src_start..src_start + (tile * 4) as usize]);
        }
    }

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/showcase_poses.png");
    save_rgba_png(&out_path, grid_size, grid_size, &grid);
    assert!(out_path.exists(), "showcase_poses.png must be written");
}

#[test]
fn renders_verify_seated_side_and_3q() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping seated verify test");
        return;
    };

    let tile = 512u32;
    let width = tile * 2;
    let mut strip = vec![0u8; (width * tile * 4) as usize];

    let mut r = find_preset("sheer_20d_black").expect("preset exists");
    r.silhouette.cut_type = reachin_core::CutType::Pantyhose;
    r.silhouette.s_end = 1.0;
    r.silhouette.back_seam = true;
    r.pose.preset = PosePreset::Seated;
    r.pose.animate_walk = false;
    r.pose.use_cc0_mannequin = true;
    r.pose.mannequin_finish = MannequinFinish::NaturalSkin;
    r.style.lighting = LightingPreset::FashionSoftbox;

    let shared = Arc::new(Mutex::new(ViewportState::new(r)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    let views = [
        // Left: pure side view matching user screenshot angle.
        (0usize, std::f32::consts::FRAC_PI_2, 0.04f32, 1.58f32, 0.44f32, 0.14f32),
        // Right: 3/4 view to inspect front hip crease, knees & back seam.
        (1usize, 0.72f32, 0.12f32, 1.58f32, 0.44f32, 0.14f32),
    ];

    for (tx, yaw, pitch, dist, target_y, target_z) in views {
        {
            let mut guard = shared.lock().unwrap();
            guard.snap_pose();
            guard.anim_time_sec = 0.0;
            guard.camera.yaw = yaw;
            guard.camera.pitch = pitch;
            guard.camera.distance = dist;
            guard.camera.target = Vec3::new(0.0, target_y, target_z);
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
        }
        let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
        for row in 0..tile {
            let src = (row * tile * 4) as usize;
            let dst = ((row * width + tx as u32 * tile) * 4) as usize;
            strip[dst..dst + (tile * 4) as usize]
                .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
        }
    }

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/verify_seated_side.png");
    save_rgba_png(&out_path, width, tile, &strip);
    assert!(out_path.exists(), "verify_seated_side.png must be written");
}

#[test]
fn renders_verify_transition_strip() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping transition verify test");
        return;
    };

    let tile = 384u32;
    let width = tile * 4;
    let mut strip = vec![0u8; (width * tile * 4) as usize];

    let mut r = find_preset("sheer_20d_black").expect("preset exists");
    r.silhouette.cut_type = reachin_core::CutType::Pantyhose;
    r.silhouette.s_end = 1.0;
    r.silhouette.back_seam = true;
    r.pose.preset = PosePreset::Relaxed;
    r.pose.animate_walk = false;
    r.pose.transition_duration = 0.55;
    r.pose.use_cc0_mannequin = true;
    r.style.lighting = LightingPreset::FashionSoftbox;

    let shared = Arc::new(Mutex::new(ViewportState::new(r)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    {
        let mut guard = shared.lock().unwrap();
        guard.camera.yaw = std::f32::consts::FRAC_PI_2;
        guard.camera.pitch = 0.04;
        guard.camera.distance = 1.68;
        guard.camera.target = Vec3::new(0.0, 0.46, 0.14);
        guard.camera_revision = guard.camera_revision.wrapping_add(1);
        // Settle initial Relaxed pose at t = 1.0s.
        guard.anim_time_sec = 1.0;
    }
    let _ = render_offscreen(&device, &queue, &mut renderer, tile);

    // Simulate 10s idle gap, then switch Relaxed -> Seated.
    {
        let mut guard = shared.lock().unwrap();
        guard.update_recipe(|rc| rc.pose.preset = PosePreset::Seated);
        assert!(guard.needs_animation());
    }

    let timestamps = [11.00f32, 11.18, 11.36, 11.55];
    let mut frames: Vec<Vec<u8>> = Vec::with_capacity(timestamps.len());
    for (idx, &t) in timestamps.iter().enumerate() {
        {
            let mut guard = shared.lock().unwrap();
            guard.anim_time_sec = t;
        }
        let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
        for row in 0..tile {
            let src = (row * tile * 4) as usize;
            let dst = ((row * width + idx as u32 * tile) * 4) as usize;
            strip[dst..dst + (tile * 4) as usize]
                .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
        }
        frames.push(pixels);
    }

    // Verify consecutive frames are visually distinct (smooth animation, no snap).
    let mean_abs_diff = |a: &[u8], b: &[u8]| -> f32 {
        let sum: u64 = a
            .iter()
            .zip(b.iter())
            .map(|(&x, &y)| x.abs_diff(y) as u64)
            .sum();
        sum as f32 / a.len() as f32
    };
    for pair in frames.windows(2) {
        let diff = mean_abs_diff(&pair[0], &pair[1]);
        assert!(
            diff > 0.5,
            "transition frames must differ visibly (got mean abs diff {diff:.3})"
        );
    }

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/verify_transition_strip.png");
    save_rgba_png(&out_path, width, tile, &strip);
    assert!(
        out_path.exists(),
        "verify_transition_strip.png must be written"
    );
}

#[test]
fn verify_accessories_showcase_render() {
    use reachin_core::find_accessory_kit;

    let Some((device, queue)) = request_test_device() else {
        assert!(
            std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
            "No GPU adapter available for the requested accessory resource test"
        );
        eprintln!("skipping GPU test: no adapter available");
        return;
    };

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.pose.use_cc0_mannequin = true;
    recipe.pose.mannequin_finish = MannequinFinish::NaturalSkin;
    recipe.pose.transition_duration = 0.0;
    recipe.style.lighting = LightingPreset::FashionSoftbox;

    // Combine multiple kits to verify garter belt, leg straps, heart ring,
    // draped chain, lace frill, bow, and pearl/cross charms together.
    let mut acc = find_accessory_kit("french_garter").unwrap().accessories;
    acc.extend(find_accessory_kit("tech_harness_chain").unwrap().accessories);
    acc.extend(find_accessory_kit("lolita_frill_bow").unwrap().accessories);
    recipe.accessories = acc;

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.enable_resource_qa();

    let tile = 512u32;
    let width = tile * 2;
    let mut strip = vec![0u8; (width * tile * 4) as usize];

    let views = [
        (PosePreset::Relaxed, 0.35f32, 0.08f32, 1.48f32, Vec3::new(0.0, 0.56, 0.02)),
        (PosePreset::Seated, 0.92f32, 0.14f32, 1.56f32, Vec3::new(0.0, 0.48, 0.14)),
    ];

    for (idx, (pose, yaw, pitch, dist, target)) in views.into_iter().enumerate() {
        {
            let mut guard = shared.lock().unwrap();
            guard.update_recipe(|rc| rc.pose.preset = pose);
            guard.snap_pose();
            guard.camera.yaw = yaw;
            guard.camera.pitch = pitch;
            guard.camera.distance = dist;
            guard.camera.target = target;
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
        }
        let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
        for row in 0..tile {
            let src = (row * tile * 4) as usize;
            let dst = ((row * width + idx as u32 * tile) * 4) as usize;
            strip[dst..dst + (tile * 4) as usize]
                .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
        }
    }

    let stats = shared.lock().unwrap().stats;
    assert!(stats.accessory_tris > 0, "expected rendered accessory triangles");
    let qa = renderer.resource_qa_snapshot().unwrap();
    assert_eq!(qa.ibl_batches, 1);
    assert_eq!(qa.mesh_attempts, 1);
    assert_eq!(qa.paired_mesh_uploads, 1);
    assert_eq!(qa.accepted_mesh_uploads, 1);
    assert_eq!(qa.accessory_rebuilds, 1);
    assert_eq!(qa.accessory_batch_creates, qa.accessory_batches);
    assert!(qa.accessory_batches > 0);
    assert_eq!(qa.accessory_tris, stats.accessory_tris as u64);
    assert_eq!(qa.input_recipe_revision, renderer.drawn_recipe_revision);

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/verify_accessories_showcase.png");
    save_rgba_png(&out_path, width, tile, &strip);
    assert!(out_path.exists());
}

