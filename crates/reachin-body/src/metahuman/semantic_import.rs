//! Opt-in binding of surface vertex annotations. No changes to body calibration.
use super::ImportedBodyMesh;
use crate::{
    BodySource,
    semantic::{BodySemanticV1, Correction, MarkerId, NeutralAsset, NeutralFrame},
};
use glam::{DVec3, Vec3};
use reachin_core::{BodyInputOrientation, BodyInputUnits, ExternalBodyInput};
use std::collections::BTreeMap;

/// A checked import. The mesh retains its legacy reference skeleton. Neither
/// that skeleton nor a caller's foot attestation proves anatomical accuracy.
#[derive(Debug)]
pub struct SemanticBody {
    body: ImportedBodyMesh,
    document: BodySemanticV1,
    positions: BTreeMap<MarkerId, [f64; 3]>,
}

impl BodySource {
    /// Load an explicitly configured external OBJ or GLB. Witnesses refer to
    /// file positions (GLB accessor space), never world/scene placement.
    pub fn load_with_semantics(
        &self,
        expected: &NeutralAsset,
        base: &BodySemanticV1,
        corrections: &[Correction],
    ) -> Result<SemanticBody, String> {
        let Self::ExternalConfigured(path, input) = self else {
            return Err("semantic import requires explicit external axes and units".into());
        };
        let document = replay(expected, base, corrections)?;
        let body = ImportedBodyMesh::from_file_with_input(path, Some(*input))?;
        SemanticBody::bind_file(body, document)
    }
}

fn replay(
    expected: &NeutralAsset,
    base: &BodySemanticV1,
    corrections: &[Correction],
) -> Result<BodySemanticV1, String> {
    if &base.input().source != expected {
        return Err("semantic mesh or neutral pose identity mismatch".into());
    }
    let document = corrections
        .iter()
        .try_fold(base.clone(), |current, change| {
            current.apply_correction(change)
        })?;
    let status = document.readiness();
    if !status.supplied_witnesses_complete {
        return Err(format!("unsupported neutral annotations: {status:?}"));
    }
    Ok(document)
}

impl SemanticBody {
    /// Bind a single already parsed snapshot, e.g. when a host must hash
    /// exactly the bytes it imports. Auto normalisation remains unsupported.
    pub fn from_imported(
        body: ImportedBodyMesh,
        expected: &NeutralAsset,
        base: &BodySemanticV1,
        corrections: &[Correction],
    ) -> Result<Self, String> {
        Self::bind_file(body, replay(expected, base, corrections)?)
    }

    pub(super) fn bind_file(
        body: ImportedBodyMesh,
        document: BodySemanticV1,
    ) -> Result<Self, String> {
        let frame = NeutralFrame::from_explicit_alignment(&body.alignment)?;
        let declared = document.input().frame;
        // A host sagittal origin need not equal the bounding-box centre.
        // Inverting the import matrix and undoing its scale can leave
        // a few ulps on the axes, notably for centimetre GLB accessors.
        let axes = |f: NeutralFrame| [f.toward_left, f.up, f.forward].map(DVec3::from_array);
        if frame.units != declared.units
            || frame.handedness != declared.handedness
            || axes(frame)
                .into_iter()
                .zip(axes(declared))
                .any(|(a, b)| !a.abs_diff_eq(b, 16.0 * f64::EPSILON))
        {
            return Err("semantic axes or units disagree with body import".into());
        }
        let offset = frame.to_canonical_m(declared.origin)?;
        Self::bind(body, document, DVec3::from_array(offset))
    }

    /// For arbitrary proper rigid frames, explicitly transform raw positions
    /// with the same declaration as the markers before legacy import. The
    /// inner mesh alignment consequently describes intermediate Y-up metres.
    pub fn from_positions(
        positions: &[[f64; 3]],
        indices: Vec<u32>,
        expected: &NeutralAsset,
        base: &BodySemanticV1,
        corrections: &[Correction],
    ) -> Result<Self, String> {
        let document = replay(expected, base, corrections)?;
        let frame = document.input().frame;
        let canonical = positions
            .iter()
            .map(|&p| {
                frame
                    .to_canonical_m(p)
                    .map(|v| DVec3::from_array(v).as_vec3())
            })
            .collect::<Result<Vec<Vec3>, _>>()?;
        let body = ImportedBodyMesh::from_positions_with_input(
            canonical,
            indices,
            Some(ExternalBodyInput {
                orientation: BodyInputOrientation::YUpPositiveZ,
                units: BodyInputUnits::M,
            }),
        )?;
        let offset = -body.alignment.normalization.shift_meters.as_dvec3();
        Self::bind(body, document, offset)
    }

    fn bind(
        body: ImportedBodyMesh,
        document: BodySemanticV1,
        offset: DVec3,
    ) -> Result<Self, String> {
        const EPS_M: f64 = 1e-5;
        let mut positions = BTreeMap::new();
        for marker in &document.input().markers {
            let id = marker.id;
            let p = DVec3::from_array(document.position_m(id).ok_or("missing semantic point")?)
                + offset;
            let sign = f64::from(id.side.leg_side().sign());
            if p.x * sign <= EPS_M {
                return Err(format!("ambiguous or reversed imported side: {id:?}"));
            }
            // Do not snap, select a nearest vertex, or accept orphan vertices.
            let found = body.indices.as_chunks::<3>().0.iter().any(|tri| {
                let [a, b, c] = tri.map(|i| body.positions[i as usize].as_dvec3());
                [a, b, c]
                    .iter()
                    .any(|v| v.distance_squared(p) <= EPS_M * EPS_M)
                    && (b - a).cross(c - a).length_squared() > 0.0
            });
            if !found {
                return Err(format!("unsupported surface vertex witness: {id:?}"));
            }
            positions.insert(id, p.to_array());
        }
        Ok(Self {
            body,
            document,
            positions,
        })
    }

    pub fn body(&self) -> &ImportedBodyMesh {
        &self.body
    }

    /// Replayed document, retaining source-space author and evidence records.
    pub fn document(&self) -> &BodySemanticV1 {
        &self.document
    }

    /// Same physical point as the document witness, in the imported body's
    /// centred, grounded metre coordinates. No dependency on vertex IDs.
    pub fn position_m(&self, id: MarkerId) -> [f64; 3] {
        self.positions[&id]
    }
}
