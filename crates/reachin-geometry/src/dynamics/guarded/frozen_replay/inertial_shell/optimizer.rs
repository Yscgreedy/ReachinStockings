//! Dense, bounded reference preconditioner and safeguarded f64 L-BFGS.
//! Numerical trial iterates are not physical substeps.
use super::InertialError;

const FD_H_M: f64 = 1e-7;
const HISTORY: usize = 12;
const ARMIJO: f64 = 1e-4;
const MAX_LINE_TRIALS: usize = 36;
const MAX_RESIDUAL_N: f64 = 1e-7;

pub(super) struct Objective {
    pub value_j: f64,
    pub gradient_n: Vec<f64>,
}

pub(super) struct Solution {
    pub coordinates: Vec<f64>,
    pub objective: Objective,
    pub iterations: usize,
    pub line_trials: usize,
    pub initial_residual_n: f64,
    pub tolerance_n: f64,
    pub preconditioner_ridge_n_m: f64,
}

pub(super) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(super) fn max_force(g: &[f64]) -> f64 {
    g.chunks_exact(3)
        .map(|v| dot(v, v).sqrt())
        .fold(0., f64::max)
}

/// Finite-difference analytic elastic gradients at the worn reference only;
/// this Hessian is an optimizer preconditioner, not a substituted energy.
pub(super) fn elastic_hessian(
    q: &[f64],
    gradient: impl Fn(&[f64]) -> Result<Vec<f64>, InertialError>,
) -> Result<Vec<Vec<f64>>, InertialError> {
    let n = q.len();
    let mut matrix = vec![vec![0.; n]; n];
    let mut trial = q.to_vec();
    for j in 0..n {
        trial[j] = q[j] + FD_H_M;
        let a = gradient(&trial)?;
        trial[j] = q[j] - FD_H_M;
        let b = gradient(&trial)?;
        trial[j] = q[j];
        if a.len() != n || b.len() != n {
            return Err(InertialError::Invalid("preconditioner gradient size"));
        }
        for i in 0..n {
            matrix[i][j] = (a[i] - b[i]) / (2. * FD_H_M);
        }
    }
    for i in 0..n {
        for j in 0..i {
            let x = 0.5 * (matrix[i][j] + matrix[j][i]);
            matrix[i][j] = x;
            matrix[j][i] = x;
        }
    }
    if matrix.iter().flatten().any(|x| !x.is_finite()) {
        return Err(InertialError::Invalid("nonfinite elastic preconditioner"));
    }
    Ok(matrix)
}

fn cholesky(matrix: &[Vec<f64>], inertia: &[f64], ridge: f64) -> Option<Vec<Vec<f64>>> {
    let n = inertia.len();
    let scale = (0..n)
        .map(|i| (matrix[i][i] + inertia[i] + ridge).abs())
        .fold(0., f64::max);
    let mut l = vec![vec![0.; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let x = matrix[i][j] + if i == j { inertia[i] + ridge } else { 0. };
            let pivot = x - dot(&l[i][..j], &l[j][..j]);
            if i == j {
                if !pivot.is_finite() || pivot <= 64. * f64::EPSILON * scale {
                    return None;
                }
                l[i][j] = pivot.sqrt();
            } else {
                l[i][j] = pivot / l[j][j];
            }
        }
    }
    Some(l)
}

fn preconditioner(
    matrix: &[Vec<f64>],
    inertia: &[f64],
) -> Result<(Vec<Vec<f64>>, f64), InertialError> {
    let scale = (0..inertia.len())
        .map(|i| (matrix[i][i] + inertia[i]).abs())
        .fold(0., f64::max);
    let mut ridge = 0.;
    for _ in 0..9 {
        if let Some(l) = cholesky(matrix, inertia, ridge) {
            return Ok((l, ridge));
        }
        ridge = if ridge == 0. {
            scale * 1e-10
        } else {
            ridge * 10.
        };
    }
    Err(InertialError::NonConverged("preconditioner factorization"))
}

fn solve_cholesky(l: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let n = b.len();
    let mut y = vec![0.; n];
    for i in 0..n {
        y[i] = (b[i] - dot(&l[i][..i], &y[..i])) / l[i][i];
    }
    for i in (0..n).rev() {
        let upper: f64 = (i + 1..n).map(|j| l[j][i] * y[j]).sum();
        y[i] = (y[i] - upper) / l[i][i];
    }
    y
}

struct Secant {
    s: Vec<f64>,
    y: Vec<f64>,
    rho: f64,
}
fn direction(g: &[f64], l: &[Vec<f64>], history: &[Secant]) -> Vec<f64> {
    let mut q = g.to_vec();
    let mut alphas = vec![0.; history.len()];
    for (h, a) in history.iter().zip(&mut alphas).rev() {
        *a = h.rho * dot(&h.s, &q);
        for (q, y) in q.iter_mut().zip(&h.y) {
            *q -= *a * y;
        }
    }
    let mut r = solve_cholesky(l, &q);
    for (h, a) in history.iter().zip(alphas) {
        let b = h.rho * dot(&h.y, &r);
        for (r, s) in r.iter_mut().zip(&h.s) {
            *r += (a - b) * s;
        }
    }
    r.iter_mut().for_each(|x| *x = -*x);
    r
}

pub(super) fn minimize(
    q: Vec<f64>,
    elastic_hessian: &[Vec<f64>],
    inertia: &[f64],
    max_iterations: usize,
    evaluate: impl Fn(&[f64]) -> Result<Objective, InertialError>,
) -> Result<Solution, InertialError> {
    minimize_guarded(
        q,
        elastic_hessian,
        inertia,
        max_iterations,
        evaluate,
        |_, _| Ok(()),
    )
}

/// An Armijo-eligible candidate is accepted only if its full path from the
/// previous feasible numerical iterate is independently admitted. Rejected
/// candidates shrink the same line search; they never update the iterate.
pub(super) fn minimize_guarded(
    mut q: Vec<f64>,
    elastic_hessian: &[Vec<f64>],
    inertia: &[f64],
    max_iterations: usize,
    evaluate: impl Fn(&[f64]) -> Result<Objective, InertialError>,
    mut accept_trial: impl FnMut(&[f64], &[f64]) -> Result<(), InertialError>,
) -> Result<Solution, InertialError> {
    let (l, ridge) = preconditioner(elastic_hessian, inertia)?;
    let mut current = evaluate(&q)?;
    let initial_residual = max_force(&current.gradient_n);
    if !initial_residual.is_finite() || initial_residual <= 1e-10 {
        return Err(InertialError::Invalid("no nontrivial initial force"));
    }
    let tolerance = (initial_residual * 1e-5).clamp(1e-9, MAX_RESIDUAL_N);
    let mut history = Vec::new();
    let mut line_trials = 0;
    for iteration in 0..=max_iterations {
        if max_force(&current.gradient_n) <= tolerance {
            return Ok(Solution {
                coordinates: q,
                objective: current,
                iterations: iteration,
                line_trials,
                initial_residual_n: initial_residual,
                tolerance_n: tolerance,
                preconditioner_ridge_n_m: ridge,
            });
        }
        if iteration == max_iterations {
            return Err(InertialError::NonConverged("residual tolerance"));
        }
        let mut accepted = None;
        for reset in 0..2 {
            if reset == 1 {
                history.clear();
            }
            let d = direction(&current.gradient_n, &l, &history);
            let slope = dot(&current.gradient_n, &d);
            if !slope.is_finite() || slope >= 0. {
                continue;
            }
            let mut alpha = 1.;
            for _ in 0..MAX_LINE_TRIALS {
                line_trials += 1;
                let t: Vec<_> = q.iter().zip(&d).map(|(x, d)| x + alpha * d).collect();
                if let Ok(next) = evaluate(&t) {
                    if next.value_j <= current.value_j + ARMIJO * alpha * slope
                        && t != q
                        && accept_trial(&q, &t).is_ok()
                    {
                        accepted = Some((t, next));
                        break;
                    }
                }
                alpha *= 0.5;
            }
            if accepted.is_some() {
                break;
            }
        }
        let (t, next) = accepted.ok_or(InertialError::NonConverged("Armijo descent"))?;
        let s: Vec<_> = t.iter().zip(&q).map(|(a, b)| a - b).collect();
        let y: Vec<_> = next
            .gradient_n
            .iter()
            .zip(&current.gradient_n)
            .map(|(a, b)| a - b)
            .collect();
        let sy = dot(&s, &y);
        if sy.is_finite() && sy > 1e-12 * dot(&s, &s).sqrt() * dot(&y, &y).sqrt() {
            if history.len() == HISTORY {
                history.remove(0);
            }
            history.push(Secant { s, y, rho: 1. / sy });
        }
        q = t;
        current = next;
    }
    Err(InertialError::NonConverged("iteration budget"))
}
