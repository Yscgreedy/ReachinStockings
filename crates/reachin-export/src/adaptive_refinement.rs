//! CPU-only adaptive refinement benchmark runner and artifact writer for Issue #113.

use std::{fs, path::Path};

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
    pub comparison_report_path: std::path::PathBuf,
    pub error_map_path: std::path::PathBuf,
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

/// Build the stocking & body meshes for `recipe`, compute the adaptive error map
/// and fixed-budget comparison report, and write `comparison_report.json` and
/// `error_map.json` to a fresh directory `out_dir`.
pub fn run_adaptive_refinement_benchmark(
    recipe: &Recipe,
    request: &AdaptiveBenchmarkRequest,
    out_dir: &Path,
) -> Result<AdaptiveBenchmarkOutput, String> {
    if out_dir.exists() {
        return Err(format!(
            "Output directory '{}' already exists; pass a new directory to --out",
            out_dir.display()
        ));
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
    let (_plan, error_map, budget_report) =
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

    fs::create_dir_all(out_dir)
        .map_err(|e| format!("Failed to create output dir '{}': {e}", out_dir.display()))?;

    let comparison_report_path = out_dir.join("comparison_report.json");
    let comparison_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("Failed to serialize comparison report: {e}"))?;
    fs::write(&comparison_report_path, comparison_json).map_err(|e| {
        format!(
            "Failed to write '{}': {e}",
            comparison_report_path.display()
        )
    })?;

    let error_map_path = out_dir.join("error_map.json");
    let error_map_json = serde_json::to_string_pretty(&error_map)
        .map_err(|e| format!("Failed to serialize error map: {e}"))?;
    fs::write(&error_map_path, error_map_json)
        .map_err(|e| format!("Failed to write '{}': {e}", error_map_path.display()))?;

    Ok(AdaptiveBenchmarkOutput {
        report,
        error_map,
        budget_report,
        comparison_report_path,
        error_map_path,
    })
}
