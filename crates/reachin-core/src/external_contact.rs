//! Versioned input contract for external colliders (shoe liners, collars,
//! seats, tight garments, and generic obstacles) and optional signed distance
//! fields (SDFs).
//!
//! Coordinate convention: canonical right-handed Y-up meters (`+X` left,
//! `+Z` forward). All validated surfaces are normalized to meters.
//!
//! **Semantic invariant:** signed distance returned by this module is purely
//! geometric clearance/interference and is **NEVER** interpreted as physical
//! contact pressure.
//!
//! **Provenance invariant:** shoe liners are never inferred from an exterior
//! shoe shell; `ColliderSurface::ExteriorShellOnly` is explicitly rejected.

pub mod geometry;

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::fabric::Source;

pub use geometry::{
    query_point, query_points, query_sdf_estimate, validate_rotation_matrix3, validate_transform_matrix4,
};

/// Current schema version for `ExternalColliderSet`.
pub const EXTERNAL_CONTACT_SCHEMA_VERSION: u32 = 1;

/// High-level semantic category of an external collider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObstacleCategory {
    ShoeLiner,
    ShoeCollar,
    ExternalObstacle,
    Seat,
    TightGarment,
}

/// Authored length unit for collider coordinates and dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Meters,
    Millimeters,
    Centimeters,
}

impl LengthUnit {
    /// Scale factor multiplying a value in `self` to convert to meters.
    #[inline]
    pub fn to_meters(self) -> f64 {
        match self {
            LengthUnit::Meters => 1.0,
            LengthUnit::Centimeters => 0.01,
            LengthUnit::Millimeters => 0.001,
        }
    }
}

/// Rigid transform (translation in the collider's authored units + unit
/// quaternion `[x, y, z, w]`). Non-uniform scale, shear, and reflection are
/// strictly rejected during validation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigidTransform {
    pub translation: [f64; 3],
    /// Unit quaternion in `[x, y, z, w]` order.
    pub rotation_quat: [f64; 4],
}

impl RigidTransform {
    #[inline]
    pub fn identity() -> Self {
        Self {
            translation: [0.0, 0.0, 0.0],
            rotation_quat: [0.0, 0.0, 0.0, 1.0],
        }
    }

    /// Constructs a `RigidTransform` from a row-major 3x3 rotation matrix and
    /// translation, rejecting scale, shear, reflection, and non-finite inputs.
    pub fn from_matrix3(
        rot: [[f64; 3]; 3],
        translation: [f64; 3],
    ) -> Result<Self, ExternalContactError> {
        validate_rotation_matrix3(rot)?;
        if !geometry::is_finite3(translation) {
            return Err(ExternalContactError::InvalidTransform {
                reason: "translation contains non-finite value".into(),
            });
        }
        Ok(Self {
            translation,
            rotation_quat: geometry::mat3_to_quat(rot),
        })
    }

    /// Constructs a `RigidTransform` from a row-major 4x4 homogeneous matrix,
    /// rejecting perspective rows, scale, shear, reflection, and non-finite inputs.
    pub fn from_matrix4(m: [[f64; 4]; 4]) -> Result<Self, ExternalContactError> {
        validate_transform_matrix4(m)?;
        let rot = [
            [m[0][0], m[0][1], m[0][2]],
            [m[1][0], m[1][1], m[1][2]],
            [m[2][0], m[2][1], m[2][2]],
        ];
        Ok(Self {
            translation: [m[0][3], m[1][3], m[2][3]],
            rotation_quat: geometry::mat3_to_quat(rot),
        })
    }

    /// Converts the rotation quaternion to a row-major 3x3 rotation matrix.
    #[inline]
    pub fn to_matrix3(&self) -> [[f64; 3]; 3] {
        geometry::quat_to_mat3(self.rotation_quat)
    }

    /// Transforms a local-space vector (rotation only).
    #[inline]
    pub fn transform_vector(&self, v: [f64; 3]) -> [f64; 3] {
        let m = self.to_matrix3();
        [
            geometry::dot3(m[0], v),
            geometry::dot3(m[1], v),
            geometry::dot3(m[2], v),
        ]
    }

    /// Transforms a world-space vector into local space (transpose rotation).
    #[inline]
    pub fn inverse_transform_vector(&self, v: [f64; 3]) -> [f64; 3] {
        let m = self.to_matrix3();
        [
            m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
            m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
            m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
        ]
    }

    /// Transforms a local-space point into world space.
    #[inline]
    pub fn transform_point(&self, p: [f64; 3]) -> [f64; 3] {
        geometry::add3(self.transform_vector(p), self.translation)
    }

    /// Transforms a world-space point into local space.
    #[inline]
    pub fn inverse_transform_point(&self, p: [f64; 3]) -> [f64; 3] {
        self.inverse_transform_vector(geometry::sub3(p, self.translation))
    }

    fn scaled_to_meters(&self, scale: f64) -> Self {
        Self {
            translation: geometry::scale3(self.translation, scale),
            rotation_quat: self.rotation_quat,
        }
    }
}

/// Authored surface representation for an external collider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum ColliderSurface {
    /// Closed, consistently oriented manifold mesh.
    ClosedSolid {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
        expected_inward: bool,
    },
    /// Open single-sided contact patch valid only within `valid_domain_bounds`.
    /// Queries outside the bounds return `SignedStatus::Unknown`.
    OpenSingleSided {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
        /// Must be `+1.0` or `-1.0`.
        contact_normal_sign: f64,
        valid_domain_bounds: [[f64; 3]; 2],
    },
    /// Two-sided thin sheet with explicit half-thickness. Never infers global inside.
    ThinSheet {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
        half_thickness_m: f64,
        valid_domain_bounds: [[f64; 3]; 2],
    },
    /// Analytic plane with optional local valid domain bounds.
    AnalyticPlane {
        origin: [f64; 3],
        normal: [f64; 3],
        valid_domain_bounds: Option<[[f64; 3]; 2]>,
    },
    /// Axis-aligned analytic box in local collider space.
    AnalyticBox {
        min: [f64; 3],
        max: [f64; 3],
        interior_allowed: bool,
    },
    /// Explicitly disallowed exterior shoe shell; validation always rejects it.
    ExteriorShellOnly,
}

/// Interpolation scheme for `SdfGrid`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SdfInterpolation {
    Nearest,
    Trilinear,
}

/// Optional signed distance field grid attached to a collider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SdfGrid {
    pub origin: [f64; 3],
    pub voxel_size_m: f64,
    pub dims: [usize; 3],
    pub values: Vec<f64>,
    pub interpolation: SdfInterpolation,
    /// Authored numerical error bound in meters. A missing bound is warned;
    /// supplied bounds remain metadata until independently certified. SDF-bearing
    /// colliders are diagnostic-only.
    pub error_bound_m: Option<f64>,
}

/// Allocation of nominal thickness / authored interference between sock and obstacle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThicknessAllocation {
    pub sock_thickness_m: f64,
    pub obstacle_thickness_m: f64,
    /// Fraction in `[0.0, 1.0]` allocated to the sock side.
    pub sock_fraction: f64,
    pub source: Source,
}

/// Static and kinetic Coulomb friction coefficients with provenance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrictionSpec {
    pub mu_static: f64,
    pub mu_kinetic: f64,
    pub source: Source,
}

/// Single authored external collider entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalCollider {
    pub collider_id: String,
    pub category: ObstacleCategory,
    pub units: LengthUnit,
    pub transform: RigidTransform,
    pub reference_time_s: f64,
    pub surface: ColliderSurface,
    pub sdf: Option<SdfGrid>,
    pub thickness_allocation: ThicknessAllocation,
    pub friction: FrictionSpec,
}

/// Versioned collection of external colliders at a reference snapshot time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalColliderSet {
    pub schema_version: u32,
    pub reference_time_s: f64,
    pub colliders: Vec<ExternalCollider>,
}

impl ExternalColliderSet {
    /// Constructs an empty no-obstacle collider set at `reference_time_s`.
    pub fn empty(reference_time_s: f64) -> Self {
        Self {
            schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
            reference_time_s,
            colliders: Vec::new(),
        }
    }
}

/// Capability tier assigned after input validation. `ConstraintGrade` means the
/// authored local input contract is accepted; it is not a whole-mesh clearance,
/// continuous contact, or physical safety certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColliderCapability {
    ConstraintGrade,
    DiagnosticOnly,
}

/// Geometric side classification relative to a collider surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedStatus {
    Outside,
    Inside,
    OnSurface,
    Unknown,
}

/// Non-fatal diagnostic warning recorded during validation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticWarning {
    pub collider_id: String,
    pub code: String,
    pub message: String,
}

/// Result of querying a single world-space point against a validated collider.
///
/// `min_distance_m` is purely geometric (signed when `sign` is known, unsigned
/// when `sign == SignedStatus::Unknown`) and is **NEVER** physical pressure.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DistanceQuery {
    pub min_distance_m: f64,
    pub source_triangle: Option<u32>,
    pub sign: SignedStatus,
    pub unknown_coverage: f64,
    pub capability: ColliderCapability,
}

/// Aggregated result of querying a batch of world-space points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointBatchReport {
    pub queries: Vec<DistanceQuery>,
    pub min_distance_m: Option<f64>,
    pub unknown_coverage: f64,
}

/// Normalized, meter-space collider surface held inside `ValidatedCollider`.
#[derive(Clone, Debug, PartialEq)]
pub enum ValidatedSurface {
    ClosedSolid {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
        expected_inward: bool,
    },
    OpenSingleSided {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
        contact_normal_sign: f64,
        valid_domain_bounds: [[f64; 3]; 2],
    },
    ThinSheet {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
        half_thickness_m: f64,
        valid_domain_bounds: [[f64; 3]; 2],
    },
    AnalyticPlane {
        origin: [f64; 3],
        normal: [f64; 3],
        valid_domain_bounds: Option<[[f64; 3]; 2]>,
    },
    AnalyticBox {
        min: [f64; 3],
        max: [f64; 3],
        interior_allowed: bool,
    },
}

/// Validated, meter-normalized external collider ready for distance queries.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedCollider {
    pub collider_id: String,
    pub category: ObstacleCategory,
    pub transform: RigidTransform,
    pub reference_time_s: f64,
    pub surface: ValidatedSurface,
    pub sdf: Option<SdfGrid>,
    pub thickness_allocation: ThicknessAllocation,
    pub friction: FrictionSpec,
    pub capability: ColliderCapability,
    pub warnings: Vec<DiagnosticWarning>,
}

/// Validated, meter-normalized set of external colliders.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedColliderSet {
    pub schema_version: u32,
    pub reference_time_s: f64,
    pub colliders: Vec<ValidatedCollider>,
    pub warnings: Vec<DiagnosticWarning>,
}

impl ValidatedColliderSet {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.colliders.is_empty()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.colliders.len()
    }

    pub fn get(&self, collider_id: &str) -> Option<&ValidatedCollider> {
        self.colliders
            .iter()
            .find(|c| c.collider_id == collider_id)
    }
}

/// Validation errors returned by the external contact input contract.
#[derive(Clone, Debug, PartialEq)]
pub enum ExternalContactError {
    UnsupportedSchemaVersion {
        expected: u32,
        found: u32,
    },
    EmptyColliderId,
    DuplicateColliderId {
        collider_id: String,
    },
    NonFiniteValue {
        collider_id: String,
        field: &'static str,
    },
    TimeReversal {
        index: usize,
        prev_s: f64,
        next_s: f64,
    },
    InvalidTransform {
        reason: String,
    },
    InvalidBounds {
        collider_id: String,
    },
    InvalidMesh {
        collider_id: String,
        reason: String,
    },
    InvalidNormal {
        collider_id: String,
        reason: String,
    },
    ExteriorShellOnlyRejected {
        collider_id: String,
    },
    InvalidSdf {
        collider_id: String,
        reason: String,
    },
    InvalidThicknessAllocation {
        collider_id: String,
        reason: String,
    },
    InvalidFriction {
        collider_id: String,
        reason: String,
    },
}

impl fmt::Display for ExternalContactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSchemaVersion { expected, found } => {
                write!(
                    f,
                    "unsupported external contact schema version {found} (expected {expected})"
                )
            }
            Self::EmptyColliderId => write!(f, "collider_id must not be empty"),
            Self::DuplicateColliderId { collider_id } => {
                write!(f, "duplicate collider_id '{collider_id}'")
            }
            Self::NonFiniteValue { collider_id, field } => {
                write!(f, "collider '{collider_id}': non-finite value in {field}")
            }
            Self::TimeReversal {
                index,
                prev_s,
                next_s,
            } => write!(
                f,
                "snapshot timestamp reversal at index {index}: {next_s} < {prev_s}"
            ),
            Self::InvalidTransform { reason } => write!(f, "invalid rigid transform: {reason}"),
            Self::InvalidBounds { collider_id } => {
                write!(f, "collider '{collider_id}': invalid domain bounds")
            }
            Self::InvalidMesh {
                collider_id,
                reason,
            } => write!(f, "collider '{collider_id}': invalid mesh: {reason}"),
            Self::InvalidNormal {
                collider_id,
                reason,
            } => write!(f, "collider '{collider_id}': invalid normal: {reason}"),
            Self::ExteriorShellOnlyRejected { collider_id } => write!(
                f,
                "collider '{collider_id}': ExteriorShellOnly is rejected; shoe liner cannot be inferred from exterior shell"
            ),
            Self::InvalidSdf {
                collider_id,
                reason,
            } => write!(f, "collider '{collider_id}': invalid SDF grid: {reason}"),
            Self::InvalidThicknessAllocation {
                collider_id,
                reason,
            } => write!(
                f,
                "collider '{collider_id}': invalid thickness allocation: {reason}"
            ),
            Self::InvalidFriction {
                collider_id,
                reason,
            } => write!(f, "collider '{collider_id}': invalid friction spec: {reason}"),
        }
    }
}

impl std::error::Error for ExternalContactError {}

/// Validates a monotonically non-decreasing sequence of finite timestamps in seconds.
pub fn validate_snapshot_timestamps(timestamps_s: &[f64]) -> Result<(), ExternalContactError> {
    for (i, &t) in timestamps_s.iter().enumerate() {
        if !t.is_finite() {
            return Err(ExternalContactError::NonFiniteValue {
                collider_id: "<sequence>".into(),
                field: "reference_time_s",
            });
        }
        if i > 0 && t < timestamps_s[i - 1] {
            return Err(ExternalContactError::TimeReversal {
                index: i,
                prev_s: timestamps_s[i - 1],
                next_s: t,
            });
        }
    }
    Ok(())
}

fn validate_sdf(
    sdf: &SdfGrid,
    collider_id: &str,
) -> Result<(ColliderCapability, Vec<DiagnosticWarning>), ExternalContactError> {
    if !geometry::is_finite3(sdf.origin) {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: collider_id.to_string(),
            field: "sdf.origin",
        });
    }
    if !sdf.voxel_size_m.is_finite() || sdf.voxel_size_m <= 0.0 {
        return Err(ExternalContactError::InvalidSdf {
            collider_id: collider_id.to_string(),
            reason: "voxel_size_m must be finite and > 0".into(),
        });
    }
    let expected = sdf.dims[0]
        .checked_mul(sdf.dims[1])
        .and_then(|v| v.checked_mul(sdf.dims[2]));
    let Some(expected) = expected else {
        return Err(ExternalContactError::InvalidSdf {
            collider_id: collider_id.to_string(),
            reason: "SDF dims overflow".into(),
        });
    };
    if expected == 0 {
        return Err(ExternalContactError::InvalidSdf {
            collider_id: collider_id.to_string(),
            reason: "SDF dims must all be > 0".into(),
        });
    }
    if sdf.values.len() != expected {
        return Err(ExternalContactError::InvalidSdf {
            collider_id: collider_id.to_string(),
            reason: format!(
                "SDF values length {} does not match dims product {expected}",
                sdf.values.len()
            ),
        });
    }
    if !sdf.values.iter().all(|v| v.is_finite()) {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: collider_id.to_string(),
            field: "sdf.values",
        });
    }

    match sdf.error_bound_m {
        Some(err) if !err.is_finite() || err < 0.0 => Err(ExternalContactError::InvalidSdf {
            collider_id: collider_id.to_string(),
            reason: "error_bound_m must be finite and >= 0".into(),
        }),
        Some(_) => Ok((
            ColliderCapability::DiagnosticOnly,
            vec![DiagnosticWarning {
                collider_id: collider_id.to_string(),
                code: "sdf_bound_not_certified".into(),
                message: "SDF error bound is authored metadata; estimate is diagnostic until independently certified".into(),
            }],
        )),
        None => Ok((
            ColliderCapability::DiagnosticOnly,
            vec![DiagnosticWarning {
                collider_id: collider_id.to_string(),
                code: "missing_sdf_error_bound".into(),
                message: "SDF grid omits error_bound_m; downgraded to DiagnosticOnly".into(),
            }],
        )),
    }
}

fn validate_thickness(
    t: &ThicknessAllocation,
    collider_id: &str,
) -> Result<(), ExternalContactError> {
    if !t.sock_thickness_m.is_finite()
        || !t.obstacle_thickness_m.is_finite()
        || !t.sock_fraction.is_finite()
    {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: collider_id.to_string(),
            field: "thickness_allocation",
        });
    }
    if t.sock_thickness_m < 0.0 || t.obstacle_thickness_m < 0.0 {
        return Err(ExternalContactError::InvalidThicknessAllocation {
            collider_id: collider_id.to_string(),
            reason: "thickness values must be >= 0".into(),
        });
    }
    if !(0.0..=1.0).contains(&t.sock_fraction) {
        return Err(ExternalContactError::InvalidThicknessAllocation {
            collider_id: collider_id.to_string(),
            reason: "sock_fraction must be within [0.0, 1.0]".into(),
        });
    }
    Ok(())
}

fn validate_friction(f: &FrictionSpec, collider_id: &str) -> Result<(), ExternalContactError> {
    if !f.mu_static.is_finite() || !f.mu_kinetic.is_finite() {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: collider_id.to_string(),
            field: "friction",
        });
    }
    if f.mu_kinetic < 0.0 || f.mu_static < 0.0 || f.mu_kinetic > f.mu_static {
        return Err(ExternalContactError::InvalidFriction {
            collider_id: collider_id.to_string(),
            reason: format!(
                "expected 0.0 <= mu_kinetic ({}) <= mu_static ({})",
                f.mu_kinetic, f.mu_static
            ),
        });
    }
    Ok(())
}

fn scale_vertices(vertices: &[[f64; 3]], scale: f64) -> Vec<[f64; 3]> {
    vertices
        .iter()
        .map(|&v| geometry::scale3(v, scale))
        .collect()
}

fn scale_bounds(b: [[f64; 3]; 2], scale: f64) -> [[f64; 3]; 2] {
    [geometry::scale3(b[0], scale), geometry::scale3(b[1], scale)]
}

/// Validates an `ExternalColliderSet` and returns a meter-normalized
/// `ValidatedColliderSet`.
pub fn validate_collider_set(
    set: &ExternalColliderSet,
) -> Result<ValidatedColliderSet, ExternalContactError> {
    if set.schema_version != EXTERNAL_CONTACT_SCHEMA_VERSION {
        return Err(ExternalContactError::UnsupportedSchemaVersion {
            expected: EXTERNAL_CONTACT_SCHEMA_VERSION,
            found: set.schema_version,
        });
    }
    if !set.reference_time_s.is_finite() {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: "<set>".into(),
            field: "reference_time_s",
        });
    }

    let mut seen_ids = HashSet::with_capacity(set.colliders.len());
    let mut validated = Vec::with_capacity(set.colliders.len());
    let mut all_warnings = Vec::new();

    for c in &set.colliders {
        let id = c.collider_id.as_str();
        if id.trim().is_empty() {
            return Err(ExternalContactError::EmptyColliderId);
        }
        if !seen_ids.insert(id) {
            return Err(ExternalContactError::DuplicateColliderId {
                collider_id: id.to_string(),
            });
        }
        if !c.reference_time_s.is_finite() {
            return Err(ExternalContactError::NonFiniteValue {
                collider_id: id.to_string(),
                field: "reference_time_s",
            });
        }

        geometry::validate_rigid_transform(&c.transform, id)?;
        validate_thickness(&c.thickness_allocation, id)?;
        validate_friction(&c.friction, id)?;

        let scale = c.units.to_meters();
        let transform_m = c.transform.scaled_to_meters(scale);

        let surface = match &c.surface {
            ColliderSurface::ClosedSolid {
                vertices,
                triangles,
                expected_inward,
            } => {
                let verts_m = scale_vertices(vertices, scale);
                geometry::validate_closed_solid(&verts_m, triangles, *expected_inward, id)?;
                ValidatedSurface::ClosedSolid {
                    vertices: verts_m,
                    triangles: triangles.clone(),
                    expected_inward: *expected_inward,
                }
            }
            ColliderSurface::OpenSingleSided {
                vertices,
                triangles,
                contact_normal_sign,
                valid_domain_bounds,
            } => {
                if !contact_normal_sign.is_finite()
                    || (*contact_normal_sign != 1.0 && *contact_normal_sign != -1.0)
                {
                    return Err(ExternalContactError::InvalidNormal {
                        collider_id: id.to_string(),
                        reason: "contact_normal_sign must be +1.0 or -1.0".into(),
                    });
                }
                let verts_m = scale_vertices(vertices, scale);
                geometry::validate_mesh_basics(&verts_m, triangles, id)?;
                geometry::validate_open_orientation(&verts_m, triangles, id)?;
                let bounds_m = scale_bounds(*valid_domain_bounds, scale);
                geometry::validate_bounds(bounds_m, id, false)?;
                ValidatedSurface::OpenSingleSided {
                    vertices: verts_m,
                    triangles: triangles.clone(),
                    contact_normal_sign: *contact_normal_sign,
                    valid_domain_bounds: bounds_m,
                }
            }
            ColliderSurface::ThinSheet {
                vertices,
                triangles,
                half_thickness_m,
                valid_domain_bounds,
            } => {
                if !half_thickness_m.is_finite() || *half_thickness_m < 0.0 {
                    return Err(ExternalContactError::NonFiniteValue {
                        collider_id: id.to_string(),
                        field: "half_thickness_m",
                    });
                }
                let verts_m = scale_vertices(vertices, scale);
                geometry::validate_mesh_basics(&verts_m, triangles, id)?;
                let bounds_m = scale_bounds(*valid_domain_bounds, scale);
                geometry::validate_bounds(bounds_m, id, false)?;
                ValidatedSurface::ThinSheet {
                    vertices: verts_m,
                    triangles: triangles.clone(),
                    half_thickness_m: *half_thickness_m,
                    valid_domain_bounds: bounds_m,
                }
            }
            ColliderSurface::AnalyticPlane {
                origin,
                normal,
                valid_domain_bounds,
            } => {
                if !geometry::is_finite3(*origin) {
                    return Err(ExternalContactError::NonFiniteValue {
                        collider_id: id.to_string(),
                        field: "origin",
                    });
                }
                if !geometry::is_finite3(*normal) {
                    return Err(ExternalContactError::NonFiniteValue {
                        collider_id: id.to_string(),
                        field: "normal",
                    });
                }
                let Some(unit_normal) = geometry::normalize3(*normal) else {
                    return Err(ExternalContactError::InvalidNormal {
                        collider_id: id.to_string(),
                        reason: "plane normal must be non-zero".into(),
                    });
                };
                let bounds_m = match valid_domain_bounds {
                    Some(b) => {
                        let bm = scale_bounds(*b, scale);
                        geometry::validate_bounds(bm, id, false)?;
                        Some(bm)
                    }
                    None => None,
                };
                ValidatedSurface::AnalyticPlane {
                    origin: geometry::scale3(*origin, scale),
                    normal: unit_normal,
                    valid_domain_bounds: bounds_m,
                }
            }
            ColliderSurface::AnalyticBox {
                min,
                max,
                interior_allowed,
            } => {
                let bounds_m = scale_bounds([*min, *max], scale);
                geometry::validate_bounds(bounds_m, id, true)?;
                ValidatedSurface::AnalyticBox {
                    min: bounds_m[0],
                    max: bounds_m[1],
                    interior_allowed: *interior_allowed,
                }
            }
            ColliderSurface::ExteriorShellOnly => {
                return Err(ExternalContactError::ExteriorShellOnlyRejected {
                    collider_id: id.to_string(),
                });
            }
        };

        let (mut capability, mut warnings) = match &c.sdf {
            Some(sdf) => validate_sdf(sdf, id)?,
            None => (ColliderCapability::ConstraintGrade, Vec::new()),
        };
        // Consistent edge incidence and signed volume do not certify that a
        // closed mesh has no self-intersections. Its pseudonormal point query
        // is useful for diagnostics but cannot authorize constraints.
        if matches!(&surface, ValidatedSurface::ClosedSolid { .. }) {
            capability = ColliderCapability::DiagnosticOnly;
            warnings.push(DiagnosticWarning {
                collider_id: id.to_string(),
                code: "closed_mesh_geometry_not_certified".into(),
                message: "Closed mesh orientation checked; self-intersection and global sign unproved".into(),
            });
        }
        // Local mesh-side estimates are useful, but finite authored bounds and
        // winding do not certify the entire patch or its one-sided coverage.
        if matches!(&surface, ValidatedSurface::OpenSingleSided { .. }) {
            capability = ColliderCapability::DiagnosticOnly;
            warnings.push(DiagnosticWarning {
                collider_id: id.to_string(),
                code: "open_mesh_side_not_certified".into(),
                message: "Open mesh orientation checked; local signed estimates are diagnostic".into(),
            });
        }
        all_warnings.extend(warnings.iter().cloned());

        validated.push(ValidatedCollider {
            collider_id: c.collider_id.clone(),
            category: c.category,
            transform: transform_m,
            reference_time_s: c.reference_time_s,
            surface,
            sdf: c.sdf.clone(),
            thickness_allocation: c.thickness_allocation,
            friction: c.friction,
            capability,
            warnings,
        });
    }

    Ok(ValidatedColliderSet {
        schema_version: set.schema_version,
        reference_time_s: set.reference_time_s,
        colliders: validated,
        warnings: all_warnings,
    })
}

/// Converts a nominal custom-last panel entry from
/// `tools/fixtures/shoe_contact_reference_v1.json` into an `OpenSingleSided`
/// horizontal shoe-liner collider in right-handed Y-up meters.
///
/// `panel_bounds_m` is `[x_min, x_max, z_min, z_max]`.
pub fn from_nominal_shoe_panel(
    collider_id: &str,
    panel_bounds_m: [f64; 4],
    authored_interference_m: f64,
    reference_time_s: f64,
) -> ExternalCollider {
    let [x0, x1, z0, z1] = panel_bounds_m;
    let vertices = vec![
        [x0, 0.0, z0],
        [x1, 0.0, z0],
        [x1, 0.0, z1],
        [x0, 0.0, z1],
    ];
    // Wound so (v2 - v0) x (v1 - v0) points along +Y (upward).
    let triangles = vec![[0, 2, 1], [0, 3, 2]];
    ExternalCollider {
        collider_id: collider_id.to_string(),
        category: ObstacleCategory::ShoeLiner,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s,
        surface: ColliderSurface::OpenSingleSided {
            vertices,
            triangles,
            contact_normal_sign: 1.0,
            valid_domain_bounds: [[x0, -1.0, z0], [x1, 1.0, z1]],
        },
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: authored_interference_m,
            obstacle_thickness_m: 0.0,
            sock_fraction: 1.0,
            source: Source::Nominal,
        },
        friction: FrictionSpec {
            mu_static: 0.4,
            mu_kinetic: 0.3,
            source: Source::Nominal,
        },
    }
}
