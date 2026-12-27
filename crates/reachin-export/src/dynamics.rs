//! Export reproducible #24 dynamic knee/ankle experiment artifacts:
//! keyframe OBJs, marker slip CSV, and quantitative JSON report.

use std::fmt::Write;
use std::fs;
use std::path::Path;

use reachin_core::{
    Recipe,
    dynamics::{DynamicExperimentReport, DynamicRegion},
};
use reachin_geometry::dynamics::run_experiment_suite;

use crate::obj::build_obj;

/// Run the local dynamic experiment suite and write keyframe OBJs, `markers.csv`, and `report.json`.
pub fn export_dynamic_experiment(
    recipe: &Recipe,
    preset_label: &str,
    region: DynamicRegion,
    dt_sec: f32,
    run_ablation: bool,
    out_dir: &Path,
) -> Result<DynamicExperimentReport, String> {
    if !dt_sec.is_finite() || !(1.0 / 960.0..=1.0 / 15.0).contains(&dt_sec) {
        return Err("dt must be finite and within [1/960, 1/15] seconds".into());
    }
    let body = reachin_body::BodySource::from_recipe(recipe)?.load()?;
    let skeleton = body.skeleton().clone();
    let assets = reachin_geometry::generate_stocking_assets_for_body(recipe, body.as_ref());
    if assets.lod0.indices.is_empty() {
        return Err("No garment triangles generated for dynamic experiment".into());
    }

    let (report, primary) = run_experiment_suite(
        &assets,
        &skeleton,
        recipe,
        preset_label,
        region,
        dt_sec,
        run_ablation,
    )?;

    let kf_dir = out_dir.join("keyframes");
    fs::create_dir_all(&kf_dir).map_err(|e| format!("create keyframes dir failed: {e}"))?;

    for (label, mesh) in &primary.keyframes_stocking {
        let path = kf_dir.join(format!("{label}_stocking.obj"));
        fs::write(&path, build_obj(mesh).text)
            .map_err(|e| format!("write {} failed: {e}", path.display()))?;
    }
    fs::write(
        kf_dir.join("flex_peak_body.obj"),
        build_obj(&primary.flex_peak_body).text,
    )
    .map_err(|e| format!("write flex_peak_body.obj failed: {e}"))?;
    fs::write(
        kf_dir.join("flex_peak_kinematic_stocking.obj"),
        build_obj(&primary.flex_peak_kinematic).text,
    )
    .map_err(|e| format!("write flex_peak_kinematic_stocking.obj failed: {e}"))?;

    let mut csv = String::from(
        "time_sec,phase,marker,slip_mm,normal_lift_mm,fabric_x,fabric_y,fabric_z,skin_x,skin_y,skin_z\n",
    );
    for m in &primary.markers {
        let _ = writeln!(
            csv,
            "{:.6},{},{},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6}",
            m.time_sec,
            m.phase.label(),
            m.name,
            m.slip_mm,
            m.normal_lift_mm,
            m.fabric_pos[0],
            m.fabric_pos[1],
            m.fabric_pos[2],
            m.skin_ref_pos[0],
            m.skin_ref_pos[1],
            m.skin_ref_pos[2],
        );
    }
    fs::write(out_dir.join("markers.csv"), csv)
        .map_err(|e| format!("write markers.csv failed: {e}"))?;

    let json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("serialize dynamic report failed: {e}"))?;
    fs::write(out_dir.join("report.json"), json)
        .map_err(|e| format!("write report.json failed: {e}"))?;

    Ok(report)
}

/// Run the #114 decoupled physical-to-render dynamics audit and write `decoupled_report.json`.
pub fn export_decoupled_dynamics_report(
    recipe: &Recipe,
    preset_label: &str,
    dt_sec: f32,
    max_level: u8,
    out_dir: &Path,
) -> Result<reachin_core::dynamics::DecoupledDynamicsReport, String> {
    if max_level > 2 {
        return Err("max-level must be 0, 1, or 2".into());
    }
    let report = reachin_geometry::render_binding::run_decoupled_dynamics_audit(
        recipe,
        preset_label,
        dt_sec,
        max_level,
    )?;
    fs::create_dir_all(out_dir).map_err(|e| format!("create decoupled out dir failed: {e}"))?;
    let json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("serialize decoupled report failed: {e}"))?;
    fs::write(out_dir.join("decoupled_report.json"), json)
        .map_err(|e| format!("write decoupled_report.json failed: {e}"))?;
    Ok(report)
}
