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
    let [p, q, r] = vs.map(|v| v.p);
    vs.iter().all(|v| v.s > 0.94) && (q - p).cross(r - p).normalize().y.abs() > 0.7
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
    pub fn smooth(&self, mesh: &GeneratedMesh, seeds: &mut [Seed], roots: &[usize]) {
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
        for (v, &i) in seeds.iter_mut().zip(roots) {
            if v.shared && uv[i].is_finite() {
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
            mapping_version: 2,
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
