//! Bilateral static feasible solver for sock, body, and external obstacles (#244).
//!
//! Coordinates are right-handed Y-up meters.
//!
//! **Semantic & provenance note:** fixtures and synthetic liners used with this
//! solver are nominal/synthetic geometry. All reported distances (`min_distance_m`)
//! and penetration areas (`penetration_area_m2`) are purely geometric clearance
//! metrics — they do **NOT** claim physical shoe pressure, comfort, or measured
//! textile calibration.
//!
//! **Certification boundary:** feasibility certification uses exact analytic
//! checks and conservative separation of the complete offset-face hull from
//! boxes, thick sheets and certified body meshes. Finite barycentric sampling is never used as a safety
//! certificate. `DiagnosticOnly` colliders (`OpenSingleSided`, `ClosedSolid`,
//! and SDF-bearing inputs) are refused for certification while still emitting
//! diagnostic channel reports. Solved flipped or collapsed faces always refuse
//! `Feasibility::Feasible`.

mod queries;

use std::collections::BTreeSet;

use reachin_core::external_contact::{
    ColliderCapability, ExternalColliderSet, SignedStatus, ValidatedColliderSet, ValidatedSurface,
    validate_collider_set,
};
use reachin_core::thickness::{Session, ThicknessProfile};
use serde::{Deserialize, Serialize};

use crate::envelope::{Offsets, Policy};

use self::queries::{
    EPS_AREA_SQ, EPS_SURFACE, MAX_CERTIFICATION_COORD_M, ThicknessHull, add3, certify_body_mesh,
    closest_mesh_point, compute_vertex_normals, dist3, dot3, eval_collider_point,
    exact_triangle_body_mesh_check, exact_triangle_collider_check, in_numeric_domain, is_finite3,
    normalize3, point_solid_angle_outside, scale3, sub3, triangle_area, triangle_area_sq,
    triangle_normal_raw,
};

/// Default maximum projection iterations for `solve_bilateral_static`.
pub const DEFAULT_MAX_ITERATIONS: usize = 64;

/// Default convergence tolerance in meters (`1 um`).
pub const DEFAULT_TOLERANCE_M: f64 = 1e-6;

/// Maximum geometric certificate tolerance (10 um). Larger caller-selected
/// projection tolerances must not waive the hard-thickness constraint.
pub const MAX_CERTIFICATION_TOLERANCE_M: f64 = 1e-5;

/// Retained for API compatibility; certification uses exact geometric checks
/// rather than finite barycentric sampling.
pub const DEFAULT_FACE_SAMPLE_STEPS: usize = 4;

/// Analytic half-space plane where `dot(p - origin, normal) >= 0` is outside the body.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalyticPlane {
    pub origin: [f64; 3],
    /// Outward unit normal pointing into the allowed (outside-body) half-space.
    pub normal: [f64; 3],
}

/// Body surface representation supporting both analytic planes and triangle meshes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BodyObstacle {
    Plane(AnalyticPlane),
    Mesh {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
    },
}

/// Sock reference mesh for bilateral static solving.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SockMesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Optional per-vertex outward unit normals. Computed area-weighted when `None`.
    pub normals: Option<Vec<[f64; 3]>>,
    /// Mask of pinned boundary vertices that must remain fixed.
    pub pinned: Vec<bool>,
}

/// Solver configuration parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolverSettings {
    pub max_iterations: usize,
    pub tolerance_m: f64,
    /// Retained for API compatibility; feasibility certification uses exact
    /// analytic, SAT, and triangle-triangle checks instead of finite sampling.
    pub face_sample_steps: usize,
    /// Relaxation factor in `(0.0, 1.0]` for iterative projection updates.
    pub relaxation: f64,
}

impl Default for SolverSettings {
    fn default() -> Self {
        Self {
            max_iterations: DEFAULT_MAX_ITERATIONS,
            tolerance_m: DEFAULT_TOLERANCE_M,
            face_sample_steps: DEFAULT_FACE_SAMPLE_STEPS,
            relaxation: 1.0,
        }
    }
}

/// Input bundle for `solve_bilateral_static`.
#[derive(Clone, Debug)]
pub struct BilateralStaticRequest<'a> {
    pub sock: &'a SockMesh,
    pub body: &'a BodyObstacle,
    pub colliders: &'a ValidatedColliderSet,
    pub offsets: Offsets,
    pub last_feasible_positions: Option<&'a [[f64; 3]]>,
    pub settings: SolverSettings,
}

/// Counts of signed-distance classifications within a contact channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignCounts {
    pub outside: usize,
    pub inside: usize,
    pub on_surface: usize,
    pub unknown: usize,
}

impl SignCounts {
    #[inline]
    fn record(&mut self, sign: SignedStatus) {
        match sign {
            SignedStatus::Outside => self.outside += 1,
            SignedStatus::Inside => self.inside += 1,
            SignedStatus::OnSurface => self.on_surface += 1,
            SignedStatus::Unknown => self.unknown += 1,
        }
    }

    #[inline]
    fn total(self) -> usize {
        self.outside + self.inside + self.on_surface + self.unknown
    }
}

/// Geometric clearance/interference summary for a single contact channel.
///
/// Distances are purely geometric in meters and are **NEVER** physical pressure.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ContactChannelReport {
    pub min_distance_m: Option<f64>,
    /// Sum of whole faces failing clearance, not clipped intersection area.
    /// Unmeasured in the point-only bare-skin diagnostic.
    pub penetration_area_m2: f64,
    pub unknown_fraction: f64,
    pub sign_counts: SignCounts,
    pub provenance_triangles: Vec<u32>,
    /// Count of triangles where interior/edge/slab piercing was detected with vertices clear.
    pub interior_piercing_count: usize,
}

/// Material area and orientation budget comparing solved vs reference sock mesh.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialBudget {
    pub reference_area_m2: f64,
    pub solved_area_m2: f64,
    pub area_margin_ratio: f64,
    /// Count of solved faces that inverted (`dot <= 0`) or collapsed/became non-finite.
    pub flipped_faces: usize,
}

/// Explicit feasibility outcome of the bilateral static solver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Feasibility {
    Feasible,
    PreservedLastFeasible { reason: String },
    Infeasible { reason: String },
}

/// Output report returned by `solve_bilateral_static`.
///
/// All metrics represent purely geometric clearance on nominal/synthetic inputs
/// and do **NOT** claim physical shoe pressure or comfort.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BilateralStaticReport {
    pub positions: Vec<[f64; 3]>,
    pub sock_to_skin: ContactChannelReport,
    pub sock_to_obstacle: ContactChannelReport,
    pub bare_skin_to_obstacle: ContactChannelReport,
    /// Effective hard thickness (`inner_m + outer_m`) in meters.
    pub local_thickness_m: f64,
    pub max_displacement_m: f64,
    pub material_budget: MaterialBudget,
    pub residual_m: f64,
    pub iterations: usize,
    pub feasibility: Feasibility,
    pub diagnostics: Vec<String>,
}

/// Helper to construct envelope `Offsets` directly from a `ThicknessProfile`
/// (e.g. `#172` nominal tiers or `#175` terry coupons) and split `Policy`.
pub fn offsets_from_profile(
    profile: &ThicknessProfile,
    stretch: [f64; 2],
    policy: Policy,
) -> Result<Offsets, String> {
    let session = Session::new(profile.clone(), stretch)?;
    Offsets::new(&session, policy).map_err(|e| e.to_string())
}

/// Convenience entry point that validates a raw `ExternalColliderSet` before solving.
pub fn solve_bilateral_static_raw(
    sock: &SockMesh,
    body: &BodyObstacle,
    colliders: &ExternalColliderSet,
    offsets: Offsets,
    last_feasible_positions: Option<&[[f64; 3]]>,
    settings: SolverSettings,
) -> Result<BilateralStaticReport, String> {
    let validated = validate_collider_set(colliders).map_err(|e| e.to_string())?;
    Ok(solve_bilateral_static(&BilateralStaticRequest {
        sock,
        body,
        colliders: &validated,
        offsets,
        last_feasible_positions,
        settings,
    }))
}

struct BodyQuery {
    signed_dist_m: f64,
    sign: SignedStatus,
    push_normal: Option<[f64; 3]>,
    source_triangle: Option<u32>,
}

fn query_body(body: &BodyObstacle, body_certified: bool, point_m: [f64; 3]) -> BodyQuery {
    if !is_finite3(point_m) {
        return BodyQuery {
            signed_dist_m: f64::NAN,
            sign: SignedStatus::Unknown,
            push_normal: None,
            source_triangle: None,
        };
    }
    match body {
        BodyObstacle::Plane(plane) => {
            let Some(n) = normalize3(plane.normal) else {
                return BodyQuery {
                    signed_dist_m: f64::NAN,
                    sign: SignedStatus::Unknown,
                    push_normal: None,
                    source_triangle: None,
                };
            };
            let d = dot3(sub3(point_m, plane.origin), n);
            if !d.is_finite() {
                return BodyQuery {
                    signed_dist_m: f64::NAN,
                    sign: SignedStatus::Unknown,
                    push_normal: None,
                    source_triangle: None,
                };
            }
            let sign = if d.abs() <= EPS_SURFACE {
                SignedStatus::OnSurface
            } else if d > 0.0 {
                SignedStatus::Outside
            } else {
                SignedStatus::Inside
            };
            BodyQuery {
                signed_dist_m: d,
                sign,
                push_normal: Some(n),
                source_triangle: None,
            }
        }
        BodyObstacle::Mesh {
            vertices,
            triangles,
        } => {
            let res = closest_mesh_point(point_m, vertices, triangles);
            if !res.dist_m.is_finite() {
                return BodyQuery {
                    signed_dist_m: f64::NAN,
                    sign: SignedStatus::Unknown,
                    push_normal: None,
                    source_triangle: None,
                };
            }
            if !body_certified {
                return BodyQuery {
                    signed_dist_m: res.dist_m,
                    sign: SignedStatus::Unknown,
                    push_normal: res.pseudo_normal,
                    source_triangle: Some(res.tri_idx as u32),
                };
            }
            if res.dist_m <= EPS_SURFACE {
                return BodyQuery {
                    signed_dist_m: 0.0,
                    sign: SignedStatus::OnSurface,
                    push_normal: res.pseudo_normal,
                    source_triangle: Some(res.tri_idx as u32),
                };
            }
            match point_solid_angle_outside(point_m, vertices, triangles) {
                Some(true) => BodyQuery {
                    signed_dist_m: res.dist_m,
                    sign: SignedStatus::Outside,
                    push_normal: normalize3(sub3(point_m, res.closest)).or(res.pseudo_normal),
                    source_triangle: Some(res.tri_idx as u32),
                },
                Some(false) => BodyQuery {
                    signed_dist_m: -res.dist_m,
                    sign: SignedStatus::Inside,
                    push_normal: normalize3(sub3(res.closest, point_m)).or(res.pseudo_normal),
                    source_triangle: Some(res.tri_idx as u32),
                },
                None => BodyQuery {
                    signed_dist_m: res.dist_m,
                    sign: SignedStatus::Unknown,
                    push_normal: None,
                    source_triangle: Some(res.tri_idx as u32),
                },
            }
        }
    }
}

fn effective_normals(sock: &SockMesh, positions: &[[f64; 3]]) -> Vec<[f64; 3]> {
    if let Some(ref authored) = sock.normals
        && authored.len() == positions.len()
    {
        return authored
            .iter()
            .map(|&n| normalize3(n).unwrap_or([0.0, 0.0, 0.0]))
            .collect();
    }
    compute_vertex_normals(positions, &sock.triangles)
}

fn validate_mesh_triangles(
    label: &str,
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Result<(), String> {
    if vertices.is_empty() || triangles.is_empty() {
        return Err(format!(
            "{label} mesh must contain at least one vertex and one triangle"
        ));
    }
    for (i, &v) in vertices.iter().enumerate() {
        if !is_finite3(v) {
            return Err(format!("{label} vertex {i} contains non-finite coordinate"));
        }
    }
    let nv = vertices.len();
    for (ti, &[a, b, c]) in triangles.iter().enumerate() {
        if a as usize >= nv || b as usize >= nv || c as usize >= nv {
            return Err(format!(
                "{label} triangle {ti} references out-of-bounds vertex"
            ));
        }
        if a == b || b == c || a == c {
            return Err(format!(
                "{label} triangle {ti} has duplicate vertex indices"
            ));
        }
        let area_sq = triangle_area_sq(
            vertices[a as usize],
            vertices[b as usize],
            vertices[c as usize],
        );
        if !area_sq.is_finite() || area_sq <= EPS_AREA_SQ {
            return Err(format!(
                "{label} triangle {ti} has degenerate or non-finite area"
            ));
        }
    }
    Ok(())
}

fn validate_numeric_domain(req: &BilateralStaticRequest<'_>) -> Result<(), String> {
    let body_ok = match req.body {
        BodyObstacle::Plane(p) => in_numeric_domain(p.origin),
        BodyObstacle::Mesh { vertices, .. } => vertices.iter().copied().all(in_numeric_domain),
    };
    if !body_ok || !req.sock.vertices.iter().copied().all(in_numeric_domain) {
        return Err(
            "sock or body coordinates are outside the static numeric domain (±100 m)".into(),
        );
    }
    for collider in &req.colliders.colliders {
        // ValidatedSurface and transform are already meter normalized.
        let domain_point =
            |p| in_numeric_domain(p) && in_numeric_domain(collider.transform.transform_point(p));
        let local_bounds = |b: &[[f64; 3]; 2]| b.iter().copied().all(in_numeric_domain);
        let geometry_ok = match &collider.surface {
            ValidatedSurface::AnalyticPlane {
                origin,
                valid_domain_bounds,
                ..
            } => domain_point(*origin) && valid_domain_bounds.as_ref().is_none_or(local_bounds),
            ValidatedSurface::AnalyticBox { min, max, .. } => (0..8).all(|i| {
                domain_point(std::array::from_fn(|k| {
                    if i & (1 << k) == 0 { min[k] } else { max[k] }
                }))
            }),
            ValidatedSurface::ThinSheet {
                vertices,
                valid_domain_bounds,
                half_thickness_m,
                ..
            } => {
                *half_thickness_m <= MAX_CERTIFICATION_COORD_M
                    && local_bounds(valid_domain_bounds)
                    && vertices.iter().copied().all(domain_point)
            }
            ValidatedSurface::OpenSingleSided {
                vertices,
                valid_domain_bounds,
                ..
            } => local_bounds(valid_domain_bounds) && vertices.iter().copied().all(domain_point),
            ValidatedSurface::ClosedSolid { vertices, .. } => {
                vertices.iter().copied().all(domain_point)
            }
        };
        if !in_numeric_domain(collider.transform.translation) || !geometry_ok {
            return Err(format!(
                "collider '{}' is outside the static world/local numeric domain (±100 m)",
                collider.collider_id
            ));
        }
    }
    Ok(())
}

fn validate_request(req: &BilateralStaticRequest<'_>) -> Result<(), String> {
    validate_numeric_domain(req)?;
    validate_mesh_triangles("sock", &req.sock.vertices, &req.sock.triangles)?;
    if req.sock.pinned.len() != req.sock.vertices.len() {
        return Err("sock pinned mask length must match vertex count".into());
    }
    if let Some(ref normals) = req.sock.normals {
        if normals.len() != req.sock.vertices.len() {
            return Err("sock normals length must match vertex count".into());
        }
        for (i, &n) in normals.iter().enumerate() {
            if !is_finite3(n) || normalize3(n).is_none() {
                return Err(format!(
                    "sock authored normal {i} is non-finite or zero-length"
                ));
            }
        }
    }
    if !req.offsets.inner_m.is_finite()
        || !req.offsets.outer_m.is_finite()
        || req.offsets.inner_m < 0.0
        || req.offsets.outer_m < 0.0
        || req.offsets.inner_m > MAX_CERTIFICATION_COORD_M
        || req.offsets.outer_m > MAX_CERTIFICATION_COORD_M
        || !(req.offsets.inner_m + req.offsets.outer_m).is_finite()
    {
        return Err("thickness offsets inner_m and outer_m must be finite and in 0..=100 m".into());
    }
    match req.body {
        BodyObstacle::Plane(p) => {
            if !is_finite3(p.origin) || !is_finite3(p.normal) || normalize3(p.normal).is_none() {
                return Err("invalid body analytic plane".into());
            }
        }
        BodyObstacle::Mesh {
            vertices,
            triangles,
        } => {
            validate_mesh_triangles("body", vertices, triangles)?;
        }
    }
    if !req.settings.tolerance_m.is_finite()
        || req.settings.tolerance_m <= 0.0
        || req.settings.tolerance_m > MAX_CERTIFICATION_TOLERANCE_M
    {
        return Err("solver tolerance_m must be finite and in (0, 1e-5] m".into());
    }
    if !req.settings.relaxation.is_finite()
        || req.settings.relaxation <= 0.0
        || req.settings.relaxation > 1.0
    {
        return Err("solver relaxation must be within (0.0, 1.0]".into());
    }
    Ok(())
}

fn compute_material_budget(
    reference: &[[f64; 3]],
    solved: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> MaterialBudget {
    let mut ref_area = 0.0;
    let mut solved_area = 0.0;
    let mut flipped = 0usize;
    for &[a, b, c] in triangles {
        let ra = reference[a as usize];
        let rb = reference[b as usize];
        let rc = reference[c as usize];
        let sa = solved[a as usize];
        let sb = solved[b as usize];
        let sc = solved[c as usize];
        let ra_val = triangle_area(ra, rb, rc);
        let sa_val = triangle_area(sa, sb, sc);
        ref_area += ra_val;
        if sa_val.is_finite() {
            solved_area += sa_val;
        }
        let rn = triangle_normal_raw(ra, rb, rc);
        let sn = triangle_normal_raw(sa, sb, sc);
        let sa_sq = triangle_area_sq(sa, sb, sc);
        if !sa_val.is_finite() || !sa_sq.is_finite() || sa_sq <= EPS_AREA_SQ {
            flipped += 1;
            continue;
        }
        match (normalize3(rn), normalize3(sn)) {
            (Some(ru), Some(su)) if dot3(ru, su) > 0.0 => {}
            _ => flipped += 1,
        }
    }
    let ratio = if ref_area > 0.0 && ref_area.is_finite() && solved_area.is_finite() {
        (solved_area - ref_area) / ref_area
    } else {
        f64::NAN
    };
    MaterialBudget {
        reference_area_m2: ref_area,
        solved_area_m2: solved_area,
        area_margin_ratio: ratio,
        flipped_faces: flipped,
    }
}

fn max_vertex_displacement(reference: &[[f64; 3]], solved: &[[f64; 3]]) -> f64 {
    reference
        .iter()
        .zip(solved)
        .map(|(&r, &s)| dist3(r, s))
        .fold(0.0, f64::max)
}

/// Refuse tangential, cancelling, or collapsed thickness offsets. Testing
/// the three Bernstein coefficients of projected area also ensures that
/// intermediate offset layers cannot collapse or invert between the caps.
fn valid_thickness_mapping(
    sock: &SockMesh,
    positions: &[[f64; 3]],
    normals: &[[f64; 3]],
    offsets: Offsets,
) -> bool {
    if !positions.iter().copied().all(in_numeric_domain) {
        return false;
    }
    if offsets.inner_m + offsets.outer_m == 0.0 {
        return true;
    }
    sock.triangles.iter().all(|&indices| {
        let mid = indices.map(|i| positions[i as usize]);
        let Some(axis) = normalize3(triangle_normal_raw(mid[0], mid[1], mid[2])) else {
            return false;
        };
        let n = indices.map(|i| normals[i as usize]);
        let dot = n.map(|n| dot3(n, axis));
        if !(dot.iter().all(|d| *d > 1e-6) || dot.iter().all(|d| *d < -1e-6)) {
            return false;
        }
        let inner: [_; 3] = std::array::from_fn(|i| sub3(mid[i], scale3(n[i], offsets.inner_m)));
        let outer: [_; 3] = std::array::from_fn(|i| add3(mid[i], scale3(n[i], offsets.outer_m)));
        if !inner.iter().chain(&outer).copied().all(in_numeric_domain) {
            return false;
        }
        // Finite world coordinates alone do not guarantee a representable
        // offset: far from the origin submillimetre displacements can round
        // back to the mid-surface (or change the requested offset length).
        let offset_matches = |actual: f64, expected: f64| {
            (expected == 0.0 || actual > 0.0)
                && (actual - expected).abs() <= (expected * 1e-6).max(1e-12)
        };
        if (0..3).any(|i| {
            !offset_matches(dot3(sub3(mid[i], inner[i]), n[i]), offsets.inner_m)
                || !offset_matches(dot3(sub3(outer[i], mid[i]), n[i]), offsets.outer_m)
        }) {
            return false;
        }
        let e0 = [sub3(inner[1], inner[0]), sub3(inner[2], inner[0])];
        let e1 = [sub3(outer[1], outer[0]), sub3(outer[2], outer[0])];
        [
            dot3(queries::cross3(e0[0], e0[1]), axis),
            0.5 * (dot3(queries::cross3(e0[0], e1[1]), axis)
                + dot3(queries::cross3(e1[0], e0[1]), axis)),
            dot3(queries::cross3(e1[0], e1[1]), axis),
        ]
        .into_iter()
        .all(|area| area.is_finite() && area > 2.0 * EPS_AREA_SQ.sqrt())
    })
}

fn evaluate_sock_to_skin(
    sock: &SockMesh,
    positions: &[[f64; 3]],
    normals: &[[f64; 3]],
    body: &BodyObstacle,
    body_certified: bool,
    offsets: Offsets,
    tol: f64,
) -> ContactChannelReport {
    let inner_pts: Vec<[f64; 3]> = positions
        .iter()
        .zip(normals)
        .map(|(&p, &n)| sub3(p, scale3(n, offsets.inner_m)))
        .collect();
    let outer_pts: Vec<_> = positions
        .iter()
        .zip(normals)
        .map(|(&p, &n)| add3(p, scale3(n, offsets.outer_m)))
        .collect();

    let mut report = ContactChannelReport::default();
    let mut min_dist = f64::INFINITY;
    let mut provenance = BTreeSet::new();

    for &pt in inner_pts.iter().chain(&outer_pts) {
        let q = query_body(body, body_certified, pt);
        report.sign_counts.record(q.sign);
        if q.sign != SignedStatus::Unknown
            && q.signed_dist_m.is_finite()
            && q.signed_dist_m < min_dist
        {
            min_dist = q.signed_dist_m;
        }
        if let Some(ti) = q.source_triangle
            && q.sign != SignedStatus::Outside
            && q.sign != SignedStatus::Unknown
        {
            provenance.insert(ti);
        }
    }

    for &[a, b, c] in &sock.triangles {
        let tri = [
            inner_pts[a as usize],
            inner_pts[b as usize],
            inner_pts[c as usize],
        ];
        let outer = [a, b, c].map(|i| outer_pts[i as usize]);
        let mut pierced = false;
        let mut interior_pierced = false;

        let vert_inside = tri.iter().chain(&outer).any(|&p| {
            let q = query_body(body, body_certified, p);
            q.sign != SignedStatus::Unknown && q.signed_dist_m < -tol
        });
        if vert_inside {
            pierced = true;
        }

        if let BodyObstacle::Mesh {
            vertices,
            triangles,
        } = body
        {
            let hit = exact_triangle_body_mesh_check(
                &ThicknessHull::new(tri, outer),
                vertices,
                triangles,
            );
            if let Some(d) = hit.min_distance_m {
                min_dist = min_dist.min(d);
            }
            if hit.pierced {
                pierced = true;
                if !vert_inside {
                    interior_pierced = true;
                }
                if let Some(ti) = hit.source_triangle {
                    provenance.insert(ti);
                }
                if min_dist > 0.0 {
                    min_dist = 0.0;
                }
            }
        }

        if pierced {
            report.penetration_area_m2 += triangle_area(
                positions[a as usize],
                positions[b as usize],
                positions[c as usize],
            );
        }
        if interior_pierced {
            report.interior_piercing_count += 1;
        }
    }

    report.min_distance_m = if min_dist.is_finite() {
        Some(min_dist)
    } else {
        None
    };
    let total = report.sign_counts.total();
    report.unknown_fraction = if total > 0 {
        report.sign_counts.unknown as f64 / total as f64
    } else {
        0.0
    };
    report.provenance_triangles = provenance.into_iter().collect();
    report
}

fn evaluate_sock_to_obstacle(
    sock: &SockMesh,
    positions: &[[f64; 3]],
    normals: &[[f64; 3]],
    colliders: &ValidatedColliderSet,
    inner_m: f64,
    outer_m: f64,
    tol: f64,
) -> (ContactChannelReport, Vec<String>) {
    if colliders.is_empty() {
        return (ContactChannelReport::default(), Vec::new());
    }

    let inner_pts: Vec<[f64; 3]> = positions
        .iter()
        .zip(normals)
        .map(|(&p, &n)| sub3(p, scale3(n, inner_m)))
        .collect();
    let outer_pts: Vec<[f64; 3]> = positions
        .iter()
        .zip(normals)
        .map(|(&p, &n)| add3(p, scale3(n, outer_m)))
        .collect();

    let mut report = ContactChannelReport::default();
    let mut min_dist = f64::INFINITY;
    let mut provenance = BTreeSet::new();
    let mut unknown_colliders = BTreeSet::new();

    for &pt in inner_pts.iter().chain(&outer_pts) {
        for collider in &colliders.colliders {
            let ev = eval_collider_point(collider, pt);
            report.sign_counts.record(ev.sign);
            if ev.sign == SignedStatus::Unknown {
                unknown_colliders.insert(collider.collider_id.clone());
            } else if ev.clearance_m.is_finite() && ev.clearance_m < min_dist {
                min_dist = ev.clearance_m;
            }
            if let Some(ti) = ev.source_triangle
                && ev.sign != SignedStatus::Unknown
            {
                provenance.insert(ti);
            }
        }
    }

    for &[a, b, c] in &sock.triangles {
        let mid_tri = [
            positions[a as usize],
            positions[b as usize],
            positions[c as usize],
        ];
        let inner_tri = [
            inner_pts[a as usize],
            inner_pts[b as usize],
            inner_pts[c as usize],
        ];
        let outer_tri = [
            outer_pts[a as usize],
            outer_pts[b as usize],
            outer_pts[c as usize],
        ];
        let mut tri_pierced = false;
        let mut tri_interior_pierced = false;

        for collider in &colliders.colliders {
            let vert_inside = inner_tri.iter().chain(&outer_tri).any(|&p| {
                let ev = eval_collider_point(collider, p);
                ev.sign != SignedStatus::Unknown && ev.clearance_m < -tol
            });
            if vert_inside {
                tri_pierced = true;
            }

            let hit = exact_triangle_collider_check(collider, inner_tri, outer_tri, tol);
            if let Some(d) = hit.min_distance_m
                && d.is_finite()
                && d < min_dist
            {
                min_dist = d;
            }
            if hit.pierced {
                tri_pierced = true;
                if !vert_inside {
                    tri_interior_pierced = true;
                }
                if let Some(ti) = hit.source_triangle {
                    provenance.insert(ti);
                }
                if min_dist > 0.0 {
                    min_dist = 0.0;
                }
            }
        }

        if tri_pierced {
            report.penetration_area_m2 += triangle_area(mid_tri[0], mid_tri[1], mid_tri[2]);
        }
        if tri_interior_pierced {
            report.interior_piercing_count += 1;
        }
    }

    report.min_distance_m = if min_dist.is_finite() {
        Some(min_dist)
    } else {
        None
    };
    let total = report.sign_counts.total();
    report.unknown_fraction = if total > 0 {
        report.sign_counts.unknown as f64 / total as f64
    } else {
        0.0
    };
    report.provenance_triangles = provenance.into_iter().collect();

    let notes = unknown_colliders
        .into_iter()
        .map(|id| format!("collider '{id}' returned SignedStatus::Unknown coverage"))
        .collect();
    (report, notes)
}

fn evaluate_bare_skin_to_obstacle(
    body: &BodyObstacle,
    sock_positions: &[[f64; 3]],
    colliders: &ValidatedColliderSet,
) -> ContactChannelReport {
    if colliders.is_empty() {
        return ContactChannelReport::default();
    }

    let sample_points: Vec<[f64; 3]> = match body {
        BodyObstacle::Mesh { vertices, .. } => vertices.clone(),
        BodyObstacle::Plane(plane) => {
            let n = normalize3(plane.normal).unwrap_or([0.0, 1.0, 0.0]);
            sock_positions
                .iter()
                .map(|&p| {
                    let d = dot3(sub3(p, plane.origin), n);
                    sub3(p, scale3(n, d))
                })
                .collect()
        }
    };

    let mut report = ContactChannelReport::default();
    let mut min_dist = f64::INFINITY;
    let mut provenance = BTreeSet::new();

    for &pt in &sample_points {
        for collider in &colliders.colliders {
            let ev = eval_collider_point(collider, pt);
            report.sign_counts.record(ev.sign);
            if ev.sign != SignedStatus::Unknown
                && ev.clearance_m.is_finite()
                && ev.clearance_m < min_dist
            {
                min_dist = ev.clearance_m;
            }
            if let Some(ti) = ev.source_triangle
                && ev.sign != SignedStatus::Unknown
            {
                provenance.insert(ti);
            }
        }
    }

    report.min_distance_m = if min_dist.is_finite() {
        Some(min_dist)
    } else {
        None
    };
    let total = report.sign_counts.total();
    report.unknown_fraction = if total > 0 {
        report.sign_counts.unknown as f64 / total as f64
    } else {
        0.0
    };
    report.provenance_triangles = provenance.into_iter().collect();
    report
}

fn make_infeasible_report(
    req: &BilateralStaticRequest<'_>,
    body_certified: bool,
    reason: String,
    iterations: usize,
    residual_m: f64,
    mut diagnostics: Vec<String>,
) -> BilateralStaticReport {
    let tol = req.settings.tolerance_m;
    let evaluate = |positions: &[[f64; 3]]| {
        let normals = effective_normals(req.sock, positions);
        let skin = evaluate_sock_to_skin(
            req.sock,
            positions,
            &normals,
            req.body,
            body_certified,
            req.offsets,
            tol,
        );
        let (obstacle, notes) = evaluate_sock_to_obstacle(
            req.sock,
            positions,
            &normals,
            req.colliders,
            req.offsets.inner_m,
            req.offsets.outer_m,
            tol,
        );
        (skin, obstacle, notes)
    };
    let verified_candidate = req.last_feasible_positions.and_then(|last| {
        if !body_certified
            || req
                .colliders
                .colliders
                .iter()
                .any(|c| c.capability == ColliderCapability::DiagnosticOnly)
            || last.len() != req.sock.vertices.len()
            || last
                .iter()
                .zip(&req.sock.vertices)
                .zip(&req.sock.pinned)
                .any(|((&candidate, &reference), &pinned)| {
                    !is_finite3(candidate) || (pinned && candidate != reference)
                })
            || compute_material_budget(&req.sock.vertices, last, &req.sock.triangles).flipped_faces
                > 0
            || !valid_thickness_mapping(
                req.sock,
                last,
                &effective_normals(req.sock, last),
                req.offsets,
            )
        {
            return None;
        }
        let (skin, obstacle, notes) = evaluate(last);
        let clear = [&skin, &obstacle].into_iter().all(|channel| {
            channel.unknown_fraction == 0.0
                && channel.penetration_area_m2 == 0.0
                && channel.interior_piercing_count == 0
                && channel.min_distance_m.is_none_or(|d| d >= -tol)
        });
        clear.then_some((last.to_vec(), skin, obstacle, notes))
    });
    let preserved = verified_candidate.is_some();
    let (positions, sock_to_skin, sock_to_obstacle, unknown_notes) = verified_candidate
        .unwrap_or_else(|| {
            let positions = req.sock.vertices.clone();
            let (skin, obstacle, notes) = evaluate(&positions);
            (positions, skin, obstacle, notes)
        });
    if req.last_feasible_positions.is_some() && !preserved {
        diagnostics.push("last_feasible_positions failed certification in the current scene; reporting unchanged baseline".into());
    }
    let bare_skin_to_obstacle = evaluate_bare_skin_to_obstacle(req.body, &positions, req.colliders);
    diagnostics.extend(unknown_notes);
    diagnostics.push(reason.clone());
    let feasibility = if preserved {
        Feasibility::PreservedLastFeasible { reason }
    } else {
        Feasibility::Infeasible { reason }
    };
    let material_budget =
        compute_material_budget(&req.sock.vertices, &positions, &req.sock.triangles);
    let max_displacement_m = max_vertex_displacement(&req.sock.vertices, &positions);

    BilateralStaticReport {
        positions,
        sock_to_skin,
        sock_to_obstacle,
        bare_skin_to_obstacle,
        local_thickness_m: req.offsets.inner_m + req.offsets.outer_m,
        max_displacement_m,
        material_budget,
        residual_m,
        iterations,
        feasibility,
        diagnostics,
    }
}

/// Solves for a bilateral static feasible sock mid-surface between `body` and
/// `colliders` while preserving hard thickness `offsets.inner_m + offsets.outer_m`.
///
/// Guarantees:
/// - **Empty collider set**: returns exact baseline positions unchanged (`max_displacement_m == 0.0`).
/// - **Never thins fabric or shrinks body**: over-tight gaps explicitly return
///   `Feasibility::Infeasible` or `Feasibility::PreservedLastFeasible`.
/// - **No silent pass on `DiagnosticOnly`, `Unknown`, uncertified body meshes,
///   exact interior/edge/slab piercing, or flipped/collapsed solved faces**.
/// - **Geometric clearance only**: never claims physical pressure or comfort.
pub fn solve_bilateral_static(req: &BilateralStaticRequest<'_>) -> BilateralStaticReport {
    let local_thickness_m = req.offsets.inner_m + req.offsets.outer_m;

    if let Err(err) = validate_request(req) {
        return BilateralStaticReport {
            positions: req.sock.vertices.clone(),
            sock_to_skin: ContactChannelReport::default(),
            sock_to_obstacle: ContactChannelReport::default(),
            bare_skin_to_obstacle: ContactChannelReport::default(),
            local_thickness_m,
            max_displacement_m: 0.0,
            material_budget: MaterialBudget {
                reference_area_m2: 0.0,
                solved_area_m2: 0.0,
                area_margin_ratio: f64::NAN,
                flipped_faces: 0,
            },
            residual_m: f64::INFINITY,
            iterations: 0,
            feasibility: Feasibility::Infeasible {
                reason: err.clone(),
            },
            diagnostics: vec![err],
        };
    }

    let tol = req.settings.tolerance_m;
    let body_certified = match req.body {
        BodyObstacle::Plane(_) => true,
        BodyObstacle::Mesh {
            vertices,
            triangles,
        } => certify_body_mesh(vertices, triangles),
    };

    // 1. Refuse uncertified body meshes fail-closed.
    if !body_certified {
        return make_infeasible_report(
            req,
            false,
            "body mesh failed closed outward non-self-intersecting shell certification".into(),
            0,
            f64::INFINITY,
            Vec::new(),
        );
    }

    // 2. Empty collider set: exact byte-for-byte parity with baseline input.
    if req.colliders.is_empty() {
        let positions = req.sock.vertices.clone();
        let normals = effective_normals(req.sock, &positions);
        let sock_to_skin = evaluate_sock_to_skin(
            req.sock,
            &positions,
            &normals,
            req.body,
            true,
            req.offsets,
            tol,
        );
        let material_budget =
            compute_material_budget(&req.sock.vertices, &positions, &req.sock.triangles);
        let (feasibility, residual_m, msg) = if sock_to_skin.unknown_fraction > 0.0
            || sock_to_skin.penetration_area_m2 > 0.0
            || sock_to_skin.interior_piercing_count > 0
            || material_budget.flipped_faces > 0
            || !valid_thickness_mapping(req.sock, &positions, &normals, req.offsets)
        {
            let reason = format!(
                "no external colliders active; baseline preserved unchanged but sock-to-skin baseline is not clear (unknown={:.1}%, pen_area={:.6e} m2, interior_piercing={}, flipped={})",
                sock_to_skin.unknown_fraction * 100.0,
                sock_to_skin.penetration_area_m2,
                sock_to_skin.interior_piercing_count,
                material_budget.flipped_faces
            );
            (
                Feasibility::Infeasible {
                    reason: reason.clone(),
                },
                f64::INFINITY,
                reason,
            )
        } else {
            (
                Feasibility::Feasible,
                0.0,
                "no external colliders active; baseline preserved exactly".to_string(),
            )
        };
        return BilateralStaticReport {
            positions,
            sock_to_skin,
            sock_to_obstacle: ContactChannelReport::default(),
            bare_skin_to_obstacle: ContactChannelReport::default(),
            local_thickness_m,
            max_displacement_m: 0.0,
            material_budget,
            residual_m,
            iterations: 0,
            feasibility,
            diagnostics: vec![msg],
        };
    }

    // 3. Refuse DiagnosticOnly colliders explicitly (never silently pass).
    let diagnostic_only: Vec<&str> = req
        .colliders
        .colliders
        .iter()
        .filter(|c| c.capability == ColliderCapability::DiagnosticOnly)
        .map(|c| c.collider_id.as_str())
        .collect();
    if !diagnostic_only.is_empty() {
        let reason = format!(
            "active collider(s) are DiagnosticOnly and cannot certify feasibility: {}",
            diagnostic_only.join(", ")
        );
        return make_infeasible_report(req, true, reason, 0, f64::INFINITY, Vec::new());
    }

    // 4. Iterative bilateral projection keeping pinned vertices fixed and
    //    enforcing hard inner_m (to body) and outer_m (to external obstacle).
    let mut positions = req.sock.vertices.clone();
    let relax = req.settings.relaxation;
    let mut iterations = 0usize;
    let mut residual_m = 0.0_f64;

    for iter in 0..req.settings.max_iterations {
        iterations = iter + 1;
        let normals = effective_normals(req.sock, &positions);

        for i in 0..positions.len() {
            if req.sock.pinned[i] {
                continue;
            }
            let n = normals[i];

            let inner = sub3(positions[i], scale3(n, req.offsets.inner_m));
            let bq = query_body(req.body, true, inner);
            if bq.sign == SignedStatus::Inside
                && bq.signed_dist_m.is_finite()
                && bq.signed_dist_m < 0.0
                && let Some(dir) = bq.push_normal
            {
                let push = -bq.signed_dist_m * relax;
                positions[i] = add3(positions[i], scale3(dir, push));
            }

            for collider in &req.colliders.colliders {
                let outer = add3(positions[i], scale3(n, req.offsets.outer_m));
                let ev = eval_collider_point(collider, outer);
                if ev.sign == SignedStatus::Inside
                    && ev.clearance_m.is_finite()
                    && ev.clearance_m < 0.0
                    && let Some(dir) = ev.push_normal_world
                {
                    let push = -ev.clearance_m * relax;
                    positions[i] = add3(positions[i], scale3(dir, push));
                }
            }
        }

        if positions.iter().any(|&p| !in_numeric_domain(p)) {
            return make_infeasible_report(
                req,
                true,
                "projection produced a vertex outside the numeric domain (±100 m)".into(),
                iterations,
                f64::INFINITY,
                Vec::new(),
            );
        }

        // Measure post-iteration bilateral residual across all vertices.
        let normals_after = effective_normals(req.sock, &positions);
        residual_m = 0.0;
        for i in 0..positions.len() {
            let n = normals_after[i];
            let inner = sub3(positions[i], scale3(n, req.offsets.inner_m));
            let bq = query_body(req.body, true, inner);
            if bq.sign == SignedStatus::Inside && bq.signed_dist_m < 0.0 {
                residual_m = residual_m.max(-bq.signed_dist_m);
            }
            let outer = add3(positions[i], scale3(n, req.offsets.outer_m));
            for collider in &req.colliders.colliders {
                let ev = eval_collider_point(collider, outer);
                if ev.sign == SignedStatus::Inside && ev.clearance_m < 0.0 {
                    residual_m = residual_m.max(-ev.clearance_m);
                }
            }
        }

        if residual_m <= tol {
            break;
        }
    }

    let normals = effective_normals(req.sock, &positions);
    let sock_to_skin = evaluate_sock_to_skin(
        req.sock,
        &positions,
        &normals,
        req.body,
        true,
        req.offsets,
        tol,
    );
    let (sock_to_obstacle, unknown_notes) = evaluate_sock_to_obstacle(
        req.sock,
        &positions,
        &normals,
        req.colliders,
        req.offsets.inner_m,
        req.offsets.outer_m,
        tol,
    );
    let bare_skin_to_obstacle = evaluate_bare_skin_to_obstacle(req.body, &positions, req.colliders);
    let diagnostics = unknown_notes;

    // 5. Explicit fail-closed feasibility classification — never hide violations,
    //    Unknown coverage, piercing, or flipped/collapsed faces.
    if sock_to_obstacle.unknown_fraction > 0.0 || sock_to_skin.unknown_fraction > 0.0 {
        let reason = format!(
            "active contact evaluation contains SignedStatus::Unknown coverage (sock_to_obstacle={:.1}%, sock_to_skin={:.1}%)",
            sock_to_obstacle.unknown_fraction * 100.0,
            sock_to_skin.unknown_fraction * 100.0
        );
        return make_infeasible_report(req, true, reason, iterations, residual_m, diagnostics);
    }

    if residual_m > tol || !residual_m.is_finite() {
        let reason = format!(
            "bilateral clearance infeasible: residual {:.6e} m exceeds tolerance {:.6e} m (hard thickness {:.6e} m preserved without thinning fabric or shrinking body)",
            residual_m, tol, local_thickness_m
        );
        return make_infeasible_report(req, true, reason, iterations, residual_m, diagnostics);
    }

    if sock_to_obstacle.interior_piercing_count > 0 || sock_to_skin.interior_piercing_count > 0 {
        let reason = format!(
            "exact face/edge/slab piercing detected (sock_to_obstacle={}, sock_to_skin={})",
            sock_to_obstacle.interior_piercing_count, sock_to_skin.interior_piercing_count
        );
        return make_infeasible_report(req, true, reason, iterations, residual_m, diagnostics);
    }

    if sock_to_obstacle.penetration_area_m2 > 0.0 || sock_to_skin.penetration_area_m2 > 0.0 {
        let reason = format!(
            "residual penetration area detected (sock_to_obstacle={:.6e} m2, sock_to_skin={:.6e} m2)",
            sock_to_obstacle.penetration_area_m2, sock_to_skin.penetration_area_m2
        );
        return make_infeasible_report(req, true, reason, iterations, residual_m, diagnostics);
    }

    let material_budget =
        compute_material_budget(&req.sock.vertices, &positions, &req.sock.triangles);
    if material_budget.flipped_faces > 0 {
        let reason = format!(
            "solved mesh contains {} flipped or collapsed face(s); refusing Feasible",
            material_budget.flipped_faces
        );
        return make_infeasible_report(req, true, reason, iterations, residual_m, diagnostics);
    }

    if !valid_thickness_mapping(req.sock, &positions, &normals, req.offsets) {
        return make_infeasible_report(
            req,
            true,
            "solved mesh has a tangential, cancelling or degenerate thickness mapping".into(),
            iterations,
            residual_m,
            diagnostics,
        );
    }

    let max_displacement_m = max_vertex_displacement(&req.sock.vertices, &positions);

    BilateralStaticReport {
        positions,
        sock_to_skin,
        sock_to_obstacle,
        bare_skin_to_obstacle,
        local_thickness_m,
        max_displacement_m,
        material_budget,
        residual_m,
        iterations,
        feasibility: Feasibility::Feasible,
        diagnostics,
    }
}
