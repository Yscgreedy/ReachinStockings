//! Deterministic topology and collider construction for `LocalDynamicSolver`.

use std::collections::HashMap;

use glam::{Vec2, Vec3};
use reachin_body::{Skeleton, pose::evaluate_motion};
use reachin_core::{Recipe, dynamics::DynamicConfig, strain::Reference};

use super::contact_geom::{
    BendEdge, BodyTri, BodyVertex, Neighborhood, Node, StretchEdge, select_markers,
    supports_primitive_contacts,
};
use super::{LocalDynamicSolver, REF_AREAL_DENSITY_KG_M2, SKIN_OFFSET_M, sequence_pose};
use crate::{GeneratedMesh, StockingAssetSet};

impl LocalDynamicSolver {
    pub fn new(
        assets: &StockingAssetSet,
        skeleton: &Skeleton,
        recipe: &Recipe,
        config: DynamicConfig,
    ) -> Self {
        Self::build(
            &assets.lod0,
            &assets.body_preview,
            skeleton,
            recipe,
            config,
            None,
        )
    }

    pub(super) fn build(
        lod0: &GeneratedMesh,
        body: &GeneratedMesh,
        skeleton: &Skeleton,
        recipe: &Recipe,
        config: DynamicConfig,
        physical: Option<(&[u32], f32)>,
    ) -> Self {
        let reference = Reference::from_recipe(recipe);
        let profile = recipe
            .industrial
            .effective_tension_profile()
            .filter(|p| p.validate().is_ok());
        let areal_density = recipe.industrial.areal_density_kg_m2();
        let bend_scale = (areal_density / REF_AREAL_DENSITY_KG_M2)
            .powf(0.35)
            .clamp(0.65, 1.85);

        // Weld UV-seam vertices deterministically so seams stay watertight.
        let mut weld_map: HashMap<[i32; 3], usize> = HashMap::new();
        let mut nodes: Vec<Node> = Vec::new();
        let mut vert_to_node = Vec::with_capacity(lod0.vertices.len());
        let mut node_mass = Vec::<f32>::new();
        let [free_lo, free_hi] = config.region.free_s_bounds();

        for (i, v) in lod0.vertices.iter().enumerate() {
            // Source identities are mandatory on the guarded path. Only the
            // legacy constructor retains the historical coordinate weld.
            let key = match physical {
                Some((ids, _)) => [ids[i] as i32, 0, 0],
                None => v.position.map(|x| (x * 1e6).round() as i32),
            };
            let idx = *weld_map.entry(key).or_insert_with(|| {
                let p = Vec3::from_array(v.position);
                let n = Vec3::from_array(v.normal);
                let theta = v.uv[0] * std::f32::consts::TAU;
                let id = nodes.len();
                nodes.push(Node {
                    rest_pos: p,
                    rest_normal: n,
                    joints: v.joints,
                    weights: v.weights,
                    s_param: v.s_param,
                    theta,
                    is_left: p.x >= 0.0,
                    inv_mass: 0.0,
                    pos: p,
                    prev_pos: p,
                    vel: Vec3::ZERO,
                    kin_pos: p,
                    predicted: p,
                    ref_tri: None,
                    initial_tangent: Vec2::ZERO,
                    skin_pos: p,
                    gap: 0.0,
                    penetration: 0.0,
                    slip: 0.0,
                    free: false,
                });
                node_mass.push(0.0);
                id
            });
            // Accumulate welded rest normals for smooth averaging.
            nodes[idx].rest_normal += Vec3::from_array(v.normal);
            vert_to_node.push(idx);
        }
        for n in &mut nodes {
            n.rest_normal = n.rest_normal.normalize_or(Vec3::Y);
        }

        // Accumulate deterministic edge & opposite-vertex bending topology.
        let mut edge_order: Vec<(usize, usize)> = Vec::new();
        let mut edge_map: HashMap<(usize, usize), usize> = HashMap::new();
        struct EdgeInfo {
            count: usize,
            opp: [Option<usize>; 2],
            rest_len_sum: f32,
            uv_dir_sum: Vec2,
            area_sum: f32,
            samples: usize,
        }
        let mut edge_infos: Vec<EdgeInfo> = Vec::new();

        for &tri in lod0.indices.as_chunks::<3>().0 {
            let vi = tri.map(|i| i as usize);
            let ni = vi.map(|i| vert_to_node[i]);
            let p = ni.map(|i| nodes[i].rest_pos);
            let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
            if !area.is_finite() || area <= 1e-10 {
                continue;
            }
            for &id in &ni {
                node_mass[id] += area * areal_density / 3.0;
            }
            for (k, (a_idx, b_idx, c_idx)) in
                [(0, 1, 2), (1, 2, 0), (2, 0, 1)].into_iter().enumerate()
            {
                let _ = k;
                let na = ni[a_idx];
                let nb = ni[b_idx];
                let nc = ni[c_idx];
                if na == nb {
                    continue;
                }
                let ekey = (na.min(nb), na.max(nb));
                let ei = *edge_map.entry(ekey).or_insert_with(|| {
                    let id = edge_order.len();
                    edge_order.push(ekey);
                    edge_infos.push(EdgeInfo {
                        count: 0,
                        opp: [None, None],
                        rest_len_sum: 0.0,
                        uv_dir_sum: Vec2::ZERO,
                        area_sum: 0.0,
                        samples: 0,
                    });
                    id
                });
                let info = &mut edge_infos[ei];
                if info.count < 2 {
                    info.opp[info.count] = Some(nc);
                }
                info.count += 1;
                info.area_sum += area;

                let uv_a = Vec2::from_array(lod0.vertices[vi[a_idx]].uv);
                let uv_b = Vec2::from_array(lod0.vertices[vi[b_idx]].uv);
                let mut duv = uv_b - uv_a;
                if duv.x > 0.5 {
                    duv.x -= 1.0;
                } else if duv.x < -0.5 {
                    duv.x += 1.0;
                }
                let edge_len = if let Some(r) = reference {
                    let scaled = duv * Vec2::from_array(r.metres);
                    let l = scaled.length();
                    if l.is_finite() && l > 1e-5 {
                        l
                    } else {
                        nodes[na].rest_pos.distance(nodes[nb].rest_pos)
                    }
                } else {
                    nodes[na].rest_pos.distance(nodes[nb].rest_pos)
                };
                info.rest_len_sum += edge_len;
                // Shared faces traverse each edge in opposite directions.
                let chart = reference.map_or(duv, |r| duv * Vec2::from_array(r.metres));
                let dir = chart.normalize_or_zero();
                info.uv_dir_sum += dir * dir;
                info.samples += 1;
            }
        }

        // Determine free nodes inside the active band, pinning open boundaries.
        let mut boundary = vec![false; nodes.len()];
        for (&(a, b), info) in edge_order.iter().zip(&edge_infos) {
            if info.count != 2 {
                boundary[a] = true;
                boundary[b] = true;
            }
        }
        let mut active_free_count = 0usize;
        for (i, n) in nodes.iter_mut().enumerate() {
            let inside = n.s_param >= free_lo && n.s_param <= free_hi;
            let mass = node_mass[i].max(1e-6);
            if inside && !boundary[i] {
                n.free = true;
                n.inv_mass = 1.0 / mass;
                active_free_count += 1;
            }
        }

        let movable_faces = if supports_primitive_contacts(recipe, body) {
            lod0.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|triangle| triangle.map(|i| vert_to_node[i as usize]))
                .filter(|&triangle| {
                    let [a, b, c] = triangle;
                    if a == b || b == c || c == a {
                        return false;
                    }
                    let [p, q, r] = triangle.map(|i| nodes[i].rest_pos);
                    triangle.iter().any(|&i| nodes[i].free)
                        && (q - p).cross(r - p).length_squared() > 0.
                })
                .collect()
        } else {
            Vec::new()
        };

        // Build directional anisotropic stretch edges and opposite-vertex bend edges.
        let mut stretch_edges = Vec::new();
        let mut bend_edges = Vec::new();
        for (&(a, b), info) in edge_order.iter().zip(&edge_infos) {
            let free_edge = nodes[a].free || nodes[b].free;
            if free_edge {
                let geom_len = nodes[a].rest_pos.distance(nodes[b].rest_pos).max(1e-5);
                let ref_len = (info.rest_len_sum / info.samples.max(1) as f32).max(1e-5);
                let sum = info.uv_dir_sum.element_sum();
                let weights = if sum > 0. {
                    info.uv_dir_sum / sum
                } else {
                    Vec2::splat(0.5)
                };
                stretch_edges.push(StretchEdge {
                    a,
                    b,
                    rest_len: if profile.is_some() { ref_len } else { geom_len },
                    worn_len: geom_len,
                    preload: 0.,
                    weights,
                    width: info.area_sum / (3. * geom_len),
                    history: None,
                });
            }
            if let [Some(c), Some(d)] = info.opp
                && c != d
                && (nodes[c].free || nodes[d].free)
            {
                let rest_len = nodes[c].rest_pos.distance(nodes[d].rest_pos).max(1e-5);
                bend_edges.push(BendEdge { c, d, rest_len });
            }
        }

        // Build active moving skin collider from `body_preview`.
        let [s_lo, s_hi] = config.region.s_bounds();
        let body_pad = 0.12;
        let body_template = body.clone();
        let body_verts: Vec<BodyVertex> = body_template
            .vertices
            .iter()
            .map(|v| {
                let p = Vec3::from_array(v.position);
                BodyVertex {
                    rest_pos: p,
                    joints: v.joints,
                    weights: v.weights,
                    prev_pos: p,
                    curr_pos: p,
                    normal: Vec3::from_array(v.normal).normalize_or(Vec3::Y),
                }
            })
            .collect();
        let mut body_tris = Vec::new();
        for &tri in body_template.indices.as_chunks::<3>().0 {
            let vi = tri.map(|i| i as usize);
            let in_band = vi.iter().any(|&i| {
                let s = body_template.vertices[i].s_param;
                s >= s_lo - body_pad && s <= s_hi + body_pad
            });
            if in_band {
                body_tris.push(BodyTri { v: vi });
            }
        }
        if body_tris.is_empty() {
            for &tri in body_template.indices.as_chunks::<3>().0 {
                body_tris.push(BodyTri {
                    v: tri.map(|i| i as usize),
                });
            }
        }

        // Select deterministic anatomical markers on the left leg.
        let markers = select_markers(&nodes, config.region);

        let base_pose = recipe.pose.clone();
        let (init_pose, _) = sequence_pose(&base_pose, config.region, 0.0);
        let last_palette = evaluate_motion(skeleton, &init_pose);

        let mut neighborhoods = vec![Neighborhood::default(); nodes.len()];
        for (index, edge) in stretch_edges.iter().enumerate() {
            neighborhoods[edge.a].stretch.push((index, edge.b));
            neighborhoods[edge.b].stretch.push((index, edge.a));
        }
        for edge in &bend_edges {
            neighborhoods[edge.c].bend.push((edge.rest_len, edge.d));
            neighborhoods[edge.d].bend.push((edge.rest_len, edge.c));
        }
        let mut solver = Self {
            skin_offset_m: physical.map_or(SKIN_OFFSET_M, |(_, offset)| offset),
            config,
            skeleton: skeleton.clone(),
            base_pose,
            vert_to_node,
            nodes,
            profile,
            step_penetration: 0.,
            total_substeps: 0,
            stretch_edges,
            bend_count: bend_edges.len(),
            bend_scale,
            neighborhoods,
            movable_faces,
            markers,
            body_verts,
            body_tris,
            body_template,
            spatial_hash: HashMap::new(),
            time_sec: 0.0,
            last_pose: init_pose,
            last_palette,
            active_free_count,
        };
        solver.reset();
        solver
    }
}
