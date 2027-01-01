//! Source-backed constraints for a future physical solver on the frozen rim.
//! This adapter samples only the current certified prescribed replay frame.
//! It does not integrate forces, set mass, bind a host rig, or move free nodes.
use super::*;
use crate::envelope::resampled_rim::replay::source_frame;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KinematicRole {
    /// A boundary endpoint of the repaired physical mesh, even inside the free band.
    PinnedRim,
    /// Outside the closed local free-s band.
    PinnedOutsideRegion,
    Free,
}

#[derive(Clone, Debug)]
pub struct KinematicNode {
    pub dense_index: u32,
    pub stable_id: u32,
    pub s_param: f32,
    pub role: KinematicRole,
    /// Exact original, ordered source triangle and barycentric support.
    pub source: SourceSupport,
    /// All original chart vertices (including seam copies) for this physical ID.
    pub chart_vertices: Vec<u32>,
    /// Neutral physical mid-surface position, not a relaxed textile rest metric.
    pub bind_middle_m: DVec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KinematicFace {
    pub stable_id: u32,
    pub dense_vertices: [u32; 3],
    pub stable_vertices: [u32; 3],
}

#[derive(Clone, Debug, PartialEq)]
struct TargetIdentity {
    source: SourceIdentity,
    region: DynamicRegion,
    piece_id: u32,
    side: LegSide,
    pose: PoseParams,
    material: Receipt,
    offset_bits: [u64; 6],
}

fn offset_bits(h: Offsets, stand_off_m: f64) -> [u64; 6] {
    [
        h.inner_m,
        h.outer_m,
        h.soft_inner_m,
        h.soft_outer_m,
        h.air_m,
        stand_off_m,
    ]
    .map(f64::to_bits)
}

impl TargetIdentity {
    fn from_replay(replay: &FrozenRimReplay) -> Self {
        let h = replay.frozen.envelope.offsets();
        Self {
            source: replay.identity.clone(),
            region: replay.region,
            piece_id: replay.layer.piece_id,
            side: replay.layer.side,
            pose: replay.recipe.pose.clone(),
            material: h.material,
            offset_bits: offset_bits(h, replay.layer.stand_off_m),
        }
    }
}

/// Immutable, dense-order mapping. It may be reused across accepted frames of
/// the same source, piece, pose sequence, material offset and local region.
#[derive(Debug)]
pub struct KinematicTargetMap {
    identity: TargetIdentity,
    support_count: usize,
    nodes: Vec<KinematicNode>,
    faces: Vec<KinematicFace>,
    rim: Vec<[u32; 2]>,
}

/// Pinned targets prescribe a mid-surface position. Free references are only
/// guidance for a future solver; they are not pins or closest-body snaps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KinematicPlacement {
    Pinned { position_m: DVec3 },
    FreeReference { position_m: DVec3 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KinematicNodeTarget {
    pub dense_index: u32,
    pub stable_id: u32,
    pub source_anchor_m: DVec3,
    pub source_normal: DVec3,
    pub placement: KinematicPlacement,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KinematicTargetFrame {
    pub source_identity: SourceIdentity,
    pub region: DynamicRegion,
    pub piece_id: u32,
    pub side: LegSide,
    pub time_sec: f32,
    pub pose: PoseParams,
    pub targets: Vec<KinematicNodeTarget>,
}

fn role(region: DynamicRegion, s: f32, rim: bool) -> KinematicRole {
    let [lo, hi] = region.free_s_bounds();
    if rim {
        KinematicRole::PinnedRim
    } else if !(lo..=hi).contains(&s) {
        KinematicRole::PinnedOutsideRegion
    } else {
        KinematicRole::Free
    }
}

fn same_support(a: SourceSupport, b: SourceSupport) -> bool {
    a.source_triangle == b.source_triangle
        && a.source_vertices == b.source_vertices
        && a.barycentric.map(f64::to_bits) == b.barycentric.map(f64::to_bits)
}

fn pose_bits(pose: &PoseParams) -> Option<[u32; 4]> {
    let values = [
        pose.knee_bend,
        pose.hip_shift,
        pose.heel_arch,
        pose.transition_duration,
    ];
    values
        .iter()
        .all(|v| v.is_finite())
        .then(|| values.map(f32::to_bits))
}

/// The replay's private source template, skeleton and recipe are frozen at
/// construction. A target receipt still checks its current time/pose/palette
/// and every source-body position against that immutable motion definition.
fn verify_motion_frame(replay: &FrozenRimReplay, frame: &ReplayFrame) -> Result<(), &'static str> {
    let (pose, _, skin) = evaluate_loading_palette(
        &replay.skeleton,
        &replay.recipe.pose,
        replay.region,
        frame.time_sec,
        Loading::Direct,
    );
    let expected = pose_bits(&pose).ok_or("nonfinite expected kinematic pose")?;
    if frame.pose != pose || pose_bits(&frame.pose) != Some(expected) {
        return Err("kinematic frame time or pose mismatch");
    }
    let palette = palette_mat4s(&skin);
    for (a, b) in palette.iter().zip(&frame.palette) {
        let a = a.to_cols_array();
        let b = b.to_cols_array();
        if a.iter().chain(&b).any(|v| !v.is_finite()) || a.map(f32::to_bits) != b.map(f32::to_bits)
        {
            return Err("kinematic frame fixed-ground palette mismatch");
        }
    }
    // Skin the immutable original body only, using precisely the verified
    // fixed-ground palette. Even body vertices outside all cloth supports
    // must match this time, before reconstructing the target constraints.
    for (src, posed) in replay.template.vertices.iter().zip(&frame.body().vertices) {
        let p = skin_point(
            Vec3::from(src.position),
            &src.joints,
            &src.weights,
            &palette,
        )
        .to_array();
        if p.iter().any(|v| !v.is_finite())
            || p.map(f32::to_bits) != posed.position.map(f32::to_bits)
        {
            return Err("kinematic frame posed source body mismatch");
        }
    }
    Ok(())
}

fn check_source_support(body: &GeneratedMesh, support: SourceSupport) -> Result<(), &'static str> {
    if body
        .indices
        .as_chunks::<3>()
        .0
        .get(support.source_triangle as usize)
        != Some(&support.source_vertices)
        || support
            .source_vertices
            .iter()
            .any(|&v| v as usize >= body.vertices.len())
        || support.barycentric.iter().any(|w| !(0.0..=1.0).contains(w))
        || (support.barycentric.iter().sum::<f64>() - 1.).abs() > 1e-8
    {
        return Err("invalid kinematic source support");
    }
    Ok(())
}

impl FrozenRimReplay {
    /// Build the source constraint mapping without changing the accepted replay.
    pub fn kinematic_target_map(&self) -> Result<KinematicTargetMap, &'static str> {
        let (chart, side, ancestors, physical) = self.reference.chart();
        let frozen = &self.frozen;
        let env = &frozen.envelope;
        let support_count = self.supports.len();
        if support_count == 0
            || physical.len() != chart.vertices.len()
            || side != self.layer.side
            || frozen.retained_ids.len() != env.middle().len()
            || frozen.faces.len() != env.faces().len()
        {
            return Err("incomplete kinematic source or topology");
        }
        if body_hash(&self.template) != self.identity.body_sha256
            || chart_hash(chart, ancestors, physical) != self.identity.chart_sha256
            || physical_hash(frozen, &self.supports) != self.identity.physical_sha256
        {
            return Err("kinematic frozen source identity mismatch");
        }
        let mut chart_ids = vec![Vec::new(); support_count];
        let mut s_params = vec![None::<f32>; support_count];
        for (vi, (&id, v)) in physical.iter().zip(&chart.vertices).enumerate() {
            let i = id as usize;
            if i >= support_count
                || !(0.0..=1.0).contains(&v.s_param)
                || v.uv[1].to_bits() != v.s_param.to_bits()
                || s_params[i].is_some_and(|s| s.to_bits() != v.s_param.to_bits())
            {
                return Err("unresolved physical chart longitudinal coordinate");
            }
            s_params[i] = Some(v.s_param);
            chart_ids[i].push(u32::try_from(vi).map_err(|_| "chart identity overflow")?);
        }
        let retired: BTreeSet<_> = frozen.retired.iter().map(|p| p.stable_id).collect();
        let retained: BTreeSet<_> = frozen.retained_ids.iter().copied().collect();
        if retired.len() != frozen.retired.len()
            || retained.len() != frozen.retained_ids.len()
            || !retired.is_disjoint(&retained)
            || retired
                .union(&retained)
                .copied()
                .map(|id| id as usize)
                .ne(0..support_count)
            || s_params.iter().any(Option::is_none)
        {
            return Err("missing or duplicated frozen physical identity");
        }
        let faces: Vec<_> = env
            .faces()
            .iter()
            .zip(&frozen.faces)
            .map(|(&dense, face)| {
                let [a, b, c] = dense.map(|v| frozen.retained_ids.get(v as usize).copied());
                if [a, b, c] != face.stable_vertices.map(Some) {
                    return Err("kinematic dense/stable face winding mismatch");
                }
                Ok(KinematicFace {
                    stable_id: face.stable_id,
                    dense_vertices: dense,
                    stable_vertices: face.stable_vertices,
                })
            })
            .collect::<Result<_, _>>()?;
        let rim: BTreeSet<_> = env.rim().iter().flatten().copied().collect();
        if rim.iter().any(|&i| i as usize >= frozen.retained_ids.len()) {
            return Err("missing kinematic rim identity");
        }
        let mut nodes = Vec::with_capacity(frozen.retained_ids.len());
        for (i, &stable_id) in frozen.retained_ids.iter().enumerate() {
            let dense_index = u32::try_from(i).map_err(|_| "dense identity overflow")?;
            let id = stable_id as usize;
            let source = self.supports[id];
            check_source_support(&self.template, source)?;
            let s_param = s_params[id].ok_or("missing kinematic chart coordinate")?;
            let bind_middle_m = env.middle()[i];
            if !bind_middle_m.is_finite() {
                return Err("invalid kinematic bind position");
            }
            nodes.push(KinematicNode {
                dense_index,
                stable_id,
                s_param,
                role: role(self.region, s_param, rim.contains(&dense_index)),
                source,
                chart_vertices: std::mem::take(&mut chart_ids[id]),
                bind_middle_m,
            });
        }
        Ok(KinematicTargetMap {
            identity: TargetIdentity::from_replay(self),
            support_count,
            nodes,
            faces,
            rim: env.rim().to_vec(),
        })
    }
}

impl KinematicTargetMap {
    pub fn source_identity(&self) -> &SourceIdentity {
        &self.identity.source
    }
    pub fn region(&self) -> DynamicRegion {
        self.identity.region
    }
    pub fn nodes(&self) -> &[KinematicNode] {
        &self.nodes
    }
    pub fn faces(&self) -> &[KinematicFace] {
        &self.faces
    }
    /// Directed edges in dense physical index space, retaining the frozen winding.
    pub fn rim(&self) -> &[[u32; 2]] {
        &self.rim
    }

    /// Reconstruct targets from the currently accepted fixed-ground source
    /// body. Every per-node support, topology and position is checked against
    /// the immutable replay. The read-only call returns a complete frame or
    /// an error, never a partially updated set of constraints.
    pub fn targets(&self, replay: &FrozenRimReplay) -> Result<KinematicTargetFrame, &'static str> {
        self.targets_for_frame(replay, &replay.current)
    }

    // Internal proposal attestation. The caller must also certify the
    // physical source transition before using a prospective frame.
    pub(super) fn targets_for_frame(
        &self,
        replay: &FrozenRimReplay,
        frame: &ReplayFrame,
    ) -> Result<KinematicTargetFrame, &'static str> {
        if self.identity != TargetIdentity::from_replay(replay)
            || self.support_count != replay.supports.len()
        {
            return Err("kinematic replay identity or source count mismatch");
        }
        let frozen = &replay.frozen;
        let env = &frame.geometry.envelope;
        let h = env.offsets();
        let body = frame.body();
        if self.identity.material != h.material
            || self.identity.offset_bits != offset_bits(h, replay.layer.stand_off_m)
            || !(0.0..=SEQUENCE_DURATION_SEC).contains(&frame.time_sec)
            || self.nodes.len() != env.middle().len()
            || self.nodes.len() != frame.geometry.retained_anchors_m.len()
            || self.nodes.len() != frozen.retained_ids.len()
            || self.faces.len() != env.faces().len()
            || self.faces.len() != frozen.faces.len()
            || self.rim != env.rim()
            || self.rim != frozen.envelope.rim()
            || body.vertices.len() != replay.template.vertices.len()
            || body.indices != replay.template.indices
            || !body.indices.len().is_multiple_of(3)
            || body
                .indices
                .iter()
                .any(|&i| i as usize >= body.vertices.len())
            || body
                .vertices
                .iter()
                .any(|v| v.position.iter().any(|p| !p.is_finite()))
        {
            return Err("kinematic frame source or topology mismatch");
        }
        verify_motion_frame(replay, frame)?;
        for ((face, &dense), frozen_face) in self.faces.iter().zip(env.faces()).zip(&frozen.faces) {
            if face.dense_vertices != dense
                || face.stable_id != frozen_face.stable_id
                || face.stable_vertices != frozen_face.stable_vertices
            {
                return Err("kinematic frame winding mismatch");
            }
        }
        let mut supports = Vec::with_capacity(self.nodes.len());
        for (i, node) in self.nodes.iter().enumerate() {
            if node.dense_index as usize != i || frozen.retained_ids[i] != node.stable_id {
                return Err("kinematic frame physical identity mismatch");
            }
            let source = replay
                .supports
                .get(node.stable_id as usize)
                .ok_or("missing kinematic frame source")?;
            if !same_support(*source, node.source) {
                return Err("kinematic frame source support mismatch");
            }
            check_source_support(body, *source)?;
            supports.push(*source);
        }
        // The accepted body is produced by FrozenRimReplay's evaluate_loading_palette
        // -> evaluate_motion, not by the preview ground or skinning the garment.
        let (anchors, normals) = source_frame(body, &supports)?;
        let mut targets = Vec::with_capacity(self.nodes.len());
        for (i, ((node, anchor), normal)) in self.nodes.iter().zip(anchors).zip(normals).enumerate()
        {
            let position_m = anchor + normal * (replay.layer.stand_off_m + h.inner_m);
            if !position_m.is_finite()
                || anchor != frame.geometry.retained_anchors_m[i]
                || position_m != env.middle()[i]
            {
                return Err("kinematic target does not match certified source geometry");
            }
            let placement = match node.role {
                KinematicRole::Free => KinematicPlacement::FreeReference { position_m },
                _ => KinematicPlacement::Pinned { position_m },
            };
            targets.push(KinematicNodeTarget {
                dense_index: node.dense_index,
                stable_id: node.stable_id,
                source_anchor_m: anchor,
                source_normal: normal,
                placement,
            });
        }
        Ok(KinematicTargetFrame {
            source_identity: self.identity.source.clone(),
            region: self.region(),
            piece_id: self.identity.piece_id,
            side: self.identity.side,
            time_sec: frame.time_sec,
            pose: frame.pose.clone(),
            targets,
        })
    }
}

#[cfg(test)]
mod tests;
