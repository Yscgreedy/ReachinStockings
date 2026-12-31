//! Inherited seam membership for the benchmark, independent of solved positions.
use std::collections::HashMap;

use glam::DVec3;

use crate::{GeneratedMesh, render_subdivision::ReferenceTriangle};

type PhysicalPoint = [(usize, u8); 3];

pub(super) struct SeamWitness {
    // Chart copies grouped by their exact dyadic identity on the source.
    points: Vec<(usize, usize)>,
}

impl SeamWitness {
    pub(super) fn build(
        source: &GeneratedMesh,
        source_weld: &[Option<usize>],
        linear: &GeneratedMesh,
        references: &[ReferenceTriangle],
        denominator: u8,
    ) -> Result<Self, String> {
        if denominator == 0 || linear.tri_count() != references.len() {
            return Err("seam witness reference dimensions do not match the linear mesh".into());
        }
        let source_faces = source.indices.as_chunks::<3>().0;
        let mut chart_keys = vec![None; linear.vertex_count()];
        let mut representatives = HashMap::<PhysicalPoint, usize>::new();
        let mut points = Vec::new();

        for (face, reference) in linear.indices.as_chunks::<3>().0.iter().zip(references) {
            let parent = source_faces
                .get(reference.source_triangle as usize)
                .ok_or("seam witness parent triangle is missing")?;
            let [Some(a), Some(b), Some(c)] = parent.map(|i| source_weld[i as usize]) else {
                return Err("seam witness source corner is unmapped".into());
            };
            let ids = [a, b, c];
            for (&i, bary) in face.iter().zip(reference.corners) {
                if bary.iter().map(|&w| u16::from(w)).sum::<u16>() != u16::from(denominator) {
                    return Err("seam witness has invalid reference weights".into());
                }
                let i = i as usize;
                let mut key = std::array::from_fn(|k| {
                    if bary[k] == 0 {
                        (usize::MAX, 0)
                    } else {
                        (ids[k], bary[k])
                    }
                });
                key.sort_unstable();
                let chart_key = chart_keys
                    .get_mut(i)
                    .ok_or("seam witness chart vertex is missing")?;
                if let Some(previous) = chart_key {
                    if *previous != key {
                        return Err("seam witness chart vertex has conflicting reference identities".into());
                    }
                } else {
                    *chart_key = Some(key);
                    let first = *representatives.entry(key).or_insert(i);
                    if first != i {
                        points.push((first, i));
                    }
                }
            }
        }
        // Sorted once, so every deformation can stream each group without
        // searching for correspondences or comparing all pairs of chart copies.
        points.sort_unstable();
        Ok(Self { points })
    }

    pub(super) fn count(&self) -> usize {
        self.points.len()
    }

    pub(super) fn chart_matches(linear: &GeneratedMesh, actual: &GeneratedMesh) -> bool {
        linear.indices == actual.indices
            && linear.vertex_count() == actual.vertex_count()
            && linear.vertices.iter().zip(&actual.vertices).all(|(a, b)| {
                b.uv.iter().all(|x| x.is_finite())
                    && a.uv.map(f32::to_bits) == b.uv.map(f32::to_bits)
            })
    }

    /// Exact for pairs, conservative upper bound for groups of 3+ copies
    /// (triangle inequality through the group's representative).
    pub(super) fn gap_mm(&self, actual: &GeneratedMesh) -> Result<f32, String> {
        let position = |i: usize| {
            actual.vertices.get(i).map(|v| DVec3::from(v.position.map(f64::from)))
        };
        let mut max_gap = 0.0_f64;
        for group in self.points.chunk_by(|a, b| a.0 == b.0) {
            let first = position(group[0].0).ok_or("seam witness representative is missing")?;
            let mut largest = 0.0_f64;
            let mut second = 0.0_f64;
            for &(_, i) in group {
                let p = position(i).ok_or("seam witness chart copy is missing")?;
                let distance = p.distance(first);
                if !distance.is_finite() {
                    return Err("seam witness distance is not finite".into());
                }
                if distance >= largest {
                    second = largest;
                    largest = distance;
                } else {
                    second = second.max(distance);
                }
            }
            max_gap = max_gap.max(largest + second);
        }
        let mm = (max_gap * 1000.0) as f32;
        if mm.is_finite() {
            Ok(mm)
        } else {
            Err("seam witness gap cannot be reported in millimetres".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GarmentVertex,
        render_subdivision::{LinearSubdivisionPlan, SubdivisionLimits},
        style_topology::physical_vertex_remap,
    };

    #[test]
    fn inherited_pairs_accept_equal_motion_but_detect_new_cracks_and_uv_changes() {
        let positions = [
            [0.0, 0.0, 0.0], [0.0, 0.04, 0.0], [-0.04, 0.02, 0.0],
            [0.0, 0.04, 0.0], [0.0, 0.0, 0.0], [0.04, 0.02, 0.0],
        ];
        let uvs = [[0.125, 0.125], [0.125, 0.625], [0.375, 0.375],
                   [0.875, 0.625], [0.875, 0.125], [0.625, 0.375]];
        let source = GeneratedMesh {
            name: "seam_witness".into(),
            vertices: positions.into_iter().zip(uvs).map(|(position, uv)| GarmentVertex {
                position,
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv,
                stretch: 1.0,
                s_param: uv[1],
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            }).collect(),
            quads: Vec::new(),
            indices: vec![0, 1, 2, 3, 4, 5],
            squish_morph_deltas: Vec::new(),
        };
        let plan = LinearSubdivisionPlan::new(
            &source.indices, source.vertex_count(), 1, SubdivisionLimits::default(),
        ).unwrap();
        let (linear, _) = plan.apply_pair(&source, None).unwrap();
        let remap = physical_vertex_remap(&source).unwrap();
        let witness = SeamWitness::build(
            &source, &remap, &linear, plan.reference_triangles(), plan.denominator(),
        ).unwrap();
        assert_eq!(witness.count(), 3); // coarsest endpoints and dyadic midpoint
        let mut moved = linear.clone();
        for v in &mut moved.vertices {
            v.position[2] += 0.00005;
        }
        assert!(SeamWitness::chart_matches(&linear, &moved));
        assert_eq!(witness.gap_mm(&moved).unwrap(), 0.0);
        let &(_, split) = witness.points.last().unwrap();
        moved.vertices[split].position[2] += 0.0001;
        assert!(witness.gap_mm(&moved).unwrap() > 0.09);
        let &(rep, copy) = witness.points.last().unwrap();
        moved.vertices[copy].uv = moved.vertices[rep].uv;
        assert!(!SeamWitness::chart_matches(&linear, &moved));
    }
}
