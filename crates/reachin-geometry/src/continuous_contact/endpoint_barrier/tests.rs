use super::*;

const K: f64 = 20.;
const H: f64 = 0.0001;
const A: f64 = 0.0002;
fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}
fn face(piece: u32, surface: Surface, points: Tri, hard_m: f64, activation_m: f64) -> Face {
    Face {
        id: Id {
            piece_id: piece,
            primitive_id: 0,
        },
        surface,
        physical_vertex_id: [0, 1, 2],
        start: points,
        end: points,
        hard_m,
        activation_m,
    }
}
fn roles(faces: &[Face]) -> BTreeMap<VertexId, VertexRole> {
    faces
        .iter()
        .flat_map(|f| {
            corner_ids(f).into_iter().enumerate().map(|(i, id)| {
                (
                    id,
                    if f.surface == Surface::Body {
                        VertexRole::Body
                    } else if i == 2 {
                        VertexRole::FixedCloth
                    } else {
                        VertexRole::FreeCloth
                    },
                )
            })
        })
        .collect()
}
fn vt(d: f64) -> [Face; 2] {
    [
        face(
            1,
            Surface::Cloth,
            [
                v(0., 0., d),
                v(0.0015, 0.003, d + 0.004),
                v(-0.0025, 0.001, d + 0.003),
            ],
            H,
            A,
        ),
        face(
            0,
            Surface::Body,
            [
                v(-0.008, -0.007, 0.),
                v(0.007, -0.006, 0.),
                v(0.001, 0.007, 0.),
            ],
            0.,
            0.,
        ),
    ]
}
fn ee(d: f64) -> [Face; 2] {
    [
        face(
            2,
            Surface::Cloth,
            [
                v(-0.004, 0., 0.),
                v(0.004, 0., 0.),
                v(-0.001, -0.004, -0.003),
            ],
            H,
            A,
        ),
        face(
            3,
            Surface::Cloth,
            [
                v(0., -0.004, d),
                v(0., 0.004, d),
                v(0.003, 0.001, d + 0.004),
            ],
            0.,
            0.,
        ),
    ]
}
fn pe() -> [Face; 2] {
    [
        face(
            2,
            Surface::Cloth,
            [
                v(0., -0.00009, 0.00012),
                v(0.0015, -0.003, 0.003),
                v(-0.002, -0.004, 0.001),
            ],
            H,
            A,
        ),
        face(
            0,
            Surface::Body,
            [v(-0.006, 0., 0.), v(0.006, 0., 0.), v(0.001, 0.007, 0.)],
            0.,
            0.,
        ),
    ]
}
fn pp() -> [Face; 2] {
    [
        face(
            2,
            Surface::Cloth,
            [
                v(-0.00009, -0.00012, 0.),
                v(-0.002, -0.003, 0.002),
                v(-0.003, -0.001, 0.003),
            ],
            H,
            A,
        ),
        face(
            0,
            Surface::Body,
            [DVec3::ZERO, v(0.007, 0.001, 0.), v(0.001, 0.006, 0.)],
            0.,
            0.,
        ),
    ]
}
fn contact(f: &[Face]) -> EndpointReport {
    evaluate(f, &roles(f), K).unwrap()
}
fn support_count(s: Support) -> usize {
    s.weights.iter().filter(|&&w| w > 0.).count()
}

#[test]
fn radial_derivatives_and_activation_continuity() {
    let width = A - H;
    for q in [0.1, 0.25, 0.5, 0.9, 0.99, 1., 1.01] {
        let d = H + q * width;
        let e = barrier_value(d, H, A, K).unwrap();
        if q >= 1. {
            assert_eq!(e, BarrierValue::ZERO);
            continue;
        }
        assert!(e.energy_j > 0. && e.radial_gradient_n < 0. && e.radial_curvature_n_m > 0.);
        let step = width * 1e-6;
        let l = barrier_value(d - step, H, A, K).unwrap();
        let r = barrier_value(d + step, H, A, K).unwrap();
        let fd = (r.energy_j - l.energy_j) / (2. * step);
        let hd = (r.radial_gradient_n - l.radial_gradient_n) / (2. * step);
        assert!((fd - e.radial_gradient_n).abs() <= 1e-5 * e.radial_gradient_n.abs());
        assert!((hd - e.radial_curvature_n_m).abs() <= 1e-5 * e.radial_curvature_n_m);
        eprintln!(
            "C3A_RADIAL q={q} E={:e} dE={:e} ddE={:e} grad_rel={:e} curvature_rel={:e}",
            e.energy_j,
            e.radial_gradient_n,
            e.radial_curvature_n_m,
            ((fd - e.radial_gradient_n) / e.radial_gradient_n).abs(),
            ((hd - e.radial_curvature_n_m) / e.radial_curvature_n_m).abs()
        );
    }
    let e1 = barrier_value(A - width * 1e-4, H, A, K).unwrap();
    let e2 = barrier_value(A - width * 1e-5, H, A, K).unwrap();
    assert!(
        e2.energy_j < e1.energy_j * 0.002
            && e2.radial_gradient_n.abs() < e1.radial_gradient_n.abs() * 0.02
            && e2.radial_curvature_n_m < e1.radial_curvature_n_m * 0.2
    );
    assert_eq!(
        barrier_value(H + width, H, H, K).unwrap(),
        BarrierValue::ZERO
    );
    assert_eq!(barrier_value(H, H, H, K), Err(EndpointError::HardGap));
    assert_eq!(
        barrier_value(H + EPS * 0.5, H, A, K),
        Err(EndpointError::HardGap)
    );
    assert_eq!(
        barrier_value(A, H, A, 0.),
        Err(EndpointError::InvalidStiffness)
    );
    assert_eq!(
        barrier_value(A, H, A, f64::INFINITY),
        Err(EndpointError::InvalidStiffness)
    );
    assert_eq!(
        barrier_value(A, H, A * 0.1, K),
        Err(EndpointError::InvalidBarrier)
    );
}

#[test]
fn unique_vt_ee_pe_pp_energy_gradient_and_reactions() {
    for (name, faces, counts) in [
        ("VT", vt(0.00015), [3, 1]),
        ("EE", ee(0.00015), [2, 2]),
        ("PE", pe(), [2, 1]),
        ("PP", pp(), [1, 1]),
    ] {
        let report = contact(&faces);
        assert_eq!(report.pairs.len(), 1, "{name}");
        let pair = &report.pairs[0];
        assert_eq!(pair.status, PairStatus::Active, "{name} {pair:?}");
        let w = pair.witness.unwrap();
        assert_eq!([support_count(w.a), support_count(w.b)], counts, "{name}");
        assert!((w.distance_m - 0.00015).abs() < 1e-12);
        assert!((w.b.point_m - w.a.point_m).dot(w.normal_a_to_b.unwrap()) > H + EPS);
        assert!(w.separating_lower_m > H + EPS && w.distance_m - w.separating_lower_m <= EPS);
        let value = pair.barrier.unwrap();
        let forces = report.forces.as_ref().unwrap();
        assert_eq!(forces.energy_j, value.energy_j);
        assert!(
            forces.net_force_n.length() < 1e-10
                && forces.net_torque_about_origin_nm.length() < 1e-10
        );
        assert!(
            forces
                .vertices
                .iter()
                .any(|v| v.role == VertexRole::FreeCloth && v.force_n.length() > 1e-8)
        );
        if name != "EE" {
            assert!(forces.body_n.length() > 1e-8);
        }
        if name == "VT" {
            assert!(forces.fixed_cloth_n.length() < 1e-10);
        }
        let mut rev = faces;
        rev.reverse();
        assert_eq!(contact(&rev), report);
        let mut worst = 0_f64;
        for i in 0..2 {
            for j in 0..3 {
                for axis in 0..3 {
                    let mut lo = faces;
                    let mut hi = faces;
                    let h = 1e-9;
                    lo[i].end[j][axis] -= h;
                    hi[i].end[j][axis] += h;
                    lo[i].start = lo[i].end;
                    hi[i].start = hi[i].end;
                    let l = contact(&lo);
                    let r = contact(&hi);
                    assert_eq!(l.pairs[0].status, PairStatus::Active, "{name}");
                    assert_eq!(r.pairs[0].status, PairStatus::Active, "{name}");
                    let fd = (r.forces.unwrap().energy_j - l.forces.unwrap().energy_j) / (2. * h);
                    let id = corner_ids(&faces[i])[j];
                    let f = forces.vertices.iter().find(|x| x.id == id).unwrap().force_n[axis];
                    let err = (fd + f).abs();
                    worst = worst.max(err);
                    assert!(
                        err <= 1e-10_f64.max(f.abs() * 1e-5),
                        "{name} i={i} j={j} axis={axis} analytic={} fd={fd} err={err}",
                        -f
                    );
                }
            }
        }
        assert!(
            pair.gn_preconditioner_quadratic([DVec3::X; 3], [DVec3::X; 3])
                .unwrap()
                .abs()
                < 1e-18
        );
        let n = w.normal_a_to_b.unwrap();
        assert!(
            (pair
                .gn_preconditioner_quadratic([DVec3::ZERO; 3], [n; 3])
                .unwrap()
                - value.radial_curvature_n_m)
                .abs()
                < 1e-8
        );
        eprintln!(
            "C3A_FEATURE {name} distance_m={:.12e} lower_m={:.12e} supports={:?}/{:?} E={:e} worst_coordinate_fd_n={worst:e} free_n={:?} pin_n={:?} body_n={:?} net_n={:e} torque_nm={:e}",
            w.distance_m,
            w.separating_lower_m,
            w.a.feature,
            w.b.feature,
            value.energy_j,
            forces.free_cloth_n,
            forces.fixed_cloth_n,
            forces.body_n,
            forces.net_force_n.length(),
            forces.net_torque_about_origin_nm.length()
        );
    }
}

#[test]
fn fixed_and_body_reactions_are_separate_from_free_scatter() {
    let faces = ee(0.00015);
    let baseline = contact(&faces).forces.unwrap();
    let mut r = roles(&faces);
    let id = corner_ids(&faces[0])[0];
    *r.get_mut(&id).unwrap() = VertexRole::FixedCloth;
    let split = evaluate(&faces, &r, K).unwrap().forces.unwrap();
    assert_eq!(baseline.energy_j, split.energy_j);
    for (a, b) in baseline.vertices.iter().zip(&split.vertices) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.force_n, b.force_n);
    }
    assert!(split.fixed_cloth_n.length() > 1e-8 && split.free_cloth_n.length() > 1e-8);
    assert!(
        (split.fixed_cloth_n + split.free_cloth_n).length() < 1e-10 && split.body_n == DVec3::ZERO
    );
    let b = contact(&vt(0.00015)).forces.unwrap();
    assert!(
        (b.body_n + b.free_cloth_n + b.fixed_cloth_n).length() < 1e-10 && b.body_n.length() > 1e-8
    );
    eprintln!(
        "C3A_REACTIONS fixed_n={:?} free_n={:?} body_n={:?}",
        split.fixed_cloth_n, split.free_cloth_n, b.body_n
    );
}

#[test]
fn hard_ambiguous_and_bad_scene_never_assemble_partial_energy() {
    let hard = contact(&vt(H * 0.5));
    assert_eq!(hard.pairs[0].status, PairStatus::HardViolation);
    assert!(hard.forces.is_none());
    let inactive = contact(&vt(A + 0.00001));
    assert!(
        inactive
            .pairs
            .iter()
            .all(|p| p.status == PairStatus::Inactive)
    );
    assert_eq!(inactive.forces.unwrap().energy_j, 0.);
    let mut flat = vt(0.00015);
    flat[0].end = flat[1].end.map(|p| p + v(0., 0., 0.00015));
    flat[0].start = flat[0].end;
    let tie = contact(&flat);
    assert_eq!(tie.pairs[0].status, PairStatus::Ambiguous);
    assert!(tie.forces.is_none());
    assert!(tie.pairs[0].witness.unwrap().tied_supports > 1);
    let mut nearly = ee(0.00015);
    nearly[1].end = [
        v(-0.004, -2e-10, 0.00015),
        v(0.004, 2e-10, 0.00015),
        v(0.001, 0.002, 0.004),
    ];
    nearly[1].start = nearly[1].end;
    let near = contact(&nearly);
    assert_eq!(near.pairs[0].status, PairStatus::Ambiguous);
    assert!(near.forces.is_none());
    assert!(near.pairs[0].witness.unwrap().near_parallel);
    let mut together = Vec::from(vt(0.00015));
    for mut f in flat {
        f.id.piece_id += 10;
        f.start = f.start.map(|p| p + DVec3::X * 0.1);
        f.end = f.start;
        together.push(f);
    }
    let partial = contact(&together);
    assert!(partial.pairs.iter().any(|p| p.status == PairStatus::Active));
    assert!(
        partial
            .pairs
            .iter()
            .any(|p| p.status == PairStatus::Ambiguous)
    );
    assert!(partial.forces.is_none());
    let mut crossing = vt(0.00015);
    crossing[0].end[0].z = -0.002;
    crossing[0].start = crossing[0].end;
    let cross = contact(&crossing);
    assert!(cross.forces.is_none());
    let f = vt(0.00015);
    let mut d = f;
    d[0].end[2] = d[0].end[1];
    d[0].start = d[0].end;
    assert_eq!(
        evaluate(&d, &roles(&d), K),
        Err(EndpointError::InvalidScene)
    );
    let mut d = f;
    d[0].end[0].x = f64::NAN;
    assert_eq!(
        evaluate(&d, &roles(&d), K),
        Err(EndpointError::InvalidScene)
    );
    let mut d = f;
    d[0].end[0].x += 0.001;
    assert_eq!(
        evaluate(&d, &roles(&d), K),
        Err(EndpointError::InvalidScene)
    );
    let mut d = f;
    d[0].id = d[1].id;
    assert_eq!(
        evaluate(&d, &roles(&d), K),
        Err(EndpointError::InvalidScene)
    );
    let mut r = roles(&f);
    r.pop_first();
    assert_eq!(evaluate(&f, &r, K), Err(EndpointError::InvalidRoles));
    let mut r = roles(&f);
    *r.values_mut().next().unwrap() = VertexRole::FreeCloth;
    assert_eq!(evaluate(&f, &r, K), Err(EndpointError::InvalidRoles));
    assert_eq!(
        evaluate(&[], &BTreeMap::new(), K),
        Err(EndpointError::InvalidScene)
    );
    eprintln!(
        "C3A_REJECT tie={:?} near_parallel={:?} crossing={:?}",
        tie.pairs[0].witness, near.pairs[0].witness, cross.pairs[0].status
    );
}

#[test]
fn inventory_keeps_incident_and_body_pairs_without_energy() {
    let [a, b, c] = [DVec3::ZERO, DVec3::X * 0.004, DVec3::Y * 0.004];
    let mut x = face(5, Surface::Cloth, [a, b, c], H, A);
    let mut y = face(5, Surface::Cloth, [b, a, -c], H, A);
    y.id.primitive_id = 1;
    y.physical_vertex_id = [1, 0, 3];
    // Use both free cloth nodes for the common physical corners.
    let f = [x, y];
    let r = contact(&f);
    assert_eq!(r.pairs[0].status, PairStatus::SamePieceIncident);
    assert_eq!(r.forces.unwrap().energy_j, 0.);
    let mut inconsistent = y;
    inconsistent.end[0].z += 1e-4;
    inconsistent.start = inconsistent.end;
    assert_eq!(
        evaluate(&[x, inconsistent], &roles(&[x, inconsistent]), K),
        Err(EndpointError::InvalidScene)
    );
    x.surface = Surface::Body;
    y.surface = Surface::Body;
    let r = contact(&[x, y]);
    assert_eq!(r.pairs[0].status, PairStatus::BodyBody);
    assert_eq!(r.forces.unwrap().energy_j, 0.);
    // IDs are scoped to piece, not just numeric vertex labels.
    x.surface = Surface::Cloth;
    y.surface = Surface::Cloth;
    y.id.piece_id = 6;
    let r = contact(&[x, y]);
    assert_eq!(r.pairs[0].status, PairStatus::HardViolation);
    assert!(r.forces.is_none());
}
