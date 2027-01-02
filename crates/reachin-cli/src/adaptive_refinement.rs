use std::{fs, path::PathBuf};

use reachin_core::{
    Recipe,
    adaptive_refinement::{AdaptiveMetricWeights, MAX_ADAPTIVE_SUBDIVISION_LEVEL},
    find_preset,
};
use reachin_export::adaptive_refinement::{
    AdaptiveBenchmarkRequest, AdaptiveBudgetSpec, run_adaptive_refinement_benchmark,
    run_adaptive_refinement_with_linear_objs,
};

use crate::{ExportOverrides, parse_body_axes, parse_body_units};

const DEFAULT_PRESET: &str = "sheer_20d_black";

fn parse_budget(val: &str) -> Result<AdaptiveBudgetSpec, String> {
    match val {
        "4x" => Ok(AdaptiveBudgetSpec::Multiplier(4)),
        "16x" => Ok(AdaptiveBudgetSpec::Multiplier(16)),
        other => {
            let count = other.parse::<u32>().map_err(|_| {
                format!("Invalid --budget value '{other}' (expected '4x', '16x', or a positive integer)")
            })?;
            if count == 0 {
                return Err("--budget triangle count must be > 0".into());
            }
            Ok(AdaptiveBudgetSpec::Triangles(count))
        }
    }
}

fn parse_max_level(val: &str) -> Result<u8, String> {
    let level = val.parse::<u8>().map_err(|_| {
        format!("Invalid --max-level value '{val}' (expected 1..={MAX_ADAPTIVE_SUBDIVISION_LEVEL})")
    })?;
    if level == 0 || level > MAX_ADAPTIVE_SUBDIVISION_LEVEL {
        return Err(format!(
            "Invalid --max-level value '{level}' (expected 1..={MAX_ADAPTIVE_SUBDIVISION_LEVEL})"
        ));
    }
    Ok(level)
}

fn parse_weight(flag: &str, val: &str) -> Result<f32, String> {
    let parsed = val
        .parse::<f32>()
        .map_err(|_| format!("Invalid {flag} value '{val}' (expected finite number >= 0.0)"))?;
    if !parsed.is_finite() || parsed < 0.0 {
        return Err(format!(
            "Invalid {flag} value '{val}' (must be finite and >= 0.0)"
        ));
    }
    Ok(parsed)
}

fn take_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("Missing value for {flag}"))
}

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let mut out_dir: Option<PathBuf> = None;
    let mut preset_id: Option<String> = None;
    let mut recipe_path: Option<PathBuf> = None;
    let mut budget = AdaptiveBudgetSpec::Multiplier(4);
    let mut max_level: u8 = 2;
    let mut curvature_weight: Option<f32> = None;
    let mut contact_weight: Option<f32> = None;
    let mut strain_weight: Option<f32> = None;
    let mut geometry_only = false;
    let mut contact_reconstruct = false;
    let mut write_linear_objs = false;
    let mut body_overrides = ExportOverrides::default();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--out" => {
                if out_dir.is_some() {
                    return Err("Duplicate --out flag".into());
                }
                out_dir = Some(PathBuf::from(take_value(args, &mut i, flag)?));
            }
            "--preset" => {
                if preset_id.is_some() {
                    return Err("Duplicate --preset flag".into());
                }
                preset_id = Some(take_value(args, &mut i, flag)?.to_owned());
            }
            "--recipe" => {
                if recipe_path.is_some() {
                    return Err("Duplicate --recipe flag".into());
                }
                recipe_path = Some(PathBuf::from(take_value(args, &mut i, flag)?));
            }
            "--budget" => {
                budget = parse_budget(take_value(args, &mut i, flag)?)?;
            }
            "--max-level" => {
                max_level = parse_max_level(take_value(args, &mut i, flag)?)?;
            }
            "--curvature-weight" => {
                curvature_weight = Some(parse_weight(flag, take_value(args, &mut i, flag)?)?);
            }
            "--contact-weight" => {
                contact_weight = Some(parse_weight(flag, take_value(args, &mut i, flag)?)?);
            }
            "--strain-weight" => {
                strain_weight = Some(parse_weight(flag, take_value(args, &mut i, flag)?)?);
            }
            "--geometry-only" => {
                geometry_only = true;
            }
            "--write-linear-objs" => {
                if write_linear_objs {
                    return Err("Duplicate --write-linear-objs flag".into());
                }
                write_linear_objs = true;
            }
            "--contact-reconstruct" => {
                contact_reconstruct = true;
            }
            "--body" => {
                body_overrides.body = Some(take_value(args, &mut i, flag)?.to_owned());
            }
            "--body-axes" => {
                body_overrides.body_axes = Some(parse_body_axes(take_value(args, &mut i, flag)?)?);
            }
            "--body-units" => {
                body_overrides.body_units =
                    Some(parse_body_units(take_value(args, &mut i, flag)?)?);
            }
            other => {
                return Err(format!("Unknown flag '{other}' for adaptive-refinement"));
            }
        }
        i += 1;
    }

    let out_dir = out_dir.ok_or("Missing required --out <new-dir>")?;
    if preset_id.is_some() && recipe_path.is_some() {
        return Err("--preset and --recipe are mutually exclusive".into());
    }

    let mut recipe = if let Some(path) = recipe_path {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read recipe '{}': {e}", path.display()))?;
        Recipe::from_json(&raw)
            .map_err(|e| format!("Invalid recipe '{}': {e}", path.display()))?
    } else {
        let id = preset_id.as_deref().unwrap_or(DEFAULT_PRESET);
        if body_overrides.body.is_some() {
            body_overrides
                .new_recipe(Some(id))
                .ok_or_else(|| format!("Unknown preset '{id}'"))?
        } else {
            find_preset(id).ok_or_else(|| format!("Unknown preset '{id}'"))?
        }
    };
    body_overrides.apply(&mut recipe)?;

    let mut weights = if geometry_only {
        AdaptiveMetricWeights::geometry_only()
    } else {
        AdaptiveMetricWeights::default()
    };
    if let Some(w) = curvature_weight {
        weights.curvature = w;
    }
    if let Some(w) = contact_weight {
        weights.contact = w;
    }
    if let Some(w) = strain_weight {
        weights.strain = w;
    }
    if geometry_only && strain_weight.is_some_and(|w| w > 0.0) {
        return Err("--geometry-only cannot be combined with a positive --strain-weight".into());
    }
    weights.validate()?;

    let request = AdaptiveBenchmarkRequest {
        budget,
        max_level,
        weights,
        geometry_only,
        contact_reconstruct,
    };

    let output = if write_linear_objs {
        run_adaptive_refinement_with_linear_objs(&recipe, &request, &out_dir)?
    } else {
        run_adaptive_refinement_benchmark(&recipe, &request, &out_dir)?
    };

    println!(
        "coarse_triangles={} target_triangles={} uniform_level={} used_contact_input={} used_strain_input={} green_transition_faces={} level_face_counts={:?}",
        output.report.coarse_triangles,
        output.report.target_triangles,
        output.report.uniform_level,
        output.error_map.used_contact_input,
        output.error_map.used_strain_input,
        output.budget_report.green_transition_faces,
        output.budget_report.level_face_counts,
    );
    for v in &output.report.variants {
        println!(
            "variant={} tris={} gap_rms_mm={:.4} gap_p95_mm={:.4} normal_mean_deg={:.3} pen={} nonmanifold={} t_junctions={} total_ms={:.2}",
            v.name,
            v.triangles,
            v.gap_rms_mm,
            v.gap_p95_mm,
            v.normal_error_mean_deg,
            v.penetration_faces,
            v.nonmanifold_edges,
            v.t_junction_count,
            v.total_ms,
        );
    }
    println!(
        "wrote={} {}",
        output.comparison_report_path.display(),
        output.error_map_path.display()
    );
    if write_linear_objs {
        println!("linear_obj_receipt={}", out_dir.join("linear_obj_receipt.json").display());
    }
    Ok(())
}
