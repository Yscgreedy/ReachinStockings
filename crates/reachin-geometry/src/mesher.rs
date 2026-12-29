use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use reachin_body::{BodyProfile, BodySource, LegSide, SquishBand, skeleton::bones};
use reachin_core::{GarmentCutTemplate, Recipe};

use crate::accessories::{
    AccessoryLod, AccessoryPartMesh, collect_squish_bands, generate_accessories_for_body,
};
use crate::conformal_clearance::{BodySurface, PosedClearance};
use crate::conformal_cut::{CutFace, clip_conformal_mesh, clip_conformal_mesh_observed, clip_conformal_mesh_with_faces};
use crate::toe_closure::{BuildTrace, LodDestination, ToeClosureDiagnostic};

/// Interleaved garment/body vertex format used by both `reachin-gpu` and `reachin-export`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GarmentVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub stretch: f32,
    pub s_param: f32,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Generated mesh with triangle indices, optional authored quads, and morph target deltas.
#[derive(Debug, Clone)]
pub struct GeneratedMesh {
    pub name: String,
    pub vertices: Vec<GarmentVertex>,
    pub quads: Vec<[u32; 4]>,
    pub indices: Vec<u32>,
    /// Per-vertex position delta for `BS_Stocking_ThighSquish`.
    pub squish_morph_deltas: Vec<[f32; 3]>,
}

impl GeneratedMesh {
    pub fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn quad_count(&self) -> usize {
        self.quads.len()
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }
}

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

/// Destination mapping for one LOD0 vertex under conformal edge-collapse
/// simplification. `exact` is false when the vertex collapsed into another root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodVertexDestination {
    pub vertex: u32,
    pub exact: bool,
}

/// Exact provenance emitted by edge-collapse simplification from LOD0 to a
/// lower LOD. Replaced triangles report `None` rather than guessing an origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LodSimplificationMap {
    pub vertex_destinations: Vec<Option<LodVertexDestination>>,
    pub face_retentions: Vec<FaceRetention>,
    pub output_face_origin: Vec<Option<u32>>,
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
    );
    solve_assets_contact(recipe, &mut assets);
    let mut provenance = prov_out.unwrap_or(AssetProvenance {
        lod1: None,
        lod2: None,
        lod0_toe_cap_faces: vec![false; assets.lod0.tri_count()],
        toe_closure: diagnostic.clone(),
    });
    provenance.toe_closure = diagnostic;
    (assets, provenance)
}

/// The compact source domain is selected from the original bundled reference rig
/// before garment offset, toe construction, clipping or LOD processing. IDs are
/// zero-based vertices and triangle ordinals in the loaded neutral reference body,
/// not post-clip garment IDs or a calibrated anatomical/corner chart.
#[derive(Debug, Clone)]
pub struct SingleLegSource {
    pub side: reachin_core::leg_override::LegSide,
    pub body_vertex_ids: Vec<u32>,
    pub body_triangle_ids: Vec<u32>,
    pub toe_ridge_vertices: usize,
    pub toe_cap_vertices: usize,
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

/// Source-face reference for an actual emitted LOD0 triangle. Both arrays use
/// the real output index-stream corner order; source IDs are original neutral
/// body vertex IDs in original face winding. The weights witness the offset
/// and cut construction before optional contact displacement, not a spatial
/// reconstruction on the final surface.
#[derive(Clone, Copy, Debug)]
pub struct SourceFaceReference {
    pub source_triangle: u32,
    pub source_vertices: [u32; 3],
    pub barycentric: [[f64; 3]; 3],
}

pub fn generate_single_leg_assets_with_reference(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
) -> Result<(StockingAssetSet, SingleLegSource, Vec<SourceFaceReference>), String> {
    let mut faces = Vec::new();
    let (assets, source) = generate_single_leg_assets_observed(recipe, side, Some(&mut faces), None)?;
    Ok((assets, source, faces))
}

/// Ordered LOD0 triangle fate during an actual edge-collapse replay. A
/// retained triangle keeps every original source root in its original corner
/// order. Replacement and collapse expose no destination chart address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceRetention {
    Retained { output_triangle: u32 },
    LostCollapsed,
    LostReplaced,
}

/// Additional opt-in LOD1/2 correspondence in LOD0 triangle order. Existing
/// LOD0 reference and ordinary mesh generation remain unchanged.
pub struct RetainedLodReference {
    pub lod1: Vec<FaceRetention>,
    pub lod2: Vec<FaceRetention>,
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
        [s_start, s_end], target2, true);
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
    cap: Option<&mut crate::toe_contact::CapMap>,
) -> StockingAssetSet {
    build_unsolved_with_provenance(recipe, body, diagnostic, cap, None)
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

fn build_unsolved_with_provenance(
    recipe: &Recipe,
    body: &dyn BodyProfile,
    diagnostic: Option<&mut ToeClosureDiagnostic>,
    cap: Option<&mut crate::toe_contact::CapMap>,
    provenance_out: Option<&mut Option<AssetProvenance>>,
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
        let plan = plan_conformal_decimation(
            rest_garment,
            &rest_surface,
            &pose_envelope,
            [s_start, s_end],
            target2,
        );
        let lod1_steps = rest_garment.tri_count().saturating_sub(target1).div_ceil(2);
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
            let mut is_toe_cap_vert = vec![false; lod0.vertices.len()];
            for (vi, origin) in trace.clip_origins.iter().enumerate() {
                if let crate::toe_closure::ClipOrigin::Original { source_vertex, .. } = *origin
                    && trace
                        .ridges
                        .iter()
                        .any(|r| r.cap_vertices.contains(&source_vertex))
                    && let Some(slot) = is_toe_cap_vert.get_mut(vi)
                {
                    *slot = true;
                }
            }
            let lod0_toe_cap_faces: Vec<bool> = lod0
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| tri.iter().any(|&v| is_toe_cap_vert.get(v as usize).copied().unwrap_or(false)))
                .collect();
            *provenance_out = Some(AssetProvenance {
                lod1: Some(build_simplification_map(d1, f1, lod1.tri_count())),
                lod2: Some(build_simplification_map(d2, f2, lod2.tri_count())),
                lod0_toe_cap_faces,
                toe_closure: ToeClosureDiagnostic::default(),
            });
        }
        if let (Some(diagnostic), Some(trace), Some(lod1_map), Some(lod2_map)) =
            (diagnostic, trace, lod1_map, lod2_map) {
            if let Some(cap) = cap {
                cap.capture(&trace, [&lod1_map, &lod2_map]);
            }
            *diagnostic = crate::toe_closure::observe(trace, [&lod0.indices, &lod1.indices, &lod2.indices],
                [&lod1_map, &lod2_map]);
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

/// Offset an imported body surface and clip it at the requested longitudinal bounds.
fn build_conformal_stocking_from_override(
    name: &str,
    body_preview: &GeneratedMesh,
    unsquished_positions: Option<&[Vec3]>,
    s_start: f32,
    s_end: f32,
    normal_offset: f32,
    squish_s_end: Option<f32>,
    trace: Option<&mut BuildTrace>,
) -> GeneratedMesh {
    build_conformal_stocking_selected(name, body_preview, unsquished_positions, s_start, s_end,
        normal_offset, squish_s_end, trace, None, None)
}

fn build_conformal_stocking_selected(
    name: &str,
    body_preview: &GeneratedMesh,
    unsquished_positions: Option<&[Vec3]>,
    s_start: f32,
    s_end: f32,
    normal_offset: f32,
    squish_s_end: Option<f32>,
    mut trace: Option<&mut BuildTrace>,
    selected: Option<(LegSide, f32, f32)>,
    faces: Option<&mut Vec<CutFace>>,
) -> GeneratedMesh {
    let ref_pos = |i: usize| -> Vec3 {
        unsquished_positions
            .filter(|u| u.len() == body_preview.vertices.len())
            .map_or_else(|| Vec3::from_array(body_preview.vertices[i].position), |u| u[i])
    };
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for i in 0..body_preview.vertices.len() {
        let p = ref_pos(i);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let height = if let Some((_, full_min_y, full_height)) = selected {
        min_y = full_min_y;
        full_height
    } else {
        (max_y - min_y).max(0.2)
    };

    // Estimate per-Y-slice leg centerlines (cx(y), cz(y)) across 32 vertical buckets
    // using the unsquished rest body so UVs, s_param, and clipped topology match
    // identically between squished and released endpoints.
    const UV_BUCKETS: usize = 32;
    let mut sum_l = vec![Vec3::ZERO; UV_BUCKETS];
    let mut cnt_l = vec![0u32; UV_BUCKETS];
    let mut sum_r = vec![Vec3::ZERO; UV_BUCKETS];
    let mut cnt_r = vec![0u32; UV_BUCKETS];
    for i in 0..body_preview.vertices.len() {
        let p = ref_pos(i);
        let s = ((p.y - min_y) / height).clamp(0.0, 0.999_99);
        let b = (s * UV_BUCKETS as f32) as usize;
        if selected.map_or(p.x > 0.005, |(side, _, _)| side == LegSide::Left) {
            sum_l[b] += p;
            cnt_l[b] += 1;
        } else if selected.map_or(p.x < -0.005, |(side, _, _)| side == LegSide::Right) {
            sum_r[b] += p;
            cnt_r[b] += 1;
        }
    }
    let resolve_centers = |sums: &[Vec3], cnts: &[u32], fallback_x: f32| -> Vec<[f32; 2]> {
        let mut out = vec![[fallback_x, 0.03]; UV_BUCKETS];
        let mut last: Option<[f32; 2]> = None;
        for b in 0..UV_BUCKETS {
            if cnts[b] > 0 {
                let c = sums[b] / cnts[b] as f32;
                let v = [c.x, c.z];
                out[b] = v;
                last = Some(v);
            } else if let Some(prev) = last {
                out[b] = prev;
            }
        }
        if let Some(first_idx) = cnts.iter().position(|&c| c > 0) {
            let first = out[first_idx];
            for slot in out.iter_mut().take(first_idx) {
                *slot = first;
            }
        }
        out
    };
    let centers_l = resolve_centers(&sum_l, &cnt_l, 0.095);
    let centers_r = resolve_centers(&sum_r, &cnt_r, -0.095);
    let sample_center = |centers: &[[f32; 2]], s: f32| -> [f32; 2] {
        let f = (s * UV_BUCKETS as f32 - 0.5).clamp(0.0, (UV_BUCKETS - 1) as f32);
        let i0 = f.floor() as usize;
        let i1 = (i0 + 1).min(UV_BUCKETS - 1);
        let t = f - i0 as f32;
        [
            centers[i0][0] + (centers[i1][0] - centers[i0][0]) * t,
            centers[i0][1] + (centers[i1][1] - centers[i0][1]) * t,
        ]
    };

    // Map each vertex to conformal offset position + cylindrical UV + realistic stretch.
    let mut base_verts: Vec<GarmentVertex> = Vec::with_capacity(body_preview.vertices.len());
    for (idx, v) in body_preview.vertices.iter().enumerate() {
        let p = Vec3::from_array(v.position);
        let rp = ref_pos(idx);
        let n = Vec3::from_array(v.normal).normalize_or(Vec3::Y);
        let s = ((rp.y - min_y) / height).clamp(0.0, 1.0);

        let is_left = selected.map_or(rp.x >= 0.0, |(side, _, _)| side == LegSide::Left);
        let [cx, cz] = if is_left {
            sample_center(&centers_l, s)
        } else {
            sample_center(&centers_r, s)
        };
        let side_sign = if is_left { 1.0 } else { -1.0 };

        // Compute cylindrical angle around per-slice leg center: theta=0 front (+Z), π rear (-Z).
        let dx = (rp.x - cx) * side_sign;
        let dz = rp.z - cz;
        let mut theta = dx.atan2(dz);
        if theta < 0.0 {
            theta += TAU;
        }
        let u = (theta / TAU).clamp(0.0, 1.0);

        // Build clean circumferential tangent orthogonal to normal.
        let t_raw = Vec3::new(theta.cos() * side_sign, 0.0, -theta.sin());
        let tangent = (t_raw - n * t_raw.dot(n)).normalize_or(Vec3::X);

        // Subtle elastic cuff thickness roll right beneath welt edge.
        let welt_lip = if squish_s_end.is_some() {
            let d = (s_end - s).max(0.0);
            0.00045 * (-(d / 0.022).powi(2)).exp()
        } else {
            0.0
        };

        let out_p = p + n * (normal_offset + welt_lip);

        // Realistic physical stretch profile increasing smoothly from ankle -> calf -> thigh.
        let stretch = (1.06 + 0.58 * smootherstep(0.16, 0.80, s)).clamp(0.95, 2.0);

        base_verts.push(GarmentVertex {
            position: out_p.to_array(),
            normal: n.to_array(),
            tangent: [tangent.x, tangent.y, tangent.z, side_sign],
            uv: [u, s],
            stretch,
            s_param: s,
            joints: v.joints,
            weights: v.weights,
        });
    }

    let ref_positions: Vec<Vec3> = (0..body_preview.vertices.len())
        .map(ref_pos)
        .collect();
    let (wrapped_verts, wrapped_indices) = if s_start < 0.05 {
        if let Some(trace) = trace.as_deref_mut() { trace.attempted_wrap = true; }
        crate::toe_box::wrap_forefoot_toe_box_in_domain(
            &base_verts,
            &ref_positions,
            &body_preview.indices,
            min_y,
            height,
            normal_offset,
            trace.as_deref_mut().map(|trace| &mut trace.ridges),
            selected.map(|(side, _, _)| side),
        )
    } else {
        (base_verts, body_preview.indices.clone())
    };
    let (vertices, indices) = if let Some(faces) = faces {
        clip_conformal_mesh_with_faces(&wrapped_verts, &wrapped_indices, [s_start, s_end],
            trace.map(|t| &mut t.clip_origins), Some(faces))
    } else if let Some(trace) = trace {
        clip_conformal_mesh_observed(&wrapped_verts, &wrapped_indices, [s_start, s_end], Some(&mut trace.clip_origins))
    } else {
        clip_conformal_mesh(&wrapped_verts, &wrapped_indices, [s_start, s_end])
    };
    let squish_morph_deltas = if let Some(unsq) = unsquished_positions
        && unsq.len() == body_preview.vertices.len()
        && unsq
            .iter()
            .zip(&body_preview.vertices)
            .any(|(u, v)| u.distance_squared(Vec3::from_array(v.position)) > 1e-10)
    {
        // Signal non-zero squish deformation so the exporter computes exact endpoint deltas.
        let mut deltas = vec![[0.0, 0.0, 0.0]; vertices.len()];
        if let Some(first) = deltas.first_mut() {
            *first = [0.0, 1e-5, 0.0];
        }
        deltas
    } else {
        vec![[0.0, 0.0, 0.0]; vertices.len()]
    };

    let mut out = GeneratedMesh {
        name: name.to_string(),
        vertices,
        quads: Vec::new(),
        indices,
        squish_morph_deltas,
    };
    if s_start < 0.05 {
        recompute_smooth_normals(&mut out);
    }
    out
}

fn conformal_lod_target(triangles: usize, ratio: f32) -> usize {
    ((triangles as f32 * ratio).round() as usize).max(200)
}

/// Plan a deterministic, seam- and boundary-preserving edge-collapse sequence
/// on a conformal triangle mesh.
fn plan_conformal_decimation(
    mesh: &GeneratedMesh,
    body: &BodySurface,
    pose_envelope: &[PosedClearance],
    bounds: [f32; 2],
    target_tris: usize,
) -> Vec<(u32, u32)> {
    plan_conformal_decimation_in_domain(mesh, body, pose_envelope, bounds, target_tris, false)
}

fn plan_conformal_decimation_in_domain(
    mesh: &GeneratedMesh,
    body: &BodySurface,
    pose_envelope: &[PosedClearance],
    bounds: [f32; 2],
    target_tris: usize,
    single_side: bool,
) -> Vec<(u32, u32)> {
    let vcount = mesh.vertices.len();
    let tcount = mesh.tri_count();
    if tcount <= target_tris || vcount < 6 {
        return Vec::new();
    }

    // Build initial triangle list & edge counts.
    let mut tris: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    let mut tri_alive = vec![true; tris.len()];
    let mut vert_tris: Vec<Vec<usize>> = vec![Vec::new(); vcount];
    let mut edge_counts: HashMap<(u32, u32), usize> = HashMap::new();
    let mut pinned = vec![false; vcount];

    for (ti, tri) in tris.iter().enumerate() {
        for &vi in tri {
            vert_tris[vi as usize].push(ti);
            let s = mesh.vertices[vi as usize].s_param;
            if (s - bounds[0]).abs() <= 1e-4 || (s - bounds[1]).abs() <= 1e-4 {
                pinned[vi as usize] = true;
            }
        }
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let key = (a.min(b), a.max(b));
            *edge_counts.entry(key).or_default() += 1;
            let ua = mesh.vertices[a as usize].uv[0];
            let ub = mesh.vertices[b as usize].uv[0];
            if (ua - ub).abs() > 0.25 {
                pinned[a as usize] = true;
                pinned[b as usize] = true;
            }
        }
    }
    for (&(a, b), &count) in &edge_counts {
        if count != 2 {
            pinned[a as usize] = true;
            pinned[b as usize] = true;
        }
    }

    let edge_cost = |a: u32, b: u32| -> u32 {
        let va = &mesh.vertices[a as usize];
        let vb = &mesh.vertices[b as usize];
        let pa = Vec3::from_array(va.position);
        let pb = Vec3::from_array(vb.position);
        let na = Vec3::from_array(va.normal).normalize_or(Vec3::Y);
        let nb = Vec3::from_array(vb.normal).normalize_or(Vec3::Y);
        let len = pa.distance(pb);
        let curv = 1.0 + 2.0 * (1.0 - na.dot(nb).clamp(-1.0, 1.0));
        (len * curv).to_bits()
    };

    let mut heap: BinaryHeap<Reverse<(u32, u32, u32)>> = BinaryHeap::with_capacity(edge_counts.len());
    for (&(a, b), &count) in &edge_counts {
        if count == 2 && !(pinned[a as usize] && pinned[b as usize]) {
            heap.push(Reverse((edge_cost(a, b), a, b)));
        }
    }

    let mut alive_vert = vec![true; vcount];
    let mut alive_tris = tcount;
    let mut plan: Vec<(u32, u32)> = Vec::new();
    let mut nbr_u: HashSet<u32> = HashSet::new();
    let mut nbr_v: HashSet<u32> = HashSet::new();

    while alive_tris > target_tris {
        let Some(Reverse((_, a, b))) = heap.pop() else {
            break;
        };
        if !alive_vert[a as usize] || !alive_vert[b as usize] || a == b {
            continue;
        }
        let (drop_v, keep_v) = if pinned[a as usize] && !pinned[b as usize] {
            (b, a)
        } else if !pinned[a as usize] {
            (a, b)
        } else {
            continue;
        };
        if pinned[drop_v as usize] {
            continue;
        }

        // Prevent merging across leg sides.
        let p_drop = Vec3::from_array(mesh.vertices[drop_v as usize].position);
        let p_keep = Vec3::from_array(mesh.vertices[keep_v as usize].position);
        if !single_side && (p_drop.x > 1e-4) != (p_keep.x > 1e-4) && p_drop.x.abs() > 1e-4 && p_keep.x.abs() > 1e-4
        {
            continue;
        }

        // Verify edge still exists in exactly 2 live triangles and collect neighbors.
        nbr_u.clear();
        nbr_v.clear();
        let mut shared_tris = 0usize;
        for &ti in &vert_tris[drop_v as usize] {
            if !tri_alive[ti] {
                continue;
            }
            let tri = tris[ti];
            let has_keep = tri[0] == keep_v || tri[1] == keep_v || tri[2] == keep_v;
            if has_keep {
                shared_tris += 1;
            }
            for &x in &tri {
                if x != drop_v {
                    nbr_u.insert(x);
                }
            }
        }
        if shared_tris != 2 {
            continue;
        }
        for &ti in &vert_tris[keep_v as usize] {
            if !tri_alive[ti] {
                continue;
            }
            for &x in &tris[ti] {
                if x != keep_v {
                    nbr_v.insert(x);
                }
            }
        }
        // Manifold link condition: exactly 2 common neighbors for an interior edge.
        let common = nbr_u.intersection(&nbr_v).count();
        if common != 2 {
            continue;
        }

        // Prevent normal inversions or degenerate triangles after moving drop_v -> keep_v.
        let mut ok = true;
        for &ti in &vert_tris[drop_v as usize] {
            if !tri_alive[ti] {
                continue;
            }
            let tri = tris[ti];
            let old_p = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
            let blocked = || {
                body.blocks_collapse(old_p, p_keep)
                    || pose_envelope
                        .iter()
                        .any(|guard| guard.blocks_collapse(tri, keep_v))
            };
            if tri.contains(&keep_v) {
                if blocked() {
                    ok = false;
                    break;
                }
                continue;
            }
            let new_p = tri.map(|i| {
                let id = if i == drop_v { keep_v } else { i };
                Vec3::from_array(mesh.vertices[id as usize].position)
            });
            let old_n = (old_p[1] - old_p[0]).cross(old_p[2] - old_p[0]);
            let new_n = (new_p[1] - new_p[0]).cross(new_p[2] - new_p[0]);
            let old_len2 = old_n.length_squared();
            let new_len2 = new_n.length_squared();
            if new_len2 < 1e-12 || old_len2 < 1e-12 {
                ok = false;
                break;
            }
            if old_n.dot(new_n) <= 0.25 * (old_len2 * new_len2).sqrt() {
                ok = false;
                break;
            }
            let old_uv = tri.map(|i| glam::Vec2::from_array(mesh.vertices[i as usize].uv));
            let new_uv = tri.map(|i| {
                let id = if i == drop_v { keep_v } else { i };
                glam::Vec2::from_array(mesh.vertices[id as usize].uv)
            });
            let old_uv_area = (old_uv[1] - old_uv[0]).perp_dot(old_uv[2] - old_uv[0]);
            let new_uv_area = (new_uv[1] - new_uv[0]).perp_dot(new_uv[2] - new_uv[0]);
            if new_uv_area.abs() < 1e-8 || old_uv_area * new_uv_area <= 0.0 || blocked() {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }

        // Commit collapse: drop_v -> keep_v.
        alive_vert[drop_v as usize] = false;
        let old_list = std::mem::take(&mut vert_tris[drop_v as usize]);
        for ti in old_list {
            if !tri_alive[ti] {
                continue;
            }
            let tri = &mut tris[ti];
            if tri[0] == keep_v || tri[1] == keep_v || tri[2] == keep_v {
                tri_alive[ti] = false;
                alive_tris -= 1;
            } else {
                for slot in tri.iter_mut() {
                    if *slot == drop_v {
                        *slot = keep_v;
                    }
                }
                vert_tris[keep_v as usize].push(ti);
            }
        }
        plan.push((drop_v, keep_v));
    }

    plan
}

/// Replay a deterministic edge-collapse plan on `mesh`, compacting surviving
/// vertices while leaving their positions on the same fitted surface.
fn apply_conformal_decimation(mesh: &GeneratedMesh, name: &str, plan: &[(u32, u32)], map: Option<&mut Vec<Option<LodDestination>>>) -> GeneratedMesh {
    apply_conformal_decimation_observed(mesh,name,plan,map,None)
}

fn apply_conformal_decimation_observed(mesh: &GeneratedMesh, name: &str, plan: &[(u32, u32)],
    map: Option<&mut Vec<Option<LodDestination>>>, mut face_map:Option<&mut Vec<FaceRetention>>,
) -> GeneratedMesh {
    if plan.is_empty() {
        if let Some(map) = map {
            map.resize(mesh.vertices.len(), None);
            for &vertex in &mesh.indices { map[vertex as usize] = Some(LodDestination { vertex, exact: true }); }
        }
        if let Some(faces)=face_map {
            faces.extend(mesh.indices.as_chunks::<3>().0.iter().enumerate().map(|(i,tri)|{
                if tri[0]==tri[1]||tri[1]==tri[2]||tri[2]==tri[0]{FaceRetention::LostCollapsed}
                else{FaceRetention::Retained{output_triangle:i as u32}}
            }));
        }
        return GeneratedMesh {
            name: name.into(),
            ..mesh.clone()
        };
    }
    let mut parent: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    for &(drop_v, keep_v) in plan {
        parent[drop_v as usize] = keep_v;
    }
    let resolve = |mut v: u32, parent: &[u32]| -> u32 {
        while parent[v as usize] != v {
            v = parent[v as usize];
        }
        v
    };

    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut vertices: Vec<GarmentVertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::with_capacity(mesh.indices.len());
    let has_squish = mesh
        .squish_morph_deltas
        .iter()
        .flatten()
        .any(|&d| d != 0.0);

    for tri in mesh.indices.as_chunks::<3>().0 {
        let a = resolve(tri[0], &parent);
        let b = resolve(tri[1], &parent);
        let c = resolve(tri[2], &parent);
        let collapsed=a==b||b==c||c==a;
        if let Some(faces)=face_map.as_deref_mut(){
            let fate=if collapsed{FaceRetention::LostCollapsed}
                else if [a,b,c]==*tri{FaceRetention::Retained{output_triangle:(indices.len()/3) as u32}}
                else{FaceRetention::LostReplaced};
            faces.push(fate);
        }
        if collapsed {continue;}
        for orig in [a, b, c] {
            let new_idx = *remap.entry(orig).or_insert_with(|| {
                let id = vertices.len() as u32;
                vertices.push(mesh.vertices[orig as usize]);
                id
            });
            indices.push(new_idx);
        }
    }

    if let Some(map) = map {
        map.extend((0..mesh.vertices.len() as u32).map(|source| {
            let root = resolve(source, &parent);
            remap.get(&root).map(|&vertex| LodDestination { vertex, exact: root == source })
        }));
    }
    let mut squish_morph_deltas = vec![[0.0, 0.0, 0.0]; vertices.len()];
    if has_squish && let Some(first) = squish_morph_deltas.first_mut() {
        *first = [0.0, 1e-5, 0.0];
    }

    let mut out = GeneratedMesh {
        name: name.to_string(),
        vertices,
        quads: Vec::new(),
        indices,
        squish_morph_deltas,
    };
    recompute_smooth_normals(&mut out);
    out
}

/// Construct a `GeneratedMesh` directly from a high-resolution external body mesh override.
fn build_override_body_mesh(
    name: &str,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    indices: Vec<u32>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
) -> GeneratedMesh {
    let vcount = positions.len();
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for p in &positions {
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let height = (max_y - min_y).max(0.2);

    let mut vertices = Vec::with_capacity(vcount);
    for (i, &p) in positions.iter().enumerate() {
        let n = normals.get(i).copied().unwrap_or(Vec3::Y).normalize_or(Vec3::Y);
        let fallback_up = if n.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let t = fallback_up.cross(n).normalize_or(Vec3::X);
        let s_param = ((p.y - min_y) / height).clamp(0.0, 1.0);
        let j = joints.get(i).copied().unwrap_or([bones::PELVIS as u16, 0, 0, 0]);
        let mut w = weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
        let wsum: f32 = w.iter().sum();
        if wsum > 1e-6 {
            for val in &mut w {
                *val /= wsum;
            }
        } else {
            w = [1.0, 0.0, 0.0, 0.0];
        }

        vertices.push(GarmentVertex {
            position: p.to_array(),
            normal: n.to_array(),
            tangent: [t.x, t.y, t.z, 1.0],
            uv: [0.5, s_param],
            stretch: 1.0,
            s_param,
            joints: j,
            weights: w,
        });
    }

    let squish_morph_deltas = vec![[0.0, 0.0, 0.0]; vcount];
    GeneratedMesh {
        name: name.to_string(),
        vertices,
        quads: Vec::new(),
        indices,
        squish_morph_deltas,
    }
}

/// Evaluate a smooth, continuous, hourglass lower-torso position `(x, y, z)`
/// with rounded feminine hips, iliac crests, subtle lower abdomen, twin sculpted gluteal cheeks,
/// gentle gluteal cleft, and lumbar lower-back curve.
/// `y_t ∈ [0, 1]` spans from crotch/upper-thigh join (`y_start`) to waist top (`y_waist`).
/// `phi ∈ [0, 2π)`: `0` = front midline (+Z), `π/2` = left outer hip (+X), `π` = back midline (-Z),
/// `3π/2` = right outer hip (-X).
fn eval_sculpted_torso(y_t: f32, phi: f32, y_start: f32, y_waist: f32) -> Vec3 {
    let t = y_t.clamp(0.0, 1.0);
    let y = lerp(y_start, y_waist, t);

    let sin_p = phi.sin();
    let cos_p = phi.cos();
    let front = cos_p.max(0.0);
    let back = (-cos_p).max(0.0);
    let side_abs = sin_p.abs();

    // Hourglass width profile: generous rounded hip/trochanter tapering smoothly to slim waist.
    let hip_bell = gaussian(t, 0.30, 0.28);
    let iliac_soft = gaussian(t, 0.66, 0.18);
    let waist_t = smootherstep(0.32, 1.0, t);
    let rx = lerp(0.160, 0.128, waist_t) + 0.015 * hip_bell + 0.004 * iliac_soft;

    // Front (+Z) and back (-Z) depths.
    let front_z = lerp(0.095, 0.084, waist_t) + 0.008 * gaussian(t, 0.42, 0.26);
    let back_z = lerp(0.108, 0.094, waist_t) + 0.018 * gaussian(t, 0.32, 0.26);
    let lumbar_in = 0.012 * gaussian(t, 0.88, 0.18);
    let z_radius = lerp(back_z - lumbar_in, front_z, smootherstep(-0.55, 0.55, cos_p));

    // Slightly flatter lower-back/front torso center shifting gently with natural posture.
    let center_z = lerp(-0.004, -0.008, waist_t);

    // Subtle lower abdomen contour anteriorly (+Z).
    let lower_abdomen = 0.007 * gaussian(t, 0.50, 0.24) * front.powf(1.5) * (1.0 - 0.3 * side_abs);

    // Twin sculpted gluteal cheeks posteriorly (-Z) with a gentle smooth cleft at midline x = 0.
    // Peak cheek fullness around |sin_p| ≈ 0.48, t ≈ 0.32 (y ≈ 0.89m).
    let cheek_lat = gaussian(side_abs, 0.46, 0.27);
    let cheek_vert = gaussian(t, 0.30, 0.23);
    let glute_cheek = 0.029 * cheek_vert * back.powf(1.25) * cheek_lat;

    // Gentle gluteal cleft (smooth rounded trough, never a knife cut).
    let cleft = 0.011 * gaussian(side_abs, 0.0, 0.12) * gaussian(t, 0.30, 0.24) * back.powf(1.6);

    // Slight infragluteal rounding transitioning smoothly down toward back of thighs.
    let x = rx * sin_p * (1.0 + 0.03 * hip_bell * (1.0 - cos_p.abs()));
    let z = center_z + z_radius * cos_p + lower_abdomen - glute_cheek + cleft;

    Vec3::new(x, y, z)
}

/// Build the unified, seamless, porcelain-smooth sculpted lower-body preview mannequin:
/// - Both sculpted legs & asymmetric feet (`s ∈ [0, s_split]`, watertight closed toe fans)
/// - Unified continuous upper pelvis / glutes / abdomen / waist torso (`s ∈ [s_split, 1.0]`)
/// - Rounded organic crotch/perineum arch bridge (eliminating the sharp inverted-V slit)
/// - Smooth rounded dress-form waist bevel & cap
/// - Position-welded area-weighted smooth vertex normals
fn build_sculpted_body_preview_with_bands(
    body: &dyn BodyProfile,
    squish_s_end: Option<f32>,
    squish_bands: &[SquishBand],
) -> GeneratedMesh {
    let segments: usize = 36; // Even for clean front/back midline split.
    let half = segments / 2;
    let s_split = 0.835f32;
    let leg_rings = build_adaptive_s_rings(0.0, s_split, 48, squish_s_end);
    let cols = segments + 1;
    let rows = leg_rings.len();

    let mut vertices = Vec::with_capacity(2 * rows * cols + 900);
    let mut quads = Vec::with_capacity(2 * (rows - 1) * segments + 800);
    let mut indices = Vec::with_capacity(2 * (rows - 1) * segments * 6 + 4800);
    let mut squish_morph_deltas = Vec::with_capacity(2 * rows * cols + 900);

    // Track top ring indices of both legs (r = rows - 1).
    let mut left_top_base = 0u32;
    let mut right_top_base = 0u32;

    for side in [LegSide::Left, LegSide::Right] {
        let base_vertex = vertices.len() as u32;

        for (r_idx, &s) in leg_rings.iter().enumerate() {
            let is_toe_ring = r_idx == 0;
            let toe_apex = if is_toe_ring {
                let apex_sample = body.sample_leg_with_squish_bands(side, 0.0, 0.0, squish_bands);
                Some(apex_sample.position)
            } else {
                None
            };

            for c in 0..cols {
                let u = c as f32 / segments as f32;
                let theta = u * TAU;
                let sample = body.sample_leg_with_squish_bands(side, s, theta, squish_bands);
                let unsquished = body.sample_leg(side, s, theta, None, 0.0);

                let (pos, normal, delta) = if let Some(apex) = toe_apex {
                    (apex, Vec3::Z, Vec3::ZERO)
                } else {
                    (
                        sample.position,
                        sample.normal,
                        sample.position - unsquished.position,
                    )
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

        // Connect adjacent leg rings starting from ring 1 (ring 0 uses explicit apex fan).
        for r in 1..(rows - 1) {
            for c in 0..segments {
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

        // Watertight toe apex fan.
        let apex_sample = body.sample_leg_with_squish_bands(side, 0.0, 0.0, squish_bands);
        let apex_idx = vertices.len() as u32;
        let handedness = match side {
            LegSide::Left => 1.0,
            LegSide::Right => -1.0,
        };
        vertices.push(GarmentVertex {
            position: apex_sample.position.to_array(),
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, handedness],
            uv: [0.5, 0.0],
            stretch: apex_sample.stretch,
            s_param: 0.0,
            joints: apex_sample.joints,
            weights: apex_sample.weights,
        });
        squish_morph_deltas.push([0.0, 0.0, 0.0]);

        let ring1_base = base_vertex + cols as u32;
        for c in 0..segments {
            let a = ring1_base + c as u32;
            let b = a + 1;
            match side {
                LegSide::Left => indices.extend_from_slice(&[apex_idx, b, a]),
                LegSide::Right => indices.extend_from_slice(&[apex_idx, a, b]),
            }
        }

        let top_base = base_vertex + ((rows - 1) * cols) as u32;
        match side {
            LegSide::Left => left_top_base = top_base,
            LegSide::Right => right_top_base = top_base,
        }
    }

    // Build outer hip-to-waist loop matching the exact outer arcs of Left and Right legs:
    // k = 0..=half:         Left outer arc  (front -> +X hip -> back)
    // k = half+1..=seg+1:   Right outer arc (back -> -X hip -> front)
    let torso_loop_len = segments + 2;
    let mut base_loop_idx = Vec::with_capacity(torso_loop_len);
    let mut base_loop_pos = Vec::with_capacity(torso_loop_len);
    let mut base_loop_phi = Vec::with_capacity(torso_loop_len);

    for k in 0..=half {
        let idx = left_top_base + k as u32;
        base_loop_idx.push(idx);
        base_loop_pos.push(Vec3::from_array(vertices[idx as usize].position));
        base_loop_phi.push(k as f32 / half as f32 * std::f32::consts::PI);
    }
    for k in (0..=half).rev() {
        let idx = right_top_base + k as u32;
        base_loop_idx.push(idx);
        base_loop_pos.push(Vec3::from_array(vertices[idx as usize].position));
        let phi = std::f32::consts::PI + (half - k) as f32 / half as f32 * std::f32::consts::PI;
        base_loop_phi.push(phi);
    }

    // Compute exact seam height from legs and waist height from body profile.
    let y_start = base_loop_pos.iter().map(|p| p.y).sum::<f32>() / base_loop_pos.len() as f32;
    let y_waist = body
        .sample_leg(LegSide::Left, 1.0, 0.0, None, 0.0)
        .position
        .y
        .max(y_start + 0.18);

    // Extrude unified continuous pelvis -> hips -> glutes -> waist rings.
    let torso_rings = 18usize;
    let mut prev_ring = base_loop_idx;
    let mut waist_ring_pos = Vec::with_capacity(torso_loop_len);

    for r in 1..=torso_rings {
        let t = r as f32 / torso_rings as f32;
        let blend_from_legs = smootherstep(0.0, 0.34, t);
        let s_param = lerp(s_split, 1.0, t);
        let mut curr_ring = Vec::with_capacity(torso_loop_len);

        for k in 0..torso_loop_len {
            let phi = base_loop_phi[k];
            let target = eval_sculpted_torso(t, phi, y_start, y_waist);
            // Smoothly morph directly from actual leg top vertices into the unified sculpted torso.
            let pos = if t < 0.34 {
                let leg_lift = Vec3::new(base_loop_pos[k].x, target.y, base_loop_pos[k].z);
                leg_lift.lerp(target, blend_from_legs)
            } else {
                target
            };

            if r == torso_rings {
                waist_ring_pos.push(pos);
            }

            // Smooth pelvis/thigh skin weights across the lower torso.
            let pelvis = bones::PELVIS as u16;
            let thigh_l = bones::THIGH_L as u16;
            let thigh_r = bones::THIGH_R as u16;
            let w_pelvis = smootherstep(0.0, 0.55, t);
            let w_rem = 1.0 - w_pelvis;
            let side_w = smootherstep(-0.06, 0.06, pos.x);
            let (joints, weights) = (
                [pelvis, thigh_l, thigh_r, pelvis],
                [w_pelvis, w_rem * side_w, w_rem * (1.0 - side_w), 0.0],
            );

            let idx = vertices.len() as u32;
            vertices.push(GarmentVertex {
                position: pos.to_array(),
                normal: [phi.sin(), 0.0, phi.cos()],
                tangent: [phi.cos(), 0.0, -phi.sin(), 1.0],
                uv: [phi / TAU, s_param],
                stretch: 1.0,
                s_param,
                joints,
                weights,
            });
            squish_morph_deltas.push([0.0, 0.0, 0.0]);
            curr_ring.push(idx);
        }

        for k in 0..torso_loop_len {
            let kn = (k + 1) % torso_loop_len;
            let i0 = prev_ring[k];
            let i1 = prev_ring[kn];
            let i2 = curr_ring[kn];
            let i3 = curr_ring[k];
            quads.push([i0, i1, i2, i3]);
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
        prev_ring = curr_ring;
    }

    // Smooth rounded dress-form waist bevel & top cap (closes cleanly at center pole x = 0).
    let waist_center_z =
        waist_ring_pos.iter().map(|p| p.z).sum::<f32>() / waist_ring_pos.len() as f32;
    let waist_center = Vec3::new(0.0, y_waist, waist_center_z);
    let cap_height = 0.022f32;
    let bevel_steps = 4usize;

    for step in 1..=bevel_steps {
        let bt = step as f32 / bevel_steps as f32;
        let angle = bt * (std::f32::consts::FRAC_PI_2 * 0.92);
        let rad_scale = angle.cos();
        let dy = cap_height * angle.sin();
        let mut curr_ring = Vec::with_capacity(torso_loop_len);

        for (k, &base_p) in waist_ring_pos.iter().enumerate() {
            let offset = Vec3::new(base_p.x - waist_center.x, 0.0, base_p.z - waist_center.z);
            let pos = Vec3::new(
                waist_center.x + offset.x * rad_scale,
                y_waist + dy,
                waist_center.z + offset.z * rad_scale,
            );
            let idx = vertices.len() as u32;
            vertices.push(GarmentVertex {
                position: pos.to_array(),
                normal: [0.0, 1.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [k as f32 / torso_loop_len as f32, 1.0],
                stretch: 1.0,
                s_param: 1.0,
                joints: [bones::PELVIS as u16, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            });
            squish_morph_deltas.push([0.0, 0.0, 0.0]);
            curr_ring.push(idx);
        }

        for k in 0..torso_loop_len {
            let kn = (k + 1) % torso_loop_len;
            let i0 = prev_ring[k];
            let i1 = prev_ring[kn];
            let i2 = curr_ring[kn];
            let i3 = curr_ring[k];
            quads.push([i0, i1, i2, i3]);
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
        prev_ring = curr_ring;
    }

    // Center pole closing the waist dress-form dome at x = 0.0.
    let pole_idx = vertices.len() as u32;
    vertices.push(GarmentVertex {
        position: [0.0, y_waist + cap_height, waist_center_z],
        normal: [0.0, 1.0, 0.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv: [0.5, 1.0],
        stretch: 1.0,
        s_param: 1.0,
        joints: [bones::PELVIS as u16, 0, 0, 0],
        weights: [1.0, 0.0, 0.0, 0.0],
    });
    squish_morph_deltas.push([0.0, 0.0, 0.0]);
    for k in 0..torso_loop_len {
        let kn = (k + 1) % torso_loop_len;
        indices.extend_from_slice(&[prev_ring[k], prev_ring[kn], pole_idx]);
    }

    // Organic rounded crotch / perineum saddle bridge connecting inner thigh arcs smoothly.
    // Bridges left inner arc (c = half..=segments) to right inner arc (c = half..=segments).
    let arch_rows = 4usize;
    let inner_len = half + 1;
    let mut grid: Vec<Vec<u32>> = Vec::with_capacity(arch_rows + 1);

    for a in 0..=arch_rows {
        let t_arch = a as f32 / arch_rows as f32;
        if a == 0 {
            grid.push((0..inner_len).map(|k| left_top_base + (half + k) as u32).collect());
        } else if a == arch_rows {
            grid.push((0..inner_len).map(|k| right_top_base + (half + k) as u32).collect());
        } else {
            let mut row = Vec::with_capacity(inner_len);
            for k in 0..inner_len {
                let p_l = Vec3::from_array(vertices[(left_top_base + (half + k) as u32) as usize].position);
                let p_r = Vec3::from_array(vertices[(right_top_base + (half + k) as u32) as usize].position);
                let arc_u = k as f32 / half as f32; // 0 = back, 1 = front
                let arch_lift = 0.018 * (std::f32::consts::PI * t_arch).sin()
                    * (0.55 + 0.45 * (std::f32::consts::PI * arc_u).sin());
                let pos = p_l.lerp(p_r, t_arch) + Vec3::Y * arch_lift;

                let idx = vertices.len() as u32;
                let w_r = smootherstep(0.0, 1.0, t_arch);
                let w_pelvis = 0.35 * (std::f32::consts::PI * t_arch).sin();
                let w_rem = 1.0 - w_pelvis;
                vertices.push(GarmentVertex {
                    position: pos.to_array(),
                    normal: [0.0, -1.0, 0.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [t_arch, s_split],
                    stretch: 1.0,
                    s_param: s_split,
                    joints: [
                        bones::PELVIS as u16,
                        bones::THIGH_L as u16,
                        bones::THIGH_R as u16,
                        bones::PELVIS as u16,
                    ],
                    weights: [w_pelvis, w_rem * (1.0 - w_r), w_rem * w_r, 0.0],
                });
                squish_morph_deltas.push([0.0, 0.0, 0.0]);
                row.push(idx);
            }
            grid.push(row);
        }
    }

    for a in 0..arch_rows {
        for k in 0..half {
            let i0 = grid[a][k];
            let i1 = grid[a][k + 1];
            let i2 = grid[a + 1][k + 1];
            let i3 = grid[a + 1][k];
            // Winding produces downward-facing (-Y) outward normals across the crotch saddle.
            quads.push([i0, i1, i2, i3]);
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
    }

    let mut mesh = GeneratedMesh {
        name: "ReferenceBody_Lower".to_string(),
        vertices,
        quads,
        indices,
        squish_morph_deltas,
    };

    // Smoothly blend pelvis/thigh skin weights across the torso junction without
    // displacing positions away from the stocking's conformal surface.
    smooth_pelvis_weights(&mut mesh, 0.78, 0.90);
    recompute_smooth_normals(&mut mesh);
    mesh
}

/// Blend skin weights smoothly between `pelvis`, `thigh_l`, and `thigh_r` across `[s_min, s_max]`.
fn smooth_pelvis_weights(mesh: &mut GeneratedMesh, s_min: f32, s_max: f32) {
    for v in &mut mesh.vertices {
        if v.s_param < s_min || v.s_param > s_max {
            continue;
        }
        let w_pelvis = smootherstep(s_min, s_max, v.s_param);
        let w_rem = 1.0 - w_pelvis;
        let side_l = smootherstep(-0.07, 0.07, v.position[0]);
        v.joints = [
            bones::PELVIS as u16,
            bones::THIGH_L as u16,
            bones::THIGH_R as u16,
            bones::PELVIS as u16,
        ];
        v.weights = [w_pelvis, w_rem * side_l, w_rem * (1.0 - side_l), 0.0];
    }
}

/// Recompute position-welded, area-weighted smooth vertex normals so specular highlights
/// glide continuously across UV seams, pelvis/leg joins, crotch arch, and rounded caps.
pub(crate) fn recompute_smooth_normals(mesh: &mut GeneratedMesh) {
    use std::collections::HashMap;

    let vcount = mesh.vertices.len();
    let mut accum = vec![Vec3::ZERO; vcount];

    for tri in mesh.indices.as_chunks::<3>().0 {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(mesh.vertices[i0].position);
        let p1 = Vec3::from_array(mesh.vertices[i1].position);
        let p2 = Vec3::from_array(mesh.vertices[i2].position);
        let area_n = (p1 - p0).cross(p2 - p0);
        accum[i0] += area_n;
        accum[i1] += area_n;
        accum[i2] += area_n;
    }

    // Weld accumulated normals across coincident spatial vertices (0.1 mm quantization).
    let mut welded: HashMap<(i32, i32, i32), Vec3> = HashMap::with_capacity(vcount);
    let key_of = |p: [f32; 3]| {
        (
            (p[0] * 10_000.0).round() as i32,
            (p[1] * 10_000.0).round() as i32,
            (p[2] * 10_000.0).round() as i32,
        )
    };

    for (i, v) in mesh.vertices.iter().enumerate() {
        *welded.entry(key_of(v.position)).or_insert(Vec3::ZERO) += accum[i];
    }

    for v in &mut mesh.vertices {
        let n_sum = welded.get(&key_of(v.position)).copied().unwrap_or(Vec3::ZERO);
        let old_n = Vec3::from_array(v.normal).normalize_or(Vec3::Y);
        let n = if n_sum.length_squared() > 1e-12 {
            n_sum.normalize()
        } else {
            old_n
        };
        v.normal = n.to_array();

        let t_raw = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
        let t = (t_raw - n * t_raw.dot(n)).normalize_or_zero();
        if t.length_squared() > 0.25 {
            v.tangent[0] = t.x;
            v.tangent[1] = t.y;
            v.tangent[2] = t.z;
        }
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn smootherstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn gaussian(x: f32, mu: f32, sigma: f32) -> f32 {
    let z = (x - mu) / sigma;
    (-0.5 * z * z).exp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::CutType;

    fn assert_same_generated_mesh(a: &GeneratedMesh, b: &GeneratedMesh) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.indices, b.indices);
        assert_eq!(a.quads, b.quads);
        assert_eq!(a.squish_morph_deltas, b.squish_morph_deltas);
        assert_eq!(bytemuck::cast_slice::<GarmentVertex, u8>(&a.vertices),
                   bytemuck::cast_slice::<GarmentVertex, u8>(&b.vertices));
    }

    #[test]
    fn retained_face_replay_distinguishes_identity_collapse_replacement_and_accidental_match() {
        let vertex=|position: [f32;3]|GarmentVertex{position,normal:[0.0,0.0,1.0],tangent:[1.0,0.0,0.0,1.0],
            uv:[position[0],position[1]],stretch:1.0,s_param:position[1],joints:[bones::THIGH_L as u16,0,0,0],weights:[1.0,0.0,0.0,0.0]};
        let mesh=GeneratedMesh{name:"synthetic ordered face replay".into(),
            vertices:[[0.,0.,0.],[1.,0.,0.],[0.,1.,0.],[0.2,0.2,0.],[1.,1.,0.],[0.3,0.2,0.]].map(vertex).to_vec(),
            // Face 1 will be replaced into the exact same ordered vertex
            // triple as face 0. Its original source identity is still lost.
            indices:vec![0,1,2,3,1,2,0,3,2,0,2,4,5,3,4],quads:Vec::new(),squish_morph_deltas:vec![[0.;3];6]};
        let mut no_op=Vec::new();
        let original=apply_conformal_decimation_observed(&mesh,&mesh.name,&[],None,Some(&mut no_op));
        assert_same_generated_mesh(&mesh,&original);
        assert_eq!(no_op,(0..5u32).map(|output_triangle|FaceRetention::Retained{output_triangle}).collect::<Vec<_>>());
        let plan=[(5,3),(3,0)];
        let unobserved=apply_conformal_decimation(&mesh,"reduced",&plan,None);
        let mut observed=Vec::new();
        let actual=apply_conformal_decimation_observed(&mesh,"reduced",&plan,None,Some(&mut observed));
        assert_same_generated_mesh(&unobserved,&actual);
        assert_eq!(observed,[FaceRetention::Retained{output_triangle:0},FaceRetention::LostReplaced,
            FaceRetention::LostCollapsed,FaceRetention::Retained{output_triangle:2},FaceRetention::LostCollapsed]);
        assert_eq!(&actual.indices[..3],&actual.indices[3..6],"post-hoc ordered index equality must not preserve replaced face 1");
        assert_eq!(actual.indices.len(),9);
    }

    #[test]
    fn single_source_side_is_independent_of_current_position_and_keeps_full_reference() {
        use reachin_core::{ExportFitBasis, leg_override::LegSide as ProductSide};
        let mut recipe = Recipe::default();
        recipe.silhouette.cut_type = CutType::OverKnee;
        recipe.silhouette.s_end = 0.62;
        recipe.silhouette.thigh_squish = 0.0;
        recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
        let legacy = generate_stocking_assets(&recipe);
        let (single, source) = generate_single_leg_assets(&recipe, ProductSide::Left).unwrap();
        assert_same_generated_mesh(&legacy.body_preview, &single.body_preview);
        assert_eq!(source.side, ProductSide::Left);
        let mut point = single.lod0.vertices[0];
        assert_eq!(bind_leg(&point), Some(LegSide::Left));
        // Identification is the neutral source's bind identity, not its
        // transformed coordinates or an accidental coincident/mirrored UV.
        point.position = [-point.position[0] - 2.0, point.position[2], point.position[1]];
        point.uv = [0.5, 0.5];
        assert_eq!(bind_leg(&point), Some(LegSide::Left));
        point.joints = [bones::THIGH_L as u16, bones::THIGH_R as u16, 0, 0];
        point.weights = [0.5, 0.5, 0.0, 0.0];
        assert_eq!(bind_leg(&point), None);
        // Calling the new path cannot mutate the previously loaded source or
        // the default bilateral entry point.
        let legacy_after = generate_stocking_assets(&recipe);
        assert_same_generated_mesh(&legacy.lod0, &legacy_after.lod0);
        assert_same_generated_mesh(&legacy.lod1, &legacy_after.lod1);
        assert_same_generated_mesh(&legacy.lod2, &legacy_after.lod2);
    }

    #[test]
    fn toe_closure_actual_bundled_provenance_preserves_generated_meshes() {
        use crate::toe_closure::{ClosureStatus, ConstructorSide};
        for mannequin in reachin_core::BuiltinMannequin::ALL {
            let mut recipe = Recipe::default();
            recipe.pose.mannequin = mannequin;
            recipe.silhouette.cut_type = CutType::Pantyhose;
            recipe.silhouette.s_end = 0.90;
            recipe.silhouette.thigh_squish = 0.0;
            let body = BodySource::Bundled(mannequin).load().unwrap();
            let ordinary = generate_stocking_assets_for_body(&recipe, body.as_ref());
            let (observed, diagnostic) =
                generate_stocking_assets_with_toe_closure_diagnostic(&recipe, body.as_ref());
            for (a,b) in [(&ordinary.lod0,&observed.lod0), (&ordinary.lod1,&observed.lod1),
                          (&ordinary.lod2,&observed.lod2), (&ordinary.body_preview,&observed.body_preview)] {
                assert_same_generated_mesh(a,b);
            }
            assert_eq!(diagnostic.status, ClosureStatus::ObservedRidge);
            assert!(diagnostic.missing_constructor_sides.is_empty());
            assert_eq!(diagnostic.ridges.iter().map(|r|r.side).collect::<Vec<_>>(),
                       [ConstructorSide::PositiveX,ConstructorSide::NegativeX]);
            for ridge in diagnostic.ridges {
                assert!(ridge.source_chain_edges_present);
                assert!(ridge.source_vertices.len() >= 3);
                for (level,(lod,mesh)) in ridge.lods.iter().zip([&observed.lod0,&observed.lod1,&observed.lod2]).enumerate() {
                    assert_eq!(lod.points.iter().map(|p|p.source_vertex).collect::<Vec<_>>(),ridge.source_vertices);
                    for p in &lod.points {
                        assert!(p.exact_vertices.iter().chain(&p.collapsed_to).all(|&i| (i as usize)<mesh.vertices.len()));
                    }
                    let exact=lod.points.iter().filter(|p|!p.exact_vertices.is_empty()).count();
                    let copies=lod.points.iter().map(|p|p.exact_vertices.len()).sum::<usize>();
                    let collapsed=lod.points.iter().map(|p|p.collapsed_to.len()).sum::<usize>();
                    eprintln!("{mannequin:?} {:?} LOD{level}: source={} exact={} copies={} collapsed={} edges={} chain={}",
                        ridge.side,ridge.source_vertices.len(),exact,copies,collapsed,lod.exact_edge_pairs,lod.continuous_exact_index_chain);
                }
                assert!(ridge.lods[0].points.iter().all(|p|!p.exact_vertices.is_empty()));
                assert_eq!(ridge.lods[0].exact_edge_pairs, ridge.source_vertices.len()-1);
                // Actual endpoints are shared final-ring vertices, not the
                // s_param==0 internal marker. Provenance includes them.
                for endpoint in [ridge.lods[0].points.first().unwrap(),ridge.lods[0].points.last().unwrap()] {
                    assert!(endpoint.exact_vertices.iter().any(|&id| observed.lod0.vertices[id as usize].s_param>0.0));
                }
            }
        }
    }

    #[test]
    fn toe_closure_open_and_partial_coverage_do_not_invent_missing_seam() {
        use crate::toe_closure::ClosureStatus;
        let mut recipe=Recipe::default();
        recipe.silhouette.cut_type=CutType::Pantyhose;
        recipe.silhouette.s_end=0.90;
        let body=BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
        recipe.silhouette.open_toe=true;
        let normal=generate_stocking_assets_for_body(&recipe,body.as_ref());
        let (observed,trace)=generate_stocking_assets_with_toe_closure_diagnostic(&recipe,body.as_ref());
        assert_same_generated_mesh(&normal.lod0,&observed.lod0);
        assert_eq!(trace.status,ClosureStatus::SkippedCoverage);
        assert!(trace.ridges.is_empty());
        recipe.silhouette.open_toe=false;
        recipe.silhouette.s_start=0.02;
        let (_,trace)=generate_stocking_assets_with_toe_closure_diagnostic(&recipe,body.as_ref());
        assert_eq!(trace.status,ClosureStatus::ObservedRidge);
        for ridge in trace.ridges {
            // Source ridge existed before clipping, but at least one exact
            // source ID is gone. The scalar cannot resurrect that identity.
            assert!(ridge.lods[0].points.iter().any(|p|p.exact_vertices.is_empty()));
            assert!(!ridge.lods[0].continuous_exact_index_chain);
        }
    }

    #[test]
    fn all_cut_types_generate_valid_lods_and_normalized_weights() {
        for cut in CutType::ALL {
            let mut r = Recipe::default();
            r.silhouette.cut_type = cut;
            r.silhouette.s_end = cut.default_s_end();
            let assets = generate_stocking_assets(&r);

            assert!(assets.lod0.tri_count() > assets.lod1.tri_count());
            assert!(assets.lod1.tri_count() > assets.lod2.tri_count());
            assert!(assets.lod0.tri_count() <= 10000);

            for mesh in [&assets.lod0, &assets.lod1, &assets.lod2, &assets.body_preview] {
                let vc = mesh.vertex_count() as u32;
                assert!(vc > 0);
                for &idx in &mesh.indices {
                    assert!(idx < vc);
                }
                for q in &mesh.quads {
                    assert!(q.iter().all(|&i| i < vc));
                }
                for v in &mesh.vertices {
                    assert!(v.position.iter().all(|c| c.is_finite()));
                    assert!(v.normal.iter().all(|c| c.is_finite()));
                    let wsum: f32 = v.weights.iter().sum();
                    assert!((wsum - 1.0).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn adaptive_rings_stay_ordered_within_narrow_intervals() {
        for (start, end) in [(0.065, 0.08), (0.009, 0.091), (0.85, 0.93), (0.0, 1.0)] {
            for count in [6, 10, 12, 48, 64, 96] {
                for squish in [None, Some(end)] {
                    let rings = build_adaptive_s_rings(start, end, count, squish);
                    assert_eq!(rings.len(), count + 1);
                    assert_eq!(rings[0], start);
                    assert_eq!(rings[count], end);
                    assert!(rings.windows(2).all(|pair| pair[0] < pair[1]));
                }
            }
        }
    }

    #[test]
    fn open_toe_at_minimum_coverage_can_generate_all_lods() {
        let mut recipe = Recipe::default();
        recipe.silhouette.s_end = 0.08;
        recipe.silhouette.open_toe = true;
        recipe.silhouette.lod0_rings = 96;
        recipe.sanitize();

        let meshes = generate_stocking_assets(&recipe);
        for mesh in [meshes.lod0, meshes.lod1, meshes.lod2] {
            assert!(mesh.vertex_count() > 0 && mesh.tri_count() > 0);
            for v in &mesh.vertices {
                assert!(v.s_param >= 0.065 - 1e-5 && v.s_param <= 0.08 + 1e-5);
            }
        }
    }

    #[test]
    fn closed_toe_has_no_pinhole_and_open_toe_starts_further_back() {
        let mut closed = Recipe::default();
        closed.silhouette.open_toe = false;
        let closed_assets = generate_stocking_assets(&closed);
        let closed_min_s = closed_assets
            .lod0
            .vertices
            .iter()
            .map(|v| v.s_param)
            .fold(f32::MAX, f32::min);
        assert!(closed_min_s <= 1e-3, "closed toe should reach sole/toe (got {closed_min_s})");

        let mut open = Recipe::default();
        open.silhouette.open_toe = true;
        let open_assets = generate_stocking_assets(&open);
        let min_s = open_assets
            .lod0
            .vertices
            .iter()
            .map(|v| v.s_param)
            .fold(f32::MAX, f32::min);
        assert!(min_s >= 0.064, "open toe should start past toe box (got {min_s})");
    }

    #[test]
    fn pantyhose_and_body_preview_close_pelvis_midline() {
        let mut r = Recipe::default();
        r.silhouette.cut_type = CutType::Pantyhose;
        r.silhouette.s_end = 1.0;
        let assets = generate_stocking_assets(&r);

        for mesh in [&assets.lod0, &assets.body_preview] {
            let waist_left_min_x = mesh
                .vertices
                .iter()
                .filter(|v| v.s_param > 0.96 && v.position[0] >= -1e-4)
                .map(|v| v.position[0])
                .fold(f32::MAX, f32::min);
            assert!(
                waist_left_min_x.abs() < 1e-3,
                "pelvis waist must reach midline x=0 (min_x={waist_left_min_x})"
            );
        }
    }

    #[test]
    fn imported_body_preview_passthrough_preserves_original_mesh() {
        use reachin_body::ImportedBodyMesh;

        let mut positions = Vec::new();
        let mut indices = Vec::new();
        let segs = 12usize;
        for &y in &[0.0f32, 0.35, 0.70, 0.78, 1.0] {
            for c in 0..segs {
                let th = c as f32 * TAU / segs as f32;
                positions.push(Vec3::new(th.sin() * 0.06, y, th.cos() * 0.06));
            }
        }
        for r in 0..4usize {
            for c in 0..segs {
                let cn = (c + 1) % segs;
                let i0 = (r * segs + c) as u32;
                let i1 = (r * segs + cn) as u32;
                let i2 = ((r + 1) * segs + cn) as u32;
                let i3 = ((r + 1) * segs + c) as u32;
                indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
            }
        }

        let imported =
            ImportedBodyMesh::from_positions_and_indices(positions.clone(), indices.clone())
                .expect("build synthetic imported body");
        let mut recipe = Recipe::default();
        recipe.silhouette.thigh_squish = 0.0;
        let assets = generate_stocking_assets_for_body(&recipe, &imported);

        assert_eq!(assets.body_preview.vertex_count(), positions.len());
        assert_eq!(assets.body_preview.indices.len(), indices.len());
        for (i, v) in assets.body_preview.vertices.iter().enumerate() {
            assert!(
                Vec3::from_array(v.position).distance(positions[i]) < 1e-5,
                "override vertex {i} position must match original"
            );
            let n_len = Vec3::from_array(v.normal).length();
            assert!((n_len - 1.0).abs() < 1e-3, "normal must be unit length");
            let wsum: f32 = v.weights.iter().sum();
            assert!((wsum - 1.0).abs() < 1e-4, "weights must be normalized");
        }

        // With thigh squish enabled, preview_mesh_override_with_squish deforms the band.
        recipe.silhouette.thigh_squish = 0.8;
        let squished = generate_stocking_assets_for_body(&recipe, &imported);
        let max_delta = assets
            .body_preview
            .vertices
            .iter()
            .zip(squished.body_preview.vertices.iter())
            .map(|(a, b)| Vec3::from_array(a.position).distance(Vec3::from_array(b.position)))
            .fold(0.0f32, f32::max);
        assert!(max_delta > 1e-4, "expected squish deformation on override mesh");
    }

    #[test]
    fn bundled_mannequin_garment_uses_exact_cut_bounds_at_all_lods() {
        let body = reachin_body::BodySource::BUNDLED_DEFAULT.load().unwrap();
        for (open_toe, s_end) in [(false, 0.78), (true, 0.78), (true, 0.08)] {
            let mut recipe = Recipe::default();
            recipe.silhouette.open_toe = open_toe;
            recipe.silhouette.s_end = s_end;
            let [lo, hi] = recipe.silhouette.coverage_bounds();
            let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
            for mesh in [assets.lod0, assets.lod1, assets.lod2] {
                assert!(!mesh.indices.is_empty());
                assert!(mesh.quads.is_empty());
                assert!(mesh.vertices.iter().any(|v| v.s_param == lo));
                assert!(mesh.vertices.iter().any(|v| v.s_param == hi));
                for v in &mesh.vertices {
                    assert!((lo..=hi).contains(&v.s_param));
                    assert_eq!(v.s_param, v.uv[1]);
                    assert!((v.weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
                    assert!(
                        v.joints.iter().all(|&j| usize::from(j) < body.skeleton().joint_count())
                    );
                }
                for tri in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
                    assert!((b - a).cross(c - a).length_squared() > 0.0);
                }
            }
        }
    }

    #[test]
    fn body_preview_has_smooth_normals_and_capped_waist() {
        let recipe = Recipe::default();
        let assets = generate_stocking_assets(&recipe);
        let body = &assets.body_preview;

        let max_y = body
            .vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max);
        assert!(max_y > 1.04, "mannequin waist cap should reach >1.04m (got {max_y})");

        let pole = body
            .vertices
            .iter()
            .find(|v| (v.position[1] - max_y).abs() < 1e-4 && v.position[0].abs() < 1e-4)
            .expect("waist cap center pole must exist at x=0");
        assert!(
            pole.normal[1] > 0.9,
            "waist cap center pole normal must point upward (got {:?})",
            pole.normal
        );

        for v in &body.vertices {
            let n_len = Vec3::from_array(v.normal).length();
            assert!(
                n_len.is_finite() && (n_len - 1.0).abs() < 1e-3,
                "body_preview normal must be unit finite (got {:?})",
                v.normal
            );
        }
    }

    #[test]
    fn conformal_lods_decimate_cleanly_on_all_cc0_mannequins() {
        for mannequin in reachin_core::BuiltinMannequin::ALL {
            let body = BodySource::Bundled(mannequin).load().unwrap();
            let mut recipe = Recipe::default();
            recipe.pose.mannequin = mannequin;
            let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
            let t0 = assets.lod0.tri_count();
            let t1 = assets.lod1.tri_count();
            let t2 = assets.lod2.tri_count();
            assert!(
                t0 > t1 && t1 > t2,
                "{mannequin:?}: expected strict LOD reduction, got {t0} -> {t1} -> {t2}"
            );
            for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
                for v in &mesh.vertices {
                    let n_len = Vec3::from_array(v.normal).length();
                    assert!(n_len.is_finite() && (n_len - 1.0).abs() < 1e-2);
                    assert!((v.weights.iter().sum::<f32>() - 1.0).abs() < 1e-4);
                }
            }
        }
    }
    #[test]
    fn seated_conformal_lods_do_not_create_body_crossings() {
        use crate::dynamics::{palette_mat4s, skin_point};
        use reachin_body::evaluate_pose;
        use reachin_core::{PoseParams, PosePreset};

        let mannequin = reachin_core::BuiltinMannequin::Cc0FemaleStandard;
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.s_end = 0.90;
        recipe.silhouette.thigh_squish = 0.0;
        let assets = build_unsolved(&recipe, body.as_ref());

        let legacy_plan = plan_conformal_decimation(
            &assets.lod0,
            &BodySurface::new(&assets.body_preview),
            &[],
            recipe.silhouette.coverage_bounds(),
            conformal_lod_target(assets.lod0.tri_count(), 0.35),
        );
        let legacy_lod = apply_conformal_decimation(&assets.lod0, "rest-only", &legacy_plan, None);
        let pose = PoseParams {
            preset: PosePreset::Seated,
            ..Default::default()
        };
        let palette = palette_mat4s(&evaluate_pose(body.skeleton(), &pose, 0.0));
        let posed = |mesh: &GeneratedMesh| {
            let mut mesh = mesh.clone();
            for v in &mut mesh.vertices {
                v.position = skin_point(
                    Vec3::from_array(v.position),
                    &v.joints,
                    &v.weights,
                    &palette,
                )
                .to_array();
            }
            mesh
        };
        let surface = BodySurface::new(&posed(&assets.body_preview));
        let tri_key = |mut points: [[u32; 3]; 3]| {
            points.sort_unstable();
            points
        };
        let original = posed(&assets.lod0);
        let original_keys: HashSet<_> = original
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| tri_key(tri.map(|i| original.vertices[i as usize].position.map(f32::to_bits))))
            .collect();
        let changed_contacts = |mesh: &GeneratedMesh| {
            let mesh = posed(mesh);
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|tri| {
                    let points = tri.map(|i| mesh.vertices[i as usize].position);
                    !original_keys.contains(&tri_key(points.map(|p| p.map(f32::to_bits))))
                        && surface.intersects_triangle(points.map(Vec3::from_array))
                })
                .count()
        };

        assert!(changed_contacts(&legacy_lod) > 0, "rest-only control must cross posed skin");
        for lod in [&assets.lod1, &assets.lod2] {
            assert_eq!(changed_contacts(lod), 0, "{}", lod.name);
            assert!(lod.tri_count() < assets.lod0.tri_count());
        }
    }

    #[test]
    fn neutral_conformal_lods_do_not_add_body_crossings_on_bundled_mannequins() {
        for mannequin in reachin_core::BuiltinMannequin::ALL {
            let body = BodySource::Bundled(mannequin).load().unwrap();
            let mut recipe = Recipe::default();
            recipe.pose.mannequin = mannequin;
            recipe.silhouette.cut_type = CutType::Pantyhose;
            recipe.silhouette.s_end = 0.90;
            recipe.silhouette.thigh_squish = 0.0;
            let assets = build_unsolved(&recipe, body.as_ref());
            let surface = BodySurface::new(&assets.body_preview);
            let positions = |mesh: &GeneratedMesh, tri: &[u32; 3]| {
                tri.map(|index| mesh.vertices[index as usize].position)
            };
            let key = |positions: [[f32; 3]; 3]| {
                let mut corners = positions.map(|point| point.map(f32::to_bits));
                corners.sort_unstable();
                corners
            };
            let original: HashSet<_> = assets
                .lod0
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| key(positions(&assets.lod0, tri)))
                .collect();
            for lod in [&assets.lod1, &assets.lod2] {
                let mut changed = 0;
                for tri in lod.indices.as_chunks::<3>().0 {
                    let points = positions(lod, tri);
                    if !original.contains(&key(points)) {
                        changed += 1;
                        let points = points.map(Vec3::from_array);
                        assert!(
                            !surface.blocks_collapse(points, points[0]),
                            "{mannequin:?}: {} introduced a body contact",
                            lod.name,
                        );
                    }
                }
                assert!(changed > 0, "{mannequin:?}: guard blocked all simplification");
            }
        }
    }

}
