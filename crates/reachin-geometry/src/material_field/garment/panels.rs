//! Bounded toe and saddle charts shared by all incident faces and all
//! surviving roots. Each is an engineering projection with explicit seams.
use super::*;

pub(super) struct Saddle {
    centre: DVec3,
    half_width: f64,
    height: f64,
}

// The bundled body includes a horizontal closing fan at the waist.
// Isolate its projection so it cannot cover the saddle a second time.
fn waist_cap(vs: [Seed; 3]) -> bool {
    vs.iter().any(|v| v.hub)
}
impl Saddle {
    pub fn new(mesh: &GeneratedMesh) -> Option<Self> {
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = -lo;
        for v in mesh.vertices.iter().filter(|v| v.s_param > 0.55) {
            let p = DVec3::from(v.position.map(f64::from));
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let span = hi - lo;
        if !span.is_finite() || span.min_element() <= 1e-9 {
            return None;
        }
        let mut centre = (hi + lo) * 0.5;
        // Centre the azimuthal projection inside the pelvis. The upward
        // pole is outside the saddle; the waist closure has a separate chart.
        centre.y = hi.y - span.y * 0.48;
        Some(Self {
            centre,
            half_width: span.x * 0.51,
            height: span.y,
        })
    }

    fn initial(&self, p: DVec3) -> DVec2 {
        let d = (p - self.centre).normalize();
        DVec2::splat(0.5) + DVec2::new(d.x, d.z) * (0.5 / (2. * (1. - d.y)).sqrt())
    }

    // Smooth the annular waist and saddle together; constrain the two
    // leg interfaces and the rim. Only constructor copies share neighbours.
    pub fn smooth(
        &self,
        assets: &StockingAssetSet,
        prov: &crate::AssetProvenance,
        seeds: &mut [Seed],
        roots: &[usize],
    ) {
        let mesh = &assets.lod0;
        let mut incidence = vec![0usize; seeds.len()];
        for &i in &mesh.indices {
            incidence[roots[i as usize]] += 1;
        }
        for (v, &i) in seeds.iter_mut().zip(roots) {
            v.hub = v.s > 0.94 && incidence[i] >= 16;
        }
        let mut neighbours = vec![Vec::new(); seeds.len()];
        let mut fixed = vec![false; seeds.len()];
        let mut uv: Vec<_> = seeds.iter().map(|v| self.initial(v.p)).collect();
        for t in mesh.indices.as_chunks::<3>().0 {
            let ids = t.map(|i| roots[i as usize]);
            let vs = ids.map(|i| seeds[i]);
            if waist_cap(vs) {
                for i in ids {
                    fixed[i] = true;
                }
            } else {
                for i in ids {
                    if seeds[i].shared {
                        neighbours[i].extend(ids.into_iter().filter(|&j| j != i));
                    }
                }
            }
        }
        for (i, v) in seeds.iter().enumerate() {
            if v.s > 0.78 && !v.hub {
                let origin = DVec2::splat(0.5);
                let d = uv[i] - origin;
                let t = ((v.s - 0.78) / 0.22).clamp(0., 1.);
                let radius = if fixed[i] { 0.49 } else { 0.32 + 0.15 * t };
                let blend = if fixed[i] { 1. } else { (t * 3.).min(1.) };
                uv[i] = origin + d.lerp(d.normalize_or_zero() * radius, blend);
            }
        }
        let mut free = Vec::new();
        for (i, row) in neighbours.iter_mut().enumerate() {
            if row.is_empty() || fixed[i] {
                continue;
            }
            row.sort_unstable();
            row.dedup();
            free.push(i);
        }
        for _ in 0..3 {
            let mut change = 0f64;
            for &i in &free {
                let avg = neighbours[i].iter().map(|&j| uv[j]).sum::<DVec2>()
                    / neighbours[i].len() as f64;
                let delta = avg - uv[i];
                change = change.max(delta.length_squared());
                uv[i] += delta * 0.5;
            }
            if change < 1e-20 {
                break;
            }
        }
        untangle(assets, prov, seeds, roots, &mut uv);
        for (v, &i) in seeds.iter_mut().zip(roots) {
            if uv[i].is_finite() {
                v.saddle = Some(uv[i]);
            }
        }
    }

    pub fn project(
        &self,
        seed: [Seed; 3],
        key: &AssetRef,
        recipe: &Recipe,
    ) -> Result<Coverage, Missing> {
        if waist_cap(seed) {
            let uv = seed.map(|v| {
                let d = v.p - self.centre;
                DVec2::splat(0.5) + DVec2::new(d.x, d.z) * (0.5 / self.half_width)
            });
            return shared(
                Owner::SharedCrotch,
                "waist-cap",
                uv,
                [self.half_width * 2000.; 2],
                key,
                recipe,
            );
        }
        let uv = seed.map(|v| v.saddle.unwrap_or_else(|| self.initial(v.p)));
        shared(
            Owner::SharedCrotch,
            "saddle",
            uv,
            [self.half_width * 2000., self.height * 2000.],
            key,
            recipe,
        )
    }
}

pub(super) fn toe(
    side: LegSide,
    seed: [Seed; 3],
    key: &AssetRef,
    recipe: &Recipe,
) -> Result<Coverage, Missing> {
    let uv = seed.map(|v| {
        // A rebuilt triangle may include the first ring outside the disk.
        let d = v.tip.unwrap_or_else(|| {
            DVec2::from_angle(v.turn * std::f64::consts::TAU) * (1. + (v.s - 0.008) / 0.14)
        });
        DVec2::splat(0.5) + d * 0.35
    });
    let diameter = recipe.industrial.relaxed_circumference_mm / std::f64::consts::PI;
    shared(
        Owner::Toe(product_side(side)),
        "toe-disk",
        uv,
        [diameter / 0.7; 2],
        key,
        recipe,
    )
}

fn shared(
    owner: Owner,
    label: &str,
    uv: [DVec2; 3],
    size: [f64; 2],
    key: &AssetRef,
    recipe: &Recipe,
) -> Result<Coverage, Missing> {
    let counts = [
        recipe.industrial.wales_per_cm,
        recipe.industrial.courses_per_cm,
    ];
    let counts = [0, 1].map(|i| (size[i] * counts[i] / 10.).round().max(1.) as u32);
    let chart = PatchChart::new(
        Identity {
            piece_id: "garment".into(),
            chart_id: label.into(),
            mapping_version: 3,
            rest_pattern: key.clone(),
            owner,
        },
        counts,
        size,
    )
    .map_err(|_| Missing::InvalidChart)?;
    let corner = |p: DVec2| {
        chart
            .from_indices([p.x * f64::from(counts[0]), p.y * f64::from(counts[1])])
            .map_err(|_| Missing::InvalidChart)
    };
    let c = [corner(uv[0])?, corner(uv[1])?, corner(uv[2])?];
    chart
        .lookup(&c, [1., 0., 0.], UParity::Native)
        .map_err(|_| Missing::Singular)?;
    Ok(Coverage::Panel(Box::new(c)))
}

// Keep one set of addresses for all budgets. Every triangle constrains the
// same LOD0 variables, including triangles that only exist after collapse.
fn untangle(
    assets: &StockingAssetSet,
    prov: &crate::AssetProvenance,
    seeds: &[Seed],
    roots: &[usize],
    uv: &mut [DVec2],
) {
    let mut triangles = Vec::new();
    let mut groups = Vec::new();
    for (mesh, map) in [
        (&assets.lod0, None),
        (&assets.lod1, prov.lod1.as_ref()),
        (&assets.lod2, prov.lod2.as_ref()),
    ] {
        let mut ids = vec![None; mesh.vertices.len()];
        if let Some(map) = map {
            for (i, d) in map.vertex_destinations.iter().enumerate() {
                if let Some(d) = d
                    && d.exact
                {
                    ids[d.vertex as usize] = Some(roots[i]);
                }
            }
        } else if std::ptr::eq(mesh, &assets.lod0) {
            for (dst, &root) in ids.iter_mut().zip(roots) {
                *dst = Some(root);
            }
        } else {
            continue;
        }
        let start = triangles.len();
        for t in mesh.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = t.map(|j| ids[j as usize]) else {
                continue;
            };
            let tri = [a, b, c];
            let v = tri.map(|i| seeds[i]);
            if !v.iter().any(|p| p.shared)
                || waist_cap(v)
                || !tri.iter().all(|&i| uv[i].is_finite())
            {
                continue;
            }
            triangles.push(tri);
        }
        groups.push(start..triangles.len());
    }
    let area = |[a, b, c]: [DVec2; 3]| (b - a).perp_dot(c - a);
    let sign = triangles
        .iter()
        .map(|t| area(t.map(|i| uv[i])).signum())
        .sum::<f64>()
        .signum();
    let origin = uv.to_vec();
    for iteration in 0..120 {
        let mut changed = false;
        for &tri in &triangles {
            let [a, b, c] = tri.map(|i| uv[i]);
            let scale =
                (a - b).length_squared() + (b - c).length_squared() + (c - a).length_squared();
            let deficit = scale * 0.012 - sign * area([a, b, c]);
            if deficit <= 1e-12 {
                continue;
            }
            let gradient = [(c - b).perp(), (a - c).perp(), (b - a).perp()];
            for (i, d) in tri.into_iter().zip(gradient) {
                let step = d * (sign * deficit / scale);
                let offset = (uv[i] + step - origin[i]).clamp_length_max(0.04);
                uv[i] = (origin[i] + offset).clamp(DVec2::ZERO, DVec2::ONE);
            }
            changed = true;
        }
        if !changed || iteration % 8 == 7 {
            for group in &groups {
                changed |= separate(&triangles[group.clone()], uv, &origin);
            }
        }
        if !changed {
            break;
        }
    }
}

// Orientation alone cannot prevent two disconnected boundaries crossing.
// Sweep in U, then separate overlapping interiors along the shallowest axis.
// Shared corners stay fixed. The next iteration restores incident areas.
fn separate(tris: &[[usize; 3]], uv: &mut [DVec2], origin: &[DVec2]) -> bool {
    let mut boxes: Vec<_> = tris
        .iter()
        .map(|&ids| {
            let [a, b, c] = ids.map(|i| uv[i]);
            (a.min(b).min(c), a.max(b).max(c), ids)
        })
        .collect();
    boxes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let mut changed = false;
    for (k, &(lo, hi, t)) in boxes.iter().enumerate() {
        for &(l, h, u) in &boxes[k + 1..] {
            if l.x >= hi.x {
                break;
            }
            if l.y >= hi.y || h.y <= lo.y || t.iter().filter(|i| u.contains(i)).count() >= 2 {
                continue;
            }
            let mut best = f64::INFINITY;
            let mut push = DVec2::ZERO;
            for ids in [t, u] {
                for i in 0..3 {
                    let n = (uv[ids[i]] - uv[ids[(i + 1) % 3]])
                        .perp()
                        .normalize_or_zero();
                    let a = t.map(|j| n.dot(uv[j]));
                    let b = u.map(|j| n.dot(uv[j]));
                    let min = |v: [f64; 3]| v.into_iter().fold(f64::INFINITY, f64::min);
                    let max = |v: [f64; 3]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
                    for (gap, dir) in [(max(a) - min(b), -n), (max(b) - min(a), n)] {
                        if gap < best {
                            best = gap;
                            push = dir;
                        }
                    }
                }
            }
            if best <= 1e-13 {
                continue;
            }
            for (ids, other, dir) in [(t, u, push), (u, t, -push)] {
                for i in ids {
                    if !other.contains(&i) {
                        let delta = uv[i] - origin[i] + dir * (0.51 * best + 1e-7);
                        uv[i] = (origin[i] + delta.clamp_length_max(0.04))
                            .clamp(DVec2::ZERO, DVec2::ONE);
                    }
                }
            }
            changed = true;
        }
    }
    changed
}
