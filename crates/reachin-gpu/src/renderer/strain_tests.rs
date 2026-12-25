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
