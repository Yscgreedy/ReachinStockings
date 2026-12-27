//! Evaluate the already frozen physical topology on a new source pose.
//! Old geometry is sampled for material error only: its invalid physical
//! topology is never substituted for the certified replacement.
use super::*;
use crate::{GeneratedMesh, conformal_clearance::BodySurface};

#[derive(Debug, Clone, Copy)]
pub struct SourceSupport {
    pub source_triangle: u32,
    pub source_vertices: [u32; 3],
    pub barycentric: [f64; 3],
}

impl SourceSupport {
    fn key(self) -> Vec<(u32, u64)> {
        let mut key: Vec<_> = self
            .source_vertices
            .into_iter()
            .zip(self.barycentric)
            .filter(|(_, w)| *w != 0.)
            .map(|(v, w)| (v, w.to_bits()))
            .collect();
        key.sort_unstable();
        key
    }
}

/// One representative original source-face support per immutable physical ID.
/// All alternative chart corners must have precisely the same nonzero IDs
/// and barycentric bits; no position welding or pose-dependent identity.
pub(crate) fn freeze_supports(
    reference: &Reference,
    body: &GeneratedMesh,
) -> Result<Vec<SourceSupport>, &'static str> {
    let mut result = vec![None::<SourceSupport>; reference.anchors.len()];
    for (&face, source) in reference.faces.iter().zip(&reference.ancestors) {
        if body
            .indices
            .as_chunks::<3>()
            .0
            .get(source.source_triangle as usize)
            != Some(&source.source_vertices)
        {
            return Err("stale source triangle");
        }
        for (id, barycentric) in face.into_iter().zip(source.barycentric) {
            if barycentric.iter().any(|w| !(0.0..=1.).contains(w))
                || (barycentric.iter().sum::<f64>() - 1.).abs() > 1e-8
            {
                return Err("invalid frozen barycentric support");
            }
            let s = SourceSupport {
                source_triangle: source.source_triangle,
                source_vertices: source.source_vertices,
                barycentric,
            };
            let slot = &mut result[id as usize];
            if let Some(old) = slot {
                if old.key() != s.key() {
                    return Err("ambiguous frozen source support");
                }
            } else {
                *slot = Some(s);
            }
        }
    }
    result
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("missing frozen source support")
}

/// Re-evaluated four-layer geometry receipts in SI units. Reference metric
/// area and arc lengths remain the original immutable chart receipts.
#[derive(Debug)]
pub struct ReplayGeometry {
    pub envelope: Envelope,
    pub retained_anchors_m: Vec<DVec3>,
    pub max_rim_error_m: [f64; 4],
    pub max_patch_error_m: [f64; 4],
    pub max_patch_area_relative: [f64; 4],
    pub whole_area_relative: [f64; 4],
    pub arcs: Vec<RimArc>,
}

pub(crate) fn source_frame(
    body: &GeneratedMesh,
    supports: &[SourceSupport],
) -> Result<(Vec<DVec3>, Vec<DVec3>), &'static str> {
    let position: Vec<_> = body
        .vertices
        .iter()
        .map(|v| DVec3::from(v.position.map(f64::from)))
        .collect();
    let mut normals = vec![DVec3::ZERO; position.len()];
    for &t in body.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|v| position[v as usize]);
        let n = (b - a).cross(c - a);
        if !n.is_finite() {
            return Err("nonfinite posed source face");
        }
        for v in t {
            normals[v as usize] += n;
        }
    }
    let mut anchors = Vec::with_capacity(supports.len());
    let mut directions = Vec::with_capacity(supports.len());
    for s in supports {
        if body
            .indices
            .as_chunks::<3>()
            .0
            .get(s.source_triangle as usize)
            != Some(&s.source_vertices)
        {
            return Err("stale posed source triangle");
        }
        let mut p = DVec3::ZERO;
        let mut n = DVec3::ZERO;
        let mut corners: Vec<_> = s
            .source_vertices
            .into_iter()
            .zip(s.barycentric)
            .filter(|(_, w)| *w != 0.)
            .collect();
        corners.sort_unstable_by_key(|(v, _)| *v);
        for (v, w) in corners {
            p += position[v as usize] * w;
            n += normals[v as usize].normalize_or_zero() * w;
        }
        if !p.is_finite() || !n.is_finite() || n.length_squared() == 0. {
            return Err("invalid posed source frame");
        }
        anchors.push(p);
        directions.push(n.normalize());
    }
    Ok((anchors, directions))
}

pub(crate) fn replay_geometry(
    reference: &Reference,
    recipe: &Recipe,
    frozen: &PhysicalCandidate,
    supports: &[SourceSupport],
    posed: &GeneratedMesh,
    stand_off_m: f64,
) -> Result<ReplayGeometry, &'static str> {
    let (anchors, normals) = source_frame(posed, supports)?;
    let h = frozen.envelope.offsets();
    // Keep the exact already accepted thickness and stand-off.
    let middle: Vec<_> = anchors
        .iter()
        .zip(&normals)
        .map(|(&p, &n)| p + n * (stand_off_m + h.inner_m))
        .collect();
    let inner: Vec<_> = middle
        .iter()
        .zip(&normals)
        .map(|(&p, &n)| p - n * h.inner_m)
        .collect();
    let outer: Vec<_> = middle
        .iter()
        .zip(&normals)
        .map(|(&p, &n)| p + n * h.outer_m)
        .collect();
    let layers = [
        anchors.as_slice(),
        middle.as_slice(),
        inner.as_slice(),
        outer.as_slice(),
    ];
    let old = &reference.faces;
    let new: Vec<_> = frozen.faces.iter().map(|f| f.stable_vertices).collect();
    let retire: BTreeSet<_> = frozen.retired.iter().map(|p| p.stable_id).collect();
    let loops = rings(&boundary(old)?)?;
    let chart = MaterialChart::new(reference, recipe)?;
    // Re-evaluate immutable arcs, never search a new set of retirements.
    let hard = 2. * h.inner_m.max(h.outer_m);
    let (arcs, retired, old_ring, new_ring, _) =
        ring_replacement(&loops, &retire, &chart, &layers, hard)?;
    if retired.len() != frozen.retired.len()
        || retired.iter().zip(&frozen.retired).any(|(a, b)| {
            a.stable_id != b.stable_id
                || a.replacement_edge != b.replacement_edge
                || a.t.to_bits() != b.t.to_bits()
        })
        || old_ring != frozen.original_reference_ring_lengths_m
        || new_ring != frozen.replacement_reference_ring_lengths_m
    {
        return Err("frozen material rim changed");
    }
    let mut max_rim_error_m = [0_f64; 4];
    for arc in &arcs {
        for (a, b) in max_rim_error_m.iter_mut().zip(arc.max_error_m) {
            *a = a.max(b);
        }
    }
    let mut max_patch_error_m = [0_f64; 4];
    for f in &frozen.faces {
        for o in f.overlay.iter().flatten() {
            // These polygon vertices were certified to cover the old and
            // new chart patches in bind. Piecewise-affine differences over a
            // fixed convex polygon attain their maximum norm at a corner.
            for (&a, &b) in o.old_weights.iter().zip(&o.new_weights) {
                for k in 0..4 {
                    let point = |t: Tri, w: [f64; 3]| -> DVec3 {
                        t.into_iter()
                            .zip(w)
                            .map(|(v, w)| layers[k][v as usize] * w)
                            .sum()
                    };
                    max_patch_error_m[k] = max_patch_error_m[k]
                        .max(point(old[o.old_face], a).distance(point(f.stable_vertices, b)));
                }
            }
        }
    }
    if max_patch_error_m
        .iter()
        .any(|e| !e.is_finite() || e + GEOMETRIC_RESERVE_M > PATCH_ERROR_M)
    {
        return Err("posed continuous same-material patch error budget");
    }
    let mut max_patch_area_relative = [0_f64; 4];
    for p in &frozen.patches {
        let before: Vec<_> = p.old_faces.iter().map(|&i| old[i]).collect();
        let after: Vec<_> = frozen
            .faces
            .iter()
            .filter(|f| {
                f.overlay
                    .as_ref()
                    .is_some_and(|oo| oo.iter().any(|o| p.old_faces.contains(&o.old_face)))
            })
            .map(|f| f.stable_vertices)
            .collect();
        if after.is_empty() {
            return Err("missing frozen patch");
        }
        let a = area(&before, &layers);
        let b = area(&after, &layers);
        for k in 0..4 {
            let r = rel(a[k], b[k]);
            if !r.is_finite() || r > PATCH_AREA_REL_LIMIT {
                return Err("posed patch geometry area budget");
            }
            max_patch_area_relative[k] = max_patch_area_relative[k].max(r);
        }
    }
    let a = area(old, &layers);
    let b = area(&new, &layers);
    let whole_area_relative = std::array::from_fn(|k| rel(a[k], b[k]));
    if whole_area_relative
        .iter()
        .any(|&v| !v.is_finite() || v > TOTAL_AREA_REL_LIMIT)
    {
        return Err("posed whole geometry area budget");
    }
    let dense_positions = |v: &[DVec3]| {
        frozen
            .retained_ids
            .iter()
            .map(|&i| v[i as usize])
            .collect::<Vec<_>>()
    };
    let envelope = Surface {
        middle: dense_positions(&middle),
        normal: dense_positions(&normals),
        faces: frozen.envelope.faces().to_vec(),
    }
    .build(h, Some(&BodySurface::new(posed)), None)?;
    if envelope.rim() != frozen.envelope.rim() {
        return Err("frozen physical rim changed");
    }
    for (i, &id) in frozen.retained_ids.iter().enumerate() {
        if envelope.middle()[i] != middle[id as usize]
            || envelope.inner()[i] != inner[id as usize]
            || envelope.outer()[i] != outer[id as usize]
        {
            return Err("retained source position changed");
        }
    }
    Ok(ReplayGeometry {
        envelope,
        retained_anchors_m: dense_positions(&anchors),
        max_rim_error_m,
        max_patch_error_m,
        max_patch_area_relative,
        whole_area_relative,
        arcs,
    })
}
