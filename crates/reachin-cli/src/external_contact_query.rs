//! Explicit V1 authored-collider query; never a contact solver.
use reachin_core::external_contact::{
    ColliderSurface, ExternalColliderSet, query_point, query_sdf_estimate, validate_collider_set,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

const MAX_INPUT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_COLLIDERS: usize = 64;
const MAX_QUERIES: usize = 4096;
const MAX_MESH_VERTICES: usize = 150_000;
const MAX_MESH_TRIANGLES: usize = 100_000;
const MAX_QUERY_WORK: usize = 5_000_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    schema_version: u32,
    collider_set: ExternalColliderSet,
    #[serde(default)]
    queries: Vec<PointQuery>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PointQuery {
    collider_id: String,
    point_m: [f64; 3],
}

fn mesh_size(surface: &ColliderSurface) -> (usize, usize) {
    match surface {
        ColliderSurface::ClosedSolid { vertices, triangles, .. }
        | ColliderSurface::OpenSingleSided { vertices, triangles, .. }
        | ColliderSurface::ThinSheet { vertices, triangles, .. } => {
            (vertices.len(), triangles.len())
        }
        _ => (0, 0),
    }
}

fn inspect(raw: &[u8]) -> Result<Value, String> {
    let request: Request = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    if request.schema_version != 1 {
        return Err("unsupported external-contact-query schema version".into());
    }
    if request.collider_set.colliders.len() > MAX_COLLIDERS
        || request.queries.len() > MAX_QUERIES
    {
        return Err("external-contact-query collider/point count exceeds input budget".into());
    }
    let (mut vertices, mut triangles) = (0usize, 0usize);
    for collider in &request.collider_set.colliders {
        if collider.collider_id.len() > 128 {
            return Err("collider ID exceeds 128 UTF-8 bytes".into());
        }
        let (v, t) = mesh_size(&collider.surface);
        vertices = vertices.saturating_add(v);
        triangles = triangles.saturating_add(t);
    }
    if vertices > MAX_MESH_VERTICES || triangles > MAX_MESH_TRIANGLES {
        return Err("external-contact-query mesh exceeds input budget".into());
    }
    let mut query_work = 0usize;
    for query in &request.queries {
        if !query.point_m.iter().all(|v| v.is_finite()) {
            return Err("query point must be finite world-space meters".into());
        }
        let collider = request
            .collider_set
            .colliders
            .iter()
            .find(|c| c.collider_id == query.collider_id)
            .ok_or_else(|| format!("unknown collider ID '{}'", query.collider_id))?;
        query_work = query_work.saturating_add(mesh_size(&collider.surface).1.max(1));
    }
    if query_work > MAX_QUERY_WORK {
        return Err("external-contact-query point-by-face work exceeds budget".into());
    }

    // Validate all inputs before constructing or printing any response.
    let validated = validate_collider_set(&request.collider_set).map_err(|e| e.to_string())?;
    let colliders: Vec<_> = validated
        .colliders
        .iter()
        .map(|collider| {
            json!({
                "collider_id": collider.collider_id,
                "category": collider.category,
                "capability": collider.capability,
                "reference_time_s": collider.reference_time_s,
                "warnings": collider.warnings,
            })
        })
        .collect();
    let mut queries = Vec::with_capacity(request.queries.len());
    for query in &request.queries {
        let collider = validated.get(&query.collider_id)
            .ok_or("validated collider ID is missing")?;
        let result = query_point(collider, query.point_m);
        if !result.min_distance_m.is_finite() {
            return Err("authored-surface query has non-finite distance".into());
        }
        let estimate = query_sdf_estimate(collider, query.point_m);
        queries.push(json!({
            "collider_id": query.collider_id,
            "point_m": query.point_m,
            "authored_surface": result,
            "sdf_estimate_m": estimate,
            "authored_sdf_error_bound_m": collider.sdf.as_ref().and_then(|sdf| sdf.error_bound_m),
        }));
    }

    let input_sha256: String = Sha256::digest(raw).iter().map(|b| format!("{b:02x}")).collect();
    Ok(json!({
        "schema_version": 1,
        "input_sha256": input_sha256,
        "collider_set_schema_version": validated.schema_version,
        "reference_time_s": validated.reference_time_s,
        "scope": "authored_geometry_point_queries_not_contact_or_pressure",
        "colliders": colliders,
        "queries": queries,
    }))
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let [flag, path] = args else {
        return Err("expected external-contact-query --input <request.json>".into());
    };
    if flag != "--input" {
        return Err("expected external-contact-query --input <request.json>".into());
    }
    let mut raw = Vec::new();
    File::open(Path::new(path))
        .map_err(|e| format!("cannot open collider query: {e}"))?
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("cannot read collider query: {e}"))?;
    if raw.len() as u64 > MAX_INPUT_BYTES {
        return Err("external-contact-query exceeds byte budget".into());
    }
    let receipt = inspect(&raw)?;
    let output = serde_json::to_string(&receipt).map_err(|e| e.to_string())?;
    println!("{output}");
    Ok(())
}
