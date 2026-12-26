//! Offline convergence audit for #144.
use glam::DVec3 as V;
use reachin_core::{
    covered::{Bundle, DcyProcess, Hand},
    industrial::{Covering, IndustrialSpec},
};
use reachin_geometry::yarn::visibility::{Record, Reference, VERSION};
use reachin_textile::optics::opacity_v1;
use std::time::Instant;

fn fixture() -> Bundle {
    let mut s = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
    s.covering = Covering::DCY;
    let p = s.scy.take().unwrap();
    s.components[1].filaments = 7;
    s.components[1].linear_density = 8.;
    s.components.push(s.components[1].clone());
    s.components[2].linear_density = 12.;
    s.dcy = Some(DcyProcess {
        draft: p.draft,
        inner_turns_per_m: 900.,
        inner_hand: Hand::S,
        outer_turns_per_m: 1800.,
        outer_hand: Hand::Z,
        reference_mm: p.reference_mm,
        core_kg_m3: p.core_kg_m3,
        inner_kg_m3: p.cover_kg_m3,
        outer_kg_m3: p.cover_kg_m3,
    });
    Bundle::from_spec(&s).unwrap()
}

fn partition(clear: f64, blocked: [f64; 3]) {
    assert!(blocked.iter().all(|&v| v >= 0.) && clear >= 0.);
    assert!((clear + blocked.iter().sum::<f64>() - 1.).abs() < 1e-10);
}

fn check(r: &Record) -> Vec<f64> {
    let mut values = vec![];
    for a in [r.incident, r.observed] {
        partition(a.hole, a.first);
        values.push(a.hole);
        values.extend(a.first);
    }
    for (l, m) in r.layers.iter().zip([0., 0.4, 0.6]) {
        assert!((l.cover_weight - m).abs() < 1e-12);
        partition(l.incoming + l.back_in, l.blocked_in);
        partition(l.outgoing + l.back_out, l.blocked_out);
        assert!(l.joint >= 0. && l.joint <= l.incoming.min(l.outgoing) + 1e-10);
        assert!(l.back_in >= 0. && l.back_out >= 0. && l.incoming >= 0. && l.outgoing >= 0.);
        values.extend([l.incoming, l.outgoing, l.joint, l.back_in, l.back_out]);
        values.extend(l.blocked_in);
        values.extend(l.blocked_out);
    }
    let opacity = f64::from(opacity_v1(Some([0.6, 0.15, 0.125]), 1., 0.7, 0.5));
    let [a, b] = r.split_cover(opacity - 0.125).unwrap();
    assert!((a + b + 0.125 - opacity).abs() < 1e-12);
    values
}

fn main() {
    let b = fixture();
    eprintln!("v{VERSION}, {} bytes/record", size_of::<Record>());
    println!(
        "loop_mm,stretch,phase_mm,light_x,light_y,light_z,n,hole_in,first_in0,first_in1,first_in2,hole_out,first_out0,first_out1,first_out2,{}",
        (0..3)
            .flat_map(|i| [
                "in", "out", "joint", "back_in", "back_out", "bin0", "bin1", "bin2", "bout0",
                "bout1", "bout2"
            ]
            .map(|k| format!("L{i}_{k}")))
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut worst = [0_f64; 3];
    for length in [None, Some(1.8)] {
        for stretch in [1., 1.5] {
            for phase in [0., 0.137] {
                let start = Instant::now();
                let reference = Reference::new(&b, length, stretch, phase).unwrap();
                let build = start.elapsed();
                for light in [V::new(0., 0.6, 0.8), V::new(1., 0., 0.05)] {
                    let mut rows = vec![];
                    for n in [256, 1024, 4096, 16384] {
                        let now = Instant::now();
                        let r = reference.query(light, V::Z, n).unwrap();
                        if n == 4096 {
                            eprintln!("build {build:?}, query {:?}", now.elapsed());
                        }
                        let v = check(&r);
                        print!(
                            "{},{stretch},{phase},{},{},{},{n}",
                            length.unwrap_or(0.),
                            r.light.x,
                            r.light.y,
                            r.light.z
                        );
                        for x in &v {
                            print!(",{x:.8}");
                        }
                        println!();
                        rows.push(v);
                    }
                    for i in 0..3 {
                        for (x, y) in rows[i].iter().zip(&rows[3]) {
                            worst[i] = worst[i].max((x - y).abs());
                        }
                    }
                }
            }
        }
    }
    eprintln!("max absolute differences vs 16384 {worst:?}");
}

#[test]
fn covered_budget_and_reciprocity() {
    let b = fixture();
    let geometry = Reference::new(&b, Some(1.8), 1.5, 0.137).unwrap();
    let a = geometry.query(V::Y, V::Z, 512).unwrap();
    let b = geometry.query(V::Z, V::Y, 512).unwrap();
    check(&a);
    for (x, y) in a.layers.iter().zip(b.layers) {
        assert_eq!(x.joint, y.joint);
        assert_eq!(x.blocked_in, y.blocked_out);
    }
}

#[test]
fn single_cover_phase_and_fallback() {
    let spec = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
    let b = Bundle::from_spec(&spec).unwrap();
    let measure = |phase| {
        Reference::new(&b, None, 1., phase)
            .unwrap()
            .query(V::Z, V::Y, 1024)
            .unwrap()
    };
    let a = measure(0.);
    let c = measure(b.pitch(1.));
    assert!((a.layers[1].joint - c.layers[1].joint).abs() < 1e-4);
    assert_eq!(a.split_cover(0.4), Some([0.4, 0.]));
    assert!(Reference::new(&b, None, 0., 0.).is_none());
    assert!(Reference::new(&b, None, 1., f64::NAN).is_none());
    assert!(Reference::new(&b, Some(0.), 1., 0.).is_none());
}

#[test]
fn large_signed_phase_matches_single_cover_reduced_geometry() {
    let spec = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
    let b = Bundle::from_spec(&spec).unwrap();
    let pitch = b.layers[0].pitch(1.);
    let measure = |phase| {
        Reference::new(&b, None, 1.5, phase)
            .unwrap()
            .query(V::Z, V::Y, 512)
            .unwrap()
    };
    for origin in [2_f64.powi(56), -2_f64.powi(56)] {
        let reduced = origin % pitch;
        // Nonzero reduced origin ensures both paths use the new split phase
        // computation, while geometry and aperture remain the same.
        assert_ne!(reduced, 0.);
        let a = measure(origin);
        let b = measure(reduced);
        assert_eq!(a.phase_mm, origin);
        assert_eq!(b.phase_mm, reduced);
        for (x, y) in [(a.incident, b.incident), (a.observed, b.observed)] {
            assert_eq!(x.hole, y.hole);
            assert_eq!(x.first, y.first);
            assert_eq!(x.area_mm2, y.area_mm2);
        }
        for (x, y) in a.layers.iter().zip(b.layers) {
            assert_eq!(x.incoming, y.incoming);
            assert_eq!(x.outgoing, y.outgoing);
            assert_eq!(x.joint, y.joint);
            assert_eq!(x.back_in, y.back_in);
            assert_eq!(x.back_out, y.back_out);
            assert_eq!(x.blocked_in, y.blocked_in);
            assert_eq!(x.blocked_out, y.blocked_out);
            assert_eq!(x.cover_weight, y.cover_weight);
        }
        assert_eq!(a.split_cover(0.4), b.split_cover(0.4));
    }
}
