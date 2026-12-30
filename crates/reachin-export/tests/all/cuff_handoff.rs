use reachin_body::BodySource;
use reachin_core::{BodyInputOrientation, BodyInputUnits, CutType, ExportFitBasis, ExternalBodyInput, Recipe};
use reachin_export::{StaticBody, generate_static_assets};
use reachin_geometry::{GarmentVertex, GeneratedMesh};
use serde_json::{Value, json};

#[path = "../../examples/cuff_handoff_report/mod.rs"]
mod cuff_handoff_report;
use cuff_handoff_report::{BodyKind, Pair, prepared_sources, report};

fn black() -> Recipe {
    Recipe::from_json(include_str!("../../../../validation/asset-v1/black.rsk.json")).unwrap()
}

fn fast_black() -> Recipe {
    let mut r = black();
    r.export.export_lods = false;
    r.export.optics_v1 = false;
    r.export.macro_resolution = 256;
    r.export.export_body_squish_morph = false;
    r
}

fn rows(value: &Value) -> &[Value] {
    value["vertices"].as_array().unwrap()
}

#[test]
fn frozen_fitted_cuff_and_neutral_counterpart_keep_their_own_sources() {
    let recipe = black();
    let mut preview = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    let mut neutral_recipe = recipe.clone();
    neutral_recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    let mut neutral = generate_static_assets(&neutral_recipe, StaticBody::Bundled).unwrap();
    let a = report(&recipe, &preview, BodyKind::Bundled, Pair::Opposite(&neutral)).unwrap();
    let b = report(&neutral_recipe, &neutral, BodyKind::Bundled, Pair::Opposite(&preview)).unwrap();
    assert_eq!(a["fit_basis"], "preview_shape");
    assert_eq!(b["fit_basis"], "target_neutral");
    assert_eq!(a["version"], 1);
    assert_eq!(a["coordinate_basis"]["pose"], "bind");
    assert_eq!(a["body"]["source"], "bundled");
    assert_eq!(a["body"]["bundled_mannequin"], json!(recipe.pose.mannequin));
    assert_eq!(a["body"]["source_alignment"]["space"], "embedded_source_positions");
    assert_eq!(a["contact"]["status"], "available");
    assert_eq!(a["endpoint_status"], "available");
    assert_eq!(b["endpoint_status"], "available");
    assert_eq!(a["triangle_indices"], json!(preview.lods[0].mesh().indices));
    assert_eq!(rows(&a).len(), 3164);
    assert_eq!(a["triangle_indices"].as_array().unwrap().len(), 5306 * 3);
    assert_eq!(a["contact"]["mesher_envelope_offset_m"], Value::Null);

    let contact = preview.assets.contact.as_ref().unwrap();
    let mut cuff_count = 0;
    let mut changed_count = 0;
    for v in rows(&a) {
        let source = v["raw_source_index"].as_u64().unwrap() as usize;
        let preview_v = &preview.assets.lod0.vertices[source];
        let neutral_v = &neutral.assets.lod0.vertices[source];
        assert_eq!(v["position_m"], json!(preview_v.position));
        assert_eq!(v["uv_bottom_left"], json!(preview_v.uv));
        if v["in_cuff"] == true {
            cuff_count += 1;
            assert_eq!(
                v["solver_displacement_above_mesher_envelope_m"],
                json!(contact.gap[source])
            );
            let delta: [f64; 3] = std::array::from_fn(|i| {
                f64::from(preview_v.position[i]) - f64::from(neutral_v.position[i])
            });
            if delta.iter().any(|x| *x != 0.0) {
                changed_count += 1;
            }
            assert_eq!(v["preview_minus_target_neutral_position_m"], json!(delta));
            assert_eq!(
                rows(&b)[source]["preview_minus_target_neutral_position_m"],
                json!(delta)
            );
        } else {
            assert!(v["solver_displacement_above_mesher_envelope_m"].is_null());
            assert!(v["preview_minus_target_neutral_position_m"].is_null());
        }
    }
    assert!(cuff_count > 0 && cuff_count < rows(&a).len());
    assert_eq!(a["cuff_vertex_count"], cuff_count);
    assert!(changed_count > 0);
    assert_eq!(
        report(&recipe, &preview, BodyKind::Bundled, Pair::GenerationFailed).unwrap()["endpoint_status"],
        "generation_failed"
    );
    let anchor = neutral.assets.lod0.indices[0] as usize;
    neutral.assets.lod0.vertices[anchor].uv[0] += 0.125;
    let unmatched = report(&recipe, &preview, BodyKind::Bundled, Pair::Opposite(&neutral)).unwrap();
    assert_eq!(unmatched["endpoint_status"], "unmatched_chart");
    assert!(rows(&unmatched).iter().all(|v| v["preview_minus_target_neutral_position_m"].is_null()));
    preview.assets.contact = None;
    let unavailable = report(&recipe, &preview, BodyKind::Bundled, Pair::NotRequested).unwrap();
    assert_eq!(unavailable["contact"]["status"], "solver_unavailable");
    assert!(rows(&unavailable).iter().all(|v| v["solver_displacement_above_mesher_envelope_m"].is_null()));
}

#[test]
fn disabled_contact_and_no_welt_do_not_invent_measurements() {
    let mut recipe = fast_black();
    recipe.industrial.tension.as_mut().unwrap().contact = false;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    let result = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    let value = report(&recipe, &result, BodyKind::Bundled, Pair::NotRequested).unwrap();
    assert_eq!(value["contact"]["status"], "disabled");
    assert_eq!(value["endpoint_status"], "not_requested");
    assert!(rows(&value).iter().all(|v| v["solver_displacement_above_mesher_envelope_m"].is_null()));

    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = 0.9;
    let result = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    let value = report(&recipe, &result, BodyKind::Bundled, Pair::NotRequested).unwrap();
    assert_eq!(value["contact"]["status"], "no_cuff");
    assert_eq!(value["endpoint_status"], "no_cuff");
    assert!(value["cuff_interval_s"].is_null());
    assert!(rows(&value).iter().all(|v| v["in_cuff"] == false));
}

#[test]
fn explicit_external_source_reports_alignment_without_leaking_path() {
    let (points, _, indices, _, _) = BodySource::BUNDLED_DEFAULT
        .load().unwrap().preview_mesh_override().unwrap();
    let positions: Vec<_> = points.iter().map(|p| (100.0 * *p).to_array()).collect();
    let mut recipe = fast_black();
    recipe.industrial.tension.as_mut().unwrap().contact = false;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe.silhouette.s_end = 0.78;
    recipe.body_mesh_required = true;
    recipe.body_mesh_path = Some("not-a-real-path.glb".into());
    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: BodyInputUnits::Cm,
    });
    let result = generate_static_assets(&recipe, StaticBody::Mesh { positions: &positions, indices: &indices }).unwrap();
    let value = report(&recipe, &result, BodyKind::CallerMesh, Pair::NotRequested).unwrap();
    assert_eq!(value["body"]["source"], "caller_mesh");
    assert!(value["body"]["bundled_mannequin"].is_null());
    let alignment = &value["body"]["source_alignment"];
    assert_eq!(alignment["explicit_input"], json!(recipe.body_input));
    assert_eq!(alignment["space"], "caller_raw_positions");
    let matrix = alignment["canonical_from_source_positions_column_major"].as_array().unwrap();
    assert_eq!(matrix.len(), 16);
    assert!((matrix[0].as_f64().unwrap() - 0.01).abs() < 1e-8);
    assert!(!value.to_string().contains("not-a-real-path.glb"));
}

#[test]
fn seam_duplicates_and_unreferenced_originals_have_exact_ids() {
    let v = GarmentVertex {
        position: [0.0; 3], normal: [0.0, 1.0, 0.0], tangent: [1.0, 0.0, 0.0, 1.0],
        uv: [0.0, 0.2], stretch: 1.0, s_param: 0.2, joints: [0; 4], weights: [1.0, 0.0, 0.0, 0.0],
    };
    let wrap = GarmentVertex { uv: [1.0, 0.2], ..v };
    let raw = GeneratedMesh {
        name: "synthetic".into(), vertices: vec![v, wrap, v, v],
        quads: vec![], indices: vec![0, 1, 2, 0, 2, 1], squish_morph_deltas: vec![],
    };
    let mut prepared = raw.clone();
    prepared.vertices.push(GarmentVertex { tangent: [0.0, 0.0, 1.0, -1.0], ..v });
    prepared.indices[3] = 4;
    assert_eq!(prepared_sources(&raw, &prepared).unwrap(), vec![0, 1, 2, 3, 0]);
    prepared.indices[4] = 4; // Identical attributes cannot hide conflicting source indices.
    assert!(prepared_sources(&raw, &prepared).unwrap_err().contains("conflicting"));
    prepared.indices[4] = 2;
    prepared.vertices[4].uv[0] = 1.0;
    assert!(prepared_sources(&raw, &prepared).unwrap_err().contains("attributes"));
    prepared.indices[3] = 0; // The appended vertex is no longer referenced.
    assert!(prepared_sources(&raw, &prepared).unwrap_err().contains("no raw source"));
}
