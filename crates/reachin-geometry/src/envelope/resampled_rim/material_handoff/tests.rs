use super::*;
use crate::dynamics::guarded::{
    Layer, frozen_replay::FrozenRimReplay, initial_resample::try_neutral_rim_resample,
};
use crate::envelope::Policy;
use reachin_core::{
    BuiltinMannequin, CutType, ExportFitBasis,
    dynamics::DynamicRegion,
    leg_override::LegSide,
    thickness::{Session, ThicknessProfile},
};

fn fixture() -> (Recipe, Layer) {
    let mut r = Recipe::default();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleAthletic;
    r.silhouette.cut_type = CutType::KneeHigh;
    r.silhouette.open_toe = true;
    r.silhouette.s_start = 0.065;
    r.silhouette.s_end = 0.48;
    r.silhouette.thigh_squish = 0.;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    (
        r,
        Layer {
            piece_id: 1,
            side: LegSide::Left,
            session: Session::new(ThicknessProfile::coupons(false)[0].clone(), [1.; 2]).unwrap(),
            policy: Policy {
                inner_fraction: 0.5,
                air_m: 0.00001,
                buffer_m: 0.0001,
            },
            stand_off_m: 0.0002,
        },
    )
}

#[test]
fn analytic_partial_overlay_and_invalid_density() {
    let weights = vec![[1., 0., 0.], [0.5, 0.5, 0.], [0.5, 0., 0.5]];
    let overlap = PatchOverlay {
        old_face: 0,
        source_triangle: 0,
        source_vertices: [0, 1, 2],
        reference_area_m2: 0.125,
        old_weights: weights.clone(),
        new_weights: weights.clone(),
        source_weights: weights,
    };
    let got = integral([DVec2::ZERO, DVec2::X, DVec2::Y], &overlap).unwrap();
    let expected = [1. / 12., 1. / 48., 1. / 48.];
    for (x, y) in got.into_iter().zip(expected) {
        assert!((x - y).abs() < 1e-16);
    }
    assert!(got[0] > overlap.reference_area_m2 / 3.);
    let mut bad = overlap.clone();
    bad.reference_area_m2 *= 2.;
    assert!(integral([DVec2::ZERO, DVec2::X, DVec2::Y], &bad).is_err());
    let (mut r, _) = fixture();
    let rho = nominal_density(&r).unwrap();
    assert_eq!(rho, f64::from(r.industrial.areal_density_kg_m2()));
    r.industrial.fabric_source = Source::Measured;
    // A measured relaxed-size input does not turn the density estimate into a measurement.
    assert_eq!(rho, nominal_density(&r).unwrap());
    r.industrial.loop_length_mm = f64::NAN;
    assert!(nominal_density(&r).is_err());
    r.industrial.loop_length_mm = 1e300;
    assert!(nominal_density(&r).is_err());
}

fn independently_integrate(o: &PatchOverlay, new_area: f64) -> [f64; 3] {
    // Centroid from the oriented polygon in the destination reference
    // simplex, independent of the production old-coordinate fan.
    let p: Vec<_> = o
        .new_weights
        .iter()
        .map(|w| DVec2::new(w[1], w[2]))
        .collect();
    let mut area2 = 0.;
    let mut centroid_sum = DVec2::ZERO;
    for i in 0..p.len() {
        let a = p[i];
        let b = p[(i + 1) % p.len()];
        let d = a.perp_dot(b);
        area2 += d;
        centroid_sum += (a + b) * d;
    }
    let c = centroid_sum / (3. * area2);
    let a = new_area * area2.abs();
    [1. - c.x - c.y, c.x, c.y].map(|w| a * w)
}

#[test]
#[ignore = "actual Athletic source and certified replay nominal mass audit"]
fn frozen_athletic_mass_conservation_and_seam() {
    let (r, l) = fixture();
    let mut replay = FrozenRimReplay::new(&r, l.clone(), DynamicRegion::Ankle, 0.003, &[]).unwrap();
    let ledger = replay.nominal_material_reference().unwrap();
    let frozen = replay.frozen();
    let mut from_old = vec![0.; ledger.original_faces().len()];
    let mut from_node = vec![0.; ledger.nodes().len()];
    let mut by_pair = BTreeMap::new();
    for c in ledger.contributions() {
        assert_eq!(
            c.stable_node,
            ledger.nodes()[c.dense_node as usize].stable_id
        );
        assert_eq!(
            c.mass_kg,
            c.supported_area_m2 * ledger.estimated_areal_density_kg_m2()
        );
        from_old[c.old_face] += c.supported_area_m2;
        from_node[c.dense_node as usize] += c.mass_kg;
        assert!(
            by_pair
                .insert(
                    (c.old_face, c.physical_face_id, c.stable_node),
                    c.supported_area_m2
                )
                .is_none()
        );
    }
    assert_eq!(ledger.source_identity(), replay.source_identity());
    assert_eq!(ledger.original_faces().len(), 813);
    assert_eq!(ledger.physical_faces().len(), 811);
    assert_eq!(ledger.nodes().len(), 453);
    assert_eq!(frozen.retired.len(), 2);
    assert_eq!(
        ledger.estimated_areal_density_kg_m2(),
        f64::from(r.industrial.areal_density_kg_m2())
    );
    let (reference, _) = Reference::source(&r, l.side, None).unwrap();
    let (chart, _, sources, physical) = reference.chart();
    let scale = DVec2::from_array(ledger.relaxed_scale_m());
    let mut seam_coordinates = BTreeMap::<u32, Vec<f64>>::new();
    let mut canonical = BTreeMap::<u32, DVec2>::new();
    let mut max_periodic_residual: f64 = 0.;
    for (v, &id) in chart.vertices.iter().zip(physical) {
        seam_coordinates
            .entry(id)
            .or_default()
            .push(f64::from(v.uv[0]));
        let point = DVec2::from_array(v.uv.map(f64::from));
        let first = *canonical.entry(id).or_insert(point);
        assert_eq!(first.y, point.y);
        let delta = point.x - first.x;
        max_periodic_residual = max_periodic_residual.max((delta - delta.round()).abs());
    }
    let seam: BTreeSet<_> = seam_coordinates
        .iter()
        .filter_map(|(&id, u)| {
            u.iter()
                .any(|a| u.iter().any(|b| ((a - b).abs() - 1.).abs() < 1e-6))
                .then_some(id)
        })
        .collect();
    assert!(
        !seam.is_empty(),
        "actual fixture must cross periodic U seam"
    );
    let by_stable: BTreeMap<_, _> = ledger
        .nodes()
        .iter()
        .enumerate()
        .map(|(i, n)| (n.stable_id, i))
        .collect();
    let mut seam_retained = 0;
    for id in seam {
        if let Some(&i) = by_stable.get(&id) {
            seam_retained += 1;
            assert!(ledger.nodes()[i].mass_kg > 0.);
            assert_eq!(from_node[i], ledger.nodes()[i].mass_kg);
        }
    }
    assert!(seam_retained > 0);
    assert_eq!(
        max_periodic_residual,
        ledger.max_periodic_corner_residual_turns()
    );
    assert!(max_periodic_residual > 0. && max_periodic_residual <= PERIODIC_COPY_TOLERANCE_TURNS);
    let mut independently_summed = 0.;
    let mut raw_chart_area = 0.;
    let mut area_delta_bound = 0.;
    for (i, (&ids, src)) in chart
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(sources)
        .enumerate()
    {
        let raw = ids.map(|id| canonical[&physical[id as usize]]);
        let q = raw.map(|v| {
            let d = v.x - raw[0].x;
            DVec2::new(d - d.round(), v.y - raw[0].y) * scale
        });
        let a = area(q).abs();
        independently_summed += a;
        let raw = ids.map(|id| DVec2::from_array(chart.vertices[id as usize].uv.map(f64::from)));
        let raw_q = raw.map(|v| {
            let d = v.x - raw[0].x;
            DVec2::new(d - d.round(), v.y - raw[0].y) * scale
        });
        let raw_a = area(raw_q).abs();
        raw_chart_area += raw_a;
        let delta_bound =
            max_periodic_residual * scale.x * ((q[1].y - q[0].y).abs() + (q[2].y - q[0].y).abs());
        assert!((a - raw_a).abs() <= delta_bound + 1e-15);
        area_delta_bound += delta_bound;
        let f = &ledger.original_faces()[i];
        assert_eq!(f.old_face, i);
        assert_eq!(f.source_triangle, src.source_triangle);
        assert_eq!(f.source_vertices, src.source_vertices);
        assert_eq!(f.source_weights, src.barycentric);
        assert_eq!(
            f.triangle.stable_vertices,
            ids.map(|id| physical[id as usize])
        );
        assert!(close(a, f.triangle.relaxed_area_m2));
        assert!(close(a, from_old[i]));
    }
    let mut nonuniform = 0;
    let mut multi_parent = 0;
    for (i, (f, receipt)) in frozen.faces.iter().zip(ledger.physical_faces()).enumerate() {
        assert_eq!(f.stable_id, receipt.stable_id);
        assert_eq!(receipt.dense_vertices, frozen.envelope.faces()[i]);
        assert_eq!(receipt.triangle.stable_vertices, f.stable_vertices);
        let q = receipt.triangle.relaxed_corners_m;
        assert!(
            q.iter()
                .all(|a| q.iter().all(|b| (a.x - b.x).abs() < 0.5 * scale.x))
        );
        let a = receipt.triangle.relaxed_area_m2;
        match &f.overlay {
            None => {
                for id in f.stable_vertices {
                    assert_eq!(by_pair[&(f.stable_id as usize, f.stable_id, id)], a / 3.);
                }
            }
            Some(overlays) => {
                multi_parent += usize::from(overlays.len() > 1);
                for o in overlays {
                    let independent = independently_integrate(o, a);
                    for (&id, &want) in f.stable_vertices.iter().zip(&independent) {
                        let got = by_pair[&(o.old_face, f.stable_id, id)];
                        assert!(
                            close(want, got),
                            "independent centroid did not match: {want} {got}"
                        );
                        nonuniform += usize::from(rel(o.reference_area_m2 / 3., got) > 0.01);
                    }
                }
            }
        }
        let [u, v, w] = receipt
            .dense_vertices
            .map(|i| frozen.envelope.middle()[i as usize]);
        let metric = receipt.triangle.worn_bind;
        assert!(close(metric.area_m2, 0.5 * (v - u).cross(w - u).length()));
        assert!(close(a * metric.area_ratio, metric.area_m2));
    }
    assert_eq!(multi_parent, 2);
    assert!(nonuniform > 0);
    for (i, n) in ledger.nodes().iter().enumerate() {
        assert_eq!(n.stable_id, frozen.retained_ids[i]);
        assert!(positive(n.mass_kg));
        assert_eq!(n.mass_kg, from_node[i]);
    }
    for id in frozen.envelope.rim().iter().flatten() {
        assert!(ledger.nodes()[*id as usize].mass_kg > 0.);
    }
    for p in &frozen.retired {
        assert!(!by_stable.contains_key(&p.stable_id));
    }
    let sum_mass = from_node.iter().sum();
    let expected = independently_summed * f64::from(r.industrial.areal_density_kg_m2());
    assert!(close(expected, sum_mass));
    assert!(close(expected, ledger.nominal_mass_kg()));
    assert!(close(independently_summed, ledger.original_area_m2()));
    let worn_area = ledger
        .physical_faces()
        .iter()
        .map(|f| f.triangle.worn_bind.area_m2)
        .sum::<f64>();
    assert!(rel(ledger.original_area_m2(), worn_area) > 1e-3);
    let min_mass = from_node.iter().copied().fold(f64::INFINITY, f64::min);
    eprintln!(
        "NOMINAL_MASS athletic old_faces={} new_faces={} nodes={} seam_nodes={} multi_parent={} nonuniform={} relaxed_area_m2={:.12} worn_area_m2={:.12} density_kg_m2={:.12} mass_kg={:.12} min_node_kg={:.12} relative={:.3e}",
        ledger.original_faces().len(),
        ledger.physical_faces().len(),
        ledger.nodes().len(),
        seam_retained,
        multi_parent,
        nonuniform,
        independently_summed,
        worn_area,
        ledger.estimated_areal_density_kg_m2(),
        sum_mass,
        min_mass,
        rel(expected, sum_mass)
    );
    let seam_mass_delta =
        (independently_summed - raw_chart_area) * ledger.estimated_areal_density_kg_m2();
    let mass_delta_bound = area_delta_bound * ledger.estimated_areal_density_kg_m2();
    assert!(seam_mass_delta.abs() <= mass_delta_bound + 1e-15);
    assert!(
        min_mass < 1e-6,
        "fixture must exercise no minimum mass floor"
    );
    eprintln!(
        "NOMINAL_MASS_SEAM normalized_turn_residual={max_periodic_residual:.12e} equivalent_m={:.12e} raw_chart_area_m2={raw_chart_area:.12} canonical_raw_mass_delta_kg={seam_mass_delta:.12e} bound_kg={mass_delta_bound:.12e}",
        max_periodic_residual * scale.x
    );
    let before = replay.current().geometry.envelope.middle().to_vec();
    let mut max_disp: f64 = 0.;
    // The prescribed sequence initially holds extension; advance until
    // a certified, actually displaced frame rather than a clock-only step.
    for _ in 0..18 {
        let step = replay.advance(1. / 30.).unwrap();
        assert!(step.advanced_sec > 0.);
        max_disp = replay
            .current()
            .geometry
            .envelope
            .middle()
            .iter()
            .zip(&before)
            .map(|(a, b)| a.distance(*b))
            .fold(0., f64::max);
        if max_disp > 1e-5 {
            break;
        }
    }
    assert!(max_disp > 1e-5);
    eprintln!(
        "NOMINAL_MASS_REPLAY time_sec={:.9} displacement_m={max_disp:.9}",
        replay.current().time_sec
    );
    assert_eq!(ledger, replay.nominal_material_reference().unwrap());
}

#[test]
#[ignore = "actual certified static fixture and rejected material provenance mutations"]
fn stale_overlay_and_identity_refuse() {
    let (r, l) = fixture();
    let replay = FrozenRimReplay::new(&r, l.clone(), DynamicRegion::Ankle, 0.003, &[]).unwrap();
    let (reference, _) = Reference::source(&r, l.side, None).unwrap();
    let mut candidate = try_neutral_rim_resample(&r, &l, 0.003, None, &[])
        .unwrap()
        .accepted
        .unwrap();
    let identity = replay.source_identity();
    let original = build(&reference, &r, &candidate, l.stand_off_m, identity).unwrap();
    assert_eq!(original, replay.nominal_material_reference().unwrap());
    let i = candidate
        .faces
        .iter()
        .position(|f| f.overlay.as_ref().is_some_and(|o| o.len() > 1))
        .unwrap();
    let saved = candidate.faces[i].overlay.clone().unwrap();
    let rejected = |candidate: &PhysicalCandidate| {
        build(&reference, &r, candidate, l.stand_off_m, identity)
            .err()
            .unwrap()
    };
    candidate.faces[i].overlay.as_mut().unwrap()[0].source_triangle ^= 1;
    assert_eq!(
        rejected(&candidate),
        "stale or invalid frozen material overlay"
    );
    candidate.faces[i].overlay = Some(saved.clone());
    candidate.faces[i].overlay.as_mut().unwrap()[0].reference_area_m2 *= 1.01;
    assert_eq!(
        rejected(&candidate),
        "stale or invalid frozen material overlay"
    );
    candidate.faces[i].overlay = Some(saved.clone());
    candidate.faces[i].overlay.as_mut().unwrap()[0].new_weights[0].swap(0, 1);
    if candidate.faces[i].overlay.as_ref().unwrap()[0].new_weights == saved[0].new_weights {
        candidate.faces[i].overlay.as_mut().unwrap()[0].new_weights[0][0] += 0.001;
    }
    assert_eq!(
        rejected(&candidate),
        "stale or invalid frozen material overlay"
    );
    candidate.faces[i].overlay = Some(saved.clone());
    candidate.faces[i]
        .overlay
        .as_mut()
        .unwrap()
        .push(saved[0].clone());
    assert_eq!(
        rejected(&candidate),
        "stale or invalid frozen material overlay"
    );
    candidate.faces[i].overlay = Some(saved);
    candidate.faces[i].stable_vertices.swap(0, 1);
    assert_eq!(
        rejected(&candidate),
        "frozen material stable/dense face mismatch"
    );
    candidate.faces[i].stable_vertices.swap(0, 1);
    let area_before = candidate.patches[0].old_reference_area_m2;
    candidate.patches[0].old_reference_area_m2 *= 1.01;
    assert_eq!(rejected(&candidate), "stale frozen patch material area");
    candidate.patches[0].old_reference_area_m2 = area_before;
    assert_eq!(
        build(&reference, &r, &candidate, l.stand_off_m, identity).unwrap(),
        original
    );
    // Different source/body chart cannot be silently applied to the same topology.
    let mut wrong = r.clone();
    wrong.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    let (wrong_reference, _) = Reference::source(&wrong, l.side, None).unwrap();
    assert!(
        build(
            &wrong_reference,
            &wrong,
            &candidate,
            l.stand_off_m,
            identity
        )
        .is_err()
    );
    // Mutate the same stable ID's actual wrapped render copy just beyond
    // the representational U bound, preserving its other data.
    let (mut seam_reference, _) = Reference::source(&r, l.side, None).unwrap();
    let (_, _, _, ids) = seam_reference.chart();
    let mut first = BTreeMap::new();
    let (canonical, duplicate) = ids
        .iter()
        .enumerate()
        .find_map(|(i, &id)| {
            let a = *first.entry(id).or_insert(i);
            let u0 = f64::from(seam_reference.chart.vertices[a].uv[0]);
            let u1 = f64::from(seam_reference.chart.vertices[i].uv[0]);
            (a != i && (u1 - u0).round().abs() == 1. && (0.001..1.999).contains(&u1))
                .then_some((a, i))
        })
        .unwrap();
    assert_eq!(ids[canonical], ids[duplicate]);
    let u0 = f64::from(seam_reference.chart.vertices[canonical].uv[0]);
    let u1 = f64::from(seam_reference.chart.vertices[duplicate].uv[0]);
    let shift = (u1 - u0).round();
    let residual = (u1 - u0) - shift;
    let sign = if residual >= 0. { 1. } else { -1. };
    let mut bad =
        (u0 + shift + sign * (PERIODIC_COPY_TOLERANCE_TURNS + f64::from(f32::EPSILON) * 0.25))
            as f32;
    while ((f64::from(bad) - u0) - shift).abs() <= PERIODIC_COPY_TOLERANCE_TURNS {
        bad = if sign > 0. {
            bad.next_up()
        } else {
            bad.next_down()
        };
    }
    let disallowed_residual = ((f64::from(bad) - u0) - shift).abs();
    assert!(disallowed_residual > PERIODIC_COPY_TOLERANCE_TURNS);
    assert!(disallowed_residual - PERIODIC_COPY_TOLERANCE_TURNS <= 2. * f64::from(f32::EPSILON));
    seam_reference.chart.vertices[duplicate].uv[0] = bad;
    assert_eq!(
        build(&seam_reference, &r, &candidate, l.stand_off_m, identity).unwrap_err(),
        "inconsistent periodic material source corner"
    );
    seam_reference.chart.vertices[duplicate].uv[0] = f32::NAN;
    assert!(build(&seam_reference, &r, &candidate, l.stand_off_m, identity).is_err());
    eprintln!(
        "NOMINAL_MASS_SEAM_NEGATIVE residual={disallowed_residual:.12e} bound={PERIODIC_COPY_TOLERANCE_TURNS:.12e}"
    );
    eprintln!(
        "NOMINAL_MASS_NEGATIVE real overlay source, area, weights, duplicate, stable/dense face, patch area and foreign source refused"
    );
}
