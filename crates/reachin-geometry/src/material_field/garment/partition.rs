use super::*;

#[derive(Clone, Copy)]
pub(super) struct Seed {
    pub side: Option<LegSide>,
    pub p: DVec3,
    pub s: f64,
    pub turn: f64,
    pub cap: bool,
    pub hub: bool,
    pub tip: Option<DVec2>,
    pub saddle: Option<DVec2>,
    pub toe: bool,
    pub shared: bool,
}

// Estimate a reference centreline from the per-side fitted shell. Empty
// slices interpolate between measured neighbours. The axis is the mesher's
// longitudinal parameter, not a post-skin world Y or a texture coordinate.
pub(super) fn seed_mesh(mesh: &GeneratedMesh) -> Vec<Seed> {
    const N: usize = 32;
    let mut bins = [[(DVec2::ZERO, 0usize); N]; 2];
    let mut seeds: Vec<_> = mesh
        .vertices
        .iter()
        .map(|v| {
            let side = bind_leg(v);
            let p = DVec3::from(v.position.map(f64::from));
            let s = f64::from(v.s_param);
            Seed {
                side,
                p,
                s,
                turn: f64::NAN,
                cap: false,
                hub: false,
                tip: None,
                saddle: None,
                toe: false,
                shared: false,
            }
        })
        .collect();
    fill_owners(mesh, &mut seeds);
    for v in &seeds {
        if let Some(side) = v.side {
            let bin = &mut bins[usize::from(side == LegSide::Right)]
                [((v.s * N as f64) as usize).min(N - 1)];
            bin.0 += DVec2::new(v.p.x, v.p.z);
            bin.1 += 1;
        }
    }
    for v in &mut seeds {
        let Some(side) = v.side else {
            continue;
        };
        let row = &bins[usize::from(side == LegSide::Right)];
        let f = (v.s * N as f64 - 0.5).clamp(0., (N - 1) as f64);
        let before = (0..=f.floor() as usize).rev().find(|&i| row[i].1 > 0);
        let after = (f.ceil() as usize..N).find(|&i| row[i].1 > 0);
        let centre = |i: usize| row[i].0 / row[i].1 as f64;
        let c = match (before, after) {
            (Some(a), Some(b)) if a != b => {
                centre(a).lerp(centre(b), (f - a as f64) / (b - a) as f64)
            }
            (Some(i), _) | (_, Some(i)) => centre(i),
            _ => continue,
        };
        let d = DVec2::new(v.p.x, v.p.z) - c;
        if d.length_squared() > 1e-20 {
            let x = if side == LegSide::Left { d.x } else { -d.x };
            v.turn = (x.atan2(d.y) / std::f64::consts::TAU).rem_euclid(1.);
        }
    }
    seeds
}

#[derive(Clone, Copy)]
struct Point {
    w: DVec3,
    s: f64,
}

fn cut(input: &[Point], edge: f64, above: bool) -> Vec<Point> {
    let mut out = Vec::new();
    for (i, &p) in input.iter().enumerate() {
        let q = input[(i + 1) % input.len()];
        if (above && p.s >= edge) || (!above && p.s <= edge) {
            out.push(p);
        }
        if (p.s < edge && q.s > edge) || (p.s > edge && q.s < edge) {
            let t = (edge - p.s) / (q.s - p.s);
            out.push(Point {
                w: p.w.lerp(q.w, t),
                s: edge,
            });
        }
    }
    out
}

pub(super) fn split(seed: [Seed; 3], side: LegSide, bands: &[Band]) -> Result<Vec<Piece>, Missing> {
    let mut u = seed.map(|v| v.turn);
    if !u.iter().all(|x| x.is_finite()) {
        return Err(Missing::UnstableTurn);
    }
    let span = |a: [f64; 3]| {
        a.into_iter().fold(f64::NEG_INFINITY, f64::max)
            - a.into_iter().fold(f64::INFINITY, f64::min)
    };
    if span(u) > 0.5 {
        for x in &mut u {
            if *x < 0.5 {
                *x += 1.;
            }
        }
    }
    if span(u) >= 0.5 {
        return Err(Missing::UnstableTurn);
    }
    let turns = DVec3::from_array(u);
    let src = [0, 1, 2].map(|i| Point {
        w: [DVec3::X, DVec3::Y, DVec3::Z][i],
        s: seed[i].s,
    });
    let mut pieces = Vec::new();
    let mut area = 0.;
    for (chart, b) in bands.iter().enumerate().filter(|(_, b)| b.side == side) {
        let poly = cut(&cut(&src, b.low, true), b.high, false);
        let d = b.chart.rest().dimensions;
        let corner = |p: Point| {
            let t = ((p.s - b.low) / (b.high - b.low)).clamp(0., 1.);
            b.chart
                .from_declared_rest_mm(
                    turns.dot(p.w) * d.circumference_mm,
                    d.start_mm + t * d.length_mm,
                )
                .map_err(|_| Missing::InvalidChart)
        };
        for i in 2..poly.len() {
            let pts = [poly[0], poly[i - 1], poly[i]];
            let w = pts.map(|p| p.w);
            let fraction = w[0].dot(w[1].cross(w[2]));
            if fraction <= 1e-14 {
                continue;
            }
            let reference = TriangleReference {
                patch: PatchKind::SingleLegRegion,
                corners: [corner(pts[0])?, corner(pts[1])?, corner(pts[2])?],
            };
            b.chart
                .lookup(&reference, [1., 0., 0.], UParity::Native)
                .map_err(|_| Missing::Singular)?;
            area += fraction;
            pieces.push(Piece {
                chart,
                barycentric: w,
                reference,
            });
        }
    }
    if (area - 1.).abs() > 1e-9 {
        return Err(Missing::InvalidChart);
    }
    Ok(pieces)
}

// Resolve pelvis-only weights at a cropped cuff only if the entire
// unlabelled connected component has exactly one adjacent bind owner.
// No spatial welding or propagation across a shared left/right boundary.
fn fill_owners(mesh: &GeneratedMesh, seeds: &mut [Seed]) {
    let mut neighbours = vec![Vec::new(); seeds.len()];
    for t in mesh.indices.as_chunks::<3>().0 {
        for &id in t {
            if seeds[id as usize].side.is_none() {
                neighbours[id as usize].extend(t.iter().map(|&j| j as usize));
            }
        }
    }
    let mut seen = vec![false; seeds.len()];
    for start in 0..seeds.len() {
        if seen[start] || seeds[start].side.is_some() {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let mut component = Vec::new();
        let mut owners = 0u8;
        while let Some(i) = stack.pop() {
            component.push(i);
            for &j in &neighbours[i] {
                match seeds[j].side {
                    Some(LegSide::Left) => owners |= 1,
                    Some(LegSide::Right) => owners |= 2,
                    None if !seen[j] => {
                        seen[j] = true;
                        stack.push(j);
                    }
                    None => {}
                }
            }
        }
        if owners == 3 {
            for i in component {
                seeds[i].shared = true;
            }
        } else if owners == 1 || owners == 2 {
            for i in component {
                seeds[i].side = Some(if owners == 1 {
                    LegSide::Left
                } else {
                    LegSide::Right
                });
            }
        }
    }
}
