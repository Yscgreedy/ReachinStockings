use Verdict::{CertifiedClear, PotentialContact, Unknown};
use glam::DVec3 as V;
use reachin_geometry::continuous_contact::{
    Class, Face, Feature, Id, Surface, Verdict, certify, try_step,
};

fn face(piece_id: u32, primitive_id: u32, ids: [u32; 3], start: [V; 3]) -> Face {
    Face {
        id: Id {
            piece_id,
            primitive_id,
        },
        surface: Surface::Cloth,
        physical_vertex_id: ids,
        start,
        end: start,
        hard_m: 0.0005,
        activation_m: 0.002,
    }
}
fn plane(piece: u32, z: f64) -> Face {
    face(
        piece,
        0,
        [0, 1, 2],
        [V::ZERO, V::X, V::Y].map(|p| p + V::Z * z),
    )
}
fn shift(mut f: Face, d: V) -> Face {
    f.end = f.start.map(|x| x + d);
    f
}

#[test]
fn exact_micrometre_oracle_and_repeatability() {
    let mut candidates = 0;
    let mut certificates = 0;
    let mut missed = 0;
    let mut blocked = 0;
    let start = std::time::Instant::now();
    for hard in [100_i64, 150, 600, 1200, 2000] {
        for speed in [10_000_i64, 50_000_000] {
            for gap in [hard - 1, hard + 1, 3000, -5000] {
                // Integer µm endpoints. Relative gap is exactly linear.
                let mut a = plane(0, 0.);
                let mut b = plane(1, 0.005);
                a.hard_m = hard as f64 * 0.5e-6;
                b.hard_m = a.hard_m;
                let a = shift(a, V::Z * (speed as f64 * 1e-6));
                let b = shift(b, V::Z * ((speed + gap - 5000) as f64 * 1e-6));
                let r = certify(&[a, b]);
                assert_eq!(r, certify(&[b, a]));
                candidates += r.candidates.len();
                certificates += r.certificates;
                if gap <= hard {
                    missed += usize::from(r.verdict == CertifiedClear);
                    let PotentialContact { toi_lower } = r.verdict else {
                        panic!("{r:?}")
                    };
                    // Compare dyadic lower bound to rational TOI without f64 division.
                    let ticks = (toi_lower * 4096.) as i64;
                    assert!(ticks * (5000 - gap) <= 4096 * (5000 - hard));
                    assert!((ticks + 1) * (5000 - gap) >= 4096 * (5000 - hard));
                } else {
                    blocked += usize::from(r.verdict != CertifiedClear);
                }
            }
        }
    }
    eprintln!(
        "80 calls (40 reversed repeats) {:?}, 40 cases: {candidates} pairs, {certificates} interval proofs, misses {missed}/20, blocked {blocked}/20",
        start.elapsed()
    );
    assert_eq!((missed, blocked), (0, 0));
}

#[test]
fn interior_edge_crossing_and_atomic_rollback() {
    let a = face(1, 0, [1, 2, 3], [-V::X, V::X, -V::Y * 0.6 - V::Z * 0.003]);
    let b = face(
        2,
        0,
        [1, 2, 3],
        [-V::Y, V::Y, V::X * 0.6 + V::Z * 0.003].map(|p| p + 0.01 * V::Z),
    );
    let mut scene = [a, shift(b, -0.02 * V::Z)];
    assert_eq!(certify(&[a, at_end(scene[1])]).verdict, CertifiedClear);
    let r = try_step(&mut scene);
    assert!(matches!(r.verdict,PotentialContact{toi_lower} if (0.449..=0.45).contains(&toi_lower)));
    let pair = &r.candidates[0];
    assert_eq!(pair.class, Class::InterPiece);
    assert!(matches!(pair.start.feature, Feature::EdgeEdge { .. }));
    assert_eq!(pair.start.weights_a, [0.5, 0.5, 0.]);
    assert_eq!(pair.start.weights_b, [0.5, 0.5, 0.]);
    assert_eq!(pair.start.normal, Some(V::Z));
    assert_eq!(scene[1].start, b.start);
    scene[1] = shift(b, -0.005 * V::Z);
    assert_eq!(try_step(&mut scene).verdict, CertifiedClear);
    assert_eq!(scene[1].start, scene[1].end);
}

#[test]
fn vertex_interior_and_asymmetric_activation() {
    let mut a = plane(1, 0.);
    a.activation_m = 0.0005;
    let mut b = face(
        1,
        1,
        [3, 4, 5],
        [V::ZERO, V::X + V::Z, V::Y + V::Z].map(|p| p + V::new(0.25, 0.25, 0.007)),
    );
    b.activation_m = 0.007;
    let r = certify(&[a, b]);
    let c = &r.candidates[0];
    assert_eq!(c.class, Class::SelfContact);
    assert_eq!(c.start.weights_a, [0.5, 0.25, 0.25]);
    assert_eq!(c.start.weights_b, [1., 0., 0.]);
    assert_eq!(c.start.normal, Some(V::Z));
    assert_eq!(c.verdict, CertifiedClear);
}

#[test]
fn physical_adjacency_is_checked_throughout_motion() {
    let a = plane(0, 0.);
    let edge = |p| face(0, 1, [1, 0, 3], [V::X, V::ZERO, p]);
    let point = |p, q| face(0, 2, [0, 4, 5], [V::ZERO, p, q]);
    let mut fold = edge(V::Y + V::Z);
    fold.end[2] = V::Y - V::Z;
    let mut wedge = point(V::X + V::Z, V::Y + V::Z);
    wedge.end = [V::ZERO, V::X - V::Z, V::Y - V::Z];
    for b in [
        edge(-V::Y),
        point(-V::X, -V::Y),
        edge(V::Z),
        edge(V::Y + V::Z),
        at_end(wedge),
    ] {
        assert_eq!(certify(&[a, b]).verdict, CertifiedClear);
    }
    for b in [
        edge(0.5 * V::Y),
        point(V::X, V::Y),
        fold,
        wedge,
        face(0, 3, [0, 1, 2], a.start),
        plane(1, 0.),
    ] {
        assert_eq!(certify(&[a, b]).verdict, Unknown);
    }
}
fn at_end(f: Face) -> Face {
    Face { start: f.end, ..f }
}

#[test]
fn invalid_identity_degeneracy_and_ambiguous_normal_fail_closed() {
    let a = plane(0, 0.);
    let mut b = plane(1, 1.);
    b.end.swap(1, 2);
    let mut bad = a;
    bad.end[0].x = f64::NAN;
    for f in [
        b,
        bad,
        Face {
            activation_m: 0.,
            ..a
        },
        Face { hard_m: -1., ..a },
        Face {
            physical_vertex_id: [0, 0, 1],
            ..a
        },
    ] {
        assert_eq!(certify(&[f]).verdict, Unknown);
    }
    assert_eq!(certify(&[a, a]).verdict, Unknown);
    let mut scene = [a, shift(plane(1, 1e-12), V::Z)];
    let r = try_step(&mut scene);
    assert_eq!(r.verdict, Unknown);
    assert_eq!(r.candidates[0].start.normal, None);
    assert_eq!(scene[1].start, plane(1, 1e-12).start);
}

fn cube() -> Vec<Face> {
    let points = [
        V::ZERO,
        V::X,
        V::X + V::Y,
        V::Y,
        V::Z,
        V::X + V::Z,
        V::ONE,
        V::Y + V::Z,
    ];
    [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
        [1, 2, 6],
        [1, 6, 5],
        [0, 4, 7],
        [0, 7, 3],
    ]
    .into_iter()
    .enumerate()
    .map(|(i, ids)| Face {
        surface: Surface::Body,
        ..face(0, i as u32, ids, ids.map(|j| points[j as usize]))
    })
    .collect()
}
#[test]
fn closed_body_burial_without_nearby_surface_and_wrong_winding() {
    let mut s = cube();
    assert_eq!(certify(&s).verdict, CertifiedClear);
    assert_eq!(certify(&s[..3]).verdict, Unknown);
    let patch = face(
        1,
        0,
        [0, 1, 2],
        [V::ZERO, V::X * 0.01, V::Y * 0.01].map(|p| p + V::splat(0.1)),
    );
    s.push(patch);
    let r = certify(&s);
    assert!(r.candidates.iter().all(|c| c.ids[1].piece_id == 0));
    assert_eq!(r.verdict, Unknown);
    s[12] = at_end(shift(patch, -V::Z * 0.2));
    assert_eq!(certify(&s).verdict, CertifiedClear);
    s[12] = shift(s[12], V::Z * 0.2);
    assert!(matches!(certify(&s).verdict, PotentialContact { .. }));
    s.pop();
    for f in &mut s {
        f.physical_vertex_id.swap(1, 2);
        f.start.swap(1, 2);
        f.end = f.start;
    }
    assert_eq!(certify(&s).verdict, Unknown);
}

#[test]
fn edge_connected_body_with_two_vertex_fans_is_not_a_signed_shell() {
    fn indented_cube(pinched: bool) -> Vec<Face> {
        // The eight side walls connect the top and bottom inward cones.
        // When the tips share a physical vertex, the directed edges still
        // pair and the volume stays positive, but that vertex has two fans.
        let mut shell = cube().split_off(4);
        let mut points = [
            V::ZERO,
            V::X,
            V::X + V::Y,
            V::Y,
            V::Z,
            V::X + V::Z,
            V::ONE,
            V::Y + V::Z,
            V::splat(0.5),
            V::splat(0.5),
        ];
        let upper_tip = if pinched {
            8
        } else {
            points[8].z = 0.45;
            points[9].z = 0.55;
            9
        };
        for (i, ids) in [
            [1, 0, 8],
            [2, 1, 8],
            [3, 2, 8],
            [0, 3, 8],
            [4, 5, upper_tip],
            [5, 6, upper_tip],
            [6, 7, upper_tip],
            [7, 4, upper_tip],
        ]
        .into_iter()
        .enumerate()
        {
            shell.push(Face {
                surface: Surface::Body,
                ..face(0, (12 + i) as u32, ids, ids.map(|id| points[id as usize]))
            });
        }
        shell
    }

    assert_eq!(certify(&indented_cube(false)).verdict, CertifiedClear);
    let mut pinched: Vec<_> = indented_cube(true)
        .into_iter()
        .map(|f| shift(f, 0.125 * V::X))
        .collect();
    let accepted: Vec<_> = pinched.iter().map(|f| f.start).collect();
    let report = try_step(&mut pinched);
    assert!(!report.candidates.is_empty());
    assert!(report.candidates.iter().all(|c| c.verdict == CertifiedClear));
    assert_eq!(report.verdict, Unknown);
    assert!(pinched.iter().zip(accepted).all(|(f, old)| f.start == old));
    pinched.reverse();
    assert_eq!(certify(&pinched), report);
}

#[test]
fn bvh_includes_distant_fast_mover_and_all_expanded_neighbors() {
    let mut s: Vec<_> = (0..32).map(|i| plane(i, i as f64 * 0.003)).collect();
    s.push(shift(plane(32, 2.), -4. * V::Z));
    let r = certify(&s);
    assert_eq!(r.candidates.len(), 31 + 32);
    assert!(matches!(r.verdict,PotentialContact{toi_lower} if toi_lower<0.477));
    s.reverse();
    assert_eq!(certify(&s), r);
}

#[test]
fn coplanar_static_integer_distance_to_diagonal() {
    // Both AABBs overlap. The nearest point on x+y=1 is (1/2,1/2).
    // Squared distance in nm² is 2*d², compared entirely in integers.
    for d in [707_106_i128, 707_107, 707_108, 800_000] {
        let p = (0.5 + d as f64 * 1e-9) * (V::X + V::Y);
        let b = face(1, 0, [0, 1, 2], [p, p + V::X, p + V::Y]);
        let r = certify(&[plane(0, 0.), b]);
        assert_eq!(
            r.verdict == CertifiedClear,
            2 * d * d > 1_000_000_i128.pow(2)
        );
        let w = r.candidates[0].start;
        assert!((w.distance_m.powi(2) * 1e18 - (2 * d * d) as f64).abs() < 1.);
    }
}

#[test]
fn simultaneous_self_layer_swap_with_reversed_winding() {
    let a = shift(plane(0, -0.01), 0.02 * V::Z);
    let mut b = plane(0, 0.01);
    b.id.primitive_id = 1;
    b.physical_vertex_id = [3, 4, 5];
    b.start.swap(1, 2);
    let b = shift(b, -0.02 * V::Z);
    assert_eq!(certify(&[at_end(a), at_end(b)]).verdict, CertifiedClear);
    let r = certify(&[a, b]);
    assert_eq!(r.candidates[0].class, Class::SelfContact);
    assert!(
        matches!(r.verdict,PotentialContact{toi_lower} if (0.4747..=0.475).contains(&toi_lower))
    );
}
