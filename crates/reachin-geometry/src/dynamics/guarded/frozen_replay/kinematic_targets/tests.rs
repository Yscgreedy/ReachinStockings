use super::*;
use reachin_body::pose::evaluate_pose;
use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, thickness::ThicknessProfile};

fn fixture(region: DynamicRegion) -> FrozenRimReplay {
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleAthletic;
    recipe.silhouette.cut_type = CutType::KneeHigh;
    recipe.silhouette.open_toe = true;
    recipe.silhouette.s_start = 0.065;
    recipe.silhouette.s_end = 0.48;
    recipe.silhouette.thigh_squish = 0.;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    let layer = Layer {
        piece_id: 1,
        side: LegSide::Left,
        session: Session::new(ThicknessProfile::coupons(false)[0].clone(), [1.; 2]).unwrap(),
        policy: Policy {
            inner_fraction: 0.5,
            buffer_m: 0.0001,
            air_m: 0.00001,
        },
        stand_off_m: 0.0002,
    };
    FrozenRimReplay::new(&recipe, layer, region, 0.003, &[]).unwrap()
}

fn position(placement: KinematicPlacement) -> DVec3 {
    match placement {
        KinematicPlacement::Pinned { position_m }
        | KinematicPlacement::FreeReference { position_m } => position_m,
    }
}

fn verify_map(replay: &FrozenRimReplay, map: &KinematicTargetMap) -> [usize; 3] {
    let frozen = replay.frozen();
    assert_eq!(map.source_identity(), replay.source_identity());
    assert_eq!(map.nodes().len(), frozen.retained_ids.len());
    assert_eq!(map.rim(), frozen.envelope.rim());
    let rim: BTreeSet<_> = map.rim().iter().flatten().copied().collect();
    let (chart, _, ancestors, physical) = replay.reference.chart();
    let mut roles = [0; 3];
    let mut chart_corners = BTreeSet::new();
    for (i, node) in map.nodes().iter().enumerate() {
        assert_eq!(node.dense_index as usize, i);
        assert_eq!(node.stable_id, frozen.retained_ids[i]);
        assert_eq!(node.bind_middle_m, frozen.envelope.middle()[i]);
        assert!(!frozen.retired.iter().any(|x| x.stable_id == node.stable_id));
        assert!(same_support(
            node.source,
            replay.supports()[node.stable_id as usize]
        ));
        let mut corners = 0;
        for (vi, &id) in physical.iter().enumerate() {
            if id != node.stable_id {
                continue;
            }
            assert!(node.chart_vertices.contains(&(vi as u32)));
            assert_eq!(chart.vertices[vi].s_param.to_bits(), node.s_param.to_bits());
            assert!(chart_corners.insert(vi));
            corners += 1;
        }
        assert_eq!(corners, node.chart_vertices.len());
        assert!(corners > 0);
        // Verify all original incident face supports against the canonical nonzero
        // vertex/barycentric set, including chart seam copies.
        for (&tri, source) in chart.indices.as_chunks::<3>().0.iter().zip(ancestors) {
            for (v, weights) in tri.into_iter().zip(source.barycentric) {
                if physical[v as usize] != node.stable_id {
                    continue;
                }
                let key = |ids: [u32; 3], w: [f64; 3]| {
                    let mut q: Vec<_> = ids
                        .into_iter()
                        .zip(w)
                        .filter(|(_, w)| *w != 0.)
                        .map(|(id, w)| (id, w.to_bits()))
                        .collect();
                    q.sort_unstable();
                    q
                };
                assert_eq!(
                    key(source.source_vertices, weights),
                    key(node.source.source_vertices, node.source.barycentric)
                );
            }
        }
        let [lo, hi] = map.region().free_s_bounds();
        let expected = if rim.contains(&node.dense_index) {
            KinematicRole::PinnedRim
        } else if node.s_param < lo || node.s_param > hi {
            KinematicRole::PinnedOutsideRegion
        } else {
            KinematicRole::Free
        };
        assert_eq!(node.role, expected);
        roles[match node.role {
            KinematicRole::PinnedRim => 0,
            KinematicRole::PinnedOutsideRegion => 1,
            KinematicRole::Free => 2,
        }] += 1;
    }
    assert_eq!(roles.iter().sum::<usize>(), map.nodes().len());
    assert!(roles.iter().all(|&n| n > 0));
    assert_eq!(roles[0], rim.len());
    for repair in &frozen.retired {
        let edge = repair.replacement_edge;
        assert!(map.rim().iter().any(|r| {
            let e = r.map(|i| map.nodes()[i as usize].stable_id);
            e == edge || e == [edge[1], edge[0]]
        }));
    }
    for (i, face) in map.faces().iter().enumerate() {
        assert_eq!(face.stable_id, frozen.faces[i].stable_id);
        assert_eq!(face.dense_vertices, frozen.envelope.faces()[i]);
        assert_eq!(face.stable_vertices, frozen.faces[i].stable_vertices);
        assert_eq!(
            face.dense_vertices
                .map(|v| map.nodes()[v as usize].stable_id),
            face.stable_vertices
        );
    }
    assert_eq!(map.faces().len(), frozen.faces.len());
    roles
}

fn verify_targets(
    replay: &FrozenRimReplay,
    map: &KinematicTargetMap,
    targets: &KinematicTargetFrame,
) {
    let frame = replay.current();
    assert_eq!(targets.source_identity, *replay.source_identity());
    assert_eq!(targets.region, map.region());
    assert_eq!(targets.piece_id, replay.layer.piece_id);
    assert_eq!(targets.side, replay.layer.side);
    assert_eq!(targets.time_sec, frame.time_sec);
    // Reconstruct the fixed-ground source pose independently of the adapter.
    let (pose, _, pal) = evaluate_loading_palette(
        &replay.skeleton,
        &replay.recipe.pose,
        replay.region,
        frame.time_sec,
        Loading::Direct,
    );
    assert_eq!(targets.pose, pose);
    let mats = palette_mat4s(&pal);
    let points: Vec<_> = replay
        .template
        .vertices
        .iter()
        .map(|v| skin_point(Vec3::from(v.position), &v.joints, &v.weights, &mats).as_dvec3())
        .collect();
    assert_eq!(
        points,
        frame
            .body()
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position).as_dvec3())
            .collect::<Vec<_>>()
    );
    let mut normals = vec![DVec3::ZERO; points.len()];
    for &tri in replay.template.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| points[i as usize]);
        for id in tri {
            normals[id as usize] += (b - a).cross(c - a);
        }
    }
    let h = frame.geometry.envelope.offsets();
    assert_eq!(targets.targets.len(), map.nodes().len());
    for (i, (target, node)) in targets.targets.iter().zip(map.nodes()).enumerate() {
        let support = node.source;
        let p = support
            .source_vertices
            .into_iter()
            .zip(support.barycentric)
            .map(|(id, w)| points[id as usize] * w)
            .sum::<DVec3>();
        let n = support
            .source_vertices
            .into_iter()
            .zip(support.barycentric)
            .map(|(id, w)| normals[id as usize].normalize_or_zero() * w)
            .sum::<DVec3>()
            .normalize();
        let q = position(target.placement);
        assert_eq!(target.dense_index, node.dense_index);
        assert_eq!(target.stable_id, node.stable_id);
        assert!(p.distance(target.source_anchor_m) <= 1e-10);
        assert!(n.distance(target.source_normal) <= 1e-10);
        assert!(q.distance(p + n * (replay.layer.stand_off_m + h.inner_m)) <= 1e-10);
        assert_eq!(target.source_anchor_m, frame.geometry.retained_anchors_m[i]);
        assert_eq!(q, frame.geometry.envelope.middle()[i]);
        assert!(q.is_finite() && target.source_normal.is_finite());
        assert_eq!(
            matches!(target.placement, KinematicPlacement::FreeReference { .. }),
            node.role == KinematicRole::Free
        );
    }
    if pose.knee_bend > 0.01 || pose.heel_arch > 0.01 {
        let preview = palette_mat4s(&evaluate_pose(&replay.skeleton, &pose, 0.));
        let difference = replay
            .template
            .vertices
            .iter()
            .zip(&points)
            .map(|(v, p)| {
                skin_point(Vec3::from(v.position), &v.joints, &v.weights, &preview)
                    .as_dvec3()
                    .distance(*p)
            })
            .fold(0., f64::max);
        assert!(difference > 0.001);
        eprintln!(
            "KINEMATIC_TARGET_GROUND {:?} fixed_vs_preview_mm={:.9}",
            map.region(),
            difference * 1000.
        );
    }
}

#[test]
#[ignore = "real frozen-rim kinematic target map audit"]
fn current_source_pin_and_free_targets_repeat_reverse() {
    for region in [DynamicRegion::Ankle, DynamicRegion::Knee] {
        let mut replay = fixture(region);
        let mut repeat = fixture(region);
        let map = replay.kinematic_target_map().unwrap();
        let roles = verify_map(&replay, &map);
        let initial = map.targets(&replay).unwrap();
        assert_eq!(initial, map.targets(&repeat).unwrap());
        verify_targets(&replay, &map, &initial);
        let mut last = None;
        for _ in 0..30 {
            let before = map.targets(&replay).unwrap();
            let outcome = replay.advance(1. / 60.).unwrap();
            assert_eq!(outcome, repeat.advance(1. / 60.).unwrap());
            assert!(outcome.advanced_sec > 0.);
            let after = map.targets(&replay).unwrap();
            assert_eq!(after, map.targets(&repeat).unwrap());
            assert_eq!(after, map.targets(&replay).unwrap());
            last = Some((before, after, outcome.advanced_sec));
            if replay.current().time_sec >= 0.32 {
                break;
            }
        }
        assert!(replay.current().time_sec >= 0.32);
        let (before, end, dt) = last.unwrap();
        verify_targets(&replay, &map, &end);
        let mut displacement = [0_f64; 3];
        for ((a, b), node) in initial.targets.iter().zip(&end.targets).zip(map.nodes()) {
            let k = match node.role {
                KinematicRole::PinnedRim => 0,
                KinematicRole::PinnedOutsideRegion => 1,
                KinematicRole::Free => 2,
            };
            displacement[k] =
                displacement[k].max(position(a.placement).distance(position(b.placement)));
        }
        assert!(displacement[0] > 1e-4 && displacement[2] > 1e-4);
        let backward = replay.advance(-dt).unwrap();
        assert!(backward.advanced_sec < 0.);
        assert_eq!(map.targets(&replay).unwrap(), before);
        assert!(replay.advance(dt).unwrap().advanced_sec > 0.);
        assert_eq!(map.targets(&replay).unwrap(), end);
        assert_eq!(verify_map(&replay, &map), roles);
        if region == DynamicRegion::Knee {
            let mut refused = false;
            for _ in 0..12 {
                let old_targets = map.targets(&replay).unwrap();
                let outcome = replay.advance(1. / 60.).unwrap();
                assert_eq!(outcome, repeat.advance(1. / 60.).unwrap());
                assert_eq!(map.targets(&replay).unwrap(), map.targets(&repeat).unwrap());
                if outcome.advanced_sec == 0. {
                    assert_eq!(outcome.attempts.len(), 8);
                    assert!(
                        outcome
                            .attempts
                            .iter()
                            .all(|a| a.verdict != Verdict::CertifiedClear)
                    );
                    assert_eq!(map.targets(&replay).unwrap(), old_targets);
                    eprintln!(
                        "KINEMATIC_TARGETS_REFUSAL Knee t={} attempts=8 target_frame_unchanged=true",
                        old_targets.time_sec
                    );
                    refused = true;
                    break;
                }
            }
            assert!(refused, "knee must retain the known rim budget refusal");
        }
        eprintln!(
            "KINEMATIC_TARGETS {:?} t={} rim/outside/free={roles:?} max_displacement_mm={:?} reverse_exact=true",
            region,
            end.time_sec,
            displacement.map(|x| x * 1000.)
        );
    }
}

#[test]
#[ignore = "real frozen-rim kinematic target fault audit"]
fn kinematic_targets_fail_closed_on_wrong_or_missing_source() {
    let mut replay = fixture(DynamicRegion::Ankle);
    let other = fixture(DynamicRegion::Knee);
    let map = replay.kinematic_target_map().unwrap();
    let baseline = map.targets(&replay).unwrap();
    // The source topology alone is not enough: the free-dof policy differs.
    assert_eq!(map.source_identity(), other.source_identity());
    assert!(map.targets(&other).is_err());
    let dropped = replay.supports.pop().unwrap();
    assert!(map.targets(&replay).is_err());
    assert!(replay.kinematic_target_map().is_err());
    replay.supports.push(dropped);
    let id = map.nodes()[0].stable_id as usize;
    let saved = replay.supports[id];
    replay.supports[id].barycentric[0] += 1e-9;
    assert!(map.targets(&replay).is_err());
    assert!(replay.kinematic_target_map().is_err());
    replay.supports[id] = saved;
    let original_time = replay.current.time_sec;
    let original_pose = replay.current.pose.clone();
    let original_palette = replay.current.palette;
    // A valid-range timestamp cannot label neutral geometry as a moving frame.
    replay.current.time_sec = 0.3333334;
    assert_eq!(
        map.targets(&replay).unwrap_err(),
        "kinematic frame time or pose mismatch"
    );
    // Changing both pose and palette to the correct new values is still
    // insufficient: the old source body has not followed the prescribed pose.
    let (pose, _, skin) = evaluate_loading_palette(
        &replay.skeleton,
        &replay.recipe.pose,
        replay.region,
        replay.current.time_sec,
        Loading::Direct,
    );
    replay.current.pose = pose;
    replay.current.palette = palette_mat4s(&skin);
    assert_eq!(
        map.targets(&replay).unwrap_err(),
        "kinematic frame posed source body mismatch"
    );
    replay.current.time_sec = original_time;
    replay.current.pose = original_pose.clone();
    replay.current.palette = original_palette;
    replay.current.pose.heel_arch = 0.2;
    assert_eq!(
        map.targets(&replay).unwrap_err(),
        "kinematic frame time or pose mismatch"
    );
    replay.current.pose = original_pose.clone();
    replay.current.pose.transition_duration = f32::NAN;
    assert_eq!(
        map.targets(&replay).unwrap_err(),
        "kinematic frame time or pose mismatch"
    );
    replay.current.pose = original_pose;
    let mut changed_palette = original_palette[0].to_cols_array();
    changed_palette[12] += 0.001;
    replay.current.palette[0] = Mat4::from_cols_array(&changed_palette);
    assert_eq!(
        map.targets(&replay).unwrap_err(),
        "kinematic frame fixed-ground palette mismatch"
    );
    changed_palette[12] = f32::NAN;
    replay.current.palette[0] = Mat4::from_cols_array(&changed_palette);
    assert_eq!(
        map.targets(&replay).unwrap_err(),
        "kinematic frame fixed-ground palette mismatch"
    );
    replay.current.palette = original_palette;
    replay.current.body.indices.swap(0, 1);
    assert!(map.targets(&replay).is_err());
    replay.current.body.indices.swap(0, 1);
    let saved = replay.current.body.vertices[0].position;
    replay.current.body.vertices[0].position[0] = f32::NAN;
    assert!(map.targets(&replay).is_err());
    replay.current.body.vertices[0].position = saved;
    let source_vertex = map.nodes()[0]
        .source
        .source_vertices
        .into_iter()
        .zip(map.nodes()[0].source.barycentric)
        .find(|(_, w)| *w > 0.)
        .unwrap()
        .0 as usize;
    let saved = replay.current.body.vertices[source_vertex].position;
    replay.current.body.vertices[source_vertex].position[0] += 0.001;
    assert!(map.targets(&replay).is_err());
    replay.current.body.vertices[source_vertex].position = saved;
    let saved = replay.current.geometry.retained_anchors_m.pop().unwrap();
    assert!(map.targets(&replay).is_err());
    replay.current.geometry.retained_anchors_m.push(saved);
    let saved = replay.current.geometry.retained_anchors_m[0];
    replay.current.geometry.retained_anchors_m[0] += DVec3::X * 0.000001;
    assert!(map.targets(&replay).is_err());
    replay.current.geometry.retained_anchors_m[0] = saved;
    assert!(replay.advance(f32::NAN).is_err());
    assert_eq!(map.targets(&replay).unwrap(), baseline);
    assert_eq!(
        baseline,
        replay
            .kinematic_target_map()
            .unwrap()
            .targets(&replay)
            .unwrap()
    );
    let [lo, hi] = DynamicRegion::Ankle.free_s_bounds();
    assert_eq!(role(DynamicRegion::Ankle, lo, false), KinematicRole::Free);
    assert_eq!(role(DynamicRegion::Ankle, hi, false), KinematicRole::Free);
    assert_eq!(
        role(DynamicRegion::Ankle, lo, true),
        KinematicRole::PinnedRim
    );
    assert_eq!(
        role(DynamicRegion::Ankle, lo - 0.00001, false),
        KinematicRole::PinnedOutsideRegion
    );
    assert_eq!(
        role(DynamicRegion::Ankle, hi + 0.00001, false),
        KinematicRole::PinnedOutsideRegion
    );
    eprintln!(
        "KINEMATIC_TARGETS_FAULTS wrong_region/missing_support/barycentric/stale_in_range_time/coordinated_wrong_time_pose_palette/finite_and_nonfinite_pose_palette/winding/nonfinite_body/wrong_body_position/missing_anchor/stale_anchor/invalid_time all rejected; baseline exact"
    );
}
