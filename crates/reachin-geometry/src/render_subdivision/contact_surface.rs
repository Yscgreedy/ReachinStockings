//! Static constrained reconstruction on an existing render subdivision.
//! Units: metres. The body is an oriented collider, not a regression target.
use super::{LinearSubdivisionPlan, ReferenceTriangle, Sample, SubdivisionError};
use crate::{
    GeneratedMesh,
    attribute_consistency::{MaterialPartition, classify_lod0_faces},
    conformal_clearance::BodySurface,
    style_topology::STYLE_WELD_TOLERANCE,
};
use glam::{DVec3, Vec3};
use reachin_core::StockingSilhouette;
use std::collections::{BTreeMap, HashMap};

const FLOOR: f64 = 0.0001;
// The distance function is 1-Lipschitz. Bounding every displacement also
// bounds gap growth everywhere on each affine child, including its interior.
const TRUST: f64 = 0.00049;
const SWEEPS: usize = 12;

#[derive(Debug, Default)]
pub struct SurfaceReport {
    pub free_samples: usize,
    pub moved_samples: usize,
    pub rejected_samples: usize,
    pub max_move_m: f64,
    pub gap_rms_before_m: f64,
    pub gap_rms_after_m: f64,
}
#[derive(Debug)]
pub struct ContactSurface {
    pub mesh: GeneratedMesh,
    pub report: SurfaceReport,
}

#[derive(Clone, Copy, Default)]
struct Site {
    x: DVec3,
    n: DVec3,
    gap: f64,
    target: f64,
    slope: f64,
    free: bool,
    offset: f64,
}

fn position(mesh: &GeneratedMesh, i: u32) -> DVec3 {
    DVec3::from(mesh.vertices[i as usize].position.map(f64::from))
}
fn area([a, b, c]: [DVec3; 3]) -> DVec3 {
    (b - a).cross(c - a)
}

impl LinearSubdivisionPlan {
    /// Solve one static shape. Supply a matching outward-wound body and an explicit
    /// mask of ordinary fitted source faces. Exclude toe bridges, welts, special
    /// construction and any unregistered areas. No implicit inference from XYZ.
    /// Re-solve after posing; do not skin these corrections as a collision guarantee.
    /// As for apply_pair, rebuild tangent domains before rendering.
    pub fn reconstruct_contact(
        &self,
        source: &GeneratedMesh,
        body: &GeneratedMesh,
        fitted: &[bool],
    ) -> Result<ContactSurface, SubdivisionError> {
        self.check_source(source)?;
        if fitted.len() != source.tri_count()
            || !source.squish_morph_deltas.is_empty()
            || body.indices.is_empty()
            || !body.indices.len().is_multiple_of(3)
            || body
                .indices
                .iter()
                .any(|&i| i as usize >= body.vertices.len())
            || body
                .vertices
                .iter()
                .any(|v| v.position.iter().any(|x| !x.is_finite()))
        {
            return Err(SubdivisionError::IncompatibleSource);
        }
        let (mesh, _) = self.apply_pair(source, None)?;
        reconstruct_contact_from_refined(
            source,
            body,
            fitted,
            mesh,
            self.denominator,
            &self.samples,
            &self.references,
        )
    }
}

pub(crate) fn reconstruct_contact_from_refined(
    source: &GeneratedMesh,
    body: &GeneratedMesh,
    fitted: &[bool],
    mut refined_linear: GeneratedMesh,
    denominator: u8,
    samples: &[Sample],
    references: &[ReferenceTriangle],
) -> Result<ContactSurface, SubdivisionError> {
    let coarse_vertices = source.vertices.len();
    if fitted.len() != source.tri_count()
        || !source.squish_morph_deltas.is_empty()
        || body.indices.is_empty()
        || !body.indices.len().is_multiple_of(3)
        || body
            .indices
            .iter()
            .any(|&i| i as usize >= body.vertices.len())
        || body
            .vertices
            .iter()
            .any(|v| v.position.iter().any(|x| !x.is_finite()))
        || refined_linear.vertices.len() != coarse_vertices + samples.len()
        || !refined_linear.indices.len().is_multiple_of(3)
        || refined_linear.tri_count() != references.len()
    {
        return Err(SubdivisionError::IncompatibleSource);
    }
    let mut report = SurfaceReport::default();
    if denominator == 1 || !fitted.contains(&true) {
        return Ok(ContactSurface {
            mesh: refined_linear,
            report,
        });
    }
    let collider = BodySurface::new(body);
    let mut sites: Vec<_> = refined_linear
        .vertices
        .iter()
        .map(|v| {
            let x = DVec3::from(v.position.map(f64::from));
            let n = DVec3::from(v.normal.map(f64::from)).normalize_or_zero();
            let (q, face) = collider.closest(x);
            let d = x - q;
            let gap = d.length();
            let slope = d.normalize_or_zero().dot(n);
            Site {
                x,
                n,
                gap,
                target: gap,
                slope,
                free: gap > FLOOR && d.dot(face) > 0. && slope > 0.5,
                offset: 0.,
            }
        })
        .collect();
    // All incident parents must opt in. Single-sided and nonmanifold edges
    // (including split UV seams) stay fixed, as do all original corners.
    let mut edges = BTreeMap::<[u32; 2], usize>::new();
    for (&f, &enabled) in source.indices.as_chunks::<3>().0.iter().zip(fitted) {
        for i in 0..3 {
            let count = edges.entry(super::edge(f[i], f[(i + 1) % 3])).or_default();
            *count = if enabled {
                count.saturating_add(1)
            } else {
                usize::MAX
            };
        }
    }
    for (k, s) in samples.iter().enumerate() {
        let parents = s.vertices.map(|j| sites[j as usize]);
        let i = coarse_vertices + k;
        let p = &mut sites[i];
        p.target = parents
            .iter()
            .zip(s.numerator)
            .map(|(v, w)| v.gap * f64::from(w))
            .sum::<f64>()
            / f64::from(denominator);
        p.free &= parents.iter().all(|v| v.free);
        if s.numerator[2] == 0 {
            p.free &= edges[&super::edge(s.vertices[0], s.vertices[1])] == 2;
        }
    }
    for p in &mut sites[..coarse_vertices] {
        p.free = false
    }
    let faces = refined_linear.indices.as_chunks::<3>().0;
    let mut fans = vec![Vec::new(); sites.len()];
    for (&face, r) in faces.iter().zip(references) {
        for k in 0..3 {
            let i = face[k] as usize;
            sites[i].free &= fitted[r.source_triangle as usize];
            fans[i].push(face[(k + 1) % 3] as usize);
            fans[i].push(face[(k + 2) % 3] as usize);
        }
    }
    for f in &mut fans {
        f.sort_unstable();
        f.dedup();
    }
    report.free_samples = sites.iter().filter(|s| s.free).count();
    solve(&mut sites, &fans, &collider);
    validate(&mut refined_linear, &mut sites, &collider, &mut report);
    let mut errors = [0.; 2];
    for (i, p) in sites.iter().enumerate().filter(|(_, p)| p.free) {
        let x = position(&refined_linear, i as u32);
        let step = x.distance(p.x);
        if step > 0. {
            report.moved_samples += 1;
        }
        report.max_move_m = report.max_move_m.max(step);
        errors[0] += (p.gap - p.target).powi(2);
        errors[1] += (x.distance(collider.closest(x).0) - p.target).powi(2);
    }
    let [before, after] = errors.map(|e| (e / report.free_samples.max(1) as f64).sqrt());
    report.gap_rms_before_m = before;
    report.gap_rms_after_m = after;
    // Update only moved samples. Preserve authored frames on protected regions.
    let faces = refined_linear.indices.as_chunks::<3>().0;
    let mut normals = vec![DVec3::ZERO; sites.len()];
    for &f in faces {
        let n = area(f.map(|i| position(&refined_linear, i)));
        for i in f {
            normals[i as usize] += n;
        }
    }
    for ((v, p), n) in refined_linear.vertices.iter_mut().zip(sites).zip(normals) {
        if v.position != p.x.as_vec3().to_array() {
            v.normal = n.normalize_or(p.n).as_vec3().to_array();
        }
    }
    Ok(ContactSurface {
        mesh: refined_linear,
        report,
    })
}

/// Build a conservative mask of ordinary fitted source faces suitable for
/// contact reconstruction. Excludes `ToeBox`, `Welt`, `Waist`, explicit
/// `toe_cap_faces`, any face with non-finite vertex positions, and any face
/// touching an open/nonmanifold edge in the welded physical edge domain.
pub fn build_fitted_surface_mask(
    source: &GeneratedMesh,
    silhouette: &StockingSilhouette,
    toe_cap_faces: Option<&[bool]>,
) -> Vec<bool> {
    let partitions = classify_lod0_faces(source, silhouette, toe_cap_faces);
    let faces = source.indices.as_chunks::<3>().0;
    let mut mask: Vec<bool> = partitions
        .into_iter()
        .enumerate()
        .map(|(fi, part)| {
            if matches!(
                part,
                MaterialPartition::ToeBox | MaterialPartition::Welt | MaterialPartition::Waist
            ) {
                return false;
            }
            if toe_cap_faces
                .and_then(|m| m.get(fi))
                .copied()
                .unwrap_or(false)
            {
                return false;
            }
            faces[fi].iter().all(|&vi| {
                source
                    .vertices
                    .get(vi as usize)
                    .is_some_and(|v| v.position.iter().all(|x| x.is_finite()))
            })
        })
        .collect();

    // Weld physical vertex positions using STYLE_WELD_TOLERANCE so UV seams
    // are recognized as interior edges while true open rims (cuffs, open toes)
    // and nonmanifold edges keep incidence != 2.
    let mut points: Vec<Vec3> = Vec::new();
    let mut cells: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    let mut remap: Vec<Option<usize>> = vec![None; source.vertices.len()];
    let eps2 = STYLE_WELD_TOLERANCE * STYLE_WELD_TOLERANCE;
    let cell_coord = |x: f32| (f64::from(x) / f64::from(STYLE_WELD_TOLERANCE)).floor() as i64;

    for &vi in faces.iter().flatten() {
        let i = vi as usize;
        if remap[i].is_some() {
            continue;
        }
        let Some(v) = source.vertices.get(i) else {
            continue;
        };
        let p = Vec3::from_array(v.position);
        if !p.is_finite() {
            continue;
        }
        let (cx, cy, cz) = (cell_coord(p.x), cell_coord(p.y), cell_coord(p.z));
        let mut found: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let (Some(ix), Some(iy), Some(iz)) =
                        (cx.checked_add(dx), cy.checked_add(dy), cz.checked_add(dz))
                    else {
                        continue;
                    };
                    if let Some(bucket) = cells.get(&(ix, iy, iz)) {
                        for &pid in bucket {
                            if points[pid].distance_squared(p) <= eps2 {
                                found = Some(found.map_or(pid, |old| old.min(pid)));
                            }
                        }
                    }
                }
            }
        }
        let id = found.unwrap_or_else(|| {
            let id = points.len();
            points.push(p);
            cells.entry((cx, cy, cz)).or_default().push(id);
            id
        });
        remap[i] = Some(id);
    }

    let mut edge_incidence: HashMap<(usize, usize), usize> = HashMap::new();
    for tri in faces {
        let [Some(a), Some(b), Some(c)] = tri.map(|vi| remap.get(vi as usize).copied().flatten())
        else {
            continue;
        };
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = (u.min(v), u.max(v));
            *edge_incidence.entry(key).or_insert(0) += 1;
        }
    }

    for (fi, tri) in faces.iter().enumerate() {
        if !mask[fi] {
            continue;
        }
        let [Some(a), Some(b), Some(c)] = tri.map(|vi| remap.get(vi as usize).copied().flatten())
        else {
            mask[fi] = false;
            continue;
        };
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let count = edge_incidence
                .get(&(u.min(v), u.max(v)))
                .copied()
                .unwrap_or(0);
            if count != 2 {
                mask[fi] = false;
                break;
            }
        }
    }
    mask
}

// Projected coordinate descent. The data term is the linearized signed gap
// residual; the edge term penalizes chords leaving the averaged tangent plane.
// Shared samples have one scalar unknown, so adjacent charts cannot split.
fn solve(sites: &mut [Site], fans: &[Vec<usize>], body: &BodySurface) {
    for _ in 0..SWEEPS {
        let mut change = 0.0f64;
        for (i, fan) in fans.iter().enumerate() {
            let p = sites[i];
            if !p.free {
                continue;
            }
            let desired = p.target - p.gap;
            let mut rhs = p.slope * desired;
            let mut diag = p.slope * p.slope;
            for &j in fan {
                let v = sites[j];
                let m = (v.n + p.n) * 0.5;
                let a = p.n.dot(m);
                rhs += a * m.dot((v.x - p.x) + v.n * v.offset);
                diag += a * a;
            }
            // Stay between the initial gap and the interpolated contact offset
            // in the local linear model. Never push a fitted contact farther away.
            let end = (desired / p.slope).clamp(-TRUST, TRUST);
            let step = (rhs / diag).clamp(end.min(0.), end.max(0.));
            change = change.max((step - p.offset).abs());
            sites[i].offset = step;
        }
        if change < 1e-8 {
            break;
        }
    }
    // Re-query after rounding. The closest triangle can change at an edge.
    for p in sites.iter_mut().filter(|p| p.free) {
        let mut accepted = false;
        for _ in 0..12 {
            let x = (p.x + p.n * p.offset).as_vec3().as_dvec3();
            let (q, n) = body.closest(x);
            let gap = x.distance(q);
            if (x - q).dot(n) > 0.
                && gap >= FLOOR
                && x.distance(p.x) <= TRUST
                && (gap - p.target).abs() <= (p.gap - p.target).abs()
            {
                accepted = true;
                break;
            }
            p.offset *= 0.5;
        }
        if !accepted || p.offset.abs() < 1e-7 {
            p.offset = 0.
        }
    }
}

fn validate(
    mesh: &mut GeneratedMesh,
    sites: &mut [Site],
    body: &BodySurface,
    report: &mut SurfaceReport,
) {
    for (v, s) in mesh.vertices.iter_mut().zip(sites.iter()) {
        v.position = (s.x + s.n * s.offset).as_vec3().to_array();
    }
    // Move corners in a fixed order. Each substep sweeps a tetrahedron.
    // Recheck after rollback since every moved sample can affect a whole fan.
    for _ in 0..8 {
        let surface = BodySurface::new(mesh);
        let mut bad = vec![false; sites.len()];
        for &ids in mesh.indices.as_chunks::<3>().0 {
            let old = ids.map(|i| sites[i as usize].x);
            let new = ids.map(|i| position(mesh, i));
            if old == new {
                continue;
            }
            let mut tri = old;
            let blocked = (0..3).any(|k| {
                if old[k] == new[k] {
                    return false;
                }
                let [a, b, c] = tri;
                tri[k] = new[k];
                // Bound projected area loss, even for skinny children.
                area(tri).dot(area(old)) < 0.9 * area(old).length_squared()
                    || body.blocks_step([a, b, c, new[k]], FLOOR)
            });
            if blocked || surface.nonincident_hit(ids, new) {
                for i in ids {
                    bad[i as usize] = true;
                }
            }
        }
        if !bad.contains(&true) {
            return;
        }
        for (i, failed) in bad.into_iter().enumerate() {
            if failed && sites[i].offset != 0. {
                sites[i].offset = 0.;
                mesh.vertices[i].position = sites[i].x.as_vec3().to_array();
                report.rejected_samples += 1;
            }
        }
    }
    for (p, v) in sites.iter().zip(&mut mesh.vertices) {
        if p.offset != 0. {
            report.rejected_samples += 1;
        }
        v.position = p.x.as_vec3().to_array();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GarmentVertex,
        skin_palette::{palette_mat4s, skin_point},
        generate_stocking_assets_for_body,
    };
    use glam::Vec3;
    use reachin_body::{BodySource, evaluate_pose};
    use reachin_core::{BuiltinMannequin, CutType, PoseParams, PosePreset, Recipe};

    fn strip(radius: f32, steps: usize) -> GeneratedMesh {
        let mut vertices = vec![];
        let mut indices = vec![];
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let (s, c) = ((t - 0.5) * 0.24).sin_cos();
            for y in [0., 0.02] {
                vertices.push(GarmentVertex {
                    position: [radius * s, y, radius * c],
                    normal: [s, 0., c],
                    weights: [1., 0., 0., 0.],
                    uv: [t, y],
                    ..bytemuck::Zeroable::zeroed()
                });
            }
            if k > 0 {
                let i = 2 * k as u32;
                indices.extend([i - 2, i, i + 1, i - 2, i + 1, i - 1]);
            }
        }
        GeneratedMesh {
            name: "cylinder".into(),
            vertices,
            indices,
            quads: vec![],
            squish_morph_deltas: vec![],
        }
    }
    #[test]
    fn cylinder_conforms_to_independent_dense_collider_and_locks_chart_boundaries() {
        let source = strip(0.0514, 1);
        let body = strip(0.05, 64);
        let plan = LinearSubdivisionPlan::new(&source.indices, 4, 2, Default::default()).unwrap();
        let linear = plan.apply_pair(&source, None).unwrap().0;
        let solved = plan
            .reconstruct_contact(&source, &body, &[true, true])
            .unwrap();
        let masked = plan
            .reconstruct_contact(&source, &body, &[true, false])
            .unwrap();
        assert_eq!(masked.report.free_samples, 3);
        assert_eq!(solved.report.free_samples, 9);
        assert_eq!(solved.report.moved_samples, 9);
        assert_eq!(solved.mesh.indices, linear.indices);
        let error = |v: &GarmentVertex| (v.position[0].hypot(v.position[2]) - 0.0514).abs();
        let mut before = 0.;
        let mut after = 0.;
        for ((a, b), c) in linear
            .vertices
            .iter()
            .zip(&solved.mesh.vertices)
            .zip(&masked.mesh.vertices)
        {
            assert_eq!(a.uv, b.uv);
            if a.uv[0] == 0. || a.uv[0] == 1. || a.uv[1] == 0. || a.uv[1] == 0.02 {
                assert_eq!(a.position, b.position);
            }
            if a.uv[1] >= a.uv[0] * 0.02 - 1e-7 {
                assert_eq!(a.position, c.position);
            }
            before += error(a);
            after += error(b);
        }
        assert!(after < before * 0.6, "{before} {after}");
        // On the central circumferential section, compare the direction change
        // of adjacent chords to the known cylinder, independent of the collider.
        let turn_error = |mesh: &GeneratedMesh| {
            let mut row: Vec<_> = mesh
                .vertices
                .iter()
                .filter(|v| (v.uv[1] - 0.01).abs() < 1e-6)
                .collect();
            row.sort_by(|a, b| a.uv[0].total_cmp(&b.uv[0]));
            assert_eq!(row.len(), 5);
            row.windows(3)
                .map(|w| {
                    let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(w[i].position));
                    ((b - a).angle_between(c - b) - 0.06).abs()
                })
                .sum::<f32>()
        };
        eprintln!(
            "cylinder radial sums {before} {after}, turn errors {} {}",
            turn_error(&linear),
            turn_error(&solved.mesh)
        );
        assert!(turn_error(&solved.mesh) < turn_error(&linear));
        assert!(plan.reconstruct_contact(&source, &body, &[]).is_err());
        assert!(
            plan.reconstruct_contact(&source, &strip(0.052, 64), &[true, true])
                .unwrap()
                .report
                .free_samples
                == 0
        );
    }

    #[test]
    fn interior_obstacle_and_nonincident_contact_reject_movement() {
        let mut mesh = strip(0.0514, 1);
        let tri = [DVec3::ZERO, DVec3::X, DVec3::Y];
        for (v, p) in mesh.vertices.iter_mut().zip([
            [0.2, 0.2, 0.00005],
            [0.3, 0.2, 0.00005],
            [0.3, 0.3, 0.00005],
            [0.2, 0.3, 0.00005],
        ]) {
            v.position = p;
        }
        let b = BodySurface::new(&mesh);
        assert!(b.blocks_step([tri[0], tri[1], tri[2], tri[2]], FLOOR));
        assert!(!b.blocks_step([tri[0], tri[1], tri[2], tri[2]], 1e-6));
        assert!(b.nonincident_hit([4, 5, 6], tri.map(|p| p + DVec3::Z * 0.00005)));
    }

    #[test]
    fn fitted_surface_mask_excludes_toe_box_welt_waist_and_open_boundaries() {
        use crate::generate_stocking_assets_with_provenance;
        for m in BuiltinMannequin::ALL {
            let body = BodySource::Bundled(m).load().unwrap();
            for (cut, open_toe) in [
                (CutType::Pantyhose, false),
                (CutType::ThighHigh, false),
                (CutType::ThighHigh, true),
                (CutType::KneeHigh, false),
            ] {
                let mut r = Recipe::default();
                r.pose.mannequin = m;
                r.silhouette.cut_type = cut;
                r.silhouette.s_end = r.default_s_end_for_cut(cut);
                r.silhouette.open_toe = open_toe;
                let (assets, provenance) = generate_stocking_assets_with_provenance(&r, body.as_ref());
                let src = &assets.lod0;
                let mask = build_fitted_surface_mask(
                    src,
                    &r.silhouette,
                    Some(&provenance.lod0_toe_cap_faces),
                );
                assert_eq!(mask.len(), src.tri_count());
                assert!(mask.contains(&true), "{m:?} {cut:?} {open_toe}");
                assert!(mask.contains(&false), "{m:?} {cut:?} {open_toe}");

                let parts = classify_lod0_faces(
                    src,
                    &r.silhouette,
                    Some(&provenance.lod0_toe_cap_faces),
                );
                for (fi, (&enabled, &part)) in mask.iter().zip(&parts).enumerate() {
                    if matches!(
                        part,
                        MaterialPartition::ToeBox
                            | MaterialPartition::Welt
                            | MaterialPartition::Waist
                    ) {
                        assert!(!enabled, "{m:?} {cut:?} {open_toe} face {fi} ({part:?})");
                    }
                    if provenance.lod0_toe_cap_faces.get(fi).copied().unwrap_or(false) {
                        assert!(!enabled, "{m:?} {cut:?} {open_toe} toe cap face {fi}");
                    }
                }

                // Every open boundary face (welded incidence == 1) must be excluded.
                let mut edge_counts: HashMap<[i64; 6], usize> = HashMap::new();
                let quant = |p: [f32; 3]| p.map(|x| (f64::from(x) / f64::from(STYLE_WELD_TOLERANCE)).round() as i64);
                let edge_key = |a: [i64; 3], b: [i64; 3]| {
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
                };
                for tri in src.indices.as_chunks::<3>().0 {
                    let q = tri.map(|i| quant(src.vertices[i as usize].position));
                    for (a, b) in [(q[0], q[1]), (q[1], q[2]), (q[2], q[0])] {
                        *edge_counts.entry(edge_key(a, b)).or_insert(0) += 1;
                    }
                }
                for (fi, tri) in src.indices.as_chunks::<3>().0.iter().enumerate() {
                    let q = tri.map(|i| quant(src.vertices[i as usize].position));
                    let touches_open = [(q[0], q[1]), (q[1], q[2]), (q[2], q[0])]
                        .into_iter()
                        .any(|(a, b)| edge_counts[&edge_key(a, b)] == 1);
                    if touches_open {
                        assert!(!mask[fi], "{m:?} {cut:?} {open_toe} open-boundary face {fi}");
                    }
                }
                if open_toe {
                    let has_open_edge = edge_counts.values().any(|&c| c == 1);
                    assert!(has_open_edge, "{m:?} {cut:?}: open-toe mesh should have open boundary edges");
                }
            }
        }
    }

    #[test]
    #[ignore = "full connected leg surfaces, run in release mode"]
    fn connected_pose_envelope() {
        for m in BuiltinMannequin::ALL {
            let body = BodySource::Bundled(m).load().unwrap();
            let mut r = Recipe::default();
            r.pose.mannequin = m;
            r.silhouette.cut_type = CutType::Pantyhose;
            r.silhouette.s_end = 0.90;
            r.silhouette.thigh_squish = 0.;
            r.silhouette.open_toe = false;
            let assets = generate_stocking_assets_for_body(&r, body.as_ref());
            let src = &assets.lod0;
            let mask: Vec<_> = src
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|f| {
                    f.iter().all(|&i| {
                        let v = src.vertices[i as usize];
                        (0.13..0.46).contains(&v.s_param) && v.position[1] > 0.20
                    })
                })
                .collect();
            let plan =
                LinearSubdivisionPlan::new(&src.indices, src.vertex_count(), 2, Default::default())
                    .unwrap();
            for preset in [
                PosePreset::APose,
                PosePreset::Squat,
                PosePreset::SeatedCrossed,
                PosePreset::HighHeel,
            ] {
                let pose = PoseParams {
                    preset,
                    ..Default::default()
                };
                let pal = palette_mat4s(&evaluate_pose(body.skeleton(), &pose, 0.));
                let posed = |mesh: &GeneratedMesh| {
                    let mut out = mesh.clone();
                    out.squish_morph_deltas.clear(); // Static snapshot only.
                    for v in &mut out.vertices {
                        v.position =
                            skin_point(Vec3::from(v.position), &v.joints, &v.weights, &pal)
                                .to_array();
                    }
                    crate::mesh_types::recompute_smooth_normals(&mut out);
                    out
                };
                let source = posed(src);
                let collider = posed(&assets.body_preview);
                let start = std::time::Instant::now();
                let solved = plan.reconstruct_contact(&source, &collider, &mask).unwrap();
                let report = solved.report;
                eprintln!("{m:?} {preset:?} {:?} {report:?}", start.elapsed());
                assert!(report.moved_samples > 1000 && report.max_move_m <= TRUST);
                assert!(report.gap_rms_after_m < report.gap_rms_before_m);
                let linear = plan.apply_pair(&source, None).unwrap().0;
                let tree = BodySurface::new(&collider);
                let surface = BodySurface::new(&solved.mesh);
                let baseline = BodySurface::new(&linear);
                let mut forward = [Vec::new(), Vec::new()];
                let mut reverse = [Vec::new(), Vec::new()];
                let mut min_ratio = 1.0_f64;
                for (&ids, r) in linear
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(plan.reference_triangles())
                {
                    let a = ids.map(|i| position(&linear, i));
                    let b = ids.map(|i| position(&solved.mesh, i));
                    if mask[r.source_triangle as usize] {
                        let center = |t: [DVec3; 3]| (t[0] + t[1] + t[2]) / 3.;
                        let q = tree.closest(center(a)).0;
                        for (k, (triangle, shell)) in
                            [(a, &baseline), (b, &surface)].into_iter().enumerate()
                        {
                            let p = center(triangle);
                            forward[k].push(p.distance(tree.closest(p).0) * 1000.);
                            reverse[k].push(q.distance(shell.closest(q).0) * 1000.);
                        }
                    }
                    if a != b {
                        min_ratio = min_ratio.min(area(b).length() / area(a).length());
                        assert!(mask[r.source_triangle as usize]);
                        assert!(area(a).dot(area(b)) > 0.);
                        assert!(!tree.intersects_triangle(b.map(|p| p.as_vec3())));
                        assert!(!surface.nonincident_hit(ids, b));
                    }
                }
                let stats = |mut values: Vec<f64>| {
                    values.sort_unstable_by(f64::total_cmp);
                    [values[values.len() / 2], values[values.len() * 95 / 100]]
                };
                eprintln!(
                    "forward {:?} reverse {:?} min area ratio {min_ratio}",
                    forward.map(stats),
                    reverse.map(stats)
                );
                assert!(min_ratio >= 0.9);
            }
        }
    }
}
