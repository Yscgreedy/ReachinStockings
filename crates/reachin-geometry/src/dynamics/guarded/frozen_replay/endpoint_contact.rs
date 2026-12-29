//! Read-only contact-energy audit of the current accepted frozen replay.
//! Both the repaired collision proxy and all stable cloth faces are kept.
use super::*;
use crate::continuous_contact::endpoint_barrier::{
    self as barrier, EndpointError, EndpointReport, VertexId, VertexRole,
};
use kinematic_targets::KinematicRole;
use std::collections::BTreeMap;

#[derive(Debug, PartialEq)]
pub enum ContactAuditError {
    Source(&'static str),
    Proxy(String),
    Endpoint(EndpointError),
    InventoryMismatch,
    HardGate(Verdict),
    OriginalEndpoint,
}

#[derive(Debug, PartialEq)]
pub struct FrozenContactAudit {
    pub source_identity: SourceIdentity,
    pub source_region: DynamicRegion,
    pub source_piece_id: u32,
    pub source_side: LegSide,
    pub source_time_sec: f32,
    pub material: Receipt,
    pub cloth_hard_radius_m: f64,
    pub cloth_activation_radius_m: f64,
    pub hard_gate_candidates: usize,
    pub hard_gate_certificates: usize,
    pub endpoint: EndpointReport,
}

fn static_faces(
    replay: &FrozenRimReplay,
) -> Result<(Vec<Face>, BTreeMap<VertexId, VertexRole>), ContactAuditError> {
    let map = replay
        .kinematic_target_map()
        .map_err(ContactAuditError::Source)?;
    let frame = map.targets(replay).map_err(ContactAuditError::Source)?;
    let env = &replay.current.geometry.envelope;
    if frame.source_identity != replay.identity
        || frame.time_sec != replay.current.time_sec
        || env.faces().len() != map.faces().len()
        || env.middle().len() != map.nodes().len()
    {
        return Err(ContactAuditError::Source("endpoint audit source mismatch"));
    }
    let mut faces = replay
        .proxy
        .source_sweep(
            &replay.template,
            replay.current.body(),
            replay.current.body(),
            Some(&replay.current.palette),
            &replay.current.palette,
            replay.layer.policy.air_m,
        )
        .map_err(ContactAuditError::Proxy)?;
    let mut roles = BTreeMap::new();
    for f in &faces {
        for vertex_id in f.physical_vertex_id {
            roles.insert(
                VertexId {
                    piece_id: f.id.piece_id,
                    vertex_id,
                },
                VertexRole::Body,
            );
        }
    }
    let (hard_m, activation_m) = radii(env.offsets(), env.offsets());
    for (f, &dense) in map.faces().iter().zip(env.faces()) {
        if f.dense_vertices != dense {
            return Err(ContactAuditError::Source("endpoint audit dense faces"));
        }
        let p = dense.map(|v| env.middle()[v as usize]);
        faces.push(Face {
            id: Id {
                piece_id: replay.layer.piece_id,
                primitive_id: f.stable_id,
            },
            surface: Surface::Cloth,
            physical_vertex_id: f.stable_vertices,
            start: p,
            end: p,
            hard_m,
            activation_m,
        });
    }
    for n in map.nodes() {
        if roles
            .insert(
                VertexId {
                    piece_id: replay.layer.piece_id,
                    vertex_id: n.stable_id,
                },
                if n.role == KinematicRole::Free {
                    VertexRole::FreeCloth
                } else {
                    VertexRole::FixedCloth
                },
            )
            .is_some()
        {
            return Err(ContactAuditError::Source(
                "endpoint audit vertex identity collision",
            ));
        }
    }
    Ok((faces, roles))
}

impl FrozenRimReplay {
    /// Evaluate nominal frictionless pair-level barrier on the current
    /// certified source endpoint; no integration, source update or force
    /// application. Check the original full static gate, then compare the
    /// independent energy candidate inventory to that report.
    pub fn endpoint_contact_audit(
        &self,
        kappa_n_m: f64,
    ) -> Result<FrozenContactAudit, ContactAuditError> {
        let (faces, roles) = static_faces(self)?;
        let report = contact::certify_scene(&faces, true);
        if report.verdict != Verdict::CertifiedClear {
            return Err(ContactAuditError::HardGate(report.verdict));
        }
        let env = &self.current.geometry.envelope;
        if !initial_resample::independent_static(env, self.current.body()) {
            return Err(ContactAuditError::OriginalEndpoint);
        }
        let endpoint =
            barrier::evaluate(&faces, &roles, kappa_n_m).map_err(ContactAuditError::Endpoint)?;
        if endpoint.pairs.len() != report.candidates.len()
            || endpoint.pairs.iter().zip(&report.candidates).any(|(a, b)| {
                a.ids != b.ids
                    || a.activation_m != b.activation_m
                    || (a.status != barrier::PairStatus::BodyBody && a.hard_m != b.hard_m)
            })
        {
            return Err(ContactAuditError::InventoryMismatch);
        }
        let (cloth_hard_radius_m, cloth_activation_radius_m) = radii(env.offsets(), env.offsets());
        Ok(FrozenContactAudit {
            source_identity: self.identity.clone(),
            source_region: self.region,
            source_piece_id: self.layer.piece_id,
            source_side: self.layer.side,
            source_time_sec: self.current.time_sec,
            material: env.offsets().material,
            cloth_hard_radius_m,
            cloth_activation_radius_m,
            hard_gate_candidates: report.candidates.len(),
            hard_gate_certificates: report.certificates,
            endpoint,
        })
    }
}

#[cfg(test)]
mod tests;
