//! #256 / #259 synthetic verification only. No production solver admission.
#[path = "nominal_friction/pair.rs"]
mod pair;
use glam::{DQuat, DVec3 as V};
use pair::*;
use reachin_core::thickness::{Control, Session, ThicknessProfile};
use reachin_geometry::continuous_contact::{Face, Id, Surface, Verdict, certify};

#[derive(Clone, Debug, PartialEq)]
struct State {
    time: f64,
    x: [V; 2],
    v: [V; 2],
    anchor: Option<Anchor>,
    tangential_drive_j: f64,
    friction_j: f64,
}
#[derive(Clone)]
struct Rig {
    state: State,
    pair: Pair,
    material: [Session; 2],
    orientation: DQuat,
}
fn close(x: f64, y: f64) {
    assert!((x - y).abs() <= 1e-10 + 1e-8 * y.abs(), "{x} vs {y}")
}
fn total(nodes: Tri) -> V {
    nodes.into_iter().sum()
}

impl Rig {
    fn new(mu: f64, both: bool, slope: bool) -> Self {
        let orientation = DQuat::from_rotation_y(if slope { 0.5_f64.atan() } else { 0. });
        let features = [1, 2].map(|piece_id| Feature {
            face: Id {
                piece_id,
                primitive_id: 0,
            },
            vertices: [0, 1, 2],
        });
        Self {
            orientation,
            pair: Pair {
                features,
                inverse_kg: [1., if both { 1. } else { 0. }],
                mu_s: mu,
                mu_k: 0.8 * mu,
                generation: 0,
            },
            material: std::array::from_fn(|_| {
                Session::new(ThicknessProfile::coupons(true)[1].clone(), [1.; 2]).unwrap()
            }),
            state: State {
                time: 0.,
                x: [orientation * V::Z * 0.0008, V::ZERO],
                v: [V::ZERO; 2],
                anchor: None,
                tangential_drive_j: 0.,
                friction_j: 0.,
            },
        }
    }
    fn square(&self, x: V) -> [V; 4] {
        [V::ZERO, V::X, V::Y, V::X + V::Y].map(|p| x + self.orientation * p * 0.1)
    }
    fn triangles(&self, x: [V; 2]) -> [Tri; 2] {
        x.map(|p| {
            let [a, b, c, _] = self.square(p);
            [a, b, c]
        })
    }
    fn check(&self, end: [V; 2]) -> Result<(), &'static str> {
        let mut faces = Vec::new();
        for (i, x) in end.into_iter().enumerate() {
            let feature = self.pair.features[i];
            let start = self.square(self.state.x[i]);
            let finish = self.square(x);
            let [a, b, c] = feature.vertices;
            for (k, idx, vertices) in [(0, [0, 1, 2], [a, b, c]), (1, [1, 3, 2], [b, c + 1, c])] {
                faces.push(Face {
                    id: Id {
                        primitive_id: feature.face.primitive_id + k,
                        ..feature.face
                    },
                    physical_vertex_id: vertices,
                    surface: Surface::Cloth,
                    start: idx.map(|j| start[j]),
                    end: idx.map(|j| finish[j]),
                    // Fixed envelope covers free caliper throughout compression.
                    hard_m: 0.0003,
                    activation_m: 0.0006,
                });
            }
        }
        match certify(&faces).verdict {
            Verdict::CertifiedClear => Ok(()),
            Verdict::PotentialContact { .. } => Err("potential"),
            Verdict::Unknown => Err("unknown"),
        }
    }
    // One prescribed pair and balanced normal loading. The lower sheet
    // gets the opposite drive, with a clamp absorbing it when fixed.
    fn step(
        &mut self,
        dt: f64,
        n: f64,
        drive: f64,
        normal_move: f64,
    ) -> Result<Reaction, &'static str> {
        let s = &self.state;
        let z = self.orientation * V::Z;
        let x = self.orientation * V::X;
        let inv = self.pair.inverse_kg;
        let forces = [x * drive, -x * drive];
        let mut predicted =
            std::array::from_fn(|i| s.x[i] + dt * s.v[i] + 0.5 * dt * dt * inv[i] * forces[i]);
        predicted[0] += z * normal_move;
        // Aligned material witnesses at the start of each sliding interval.
        let u = 0.25 + (s.x[0] - s.x[1]).dot(x) / 0.1;
        let r = self.pair.solve(
            s.anchor,
            Trial {
                start: self.triangles(s.x),
                free: self.triangles(predicted),
                weights: [[0.5, 0.25, 0.25], [0.75 - u, u, 0.25]],
                nominal_normal_n: n,
                dt_s: dt,
                relative_m_s: s.v[0] - s.v[1],
            },
        )?;
        let mut next = s.clone();
        let mut material = self.material.clone();
        let [upper, lower] = r.nodes_n.map(total);
        close((upper + lower).length(), 0.);
        close(upper.dot(z), n);
        for i in 0..2 {
            material[i].apply(Control::PressurePa(n / 0.01))?;
            let contact = total(r.nodes_n[i]);
            let tangent = contact - z * contact.dot(z);
            next.v[i] += dt * inv[i] * (forces[i] + tangent);
            next.x[i] = predicted[i] + 0.5 * dt * dt * inv[i] * tangent;
            next.tangential_drive_j += forces[i].dot(next.x[i] - s.x[i]);
        }
        next.time += dt;
        next.anchor = r.next;
        next.friction_j += r.friction_j;
        self.check(next.x)?;
        self.state = next;
        self.material = material;
        Ok(r)
    }
}
#[test]
fn known_load_and_incline() {
    for slope in [false, true] {
        for both in [false, true] {
            for mu in [0., 0.25, 0.75] {
                let mut last: Option<f64> = None;
                for hz in [60, 120, 240] {
                    let mut rig = Rig::new(mu, both, slope);
                    rig.check(rig.state.x).unwrap();
                    let n = if slope {
                        9.81 * rig.orientation.mul_vec3(V::Z).z
                    } else {
                        1.
                    };
                    let drive = if slope {
                        -9.81 * rig.orientation.mul_vec3(V::X).z
                    } else {
                        0.5
                    };
                    close(drive / n, 0.5);
                    let dir = rig.orientation * V::X;
                    let expected = if mu > 0.5 { drive } else { 0.8 * mu * n };
                    let mut distance = 0.;
                    for _ in 0..hz / 10 {
                        let r = rig.step(1. / hz as f64, n, drive, 0.).unwrap();
                        assert_eq!(r.sticking, mu > 0.5);
                        close(total(r.nodes_n[0]).dot(dir), -expected);
                        assert!(r.friction_j <= 0.);
                        distance += r.slip_m.length();
                    }
                    let s = rig.state;
                    let d = (s.x[0] - s.x[1]).dot(dir);
                    let a = (drive - expected) * if both { 2. } else { 1. };
                    close(s.time, 0.1);
                    close(d, 0.005 * a);
                    close(distance, d);
                    close((s.v[0] - s.v[1]).dot(dir), 0.1 * a);
                    close(s.friction_j, -expected * d);
                    close(
                        s.tangential_drive_j + s.friction_j,
                        0.5 * s.v.iter().map(|v| v.length_squared()).sum::<f64>(),
                    );
                    if both {
                        close((s.v[0] + s.v[1]).length(), 0.)
                    } else {
                        assert_eq!((s.x[1], s.v[1]), (V::ZERO, V::ZERO))
                    }
                    if let Some(prev) = last {
                        close(d, prev)
                    }
                    last = Some(d);
                    println!(
                        "slope={slope} both_free={both} mu={mu} Hz={hz} x={d:.10} m Wf={:.10} J",
                        s.friction_j
                    );
                }
            }
        }
    }
}
#[test]
fn reversal_and_replay() {
    for hz in [60, 120, 240] {
        let run = || {
            let mut rig = Rig::new(0.25, true, false);
            for drive in [0.5, -0.1, -0.5, 0.1] {
                for _ in 0..hz / 20 {
                    rig.step(1. / hz as f64, 1., drive, 0.).unwrap();
                }
            }
            close(rig.state.v[0].length(), 0.);
            close(rig.state.x[0].x, 0.);
            close(rig.state.anchor.unwrap().path_m, 0.003);
            close(rig.state.friction_j, -0.0006);
            rig.state
        };
        assert_eq!(run(), run());
    }
}

#[test]
fn exit_reentry_reset_and_atomic_rejection() {
    let mut rig = Rig::new(0.25, true, false);
    let initial = rig.clone();
    let dt = 1. / 120.;
    rig.step(dt, 1., 0.5, 0.).unwrap();
    let old = rig.clone();
    let snapshot = |r: &Rig| {
        (
            r.state.clone(),
            r.material.each_ref().map(Session::accepted),
        )
    };
    // Both endpoints are feasible in isolation. The whole sweep swaps layers.
    let mut swapped = rig.clone();
    swapped.state.x[0].z -= 0.0016;
    swapped.check(swapped.state.x).unwrap();
    assert_eq!(rig.step(dt, 0.5, 0.5, -0.0016).unwrap_err(), "potential");
    assert_eq!(snapshot(&rig), snapshot(&old));
    let mut replay = old.clone();
    for r in [&mut rig, &mut replay] {
        r.step(dt, 0.5, 0.5, 0.).unwrap();
        assert!(r.material[0].accepted().unloading);
    }
    assert_eq!(snapshot(&rig), snapshot(&replay));
    let previous = rig.state.anchor.unwrap().path_m;
    assert!(previous > 0.);
    rig.step(dt, 0., 0., 0.001).unwrap();
    assert!(rig.state.anchor.is_none());
    rig.step(dt, 0., 0., -0.001).unwrap();
    let r = rig.step(dt, 1., 0.5, 0.).unwrap();
    close(rig.state.anchor.unwrap().path_m, r.slip_m.length());
    // Full reset from the immutable initial snapshot.
    rig = initial;
    assert!(rig.state.anchor.is_none());
    rig.step(dt, 1., 0.5, 0.).unwrap();
    assert_eq!(snapshot(&rig), snapshot(&old));
}

#[test]
fn objectivity_stick_migration_and_identity() {
    let mut rig = Rig::new(0.75, true, false);
    rig.step(1. / 60., 1., 0.2, 0.).unwrap();
    let old = rig.state.anchor;
    let points = rig.triangles(rig.state.x);
    let rotated = points.map(|tri| tri.map(|p| DQuat::from_rotation_x(0.7) * p + V::ONE));
    let weights = [[0.2, 0.3, 0.5]; 2];
    let trial = || Trial {
        start: points,
        free: rotated,
        weights,
        nominal_normal_n: 1.,
        dt_s: 1. / 60.,
        relative_m_s: V::ZERO,
    };
    let pair = rig.pair;
    let r = pair.solve(old, trial()).unwrap();
    assert!(r.sticking);
    close(r.slip_m.length(), 0.);
    close(
        total(r.nodes_n[0]).distance(DQuat::from_rotation_x(0.7) * V::Z),
        0.,
    );
    assert_eq!(r.next.unwrap().weights, old.unwrap().weights);
    let mut normal = trial();
    normal.free = points;
    normal.free[0] = points[0].map(|p| p + V::Z * 0.0001);
    let r = pair.solve(old, normal).unwrap();
    assert_eq!(r.slip_m, V::ZERO);
    close(total(r.nodes_n[0]).distance(V::Z), 0.);
    for mut changed in [
        Pair {
            generation: 1,
            ..pair
        },
        Pair {
            inverse_kg: [1., 0.],
            ..pair
        },
        Pair { mu_s: 0.9, ..pair },
        pair,
    ] {
        if changed == pair {
            changed.features[1].face.primitive_id = 5
        }
        let h = changed.solve(old, trial()).unwrap().next.unwrap();
        assert_eq!(h.weights, weights);
        assert_eq!(h.path_m, 0.);
    }
    let mut stale = trial();
    stale.start[0] = points[0].map(|p| p + V::X * 0.001);
    assert_eq!(pair.solve(old, stale).unwrap_err(), "stale pose");
    // Same coordinates and vertex indices across pieces do not weld.
    let mut coincident = trial();
    coincident.start = [points[1]; 2];
    coincident.free = coincident.start;
    let h = pair.solve(None, coincident).unwrap().next.unwrap();
    assert_ne!(h.pair.features[0].face, h.pair.features[1].face);
    rig.state.x = [V::ZERO; 2];
    assert!(rig.check(rig.state.x).is_err());
}

#[test]
fn self_fold_and_invalid_inputs() {
    let mut rig = Rig::new(0.25, true, false);
    rig.pair.features[1] = Feature {
        face: Id {
            piece_id: 1,
            primitive_id: 2,
        },
        vertices: [4, 5, 6],
    };
    let r = rig.step(1. / 60., 1., 0.5, 0.).unwrap();
    for (i, w) in [0.5, 0.25, 0.25].into_iter().enumerate() {
        close(r.nodes_n[0][i].distance(w * (V::Z - 0.2 * V::X)), 0.);
        close(r.nodes_n[1][i].distance(-w * (V::Z - 0.2 * V::X)), 0.);
    }
    let r = rig.step(1. / 60., 1., 0.5, 0.).unwrap();
    assert_ne!(r.next.unwrap().weights[1], [0.5, 0.25, 0.25]);
    let mut adjacent = rig.clone();
    adjacent.pair.features[1].vertices[0] = 0;
    assert!(adjacent.step(1. / 60., 1., 0.5, 0.).is_err());
    for (dt, n, mu) in [
        (0., 1., 0.2),
        (0.1, -1., 0.2),
        (0.1, f64::NAN, 0.2),
        (0.1, 1., 0.26),
        (0.1, 1., -0.1),
    ] {
        let mut invalid = rig.clone();
        invalid.pair.mu_k = mu;
        assert!(invalid.step(dt, n, 0.5, 0.).is_err());
        assert_eq!(invalid.state, rig.state);
    }
    assert_eq!(
        rig.step(0.1, 1., -1., 0.).unwrap_err(),
        "split sliding interval"
    );
}
#[test]
fn threshold_bracket() {
    for mu_k in [0., 0.2, 0.25] {
        for sign in [-1., 1.] {
            for delta in [-1e-6, 0., 1e-6] {
                let mut rig = Rig::new(0.25, false, false);
                rig.pair.mu_k = mu_k;
                let r = rig.step(1. / 120., 1., sign * (0.25 + delta), 0.).unwrap();
                assert_eq!(r.sticking, delta <= 0.);
                close(
                    total(r.nodes_n[0]).x,
                    -sign * if delta <= 0. { 0.25 + delta } else { mu_k },
                );
            }
        }
    }
}

#[test]
fn compression_loop_is_separate_from_friction() {
    // Prescribed pressure cycle, no tangential drive. No damping or shell
    // elasticity in this translational fixture. Compression is a separate
    // #249 constitutive experiment under the same nominal normal load.
    for hysteretic in [false, true] {
        let mut rig = Rig::new(0.75, true, false);
        rig.material = std::array::from_fn(|_| {
            Session::new(ThicknessProfile::coupons(hysteretic)[1].clone(), [1.; 2]).unwrap()
        });
        for n in [0., 2.5, 10., 25., 100., 25., 10., 2.5, 0.] {
            rig.step(1. / 120., n, 0., 0.).unwrap();
        }
        let loop_j = rig
            .material
            .iter()
            .map(|m| {
                let s = m.accepted();
                close(s.pressure_pa, 0.);
                s.area_m2 * s.work_j_m2
            })
            .sum::<f64>();
        if hysteretic {
            assert!(loop_j > 1e-6)
        } else {
            close(loop_j, 0.)
        }
        close(rig.state.friction_j, 0.);
        close(rig.state.tangential_drive_j, 0.);
    }
}

#[test]
fn moving_contact_splits_at_stop_even_without_kinetic_friction() {
    for mu_s in [0.25, 0.] {
        let mut rig = Rig::new(mu_s, false, false);
        rig.pair.mu_k = 0.;
        rig.step(1. / 60., 1., 0.5, 0.).unwrap();
        let speed = 0.5 / 60.;
        close(rig.state.v[0].x, speed);
        let state = rig.state.clone();
        let receipts = rig.material.each_ref().map(Session::accepted);
        // Sub-threshold braking crosses zero after 1/24 s. Even when
        // mu_s=0 the chord would undercount distance in the active anchor.
        assert_eq!(
            rig.step(0.1, 1., -0.2, 0.).unwrap_err(),
            "split sliding interval"
        );
        assert_eq!(rig.state, state);
        assert_eq!(rig.material.each_ref().map(Session::accepted), receipts);

        // Without contact there is no path history to retain.
        let mut detached = rig.clone();
        detached.step(0.1, 0., -0.2, 0.).unwrap();
        assert!(detached.state.anchor.is_none());
        close(detached.state.v[0].x, speed - 0.02);

        let stop = speed / 0.2;
        rig.step(stop, 1., -0.2, 0.).unwrap();
        close(rig.state.v[0].x, 0.);
        let at_stop = rig.state.x[0].x;
        close(at_stop, state.x[0].x + 0.5 * speed * stop);
        let rest = 0.1 - stop;
        let response = rig.step(rest, 1., -0.2, 0.).unwrap();
        assert_eq!(response.sticking, mu_s > 0.);
        let back = if mu_s > 0. { 0. } else { 0.1 * rest * rest };
        close(rig.state.x[0].x, at_stop - back);
        close(rig.state.anchor.unwrap().path_m, at_stop + back);
        close(rig.state.friction_j, 0.);
    }
}

#[test]
fn frictionless_turn_requires_split_with_active_anchor() {
    let mut rig = Rig::new(0., false, false);
    rig.state.v[0] = V::Y * 0.01;
    rig.step(1. / 60., 1., 0., 0.).unwrap();
    let state = rig.state.clone();
    let receipts = rig.material.each_ref().map(Session::accepted);
    assert_eq!(
        rig.step(0.1, 0.5, 0.2, 0.).unwrap_err(),
        "split sliding interval"
    );
    assert_eq!(rig.state, state);
    assert_eq!(rig.material.each_ref().map(Session::accepted), receipts);
}
