use std::sync::{Arc, Mutex};

use reachin_core::{DebugViewMode, LightingPreset, Recipe};

use super::StockingRenderer;
use crate::{OrbitCamera, ViewportState};

/// Display-referred 8-bit sRGB images, not radiometric or transmission measurements.
pub struct OpticalDiagnosticPair {
    pub bare_rgba: Vec<u8>,
    pub stocking_rgba: Vec<u8>,
}

/// Capture an isolated static beauty pair. Both images use the same mannequin mesh, pose,
/// camera and native Studio lights. Bare omits the garment draw and its analytic welt
/// shadow, but retains the shaped body mesh including any static cuff indentation.
pub fn capture_optical_diagnostic_pair(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    recipe: Recipe,
    camera: OrbitCamera,
    lighting: LightingPreset,
    width: u32,
    height: u32,
) -> Result<OpticalDiagnosticPair, String> {
    let (state, mut renderer) = prepare_capture(device, recipe, camera, lighting, width, height)?;
    let frame = CaptureTarget::new(device, width, height, CaptureSource::Display);
    let stocking_rgba = frame.render(device, queue, &mut renderer)?;
    require_meshes(&state, &renderer)?;
    renderer.stocking_mesh = None;
    let bare_rgba = frame.render(device, queue, &mut renderer)?;
    if renderer.body_mesh.is_none() || renderer.stocking_mesh.is_some() {
        return Err("Bare capture did not preserve the body-only draw".into());
    }
    Ok(OpticalDiagnosticPair {
        bare_rgba,
        stocking_rgba,
    })
}

/// Five row-major pre-tone-map RGBA16Float images, packed as little-endian half floats.
/// The bare frames verify the black (0), white (1), and gray (0.18) color plate itself.
/// The stocking frames include actual front/back beauty shading over the same plate.
pub struct LinearBackplateCapture {
    pub bare_black: Vec<u8>,
    pub bare_white: Vec<u8>,
    pub bare_gray: Vec<u8>,
    pub stocking_black: Vec<u8>,
    pub stocking_white: Vec<u8>,
}

/// Capture a synthetic plate response with native Studio lights and opaque body
/// occlusion. Replaces opaque RGB and disables opaque skin SSS, not garment shading.
/// The result is a screen-space engineering differential, not material transmission.
pub fn capture_linear_backplate(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    recipe: Recipe,
    camera: OrbitCamera,
    lighting: LightingPreset,
    width: u32,
    height: u32,
) -> Result<LinearBackplateCapture, String> {
    let (state, mut renderer) = prepare_capture(device, recipe, camera, lighting, width, height)?;
    let frame = CaptureTarget::new(device, width, height, CaptureSource::BeautyLinear);
    let render = |renderer: &mut StockingRenderer, level| {
        renderer.diagnostic_backplate = Some(level);
        frame.render(device, queue, renderer)
    };
    let stocking_black = render(&mut renderer, 0.0)?;
    require_meshes(&state, &renderer)?;
    let stocking_white = render(&mut renderer, 1.0)?;
    renderer.stocking_mesh = None;
    let bare_black = render(&mut renderer, 0.0)?;
    let bare_white = render(&mut renderer, 1.0)?;
    let bare_gray = render(&mut renderer, 0.18)?;
    if renderer.body_mesh.is_none() || renderer.stocking_mesh.is_some() {
        return Err("Bare linear captures did not preserve the body-only draw".into());
    }
    Ok(LinearBackplateCapture {
        bare_black,
        bare_white,
        bare_gray,
        stocking_black,
        stocking_white,
    })
}

fn prepare_capture(
    device: &wgpu::Device,
    mut recipe: Recipe,
    camera: OrbitCamera,
    lighting: LightingPreset,
    width: u32,
    height: u32,
) -> Result<(crate::SharedViewportState, StockingRenderer), String> {
    if !(64..=1024).contains(&width)
        || !(64..=1024).contains(&height)
        || width.max(height) > device.limits().max_texture_dimension_2d
    {
        return Err("Capture dimensions must be 64..=1024 and supported by the adapter".into());
    }
    if !camera.target.is_finite()
        || camera.target.abs().max_element() > 1.5
        || !camera.yaw.is_finite()
        || !(-1.05..=1.15).contains(&camera.pitch)
        || !(0.18..=3.8).contains(&camera.distance)
    {
        return Err("Invalid capture camera: use finite Studio orbit parameters".into());
    }
    recipe.validate_industrial()?;
    recipe.sanitize();
    recipe.pose.animate_walk = false;
    recipe.industrial.dynamics = None;
    recipe.accessories.clear();
    recipe.style.lighting = lighting;
    recipe.style.debug_view = DebugViewMode::Shaded;
    recipe.style.macro_dof = 0.0;
    recipe.style.bloom_strength = 0.0;
    recipe.style.flyaway_fuzz = 0.0;
    let mut state = ViewportState::new(recipe);
    state.camera = camera;
    let state = Arc::new(Mutex::new(state));
    let renderer = StockingRenderer::new(state.clone());
    Ok((state, renderer))
}

fn require_meshes(
    state: &crate::SharedViewportState,
    renderer: &StockingRenderer,
) -> Result<(), String> {
    let state = state.lock().map_err(|e| e.to_string())?;
    if state.body_mesh_pending
        || renderer.body_mesh.is_none()
        || renderer.stocking_mesh.is_none()
    {
        return Err(state
            .body_mesh_error
            .clone()
            .unwrap_or_else(|| "Capture did not build both body and garment meshes".into()));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum CaptureSource {
    Display,
    BeautyLinear,
}

impl CaptureSource {
    fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Display => 4,
            Self::BeautyLinear => 8,
        }
    }
}

struct CaptureTarget {
    source: CaptureSource,
    extent: wgpu::Extent3d,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
}

impl CaptureTarget {
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    fn new(device: &wgpu::Device, width: u32, height: u32, source: CaptureSource) -> Self {
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("optical_diagnostic_target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bytes_per_row =
            (source.bytes_per_pixel() * width).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("optical_diagnostic_readback"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            source,
            extent,
            texture,
            view,
            readback,
            bytes_per_row,
        }
    }

    fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut StockingRenderer,
    ) -> Result<Vec<u8>, String> {
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render_with_time(
            device,
            queue,
            &self.view,
            Self::FORMAT,
            self.extent.width,
            self.extent.height,
            &mut encoder,
            0.0,
        );
        let copy_source = match self.source {
            CaptureSource::Display => &self.texture,
            // Do not render to HDR_FORMAT directly: that selects Studio's raw probe pass.
            CaptureSource::BeautyLinear => {
                if renderer.drawn_recipe_revision.is_none() {
                    return Err("Production beauty pass did not encode".into());
                }
                renderer
                    .scene_hdr_tex
                    .as_ref()
                    .ok_or("Production beauty pass did not create a linear target")?
            }
        };
        encoder.copy_texture_to_buffer(
            copy_source.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.bytes_per_row),
                    rows_per_image: Some(self.extent.height),
                },
            },
            self.extent,
        );
        let submission = queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |status| {
            let _ = tx.send(status);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(60)),
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let mapping = slice.get_mapped_range().map_err(|e| e.to_string())?;
        let row_bytes = (self.source.bytes_per_pixel() * self.extent.width) as usize;
        let mut rgba = Vec::with_capacity(row_bytes * self.extent.height as usize);
        for row in mapping.chunks_exact(self.bytes_per_row as usize) {
            rgba.extend_from_slice(&row[..row_bytes]);
        }
        drop(mapping);
        self.readback.unmap();
        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::tests::{assert_frames_match, request_test_device};

    #[test]
    fn optical_diagnostic_bare_does_not_inherit_welt_shadow() {
        let Some((device, queue)) = request_test_device() else {
            assert!(
                std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
                "Optical diagnostic validation requires a wgpu adapter"
            );
            eprintln!("No GPU adapter available; skipping optical diagnostic validation");
            return;
        };
        let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
        recipe.silhouette.cut_type = reachin_core::CutType::ThighHigh;
        recipe.silhouette.thigh_squish = 0.0;
        recipe.silhouette.lace_welt = false;
        recipe.silhouette.s_end = 0.62;
        let mut camera = OrbitCamera::default();
        camera.set_front();
        let capture = |recipe| {
            capture_optical_diagnostic_pair(
                &device, &queue, recipe, camera, LightingPreset::HighKey, 256, 256,
            )
            .unwrap()
        };
        let a = capture(recipe.clone());
        recipe.silhouette.s_end = 0.70;
        let b = capture(recipe);
        assert_frames_match(&a.bare_rgba, &b.bare_rgba, 1, 64, "bare cuff-height invariance");
        assert_ne!(a.stocking_rgba, b.stocking_rgba, "cuff control must change stocking pixels");
    }

    #[test]
    fn optical_diagnostic_keeps_bare_reference_when_only_textile_changes() {
        let Some((device, queue)) = request_test_device() else {
            assert!(
                std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
                "Optical diagnostic validation requires a wgpu adapter"
            );
            eprintln!("No GPU adapter available; skipping optical diagnostic validation");
            return;
        };
        let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
        let mut camera = OrbitCamera::default();
        camera.set_front();
        let capture = |recipe| {
            capture_optical_diagnostic_pair(
                &device, &queue, recipe, camera, LightingPreset::HighKey, 129, 127,
            )
            .unwrap()
        };
        let a = capture(recipe.clone());
        recipe.textile.denier *= 2.0;
        let b = capture(recipe);
        assert_eq!(a.bare_rgba.len(), 129 * 127 * 4);
        assert_eq!(a.stocking_rgba.len(), a.bare_rgba.len());
        assert_frames_match(&a.bare_rgba, &b.bare_rgba, 1, 64, "paired bare reference");
        assert_eq!(&a.bare_rgba[..3], &a.stocking_rgba[..3]);
        let changed = |first: &[u8], second: &[u8]| {
            first
                .as_chunks::<4>()
                .0
                .iter()
                .zip(second.as_chunks::<4>().0)
                .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 1))
                .count()
        };
        assert!(changed(&a.bare_rgba, &a.stocking_rgba) > 100);
        assert!(changed(&a.stocking_rgba, &b.stocking_rgba) > 100);
    }
}
