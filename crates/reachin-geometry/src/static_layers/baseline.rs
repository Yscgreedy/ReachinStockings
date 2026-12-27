//! #253 diagnostic only. Geometry receipts never publish candidate assets.
use super::Layer;
use crate::{
    continuous_contact::{Class, Face, Id, Surface, Verdict, certify},
    envelope::{Offsets, Policy, Reference},
};
use glam::DVec3;
use reachin_core::thickness::Session;

pub(super) struct Mesh<'a> {
    positions: &'a [DVec3],
    faces: &'a [[u32; 3]],
    ids: Option<&'a [u32]>,
}
impl<'a> From<&'a Layer> for Mesh<'a> {
    fn from(l: &'a Layer) -> Self {
        Self {
            positions: &l.middle,
            faces: &l.faces,
            ids: Some(&l.physical_ids),
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Audit {
    pub verdict: Verdict,
    pub triangles: [usize; 2],
    pub pair_candidates: usize,
    /// Closest tested inter-piece feature; absent outside activation range.
    pub nearest_m: Option<f64>,
    pub first_failure: Option<[Id; 2]>,
}
impl Audit {
    pub fn clear(&self) -> bool {
        self.verdict == Verdict::CertifiedClear
    }
}
pub(super) fn check(meshes: [Mesh<'_>; 2], hard: [f64; 2]) -> Audit {
    let triangles = meshes.each_ref().map(|m| m.faces.len());
    let mut faces = Vec::new();
    for (i, m) in meshes.iter().enumerate() {
        for (j, &tri) in m.faces.iter().enumerate() {
            let start = tri.map(|k| m.positions[k as usize]);
            faces.push(Face {
                id: Id {
                    piece_id: i as u32,
                    primitive_id: j as u32,
                },
                surface: Surface::Cloth,
                physical_vertex_id: tri.map(|k| m.ids.map_or(k, |ids| ids[k as usize])),
                start,
                end: start,
                hard_m: hard[i],
                activation_m: hard[i] + 0.00001,
            });
        }
    }
    let report = certify(&faces);
    let pairs = report
        .candidates
        .iter()
        .filter(|c| c.class == Class::InterPiece);
    Audit {
        verdict: report.verdict,
        triangles,
        pair_candidates: pairs.clone().count(),
        nearest_m: pairs.map(|c| c.start.distance_m).reduce(f64::min),
        first_failure: report
            .candidates
            .iter()
            .find(|c| c.verdict != Verdict::CertifiedClear)
            .map(|c| c.ids),
    }
}

/// Two instances of the same open-toe LOD0 chart on one frozen mannequin.
/// Each must first pass the single envelope checks. Even a clear static
/// audit does not establish a feasible trajectory or signed layer order.
pub fn offset_control(
    reference: &Reference,
    sessions: [&Session; 2],
    policy: Policy,
    stand_off_m: f64,
    pair_air_m: f64,
) -> Result<Audit, &'static str> {
    let inner = reference.build(sessions[0], policy, stand_off_m, None)?;
    let h = inner.offsets();
    let over = Offsets::new(sessions[1], policy)?;
    let separation = h.pair_gap_m(&over, pair_air_m)?;
    let outer = reference.build(
        sessions[1],
        policy,
        stand_off_m + h.inner_m + separation - over.inner_m + super::SLACK,
        None,
    )?;
    Ok(check(
        [&inner, &outer].map(|e| Mesh {
            positions: e.middle(),
            faces: e.faces(),
            ids: None,
        }),
        [h.outer_m + pair_air_m, over.inner_m],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::{
        CutType, ExportFitBasis, Recipe, leg_override::LegSide, thickness::ThicknessProfile,
    };
    #[test]
    fn clear_vertices_do_not_certify_faces() {
        let a = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let b = [
            DVec3::new(0.2, 0.2, -1.),
            DVec3::new(0.2, 0.2, 1.),
            DVec3::new(1., 1., 1.),
        ];
        let audit = check(
            [&a, &b].map(|positions| Mesh {
                positions,
                faces: &[[0, 1, 2]],
                ids: None,
            }),
            [0.0001; 2],
        );
        assert!(!audit.clear());
        assert!(audit.first_failure.is_some());
    }
    #[test]
    fn standard_open_toe_offset_control() {
        let mut r = Recipe::default();
        r.silhouette.cut_type = CutType::KneeHigh;
        r.silhouette.open_toe = true;
        r.silhouette.s_start = 0.065;
        r.silhouette.s_end = 0.48;
        r.silhouette.thigh_squish = 0.;
        r.export.fit_basis = ExportFitBasis::TargetNeutral;
        let reference = Reference::posed(&r, LegSide::Left, &r.pose).unwrap();
        let session = Session::new(ThicknessProfile::coupons(false)[0].clone(), [1.; 2]).unwrap();
        let audit = offset_control(
            &reference,
            [&session; 2],
            Policy {
                inner_fraction: 0.5,
                air_m: 0.00005,
                buffer_m: 0.,
            },
            0.0002,
            0.00005,
        )
        .unwrap();
        eprintln!("STATIC_OFFSET {audit:?}");
        assert!(audit.pair_candidates > 0);
        assert!(matches!(audit.verdict, Verdict::PotentialContact { .. }));
        assert!(audit.nearest_m.unwrap() < 0.0002);
        assert!(audit.first_failure.is_some());
        assert_eq!(audit.triangles[0], audit.triangles[1]);
    }
}
