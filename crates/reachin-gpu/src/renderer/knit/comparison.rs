//! Matched material points and matched-camera RGB are separate measurements.
//! Image deltas include silhouette, filtering, lighting and body occlusion.
use super::*;
use crate::{
    ViewportState,
    renderer::tests::{render_offscreen, request_test_device, save_rgba_png},
};
use glam::{Vec3, Vec4};
use reachin_body::BodySource;
use reachin_geometry::material_field::garment::generate;
use std::sync::{Arc, Mutex};

mod dynamic;
mod motion;

const LEVELS: [Level; 3] = [Level::Base, Level::Medium, Level::Coarse];

fn phase(stream: &KnitStream, face: usize, w: [f64; 3]) -> Option<[f32; 2]> {
    let tri = stream.indices.as_chunks::<3>().0[face].map(|id| stream.corners[id as usize].1);
    if tri[0] == DISABLED {
        return None;
    }
    let a = (0..3).fold(Vec4::ZERO, |v, i| v + Vec4::from(tri[i]) * w[i] as f32);
    Some([a.x, stream.course(a)])
}

#[test]
fn transferred_draw_corners_preserve_phase() {
    for stable in [false, true] {
        check_phase(stable);
    }
}

fn check_phase(stable: bool) {
    let mut recipe = Recipe::default();
    if let Some(t) = &mut recipe.industrial.tension {
        t.contact = false;
    }
    let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
    let build = if stable {
        reachin_geometry::material_field::garment::generate_preview
    } else {
        generate
    };
    let g = build(
        &recipe,
        body.as_ref(),
        reachin_core::product::AssetRef {
            id: "draw-probe".into(),
            revision: 3,
        },
    )
    .unwrap();
    let streams = LEVELS.map(|l| KnitStream::new(&g, l).stabilized(stable));
    for (level, stream) in LEVELS.into_iter().zip(&streams) {
        let mesh = g.mesh(level);
        let mut spans = [0; 7];
        for face in g.faces(level) {
            if let Coverage::Leg(parts) = &face.coverage {
                spans[parts.last().unwrap().chart - parts.first().unwrap().chart] += 1;
            }
        }
        assert!(spans[2] > 0);
        assert_eq!(stream.coverage.fallback_faces, 0);
        if stable {
            assert!(streams[0].coverage.panel_faces > 0);
            assert_eq!(stream.coverage.panel_faces, streams[0].coverage.panel_faces);
        }
        assert_eq!(mesh.indices.len(), stream.indices.len());
        for (&raw, &draw) in mesh.indices.iter().zip(&stream.indices) {
            assert_eq!(raw, stream.corners[draw as usize].0);
        }
        assert!(stream.corners.len() * 2 < stream.indices.len());
        eprintln!(
            "{level:?} triangles={} vertices={} {:?} upload={} bytes",
            mesh.tri_count(),
            mesh.vertices.len(),
            stream.coverage,
            stream.corners.len() * size_of::<GpuVertex>()
        );
        if level == Level::Base {
            continue;
        }
        let transfer = g.transfer(level).unwrap();
        let w = [0.25, 0.5, 0.25];
        let mut matched = [0; 2];
        let mut worst = 0f32;
        for face in 0..g.mesh(Level::Base).tri_count() {
            let Some(src) = phase(&streams[0], face, w) else {
                continue;
            };
            let Ok(hit) = transfer.map(face, w, true) else {
                continue;
            };
            let Some(dst) = phase(stream, hit.face, hit.weights) else {
                continue;
            };
            matched[usize::from(!hit.exact)] += 1;
            for (a, b) in src.into_iter().zip(dst) {
                let d = a - b;
                worst = worst.max((d - d.round()).abs());
            }
        }
        eprintln!("{level:?} exact/approx={matched:?} worst={worst}");
        assert!(matched.iter().sum::<usize>() * 100 > g.mesh(Level::Base).tri_count() * 98);
        assert!(worst < 0.001);
    }
}

fn rgb_delta(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let sum: u64 = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .map(|(x, y)| (0..3).map(|k| u64::from(x[k].abs_diff(y[k]))).sum::<u64>())
        .sum();
    sum as f64 / (a.len() / 4 * 3) as f64
}

#[test]
fn regional_lod_and_bend_sweep() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        eprintln!("No GPU, skipping regional comparisons");
        return;
    };
    let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
    recipe.pose.preset = reachin_core::PosePreset::APose;
    recipe.pose.transition_duration = 0.;
    recipe.pose.knee_bend = 0.;
    recipe.pose.animate_walk = false;
    if let Some(profile) = &mut recipe.industrial.tension {
        profile.contact = false;
    }
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    let size = 256;
    let draw = |r: &mut StockingRenderer| render_offscreen(&device, &queue, r, size);
    draw(&mut renderer);
    let capture = std::env::var_os("REACHIN_KNIT_CAPTURE").map(std::path::PathBuf::from);
    let mut strips = Vec::new();
    for (zone, s) in [
        ("toe", 0.02),
        ("ankle", 0.19),
        ("knee", 0.51),
        ("welt", recipe.silhouette.coverage_bounds()[1] - 0.015),
    ] {
        let mesh = &renderer.dynamic_assets.as_ref().unwrap().lod0;
        let point = mesh
            .vertices
            .iter()
            .filter(|v| v.position[0] > 0. && (v.s_param - s).abs() < 0.024)
            .max_by(|a, b| a.position[2].total_cmp(&b.position[2]))
            .unwrap();
        {
            let mut state = shared.lock().unwrap();
            state.camera.target = Vec3::from(point.position);
            state.camera.distance = 0.13;
            state.camera.pitch = if zone == "toe" { 0.42 } else { 0. };
            state.camera.yaw = 0.;
        }
        let mut row = Vec::new();
        for enabled in [false, true] {
            renderer.set_material_knit(enabled);
            let frames = LEVELS.map(|level| {
                renderer.set_shell_level(level);
                let pixels = draw(&mut renderer);
                assert_eq!(renderer.drawn_shell_level(), Some(level));
                assert_eq!(renderer.knit_coverage().is_some(), enabled);
                let mesh = shell(renderer.dynamic_assets.as_ref().unwrap(), level);
                assert_eq!(
                    renderer.stocking_mesh.as_ref().unwrap().index_count as usize,
                    mesh.indices.len()
                );
                pixels
            });
            renderer.set_shell_level(Level::Base);
            assert!(
                frames[0] == draw(&mut renderer),
                "LOD round trip changed {zone}"
            );
            let delta = [1, 2].map(|i| rgb_delta(&frames[0], &frames[i]));
            eprintln!("{zone} chart={enabled} LOD1/2 RGB MAE={delta:.4?}");
            row.extend(frames);
        }
        assert!(
            rgb_delta(&row[0], &row[3]) > 0.,
            "no chart signal in {zone}"
        );
        strips.push(row);
    }
    if let Some(dir) = capture {
        let mut sheet = Vec::new();
        for row in strips {
            for i in 0..size as usize {
                let stride = size as usize * 4;
                for frame in &row {
                    sheet.extend_from_slice(&frame[i * stride..(i + 1) * stride]);
                }
            }
        }
        save_rgba_png(&dir.join("regions.png"), size * 6, size * 4, &sheet);
    }
    // Small knee bends at a fixed camera. Compare a switched frame with
    // the same pose at constant LOD0, not with a different pose.
    {
        let mut state = shared.lock().unwrap();
        state.camera.target = Vec3::new(0.105, 0.49, 0.05);
        state.camera.distance = 0.19;
    }
    for enabled in [false, true] {
        renderer.set_material_knit(enabled);
        let mut base = Vec::new();
        let mut switched = Vec::new();
        for i in 0..9 {
            recipe.pose.knee_bend = i as f32 * 0.01;
            shared.lock().unwrap().set_recipe(recipe.clone());
            renderer.set_shell_level(Level::Base);
            base.push(draw(&mut renderer));
            renderer.set_shell_level(LEVELS[[0, 0, 1, 1, 2, 2, 1, 1, 0][i]]);
            switched.push(draw(&mut renderer));
        }
        let peak = |frames: &[Vec<u8>]| {
            frames
                .windows(2)
                .map(|w| rgb_delta(&w[0], &w[1]))
                .fold(0f64, f64::max)
        };
        let extra = (0..9)
            .map(|i| rgb_delta(&base[i], &switched[i]))
            .fold(0f64, f64::max);
        eprintln!(
            "bend chart={enabled} peak fixed={:.4} switched={:.4} same-pose={extra:.4}",
            peak(&base),
            peak(&switched)
        );
        assert!(peak(&base) > 0. && extra > 0.);
        assert!(base[8] == switched[8]);
    }
    // Same camera and pose across both endpoints and every transition frame.
    shared.lock().unwrap().camera.distance = 1.12;
    renderer.set_shell_level(Level::Medium);
    let end = draw(&mut renderer);
    renderer.set_shell_level(Level::Base);
    let start = draw(&mut renderer);
    renderer.set_auto_shell_level();
    let mut sweep = Vec::new();
    for i in 0..=9 {
        shared.lock().unwrap().anim_time_sec = i as f32 * 0.02;
        sweep.push(draw(&mut renderer));
        assert_eq!(renderer.shell_transition_active(), i < 8);
    }
    assert!(start == sweep[0] && end == sweep[9]);
    let hard = rgb_delta(&start, &end);
    let peak = sweep
        .windows(2)
        .map(|w| rgb_delta(&w[0], &w[1]))
        .fold(0., f64::max);
    eprintln!("auto 0->1 hard={hard} peak={peak}");
    assert!(peak > 0. && peak < hard * 0.6);
    renderer.set_shell_level(Level::Base);
    draw(&mut renderer);
    renderer.set_auto_shell_level();
    for (distance, expected) in [
        (0.99, 0),
        (1.04, 0),
        (1.11, 1),
        (0.99, 1),
        (1.04, 1),
        (2.04, 1),
        (1.97, 1),
        (2.21, 2),
        (1.96, 2),
        (2.05, 2),
        (1.79, 1),
        (0.89, 0),
        (3.0, 2),
        (0.5, 0),
    ] {
        shared.lock().unwrap().anim_time_sec += 0.25;
        shared.lock().unwrap().camera.distance = distance;
        draw(&mut renderer);
        assert_eq!(renderer.drawn_shell_level(), Some(LEVELS[expected]));
    }
    // Reverse a direct two-level jump without resetting its weights.
    shared.lock().unwrap().anim_time_sec += 0.25;
    draw(&mut renderer);
    shared.lock().unwrap().camera.distance = 3.;
    draw(&mut renderer);
    shared.lock().unwrap().anim_time_sec += 0.04;
    draw(&mut renderer);
    let weight = renderer.fade.as_ref().unwrap().old_weight;
    shared.lock().unwrap().camera.distance = 0.5;
    draw(&mut renderer);
    assert_eq!(renderer.drawn_shell_level(), Some(Level::Base));
    assert_eq!(renderer.fade.as_ref().unwrap().old_weight, 1. - weight);
    // Never reinterpret LOD0-only contact gaps or solver writes as coarse data.
    recipe.industrial = reachin_core::industrial::IndustrialSpec::parse(include_str!(
        "../../../../../docs/tension-v1.json"
    ))
    .unwrap();
    renderer.set_shell_level(Level::Coarse);
    for (contact, dynamic, expected) in [
        (true, false, Level::Base),
        (false, false, Level::Coarse),
        (false, true, Level::Coarse),
        (true, true, Level::Coarse),
        (false, false, Level::Coarse),
    ] {
        recipe.industrial.tension.as_mut().unwrap().contact = contact;
        recipe.industrial.dynamics = dynamic.then(|| reachin_core::dynamics::DynamicConfig {
            enabled: true,
            ..Default::default()
        });
        shared.lock().unwrap().set_recipe(recipe.clone());
        draw(&mut renderer);
        assert_eq!(renderer.drawn_shell_level(), Some(expected));
        assert_eq!(renderer.dynamic_solver.is_some(), dynamic);
        assert!(renderer.knit_coverage().is_some());
    }
}

// Read linear highlight and beauty luminance before tone mapping. Compare
// only common shell pixels. A second temporal difference is a flicker proxy,
// not motion-compensated error or a perceptual threshold.
#[test]
fn stable_highlight_replay() {
    use crate::renderer::tests::{read_linear_rgb16, render_offscreen_with_format};
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut r = reachin_core::find_preset("sheer_20d_black").unwrap();
    r.pose.preset = reachin_core::PosePreset::APose;
    r.pose.animate_walk = false;
    r.pose.transition_duration = 0.;
    r.pose.knee_bend = 0.;
    if let Some(t) = &mut r.industrial.tension {
        t.contact = false;
    }
    let shared = Arc::new(Mutex::new(ViewportState::new(r.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.set_material_knit(true);
    renderer.prepare(&device, &queue);
    let marker = "+ (sss_bleed + spec_total * fold_ao) * surface_cover;";
    let source = crate::shaders::STOCKING_WGSL;
    assert_eq!(source.matches(marker).count(), 1);
    let shader = source.replace(marker, &format!("{marker}
        let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
        return vec4<f32>(dot(spec_total * fold_ao * surface_cover, luma), dot(lit_composite, luma), -0.001 - transmittance, 1.0);"));
    renderer.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("knit_stability"),
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    }));
    let draw = |r: &mut StockingRenderer| {
        render_offscreen_with_format(&device, &queue, r, 384, wgpu::TextureFormat::Rgba16Float)
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| read_linear_rgb16(b))
            .collect::<Vec<_>>()
    };
    let mut rest = StockingRenderer::new(shared.clone());
    rest.set_material_knit(true);
    rest.prepare(&device, &queue);
    // Center half floats near the two study regions to retain subpixel precision.
    let rest_source = source.replace(
        marker,
        &format!(
            "{marker}
        let center = select(vec3f(0.1,0.445,0.04),vec3f(0.1,0.04,0.18),in.rest_pos.y < 0.2);
        return vec4f(in.rest_pos - center, 1.0);"
        ),
    );
    rest.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rest_reprojection"),
        source: wgpu::ShaderSource::Wgsl(rest_source.into()),
    }));
    let mut positions = Vec::new();
    let mut compensated = Vec::new();
    let mut results = Vec::new();
    // Third pass reuses the E3 geometry and normals, changing only the filter flag.
    let mut topology = Vec::new();
    for (stable, filtered) in [(false, false), (true, true), (true, false)] {
        renderer.set_knit_stabilization(stable);
        if stable && !filtered {
            renderer.streams = renderer
                .streams
                .take()
                .map(|s| s.map(|stream| stream.stabilized(false)));
            renderer.select_shell(&device, 0.1, false, true, None);
        }
        let mut counts = Vec::new();
        let mut transmission = [0f64; 2];
        let mut silhouette = [0f64; 2];
        let mut jumps = [0f64; 2];
        let mut flicker = [0f64; 2];
        let mut energy = 0.;
        let mut tracked = [0.; 2];
        for (region, (zone, target, distance)) in [
            ("calf", Vec3::new(0.12, 0.42, 0.025), 0.105),
            ("knee", Vec3::new(0.105, 0.49, 0.05), 0.15),
            ("toe", Vec3::new(0.10, 0.04, 0.18), 0.14),
        ]
        .into_iter()
        .enumerate()
        {
            if !stable {
                positions.push(Vec::new());
            }
            {
                let mut s = shared.lock().unwrap();
                s.camera.set_yarn_closeup(0., 0.78);
                s.camera.target = target;
                s.camera.distance = distance;
                if zone == "toe" {
                    s.camera.pitch = 0.42;
                }
            }
            let mut frames = Vec::new();
            for i in 0..9 {
                r.pose.knee_bend = 0.001 * i as f32;
                shared.lock().unwrap().set_recipe(r.clone());
                renderer.set_shell_level(Level::Base);
                frames.push(draw(&mut renderer));
                if !stable {
                    positions[region].push(draw(&mut rest));
                }
            }
            let score = motion::measure(zone, &positions[region], &frames, 384);
            for j in 0..2 {
                tracked[j] += score[j];
            }
            let mut local = [0f64; 2];
            let mut count = 0;
            for w in frames.windows(3) {
                for ((a, b), c) in w[0].iter().zip(&w[1]).zip(&w[2]) {
                    if a[2] >= 0. || b[2] >= 0. || c[2] >= 0. {
                        continue;
                    }
                    count += 1;
                    for j in 0..2 {
                        local[j] += f64::from((a[j] - 2. * b[j] + c[j]).abs());
                    }
                }
            }
            assert!(count > 10000, "{zone} missing shell");
            for j in 0..2 {
                local[j] /= count as f64;
                flicker[j] += local[j];
            }
            let base = frames.last().unwrap();
            let mut delta = [0.; 2];
            let mut sum = 0.;
            for (i, level) in [Level::Medium, Level::Coarse].into_iter().enumerate() {
                renderer.set_shell_level(level);
                let other = draw(&mut renderer);
                assert_eq!(renderer.drawn_shell_level(), Some(level));
                let assets = renderer.dynamic_assets.as_ref().unwrap();
                assert!(assets.lod2.tri_count() < assets.lod1.tri_count());
                counts.push(shell(assets, level).tri_count());
                let stream = &renderer.streams.as_ref().unwrap()[level as usize];
                assert!(
                    stream
                        .corners
                        .iter()
                        .all(|(_, a)| *a == DISABLED || (a[2] > 0.5) == filtered)
                );
                let mut t = 0.;
                let mut xor = 0;
                let mut n = 0;
                for (a, b) in base.iter().zip(&other) {
                    xor += usize::from((a[2] < 0.) != (b[2] < 0.));
                    if a[2] >= 0. || b[2] >= 0. {
                        continue;
                    }
                    t += f64::from((a[2] - b[2]).abs());
                    delta[i] += f64::from((a[0] - b[0]).abs());
                    if i == 0 {
                        sum += f64::from(a[0]);
                    }
                    n += 1;
                }
                assert!(n > 1000);
                if i == 0 {
                    sum /= n as f64;
                    energy += sum;
                }
                delta[i] /= n as f64;
                silhouette[i] += xor as f64 / (n + xor) as f64;
                transmission[i] += t / n as f64;
                jumps[i] += delta[i];
            }
            if stable && zone == "toe" {
                assert!(delta.iter().all(|&d| d < 0.001), "toe highlight {delta:?}");
            }
            eprintln!(
                "{zone} stable={stable} second diff spec/beauty={local:.7?} highlight jump={delta:.7?} mean={sum:.6}"
            );
        }
        eprintln!(
            "stable={stable} filtered={filtered} transmission MAE={:?}",
            transmission.map(|v| v / 3.)
        );
        assert!(
            transmission
                .iter()
                .all(|v| v.is_finite() && *v >= 0. && *v <= 3.)
        );
        eprintln!("mask XOR/union={:?}", silhouette.map(|v| v / 3.));
        compensated.push(tracked);
        topology.push((counts, silhouette));
        results.push((jumps, flicker, energy, transmission));
    }
    eprintln!("motion compensated {compensated:?}");
    assert!(compensated[1][0] < compensated[2][0]);
    assert!(compensated[1][1] < compensated[2][1]);
    eprintln!("E2/E5/E5-unfiltered {results:?}");
    assert_eq!(topology[1], topology[2]);
    assert!(results[1].1[0] < results[2].1[0]);
    assert!((0.85..1.15).contains(&(results[1].2 / results[2].2)));
    for i in 0..2 {
        assert!(
            results[1].3[i] < results[2].3[i],
            "transmission at level {}",
            i + 1
        );
        assert!(
            results[1].0[i] < results[0].0[i],
            "highlight jump at level {}",
            i + 1
        );
        assert!(
            results[1].1[i] < results[0].1[i],
            "temporal second difference channel {i}"
        );
    }
    assert!(results[0].2 > 0.);
    assert!((0.85..1.15).contains(&(results[1].2 / results[0].2)));
}
