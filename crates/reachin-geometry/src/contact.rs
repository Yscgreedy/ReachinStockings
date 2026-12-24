//! Static normal displacement above the mesher's collision envelope, in metres.
//! Frozen in-plane tension gives a convex, unilateral membrane subproblem.
use crate::{GeneratedMesh, strain::triangle};
use glam::{Vec2, Vec3};
use reachin_core::{strain::Reference, tension::Table};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Contact {
    pub gap: Vec<f32>,
    pub iterations: usize,
    pub residual_m: f32,
}

#[derive(Default, Clone)]
struct Node {
    p: Vec3,
    n: Vec3,
    edges: Vec<(usize, f32)>,
    pinned: bool,
}

fn equilibrate(nodes: &[Node]) -> Option<Contact> {
    let mut gap = vec![0.; nodes.len()];
    for iterations in 1..=256 {
        let mut residual = 0f32;
        for (i, v) in nodes.iter().enumerate() {
            if v.pinned {
                continue;
            }
            let mut sum = 0.;
            let mut diag = 0.;
            // Exact coordinate minimum of sum w_ij |p_i + h_i n_i - p_j - h_j n_j|².
            for &(j, w) in &v.edges {
                let b = &nodes[j];
                sum += w * v.n.dot((b.p - v.p) + gap[j] * b.n);
                diag += w;
            }
            if diag <= 0. {
                continue;
            }
            let next = (sum / diag).clamp(0., 0.012);
            if !next.is_finite() {
                return None;
            }
            residual = residual.max((next - gap[i]).abs());
            gap[i] = next;
        }
        if residual < 0.000005 {
            return Some(Contact {
                gap,
                iterations,
                residual_m: residual,
            });
        }
    }
    None
}

pub fn solve(mesh: &mut GeneratedMesh, r: Reference, table: &Table) -> Option<Contact> {
    let mut ids = HashMap::new();
    let mut nodes = Vec::<Node>::new();
    let map: Vec<_> = mesh
        .vertices
        .iter()
        .map(|v| {
            let key = v.position.map(|x| (x * 1e6).round() as i32);
            let i = *ids.entry(key).or_insert_with(|| {
                nodes.push(Node {
                    p: v.position.into(),
                    ..Default::default()
                });
                nodes.len() - 1
            });
            nodes[i].n += Vec3::from_array(v.normal);
            i
        })
        .collect();
    for v in &mut nodes {
        v.n = v.n.normalize_or_zero();
        v.pinned = v.n == Vec3::ZERO;
    }
    let mut faces = HashMap::<_, usize>::new();
    for &tri in mesh.indices.as_chunks::<3>().0 {
        let vs = tri.map(|i| &mesh.vertices[i as usize]);
        let p = vs.map(|v| Vec3::from_array(v.position));
        let uv = vs.map(|v| Vec2::from_array(v.uv));
        let s = triangle(p, uv, r);
        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let i = map[tri[a] as usize];
            let j = map[tri[b] as usize];
            if i == j {
                continue;
            }
            *faces.entry((i.min(j), i.max(j))).or_default() += 1;
            let Some(s) = s else { continue };
            let [u, v, q] = table.stress([s.hoop, s.axial], s.shear);
            let d = ((uv[b] - uv[a]) * Vec2::from_array(r.metres)).normalize_or_zero();
            let load = (u.max(0.) * d.x * d.x + v.max(0.) * d.y * d.y + 2. * q * d.x * d.y).max(0.);
            let w = load * area / p[a].distance_squared(p[b]).max(1e-12);
            if w > 0. {
                nodes[i].edges.push((j, w));
                nodes[j].edges.push((i, w));
            }
        }
    }
    for ((i, j), count) in faces {
        if count != 2 {
            nodes[i].pinned = true;
            nodes[j].pinned = true;
        }
    }
    if nodes.iter().all(|v| v.edges.is_empty()) {
        return None;
    }
    // If a clipped sliver would flip, constrain its corners and re-solve.
    let mut retries = 0;
    let (mut result, positions) = loop {
        let c = equilibrate(&nodes)?;
        let positions: Vec<_> = mesh
            .vertices
            .iter()
            .zip(&map)
            .map(|(v, &i)| Vec3::from_array(v.position) + c.gap[i] * nodes[i].n)
            .collect();
        let mut valid = true;
        for tri in mesh.indices.as_chunks::<3>().0 {
            let area = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a);
            let before = area(tri.map(|i| mesh.vertices[i as usize].position.into()));
            let after = area(tri.map(|i| positions[i as usize]));
            if before.dot(after) < 0.1 * before.length_squared() {
                for &i in tri {
                    nodes[map[i as usize]].pinned = true;
                }
                valid = false;
            }
        }
        if valid {
            break (c, positions);
        }
        retries += 1;
        if retries > 8 {
            return None;
        }
    };
    result.gap = map.iter().map(|&i| result.gap[i]).collect();
    for (v, p) in mesh.vertices.iter_mut().zip(positions) {
        v.position = p.into();
    }
    crate::mesher::recompute_smooth_normals(mesh);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contact_fixtures() {
        for depth in [0., -0.004, 0.004] {
            let nodes: Vec<_> = (0..9usize)
                .map(|i| Node {
                    p: Vec3::new(
                        i as f32 * 0.005,
                        if depth < 0. {
                            -depth * (1. - ((i as f32 - 4.) / 4.).powi(2))
                        } else if (3..=5).contains(&i) {
                            -depth
                        } else {
                            0.
                        },
                        0.,
                    ),
                    n: Vec3::Y,
                    pinned: i == 0 || i == 8,
                    edges: if i == 0 || i == 8 {
                        vec![]
                    } else {
                        vec![(i - 1, 1.), (i + 1, 1.)]
                    },
                })
                .collect();
            let c = equilibrate(&nodes).unwrap();
            assert!(c.gap.iter().all(|&h| h >= 0.));
            assert!((c.gap[4] - depth.max(0.)).abs() < 0.00002);
            if depth <= 0. {
                assert!(c.gap.iter().all(|&h| h < 1e-7));
            }
            if depth >= 0. {
                assert_eq!(c.gap[2], 0.);
                assert_eq!(c.gap[6], 0.);
            }
        }
    }

    #[test]
    fn contact_mannequin() {
        let mut r = reachin_core::find_preset("sheer_20d_black").unwrap();
        r.industrial = Some(
            reachin_core::industrial::IndustrialSpec::parse(include_str!(
                "../../../docs/tension-v1.json"
            ))
            .unwrap(),
        );
        let body = reachin_body::BodySource::BundledCc0.load().unwrap();
        let imported = crate::generate_stocking_assets_for_body(&r, body.as_ref());
        let contact = imported.contact.unwrap();
        assert!(contact.gap.iter().any(|&h| h > 0.00005));
        assert!(
            imported
                .lod0
                .vertices
                .iter()
                .all(|v| Vec3::from_array(v.normal).is_normalized())
        );
        let assets = crate::generate_stocking_assets(&r);
        let c = assets.contact.unwrap();
        let max = c.gap.iter().copied().fold(0., f32::max);
        eprintln!(
            "gap {max} m, {} iterations, residual {} m",
            c.iterations, c.residual_m
        );
        assert!(max > 1e-5 && max <= 0.012);
        assert_eq!(c.gap.len(), assets.lod0.vertices.len());
    }
}
