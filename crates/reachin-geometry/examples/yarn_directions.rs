//! Independent chord integration against the production straight swatch.
use glam::DVec3;
use reachin_core::{
    covered::{
        Bundle, DcyProcess, Hand,
        directions::{Directions, VERSION, axis_error},
    },
    industrial::{Covering, IndustrialSpec},
};
use reachin_geometry::yarn::swatch;
use std::{hint::black_box, time::Instant};

fn make(f: u32, inner: f64, outer: Option<f64>, fixed_finished: bool) -> Bundle {
    let mut spec = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
    spec.components[1].filaments = f;
    spec.scy.as_mut().unwrap().turns_per_m = inner;
    if let Some(rate) = outer {
        spec.covering = Covering::DCY;
        let p = spec.scy.take().unwrap();
        spec.dcy = Some(DcyProcess {
            draft: p.draft,
            inner_turns_per_m: inner,
            inner_hand: Hand::S,
            outer_turns_per_m: rate,
            outer_hand: Hand::Z,
            reference_mm: p.reference_mm,
            core_kg_m3: p.core_kg_m3,
            inner_kg_m3: p.cover_kg_m3,
            outer_kg_m3: p.cover_kg_m3,
        });
        spec.components.push(spec.components[1].clone());
    }
    let mut build = |d: f64| {
        if outer.is_some() {
            spec.components[1].linear_density = 0.4 * d;
            spec.components[2].linear_density = 0.6 * d;
        } else {
            spec.components[1].linear_density = d;
        }
        Bundle::from_spec(&spec).unwrap()
    };
    if !fixed_finished {
        return build(20.);
    }
    let (mut lo, mut hi) = (0.1, 30.);
    for _ in 0..48 {
        let mid = (lo + hi) * 0.5;
        if build(mid).finished_denier() < 28. {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let b = build(hi);
    assert!((b.finished_denier() - 28.).abs() < 1e-9);
    b
}

// Equal filament masses within one layer. Degrees, Gaussian KDE with 3 degree bandwidth.
fn stats(a: &[f64]) -> (f64, f64) {
    let mean = a.iter().sum::<f64>() / a.len() as f64;
    let sd = (a.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / a.len() as f64).sqrt();
    let mut best = (0., 0.);
    for i in -900..900 {
        let x = i as f64 / 10.;
        let density = a
            .iter()
            .map(|v| {
                let delta = (v - x + 90.).rem_euclid(180.) - 90.;
                (-0.5 * (delta / 3.).powi(2)).exp()
            })
            .sum::<f64>();
        if density > best.0 {
            best = (density, x);
        }
    }
    (best.1, sd)
}

fn audit(b: &Bundle, control: &str) {
    let start = Instant::now();
    for _ in 0..1000 {
        black_box(Directions::new(black_box(b)).unwrap());
    }
    let d = Directions::new(b).unwrap();
    let inner = &b.layers[0];
    let outer = b.layers.get(1).map_or(0., |l| l.turns_per_m);
    eprintln!(
        "v{VERSION} {control} {}F/layer {}/{} tpm {} bytes {:.1} ns/build",
        inner.fibers.len(),
        inner.turns_per_m,
        outer,
        d.bytes(),
        start.elapsed().as_nanos() as f64 / 1001.
    );
    for stretch in [0.75, 1., 1.5, 2.75] {
        let strands = swatch(b, None, stretch).unwrap();
        let n = strands[0].points.len() - 1;
        let mut reference = vec![0.; strands.len() - 1];
        let mut max_err = vec![0_f64; b.layers.len()];
        let mut weights = vec![0.; b.layers.len()];
        for j in 0..n {
            let mm = b.reference_mm * (j as f64 + 0.5) / n as f64;
            let samples = d.at(stretch, mm).unwrap();
            let mut count = 0;
            for (k, s) in samples.enumerate() {
                let strand = &strands[k + 1];
                assert_eq!(s.layer, strand.layer);
                let l = s.layer - 1;
                let a = DVec3::from_array(strand.points[j]);
                let z = DVec3::from_array(strand.points[j + 1]);
                let t = (z - a).normalize();
                let hand = (a.y * z.z - a.z * z.y).signum();
                reference[k] += hand * t.y.hypot(t.z).atan2(t.x).to_degrees() / n as f64;
                max_err[l] = max_err[l].max(axis_error(s.axis, t.to_array()).to_degrees());
                weights[l] += s.weight / n as f64;
                count += 1;
            }
            assert_eq!(count, reference.len());
        }
        let mut first = 0;
        for (l, layer) in b.layers.iter().enumerate() {
            let end = first + layer.fibers.len();
            let tilts: Vec<_> = d
                .at(stretch, 0.)
                .unwrap()
                .filter(|s| s.layer == l + 1)
                .map(|s| s.tilt.to_degrees())
                .collect();
            let (peak, width) = stats(&tilts);
            let (rp, rw) = stats(&reference[first..end]);
            let mass = layer.cover_d / b.cover_d;
            assert!((weights[l] - mass).abs() < 1e-10);
            assert!(max_err[l] < 0.013 && (peak - rp).abs() < 0.101 && (width - rw).abs() < 0.013);
            println!(
                "{control},{},{},{outer},{:.6},{:.6},{stretch},{},{:.6},{peak:.1},{rp:.1},{width:.6},{rw:.6},{:.6},{}",
                inner.fibers.len(),
                inner.turns_per_m,
                b.cover_d,
                b.finished_denier(),
                l + 1,
                weights[l],
                max_err[l],
                d.bytes()
            );
            first = end;
        }
    }
}

fn main() {
    println!(
        "control,F_per_layer,inner_tpm,outer_tpm,cover_D,finished_D,stretch,layer,weight,peak_deg,chord_peak_deg,sd_deg,chord_sd_deg,max_axis_error_deg,bytes"
    );
    for fixed in [false, true] {
        for f in [7, 24] {
            for (inner, outer) in [
                (900., None),
                (1800., None),
                (900., Some(900.)),
                (1800., Some(1800.)),
                (900., Some(1800.)),
                (1800., Some(900.)),
            ] {
                audit(
                    &make(f, inner, outer, fixed),
                    if fixed { "finished28" } else { "cover20" },
                );
            }
        }
    }
}

#[test]
fn compare_all_chords() {
    main();
}
