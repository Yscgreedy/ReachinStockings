//! Static physical-mesh prototype; never changes the render source chart.
use super::{Envelope, Plane, Reference, Surface};
use crate::SourceFaceReference;
use glam::DVec3;
use reachin_core::Recipe;
use std::collections::{BTreeMap, BTreeSet};

mod material;
pub(crate) mod material_handoff;
mod overlay;
pub(crate) mod replay;
mod topology;
pub(crate) use material::eligible_retirements;
use material::{MaterialChart, ring_replacement};
use topology::{boundary, components, manifold_fans, patch_components, rings};
const REL_LEDGER_LIMIT: f64 = 1e-8;
const RIM_ERROR_M: f64 = 0.000015;
const PATCH_ERROR_M: f64 = 0.000050;
const SEGMENT_REL_LIMIT: f64 = 0.003;
const RING_REL_LIMIT: f64 = 0.0001;
const PATCH_AREA_REL_LIMIT: f64 = 0.005;
const TOTAL_AREA_REL_LIMIT: f64 = 0.0001;
const CHORD_RESERVE_M: f64 = 0.000005;
const MAX_RETIRE: usize = 8;
const GEOMETRIC_RESERVE_M: f64 = 1e-10;

#[derive(Debug, Clone)]
pub struct PatchOverlay {
    /// Ordinal in the original SourceFaceReference-aligned mesh.
    pub old_face: usize,
    pub source_triangle: u32,
    pub source_vertices: [u32; 3],
    /// Original source barycentric composition at every overlay polygon corner.
    pub source_weights: Vec<[f64; 3]>,
    pub reference_area_m2: f64,
    /// Corresponding convex polygon corners in the old and new triangles.
    pub old_weights: Vec<[f64; 3]>,
    pub new_weights: Vec<[f64; 3]>,
}

#[derive(Debug)]
pub struct PhysicalFace {
    pub stable_id: u32,
    pub stable_vertices: [u32; 3],
    /// None for original surviving faces. Rebuilt faces always carry the
    /// complete many-old-face overlay rather than a fictitious source face.
    pub overlay: Option<Vec<PatchOverlay>>,
    pub original_source: Option<SourceFaceReference>,
}

#[derive(Debug)]
pub struct RetiredPoint {
    pub stable_id: u32,
    pub replacement_edge: [u32; 2],
    pub t: f64,
}

#[derive(Debug)]
pub struct RimArc {
    pub edge: [u32; 2],
    pub original_chain: Vec<u32>,
    pub original_reference_length_m: f64,
    pub replacement_reference_length_m: f64,
    pub old_geometry_lengths_m: [f64; 4],
    pub new_geometry_lengths_m: [f64; 4],
    pub max_error_m: [f64; 4],
}

#[derive(Debug)]
pub struct PatchReceipt {
    pub old_faces: Vec<usize>,
    pub old_reference_area_m2: f64,
    pub new_reference_area_m2: f64,
    pub max_error_m: [f64; 4],
    pub old_geometry_area_m2: [f64; 4],
    pub new_geometry_area_m2: [f64; 4],
}

#[derive(Debug)]
pub struct PhysicalCandidate {
    pub envelope: Envelope,
    /// Dense envelope vertex index -> original immutable identity.
    pub retained_ids: Vec<u32>,
    pub retained_anchors_m: Vec<DVec3>,
    pub faces: Vec<PhysicalFace>,
    pub retired: Vec<RetiredPoint>,
    pub arcs: Vec<RimArc>,
    pub patches: Vec<PatchReceipt>,
    pub original_reference_ring_lengths_m: Vec<f64>,
    pub replacement_reference_ring_lengths_m: Vec<f64>,
    pub original_geometry_area_m2: [f64; 4],
    pub candidate_geometry_area_m2: [f64; 4],
    /// No measured or reconstructed yarn mass/length follows from this chart.
    pub yarn_mass_kg: Option<f64>,
    pub yarn_length_m: Option<f64>,
}

impl PhysicalCandidate {
    pub(crate) fn rim_error(&self) -> f64 {
        self.arcs
            .iter()
            .flat_map(|a| a.max_error_m)
            .fold(0., f64::max)
    }
}

type Edge = [u32; 2];
type Tri = [u32; 3];

fn rel(a: f64, b: f64) -> f64 {
    (b - a).abs() / a.abs().max(f64::MIN_POSITIVE)
}
fn area(faces: &[Tri], layers: &[&[DVec3]; 4]) -> [f64; 4] {
    std::array::from_fn(|k| {
        faces
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| layers[k][i as usize]);
                (b - a).cross(c - a).length() * 0.5
            })
            .sum()
    })
}

pub(crate) fn make_candidate(
    reference: &Reference,
    previous: &Envelope,
    recipe: &Recipe,
    retire: &BTreeSet<u32>,
    hard: f64,
    plate: Option<Plane>,
) -> Result<PhysicalCandidate, &'static str> {
    if retire.is_empty() || retire.len() > MAX_RETIRE {
        return Err("retirement budget");
    }
    let old = previous.faces();
    let old_boundary = boundary(old)?;
    let rim: BTreeSet<_> = previous.rim().iter().copied().collect();
    if old_boundary.iter().copied().collect::<BTreeSet<_>>() != rim {
        return Err("physical rim identity mismatch");
    }
    let loops = rings(&old_boundary)?;
    if loops.len() != 2 || components(old) != 1 || !manifold_fans(old, &old_boundary) {
        return Err("unsupported original physical topology");
    }
    let layers = [
        reference.anchors.as_slice(),
        previous.middle(),
        previous.inner(),
        previous.outer(),
    ];
    let chart = MaterialChart::new(reference, recipe)?;
    let (arcs, retired, old_ring, new_ring, new_boundary) =
        ring_replacement(&loops, retire, &chart, &layers, hard)?;
    let groups = patch_components(old, retire);
    let changed: BTreeSet<_> = groups.iter().flatten().copied().collect();
    let mut receipt: Vec<_> = old
        .iter()
        .enumerate()
        .filter(|(i, _)| !changed.contains(i))
        .map(|(i, &t)| PhysicalFace {
            stable_id: i as u32,
            stable_vertices: t,
            overlay: None,
            original_source: Some(reference.ancestors[i]),
        })
        .collect();
    let mut patches = Vec::new();
    let mut next_face_id = old.len() as u32;
    for group in groups {
        let originals: Vec<_> = group.iter().map(|&i| (i, old[i])).collect();
        let old_tris: Vec<_> = originals.iter().map(|(_, t)| *t).collect();
        let local_boundary = boundary(&old_tris)?;
        let local_loops = rings(&local_boundary)?;
        let [polygon] = local_loops.as_slice() else {
            return Err("old star union is not a simple disk");
        };
        let boundary_ids: BTreeSet<_> = polygon.iter().copied().collect();
        let used: BTreeSet<_> = old_tris.iter().flatten().copied().collect();
        if used != boundary_ids {
            return Err("retained interior vertices require constrained insertion");
        }
        if old_tris.len() + 2 != polygon.len() || !manifold_fans(&old_tris, &local_boundary) {
            return Err("old star union lacks disk incidence proof");
        }
        for &[a, b] in &local_boundary {
            if (retire.contains(&a) || retire.contains(&b)) && !rim.contains(&[a, b]) {
                return Err("would modify non-rim patch boundary");
            }
        }
        let local = chart.patch(&originals)?;
        let uv = old_tris[0].map(|v| local[&v]);
        let sign = (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]).signum();
        let kept = polygon
            .iter()
            .copied()
            .filter(|v| !retire.contains(v))
            .collect();
        let new = overlay::triangulate(kept, &local, sign)?;
        let proof = overlay::verify(
            &originals,
            &new,
            &local,
            &layers,
            &reference.ancestors,
            sign,
        )?;
        if proof
            .max_error_m
            .iter()
            .any(|e| *e + GEOMETRIC_RESERVE_M > PATCH_ERROR_M)
        {
            return Err("continuous same-material patch error budget");
        }
        let a = area(&old_tris, &layers);
        let b = area(&new, &layers);
        if (0..4).any(|i| rel(a[i], b[i]) > PATCH_AREA_REL_LIMIT) {
            #[cfg(test)]
            eprintln!(
                "PATCH_AREA_REFUSAL group={group:?} retire={retire:?} relative={:?}",
                std::array::from_fn::<_, 4, _>(|i| rel(a[i], b[i]))
            );
            return Err("patch geometry area budget");
        }
        for (t, overlap) in new.into_iter().zip(proof.per_face) {
            receipt.push(PhysicalFace {
                stable_id: next_face_id,
                stable_vertices: t,
                overlay: Some(overlap),
                original_source: None,
            });
            next_face_id = next_face_id
                .checked_add(1)
                .ok_or("physical face identity overflow")?;
        }
        patches.push(PatchReceipt {
            old_faces: group,
            old_reference_area_m2: proof.old_a0,
            new_reference_area_m2: proof.new_a0,
            max_error_m: proof.max_error_m,
            old_geometry_area_m2: a,
            new_geometry_area_m2: b,
        });
    }
    let faces: Vec<_> = receipt.iter().map(|r| r.stable_vertices).collect();
    if boundary(&faces)?.into_iter().collect::<BTreeSet<_>>()
        != new_boundary.iter().copied().collect()
        || rings(&new_boundary)?.len() != 2
        || components(&faces) != 1
        || !manifold_fans(&faces, &new_boundary)
    {
        return Err("new rim or component identity changed");
    }
    let a = area(old, &layers);
    let b = area(&faces, &layers);
    if (0..4).any(|i| rel(a[i], b[i]) > TOTAL_AREA_REL_LIMIT) {
        return Err("whole geometry area budget");
    }
    let used: BTreeSet<_> = faces.iter().flatten().copied().collect();
    let retained_ids: Vec<_> = (0..previous.middle().len() as u32)
        .filter(|v| !retire.contains(v))
        .collect();
    if used.iter().copied().collect::<Vec<_>>() != retained_ids {
        return Err("retained source identity disappeared");
    }
    let map: BTreeMap<_, _> = retained_ids
        .iter()
        .enumerate()
        .map(|(i, &v)| (v, i as u32))
        .collect();
    let middle = retained_ids
        .iter()
        .map(|&v| previous.middle()[v as usize])
        .collect();
    let normal = retained_ids
        .iter()
        .map(|&v| reference.normals[v as usize])
        .collect();
    let envelope = Surface {
        middle,
        normal,
        faces: faces.iter().map(|t| t.map(|v| map[&v])).collect(),
    }
    .build(previous.offsets(), Some(&reference.body), plate)?;
    for (i, &id) in retained_ids.iter().enumerate() {
        if envelope.middle()[i] != previous.middle()[id as usize]
            || envelope.inner()[i] != previous.inner()[id as usize]
            || envelope.outer()[i] != previous.outer()[id as usize]
        {
            return Err("retained geometry changed");
        }
    }
    Ok(PhysicalCandidate {
        envelope,
        retained_anchors_m: retained_ids
            .iter()
            .map(|&v| reference.anchors[v as usize])
            .collect(),
        retained_ids,
        faces: receipt,
        retired,
        arcs,
        patches,
        original_reference_ring_lengths_m: old_ring,
        replacement_reference_ring_lengths_m: new_ring,
        original_geometry_area_m2: a,
        candidate_geometry_area_m2: b,
        yarn_mass_kg: None,
        yarn_length_m: None,
    })
}
