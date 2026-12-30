use std::ffi::CString;
use std::sync::atomic::Ordering;

use reachin_core::{NormalConvention, Recipe};
use reachin_export::StaticAssets;
use reachin_textile::{BakedOpticsV1, BakedTextureSet};

use super::{
    LIVE_HANDLES, REACHIN_LOD_HAS_TANGENTS, REACHIN_LOD_TOPOLOGY_MATCHES,
    REACHIN_RESULT_HAS_ALIGNMENT, REACHIN_RESULT_HAS_CONTACT, REACHIN_RESULT_HAS_OPTICS_V1,
    REACHIN_RESULT_HAS_REFERENCE, REACHIN_RESULT_NORMAL_DX, REACHIN_STATUS_GENERATION_FAILED,
    REACHIN_STATUS_INVALID_BODY, REACHIN_STATUS_INVALID_RECIPE, ReachinAssetsInfo,
    ReachinBodyAlignment, ReachinOpenPbrSurface, ReachinVertex,
};

pub(super) struct PreparedLod {
    pub(super) flags: u32,
    pub(super) vertices: Vec<ReachinVertex>,
    pub(super) indices: Vec<u32>,
    pub(super) expected_pieces: u32,
    pub(super) piece_triangles: Vec<u32>,
}

/// Opaque handle owning generated static assets.
pub struct ReachinStaticAssets {
    pub(super) info: ReachinAssetsInfo,
    pub(super) lods: Vec<PreparedLod>,
    pub(super) alignment: Option<ReachinBodyAlignment>,
    pub(super) material: ReachinOpenPbrSurface,
    pub(super) textures: BakedTextureSet,
    pub(super) optical_footprint: Option<BakedOpticsV1>,
    pub(super) topology_warnings: Vec<CString>,
    pub(super) tangent_warnings: Vec<CString>,
    pub(super) render_budget_json: Option<CString>,
    owned_standalone: bool,
    pub(super) native_attachment_json: Option<CString>,
}

impl Drop for ReachinStaticAssets {
    fn drop(&mut self) {
        if self.owned_standalone {
            LIVE_HANDLES.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

pub(super) fn sanitize_c_string(s: String) -> CString {
    if s.as_bytes().contains(&0) {
        CString::new(s.replace('\0', "?")).unwrap_or_else(|_| CString::default())
    } else {
        CString::new(s).unwrap_or_else(|_| CString::default())
    }
}

pub(super) struct PreparedHandle {
    info: ReachinAssetsInfo,
    lods: Vec<PreparedLod>,
    alignment: Option<ReachinBodyAlignment>,
    material: ReachinOpenPbrSurface,
    render_budget_json: Option<CString>,
}

impl PreparedHandle {
    fn finish(
        self,
        textures: BakedTextureSet,
        optical_footprint: Option<BakedOpticsV1>,
        topology_warnings: Vec<CString>,
        tangent_warnings: Vec<CString>,
        owned_standalone: bool,
    ) -> ReachinStaticAssets {
        let handle = ReachinStaticAssets {
            info: self.info,
            lods: self.lods,
            alignment: self.alignment,
            material: self.material,
            textures,
            optical_footprint,
            topology_warnings,
            tangent_warnings,
            render_budget_json: self.render_budget_json,
            owned_standalone,
            native_attachment_json: None,
        };
        if owned_standalone {
            LIVE_HANDLES.fetch_add(1, Ordering::AcqRel);
        }
        handle
    }
}

pub(super) fn build_handle(
    recipe: &Recipe,
    generated: StaticAssets,
) -> Result<ReachinStaticAssets, String> {
    let prepared = prepare_handle(recipe, &generated)?;
    // Keep the ABI 1.0 ownership path: large owned buffers are moved, not copied.
    Ok(prepared.finish(
        generated.textures,
        generated.optical_footprint,
        generated
            .topology_warnings
            .into_iter()
            .map(sanitize_c_string)
            .collect(),
        generated
            .tangent_warnings
            .into_iter()
            .map(sanitize_c_string)
            .collect(),
        true,
    ))
}

pub(super) fn build_handle_from_ref(
    recipe: &Recipe,
    generated: &StaticAssets,
) -> Result<ReachinStaticAssets, String> {
    let prepared = prepare_handle(recipe, generated)?;
    Ok(prepared.finish(
        generated.textures.clone(),
        generated.optical_footprint.clone(),
        generated
            .topology_warnings
            .iter()
            .cloned()
            .map(sanitize_c_string)
            .collect(),
        generated
            .tangent_warnings
            .iter()
            .cloned()
            .map(sanitize_c_string)
            .collect(),
        false,
    ))
}

fn prepare_handle(recipe: &Recipe, generated: &StaticAssets) -> Result<PreparedHandle, String> {
    let render_budget_json = generated
        .render_triangle_budget
        .map(|report| {
            let mut receipt = serde_json::to_value(report)
                .map_err(|err| format!("serialize render budget receipt: {err}"))?;
            if let Some(proximity) = generated
                .lods
                .first()
                .and_then(|lod| lod.proximity_diagnostic.as_ref())
            {
                receipt["topology_basis"] = serde_json::json!("inherited_original_dyadic");
                receipt["proximity_diagnostic"] = serde_json::json!({
                    "matches_style": proximity.matches_style(),
                    "collapsed_faces": proximity.collapsed_faces,
                    "ambiguous_weld_vertices": proximity.ambiguous_weld_vertices,
                    "invalid_faces": proximity.invalid_faces,
                    "duplicate_faces": proximity.duplicate_faces,
                    "nonmanifold_edges": proximity.nonmanifold_edges,
                });
            }
            let bytes = serde_json::to_vec(&receipt)
                .map_err(|err| format!("serialize render budget receipt: {err}"))?;
            CString::new(bytes).map_err(|err| format!("invalid render budget receipt: {err}"))
        })
        .transpose()?;
    let lods: Vec<PreparedLod> = generated
        .lods
        .iter()
        .map(|lod| {
            let mesh = lod.mesh();
            let mut flags = 0u32;
            if lod.has_tangents() {
                flags |= REACHIN_LOD_HAS_TANGENTS;
            }
            if lod.topology.matches_style() {
                flags |= REACHIN_LOD_TOPOLOGY_MATCHES;
            }
            let mut piece_triangles: Vec<u32> = lod
                .topology
                .pieces
                .iter()
                .map(|p| p.triangles as u32)
                .collect();
            piece_triangles.sort_unstable();
            PreparedLod {
                flags,
                vertices: mesh.vertices.iter().map(ReachinVertex::from).collect(),
                indices: mesh.indices.clone(),
                expected_pieces: lod.topology.expected_pieces as u32,
                piece_triangles,
            }
        })
        .collect();

    let alignment = generated.alignment.map(|a| {
        let m = a.normalization.canonical_from_positions();
        let inv = m.inverse();
        ReachinBodyAlignment {
            canonical_from_positions: m.to_cols_array(),
            positions_from_canonical: inv.to_cols_array(),
            meters_per_position_unit: a.normalization.meters_per_position_unit,
            shift_meters: a.normalization.shift_meters.to_array(),
            rotated_z_up: u32::from(a.normalization.rotated_z_up),
        }
    });

    let mut result_flags = 0u32;
    if generated.optical_footprint.is_some() {
        result_flags |= REACHIN_RESULT_HAS_OPTICS_V1;
    }
    if alignment.is_some() {
        result_flags |= REACHIN_RESULT_HAS_ALIGNMENT;
    }
    if generated.reference.is_some() {
        result_flags |= REACHIN_RESULT_HAS_REFERENCE;
    }
    if generated.assets.contact.is_some() {
        result_flags |= REACHIN_RESULT_HAS_CONTACT;
    }
    if recipe.export.normal_convention == NormalConvention::DirectX {
        result_flags |= REACHIN_RESULT_NORMAL_DX;
    }

    let (optics_v1_width, optics_v1_height) = generated
        .optical_footprint
        .as_ref()
        .map_or((0, 0), |o| (o.width, o.height));

    let info = ReachinAssetsInfo {
        lod_count: lods.len() as u32,
        result_flags,
        topology_warning_count: generated.topology_warnings.len() as u32,
        tangent_warning_count: generated.tangent_warnings.len() as u32,
        texture_resolution: generated.textures.base_color.width,
        micro_detail_resolution: generated.textures.micro_detail_normal.width,
        optics_v1_width,
        optics_v1_height,
        displacement_width: generated.textures.displacement_width,
        displacement_height: generated.textures.displacement_height,
    };

    Ok(PreparedHandle {
        info,
        lods,
        alignment,
        material: ReachinOpenPbrSurface::from(&generated.pbr),
        render_budget_json,
    })
}

pub(super) fn classify_generation_error(err: &str) -> i32 {
    // The shared core reports strings. Map only known validation diagnostics;
    // new/unknown errors remain GENERATION_FAILED rather than blaming the input.
    if err.starts_with("Unsupported schema_version")
        || err.starts_with("Unsupported garment_class")
        || err.starts_with("coat_weight_override must be ")
        || err.starts_with("specular_roughness_override must be ")
        || err.starts_with("specular_weight_override must be ")
        || err.starts_with("coat_roughness_override must be ")
        || err.starts_with("anisotropy_override must be ")
        || err.starts_with("axis_rotation_override must be ")
        || err.starts_with("micro_normal_override must be ")
        || err.starts_with("roughness_variation_override must be ")
        || err.starts_with("render_triangle_budget: ")
        || err.starts_with("Optics V1 (--optics-v1 or export.optics_v1) requires ")
    {
        REACHIN_STATUS_INVALID_RECIPE
    } else if err.starts_with("external mannequin recipe requires ")
        || err == "external mannequin path is empty"
        || err.starts_with("this recipe requires an external mannequin;")
        || err.starts_with("explicit body axes and units require an external mannequin;")
        || err.starts_with("imported body mesh ")
        || err.starts_with("Explicit body normalization produced ")
        || (err.starts_with("triangle index ") && err.contains(" out of bounds for vertex count "))
    {
        REACHIN_STATUS_INVALID_BODY
    } else {
        REACHIN_STATUS_GENERATION_FAILED
    }
}
