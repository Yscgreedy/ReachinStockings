use super::*;
use barrier::{EndpointPair, PairStatus};
use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, thickness::ThicknessProfile};

fn fixture() -> FrozenRimReplay {
    let mut r = Recipe::default();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleAthletic;
    r.silhouette.cut_type = CutType::KneeHigh;
    r.silhouette.open_toe = true;
    r.silhouette.s_start = 0.065;
    r.silhouette.s_end = 0.48;
    r.silhouette.thigh_squish = 0.;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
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
    FrozenRimReplay::new(&r, layer, DynamicRegion::Ankle, 0.003, &[]).unwrap()
}

fn counts(p: &[EndpointPair]) -> [usize; 6] {
    let mut n = [0; 6];
    for p in p {
        n[match p.status {
            PairStatus::BodyBody => 0,
            PairStatus::SamePieceIncident => 1,
            PairStatus::Inactive => 2,
            PairStatus::Active => 3,
            PairStatus::HardViolation => 4,
            PairStatus::Ambiguous => 5,
        }] += 1;
    }
    n
}

// Direct O(F²) static AABB enumeration, independent of the BVH traversal.
fn brute_inventory(faces: &[Face]) -> Vec<[Id; 2]> {
    let mut s: Vec<_> = faces.iter().collect();
    s.sort_by_key(|f| f.id);
    let b: Vec<_> = s
        .iter()
        .map(|f| {
            let pad = f.activation_m + 1e-10;
            (
                f.end.iter().copied().reduce(DVec3::min).unwrap() - DVec3::splat(pad),
                f.end.iter().copied().reduce(DVec3::max).unwrap() + DVec3::splat(pad),
            )
        })
        .collect();
    let e = DVec3::splat(1e-7);
    let mut keys = Vec::new();
    for (i, &(lo, hi)) in b.iter().enumerate() {
        for (j, &(l, h)) in b.iter().enumerate().skip(i + 1) {
            if (lo.cmple(h + e) & l.cmple(hi + e)).all() {
                keys.push([s[i].id, s[j].id]);
            }
        }
    }
    keys
}

fn free_weight(p: &EndpointPair, roles: &BTreeMap<VertexId, VertexRole>) -> f64 {
    p.witness.map_or(0., |w| {
        [w.a, w.b]
            .into_iter()
            .flat_map(|s| s.corners.into_iter().zip(s.weights))
            .filter(|(id, _)| roles[id] == VertexRole::FreeCloth)
            .map(|(_, w)| w)
            .sum()
    })
}

fn audit(
    faces: &[Face],
    roles: &BTreeMap<VertexId, VertexRole>,
    r: &EndpointReport,
    tag: &str,
) -> usize {
    let old = contact::certify_scene(faces, true);
    assert_eq!(old.verdict, Verdict::CertifiedClear, "{tag}");
    assert_eq!(r.pairs.len(), old.candidates.len());
    assert_eq!(
        r.pairs.iter().map(|p| p.ids).collect::<Vec<_>>(),
        brute_inventory(faces)
    );
    let n = counts(&r.pairs);
    let mut free_active = 0;
    let mut min_gap = f64::INFINITY;
    let mut max_delta = 0_f64;
    let mut ties = 0;
    let mut parallel = 0;
    let mut other = 0;
    for (a, b) in r.pairs.iter().zip(&old.candidates) {
        assert_eq!(a.ids, b.ids);
        assert_eq!(a.activation_m, b.activation_m);
        if let Some(w) = a.witness {
            assert_eq!(a.hard_m, b.hard_m);
            let err = (w.distance_m - b.start.distance_m).abs();
            max_delta = max_delta.max(err);
            // The prior interval witness is an independent implementation;
            // agree at every resolved candidate, but never use its weights
            // as an energy gradient or substitute for new separating checks.
            if matches!(a.status, PairStatus::Active | PairStatus::Inactive) {
                assert!(err <= 2e-10, "{tag} {a:?} old={b:?}");
            }
            min_gap = min_gap.min(w.distance_m - a.hard_m);
            if a.status == PairStatus::Active && free_weight(a, roles) > 0. {
                free_active += 1;
            }
            if a.status == PairStatus::Ambiguous {
                if w.tied_supports > 1 {
                    ties += 1;
                } else if w.near_parallel {
                    parallel += 1;
                } else {
                    other += 1;
                }
            }
        }
    }
    assert_eq!(n[4], 0, "{tag}");
    assert_eq!(r.forces.is_some(), n[5] == 0, "{tag}");
    if let Some(f) = &r.forces {
        assert!(f.energy_j.is_finite());
        assert!(f.net_force_n.length() <= 1e-10 && f.net_torque_about_origin_nm.length() <= 1e-10);
    }
    eprintln!(
        "C3A_REAL {tag} faces={} pairs={} certificates={} body_body={} incident={} inactive={} active={} hard={} ambiguous={} tie={} near_parallel={} projection_or_activation={} active_free={} min_candidate_gap_um={:.9} old_distance_delta_m={max_delta:e} assembled_E={:?}",
        faces.len(),
        r.pairs.len(),
        old.certificates,
        n[0],
        n[1],
        n[2],
        n[3],
        n[4],
        n[5],
        ties,
        parallel,
        other,
        free_active,
        min_gap * 1e6,
        r.forces.as_ref().map(|f| f.energy_j)
    );
    free_active
}

fn endpoint_gradient_probe(
    faces: &[Face],
    roles: &BTreeMap<VertexId, VertexRole>,
    r: &EndpointReport,
) {
    let force = r
        .forces
        .as_ref()
        .expect("real supported force probe needs complete energy");
    let free: Vec<_> = force
        .vertices
        .iter()
        .filter(|v| v.role == VertexRole::FreeCloth)
        .collect();
    let norm = free
        .iter()
        .map(|v| v.force_n.length_squared())
        .sum::<f64>()
        .sqrt();
    assert!(norm.is_finite() && norm > 1e-10);
    let max = free.iter().map(|v| v.force_n.length()).fold(0., f64::max);
    let direction: BTreeMap<_, _> = free.iter().map(|v| (v.id, v.force_n / norm)).collect();
    let eval = |h: f64| {
        let mut s = faces.to_vec();
        for f in &mut s {
            for (i, vertex_id) in f.physical_vertex_id.into_iter().enumerate() {
                if let Some(d) = direction.get(&VertexId {
                    piece_id: f.id.piece_id,
                    vertex_id,
                }) {
                    f.end[i] += *d * h;
                }
            }
            f.start = f.end;
        }
        assert_eq!(
            contact::certify_scene(&s, true).verdict,
            Verdict::CertifiedClear
        );
        barrier::evaluate(&s, roles, r.kappa_n_m)
            .unwrap()
            .forces
            .unwrap()
            .energy_j
    };
    for h in [1e-8, 5e-9] {
        let fd = (eval(h) - eval(-h)) / (2. * h);
        let error = (fd + norm).abs();
        assert!(
            error <= 1e-10_f64.max(norm * 1e-5),
            "actual full endpoint FD error {error:e} vs {norm:e}"
        );
        eprintln!(
            "C3A_REAL_FD h_m={h:e} analytic_n={:e} fd_n={fd:e} abs_error_n={error:e} max_free_force_n={max:e} free_sum_n={:?} pin_sum_n={:?} body_sum_n={:?} net_force_n={:e} net_torque_nm={:e}",
            -norm,
            force.free_cloth_n,
            force.fixed_cloth_n,
            force.body_n,
            force.net_force_n.length(),
            force.net_torque_about_origin_nm.length()
        );
    }
}

fn negative_scene(faces: &[Face], roles: &BTreeMap<VertexId, VertexRole>, r: &EndpointReport) {
    let p = r
        .pairs
        .iter()
        .find(|p| {
            p.status == PairStatus::Active && free_weight(p, roles) > 0. && p.ids[0].piece_id == 0
        })
        .or_else(|| {
            r.pairs
                .iter()
                .find(|p| p.status == PairStatus::Active && free_weight(p, roles) > 0.)
        })
        .unwrap();
    let w = p.witness.unwrap();
    let normal = w.normal_a_to_b.unwrap();
    let norm = w.distance_m - p.hard_m + 2e-7;
    let mut shift = BTreeMap::new();
    // Move only the supported free vertices on one side toward the opposing
    // support, producing a known hard upper bound without modifying source.
    let a_weight =
        w.a.corners
            .iter()
            .zip(w.a.weights)
            .filter(|(id, _)| roles[id] == VertexRole::FreeCloth)
            .map(|(_, w)| w)
            .sum::<f64>();
    let (s, direction, sum) = if a_weight > 0. {
        (w.a, normal, a_weight)
    } else {
        let sum =
            w.b.corners
                .iter()
                .zip(w.b.weights)
                .filter(|(id, _)| roles[id] == VertexRole::FreeCloth)
                .map(|(_, w)| w)
                .sum::<f64>();
        (w.b, -normal, sum)
    };
    for (id, w) in s.corners.into_iter().zip(s.weights) {
        if w > 0. && roles[&id] == VertexRole::FreeCloth {
            shift.insert(id, direction * (norm / sum));
        }
    }
    let mut bad = faces.to_vec();
    for f in &mut bad {
        for (i, vertex_id) in f.physical_vertex_id.into_iter().enumerate() {
            if let Some(d) = shift.get(&VertexId {
                piece_id: f.id.piece_id,
                vertex_id,
            }) {
                f.end[i] += *d;
            }
        }
        f.start = f.end;
    }
    let got = barrier::evaluate(&bad, roles, 20.).unwrap();
    assert!(got.forces.is_none());
    let q = got.pairs.iter().find(|q| q.ids == p.ids).unwrap();
    assert_eq!(q.status, PairStatus::HardViolation);
    assert_ne!(
        contact::certify_scene(&bad, true).verdict,
        Verdict::CertifiedClear
    );
    eprintln!(
        "C3A_REAL_HARD_NEGATIVE ids={:?} old_distance_m={:e} new_distance_m={:e} hard_m={:e} moved_free_nodes={}",
        p.ids,
        w.distance_m,
        q.witness.unwrap().distance_m,
        p.hard_m,
        shift.len()
    );
}

#[test]
fn frozen_athletic_complete_endpoint_inventory_and_hard_negative() {
    let mut replay = fixture();
    let identity = replay.identity.clone();
    let mut supported = 0;
    let mut tested_negative = false;
    for (i, t) in [0., 8. / 30., 0.275, 0.28333334].into_iter().enumerate() {
        if i == 1 {
            for _ in 0..8 {
                let step = replay.advance(1. / 30.).unwrap();
                assert!((step.advanced_sec - 1. / 30.).abs() < 1e-6);
            }
        } else if i > 1 {
            let dt = t - replay.current.time_sec;
            let step = replay.advance(dt).unwrap();
            assert!((step.advanced_sec - dt).abs() < 1e-6);
        }
        assert!((t - replay.current.time_sec).abs() < 1e-6);
        let before = replay.current.geometry.envelope.middle().to_vec();
        let receipt = replay.endpoint_contact_audit(20.).unwrap();
        assert_eq!(receipt.source_identity, identity);
        assert_eq!(receipt.source_time_sec, replay.current.time_sec);
        let (faces, roles) = static_faces(&replay).unwrap();
        let eligible = audit(
            &faces,
            &roles,
            &receipt.endpoint,
            &format!("accepted_t={:.9}", receipt.source_time_sec),
        );
        assert_eq!(
            receipt.endpoint,
            barrier::evaluate(&faces, &roles, 20.).unwrap()
        );
        supported += eligible;
        if eligible > 0 && !tested_negative {
            endpoint_gradient_probe(&faces, &roles, &receipt.endpoint);
            negative_scene(&faces, &roles, &receipt.endpoint);
            tested_negative = true;
        }
        assert_eq!(before, replay.current.geometry.envelope.middle());
        assert_eq!(replay.identity, identity);
    }
    if supported == 0 {
        // A bounded inward perturbation of the actual neutral free nodes
        // may expose a supported active pair. Do not accept a sample that
        // fails the complete swept middle, deformed endpoint, independent
        // original-body or explicit linear shell gate.
        let replay = fixture();
        let (faces, roles) = static_faces(&replay).unwrap();
        let map = replay.kinematic_target_map().unwrap();
        let frame = map.targets(&replay).unwrap();
        let base = &replay.current.geometry.envelope;
        let normals = frame
            .targets
            .iter()
            .map(|t| t.source_normal)
            .collect::<Vec<_>>();
        for amplitude in [0.000025, 0.00005, 0.000075, 0.0001] {
            let mut middle = base.middle().to_vec();
            let mut shifts = BTreeMap::new();
            for n in map.nodes().iter().filter(|n| n.role == KinematicRole::Free) {
                let i = n.dense_index as usize;
                let delta = -normals[i] * amplitude;
                middle[i] += delta;
                shifts.insert(n.stable_id, delta);
            }
            let mut scene = faces.clone();
            for f in scene.iter_mut().filter(|f| f.surface == Surface::Cloth) {
                for (i, id) in f.physical_vertex_id.iter().enumerate() {
                    if let Some(d) = shifts.get(id) {
                        f.end[i] += *d;
                    }
                }
            }
            let full = contact::certify_scene(&scene, true);
            if full.verdict != Verdict::CertifiedClear {
                eprintln!(
                    "C3A_PROBE_REFUSAL amplitude_m={amplitude:e} mid={:?}",
                    full.verdict
                );
                continue;
            }
            let env = match base.deformed_against_body(middle, replay.current.body()) {
                Ok(env) => env,
                Err(reason) => {
                    eprintln!(
                        "C3A_PROBE_REFUSAL amplitude_m={amplitude:e} deformed_endpoint={reason}"
                    );
                    continue;
                }
            };
            if !initial_resample::independent_static(&env, replay.current.body()) {
                eprintln!("C3A_PROBE_REFUSAL amplitude_m={amplitude:e} independent_endpoint");
                continue;
            }
            let offsets = |e: &Envelope| {
                let h = e.offsets();
                (
                    h.material,
                    [
                        h.inner_m,
                        h.outer_m,
                        h.soft_inner_m,
                        h.soft_outer_m,
                        h.air_m,
                    ],
                )
            };
            assert_eq!(offsets(base), offsets(&env));
            assert_eq!(base.shell_faces(), env.shell_faces());
            assert!(env.body_gap_m().is_some());
            let start = [base.inner(), base.outer()].concat();
            let end = [env.inner(), env.outer()].concat();
            let explicit: Vec<_> = base
                .shell_faces()
                .iter()
                .enumerate()
                .map(|(i, &ids)| Face {
                    id: Id {
                        piece_id: 1,
                        primitive_id: i as u32,
                    },
                    surface: Surface::Cloth,
                    physical_vertex_id: ids,
                    start: ids.map(|id| start[id as usize]),
                    end: ids.map(|id| end[id as usize]),
                    hard_m: 0.,
                    activation_m: 0.,
                })
                .collect();
            // Independently reconstruct all explicit inner, outer and cut-wall
            // trajectories, rather than assuming a clear middle proves them.
            let expected = contact::certify(&explicit);
            let shell = match base.certify_linear_report(&env) {
                Ok(report) => report,
                Err(reason) => {
                    assert_ne!(expected.verdict, Verdict::CertifiedClear);
                    eprintln!(
                        "C3A_PROBE_REFUSAL amplitude_m={amplitude:e} shell={reason} verdict={:?}",
                        expected.verdict
                    );
                    continue;
                }
            };
            assert_eq!(shell, expected);
            assert_eq!(shell.verdict, Verdict::CertifiedClear);
            eprintln!(
                "C3A_PROBE_SHELL amplitude_m={amplitude:e} faces={} walls={} candidates={} certificates={}",
                explicit.len(),
                explicit.len() - 2 * env.faces().len(),
                shell.candidates.len(),
                shell.certificates
            );
            for f in &mut scene {
                f.start = f.end;
            }
            let r = barrier::evaluate(&scene, &roles, 20.).unwrap();
            let n = audit(
                &scene,
                &roles,
                &r,
                &format!("certified_inward_m={amplitude:e}"),
            );
            supported += n;
            if n > 0 {
                endpoint_gradient_probe(&scene, &roles, &r);
                negative_scene(&scene, &roles, &r);
                tested_negative = true;
                break;
            }
        }
    }
    assert!(
        supported > 0,
        "no supported active free pair on accepted source or certified probe"
    );
    assert!(tested_negative);
}
