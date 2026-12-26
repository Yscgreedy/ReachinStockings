//! Build nominal support-conditioned groups for the optional Studio preview and CPU audit.
use glam::DVec3;
use reachin_core::{
    covered::{Bundle, directions::Directions},
    industrial::IndustrialSpec,
};
use reachin_geometry::yarn::visibility::{Layer, Record, Reference};
pub use reachin_textile::optics::bundle::ComponentMode;
use reachin_textile::optics::bundle::{MAX_MODES, Mode, validate, validate_components};

pub mod footprint;

pub type Groups = [Mode; 3];

#[derive(Clone, Copy, Default, Debug)]
struct Support {
    nominal_mass: f64,
    view_mass: f64,
    // Incident R, view R, incident T proxy, view T proxy; both roles cached.
    coeff: [f64; 4],
}

const PROB_EPS: f64 = 1e-8;

fn probability(x: f64) -> Option<f64> {
    (-PROB_EPS..=1. + PROB_EPS)
        .contains(&x)
        .then(|| x.clamp(0., 1.))
}

fn support(prior: [f64; 3], layers: &[Layer; 3]) -> Option<[Support; 3]> {
    if !prior.iter().all(|w| (0.0..=1.).contains(w))
        || (prior.iter().sum::<f64>() - 1.).abs() > PROB_EPS
    {
        return None;
    }
    let mut rays = [[0.; 5]; 3];
    for (i, l) in layers.iter().enumerate() {
        let incoming = probability(l.incoming)?;
        let outgoing = probability(l.outgoing)?;
        let joint = probability(l.joint)?;
        let front_in = 1. - probability(l.back_in)?;
        let front_out = 1. - probability(l.back_out)?;
        if incoming > front_in + PROB_EPS
            || outgoing > front_out + PROB_EPS
            || joint > incoming.min(outgoing) + PROB_EPS
        {
            return None;
        }
        let incoming = incoming.min(front_in);
        let outgoing = outgoing.min(front_out);
        rays[i] = [
            incoming,
            outgoing,
            joint.min(incoming.min(outgoing)),
            front_in,
            front_out,
        ];
    }
    let sl: f64 = (0..3).map(|i| prior[i] * rays[i][0]).sum();
    let sv: f64 = (0..3).map(|i| prior[i] * rays[i][1]).sum();
    let condition = |numerator: f64, denom: f64| {
        if denom > 0. {
            (numerator / denom).min(1.)
        } else {
            0.
        }
    };
    Some(std::array::from_fn(|i| {
        let w = prior[i];
        let [incoming, outgoing, joint, front_in, front_out] = rays[i];
        let il = condition(w * incoming, sl);
        let iv = condition(w * outgoing, sv);
        Support {
            nominal_mass: w,
            view_mass: iv,
            coeff: [
                condition(w * joint, sl),
                condition(w * joint, sv),
                il * condition(incoming, front_in),
                iv * condition(outgoing, front_out),
            ],
        }
    }))
}

struct Decomposition {
    atoms: Vec<ComponentMode>,
    groups: Groups,
    support: [Support; 3],
}

fn mode(s: Support, angle: f64, fraction: f64) -> Mode {
    Mode {
        angle: angle as f32,
        incident_r: (s.coeff[0] * fraction) as f32,
        view_r: (s.coeff[1] * fraction) as f32,
        view_t: (s.coeff[3] * fraction) as f32,
    }
}

fn decompose(bundle: &Bundle, record: &Record) -> Option<Decomposition> {
    let count = bundle
        .layers
        .iter()
        .try_fold(1_usize, |n, l| n.checked_add(l.fibers.len()))?;
    if count > MAX_MODES {
        return None;
    }
    let dirs = Directions::new(bundle)?;
    // A fixed nominal input-denier prior; the core is drafted once. Not
    // observed.first, and not an estimated projected area/actual feed mass.
    let core = bundle.core_d / bundle.draft;
    if !core.is_finite() || core <= 0. || !bundle.draft.is_finite() || bundle.draft <= 0. {
        return None;
    }
    let mut prior = [core, 0., 0.];
    for (i, l) in bundle.layers.iter().enumerate() {
        prior[i + 1] = l.cover_d;
    }
    let total = prior.iter().sum::<f64>();
    if !total.is_finite() || total <= 0. {
        return None;
    }
    let prior = prior.map(|w| w / total);
    let support = support(prior, &record.layers)?;
    let samples: Vec<_> = dirs.at(record.stretch, record.phase_mm)?.collect();
    let mut sums = [0.; 3];
    let mut angles = [0.; 3];
    for s in &samples {
        sums[s.layer] += s.weight;
        angles[s.layer] += s.tilt * s.weight;
    }
    for i in 1..3 {
        if !record.layers[i].cover_weight.is_finite()
            || (sums[i] - record.layers[i].cover_weight).abs() > PROB_EPS
            || (prior[i] > 0. && sums[i] <= 0.)
        {
            return None;
        }
        if sums[i] > 0. {
            angles[i] /= sums[i];
        }
    }
    let groups = std::array::from_fn(|i| mode(support[i], angles[i], 1.));
    let component = |i: usize, angle: f64, fraction: f64| ComponentMode {
        component: i,
        mode: mode(support[i], angle, fraction),
        nominal_mass: support[i].nominal_mass * fraction,
        view_mass: support[i].view_mass * fraction,
    };
    let mut atoms = vec![component(0, 0., 1.)];
    for s in samples {
        atoms.push(component(s.layer, s.tilt, s.weight / sums[s.layer]));
    }
    validate(&groups).ok()?;
    validate_components(&atoms).ok()?;
    Some(Decomposition {
        atoms,
        groups,
        support,
    })
}

/// Full per-filament coefficients and a three-layer compression for the same
/// geometry. The record must come from this bundle.
pub fn modes(bundle: &Bundle, record: &Record) -> Option<(Vec<Mode>, Groups)> {
    let d = decompose(bundle, record)?;
    Some((d.atoms.into_iter().map(|a| a.mode).collect(), d.groups))
}

/// Full CPU attribution with distinct nominal and supported view allocations.
/// If the total view support is zero, every view_mass is zero; unassigned
/// covered residual must be reported separately rather than inventing support.
pub fn component_modes(bundle: &Bundle, record: &Record) -> Option<Vec<ComponentMode>> {
    Some(decompose(bundle, record)?.atoms)
}

/// Three normal rows [angle, LR, VR, VT], then four anchors per layer in
/// order along30, along60, across30, across60. Each anchor is [LR, VR, LT, VT]
/// with incoming direction on the positive local axis and outgoing opposite.
pub const PREVIEW_ROWS: usize = 15;
pub type Preview = [[f32; 4]; PREVIEW_ROWS];

pub fn preview(spec: &IndustrialSpec) -> Option<Preview> {
    let b = Bundle::from_spec(spec)?;
    let geometry = Reference::new(&b, None, 1., 0.)?;
    let mut table = Preview::default();
    let normal = geometry.query(DVec3::Z, DVec3::Z, 512)?;
    let groups = decompose(&b, &normal)?.groups;
    for (i, m) in groups.into_iter().enumerate() {
        table[i] = m.packed();
    }
    for (k, d) in [DVec3::X, DVec3::Y].into_iter().enumerate() {
        for (j, angle) in [30_f64, 60.].into_iter().enumerate() {
            let (x, z) = angle.to_radians().sin_cos();
            let r = geometry.query(d * x + DVec3::Z * z, -d * x + DVec3::Z * z, 512)?;
            let d = decompose(&b, &r)?;
            for (i, s) in d.support.iter().enumerate() {
                table[3 + 4 * i + 2 * k + j] = s.coeff.map(|v| v as f32);
            }
        }
    }
    Some(table)
}

/// Local X is the unoriented yarn director. Average the two directed lifts
/// of each visibility anchor before convex interpolation. A material
/// director reversal must not exchange optical roles or introduce a seam.
pub fn lookup(table: &Preview, view: [f32; 3], light: [f32; 3]) -> Groups {
    let x = (light[0] - view[0]) * 0.5;
    let y = (light[1] - view[1]) * 0.5;
    let h = x.hypot(y);
    let t = if h > 0. {
        (y / h).powi(2).clamp(0., 1.)
    } else {
        0.
    };
    let unoriented = |[lr, vr, lt, vt]: [f32; 4]| {
        let r = (lr + vr) * 0.5;
        [r, r, (lt + vt) * 0.5]
    };
    let mix = |a: [f32; 3], b: [f32; 3], t| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    std::array::from_fn(|i| {
        let [angle, lr, vr, vt] = table[i];
        let r = (lr + vr) * 0.5;
        let base = [r, r, vt];
        if h == 0. {
            return Mode::from_packed([angle, base[0], base[1], base[2]]);
        }
        let row = |j| {
            mix(
                unoriented(table[3 + 4 * i + j]),
                unoriented(table[3 + 4 * i + 2 + j]),
                t,
            )
        };
        let mid = row(0);
        let [lr, vr, vt] = if h < 0.5 {
            mix(base, mid, 2. * h)
        } else {
            mix(mid, row(1), ((h - 0.5) / 0.3660254).min(1.))
        };
        Mode::from_packed([angle, lr, vr, vt])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layer(incoming: f64, outgoing: f64, joint: f64, front_in: f64, front_out: f64) -> Layer {
        Layer {
            incoming,
            outgoing,
            joint,
            back_in: 1. - front_in,
            back_out: 1. - front_out,
            ..Default::default()
        }
    }

    #[test]
    fn vanishing_support_continuity() {
        use reachin_textile::optics::{Filament, bundle::sample};
        let prior = [0., 0.4, 0.6];
        let f = Filament::from_v1([121, 66, 0], 1.54, 0.35, 0.048, Some(0.)).unwrap();
        let n = [0., 0., 1.];
        let mut previous = 1.;
        let mut near = 0.;
        for eps in [0.5_f64, 0.01, 1e-5, 1e-8, 0.] {
            let s = support(
                prior,
                &[
                    Layer::default(),
                    layer(0.5, 0.5, 0.5, 1., 1.),
                    layer(eps, eps, eps, 1., 1.),
                ],
            )
            .unwrap();
            let expected = 0.6 * eps / (0.2 + 0.6 * eps);
            assert!((s[2].coeff[0] - expected).abs() < 1e-14);
            assert_eq!(s[2].coeff[0], s[2].coeff[1]);
            assert!(s[2].coeff[0] < previous);
            previous = s[2].coeff[0];
            let m = [mode(s[1], -0.3, 1.), mode(s[2], 0.5, 1.)];
            let d = sample(f, &m, n, n).unwrap().directional.unwrap();
            if eps == 1e-8 {
                near = d;
            }
            if eps == 0. {
                assert!((d - near).abs() < 1e-7);
            }
        }
        assert_eq!(previous, 0.);
    }

    #[test]
    fn zero_and_exchange_support() {
        let prior = [0.2, 0.3, 0.5];
        let a = [
            layer(0.3, 0.5, 0.2, 0.7, 0.8),
            layer(0.4, 0.1, 0.08, 0.5, 0.2),
            layer(0.1, 0.2, 0.05, 1., 0.5),
        ];
        let b = a.map(|l| {
            layer(
                l.outgoing,
                l.incoming,
                l.joint,
                1. - l.back_out,
                1. - l.back_in,
            )
        });
        let s = support(prior, &a).unwrap();
        let swapped = support(prior, &b).unwrap();
        for i in 0..3 {
            let [lr, vr, lt, vt] = s[i].coeff;
            for (expected, actual) in [vr, lr, vt, lt].into_iter().zip(swapped[i].coeff) {
                assert!((expected - actual).abs() < 1e-14);
            }
            assert_eq!(s[i].nominal_mass, prior[i]);
            assert!(vr.max(vt) <= s[i].view_mass + 1e-14);
        }
        assert!((s.iter().map(|s| s.view_mass).sum::<f64>() - 1.).abs() < 1e-14);
        for (li, vo) in [(0., 0.5), (0.5, 0.), (0., 0.)] {
            let s = support(prior, &[layer(li, vo, 0., 1., 1.); 3]).unwrap();
            assert!(s.iter().all(|s| s.coeff[0] == 0. && s.coeff[1] == 0.));
            if vo == 0. {
                assert!(s.iter().all(|s| s.view_mass == 0. && s.coeff[3] == 0.));
            } else {
                assert!(s.iter().all(|s| s.view_mass > 0. && s.coeff[3] > 0.));
            }
        }
        assert!(support(prior, &[layer(0.1, 0.2, 0.3, 1., 1.); 3]).is_none());
        assert!(support(prior, &[layer(f64::NAN, 0.2, 0., 1., 1.); 3]).is_none());
    }

    #[test]
    fn preview_role_exchange_and_shared_view_bound() {
        use reachin_textile::optics::bundle::validate;
        let prior = [0.2, 0.3, 0.5];
        let normal = support(prior, &[layer(0.5, 0.5, 0.5, 0.8, 0.8); 3]).unwrap();
        let mut table = Preview::default();
        for i in 0..3 {
            table[i] = mode(normal[i], (i as f64 - 1.) * 0.3, 1.).packed();
        }
        for j in 0..4 {
            let e = 0.04 + 0.1 * j as f64;
            let a = support(
                prior,
                &[
                    layer(0.2, 0.5, 0.1, 0.8, 0.7),
                    layer(0.5, e, e.min(0.2), 0.8, 0.8),
                    layer(e, 0.5, e.min(0.2), 0.8, 0.7),
                ],
            )
            .unwrap();
            for i in 0..3 {
                table[3 + 4 * i + j] = a[i].coeff.map(|v| v as f32);
            }
        }
        for [x, y] in [
            [0., 0.],
            [0.25, 0.],
            [0., 0.25],
            [0.35, 0.4],
            [-0.7, 0.2],
            [0.1, -0.8],
            [-0.4, -0.5],
        ] {
            let z = (1_f32 - x * x - y * y).max(0.).sqrt();
            let v = [-x, -y, z];
            let l = [x, y, z];
            let a = lookup(&table, v, l);
            let b = lookup(&table, l, v);
            validate(&a).unwrap();
            validate(&b).unwrap();
            for (a, b) in a.iter().zip(b) {
                assert!((a.incident_r - b.view_r).abs() < 1e-6);
                assert!((a.view_r - b.incident_r).abs() < 1e-6);
            }
        }
        // A deliberately asymmetric directed anchor must not create a
        // discontinuity when the same measured double-angle director lifts
        // to opposite axes at atan2's branch. Use unequal world rays.
        let v = [0.3, -0.2, (1_f32 - 0.13).sqrt()];
        let l = [-0.5, 0.4, (1_f32 - 0.41).sqrt()];
        let local = |ray: [f32; 3], [x, y]: [f32; 2]| {
            [ray[0] * x + ray[1] * y, -ray[0] * y + ray[1] * x, ray[2]]
        };
        let at = |axis| lookup(&table, local(v, axis), local(l, axis));
        assert_eq!(at([1., 0.]), at([-1., 0.]));
        let lift = |y: f32| {
            let (s, c) = (0.5 * y.atan2(-1.)).sin_cos();
            [c, s]
        };
        for (a, b) in at(lift(1e-6)).into_iter().zip(at(lift(-1e-6))) {
            for (a, b) in a.packed().into_iter().zip(b.packed()) {
                assert!((a - b).abs() < 2e-6);
            }
        }
        let blocked = lookup(&Preview::default(), [0., 0., 1.], [0., 0., 1.]);
        assert_eq!(blocked, [Mode::default(); 3]);
        validate(&blocked).unwrap();
        assert_eq!(std::mem::size_of::<Preview>(), 240);
    }
}
