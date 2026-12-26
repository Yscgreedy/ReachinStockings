//! Reproducible #50 posterior-knee data, without changing the #24 solver or exports.
use std::{env, fs, path::Path};

use glam::{Vec2, Vec3};
use reachin_body::BodySource;
use reachin_core::{
    GarmentClass, Recipe, SCHEMA_VERSION,
    dynamics::DynamicRegion,
    strain::{Reference, Strain},
};
use reachin_geometry::{
    GeneratedMesh, dynamics::LocalDynamicSolver, generate_stocking_assets_for_body,
    strain::triangle, style_topology::inspect_style_topology,
};
use serde_json::{Value, json};

const DT_SEC: f32 = 1.0 / 60.0;
const FLEX_FRAMES: u32 = 54; // 0.90 s in the #24 hold phase, as in flex_peak.
const FORMAT: &str = "reachin.wrinkle-drive-v1";

fn run(raw: &str) -> Result<Value, String> {
    let authored: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let recipe = Recipe::from_json(raw).map_err(|e| e.to_string())?;
    if recipe.schema_version != SCHEMA_VERSION || recipe.garment_class != GarmentClass::Stocking {
        return Err("Only current-schema stocking recipes are supported".into());
    }
    if !recipe.uses_bundled_cc0() || !recipe.accessories.is_empty() {
        return Err("The knee demonstration requires a bundled CC0 mannequin and no accessories".into());
    }
    // Recipe::from_json migrates old files to a nominal default. This diagnostic
    // must not present that implicit default as an authored strain reference.
    let reference = authored
        .get("industrial")
        .and_then(|value| value.as_object())
        .and_then(|_| Reference::from_recipe(&recipe));
    let Some(reference) = reference else {
        return Ok(json!({
            "format": FORMAT,
            "status": "reference_unavailable",
            "reference": null,
            "geometry": null,
            "faces": null
        }));
    };

    let mut config = recipe.industrial.dynamics.unwrap_or_default();
    config.enabled = true;
    config.region = DynamicRegion::Knee;
    config.validate()?;

    let source = BodySource::from_recipe(&recipe)?;
    let body = source.load()?;
    let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
    let original = &assets.lod0;
    if original.indices.is_empty() {
        return Err("No LOD0 stocking triangles".into());
    }
    let mut solver = LocalDynamicSolver::new(&assets, body.skeleton(), &recipe, config);
    if solver.active_free_vertices() == 0 {
        return Err("This recipe has no movable knee vertices".into());
    }
    let mut straight = original.clone();
    solver.write_kinematic_mesh(&mut straight);
    let straight_body = solver.posed_body_mesh();
    for _ in 0..FLEX_FRAMES {
        solver.step(DT_SEC);
    }
    let mut bend_kin = original.clone();
    solver.write_kinematic_mesh(&mut bend_kin);
    let mut bend_solved = original.clone();
    let free = solver
        .write_posed_mesh(&mut bend_solved)
        .into_iter()
        .map(|reported| reported >= 0.)
        .collect::<Vec<_>>();
    let bend_body = solver.posed_body_mesh();
    if free.len() != original.vertex_count() {
        return Err("Solver vertex map changed".into());
    }

    for mesh in [&straight, &bend_kin, &bend_solved] {
        validate_mesh(mesh)?;
        if mesh.indices != original.indices
            || mesh.vertex_count() != original.vertex_count()
            || !mesh
                .vertices
                .iter()
                .zip(&original.vertices)
                .all(|(a, b)| a.uv == b.uv && a.s_param == b.s_param)
        {
            return Err("A posed mesh changed topology, UV or trim coordinates".into());
        }
    }
    for mesh in [&straight_body, &bend_body] {
        validate_mesh(mesh)?;
    }
    if straight_body.indices != bend_body.indices
        || straight_body.vertex_count() != bend_body.vertex_count()
    {
        return Err("Posed body topology changed".into());
    }

    let [lo, hi] = config.region.free_s_bounds();
    let midpoint = (lo + hi) * 0.5;
    let meshes = [&straight, &bend_kin, &bend_solved];
    let mut valid = 0;
    let mut shortened = 0;
    let mut compressed = 0;
    let faces = original
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| {
            let ids = tri.map(|i| i as usize);
            let verts = ids.map(|i| original.vertices[i]);
            // Same periodic rear-side criterion as the #24 diagnostic. Requiring
            // all three corners makes this a small interior patch, not a motion gradient.
            let in_patch = ids.iter().all(|&i| free[i])
                && verts.iter().all(|v| {
                    (v.uv[0] * std::f32::consts::TAU).cos() < -0.25
                        && (v.s_param - midpoint).abs() < 0.12
                });
            if !in_patch {
                return json!({"status": "outside_patch", "strain": null});
            }
            let chart = verts.map(|v| Vec2::from_array(v.uv));
            let [Some(a), Some(b), Some(c)] =
                meshes.map(|mesh| triangle(ids.map(|i| Vec3::from_array(mesh.vertices[i].position)), chart, reference))
            else {
                return json!({"status": "degenerate_or_undefined_strain", "strain": null});
            };
            let ([pose_shortening, below_relaxed], [solved_shortening, solved_below_relaxed]) =
                (axial_drives(a, b), axial_drives(a, c));
            valid += 1;
            shortened += usize::from(pose_shortening > 0.001);
            compressed += usize::from(below_relaxed > 0.001);
            json!({
                "status": "valid",
                "strain": [components(a), components(b), components(c)],
                "axial_pose_shortening": [pose_shortening, solved_shortening],
                "axial_compression_below_relaxed": [below_relaxed, solved_below_relaxed]
            })
        })
        .collect::<Vec<_>>();

    if valid == 0 {
        return Err("No valid posterior knee faces in the movable interior patch".into());
    }
    let static_trim_match = meshes.map(|mesh| {
        inspect_style_topology(mesh, &recipe.silhouette).matches_style()
    });

    Ok(json!({
        "format": FORMAT,
        "status": "available",
        "mannequin": source.manifest_id(),
        "coordinate_system": "right_handed_y_up_metres",
        "uv_convention": "lower_left_keep_unwrapped_u",
        "reference": {
            "source": recipe.industrial.fabric_source,
            "metres_per_uv": reference.metres,
            "wales_courses_per_uv": reference.frequency,
            "measured_wrinkle_calibration": false
        },
        "solver": {
            "config": config,
            "dt_seconds": DT_SEC,
            "bend_time_seconds": solver.time_sec(),
            "knee_bend": solver.current_pose().knee_bend,
            "free_welded_nodes": solver.active_free_vertices()
        },
        "pose_order": ["straight", "bent_kinematic", "bent_solved"],
        "strain_order": ["hoop_stretch", "axial_stretch", "normalized_shear", "area_ratio"],
        "cut_bounds_s": recipe.silhouette.coverage_bounds(),
        "patch_criterion": {"midpoint_s": midpoint, "half_span_s": 0.12f32, "posterior_cos_max": -0.25f32},
        "style_trim_match_by_pose": static_trim_match,
        "valid_patch_faces": valid,
        "kinematic_faces_shorter_than_straight_by_gt_0_001": shortened,
        "kinematic_faces_below_relaxed_by_gt_0_001": compressed,
        "geometry": {
            "triangles": original.indices.as_chunks::<3>().0,
            "uv": original.vertices.iter().map(|v| v.uv).collect::<Vec<_>>(),
            "s": original.vertices.iter().map(|v| v.s_param).collect::<Vec<_>>(),
            "free_vertex": free,
            "positions_by_pose_m": meshes.map(positions),
            "body_triangles": straight_body.indices.as_chunks::<3>().0,
            "body_positions_straight_m": positions(&straight_body),
            "body_positions_bent_m": positions(&bend_body)
        },
        "faces": faces
    }))
}

fn positions(mesh: &GeneratedMesh) -> Vec<[f32; 3]> {
    mesh.vertices.iter().map(|v| v.position).collect()
}

fn components(s: Strain) -> [f32; 4] {
    [s.hoop, s.axial, s.shear, s.area]
}

/// Positive axial shortening against the worn straight pose and separately
/// against authored relaxed length. A shorter bent face can still be in tension.
fn axial_drives(straight: Strain, posed: Strain) -> [f32; 2] {
    [
        (1. - posed.axial / straight.axial).max(0.),
        (1. - posed.axial).max(0.),
    ]
}

fn validate_mesh(mesh: &GeneratedMesh) -> Result<(), String> {
    if mesh.indices.is_empty()
        || !mesh.indices.as_chunks::<3>().1.is_empty()
        || mesh.indices.iter().any(|&i| i as usize >= mesh.vertex_count())
        || mesh.vertices.iter().any(|v| {
            !v.position.iter().chain(&v.uv).chain([&v.s_param]).all(|v| v.is_finite())
        })
    {
        return Err(format!("Invalid output mesh: {}", mesh.name));
    }
    Ok(())
}

fn entry() -> Result<(), String> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [recipe, directory] = args.as_slice() else {
        return Err("Usage: wrinkle_drive <recipe.rsk.json> <new-output-directory>".into());
    };
    let raw = fs::read_to_string(recipe).map_err(|e| format!("Read recipe: {e}"))?;
    let report = run(&raw)?;
    let dir = Path::new(directory);
    fs::create_dir(dir).map_err(|e| format!("Create new output directory: {e}"))?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join("wrinkle-drive-v1.json"))
        .map_err(|e| format!("Create report: {e}"))?;
    serde_json::to_writer(file, &report).map_err(|e| format!("Write report: {e}"))?;
    println!(
        "WRINKLE_DRIVE_V1 status={} faces={} shorter={} below_relaxed={}",
        report["status"],
        report["valid_patch_faces"],
        report["kinematic_faces_shorter_than_straight_by_gt_0_001"],
        report["kinematic_faces_below_relaxed_by_gt_0_001"]
    );
    Ok(())
}

fn main() {
    if let Err(error) = entry() {
        eprintln!("{error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortening_is_not_necessarily_compression_below_relaxed() {
        let strain = |axial| Strain { axial, ..Strain::default() };
        let [shorter, compressed] = axial_drives(strain(1.4), strain(1.1));
        assert!((shorter - 3. / 14.).abs() < 1e-6);
        assert_eq!(compressed, 0.);
        let [shorter, compressed] = axial_drives(strain(1.4), strain(0.9));
        assert!(shorter > compressed);
        assert!((compressed - 0.1).abs() < 1e-6);
    }

    #[test]
    fn legacy_reference_defaults_are_not_reported_as_authored() {
        let mut value: Value = serde_json::from_str(include_str!(
            "../../../validation/asset-v1/black.rsk.json"
        ))
        .unwrap();
        value.as_object_mut().unwrap().remove("industrial");
        let result = run(&value.to_string()).unwrap();
        assert_eq!(result["status"], "reference_unavailable");
        for key in ["reference", "geometry", "faces"] {
            assert!(result[key].is_null(), "{key}");
        }
    }
}
