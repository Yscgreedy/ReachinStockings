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

/// Distance above the mesher envelope, never the material thickness or
/// absolute skin clearance. Keep the threshold aligned with Studio view 9.
pub const CONTACT_M: f32 = 0.00005;
pub const TOLERANCE_M: f32 = 0.000005;
pub const MAX_ITERATIONS: usize = 256;
pub const MAX_LIFT_M: f32 = 0.012;

#[derive(Debug)]
pub struct GapStats {
    pub vertices: usize,
    pub contact_vertices: usize,
    pub capped_vertices: usize,
    pub p50_m: f32,
    pub p95_m: f32,
    pub max_m: f32,
}

impl Contact {
    /// Nearest-rank quantiles over original mesh vertices, including seam copies.
    /// Missing coverage is distinct from a solved region with zero lift.
    pub fn distribution(
        &self,
        mesh: &GeneratedMesh,
        band: std::ops::RangeInclusive<f32>,
    ) -> Option<GapStats> {
        if mesh.vertices.len() != self.gap.len() {
            return None;
        }
        let mut values: Vec<_> = mesh
            .vertices
            .iter()
            .zip(&self.gap)
            .filter_map(|(v, &gap)| band.contains(&v.s_param).then_some(gap))
            .collect();
        values.sort_unstable_by(f32::total_cmp);
        let max_m = *values.last()?;
        let vertices = values.len();
        Some(GapStats {
            vertices,
            contact_vertices: values.partition_point(|&g| g <= CONTACT_M),
            capped_vertices: vertices - values.partition_point(|&g| g < MAX_LIFT_M),
            p50_m: values[vertices.div_ceil(2) - 1],
            p95_m: values[(95 * vertices).div_ceil(100) - 1],
            max_m,
        })
    }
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
    for iterations in 1..=MAX_ITERATIONS {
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
            let next = (sum / diag).clamp(0., MAX_LIFT_M);
            if !next.is_finite() {
                return None;
            }
            residual = residual.max((next - gap[i]).abs());
            gap[i] = next;
        }
        if residual < TOLERANCE_M {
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
    crate::mesh_types::recompute_smooth_normals(mesh);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gap_distribution_reports_nearest_rank_and_coverage() {
        use crate::GarmentVertex;
        let mut mesh = GeneratedMesh {
            name: "distribution fixture".into(),
            vertices: vec![],
            indices: vec![],
            quads: vec![],
            squish_morph_deltas: vec![],
        };
        let mut gaps = vec![0., CONTACT_M];
        gaps.extend((2..19).map(|i| i as f32 * 0.0001));
        gaps.push(MAX_LIFT_M);
        // Both band endpoints are inclusive, with each original vertex
        // counted. A point beyond the band must not affect these quantiles.
        for i in 0..gaps.len() {
            mesh.vertices.push(GarmentVertex {
                s_param: if i % 2 == 0 { 0.09 } else { 0.33 },
                ..bytemuck::Zeroable::zeroed()
            });
        }
        mesh.vertices.push(GarmentVertex {
            s_param: 0.34,
            ..bytemuck::Zeroable::zeroed()
        });
        gaps.push(MAX_LIFT_M);
        let mut contact = Contact { gap: gaps, iterations: 1, residual_m: 0. };
        let stats = contact.distribution(&mesh, 0.09..=0.33).unwrap();
        assert_eq!(stats.vertices, 20);
        assert_eq!(stats.contact_vertices, 2);
        assert_eq!(stats.capped_vertices, 1);
        assert_eq!(stats.p50_m, 9. * 0.0001);
        assert_eq!(stats.p95_m, 18. * 0.0001);
        assert_eq!(stats.max_m, MAX_LIFT_M);
        assert!(contact.distribution(&mesh, 0.4..=1.0).is_none());
        contact.gap.pop();
        assert!(contact.distribution(&mesh, 0.09..=0.33).is_none());
    }

    // A height field over a common triangulation. The signed vertical separation
    // is linear on each face, so its minimum occurs at one of the corners.
    #[test]
    fn tensioned_surface_coupons() {
        let spec = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../docs/tension-v1.json"
        ))
        .unwrap();
        let table = spec.effective_tension_profile().unwrap().table().unwrap();
        let reference = Reference {
            metres: [0.032, 0.064],
            frequency: [32., 64.],
        };
        for shape in ["flat", "convex", "groove"] {
            let mut mesh = GeneratedMesh {
                name: shape.into(),
                vertices: vec![],
                indices: vec![],
                quads: vec![],
                squish_morph_deltas: vec![],
            };
            for j in 0..=16 {
                for i in 0..=8 {
                    let x = i as f32 - 4.;
                    let h = match shape {
                        "convex" => 0.004 * (1. - (x / 4.).powi(2)),
                        "groove" if x.abs() <= 1. => -0.004,
                        _ => 0.,
                    };
                    mesh.vertices.push(crate::GarmentVertex {
                        position: [0.005 * x, h, -0.005 * j as f32],
                        normal: Vec3::Y.to_array(),
                        uv: [i as f32 / 8., j as f32 / 16.],
                        s_param: j as f32 / 16.,
                        ..bytemuck::Zeroable::zeroed()
                    });
                    if i > 0 && j > 0 {
                        let k = j * 9 + i;
                        mesh.indices.extend([k - 10, k - 9, k, k - 10, k, k - 1]);
                    }
                }
            }
            let rigid = mesh.clone();
            let contact = solve(&mut mesh, reference, &table).unwrap();
            let stats = contact.distribution(&mesh, 0.0..=1.0).unwrap();
            let mut penetration = 0_f32;
            for ((v, r), &gap) in mesh.vertices.iter().zip(&rigid.vertices).zip(&contact.gap) {
                let separation = v.position[1] - r.position[1];
                penetration = penetration.max(-separation);
                assert!((gap - separation).abs() < 1e-8);
                assert_eq!(
                    [v.position[0], v.position[2]],
                    [r.position[0], r.position[2]]
                );
            }
            eprintln!(
                "{shape} {stats:?} iterations={} residual_m={} penetration_m={penetration}",
                contact.iterations, contact.residual_m
            );
            assert_eq!(penetration, 0.);
            assert!(contact.residual_m < TOLERANCE_M && contact.iterations <= MAX_ITERATIONS);
            if shape == "groove" {
                assert!(contact.gap[8 * 9 + 4] > 0.003);
                assert!(contact.gap[8 * 9 + 2] <= CONTACT_M && contact.gap[8 * 9 + 6] <= CONTACT_M);
                assert!(stats.p95_m > stats.p50_m);
            } else {
                assert_eq!(stats.contact_vertices, stats.vertices);
            }
            assert!(contact.distribution(&mesh, 2.0..=3.0).is_none());
            let mut missing = rigid.clone();
            for v in &mut missing.vertices {
                v.uv = [0.; 2];
            }
            let before_missing = missing.vertices.clone();
            assert!(solve(&mut missing, reference, &table).is_none());
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&missing.vertices),
                bytemuck::cast_slice::<_, u8>(&before_missing),
                "undefined chart fallback must not mutate vertex data"
            );
        }
    }

    fn check_body(
        name: &str,
        assets: &crate::StockingAssetSet,
        recipe: &reachin_core::Recipe,
        body: &dyn reachin_body::BodyProfile,
    ) {
        let mut baseline = recipe.clone();
        baseline.industrial.tension.as_mut().unwrap().contact = false;
        let original = crate::generate_stocking_assets_for_body(&baseline, body).lod0;
        let mesh = &assets.lod0;
        let contact = assets.contact.as_ref().unwrap();
        let stats = contact.distribution(mesh, 0.09..=0.33).unwrap();
        let surface = crate::conformal_clearance::BodySurface::new(&assets.body_preview);
        let hits = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|tri| {
                surface.intersects_triangle(
                    tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].position)),
                )
            })
            .count();
        eprintln!(
            "{name} ankle {stats:?} iterations={} residual_m={} surface_hits={hits}/{}",
            contact.iterations,
            contact.residual_m,
            mesh.tri_count()
        );
        assert_eq!(hits, 0);
        assert!(stats.contact_vertices > 0 && stats.contact_vertices < stats.vertices);
        assert!(stats.max_m <= MAX_LIFT_M && contact.residual_m < TOLERANCE_M);
        assert!(
            mesh.vertices
                .iter()
                .all(|v| Vec3::from_array(v.normal).is_normalized())
        );
        let mut seams = HashMap::<[i32; 3], (f32, Vec3)>::new();
        let mut seam_copies = 0usize;
        assert_eq!(original.indices, mesh.indices);
        assert_eq!(original.vertices.len(), mesh.vertices.len());
        assert_eq!(contact.gap.len(), mesh.vertices.len());
        for ((v, base), &gap) in mesh
            .vertices
            .iter()
            .zip(&original.vertices)
            .zip(&contact.gap)
        {
            let delta = Vec3::from_array(v.position) - Vec3::from_array(base.position);
            assert!((delta.length() - gap).abs() < 1e-6);

            let key = base.position.map(|x| (x * 1e6).round() as i32);
            if let Some((earlier_gap, earlier_delta)) = seams.insert(key, (gap, delta)) {
                assert!((earlier_gap - gap).abs() < 1e-6);
                assert!((earlier_delta - delta).length() < 1e-6, "welded displacement split");
                seam_copies += 1;
            }
        }
        assert!(seam_copies > 0, "fixture must exercise duplicate positions");
        eprintln!("{name} welded position copies checked={seam_copies}");
    }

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
        r.industrial = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../docs/tension-v1.json"
        ))
        .unwrap();
        let body = reachin_body::BodySource::BUNDLED_DEFAULT.load().unwrap();
        let imported = crate::generate_stocking_assets_for_body(&r, body.as_ref());
        check_body("bundled", &imported, &r, body.as_ref());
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

    #[test]
    fn contact_external_obj_mesh_and_fallback() {
        use reachin_core::{BodyInputOrientation, BodyInputUnits, ExternalBodyInput};

        // Build a synthetic closed two-leg lower-body OBJ mesh with an explicit
        // concave groove along the ankle/shin so static contact bridges the recess.
        let rings = 20usize;
        let segs = 18usize;
        let mut obj = String::new();
        let mut v_offset = 1usize;
        for center_x in [0.10_f32, -0.10_f32] {
            for r in 0..=rings {
                let t = r as f32 / rings as f32;
                let y = t * 0.98;
                let base_rad = 0.048 + 0.036 * t;
                // Smooth longitudinal concave channel along the front of the shin/ankle
                // so hoop tension bridges cleanly across the recess.
                let axial_env = (-0.5 * ((y - 0.38) / 0.16).powi(2)).exp();
                for s in 0..segs {
                    let theta = s as f32 / segs as f32 * std::f32::consts::TAU;
                    let ang = if theta > std::f32::consts::PI {
                        theta - std::f32::consts::TAU
                    } else {
                        theta
                    };
                    let groove = (-0.5 * (ang / 0.35).powi(2)).exp();
                    let rad = base_rad - 0.014 * axial_env * groove;
                    let x = center_x + theta.sin() * rad;
                    let z = theta.cos() * rad;
                    obj.push_str(&format!("v {x:.6} {y:.6} {z:.6}\n"));
                }
            }
            for r in 0..rings {
                for s in 0..segs {
                    let next = (s + 1) % segs;
                    let a = v_offset + r * segs + s;
                    let b = v_offset + r * segs + next;
                    let c = v_offset + (r + 1) * segs + next;
                    let d = v_offset + (r + 1) * segs + s;
                    obj.push_str(&format!("f {a} {b} {c}\nf {a} {c} {d}\n"));
                }
            }
            // Close bottom and top caps.
            let bot_center = v_offset + (rings + 1) * segs;
            obj.push_str(&format!("v {center_x:.6} 0.000000 0.000000\n"));
            let top_center = bot_center + 1;
            obj.push_str(&format!("v {center_x:.6} 0.980000 0.000000\n"));
            for s in 0..segs {
                let next = (s + 1) % segs;
                obj.push_str(&format!(
                    "f {bot_center} {} {}\n",
                    v_offset + next,
                    v_offset + s
                ));
                let top_ring = v_offset + rings * segs;
                obj.push_str(&format!(
                    "f {top_center} {} {}\n",
                    top_ring + s,
                    top_ring + next
                ));
            }
            v_offset += (rings + 1) * segs + 2;
        }

        let body = reachin_body::ImportedBodyMesh::from_obj_with_input(
            &obj,
            Some(ExternalBodyInput {
                orientation: BodyInputOrientation::YUpPositiveZ,
                units: BodyInputUnits::M,
            }),
        )
        .expect("synthetic external OBJ mesh must load");

        let mut r = reachin_core::find_preset("sheer_20d_black").unwrap();
        r.industrial = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../docs/tension-v1.json"
        ))
        .unwrap();
        let assets = crate::generate_stocking_assets_for_body(&r, &body);
        check_body("OBJ", &assets, &r, &body);
        let c = assets
            .contact
            .expect("static contact must solve on external OBJ");
        let max_gap = c.gap.iter().copied().fold(0., f32::max);
        assert!(c.iterations <= 256);
        assert!(
            max_gap > 1e-5 && max_gap <= 0.012,
            "unexpected max_gap={max_gap}"
        );
        assert_eq!(c.gap.len(), assets.lod0.vertices.len());

        for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| Vec3::from_array(v.position).is_finite()
                        && Vec3::from_array(v.normal).is_normalized())
            );
        }

        // Disabling contact or removing tension profile falls back cleanly.
        r.industrial.tension.as_mut().unwrap().contact = false;
        assert!(
            crate::generate_stocking_assets_for_body(&r, &body)
                .contact
                .is_none()
        );
        r.industrial.tension = None;
        assert!(
            crate::generate_stocking_assets_for_body(&r, &body)
                .contact
                .is_none()
        );
    }
}
