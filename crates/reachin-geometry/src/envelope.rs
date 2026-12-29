//! Opt-in, LOD0 only. The legacy offset surface is never a physical input.
use crate::conformal_clearance::{BodySurface, keeps_orientation, motion_may_hit};
use crate::{GeneratedMesh, SourceFaceReference};
use glam::{DVec3, Vec3};
use reachin_core::{
    PoseParams, Recipe,
    leg_override::LegSide,
    thickness::{Control, Receipt, Session},
};
use std::collections::BTreeMap;

type Checked<T> = Result<T, &'static str>;
type Face = [u32; 3];

#[derive(Clone, Copy, Debug)]
pub struct Policy {
    pub inner_fraction: f64,
    /// Numerical activation buffer beyond the current hard half thickness.
    pub buffer_m: f64,
    pub air_m: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Offsets {
    pub material: Receipt,
    pub inner_m: f64,
    pub outer_m: f64,
    pub soft_inner_m: f64,
    pub soft_outer_m: f64,
    pub air_m: f64,
}
impl Offsets {
    pub fn new(session: &Session, policy: Policy) -> Checked<Self> {
        let material = session.accepted();
        let Policy {
            inner_fraction,
            buffer_m,
            air_m,
        } = policy;
        if !(0.0..1.).contains(&inner_fraction)
            || inner_fraction == 0.
            || ![buffer_m, air_m]
                .into_iter()
                .all(|x| x.is_finite() && x >= 0.)
        {
            return Err("invalid half thickness policy");
        }
        let inner_m = inner_fraction * material.thickness_m;
        let outer_m = material.thickness_m - inner_m;
        if inner_m.min(outer_m) < 1e-7 || !(air_m + buffer_m + material.thickness_m).is_finite() {
            return Err("unsupported precision");
        }
        Ok(Self {
            material,
            inner_m,
            outer_m,
            soft_inner_m: inner_m + buffer_m,
            soft_outer_m: outer_m + buffer_m,
            air_m,
        })
    }
    pub fn body_gap_m(&self) -> f64 {
        self.inner_m + self.air_m
    }
    pub fn pair_gap_m(&self, over: &Self, gap_m: f64) -> Checked<f64> {
        let gap = self.outer_m + over.inner_m + gap_m;
        if gap_m < 0. || !gap.is_finite() {
            return Err("invalid pair gap");
        }
        Ok(gap)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Plane {
    /// Points on the allowed side have dot(normal, point) >= offset_m.
    pub normal: DVec3,
    pub offset_m: f64,
}
impl Plane {
    fn gap(&self, p: DVec3) -> Checked<f64> {
        let d = self.normal.dot(p) - self.offset_m;
        if (self.normal.length() - 1.).abs() > 1e-9 || !d.is_finite() {
            return Err("invalid rigid plate");
        }
        Ok(d)
    }
}

#[derive(Debug)]
pub struct Envelope {
    offsets: Offsets,
    middle: Vec<DVec3>,
    inner: Vec<DVec3>,
    outer: Vec<DVec3>,
    faces: Vec<Face>,
    shell: Vec<Face>,
    /// Directed edges, including cuffs and open toes. Side walls close only the cut thickness.
    rim: Vec<[u32; 2]>,
    /// Minimum local signed distances at inner and outer vertices.
    body_gap_m: Option<[f64; 2]>,
    plate_gap_m: Option<[f64; 2]>,
}

struct Surface {
    middle: Vec<DVec3>,
    normal: Vec<DVec3>,
    faces: Vec<Face>,
}

impl Surface {
    fn build(
        self,
        h: Offsets,
        body: Option<&BodySurface>,
        plate: Option<Plane>,
    ) -> Checked<Envelope> {
        let Self {
            middle,
            normal,
            faces,
        } = self;
        let count = middle.len();
        if count == 0 || count > u32::MAX as usize / 2 || normal.len() != count || faces.is_empty()
        {
            return Err("empty or missing ancestry");
        }
        let mut inner = Vec::new();
        let mut outer = Vec::new();
        let mut bg = [f64::INFINITY; 2];
        let mut pg = bg;
        for (&p, &n) in middle.iter().zip(&normal) {
            if !p.is_finite() || !n.is_finite() || (n.length() - 1.).abs() > 1e-8 {
                return Err("invalid SI frame");
            }
            let points = [p - n * h.inner_m, p + n * h.outer_m];
            for (j, q) in points.into_iter().enumerate() {
                if !q.is_finite() {
                    return Err("invalid offset");
                }
                if let Some(b) = body {
                    let (near, axis) = b.closest(q);
                    let d = (q - near).dot(axis);
                    if !d.is_finite() || axis == DVec3::ZERO || d < 0. {
                        return Err("unknown or negative body side");
                    }
                    bg[j] = bg[j].min(d);
                }
                if let Some(plane) = plate {
                    let d = plane.gap(q)?;
                    if d < 0. {
                        return Err("rigid plate penetration");
                    }
                    pg[j] = pg[j].min(d);
                }
            }
            inner.push(points[0]);
            outer.push(points[1]);
        }
        let mut edges = BTreeMap::new();
        let mut shell = Vec::new();
        let shift = count as u32;
        for &ids in &faces {
            if ids.iter().any(|&id| id as usize >= count) {
                return Err("missing ancestor");
            }
            let mid = ids.map(|id| middle[id as usize]);
            let axis = (mid[1] - mid[0]).cross(mid[2] - mid[0]);
            if ids.iter().any(|&id| axis.dot(normal[id as usize]) <= 0.) {
                return Err("reversed source normal");
            }
            for layer in [&inner, &outer] {
                let tri = ids.map(|id| layer[id as usize]);
                if !keeps_orientation(mid, tri) {
                    return Err("curvature collapse");
                }
            }
            if body.is_some_and(|b| b.blocks_triangle_motion(mid, mid, h.body_gap_m())) {
                return Err("hard body clearance");
            }
            let [a, b, c] = ids;
            shell.push([c, b, a]);
            shell.push(ids.map(|i| i + shift));
            for (u, v) in [(a, b), (b, c), (c, a)] {
                let entry = edges.entry((u.min(v), u.max(v))).or_insert(Vec::new());
                if !entry.is_empty() && entry.as_slice() != [[v, u]] {
                    return Err("nonmanifold or reversed edge");
                }
                entry.push([u, v]);
            }
        }
        let mut rim = Vec::new();
        for edge in edges.into_values() {
            if let [[a, b]] = edge[..] {
                rim.push([a, b]);
                shell.extend([[a, b, b + shift], [a, b + shift, a + shift]]);
            }
        }
        let points = [inner.as_slice(), outer.as_slice()].concat();
        let bvh = BodySurface::from_indexed(&points, &shell);
        for (i, &face) in shell.iter().enumerate() {
            let tri = face.map(|v| points[v as usize]);
            if bvh.final_triangle_hit(i, face, tri) {
                return Err("shell or boundary intersection");
            }
            if body.is_some_and(|b| b.blocks_triangle_motion(tri, tri, h.air_m)) {
                return Err("body envelope intersection");
            }
        }
        Ok(Envelope {
            offsets: h,
            middle,
            inner,
            outer,
            faces,
            shell,
            rim,
            body_gap_m: body.map(|_| bg),
            plate_gap_m: plate.map(|_| pg),
        })
    }
}

impl Envelope {
    /// Area-weighted normals in physical vertex order. The guarded scene
    /// separately checks body and inter-piece clearance with frozen radii.
    pub(crate) fn deformed(middle: Vec<DVec3>, faces: &[Face], h: Offsets) -> Checked<Self> {
        Self::deformed_surface(middle, faces)?.build(h, None, None)
    }

    /// Use the actual deformed cloth normals while retaining independent
    /// original-body side, hard-gap and explicit offset-surface checks.
    pub(crate) fn deformed_against_body(
        &self,
        middle: Vec<DVec3>,
        body: &GeneratedMesh,
    ) -> Checked<Self> {
        Self::deformed_surface(middle, &self.faces)?.build(
            self.offsets,
            Some(&BodySurface::new(body)),
            None,
        )
    }

    fn deformed_surface(middle: Vec<DVec3>, faces: &[Face]) -> Checked<Surface> {
        let mut normal = vec![DVec3::ZERO; middle.len()];
        for &face in faces {
            if face.iter().any(|&id| id as usize >= middle.len()) {
                return Err("missing ancestor");
            }
            let [a, b, c] = face.map(|id| middle[id as usize]);
            let area = (b - a).cross(c - a);
            for id in face {
                normal[id as usize] += area;
            }
        }
        for n in &mut normal {
            *n = n.try_normalize().ok_or("undefined deformed normal")?;
        }
        Ok(Surface {
            middle,
            normal,
            faces: faces.to_vec(),
        })
    }

    /// Certify the explicit linear skin trajectories, including cut walls.
    /// The geometry already includes both half thicknesses. Adding a radius
    /// here would charge them twice. The middle-surface gate covers other
    /// pieces and the body by convexity of the frozen radius bound.
    pub(crate) fn certify_linear_to(&self, end: &Self) -> Checked<()> {
        self.certify_linear_report(end).map(|_| ())
    }

    /// The same #250 gate, with independent shell certificate details for
    /// opt-in experiments. Candidate counts here refer to the explicit skin.
    pub(crate) fn certify_linear_report(
        &self,
        end: &Self,
    ) -> Checked<crate::continuous_contact::Report> {
        use crate::continuous_contact as contact;
        if self.faces != end.faces
            || self.shell != end.shell
            || self.middle.len() != end.middle.len()
        {
            return Err("changed envelope topology");
        }
        let positions = |e: &Self, ids: Face| {
            ids.map(|id| {
                let i = id as usize;
                if i < e.inner.len() {
                    e.inner[i]
                } else {
                    e.outer[i - e.inner.len()]
                }
            })
        };
        let faces: Vec<_> = self
            .shell
            .iter()
            .enumerate()
            .map(|(i, &ids)| contact::Face {
                id: contact::Id {
                    piece_id: 1,
                    primitive_id: i as u32,
                },
                surface: contact::Surface::Cloth,
                physical_vertex_id: ids,
                start: positions(self, ids),
                end: positions(end, ids),
                hard_m: 0.,
                activation_m: 0.,
            })
            .collect();
        let report = contact::certify(&faces);
        match report.verdict {
            contact::Verdict::CertifiedClear => Ok(report),
            contact::Verdict::PotentialContact { .. } => Err("possible swept shell intersection"),
            contact::Verdict::Unknown => Err("unresolved shell trajectory"),
        }
    }

    pub fn offsets(&self) -> Offsets {
        self.offsets
    }
    pub fn middle(&self) -> &[DVec3] {
        &self.middle
    }
    pub fn inner(&self) -> &[DVec3] {
        &self.inner
    }
    pub fn outer(&self) -> &[DVec3] {
        &self.outer
    }
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }
    /// Oriented triangles indexing inner() followed by outer(), including
    /// exactly the same cut-wall diagonals as the intersection checks.
    pub fn shell_faces(&self) -> &[Face] {
        &self.shell
    }
    pub fn rim(&self) -> &[[u32; 2]] {
        &self.rim
    }
    pub fn body_gap_m(&self) -> Option<[f64; 2]> {
        self.body_gap_m
    }
    pub fn plate_gap_m(&self) -> Option<[f64; 2]> {
        self.plate_gap_m
    }

    /// A rigid translation against a fixed triangle. Freeze thickness throughout;
    /// any compression change requires rebuilding before starting a new step.
    pub fn certify_translation(&self, delta: DVec3, target: [DVec3; 3]) -> Checked<()> {
        if !delta.is_finite()
            || target.iter().any(|v| !v.is_finite())
            || (target[1] - target[0])
                .cross(target[2] - target[0])
                .length_squared()
                <= 0.
        {
            return Err("invalid motion");
        }
        let margin = self.offsets.inner_m.max(self.offsets.outer_m) + self.offsets.air_m;
        for face in &self.faces {
            let tri = face.map(|v| self.middle[v as usize]);
            if motion_may_hit(tri, tri.map(|p| p + delta), &target, margin) {
                return Err("uncertified sweep");
            }
        }
        Ok(())
    }
}

/// Only constructed from the ordered LOD0 source-face producer. Legacy
/// positions, contact lift and welt lip are deliberately ignored.
pub struct Reference {
    side: LegSide,
    chart: GeneratedMesh,
    ancestors: Vec<SourceFaceReference>,
    physical: Vec<u32>,
    faces: Vec<Face>,
    anchors: Vec<DVec3>,
    normals: Vec<DVec3>,
    body: BodySurface,
}

impl Reference {
    pub fn posed(recipe: &Recipe, side: LegSide, pose: &PoseParams) -> Result<Self, String> {
        Ok(Self::source(recipe, side, Some(pose))?.0)
    }

    /// Bind coordinates avoid skinning the garment twice in the dynamic solver.
    pub(crate) fn source(
        recipe: &Recipe,
        side: LegSide,
        pose: Option<&PoseParams>,
    ) -> Result<(Self, GeneratedMesh), String> {
        use crate::skin_palette::{palette_mat4s, skin_point};
        use reachin_body::{BodySource, evaluate_pose};
        if let Some(pose) = pose {
            if !(0.0..=1.).contains(&pose.knee_bend)
                || !(-1.0..=1.).contains(&pose.hip_shift)
                || !(0.0..=1.).contains(&pose.heel_arch)
                || pose.animate_walk
            {
                return Err("invalid static pose".into());
            }
            if pose.mannequin != recipe.pose.mannequin {
                return Err("body identity mismatch".into());
            }
        }
        let mut ancestors = Vec::new();
        let (assets, _) = crate::mesher::generate_selected_source(
            recipe,
            side,
            Some(&mut ancestors),
            None,
            true,
        )?;
        let chart = assets.lod0;
        let mut body = assets.body_preview;
        let mut normals = vec![DVec3::ZERO; body.vertices.len()];
        if let Some(pose) = pose {
            let profile = BodySource::Bundled(pose.mannequin).load()?;
            let palette = palette_mat4s(&evaluate_pose(profile.skeleton(), pose, 0.));
            for v in &mut body.vertices {
                v.position = skin_point(
                    Vec3::from_array(v.position),
                    &v.joints,
                    &v.weights,
                    &palette,
                )
                .to_array();
                if !DVec3::from(v.position.map(f64::from)).is_finite() {
                    return Err("invalid posed collider".into());
                }
            }
        }
        let source = body.indices.as_chunks::<3>().0;
        let position = |id: u32| DVec3::from(body.vertices[id as usize].position.map(f64::from));
        for &ids in source {
            let [a, b, c] = ids.map(position);
            let area = (b - a).cross(c - a);
            for id in ids {
                normals[id as usize] += area
            }
        }
        let mut physical = vec![u32::MAX; chart.vertices.len()];
        let mut anchors = Vec::new();
        let mut directions = Vec::new();
        let mut faces = Vec::new();
        let mut keys = BTreeMap::new();
        if ancestors.len() != chart.tri_count() || ancestors.is_empty() {
            return Err("missing ancestry".into());
        }
        for (ids, ancestor) in chart.indices.as_chunks::<3>().0.iter().zip(&ancestors) {
            if source.get(ancestor.source_triangle as usize) != Some(&ancestor.source_vertices) {
                return Err("stale source triangle".into());
            }
            for (&id, weights) in ids.iter().zip(ancestor.barycentric) {
                if weights.iter().any(|w| !(0.0..=1.).contains(w))
                    || (weights.iter().sum::<f64>() - 1.).abs() > 1e-8
                {
                    return Err("invalid source weights".into());
                }
                let mut key = Vec::new();
                let mut p = DVec3::ZERO;
                let mut n = DVec3::ZERO;
                for (corner, w) in ancestor.source_vertices.into_iter().zip(weights) {
                    if w == 0. {
                        continue;
                    }
                    key.push((corner, w.to_bits()));
                    p += position(corner) * w;
                    n += normals[corner as usize].normalize_or_zero() * w;
                }
                key.sort_unstable();
                let physical_id = *keys.entry(key).or_insert_with(|| {
                    let index = anchors.len() as u32;
                    anchors.push(p);
                    directions.push(n.normalize_or_zero());
                    index
                });
                let slot = &mut physical[id as usize];
                if *slot != u32::MAX && *slot != physical_id {
                    return Err("ambiguous seam".into());
                }
                *slot = physical_id;
            }
            faces.push(ids.map(|id| physical[id as usize]));
        }
        if physical.contains(&u32::MAX) {
            return Err("unmapped chart vertex".into());
        }
        Ok((
            Self {
                side,
                chart,
                ancestors,
                physical,
                faces,
                anchors,
                normals: directions,
                body: BodySurface::new(&body),
            },
            body,
        ))
    }
    pub fn chart(&self) -> (&GeneratedMesh, LegSide, &[SourceFaceReference], &[u32]) {
        (&self.chart, self.side, &self.ancestors, &self.physical)
    }
    /// Commit history only after both offset surfaces have passed validation.
    pub fn compress(
        &self,
        session: &mut Session,
        control: Control,
        policy: Policy,
        stand_off_m: f64,
        plate: Option<Plane>,
    ) -> Checked<Envelope> {
        let mut trial = session.clone();
        trial.apply(control)?;
        let result = self.build(&trial, policy, stand_off_m, plate)?;
        *session = trial;
        Ok(result)
    }

    /// Stand-off is the explicitly requested support distance from the
    /// source collider to the inner face. No implicit inflation on failure.
    pub fn build(
        &self,
        session: &Session,
        policy: Policy,
        stand_off_m: f64,
        plate: Option<Plane>,
    ) -> Checked<Envelope> {
        let h = Offsets::new(session, policy)?;
        if !stand_off_m.is_finite() || stand_off_m < h.air_m || stand_off_m > 0.02 {
            return Err("invalid stand-off in metres");
        }
        let middle = self
            .anchors
            .iter()
            .zip(&self.normals)
            .map(|(&p, &n)| p + n * (stand_off_m + h.inner_m))
            .collect();
        Surface {
            middle,
            normal: self.normals.clone(),
            faces: self.faces.clone(),
        }
        .build(h, Some(&self.body), plate)
    }
}
pub(crate) mod resampled_rim;
#[cfg(test)]
mod tests;
