use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use reachin_body::{BodyProfile, LegSide, ReferenceMannequin};
use reachin_core::{GarmentCutTemplate, Recipe};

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

/// Generated all-quad mesh with pre-triangulated index buffer and morph target deltas.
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

/// Complete multi-LOD stocking asset bundle plus reference preview body.
#[derive(Debug, Clone)]
pub struct StockingAssetSet {
    pub lod0: GeneratedMesh,
    pub lod1: GeneratedMesh,
    pub lod2: GeneratedMesh,
    pub body_preview: GeneratedMesh,
}

/// Generate adaptive `s` ring positions concentrated around high-deformation zones
/// (ankle, knee, and top welt/squish band).
fn build_adaptive_s_rings(s_start: f32, s_end: f32, count: usize) -> Vec<f32> {
    let n = count.max(4);
    let mut raw = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        // Weight density slightly toward ankle/knee/top-band.
        let warped = t;
        raw.push(s_start + (s_end - s_start) * warped);
    }

    // Refine with gentle relaxation toward joint landmarks (0.16 ankle, 0.50 knee, s_end-0.025 welt).
    for _ in 0..2 {
        for i in 1..n {
            let s = raw[i];
            let mut pull = 0.0f32;
            for &(landmark, radius) in &[(0.16f32, 0.08), (0.50, 0.09), (s_end - 0.02, 0.06)] {
                if landmark > s_start && landmark < s_end {
                    let d = landmark - s;
                    let w = (-0.5 * (d / radius) * (d / radius)).exp();
                    pull += d * w * 0.18;
                }
            }
            raw[i] = (s + pull).clamp(raw[i - 1] + 0.002, raw[i + 1] - 0.002);
        }
    }
    raw
}

/// Build a single bilateral garment or body mesh.
fn build_pair_mesh(
    name: &str,
    body: &dyn BodyProfile,
    s_start: f32,
    s_end: f32,
    rings: usize,
    segments: usize,
    normal_offset: f32,
    squish_s_end: Option<f32>,
    squish_strength: f32,
    is_stocking: bool,
) -> GeneratedMesh {
    let s_rings = build_adaptive_s_rings(s_start, s_end, rings);
    let cols = segments + 1; // Duplicate seam vertex at u=1 for clean UV wrap.
    let rows = s_rings.len();

    let mut vertices = Vec::with_capacity(2 * rows * cols);
    let mut quads = Vec::with_capacity(2 * (rows - 1) * segments);
    let mut indices = Vec::with_capacity(2 * (rows - 1) * segments * 6);
    let mut squish_morph_deltas = Vec::with_capacity(2 * rows * cols);

    for side in [LegSide::Left, LegSide::Right] {
        let base_vertex = vertices.len() as u32;

        for &s in &s_rings {
            for c in 0..cols {
                let u = c as f32 / segments as f32;
                // Map u=0 -> theta=0 (front), u=0.5 -> theta=π (rear seam), u=1 -> theta=2π (front).
                let theta = u * TAU;

                let sample = body.sample_leg(side, s, theta, squish_s_end, squish_strength);
                let unsquished = body.sample_leg(side, s, theta, None, 0.0);

                // Slight cuff thickness roll near top welt on non-pantyhose stockings.
                let welt_lip = if is_stocking && squish_s_end.is_some() {
                    let dist = (s_end - s).max(0.0);
                    0.00055 * (-(dist / 0.018).powi(2)).exp()
                } else {
                    0.0
                };

                let pos = sample.position + sample.normal * (normal_offset + welt_lip);
                let unsquished_pos =
                    unsquished.position + unsquished.normal * (normal_offset + welt_lip);
                let delta = pos - unsquished_pos;

                let handedness = match side {
                    LegSide::Left => 1.0,
                    LegSide::Right => -1.0,
                };
                let t = sample.tangent.normalize_or(Vec3::X);

                vertices.push(GarmentVertex {
                    position: pos.to_array(),
                    normal: sample.normal.to_array(),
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

        for r in 0..(rows - 1) {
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
    }

    GeneratedMesh {
        name: name.to_string(),
        vertices,
        quads,
        indices,
        squish_morph_deltas,
    }
}

/// Generate `LOD0`, `LOD1`, `LOD2`, and the synchronized reference body preview mesh
/// for the given `Recipe`.
pub fn generate_stocking_assets(recipe: &Recipe) -> StockingAssetSet {
    let body = ReferenceMannequin::new();
    let sil = &recipe.silhouette;
    let s_start = if sil.open_toe {
        sil.s_start().max(0.065)
    } else {
        sil.s_start()
    };
    let s_end = sil.s_end();

    let squish_s_end = if sil.has_welt() { Some(s_end) } else { None };
    let squish_strength = sil.thigh_squish;

    let lod0_rings = sil.lod0_rings.clamp(12, 96) as usize;
    let lod0_segs = sil.lod0_segments.clamp(10, 64) as usize;

    let lod1_rings = (lod0_rings * 2 / 3).max(10);
    let lod1_segs = (lod0_segs * 2 / 3).max(8);

    let lod2_rings = (lod0_rings / 2).max(6);
    let lod2_segs = (lod0_segs / 2).max(6);

    let lod0 = build_pair_mesh(
        "Stocking_LOD0",
        &body,
        s_start,
        s_end,
        lod0_rings,
        lod0_segs,
        0.0009,
        squish_s_end,
        squish_strength,
        true,
    );

    let lod1 = build_pair_mesh(
        "Stocking_LOD1",
        &body,
        s_start,
        s_end,
        lod1_rings,
        lod1_segs,
        0.0009,
        squish_s_end,
        squish_strength,
        true,
    );

    let lod2 = build_pair_mesh(
        "Stocking_LOD2",
        &body,
        s_start,
        s_end,
        lod2_rings,
        lod2_segs,
        0.0010,
        squish_s_end,
        squish_strength,
        true,
    );

    let body_preview = build_pair_mesh(
        "ReferenceBody_Lower",
        &body,
        0.0,
        1.0,
        44,
        28,
        0.0,
        squish_s_end,
        squish_strength,
        false,
    );

    StockingAssetSet {
        lod0,
        lod1,
        lod2,
        body_preview,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::CutType;

    #[test]
    fn all_cut_types_generate_valid_lods_and_normalized_weights() {
        for cut in CutType::ALL {
            let mut r = Recipe::default();
            r.silhouette.cut_type = cut;
            r.silhouette.s_end = cut.default_s_end();
            let assets = generate_stocking_assets(&r);

            assert!(assets.lod0.tri_count() > assets.lod1.tri_count());
            assert!(assets.lod1.tri_count() > assets.lod2.tri_count());
            assert!(assets.lod0.tri_count() <= 6000);

            for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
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
                    let wsum: f32 = v.weights.iter().sum();
                    assert!((wsum - 1.0).abs() < 1e-4);
                }
            }
        }
    }
}
