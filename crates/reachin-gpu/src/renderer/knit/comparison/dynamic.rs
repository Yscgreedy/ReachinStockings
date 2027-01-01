//! Read the actual vertex buffers after queue submission, including both
//! budgets in the HDR fade. Verify channel order against the immutable solver.
use super::*;
use crate::renderer::MeshBuffers;
use reachin_core::dynamics::{DynamicConfig, DynamicRegion};

fn check(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    r: &StockingRenderer,
    level: Level,
    mesh: &MeshBuffers,
) {
    let assets = r.dynamic_assets.as_ref().unwrap();
    let state = r
        .dynamic_solver
        .as_ref()
        .unwrap()
        .capture_physical_frame(&assets.lod0)
        .unwrap();
    let roots = r.shell_bindings.as_ref().unwrap().roots(level).unwrap();
    let stream = r.streams.as_ref().map(|s| &s[level as usize]);
    let rest = shell(assets, level);
    let size = mesh.vertex.size();
    let dst = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("read posed shell"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&mesh.vertex, 0, &dst, 0, size);
    queue.submit(Some(encoder.finish()));
    let slice = dst.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .unwrap();
    rx.recv().unwrap().unwrap();
    let mapped = slice.get_mapped_range().unwrap();
    let uploaded: &[GpuVertex] = bytemuck::cast_slice(&mapped);
    assert_eq!(
        uploaded.len(),
        stream.map_or(rest.vertex_count(), |s| s.corners.len())
    );
    assert_eq!(mesh.index_count as usize, rest.indices.len());
    let mut active = 0;
    for (i, v) in uploaded.iter().enumerate() {
        let (id, knit) = stream.map_or((i as u32, DISABLED), |s| s.corners[i]);
        let j = roots.map_or(id, |ids| ids[id as usize]) as usize;
        assert_eq!(v.knit, knit);
        assert_eq!(v.uv, rest.vertices[id as usize].uv);
        assert_eq!(v.position, state.positions[j]);
        assert_eq!(v.metric, state.strain_metrics[j]);
        assert_eq!(v.gap, state.gaps_m[j]);
        active += usize::from(v.gap >= 0.);
        assert!(v.normal.iter().chain(&v.tangent).all(|x| x.is_finite()));
    }
    assert!(active > 0 && active < uploaded.len());
}

#[test]
fn live_shell_uploads_follow_paused_switch_reset_and_fade() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    for (chart, contact, region) in [
        (false, true, DynamicRegion::Ankle),
        (true, false, DynamicRegion::Knee),
        (true, true, DynamicRegion::Ankle),
    ] {
        let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
        recipe.industrial = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../../../../docs/tension-v1.json"
        ))
        .unwrap();
        recipe.industrial.tension.as_mut().unwrap().contact = contact;
        recipe.industrial.dynamics = Some(DynamicConfig {
            enabled: true,
            region,
            ..Default::default()
        });
        let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.enable_resource_qa();
        renderer.set_material_knit(chart);
        shared.lock().unwrap().play_dynamic_sequence();
        let draw = |r: &mut StockingRenderer| {
            shared.lock().unwrap().anim_time_sec += 0.025;
            render_offscreen(&device, &queue, r, 128);
            let level = r.drawn_shell_level().unwrap();
            check(&device, &queue, r, level, r.stocking_mesh.as_ref().unwrap());
            if let Some(fade) = &r.fade {
                check(&device, &queue, r, fade.level, &fade.mesh);
            }
            level
        };
        renderer.set_shell_level(Level::Medium);
        for _ in 0..5 {
            assert_eq!(draw(&mut renderer), Level::Medium);
        }
        shared.lock().unwrap().toggle_dynamic_pause();
        let time = shared.lock().unwrap().dynamic_time_sec;
        assert!(time > 0.);
        for level in [Level::Coarse, Level::Medium, Level::Base] {
            renderer.set_shell_level(level);
            assert_eq!(draw(&mut renderer), level);
            assert_eq!(shared.lock().unwrap().dynamic_time_sec, time);
        }
        shared.lock().unwrap().toggle_dynamic_pause();
        shared.lock().unwrap().camera.distance = 2.4;
        renderer.set_auto_shell_level();
        for _ in 0..3 {
            assert_eq!(draw(&mut renderer), Level::Coarse);
            assert!(renderer.shell_transition_active());
        }
        assert!(shared.lock().unwrap().dynamic_time_sec > time);
        shared.lock().unwrap().reset_dynamic_simulation();
        assert_eq!(draw(&mut renderer), Level::Coarse);
        assert_eq!(shared.lock().unwrap().dynamic_time_sec, 0.);
        let qa = renderer.resource_qa_snapshot().unwrap();
        assert_eq!(qa.paired_mesh_uploads, 1);
        assert_eq!(qa.dynamic_restore_uploads, 0);
        assert_eq!(
            qa.stocking_tris,
            renderer.dynamic_assets.as_ref().unwrap().lod2.tri_count() as u64
        );
        let mut stopped = shared.lock().unwrap().recipe.clone();
        stopped.industrial.dynamics = None;
        shared.lock().unwrap().set_recipe(stopped);
        render_offscreen(&device, &queue, &mut renderer, 128);
        assert!(!renderer.shell_transition_active());
        assert_eq!(
            renderer.drawn_shell_level(),
            Some(if contact { Level::Base } else { Level::Coarse })
        );
        let restored = renderer.resource_qa_snapshot().unwrap();
        assert_eq!(restored.dynamic_restore_uploads, 1);
        assert_eq!(restored.paired_mesh_uploads, 2);
    }
}
