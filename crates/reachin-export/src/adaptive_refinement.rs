//! CPU-only adaptive refinement benchmark runner and artifact writer for Issue #113.

use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use glam::{Mat4, Vec3};
use reachin_body::{BodySource, pose::evaluate_pose};
use reachin_core::{
    PoseParams, PosePreset, Recipe,
    adaptive_refinement::{
        AdaptiveBudgetReport, AdaptiveMetricWeights, AdaptivePriorityMultipliers,
        AdaptiveRefinementConfig,
    },
    render_budget::{MAX_RENDER_TRIANGLES, RenderTriangleCount},
    strain::Reference,
};
use reachin_geometry::{
    GeneratedMesh,
    adaptive_subdivision::{
        AdaptiveErrorMap, AdaptiveSignalInputs, AdaptiveSubdivisionPlan,
        FixedBudgetComparisonReport, compare_fixed_budget,
    },
    generate_stocking_assets_with_provenance,
    render_subdivision::SubdivisionLimits,
};

mod linear_obj;

/// Requested target triangle budget for adaptive refinement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdaptiveBudgetSpec {
    /// Multiply coarse LOD0 triangle count by `factor` (e.g. `4` for `4x`, `16` for `16x`).
    Multiplier(u32),
    /// Exact target triangle count cap.
    Triangles(u32),
}

impl AdaptiveBudgetSpec {
    pub fn resolve(self, coarse_triangles: usize) -> Result<RenderTriangleCount, String> {
        let raw = match self {
            Self::Multiplier(factor) => coarse_triangles
                .checked_mul(factor as usize)
                .ok_or_else(|| format!("budget multiplier {factor}x overflows usize"))?,
            Self::Triangles(count) => count as usize,
        };
        if raw > MAX_RENDER_TRIANGLES {
            return Err(format!(
                "target triangle budget {raw} exceeds maximum {MAX_RENDER_TRIANGLES}"
            ));
        }
        let target_u32 = u32::try_from(raw)
            .map_err(|_| format!("target triangle budget {raw} does not fit in u32"))?;
        RenderTriangleCount::try_from(target_u32).map_err(|e| e.to_string())
    }
}

/// Request parameters for [`run_adaptive_refinement_benchmark`].
#[derive(Clone, Copy, Debug)]
pub struct AdaptiveBenchmarkRequest {
    pub budget: AdaptiveBudgetSpec,
    pub max_level: u8,
    pub weights: AdaptiveMetricWeights,
    pub geometry_only: bool,
    pub contact_reconstruct: bool,
}

/// Completed benchmark artifacts returned after writing JSON reports to disk.
#[derive(Debug, Clone)]
pub struct AdaptiveBenchmarkOutput {
    pub report: FixedBudgetComparisonReport,
    pub error_map: AdaptiveErrorMap,
    pub budget_report: AdaptiveBudgetReport,
    pub comparison_report_path: PathBuf,
    pub error_map_path: PathBuf,
}

fn skin_mesh(
    source: &GeneratedMesh,
    skeleton: &reachin_body::Skeleton,
    pose: &PoseParams,
) -> GeneratedMesh {
    let pal = evaluate_pose(skeleton, pose, 0.0);
    let mats: Vec<Mat4> = pal
        .matrices
        .iter()
        .map(Mat4::from_cols_array_2d)
        .collect();
    let mut posed = source.clone();
    for v in &mut posed.vertices {
        let p = Vec3::from_array(v.position);
        let mut out = Vec3::ZERO;
        let mut wsum = 0.0_f32;
        for i in 0..4 {
            let w = v.weights[i];
            if w > 0.0 {
                let j = v.joints[i] as usize;
                if let Some(m) = mats.get(j) {
                    out += m.transform_point3(p) * w;
                    wsum += w;
                }
            }
        }
        if wsum > 1e-6 {
            v.position = (out / wsum).to_array();
        }
    }
    posed
}

fn output_already_exists(out_dir: &Path) -> String {
    format!(
        "Output path '{}' already exists; pass a new directory to --out",
        out_dir.display()
    )
}

fn write_reports(
    out_dir: &Path,
    comparison_json: &str,
    error_map_json: &str,
    extra_artifacts: &[(&str, String)],
) -> Result<(PathBuf, PathBuf), String> {
    if let Some(parent) = out_dir.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| {
            format!("Failed to create output parent '{}': {e}", parent.display())
        })?;
    }
    fs::create_dir(out_dir).map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            output_already_exists(out_dir)
        } else {
            format!("Failed to reserve output dir '{}': {e}", out_dir.display())
        }
    })?;

    let comparison_path = out_dir.join("comparison_report.json");
    let error_map_path = out_dir.join("error_map.json");
    let mut created = Vec::with_capacity(2 + extra_artifacts.len());
    let write_result = (|| {
        let reports = [
            ("error_map.json", error_map_json),
            ("comparison_report.json", comparison_json),
        ];
        for (name, contents) in reports.into_iter().chain(
            extra_artifacts.iter().map(|(name, text)| (*name, text.as_str())),
        ) {
            let path = out_dir.join(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            created.push(path);
            file.write_all(contents.as_bytes())?;
        }
        Ok::<_, std::io::Error>(())
    })();
    if let Err(err) = write_result {
        let mut cleanup_failed = false;
        for path in created.into_iter().rev() {
            cleanup_failed |= fs::remove_file(path).is_err();
        }
        cleanup_failed |= fs::remove_dir(out_dir).is_err();
        let cleanup_note = if cleanup_failed {
            "; partial output may remain"
        } else {
            ""
        };
        return Err(format!(
            "Failed to write reports in '{}': {err}{cleanup_note}",
            out_dir.display()
        ));
    }
    Ok((comparison_path, error_map_path))
}

/// Build the stocking & body meshes for `recipe`, compute the adaptive error map
/// and fixed-budget comparison report, and write `comparison_report.json` and
/// `error_map.json` to a fresh directory `out_dir`.
pub fn run_adaptive_refinement_benchmark(
    recipe: &Recipe,
    request: &AdaptiveBenchmarkRequest,
    out_dir: &Path,
) -> Result<AdaptiveBenchmarkOutput, String> {
    run_benchmark(recipe, request, out_dir, false)
}

/// Opt-in static, audited linear LOD0 OBJ witnesses of the actual comparison.
pub fn run_adaptive_refinement_with_linear_objs(
    recipe: &Recipe,
    request: &AdaptiveBenchmarkRequest,
    out_dir: &Path,
) -> Result<AdaptiveBenchmarkOutput, String> {
    linear_obj::validate_request(recipe, request)?;
    run_benchmark(recipe, request, out_dir, true)
}

fn run_benchmark(
    recipe: &Recipe,
    request: &AdaptiveBenchmarkRequest,
    out_dir: &Path,
    write_linear_objs: bool,
) -> Result<AdaptiveBenchmarkOutput, String> {
    match fs::symlink_metadata(out_dir) {
        Ok(_) => return Err(output_already_exists(out_dir)),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Failed to inspect --out '{}': {e}", out_dir.display())),
    }

    let mut weights = request.weights;
    weights.validate()?;
    if request.geometry_only {
        weights.strain = 0.0;
    }

    let body = BodySource::from_recipe(recipe)?.load()?;
    let skeleton = body.skeleton();
    let (assets, provenance) = generate_stocking_assets_with_provenance(recipe, body.as_ref());
    if assets.lod0.indices.is_empty() {
        return Err("No garment triangles generated for adaptive refinement".into());
    }

    let coarse_triangles = assets.lod0.tri_count();
    let target_triangles = request.budget.resolve(coarse_triangles)?;
    let config = AdaptiveRefinementConfig {
        target_triangles,
        max_level: request.max_level,
        weights,
        zone_multipliers: AdaptivePriorityMultipliers::default(),
        contact_reconstruct: request.contact_reconstruct,
    };
    config.validate(coarse_triangles)?;

    let rep_poses = [
        PoseParams {
            preset: PosePreset::Squat,
            ..recipe.pose.clone()
        },
        PoseParams {
            preset: PosePreset::HighHeel,
            ..recipe.pose.clone()
        },
    ];
    let posed_owned: Vec<GeneratedMesh> = if request.geometry_only {
        Vec::new()
    } else {
        rep_poses
            .iter()
            .map(|pose| skin_mesh(&assets.lod0, skeleton, pose))
            .collect()
    };
    let posed_refs: Vec<&GeneratedMesh> = posed_owned.iter().collect();
    let strain_reference = if request.geometry_only {
        None
    } else {
        Reference::from_recipe(recipe)
    };
    let toe_cap_faces = Some(provenance.lod0_toe_cap_faces.as_slice());

    let limits = SubdivisionLimits::default();
    let inputs = AdaptiveSignalInputs {
        body_collider: Some(&assets.body_preview),
        contact_gap_m: None,
        representative_posed_meshes: &posed_refs,
        external_face_strain: None,
        strain_reference,
        silhouette: &recipe.silhouette,
        toe_cap_faces,
    };
    let (plan, error_map, budget_report) =
        AdaptiveSubdivisionPlan::build(&assets.lod0, &config, &inputs, limits)?;

    let cross_frame = if request.geometry_only {
        None
    } else {
        Some((skeleton, rep_poses.as_slice()))
    };
    let report = compare_fixed_budget(
        &assets.lod0,
        &assets.body_preview,
        &config,
        &posed_refs,
        strain_reference,
        &recipe.silhouette,
        toe_cap_faces,
        cross_frame,
        limits,
    )?;

    let comparison_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("Failed to serialize comparison report: {e}"))?;
    let error_map_json = serde_json::to_string_pretty(&error_map)
        .map_err(|e| format!("Failed to serialize error map: {e}"))?;
    let extra_artifacts = if write_linear_objs {
        linear_obj::build(linear_obj::WitnessInputs {
            source: &assets.lod0,
            plan: &plan,
            report: &report,
            recipe,
            comparison_json: &comparison_json,
            error_map_json: &error_map_json,
            limits,
        })?
    } else {
        Vec::new()
    };
    let (comparison_report_path, error_map_path) =
        write_reports(out_dir, &comparison_json, &error_map_json, &extra_artifacts)?;

    Ok(AdaptiveBenchmarkOutput {
        report,
        error_map,
        budget_report,
        comparison_report_path,
        error_map_path,
    })
}
