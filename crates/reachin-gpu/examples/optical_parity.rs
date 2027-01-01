//! Compare Studio's production WGSL optics and screen-composited beauty
//! against the `#62` CPU material reference using the `#60` frozen sample.
//!
//! CPU baseline and fault-injection checks run standalone with zero GPU.
//! Shader and screen checks use the selected `wgpu` adapter (including software).
//! No adapter skips explicitly; `--require-gpu` / `REACHIN_REQUIRE_GPU_TESTS` requires hardware.

use std::{
    env, fs,
    io::{BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use reachin_core::{
    LightingPreset, OpenPbrSurface, Recipe, SCHEMA_VERSION,
    strain::{Reference, Strain},
};
use reachin_gpu::{
    OrbitCamera,
    renderer::{OpticalDiagnosticPair, capture_optical_diagnostic_pair},
};
use reachin_textile::{
    baker::bake_with_field,
    optics::{Filament, opacity_v1},
};
use serde::Serialize;
use serde_json::json;
use wgpu::util::DeviceExt;

const USAGE: &str =
    "Usage: optical_parity [--cpu-only | --require-gpu] [--out <new-output-dir>]";
const BLACK_FIXTURE: &str = include_str!("../../../validation/asset-v1/black.rsk.json");
const SWEEP_COUNT: usize = 357; // -89.0..=89.0 step 0.5 deg
const SAMPLE_CORNER: usize = 1660;
const SAMPLE_PIXEL: [usize; 2] = [223, 405];
const SPREAD_PROBE: f32 = 0.048;

// Engineering tolerances from #60 and #62
const MATERIAL_SCALAR_TOL: f32 = 1e-6;
// GPU f32 transcendental sensitivity in the steep Gaussian filament_lobe density
const GPU_DIRECTIONAL_TOL: f32 = 5e-6;
const ANGLE_STEP_DEG: f32 = 0.5;
const ALPHA_CODE_TOL: f32 = 1.0 / 255.0 + 1e-6;

const CAPTURE_SIZE: u32 = 256;

const PARITY_COMPUTE_WGSL: &str = r#"
struct ProbeCase {
    coverage: f32,
    tau_normal: f32,
    ior: f32,
    roughness: f32,
    spread: f32,
    axis_x: f32,
    axis_y: f32,
    fixed_x: f32,
    fixed_z: f32,
    scan_light: u32,
    optics_r: f32,
    optics_g: f32,
    optics_b: f32,
    fresnel_beta: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(4) var<storage, read_write> parity_out: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read> parity_cases: array<ProbeCase>;
@group(0) @binding(6) var<storage, read> parity_rays: array<vec4<f32>>;

// Valid baked Optics V1 tuple; this export formula is not Studio's fragment path.
fn baked_v1_opacity(c: ProbeCase, ndotv: f32) -> f32 {
    if (c.optics_r == 0.0) {
        return c.optics_b;
    }
    let path = pow(clamp(abs(ndotv), 0.09, 1.0), -c.fresnel_beta);
    let t0 = clamp(c.optics_g / max(c.optics_r, 1e-6), 0.0, 1.0);
    let t_pow = select(pow(t0, path), 0.0, t0 <= 0.0);
    return clamp(c.optics_b + c.optics_r * (1.0 - t_pow), 0.0, 1.0);
}

@compute @workgroup_size(64)
fn parity_sweep(@builtin(global_invocation_id) id: vec3<u32>) {
    let angle_idx = id.x;
    let case_idx = id.y;
    if (angle_idx >= 357u || case_idx >= arrayLength(&parity_cases)) {
        return;
    }
    let c = parity_cases[case_idx];
    let n = vec3<f32>(0.0, 0.0, 1.0);
    let axis = vec3<f32>(c.axis_x, c.axis_y, 0.0);
    let moving = parity_rays[angle_idx].xyz;
    let fixed_dir = vec3<f32>(c.fixed_x, 0.0, c.fixed_z);
    let v = select(moving, fixed_dir, c.scan_light != 0u);
    let l = select(fixed_dir, moving, c.scan_light != 0u);

    let budget = filament_budget(c.coverage, c.tau_normal, v.z, c.ior);
    let key_refl = filament_budget(c.coverage, c.tau_normal, l.z, c.ior).z;
    let directional = key_refl * filament_lobe(n, axis, v, l, c.roughness, c.spread);
    let v1_t = 1.0 - baked_v1_opacity(c, v.z);

    let out_base = 2u * (case_idx * 357u + angle_idx);
    parity_out[out_base] = budget;
    parity_out[out_base + 1u] = vec4<f32>(v1_t, directional, 0.0, 0.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuProbeCase {
    coverage: f32,
    tau_normal: f32,
    ior: f32,
    roughness: f32,
    spread: f32,
    axis_x: f32,
    axis_y: f32,
    fixed_x: f32,
    fixed_z: f32,
    scan_light: u32,
    optics_r: f32,
    optics_g: f32,
    optics_b: f32,
    fresnel_beta: f32,
    _pad0: f32,
    _pad1: f32,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct LinearPoint {
    angle_deg: f32,
    v1_t: f32,
    hole: f32,
    yarn: f32,
    reflected: f32,
    residual: f32,
    directional: f32,
}

#[derive(Clone, Debug, Serialize)]
struct PeakMetrics {
    peak_deg: f32,
    height: f32,
    fwhm_deg: f32,
}

#[derive(Clone, Debug, Serialize)]
struct CurveDeviation {
    case_id: String,
    max_abs_v1_t: f32,
    max_abs_hole: f32,
    max_abs_yarn: f32,
    max_abs_reflected: f32,
    max_abs_residual: f32,
    max_abs_directional: f32,
    cpu_peak: Option<PeakMetrics>,
    gpu_peak: Option<PeakMetrics>,
}

#[derive(Clone, Debug, Serialize)]
struct FaultCheck {
    name: String,
    triggered_failure: bool,
    detail: String,
}

#[derive(Clone)]
struct CouponCase {
    id: String,
    axis: &'static str,
    scan: &'static str,
    hoop: f32,
    axial: f32,
    stretch_power: f32,
    fixed_deg: f32,
    optics_rgb8: [u8; 3],
    alpha8: u8,
    roughness: f32,
    ior: f32,
    fresnel_beta: f32,
    gpu_case: GpuProbeCase,
    cpu_points: Vec<LinearPoint>,
}

#[derive(Clone, Copy)]
struct RegionBox {
    label: &'static str,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Debug, Serialize)]
struct ScreenRegionStats {
    label: &'static str,
    pixel_count: u32,
    changed_rgb_pixels: u32,
    bare_mean_srgb: [f64; 3],
    stocking_mean_srgb: [f64; 3],
    bare_mean_linear: [f64; 3],
    stocking_mean_linear: [f64; 3],
    apparent_linear_ratio: [f64; 3],
}

fn ray(deg: f32) -> [f32; 3] {
    let (x, z) = deg.to_radians().sin_cos();
    [x, 0.0, z]
}

fn sweep_angle(idx: usize) -> f32 {
    idx as f32 * ANGLE_STEP_DEG - 89.0
}

fn srgb_to_linear(code: u8) -> f64 {
    let c = f64::from(code) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luma_linear(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

fn measure_peak(points: &[LinearPoint]) -> Option<PeakMetrics> {
    let (i, best) = points
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.directional.total_cmp(&b.1.directional))?;
    if best.directional <= 0.0 {
        return None;
    }
    let half = best.directional * 0.5;
    let crossing = |a: &LinearPoint, b: &LinearPoint| {
        a.angle_deg + (half - a.directional) * (b.angle_deg - a.angle_deg) / (b.directional - a.directional)
    };
    let left = points[..=i].windows(2).rfind(|w| w[0].directional < half)?;
    let right = points[i..].windows(2).find(|w| w[1].directional < half)?;
    Some(PeakMetrics {
        peak_deg: best.angle_deg,
        height: best.directional,
        fwhm_deg: crossing(&right[0], &right[1]) - crossing(&left[0], &left[1]),
    })
}

#[allow(clippy::too_many_arguments)]
fn build_coupon_case(
    id: String,
    recipe: &Recipe,
    hoop: f32,
    axial: f32,
    axis: &'static str,
    axis_rad: f32,
    scan: &'static str,
    fixed_deg: f32,
) -> Result<CouponCase, String> {
    assert!(Reference::from_recipe(recipe).is_some());
    let pbr = OpenPbrSurface::from_recipe(recipe);
    let strain = Strain {
        hoop,
        axial,
        shear: 0.0,
        area: hoop * axial,
    };
    let (maps, optics) =
        bake_with_field(recipe, |_| 1.0, |_, row| row.fill(strain), true)?;
    let optics = optics.ok_or("Optics V1 missing from baked coupon")?;
    let pixel = SAMPLE_PIXEL[1] * optics.width as usize + SAMPLE_PIXEL[0];
    let rgb: [u8; 3] = optics.pixels_rgb[3 * pixel..3 * pixel + 3]
        .try_into()
        .unwrap();
    let linear_rgb = rgb.map(|v| f32::from(v) / 255.0);
    let alpha8 = maps.base_color.pixels[4 * pixel + 3];
    let alpha = f32::from(alpha8) / 255.0;
    let roughness = f32::from(maps.orm.pixels[4 * pixel + 1]) / 255.0;

    let normal_t = 1.0 - opacity_v1(Some(linear_rgb), alpha, 1.0, pbr.stocking_ext.fresnel_beta);
    if (normal_t + alpha - 1.0).abs() > ALPHA_CODE_TOL {
        return Err(format!(
            "{id}: normal Optics V1 transmittance {normal_t} disagrees with alpha {alpha}"
        ));
    }

    let filament = Filament::from_v1(
        rgb,
        pbr.specular_ior,
        roughness,
        SPREAD_PROBE,
        Some(axis_rad),
    )
    .ok_or_else(|| format!("{id}: static or invalid Optics V1 pixel {rgb:?}"))?;
    let tau_normal = if filament.beer_normal > 0.0 {
        -filament.beer_normal.ln()
    } else {
        1.0e6
    };

    let fixed = ray(fixed_deg);
    let (axis_y, axis_x) = axis_rad.sin_cos();
    let mut cpu_points = Vec::with_capacity(SWEEP_COUNT);
    for idx in 0..SWEEP_COUNT {
        let angle_deg = sweep_angle(idx);
        let moving = ray(angle_deg);
        let (v, l) = if scan == "view" {
            (moving, fixed)
        } else {
            (fixed, moving)
        };
        let resp = filament.sample(v, l)?;
        let dir = resp.directional.ok_or("missing directional response")?;
        let v1_t = 1.0 - opacity_v1(Some(linear_rgb), alpha, v[2], pbr.stocking_ext.fresnel_beta);
        cpu_points.push(LinearPoint {
            angle_deg,
            v1_t,
            hole: resp.view.hole,
            yarn: resp.view.yarn,
            reflected: resp.view.reflected,
            residual: resp.view.residual,
            directional: dir,
        });
    }

    let gpu_case = GpuProbeCase {
        coverage: filament.coverage,
        tau_normal,
        ior: filament.ior,
        roughness: filament.roughness,
        spread: filament.spread,
        axis_x,
        axis_y,
        fixed_x: fixed[0],
        fixed_z: fixed[2],
        scan_light: u32::from(scan == "light"),
        optics_r: linear_rgb[0],
        optics_g: linear_rgb[1],
        optics_b: linear_rgb[2],
        fresnel_beta: pbr.stocking_ext.fresnel_beta,
        _pad0: 0.0,
        _pad1: 0.0,
    };

    Ok(CouponCase {
        id,
        axis,
        scan,
        hoop,
        axial,
        stretch_power: pbr.stocking_ext.stretch_power,
        fixed_deg,
        optics_rgb8: rgb,
        alpha8,
        roughness,
        ior: pbr.specular_ior,
        fresnel_beta: pbr.stocking_ext.fresnel_beta,
        gpu_case,
        cpu_points,
    })
}

fn build_cases() -> Result<Vec<CouponCase>, String> {
    let black = Recipe::from_json(BLACK_FIXTURE).map_err(|e| e.to_string())?;
    let mut mat_40d = black.clone();
    mat_40d.textile.denier = 40.0;
    mat_40d.textile.oiliness = 0.75;

    let mut cases = Vec::new();
    for (prefix, recipe, hoop, axial, fixed_deg, scans) in [
        ("baseline_relaxed", &black, 1.0, 1.0, 30.0, &["view", "light"][..]),
        ("baseline_stretched", &black, 1.5, 1.25, 30.0, &["view", "light"][..]),
        ("lighting_only_50deg", &black, 1.0, 1.0, 50.0, &["view"][..]),
        ("material_40d_gloss", &mat_40d, 1.0, 1.0, 30.0, &["view", "light"][..]),
    ] {
        for (axis, rad) in [("T", 0.0), ("B", std::f32::consts::FRAC_PI_2)] {
            for &scan in scans {
                let id = format!("{prefix}_{axis}_{scan}");
                cases.push(build_coupon_case(
                    id, recipe, hoop, axial, axis, rad, scan, fixed_deg,
                )?);
            }
        }
    }
    Ok(cases)
}

fn compare_curves(
    case_id: &str,
    reference: &[LinearPoint],
    candidate: &[LinearPoint],
    scalar_tol: f32,
    directional_tol: f32,
) -> Result<CurveDeviation, String> {
    if reference.len() != SWEEP_COUNT || candidate.len() != SWEEP_COUNT {
        return Err(format!(
            "{case_id}: expected {SWEEP_COUNT} samples, got {} and {}",
            reference.len(),
            candidate.len()
        ));
    }
    let mut d = CurveDeviation {
        case_id: case_id.to_owned(),
        max_abs_v1_t: 0.0,
        max_abs_hole: 0.0,
        max_abs_yarn: 0.0,
        max_abs_reflected: 0.0,
        max_abs_residual: 0.0,
        max_abs_directional: 0.0,
        cpu_peak: measure_peak(reference),
        gpu_peak: measure_peak(candidate),
    };
    for (idx, (r, c)) in reference.iter().zip(candidate.iter()).enumerate() {
        let expected_angle = sweep_angle(idx);
        if r.angle_deg != expected_angle || c.angle_deg != expected_angle {
            return Err(format!("{case_id}: wrong angle at sample {idx}"));
        }
        for p in [r, c] {
            if ![p.v1_t, p.hole, p.yarn, p.reflected, p.residual, p.directional]
                .into_iter()
                .all(f32::is_finite)
            {
                return Err(format!("{case_id}: non-finite sample at angle {expected_angle}"));
            }
        }
        d.max_abs_v1_t = d.max_abs_v1_t.max((r.v1_t - c.v1_t).abs());
        d.max_abs_hole = d.max_abs_hole.max((r.hole - c.hole).abs());
        d.max_abs_yarn = d.max_abs_yarn.max((r.yarn - c.yarn).abs());
        d.max_abs_reflected = d.max_abs_reflected.max((r.reflected - c.reflected).abs());
        d.max_abs_residual = d.max_abs_residual.max((r.residual - c.residual).abs());
        d.max_abs_directional = d.max_abs_directional.max((r.directional - c.directional).abs());
    }
    for (name, err, tol) in [
        ("v1_t", d.max_abs_v1_t, scalar_tol),
        ("hole", d.max_abs_hole, scalar_tol),
        ("yarn", d.max_abs_yarn, scalar_tol),
        ("reflected", d.max_abs_reflected, scalar_tol),
        ("residual", d.max_abs_residual, scalar_tol),
        ("directional", d.max_abs_directional, directional_tol),
    ] {
        if err > tol {
            return Err(format!(
                "{case_id}: {name} max_abs_err {err:.3e} exceeds tolerance {tol:.3e}"
            ));
        }
    }
    if d.cpu_peak.is_some() != d.gpu_peak.is_some() {
        return Err(format!("{case_id}: peak presence mismatch"));
    }
    if let (Some(cp), Some(gp)) = (&d.cpu_peak, &d.gpu_peak) {
        if (cp.peak_deg - gp.peak_deg).abs() > ANGLE_STEP_DEG {
            return Err(format!(
                "{case_id}: peak_deg {} vs {} exceeds {} deg",
                cp.peak_deg, gp.peak_deg, ANGLE_STEP_DEG
            ));
        }
        if (cp.fwhm_deg - gp.fwhm_deg).abs() > ANGLE_STEP_DEG {
            return Err(format!(
                "{case_id}: fwhm_deg {:.3} vs {:.3} exceeds {} deg",
                cp.fwhm_deg, gp.fwhm_deg, ANGLE_STEP_DEG
            ));
        }
    }
    Ok(d)
}

fn verify_negative_faults(
    label: &str,
    baseline_t_ref: &[LinearPoint],
    baseline_b_cand: &[LinearPoint],
    stretched_t: &[LinearPoint],
    stretch_factor: f32,
) -> Result<Vec<FaultCheck>, String> {
    let mut checks = Vec::new();

    // 1. Wrong fiber direction (B axis compared against T axis reference)
    let r1 = compare_curves(
        "fault_wrong_direction",
        baseline_t_ref,
        baseline_b_cand,
        MATERIAL_SCALAR_TOL,
        GPU_DIRECTIONAL_TOL,
    );
    match r1 {
        Err(detail) if detail.starts_with("fault_wrong_direction: directional ") => {
            checks.push(FaultCheck {
                name: format!("{label}:wrong_fiber_direction"),
                triggered_failure: true,
                detail,
            })
        }
        Err(detail) => {
            return Err(format!(
                "{label}: wrong-direction control failed on an unrelated field: {detail}"
            ));
        }
        Ok(_) => return Err(format!("{label}: wrong_fiber_direction failed to trigger error")),
    }

    // 2. Double attenuation by multiplying Optics V1 transmittance with filament transmittance
    let multiplied: Vec<LinearPoint> = baseline_t_ref
        .iter()
        .map(|p| LinearPoint {
            v1_t: p.v1_t * (p.hole + p.yarn),
            ..*p
        })
        .collect();
    let r2 = compare_curves(
        "fault_multiplied_transmission",
        baseline_t_ref,
        &multiplied,
        MATERIAL_SCALAR_TOL,
        MATERIAL_SCALAR_TOL,
    );
    match r2 {
        Err(detail) if detail.starts_with("fault_multiplied_transmission: v1_t ") => {
            checks.push(FaultCheck {
                name: format!("{label}:double_attenuation_multiplied_transmission"),
                triggered_failure: true,
                detail,
            })
        }
        Err(detail) => {
            return Err(format!(
                "{label}: multiplied-transmission control failed on an unrelated field: {detail}"
            ));
        }
        Ok(_) => return Err(format!("{label}: multiplied transmission failed to trigger error")),
    }

    // 3. Double attenuation by re-applying stretch exponent to already-baked stretched Optics V1
    let restretched: Vec<LinearPoint> = stretched_t
        .iter()
        .map(|p| LinearPoint {
            v1_t: p.v1_t.powf(1.0 / stretch_factor),
            ..*p
        })
        .collect();
    let r3 = compare_curves(
        "fault_repeated_stretch",
        stretched_t,
        &restretched,
        MATERIAL_SCALAR_TOL,
        MATERIAL_SCALAR_TOL,
    );
    match r3 {
        Err(detail) if detail.starts_with("fault_repeated_stretch: v1_t ") => {
            checks.push(FaultCheck {
                name: format!("{label}:double_attenuation_repeated_stretch"),
                triggered_failure: true,
                detail,
            })
        }
        Err(detail) => {
            return Err(format!(
                "{label}: repeated-stretch control failed on an unrelated field: {detail}"
            ));
        }
        Ok(_) => return Err(format!("{label}: repeated stretch failed to trigger error")),
    }

    Ok(checks)
}

fn verify_cpu_controls(cases: &[CouponCase]) -> Result<(), String> {
    let find = |id: &str| cases.iter().find(|c| c.id == id).unwrap();
    let base_t = find("baseline_relaxed_T_view");
    let light_t = find("lighting_only_50deg_T_view");
    let mat_t = find("material_40d_gloss_T_view");

    // Lighting-only change: v1_t & view energy budget invariant; peak shifts -30 -> -50 deg
    for (a, b) in base_t.cpu_points.iter().zip(&light_t.cpu_points) {
        if (a.v1_t - b.v1_t).abs() > 1e-7
            || (a.hole - b.hole).abs() > 1e-7
            || (a.yarn - b.yarn).abs() > 1e-7
            || (a.reflected - b.reflected).abs() > 1e-7
        {
            return Err("lighting-only control unexpectedly changed material view budget".into());
        }
    }
    let bp = measure_peak(&base_t.cpu_points).unwrap();
    let lp = measure_peak(&light_t.cpu_points).unwrap();
    if (bp.peak_deg - (-30.0)).abs() > ANGLE_STEP_DEG || (lp.peak_deg - (-50.0)).abs() > ANGLE_STEP_DEG {
        return Err(format!(
            "lighting-only peak did not shift from -30 to -50 deg: {} -> {}",
            bp.peak_deg, lp.peak_deg
        ));
    }

    // Material change (40D glossy): transmittance drops and peak changes
    if mat_t.cpu_points[SWEEP_COUNT / 2].v1_t >= base_t.cpu_points[SWEEP_COUNT / 2].v1_t - 0.1 {
        return Err("material 40D gloss did not reduce normal transmittance".into());
    }
    Ok(())
}

fn run_gpu_compute_probe(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cases: &[CouponCase],
) -> Result<Vec<Vec<LinearPoint>>, String> {
    let source = format!(
        "{}\n{}",
        reachin_gpu::STOCKING_WGSL,
        PARITY_COMPUTE_WGSL
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("optical_parity_probe"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("optical_parity_pipeline"),
        layout: None,
        module: &module,
        entry_point: Some("parity_sweep"),
        compilation_options: Default::default(),
        cache: None,
    });
    let gpu_cases: Vec<GpuProbeCase> = cases.iter().map(|c| c.gpu_case).collect();
    let case_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("parity_cases"),
        contents: bytemuck::cast_slice(&gpu_cases),
        usage: wgpu::BufferUsages::STORAGE,
    });
    // Compare shader material math, not differences in native CPU and GPU sin/cos.
    let rays: Vec<[f32; 4]> = (0..SWEEP_COUNT)
        .map(|idx| {
            let [x, y, z] = ray(sweep_angle(idx));
            [x, y, z, 0.0]
        })
        .collect();
    let ray_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("parity_rays"),
        contents: bytemuck::cast_slice(&rays),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let out_bytes = (cases.len() * SWEEP_COUNT * 2 * 16) as u64;
    let out_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity_out"),
        size: out_bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity_read"),
        size: out_bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("parity_bg"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 4,
                resource: out_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: case_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: ray_buf.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups((SWEEP_COUNT as u32).div_ceil(64), cases.len() as u32, 1);
    }
    encoder.copy_buffer_to_buffer(&out_buf, 0, &read_buf, 0, out_bytes);
    queue.submit([encoder.finish()]);

    let slice = read_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(60)),
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    let mapping = slice.get_mapped_range().map_err(|e| e.to_string())?;
    let rows: &[[f32; 4]] = bytemuck::cast_slice(&mapping);
    let mut results = Vec::with_capacity(cases.len());
    for case_idx in 0..cases.len() {
        let mut pts = Vec::with_capacity(SWEEP_COUNT);
        for angle_idx in 0..SWEEP_COUNT {
            let base = 2 * (case_idx * SWEEP_COUNT + angle_idx);
            let b = rows[base];
            let o = rows[base + 1];
            pts.push(LinearPoint {
                angle_deg: sweep_angle(angle_idx),
                v1_t: o[0],
                hole: b[0],
                yarn: b[1],
                reflected: b[2],
                residual: b[3],
                directional: o[1],
            });
        }
        results.push(pts);
    }
    drop(mapping);
    read_buf.unmap();
    Ok(results)
}

fn measure_screen_region(pair: &OpticalDiagnosticPair, r: RegionBox) -> ScreenRegionStats {
    let mut changed = 0u32;
    let mut bare_srgb = [0f64; 3];
    let mut stock_srgb = [0f64; 3];
    let mut bare_lin = [0f64; 3];
    let mut stock_lin = [0f64; 3];
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            let i = ((y * CAPTURE_SIZE + x) * 4) as usize;
            let b = &pair.bare_rgba[i..i + 3];
            let s = &pair.stocking_rgba[i..i + 3];
            if b != s {
                changed += 1;
            }
            for c in 0..3 {
                bare_srgb[c] += f64::from(b[c]);
                stock_srgb[c] += f64::from(s[c]);
                bare_lin[c] += srgb_to_linear(b[c]);
                stock_lin[c] += srgb_to_linear(s[c]);
            }
        }
    }
    let n = f64::from(r.width * r.height);
    let bare_mean_srgb = bare_srgb.map(|v| v / n);
    let stocking_mean_srgb = stock_srgb.map(|v| v / n);
    let bare_mean_linear = bare_lin.map(|v| v / n);
    let stocking_mean_linear = stock_lin.map(|v| v / n);
    let apparent_linear_ratio = std::array::from_fn(|c| {
        if bare_mean_linear[c] > 1e-6 {
            stocking_mean_linear[c] / bare_mean_linear[c]
        } else {
            0.0
        }
    });
    ScreenRegionStats {
        label: r.label,
        pixel_count: r.width * r.height,
        changed_rgb_pixels: changed,
        bare_mean_srgb,
        stocking_mean_srgb,
        bare_mean_linear,
        stocking_mean_linear,
        apparent_linear_ratio,
    }
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = fs::File::create_new(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_source_srgb(png::SrgbRenderingIntent::RelativeColorimetric);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}

fn write_csv(
    path: &Path,
    cases: &[CouponCase],
    gpu_curves: Option<&[Vec<LinearPoint>]>,
) -> Result<(), String> {
    let mut w = BufWriter::new(fs::File::create_new(path).map_err(|e| e.to_string())?);
    writeln!(
        w,
        "case_id,hoop,axial,axis,scan,angle_deg,cpu_v1_t,gpu_v1_t,cpu_hole,gpu_hole,cpu_yarn,gpu_yarn,cpu_reflected,gpu_reflected,cpu_residual,gpu_residual,cpu_directional,gpu_directional"
    )
    .map_err(|e| e.to_string())?;
    for (ci, case) in cases.iter().enumerate() {
        for (ai, cp) in case.cpu_points.iter().enumerate() {
            let fmt_opt = |v: Option<f32>| v.map_or_else(String::new, |x| format!("{x:.8}"));
            let gp = gpu_curves.map(|g| g[ci][ai]);
            writeln!(
                w,
                "{},{},{},{},{},{:.1},{:.8},{},{:.8},{},{:.8},{},{:.8},{},{:.8},{},{:.8},{}",
                case.id,
                case.hoop,
                case.axial,
                case.axis,
                case.scan,
                cp.angle_deg,
                cp.v1_t,
                fmt_opt(gp.map(|p| p.v1_t)),
                cp.hole,
                fmt_opt(gp.map(|p| p.hole)),
                cp.yarn,
                fmt_opt(gp.map(|p| p.yarn)),
                cp.reflected,
                fmt_opt(gp.map(|p| p.reflected)),
                cp.residual,
                fmt_opt(gp.map(|p| p.residual)),
                cp.directional,
                fmt_opt(gp.map(|p| p.directional)),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    w.flush().map_err(|e| e.to_string())
}

fn run_parity(cpu_only: bool, require_gpu: bool, out_dir: Option<&Path>) -> Result<(), String> {
    if let Some(dir) = out_dir {
        match dir.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(_) => return Err(format!("Output directory already exists: {}", dir.display())),
            Err(e) => return Err(e.to_string()),
        }
    }

    let cases = build_cases()?;
    verify_cpu_controls(&cases)?;

    let find_idx = |id: &str| cases.iter().position(|c| c.id == id).unwrap();
    let base_t_i = find_idx("baseline_relaxed_T_view");
    let base_b_i = find_idx("baseline_relaxed_B_view");
    let stretch_t_i = find_idx("baseline_stretched_T_view");
    let stretch_factor = (cases[stretch_t_i].hoop * cases[stretch_t_i].axial)
        .powf(cases[stretch_t_i].stretch_power);

    let mut fault_checks = verify_negative_faults(
        "cpu",
        &cases[base_t_i].cpu_points,
        &cases[base_b_i].cpu_points,
        &cases[stretch_t_i].cpu_points,
        stretch_factor,
    )?;

    let mut gpu_status = if cpu_only {
        "skipped_cpu_only"
    } else {
        "skipped_no_adapter"
    };
    let mut adapter_json = serde_json::Value::Null;
    let mut gpu_curves: Option<Vec<Vec<LinearPoint>>> = None;
    let mut deviations: Vec<CurveDeviation> = Vec::new();
    let mut screen_controls = serde_json::Value::Null;
    let mut captured_pairs: Vec<(String, OpticalDiagnosticPair)> = Vec::new();

    if !cpu_only {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        match pollster::block_on(instance.request_adapter(&Default::default())) {
            Err(err) => {
                if require_gpu {
                    return Err(format!("GPU parity requires a wgpu adapter: {err}"));
                }
                eprintln!("GPU parity skipped: no wgpu adapter available ({err})");
            }
            Ok(adapter) => {
                let info = adapter.get_info();
                let hardware = matches!(
                    info.device_type,
                    wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
                );
                eprintln!(
                    "optical_parity adapter: {} ({:?}, {:?}; hardware={hardware})",
                    info.name, info.backend, info.device_type
                );
                if require_gpu && !hardware {
                    return Err(format!(
                        "GPU parity requires a physical GPU; selected {}",
                        info.name
                    ));
                }
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&Default::default()))
                        .map_err(|e| e.to_string())?;
                adapter_json = json!({
                    "name": info.name,
                    "backend": format!("{:?}", info.backend),
                    "device_type": format!("{:?}", info.device_type),
                    "hardware": hardware,
                    "driver": info.driver,
                    "driver_info": info.driver_info,
                });

                // Layer 1: Direct production WGSL material probe
                let curves = run_gpu_compute_probe(&device, &queue, &cases)?;
                for (case, gpu_pts) in cases.iter().zip(&curves) {
                    deviations.push(compare_curves(
                        &case.id,
                        &case.cpu_points,
                        gpu_pts,
                        MATERIAL_SCALAR_TOL,
                        GPU_DIRECTIONAL_TOL,
                    )?);
                }
                let gpu_faults = verify_negative_faults(
                    "gpu",
                    &curves[base_t_i],
                    &curves[base_b_i],
                    &curves[stretch_t_i],
                    stretch_factor,
                )?;
                fault_checks.extend(gpu_faults);
                gpu_curves = Some(curves);

                // Layer 2: Studio screen-composited beauty controls (post FX off)
                let black = Recipe::from_json(BLACK_FIXTURE).map_err(|e| e.to_string())?;
                let mut mat_40d = black.clone();
                mat_40d.textile.denier = 40.0;
                mat_40d.textile.oiliness = 0.75;
                let camera = OrbitCamera {
                    target: Vec3::new(0.185, 0.25, 0.0),
                    yaw: 0.0,
                    pitch: 0.0,
                    distance: 0.45,
                };
                let calf_roi = RegionBox {
                    label: "calf_center",
                    x: 112,
                    y: 112,
                    width: 32,
                    height: 32,
                };
                let bg_roi = RegionBox {
                    label: "background",
                    x: 8,
                    y: 8,
                    width: 16,
                    height: 16,
                };

                let base_pair = capture_optical_diagnostic_pair(
                    &device,
                    &queue,
                    black.clone(),
                    camera,
                    LightingPreset::FashionSoftbox,
                    CAPTURE_SIZE,
                    CAPTURE_SIZE,
                )?;
                let mat_pair = capture_optical_diagnostic_pair(
                    &device,
                    &queue,
                    mat_40d,
                    camera,
                    LightingPreset::FashionSoftbox,
                    CAPTURE_SIZE,
                    CAPTURE_SIZE,
                )?;
                let light_pair = capture_optical_diagnostic_pair(
                    &device,
                    &queue,
                    black,
                    camera,
                    LightingPreset::HighKey,
                    CAPTURE_SIZE,
                    CAPTURE_SIZE,
                )?;

                let b_calf = measure_screen_region(&base_pair, calf_roi);
                let b_bg = measure_screen_region(&base_pair, bg_roi);
                let m_calf = measure_screen_region(&mat_pair, calf_roi);
                let m_bg = measure_screen_region(&mat_pair, bg_roi);
                let l_calf = measure_screen_region(&light_pair, calf_roi);
                let l_bg = measure_screen_region(&light_pair, bg_roi);

                if [&b_calf, &m_calf, &l_calf]
                    .iter()
                    .any(|roi| roi.changed_rgb_pixels < roi.pixel_count / 2)
                {
                    return Err("calf_center contrast was too small in at least one pair".into());
                }
                if [&b_bg, &m_bg, &l_bg].iter().any(|roi| roi.changed_rgb_pixels != 0) {
                    return Err("background RGB unexpectedly changed in at least one pair".into());
                }
                let bare_max_diff = base_pair
                    .bare_rgba
                    .iter()
                    .zip(&mat_pair.bare_rgba)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                if bare_max_diff > 1 {
                    return Err(format!(
                        "material control changed bare mannequin by {bare_max_diff} codes"
                    ));
                }
                let mat_luma_delta =
                    luma_linear(m_calf.stocking_mean_linear) - luma_linear(b_calf.stocking_mean_linear);
                if mat_luma_delta.abs() < 0.005 {
                    return Err(format!(
                        "material 40D gloss did not significantly change calf beauty (delta={mat_luma_delta:.5})"
                    ));
                }
                let light_bare_delta =
                    luma_linear(l_calf.bare_mean_linear) - luma_linear(b_calf.bare_mean_linear);
                let light_stock_delta =
                    luma_linear(l_calf.stocking_mean_linear) - luma_linear(b_calf.stocking_mean_linear);
                if light_bare_delta.abs() < 0.01 || light_stock_delta.abs() < 0.01 {
                    return Err(format!(
                        "lighting-only control did not shift Studio beauty (bare={light_bare_delta:.4}, stocking={light_stock_delta:.4})"
                    ));
                }

                screen_controls = json!({
                    "camera": {
                        "target_m": [camera.target.x, camera.target.y, camera.target.z],
                        "yaw_rad": camera.yaw,
                        "pitch_rad": camera.pitch,
                        "distance_m": camera.distance,
                    },
                    "capture_size": [CAPTURE_SIZE, CAPTURE_SIZE],
                    "material_control_bare_max_code_delta": bare_max_diff,
                    "pairs": [
                        {
                            "name": "baseline_softbox",
                            "lighting": "fashion_softbox",
                            "recipe_change": "none (#60 sheer_20d_black)",
                            "regions": [b_calf, b_bg]
                        },
                        {
                            "name": "material_40d_gloss_softbox",
                            "lighting": "fashion_softbox",
                            "recipe_change": "denier=40.0, oiliness=0.75",
                            "luma_delta_vs_baseline": mat_luma_delta,
                            "regions": [m_calf, m_bg]
                        },
                        {
                            "name": "lighting_only_highkey",
                            "lighting": "high_key",
                            "recipe_change": "none (lighting only)",
                            "bare_luma_delta_vs_baseline": light_bare_delta,
                            "stocking_luma_delta_vs_baseline": light_stock_delta,
                            "regions": [l_calf, l_bg]
                        }
                    ],
                    "screen_composition_explanation": [
                        "Layer 1 compares production stocking.wgsl filament_budget / filament_lobe and a separate WGSL port of baked Optics V1 on identical linear inputs without the lighting rig or tone mapping.",
                        "Layer 2 compares Studio display-referred sRGB beauty captures via capture_optical_diagnostic_pair (DoF, bloom, flyaway fuzz, dynamics, and accessories disabled).",
                        "Apparent linear ratio (stocking_roi / bare_roi) diverges from CPU linear v1_t and (hole + yarn) because Studio additionally applies: dye tinting and frosted scene background transmission, multi-light key/fill/rim + studio IBL + shadows + inter-leg AO, dual strip softbox gain + tension_luster, clearcoat + Charlie fuzz + Kubelka-Munk inter-reflection + SSS bleed + micro-glints, and preset exposure + tone mapping."
                    ]
                });
                captured_pairs.push(("01-baseline-softbox".into(), base_pair));
                captured_pairs.push(("02-material-40d-gloss".into(), mat_pair));
                captured_pairs.push(("03-lighting-highkey".into(), light_pair));
                gpu_status = "passed";
            }
        }
    }

    let worst_overall = deviations
        .iter()
        .map(|d| {
            d.max_abs_v1_t
                .max(d.max_abs_hole)
                .max(d.max_abs_yarn)
                .max(d.max_abs_reflected)
                .max(d.max_abs_residual)
                .max(d.max_abs_directional)
        })
        .reduce(f32::max);

    if let Some(dir) = out_dir {
        fs::create_dir(dir).map_err(|e| e.to_string())?;
        write_csv(&dir.join("linear_response.csv"), &cases, gpu_curves.as_deref())?;
        for (name, pair) in &captured_pairs {
            write_png(
                &dir.join(format!("{name}-bare.png")),
                CAPTURE_SIZE,
                CAPTURE_SIZE,
                &pair.bare_rgba,
            )?;
            write_png(
                &dir.join(format!("{name}-stocking.png")),
                CAPTURE_SIZE,
                CAPTURE_SIZE,
                &pair.stocking_rgba,
            )?;
        }
        let report = json!({
            "schema": "reachin.studio-optical-parity.v1",
            "asset_contract_version": 1,
            "recipe_schema_version": SCHEMA_VERSION,
            "fixture": "sheer_20d_black",
            "mannequin": "cc0_female_standard",
            "sample_corner": SAMPLE_CORNER,
            "sample_pixel": SAMPLE_PIXEL,
            "texture_resolution": 512,
            "tolerances": {
                "material_scalar_abs": MATERIAL_SCALAR_TOL,
                "gpu_directional_abs": GPU_DIRECTIONAL_TOL,
                "angle_step_deg": ANGLE_STEP_DEG,
                "alpha_code_abs": ALPHA_CODE_TOL,
            },
            "gpu_status": gpu_status,
            "adapter": adapter_json,
            "worst_linear_abs_error": worst_overall,
            "cases": cases.iter().map(|c| json!({
                "id": c.id,
                "hoop": c.hoop,
                "axial": c.axial,
                "axis": c.axis,
                "scan": c.scan,
                "fixed_deg": c.fixed_deg,
                "optics_rgb8": c.optics_rgb8,
                "alpha8": c.alpha8,
                "roughness": c.roughness,
                "ior": c.ior,
                "fresnel_beta": c.fresnel_beta,
                "cpu_peak": measure_peak(&c.cpu_points),
                "v1_t_normal": 1.0 - opacity_v1(
                    Some(c.optics_rgb8.map(|code| f32::from(code) / 255.0)),
                    f32::from(c.alpha8) / 255.0,
                    1.0,
                    c.fresnel_beta,
                ),
            })).collect::<Vec<_>>(),
            "gpu_deviations": deviations,
            "negative_fault_checks": fault_checks,
            "screen_controls": screen_controls,
        });
        let mut f = BufWriter::new(
            fs::File::create_new(dir.join("parity_report.json")).map_err(|e| e.to_string())?,
        );
        serde_json::to_writer_pretty(&mut f, &report).map_err(|e| e.to_string())?;
        writeln!(f).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
    }

    let worst_display =
        worst_overall.map_or_else(|| "not_measured".into(), |err| format!("{err:.3e}"));
    println!(
        "optical_parity OK: gpu_status={gpu_status} cases={} faults_caught={} worst_linear_err={worst_display}",
        cases.len(),
        fault_checks.len()
    );
    Ok(())
}

fn main() -> ExitCode {
    let mut cpu_only = false;
    let mut require_gpu = env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_some();
    let mut out_dir: Option<PathBuf> = None;

    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let s = arg.to_string_lossy();
        match s.as_ref() {
            "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--cpu-only" => cpu_only = true,
            "--require-gpu" => require_gpu = true,
            "--out" => {
                let Some(path) = args.next() else {
                    eprintln!("{USAGE}");
                    return ExitCode::FAILURE;
                };
                out_dir = Some(PathBuf::from(path));
            }
            _ => {
                eprintln!("Unknown argument: {s}\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }

    if cpu_only && require_gpu {
        eprintln!("--cpu-only and --require-gpu are mutually exclusive");
        return ExitCode::FAILURE;
    }

    match run_parity(cpu_only, require_gpu, out_dir.as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("optical_parity failed: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_reference_baseline_and_controls_run_without_gpu() {
        run_parity(true, false, None).unwrap();
    }

    #[test]
    fn comparator_rejects_wrong_direction_and_double_attenuation() {
        let cases = build_cases().unwrap();
        let find = |id: &str| cases.iter().find(|c| c.id == id).unwrap();
        let base_t = &find("baseline_relaxed_T_view").cpu_points;
        let base_b = &find("baseline_relaxed_B_view").cpu_points;
        let stretch_t = find("baseline_stretched_T_view");
        let factor = (stretch_t.hoop * stretch_t.axial).powf(stretch_t.stretch_power);
        let checks = verify_negative_faults(
            "test",
            base_t,
            base_b,
            &stretch_t.cpu_points,
            factor,
        )
        .unwrap();
        assert_eq!(checks.len(), 3);
        assert!(checks.iter().all(|c| c.triggered_failure));
    }

    #[test]
    fn comparator_rejects_missing_reordered_and_non_finite_samples() {
        let points: Vec<_> = (0..SWEEP_COUNT)
            .map(|idx| LinearPoint {
                angle_deg: sweep_angle(idx),
                v1_t: 1.0,
                hole: 1.0,
                yarn: 0.0,
                reflected: 0.0,
                residual: 0.0,
                directional: 0.0,
            })
            .collect();
        let compare = |reference: &[LinearPoint], candidate: &[LinearPoint]| {
            compare_curves("test", reference, candidate, MATERIAL_SCALAR_TOL, GPU_DIRECTIONAL_TOL)
        };
        assert!(compare(&points, &points).is_ok());
        assert!(compare(&[], &[]).unwrap_err().contains("expected 357 samples"));
        let mut bad = points.clone();
        bad.swap(0, 1);
        assert!(compare(&points, &bad).unwrap_err().contains("wrong angle"));
        bad.swap(0, 1);
        bad[0].v1_t = f32::NAN;
        assert!(compare(&bad, &points).unwrap_err().contains("non-finite"));
        assert!(compare(&points, &bad).unwrap_err().contains("non-finite"));
    }

    #[test]
    fn gpu_parity_runs_or_skips_explicitly() {
        let require_gpu = env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_some();
        run_parity(false, require_gpu, None).unwrap();
    }
}
