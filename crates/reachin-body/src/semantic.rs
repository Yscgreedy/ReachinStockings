//! Optional neutral-asset witness contract. It does not recognize anatomy,
//! calculate fit, own a rig, or change the legacy body importer.
use crate::{BodyAlignment, BodyLandmarks, LegSide};
use glam::DVec3;
use reachin_core::BodyInputUnits;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub const BODY_SEMANTIC_VERSION: u32 = 1;
const AXIS_TOLERANCE: f64 = 1e-9;
const MARKER_TOLERANCE_M: f64 = 1e-6;
const ROUNDTRIP_TOLERANCE_M: f64 = 1e-5;
const CORRECTION_POSITION_TOLERANCE_M: f64 = 1e-9;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeutralAsset {
    pub mesh_id: String,
    pub mesh_revision: u32,
    /// Identifies the host's declared neutral reference/bind pose, not a rig.
    pub neutral_pose_id: String,
    pub neutral_pose_revision: u32,
}

fn valid_id(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

impl NeutralAsset {
    fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.mesh_id)
            || !valid_id(&self.neutral_pose_id)
            || self.mesh_revision == 0
            || self.neutral_pose_revision == 0
        {
            return Err("invalid source mesh/neutral pose identity or revision".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoseDeclaration {
    NeutralBind,
    Posed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handedness {
    RightHanded,
    LeftHanded,
}

/// All vectors are expressed in the unmodified source position coordinates.
/// The origin lies on the declared sagittal plane; it is not a fitted landmark.
/// Canonical metres use +X toward anatomical left, +Y up, +Z forward.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeutralFrame {
    pub units: BodyInputUnits,
    pub handedness: Handedness,
    pub origin: [f64; 3],
    pub toward_left: [f64; 3],
    pub up: [f64; 3],
    pub forward: [f64; 3],
}

impl NeutralFrame {
    fn axes(self) -> [DVec3; 3] {
        [self.toward_left, self.up, self.forward].map(DVec3::from_array)
    }

    fn scale(self) -> f64 {
        // Match the actual explicit body importer's scale representation.
        f64::from(self.units.meters_per_unit())
    }

    pub fn validate(self) -> Result<(), String> {
        let [left, up, forward] = self.axes();
        if self.handedness != Handedness::RightHanded
            || !DVec3::from_array(self.origin).is_finite()
            || [left, up, forward].iter().any(|v| {
                !v.is_finite() || (v.length_squared() - 1.0).abs() > AXIS_TOLERANCE
            })
            || left.dot(up).abs() > AXIS_TOLERANCE
            || up.dot(forward).abs() > AXIS_TOLERANCE
            || forward.dot(left).abs() > AXIS_TOLERANCE
            || (left.cross(up).dot(forward) - 1.0).abs() > AXIS_TOLERANCE
        {
            return Err("expected explicit right-handed, orthonormal neutral frame".into());
        }
        Ok(())
    }

    /// Reuse exactly the importer's explicit position-space normalization.
    /// Auto guesses and GLB scene placement do not certify anatomical axes.
    pub fn from_explicit_alignment(alignment: &BodyAlignment) -> Result<Self, String> {
        let normal = alignment.normalization;
        let explicit = normal
            .explicit_input
            .ok_or("automatic body alignment is not an explicit semantic frame")?;
        if normal.meters_per_position_unit != explicit.units.meters_per_unit() {
            return Err("body alignment scale differs from declared units".into());
        }
        let m = normal.canonical_from_positions();
        if !m.is_finite() || !m.inverse().is_finite() {
            return Err("invalid body normalization".into());
        }
        let inv = m.inverse();
        let s = f64::from(normal.meters_per_position_unit);
        let frame = Self {
            units: explicit.units,
            handedness: Handedness::RightHanded,
            origin: inv.transform_point3(DVec3::ZERO).to_array(),
            toward_left: (inv.transform_vector3(DVec3::X) * s).to_array(),
            up: (inv.transform_vector3(DVec3::Y) * s).to_array(),
            forward: (inv.transform_vector3(DVec3::Z) * s).to_array(),
        };
        frame.validate()?;
        Ok(frame)
    }

    fn map_source(self, p: DVec3) -> DVec3 {
        let d = (p - DVec3::from_array(self.origin)) * self.scale();
        let [left, up, forward] = self.axes();
        DVec3::new(d.dot(left), d.dot(up), d.dot(forward))
    }

    fn map_canonical(self, p: DVec3) -> DVec3 {
        let [left, up, forward] = self.axes();
        DVec3::from_array(self.origin) + (p.x * left + p.y * up + p.z * forward) / self.scale()
    }

    pub fn to_canonical_m(self, position: [f64; 3]) -> Result<[f64; 3], String> {
        self.validate()?;
        let canonical = self.map_source(DVec3::from_array(position));
        checked_point(canonical)?;
        self.from_canonical_m(canonical.to_array())?;
        Ok(canonical.to_array())
    }

    pub fn from_canonical_m(self, metres: [f64; 3]) -> Result<[f64; 3], String> {
        self.validate()?;
        let canonical = DVec3::from_array(metres);
        checked_point(canonical)?;
        let raw = self.map_canonical(canonical);
        let restored = self.map_source(raw);
        if !raw.is_finite()
            || !restored.is_finite()
            || (restored - canonical).abs().max_element() > ROUNDTRIP_TOLERANCE_M
        {
            return Err("neutral point cannot be represented reversibly at declared scale".into());
        }
        Ok(raw.to_array())
    }
}

fn checked_point(position_m: DVec3) -> Result<(), String> {
    // Same broad numerical envelope as the existing foot-local diagnostic.
    if !position_m.is_finite() || position_m.abs().max_element() > 100.0 {
        return Err("non-finite or out-of-envelope neutral witness".into());
    }
    Ok(())
}

/// Scalar observations only. These do not create bilateral point witnesses,
/// anatomy, or foot support. Coordinates are in the importer's canonical metres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LegacyLandmarkEvidence {
    pub sole_y: f32,
    pub ankle_y: f32,
    pub calf_apex_y: f32,
    pub knee_y: f32,
    pub crotch_y: f32,
    pub waist_y: f32,
    pub left_leg_x: f32,
    pub right_leg_x: f32,
    pub toe_z: f32,
    pub heel_z: f32,
}

impl TryFrom<BodyLandmarks> for LegacyLandmarkEvidence {
    type Error = String;
    fn try_from(m: BodyLandmarks) -> Result<Self, String> {
        if ![
            m.sole_y, m.ankle_y, m.calf_apex_y, m.knee_y, m.crotch_y, m.waist_y,
            m.left_leg_x, m.right_leg_x, m.toe_z, m.heel_z,
        ].iter().all(|v| v.is_finite()) {
            return Err("non-finite legacy landmark evidence".into());
        }
        Ok(Self {
            sole_y: m.sole_y, ankle_y: m.ankle_y, calf_apex_y: m.calf_apex_y,
            knee_y: m.knee_y, crotch_y: m.crotch_y, waist_y: m.waist_y,
            left_leg_x: m.left_leg_x, right_leg_x: m.right_leg_x,
            toe_z: m.toe_z, heel_z: m.heel_z,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticSide {
    Left,
    Right,
}

impl SemanticSide {
    pub const ALL: [Self; 2] = [Self::Left, Self::Right];

    pub fn leg_side(self) -> LegSide {
        match self {
            Self::Left => LegSide::Left,
            Self::Right => LegSide::Right,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Waist,
    Crotch,
    Hip,
    Knee,
    Ankle,
    Heel,
    Forefoot,
    ToeRegion,
}

impl Region {
    pub const ALL: [Self; 8] = [
        Self::Waist, Self::Crotch, Self::Hip, Self::Knee, Self::Ankle,
        Self::Heel, Self::Forefoot, Self::ToeRegion,
    ];
}

/// The pair, scoped by NeutralAsset, is a stable ID independent of vertex order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkerId {
    pub side: SemanticSide,
    pub region: Region,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootWitnessKind {
    AnkleBandCenter,
    HeelBandCenter,
    ForefootSection,
    DistalSurfaceProminence,
}

impl FootWitnessKind {
    fn region(self) -> Region {
        match self {
            Self::AnkleBandCenter => Region::Ankle,
            Self::HeelBandCenter => Region::Heel,
            Self::ForefootSection => Region::Forefoot,
            Self::DistalSurfaceProminence => Region::ToeRegion,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Witness {
    Authored {
        source_position: [f64; 3],
        record_id: String,
    },
    GeometryInferred {
        source_position: [f64; 3],
        evidence: GeometryEvidence,
    },
    Unknown {
        reason: UnknownReason,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub enum GeometryEvidence {
    /// Explicit caller-reported #117 diagnostic observation, not a toe joint.
    FootFrameV1 {
        diagnostic_id: String,
        observation: FootWitnessKind,
    },
    /// External, caller-declared geometric evidence. No implied core inference.
    External {
        method_id: String,
        record_id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownReason {
    NotAnnotated,
    Missing,
    MergedOrAmbiguous,
    InsufficientEvidence,
    UnsupportedShape,
    NotNeutral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootDiagnosticStatus {
    Supported,
    Partial,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FootSupport {
    /// Host-author attestation, not an independently verified shape detector.
    Authored { record_id: String },
    /// Summary of the caller's #117 per-side receipt.
    FootFrameV1 {
        diagnostic_id: String,
        status: FootDiagnosticStatus,
    },
    Unknown { reason: UnknownReason },
}

impl FootSupport {
    fn valid(&self) -> bool {
        match self {
            Self::Authored { record_id } => valid_id(record_id),
            Self::FootFrameV1 { diagnostic_id, .. } => valid_id(diagnostic_id),
            Self::Unknown { .. } => true,
        }
    }

    fn reported_supported(&self) -> bool {
        matches!(
            self,
            Self::Authored { .. } | Self::FootFrameV1 { status: FootDiagnosticStatus::Supported, .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub id: MarkerId,
    pub witness: Witness,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SideSupport {
    pub side: SemanticSide,
    pub foot: FootSupport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodySemanticInput {
    pub version: u32,
    pub source: NeutralAsset,
    pub semantic_revision: u32,
    pub pose: PoseDeclaration,
    pub frame: NeutralFrame,
    pub sides: [SideSupport; 2],
    /// Exactly one marker per side and region, including explicit unknowns.
    pub markers: [Marker; 16],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BodySemanticV1(BodySemanticInput);

impl<'de> Deserialize<'de> for BodySemanticV1 {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let StrictJson(value) = StrictJson::deserialize(input)?;
        let parsed: BodySemanticInput = serde_json::from_value(value.clone()).map_err(D::Error::custom)?;
        assert_wire_shape(&value, &serde_json::to_value(&parsed).map_err(D::Error::custom)?)
            .map_err(D::Error::custom)?;
        Self::try_from(parsed).map_err(D::Error::custom)
    }
}

// Derive-generated struct visitors also accept positional arrays. Compare
// wire shape before validation, and reject duplicate original object keys.
fn assert_wire_shape(input: &Value, expected: &Value) -> Result<(), &'static str> {
    match (input, expected) {
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, value) in a {
                assert_wire_shape(value, b.get(key).ok_or("unrecognized semantic field")?)?;
            }
            Ok(())
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (value, shape) in a.iter().zip(b) {
                assert_wire_shape(value, shape)?;
            }
            Ok(())
        }
        (Value::Number(_), Value::Number(_))
        | (Value::String(_), Value::String(_))
        | (Value::Bool(_), Value::Bool(_))
        | (Value::Null, Value::Null) => Ok(()),
        _ => Err("semantic wire requires named fields and matching JSON types"),
    }
}

struct StrictJson(Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, SeqAccess, Visitor};
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = StrictJson;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON with unique object keys and finite numbers")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<StrictJson, A::Error> {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(A::Error::custom(format!("duplicate field {key}")));
                    }
                    fields.insert(key, map.next_value::<StrictJson>()?.0);
                }
                Ok(StrictJson(Value::Object(fields)))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<StrictJson, A::Error> {
                let mut items = Vec::new();
                while let Some(StrictJson(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(StrictJson(Value::Array(items)))
            }

            fn visit_str<E: Error>(self, value: &str) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::String(value.into())))
            }

            fn visit_bool<E: Error>(self, value: bool) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Bool(value)))
            }

            fn visit_i64<E: Error>(self, value: i64) -> Result<StrictJson, E> {
                Ok(StrictJson(value.into()))
            }

            fn visit_u64<E: Error>(self, value: u64) -> Result<StrictJson, E> {
                Ok(StrictJson(value.into()))
            }

            fn visit_f64<E: Error>(self, value: f64) -> Result<StrictJson, E> {
                serde_json::Number::from_f64(value)
                    .map(|n| StrictJson(Value::Number(n)))
                    .ok_or_else(|| E::custom("non-finite semantic number"))
            }

            fn visit_unit<E: Error>(self) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Null))
            }
        }
        input.deserialize_any(Reader)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticReadiness {
    /// Consistent supplied witnesses only, never a physical or anatomical proof.
    pub supplied_witnesses_complete: bool,
    pub unknown_markers: Vec<MarkerId>,
    pub unsupported_feet: Vec<SemanticSide>,
    pub neutral_declared: bool,
}

impl TryFrom<BodySemanticInput> for BodySemanticV1 {
    type Error = String;
    fn try_from(mut input: BodySemanticInput) -> Result<Self, String> {
        if input.version != BODY_SEMANTIC_VERSION || input.semantic_revision == 0 {
            return Err("unsupported semantic version or invalid revision".into());
        }
        input.source.validate()?;
        input.frame.validate()?;
        input.sides.sort_by_key(|s| s.side);
        if input.sides.each_ref().map(|s| s.side) != SemanticSide::ALL
            || input.sides.iter().any(|s| !s.foot.valid())
        {
            return Err("expected distinct left/right foot support records".into());
        }
        input.markers.sort_by_key(|m| m.id);
        let mut seen = BTreeSet::new();
        for marker in &input.markers {
            if !seen.insert(marker.id) {
                return Err(format!("duplicate semantic marker {:?}", marker.id));
            }
            if let Some(position) = marker.canonical_m(input.frame, &input.sides)? {
                let x = position[0] * f64::from(marker.id.side.leg_side().sign());
                if x <= MARKER_TOLERANCE_M {
                    return Err(format!("witness crosses or touches sagittal plane: {:?}", marker.id));
                }
            }
        }
        let doc = Self(input);
        for side in SemanticSide::ALL {
            doc.validate_order(side)?;
        }
        Ok(doc)
    }
}

impl Marker {
    fn canonical_m(
        &self,
        frame: NeutralFrame,
        supports: &[SideSupport; 2],
    ) -> Result<Option<[f64; 3]>, String> {
        let position = match &self.witness {
            Witness::Unknown { .. } => return Ok(None),
            Witness::Authored { source_position, record_id } => {
                if !valid_id(record_id) {
                    return Err("invalid authored witness record id".into());
                }
                source_position
            }
            Witness::GeometryInferred { source_position, evidence } => {
                match evidence {
                    GeometryEvidence::External { method_id, record_id } => {
                        if !valid_id(method_id) || !valid_id(record_id) {
                            return Err("invalid external geometry evidence".into());
                        }
                    }
                    GeometryEvidence::FootFrameV1 { diagnostic_id, observation } => {
                        // A reported partial foot observation can retain reliable
                        // measured witnesses while readiness remains unsupported.
                        let matches_support = supports.iter().any(|s| {
                            s.side == self.id.side
                                && matches!(
                                    &s.foot,
                                    FootSupport::FootFrameV1 {
                                        diagnostic_id: id,
                                        status: FootDiagnosticStatus::Supported
                                            | FootDiagnosticStatus::Partial,
                                    } if id == diagnostic_id
                                )
                        });
                        if observation.region() != self.id.region || !matches_support {
                            return Err("foot-local witness requires its matching supported or partial diagnostic receipt and region".into());
                        }
                    }
                }
                source_position
            }
        };
        frame.to_canonical_m(*position).map(Some)
    }
}

fn same_witness(a: &Witness, b: &Witness, frame: NeutralFrame) -> Result<bool, String> {
    let positions = match (a, b) {
        (
            Witness::Authored { source_position: x, record_id: ar },
            Witness::Authored { source_position: y, record_id: br },
        ) if ar == br => (*x, *y),
        (
            Witness::GeometryInferred { source_position: x, evidence: ae },
            Witness::GeometryInferred { source_position: y, evidence: be },
        ) if ae == be => (*x, *y),
        (Witness::Unknown { reason: ar }, Witness::Unknown { reason: br }) => return Ok(ar == br),
        _ => return Ok(false),
    };
    let [x, y] = [frame.to_canonical_m(positions.0)?, frame.to_canonical_m(positions.1)?];
    Ok((DVec3::from_array(x) - DVec3::from_array(y)).abs().max_element()
        <= CORRECTION_POSITION_TOLERANCE_M)
}

impl BodySemanticV1 {
    pub fn input(&self) -> &BodySemanticInput {
        &self.0
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|err| err.to_string())
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|err| err.to_string())
    }

    pub fn position_m(&self, id: MarkerId) -> Option<[f64; 3]> {
        self.0.markers.iter().find(|m| m.id == id)
            .and_then(|m| m.canonical_m(self.0.frame, &self.0.sides).ok().flatten())
    }

    fn validate_order(&self, side: SemanticSide) -> Result<(), String> {
        // Compare known witnesses in broad anatomical order only. No fitted
        // proportions or sphere/joint centers, and no invented missing points.
        for (regions, axis) in [
            (&[Region::Ankle, Region::Knee, Region::Hip, Region::Waist][..], 1),
            (&[Region::Crotch, Region::Waist][..], 1),
            (&[Region::Heel, Region::Forefoot, Region::ToeRegion][..], 2),
        ] {
            let mut previous = None;
            for &region in regions {
                if let Some(p) = self.position_m(MarkerId { side, region }) {
                    if previous.is_some_and(|v| p[axis] <= v + MARKER_TOLERANCE_M) {
                        return Err(format!("reversed/ambiguous neutral witness order: {side:?} {region:?}"));
                    }
                    previous = Some(p[axis]);
                }
            }
        }
        Ok(())
    }

    pub fn readiness(&self) -> SemanticReadiness {
        let unknown_markers: Vec<_> = self.0.markers.iter()
            .filter(|m| matches!(m.witness, Witness::Unknown { .. }))
            .map(|m| m.id).collect();
        let unsupported_feet: Vec<_> = self.0.sides.iter()
            .filter(|s| !s.foot.reported_supported())
            .map(|s| s.side).collect();
        let neutral_declared = self.0.pose == PoseDeclaration::NeutralBind;
        SemanticReadiness {
            supplied_witnesses_complete: neutral_declared
                && unknown_markers.is_empty() && unsupported_feet.is_empty(),
            unknown_markers, unsupported_feet, neutral_declared,
        }
    }

    /// Replays a side-scoped correction atomically, never mutating self. The
    /// expected old value and source/revision bind it to a particular document.
    pub fn apply_correction(&self, correction: &Correction) -> Result<Self, String> {
        if correction.version != BODY_SEMANTIC_VERSION
            || correction.source != self.0.source
            || correction.from_revision != self.0.semantic_revision
            || self.0.semantic_revision.checked_add(1) != Some(correction.to_revision)
            || !valid_id(&correction.record_id)
        {
            return Err("stale or invalid semantic correction".into());
        }
        let mut staged = self.0.clone();
        match &correction.change {
            CorrectionChange::Marker { id, expected, replacement } => {
                let frame = staged.frame;
                let marker = staged.markers.iter_mut().find(|m| m.id == *id)
                    .ok_or("unknown marker id")?;
                if !same_witness(&marker.witness, expected, frame)?
                    || !matches!(replacement, Witness::Authored { .. } | Witness::Unknown { .. })
                {
                    return Err("manual marker correction precondition or provenance failed".into());
                }
                marker.witness = replacement.clone();
            }
            CorrectionChange::FootSupport { side, expected, replacement } => {
                let support = staged.sides.iter_mut().find(|s| s.side == *side)
                    .ok_or("unknown side id")?;
                if support.foot != *expected
                    || !matches!(replacement, FootSupport::Authored { .. } | FootSupport::Unknown { .. })
                {
                    return Err("manual foot correction precondition or provenance failed".into());
                }
                support.foot = replacement.clone();
            }
        }
        staged.semantic_revision = correction.to_revision;
        Self::try_from(staged)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Correction {
    pub version: u32,
    pub source: NeutralAsset,
    pub from_revision: u32,
    pub to_revision: u32,
    pub record_id: String,
    pub change: CorrectionChange,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Correction", deny_unknown_fields)]
struct CorrectionWire {
    version: u32,
    source: NeutralAsset,
    from_revision: u32,
    to_revision: u32,
    record_id: String,
    change: CorrectionChange,
}

impl<'de> Deserialize<'de> for Correction {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let StrictJson(value) = StrictJson::deserialize(input)?;
        let parsed = CorrectionWire::deserialize(&value).map_err(D::Error::custom)?;
        assert_wire_shape(&value, &serde_json::to_value(&parsed).map_err(D::Error::custom)?)
            .map_err(D::Error::custom)?;
        Ok(parsed)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "target", rename_all = "snake_case", deny_unknown_fields)]
pub enum CorrectionChange {
    Marker { id: MarkerId, expected: Witness, replacement: Witness },
    FootSupport { side: SemanticSide, expected: FootSupport, replacement: FootSupport },
}
