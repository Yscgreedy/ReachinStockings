use std::sync::{Arc, Mutex};

use glam::Vec3;
use reachin_core::{GarmentCutTemplate, LightingPreset, PosePreset, find_preset};
use wgpu::util::DeviceExt;

use super::{
    GpuVertex, MeshBuffers, StockingRenderer,
    tests::{assert_frames_match, render_offscreen, request_test_device},
};
use crate::ViewportState;

const SIZE: u32 = 128;

fn sheets(device: &wgpu::Device, faces: &[(f32, bool)], s_param: f32) -> MeshBuffers {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for &(z, rear) in faces {
        let base = vertices.len() as u32;
        let normal_z = if rear { -1.0 } else { 1.0 };
        for (x, y, u, v) in [
            (-0.16, 0.39, 0.0, 0.0),
            (0.16, 0.39, 1.0, 0.0),
            (0.16, 0.71, 1.0, 1.0),
            (-0.16, 0.71, 0.0, 1.0),
        ] {
            vertices.push(GpuVertex {
                position: [x, y, z],
                normal: [0.0, 0.0, normal_z],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [u, v],
                stretch: 1.35,
                s_param,
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
                metric: [0.0; 4],
                gap: -1.0,
                posed_area: 0.0,
                knit: super::knit::DISABLED,
            });
        }
        let faces = if rear {
            [0, 2, 1, 0, 3, 2]
        } else {
            [0, 1, 2, 0, 2, 3]
        };
        indices.extend(faces.map(|index| base + index));
    }
    let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("textile_sheet_fixture_vertices"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("textile_sheet_fixture_indices"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    MeshBuffers {
        vertex,
        index,
        index_count: indices.len() as u32,
        kinematic_area: None,
    }
}

fn center_rgb(frame: &[u8]) -> [f32; 3] {
    let radius = 5;
    let mut sum = [0u32; 3];
    for y in SIZE / 2 - radius..SIZE / 2 + radius {
        for x in SIZE / 2 - radius..SIZE / 2 + radius {
            let i = ((y * SIZE + x) * 4) as usize;
            for channel in 0..3 {
                sum[channel] += u32::from(frame[i + channel]);
            }
        }
    }
    sum.map(|value| value as f32 / (2 * radius).pow(2) as f32)
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[test]
fn hdr_beauty_filters_each_sheet_once_and_keeps_zero_effect_dof_invariant() {
    let Some((device, queue)) = request_test_device() else {
        assert!(
            std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
            "HDR transmission validation requires an actual wgpu adapter"
        );
        eprintln!("No GPU adapter available; skipping HDR transmission validation");
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.pose.preset = PosePreset::APose;
    recipe.pose.transition_duration = 0.0;
    recipe.style.lighting = LightingPreset::HighKey;
    recipe.style.macro_dof = 0.0;
    recipe.style.bloom_strength = 0.0;
    recipe.style.flyaway_fuzz = 0.0;
    recipe.industrial.dynamics = None;
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    {
        let mut state = shared.lock().unwrap();
        state.camera.target = Vec3::new(0.0, 0.55, 0.0);
        state.camera.distance = 1.75;
        state.camera.yaw = 0.0;
        state.camera.pitch = 0.0;
        state.snap_pose();
    }
    let mut renderer = StockingRenderer::new(shared.clone());
    let _ = render_offscreen(&device, &queue, &mut renderer, SIZE);
    assert!(renderer.stocking_mesh.is_some(), "fixture seed did not load");
    assert!(renderer.body_mesh.is_some(), "fixture seed body did not load");
    renderer.body_mesh = None;
    renderer.stocking_mesh = None;
    let background = center_rgb(&render_offscreen(&device, &queue, &mut renderer, SIZE));

    let s = recipe.silhouette.s_end - 0.06;
    let mut render = |faces: &[(f32, bool)]| {
        renderer.stocking_mesh = Some(sheets(&device, faces, s));
        center_rgb(&render_offscreen(&device, &queue, &mut renderer, SIZE))
    };
    let front = render(&[(0.0, false)]);
    let rear = render(&[(0.0, true)]);
    let overlap = render(&[(0.02, false), (-0.02, true)]);
    let swapped = render(&[(-0.02, true), (0.02, false)]);
    eprintln!(
        "HDR sheet center RGB: bare={background:?}, front={front:?}, rear={rear:?}, two={overlap:?}, reordered={swapped:?}"
    );

    renderer.body_mesh = Some(sheets(&device, &[(0.06, false)], s));
    renderer.stocking_mesh = None;
    let opaque = render_offscreen(&device, &queue, &mut renderer, SIZE);
    renderer.stocking_mesh = Some(sheets(&device, &[(0.02, false), (-0.02, true)], s));
    let hidden = render_offscreen(&device, &queue, &mut renderer, SIZE);
    assert_frames_match(&opaque, &hidden, 1, 4, "opaque depth blocks rear and front cloth");
    renderer.body_mesh = None;

    // A true feathered region exercises composition, not an opaque replacement.
    assert!(recipe.silhouette.has_welt());
    renderer.stocking_mesh = Some(sheets(&device, &[(0.0, false)], recipe.silhouette.s_end - 0.001));
    let off = render_offscreen(&device, &queue, &mut renderer, SIZE);
    let off_rgb = center_rgb(&off);
    recipe.style.macro_dof = 0.5;
    {
        let mut state = shared.lock().unwrap();
        state.set_recipe(recipe);
        renderer.uploaded_recipe_rev = state.recipe_revision;
    }
    let far_dof = render_offscreen(&device, &queue, &mut renderer, SIZE);
    let far_rgb = center_rgb(&far_dof);
    let far_max_delta = off
        .iter()
        .zip(&far_dof)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    eprintln!("HDR feather center RGB: FX off={off_rgb:?}, inactive far DoF={far_rgb:?}, max code delta={far_max_delta}");

    assert!(luminance(background) > luminance(front) + 4.0);
    assert!(luminance(background) > luminance(rear) + 4.0, "rear must not disappear");
    for i in 0..3 {
        assert!((front[i] - rear[i]).abs() <= 2.0, "one sheet differs by winding: {front:?} vs {rear:?}");
        assert!((overlap[i] - swapped[i]).abs() <= 1.0, "draw order changed overlap");
    }
    assert!(luminance(overlap) + 4.0 < luminance(rear), "both sheets must filter the pixel");
    assert!(luminance(off_rgb) > luminance(front) + 4.0);
    assert!(luminance(off_rgb) + 4.0 < luminance(background));
    assert_frames_match(&off, &far_dof, 1, 4, "DoF outside macro range is an identity");
}
