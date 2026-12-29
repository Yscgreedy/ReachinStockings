//! Nominal relaxed-chart mass transfer for a frozen physical topology.
//! Face-local periodic lifts leave the physical seam welded. Worn bind
//! geometry is recorded separately; it never determines nominal mass.
use super::{
    MaterialChart, PatchOverlay, PhysicalCandidate, REL_LEDGER_LIMIT, Reference, Tri, overlay, rel,
};
use crate::SourceFaceReference;
use glam::{DVec2, DVec3};
use reachin_core::{Recipe, industrial::Source};
use std::collections::{BTreeMap, BTreeSet};

// Exact identities of the inputs used by the replay, not a persistent ABI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceIdentity {
    pub body_sha256: [u8; 32],
    pub chart_sha256: [u8; 32],
    /// Stable physical topology, source supports and material-transfer ledger.
    pub physical_sha256: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WornBindMetric {
    /// C0 = F0^T F0 in the face-local, metre-scaled relaxed chart (uu, uv, vv).
    pub c0: [f64; 3],
    pub hoop: f64,
    pub axial: f64,
    pub shear: f64,
    pub area_ratio: f64,
    pub area_m2: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialTriangle {
    pub stable_vertices: [u32; 3],
    /// Metric coordinates in a local periodic lift, not a global UV chart.
    pub relaxed_corners_m: [DVec2; 3],
    pub relaxed_area_m2: f64,
    pub worn_bind: WornBindMetric,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OriginalMaterialFace {
    pub old_face: usize,
    pub source_triangle: u32,
    pub source_vertices: [u32; 3],
    pub source_weights: [[f64; 3]; 3],
    pub triangle: MaterialTriangle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalMaterialFace {
    pub stable_id: u32,
    pub dense_vertices: [u32; 3],
    pub triangle: MaterialTriangle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NominalMassContribution {
    pub old_face: usize,
    pub physical_face_id: u32,
    pub stable_node: u32,
    pub dense_node: u32,
    /// Integral of the destination linear shape function over the old/new
    /// material intersection, in relaxed square metres.
    pub supported_area_m2: f64,
    pub mass_kg: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NominalNodeMass {
    pub stable_id: u32,
    pub mass_kg: f64,
}

/// Immutable, source-backed engineering reference. This is not a measured
/// yarn ledger, stress-free embedded 3D rest shape, or dynamics state.
#[derive(Debug, Clone, PartialEq)]
pub struct NominalMaterialReference {
    identity: SourceIdentity,
    relaxed_scale_m: [f64; 2],
    fabric_input_source: Source,
    max_periodic_corner_residual_turns: f64,
    estimated_areal_density_kg_m2: f64,
    original_faces: Vec<OriginalMaterialFace>,
    physical_faces: Vec<PhysicalMaterialFace>,
    contributions: Vec<NominalMassContribution>,
    nodes: Vec<NominalNodeMass>,
    original_area_m2: f64,
    nominal_mass_kg: f64,
}

impl NominalMaterialReference {
    pub fn source_identity(&self) -> &SourceIdentity {
        &self.identity
    }
    pub fn relaxed_scale_m(&self) -> [f64; 2] {
        self.relaxed_scale_m
    }
    /// Provenance of the industrial input geometry, not of the mass estimate.
    pub fn fabric_input_source(&self) -> Source {
        self.fabric_input_source
    }
    /// Maximum circular U discrepancy between render copies of one source ID.
    pub fn max_periodic_corner_residual_turns(&self) -> f64 {
        self.max_periodic_corner_residual_turns
    }
    pub fn estimated_areal_density_kg_m2(&self) -> f64 {
        self.estimated_areal_density_kg_m2
    }
    pub fn original_faces(&self) -> &[OriginalMaterialFace] {
        &self.original_faces
    }
    pub fn physical_faces(&self) -> &[PhysicalMaterialFace] {
        &self.physical_faces
    }
    /// Sorted by (old face, destination stable face ID, destination dense node).
    pub fn contributions(&self) -> &[NominalMassContribution] {
        &self.contributions
    }
    /// Indexed exactly like the frozen envelope. Fixed nodes have physical
    /// mass too; a future solver must handle inverse mass independently.
    pub fn nodes(&self) -> &[NominalNodeMass] {
        &self.nodes
    }
    pub fn original_area_m2(&self) -> f64 {
        self.original_area_m2
    }
    pub fn nominal_mass_kg(&self) -> f64 {
        self.nominal_mass_kg
    }
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}

fn close(a: f64, b: f64) -> bool {
    positive(a) && positive(b) && rel(a, b) <= REL_LEDGER_LIMIT
}

fn area(q: [DVec2; 3]) -> f64 {
    (q[1] - q[0]).perp_dot(q[2] - q[0]) * 0.5
}

/// The producer wraps and interpolates in f32. A wrapped cut-edge copy
/// can differ by a few ulps after subtracting its integer turn. Use the
/// first source corner per immutable physical ID, as MaterialChart does,
/// with a bounded representational tolerance here, not in the strict
/// retessellated patch proof.
const PERIODIC_COPY_TOLERANCE_TURNS: f64 = 4.0 * f32::EPSILON as f64;

struct WeldedChart {
    corners: Vec<DVec2>,
    scale: DVec2,
    max_residual: f64,
}

impl WeldedChart {
    fn new(reference: &Reference, scale: DVec2) -> Result<Self, &'static str> {
        if reference.chart.vertices.len() != reference.physical.len() {
            return Err("invalid source chart identity");
        }
        let mut corners = vec![None::<DVec2>; reference.anchors.len()];
        let mut max_residual: f64 = 0.;
        for (v, &id) in reference.chart.vertices.iter().zip(&reference.physical) {
            if v.uv[1] != v.s_param
                || !v.uv.iter().all(|v| v.is_finite())
                || !(0.0..=2.0).contains(&v.uv[0])
                || !(0.0..=1.0).contains(&v.uv[1])
            {
                return Err("invalid material source chart corner");
            }
            let p = DVec2::from_array(v.uv.map(f64::from));
            let slot = corners
                .get_mut(id as usize)
                .ok_or("invalid physical chart corner")?;
            if let Some(canonical) = slot {
                let delta = p.x - canonical.x;
                let shift = delta.round();
                let residual = (delta - shift).abs();
                if p.y != canonical.y
                    || shift.abs() > 1.
                    || (shift == 0. && delta != 0.)
                    || residual > PERIODIC_COPY_TOLERANCE_TURNS
                {
                    return Err("inconsistent periodic material source corner");
                }
                max_residual = max_residual.max(residual);
            } else {
                *slot = Some(p);
            }
        }
        Ok(Self {
            corners: corners
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .ok_or("missing material chart corner")?,
            scale,
            max_residual,
        })
    }

    fn face(&self, ids: Tri) -> Result<[DVec2; 3], &'static str> {
        let a = self.corners[ids[0] as usize].x;
        let q = ids.map(|id| {
            let p = self.corners[id as usize];
            let d = p.x - a;
            DVec2::new(a + (d - d.round()), p.y) * self.scale
        });
        if q.iter()
            .any(|a| q.iter().any(|b| (a.x - b.x).abs() >= 0.5 * self.scale.x))
        {
            return Err("ambiguous face-local periodic lift");
        }
        Ok(q)
    }
}

fn points(chart: &overlay::Chart, ids: Tri) -> Result<[DVec2; 3], &'static str> {
    let [a, b, c] = ids;
    Ok([
        *chart.get(&a).ok_or("missing local material vertex")?,
        *chart.get(&b).ok_or("missing local material vertex")?,
        *chart.get(&c).ok_or("missing local material vertex")?,
    ])
}

fn material_triangle(
    ids: Tri,
    q: [DVec2; 3],
    worn: &[DVec3],
) -> Result<MaterialTriangle, &'static str> {
    let du = q[1] - q[0];
    let dv = q[2] - q[0];
    let determinant = du.perp_dot(dv);
    let relaxed_area_m2 = determinant.abs() * 0.5;
    if !q.iter().all(|p| p.is_finite()) || !positive(relaxed_area_m2) {
        return Err("degenerate relaxed material triangle");
    }
    let [a, b, c] = ids.map(|i| worn[i as usize]);
    let x = b - a;
    let y = c - a;
    let f_u = (x * dv.y - y * du.y) / determinant;
    let f_v = (y * du.x - x * dv.x) / determinant;
    let c0 = [f_u.length_squared(), f_u.dot(f_v), f_v.length_squared()];
    let hoop = c0[0].sqrt();
    let axial = c0[2].sqrt();
    let area_ratio = f_u.cross(f_v).length();
    let worn_area = x.cross(y).length() * 0.5;
    let shear = c0[1] / (hoop * axial);
    if !c0.iter().all(|x| x.is_finite())
        || !positive(hoop)
        || !positive(axial)
        || !shear.is_finite()
        || shear.abs() >= 1.
        || !positive(area_ratio)
        || !close(worn_area, relaxed_area_m2 * area_ratio)
    {
        return Err("degenerate worn bind metric");
    }
    Ok(MaterialTriangle {
        stable_vertices: ids,
        relaxed_corners_m: q,
        relaxed_area_m2,
        worn_bind: WornBindMetric {
            c0,
            hoop,
            axial,
            shear,
            area_ratio,
            area_m2: worn_area,
        },
    })
}

fn same_source(a: SourceFaceReference, b: SourceFaceReference) -> bool {
    a.source_triangle == b.source_triangle
        && a.source_vertices == b.source_vertices
        && a.barycentric == b.barycentric
}

fn same_overlay(a: &PatchOverlay, b: &PatchOverlay) -> bool {
    a.old_face == b.old_face
        && a.source_triangle == b.source_triangle
        && a.source_vertices == b.source_vertices
        && a.reference_area_m2 == b.reference_area_m2
        && a.source_weights == b.source_weights
        && a.old_weights == b.old_weights
        && a.new_weights == b.new_weights
}

/// Integrate the three destination hat functions over the convex
/// intersection polygon. Each fan triangle is integrated exactly for
/// linear functions; no nearest-node assignment or uniform patch split.
fn integral(old_q: [DVec2; 3], o: &PatchOverlay) -> Result<[f64; 3], &'static str> {
    let len = o.old_weights.len();
    if len < 3 || o.new_weights.len() != len || o.source_weights.len() != len {
        return Err("invalid material overlay polygon");
    }
    let polygon: Vec<DVec2> = o
        .old_weights
        .iter()
        .map(|w| old_q.into_iter().zip(w).map(|(p, w)| p * *w).sum())
        .collect();
    let sign = area(old_q).signum();
    let mut weights = [0.; 3];
    let mut sum_area = 0.;
    for i in 1..len - 1 {
        let a = area([polygon[0], polygon[i], polygon[i + 1]]) * sign;
        // The verified clipped polygon may repeat a corner or carry
        // roundoff-sized zero-area fan triangles.
        if !a.is_finite() || a < -o.reference_area_m2 * 1e-12 {
            return Err("invalid oriented material overlay fan");
        }
        let a = a.max(0.);
        sum_area += a;
        for (k, w) in weights.iter_mut().enumerate() {
            *w += a * (o.new_weights[0][k] + o.new_weights[i][k] + o.new_weights[i + 1][k]) / 3.;
        }
    }
    if !close(o.reference_area_m2, sum_area)
        || !weights.into_iter().all(positive)
        || !close(o.reference_area_m2, weights.iter().sum())
    {
        return Err("mass overlay integral is not conserved");
    }
    Ok(weights)
}

fn nominal_density(recipe: &Recipe) -> Result<f64, &'static str> {
    let spec = &recipe.industrial;
    spec.validate()
        .map_err(|_| "invalid industrial mass inputs")?;
    let denier = spec
        .estimated_denier()
        .ok_or("invalid estimated denier for mass")?;
    let raw =
        denier * spec.loop_length_mm as f32 * spec.wales_per_cm as f32 * spec.courses_per_cm as f32
            / 900_000.0;
    // Do not accept the estimator's nonfinite emergency fallback.
    if !raw.is_finite() || raw <= 0. {
        return Err("nonfinite industrial areal-density estimate");
    }
    let rho = f64::from(spec.areal_density_kg_m2());
    positive(rho)
        .then_some(rho)
        .ok_or("invalid industrial areal-density estimate")
}

pub(crate) fn build(
    reference: &Reference,
    recipe: &Recipe,
    frozen: &PhysicalCandidate,
    stand_off_m: f64,
    identity: &SourceIdentity,
) -> Result<NominalMaterialReference, &'static str> {
    let rho = nominal_density(recipe)?;
    // Use the same nominal metre scale as the accepted material overlay.
    let nominal = reachin_core::strain::Reference::from_recipe(recipe)
        .ok_or("invalid nominal material scale")?;
    let welded = WeldedChart::new(reference, DVec2::from_array(nominal.metres.map(f64::from)))?;
    let chart = MaterialChart::new(reference, recipe)?;
    let old = &reference.faces;
    let n = reference.anchors.len();
    let ids = &frozen.retained_ids;
    if old.len() != reference.ancestors.len()
        || old.is_empty()
        || ids.is_empty()
        || ids.len() != frozen.envelope.middle().len()
        || frozen.faces.len() != frozen.envelope.faces().len()
    {
        return Err("inconsistent frozen material topology");
    }
    let dense: BTreeMap<_, _> = ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i as u32))
        .collect();
    let retired: BTreeSet<_> = frozen.retired.iter().map(|p| p.stable_id).collect();
    if dense.len() != ids.len()
        || retired.len() != frozen.retired.len()
        || dense.len() + retired.len() != n
        || dense
            .keys()
            .any(|id| *id as usize >= n || retired.contains(id))
        || retired.iter().any(|id| *id as usize >= n)
    {
        return Err("invalid retained or retired material identities");
    }
    let h = frozen.envelope.offsets();
    let middle: Vec<_> = reference
        .anchors
        .iter()
        .zip(&reference.normals)
        .map(|(&p, &v)| p + v * (stand_off_m + h.inner_m))
        .collect();
    let inner: Vec<_> = middle
        .iter()
        .zip(&reference.normals)
        .map(|(&p, &v)| p - v * h.inner_m)
        .collect();
    let outer: Vec<_> = middle
        .iter()
        .zip(&reference.normals)
        .map(|(&p, &v)| p + v * h.outer_m)
        .collect();
    if ids.iter().enumerate().any(|(i, &id)| {
        middle[id as usize] != frozen.envelope.middle()[i]
            || inner[id as usize] != frozen.envelope.inner()[i]
            || outer[id as usize] != frozen.envelope.outer()[i]
    }) {
        return Err("frozen worn-bind identity mismatch");
    }
    let layers = [
        reference.anchors.as_slice(),
        middle.as_slice(),
        inner.as_slice(),
        outer.as_slice(),
    ];

    let mut original_faces = Vec::with_capacity(old.len());
    for (ordinal, &t) in old.iter().enumerate() {
        let source = reference.ancestors[ordinal];
        original_faces.push(OriginalMaterialFace {
            old_face: ordinal,
            source_triangle: source.source_triangle,
            source_vertices: source.source_vertices,
            source_weights: source.barycentric,
            triangle: material_triangle(t, welded.face(t)?, &middle)?,
        });
    }

    // Locate every old parent in exactly one patch or in one surviving face.
    let mut patch_by_old = vec![None; old.len()];
    for (i, p) in frozen.patches.iter().enumerate() {
        if p.old_faces.is_empty() {
            return Err("empty material patch");
        }
        for &fi in &p.old_faces {
            let slot = patch_by_old
                .get_mut(fi)
                .ok_or("invalid material patch source face")?;
            if slot.replace(i).is_some() {
                return Err("duplicate old material patch face");
            }
        }
    }
    let mut groups = vec![Vec::new(); frozen.patches.len()];
    let mut solids = BTreeSet::new();
    let mut stable_faces = BTreeSet::new();
    let mut physical_faces = vec![None; frozen.faces.len()];
    let mut contributions = Vec::new();
    let mut add = |old_face,
                   physical_face_id,
                   stable_vertices: Tri,
                   dense_vertices: [u32; 3],
                   support: [f64; 3]| {
        for ((stable_node, dense_node), supported_area_m2) in
            stable_vertices.into_iter().zip(dense_vertices).zip(support)
        {
            contributions.push(NominalMassContribution {
                old_face,
                physical_face_id,
                stable_node,
                dense_node,
                supported_area_m2,
                mass_kg: rho * supported_area_m2,
            });
        }
    };
    for (i, (f, &d)) in frozen.faces.iter().zip(frozen.envelope.faces()).enumerate() {
        if !stable_faces.insert(f.stable_id)
            || f.stable_vertices
                .into_iter()
                .zip(d)
                .any(|(s, d)| dense.get(&s) != Some(&d))
        {
            return Err("frozen material stable/dense face mismatch");
        }
        match (&f.overlay, f.original_source) {
            (None, Some(s)) => {
                let ordinal = f.stable_id as usize;
                if old.get(ordinal) != Some(&f.stable_vertices)
                    || patch_by_old[ordinal].is_some()
                    || !solids.insert(ordinal)
                    || !same_source(s, reference.ancestors[ordinal])
                {
                    return Err("invalid surviving material source identity");
                }
                let triangle = original_faces[ordinal].triangle;
                physical_faces[i] = Some(PhysicalMaterialFace {
                    stable_id: f.stable_id,
                    dense_vertices: d,
                    triangle,
                });
                add(
                    ordinal,
                    f.stable_id,
                    f.stable_vertices,
                    d,
                    [triangle.relaxed_area_m2 / 3.; 3],
                );
            }
            (Some(overlaps), None) if f.stable_id as usize >= old.len() => {
                let first = overlaps
                    .first()
                    .ok_or("empty replacement material overlay")?;
                let group = patch_by_old
                    .get(first.old_face)
                    .copied()
                    .flatten()
                    .ok_or("overlay missing old patch")?;
                if overlaps
                    .iter()
                    .any(|o| patch_by_old.get(o.old_face).copied().flatten() != Some(group))
                {
                    return Err("replacement mixes material patch identities");
                }
                groups[group].push(i);
            }
            _ => return Err("ambiguous physical material face provenance"),
        }
    }
    if solids.len() + patch_by_old.iter().filter(|p| p.is_some()).count() != old.len() {
        return Err("missing original material face");
    }
    for (p, group) in frozen.patches.iter().zip(groups) {
        if group.is_empty() {
            return Err("missing destination material patch");
        }
        let originals: Vec<_> = p.old_faces.iter().map(|&i| (i, old[i])).collect();
        let local = chart.patch(&originals)?;
        let new: Vec<_> = group
            .iter()
            .map(|&i| frozen.faces[i].stable_vertices)
            .collect();
        let sign = area(points(&local, originals[0].1)?).signum();
        // Reconstruct the ordered intersections rather than trusting a
        // mutable array of areas/weights or only checking the final total.
        let proof = overlay::verify(
            &originals,
            &new,
            &local,
            &layers,
            &reference.ancestors,
            sign,
        )?;
        if proof.old_a0 != p.old_reference_area_m2 || proof.new_a0 != p.new_reference_area_m2 {
            return Err("stale frozen patch material area");
        }
        for (&i, expected) in group.iter().zip(proof.per_face) {
            let f = &frozen.faces[i];
            let overlap = f
                .overlay
                .as_ref()
                .ok_or("missing frozen replacement material receipt")?;
            if overlap.len() != expected.len()
                || overlap
                    .iter()
                    .zip(&expected)
                    .any(|(a, b)| !same_overlay(a, b))
            {
                return Err("stale or invalid frozen material overlay");
            }
            let d = frozen.envelope.faces()[i];
            let triangle = material_triangle(
                f.stable_vertices,
                points(&local, f.stable_vertices)?,
                &middle,
            )?;
            physical_faces[i] = Some(PhysicalMaterialFace {
                stable_id: f.stable_id,
                dense_vertices: d,
                triangle,
            });
            for o in overlap {
                let support = integral(points(&local, old[o.old_face])?, o)?;
                add(o.old_face, f.stable_id, f.stable_vertices, d, support);
            }
        }
    }
    let physical_faces = physical_faces
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("missing physical material triangle")?;
    let by_id: BTreeMap<_, _> = physical_faces
        .iter()
        .enumerate()
        .map(|(i, f)| (f.stable_id, i))
        .collect();
    contributions.sort_by_key(|c| (c.old_face, c.physical_face_id, c.dense_node));
    let key = |c: &NominalMassContribution| (c.old_face, c.physical_face_id, c.dense_node);
    if contributions.windows(2).any(|w| key(&w[0]) == key(&w[1])) {
        return Err("duplicate material mass contribution");
    }
    let mut old_area = vec![0.; old.len()];
    let mut new_area = vec![0.; physical_faces.len()];
    let mut nodes: Vec<_> = ids
        .iter()
        .map(|&stable_id| NominalNodeMass {
            stable_id,
            mass_kg: 0.,
        })
        .collect();
    for c in &contributions {
        if !positive(c.supported_area_m2) || !positive(c.mass_kg) {
            return Err("nonpositive material mass contribution");
        }
        old_area[c.old_face] += c.supported_area_m2;
        new_area[by_id[&c.physical_face_id]] += c.supported_area_m2;
        nodes[c.dense_node as usize].mass_kg += c.mass_kg;
    }
    if old_area
        .iter()
        .zip(&original_faces)
        .any(|(&a, f)| !close(f.triangle.relaxed_area_m2, a))
        || new_area
            .iter()
            .zip(&physical_faces)
            .any(|(&a, f)| !close(f.triangle.relaxed_area_m2, a))
        || nodes.iter().any(|n| !positive(n.mass_kg))
    {
        return Err("incomplete material mass support");
    }
    let original_area_m2 = original_faces
        .iter()
        .map(|f| f.triangle.relaxed_area_m2)
        .sum::<f64>();
    let nominal_mass_kg = rho * original_area_m2;
    if !close(
        original_area_m2,
        physical_faces
            .iter()
            .map(|f| f.triangle.relaxed_area_m2)
            .sum(),
    ) || !close(nominal_mass_kg, nodes.iter().map(|n| n.mass_kg).sum())
    {
        return Err("whole nominal mass not conserved");
    }
    Ok(NominalMaterialReference {
        identity: identity.clone(),
        relaxed_scale_m: nominal.metres.map(f64::from),
        fabric_input_source: recipe.industrial.fabric_source,
        max_periodic_corner_residual_turns: welded.max_residual,
        estimated_areal_density_kg_m2: rho,
        original_faces,
        physical_faces,
        contributions,
        nodes,
        original_area_m2,
        nominal_mass_kg,
    })
}

#[cfg(test)]
mod tests;
