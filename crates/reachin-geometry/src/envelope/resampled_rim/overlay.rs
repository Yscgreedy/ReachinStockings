use super::{PatchOverlay, REL_LEDGER_LIMIT};
use crate::SourceFaceReference;
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, BTreeSet};

const AREA_EPS: f64 = 1e-18;
const CLIP_EPS: f64 = 1e-17;
pub(super) type Chart = BTreeMap<u32, DVec2>;

fn cross(a: DVec2, b: DVec2) -> f64 {
    a.perp_dot(b)
}
fn side(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    cross(b - a, c - a)
}
fn polygon_area(poly: &[DVec2]) -> f64 {
    if poly.len() < 3 {
        return 0.;
    }
    let p = poly[0];
    (1..poly.len() - 1)
        .map(|i| cross(poly[i] - p, poly[i + 1] - p))
        .sum::<f64>()
        * 0.5
}
fn points(tri: [u32; 3], chart: &Chart) -> [DVec2; 3] {
    tri.map(|v| chart[&v])
}

fn bary(p: DVec2, tri: [DVec2; 3]) -> Result<[f64; 3], &'static str> {
    let total = side(tri[0], tri[1], tri[2]);
    if total.abs() <= AREA_EPS {
        return Err("degenerate chart triangle");
    }
    let w = [
        side(tri[1], tri[2], p) / total,
        side(tri[2], tri[0], p) / total,
        side(tri[0], tri[1], p) / total,
    ];
    if w.iter().any(|x| !(-1e-9..=1. + 1e-9).contains(x))
        || (w.iter().sum::<f64>() - 1.).abs() > 1e-9
    {
        return Err("overlay point outside source triangle");
    }
    Ok(w)
}

fn clip_triangle(mut poly: Vec<DVec2>, tri: [DVec2; 3]) -> Vec<DVec2> {
    let sign = side(tri[0], tri[1], tri[2]).signum();
    for i in 0..3 {
        if poly.is_empty() {
            break;
        }
        let a = tri[i];
        let b = tri[(i + 1) % 3];
        let input = std::mem::take(&mut poly);
        let mut prev = *input.last().unwrap();
        let mut dprev = sign * side(a, b, prev);
        for p in input {
            let dp = sign * side(a, b, p);
            let prev_in = dprev >= 0.;
            let in_ = dp >= 0.;
            if prev_in != in_ {
                let t = dprev / (dprev - dp);
                poly.push(prev.lerp(p, t));
            }
            if in_ {
                poly.push(p);
            }
            prev = p;
            dprev = dp;
        }
    }
    poly
}

fn crossing(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let ds = [side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b)];
    if ds[0] * ds[1] < 0. && ds[2] * ds[3] < 0. {
        return true;
    }
    let on = |p: DVec2, a: DVec2, b: DVec2, s: f64| {
        s.abs() <= CLIP_EPS && (p - a).dot(p - b) <= CLIP_EPS
    };
    on(c, a, b, ds[0]) || on(d, a, b, ds[1]) || on(a, c, d, ds[2]) || on(b, c, d, ds[3])
}

fn simple(boundary: &[u32], chart: &Chart) -> bool {
    if boundary.len() < 3
        || boundary.iter().copied().collect::<BTreeSet<_>>().len() != boundary.len()
    {
        return false;
    }
    for i in 0..boundary.len() {
        let a = chart[&boundary[i]];
        let b = chart[&boundary[(i + 1) % boundary.len()]];
        if (a - b).length_squared() <= AREA_EPS {
            return false;
        }
        for j in i + 1..boundary.len() {
            if j == i + 1 || (i == 0 && j == boundary.len() - 1) {
                continue;
            }
            let c = chart[&boundary[j]];
            let d = chart[&boundary[(j + 1) % boundary.len()]];
            if crossing(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

pub(super) fn triangulate(
    mut boundary: Vec<u32>,
    chart: &Chart,
    sign: f64,
) -> Result<Vec<[u32; 3]>, &'static str> {
    if !simple(&boundary, chart)
        || polygon_area(&boundary.iter().map(|v| chart[v]).collect::<Vec<_>>()) * sign <= AREA_EPS
    {
        return Err("non-simple or reversed patch domain");
    }
    let mut out = Vec::new();
    while boundary.len() > 3 {
        let mut ear = None;
        for i in 0..boundary.len() {
            let tri = [
                boundary[(i + boundary.len() - 1) % boundary.len()],
                boundary[i],
                boundary[(i + 1) % boundary.len()],
            ];
            let p = points(tri, chart);
            if side(p[0], p[1], p[2]) * sign <= AREA_EPS {
                continue;
            }
            if boundary.iter().any(|v| {
                !tri.contains(v)
                    && (0..3).all(|k| side(p[k], p[(k + 1) % 3], chart[v]) * sign >= -CLIP_EPS)
            }) {
                continue;
            }
            if ear
                .as_ref()
                .is_none_or(|(_, t): &(usize, [u32; 3])| boundary[i] < t[1])
            {
                ear = Some((i, tri));
            }
        }
        let (i, tri) = ear.ok_or("no strict ear preserving all retained vertices")?;
        out.push(tri);
        boundary.remove(i);
    }
    let tri: [u32; 3] = boundary.try_into().map_err(|_| "bad final triangle")?;
    let p = points(tri, chart);
    if side(p[0], p[1], p[2]) * sign <= AREA_EPS {
        return Err("degenerate final ear");
    }
    out.push(tri);
    Ok(out)
}

fn check_partition(tris: &[[u32; 3]], chart: &Chart, sign: f64) -> Result<Vec<f64>, &'static str> {
    let mut area = Vec::new();
    for (i, &t) in tris.iter().enumerate() {
        let p = points(t, chart);
        let a = polygon_area(&p) * sign;
        if a <= AREA_EPS {
            return Err("folded or degenerate material chart");
        }
        for j in 0..i {
            let q = points(tris[j], chart);
            let overlap = polygon_area(&clip_triangle(p.to_vec(), q)).abs();
            if overlap > a.min(area[j]) * REL_LEDGER_LIMIT {
                return Err("overlapping chart triangles");
            }
        }
        area.push(a);
    }
    Ok(area)
}

fn relative(a: f64, b: f64) -> f64 {
    (a - b).abs() / a.abs().max(f64::MIN_POSITIVE)
}

pub(super) struct OverlayResult {
    pub per_face: Vec<Vec<PatchOverlay>>,
    pub old_a0: f64,
    pub new_a0: f64,
    pub max_error_m: [f64; 4],
}

pub(super) fn verify(
    old: &[(usize, [u32; 3])],
    new: &[[u32; 3]],
    chart: &Chart,
    layers: &[&[DVec3]; 4],
    sources: &[SourceFaceReference],
    sign: f64,
) -> Result<OverlayResult, &'static str> {
    let old_tris: Vec<_> = old.iter().map(|(_, t)| *t).collect();
    let oa = check_partition(&old_tris, chart, sign)?;
    let na = check_partition(new, chart, sign)?;
    let old_a0 = oa.iter().sum();
    let new_a0 = na.iter().sum();
    if relative(old_a0, new_a0) > REL_LEDGER_LIMIT {
        return Err("reference area changed");
    }
    let mut old_covered = vec![0.; old.len()];
    let mut new_covered = vec![0.; new.len()];
    let mut per_face = vec![Vec::new(); new.len()];
    let mut max_error_m = [0_f64; 4];
    for (i, &(ordinal, ot)) in old.iter().enumerate() {
        let op = points(ot, chart);
        for (j, &nt) in new.iter().enumerate() {
            let np = points(nt, chart);
            let poly = clip_triangle(op.to_vec(), np);
            let a = polygon_area(&poly).abs();
            if a <= AREA_EPS {
                continue;
            }
            old_covered[i] += a;
            new_covered[j] += a;
            let mut old_weights = Vec::new();
            let mut new_weights = Vec::new();
            let source = sources[ordinal];
            let mut source_weights = Vec::new();
            for p in poly {
                let w = bary(p, op)?;
                let v = bary(p, np)?;
                for k in 0..4 {
                    let lift = |t: [u32; 3], weights: [f64; 3]| -> DVec3 {
                        t.into_iter()
                            .zip(weights)
                            .map(|(i, w)| layers[k][i as usize] * w)
                            .sum()
                    };
                    max_error_m[k] = max_error_m[k].max(lift(ot, w).distance(lift(nt, v)));
                }
                let composed: [f64; 3] =
                    std::array::from_fn(|k| (0..3).map(|i| w[i] * source.barycentric[i][k]).sum());
                if composed.iter().any(|x| !(-1e-9..=1. + 1e-9).contains(x))
                    || (composed.iter().sum::<f64>() - 1.).abs() > 1e-9
                {
                    return Err("invalid overlay source composition");
                }
                source_weights.push(composed);
                old_weights.push(w);
                new_weights.push(v);
            }
            per_face[j].push(PatchOverlay {
                old_face: ordinal,
                source_triangle: source.source_triangle,
                source_vertices: source.source_vertices,
                source_weights,
                reference_area_m2: a,
                old_weights,
                new_weights,
            });
        }
    }
    if oa
        .iter()
        .zip(old_covered)
        .any(|(&a, b)| relative(a, b) > REL_LEDGER_LIMIT)
        || na
            .iter()
            .zip(new_covered)
            .any(|(&a, b)| relative(a, b) > REL_LEDGER_LIMIT)
    {
        return Err("incomplete old or new material overlay");
    }
    Ok(OverlayResult {
        per_face,
        old_a0,
        new_a0,
        max_error_m,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_or_folded_material_triangles_refuse() {
        let chart = Chart::from([
            (0, DVec2::ZERO),
            (1, DVec2::X),
            (2, DVec2::Y),
            (3, DVec2::ZERO),
            (4, DVec2::X),
            (5, DVec2::Y),
        ]);
        assert!(check_partition(&[[0, 1, 2], [3, 4, 5]], &chart, 1.).is_err());
        assert!(check_partition(&[[0, 2, 1]], &chart, 1.).is_err());
    }

    #[test]
    fn bowtie_domain_is_not_triangulated() {
        let chart = Chart::from([
            (0, DVec2::ZERO),
            (1, DVec2::ONE),
            (2, DVec2::Y),
            (3, DVec2::X),
        ]);
        assert!(triangulate(vec![0, 1, 2, 3], &chart, 1.).is_err());
    }
}
