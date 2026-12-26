//! Opt-in diagnostic for the composed Photoreal primary reflection. No acceptance
//! threshold changes. The production shader is unmodified; variants omit only a
//! named additive term in the Photoreal branch and use the ordinary HDR render path.
use std::sync::{Arc, Mutex};

use reachin_core::{LightingPreset, PosePreset, Recipe, StyleProfile, find_preset};

use super::{
    StockingRenderer,
    tests::{render_offscreen, request_test_device},
};
use crate::{SharedViewportState, ViewportState, camera::OrbitCamera};

const SIZE: u32 = 256;
const SOURCE: &str = include_str!("../shaders/stocking.wgsl");
const BRANCH_START: &str = "// Photoreal PBR (OpenPBR 1.0): Oren-Nayar diffuse";
const BRANCH_END: &str = "} else if (style == 1u) {";

#[derive(Clone, Copy, Debug)]
enum Omit {
    Key,
    Fill,
    Glint,
    MainIbl,
    PrimaryStrip,
    Coat,
    Fuzz,
    AllPrimary,
}

const VARIANTS: [Omit; 8] = [
    Omit::Key,
    Omit::Fill,
    Omit::Glint,
    Omit::MainIbl,
    Omit::PrimaryStrip,
    Omit::Coat,
    Omit::Fuzz,
    Omit::AllPrimary,
];

fn replace_once(branch: &mut String, original: &str, replacement: &str) {
    assert_eq!(
        branch.matches(original).count(),
        1,
        "shader anchor: {original}"
    );
    *branch = branch.replacen(original, replacement, 1);
}

fn omit_source(source: &str, omit: Omit) -> String {
    let start = source.find(BRANCH_START).unwrap();
    let end = start + source[start..].find(BRANCH_END).unwrap();
    let mut branch = source[start..end].to_owned();

    if matches!(omit, Omit::Key | Omit::AllPrimary) {
        replace_once(&mut branch, "spec_k * 0.85 + coat_k", "coat_k");
    }
    if matches!(omit, Omit::Fill | Omit::AllPrimary) {
        replace_once(&mut branch, "+ rig.c_fill * spec_f * 0.35", "");
    }
    if matches!(omit, Omit::Glint | Omit::AllPrimary) {
        // Extra knot/silicone reflection remains; only the weighted primary glint leaves.
        replace_once(&mut branch, "+ glint_k * 1.25 * specular_weight", "");
    }
    if matches!(omit, Omit::MainIbl | Omit::AllPrimary) {
        replace_once(&mut branch, "(main_ibl + coat_ibl)", "coat_ibl");
    }
    if matches!(omit, Omit::PrimaryStrip | Omit::AllPrimary) {
        replace_once(&mut branch, "* strip_gain", "* coat_strip_gain");
    }
    if matches!(omit, Omit::Coat) {
        replace_once(&mut branch, "coat_k * 0.72 + extra_spec", "extra_spec");
        replace_once(&mut branch, "(main_ibl + coat_ibl)", "main_ibl");
        // This is the coat gain's marginal contribution to the EXISTING mixed
        // strip profile, not a new independent physically based coat lobe.
        replace_once(
            &mut branch,
            "* strip_gain",
            "* (strip_gain - coat_strip_gain)",
        );
    }
    if matches!(omit, Omit::Fuzz) {
        // Unique within the isolated Photoreal branch, independent of LF/CRLF.
        replace_once(&mut branch, "+ fuzz_energy", "");
    }

    format!("{}{}{}", &source[..start], branch, &source[end..])
}

#[test]
fn attribution_ablation_is_confined_to_photoreal_branch() {
    // Simulate both checkout formats even when this test runs on just one OS.
    let lf = SOURCE.replace("\r\n", "\n");
    let crlf = lf.replace("\n", "\r\n");
    for omit in VARIANTS {
        let a = omit_source(&lf, omit);
        let b = omit_source(&crlf, omit);
        assert_eq!(
            a,
            b.replace("\r\n", "\n"),
            "different token removal: {omit:?}"
        );
        for (source, edited) in [(lf.as_str(), a.as_str()), (crlf.as_str(), b.as_str())] {
            let start = source.find(BRANCH_START).unwrap();
            let tail = &source[start + source[start..].find(BRANCH_END).unwrap()..];
            assert_ne!(edited, source);
            assert!(edited.starts_with(&source[..start]));
            assert!(edited.ends_with(tail));
            // Alpha, transmission, geometry, diffuse, body, other styles, and
            // lighting definitions outside this narrow block are byte-identical.
            assert_eq!(
                edited.matches("lit_composite = transmitted_light").count(),
                1
            );
            assert!(edited.contains("spec_total * fold_ao) * surface_cover"));
            assert!(edited.contains(") * rig.exposure;"));
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Fixture {
    Standard,
    Calf,
}

impl Fixture {
    fn recipe(self, strength: Option<f32>, weight: f32) -> Recipe {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.textile.specular_roughness_override = Some(0.45);
        recipe.textile.coat_weight_override = Some(0.35);
        recipe.textile.specular_weight_override = Some(weight);
        recipe.textile.specular_anisotropy_override = strength;
        recipe.textile.sheen = 0.4;
        recipe.style.profile = StyleProfile::PhotorealPbr;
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
        // Match the exact two existing beauty-gate fixtures. Do not improve
        // their visibility, change optical coverage, or tune their light rig.
        if matches!(self, Self::Calf) {
            recipe.textile.denier = 45.0;
            recipe.textile.base_color = [0.015; 3];
            recipe.textile.oiliness = 0.75;
            recipe.textile.sheen = 0.0;
            recipe.textile.coat_weight_override = Some(0.0);
            recipe.textile.specular_roughness_override = Some(0.35);
            recipe.style.lighting = LightingPreset::DramaticDark;
            recipe.style.rim_strength = 0.0;
            recipe.style.macro_dof = 0.0;
            recipe.style.bloom_strength = 0.0;
            recipe.style.flyaway_fuzz = 0.0;
        }
        recipe
    }

    fn configure(self, state: &SharedViewportState, strength: Option<f32>, weight: f32) {
        let recipe = self.recipe(strength, weight);
        let mut state = state.lock().unwrap();
        state.camera = OrbitCamera::default();
        if matches!(self, Self::Calf) {
            let [start, end] = recipe.silhouette.coverage_bounds();
            state.camera.set_yarn_closeup(start, end);
            state.camera.distance = 0.30;
            state.camera.yaw = 0.35;
        }
        state.camera_revision = state.camera_revision.wrapping_add(1);
        state.set_recipe(recipe);
        state.snap_pose();
    }
}

fn fp16_radiance(lo: u8, hi: u8) -> f32 {
    let bits = u16::from_le_bytes([lo, hi]);
    let mantissa = f32::from(bits & 1023);
    let exponent = i32::from((bits >> 10) & 31);
    assert!(
        exponent < 31 && (bits & 0x8000 == 0 || bits == 0x8000),
        "invalid HDR radiance"
    );
    if exponent == 0 {
        mantissa * 2.0_f32.powi(-24)
    } else {
        (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exponent - 15)
    }
}

#[derive(Debug)]
struct Frame {
    hdr: Vec<f32>,
    display: Vec<u8>,
}

fn capture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut StockingRenderer,
    fixture: Fixture,
    strength: Option<f32>,
    weight: f32,
) -> Frame {
    fixture.configure(&renderer.state, strength, weight);
    let display = render_offscreen(device, queue, renderer, SIZE);
    let texture = renderer.scene_hdr_tex.as_ref().expect("composed HDR");
    let row = SIZE * 8;
    assert_eq!(row % 256, 0);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("anisotropy_attribution_composed_hdr"),
        size: u64::from(row * SIZE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("anisotropy_attribution_composed_hdr"),
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(SIZE),
            },
        },
        wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    rx.recv().unwrap().unwrap();
    let mapped = slice.get_mapped_range().expect("HDR buffer");
    let hdr: Vec<f32> = mapped
        .chunks_exact(8)
        .map(|p| {
            0.2126 * fp16_radiance(p[0], p[1])
                + 0.7152 * fp16_radiance(p[2], p[3])
                + 0.0722 * fp16_radiance(p[4], p[5])
        })
        .collect();
    assert_eq!(hdr.len(), (SIZE * SIZE) as usize);
    assert_eq!(display.len(), hdr.len() * 4);
    drop(mapped);
    buffer.unmap();
    Frame { hdr, display }
}

// Same relative/absolute FP16 floor as the existing beauty gate. Attribution
// reports whole-frame luminance (no early-return coverage mask or cherry-pick).
#[derive(Default, Debug)]
struct Delta {
    mean_signed: f64,
    mean_abs: f64,
    significant_hdr: usize,
    display_gt2: usize,
}

fn difference(a: &Frame, b: &Frame) -> Delta {
    let mut stats = Delta::default();
    for (i, (&x, &y)) in a.hdr.iter().zip(&b.hdr).enumerate() {
        let delta = x - y;
        stats.mean_signed += f64::from(delta);
        stats.mean_abs += f64::from(delta.abs());
        stats.significant_hdr += usize::from(delta.abs() > 0.002 * x.max(y).max(0.001) + 0.00001);
        stats.display_gt2 +=
            usize::from((0..3).any(|k| a.display[i * 4 + k].abs_diff(b.display[i * 4 + k]) > 2));
    }
    stats.mean_signed /= a.hdr.len() as f64;
    stats.mean_abs /= a.hdr.len() as f64;
    stats
}

// The attribution experiment is not interpretable on an inert/blank renderer.
// Require independently authored main weight ON versus OFF to change the
// actual completed HDR and display in each fixture, at both strengths. This
// health check is distinct from the unchanged anisotropy appearance gate.
fn has_primary_positive_control(primary: &Delta, repeat: &Delta) -> bool {
    primary.significant_hdr > 25
        && primary.display_gt2 > 25
        && primary.mean_abs > 6.0 * repeat.mean_abs
}

#[test]
fn attribution_requires_nonblank_primary_positive_control() {
    let blank = Delta::default();
    let signal = Delta {
        mean_signed: 0.001,
        mean_abs: 0.001,
        significant_hdr: 26,
        display_gt2: 26,
    };
    let noisy = Delta {
        mean_abs: 0.0002,
        ..Delta::default()
    };
    let no_hdr = Delta {
        significant_hdr: 25,
        ..signal
    };
    let no_display = Delta {
        display_gt2: 25,
        ..signal
    };
    assert!(!has_primary_positive_control(&blank, &blank));
    assert!(has_primary_positive_control(&signal, &blank));
    assert!(!has_primary_positive_control(&signal, &noisy));
    assert!(!has_primary_positive_control(&no_hdr, &blank));
    assert!(!has_primary_positive_control(&no_display, &blank));
}

fn new_renderer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    omit: Option<Omit>,
) -> StockingRenderer {
    let shared = Arc::new(Mutex::new(ViewportState::new(
        Fixture::Standard.recipe(Some(0.0), 1.0),
    )));
    let mut renderer = StockingRenderer::new(shared);
    renderer.prepare(device, queue);
    if let Some(omit) = omit {
        renderer.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("test_only_anisotropy_attribution"),
            source: wgpu::ShaderSource::Wgsl(omit_source(SOURCE, omit).into()),
        }));
    }
    renderer
}

struct Baseline {
    fixture: Fixture,
    zero: Frame,
    full: Frame,
    off_zero: Frame,
    off_full: Frame,
    repeat: Delta,
}

// Deliberately not part of routine GPU CI: this is an explicit investigation,
// not a new appearance pass or an automatic approval. The original hard gate
// remains unchanged. Run with --ignored --nocapture --test-threads=1 on an
// authorized real renderer, and retain the backend and every printed row.
#[test]
#[ignore = "opt-in composed-lobe attribution; requires actual renderer"]
fn photoreal_primary_anisotropy_attribution() {
    let (device, queue) = request_test_device().expect("attribution requires actual GPU adapter");
    let mut production = new_renderer(&device, &queue, None);
    let mut baselines = Vec::new();
    for fixture in [Fixture::Standard, Fixture::Calf] {
        let zero = capture(&device, &queue, &mut production, fixture, Some(0.0), 1.0);
        let half = capture(&device, &queue, &mut production, fixture, Some(0.5), 1.0);
        let full = capture(&device, &queue, &mut production, fixture, Some(1.0), 1.0);
        let restore = capture(&device, &queue, &mut production, fixture, Some(0.0), 1.0);
        let off_zero = capture(&device, &queue, &mut production, fixture, Some(0.0), 0.0);
        let off_full = capture(&device, &queue, &mut production, fixture, Some(1.0), 0.0);
        let auto = capture(&device, &queue, &mut production, fixture, None, 1.0);
        let repeat = difference(&zero, &restore);
        eprintln!(
            "ATTRIBUTION {fixture:?} repeat={repeat:?} null={:?} half={:?} full={:?} primary={:?} auto={:?}",
            difference(&off_zero, &off_full),
            difference(&half, &zero),
            difference(&full, &zero),
            difference(&full, &off_full),
            difference(&auto, &zero)
        );
        baselines.push(Baseline {
            fixture,
            zero,
            full,
            off_zero,
            off_full,
            repeat,
        });
    }
    drop(production);

    let mut whole_primary_controls = Vec::new();
    for omit in VARIANTS {
        let mut renderer = new_renderer(&device, &queue, Some(omit));
        for base in &baselines {
            let a0 = capture(&device, &queue, &mut renderer, base.fixture, Some(0.0), 1.0);
            let a1 = capture(&device, &queue, &mut renderer, base.fixture, Some(1.0), 1.0);
            let d0 = difference(&base.zero, &a0);
            let d1 = difference(&base.full, &a1);
            // Marginal contribution as seen by the completed rear/front
            // compositor. Frosted transmission can depend on scene-background
            // color, so these marginals are NOT an additive energy partition.
            let directional_marginal = base
                .zero
                .hdr
                .iter()
                .zip(&base.full.hdr)
                .zip(a0.hdr.iter().zip(&a1.hdr))
                .map(|((&f0, &f1), (&a0, &a1))| f64::from(((f1 - a1) - (f0 - a0)).abs()))
                .sum::<f64>()
                / base.zero.hdr.len() as f64;
            eprintln!(
                "ATTRIBUTION {:?} omit={omit:?} zero={d0:?} full={d1:?} directional_marginal_mean_abs={directional_marginal:.9} remaining_direction={:?}",
                base.fixture,
                difference(&a1, &a0)
            );
            if matches!(omit, Omit::AllPrimary) {
                whole_primary_controls.push((
                    base.fixture,
                    difference(&base.off_zero, &a0),
                    difference(&base.off_full, &a1),
                ));
            }
        }
    }
    // Print all measurements before evaluating the diagnostic's controls.
    // Do not claim an individual marginal is causal if these fail.
    for (fixture, zero, full) in &whole_primary_controls {
        eprintln!(
            "ATTRIBUTION {fixture:?} all-primary ablation vs true weight-off zero={zero:?} full={full:?}"
        );
    }
    for base in &baselines {
        let null = difference(&base.off_zero, &base.off_full);
        let primary_zero = difference(&base.zero, &base.off_zero);
        let primary_full = difference(&base.full, &base.off_full);
        eprintln!(
            "ATTRIBUTION {:?} positive controls zero={primary_zero:?} full={primary_full:?}",
            base.fixture
        );
        assert!(
            has_primary_positive_control(&primary_zero, &base.repeat)
                && has_primary_positive_control(&primary_full, &base.repeat),
            "insufficient actual primary-on response for attribution: {:?}, zero={primary_zero:?}, full={primary_full:?}, repeat={:?}",
            base.fixture,
            base.repeat
        );
        assert!(
            base.repeat.significant_hdr <= 8 && base.repeat.display_gt2 <= 8,
            "unstable {:?} fixture: {:?}",
            base.fixture,
            base.repeat
        );
        assert!(
            null.significant_hdr <= 8 && null.display_gt2 <= 8,
            "weight-off directional control leaked: {:?} {null:?}",
            base.fixture
        );
    }
    assert_eq!(whole_primary_controls.len(), baselines.len());
    for (fixture, zero, full) in whole_primary_controls {
        assert!(
            zero.significant_hdr <= 8
                && full.significant_hdr <= 8
                && zero.display_gt2 <= 8
                && full.display_gt2 <= 8,
            "all-primary ablation not equivalent to weight-off: {fixture:?} {zero:?} {full:?}"
        );
    }
}
