//! Controlled coupon isolated from the mannequin, lighting rig and color transform.
use super::{
    StockingRenderer,
    tests::{assert_frames_match, render_offscreen, request_test_device, save_rgba_png},
};
use crate::ViewportState;
use reachin_core::{find_preset, industrial::IndustrialSpec};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

fn report_dir() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("REACHIN_FILAMENT_REPORT")?);
    std::fs::create_dir_all(&path).unwrap();
    Some(path)
}

const COUNT: usize = 357;

pub(super) fn dispatch_sweep(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    entry: &str,
    directions: &[u8],
    total_rows: usize,
) -> Vec<[f32; 8]> {
    // All scattering and reference functions come from the production shader.
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("filament coupon"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../shaders/stocking.wgsl"),
                "\n",
                include_str!("../shaders/filament_probe.wgsl")
            )
            .into(),
        ),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });

    use wgpu::util::DeviceExt;
    let inputs = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: directions,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = (total_rows * COUNT * 32) as u64;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let output = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 4,
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: inputs.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(6, total_rows as u32, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
    queue.submit(Some(encoder.finish()));
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let rows: &[[f32; 8]] = bytemuck::cast_slice(&bytes);
    rows.to_vec()
}

#[test]
fn filament_angular_sweep() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let measured = std::env::var_os("REACHIN_FILAMENT_DIRECTIONS");
    let directions = measured
        .as_ref()
        .map_or_else(|| vec![0u8; 32], |path| std::fs::read(path).unwrap());
    assert!(directions.len() >= 32 && directions.len().is_multiple_of(32));
    let ray_count = directions.len() / 32;
    let total_rows = if measured.is_some() {
        9 + ray_count.div_ceil(COUNT)
    } else {
        9
    };
    let rows = dispatch_sweep(&device, &queue, "sweep", &directions, total_rows);
    if measured.is_some() {
        let dir = report_dir().expect("reference run needs a report directory");
        std::fs::write(
            dir.join("predicted.bin"),
            bytemuck::cast_slice(&rows[9 * COUNT..9 * COUNT + ray_count]),
        )
        .unwrap();
    }
    let mut csv = String::from(
        "scan,axis,coverage,angle_deg,ggx_fuzz,filament_fuzz,legacy_T,filament_T,hole,through,reflection,residual\n",
    );
    let glints = &rows[8 * COUNT + 4..9 * COUNT];
    for row in glints {
        assert!(row[0].abs() > 0.01 && (row[0] - row[1]).abs() < 1e-5 && row[2] == 0.);
    }
    let peak_index = |channel: usize| {
        glints
            .iter()
            .enumerate()
            .max_by(|a, b| a.1[channel].total_cmp(&b.1[channel]))
            .unwrap()
            .0
    };
    assert!(peak_index(3).abs_diff(peak_index(4)) > 60);
    let mut summary = String::from(
        "scan,axis,model,peak_angle_deg,peak,half_max_span_deg,T_at_scan_zero,T_at_scan_minus89\n",
    );
    let mut widths = [0usize; 4];
    for (id, curve) in rows.as_chunks::<COUNT>().0.iter().take(8).enumerate() {
        let mode = if id % 2 == 0 { "view" } else { "light" };
        let axis = if id & 2 == 0 { "parallel" } else { "cross" };
        let cover = if id < 4 { 0.6 } else { 0. };
        for (i, r) in curve.iter().enumerate() {
            assert!(r.iter().all(|v| v.is_finite() && *v >= 0.));
            assert!((r[4..].iter().sum::<f32>() - 1.).abs() < 2e-5);
            assert!((r[3] - r[4] - r[5]).abs() < 2e-5);
            if cover == 0. {
                assert_eq!(*r, [0., 0., 1., 1., 1., 0., 0., 0.]);
            }
            let angle = i as f32 * 0.5 - 89.;
            csv.push_str(&format!("{mode},{axis},{cover},{angle}"));
            for v in r {
                csv.push_str(&format!(",{v}"));
            }
            csv.push('\n');
        }
        if cover == 0. {
            continue;
        }
        for (j, name) in ["GGX", "fiber"].iter().enumerate() {
            let peak = curve.iter().map(|v| v[j]).fold(0f32, f32::max);
            let lo = curve.iter().position(|v| v[j] >= peak * 0.5).unwrap();
            let hi = curve.iter().rposition(|v| v[j] >= peak * 0.5).unwrap();
            assert!(peak > 0. && hi > lo && lo > 0 && hi + 1 < COUNT);
            let peak_angle = curve.iter().position(|v| v[j] == peak).unwrap() as f32 * 0.5 - 89.;
            let span = (hi - lo) as f32 * 0.5;
            summary.push_str(&format!(
                "{mode},{axis},{name},{peak_angle},{peak},{span},{},{}\n",
                curve[COUNT / 2][j + 2],
                curve[0][j + 2]
            ));
            if j == 1 {
                widths[id] = hi - lo;
                // Integrate the actual lobe over the outgoing hemisphere.
                // The compute pass returns the reflected fraction in row 8.
                let fraction = rows[8 * COUNT + id][0];
                assert!(
                    fraction > 0.0 && fraction <= 1.001,
                    "{mode} {axis}: {fraction}"
                );
            }
            eprintln!(
                "{mode} {axis} {name} peak={peak:.5} half-max span={} deg",
                (hi - lo) as f32 * 0.5
            );
        }
    }
    assert!(widths[2] > widths[0] && widths[3] > widths[1]);
    assert!((rows[COUNT / 2][3] - rows[0][3]).abs() > 0.05);
    if let Some(dir) = report_dir() {
        std::fs::write(dir.join("sweep.csv"), csv).unwrap();
        std::fs::write(dir.join("peaks.csv"), summary).unwrap();
    }
}

#[test]
fn filament_preview_repeat_and_fallback() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial =
        IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let mut render = |style, distance, yaw| {
        recipe.style.profile = style;
        {
            let mut state = shared.lock().unwrap();
            state.set_recipe(recipe.clone());
            state.camera.set_yarn_closeup(0., 0.78);
            state.camera.distance = distance;
            state.camera.yaw += yaw;
        }
        render_offscreen(&device, &queue, &mut renderer, 512)
    };
    for (name, d) in [("near", 0.11), ("mid", 0.35), ("far", 1.52)] {
        let off = render(reachin_core::StyleProfile::StylizedPbr, d, 0.);
        let on = render(reachin_core::StyleProfile::PhotorealPbr, d, 0.);
        assert!(on.iter().zip(&off).filter(|(a, b)| a != b).count() > 100);
        assert_frames_match(&on, &render(reachin_core::StyleProfile::PhotorealPbr, d, 0.), 4, 64, &format!("{name} filament repeat"));
        assert_frames_match(&off, &render(reachin_core::StyleProfile::StylizedPbr, d, 0.), 4, 64, &format!("{name} stylized repeat"));
        let mut previous = on.clone();
        let mut worst = 0f64;
        for frame in 1..=8 {
            let image = render(reachin_core::StyleProfile::PhotorealPbr, d, frame as f32 * 0.0005);
            let delta = image
                .iter()
                .zip(&previous)
                .map(|(&a, &b)| f64::from(a.abs_diff(b)))
                .sum::<f64>()
                / (512. * 512. * 3. * 255.);
            worst = worst.max(delta);
            previous = image;
        }
        eprintln!("{name} maximum full-frame mean absolute RGB step {worst:.6}");
        assert!(worst > 0. && worst < 0.025);
        if let Some(dir) = report_dir() {
            let mut pixels = Vec::new();
            for (a, b) in off.as_chunks::<2048>().0.iter().zip(on.as_chunks::<2048>().0.iter()) {
                pixels.extend_from_slice(a);
                pixels.extend_from_slice(b);
            }
            save_rgba_png(&dir.join(format!("{name}.png")), 1024, 512, &pixels);
        }
    }
}

/// Timestamp all four scene draws. Uploads, readback and presentation are outside the interval.
#[test]
fn filament_frame_times() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let features =
        wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    })) else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    if !adapter.features().contains(features) {
        eprintln!("No encoder timestamps, skipping timings");
        assert!(std::env::var_os("REACHIN_REQUIRE_TIMESTAMPS").is_none());
        return;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        ..Default::default()
    }))
    .unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial =
        IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1024,
                height: 1024,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    const N: u32 = 40;
    let query = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: None,
        ty: wgpu::QueryType::Timestamp,
        count: N * 2,
    });
    let size = 16 * u64::from(N);
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let resolve = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let info = adapter.get_info();
    eprintln!("{} {:?}", info.name, info.backend);
    let mut csv = String::from("gpu,backend,distance_m,enabled,frame,time_ms\n");
    for d in [0.11, 0.35, 1.52] {
        for style in [reachin_core::StyleProfile::StylizedPbr, reachin_core::StyleProfile::PhotorealPbr] {
            recipe.style.profile = style;
            let enabled = style == reachin_core::StyleProfile::PhotorealPbr;
            {
                let mut state = shared.lock().unwrap();
                state.set_recipe(recipe.clone());
                state.camera.set_yarn_closeup(0., 0.78);
                state.camera.distance = d;
            }
            for i in 0..N {
                let mut encoder = device.create_command_encoder(&Default::default());
                encoder.write_timestamp(&query, i * 2);
                renderer.render(&device, &queue, &view, format, 1024, 1024, &mut encoder);
                encoder.write_timestamp(&query, i * 2 + 1);
                if i == N - 1 {
                    encoder.resolve_query_set(&query, 0..N * 2, &resolve, 0);
                    encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, size);
                }
                queue.submit(Some(encoder.finish()));
            }
            let slice = read.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .unwrap();
            rx.recv().unwrap().unwrap();
            let bytes = slice.get_mapped_range().unwrap();
            let mut times = Vec::new();
            for (i, &[a, b]) in bytemuck::cast_slice::<_, [u64; 2]>(&bytes)
                .iter()
                .enumerate()
                .skip(8)
            {
                assert!(b > a);
                let ms = (b - a) as f64 * f64::from(queue.get_timestamp_period()) / 1e6;
                times.push(ms);
                csv.push_str(&format!(
                    "{},{:?},{d},{enabled},{i},{ms}\n",
                    info.name, info.backend
                ));
            }
            times.sort_by(f64::total_cmp);
            eprintln!(
                "{d} {enabled}: median {:.3} ms p95 {:.3} ms",
                (times[15] + times[16]) * 0.5,
                times[30]
            );
            drop(bytes);
            read.unmap();
        }
    }
    if let Some(dir) = report_dir() {
        std::fs::write(dir.join("timings.csv"), csv).unwrap();
    }
}

// Exclude silhouettes and background. Compare 8x8 fabric patches with an
// independently rendered 2x linear-resolution reference to detect low-frequency beats.
#[test]
fn filament_motion_and_relief() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    let spec = IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
    recipe.industrial = spec;
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    let mut optics = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    optics.prepare(&device, &queue);
    let source = include_str!("../shaders/stocking.wgsl");
    let output = "return finish_output(lit_composite, final_alpha, encode_srgb);";
    assert_eq!(source.matches(output).count(), 1);
    optics.shader=Some(device.create_shader_module(wgpu::ShaderModuleDescriptor{
        label:Some("filament coverage probe"),
        source:wgpu::ShaderSource::Wgsl(source.replace(output,"if (!in_solid_region && !in_lace_region && overlay < 0.001) { return vec4<f32>(weave_alpha, transmittance, 100.0, 1.0); } return vec4<f32>(0.0);").into()),
    }));
    let mut csv = String::from(
        "distance,blocks,max_patch_step,mean_drift,p95_patch_alias,mean_resolution_bias\n",
    );
    let luma = |pixels: &[u8], i: usize| {
        let p = &pixels[i * 4..];
        (0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])) / 255.
    };
    for distance in [0.11, 0.35, 1.52] {
        let mut pose = |relief, yaw| {
            recipe.textile.fiber_relief = relief;
            let mut state = shared.lock().unwrap();
            state.set_recipe(recipe.clone());
            state.camera.set_yarn_closeup(0., 0.78);
            state.camera.distance = distance;
            state.camera.yaw += yaw;
        };
        pose(0., 0.);
        let baseline = render_offscreen(&device, &queue, &mut optics, 512);
        let smooth = render_offscreen(&device, &queue, &mut renderer, 512);
        pose(2., 0.);
        let raised = render_offscreen(&device, &queue, &mut optics, 512);
        assert!(
            baseline
                .as_chunks::<4>()
                .0
                .iter()
                .zip(raised.as_chunks::<4>().0)
                .all(|(a, b)| a[2] == b[2]),
            "garment mask depends on relief"
        );
        assert_frames_match(
            &baseline,
            &raised,
            4,
            64,
            "coverage or transmission depends on relief",
        );
        let detailed = render_offscreen(&device, &queue, &mut renderer, 512);
        assert!(smooth != detailed);
        pose(1., 0.004);
        let end = render_offscreen(&device, &queue, &mut optics, 512);
        let mut blocks = Vec::new();
        for y in (0..512).step_by(8) {
            for x in (0..512).step_by(8) {
                let ids: [usize; 64] = std::array::from_fn(|j| (y + j / 8) * 512 + x + j % 8);
                if ids
                    .iter()
                    .all(|&i| baseline[4 * i + 2] == 255 && end[4 * i + 2] == 255)
                {
                    blocks.push(ids);
                }
            }
        }
        assert!(blocks.len() > 10);
        let means = |pixels: &[u8], scale: usize| {
            blocks
                .iter()
                .map(|block| {
                    let mut lum = 0.;
                    for &i in block {
                        for y in 0..scale {
                            for x in 0..scale {
                                lum += luma(
                                    pixels,
                                    (i / 512 * scale + y) * 512 * scale + i % 512 * scale + x,
                                );
                            }
                        }
                    }
                    lum / (64 * scale * scale) as f64
                })
                .collect::<Vec<_>>()
        };
        let mut worst = 0f64;
        let mut drift = 0f64;
        let mut alias = 0f64;
        let mut bias = 0f64;
        let mut previous = Vec::<f64>::new();
        let mut reference = 0.;
        for frame in 0..=8 {
            pose(1., frame as f32 * 0.0005);
            let a = means(&render_offscreen(&device, &queue, &mut renderer, 512), 1);
            let mean = a.iter().sum::<f64>() / a.len() as f64;
            if frame == 0 {
                reference = mean;
            }
            drift = drift.max((mean - reference).abs());
            for (curr, prev) in a.iter().zip(&previous) {
                worst = worst.max((curr - prev).abs());
            }
            if frame % 4 == 0 {
                let b = means(&render_offscreen(&device, &queue, &mut renderer, 1024), 2);
                let mut delta: Vec<_> = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).collect();
                delta.sort_by(f64::total_cmp);
                alias = alias.max(delta[delta.len() * 95 / 100]);
                bias = bias.max((mean - b.iter().sum::<f64>() / b.len() as f64).abs());
            }
            previous = a;
        }
        eprintln!(
            "distance {distance} patches {} step {worst:.5} drift {drift:.5} alias {alias:.5} bias {bias:.5}",
            blocks.len()
        );
        csv.push_str(&format!(
            "{distance},{},{worst},{drift},{alias},{bias}\n",
            blocks.len()
        ));
        assert!(worst < 0.05 && drift < 0.01 && alias < 0.04 && bias < 0.02);
    }
    if let Some(dir) = report_dir() {
        std::fs::write(dir.join("motion.csv"), csv).unwrap();
    }
}

#[test]
fn all_fresh_presets_use_unified_industrial_pipeline() {
    use reachin_core::{PRESETS, PresetCutDefaults, create_design, strain::Reference};
    for p in PRESETS {
        let r = create_design(Some(p.id), PresetCutDefaults::BundledCc0).unwrap();
        assert!(Reference::from_recipe(&r).is_some(), "{}", p.id);
        assert!(r.industrial.tension.as_ref().is_some_and(|t| t.contact), "{}", p.id);
    }
}
