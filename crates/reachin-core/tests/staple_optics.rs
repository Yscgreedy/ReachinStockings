use reachin_core::{
    OpenPbrSurface, PRESETS, Recipe,
    fabric::Fabric,
    find_preset,
    staple::{Coupon, Origin, Profile, generate},
    staple_optics::{PITCH_MM, Response, SIDE, Tile},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const COTTON: &str = include_str!("../../../validation/staple-v1/cotton.json");
const WOOL: &str = include_str!("../../../validation/staple-v1/wool.json");
const BLEND: &str = include_str!("../../../validation/staple-v1/sheer-plated.json");
const DYE: [f64; 3] = [0.19, 0.41, 0.67];
const ROUGH: f64 = 0.4;

#[derive(Deserialize)]
struct Fixture {
    fabric: Fabric,
    profile: Profile,
    seed: u64,
    material_id: u64,
}

fn coupon(input: &str) -> Coupon {
    let f: Fixture = serde_json::from_str(input).unwrap();
    generate(&f.fabric, &f.profile, f.seed, f.material_id).unwrap()
}

fn check_energy(r: Response) {
    assert_eq!(r.source, Origin::Derived);
    assert!((0.0..=r.transmission).contains(&r.gap) && r.transmission <= 1.);
    for i in 0..3 {
        for v in [
            r.primary[i],
            r.geometry[i],
            r.fuzz[i],
            r.absorbed[i],
            r.reflection()[i],
        ] {
            assert!((0.0..=1.).contains(&v));
        }
        assert!((r.reflection()[i] + r.transmission + r.absorbed[i] - 1.).abs() < 1e-10);
    }
}

fn checked(tile: &Tile, offset: [f64; 2], width: f64) -> Response {
    let r = tile.sample(offset, width, DYE, ROUGH).unwrap();
    check_energy(r);
    r
}

// Keep the material location fixed across all views.
fn anchor(c: &Coupon) -> usize {
    c.hairs
        .iter()
        .position(|p| {
            let [_, y, z] = p.points_mm[1];
            y < -0.5 && z > 0.5
        })
        .unwrap()
}

#[test]
fn legacy_bytes() {
    let mut hash = Sha256::new();
    let presets = PRESETS.iter().map(|p| find_preset(p.id).unwrap());
    for recipe in std::iter::once(Recipe::default()).chain(presets) {
        hash.update(serde_json::to_vec(&recipe).unwrap());
        hash.update(
            OpenPbrSurface::from_recipe(&recipe)
                .to_json_pretty()
                .unwrap(),
        );
    }
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        digest,
        "a90419f964ca142c5dd1392f746e1b971699ad59ca57722d79ebb8d20cd502cd"
    );
}

#[test]
fn fixed_finish_sweep() {
    for (name, input, rho, reference) in [
        (
            "cotton",
            COTTON,
            None,
            [0.900966644, 0.016988608, 0.002855328, 0.906200180],
        ),
        (
            "wool",
            WOOL,
            None,
            [0.298618317, 0.116585512, 0.008421493, 0.373455718],
        ),
        (
            "cotton_1F",
            BLEND,
            Some(1200.),
            [0.878002167, 0.020981193, 0.002855328, 0.885186577],
        ),
    ] {
        let c = coupon(input);
        let x = c.hairs[anchor(&c)].points_mm[0][0];
        for deg in [0_f64, 60., 80., 89., 90.] {
            let tile = Tile::project(&c, x, deg.to_radians(), rho).unwrap();
            let full = checked(&tile, [0.; 2], SIDE as f64 * PITCH_MM);
            assert!(full.primary[0] > 0. && full.fuzz[0] > 0.);
            assert!(full.gap > 0. && full.transmission > full.gap);
            assert_eq!(full.geometry, [0.; 3]);
            let mut width = 0.;
            for j in 0..SIDE {
                let y = (j as f64 + 0.5) * PITCH_MM - 0.512;
                if checked(&tile, [0., y], PITCH_MM).gap < 0.5 {
                    width += PITCH_MM;
                }
            }
            println!("{name} {deg} x={x:.9} occupied_mm={width:.6} {full:?}");
            for w in [0.01, 0.02, 0.11, 0.2, 0.32] {
                let r = checked(&tile, [0., -0.32], w);
                assert!(r.geometry[0] + r.fuzz[0] > 0.);
                if w <= 0.02 {
                    assert_eq!(r.fuzz, [0.; 3]);
                }
                if w >= 0.2 {
                    assert_eq!(r.geometry, [0.; 3]);
                }
                if w == 0.11 {
                    assert!((r.geometry[0] - r.fuzz[0]).abs() < 1e-12);
                }
            }
            if deg == 89. {
                let actual = [full.gap, full.primary[0], full.fuzz[0], full.transmission];
                for (v, want) in actual.into_iter().zip(reference) {
                    assert!((v - want).abs() < 5e-6, "{name}: {v} vs {want}");
                }
                let replay = Tile::project(&coupon(input), x, deg.to_radians(), rho).unwrap();
                assert_eq!(full, checked(&replay, [0.; 2], 1.024));
            }
        }
    }
}

#[test]
fn geometry_mass_and_empty_space() {
    let mut c = coupon(COTTON);
    let id = anchor(&c);
    let x = c.hairs[id].points_mm[0][0];
    let probe = |c: &Coupon| checked(&Tile::project(c, x, 0., None).unwrap(), [0., -0.32], 0.008);
    let r = probe(&c);
    assert_eq!(r.primary, [0.; 3]);
    assert!(r.geometry[0] > 0.);
    let transfer = c.hairs[id].mass_ug * 0.5;
    c.hairs[id].mass_ug -= transfer;
    assert!(Tile::project(&c, x, 0., None).is_err());
    c.body[0].mass_ug += transfer;
    let lighter = probe(&c);
    assert!(lighter.geometry[0] < r.geometry[0] && lighter.geometry[0] > 0.);
    let points = &mut c.hairs[id].points_mm;
    for i in 1..3 {
        points[1][i] = 2. * points[0][i] - points[1][i];
    }
    let hole = probe(&c);
    assert_eq!(hole.gap, 1.);
    assert_eq!(hole.transmission, 1.);
    assert_eq!(hole.reflection(), [0.; 3]);
    assert_eq!(hole.absorbed, [0.; 3]);
    let plated = coupon(BLEND);
    assert!(Tile::project(&plated, x, 0., None).is_err());
    let mixed = checked(
        &Tile::project(&plated, x, 0., Some(1200.)).unwrap(),
        [0.; 2],
        1.024,
    );
    let plain = checked(
        &Tile::project(&coupon(COTTON), x, 0., None).unwrap(),
        [0.; 2],
        1.024,
    );
    assert!(mixed.primary[0] > plain.primary[0]);
}

// The transverse hair capsules project to vertical segments with round caps.
#[test]
fn direct_vs_filtered_grazing() {
    let c = coupon(COTTON);
    let x = c.hairs[anchor(&c)].points_mm[0][0];
    for deg in [0_f64, 80., 89., 90.] {
        let theta = deg.to_radians();
        let tile = Tile::project(&c, x, theta, None).unwrap();
        let mut sum = 0.;
        let mut empty = 0;
        for j in 0..128 {
            for i in 0..128 {
                let px = x + (i as f64 - 63.5) * PITCH_MM;
                let py = -0.36 + (j as f64 - 63.5) * PITCH_MM;
                let mut tau = 0.;
                for p in &c.hairs {
                    let a = p.points_mm[0];
                    let b = p.points_mm[1];
                    let y = |v: [f64; 3]| v[1] * theta.cos() - v[2] * theta.sin();
                    let closest = py.clamp(y(a).min(y(b)), y(a).max(y(b)));
                    if (px - a[0]).hypot(py - closest) <= p.diameter_um / 2000. {
                        tau += 50. * p.mass_ug / (p.diameter_um * (b[1] - a[1]).hypot(b[2] - a[2]));
                    }
                }
                if tau == 0. {
                    empty += 1;
                }
                sum += 1. - (-tau).exp();
            }
        }
        let r = checked(&tile, [0., -0.36], 0.256);
        assert_eq!(r.primary, [0.; 3]);
        assert!(sum > 0. && empty > 0);
        assert!((r.gap - empty as f64 / 16384.).abs() < 1e-10);
        let mut error = 0_f64;
        for (d, fuzz) in DYE.into_iter().zip(r.fuzz) {
            let sheen = (1. - theta.cos()).powi(3) * (1. - ROUGH);
            let expected = (d * (1. - sheen) + sheen) * sum / 16384.;
            error = error.max((expected - fuzz).abs());
        }
        println!("direct {deg} samples=16384 max_rgb_error={error:e}");
        assert!(error < 5e-6);
    }
}

#[test]
fn adjacent_lod_and_motion() {
    let c = coupon(COTTON);
    let x = c.hairs[anchor(&c)].points_mm[0][0];
    let tile = Tile::project(&c, x, 89_f64.to_radians(), None).unwrap();
    let mut prev = checked(&tile, [0., -0.36], 0.01);
    let start = prev.geometry[0];
    let mut delta = 0_f64;
    let mut motion = 0_f64;
    let mut last = checked(&tile, [-0.02, -0.36], 0.04);
    for i in 1..=2000 {
        let next = checked(&tile, [0., -0.36], 0.01 + i as f64 * 0.0001);
        for k in 0..3 {
            for (a, b) in [
                (prev.geometry, next.geometry),
                (prev.fuzz, next.fuzz),
                (prev.reflection(), next.reflection()),
            ] {
                delta = delta.max((a[k] - b[k]).abs());
            }
        }
        prev = next;
        let now = checked(&tile, [-0.02 + i as f64 * 0.00002, -0.36], 0.04);
        motion = motion.max((now.reflection()[0] - last.reflection()[0]).abs());
        last = now;
    }
    println!("max_lod_delta={delta} max_motion_delta_R={motion}");
    assert!(start > 0.1 && prev.fuzz[0] > 0.005 && prev.geometry[0] == 0.);
    assert!(delta > 0. && delta < 0.01);
    assert!(motion > 0. && motion < 0.001);
}

#[test]
fn bounded_inputs_and_hairless_limit() {
    let mut f: Fixture = serde_json::from_str(COTTON).unwrap();
    f.profile.hairs_per_mm.min = 0.;
    f.profile.hairs_per_mm.max = 0.;
    let mut c = generate(&f.fabric, &f.profile, f.seed, f.material_id).unwrap();
    assert!(c.hairs.is_empty());
    let tile = Tile::project(&c, 50., 1.56, None).unwrap();
    for w in [PITCH_MM, 0.11, 1.024] {
        let r = checked(&tile, [0.; 2], w);
        assert_eq!(r.geometry, [0.; 3]);
        assert_eq!(r.fuzz, [0.; 3]);
    }
    for (pos, w, dye, rough) in [
        ([0.512, 0.], 0.01, DYE, ROUGH),
        ([f64::NAN, 0.], 0.01, DYE, ROUGH),
        ([0.; 2], 0., DYE, ROUGH),
        ([0.; 2], 0.1, [1.01; 3], ROUGH),
        ([0.; 2], 0.1, DYE, -0.01),
    ] {
        assert!(tile.sample(pos, w, dye, rough).is_err());
    }
    assert!(Tile::project(&c, 0., f64::NAN, None).is_err());
    assert!(Tile::project(&c, 0., 0., Some(1200.)).is_err());
    c.body[0].points_mm[0][1] = f64::NAN;
    assert!(Tile::project(&c, 50., 0., None).is_err());
}

#[test]
fn saturated_fractional_footprints() {
    let c = coupon(WOOL);
    let x = c.hairs[anchor(&c)].points_mm[0][0];
    let tile = Tile::project(&c, x, std::f64::consts::FRAC_PI_2, None).unwrap();
    for i in 1..=256 {
        let width = 0.002 + i as f64 * 0.000713;
        for dye in [[1.; 3], [0.; 3]] {
            check_energy(tile.sample([0.00021, -0.0035], width, dye, 0.).unwrap());
        }
    }
}

#[test]
fn unrepresentable_positive_depth_is_rejected() {
    let mut c = coupon(COTTON);
    let mass = c.body[0].mass_ug;
    c.body[0].mass_ug = f64::from_bits(1);
    c.body[1].mass_ug += mass;
    assert_eq!(
        Tile::project(&c, 50., 0., None).err(),
        Some("positive path optical depth is not representable")
    );
}
