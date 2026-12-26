//! RGB layer decomposition of the #146 reference, before host appearance compositing.
use super::{Filament, bundle};
use reachin_core::{Recipe, covered::Bundle, industrial::Covering};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Contribution {
    pub through: [f32; 3],
    pub reflected: [f32; 3],
    pub residual: [f32; 3],
    pub directional: [f32; 3],
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Response {
    pub hole: f32,
    pub layers: [Contribution; 3],
    pub covered: Contribution,
}

impl Response {
    pub fn transmission(&self) -> [f32; 3] {
        self.covered.through.map(|x| x + self.hole)
    }
}

/// Average diameter of one filament per component in stretched mm.
/// None requests the legacy path (plain yarn or missing process geometry).
pub fn chords(recipe: &Recipe, stretch: f64) -> Option<[f32; 3]> {
    if !(0.75..=2.75).contains(&stretch) || recipe.industrial.covering == Covering::Plain {
        return None;
    }
    let b = Bundle::from_spec(&recipe.industrial)?;
    let mut out = [0.; 3];
    out[0] = (2. * b.core_radius / stretch.sqrt()) as f32;
    for (i, l) in b.layers.iter().enumerate() {
        out[i + 1] = (2.
            * l.fibers
                .iter()
                .map(|&f| l.radius_at(f, stretch))
                .sum::<f64>()
            / l.fibers.len() as f64) as f32;
    }
    Some(out)
}

/// Each tuple gives the component ID and a #146 [tilt, mass, R escape, T escape].
/// Missing metadata inherits the shared probe. Coverage is never a layer input.
pub fn sample(
    recipe: &Recipe,
    shared: Filament,
    stretch: f64,
    modes: &[(usize, [f32; 4])],
    view: [f32; 3],
    light: [f32; 3],
) -> Result<Response, String> {
    recipe.validate_industrial()?;
    let chord = chords(recipe, stretch).ok_or("no component chord, use shared optics")?;
    let mass = modes.iter().map(|m| m.1[1]).sum::<f32>();
    if !mass.is_finite() || (mass - 1.).abs() > 1e-4 {
        return Err("invalid total mass".into());
    }
    shared.sample(view, light)?;
    let mut out = Response {
        hole: 1. - shared.coverage,
        ..Default::default()
    };
    for &(i, [angle, w, r, t]) in modes {
        if i >= recipe.industrial.components.len() || !(0.0..=1.).contains(&w) {
            return Err("invalid layer or weight".into());
        }
        let e = recipe.layer_optics.iter().find(|e| e.component == i);
        for k in 0..3 {
            let beer = e
                .and_then(|x| x.absorption_per_mm)
                .map_or(shared.beer_normal, |a| (-a[k] * chord[i]).exp());
            let f = Filament {
                ior: e.and_then(|x| x.ior).unwrap_or(shared.ior),
                roughness: e.and_then(|x| x.roughness).unwrap_or(shared.roughness),
                beer_normal: beer * e.and_then(|x| x.color_linear).map_or(1., |rgb| rgb[k]),
                ..shared
            };
            let q = bundle::sample(f, &[[angle, 1., r, t]], view, light)?;
            for c in [&mut out.layers[i], &mut out.covered] {
                c.through[k] += w / mass * q.view.yarn;
                c.reflected[k] += w / mass * q.view.reflected;
                c.residual[k] += w / mass * q.view.residual;
                c.directional[k] += w / mass * q.directional.ok_or("missing axis")?;
            }
        }
    }
    Ok(out)
}
