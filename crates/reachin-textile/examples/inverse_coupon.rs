//! Synthetic #185 recovery on the optical_reference coupon. See docs/inverse-coupon.md.
#[path = "inverse_coupon/measurements.rs"]
mod measurements;

use reachin_core::{OpenPbrSurface, Recipe, strain::Strain};
use reachin_textile::{
    baker::bake_with_field,
    optics::{Filament, opacity_v1},
};
use std::{error::Error, fs, path::Path};

const FIXTURES: [(&str, &str); 2] = [
    (
        "mist",
        include_str!("../../../validation/asset-v1/mist-tangent97.rsk.json"),
    ),
    (
        "charcoal",
        include_str!("../../../validation/asset-v1/charcoal-tangent97.rsk.json"),
    ),
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Probe {
    normal_t: f32,
    peak: f32,
    shoulder: f32,
    grazing_t: f32,
    relit: f32,
}

fn ray(degrees: f32) -> [f32; 3] {
    let (x, z) = degrees.to_radians().sin_cos();
    [x, 0., z]
}

fn observe(recipe: &Recipe) -> Probe {
    let pbr = OpenPbrSurface::from_recipe(recipe);
    let strain = Strain {
        hoop: 1.5,
        axial: 1.25,
        shear: 0.,
        area: 1.875,
    };
    let (maps, optics) = bake_with_field(recipe, |_| 1., |_, row| row.fill(strain), true).unwrap();
    let optics = optics.expect("coupon requires Optics V1");
    assert_eq!((optics.width, optics.height), (512, 512));
    let i = 405 * 512 + 223;
    let rgb: [u8; 3] = optics.pixels_rgb[3 * i..3 * i + 3].try_into().unwrap();
    assert!(
        rgb[0] > rgb[1] && rgb[2] == 0,
        "expected dynamic absorbing yarn"
    );
    let linear = rgb.map(|x| f32::from(x) / 255.);
    let alpha = f32::from(maps.base_color.pixels[4 * i + 3]) / 255.;
    let roughness = f32::from(maps.orm.pixels[4 * i + 1]) / 255.;
    let t = |mu| 1. - opacity_v1(Some(linear), alpha, mu, pbr.stocking_ext.fresnel_beta);
    assert!((t(1.) + alpha - 1.).abs() <= 1. / 255. + 1e-6);
    let filament = Filament::from_v1(rgb, pbr.specular_ior, roughness, 0.048, Some(0.)).unwrap();
    let response = |view, light| {
        filament
            .sample(ray(view), ray(light))
            .unwrap()
            .directional
            .unwrap()
    };
    Probe {
        normal_t: t(1.),
        peak: response(-30., 30.),
        shoulder: response(-20., 30.),
        grazing_t: t(ray(75.)[2]),
        relit: response(-55., 50.),
    }
}

struct Candidate {
    recipe: Recipe,
    probe: Probe,
}

fn grid(base: &Recipe) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for denier in [35., 55., 82.] {
        for roughness in [Some(0.2), None, Some(0.75)] {
            let mut recipe = base.clone();
            recipe.textile.denier = denier;
            recipe.textile.specular_roughness_override = roughness;
            let probe = observe(&recipe);
            candidates.push(Candidate { recipe, probe });
        }
    }
    candidates
}

#[derive(Clone, Copy)]
enum Fit {
    Transmission,
    Joint,
}

impl Fit {
    fn rank(self, target: Probe, candidates: &[Candidate]) -> Vec<(usize, f32)> {
        let mut scores: Vec<_> = candidates
            .iter()
            .enumerate()
            .map(|(id, c)| {
                let p = c.probe;
                let dt = (p.normal_t - target.normal_t).abs();
                let score = match self {
                    Self::Transmission => dt,
                    Self::Joint => {
                        dt + ((p.peak - target.peak).abs() + (p.shoulder - target.shoulder).abs())
                            / 2.
                    }
                };
                (id, score)
            })
            .collect();
        // Stable grid order for display only. Never break ties using held-out observations.
        scores.sort_by(|a, b| a.1.total_cmp(&b.1));
        scores
    }
}

fn reference(json: &str) -> Recipe {
    let mut recipe = Recipe::from_json(json).unwrap();
    recipe.export.macro_resolution = 512;
    recipe
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let dir = match args.as_slice() {
        [flag, input, output] if flag == "--fit" => {
            return measurements::run(Path::new(input), Path::new(output));
        }
        [dir] if dir != "--fit" => Path::new(dir),
        _ => {
            return Err(
                "usage: inverse_coupon [--fit MEASUREMENTS.csv] NEW_OUTPUT_DIRECTORY".into(),
            );
        }
    };
    fs::create_dir(dir)?;
    let mut report = String::from(
        "sample,fit,rank,exact_matches,recipe,denier,roughness_override,loss,delta_normal_t,delta_peak,delta_shoulder,delta_holdout_t,delta_holdout_relit\n",
    );
    let mut observations = String::from("recipe,normal_t,peak,shoulder,holdout_t,holdout_relit\n");
    for (name, json) in FIXTURES {
        let base = reference(json);
        let target = observe(&base);
        let candidates = grid(&base);
        let mut save = |file: String, recipe: &Recipe, p: Probe| -> Result<(), Box<dyn Error>> {
            fs::write(dir.join(&file), recipe.to_json_pretty()?)?;
            observations.push_str(&format!(
                "{file},{},{},{},{},{}\n",
                p.normal_t, p.peak, p.shoulder, p.grazing_t, p.relit
            ));
            Ok(())
        };
        save(format!("{name}-reference.rsk.json"), &base, target)?;
        for (id, c) in candidates.iter().enumerate() {
            save(format!("{name}-{id}.rsk.json"), &c.recipe, c.probe)?;
        }
        for (label, fit) in [
            ("joint", Fit::Joint),
            ("transmission_only", Fit::Transmission),
        ] {
            let ranked = fit.rank(target, &candidates);
            let exact = ranked.iter().filter(|(_, loss)| *loss == 0.).count();
            println!("{name} {label}: exact grid matches = {exact}");
            for (index, (id, loss)) in ranked.into_iter().enumerate() {
                let c = &candidates[id];
                let tex = &c.recipe.textile;
                let roughness = tex
                    .specular_roughness_override
                    .map_or_else(|| "auto".to_string(), |r| r.to_string());
                let p = c.probe;
                report.push_str(&format!(
                    "{name},{label},{},{exact},{name}-{id}.rsk.json,{},{roughness},{loss},{},{},{},{},{}\n",
                    index + 1, tex.denier,
                    p.normal_t - target.normal_t,
                    p.peak - target.peak,
                    p.shoulder - target.shoulder,
                    p.grazing_t - target.grazing_t,
                    p.relit - target.relit,
                ));
            }
        }
    }
    fs::write(dir.join("observations.csv"), observations)?;
    fs::write(dir.join("ranking.csv"), report)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_both_references_but_transmission_cannot_resolve_roughness() {
        for (_, json) in FIXTURES {
            let base = reference(json);
            let target = observe(&base);
            let candidates = grid(&base);
            let joint = Fit::Joint.rank(target, &candidates);
            assert_eq!(joint[0].1, 0.);
            assert!(joint[1].1 > 0.);
            let winner = &candidates[joint[0].0];
            assert_eq!(winner.recipe, base);
            assert_eq!(winner.probe, target);
            let saved = winner.recipe.to_json_pretty().unwrap();
            assert_eq!(observe(&Recipe::from_json(&saved).unwrap()), target);
            let mut off_grid = base.clone();
            off_grid.textile.denier = 65.;
            assert!(Fit::Joint.rank(observe(&off_grid), &candidates)[0].1 > 0.);
            let changed = Probe {
                grazing_t: 0.,
                relit: 1.,
                ..target
            };
            assert_eq!(joint, Fit::Joint.rank(changed, &candidates));
            let weak = Fit::Transmission.rank(target, &candidates);
            let ties: Vec<_> = weak
                .iter()
                .filter(|(_, loss)| *loss == 0.)
                .map(|(i, _)| &candidates[*i])
                .collect();
            assert_eq!(ties.len(), 3);
            assert!(
                ties.iter()
                    .all(|c| c.recipe.textile.denier == base.textile.denier)
            );
            assert!(ties[0].probe.relit != target.relit && ties[2].probe.relit != target.relit);
        }
    }
}
