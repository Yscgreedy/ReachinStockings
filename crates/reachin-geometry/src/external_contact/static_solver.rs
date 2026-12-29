//! Bilateral static feasible solver for sock, body, and external obstacles (#244).
//!
//! Coordinates are right-handed Y-up meters.
//!
//! **Semantic & provenance note:** fixtures and synthetic liners used with this
//! solver are nominal/synthetic geometry. All reported distances (`min_distance_m`)
//! and penetration areas (`penetration_area_m2`) are purely geometric clearance
//! metrics — they do **NOT** claim physical shoe pressure, comfort, or measured
//! textile calibration.

mod queries;

use std::collections::BTreeSet;

use reachin_core::external_contact::{
    ColliderCapability, ExternalColliderSet, SignedStatus, ValidatedColliderSet,
    validate_collider_set,
};
use reachin_core::thickness::{Session, ThicknessProfile};
use serde::{Deserialize, Serialize};

use crate::envelope::{Offsets, Policy};

use self::queries::{
    add3, bary_interp3, closest_mesh_point, compute_vertex_normals, dist3, dot3,
    eval_collider_point, is_finite3, normalize3, scale3, sub3, triangle_area,
    triangle_interior_barycentrics, triangle_normal_raw, triangle_pierces_collider_surface,
    triangle_pierces_mesh,
};

/// Default maximum projection iterations for `solve_bilateral_static`.
pub const DEFAULT_MAX_ITERATIONS: usize = 64;

/// Default convergence tolerance in meters (`1 um`).
pub const DEFAULT_TOLERANCE_M: f64 = 1e-6;

/// Default barycentric subdivision steps for face/mid-edge interior checks.
pub const DEFAULT_FACE_SAMPLE_STEPS: usize = 4;

/// Analytic half-space plane where `dot(p - origin, normal) >= 0` is outside the body.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalyticPlane {
    pub origin: [f64; 3],
    /// Outward unit normal pointing into the allowed (outside-body) half-space.
    pub normal: [f64; 3],
}

/// Body surface representation supporting both analytic planes and triangle meshes.
#[derive(Clone, Debug, PartialEq)]
pub enum BodyObstacle {
    Plane(AnalyticPlane),
    Mesh {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
    },
}

/// Sock reference mesh for bilateral static solving.
#[derive(Clone, Debug, PartialEq)]
pub struct SockMesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Optional per-vertex outward unit normals. Computed area-weighted when `None`.
    pub normals: Option<Vec<[f64; 3]>>,
    /// Mask of pinned boundary vertices that must remain fixed.
    pub pinned: Vec<bool>,
}

/// Solver configuration parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolverSettings {
    pub max_iterations: usize,
    pub tolerance_m: f64,
    /// Barycentric subdivision resolution (`>= 2`) for face/edge interior checks.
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
    pub penetration_area_m2: f64,
    pub unknown_fraction: f64,
    pub sign_counts: SignCounts,
    pub provenance_triangles: Vec<u32>,
    /// Count of triangles where interior/mid-edge piercing was detected.
    pub interior_piercing_count: usize,
}

/// Material area and orientation budget comparing solved vs reference sock mesh.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialBudget {
    pub reference_area_m2: f64,
    pub solved_area_m2: f64,
    pub area_margin_ratio: f64,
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
    push_normal: [f64; 3],
    source_triangle: Option<u32>,
}

fn query_body(body: &BodyObstacle, point_m: [f64; 3]) -> BodyQuery {
    match body {
        BodyObstacle::Plane(plane) => {
            let n = normalize3(plane.normal).unwrap_or([0.0, 1.0, 0.0]);
            let d = dot3(sub3(point_m, plane.origin), n);
            let sign = if d.abs() <= 1e-12 {
                SignedStatus::OnSurface
            } else if d > 0.0 {
                SignedStatus::Outside
            } else {
                SignedStatus::Inside
            };
            BodyQuery {
                signed_dist_m: d,
                sign,
                push_normal: n,
                source_triangle: None,
            }
        }
        BodyObstacle::Mesh {
            vertices,
            triangles,
        } => {
            let res = closest_mesh_point(point_m, vertices, triangles);
            let d = dot3(sub3(point_m, res.closest), res.pseudo_normal);
            let sign = if d.abs() <= 1e-12 {
                SignedStatus::OnSurface
            } else if d > 0.0 {
                SignedStatus::Outside
            } else {
                SignedStatus::Inside
            };
            BodyQuery {
                signed_dist_m: d,
                sign,
                push_normal: res.pseudo_normal,
                source_triangle: Some(res.tri_idx as u32),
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
            .map(|&n| normalize3(n).unwrap_or([0.0, 1.0, 0.0]))
            .collect();
    }
    compute_vertex_normals(positions, &sock.triangles)
}

fn validate_request(req: &BilateralStaticRequest<'_>) -> Result<(), String> {
    if req.sock.vertices.is_empty() || req.sock.triangles.is_empty() {
        return Err("sock mesh must contain at least one vertex and one triangle".into());
    }
    if req.sock.pinned.len() != req.sock.vertices.len() {
        return Err("sock pinned mask length must match vertex count".into());
    }
    if req.sock.vertices.iter().any(|&v| !is_finite3(v)) {
        return Err("sock mesh contains non-finite vertex coordinate".into());
    }
    if let Some(ref normals) = req.sock.normals
        && normals.len() != req.sock.vertices.len()
    {
        return Err("sock normals length must match vertex count".into());
    }
    let nv = req.sock.vertices.len();
    for (ti, &[a, b, c]) in req.sock.triangles.iter().enumerate() {
        if a as usize >= nv || b as usize >= nv || c as usize >= nv {
            return Err(format!("sock triangle {ti} references out-of-bounds vertex"));
        }
    }
    match req.body {
        BodyObstacle::Plane(p) => {
            if !is_finite3(p.origin) || normalize3(p.normal).is_none() {
                return Err("invalid body analytic plane".into());
            }
        }
        BodyObstacle::Mesh {
            vertices,
            triangles,
        } => {
            if vertices.is_empty() || triangles.is_empty() {
                return Err("body mesh must contain at least one vertex and one triangle".into());
            }
        }
    }
    if !req.settings.tolerance_m.is_finite() || req.settings.tolerance_m <= 0.0 {
        return Err("solver tolerance_m must be finite and > 0".into());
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
        ref_area += triangle_area(ra, rb, rc);
        solved_area += triangle_area(sa, sb, sc);
        let rn = triangle_normal_raw(ra, rb, rc);
        let sn = triangle_normal_raw(sa, sb, sc);
        if let (Some(ru), Some(su)) = (normalize3(rn), normalize3(sn))
            && dot3(ru, su) <= 0.0
        {
            flipped += 1;
        }
    }
    let ratio = if ref_area > 0.0 {
        (solved_area - ref_area) / ref_area
    } else {
        0.0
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

fn evaluate_sock_to_skin(
    sock: &SockMesh,
    positions: &[[f64; 3]],
    normals: &[[f64; 3]],
    body: &BodyObstacle,
    inner_m: f64,
    barys: &[[f64; 3]],
) -> ContactChannelReport {
    let inner_pts: Vec<[f64; 3]> = positions
        .iter()
        .zip(normals)
        .map(|(&p, &n)| sub3(p, scale3(n, inner_m)))
        .collect();

    let mut report = ContactChannelReport::default();
    let mut min_dist = f64::INFINITY;
    let mut provenance = BTreeSet::new();

    for &pt in &inner_pts {
        let q = query_body(body, pt);
        report.sign_counts.record(q.sign);
        if q.signed_dist_m.is_finite() && q.signed_dist_m < min_dist {
            min_dist = q.signed_dist_m;
        }
        if let Some(ti) = q.source_triangle
            && q.sign != SignedStatus::Outside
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
        let mut pierced = false;
        let mut interior_pierced = false;

        let vert_inside = tri.iter().any(|&p| query_body(body, p).sign == SignedStatus::Inside);
        if vert_inside {
            pierced = true;
        }

        if let BodyObstacle::Mesh {
            vertices,
            triangles,
        } = body
        {
            if let Some(obs_ti) = triangle_pierces_mesh(tri, vertices, triangles) {
                pierced = true;
                if !vert_inside {
                    interior_pierced = true;
                }
                provenance.insert(obs_ti);
            }
            for &bary in barys {
                let sp = bary_interp3(tri, bary);
                let q = query_body(body, sp);
                if q.sign == SignedStatus::Inside {
                    pierced = true;
                    if !vert_inside {
                        interior_pierced = true;
                    }
                    if q.signed_dist_m < min_dist {
                        min_dist = q.signed_dist_m;
                    }
                    if let Some(ti) = q.source_triangle {
                        provenance.insert(ti);
                    }
                    break;
                }
            }
        }

        if pierced {
            report.penetration_area_m2 += triangle_area(tri[0], tri[1], tri[2]);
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
    outer_m: f64,
    barys: &[[f64; 3]],
) -> (ContactChannelReport, Vec<String>) {
    if colliders.is_empty() {
        return (ContactChannelReport::default(), Vec::new());
    }

    let outer_pts: Vec<[f64; 3]> = positions
        .iter()
        .zip(normals)
        .map(|(&p, &n)| add3(p, scale3(n, outer_m)))
        .collect();

    let mut report = ContactChannelReport::default();
    let mut min_dist = f64::INFINITY;
    let mut provenance = BTreeSet::new();
    let mut unknown_colliders = BTreeSet::new();

    for &pt in &outer_pts {
        for collider in &colliders.colliders {
            let ev = eval_collider_point(collider, pt);
            report.sign_counts.record(ev.sign);
            if ev.sign == SignedStatus::Unknown {
                unknown_colliders.insert(collider.collider_id.clone());
            } else if ev.distance_m.is_finite() && ev.distance_m < min_dist {
                min_dist = ev.distance_m;
            }
            if let Some(ti) = ev.source_triangle
                && ev.sign != SignedStatus::Unknown
            {
                provenance.insert(ti);
            }
        }
    }

    for &[a, b, c] in &sock.triangles {
        let tri = [
            outer_pts[a as usize],
            outer_pts[b as usize],
            outer_pts[c as usize],
        ];
        let mut tri_pierced = false;
        let mut tri_interior_pierced = false;

        for collider in &colliders.colliders {
            let vert_inside = tri
                .iter()
                .any(|&p| eval_collider_point(collider, p).sign == SignedStatus::Inside);
            if vert_inside {
                tri_pierced = true;
            }

            // Exact edge-vs-triangle / box-edge piercing check.
            if let Some(maybe_ti) = triangle_pierces_collider_surface(collider, tri) {
                tri_pierced = true;
                if !vert_inside {
                    tri_interior_pierced = true;
                }
                if let Some(ti) = maybe_ti {
                    provenance.insert(ti);
                }
                // Record a penetrating min_distance bound if vertices all looked clear.
                if min_dist > 0.0 {
                    min_dist = 0.0;
                }
            }

            // Barycentric interior & mid-edge sampling check.
            for &bary in barys {
                let sp = bary_interp3(tri, bary);
                let ev = eval_collider_point(collider, sp);
                if ev.sign == SignedStatus::Inside {
                    tri_pierced = true;
                    if !vert_inside {
                        tri_interior_pierced = true;
                    }
                    if ev.distance_m.is_finite() && ev.distance_m < min_dist {
                        min_dist = ev.distance_m;
                    }
                    if let Some(ti) = ev.source_triangle {
                        provenance.insert(ti);
                    }
                    break;
                }
            }
        }

        if tri_pierced {
            report.penetration_area_m2 += triangle_area(tri[0], tri[1], tri[2]);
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
                && ev.distance_m.is_finite()
                && ev.distance_m < min_dist
            {
                min_dist = ev.distance_m;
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

fn fallback_positions<'a>(
    req: &'a BilateralStaticRequest<'a>,
) -> (Vec<[f64; 3]>, bool) {
    if let Some(last) = req.last_feasible_positions
        && last.len() == req.sock.vertices.len()
        && last.iter().all(|&p| is_finite3(p))
    {
        return (last.to_vec(), true);
    }
    (req.sock.vertices.clone(), false)
}

fn make_infeasible_report(
    req: &BilateralStaticRequest<'_>,
    reason: String,
    iterations: usize,
    residual_m: f64,
    mut diagnostics: Vec<String>,
) -> BilateralStaticReport {
    let (positions, preserved) = fallback_positions(req);
    let normals = effective_normals(req.sock, &positions);
    let barys = triangle_interior_barycentrics(req.settings.face_sample_steps);
    let sock_to_skin = evaluate_sock_to_skin(
        req.sock,
        &positions,
        &normals,
        req.body,
        req.offsets.inner_m,
        &barys,
    );
    let (sock_to_obstacle, unknown_notes) = evaluate_sock_to_obstacle(
        req.sock,
        &positions,
        &normals,
        req.colliders,
        req.offsets.outer_m,
        &barys,
    );
    let bare_skin_to_obstacle =
        evaluate_bare_skin_to_obstacle(req.body, &positions, req.colliders);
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
/// - **No silent pass on `DiagnosticOnly` or `Unknown` coverage**.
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
            material_budget: compute_material_budget(
                &req.sock.vertices,
                &req.sock.vertices,
                &req.sock.triangles,
            ),
            residual_m: f64::INFINITY,
            iterations: 0,
            feasibility: Feasibility::Infeasible {
                reason: err.clone(),
            },
            diagnostics: vec![err],
        };
    }

    let barys = triangle_interior_barycentrics(req.settings.face_sample_steps);

    // 1. Empty collider set: exact byte-for-byte parity with baseline input.
    if req.colliders.is_empty() {
        let positions = req.sock.vertices.clone();
        let normals = effective_normals(req.sock, &positions);
        let sock_to_skin = evaluate_sock_to_skin(
            req.sock,
            &positions,
            &normals,
            req.body,
            req.offsets.inner_m,
            &barys,
        );
        let material_budget =
            compute_material_budget(&req.sock.vertices, &positions, &req.sock.triangles);
        return BilateralStaticReport {
            positions,
            sock_to_skin,
            sock_to_obstacle: ContactChannelReport::default(),
            bare_skin_to_obstacle: ContactChannelReport::default(),
            local_thickness_m,
            max_displacement_m: 0.0,
            material_budget,
            residual_m: 0.0,
            iterations: 0,
            feasibility: Feasibility::Feasible,
            diagnostics: vec!["no external colliders active; baseline preserved exactly".into()],
        };
    }

    // 2. Refuse DiagnosticOnly colliders explicitly (never silently pass).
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
        return make_infeasible_report(req, reason, 0, f64::INFINITY, Vec::new());
    }

    // 3. Iterative bilateral projection keeping pinned vertices fixed and
    //    enforcing hard inner_m (to body) and outer_m (to external obstacle).
    let mut positions = req.sock.vertices.clone();
    let tol = req.settings.tolerance_m;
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

            // Body inner-surface projection.
            let inner = sub3(positions[i], scale3(n, req.offsets.inner_m));
            let bq = query_body(req.body, inner);
            if bq.signed_dist_m < 0.0 {
                let push = -bq.signed_dist_m * relax;
                positions[i] = add3(positions[i], scale3(bq.push_normal, push));
            }

            // External obstacle outer-surface projection.
            for collider in &req.colliders.colliders {
                let outer = add3(positions[i], scale3(n, req.offsets.outer_m));
                let ev = eval_collider_point(collider, outer);
                if ev.sign == SignedStatus::Inside
                    && let Some(dir) = ev.push_normal_world
                {
                    let push = -ev.distance_m * relax;
                    positions[i] = add3(positions[i], scale3(dir, push));
                }
            }
        }

        // Measure post-iteration bilateral residual across all vertices.
        let normals_after = effective_normals(req.sock, &positions);
        residual_m = 0.0;
        for i in 0..positions.len() {
            let n = normals_after[i];
            let inner = sub3(positions[i], scale3(n, req.offsets.inner_m));
            let bq = query_body(req.body, inner);
            if bq.signed_dist_m < 0.0 {
                residual_m = residual_m.max(-bq.signed_dist_m);
            }
            let outer = add3(positions[i], scale3(n, req.offsets.outer_m));
            for collider in &req.colliders.colliders {
                let ev = eval_collider_point(collider, outer);
                if ev.sign == SignedStatus::Inside {
                    residual_m = residual_m.max(-ev.distance_m);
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
        req.offsets.inner_m,
        &barys,
    );
    let (sock_to_obstacle, unknown_notes) = evaluate_sock_to_obstacle(
        req.sock,
        &positions,
        &normals,
        req.colliders,
        req.offsets.outer_m,
        &barys,
    );
    let bare_skin_to_obstacle =
        evaluate_bare_skin_to_obstacle(req.body, &positions, req.colliders);
    let mut diagnostics = unknown_notes;

    // 4. Explicit feasibility classification — never hide violations or Unknowns.
    if sock_to_obstacle.unknown_fraction > 0.0 {
        let reason = format!(
            "active contact evaluation contains {:.1}% SignedStatus::Unknown coverage",
            sock_to_obstacle.unknown_fraction * 100.0
        );
        return make_infeasible_report(req, reason, iterations, residual_m, diagnostics);
    }

    if residual_m > tol {
        let reason = format!(
            "bilateral clearance infeasible: residual {:.6e} m exceeds tolerance {:.6e} m (hard thickness {:.6e} m preserved without thinning fabric or shrinking body)",
            residual_m, tol, local_thickness_m
        );
        return make_infeasible_report(req, reason, iterations, residual_m, diagnostics);
    }

    if sock_to_obstacle.interior_piercing_count > 0 || sock_to_skin.interior_piercing_count > 0 {
        let reason = format!(
            "face/mid-edge piercing detected (sock_to_obstacle={}, sock_to_skin={})",
            sock_to_obstacle.interior_piercing_count, sock_to_skin.interior_piercing_count
        );
        return make_infeasible_report(req, reason, iterations, residual_m, diagnostics);
    }

    if sock_to_obstacle.penetration_area_m2 > 0.0 || sock_to_skin.penetration_area_m2 > 0.0 {
        let reason = format!(
            "residual penetration area detected (sock_to_obstacle={:.6e} m2, sock_to_skin={:.6e} m2)",
            sock_to_obstacle.penetration_area_m2, sock_to_skin.penetration_area_m2
        );
        return make_infeasible_report(req, reason, iterations, residual_m, diagnostics);
    }

    let material_budget =
        compute_material_budget(&req.sock.vertices, &positions, &req.sock.triangles);
    if material_budget.flipped_faces > 0 {
        diagnostics.push(format!(
            "warning: {} flipped face(s) after projection",
            material_budget.flipped_faces
        ));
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
