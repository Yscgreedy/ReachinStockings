use super::*;
use crate::dynamics::guarded::{Layer, frozen_replay::FrozenRimReplay};
use crate::envelope::Policy;
use reachin_core::{
    BuiltinMannequin, CutType, ExportFitBasis, Recipe,
    dynamics::DynamicRegion,
    leg_override::LegSide,
    thickness::{Session, ThicknessProfile},
};

pub(super) fn material() -> ShellMaterial {
    ShellMaterial::new(
        [[44., 4., 1.5], [4., 67., -3.], [1.5, -3., 22.]],
        [
            [1e-5, 2e-6, 1e-6],
            [2e-6, 4e-5, -1.5e-6],
            [1e-6, -1.5e-6, 8e-6],
        ],
    )
    .unwrap()
}

fn fixture() -> FrozenRimReplay {
    let mut r = Recipe::default();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleAthletic;
    r.silhouette.cut_type = CutType::KneeHigh;
    r.silhouette.open_toe = true;
    r.silhouette.s_start = 0.065;
    r.silhouette.s_end = 0.48;
    r.silhouette.thigh_squish = 0.;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    let l = Layer {
        piece_id: 1,
        side: LegSide::Left,
        session: Session::new(ThicknessProfile::coupons(false)[0].clone(), [1.; 2]).unwrap(),
        policy: Policy {
            inner_fraction: 0.5,
            air_m: 0.00001,
            buffer_m: 0.0001,
        },
        stand_off_m: 0.0002,
    };
    FrozenRimReplay::new(&r, l, DynamicRegion::Ankle, 0.003, &[]).unwrap()
}

#[test]
fn real_athletic_build() {
    let replay = fixture();
    let p = PeriodicSourceShell::from_replay(&replay, material()).unwrap();
    let bind = replay.frozen().envelope.middle();
    let eval = p.evaluate(bind).unwrap();
    println!(
        "real periodic shell: V{} F{} area {:.12} mass {:.12} sign {}",
        p.node_masses().len(),
        p.material_reference().physical_faces().len(),
        p.chart_area_m2(),
        p.material_reference().nominal_mass_kg(),
        p.chart_winding()
    );
    assert_eq!(p.node_masses().len(), 453);
    assert_eq!(p.material_reference().physical_faces().len(), 811);
    assert_eq!(eval.energy.total_j(), 0.);
    assert!(eval.gradient_n.iter().all(|v| *v == DVec3::ZERO));
}

#[derive(Clone)]
pub(super) struct TestInput {
    period: f64,
    area: f64,
    density: f64,
    mass: f64,
    pub(super) masses: Vec<NominalNodeMass>,
    support: Vec<f64>,
    pub(super) faces: Vec<PhysicalMaterialFace>,
    pub(super) bind: Vec<DVec3>,
}

impl TestInput {
    fn from_replay(replay: &FrozenRimReplay, p: &PeriodicSourceShell) -> Self {
        let a = p.material_reference();
        let mut support = vec![0.; a.nodes().len()];
        for c in a.contributions() {
            support[c.dense_node as usize] += c.supported_area_m2;
        }
        Self {
            period: a.relaxed_scale_m()[0],
            area: a.original_area_m2(),
            density: a.estimated_areal_density_kg_m2(),
            mass: a.nominal_mass_kg(),
            masses: a.nodes().to_vec(),
            support,
            faces: a.physical_faces().to_vec(),
            bind: replay.frozen().envelope.middle().to_vec(),
        }
    }
    fn build(&self) -> Result<(ReferenceShell, i8), PeriodicShellError> {
        self.build_with(material())
    }
    pub(super) fn build_with(
        &self,
        mat: ShellMaterial,
    ) -> Result<(ReferenceShell, i8), PeriodicShellError> {
        build_shell(
            PeriodicInput {
                period_m: self.period,
                expected_area_m2: self.area,
                density_kg_m2: self.density,
                expected_mass_kg: self.mass,
                masses: &self.masses,
                support_area_m2: &self.support,
                faces: &self.faces,
                bind_positions_m: &self.bind,
            },
            mat,
        )
    }

    fn moved_lifts(&self) -> Self {
        let mut moved = self.clone();
        for f in &mut moved.faces {
            let shift = 0.371 * self.period;
            let lift = ((f.triangle.relaxed_corners_m[0].x + shift) / self.period).floor();
            let extra = (f.stable_id % 3) as f64 - 1.0;
            for q in &mut f.triangle.relaxed_corners_m {
                q.x += shift + (extra - lift) * self.period;
            }
        }
        moved
    }
    fn reversed_dense(&self) -> Self {
        let mut v = self.clone();
        let n = v.masses.len();
        v.masses.reverse();
        v.support.reverse();
        v.bind.reverse();
        v.faces.reverse();
        for f in &mut v.faces {
            f.dense_vertices = f.dense_vertices.map(|i| (n - 1 - i as usize) as u32);
        }
        v
    }
}

fn perturbed(bind: &[DVec3]) -> Vec<DVec3> {
    bind.iter()
        .map(|p| {
            DVec3::new(
                1.002 * p.x + 0.0004 * p.z,
                0.998 * p.y,
                1.001 * p.z - 0.0003 * p.x,
            )
        })
        .collect()
}

fn compare(a: &ShellEvaluation, b: &ShellEvaluation, tol: f64) -> (f64, f64) {
    assert_eq!(a.gradient_n.len(), b.gradient_n.len());
    let es = a.energy.total_j().max(b.energy.total_j()).max(1e-30);
    let e = ((a.energy.membrane_j - b.energy.membrane_j).abs()
        + (a.energy.bending_j - b.energy.bending_j).abs())
        / es;
    let scale = a
        .gradient_n
        .iter()
        .chain(&b.gradient_n)
        .map(|v| v.length())
        .fold(1e-30, f64::max);
    let g = a
        .gradient_n
        .iter()
        .zip(&b.gradient_n)
        .map(|(x, y)| x.distance(*y))
        .fold(0., f64::max)
        / scale;
    assert!(e <= tol && g <= tol, "relative energy {e} gradient {g}");
    (e, g)
}

#[test]
fn actual_seam_lift_reindex_and_rigid_frame_invariance() {
    use glam::DQuat;
    let replay = fixture();
    let p = PeriodicSourceShell::from_replay(&replay, material()).unwrap();
    let t = TestInput::from_replay(&replay, &p);
    let trial = perturbed(&t.bind);
    let original = p.evaluate(&trial).unwrap();
    assert!(original.energy.membrane_j > 0. && original.energy.bending_j > 0.);
    assert_eq!(p.node_masses(), t.masses);
    assert!(
        p.shell
            .stencils
            .iter()
            .zip(&t.support)
            .all(|(s, a)| s.area_m2.to_bits() == a.to_bits())
    );
    assert!(p.node_masses().iter().all(|n| n.mass_kg > 0.));
    assert!(
        p.material_reference().physical_faces().iter().any(|f| {
            let c = f.triangle.worn_bind.c0;
            (c[0] - 1.).abs() + (c[2] - 1.).abs() + c[1].abs() > 1e-3
        }),
        "must retain actual C0, not substitute identity"
    );
    assert!(p.worn_reference_curvatures().any(|k| k.length() > 1.));
    assert_eq!(p.nominal_relaxed_metric(), DVec3::new(1., 1., 0.));
    assert_eq!(p.worn_reference_curvatures().len(), 453);
    assert!(
        replay
            .frozen()
            .envelope
            .rim()
            .iter()
            .flatten()
            .all(|&i| p.node_masses()[i as usize].mass_kg > 0.)
    );
    let moved = t.moved_lifts();
    let (m, sign) = moved.build().unwrap();
    assert_eq!(sign, p.chart_winding());
    assert_eq!(moved.masses, t.masses);
    let shift = compare(&original, &m.evaluate(&trial).unwrap(), 2e-8);
    let reindexed = moved.reversed_dense();
    let (s, sign) = reindexed.build().unwrap();
    assert_eq!(sign, p.chart_winding());
    assert!(reindexed.masses.iter().rev().eq(t.masses.iter()));
    let mut rev_trial = trial.clone();
    rev_trial.reverse();
    let mut rev = s.evaluate(&rev_trial).unwrap();
    rev.gradient_n.reverse();
    let reindex = compare(&original, &rev, 2e-8);
    // Physical winding is unchanged by wrapping/reindexing. The distinct
    // all-negative orientation convention is tested separately below.
    let rotation = DQuat::from_axis_angle(DVec3::new(1., 2., 3.).normalize(), 0.43);
    let transformed: Vec<_> = trial
        .iter()
        .map(|v| rotation * *v + DVec3::new(0.13, -0.08, 0.2))
        .collect();
    let mut rigid = p.evaluate(&transformed).unwrap();
    for g in &mut rigid.gradient_n {
        *g = rotation.conjugate() * *g;
    }
    let rigid_error = compare(&original, &rigid, 2e-8);
    let center = trial.iter().copied().sum::<DVec3>() / trial.len() as f64;
    let force = original.gradient_n.iter().copied().sum::<DVec3>();
    let torque = trial
        .iter()
        .zip(&original.gradient_n)
        .map(|(x, g)| (*x - center).cross(*g))
        .sum::<DVec3>();
    let force_scale = original.gradient_n.iter().map(|g| g.length()).sum::<f64>();
    let torque_scale = trial
        .iter()
        .zip(&original.gradient_n)
        .map(|(x, g)| x.distance(center) * g.length())
        .sum::<f64>();
    assert!(force.length() < 1e-9 * force_scale && torque.length() < 1e-9 * torque_scale);
    println!(
        "Athletic energy J {:.12e} membrane {:.12e} bending, seam E/g {:?}, reindex {:?}, rigid {:?}, normalized force {:.3e}, torque {:.3e}",
        original.energy.membrane_j,
        original.energy.bending_j,
        shift,
        reindex,
        rigid_error,
        force.length() / force_scale,
        torque.length() / torque_scale
    );
}

#[test]
fn actual_gradient_across_seam_and_away() {
    let replay = fixture();
    let p = PeriodicSourceShell::from_replay(&replay, material()).unwrap();
    let t = TestInput::from_replay(&replay, &p);
    let trial = perturbed(&t.bind);
    let eval = p.evaluate(&trial).unwrap();
    let mut ranges = vec![(f64::INFINITY, f64::NEG_INFINITY); trial.len()];
    let mut graph = vec![Vec::<usize>::new(); trial.len()];
    for f in &t.faces {
        let dense = f.dense_vertices.map(|i| i as usize);
        for (&i, &q) in dense.iter().zip(&f.triangle.relaxed_corners_m) {
            ranges[i].0 = ranges[i].0.min(q.x);
            ranges[i].1 = ranges[i].1.max(q.x);
        }
        for (i, j) in [
            (dense[0], dense[1]),
            (dense[1], dense[2]),
            (dense[2], dense[0]),
        ] {
            graph[i].push(j);
            graph[j].push(i);
        }
    }
    let seam: Vec<_> = ranges
        .iter()
        .enumerate()
        .filter(|(_, r)| r.1 - r.0 > 0.5 * t.period)
        .map(|(i, _)| i)
        .collect();
    assert!(!seam.is_empty());
    let mut distances = vec![usize::MAX; trial.len()];
    let mut queue = VecDeque::from(seam.clone());
    for &i in &seam {
        distances[i] = 0;
    }
    while let Some(i) = queue.pop_front() {
        for &j in &graph[i] {
            if distances[j] == usize::MAX {
                distances[j] = distances[i] + 1;
                queue.push_back(j);
            }
        }
    }
    let far = *distances.iter().max().unwrap();
    assert!(far >= STENCIL_RADIUS_RINGS && far < usize::MAX);
    let cross = *seam
        .iter()
        .max_by(|&&i, &&j| {
            eval.gradient_n[i]
                .length()
                .total_cmp(&eval.gradient_n[j].length())
        })
        .unwrap();
    let distant = (0..trial.len())
        .filter(|&i| distances[i] >= STENCIL_RADIUS_RINGS)
        .max_by(|&i, &j| {
            eval.gradient_n[i]
                .length()
                .total_cmp(&eval.gradient_n[j].length())
        })
        .unwrap();
    let gscale = eval
        .gradient_n
        .iter()
        .map(|g| g.abs().max_element())
        .fold(0., f64::max);
    let zero_guard = 1e-7 * gscale;
    let h = 1e-8;
    let mut q = trial.clone();
    let mut worst = 0.0_f64;
    let mut meaningful = 0;
    for i in [cross, distant] {
        for k in 0..3 {
            q[i][k] += h;
            let plus = p.energy(&q).unwrap().total_j();
            q[i][k] = trial[i][k] - h;
            let minus = p.energy(&q).unwrap().total_j();
            q[i][k] = trial[i][k];
            let fd = (plus - minus) / (2. * h);
            let g = eval.gradient_n[i][k];
            let scale = g.abs().max(fd.abs());
            if scale > zero_guard {
                let relative = (fd - g).abs() / scale;
                worst = worst.max(relative);
                meaningful += 1;
                assert!(
                    relative <= 1e-4,
                    "node {} axis {k}: fd={fd} gradient={g}",
                    t.masses[i].stable_id
                );
            } else {
                assert!((fd - g).abs() <= zero_guard);
            }
        }
    }
    assert!(meaningful >= 4);
    // On the worn reference all analytic derivatives are zero. Exercise the
    // near-zero absolute guard directly instead of dividing by tiny forces.
    let mut rest = t.bind.clone();
    let mut worst_zero = 0.0_f64;
    for i in [cross, distant] {
        for k in 0..3 {
            rest[i][k] += h;
            let plus = p.energy(&rest).unwrap().total_j();
            rest[i][k] = t.bind[i][k] - h;
            let minus = p.energy(&rest).unwrap().total_j();
            rest[i][k] = t.bind[i][k];
            let fd = (plus - minus) / (2. * h);
            worst_zero = worst_zero.max(fd.abs());
        }
    }
    assert!(worst_zero <= zero_guard);
    println!(
        "worn-reference finite-difference zero guard: max absolute {:.3e} N / allowed {:.3e} N",
        worst_zero, zero_guard
    );
    println!(
        "seam gradient: seam IDs {}, stable seam node {}, away node {} ({} rings), fd checks {}, relative max {:.3e}, near-zero guard {:.3e} N",
        seam.len(),
        t.masses[cross].stable_id,
        t.masses[distant].stable_id,
        distances[distant],
        meaningful,
        worst,
        zero_guard
    );
}

fn ideal_face(
    stable_id: u32,
    nodes: [usize; 3],
    q: [DVec2; 3],
    bind: &[DVec3],
) -> PhysicalMaterialFace {
    use crate::dynamics::guarded::frozen_replay::{MaterialTriangle, WornBindMetric};
    let e1 = q[1] - q[0];
    let e2 = q[2] - q[0];
    let det = e1.perp_dot(e2);
    let b1 = bind[nodes[1]] - bind[nodes[0]];
    let b2 = bind[nodes[2]] - bind[nodes[0]];
    let u = (b1 * e2.y - b2 * e1.y) / det;
    let v = (b2 * e1.x - b1 * e2.x) / det;
    let hoop = u.length();
    let axial = v.length();
    let stable = nodes.map(|i| i as u32);
    PhysicalMaterialFace {
        stable_id,
        dense_vertices: stable,
        triangle: MaterialTriangle {
            stable_vertices: stable,
            relaxed_corners_m: q,
            relaxed_area_m2: 0.5 * det.abs(),
            worn_bind: WornBindMetric {
                c0: [u.length_squared(), u.dot(v), v.length_squared()],
                hoop,
                axial,
                shear: u.dot(v) / (hoop * axial),
                area_ratio: u.cross(v).length(),
                area_m2: 0.5 * b1.cross(b2).length(),
            },
        },
    }
}

fn ideal_tube(nx: usize, ny: usize) -> TestInput {
    tube_fixture(nx, ny, 0.1, 0.04, 0.05)
}

pub(super) fn tube_fixture(nx: usize, ny: usize, period: f64, len: f64, density: f64) -> TestInput {
    let radius = period / std::f64::consts::TAU;
    let mut bind = Vec::new();
    for j in 0..=ny {
        for i in 0..nx {
            let a = std::f64::consts::TAU * i as f64 / nx as f64;
            bind.push(DVec3::new(
                radius * a.cos(),
                radius * a.sin(),
                len * j as f64 / ny as f64,
            ));
        }
    }
    // This analytical synthetic tube has no replacement overlay: each
    // complete reference triangle integrates linear basis weights to A/3.
    // The real-source builder instead takes the exact A support ledger.
    let mut support = vec![0.; bind.len()];
    let mut faces = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let a = j * nx + i;
            let b = j * nx + (i + 1) % nx;
            let c = a + nx;
            let d = b + nx;
            let q =
                |ix, jy| DVec2::new(period * ix as f64 / nx as f64, len * jy as f64 / ny as f64);
            for (nodes, chart) in [
                ([a, b, d], [q(i, j), q(i + 1, j), q(i + 1, j + 1)]),
                ([a, d, c], [q(i, j), q(i + 1, j + 1), q(i, j + 1)]),
            ] {
                let face = ideal_face(faces.len() as u32, nodes, chart, &bind);
                for k in nodes {
                    support[k] += face.triangle.relaxed_area_m2 / 3.;
                }
                faces.push(face);
            }
        }
    }
    let area = period * len;
    let masses = support
        .iter()
        .enumerate()
        .map(|(i, a)| NominalNodeMass {
            stable_id: i as u32,
            mass_kg: a * density,
        })
        .collect();
    TestInput {
        period,
        area,
        density,
        mass: area * density,
        masses,
        support,
        faces,
        bind,
    }
}

#[test]
fn ideal_tube_refines_and_uniform_negative_chart_winding_is_supported() {
    let mut errors = Vec::new();
    for factor in [1, 2, 4] {
        let t = ideal_tube(16 * factor, 4 * factor);
        let (s, sign) = t.build().unwrap();
        assert_eq!(sign, 1);
        let stretch = 1.08;
        let trial: Vec<_> = t
            .bind
            .iter()
            .map(|p| DVec3::new(p.x * stretch, p.y * stretch, p.z))
            .collect();
        let e = s.evaluate(&trial).unwrap();
        let strain = 0.5 * (stretch * stretch - 1.);
        let radius = t.period / std::f64::consts::TAU;
        let expected_membrane = 0.5 * t.area * 44. * strain * strain;
        let expected_bend = 0.5 * t.area * 1e-5 * ((stretch - 1.) / radius).powi(2);
        errors.push([
            (e.energy.membrane_j - expected_membrane).abs() / expected_membrane,
            (e.energy.bending_j - expected_bend).abs() / expected_bend,
        ]);
        if factor == 1 {
            let mut reversed = t.clone();
            for f in &mut reversed.faces {
                f.dense_vertices.swap(1, 2);
                f.triangle.stable_vertices.swap(1, 2);
                f.triangle.relaxed_corners_m.swap(1, 2);
            }
            let (r, winding) = reversed.build().unwrap();
            assert_eq!(winding, -1);
            compare(&e, &r.evaluate(&trial).unwrap(), 2e-8);
        }
    }
    println!("ideal cylinder 16/32/64 relative membrane/bend errors {errors:?}");
    for k in 0..2 {
        assert!(errors[2][k] < 0.05 && errors[2][k] < errors[1][k] && errors[1][k] < errors[0][k]);
    }
}

#[test]
fn topology_and_lift_negatives_fail_closed() {
    let t = ideal_tube(16, 4);
    let mut v = t.clone();
    v.masses[1].stable_id = v.masses[0].stable_id;
    assert!(matches!(v.build(), Err(PeriodicShellError::InvalidMass)));
    v = t.clone();
    v.masses[1].mass_kg *= 2.;
    assert!(matches!(v.build(), Err(PeriodicShellError::InvalidMass)));
    v = t.clone();
    v.faces[0].triangle.worn_bind.c0[1] += 0.1;
    assert!(matches!(
        v.build(),
        Err(PeriodicShellError::WornMetricMismatch(_))
    ));
    v = t.clone();
    v.faces[1].triangle.relaxed_corners_m[0].x += 1e-5;
    assert!(matches!(
        v.build(),
        Err(PeriodicShellError::InvalidTransition(_))
    ));
    v = t.clone();
    v.faces[1].dense_vertices.swap(1, 2);
    v.faces[1].triangle.stable_vertices.swap(1, 2);
    v.faces[1].triangle.relaxed_corners_m.swap(1, 2);
    assert!(matches!(
        v.build(),
        Err(PeriodicShellError::MixedChartWinding(_))
    ));
    v = t.clone();
    let mut q = v.faces[0].triangle.relaxed_corners_m;
    q[1].x = q[0].x + 0.5 * t.period;
    v.faces[0] = ideal_face(0, v.faces[0].dense_vertices.map(|i| i as usize), q, &v.bind);
    assert!(matches!(
        v.build(),
        Err(PeriodicShellError::AmbiguousHalfTurn(_))
    ));
    v = t.clone();
    v.faces[0].triangle.relaxed_corners_m[2] = v.faces[0].triangle.relaxed_corners_m[1];
    assert!(matches!(
        v.build(),
        Err(PeriodicShellError::Shell(ShellError::DegenerateChartFace(
            _
        )))
    ));
    // The tube itself has valid globally nontrivial periodic holonomy. On
    // this too-coarse four-column mesh, a local stencil would wrap it.
    assert!(matches!(
        ideal_tube(4, 4).build(),
        Err(PeriodicShellError::LocalLiftConflict(_))
    ));
    assert!(matches!(
        ideal_tube(16, 1).build(),
        Err(PeriodicShellError::Shell(ShellError::RankDeficientStencil(
            _
        )))
    ));
    // Split a seam corner into two stable physical IDs with coincident
    // wrapped chart and bind coordinates. Preserve total supported area/mass.
    v = t.clone();
    let duplicate = v.bind.len();
    v.bind.push(v.bind[0]);
    let mut mass = v.masses[0];
    mass.stable_id = duplicate as u32;
    mass.mass_kg *= 0.5;
    v.masses[0].mass_kg *= 0.5;
    v.masses.push(mass);
    let a = v.support[0] * 0.5;
    v.support[0] = a;
    v.support.push(a);
    for f in &mut v.faces {
        for i in 0..3 {
            if f.dense_vertices[i] == 0 && f.triangle.relaxed_corners_m[i].x > 0.5 * t.period {
                f.dense_vertices[i] = duplicate as u32;
                f.triangle.stable_vertices[i] = duplicate as u32;
            }
        }
    }
    let bad = v.build().unwrap_err();
    assert!(
        matches!(bad, PeriodicShellError::DuplicatePeriodicVertex(..)),
        "{bad:?}"
    );
}
