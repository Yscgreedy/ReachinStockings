//! Conditional mixture over covered rays, using the #62 single-filament model.
use super::{Budget, Filament, Response};

/// Each mode is [signed tilt in radians, relative mass, R escape, T escape].
/// axis_rad is the common yarn axis in the coupon plane.
pub fn sample(
    material: Filament,
    modes: &[[f32; 4]],
    view: [f32; 3],
    light: [f32; 3],
) -> Result<Response, &'static str> {
    let base = material.axis_rad.ok_or("missing yarn axis")?;
    let total: f32 = modes.iter().map(|m| m[1]).sum();
    if !total.is_finite() || (total - 1.).abs() > 1e-4 || material.ior > 10. {
        return Err("invalid bundle mass or IOR");
    }
    material.sample(view, light)?;
    let mut result = Budget {
        hole: 1. - material.coverage,
        yarn: 0.,
        reflected: 0.,
        residual: 0.,
    };
    let mut directional = 0.;
    for &[angle, mass, r, t] in modes {
        if ![mass, r, t].into_iter().all(|v| (0.0..=1.).contains(&v)) || !angle.is_finite() {
            return Err("invalid direction group");
        }
        let axis = base + angle;
        let (y, x) = axis.sin_cos();
        // Bounded path along the cylinder, see docs/BUNDLE_SCATTERING.md.
        let probe = |ray: [f32; 3]| {
            let path = (1. - (x * ray[0] + y * ray[1]).powi(2))
                .max(0.0625)
                .sqrt()
                .recip();
            Filament {
                axis_rad: Some(axis),
                beer_normal: material.beer_normal.powf(path),
                ..material
            }
        };
        let v = probe(view).sample(view, light)?.view;
        let d = probe(light)
            .sample(view, light)?
            .directional
            .ok_or("missing direction")?;
        let w = mass / total;
        result.yarn += w * t * v.yarn;
        result.reflected += w * r * v.reflected;
        directional += w * r * d;
    }
    result.residual = (material.coverage - result.yarn - result.reflected).max(0.);
    Ok(Response {
        view: result,
        directional: Some(directional),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limiting_cases() {
        let f = Filament::from_v1([121, 66, 0], 1.54, 0.35, 0.048, Some(0.)).unwrap();
        let n = [0., 0., 1.];
        let single = [[0., 1., 1., 1.]];
        let a = sample(f, &single, n, n).unwrap();
        assert_eq!(a.directional, f.sample(n, n).unwrap().directional);
        let b = sample(f, &[[0., 0.5, 1., 1.]; 2], n, n).unwrap();
        assert_eq!(a.directional, b.directional);
        assert_eq!(a.view.yarn, b.view.yarn);
        let blocked = sample(f, &[[0., 1., 0., 0.]], n, n).unwrap();
        assert_eq!(blocked.view.residual, f.coverage);
        assert_eq!(blocked.directional, Some(0.));
        let hole = sample(Filament { coverage: 0., ..f }, &single, n, n).unwrap();
        assert_eq!(hole.view.hole, 1.);
        assert_eq!(hole.directional, Some(0.));
        assert!(sample(f, &[], n, n).is_err());
        assert!(sample(f, &[[0., 1., f32::NAN, 1.]], n, n).is_err());
        let g = sample(f, &single, [1., 0., 0.], n).unwrap();
        assert!(g.view.residual.is_finite());
    }
}
