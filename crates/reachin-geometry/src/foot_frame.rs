//! Experimental neutral-mesh foot shape diagnostics. Nothing in the mesher
//! consumes these observations, and a measured shoulder is not a toe joint.
use std::collections::{BTreeMap, BTreeSet};

type Vec3 = [f64; 3];
type Edge = (u32, u32);

const MAX_VERTICES: usize = 250_000;
const MAX_TRIANGLES: usize = 500_000;
const MAX_SECTION_EDGES: usize = 1024;
const PROFILE_COUNT: usize = 19;
const DISTAL_COUNT: usize = 49;

/// A caller-supplied neutral body reference in the same metre space as the
/// mesh. The origin lies on the sagittal plane; its height is immaterial.
/// Supplying this reference explicitly avoids guessing which symmetric leg
/// is anatomically left or treating world axes as anatomy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NeutralBodyFrame {
    pub sagittal_origin_m: Vec3,
    pub up: Vec3,
    pub toward_left: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootSide {
    Left,
    Right,
}

impl FootSide {
    fn sign(self) -> f64 {
        match self {
            Self::Left => 1.0,
            Self::Right => -1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticInputError {
    InvalidFrame,
    InvalidMesh,
    ResourceLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootFallback {
    MissingSide,
    InsufficientSupport,
    AmbiguousAxis,
    InsufficientForwardProtrusion,
    AmbiguousMedialDirection,
    NoClosedForefootSection,
    UnsupportedDistalTransition,
    UnresolvedDistalPeaks,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalFootFrame {
    /// Centroid of the proximal band, not the anatomical ankle joint.
    pub ankle_band_center_m: Vec3,
    pub forward: Vec3,
    pub lateral: Vec3,
    pub medial: Vec3,
    pub up: Vec3,
    /// Centroids of section-end/plantar bands, not inferred bone landmarks.
    pub heel_band_center_m: Vec3,
    pub plantar_band_center_m: Vec3,
    /// Axial min/max measured from ankle_band_center_m along forward.
    pub heel_s_m: f64,
    pub toe_s_m: f64,
    pub axis_variance_ratio: f64,
    pub low_vertex_count: usize,
    pub ankle_vertex_count: usize,
}

impl LocalFootFrame {
    pub fn local_coordinates_m(&self, position_m: Vec3) -> Vec3 {
        let d = sub(position_m, self.ankle_band_center_m);
        [dot(d, self.lateral), dot(d, self.up), dot(d, self.forward)]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CutLoop {
    pub s_m: f64,
    /// Non-repeating cycle; close from the last point to the first.
    pub ring_m: Vec<Vec3>,
    pub width_m: f64,
    pub height_m: f64,
    pub area_m2: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForefootTransition {
    /// Measurement bracket from the last supported single section to
    /// the width shoulder or sustained split. Not an anatomical joint.
    pub s_interval_m: [f64; 2],
    /// Body-only section, not an authorization to clip/bind a garment.
    pub candidate_section: CutLoop,
    pub width_drop_fraction: f64,
    pub evidence: TransitionEvidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionEvidence {
    WidthShoulder,
    ClosedSectionSplit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DistalPeak {
    pub surface_witness_m: Vec3,
    /// Longitudinal prominence relative to measured foot length.
    pub prominence_fraction: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FootObservation {
    pub side: FootSide,
    pub frame: Option<LocalFootFrame>,
    pub forefoot_section: Option<CutLoop>,
    pub transition_candidate: Option<ForefootTransition>,
    pub distal_peak_candidates: Vec<DistalPeak>,
    /// Heuristic evidence score 0..1, not a probability or calibration.
    /// Zero when any fallback is active, even if partial evidence is useful.
    pub confidence: f64,
    pub fallback: Option<FootFallback>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeetObservation {
    pub left: FootObservation,
    pub right: FootObservation,
}

/// Observe a triangulated, neutral full lower-body mesh. Input is never
/// modified. Ambiguous or sparse observations do not suggest new behaviour
/// for either the existing closed-toe or open-toe path.
pub fn diagnose_neutral_feet(
    positions_m: &[Vec3],
    triangles: &[[u32; 3]],
    frame: NeutralBodyFrame,
) -> Result<FeetObservation, DiagnosticInputError> {
    if positions_m.len() > MAX_VERTICES || triangles.len() > MAX_TRIANGLES {
        return Err(DiagnosticInputError::ResourceLimit);
    }
    if positions_m.is_empty()
        || triangles.is_empty()
        || positions_m.iter().any(|&p| !finite(p))
        || triangles
            .iter()
            .flatten()
            .any(|&i| i as usize >= positions_m.len())
    {
        return Err(DiagnosticInputError::InvalidMesh);
    }
    let up = normalized(frame.up).ok_or(DiagnosticInputError::InvalidFrame)?;
    let left0 = normalized(frame.toward_left).ok_or(DiagnosticInputError::InvalidFrame)?;
    if !finite(frame.sagittal_origin_m) || dot(up, left0).abs() > 0.10 {
        return Err(DiagnosticInputError::InvalidFrame);
    }
    let left = normalized(sub(left0, mul(up, dot(up, left0))))
        .ok_or(DiagnosticInputError::InvalidFrame)?;
    let forward_reference = cross(left, up);
    // Measure only referenced vertices: an unused OBJ point must not change
    // either side's height gate or silently create a distal landmark.
    let mut used = vec![false; positions_m.len()];
    for &i in triangles.iter().flatten() {
        used[i as usize] = true;
    }
    let local = positions_m
        .iter()
        .map(|&p| {
            let d = sub(p, frame.sagittal_origin_m);
            [dot(d, left), dot(d, up), dot(d, forward_reference)]
        })
        .collect::<Vec<_>>();
    if local
        .iter()
        .zip(&used)
        .any(|(&p, &yes)| yes && (!finite(p) || p.iter().any(|v| v.abs() > 100.0)))
    {
        return Err(DiagnosticInputError::InvalidMesh);
    }
    let (floor, ceiling) = span(
        local
            .iter()
            .zip(&used)
            .filter_map(|(p, &yes)| yes.then_some(p[1])),
    );
    let height = ceiling - floor;
    if !(0.05..=5.0).contains(&height) {
        return Err(DiagnosticInputError::InvalidMesh);
    }
    let body = Body {
        points: &local,
        used: &used,
        triangles,
        world_origin: frame.sagittal_origin_m,
        left,
        up,
        forward_reference,
        floor,
        height,
    };
    Ok(FeetObservation {
        left: inspect_side(&body, FootSide::Left),
        right: inspect_side(&body, FootSide::Right),
    })
}

struct Body<'a> {
    points: &'a [Vec3],
    used: &'a [bool],
    triangles: &'a [[u32; 3]],
    world_origin: Vec3,
    left: Vec3,
    up: Vec3,
    forward_reference: Vec3,
    floor: f64,
    height: f64,
}

impl Body<'_> {
    fn world_point(&self, p: Vec3) -> Vec3 {
        add(self.world_origin, self.world_vector(p))
    }

    fn world_vector(&self, p: Vec3) -> Vec3 {
        add(
            add(mul(self.left, p[0]), mul(self.up, p[1])),
            mul(self.forward_reference, p[2]),
        )
    }
}

fn inspect_side(body: &Body<'_>, side: FootSide) -> FootObservation {
    let mut result = FootObservation {
        side,
        frame: None,
        forefoot_section: None,
        transition_candidate: None,
        distal_peak_candidates: Vec::new(),
        confidence: 0.0,
        fallback: Some(FootFallback::MissingSide),
    };
    let low_limit = body.floor + 0.09 * body.height;
    let ankle_limit = body.floor + 0.16 * body.height;
    let ankle_start = body.floor + 0.085 * body.height;
    let same_side = |p: Vec3| side.sign() * p[0] > 0.003 * body.height;
    let low: Vec<_> = body
        .points
        .iter()
        .zip(body.used)
        .filter_map(|(&p, &yes)| (yes && same_side(p) && p[1] < low_limit).then_some(p))
        .collect();
    if low.is_empty() {
        return result;
    }
    let ankle: Vec<_> = body
        .points
        .iter()
        .zip(body.used)
        .filter_map(|(&p, &yes)| {
            (yes && same_side(p) && p[1] >= ankle_start && p[1] < ankle_limit).then_some(p)
        })
        .collect();
    result.fallback = Some(FootFallback::InsufficientSupport);
    if low.len() < 60 || ankle.len() < 12 {
        return result;
    }
    let ankle_center = center(ankle.iter().copied()).expect("checked support");
    let foot_faces: Vec<_> = body
        .triangles
        .iter()
        .copied()
        .filter(|tri| {
            let p = tri.map(|i| body.points[i as usize]);
            p.iter().copied().all(same_side) && p.iter().any(|v| v[1] < low_limit)
        })
        .collect();
    if foot_faces.len() < 40 {
        return result;
    }

    // Integrate projected triangle areas rather than letting heavily
    // tessellated toes dominate a vertex-weighted PCA. Clip the top of
    // the foot band first to avoid importing the proximal shin direction.
    let mut m = Moments2::default();
    for tri in &foot_faces {
        let p = tri.map(|i| body.points[i as usize]);
        m.add_clipped(p, ankle_center, low_limit);
    }
    result.fallback = Some(FootFallback::AmbiguousAxis);
    let Some((mut forward, axis_ratio)) = m.axis(body.height) else {
        return result;
    };
    let (mut heel_s, mut toe_s) = span(low.iter().map(|&p| dot(sub(p, ankle_center), forward)));
    if -heel_s > toe_s {
        forward = mul(forward, -1.0);
        (heel_s, toe_s) = (-toe_s, -heel_s);
    }
    let length = toe_s - heel_s;
    result.fallback = Some(FootFallback::InsufficientForwardProtrusion);
    if length < 0.105 * body.height
        || length > 0.45 * body.height
        || toe_s / length < 0.63
        || -heel_s / length < 0.06
    {
        return result;
    }
    let foot_toe_fraction = toe_s / length;
    let mut lateral = cross([0.0, 1.0, 0.0], forward);
    result.fallback = Some(FootFallback::AmbiguousMedialDirection);
    if lateral[0].abs() < 0.15 {
        return result;
    }
    lateral = mul(lateral, (side.sign() * lateral[0]).signum());
    let foot = FootProjection {
        points: body.points,
        faces: &foot_faces,
        ankle: ankle_center,
        forward,
        lateral,
        low_limit,
        heel_s,
        length,
    };
    let (plantar_y, _) = span(low.iter().map(|p| p[1]));
    let heel = center(
        low.iter()
            .copied()
            .filter(|&p| foot.s(p) <= heel_s + 0.12 * length),
    )
    .expect("min supported");
    let plantar = center(
        low.iter()
            .copied()
            .filter(|p| p[1] <= plantar_y + 0.023 * length),
    )
    .expect("min supported");
    result.frame = Some(LocalFootFrame {
        ankle_band_center_m: body.world_point(ankle_center),
        forward: body.world_vector(forward),
        lateral: body.world_vector(lateral),
        medial: body.world_vector(mul(lateral, -1.0)),
        up: body.up,
        heel_band_center_m: body.world_point(heel),
        plantar_band_center_m: body.world_point(plantar),
        heel_s_m: heel_s,
        toe_s_m: toe_s,
        axis_variance_ratio: axis_ratio,
        low_vertex_count: low.len(),
        ankle_vertex_count: ankle.len(),
    });

    let profile = (0..PROFILE_COUNT)
        .map(|i| foot.section_near(0.45 + 0.025 * i as f64))
        .collect::<Vec<_>>();
    // Isolate the distal width shoulder, not a narrow ankle slice.
    let broad = (3..=13).filter_map(|i| {
        let a = profile[i - 1].as_ref()?.single()?;
        let b = profile[i].as_ref()?.single()?;
        let c = profile[i + 1].as_ref()?.single()?;
        Some((i, (a.width_m + b.width_m + c.width_m) / 3.0))
    });
    result.fallback = Some(FootFallback::NoClosedForefootSection);
    let Some((wide_idx, wide_w)) = broad.max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
    else {
        return result;
    };
    let broad_section = profile[wide_idx]
        .as_ref()
        .and_then(SectionShape::single)
        .expect("broad indexed section");
    if !(0.17..=0.64).contains(&(wide_w / length)) {
        return result;
    }

    let use_world = |r: &CutLoop| CutLoop {
        ring_m: r.ring_m.iter().map(|&p| body.world_point(p)).collect(),
        ..r.clone()
    };
    result.forefoot_section = Some(use_world(broad_section));
    let transition = (wide_idx + 1..PROFILE_COUNT - 1).find_map(|i| {
        let (a, b, c) = (
            profile[i - 1].as_ref()?.single()?,
            profile[i].as_ref()?,
            profile[i + 1].as_ref()?,
        );
        // Immediately after a split, two actual loops can still overlap
        // in the lateral projection. Require two distinct-lobe observations
        // at the split or within its next two sections, without an intervening
        // return to a single loop.
        let follows_distinct_lobes = b.single().is_none()
            && c.single().is_none()
            && [
                Some(b),
                Some(c),
                profile.get(i + 2).and_then(Option::as_ref),
            ]
            .into_iter()
            .flatten()
            .filter(|q| q.separated_lateral_lobes)
            .count()
                >= 2;
        let evidence = if follows_distinct_lobes {
            TransitionEvidence::ClosedSectionSplit
        } else if b.single().is_some()
            && c.single().is_some()
            && a.width_m > 0.93 * wide_w
            && b.width_m <= 0.93 * wide_w
            && c.width_m <= 0.93 * wide_w
        {
            TransitionEvidence::WidthShoulder
        } else {
            return None;
        };
        Some((a, b, c, evidence))
    });
    result.fallback = Some(FootFallback::UnsupportedDistalTransition);
    let Some((before, after, sustained, evidence)) = transition else {
        return result;
    };
    let drop = (1.0 - sustained.width_m / wide_w).max(0.0);
    result.transition_candidate = Some(ForefootTransition {
        s_interval_m: [before.s_m, after.s_m],
        candidate_section: use_world(before),
        width_drop_fraction: drop,
        evidence,
    });
    result.distal_peak_candidates = foot
        .peaks(&broad_section.ring_m, before.s_m)
        .into_iter()
        .map(|(p, prominence)| DistalPeak {
            surface_witness_m: body.world_point(p),
            prominence_fraction: prominence,
        })
        .collect();

    result.fallback = Some(FootFallback::UnresolvedDistalPeaks);
    if result.distal_peak_candidates.len() < 2 {
        return result;
    }
    result.fallback = None;
    // Score evidence stability, separately from measurements/validity.
    let axis = (axis_ratio / 6.0).min(1.0);
    let forward_support = ((foot_toe_fraction - 0.63) / 0.20).clamp(0.0, 1.0);
    let transition_support = match evidence {
        TransitionEvidence::WidthShoulder => (drop / 0.20).min(1.0),
        TransitionEvidence::ClosedSectionSplit => 1.0,
    };
    let distal = (result.distal_peak_candidates[1].prominence_fraction / 0.04).min(1.0);
    result.confidence = (axis + forward_support + transition_support + distal) / 4.0;
    result
}

#[derive(Default)]
struct Moments2 {
    weight: f64,
    centroid_sum: [f64; 2],
    second_sum: [f64; 3],
}

impl Moments2 {
    fn add_clipped(&mut self, tri: [Vec3; 3], center: Vec3, y_limit: f64) {
        let mut polygon = [[0.0; 3]; 4];
        let mut n = 0;
        for i in 0..3 {
            let a = tri[i];
            let b = tri[(i + 1) % 3];
            let inside_a = a[1] < y_limit;
            let inside_b = b[1] < y_limit;
            if inside_a {
                polygon[n] = sub(a, center);
                n += 1;
            }
            if inside_a != inside_b {
                let t = (y_limit - a[1]) / (b[1] - a[1]);
                polygon[n] = sub(add(a, mul(sub(b, a), t)), center);
                n += 1;
            }
        }
        for i in 1..n.saturating_sub(1) {
            self.add_triangle([polygon[0], polygon[i], polygon[i + 1]]);
        }
    }

    fn add_triangle(&mut self, p: [Vec3; 3]) {
        let area = cross(sub(p[1], p[0]), sub(p[2], p[0]))[1].abs() * 0.5;
        if area == 0.0 {
            return;
        }
        self.weight += area;
        let x = p.map(|q| q[0]);
        let z = p.map(|q| q[2]);
        let sx: f64 = x.iter().sum();
        let sz: f64 = z.iter().sum();
        self.centroid_sum[0] += area * sx / 3.0;
        self.centroid_sum[1] += area * sz / 3.0;
        for (i, (a, b, sa, sb)) in [(x, x, sx, sx), (x, z, sx, sz), (z, z, sz, sz)]
            .into_iter()
            .enumerate()
        {
            self.second_sum[i] +=
                area * ((0..3).map(|j| a[j] * b[j]).sum::<f64>() + sa * sb) / 12.0;
        }
    }

    fn axis(&self, height: f64) -> Option<(Vec3, f64)> {
        if self.weight < 0.001 * height * height {
            return None;
        }
        let [x, z] = self.centroid_sum.map(|v| v / self.weight);
        let xx = self.second_sum[0] / self.weight - x * x;
        let xz = self.second_sum[1] / self.weight - x * z;
        let zz = self.second_sum[2] / self.weight - z * z;
        let d = (xx - zz).hypot(2.0 * xz);
        let max = 0.5 * (xx + zz + d);
        let min = 0.5 * (xx + zz - d);
        let ratio = max / min;
        if min < 1e-7 * height * height || !ratio.is_finite() || ratio < 2.0 {
            return None;
        }
        let theta = 0.5 * (2.0 * xz).atan2(xx - zz);
        Some(([theta.cos(), 0.0, theta.sin()], ratio))
    }
}

struct SectionShape {
    s_m: f64,
    width_m: f64,
    // A single clean cycle can be a candidate. More than one cycle is
    // useful only as shape evidence, never as a replacement cut ring.
    single_loop: Option<CutLoop>,
    separated_lateral_lobes: bool,
}

impl SectionShape {
    fn single(&self) -> Option<&CutLoop> {
        self.single_loop.as_ref()
    }
}

struct FootProjection<'a> {
    points: &'a [Vec3],
    faces: &'a [[u32; 3]],
    ankle: Vec3,
    forward: Vec3,
    lateral: Vec3,
    low_limit: f64,
    heel_s: f64,
    length: f64,
}

impl FootProjection<'_> {
    fn s(&self, p: Vec3) -> f64 {
        dot(sub(p, self.ankle), self.forward)
    }

    fn u(&self, p: Vec3) -> f64 {
        dot(sub(p, self.ankle), self.lateral)
    }

    fn section_near(&self, fraction: f64) -> Option<SectionShape> {
        // A section plane passing through a vertex has ambiguous graph
        // ownership. Probe two explicitly tiny offsets; report actual s.
        [0.0, 0.00002, -0.00002]
            .into_iter()
            .find_map(|delta| self.section(self.heel_s + (fraction + delta) * self.length))
    }

    fn section(&self, s: f64) -> Option<SectionShape> {
        let mut locations = BTreeMap::<Edge, Vec3>::new();
        let mut adjacency = BTreeMap::<Edge, Vec<Edge>>::new();
        let mut segments = BTreeSet::new();
        for &tri in self.faces {
            let p = tri.map(|i| self.points[i as usize]);
            let axial = p.map(|q| self.s(q) - s);
            if axial.iter().all(|&v| v < 0.0) || axial.iter().all(|&v| v > 0.0) {
                continue;
            }
            if p.iter()
                .zip(axial)
                .any(|(q, v)| q[1] < self.low_limit && v.abs() < 1e-9 * self.length)
            {
                return None;
            }
            let mut hits = Vec::with_capacity(2);
            for i in 0..3 {
                let j = (i + 1) % 3;
                if (axial[i] < 0.0) == (axial[j] < 0.0) {
                    continue;
                }
                let (a, b) = ordered(tri[i], tri[j]);
                let a_p = self.points[a as usize];
                let b_p = self.points[b as usize];
                let a_s = self.s(a_p);
                let b_s = self.s(b_p);
                let q = add(a_p, mul(sub(b_p, a_p), (s - a_s) / (b_s - a_s)));
                if q[1] >= self.low_limit {
                    continue;
                }
                hits.push(((a, b), q));
            }
            if hits.is_empty() {
                continue;
            }
            let [(a, p), (b, q)] = hits.as_slice() else {
                return None; // Cut escaped the supported foot band.
            };
            if a == b || !segments.insert(ordered(*a, *b)) || segments.len() > MAX_SECTION_EDGES {
                return None;
            }
            adjacency.entry(*a).or_default().push(*b);
            adjacency.entry(*b).or_default().push(*a);
            locations.insert(*a, *p);
            locations.insert(*b, *q);
        }
        if adjacency.len() < 8 || adjacency.values().any(|v| v.len() != 2) {
            return None;
        }
        let mut visited = BTreeSet::new();
        let mut rings = Vec::new();
        let mut flats = Vec::<Vec<[f64; 2]>>::new();
        let mut lateral_spans = Vec::new();
        for &start in adjacency.keys() {
            if visited.contains(&start) {
                continue;
            }
            let mut prior = start;
            let mut current = start;
            let mut ring = Vec::new();
            loop {
                if !visited.insert(current) {
                    return None;
                }
                ring.push(locations[&current]);
                let links = &adjacency[&current];
                let next = if links[0] == prior {
                    links[1]
                } else {
                    links[0]
                };
                if next == start {
                    break;
                }
                (prior, current) = (current, next);
            }
            if ring.len() < 5 {
                return None;
            }
            let flat: Vec<_> = ring.iter().map(|&q| [self.u(q), q[1]]).collect();
            let (u0, u1) = span(flat.iter().map(|p| p[0]));
            let (y0, y1) = span(flat.iter().map(|p| p[1]));
            let area = polygon_area(&flat).abs();
            if area < 0.00005 * self.length * self.length || !simple_ring(&flat, self.length) {
                return None;
            }
            lateral_spans.push((u0, u1));
            flats.push(flat);
            rings.push(CutLoop {
                s_m: s,
                ring_m: ring,
                width_m: u1 - u0,
                height_m: y1 - y0,
                area_m2: area,
            });
        }
        let eps = 1e-9 * self.length;
        for (i, a) in flats.iter().enumerate() {
            for b in &flats[..i] {
                if ring_overlap(a, b, eps, eps * self.length) {
                    return None;
                }
            }
        }
        let (lo, _) = span(lateral_spans.iter().map(|&(lo, _)| lo));
        let (_, hi) = span(lateral_spans.iter().map(|&(_, hi)| hi));
        lateral_spans.sort_by(|x, y| x.0.total_cmp(&y.0));
        let separated =
            lateral_spans.len() > 1 && lateral_spans.windows(2).all(|w| w[1].0 > w[0].1 + eps);
        Some(SectionShape {
            s_m: s,
            width_m: hi - lo,
            single_loop: (rings.len() == 1).then(|| rings.pop().unwrap()),
            separated_lateral_lobes: separated,
        })
    }

    fn peaks(&self, broad_section: &[Vec3], beyond_s: f64) -> Vec<(Vec3, f64)> {
        let (min_u, max_u) = span(broad_section.iter().map(|&p| self.u(p)));
        let mut silhouette = [None::<(Vec3, f64)>; DISTAL_COUNT];
        // Intersect the mesh with lateral sample planes. Keep the leading
        // edge witness with deterministic first-triangle tie breaking.
        for (i, sample) in silhouette.iter_mut().enumerate() {
            let u = min_u + (max_u - min_u) * i as f64 / (DISTAL_COUNT - 1) as f64;
            for tri in self.faces {
                for j in 0..3 {
                    let (a, b) = ordered(tri[j], tri[(j + 1) % 3]);
                    let a = self.points[a as usize];
                    let b = self.points[b as usize];
                    let (ua, ub) = (self.u(a), self.u(b));
                    if (ua < u) == (ub < u) {
                        continue;
                    }
                    let p = add(a, mul(sub(b, a), (u - ua) / (ub - ua)));
                    let s = self.s(p);
                    if p[1] < self.low_limit
                        && s >= beyond_s
                        && sample.is_none_or(|(_, old)| s > old)
                    {
                        *sample = Some((p, s));
                    }
                }
            }
        }
        let mut smooth = [None; DISTAL_COUNT];
        for i in 1..DISTAL_COUNT - 1 {
            if let (Some((_, a)), Some((_, b)), Some((_, c))) =
                (silhouette[i - 1], silhouette[i], silhouette[i + 1])
            {
                smooth[i] = Some((a + 2.0 * b + c) * 0.25);
            }
        }
        let mut peaks = Vec::<(usize, Vec3, f64)>::new();
        for i in 4..DISTAL_COUNT - 4 {
            let (Some(center), Some(a), Some(b), Some((p, _))) =
                (smooth[i], smooth[i - 1], smooth[i + 1], silhouette[i])
            else {
                continue;
            };
            if center < a || center <= b {
                continue;
            }
            let left = smooth[i - 3..i].iter().copied().flatten().reduce(f64::min);
            let right = smooth[i + 1..=i + 3]
                .iter()
                .copied()
                .flatten()
                .reduce(f64::min);
            if let (Some(l), Some(r)) = (left, right) {
                let prominence = (center - l.max(r)) / self.length;
                if prominence >= 0.007 {
                    peaks.push((i, p, prominence));
                }
            }
        }
        peaks.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
        let mut selected = Vec::<(usize, Vec3, f64)>::new();
        for p in peaks {
            if selected.iter().all(|q| p.0.abs_diff(q.0) >= 4) {
                selected.push(p);
            }
            if selected.len() == 5 {
                break;
            }
        }
        selected.into_iter().map(|(_, p, k)| (p, k)).collect()
    }
}

fn polygon_area(p: &[[f64; 2]]) -> f64 {
    let o = p[0];
    (1..p.len() - 1)
        .map(|i| orient(o, p[i], p[i + 1]))
        .sum::<f64>()
        * 0.5
}

fn ring_overlap(a: &[[f64; 2]], b: &[[f64; 2]], eps: f64, area_eps: f64) -> bool {
    let edges = |p: &[[f64; 2]]| {
        (0..p.len())
            .map(|i| (p[i], p[(i + 1) % p.len()]))
            .collect::<Vec<_>>()
    };
    let a_edges = edges(a);
    let b_edges = edges(b);
    if a_edges.iter().any(|&(p, q)| {
        b_edges
            .iter()
            .any(|&(r, s)| intersects(p, q, r, s, eps, area_eps))
    }) {
        return true;
    }
    let inside = |p: [f64; 2], edges: &[([f64; 2], [f64; 2])]| {
        edges
            .iter()
            .filter(|&&(a, b)| {
                ((a[1] > p[1]) != (b[1] > p[1]))
                    && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
            })
            .count()
            % 2
            == 1
    };
    // Nested rings are not separate digit lobes.
    inside(a[0], &b_edges) || inside(b[0], &a_edges)
}

fn simple_ring(p: &[[f64; 2]], length: f64) -> bool {
    let eps = 1e-9 * length;
    let area_eps = eps * length;
    let n = p.len();
    for i in 0..n {
        let a = p[i];
        let b = p[(i + 1) % n];
        if (a[0] - b[0]).hypot(a[1] - b[1]) < eps {
            return false;
        }
        for j in i + 2..n {
            if i == 0 && j + 1 == n {
                continue;
            }
            let c = p[j];
            let d = p[(j + 1) % n];
            if intersects(a, b, c, d, eps, area_eps) {
                return false;
            }
        }
    }
    true
}

fn intersects(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2], eps: f64, area_eps: f64) -> bool {
    let in_segment = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (0..2).all(|i| r[i] >= p[i].min(q[i]) - eps && r[i] <= p[i].max(q[i]) + eps)
    };
    let [x, y, z, w] = [
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    ];
    let crosses =
        |u: f64, v: f64| (u < -area_eps && v > area_eps) || (v < -area_eps && u > area_eps);
    (crosses(x, y) && crosses(z, w))
        || (x.abs() <= area_eps && in_segment(a, b, c))
        || (y.abs() <= area_eps && in_segment(a, b, d))
        || (z.abs() <= area_eps && in_segment(c, d, a))
        || (w.abs() <= area_eps && in_segment(c, d, b))
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn ordered<T: Ord>(a: T, b: T) -> (T, T) {
    if a < b { (a, b) } else { (b, a) }
}

fn span(values: impl IntoIterator<Item = f64>) -> (f64, f64) {
    values
        .into_iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        })
}

fn center(values: impl IntoIterator<Item = Vec3>) -> Option<Vec3> {
    let (sum, n) = values
        .into_iter()
        .fold(([0.0; 3], 0), |(sum, n), p| (add(sum, p), n + 1));
    (n > 0).then(|| mul(sum, 1.0 / n as f64))
}

fn finite(a: Vec3) -> bool {
    a.into_iter().all(f64::is_finite)
}

fn normalized(a: Vec3) -> Option<Vec3> {
    let scale = dot(a, a).sqrt();
    (scale.is_finite() && scale > 1e-12).then(|| mul(a, 1.0 / scale))
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn mul(a: Vec3, b: f64) -> Vec3 {
    a.map(|v| v * b)
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: NeutralBodyFrame = NeutralBodyFrame {
        sagittal_origin_m: [0.0; 3],
        up: [0.0, 1.0, 0.0],
        toward_left: [1.0, 0.0, 0.0],
    };
    const CC0: [&str; 3] = [
        include_str!("../../reachin-body/assets/mannequins/cc0_female_lower.obj"),
        include_str!("../../reachin-body/assets/mannequins/cc0_female_generic_lower.obj"),
        include_str!("../../reachin-body/assets/mannequins/cc0_female_athletic_lower.obj"),
    ];

    fn fixture(source: &str) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut p = Vec::new();
        let mut t = Vec::new();
        for line in source.lines() {
            if let Some(line) = line.strip_prefix("v ") {
                let q: Vec<f64> = line
                    .split_whitespace()
                    .map(|x| x.parse().unwrap())
                    .collect();
                p.push(q.try_into().unwrap());
            } else if let Some(line) = line.strip_prefix("f ") {
                // Checked-in fixtures use positive indices. This is a test
                // reader, not a second general-purpose OBJ importer.
                let ids: Vec<u32> = line
                    .split_whitespace()
                    .map(|x| x.split('/').next().unwrap().parse::<u32>().unwrap() - 1)
                    .collect();
                for i in 1..ids.len() - 1 {
                    t.push([ids[0], ids[i], ids[i + 1]]);
                }
            }
        }
        (p, t)
    }

    #[test]
    fn bundled_feet_have_independent_finite_shape_and_stable_closed_sections() {
        for (index, obj) in CC0.into_iter().enumerate() {
            let (p, t) = fixture(obj);
            let result = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
            assert_eq!(result, diagnose_neutral_feet(&p, &t, FRAME).unwrap());
            for foot in [result.left, result.right] {
                let frame = foot.frame.unwrap();
                let broad = foot.forefoot_section.unwrap();
                assert!(frame.forward[2] > 0.95);
                assert!(frame.lateral[0] * foot.side.sign() > 0.95);
                assert!(frame.heel_s_m < 0.0 && frame.toe_s_m > 0.0);
                let length = frame.toe_s_m - frame.heel_s_m;
                assert!(broad.ring_m.len() >= 8 && broad.area_m2 > 0.001);
                assert!(
                    broad
                        .ring_m
                        .iter()
                        .all(|&p| (frame.local_coordinates_m(p)[2] - broad.s_m).abs() < 1e-12)
                );
                if index == 1 {
                    // Generic mannequin supports an independent stable
                    // frame and connected forefoot. Its distal contours
                    // don't provide two supported clean split sections.
                    assert!(foot.transition_candidate.is_none());
                    assert_eq!(
                        foot.fallback,
                        Some(FootFallback::UnsupportedDistalTransition)
                    );
                    assert_eq!(foot.confidence, 0.0);
                    println!(
                        "generic {:?}: valid forefoot; unresolved distal contours",
                        foot.side
                    );
                    continue;
                }
                let shoulder = foot.transition_candidate.unwrap();
                assert!(
                    (0.62..=0.84).contains(&((shoulder.s_interval_m[0] - frame.heel_s_m) / length))
                );
                assert_eq!(shoulder.evidence, TransitionEvidence::ClosedSectionSplit);
                assert_eq!(foot.fallback, None);
                assert!(foot.distal_peak_candidates.len() >= 2);
                let section = shoulder.candidate_section;
                assert!(section.ring_m.len() >= 8 && section.area_m2 > 0.001);
                for p in section.ring_m {
                    assert!((frame.local_coordinates_m(p)[2] - section.s_m).abs() < 1e-12);
                }
                println!(
                    "{:?} yaw={:.3} length={:.5} shoulder={:.5}..{:.5} distal={} confidence={:.3}",
                    foot.side,
                    frame.forward[0].atan2(frame.forward[2]).to_degrees(),
                    length,
                    shoulder.s_interval_m[0],
                    shoulder.s_interval_m[1],
                    foot.distal_peak_candidates.len(),
                    foot.confidence,
                );
            }
        }
    }

    #[test]
    fn rigid_rotation_and_translation_preserve_observed_frame_and_cut() {
        let (p, triangles) = fixture(CC0[0]);
        let baseline = diagnose_neutral_feet(&p, &triangles, FRAME).unwrap();
        let axis = normalized([0.3, 0.8, -0.5]).unwrap();
        let (s, c) = 0.81_f64.sin_cos();
        let rotate = |q: Vec3| {
            add(
                add(mul(q, c), mul(cross(axis, q), s)),
                mul(axis, dot(axis, q) * (1.0 - c)),
            )
        };
        let shift = [1.2, -0.7, 0.45];
        let transform = |q: Vec3| add(rotate(q), shift);
        let moved: Vec<_> = p.iter().copied().map(transform).collect();
        let aligned = NeutralBodyFrame {
            sagittal_origin_m: transform(FRAME.sagittal_origin_m),
            up: rotate(FRAME.up),
            toward_left: rotate(FRAME.toward_left),
        };
        let seen = diagnose_neutral_feet(&moved, &triangles, aligned).unwrap();
        for (a, b) in [(baseline.left, seen.left), (baseline.right, seen.right)] {
            let x = a.frame.unwrap();
            let y = b.frame.unwrap();
            assert_eq!(a.side, b.side);
            assert_eq!(a.fallback, b.fallback);
            assert!(dot(rotate(x.forward), y.forward) > 1.0 - 1e-13);
            assert!(dot(rotate(x.lateral), y.lateral) > 1.0 - 1e-13);
            for (u, v) in [
                (x.ankle_band_center_m, y.ankle_band_center_m),
                (x.heel_band_center_m, y.heel_band_center_m),
                (x.plantar_band_center_m, y.plantar_band_center_m),
            ] {
                assert!(dot(sub(transform(u), v), sub(transform(u), v)).sqrt() < 1e-12);
            }
            let ta = a.transition_candidate.unwrap();
            let tb = b.transition_candidate.unwrap();
            assert!((ta.s_interval_m[0] - tb.s_interval_m[0]).abs() < 1e-12);
            assert!((ta.candidate_section.area_m2 - tb.candidate_section.area_m2).abs() < 1e-12);
            assert_eq!(
                a.distal_peak_candidates.len(),
                b.distal_peak_candidates.len()
            );
        }
    }

    #[test]
    fn a_turned_side_is_not_constrained_by_untouched_side_or_global_forward() {
        let (mut p, t) = fixture(CC0[0]);
        let before = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        let f = before.left.frame.as_ref().unwrap();
        let (s, c) = 31.0_f64.to_radians().sin_cos();
        let rot = |q: Vec3| [q[0] * c + q[2] * s, q[1], q[2] * c - q[0] * s];
        for p in p.iter_mut().filter(|p| p[0] > 0.0) {
            *p = add(f.ankle_band_center_m, rot(sub(*p, f.ankle_band_center_m)));
        }
        let after = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        let these = after.left.frame.unwrap();
        assert!(dot(rot(f.forward), these.forward) > 1.0 - 1e-13);
        assert!((f.toe_s_m - these.toe_s_m).abs() < 1e-12);
        assert_eq!(before.right, after.right);
        assert!(after.left.transition_candidate.is_some());
    }

    #[test]
    fn asymmetric_horizontal_size_changes_only_the_selected_foot() {
        let (mut p, t) = fixture(CC0[2]);
        let before = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        let origin = before.left.frame.as_ref().unwrap().ankle_band_center_m;
        for p in p.iter_mut().filter(|p| p[0] > 0.0) {
            p[0] = origin[0] + 0.88 * (p[0] - origin[0]);
            p[2] = origin[2] + 0.88 * (p[2] - origin[2]);
        }
        let after = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        let length = |x: &LocalFootFrame| x.toe_s_m - x.heel_s_m;
        let a = before.left.frame.unwrap();
        let b = after.left.frame.unwrap();
        assert!((length(&b) / length(&a) - 0.88).abs() < 1e-12);
        assert!(dot(a.forward, b.forward) > 1.0 - 1e-13);
        assert_eq!(after.right, before.right);
    }

    fn cylinder_pair() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut p = Vec::new();
        let mut t = Vec::new();
        const N: u32 = 30;
        const R: u32 = 70;
        for dx in [-0.2, 0.2] {
            let start = p.len() as u32;
            for ring in 0..=R {
                for i in 0..N {
                    let angle = std::f64::consts::TAU * i as f64 / N as f64;
                    let (s, c) = angle.sin_cos();
                    p.push([dx + 0.04 * c, ring as f64 / R as f64, 0.04 * s]);
                }
            }
            for ring in 0..R {
                for i in 0..N {
                    let a = start + ring * N + i;
                    let b = start + ring * N + (i + 1) % N;
                    t.extend([[a, b, a + N], [b, b + N, a + N]]);
                }
            }
            for i in 1..N - 1 {
                t.extend([
                    [start, start + i, start + i + 1],
                    [start + R * N, start + R * N + i + 1, start + R * N + i],
                ]);
            }
        }
        (p, t)
    }

    #[test]
    fn regular_cylinder_with_abundant_support_does_not_invent_a_foot_axis() {
        let (p, t) = cylinder_pair();
        let result = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        for side in [result.left, result.right] {
            assert_eq!(side.fallback, Some(FootFallback::AmbiguousAxis));
            assert!(side.frame.is_none());
            assert_eq!(side.confidence, 0.0);
        }
    }

    #[test]
    fn missing_and_sparse_sides_fail_independently() {
        let (p, mut t) = fixture(CC0[0]);
        t.retain(|tri| tri.iter().any(|&i| p[i as usize][0] > 0.0));
        let result = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        assert_eq!(result.right.fallback, Some(FootFallback::MissingSide));
        assert!(result.left.transition_candidate.is_some());
        t.retain(|tri| tri.iter().all(|&i| p[i as usize][1] > 0.075));
        let sparse = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        assert!(sparse.left.frame.is_none());
        assert!(sparse.left.fallback.is_some());
    }

    #[test]
    fn open_forefoot_retains_frame_but_never_reports_a_closed_section() {
        let (p, mut t) = fixture(CC0[0]);
        t.retain(|tri| {
            !tri.iter().all(|&i| {
                let q = p[i as usize];
                q[0] > 0.0 && q[1] < 0.009 && q[2] > 0.08
            })
        });
        let result = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        assert!(result.left.frame.is_some());
        assert_eq!(
            result.left.fallback,
            Some(FootFallback::NoClosedForefootSection)
        );
        assert!(result.left.transition_candidate.is_none());
        assert!(result.right.transition_candidate.is_some());
    }

    fn smooth_merged_toe_fixture() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut p = Vec::new();
        let mut t = Vec::new();
        const N: u32 = 64;
        const R: u32 = 46;
        for dx in [-0.2, 0.2] {
            let base = p.len() as u32;
            for ring in 0..=R {
                let f = ring as f64 / R as f64;
                let width = 0.002 + 0.043 * (4.0 * f * (1.0 - f)).sqrt() * (0.72 + 0.48 * f);
                let top = 0.031 + 0.974 * (-((f - 0.13) / 0.115).powi(2)).exp();
                for i in 0..N {
                    let angle = std::f64::consts::TAU * i as f64 / N as f64;
                    let (s, c) = angle.sin_cos();
                    // A single bulb has no individual distal lobes. Cap at
                    // a slightly curved front to avoid equal-boundary bins.
                    let skid = 0.014 * f.powi(5) * c * c;
                    p.push([dx + width * c, 0.5 * top * (1.0 + s), 0.24 * f - skid]);
                }
            }
            for ring in 0..R {
                for i in 0..N {
                    let a = base + ring * N + i;
                    let b = base + ring * N + (i + 1) % N;
                    t.extend([[a, b, a + N], [b, b + N, a + N]]);
                }
            }
            for i in 1..N - 1 {
                t.extend([
                    [base, base + i, base + i + 1],
                    [base + R * N, base + R * N + i + 1, base + R * N + i],
                ]);
            }
        }
        (p, t)
    }

    #[test]
    fn smooth_merged_toes_do_not_get_confident_landmarks() {
        let (p, t) = smooth_merged_toe_fixture();
        let result = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        for side in [result.left, result.right] {
            assert!(side.frame.is_some());
            assert!(side.forefoot_section.is_some());
            assert!(side.transition_candidate.is_some());
            assert_eq!(side.fallback, Some(FootFallback::UnresolvedDistalPeaks));
            assert!(side.distal_peak_candidates.len() < 2);
            assert_eq!(side.confidence, 0.0);
        }
    }

    #[test]
    fn bow_tie_or_nested_section_is_not_a_safe_cycle() {
        let outer = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let inner = [[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]];
        let crossed = [outer[0], outer[2], outer[1], outer[3]];
        assert!(simple_ring(&outer, 1.0));
        assert!(!simple_ring(&crossed, 1.0));
        assert!(ring_overlap(&outer, &inner, 1e-9, 1e-9));
    }

    #[test]
    fn unused_vertex_and_invalid_frame_or_indices_are_handled() {
        let (mut p, mut t) = fixture(CC0[2]);
        let baseline = diagnose_neutral_feet(&p, &t, FRAME).unwrap();
        p.push([8.0, -8.0, 0.0]);
        assert_eq!(diagnose_neutral_feet(&p, &t, FRAME).unwrap(), baseline);
        assert_eq!(
            diagnose_neutral_feet(
                &p,
                &t,
                NeutralBodyFrame {
                    toward_left: FRAME.up,
                    ..FRAME
                }
            ),
            Err(DiagnosticInputError::InvalidFrame)
        );
        t.push([0, p.len() as u32, 1]);
        assert_eq!(
            diagnose_neutral_feet(&p, &t, FRAME),
            Err(DiagnosticInputError::InvalidMesh)
        );
    }
}
