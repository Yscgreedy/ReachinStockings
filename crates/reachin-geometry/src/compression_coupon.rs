//! Nominal, quasi-static, width-invariant single-fold coupon using the
//! fixed-chart reference shell. This constrained experiment is not VBD or
//! garment contact integration.

use glam::{DVec2, DVec3};

use crate::reference_shell::{ReferenceShell, ShellEnergy, ShellError, ShellMaterial};

const MAX_COMPRESSION: f64 = 0.03;
const MAX_TENSION: f64 = 0.05;
const MIN_SEGMENT_RATIO: f64 = 0.25;
const MEMORY: usize = 12;
const ITERATIONS: usize = 800;
const FORCE_RELATIVE_TOLERANCE: f64 = 1e-7;

#[derive(Clone, Copy, Debug)]
pub struct CouponSpec {
    pub relaxed_length_m: f64,
    pub width_m: f64,
    /// Distance between clamps in the initial worn, not relaxed, state.
    pub worn_span_m: f64,
    /// Nominal hoop, axial and engineering shear membrane coefficients (N/m).
    pub membrane_n_per_m: DVec3,
    /// Independent nominal hoop, axial and engineering twist coefficients (N·m).
    pub bending_nm: DVec3,
    /// Nominal mass per relaxed chart area; does not enter static elasticity.
    pub areal_density_kg_m2: f64,
    /// 1, 2, 4: 16×4, 32×8, 64×16 cells.
    pub refinement: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CouponError {
    InvalidSpec,
    UnsupportedTravel,
    NonFiniteTrial,
    NotGraph,
    Shell(ShellError),
    IndefiniteReference,
    NoDescent,
    NonConverged,
    MultipleFolds,
    UnstableEquilibrium,
}

impl From<ShellError> for CouponError {
    fn from(value: ShellError) -> Self {
        Self::Shell(value)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CouponReceipt {
    pub target_span_m: f64,
    pub shortening_from_worn_m: f64,
    pub shortening_from_relaxed_m: f64,
    pub energy: ShellEnergy,
    pub nominal_mass_kg: f64,
    pub material_arc_m: f64,
    /// Height above the line segment joining the pinned endpoints.
    pub amplitude_m: f64,
    /// Distance between the two half-height crossings of the one arch.
    /// This is a local fold width, not a periodic wavelength.
    pub half_height_width_m: Option<f64>,
    /// dE*/d(span), with negative values indicating compressive reaction.
    pub right_reaction_n: f64,
    /// Residual of the reduced width-invariant DOFs, not each free shell node.
    pub max_free_residual_n: f64,
    pub initial_energy_j: f64,
    /// Same target span, affine flat geometry; computed via the same shell.
    pub flat_energy_j: f64,
    pub iterations: usize,
    pub accepted_steps: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CouponState {
    centerline_m: Vec<DVec2>,
    receipt: CouponReceipt,
}

impl CouponState {
    /// Material samples in their fixed order; any viewer may extrude in width.
    pub fn centerline_m(&self) -> &[DVec2] {
        &self.centerline_m
    }

    pub fn receipt(&self) -> &CouponReceipt {
        &self.receipt
    }
}

pub struct CompressionCoupon {
    spec: CouponSpec,
    nx: usize,
    ny: usize,
    shell: ReferenceShell,
    relaxed_preconditioner: Vec<Vec<f64>>,
    accepted: Option<CouponState>,
}

impl CompressionCoupon {
    pub fn new(spec: CouponSpec) -> Result<Self, CouponError> {
        if ![1, 2, 4].contains(&spec.refinement)
            || ![
                spec.relaxed_length_m,
                spec.width_m,
                spec.worn_span_m,
                spec.areal_density_kg_m2,
            ]
            .into_iter()
            .all(|v| v.is_finite() && v > 0.0)
            || !((1.0 - MAX_COMPRESSION)..=(1.0 + MAX_TENSION))
                .contains(&(spec.worn_span_m / spec.relaxed_length_m))
        {
            return Err(CouponError::InvalidSpec);
        }
        let diagonal = |v: DVec3| [[v.x, 0.0, 0.0], [0.0, v.y, 0.0], [0.0, 0.0, v.z]];
        let material =
            ShellMaterial::new(diagonal(spec.membrane_n_per_m), diagonal(spec.bending_nm))?;
        let (nx, ny) = (16 * spec.refinement, 4 * spec.refinement);
        let mut chart = Vec::new();
        for j in 0..=ny {
            for i in 0..=nx {
                chart.push(DVec2::new(
                    spec.relaxed_length_m * i as f64 / nx as f64,
                    spec.width_m * j as f64 / ny as f64,
                ));
            }
        }
        let rest: Vec<_> = chart.iter().map(|v| DVec3::new(v.x, v.y, 0.0)).collect();
        let mut faces = Vec::new();
        for j in 0..ny {
            for i in 0..nx {
                let a = j * (nx + 1) + i;
                let b = a + 1;
                let c = a + nx + 1;
                let d = c + 1;
                faces.extend([[a, b, d], [a, d, c]]);
            }
        }
        let shell = ReferenceShell::new(&chart, &faces, &rest, material)?;
        let nominal_mass = spec.areal_density_kg_m2 * shell.chart_area_m2();
        let force_tolerance = FORCE_RELATIVE_TOLERANCE * spec.membrane_n_per_m.x * spec.width_m;
        if !nominal_mass.is_finite()
            || nominal_mass <= 0.0
            || !force_tolerance.is_finite()
            || force_tolerance <= 0.0
        {
            return Err(CouponError::InvalidSpec);
        }
        let mut coupon = Self {
            spec,
            nx,
            ny,
            shell,
            relaxed_preconditioner: Vec::new(),
            accepted: None,
        };
        let flat = coupon.flat(spec.relaxed_length_m);
        coupon.relaxed_preconditioner = cholesky(&coupon.hessian(spec.relaxed_length_m, &flat)?)
            .ok_or(CouponError::IndefiniteReference)?;
        Ok(coupon)
    }

    pub fn accepted(&self) -> Option<&CouponState> {
        self.accepted.as_ref()
    }

    /// Solve at a prescribed clamp separation with no time-step or damping
    /// interpretation. Any rejected trial leaves the last state exactly intact.
    pub fn solve(&mut self, span_m: f64) -> Result<&CouponState, CouponError> {
        self.solve_bounded(span_m, ITERATIONS)
    }

    fn solve_bounded(
        &mut self,
        span_m: f64,
        iterations: usize,
    ) -> Result<&CouponState, CouponError> {
        if self
            .accepted
            .as_ref()
            .is_some_and(|state| state.receipt.target_span_m == span_m)
        {
            return Ok(self.accepted.as_ref().expect("existing state"));
        }
        let next = self.solve_trial(span_m, iterations)?;
        self.accepted = Some(next);
        Ok(self.accepted.as_ref().expect("state just accepted"))
    }

    fn flat(&self, span: f64) -> Vec<f64> {
        (1..self.nx)
            .flat_map(|i| [span * i as f64 / self.nx as f64, 0.0])
            .collect()
    }

    fn line(&self, span: f64, q: &[f64]) -> Vec<DVec2> {
        std::iter::once(DVec2::ZERO)
            .chain(q.chunks_exact(2).map(|xy| DVec2::new(xy[0], xy[1])))
            .chain(std::iter::once(DVec2::new(span, 0.0)))
            .collect()
    }

    fn positions(&self, span: f64, q: &[f64]) -> Vec<DVec3> {
        let line = self.line(span, q);
        (0..=self.ny)
            .flat_map(|j| {
                let y = self.spec.width_m * j as f64 / self.ny as f64;
                line.iter().map(move |v| DVec3::new(v.x, y, v.y))
            })
            .collect()
    }

    fn safe_graph(&self, span: f64, q: &[f64]) -> Result<(), CouponError> {
        if q.iter().any(|v| !v.is_finite()) {
            return Err(CouponError::NonFiniteTrial);
        }
        let line = self.line(span, q);
        let min_step = MIN_SEGMENT_RATIO * self.spec.relaxed_length_m / self.nx as f64;
        // A monotone graph extruded across width cannot self-intersect its
        // mid-surface. No finite-thickness envelope or body certificate here.
        if line.iter().any(|v| v.y < 0.0) || line.windows(2).any(|w| w[1].x - w[0].x <= min_step) {
            return Err(CouponError::NotGraph);
        }
        Ok(())
    }

    fn evaluate(&self, span: f64, q: &[f64]) -> Result<(ShellEnergy, Vec<f64>, f64), CouponError> {
        let result = self.shell.evaluate(&self.positions(span, q))?;
        let mut reduced = vec![0.0; q.len()];
        let mut reaction = 0.0;
        for row in result.gradient_n.chunks_exact(self.nx + 1) {
            for i in 1..self.nx {
                reduced[2 * (i - 1)] += row[i].x;
                reduced[2 * (i - 1) + 1] += row[i].z;
            }
            reaction += row[self.nx].x;
        }
        Ok((result.energy, reduced, reaction))
    }

    fn hessian(&self, span: f64, q: &[f64]) -> Result<Vec<Vec<f64>>, CouponError> {
        // Scale the finite difference by the material spacing. Used only for
        // a preconditioner and a numerical reduced stability check.
        let h = self.spec.relaxed_length_m / self.nx as f64 * 2e-5;
        let mut matrix = vec![vec![0.0; q.len()]; q.len()];
        let mut tmp = q.to_vec();
        for j in 0..q.len() {
            let x = q[j];
            tmp[j] = x + h;
            let (_, plus, _) = self.evaluate(span, &tmp)?;
            tmp[j] = x - h;
            let (_, minus, _) = self.evaluate(span, &tmp)?;
            tmp[j] = x;
            for i in 0..q.len() {
                matrix[i][j] = (plus[i] - minus[i]) / (2.0 * h);
            }
        }
        for i in 0..q.len() {
            for j in 0..i {
                let avg = 0.5 * (matrix[i][j] + matrix[j][i]);
                matrix[i][j] = avg;
                matrix[j][i] = avg;
            }
        }
        Ok(matrix)
    }

    fn solve_trial(&self, span: f64, iterations: usize) -> Result<CouponState, CouponError> {
        let relaxed = self.spec.relaxed_length_m;
        if !span.is_finite()
            || !((1.0 - MAX_COMPRESSION)..=(1.0 + MAX_TENSION)).contains(&(span / relaxed))
        {
            return Err(CouponError::UnsupportedTravel);
        }
        let mut q = self.flat(span);
        // Exact flat trial in tension. In compression continue the previous
        // shape if one exists, otherwise use a tiny symmetric parabola as a
        // deterministic imperfection (0.01% of relaxed length, not a profile
        // target). No bending amplitude/height is prescribed to the solver.
        if span < relaxed {
            if let Some(old) = &self.accepted {
                for (i, v) in old
                    .centerline_m
                    .iter()
                    .enumerate()
                    .skip(1)
                    .take(self.nx - 1)
                {
                    q[2 * (i - 1)] = v.x * span / old.receipt.target_span_m;
                    q[2 * (i - 1) + 1] = v.y;
                }
            }
            if q.chunks_exact(2).all(|v| v[1] < relaxed * 1e-7) {
                for (i, v) in q.chunks_exact_mut(2).enumerate() {
                    let u = (i + 1) as f64 / self.nx as f64;
                    v[1] = relaxed * 1e-4 * 4.0 * u * (1.0 - u);
                }
            }
        }
        self.safe_graph(span, &q)?;
        let (mut energy, mut gradient, mut reaction) = self.evaluate(span, &q)?;
        let initial = energy.total_j();
        let flat_energy = self
            .shell
            .energy(&self.positions(span, &self.flat(span)))?
            .total_j();
        let force_tolerance =
            FORCE_RELATIVE_TOLERANCE * self.spec.membrane_n_per_m.x * self.spec.width_m;
        let mut history = Vec::<History>::new();
        let mut accepted_steps = 0;
        for iteration in 0..=iterations {
            let residual = max_abs(&gradient);
            if residual <= force_tolerance {
                let line = self.line(span, &q);
                let (amplitude, fold_width) = measure_single_fold(&line, relaxed)?;
                // A converged saddle does not count as a fold. This tests the
                // finite-difference Hessian only in the admitted DOFs.
                if cholesky(&self.hessian(span, &q)?).is_none() {
                    return Err(CouponError::UnstableEquilibrium);
                }
                return Ok(CouponState {
                    centerline_m: line.clone(),
                    receipt: CouponReceipt {
                        target_span_m: span,
                        shortening_from_worn_m: self.spec.worn_span_m - span,
                        shortening_from_relaxed_m: relaxed - span,
                        energy,
                        nominal_mass_kg: self.spec.areal_density_kg_m2 * self.shell.chart_area_m2(),
                        material_arc_m: line.windows(2).map(|v| v[0].distance(v[1])).sum(),
                        amplitude_m: amplitude,
                        half_height_width_m: fold_width,
                        right_reaction_n: reaction,
                        max_free_residual_n: residual,
                        initial_energy_j: initial,
                        flat_energy_j: flat_energy,
                        iterations: iteration,
                        accepted_steps,
                    },
                });
            }
            if iteration == iterations {
                return Err(CouponError::NonConverged);
            }
            let mut accepted = None;
            // If quasi-Newton history is stale, permit one safeguarded reset
            // to the positive-definite relaxed shell preconditioner.
            for attempt in 0..2 {
                if attempt == 1 {
                    history.clear();
                }
                let direction = lbfgs_direction(&gradient, &self.relaxed_preconditioner, &history);
                let slope = dot(&gradient, &direction);
                if !slope.is_finite() || slope >= 0.0 {
                    continue;
                }
                let mut step = 1.0;
                for _ in 0..36 {
                    let trial: Vec<_> = q
                        .iter()
                        .zip(&direction)
                        .map(|(v, d)| v + step * d)
                        .collect();
                    if self.safe_graph(span, &trial).is_ok() {
                        if let Ok(next) = self.evaluate(span, &trial) {
                            if next.0.total_j() <= energy.total_j() + 1e-4 * step * slope {
                                accepted = Some((trial, next));
                                break;
                            }
                        }
                    }
                    step *= 0.5;
                }
                if accepted.is_some() {
                    break;
                }
            }
            let (trial, (next_energy, next_gradient, next_reaction)) =
                accepted.ok_or(CouponError::NoDescent)?;
            let s: Vec<_> = trial.iter().zip(&q).map(|(a, b)| a - b).collect();
            let y: Vec<_> = next_gradient
                .iter()
                .zip(&gradient)
                .map(|(a, b)| a - b)
                .collect();
            let sy = dot(&s, &y);
            // Retain only positive secants, preserving a descent direction.
            if sy > 1e-12 * dot(&s, &s).sqrt() * dot(&y, &y).sqrt() {
                if history.len() == MEMORY {
                    history.remove(0);
                }
                history.push(History {
                    s,
                    y,
                    rho: 1.0 / sy,
                });
            }
            q = trial;
            (energy, gradient, reaction) = (next_energy, next_gradient, next_reaction);
            accepted_steps += 1;
        }
        Err(CouponError::NonConverged)
    }
}

fn measure_single_fold(line: &[DVec2], length: f64) -> Result<(f64, Option<f64>), CouponError> {
    let (peak, point) = line
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.y.total_cmp(&b.1.y))
        .unwrap();
    let amp = point.y;
    if amp <= length * 1e-6 {
        return Ok((amp, None));
    }
    let tol = length * 1e-7;
    if line[..=peak].windows(2).any(|v| v[1].y < v[0].y - tol)
        || line[peak..].windows(2).any(|v| v[1].y > v[0].y + tol)
    {
        return Err(CouponError::MultipleFolds);
    }
    let half = 0.5 * amp;
    let crossing = |v: &[DVec2]| v[0].x + (v[1].x - v[0].x) * (half - v[0].y) / (v[1].y - v[0].y);
    let left = line[..=peak]
        .windows(2)
        .find(|v| v[0].y < half && v[1].y >= half)
        .map(crossing);
    let right = line[peak..]
        .windows(2)
        .find(|v| v[0].y >= half && v[1].y < half)
        .map(crossing);
    match (left, right) {
        (Some(l), Some(r)) if r > l => Ok((amp, Some(r - l))),
        _ => Err(CouponError::MultipleFolds),
    }
}

fn dot(x: &[f64], y: &[f64]) -> f64 {
    x.iter().zip(y).map(|(a, b)| a * b).sum()
}
fn max_abs(x: &[f64]) -> f64 {
    x.iter().map(|v| v.abs()).fold(0.0, f64::max)
}

fn cholesky(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let scale = (0..n).map(|i| a[i][i].abs()).fold(0.0, f64::max);
    let mut l = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let r = a[i][j] - dot(&l[i][..j], &l[j][..j]);
            if i == j {
                if !r.is_finite() || r <= 64.0 * f64::EPSILON * scale {
                    return None;
                }
                l[i][j] = r.sqrt();
            } else {
                l[i][j] = r / l[j][j];
            }
        }
    }
    Some(l)
}

fn solve_cholesky(l: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let n = b.len();
    let mut y = vec![0.0; n];
    for i in 0..n {
        y[i] = (b[i] - dot(&l[i][..i], &y[..i])) / l[i][i];
    }
    for i in (0..n).rev() {
        let upper: f64 = (i + 1..n).map(|j| l[j][i] * y[j]).sum();
        y[i] = (y[i] - upper) / l[i][i];
    }
    y
}

struct History {
    s: Vec<f64>,
    y: Vec<f64>,
    rho: f64,
}

fn lbfgs_direction(g: &[f64], l: &[Vec<f64>], history: &[History]) -> Vec<f64> {
    let mut q = g.to_vec();
    let mut alpha = vec![0.0; history.len()];
    for (entry, a) in history.iter().zip(&mut alpha).rev() {
        *a = entry.rho * dot(&entry.s, &q);
        for (v, y) in q.iter_mut().zip(&entry.y) {
            *v -= *a * y;
        }
    }
    let mut r = solve_cholesky(l, &q);
    for (entry, a) in history.iter().zip(alpha) {
        let beta = entry.rho * dot(&entry.y, &r);
        for (v, s) in r.iter_mut().zip(&entry.s) {
            *v += (a - beta) * s;
        }
    }
    r.iter_mut().for_each(|v| *v = -*v);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_coupon() -> CompressionCoupon {
        CompressionCoupon::new(CouponSpec {
            relaxed_length_m: 0.1,
            width_m: 0.02,
            worn_span_m: 0.102,
            membrane_n_per_m: DVec3::new(44.0, 67.0, 22.0),
            bending_nm: DVec3::new(1e-5, 4e-5, 8e-6),
            areal_density_kg_m2: 0.05,
            refinement: 1,
        })
        .unwrap()
    }

    #[test]
    fn rejected_graph_and_actual_iteration_exhaustion() {
        let mut coupon = test_coupon();
        let accepted = coupon.solve(0.101).unwrap().clone();
        let mut trial = coupon.flat(0.098);
        trial[3] = -0.001;
        assert_eq!(coupon.safe_graph(0.098, &trial), Err(CouponError::NotGraph));
        trial[3] = 0.0;
        trial[2] = trial[0];
        assert_eq!(coupon.safe_graph(0.098, &trial), Err(CouponError::NotGraph));
        assert_eq!(
            coupon.solve_bounded(0.098, 0),
            Err(CouponError::NonConverged)
        );
        assert_eq!(coupon.accepted(), Some(&accepted));
    }

    #[test]
    fn reduced_gradient_matches_directional_energy_difference() {
        let coupon = test_coupon();
        let span = 0.098;
        let mut q = coupon.flat(span);
        let direction: Vec<_> = (0..q.len()).map(|i| ((i as f64) * 0.7).cos()).collect();
        for (i, p) in q.chunks_exact_mut(2).enumerate() {
            p[1] = 0.003 * (1.0 - ((2 * (i + 1)) as f64 / coupon.nx as f64 - 1.0).powi(2));
        }
        let (_, g, _) = coupon.evaluate(span, &q).unwrap();
        let h = 1e-8;
        let at = |step| {
            let t: Vec<_> = q
                .iter()
                .zip(&direction)
                .map(|(x, d)| x + step * d)
                .collect();
            coupon
                .shell
                .energy(&coupon.positions(span, &t))
                .unwrap()
                .total_j()
        };
        let analytic = dot(&direction, &g);
        let fd = (at(h) - at(-h)) / (2.0 * h);
        assert!(
            (fd - analytic).abs() <= 1e-4 * fd.abs().max(analytic.abs()),
            "{fd} vs {analytic}"
        );
    }
}
