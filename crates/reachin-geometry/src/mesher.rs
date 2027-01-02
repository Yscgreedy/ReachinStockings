use std::f32::consts::TAU;

use glam::Vec3;
use reachin_body::{BodyProfile, BodySource, LegSide, skeleton::bones};
use reachin_core::{GarmentCutTemplate, Recipe};

use crate::accessories::{
    AccessoryLod, AccessoryPartMesh, collect_squish_bands, generate_accessories_for_body,
};
use crate::conformal_clearance::{BodySurface, PosedClearance};
pub use crate::mesh_types::{
    FaceRetention, GarmentVertex, GeneratedMesh, LodSimplificationMap, LodVertexDestination,
    RetainedLodReference, SingleLegSource, SourceFaceReference,
};
use crate::toe_closure::{BuildTrace, LodDestination, ToeClosureDiagnostic};

mod body_preview;
mod conformal;
#[cfg(test)]
mod quad_probe;
#[cfg(test)]
mod tests;

use self::body_preview::{build_override_body_mesh, build_sculpted_body_preview_with_bands};
use self::conformal::{
    apply_conformal_decimation, apply_conformal_decimation_observed,
    build_conformal_stocking_from_override, build_conformal_stocking_selected,
    conformal_lod_target, plan_conformal_decimation, plan_conformal_decimation_in_domain,
};


/// Complete multi-LOD stocking asset bundle plus reference preview body and accessories.
#[derive(Debug, Clone)]
pub struct StockingAssetSet {
    pub contact: Option<crate::contact::Contact>,
    pub lod0: GeneratedMesh,
    pub lod1: GeneratedMesh,
    pub lod2: GeneratedMesh,
    pub body_preview: GeneratedMesh,
    pub accessories_lod0: Vec<AccessoryPartMesh>,
    pub accessories_lod1: Vec<AccessoryPartMesh>,
    pub accessories_lod2: Vec<AccessoryPartMesh>,
}

/// Parameters controlling bilateral garment/body mesh construction.
struct MeshBuildParams<'a> {
    name: &'a str,
    body: &'a dyn BodyProfile,
    s_start: f32,
    s_end: f32,
    rings: usize,
    segments: usize,
    normal_offset: f32,
    squish_s_end: Option<f32>,
    squish_strength: f32,
    is_stocking: bool,
    cap_closed_toe: bool,
}

/// Generate adaptive `s` ring positions concentrated around high-deformation zones
/// (rounded toe box, foot arch, heel/ankle curve, calf, knee, pelvis blend, and welt/squish band).
fn build_adaptive_s_rings(
    s_start: f32,
    s_end: f32,
    count: usize,
    squish_s_end: Option<f32>,
) -> Vec<f32> {
    let n = count.max(4);
    let mut raw = Vec::with_capacity(n + 1);
    raw.push(s_start);
    for i in 1..n {
        let t = i as f32 / n as f32;
        raw.push(s_start + (s_end - s_start) * t);
    }
    raw.push(s_end);

    let mut landmarks = vec![
        (0.025f32, 0.028, 0.24),
        (0.058, 0.036, 0.22),
        (0.125, 0.048, 0.24),
        (0.165, 0.052, 0.28),
        (0.215, 0.050, 0.24),
        (0.355, 0.075, 0.16),
        (0.505, 0.068, 0.20),
        (0.835, 0.065, 0.22),
        (0.920, 0.055, 0.18),
    ];

    if let Some(se) = squish_s_end {
        if se < 0.97 {
            landmarks.push(((se - 0.012).max(0.0), 0.035, 0.30));
            landmarks.push(((se + 0.018).min(1.0), 0.038, 0.24));
        }
    } else if s_end < 0.98 {
        landmarks.push(((s_end - 0.018).max(0.0), 0.045, 0.24));
    }

    // Refine with smooth relaxation toward anatomical and cloth-contact landmarks.
    for _ in 0..4 {
        for i in 1..n {
            let s = raw[i];
            let mut pull = 0.0f32;
            for &(landmark, radius, strength) in &landmarks {
                if landmark > s_start && landmark < s_end {
                    let d = landmark - s;
                    let w = (-0.5 * (d / radius) * (d / radius)).exp();
                    pull += d * w * strength;
                }
            }
            let (previous, next) = (raw[i - 1], raw[i + 1]);
            let (mut lower, mut upper) = (previous + 0.0018, next - 0.0018);
            if lower > upper {
                // A narrow cut cannot fit the standard gap on both sides.
                let gap = (next - previous) * 0.25;
                lower = previous + gap;
                upper = next - gap;
            }
            if previous < lower && lower <= upper && upper < next {
                raw[i] = (s + pull).clamp(lower, upper);
            }
        }
    }
    raw
}

/// Build a single bilateral garment or body mesh.
fn build_pair_mesh(params: MeshBuildParams<'_>) -> GeneratedMesh {
    let s_rings = build_adaptive_s_rings(
        params.s_start,
        params.s_end,
        params.rings,
        params.squish_s_end,
    );
    let cols = params.segments + 1; // Duplicate seam vertex at u=1 for clean UV wrap.
    let rows = s_rings.len();
    let cap_toe = params.cap_closed_toe && params.s_start <= 1e-4;

    let extra_cap_verts = if cap_toe { 2 } else { 0 };
    let extra_cap_tris = if cap_toe { 2 * params.segments * 3 } else { 0 };

    let mut vertices = Vec::with_capacity(2 * rows * cols + extra_cap_verts);
    let mut quads = Vec::with_capacity(2 * (rows - 1) * params.segments);
    let mut indices = Vec::with_capacity(2 * (rows - 1) * params.segments * 6 + extra_cap_tris);
    let mut squish_morph_deltas = Vec::with_capacity(2 * rows * cols + extra_cap_verts);

    for side in [LegSide::Left, LegSide::Right] {
        let base_vertex = vertices.len() as u32;

        for (r_idx, &s) in s_rings.iter().enumerate() {
            // Compute toe apex position for closed-toe ring r_idx == 0 so every vertex
            // on the closed tip shares one exact position with zero pinhole.
            let is_toe_ring = cap_toe && r_idx == 0;
            let toe_apex = if is_toe_ring {
                let apex_sample = params.body.sample_leg(
                    side,
                    0.0,
                    0.0,
                    params.squish_s_end,
                    params.squish_strength,
                );
                let apex_off = params.normal_offset + if params.is_stocking { 0.0014 } else { 0.0 };
                Some(apex_sample.position + Vec3::Z * apex_off)
            } else {
                None
            };

            for c in 0..cols {
                let u = c as f32 / params.segments as f32;
                // Map u=0 -> theta=0 (front), u=0.5 -> theta=π (rear seam), u=1 -> theta=2π (front).
                let theta = u * TAU;

                let sample = params.body.sample_leg(
                    side,
                    s,
                    theta,
                    params.squish_s_end,
                    params.squish_strength,
                );
                let unsquished = params.body.sample_leg(side, s, theta, None, 0.0);

                // Slight cuff thickness roll near top welt on non-pantyhose stockings.
                let welt_lip = if params.is_stocking && params.squish_s_end.is_some() {
                    let dist = (params.s_end - s).max(0.0);
                    0.00055 * (-(dist / 0.018).powi(2)).exp()
                } else {
                    0.0
                };

                // Extra curvature clearance around the tight toe box so low-poly chords never poke through skin.
                let toe_clearance = if params.is_stocking && s < 0.14 {
                    let t = (1.0 - s / 0.14).clamp(0.0, 1.0);
                    0.0014 * t * t
                } else {
                    0.0
                };

                let (pos, normal, delta) = if let Some(apex) = toe_apex {
                    (apex, Vec3::Z, Vec3::ZERO)
                } else {
                    let off = params.normal_offset + welt_lip + toe_clearance;
                    let p = sample.position + sample.normal * off;
                    let up = unsquished.position + unsquished.normal * off;
                    (p, sample.normal, p - up)
                };

                let handedness = match side {
                    LegSide::Left => 1.0,
                    LegSide::Right => -1.0,
                };
                let t = sample.tangent.normalize_or(Vec3::X);

                vertices.push(GarmentVertex {
                    position: pos.to_array(),
                    normal: normal.to_array(),
                    tangent: [t.x, t.y, t.z, handedness],
                    uv: [u, s],
                    stretch: sample.stretch,
                    s_param: s,
                    joints: sample.joints,
                    weights: sample.weights,
                });
                squish_morph_deltas.push(delta.to_array());
            }
        }

        // Connect adjacent rings into quads and triangles (skip degenerate r=0 when
        // using the explicit watertight toe apex fan below).
        let r_start = usize::from(cap_toe);
        for r in r_start..(rows - 1) {
            for c in 0..params.segments {
                let i0 = base_vertex + (r * cols + c) as u32;
                let i1 = i0 + 1;
                let i2 = i0 + cols as u32 + 1;
                let i3 = i0 + cols as u32;

                match side {
                    LegSide::Left => {
                        quads.push([i0, i1, i2, i3]);
                        indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
                    }
                    LegSide::Right => {
                        quads.push([i0, i3, i2, i1]);
                        indices.extend_from_slice(&[i0, i3, i2, i0, i2, i1]);
                    }
                }
            }
        }

        // Explicit watertight apex fan closing the toe tip when `!open_toe`.
        if cap_toe {
            let apex_sample = params.body.sample_leg(
                side,
                0.0,
                0.0,
                params.squish_s_end,
                params.squish_strength,
            );
            let apex_off = params.normal_offset + if params.is_stocking { 0.0014 } else { 0.0 };
            let apex_pos = apex_sample.position + Vec3::Z * apex_off;
            let apex_idx = vertices.len() as u32;
            let handedness = match side {
                LegSide::Left => 1.0,
                LegSide::Right => -1.0,
            };
            vertices.push(GarmentVertex {
                position: apex_pos.to_array(),
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, handedness],
                uv: [0.5, 0.0],
                stretch: apex_sample.stretch,
                s_param: 0.0,
                joints: apex_sample.joints,
                weights: apex_sample.weights,
            });
            squish_morph_deltas.push([0.0, 0.0, 0.0]);

            // Connect the apex vertex cleanly to ring 1 (the first non-degenerate toe ring).
            let ring1_base = base_vertex + cols as u32;
            for c in 0..params.segments {
                let a = ring1_base + c as u32;
                let b = a + 1;
                match side {
                    LegSide::Left => indices.extend_from_slice(&[apex_idx, b, a]),
                    LegSide::Right => indices.extend_from_slice(&[apex_idx, a, b]),
                }
            }
        }
    }

    GeneratedMesh {
        name: params.name.to_string(),
        vertices,
        quads,
        indices,
        squish_morph_deltas,
    }
}

/// Generate `LOD0`, `LOD1`, `LOD2`, and the synchronized reference body preview mesh
/// for the given `Recipe` using the selected built-in CC0 mannequin.
pub fn generate_stocking_assets(recipe: &Recipe) -> StockingAssetSet {
    let body = BodySource::Bundled(recipe.pose.mannequin)
        .load()
        .expect("bundled CC0 mannequin should load");
    generate_stocking_assets_for_body(recipe, body.as_ref())
}

/// Generate `LOD0`, `LOD1`, `LOD2`, and preview body meshes conformed to any [`BodyProfile`].
pub fn generate_stocking_assets_for_body(
    recipe: &Recipe,
    body: &dyn BodyProfile,
) -> StockingAssetSet {
    let mut assets=build_unsolved(recipe,body);
    solve_assets_contact(recipe, &mut assets);
    assets
}

/// Generate the same assets with opt-in source ridge observations. No garment
/// or solver parameter is changed; diagnostics are in raw generated LOD domains.
pub fn generate_stocking_assets_with_toe_closure_diagnostic(
    recipe: &Recipe, body: &dyn BodyProfile,
) -> (StockingAssetSet, ToeClosureDiagnostic) {
    let mut diagnostic = ToeClosureDiagnostic::default();
    let mut assets = build_unsolved_observed(recipe, body, Some(&mut diagnostic), None);
    solve_assets_contact(recipe, &mut assets);
    (assets, diagnostic)
}

/// Opt-in cross-resolution provenance for #111/#114 without modifying the
/// generated meshes or default export paths.
#[derive(Debug, Clone)]
pub struct AssetProvenance {
    pub lod1: Option<LodSimplificationMap>,
    pub lod2: Option<LodSimplificationMap>,
    /// Exact constructor provenance: true iff the LOD0 triangle touches a
    /// constructed closed-toe bridge/cap vertex (never a spatial heuristic).
    pub lod0_toe_cap_faces: Vec<bool>,
    pub(crate) cap_source: Option<crate::toe_closure::CapSourceWitness>,
    pub toe_closure: ToeClosureDiagnostic,
}

/// Generate the same assets as [`generate_stocking_assets_for_body`] alongside
/// explicit simplification maps, closed-toe bridge face provenance, and ridge
/// diagnostics. Does not alter any generated geometry or solver parameters.
pub fn generate_stocking_assets_with_provenance(
    recipe: &Recipe,
    body: &dyn BodyProfile,
) -> (StockingAssetSet, AssetProvenance) {
    let mut diagnostic = ToeClosureDiagnostic::default();
    let mut prov_out: Option<AssetProvenance> = None;
    let mut assets = build_unsolved_with_provenance(
        recipe,
        body,
        Some(&mut diagnostic),
        None,
        Some(&mut prov_out),
        None,
        false,
    );
    solve_assets_contact(recipe, &mut assets);
    let mut provenance = prov_out.unwrap_or(AssetProvenance {
        lod1: None,
        lod2: None,
        lod0_toe_cap_faces: vec![false; assets.lod0.tri_count()],
        cap_source: None,
        toe_closure: diagnostic.clone(),
    });
    provenance.toe_closure = diagnostic;
    if let Some(witness) = &mut provenance.cap_source {
        witness.source_snapshot = crate::toe_closure::CapSourceWitness::snapshot(&assets.lod0);
    }
    (assets, provenance)
}

pub(crate) fn bind_leg(v: &GarmentVertex) -> Option<LegSide> {
    let mut left = false;
    let mut right = false;
    for (&joint, &weight) in v.joints.iter().zip(&v.weights) {
        if !weight.is_finite() || weight < 0.0 || usize::from(joint) > bones::BALL_R {
            return None;
        }
        if weight > 0.0 {
            left |= (bones::THIGH_L..=bones::BALL_L).contains(&usize::from(joint));
            right |= (bones::THIGH_R..=bones::BALL_R).contains(&usize::from(joint));
        }
    }
    match (left, right) {
        (true, false) => Some(LegSide::Left),
        (false, true) => Some(LegSide::Right),
        _ => None,
    }
}

/// Generate exactly one independent stocking from a bundled neutral reference.
/// No arbitrary/supplied body, pose, shared waist, or accessory is admitted here.
/// Existing bilateral APIs remain unchanged; this is an opt-in geometry path.
pub fn generate_single_leg_assets(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
) -> Result<(StockingAssetSet, SingleLegSource), String> {
    generate_single_leg_assets_observed(recipe, side, None, None)
}

pub fn generate_single_leg_assets_with_reference(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
) -> Result<(StockingAssetSet, SingleLegSource, Vec<SourceFaceReference>), String> {
    let mut faces = Vec::new();
    let (assets, source) = generate_single_leg_assets_observed(recipe, side, Some(&mut faces), None)?;
    Ok((assets, source, faces))
}

pub fn generate_single_leg_assets_with_retained_reference(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
) -> Result<(StockingAssetSet, SingleLegSource, Vec<SourceFaceReference>, RetainedLodReference), String> {
    let mut faces=Vec::new();
    let mut lods=RetainedLodReference{lod1:Vec::new(),lod2:Vec::new()};
    let (assets,source)=generate_single_leg_assets_observed(recipe,side,Some(&mut faces),Some(&mut lods))?;
    Ok((assets,source,faces,lods))
}

fn generate_single_leg_assets_observed(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
    reference: Option<&mut Vec<SourceFaceReference>>,
    retained: Option<&mut RetainedLodReference>,
) -> Result<(StockingAssetSet, SingleLegSource), String> {
    generate_selected_source(recipe, side, reference, retained, false)
}

// The generic model is a diagnostic collider only, never a production export.
pub(crate) fn generate_selected_source(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
    reference: Option<&mut Vec<SourceFaceReference>>,
    retained: Option<&mut RetainedLodReference>,
    thickness_diagnostic: bool,
) -> Result<(StockingAssetSet, SingleLegSource), String> {
    generate_selected_observed(recipe, side, reference, retained, thickness_diagnostic, None)
}

/// Opt-in single-leg cut witnesses and exact decimator vertex destinations.
/// A surviving vertex does not imply that an incident triangle survived.
pub fn generate_single_leg_with_provenance(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
) -> Result<(StockingAssetSet, SingleLegSource, Vec<SourceFaceReference>, [LodSimplificationMap; 2]), String> {
    let mut faces = Vec::new();
    let mut retained = RetainedLodReference { lod1: Vec::new(), lod2: Vec::new() };
    let mut destinations = [Vec::new(), Vec::new()];
    let (assets, source) = generate_selected_observed(
        recipe, side, Some(&mut faces), Some(&mut retained), false, Some(&mut destinations),
    )?;
    let maps = [
        build_simplification_map(&destinations[0], retained.lod1, assets.lod1.tri_count()),
        build_simplification_map(&destinations[1], retained.lod2, assets.lod2.tri_count()),
    ];
    Ok((assets, source, faces, maps))
}

fn generate_selected_observed(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
    reference: Option<&mut Vec<SourceFaceReference>>,
    retained: Option<&mut RetainedLodReference>,
    thickness_diagnostic: bool,
    mut destinations: Option<&mut [Vec<Option<LodDestination>>; 2]>,
) -> Result<(StockingAssetSet, SingleLegSource), String> {
    use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, GarmentClass, PosePreset};
    recipe.validate_industrial()?;
    if recipe.garment_class != GarmentClass::Stocking || !recipe.uses_bundled_cc0()
        || (!thickness_diagnostic && !matches!(recipe.pose.mannequin, BuiltinMannequin::Cc0FemaleStandard | BuiltinMannequin::Cc0FemaleAthletic))
        || recipe.export.fit_basis != ExportFitBasis::TargetNeutral
        || recipe.pose.preset != PosePreset::Relaxed
        || recipe.pose.knee_bend != 0.0 || recipe.pose.hip_shift != 0.0
        || recipe.pose.heel_arch != 0.0 || recipe.pose.animate_walk
        || recipe.silhouette.cut_type == CutType::Pantyhose
        || !recipe.accessories.is_empty() {
        return Err("single-leg generation requires the standard or athletic bundled neutral reference and an independent stocking without accessories".into());
    }
    if reference.is_some() && !recipe.silhouette.open_toe {
        return Err("source chart reference currently supports open-toe geometry only".into());
    }
    let (side, requested) = (side, match side {
        reachin_core::leg_override::LegSide::Left => LegSide::Left,
        reachin_core::leg_override::LegSide::Right => LegSide::Right,
    });
    let mut neutral = recipe.clone();
    neutral.silhouette.thigh_squish = 0.0;
    let authored = &neutral.silhouette;
    if !(0.0..=0.9).contains(&authored.s_start) || !(0.0..=1.0).contains(&authored.s_end)
        || authored.s_end < (authored.s_start + 0.08).min(1.0) {
        return Err("invalid authored single-leg coverage; no implicit clamping".into());
    }
    let [s_start, s_end] = authored.coverage_bounds();
    if !s_start.is_finite() || !s_end.is_finite() || s_start >= s_end
        || (!neutral.silhouette.open_toe && s_start != 0.0) {
        return Err("unsupported single-leg coverage; closed toes must start at zero".into());
    }
    let body = BodySource::Bundled(neutral.pose.mannequin).load()?;
    let (p, n, i, j, w) = body.preview_mesh_override_with_squish_bands(&[])
        .ok_or("single-leg production requires a triangulated bundled reference body")?;
    let body_preview = build_override_body_mesh("ImportedBody_Preview", p, n, i, j, w);
    let min_y = body_preview.vertices.iter().map(|v| v.position[1]).fold(f32::INFINITY, f32::min);
    let max_y = body_preview.vertices.iter().map(|v| v.position[1]).fold(f32::NEG_INFINITY, f32::max);
    let height = (max_y - min_y).max(0.2);
    let tags: Vec<_> = body_preview.vertices.iter().map(bind_leg).collect();
    let mut receipt = SingleLegSource { side, body_vertex_ids: Vec::new(), body_triangle_ids: Vec::new(),
        toe_ridge_vertices: 0, toe_cap_vertices: 0 };
    let mut domain = GeneratedMesh { name: "SingleLegSource".into(), vertices: Vec::new(),
        quads: Vec::new(), indices: Vec::new(), squish_morph_deltas: Vec::new() };
    let mut used = vec![false; tags.len()];
    for (ti, tri) in body_preview.indices.as_chunks::<3>().0.iter().enumerate() {
        let sides = tri.map(|id| tags[id as usize]);
        if sides.iter().all(|&t| t == Some(requested)) {
            receipt.body_triangle_ids.push(ti as u32);
            for &id in tri { used[id as usize] = true; }
        } else if !sides.iter().all(|&t| t == Some(if requested == LegSide::Left { LegSide::Right } else { LegSide::Left })) {
            let ys = tri.map(|id| (body_preview.vertices[id as usize].position[1] - min_y) / height);
            let low = ys.into_iter().fold(f32::INFINITY, f32::min);
            let high = ys.into_iter().fold(f32::NEG_INFINITY, f32::max);
            if high >= s_start && low <= s_end {
                return Err(format!("shared or unresolved source triangle {ti} intersects single-leg coverage"));
            }
        }
    }
    let mut compact = vec![u32::MAX; tags.len()];
    for (id, use_vertex) in used.into_iter().enumerate() {
        if use_vertex {
            compact[id] = domain.vertices.len() as u32;
            domain.vertices.push(body_preview.vertices[id]);
            receipt.body_vertex_ids.push(id as u32);
        }
    }
    for &ti in &receipt.body_triangle_ids {
        let tri = body_preview.indices.as_chunks::<3>().0[ti as usize];
        domain.indices.extend(tri.map(|id| compact[id as usize]));
    }
    if domain.indices.is_empty() { return Err("no source triangles for selected side".into()); }
    let mut trace = BuildTrace::default();
    let mut cut_faces = reference.as_ref().map(|_| Vec::new());
    let lod0 = build_conformal_stocking_selected("Stocking_LOD0", &domain, None,
        s_start, s_end, 0.0014, neutral.silhouette.has_welt().then_some(s_end),
        Some(&mut trace), Some((requested, min_y, height)), cut_faces.as_mut());
    if let (Some(reference), Some(faces)) = (reference, cut_faces) {
        if faces.len() != lod0.tri_count() || s_start < 0.05 {
            return Err("actual LOD0 chart reference does not match source face count".into());
        }
        for face in faces {
            let source_triangle = receipt.body_triangle_ids[face.source_triangle as usize];
            let source_vertices = body_preview.indices.as_chunks::<3>().0[source_triangle as usize];
            // The compact selected triangle must retain the exact original
            // winding. A future reordering must update the reference explicitly.
            let compact_ids = domain.indices.as_chunks::<3>().0[face.source_triangle as usize];
            if compact_ids.map(|id| receipt.body_vertex_ids[id as usize]) != source_vertices {
                return Err("selected source triangle order changed".into());
            }
            reference.push(SourceFaceReference { source_triangle, source_vertices, barycentric: face.barycentric });
        }
    }
    if s_start < 0.05 {
        use crate::toe_closure::ConstructorSide;
        let expected = if requested == LegSide::Left { ConstructorSide::PositiveX } else { ConstructorSide::NegativeX };
        let [ridge] = trace.ridges.as_slice() else { return Err("selected closed toe has no unique constructed ridge".into()); };
        if ridge.side != expected || !ridge.source_chain_edges_present || ridge.vertices.len() < 2 || ridge.cap_vertices.is_empty() {
            return Err("selected toe ridge is incomplete or has the wrong source side".into());
        }
        receipt.toe_ridge_vertices = ridge.vertices.len();
        receipt.toe_cap_vertices = ridge.cap_vertices.len();
    }
    let surface = BodySurface::new(&body_preview);
    let envelope = PosedClearance::envelope(body.as_ref(), &body_preview, &lod0);
    let target1 = conformal_lod_target(lod0.tri_count(), 0.60);
    let target2 = conformal_lod_target(lod0.tri_count(), 0.35);
    let plan = plan_conformal_decimation_in_domain(&lod0, &surface, &envelope,
        [s_start, s_end], target2, true, None);
    let steps = lod0.tri_count().saturating_sub(target1).div_ceil(2).min(plan.len());
    let (lod1,lod2)=if let Some(retained)=retained {
        let lod1=apply_conformal_decimation_observed(&lod0,"Stocking_LOD1",&plan[..steps],
            destinations.as_mut().map(|d| &mut d[0]), Some(&mut retained.lod1));
        let lod2=apply_conformal_decimation_observed(&lod0,"Stocking_LOD2",&plan,
            destinations.as_mut().map(|d| &mut d[1]), Some(&mut retained.lod2));
        (lod1,lod2)
    } else {
        (apply_conformal_decimation(&lod0,"Stocking_LOD1",&plan[..steps],None),
            apply_conformal_decimation(&lod0,"Stocking_LOD2",&plan,None))
    };
    // Check exact copy identity before the per-LOD contact solve moves points.
    if let Some(maps) = destinations {
        for (map, lod) in maps.iter().zip([&lod1, &lod2]) {
            for (source, dest) in map.iter().enumerate() {
                if let Some(d) = dest && d.exact
                    && lod.vertices.get(d.vertex as usize).map(|v| v.position)
                        != Some(lod0.vertices[source].position)
                {
                    return Err("invalid single-leg decimation root".into());
                }
            }
        }
    }
    let mut assets = StockingAssetSet { contact: None, lod0, lod1, lod2, body_preview,
        accessories_lod0: Vec::new(), accessories_lod1: Vec::new(), accessories_lod2: Vec::new() };
    solve_assets_contact(&neutral, &mut assets);
    for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
        if mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3)
            || mesh.indices.iter().any(|&id| id as usize >= mesh.vertices.len())
            || mesh.vertices.iter().any(|v| bind_leg(v) != Some(requested)
                || !v.position.iter().chain(&v.normal).chain(&v.tangent).chain(&v.uv).all(|x| x.is_finite())
                || !v.s_param.is_finite() || !v.stretch.is_finite()
                || (v.weights.iter().sum::<f32>() - 1.0).abs() > 1e-4) {
            return Err(format!("{} contains unresolved ownership or invalid geometry", mesh.name));
        }
        let topology = crate::style_topology::inspect_single_leg_style_topology(mesh, &neutral.silhouette);
        if !topology.matches_style() { return Err(format!("{} invalid single-leg topology: {topology:?}", mesh.name)); }
    }
    Ok((assets, receipt))
}

pub(crate) fn solve_assets_contact(recipe: &Recipe, assets: &mut StockingAssetSet) {
    if let Some(p) = recipe.industrial.effective_tension_profile()
        && p.contact
        && let Some(r)=reachin_core::strain::Reference::from_recipe(recipe)
        && let Some(t)=p.table() {
        assets.contact=crate::contact::solve(&mut assets.lod0,r,&t);
        if assets.contact.is_some() {
            crate::contact::solve(&mut assets.lod1,r,&t);
            crate::contact::solve(&mut assets.lod2,r,&t);
        }
    }
}

fn build_unsolved(recipe:&Recipe,body:&dyn BodyProfile)->StockingAssetSet {
    build_unsolved_observed(recipe, body, None, None)
}

pub(crate) fn build_unsolved_observed(
    recipe: &Recipe, body: &dyn BodyProfile, diagnostic: Option<&mut ToeClosureDiagnostic>,
    cap: Option<&mut crate::toe_closure::CapMap>,
) -> StockingAssetSet {
    build_unsolved_with_provenance(recipe, body, diagnostic, cap, None, None, false)
}

fn build_simplification_map(
    raw_destinations: &[Option<LodDestination>],
    face_retentions: Vec<FaceRetention>,
    output_tri_count: usize,
) -> LodSimplificationMap {
    let mut output_face_origin = vec![None; output_tri_count];
    for (lod0_tri, fate) in face_retentions.iter().enumerate() {
        if let FaceRetention::Retained { output_triangle } = *fate
            && let Some(slot) = output_face_origin.get_mut(output_triangle as usize)
        {
            *slot = Some(lod0_tri as u32);
        }
    }
    let vertex_destinations = raw_destinations
        .iter()
        .map(|entry| {
            entry.map(|d| LodVertexDestination {
                vertex: d.vertex,
                exact: d.exact,
            })
        })
        .collect();
    LodSimplificationMap {
        vertex_destinations,
        face_retentions,
        output_face_origin,
    }
}

pub(crate) fn build_unsolved_with_provenance(
    recipe: &Recipe,
    body: &dyn BodyProfile,
    diagnostic: Option<&mut ToeClosureDiagnostic>,
    cap: Option<&mut crate::toe_closure::CapMap>,
    provenance_out: Option<&mut Option<AssetProvenance>>,
    material_trace: Option<&mut BuildTrace>,
    protect_toe: bool,
) -> StockingAssetSet {
    let sil = &recipe.silhouette;
    let [s_start, s_end] = sil.coverage_bounds();
    let cap_closed_toe = !sil.open_toe && s_start <= 1e-4;

    let squish_s_end = if sil.has_welt() { Some(s_end) } else { None };
    let squish_strength = sil.thigh_squish;

    let lod0_rings = sil.lod0_rings.clamp(12, 96) as usize;
    let lod0_segs = sil.lod0_segments.clamp(10, 64) as usize;

    let lod1_rings = (lod0_rings * 2 / 3).max(10);
    let lod1_segs = (lod0_segs * 2 / 3).max(8);

    let lod2_rings = (lod0_rings / 2).max(6);
    let lod2_segs = (lod0_segs / 2).max(6);

    let squish_bands = collect_squish_bands(recipe);
    let accessories_lod0 =
        generate_accessories_for_body(recipe, body, &squish_bands, AccessoryLod::Lod0);
    let accessories_lod1 =
        generate_accessories_for_body(recipe, body, &squish_bands, AccessoryLod::Lod1);
    let accessories_lod2 =
        generate_accessories_for_body(recipe, body, &squish_bands, AccessoryLod::Lod2);

    if let Some((positions, normals, indices, joints, weights)) =
        body.preview_mesh_override_with_squish_bands(&squish_bands)
    {
        let rest_override = if !squish_bands.is_empty() {
            body.preview_mesh_override_with_squish_bands(&[])
        } else {
            None
        };
        let unsquished_positions = rest_override.as_ref().map(|(p, _, _, _, _)| p.clone());
        let body_preview = build_override_body_mesh(
            "ImportedBody_Preview",
            positions,
            normals,
            indices,
            joints,
            weights,
        );
        let mut trace = diagnostic.as_ref().map(|_| BuildTrace::default());
        let lod0 = build_conformal_stocking_from_override(
            "Stocking_LOD0",
            &body_preview,
            unsquished_positions.as_deref(),
            s_start,
            s_end,
            0.0014,
            squish_s_end,
            trace.as_mut(),
        );
        // Compute decimation plans from the undeformed rest mesh so squished and
        // released endpoints share bit-identical topology, UVs, and skin weights.
        let rest_body = rest_override.map(|(p, n, i, j, w)| {
            build_override_body_mesh("RestBody", p, n, i, j, w)
        });
        let rest_lod0 = rest_body.as_ref().map(|rest_body| {
            build_conformal_stocking_from_override(
                "Stocking_LOD0_Rest",
                rest_body,
                None,
                s_start,
                s_end,
                0.0014,
                squish_s_end,
                None,
            )
        });
        let rest_garment = rest_lod0.as_ref().unwrap_or(&lod0);
        let rest_body = rest_body.as_ref().unwrap_or(&body_preview);
        let rest_surface = BodySurface::new(rest_body);
        let pose_envelope = PosedClearance::envelope(body, rest_body, rest_garment);
        let target1 = conformal_lod_target(rest_garment.tri_count(), 0.60);
        let target2 = conformal_lod_target(rest_garment.tri_count(), 0.35);
        let mut lod1_steps = rest_garment.tri_count().saturating_sub(target1).div_ceil(2);
        let bounds = [s_start, s_end];
        let plan = if protect_toe && let Some(trace) = trace.as_ref()
            && let pins = trace.toe_pins(rest_garment) && pins.iter().any(|p| *p)
        {
            // Keep the original medium-LOD edge cost cutoff. Spending the
            // saved toe collapses elsewhere would simplify knees earlier.
            let budget = plan_conformal_decimation(
                rest_garment, &rest_surface, &pose_envelope, bounds, target1,
            );
            let plan = plan_conformal_decimation_in_domain(
                rest_garment, &rest_surface, &pose_envelope, bounds, target2, false, Some(pins),
            );
            let cost = |&(a, b): &(u32, u32)| {
                (conformal::collapse_cost(rest_garment, a, b), a.min(b), a.max(b))
            };
            if let Some(last) = budget.last() {
                lod1_steps = plan.partition_point(|pair| cost(pair) <= cost(last)).min(lod1_steps);
            }
            plan
        } else {
            plan_conformal_decimation(
                rest_garment, &rest_surface, &pose_envelope, bounds, target2,
            )
        };
        let mut lod1_map = diagnostic.as_ref().map(|_| Vec::new());
        let mut lod2_map = diagnostic.as_ref().map(|_| Vec::new());
        let mut lod1_fates = provenance_out.as_ref().map(|_| Vec::new());
        let mut lod2_fates = provenance_out.as_ref().map(|_| Vec::new());
        let lod1 = apply_conformal_decimation_observed(
            &lod0,
            "Stocking_LOD1",
            &plan[..lod1_steps.min(plan.len())],
            lod1_map.as_mut(),
            lod1_fates.as_mut(),
        );
        let lod2 = apply_conformal_decimation_observed(
            &lod0,
            "Stocking_LOD2",
            &plan,
            lod2_map.as_mut(),
            lod2_fates.as_mut(),
        );
        if let (Some(provenance_out), Some(trace), Some(d1), Some(d2), Some(f1), Some(f2)) = (
            provenance_out,
            trace.as_ref(),
            lod1_map.as_deref(),
            lod2_map.as_deref(),
            lod1_fates,
            lod2_fates,
        ) {
            let mut cap_sides = vec![None; lod0.vertices.len()];
            for (vi, origin) in trace.clip_origins.iter().enumerate() {
                if let crate::toe_closure::ClipOrigin::Original { source_vertex, .. } = *origin
                    && let Some(ridge) = trace.ridges.iter().find(|r| r.cap_vertices.contains(&source_vertex))
                    && let Some(slot) = cap_sides.get_mut(vi)
                {
                    *slot = Some(ridge.side);
                }
            }
            let lod0_toe_cap_faces: Vec<bool> = lod0.indices.as_chunks::<3>().0.iter()
                .map(|tri| tri.iter().any(|&v| cap_sides.get(v as usize).is_some_and(Option::is_some)))
                .collect();
            *provenance_out = Some(AssetProvenance {
                lod1: Some(build_simplification_map(d1, f1, lod1.tri_count())),
                lod2: Some(build_simplification_map(d2, f2, lod2.tri_count())),
                lod0_toe_cap_faces,
                cap_source: Some(crate::toe_closure::CapSourceWitness {
                    sides: cap_sides,
                    // Filled after the ordinary static solve, in the actual exported source domain.
                    source_snapshot: [0; 32],
                }),
                toe_closure: ToeClosureDiagnostic::default(),
            });
        }
        if let (Some(diagnostic), Some(trace), Some(lod1_map), Some(lod2_map)) =
            (diagnostic, trace, lod1_map, lod2_map) {
            if let Some(cap) = cap {
                cap.capture(&trace, [&lod1_map, &lod2_map]);
            }
            if let Some(out) = material_trace {
                *out = trace;
            } else {
                *diagnostic = crate::toe_closure::observe(trace, [&lod0.indices, &lod1.indices, &lod2.indices],
                [&lod1_map, &lod2_map]);
            }
        }
        return StockingAssetSet {
            contact:None,
            lod0,
            lod1,
            lod2,
            body_preview,
            accessories_lod0,
            accessories_lod1,
            accessories_lod2,
        };
    }

    let lod0 = build_pair_mesh(MeshBuildParams {
        name: "Stocking_LOD0",
        body,
        s_start,
        s_end,
        rings: lod0_rings,
        segments: lod0_segs,
        normal_offset: 0.0016,
        squish_s_end,
        squish_strength,
        is_stocking: true,
        cap_closed_toe,
    });

    let lod1 = build_pair_mesh(MeshBuildParams {
        name: "Stocking_LOD1",
        body,
        s_start,
        s_end,
        rings: lod1_rings,
        segments: lod1_segs,
        normal_offset: 0.0020,
        squish_s_end,
        squish_strength,
        is_stocking: true,
        cap_closed_toe,
    });

    let lod2 = build_pair_mesh(MeshBuildParams {
        name: "Stocking_LOD2",
        body,
        s_start,
        s_end,
        rings: lod2_rings,
        segments: lod2_segs,
        normal_offset: 0.0024,
        squish_s_end,
        squish_strength,
        is_stocking: true,
        cap_closed_toe,
    });

    let body_preview = build_sculpted_body_preview_with_bands(body, squish_s_end, &squish_bands);

    if let Some(provenance_out) = provenance_out {
        let lod0_toe_cap_faces: Vec<bool> = lod0
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| {
                cap_closed_toe
                    && tri
                        .iter()
                        .any(|&v| lod0.vertices.get(v as usize).is_some_and(|vt| vt.s_param <= 1e-6))
            })
            .collect();
        *provenance_out = Some(AssetProvenance {
            lod1: None,
            lod2: None,
            lod0_toe_cap_faces,
            cap_source: None,
            toe_closure: ToeClosureDiagnostic::default(),
        });
    }

    StockingAssetSet {
        contact:None,
        lod0,
        lod1,
        lod2,
        body_preview,
        accessories_lod0,
        accessories_lod1,
        accessories_lod2,
    }
}
