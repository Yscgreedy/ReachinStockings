//! Reproduce the GPU probe's XZ scan with material from a uniformly strained coupon.
use reachin_core::{
    OpenPbrSurface, Recipe,
    strain::{Reference, Strain},
};
use reachin_textile::{
    baker::bake_with_field,
    optics::{Filament, opacity_v1},
};

fn ray(deg: f32) -> [f32; 3] {
    let (x, z) = deg.to_radians().sin_cos();
    [x, 0.0, z]
}

// Interpolate the nearest half-height crossings around the sampled maximum.
// A zero signal or a clipped peak has no reportable full width.
fn peak(points: &[(f32, f32)]) -> Option<(f32, f32, f32)> {
    let (i, &(angle, height)) = points
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
    if height <= 0.0 {
        return None;
    }
    let half = height * 0.5;
    let crossing = |p: &[(f32, f32)]| {
        let [(x0, y0), (x1, y1)] = [p[0], p[1]];
        x0 + (half - y0) * (x1 - x0) / (y1 - y0)
    };
    let left = points[..=i].windows(2).rfind(|p| p[0].1 < half)?;
    let right = points[i..].windows(2).find(|p| p[1].1 < half)?;
    Some((angle, height, crossing(right) - crossing(left)))
}

fn main() {
    let full = std::env::args().any(|s| s == "--vectors");
    let recipe =
        Recipe::from_json(include_str!("../../../validation/asset-v1/black.rsk.json")).unwrap();
    assert!(Reference::from_recipe(&recipe).is_some());
    let pbr = OpenPbrSurface::from_recipe(&recipe);
    if full {
        println!("hoop,axial,axis,scan,angle_deg,v1_t,hole,yarn,reflected,residual,directional");
    } else {
        println!("hoop,axial,axis,scan,r,g,b,roughness,v1_t_normal,peak_deg,height,fwhm_deg");
    }
    for (hoop, axial) in [(1.0, 1.0), (1.5, 1.0), (1.0, 1.5), (1.5, 1.25)] {
        let strain = Strain {
            hoop,
            axial,
            shear: 0.0,
            area: hoop * axial,
        };
        let (maps, optics) =
            bake_with_field(&recipe, |_| 1.0, |_, row| row.fill(strain), true).unwrap();
        let optics = optics.unwrap();
        // #60 calf corner (1660) in the 512² glTF texture coordinate system.
        let pixel = 405 * optics.width as usize + 223;
        let rgb: [u8; 3] = optics.pixels_rgb[3 * pixel..3 * pixel + 3]
            .try_into()
            .unwrap();
        let linear = rgb.map(|v| f32::from(v) / 255.0);
        let alpha = f32::from(maps.base_color.pixels[4 * pixel + 3]) / 255.0;
        let roughness = f32::from(maps.orm.pixels[4 * pixel + 1]) / 255.0;
        let transmit =
            |mu| 1.0 - opacity_v1(Some(linear), alpha, mu, pbr.stocking_ext.fresnel_beta);
        let normal = transmit(1.0);
        assert!((normal + alpha - 1.0).abs() <= 1.0 / 255.0 + 1e-6);
        for (axis, rad) in [("T", 0.0), ("B", std::f32::consts::FRAC_PI_2)] {
            let probe =
                Filament::from_v1(rgb, pbr.specular_ior, roughness, 0.048, Some(rad)).unwrap();
            for scan in ["view", "light"] {
                let mut curve = Vec::new();
                for index in 0..357 {
                    let angle = index as f32 * 0.5 - 89.0;
                    let (v, l) = if scan == "view" {
                        (ray(angle), ray(30.0))
                    } else {
                        (ray(30.0), ray(angle))
                    };
                    let sample = probe.sample(v, l).unwrap();
                    let value = sample.directional.unwrap();
                    curve.push((angle, value));
                    if full {
                        let t = transmit(v[2]);
                        let b = sample.view;
                        println!(
                            "{hoop},{axial},{axis},{scan},{angle},{t:.8},{:.8},{:.8},{:.8},{:.8},{value:.8}",
                            b.hole, b.yarn, b.reflected, b.residual
                        );
                    }
                }
                if !full {
                    let [r, g, b] = rgb;
                    let metrics = match peak(&curve) {
                        Some((angle, height, width)) => format!("{angle},{height:.7},{width:.3}"),
                        None => ",,".into(),
                    };
                    println!(
                        "{hoop},{axial},{axis},{scan},{r},{g},{b},{roughness:.6},{normal:.7},{metrics}"
                    );
                }
            }
        }
    }
}

#[test]
fn half_height_interpolation_and_clipping() {
    assert_eq!(
        peak(&[(-2.0, 0.0), (0.0, 2.0), (1.0, 0.0)]),
        Some((0.0, 2.0, 1.5))
    );
    assert_eq!(peak(&[(0.0, 2.0), (1.0, 0.0)]), None);
    assert_eq!(peak(&[(0.0, 0.0), (1.0, 0.0)]), None);
}
