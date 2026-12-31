use super::*;
use reachin_core::CutType;
use std::collections::HashSet;

mod material_origins;

fn assert_same_generated_mesh(a: &GeneratedMesh, b: &GeneratedMesh) {
    assert_eq!(a.name, b.name);
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.quads, b.quads);
    assert_eq!(a.squish_morph_deltas, b.squish_morph_deltas);
    assert_eq!(bytemuck::cast_slice::<GarmentVertex, u8>(&a.vertices),
               bytemuck::cast_slice::<GarmentVertex, u8>(&b.vertices));
}

#[test]
fn retained_face_replay_distinguishes_identity_collapse_replacement_and_accidental_match() {
    let vertex=|position: [f32;3]|GarmentVertex{position,normal:[0.0,0.0,1.0],tangent:[1.0,0.0,0.0,1.0],
        uv:[position[0],position[1]],stretch:1.0,s_param:position[1],joints:[bones::THIGH_L as u16,0,0,0],weights:[1.0,0.0,0.0,0.0]};
    let mesh=GeneratedMesh{name:"synthetic ordered face replay".into(),
        vertices:[[0.,0.,0.],[1.,0.,0.],[0.,1.,0.],[0.2,0.2,0.],[1.,1.,0.],[0.3,0.2,0.]].map(vertex).to_vec(),
        // Face 1 will be replaced into the exact same ordered vertex
        // triple as face 0. Its original source identity is still lost.
        indices:vec![0,1,2,3,1,2,0,3,2,0,2,4,5,3,4],quads:Vec::new(),squish_morph_deltas:vec![[0.;3];6]};
    let mut no_op=Vec::new();
    let original=apply_conformal_decimation_observed(&mesh,&mesh.name,&[],None,Some(&mut no_op));
    assert_same_generated_mesh(&mesh,&original);
    assert_eq!(no_op,(0..5u32).map(|output_triangle|FaceRetention::Retained{output_triangle}).collect::<Vec<_>>());
    let plan=[(5,3),(3,0)];
    let unobserved=apply_conformal_decimation(&mesh,"reduced",&plan,None);
    let mut observed=Vec::new();
    let actual=apply_conformal_decimation_observed(&mesh,"reduced",&plan,None,Some(&mut observed));
    assert_same_generated_mesh(&unobserved,&actual);
    assert_eq!(observed,[FaceRetention::Retained{output_triangle:0},FaceRetention::LostReplaced,
        FaceRetention::LostCollapsed,FaceRetention::Retained{output_triangle:2},FaceRetention::LostCollapsed]);
    assert_eq!(&actual.indices[..3],&actual.indices[3..6],"post-hoc ordered index equality must not preserve replaced face 1");
    assert_eq!(actual.indices.len(),9);
}

#[test]
fn single_source_side_is_independent_of_current_position_and_keeps_full_reference() {
    use reachin_core::{ExportFitBasis, leg_override::LegSide as ProductSide};
    let mut recipe = Recipe::default();
    recipe.silhouette.cut_type = CutType::OverKnee;
    recipe.silhouette.s_end = 0.62;
    recipe.silhouette.thigh_squish = 0.0;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    let legacy = generate_stocking_assets(&recipe);
    let (single, source) = generate_single_leg_assets(&recipe, ProductSide::Left).unwrap();
    assert_same_generated_mesh(&legacy.body_preview, &single.body_preview);
    assert_eq!(source.side, ProductSide::Left);
    let mut point = single.lod0.vertices[0];
    assert_eq!(bind_leg(&point), Some(LegSide::Left));
    // Identification is the neutral source's bind identity, not its
    // transformed coordinates or an accidental coincident/mirrored UV.
    point.position = [-point.position[0] - 2.0, point.position[2], point.position[1]];
    point.uv = [0.5, 0.5];
    assert_eq!(bind_leg(&point), Some(LegSide::Left));
    point.joints = [bones::THIGH_L as u16, bones::THIGH_R as u16, 0, 0];
    point.weights = [0.5, 0.5, 0.0, 0.0];
    assert_eq!(bind_leg(&point), None);
    // Calling the new path cannot mutate the previously loaded source or
    // the default bilateral entry point.
    let legacy_after = generate_stocking_assets(&recipe);
    assert_same_generated_mesh(&legacy.lod0, &legacy_after.lod0);
    assert_same_generated_mesh(&legacy.lod1, &legacy_after.lod1);
    assert_same_generated_mesh(&legacy.lod2, &legacy_after.lod2);
}

#[test]
fn toe_closure_actual_bundled_provenance_preserves_generated_meshes() {
    use crate::toe_closure::{ClosureStatus, ConstructorSide};
    for mannequin in reachin_core::BuiltinMannequin::ALL {
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.s_end = 0.90;
        recipe.silhouette.thigh_squish = 0.0;
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let ordinary = generate_stocking_assets_for_body(&recipe, body.as_ref());
        let (observed, diagnostic) =
            generate_stocking_assets_with_toe_closure_diagnostic(&recipe, body.as_ref());
        for (a,b) in [(&ordinary.lod0,&observed.lod0), (&ordinary.lod1,&observed.lod1),
                      (&ordinary.lod2,&observed.lod2), (&ordinary.body_preview,&observed.body_preview)] {
            assert_same_generated_mesh(a,b);
        }
        assert_eq!(diagnostic.status, ClosureStatus::ObservedRidge);
        assert!(diagnostic.missing_constructor_sides.is_empty());
        assert_eq!(diagnostic.ridges.iter().map(|r|r.side).collect::<Vec<_>>(),
                   [ConstructorSide::PositiveX,ConstructorSide::NegativeX]);
        for ridge in diagnostic.ridges {
            assert!(ridge.source_chain_edges_present);
            assert!(ridge.source_vertices.len() >= 3);
            for (level,(lod,mesh)) in ridge.lods.iter().zip([&observed.lod0,&observed.lod1,&observed.lod2]).enumerate() {
                assert_eq!(lod.points.iter().map(|p|p.source_vertex).collect::<Vec<_>>(),ridge.source_vertices);
                for p in &lod.points {
                    assert!(p.exact_vertices.iter().chain(&p.collapsed_to).all(|&i| (i as usize)<mesh.vertices.len()));
                }
                let exact=lod.points.iter().filter(|p|!p.exact_vertices.is_empty()).count();
                let copies=lod.points.iter().map(|p|p.exact_vertices.len()).sum::<usize>();
                let collapsed=lod.points.iter().map(|p|p.collapsed_to.len()).sum::<usize>();
                eprintln!("{mannequin:?} {:?} LOD{level}: source={} exact={} copies={} collapsed={} edges={} chain={}",
                    ridge.side,ridge.source_vertices.len(),exact,copies,collapsed,lod.exact_edge_pairs,lod.continuous_exact_index_chain);
            }
            assert!(ridge.lods[0].points.iter().all(|p|!p.exact_vertices.is_empty()));
            assert_eq!(ridge.lods[0].exact_edge_pairs, ridge.source_vertices.len()-1);
            // Actual endpoints are shared final-ring vertices, not the
            // s_param==0 internal marker. Provenance includes them.
            for endpoint in [ridge.lods[0].points.first().unwrap(),ridge.lods[0].points.last().unwrap()] {
                assert!(endpoint.exact_vertices.iter().any(|&id| observed.lod0.vertices[id as usize].s_param>0.0));
            }
        }
    }
}

#[test]
fn toe_closure_open_and_partial_coverage_do_not_invent_missing_seam() {
    use crate::toe_closure::ClosureStatus;
    let mut recipe=Recipe::default();
    recipe.silhouette.cut_type=CutType::Pantyhose;
    recipe.silhouette.s_end=0.90;
    let body=BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    recipe.silhouette.open_toe=true;
    let normal=generate_stocking_assets_for_body(&recipe,body.as_ref());
    let (observed,trace)=generate_stocking_assets_with_toe_closure_diagnostic(&recipe,body.as_ref());
    assert_same_generated_mesh(&normal.lod0,&observed.lod0);
    assert_eq!(trace.status,ClosureStatus::SkippedCoverage);
    assert!(trace.ridges.is_empty());
    recipe.silhouette.open_toe=false;
    recipe.silhouette.s_start=0.02;
    let (_,trace)=generate_stocking_assets_with_toe_closure_diagnostic(&recipe,body.as_ref());
    assert_eq!(trace.status,ClosureStatus::ObservedRidge);
    for ridge in trace.ridges {
        // Source ridge existed before clipping, but at least one exact
        // source ID is gone. The scalar cannot resurrect that identity.
        assert!(ridge.lods[0].points.iter().any(|p|p.exact_vertices.is_empty()));
        assert!(!ridge.lods[0].continuous_exact_index_chain);
    }
}

#[test]
fn all_cut_types_generate_valid_lods_and_normalized_weights() {
    for cut in CutType::ALL {
        let mut r = Recipe::default();
        r.silhouette.cut_type = cut;
        r.silhouette.s_end = cut.default_s_end();
        let assets = generate_stocking_assets(&r);

        assert!(assets.lod0.tri_count() > assets.lod1.tri_count());
        assert!(assets.lod1.tri_count() > assets.lod2.tri_count());
        assert!(assets.lod0.tri_count() <= 10000);

        for mesh in [&assets.lod0, &assets.lod1, &assets.lod2, &assets.body_preview] {
            let vc = mesh.vertex_count() as u32;
            assert!(vc > 0);
            for &idx in &mesh.indices {
                assert!(idx < vc);
            }
            for q in &mesh.quads {
                assert!(q.iter().all(|&i| i < vc));
            }
            for v in &mesh.vertices {
                assert!(v.position.iter().all(|c| c.is_finite()));
                assert!(v.normal.iter().all(|c| c.is_finite()));
                let wsum: f32 = v.weights.iter().sum();
                assert!((wsum - 1.0).abs() < 1e-4);
            }
        }
    }
}

#[test]
fn adaptive_rings_stay_ordered_within_narrow_intervals() {
    for (start, end) in [(0.065, 0.08), (0.009, 0.091), (0.85, 0.93), (0.0, 1.0)] {
        for count in [6, 10, 12, 48, 64, 96] {
            for squish in [None, Some(end)] {
                let rings = build_adaptive_s_rings(start, end, count, squish);
                assert_eq!(rings.len(), count + 1);
                assert_eq!(rings[0], start);
                assert_eq!(rings[count], end);
                assert!(rings.windows(2).all(|pair| pair[0] < pair[1]));
            }
        }
    }
}

#[test]
fn open_toe_at_minimum_coverage_can_generate_all_lods() {
    let mut recipe = Recipe::default();
    recipe.silhouette.s_end = 0.08;
    recipe.silhouette.open_toe = true;
    recipe.silhouette.lod0_rings = 96;
    recipe.sanitize();

    let meshes = generate_stocking_assets(&recipe);
    for mesh in [meshes.lod0, meshes.lod1, meshes.lod2] {
        assert!(mesh.vertex_count() > 0 && mesh.tri_count() > 0);
        for v in &mesh.vertices {
            assert!(v.s_param >= 0.065 - 1e-5 && v.s_param <= 0.08 + 1e-5);
        }
    }
}

#[test]
fn closed_toe_has_no_pinhole_and_open_toe_starts_further_back() {
    let mut closed = Recipe::default();
    closed.silhouette.open_toe = false;
    let closed_assets = generate_stocking_assets(&closed);
    let closed_min_s = closed_assets
        .lod0
        .vertices
        .iter()
        .map(|v| v.s_param)
        .fold(f32::MAX, f32::min);
    assert!(closed_min_s <= 1e-3, "closed toe should reach sole/toe (got {closed_min_s})");

    let mut open = Recipe::default();
    open.silhouette.open_toe = true;
    let open_assets = generate_stocking_assets(&open);
    let min_s = open_assets
        .lod0
        .vertices
        .iter()
        .map(|v| v.s_param)
        .fold(f32::MAX, f32::min);
    assert!(min_s >= 0.064, "open toe should start past toe box (got {min_s})");
}

#[test]
fn pantyhose_and_body_preview_close_pelvis_midline() {
    let mut r = Recipe::default();
    r.silhouette.cut_type = CutType::Pantyhose;
    r.silhouette.s_end = 1.0;
    let assets = generate_stocking_assets(&r);

    for mesh in [&assets.lod0, &assets.body_preview] {
        let waist_left_min_x = mesh
            .vertices
            .iter()
            .filter(|v| v.s_param > 0.96 && v.position[0] >= -1e-4)
            .map(|v| v.position[0])
            .fold(f32::MAX, f32::min);
        assert!(
            waist_left_min_x.abs() < 1e-3,
            "pelvis waist must reach midline x=0 (min_x={waist_left_min_x})"
        );
    }
}

#[test]
fn imported_body_preview_passthrough_preserves_original_mesh() {
    use reachin_body::ImportedBodyMesh;

    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let segs = 12usize;
    for &y in &[0.0f32, 0.35, 0.70, 0.78, 1.0] {
        for c in 0..segs {
            let th = c as f32 * TAU / segs as f32;
            positions.push(Vec3::new(th.sin() * 0.06, y, th.cos() * 0.06));
        }
    }
    for r in 0..4usize {
        for c in 0..segs {
            let cn = (c + 1) % segs;
            let i0 = (r * segs + c) as u32;
            let i1 = (r * segs + cn) as u32;
            let i2 = ((r + 1) * segs + cn) as u32;
            let i3 = ((r + 1) * segs + c) as u32;
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
    }

    let imported =
        ImportedBodyMesh::from_positions_and_indices(positions.clone(), indices.clone())
            .expect("build synthetic imported body");
    let mut recipe = Recipe::default();
    recipe.silhouette.thigh_squish = 0.0;
    let assets = generate_stocking_assets_for_body(&recipe, &imported);

    assert_eq!(assets.body_preview.vertex_count(), positions.len());
    assert_eq!(assets.body_preview.indices.len(), indices.len());
    for (i, v) in assets.body_preview.vertices.iter().enumerate() {
        assert!(
            Vec3::from_array(v.position).distance(positions[i]) < 1e-5,
            "override vertex {i} position must match original"
        );
        let n_len = Vec3::from_array(v.normal).length();
        assert!((n_len - 1.0).abs() < 1e-3, "normal must be unit length");
        let wsum: f32 = v.weights.iter().sum();
        assert!((wsum - 1.0).abs() < 1e-4, "weights must be normalized");
    }

    // With thigh squish enabled, preview_mesh_override_with_squish deforms the band.
    recipe.silhouette.thigh_squish = 0.8;
    let squished = generate_stocking_assets_for_body(&recipe, &imported);
    let max_delta = assets
        .body_preview
        .vertices
        .iter()
        .zip(squished.body_preview.vertices.iter())
        .map(|(a, b)| Vec3::from_array(a.position).distance(Vec3::from_array(b.position)))
        .fold(0.0f32, f32::max);
    assert!(max_delta > 1e-4, "expected squish deformation on override mesh");
}

#[test]
fn bundled_mannequin_garment_uses_exact_cut_bounds_at_all_lods() {
    let body = reachin_body::BodySource::BUNDLED_DEFAULT.load().unwrap();
    for (open_toe, s_end) in [(false, 0.78), (true, 0.78), (true, 0.08)] {
        let mut recipe = Recipe::default();
        recipe.silhouette.open_toe = open_toe;
        recipe.silhouette.s_end = s_end;
        let [lo, hi] = recipe.silhouette.coverage_bounds();
        let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
        for mesh in [assets.lod0, assets.lod1, assets.lod2] {
            assert!(!mesh.indices.is_empty());
            assert!(mesh.quads.is_empty());
            assert!(mesh.vertices.iter().any(|v| v.s_param == lo));
            assert!(mesh.vertices.iter().any(|v| v.s_param == hi));
            for v in &mesh.vertices {
                assert!((lo..=hi).contains(&v.s_param));
                assert_eq!(v.s_param, v.uv[1]);
                assert!((v.weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
                assert!(
                    v.joints.iter().all(|&j| usize::from(j) < body.skeleton().joint_count())
                );
            }
            for tri in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
                assert!((b - a).cross(c - a).length_squared() > 0.0);
            }
        }
    }
}

#[test]
fn body_preview_has_smooth_normals_and_capped_waist() {
    let recipe = Recipe::default();
    let assets = generate_stocking_assets(&recipe);
    let body = &assets.body_preview;

    let max_y = body
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::MIN, f32::max);
    assert!(max_y > 1.04, "mannequin waist cap should reach >1.04m (got {max_y})");

    let pole = body
        .vertices
        .iter()
        .find(|v| (v.position[1] - max_y).abs() < 1e-4 && v.position[0].abs() < 1e-4)
        .expect("waist cap center pole must exist at x=0");
    assert!(
        pole.normal[1] > 0.9,
        "waist cap center pole normal must point upward (got {:?})",
        pole.normal
    );

    for v in &body.vertices {
        let n_len = Vec3::from_array(v.normal).length();
        assert!(
            n_len.is_finite() && (n_len - 1.0).abs() < 1e-3,
            "body_preview normal must be unit finite (got {:?})",
            v.normal
        );
    }
}

#[test]
fn conformal_lods_decimate_cleanly_on_all_cc0_mannequins() {
    for mannequin in reachin_core::BuiltinMannequin::ALL {
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
        let t0 = assets.lod0.tri_count();
        let t1 = assets.lod1.tri_count();
        let t2 = assets.lod2.tri_count();
        assert!(
            t0 > t1 && t1 > t2,
            "{mannequin:?}: expected strict LOD reduction, got {t0} -> {t1} -> {t2}"
        );
        for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
            for v in &mesh.vertices {
                let n_len = Vec3::from_array(v.normal).length();
                assert!(n_len.is_finite() && (n_len - 1.0).abs() < 1e-2);
                assert!((v.weights.iter().sum::<f32>() - 1.0).abs() < 1e-4);
            }
        }
    }
}
#[test]
fn seated_conformal_lods_do_not_create_body_crossings() {
    use crate::skin_palette::{palette_mat4s, skin_point};
    use reachin_body::evaluate_pose;
    use reachin_core::{PoseParams, PosePreset};

    let mannequin = reachin_core::BuiltinMannequin::Cc0FemaleStandard;
    let body = BodySource::Bundled(mannequin).load().unwrap();
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = mannequin;
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = 0.90;
    recipe.silhouette.thigh_squish = 0.0;
    let assets = build_unsolved(&recipe, body.as_ref());

    let legacy_plan = plan_conformal_decimation(
        &assets.lod0,
        &BodySurface::new(&assets.body_preview),
        &[],
        recipe.silhouette.coverage_bounds(),
        conformal_lod_target(assets.lod0.tri_count(), 0.35),
    );
    let legacy_lod = apply_conformal_decimation(&assets.lod0, "rest-only", &legacy_plan, None);
    let pose = PoseParams {
        preset: PosePreset::Seated,
        ..Default::default()
    };
    let palette = palette_mat4s(&evaluate_pose(body.skeleton(), &pose, 0.0));
    let posed = |mesh: &GeneratedMesh| {
        let mut mesh = mesh.clone();
        for v in &mut mesh.vertices {
            v.position = skin_point(
                Vec3::from_array(v.position),
                &v.joints,
                &v.weights,
                &palette,
            )
            .to_array();
        }
        mesh
    };
    let surface = BodySurface::new(&posed(&assets.body_preview));
    let tri_key = |mut points: [[u32; 3]; 3]| {
        points.sort_unstable();
        points
    };
    let original = posed(&assets.lod0);
    let original_keys: HashSet<_> = original
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| tri_key(tri.map(|i| original.vertices[i as usize].position.map(f32::to_bits))))
        .collect();
    let changed_contacts = |mesh: &GeneratedMesh| {
        let mesh = posed(mesh);
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|tri| {
                let points = tri.map(|i| mesh.vertices[i as usize].position);
                !original_keys.contains(&tri_key(points.map(|p| p.map(f32::to_bits))))
                    && surface.intersects_triangle(points.map(Vec3::from_array))
            })
            .count()
    };

    assert!(changed_contacts(&legacy_lod) > 0, "rest-only control must cross posed skin");
    for lod in [&assets.lod1, &assets.lod2] {
        assert_eq!(changed_contacts(lod), 0, "{}", lod.name);
        assert!(lod.tri_count() < assets.lod0.tri_count());
    }
}

#[test]
fn neutral_conformal_lods_do_not_add_body_crossings_on_bundled_mannequins() {
    for mannequin in reachin_core::BuiltinMannequin::ALL {
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.s_end = 0.90;
        recipe.silhouette.thigh_squish = 0.0;
        let assets = build_unsolved(&recipe, body.as_ref());
        let surface = BodySurface::new(&assets.body_preview);
        let positions = |mesh: &GeneratedMesh, tri: &[u32; 3]| {
            tri.map(|index| mesh.vertices[index as usize].position)
        };
        let key = |positions: [[f32; 3]; 3]| {
            let mut corners = positions.map(|point| point.map(f32::to_bits));
            corners.sort_unstable();
            corners
        };
        let original: HashSet<_> = assets
            .lod0
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| key(positions(&assets.lod0, tri)))
            .collect();
        for lod in [&assets.lod1, &assets.lod2] {
            let mut changed = 0;
            for tri in lod.indices.as_chunks::<3>().0 {
                let points = positions(lod, tri);
                if !original.contains(&key(points)) {
                    changed += 1;
                    let points = points.map(Vec3::from_array);
                    assert!(
                        !surface.blocks_collapse(points, points[0]),
                        "{mannequin:?}: {} introduced a body contact",
                        lod.name,
                    );
                }
            }
            assert!(changed > 0, "{mannequin:?}: guard blocked all simplification");
        }
    }
}

