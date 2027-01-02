//! Synthetic fixed-material-point sweep of the actual microfacet sparkle function.
use std::{collections::HashSet, env, process::ExitCode, time::Duration};

use bytemuck::{Pod, Zeroable};
use glam::DVec3;
use reachin_core::Recipe;
use serde_json::json;
use wgpu::util::DeviceExt;

const FIXTURE: &str = include_str!("../../../validation/asset-v1/black.rsk.json");
const ANGLES: usize = 151; // -75..=75 degrees, one degree per step
const CELLS: usize = 16;

#[derive(Clone, Copy)]
struct Band {
    name: &'static str,
    footprint: f32,
    macro_weight: f32,
}

const BANDS: [Band; 5] = [
    Band { name: "near", footprint: 0.02, macro_weight: 1.0 },
    Band { name: "mid", footprint: 0.18, macro_weight: 0.65 },
    Band { name: "far", footprint: 0.36, macro_weight: 0.0 },
    Band { name: "footprint_only_cutoff", footprint: 0.36, macro_weight: 1.0 },
    Band { name: "macro_only_cutoff", footprint: 0.02, macro_weight: 0.0 },
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Input {
    cell: [f32; 4], // x, y, footprint, macro weight
    view: [f32; 4],
    light: [f32; 4], // xyz, sheen
    material: [f32; 4], // oiliness, dpf softness, padding
}

const PROBE: &str = r#"
struct GlintInput {
    cell: vec4<f32>,
    view: vec4<f32>,
    light: vec4<f32>,
    material: vec4<f32>,
}
@group(0) @binding(4) var<storage, read> glint_inputs: array<GlintInput>;
@group(0) @binding(5) var<storage, read_write> glint_outputs: array<vec4<f32>>;

@compute @workgroup_size(64)
fn glint_sweep(@builtin(global_invocation_id) k: vec3<u32>) {
    let i = k.x;
    if (i >= arrayLength(&glint_inputs)) { return; }
    let s = glint_inputs[i];
    let n = vec3<f32>(0.0, 0.0, 1.0);
    let t = vec3<f32>(1.0, 0.0, 0.0);
    let b = vec3<f32>(0.0, 1.0, 0.0);
    let cell = s.cell.xy;
    let id = floor(cell * 1.5);
    let h1 = hash11(id.x * 127.1 + id.y * 311.7);
    let h2 = hash11(id.x * 269.5 + id.y * 183.3);
    let h3 = hash11(id.x * 419.2 + id.y * 371.9);
    // This coupon checks one hashed facet against the analytic reference.
    // The filtered branch blends adjacent facets in the knit replay instead.
    let g = eval_filament_glint(
        cell, n, t, b, s.view.xyz, s.light.xyz, s.cell.z, s.cell.w,
        s.light.w, s.material.x, s.material.y, false);
    // Shift inside the same hashed facet, not across a facet boundary.
    let same_cell = (id + vec2<f32>(0.75)) / 1.5;
    let shifted = eval_filament_glint(
        same_cell, n, t, b, s.view.xyz, s.light.xyz, s.cell.z, s.cell.w,
        s.light.w, s.material.x, s.material.y, false);
    glint_outputs[2u * i] = vec4<f32>(h1, h2, h3, g);
    glint_outputs[2u * i + 1u] = vec4<f32>(shifted, 0.0, 0.0, 0.0);
}
"#;

fn ray(deg: f32) -> [f32; 3] {
    let (x, z) = deg.to_radians().sin_cos();
    [x, 0.0, z]
}

fn inputs() -> Vec<Input> {
    let r = Recipe::from_json(FIXTURE).expect("valid frozen recipe");
    let [lx, ly, lz] = ray(30.0);
    let mut result = Vec::with_capacity(BANDS.len() * CELLS * ANGLES);
    for band in BANDS {
        for cell in 0..CELLS {
            let x = (cell % 4) as f32;
            let y = (cell / 4) as f32;
            for angle in 0..ANGLES {
                let [vx, vy, vz] = ray(angle as f32 - 75.0);
                result.push(Input {
                    cell: [
                        (x + 0.25) / 1.5, (y + 0.25) / 1.5,
                        band.footprint, band.macro_weight,
                    ],
                    view: [vx, vy, vz, 0.0],
                    light: [lx, ly, lz, r.textile.sheen],
                    material: [r.textile.oiliness, r.industrial.dpf_softness(), 0.0, 0.0],
                });
            }
        }
    }
    result
}

/// Independent f64 evaluation of the angular and footprint envelope, conditioned
/// on the shader's reported hashes. The hash itself is deliberately not a CPU
/// numeric oracle (f32 GPU rounding can choose a different pseudorandom facet).
fn predicted(s: Input, hashes: [f32; 3]) -> f64 {
    let smooth = |a: f64, b: f64, x: f64| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let [_, _, footprint, macro_weight] = s.cell.map(f64::from);
    let [h1, h2, h3] = hashes.map(f64::from);
    let [oil, dpf, ..] = s.material.map(f64::from);
    let [lx, ly, lz, sheen] = s.light.map(f64::from);
    let [vx, vy, vz, _] = s.view.map(f64::from);
    let fade = macro_weight * (1.0 - smooth(0.09, 0.32, footprint));
    if fade <= 0.001 {
        return 0.0;
    }
    let facet = DVec3::new((h1 - 0.5) * 1.15, (h2 - 0.5) * 0.85, 1.0).normalize();
    let halfway = DVec3::new(lx + vx, ly + vy, lz + vz).normalize();
    let angle = facet.dot(halfway).clamp(0.0, 1.0).acos();
    let sigma_sq = 0.065_f64.powi(2) + 0.55 * footprint.powi(2);
    let angular = (-0.5 * angle.powi(2) / sigma_sq).exp();
    let peak_attenuation = 0.065_f64.powi(2) / sigma_sq;
    fade * smooth(0.55, 0.88, h3) * angular * peak_attenuation
        * (0.35 + 0.65 * sheen + 0.45 * oil)
        * (1.15 - 0.55 * (dpf / 100.0).clamp(0.0, 1.0))
}

type Row = [[f32; 4]; 2];

fn validate_row(s: Input, row: Row) -> Result<f64, String> {
    let [[h1, h2, h3, actual], [shifted, _, _, _]] = row;
    let hashes = [h1, h2, h3];
    if !hashes.iter().all(|x| (0.0..1.0).contains(x))
        || !actual.is_finite() || actual < 0.0 || !shifted.is_finite() || shifted < 0.0
    {
        return Err("Non-finite or out-of-range glint sample".into());
    }
    if actual != shifted {
        return Err("Subcell motion changed a fixed hashed facet".into());
    }
    let expected = predicted(s, hashes);
    if !expected.is_finite() || expected < 0.0 {
        return Err("Non-finite or negative conditioned reference".into());
    }
    let error = (f64::from(actual) - expected).abs();
    // The narrow near lobe is sensitive to f32 normalization and acos near 1.
    // These are comparison tolerances, not calibrated reflectance tolerances.
    if error > 1e-4 + expected.abs() * 0.002 {
        return Err(format!("Glint reference mismatch: actual={actual}, expected={expected}"));
    }
    if (s.cell[2] >= 0.32 || s.cell[3] == 0.0) && actual != 0.0 {
        return Err("Unresolved footprint or disabled macro weight still glints".into());
    }
    Ok(error)
}

fn run_gpu(device: &wgpu::Device, queue: &wgpu::Queue, inputs: &[Input]) -> Result<Vec<Row>, String> {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("filament glint production probe"),
        source: wgpu::ShaderSource::Wgsl(format!(
            "{}\n{}", reachin_gpu::STOCKING_WGSL, PROBE
        ).into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("glint_sweep"),
        compilation_options: Default::default(),
        cache: None,
    });
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(inputs),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = (inputs.len() * std::mem::size_of::<Row>()) as u64;
    let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor {
        label: None, size, usage, mapped_at_creation: false,
    });
    let output = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 4, resource: input.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: output.as_entire_binding() },
        ],
    });
    let mut first = Vec::<Row>::new();
    for repeat in 0..2 {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups((inputs.len() as u32).div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
        queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        device.poll(wgpu::PollType::Wait {
            submission_index: None, timeout: Some(Duration::from_secs(60)),
        }).map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(5)).map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let map = slice.get_mapped_range().map_err(|e| e.to_string())?;
        let rows: &[Row] = bytemuck::cast_slice(&map);
        if repeat == 0 {
            first.extend_from_slice(rows);
        } else if rows != first.as_slice() {
            return Err("Fixed material-point repeat differs across dispatches".into());
        }
        drop(map);
        read.unmap();
    }
    Ok(first)
}

/// Backend-invariant checks make the conditioned oracle detect a broken hash
/// distribution without demanding bit-identical nonzero hashes across drivers.
fn validate_hashes(hashes: &[[f32; 3]]) -> Result<(), String> {
    if hashes.len() != CELLS || hashes[0] != [0.0; 3]
        || !hashes.iter().flatten().all(|x| (0.0..1.0).contains(x))
    {
        return Err("Invalid origin or range of facet hashes".into());
    }
    let distinct: HashSet<_> = hashes.iter().map(|h| h.map(|x| {
        if x == 0.0 { 0 } else { x.to_bits() }
    })).collect();
    if distinct.len() < CELLS / 2 {
        return Err("Collapsed facet hash distribution".into());
    }
    if !hashes.iter().any(|h| h[2] <= 0.55) || !hashes.iter().any(|h| h[2] > 0.55) {
        return Err("Spark gate does not distinguish suppressed and active cells".into());
    }
    Ok(())
}

fn summarize(inputs: &[Input], rows: &[Row]) -> Result<(serde_json::Value, f64), String> {
    if inputs.len() != BANDS.len() * CELLS * ANGLES || rows.len() != inputs.len() {
        return Err("Wrong sweep size".into());
    }
    let mut worst_error = 0.0_f64;
    let mut reports = Vec::new();
    let mut previous_hashes: Option<Vec<[f32; 3]>> = None;
    for (i, band) in BANDS.iter().enumerate() {
        let base = i * CELLS * ANGLES;
        let curves = &rows[base..base + CELLS * ANGLES];
        let hashes: Vec<_> = curves.as_chunks::<ANGLES>().0.iter()
            .map(|curve| [curve[0][0][0], curve[0][0][1], curve[0][0][2]]).collect();
        validate_hashes(&hashes)?;
        if let Some(previous) = &previous_hashes && previous != &hashes {
            return Err("Fixed cells changed orientation with footprint".into());
        }
        previous_hashes = Some(hashes.clone());
        let mut peak = 0.0_f32;
        let mut sum = 0.0_f64;
        let mut max_angle_step = 0.0_f32;
        let mut max_boundary_delta = 0.0_f32;
        let mut max_adjacent_active_delta = 0.0_f32;
        let mut nonzero = 0;
        for (cell, curve) in curves.as_chunks::<ANGLES>().0.iter().enumerate() {
            for (j, row) in curve.iter().enumerate() {
                if [row[0][0], row[0][1], row[0][2]] != hashes[cell] {
                    return Err("Fixed cell hash changed with view angle".into());
                }
                let error = validate_row(inputs[base + cell * ANGLES + j], *row)?;
                worst_error = worst_error.max(error);
                let actual = row[0][3];
                peak = peak.max(actual);
                sum += f64::from(actual);
                nonzero += usize::from(actual > 0.0);
                if j > 0 {
                    max_angle_step = max_angle_step.max((actual - curve[j - 1][0][3]).abs());
                }
            }
            // Adjacent spatial facets at a fixed camera angle; a separate
            // statistic from material-point temporal movement.
            for next in [cell + 1, cell + 4] {
                if next >= CELLS || (next == cell + 1 && cell % 4 == 3) {
                    continue;
                }
                max_boundary_delta = max_boundary_delta.max(
                    (curve[ANGLES / 2][0][3] - curves[next * ANGLES + ANGLES / 2][0][3]).abs()
                );
                if hashes[cell][2] > 0.55 && hashes[next][2] > 0.55 {
                    for j in 0..ANGLES {
                        max_adjacent_active_delta = max_adjacent_active_delta.max(
                            (curve[j][0][3] - curves[next * ANGLES + j][0][3]).abs()
                        );
                    }
                }
            }
        }
        if i < 2 && (peak == 0.0 || max_angle_step == 0.0 || max_adjacent_active_delta == 0.0) {
            return Err("Active glint band has no angular or adjacent active-cell response".into());
        }
        reports.push(json!({
            "band": band.name,
            "footprint": band.footprint,
            "macro_weight": band.macro_weight,
            "samples": curves.len(),
            "nonzero_samples": nonzero,
            "peak": peak,
            "mean": sum / curves.len() as f64,
            "max_one_degree_step": max_angle_step,
            "max_adjacent_cell_delta_at_zero_deg": max_boundary_delta,
            "max_adjacent_active_cell_delta_over_sweep": max_adjacent_active_delta,
        }));
    }
    Ok((json!(reports), worst_error))
}

fn entry() -> Result<(), String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = match pollster::block_on(instance.request_adapter(&Default::default())) {
        Ok(adapter) => adapter,
        Err(err) => {
            if env::var_os("REACHIN_REQUIRE_GLINT_ADAPTER").is_some()
                || env::var_os("REACHIN_REQUIRE_GLINT_HARDWARE").is_some()
            {
                return Err(format!("Required glint adapter unavailable: {err}"));
            }
            println!("GLINT_PROBE {}", json!({"status": "skipped_no_adapter", "bands": null}));
            return Ok(());
        }
    };
    let info = adapter.get_info();
    let hardware = matches!(info.device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu);
    if env::var_os("REACHIN_REQUIRE_GLINT_HARDWARE").is_some() && !hardware {
        return Err(format!("Physical GPU required; selected {}", info.name));
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
        .map_err(|e| e.to_string())?;
    let input = inputs();
    let rows = run_gpu(&device, &queue, &input)?;
    let (bands, worst_error) = summarize(&input, &rows)?;
    println!("GLINT_PROBE {}", json!({
        "status": "verified_synthetic_coupon",
        "physical_calibration": false,
        "adapter": info.name,
        "backend": format!("{:?}", info.backend),
        "device_type": format!("{:?}", info.device_type),
        "hardware": hardware,
        "cells": CELLS,
        "view_angle_range_deg": [-75,75],
        "view_angle_step_deg": 1,
        "light_angle_deg": 30,
        "same_cell_and_repeat_max_delta": 0.0,
        "max_conditioned_cpu_gpu_abs_error": worst_error,
        "bands": bands,
    }));
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = entry() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_aligned_facet_and_far_envelope() {
        let mut s = inputs()[45]; // view -30 deg, symmetric to the light
        let hashes = [0.5, 0.5, 0.9]; // facet aligned to normal, spark=1
        let [oil, dpf, ..] = s.material.map(f64::from);
        let factor = (0.35 + 0.65 * f64::from(s.light[3]) + 0.45 * oil)
            * (1.15 - 0.55 * (dpf / 100.0).clamp(0.0, 1.0));
        let peak = factor * 0.065_f64.powi(2)
            / (0.065_f64.powi(2) + 0.55 * f64::from(s.cell[2]).powi(2));
        assert!((predicted(s, hashes) - peak).abs() < 1e-8);
        let [x, y, z] = ray(25.0);
        s.view = [x, y, z, 0.0];
        assert!(predicted(s, hashes) < peak * 0.01);
        s.cell[2] = 0.36;
        assert_eq!(predicted(s, hashes), 0.0);
        s.cell[2] = 0.02;
        s.cell[3] = 0.0;
        assert_eq!(predicted(s, hashes), 0.0);
    }

    #[test]
    fn cpu_rejects_wrong_glint_distant_leak_and_moving_facet() {
        let mut s = inputs()[45];
        let hashes = [0.5, 0.5, 0.9];
        let v = predicted(s, hashes) as f32;
        let row = [[hashes[0],hashes[1],hashes[2],v], [v,0.0,0.0,0.0]];
        assert!(validate_row(s, row).is_ok());
        let wrong = [[hashes[0],hashes[1],hashes[2],v + 0.05], [v+0.05,0.0,0.0,0.0]];
        assert!(validate_row(s, wrong).unwrap_err().contains("reference mismatch"));
        let mut shifted = row;
        shifted[1][0] += 0.001;
        assert!(validate_row(s, shifted).unwrap_err().contains("Subcell"));
        s.cell[2] = 0.36;
        let leak = [[hashes[0],hashes[1],hashes[2],1e-6], [1e-6,0.0,0.0,0.0]];
        assert!(validate_row(s, leak).unwrap_err().contains("still glints"));
    }

    #[test]
    fn cpu_rejects_collapsed_hashes_and_nonfinite_rows() {
        let mut collapsed = [[0.2, 0.3, 0.9]; CELLS];
        collapsed[0] = [0.0; 3];
        assert!(validate_hashes(&collapsed).unwrap_err().contains("Collapsed"));
        let mut no_spark = std::array::from_fn::<_, CELLS, _>(|i| [i as f32 / 32.0, 0.0, 0.0]);
        assert!(validate_hashes(&no_spark).unwrap_err().contains("Spark gate"));
        no_spark[3][0] = f32::NAN;
        assert!(validate_hashes(&no_spark).is_err());
        let mut s = inputs()[45];
        let hashes = [0.5, 0.5, 0.9];
        let value = predicted(s, hashes) as f32;
        let positive = [[hashes[0], hashes[1], hashes[2], value], [value, 0.0, 0.0, 0.0]];
        let mut invalid = positive;
        invalid[0][3] = f32::NAN;
        assert!(validate_row(s, invalid).is_err());
        s.material[0] = f32::NAN;
        assert!(validate_row(s, positive).unwrap_err().contains("conditioned reference"));
    }

    #[test]
    fn production_glint_sweep() {
        entry().unwrap();
    }
}
