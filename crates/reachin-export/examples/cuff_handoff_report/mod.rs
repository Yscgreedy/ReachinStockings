use reachin_core::{ExportFitBasis, GarmentCutTemplate, Recipe};
use reachin_export::StaticAssets;
use reachin_geometry::{GarmentVertex, GeneratedMesh};
use serde_json::{Value, json};

fn same_chart(a: &GarmentVertex, b: &GarmentVertex) -> bool {
    a.uv == b.uv && a.s_param == b.s_param && a.joints == b.joints && a.weights == b.weights
}

fn same_vertex(a: &GarmentVertex, b: &GarmentVertex) -> bool {
    same_chart(a, b) && a.position == b.position && a.normal == b.normal && a.stretch == b.stretch
}

/// Prepared keeps every raw vertex in order and can append copies for tangent
/// domains. The same triangle corner names each copy's source; position-only
/// matching would conflate distinct UV seam vertices.
pub fn prepared_sources(raw: &GeneratedMesh, prepared: &GeneratedMesh) -> Result<Vec<u32>, String> {
    if raw.indices.is_empty()
        || !raw.indices.len().is_multiple_of(3)
        || raw.indices.len() != prepared.indices.len()
        || raw.vertices.len() > prepared.vertices.len()
        || u32::try_from(prepared.vertices.len()).is_err()
    {
        return Err("LOD0 corner count or vertex prefix is invalid".into());
    }
    let mut sources = vec![None; prepared.vertices.len()];
    for (i, (a, b)) in raw.vertices.iter().zip(&prepared.vertices).enumerate() {
        if !same_vertex(a, b) {
            return Err("prepared LOD0 does not preserve the raw vertex prefix".into());
        }
        sources[i] = Some(i as u32);
    }
    for (&source, &destination) in raw.indices.iter().zip(&prepared.indices) {
        let a = raw.vertices.get(source as usize).ok_or("invalid raw index")?;
        let b = prepared
            .vertices
            .get(destination as usize)
            .ok_or("invalid prepared index")?;
        if !same_vertex(a, b) {
            return Err("prepared corner changed its source attributes".into());
        }
        let slot = &mut sources[destination as usize];
        if slot.is_some_and(|i| i != source) {
            return Err("prepared vertex has conflicting raw source indices".into());
        }
        *slot = Some(source);
    }
    sources
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| "prepared vertex has no raw source".into())
}

fn compatible_endpoints(a: &GeneratedMesh, b: &GeneratedMesh) -> bool {
    a.indices == b.indices
        && a.vertices.len() == b.vertices.len()
        && a.vertices.iter().zip(&b.vertices).all(|(a, b)| {
            same_chart(a, b) && a.position.iter().chain(&b.position).all(|x| x.is_finite())
        })
}

/// Optional opposite endpoint generated from the same supplied body and
/// recipe, changing only export.fit_basis. This report does not use a morph
/// estimate or publish a host body deformation.
pub enum Pair<'a> {
    NotRequested,
    GenerationFailed,
    Opposite(&'a StaticAssets),
}

#[derive(Clone, Copy)]
pub enum BodyKind {
    Bundled,
    CallerMesh,
}

pub fn report(
    recipe: &Recipe,
    result: &StaticAssets,
    body: BodyKind,
    pair: Pair<'_>,
) -> Result<Value, String> {
    let raw = &result.assets.lod0;
    let lod = result.lods.first().ok_or("missing prepared LOD0")?;
    let mesh = lod.mesh();
    let sources = prepared_sources(raw, mesh)?;
    if mesh.vertices.iter().any(|v| {
        !v.position.iter().chain(&v.uv).chain([&v.s_param]).all(|x| x.is_finite())
    }) {
        return Err("LOD0 chart contains non-finite positions, UV or longitudinal parameters".into());
    }
    let silhouette = &recipe.silhouette;
    let [s_start, s_end] = silhouette.coverage_bounds();
    let width = silhouette.welt_height;
    if ![s_start, s_end, width].iter().all(|x| x.is_finite()) || s_start >= s_end {
        return Err("invalid cut interval or welt width".into());
    }
    let band =
        (silhouette.has_welt() && width > 0.0).then(|| [(s_end - width).max(s_start), s_end]);
    let in_cuff = |s| band.is_some_and(|[lo, hi]| (lo..=hi).contains(&s));
    let cuff_vertex_count = mesh.vertices.iter().filter(|v| in_cuff(v.s_param)).count();
    let contact = result.assets.contact.as_ref();
    if contact.is_some_and(|c| {
        c.gap.len() != raw.vertices.len()
            || !c.residual_m.is_finite()
            || c.residual_m < 0.0
            || c.gap.iter().any(|v| !v.is_finite() || *v < 0.0)
    }) {
        return Err("invalid contact data in raw LOD0 order".into());
    }
    let contact_requested = recipe.industrial.tension.as_ref().is_some_and(|p| p.contact);
    let contact_status = match (band, contact, contact_requested) {
        (None, _, _) => "no_cuff",
        _ if cuff_vertex_count == 0 => "no_cuff_samples",
        (_, Some(_), _) => "available",
        (_, None, true) => "solver_unavailable",
        (_, None, false) => "disabled",
    };
    let (endpoint_status, opposite) = match pair {
        _ if band.is_none() => ("no_cuff", None),
        _ if cuff_vertex_count == 0 => ("no_cuff_samples", None),
        Pair::NotRequested => ("not_requested", None),
        _ if !recipe.accessories.is_empty() => ("accessories_present", None),
        Pair::GenerationFailed => ("generation_failed", None),
        Pair::Opposite(other) if compatible_endpoints(raw, &other.assets.lod0) => {
            ("available", Some(&other.assets.lod0))
        }
        Pair::Opposite(_) => ("unmatched_chart", None),
    };
    let rows: Vec<_> = mesh
        .vertices
        .iter()
        .zip(&sources)
        .map(|(v, &source)| {
            let i = source as usize;
            let in_cuff = in_cuff(v.s_param);
            let delta = opposite.filter(|_| in_cuff).map(|other| {
                let (preview, neutral) = match recipe.export.fit_basis {
                    ExportFitBasis::PreviewShape => (&raw.vertices[i], &other.vertices[i]),
                    ExportFitBasis::TargetNeutral => (&other.vertices[i], &raw.vertices[i]),
                };
                let delta: [f64; 3] = std::array::from_fn(|j| {
                    f64::from(preview.position[j]) - f64::from(neutral.position[j])
                });
                delta
            });
            json!({
                "raw_source_index": source,
                "position_m": v.position,
                "uv_bottom_left": v.uv,
                "s_parameter": v.s_param,
                "in_cuff": in_cuff,
                "solver_displacement_above_mesher_envelope_m":
                    contact.filter(|_| in_cuff).map(|c| c.gap[i]),
                "preview_minus_target_neutral_position_m": delta,
            })
        })
        .collect();
    let alignment = result.alignment.map(|a| {
        let n = a.normalization;
        json!({
            "space": match body {
                BodyKind::Bundled => "embedded_source_positions",
                BodyKind::CallerMesh => "caller_raw_positions",
            },
            "explicit_input": n.explicit_input,
            "meters_per_position_unit": n.meters_per_position_unit,
            "canonical_from_source_positions_column_major":
                n.canonical_from_positions().to_cols_array().to_vec(),
        })
    });
    Ok(json!({
        "schema": "reachin.cuff_handoff",
        "version": 1,
        "lod": 0,
        "fit_basis": recipe.export.fit_basis,
        "coordinate_basis": {
            "handedness": "right",
            "up": "+Y",
            "forward": "+Z",
            "character_left": "+X",
            "position_unit": "m",
            "pose": "bind",
        },
        "body": {
            "source": match body {
                BodyKind::Bundled => "bundled",
                BodyKind::CallerMesh => "caller_mesh",
            },
            "bundled_mannequin": matches!(body, BodyKind::Bundled).then_some(recipe.pose.mannequin),
            "source_alignment": alignment,
        },
        "cuff_interval_s": band,
        "cuff_vertex_count": cuff_vertex_count,
        "contact": {
            "status": contact_status,
            "mesher_envelope_offset_m": null,
            "iterations": contact.filter(|_| contact_status == "available").map(|c| c.iterations),
            "residual_m": contact.filter(|_| contact_status == "available").map(|c| c.residual_m),
        },
        "endpoint_status": endpoint_status,
        "raw_vertex_count": raw.vertices.len(),
        "vertices": rows,
        "triangle_indices": mesh.indices,
    }))
}
