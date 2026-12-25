use std::sync::{Arc, Mutex};

use reachin_core::{DebugViewMode, dynamics::DynamicConfig, find_preset};

use super::{
    StockingRenderer,
    tests::{render_offscreen, request_test_device},
};
use crate::ViewportState;

#[test]
fn pre_posed_optical_area_follows_the_current_fabric_chart() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial.dynamics = Some(DynamicConfig {
        enabled: true,
        ..Default::default()
    });
    let state = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(state.clone());
    renderer.prepare(&device, &queue);

    // Keep geometry on screen fixed, but supply an analytic solved chart.
    // The legacy scalar remains pinned at 1.7 in every case.
    let source = include_str!("../shaders/stocking.wgsl")
        .replace(
            "out.s_param = in.s_param;",
            "out.s_param = in.s_param;
             if (pre_posed) {
                 var hoop = 1.10;
                 var axial = 1.20;
                 if (u.flags.z == 4u) { axial *= 0.75; }
                 if (u.flags.z == 5u) { axial *= 1.25; }
                 if (u.flags.z == 8u) { hoop = 1.20; axial = 1.10; }
                 let p = in.uv * u.fabric.xy * vec2<f32>(hoop, axial);
                 out.world_pos = vec3<f32>(p, 0.0);
                 if (u.flags.z == 6u) {
                     out.world_pos = vec3<f32>(0.12 - p.y, 0.18 + p.x, 0.05);
                 }
                 let lengths = u.fabric.xy * vec2<f32>(hoop, axial);
                 out.metric = vec4<f32>(lengths, 0.0, lengths.x * lengths.y);
                 if (u.flags.z == 2u) { out.metric.w *= 0.90; }
                 if (u.flags.z == 9u) { out.metric = vec4<f32>(0.0); }
                 out.stretch = 1.70;
             }",
        )
        .replace(
            "// --- Stocking Debug Modes ---",
            "if (pre_posed) {
                 return vec4<f32>(stretch / 3.0, smooth_area / 3.0, raw.x / 3.0, 1.0);
             }",
        );
    renderer.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("pre_posed_optical_area_probe"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    }));

    for (mode, areas, hoop) in [
        (DebugViewMode::AreaRatio, [1.32_f32, 1.32_f32], 1.10_f32),
        (DebugViewMode::Shear, [1.32, 1.32], 1.10), // Rigid transform.
        (DebugViewMode::HoopStretch, [0.99, 0.99], 1.10),
        (DebugViewMode::AxialStretch, [1.65, 1.65], 1.10),
        (DebugViewMode::Gap, [1.32, 1.32], 1.20), // Equal area, different axes.
        (DebugViewMode::UvGrid, [1.32, 1.188], 1.10), // Smoothed neighbor area.
        (DebugViewMode::Contact, [1.70, 1.70], 1.10), // No metric: legacy fallback.
    ] {
        recipe.style.debug_view = mode;
        state.lock().unwrap().set_recipe(recipe.clone());
        let pixels = render_offscreen(&device, &queue, &mut renderer, 256);
        assert!(renderer.dynamic_solver.is_some());
        let expected = [areas[0], areas[1], hoop].map(|v| (85. * v).round() as u8);
        let matches = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| {
                pixel[3] == 255
                    && pixel[..3]
                        .iter()
                        .zip(expected)
                        .all(|(value, expected)| value.abs_diff(expected) <= 2)
            })
            .count();
        eprintln!("{mode:?}: expected RGB {expected:?}, matching {matches} pixels");
        assert!(matches > 500, "{mode:?} did not use the expected optical area");
    }
}

#[test]
fn kinematic_optical_area_follows_relative_chart_deformation() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial.dynamics = None;
    recipe.pose.preset = reachin_core::PosePreset::APose;
    recipe.pose.knee_bend = 0.0;
    recipe.pose.hip_shift = 0.0;
    recipe.pose.heel_arch = 0.0;
    let state = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(state.clone());
    renderer.prepare(&device, &queue);

    // Use a known chart and keep the garment's clip-space raster unchanged.
    // Rest compatibility bias is 0.35 * (1.70 - 1.35).
    let source = include_str!("../shaders/stocking.wgsl")
        .replace(
            "fn eval_vertex(in: VertexIn) -> VertexOut {",
            "fn eval_vertex(vertex: VertexIn) -> VertexOut {
                 var in = vertex;
                 if ((u.flags.w & 1u) != 0u) { in.stretch = 1.70; }",
        )
        .replace(
            "out.s_param = in.s_param;",
            "out.s_param = in.s_param;
             if ((u.flags.w & 1u) != 0u) {
                 let lengths = u.fabric.xy * vec2<f32>(1.10, 1.20);
                 let p = in.uv * lengths;
                 out.rest_pos = vec3<f32>(p, 0.0);
                 out.world_pos = out.rest_pos;
                 out.metric = vec4<f32>(lengths, 0.0, lengths.x * lengths.y);
                 if (u.flags.z == 4u) { out.world_pos.y *= 0.75; }
                 if (u.flags.z == 5u || u.flags.z == 2u) { out.world_pos.y *= 1.25; }
                 if (u.flags.z == 6u) {
                     out.world_pos = vec3<f32>(0.12 - p.y, 0.18 + p.x, 0.05);
                     out.stretch = 2.10;
                 }
                 if (u.flags.z == 8u) { out.world_pos *= vec3<f32>(1.20, 1.0/1.20, 1.0); }
                 if (u.flags.z == 2u) { out.metric.w *= 0.90; }
                 var relative_area = 1.0;
                 if (u.flags.z == 4u) { relative_area = 0.75; }
                 if (u.flags.z == 5u) { relative_area = 1.25; }
                 // The neighboring chart triangles can deform differently.
                 if (u.flags.z == 2u) { relative_area = 1.10; }
                 out.posed_area = out.metric.w * relative_area;
                 if (u.flags.z == 9u) { out.metric = vec4<f32>(0.0); out.posed_area = 0.0; }
                 if (u.flags.z == 3u) { out.posed_area = 0.0; out.stretch = 2.0; }
             }",
        )
        .replace(
            "// --- Stocking Debug Modes ---",
            "if (!pre_posed) {
                 return vec4<f32>(stretch / 3.0, smooth_area / 3.0, raw.x / 3.0, 1.0);
             }",
        );
    renderer.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("kinematic_optical_area_probe"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    }));

    // Far optical area preserves the neutral rest baseline while following
    // the actual relative area change, not the legacy flex scalar.
    let rest = 1.32 + 0.35 * (1.70 - 1.35);
    for (mode, areas, hoop) in [
        (DebugViewMode::AreaRatio, [1.32_f32, rest], 1.10_f32),
        (DebugViewMode::Shear, [1.32, rest], 1.10),
        (DebugViewMode::HoopStretch, [0.99, rest * 0.75], 1.10),
        (DebugViewMode::AxialStretch, [1.65, rest * 1.25], 1.10),
        (DebugViewMode::Gap, [1.32, rest], 1.32),
        (DebugViewMode::UvGrid, [1.485, (1.188 + rest - 1.32) * 1.10], 1.10),
        (DebugViewMode::QuadWireframe, [1.32, 1.32 + 0.35 * (2.0 - 1.35)], 1.10),
        (DebugViewMode::Contact, [1.70, 1.70], 1.10),
    ] {
        recipe.style.debug_view = mode;
        state.lock().unwrap().set_recipe(recipe.clone());
        let pixels = render_offscreen(&device, &queue, &mut renderer, 256);
        assert!(renderer.dynamic_solver.is_none());
        let expected = [areas[0], areas[1], hoop].map(|v| (85. * v).round() as u8);
        let matches = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| {
                pixel[3] == 255
                    && pixel[..3]
                        .iter()
                        .zip(expected)
                        .all(|(value, expected)| value.abs_diff(expected) <= 2)
            })
            .count();
        eprintln!("{mode:?}: expected RGB {expected:?}, matching {matches} pixels");
        assert!(matches > 500, "{mode:?} did not use the expected optical area");
    }
}

#[test]
fn kinematic_area_cache_updates_only_for_valid_plain_reference() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    let valid_version = recipe.industrial.version;
    recipe.industrial.version = 0;
    recipe.industrial.tension = None;
    recipe.industrial.dynamics = None;
    recipe.pose.transition_duration = 0.0;
    recipe.pose.animate_walk = true;
    let state = Arc::new(Mutex::new(ViewportState::new(recipe)));
    let mut renderer = StockingRenderer::new(state.clone());
    renderer.prepare(&device, &queue);
    let cached = |renderer: &StockingRenderer| {
        renderer.stocking_mesh.as_ref().unwrap().kinematic_area.as_ref().unwrap().cached_palette()
    };

    for t in [0.0, 0.25] {
        state.lock().unwrap().anim_time_sec = t;
        render_offscreen(&device, &queue, &mut renderer, 128);
        assert!(cached(&renderer).is_none(), "invalid reference updated the cache");
    }

    state.lock().unwrap().update_recipe(|r| r.industrial.version = valid_version);
    render_offscreen(&device, &queue, &mut renderer, 128);
    let first = cached(&renderer).expect("valid plain reference did not update");

    {
        let mut s = state.lock().unwrap();
        s.anim_time_sec = 0.52;
        s.update_recipe(|r| r.textile.weave_type = reachin_core::WeaveType::MicroRib);
    }
    render_offscreen(&device, &queue, &mut renderer, 128);
    assert_eq!(cached(&renderer), Some(first), "unused nonplain area updated");

    state.lock().unwrap().update_recipe(|r| r.textile.weave_type = reachin_core::WeaveType::PlainSheerNylon);
    render_offscreen(&device, &queue, &mut renderer, 128);
    let second = cached(&renderer).expect("cache not restored for plain sheer");
    assert_ne!(second, first, "stale palette after weave change");

    {
        let mut s = state.lock().unwrap();
        s.anim_time_sec = 0.79;
        s.update_recipe(|r| r.industrial.version = 0);
    }
    render_offscreen(&device, &queue, &mut renderer, 128);
    assert_eq!(cached(&renderer), Some(second), "invalid area updated after valid");
    state.lock().unwrap().update_recipe(|r| r.industrial.version = valid_version);
    render_offscreen(&device, &queue, &mut renderer, 128);
    assert_ne!(cached(&renderer), Some(second), "stale palette after restoring reference");
}
