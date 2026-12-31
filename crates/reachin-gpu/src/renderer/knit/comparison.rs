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
    let recipe = Recipe::default();
    let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
    let g = generate(
        &recipe,
        body.as_ref(),
        reachin_core::product::AssetRef {
            id: "draw-probe".into(),
            revision: 3,
        },
    )
    .unwrap();
    let streams = LEVELS.map(|l| KnitStream::new(&g, l));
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
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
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
    // Never reinterpret LOD0-only contact gaps or solver writes as coarse data.
    recipe.industrial = reachin_core::industrial::IndustrialSpec::parse(include_str!(
        "../../../../../docs/tension-v1.json"
    ))
    .unwrap();
    renderer.set_shell_level(Level::Coarse);
    for (contact, dynamic, expected) in [
        (true, false, Level::Base),
        (false, false, Level::Coarse),
        (false, true, Level::Base),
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
