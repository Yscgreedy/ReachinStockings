use std::{
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use reachin_core::{PosePreset, find_preset};
use reachin_geometry::generate_stocking_assets_for_body;

use super::*;
use crate::ViewportState;

mod optics;
mod showcase;

#[test]
fn headless_preview_uses_the_selected_rest_mesh_and_skeleton() {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    let mut renderer = StockingRenderer::new(Arc::new(Mutex::new(ViewportState::new(
        recipe.clone(),
    ))));

    let mut triangle_counts = Vec::new();
    for mannequin in reachin_core::BuiltinMannequin::ALL {
        recipe.pose.mannequin = mannequin;
        let source = BodySource::from_recipe(&recipe).unwrap();
        let actual = renderer.build_assets(&recipe, &source, 0).unwrap().lod0;
        let profile = source.load().unwrap();
        let expected = generate_stocking_assets_for_body(&recipe, profile.as_ref()).lod0;
        assert_eq!(actual.indices, expected.indices);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&actual.vertices),
            bytemuck::cast_slice::<_, u8>(&expected.vertices)
        );
        for (a, b) in renderer.skeleton.joints.iter().zip(&profile.skeleton().joints) {
            assert_eq!(a.inverse_bind_matrix, b.inverse_bind_matrix);
        }
        triangle_counts.push(actual.tri_count());
    }
    assert!(triangle_counts[0] > 0 && triangle_counts[1] > 0 && triangle_counts[2] > 0);
    assert_ne!(triangle_counts[0], triangle_counts[1]);
    assert_ne!(triangle_counts[0], triangle_counts[1]);
}

#[test]
fn selecting_same_external_path_reloads_the_preview_profile() {
    let dir = std::env::temp_dir().join(format!("reachin_body_reload_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("body.obj");
    let obj = include_str!("../../../reachin-body/assets/mannequins/cc0_female_lower.obj");
    fs::write(&path, obj).unwrap();

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.body_mesh_path = Some(path.to_string_lossy().into_owned());
    let source = BodySource::from_recipe(&recipe).unwrap();
    let state = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(state.clone());
    let reload = || {
        let mut state = state.lock().unwrap();
        state.set_recipe(recipe.clone());
        state.body_revision
    };

    let first_revision = reload();
    let first = renderer.build_assets(&recipe, &source, first_revision).unwrap();
    let loaded = renderer.cached_body_profile.as_ref().unwrap().2.clone();
    fs::write(&path, "no body vertices").unwrap();

    // A superseded cut drops draw meshes, not the selected file snapshot.
    renderer.discard_draw_meshes();
    let cached = renderer.build_assets(&recipe, &source, first_revision).unwrap();
    assert!(Arc::ptr_eq(&renderer.cached_body_profile.as_ref().unwrap().2, &loaded));
    assert_eq!(first.lod0.indices, cached.lod0.indices);

    // Deliberate same-file reload observes the new file and reports failure.
    assert!(renderer.build_assets(&recipe, &source, reload()).is_err());
    fs::write(&path, obj).unwrap();
    let recovered = renderer.build_assets(&recipe, &source, reload()).unwrap();
    assert!(!first.lod0.indices.is_empty());
    assert_eq!(first.lod0.indices, recovered.lod0.indices);

    let _ = fs::remove_dir_all(&dir);
}

pub(super) fn request_test_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .ok()?;

    eprintln!("Test GPU: {:?}", adapter.get_info());
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("verify_device"),
        ..Default::default()
    }))
    .ok()
}

pub(super) fn render_offscreen(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut StockingRenderer,
    size: u32,
) -> Vec<u8> {
    render_offscreen_with_format(
        device,
        queue,
        renderer,
        size,
        wgpu::TextureFormat::Rgba8Unorm,
    )
}

pub(super) fn render_offscreen_with_format(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut StockingRenderer,
    size: u32,
    format: wgpu::TextureFormat,
) -> Vec<u8> {
    render_offscreen_rect(device, queue, renderer, size, size, format)
}

pub(super) fn render_offscreen_rect(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut StockingRenderer,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> Vec<u8> {
    let pixel_bytes = format.block_copy_size(None).unwrap();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("verify_target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

    let bytes_per_row = (width * pixel_bytes).div_ceil(256) * 256;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("verify_readback"),
        size: (bytes_per_row * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("verify_encoder"),
    });
    renderer.render(device, queue, &view, format, width, height, &mut encoder);
    encoder.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    rx.recv().unwrap().unwrap();

    let mapped = slice.get_mapped_range().expect("map range");
    let mut pixels = Vec::with_capacity((width * height * pixel_bytes) as usize);
    for row in 0..height {
        let start = (row * bytes_per_row) as usize;
        let end = start + (width * pixel_bytes) as usize;
        pixels.extend_from_slice(&mapped[start..end]);
    }
    drop(mapped);
    readback.unmap();
    pixels
}

/// Apple Silicon Metal fragment derivatives can differ by 1 LSB on a handful
/// of 2x2 boundary quads between identical renders. Enforce both tight channel
/// delta and tiny differing pixel count so real regressions still fail loudly.
pub(super) fn assert_frames_match(
    a: &[u8],
    b: &[u8],
    max_channel_delta: u8,
    max_diff_pixels: usize,
    label: &str,
) {
    assert_eq!(a.len(), b.len(), "{label}: frame byte length mismatch");
    let mut diff_pixels = 0usize;
    let mut worst_delta = 0u8;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let d = (0..4).map(|k| pa[k].abs_diff(pb[k])).max().unwrap_or(0);
        if d > 0 {
            diff_pixels += 1;
            worst_delta = worst_delta.max(d);
        }
    }
    assert!(
        worst_delta <= max_channel_delta && diff_pixels <= max_diff_pixels,
        "{label}: frames diverged ({diff_pixels} pixels, max channel delta {worst_delta}; allowed <= {max_diff_pixels} pixels, delta <= {max_channel_delta})"
    );
}

pub(super) fn save_rgba_png(path: &Path, width: u32, height: u32, pixels: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(file) = fs::File::create(path) {
        let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        if let Ok(mut writer) = enc.write_header() {
            let _ = writer.write_image_data(pixels);
        }
    }
}

#[test]
fn uniforms_struct_is_16_byte_aligned() {
    assert_eq!(std::mem::size_of::<Uniforms>() % 16, 0);
    assert_eq!(std::mem::size_of::<Uniforms>(), 1760);
    assert_eq!(std::mem::offset_of!(Uniforms, highlight), 1744);
    assert_eq!(std::mem::offset_of!(Uniforms, pbr_controls), 1488);
    assert_eq!(std::mem::offset_of!(Uniforms, groups), 1504);
    assert_eq!(std::mem::size_of::<crate::bundle::Preview>(), 240);
    assert_eq!(std::mem::align_of::<Uniforms>(), 4);
    assert_eq!(std::mem::size_of::<SkinUniforms>() % 16, 0);
    assert_eq!(std::mem::size_of::<SkinUniforms>(), 1184);
    assert_eq!(std::mem::size_of::<BloomUniforms>() % 16, 0);
    assert_eq!(std::mem::size_of::<BloomUniforms>(), 16);
    assert_eq!(std::mem::size_of::<SssUniforms>() % 16, 0);
    assert_eq!(std::mem::size_of::<SssUniforms>(), 16);
    // Match every member offset in the stocking WGSL host-shareable layouts.
    // This is a byte-layout contract, not a requirement that Rust align_of be 16.
    assert_eq!(std::mem::size_of::<RenderExt>(), 112);
    assert_eq!(std::mem::offset_of!(Uniforms, view_proj), 0);
    assert_eq!(std::mem::offset_of!(Uniforms, camera_pos), 64);
    assert_eq!(std::mem::offset_of!(Uniforms, base_color), 80);
    assert_eq!(std::mem::offset_of!(Uniforms, skin_color), 96);
    assert_eq!(std::mem::offset_of!(Uniforms, params_a), 112);
    assert_eq!(std::mem::offset_of!(Uniforms, params_b), 128);
    assert_eq!(std::mem::offset_of!(Uniforms, params_c), 144);
    assert_eq!(std::mem::offset_of!(Uniforms, top_dye), 160);
    assert_eq!(std::mem::offset_of!(Uniforms, motif_dye), 176);
    assert_eq!(std::mem::offset_of!(Uniforms, pbr_spec), 192);
    assert_eq!(std::mem::offset_of!(Uniforms, pbr_coat), 208);
    assert_eq!(std::mem::offset_of!(Uniforms, pbr_fuzz), 224);
    assert_eq!(std::mem::offset_of!(Uniforms, pbr_ext), 240);
    assert_eq!(std::mem::offset_of!(Uniforms, flags), 256);
    assert_eq!(std::mem::offset_of!(Uniforms, extra_flags), 272);
    assert_eq!(std::mem::offset_of!(Uniforms, fabric), 288);
    assert_eq!(std::mem::offset_of!(Uniforms, winding), 304);
    assert_eq!(std::mem::offset_of!(Uniforms, loads), 448);
    assert_eq!(std::mem::offset_of!(SkinUniforms, joints), 0);
    assert_eq!(std::mem::offset_of!(SkinUniforms, feet_xz), 1024);
    assert_eq!(std::mem::offset_of!(SkinUniforms, joint_flex), 1040);
    assert_eq!(std::mem::offset_of!(SkinUniforms, mannequin_flags), 1056);
    assert_eq!(std::mem::offset_of!(SkinUniforms, ankle_flex), 1072);
    assert_eq!(std::mem::offset_of!(SkinUniforms, leg_joints), 1088);
    assert_eq!(std::mem::offset_of!(RenderExt, light_view_proj), 0);
    assert_eq!(std::mem::offset_of!(RenderExt, viewport_size), 64);
    assert_eq!(std::mem::offset_of!(RenderExt, fx_params), 80);
    assert_eq!(std::mem::offset_of!(RenderExt, shadow_params), 96);
}

pub(super) fn read_linear_rgb16(pixel: &[u8]) -> [f32; 3] {
    std::array::from_fn(|k| {
        let bits = u16::from_le_bytes([pixel[k * 2], pixel[k * 2 + 1]]);
        let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
        let mantissa = f32::from(bits & 1023);
        let exp = i32::from((bits >> 10) & 31);
        assert!(exp < 31, "nonfinite shader readback");
        sign * if exp == 0 {
            mantissa * 2.0_f32.powi(-24)
        } else {
            (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exp - 15)
        }
    })
}

#[test]
fn specular_weight_changes_only_primary_lobes() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        eprintln!("No adapter available for specular weight regression");
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.textile.specular_roughness_override = Some(0.45);
    recipe.textile.coat_weight_override = Some(0.35);
    recipe.textile.sheen = 0.4;
    recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
    recipe.silhouette.lace_welt = false;
    recipe.silhouette.back_seam = false;
    recipe.pose.preset = PosePreset::APose;
    recipe.pose.animate_walk = false;
    recipe.pose.transition_duration = 0.0;
    recipe.pose.knee_bend = 0.0;
    recipe.pose.hip_shift = 0.0;
    if let Some(tension) = recipe.industrial.tension.as_mut() {
        tension.contact = false;
    }

    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut diagnostic = StockingRenderer::new(shared.clone());
    diagnostic.prepare(&device, &queue);
    // Read the actual Photoreal shading locals before composite. Positive
    // channels describe the separated lobe coefficients; negative B tags
    // the garment and encodes its unmodified transmittance.
    let source = crate::shaders::STOCKING_WGSL;
    let marker = "// A shading-only fold must not absorb the separately composited background.";
    assert_eq!(source.matches(marker).count(), 1);
    let instrumented = source.replace(marker, &format!(
        "if (!in_solid_region) {{
         let main = spec_k + spec_f + dot(main_ibl, vec3<f32>(0.33333333)) +
                    glint_k * 1.25 * specular_weight +
                    (legacy_strip_gain - coat_strip_gain) * specular_weight;
         let retained = coat_k + dot(coat_ibl + fuzz_energy, vec3<f32>(0.33333333)) + coat_strip_gain;
         return vec4<f32>(main, retained, -1.0 - transmittance, 1.0);
         }}
{marker}"
    ));
    diagnostic.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("production_specular_weight_probe"),
        source: wgpu::ShaderSource::Wgsl(instrumented.into()),
    }));
    let mut capture = |renderer: &mut StockingRenderer, weight, coat_roughness, format| {
        recipe.textile.specular_weight_override = weight;
        recipe.textile.coat_roughness_override = coat_roughness;
        shared.lock().unwrap().set_recipe(recipe.clone());
        render_offscreen_with_format(&device, &queue, renderer, 256, format)
    };
    let auto = capture(&mut diagnostic, None, None, wgpu::TextureFormat::Rgba16Float);
    let one = capture(&mut diagnostic, Some(1.0), None, wgpu::TextureFormat::Rgba16Float);
    let half_weight = capture(&mut diagnostic, Some(0.5), None, wgpu::TextureFormat::Rgba16Float);
    let zero = capture(&mut diagnostic, Some(0.0), None, wgpu::TextureFormat::Rgba16Float);

    let read = |p: &[u8]| read_linear_rgb16(p);
    let near = |a: f32, b: f32| (a-b).abs() <= 0.003 + 0.004 * a.abs().max(b.abs());
    let mut samples = 0;
    let mut energetic = 0;
    let mut retained = 0;
    let mut unmatched = 0;
    for (((a, b), c), d) in auto.as_chunks::<8>().0.iter().zip(one.as_chunks::<8>().0)
        .zip(half_weight.as_chunks::<8>().0).zip(zero.as_chunks::<8>().0)
    {
        let [a, b, c, d] = [a, b, c, d].map(|p| read(p));
        let marked = [a, b, c, d].map(|x| x[2] < -0.5);
        if !marked.into_iter().any(|x| x) {
            continue;
        }
        if !marked.into_iter().all(|x| x) {
            unmatched += 1;
            continue;
        }
        samples += 1;
        energetic += usize::from(b[0] > 0.04);
        retained += usize::from(b[1] > 0.01);
        assert!(b[0] >= 0.0 && b[1] >= 0.0);
        for k in 0..3 {
            assert!(near(a[k], b[k]), "explicit unit weight differs from auto");
        }
        assert!(near(c[0], 0.5*b[0]) && d[0].abs() < 0.003,
            "principal lobe energy was not scaled: full={b:?}, half={c:?}, zero={d:?}");
        for k in [1, 2] {
            assert!(near(b[k], c[k]) && near(b[k], d[k]),
                "coat/fuzz or transmittance changed: {b:?}, {c:?}, {d:?}");
        }
    }
    assert!(samples > 500 && energetic > 100 && retained > 100,
            "inadequate optical samples: {samples}/{energetic}/{retained}");
    assert!(unmatched < samples / 100 + 8, "changed geometry/coverage mask");
    // With the main lobe disabled, changing only coat roughness must
    // produce a coating response without changing optical coverage.
    let smooth_coat = capture(&mut diagnostic, Some(0.0), Some(0.2), wgpu::TextureFormat::Rgba16Float);
    let rough_coat = capture(&mut diagnostic, Some(0.0), Some(0.8), wgpu::TextureFormat::Rgba16Float);
    let mut coat_changes = 0;
    for (a, b) in smooth_coat.as_chunks::<8>().0.iter().zip(rough_coat.as_chunks::<8>().0) {
        let (a, b) = (read(a), read(b));
        if a[2] < -0.5 && b[2] < -0.5 {
            assert!(a[0].abs() < 0.003 && b[0].abs() < 0.003);
            assert!(near(a[2], b[2]), "coat roughness changed optical transmittance");
            coat_changes += usize::from((a[1] - b[1]).abs() > 0.003);
        }
    }
    assert!(coat_changes > 25, "no coat-only response in the shading probe: {coat_changes}");
    eprintln!("COAT_ROUGHNESS_PROBE: {coat_changes} sampled pixels changed independently");

    let mut beauty = StockingRenderer::new(shared.clone());
    beauty.prepare(&device, &queue);
    let matte = capture(&mut beauty, Some(0.0), None, wgpu::TextureFormat::Rgba8Unorm);
    let glossy = capture(&mut beauty, Some(1.0), None, wgpu::TextureFormat::Rgba8Unorm);
    let deltas = matte.as_chunks::<4>().0.iter().zip(glossy.as_chunks::<4>().0)
        .filter(|(lo, hi)| (0..3).any(|i| hi[i].saturating_sub(lo[i]) > 2))
        .count();
    assert!(deltas > 100, "real viewport principal reflection was unchanged ({deltas})");
    eprintln!("SPECULAR_WEIGHT_PROBE: {samples} garment pixels, {energetic} main response, {retained} retained coating/fuzz, {deltas} beauty pixels");

    recipe.textile.coat_roughness_override = None;
    recipe.textile.anisotropy_override = Some(0.9);
    let probe = |r: &reachin_core::Recipe, renderer: &mut StockingRenderer| {
        shared.lock().unwrap().set_recipe(r.clone());
        render_offscreen_with_format(
            &device,
            &queue,
            renderer,
            768,
            wgpu::TextureFormat::Rgba16Float,
        )
    };
    // Plain knit detail is intentionally filtered out at full-leg distance.
    {
        let mut state = shared.lock().unwrap();
        state
            .camera
            .set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
        state.camera.distance = 0.14;
        state.snap_pose();
    }
    let baseline = probe(&recipe, &mut diagnostic);
    for mode in ["rotation", "isotropic", "uniform", "flat"] {
        let mut variant = recipe.clone();
        match mode {
            "rotation" => variant.textile.axis_rotation_override = Some(0.5),
            "isotropic" => variant.textile.anisotropy_override = Some(0.0),
            "uniform" => variant.textile.roughness_variation_override = Some(0.0),
            _ => variant.textile.micro_normal_override = Some(0.0),
        }
        let changed = probe(&variant, &mut diagnostic);
        let mut count = 0;
        for (a, b) in baseline.as_chunks::<8>().0.iter().zip(changed.as_chunks::<8>().0) {
            let (a, b) = (read(a), read(b));
            if a[2] < -0.5 && b[2] < -0.5 {
                if mode != "flat" {
                    assert!(near(a[2], b[2]), "{mode} changed transmission");
                    assert!(near(a[1], b[1]), "{mode} changed coat/fuzz");
                }
                count += usize::from((a[0] - b[0]).abs() > 0.0001);
            }
        }
        eprintln!("HIGHLIGHT_PROBE {mode}: {count}");
        assert!(count > 10, "no {mode} response");
    }
}

#[test]
fn roughness_variation_does_not_reshape_retained_coat_in_beauty() {
    let Some((device, queue)) = request_test_device() else {
        assert!(
            std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none(),
            "a wgpu adapter is required for the retained coat beauty regression"
        );
        eprintln!("No adapter available for the retained coat beauty regression");
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.textile.coat_weight_override = Some(0.6);
    recipe.textile.coat_roughness_override = Some(0.3);
    recipe.textile.sheen = 0.6;
    recipe.silhouette.lace_welt = false;
    recipe.silhouette.back_seam = false;
    recipe.pose.preset = PosePreset::APose;
    recipe.pose.animate_walk = false;
    recipe.pose.transition_duration = 0.0;
    recipe.pose.knee_bend = 0.0;
    recipe.pose.hip_shift = 0.0;
    if let Some(tension) = recipe.industrial.tension.as_mut() {
        tension.contact = false;
    }
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let full = shared.lock().unwrap().camera;
    let close = {
        let mut state = shared.lock().unwrap();
        state
            .camera
            .set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
        state.camera.distance = 0.14;
        state.snap_pose();
        state.camera
    };
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let mut capture = |style, weight, coat, variation, roughness, format| {
        recipe.textile.specular_roughness_override = roughness;
        recipe.style.profile = style;
        recipe.textile.specular_weight_override = Some(weight);
        recipe.textile.coat_weight_override = Some(coat);
        recipe.textile.roughness_variation_override = variation;
        shared.lock().unwrap().set_recipe(recipe.clone());
        render_offscreen_with_format(&device, &queue, &mut renderer, 384, format)
    };
    let beauty = wgpu::TextureFormat::Rgba8Unorm;
    let linear = wgpu::TextureFormat::Rgba16Float;
    for style in [
        reachin_core::StyleProfile::PhotorealPbr,
        reachin_core::StyleProfile::StylizedPbr,
    ] {
        shared.lock().unwrap().camera = close;
        // Both captures run the unchanged production shader. The beauty
        // image includes tonemapping; the raw linear target also catches
        // smaller shifts that fall below the beauty quantization step.
        let retained_auto = capture(style, 0.0, 0.6, None, Some(0.65), beauty);
        let retained_uniform = capture(style, 0.0, 0.6, Some(0.0), Some(0.65), beauty);
        assert_frames_match(
            &retained_auto,
            &retained_uniform,
            1,
            24,
            "roughness variation reshaped the retained coat",
        );
        let retained_linear = capture(style, 0.0, 0.6, None, Some(0.65), linear);
        let uniform_linear = capture(style, 0.0, 0.6, Some(0.0), Some(0.65), linear);
        let uncoated = capture(style, 0.0, 0.0, None, Some(0.65), linear);
        let glossy_auto = capture(style, 1.0, 0.6, None, Some(0.65), linear);
        let glossy_uniform = capture(style, 1.0, 0.6, Some(0.0), Some(0.65), linear);
        // The full leg exposes the broad strip response even when the
        // yarn close-up misses the softbox. Compare both edits to Auto.
        shared.lock().unwrap().camera = full;
        let retained_rough = capture(style, 0.0, 0.6, None, Some(0.65), linear);
        let glossy_rough = capture(style, 1.0, 0.6, None, Some(0.65), linear);
        let retained_default = capture(style, 0.0, 0.6, None, None, linear);
        let retained_smooth = capture(style, 0.0, 0.6, None, Some(0.18), linear);
        let glossy_smooth = capture(style, 1.0, 0.6, None, Some(0.18), linear);
        let count_changes = |a: &[u8], b: &[u8], relative_tolerance: f32| {
            a.as_chunks::<8>()
                .0
                .iter()
                .zip(b.as_chunks::<8>().0)
                .filter(|(a, b)| {
                    read_linear_rgb16(*a)
                        .into_iter()
                        .zip(read_linear_rgb16(*b))
                        .any(|(a, b)| {
                            (a - b).abs() > 0.00003 + relative_tolerance * a.abs().max(b.abs())
                        })
                })
                .count()
        };
        let retained_changes = count_changes(&retained_linear, &uniform_linear, 0.002);
        let retained_base = count_changes(&retained_default, &retained_rough, 0.002);
        let retained_smooth = count_changes(&retained_default, &retained_smooth, 0.002);
        let primary_base = count_changes(&glossy_rough, &glossy_smooth, 0.002);
        eprintln!(
            "COAT_BASE {style:?}: {retained_base} rough, {retained_smooth} smooth, \
             {primary_base} enabled"
        );
        assert!(
            retained_base <= 24 && retained_smooth <= 24,
            "{style:?}: base roughness reshaped the retained coat"
        );
        assert!(
            primary_base > 100,
            "{style:?}: no primary roughness response"
        );
        let coat_response = count_changes(&retained_linear, &uncoated, 0.002);
        let primary_response = count_changes(&glossy_auto, &glossy_uniform, 0.0005);
        eprintln!(
            "COAT_VARIATION_BEAUTY {style:?}: {retained_changes} retained, \
             {coat_response} coat and {primary_response} primary-variation linear pixels"
        );
        assert!(
            retained_changes <= 24,
            "{style:?}: retained coat shifted in linear light"
        );
        assert!(coat_response > 100, "{style:?}: no retained coat response");
        assert!(
            primary_response > 25,
            "{style:?}: variation did not affect the enabled primary lobe"
        );
    }
}

#[test]
fn headless_metal_render_produces_valid_shaded_pixels() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping headless render test");
        return;
    };

    let recipe = find_preset("sheer_20d_black").expect("preset exists");
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);

    let size = 512u32;
    let pixels = render_offscreen(&device, &queue, &mut renderer, size);
    assert_eq!(pixels.len(), (size * size * 4) as usize);

    let mut min_luma = u8::MAX;
    let mut max_luma = 0u8;
    for px in pixels.as_chunks::<4>().0 {
        assert_eq!(px[3], 255, "rendered pixels must be opaque");
        let luma = ((px[0] as u32 * 3 + px[1] as u32 * 6 + px[2] as u32) / 10) as u8;
        min_luma = min_luma.min(luma);
        max_luma = max_luma.max(luma);
    }
    assert!(
        max_luma.saturating_sub(min_luma) > 60,
        "viewport frame looks flat/blank: min_luma={min_luma}, max_luma={max_luma}"
    );

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../exports/viewport_verify.png");
    save_rgba_png(&out_path, size, size, &pixels);

    for id in ["fishnet_thigh_high", "anime_jk_overknee"] {
        let r = find_preset(id).unwrap();
        shared.lock().unwrap().set_recipe(r);
        let p = render_offscreen(&device, &queue, &mut renderer, 128);
        assert!(p.iter().any(|&b| b > 20));
    }
}

#[test]
fn far_distance_reflects_plain_fishnet_and_dpf_changes() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let size = 384;
    let diff_count = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .filter(|(x, y)| x.abs_diff(**y) > 3)
            .count()
    };

    // 1. Plain yarn linear density + denier linkage changes far-distance view.
    let mut plain = find_preset("anime_jk_overknee").unwrap();
    plain.style.profile = reachin_core::StyleProfile::PhotorealPbr;
    plain.sync_denier_from_industrial();
    let mut state = ViewportState::new(plain.clone());
    state.camera.distance = 1.52;
    let shared = Arc::new(Mutex::new(state));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let p_light = render_offscreen(&device, &queue, &mut renderer, size);
    plain.industrial.components[0].linear_density = 110.0;
    plain.sync_denier_from_industrial();
    shared.lock().unwrap().set_recipe(plain);
    let p_heavy = render_offscreen(&device, &queue, &mut renderer, size);
    let plain_diff = diff_count(&p_light, &p_heavy);
    assert!(plain_diff > 500, "Plain density change invisible at 1.52 m (diff={plain_diff})");

    // 2. Fishnet cover yarn density changes far-distance coverage/roughness.
    let mut fish = find_preset("fishnet_thigh_high").unwrap();
    fish.style.profile = reachin_core::StyleProfile::PhotorealPbr;
    shared.lock().unwrap().set_recipe(fish.clone());
    let f_heavy = render_offscreen(&device, &queue, &mut renderer, size);
    fish.industrial.components[1].linear_density = 15.0;
    fish.sync_denier_from_industrial();
    shared.lock().unwrap().set_recipe(fish);
    let f_light = render_offscreen(&device, &queue, &mut renderer, size);
    let fish_diff = diff_count(&f_heavy, &f_light);
    assert!(fish_diff > 500, "Fishnet cover change invisible at 1.52 m (diff={fish_diff})");

    // 3. SCY filament count (DPF) changes far-distance specular softness.
    let mut scy = find_preset("sheer_20d_black").unwrap();
    scy.textile.oiliness = 0.55;
    scy.textile.sheen = 0.7;
    scy.industrial.components[1].filaments = 1;
    shared.lock().unwrap().set_recipe(scy.clone());
    let s_mono = render_offscreen(&device, &queue, &mut renderer, size);
    scy.industrial.components[1].filaments = 72;
    shared.lock().unwrap().set_recipe(scy);
    let s_micro = render_offscreen(&device, &queue, &mut renderer, size);
    let dpf_diff = diff_count(&s_mono, &s_micro);
    assert!(dpf_diff > 200, "SCY DPF change invisible at 1.52 m (diff={dpf_diff})");
}

#[test]
fn sheer_detail_is_reserved_for_macro_views() {
    let Some((device, queue)) = request_test_device() else {
        eprintln!("No GPU adapter available; skipping distance comparison");
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    // Use Plain covering to isolate loop-frequency aliasing from SCY projected-mass density changes.
    recipe.industrial.covering = reachin_core::industrial::Covering::Plain;
    recipe.industrial.scy = None;
    recipe.industrial.components.truncate(1);
    let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let size = 512;
    let row = size as usize * 4;
    let mut strip = vec![0; row * size as usize * 3];
    for (i, distance) in [1.52, 0.68, 0.18].into_iter().enumerate() {
        {
            let mut state = shared.lock().unwrap();
            if i != 0 {
                state.camera.set_yarn_closeup(0.0, 0.78);
                state.camera.distance = distance;
            }
            recipe.industrial.wales_per_cm = 11.0;
            recipe.industrial.courses_per_cm = 10.5;
            recipe.industrial.loop_length_mm = 1.8;
            state.set_recipe(recipe.clone());
        }
        let pixels = render_offscreen(&device, &queue, &mut renderer, size);
        for (src, dst) in pixels
            .chunks_exact(row)
            .zip(strip.chunks_exact_mut(3 * row))
        {
            dst[i * row..(i + 1) * row].copy_from_slice(src);
        }

        // A coarse gauge makes unresolved yarn aliasing especially visible.
        // Scale loop_length_mm to keep total yarn length/cm² constant at far distance.
        recipe.industrial.wales_per_cm = 3.5;
        recipe.industrial.courses_per_cm = 3.4;
        recipe.industrial.loop_length_mm = 1.8 * (11.0 * 10.5) / (3.5 * 3.4);
        shared.lock().unwrap().set_recipe(recipe.clone());
        let coarse = render_offscreen(&device, &queue, &mut renderer, size);
        let delta = pixels
            .iter()
            .zip(coarse)
            .filter(|(a, b)| a.abs_diff(*b) > 3)
            .count();
        if i < 2 {
            assert_eq!(delta, 0, "individual loops visible at {distance} m");
        } else {
            assert!(delta > 10_000, "lost knit structure in macro view");
        }
        if i == 1 {
            let mut matte = recipe.clone();
            matte.industrial.wales_per_cm = 11.0;
            matte.industrial.courses_per_cm = 10.5;
            matte.industrial.loop_length_mm = 1.8;
            matte.textile.sheen = 0.0;
            shared.lock().unwrap().set_recipe(matte);
            let dull = render_offscreen(&device, &queue, &mut renderer, size);
            let highlights = pixels
                .iter()
                .zip(dull)
                .filter(|(a, b)| **a > b.saturating_add(3))
                .count();
            assert!(highlights > 1000, "fine nylon lost its soft reflection");
        }
    }
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/sheer_distance.png");
    save_rgba_png(&path, size * 3, size, &strip);
}

#[test]
fn scy_filament_edits_refresh_cached_table() {
    let Some((device,queue))=request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe=find_preset("sheer_20d_black").unwrap();
    let mut spec=reachin_core::industrial::IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap();
    recipe.industrial=spec.clone();
    let shared=Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer=StockingRenderer::new(shared.clone());
    renderer.prepare(&device,&queue);
    let mut render=|s:reachin_core::industrial::IndustrialSpec|{
        recipe.industrial=s;
        shared.lock().unwrap().set_recipe(recipe.clone());
        render_offscreen(&device,&queue,&mut renderer,384)
    };
    let original=render(spec.clone());
    spec.components[1].filaments=7;
    let seven=render(spec.clone());
    assert!(original.iter().zip(&seven).filter(|(a,b)|a!=b).count()>1000);
    spec.scy.as_mut().unwrap().turns_per_m=900.;
    let loose=render(spec.clone());
    assert!(loose.iter().zip(&seven).filter(|(a,b)|a!=b).count()>1000);
    let process=spec.scy.take();
    assert!(render(spec.clone())!=loose);
    spec.scy=process;
    assert_frames_match(&render(spec), &loose, 1, 64, "scy cache restore");
}

#[derive(Debug)]
pub(super) struct ContactDebugPixels {
    calibrated_mask_pixels: usize,
    actual_contact_pixels: usize,
    actual_lift_pixels: usize,
}

impl ContactDebugPixels {
    fn verified(&self) -> bool {
        self.calibrated_mask_pixels >= 256
            && self.actual_contact_pixels >= 64
            && self.actual_lift_pixels >= 8
    }
}

/// Count matching actual and deliberately injected diagnostic values at the
/// same pixel coordinates. The controls have an identical solved mesh;
/// only the diagnostic scalar changes, not position, UV or lighting.
#[allow(clippy::too_many_arguments)]
pub(super) fn contact_debug_pixels(
    actual_contact: &[u8],
    actual_gap: &[u8],
    below_threshold: &[u8],
    above_threshold: &[u8],
    missing_contact: &[u8],
    zero_gap: &[u8],
    raised_gap: &[u8],
    missing_gap: &[u8],
) -> ContactDebugPixels {
    let len = actual_contact.len();
    assert_eq!(len % 4, 0);
    assert!([
        actual_gap, below_threshold, above_threshold, missing_contact,
        zero_gap, raised_gap, missing_gap,
    ].iter().all(|frame| frame.len() == len));
    let close_rgb = |a: &[u8], b: &[u8], tolerance: u8| {
        (0..3).all(|c| a[c].abs_diff(b[c]) <= tolerance)
    };
    let gray_between = |pixel: &[u8], low, high| {
        pixel[0].abs_diff(pixel[1]) <= 2
            && pixel[1].abs_diff(pixel[2]) <= 2
            && pixel[..3].iter().all(|&c| (low..=high).contains(&c))
    };
    let mut counts = ContactDebugPixels {
        calibrated_mask_pixels: 0,
        actual_contact_pixels: 0,
        actual_lift_pixels: 0,
    };
    for offset in (0..len).step_by(4) {
        let region = offset..offset + 4;
        let below = &below_threshold[region.clone()];
        let above = &above_threshold[region.clone()];
        let missing = &missing_contact[region.clone()];
        let zero = &zero_gap[region.clone()];
        let raised = &raised_gap[region.clone()];
        // White/black/gray distinguish known contact, separation, and
        // unavailable data. Require the corresponding blue/green heat-ramp
        // endpoints on the same visible garment pixels. Loose display-code
        // ranges tolerate adapter rounding without mistaking body pixels
        // (which do not react to the injected attribute) for cloth.
        if !gray_between(below, 220, 255)
            || !gray_between(above, 0, 8)
            || !gray_between(missing, 60, 160)
            || !close_rgb(missing, &missing_gap[region.clone()], 2)
            || zero[2] <= zero[1].saturating_add(20)
            || zero[1] <= zero[0].saturating_add(20)
            || raised[1] <= raised[0].saturating_add(20)
            || raised[1] <= raised[2].saturating_add(20)
        {
            continue;
        }
        counts.calibrated_mask_pixels += 1;
        let mask = &actual_contact[region.clone()];
        let heat = &actual_gap[region];
        if close_rgb(mask, below, 2) && close_rgb(heat, zero, 12) {
            counts.actual_contact_pixels += 1;
        }
        if close_rgb(mask, above, 2) && !close_rgb(heat, zero, 12) {
            counts.actual_lift_pixels += 1;
        }
    }
    counts
}

#[test]
fn contact_debug_and_fallback() {
    use reachin_core::{DebugViewMode, industrial::IndustrialSpec};
    use reachin_geometry::contact::{CONTACT_M, Contact};
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial =
        IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
    let mut state = ViewportState::new(recipe.clone());
    state.camera.distance = 0.78;
    state.camera.target = glam::Vec3::new(0., 0.125, 0.09);
    state.camera.yaw = 0.68;
    let shared = Arc::new(Mutex::new(state));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let size = 448;
    let mut render = |renderer: &mut StockingRenderer, mode, enabled| {
        recipe.style.debug_view = mode;
        recipe.industrial.tension.as_mut().unwrap().contact = enabled;
        shared.lock().unwrap().set_recipe(recipe.clone());
        render_offscreen(&device, &queue, renderer, size)
    };
    let original = render(&mut renderer, DebugViewMode::Shaded, false);
    let solved = render(&mut renderer, DebugViewMode::Shaded, true);
    assert!(original.iter().zip(&solved).filter(|(a, b)| a != b).count() > 100);
    let gap = render(&mut renderer, DebugViewMode::Gap, true);
    let contact = render(&mut renderer, DebugViewMode::Contact, true);

    // Keep the actual solved geometry and all uniforms, replace just the
    // uploaded scalar with synthetic negative/positive controls. No alternate
    // shader, solver or material is used; the result is not measured clearance.
    let solved_mesh = renderer.dynamic_assets.as_ref().unwrap().lod0.clone();
    let mut control = |mode, value: Option<f32>| {
        let field = value.map(|gap| Contact {
            gap: vec![gap; solved_mesh.vertices.len()],
            iterations: 0,
            residual_m: 0.,
        });
        renderer.stocking_mesh = Some(StockingRenderer::upload_mesh(
            &device, &solved_mesh.vertices, &solved_mesh.indices, true, field.as_ref(),
        ));
        render(&mut renderer, mode, true)
    };
    let below = control(DebugViewMode::Contact, Some(CONTACT_M * 0.5));
    let above = control(DebugViewMode::Contact, Some(CONTACT_M * 2.));
    let missing = control(DebugViewMode::Contact, None);
    let zero_gap = control(DebugViewMode::Gap, Some(0.));
    let raised_gap = control(DebugViewMode::Gap, Some(0.002));
    let missing_gap = control(DebugViewMode::Gap, None);
    let counts = |actual_mask, below, above| {
        contact_debug_pixels(actual_mask, &gap, below, above, &missing,
            &zero_gap, &raised_gap, &missing_gap)
    };
    let result = counts(&contact, &below, &above);
    eprintln!("CONTACT_DEBUG_PASS {result:?}");
    assert!(result.verified(), "contact/gap views lost real or controlled coverage");
    // Explicit false-pass controls for uniform (all-contact) and inverted masks.
    assert!(!counts(&contact, &below, &below).verified());
    assert!(!counts(&contact, &above, &below).verified());
    assert!(!counts(&below, &below, &above).verified());

    assert!(render(&mut renderer, DebugViewMode::Gap, false) != gap);
    assert_frames_match(
        &render(&mut renderer, DebugViewMode::Shaded, false),
        &original, 1, 64, "contact fallback",
    );
    if let Some(path) = std::env::var_os("REACHIN_CONTACT_PREVIEW") {
        let row = size as usize * 4;
        let mut strip = Vec::new();
        for y in 0..size as usize {
            for image in [&original, &solved, &gap, &contact] {
                strip.extend_from_slice(&image[y * row..(y + 1) * row]);
            }
        }
        save_rgba_png(Path::new(&path), 4 * size, size, &strip);
    }
}

#[test]
fn tension_macro_and_cache_invalidation() {
    use reachin_core::industrial::IndustrialSpec;
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    let mut spec = IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
    let profile = spec.tension.take();
    let mut state = ViewportState::new(recipe.clone());
    state.camera.set_yarn_closeup(0., 0.78);
    state.camera.distance = 0.11;
    let shared = Arc::new(Mutex::new(state));
    let mut renderer = StockingRenderer::new(shared.clone());
    renderer.prepare(&device, &queue);
    let size = 640;
    let mut render = |s: &IndustrialSpec| {
        recipe.industrial = s.clone();
        shared.lock().unwrap().set_recipe(recipe.clone());
        render_offscreen(&device, &queue, &mut renderer, size)
    };
    let original = render(&spec);
    spec.tension = profile;
    let loaded = render(&spec);
    spec.tension.as_mut().unwrap().previous_peak = [2.5; 2];
    let returned = render(&spec);
    for other in [&original, &returned] {
        assert!(loaded.iter().zip(other).filter(|(a,b)| a != b).count() > 1000);
    }
    if let Some(path) = std::env::var_os("REACHIN_TENSION_PREVIEW") {
        let mut strip = Vec::new();
        let row = size as usize * 4;
        for y in 0..size as usize {
            for image in [&original, &loaded, &returned] {
                strip.extend_from_slice(&image[y * row..(y + 1) * row]);
            }
        }
        save_rgba_png(Path::new(&path), 3 * size, size, &strip);
    }
    spec.tension = None;
    assert!(render(&spec) == original);
}

