//! D2 offline witnesses. Intersections include touching edges. The separate
//! interior samples use local oriented distance, not a global inside test.
use super::*;
use crate::{conformal_clearance::BodySurface, dynamics::SKIN_OFFSET_M};
use glam::{Vec2, Vec3, Vec4};
use reachin_core::strain::Reference;

#[derive(Default)]
struct Measurements {
    faces: usize,
    hits: usize,
    rebuilt_hits: usize,
    blended: usize,
    ambiguous: usize,
    inside: usize,
    deepest_mm: f64,
    gap_errors: Vec<f64>,
    invalid_strain: usize,
    area_errors: Vec<f64>,
    matched_area: Vec<f64>,
    matched_gap_mm: Vec<f64>,
    exact: usize,
    rejected: usize,
}

const PROBES: [[f64; 3]; 4] = [
    [1. / 3.; 3],
    [0.6, 0.2, 0.2],
    [0.2, 0.6, 0.2],
    [0.2, 0.2, 0.6],
];

impl Measurements {
    fn add(&mut self, output: &PosedShell, body: &BodySurface, faces: &[Face]) {
        let mesh = &output.mesh;
        for (&tri, face) in mesh.indices.as_chunks::<3>().0.iter().zip(faces) {
            let ids = tri.map(|i| i as usize);
            let pts = ids.map(|i| Vec3::from(mesh.vertices[i].position));
            let uv = ids.map(|i| Vec2::from(mesh.vertices[i].uv));
            let gaps = ids.map(|i| output.gaps_m[i] as f64);
            let metrics = ids.map(|i| Vec4::from(output.strain_metrics[i]));
            self.faces += 1;
            if body.intersects_triangle(pts) {
                self.hits += 1;
                self.rebuilt_hits += usize::from(matches!(face.origin, Origin::Rebuilt(_)));
            }
            let active = gaps.iter().filter(|&&g| g >= 0.).count();
            self.blended += usize::from(active > 0 && active < 3);
            // Compare the differential on the rendered triangle with the
            // interpolated physical field. Both are per unit UV.
            let strain = crate::strain::triangle(
                pts,
                uv,
                Reference {
                    metres: [1.; 2],
                    frequency: [1.; 2],
                },
            );
            if strain.is_none() {
                self.invalid_strain += 1;
            }
            for w in PROBES {
                let p = (0..3).map(|i| pts[i].as_dvec3() * w[i]).sum();
                if let Some(s) = strain {
                    let value: Vec4 = (0..3).map(|i| metrics[i] * w[i] as f32).sum();
                    assert!(
                        value.is_finite()
                            && value.x > 0.
                            && value.y > 0.
                            && value.z.abs() <= 1.00001
                            && value.w > 0.
                    );
                    self.area_errors
                        .push(f64::from((s.area / value.w - 1.).abs()));
                }
                let (q, n) = body.closest(p);
                let (_, inside) = body.probe_orientation(p, q, n);
                let Some(inside) = inside else {
                    self.ambiguous += 1;
                    continue;
                };
                let distance = p.distance(q);
                assert!(distance.is_finite());
                if inside {
                    self.inside += 1;
                    self.deepest_mm = self.deepest_mm.max(1000. * distance);
                }
                // -1 denotes kinematic vertices, not negative clearance.
                if gaps.iter().all(|&g| g >= 0.) {
                    let sampled = if inside {
                        0.
                    } else {
                        (distance - f64::from(SKIN_OFFSET_M)).max(0.)
                    };
                    let interpolated: f64 = (0..3).map(|i| w[i] * gaps[i]).sum();
                    self.gap_errors.push(1000. * (sampled - interpolated).abs());
                }
            }
        }
    }
}

// Compare the field actually uploaded to both draw budgets at the same
// material address. Separate retained faces from approximate chart hits.
fn sample(output: &PosedShell, face: usize, w: [f64; 3]) -> (f64, Option<f64>) {
    let ids = output.mesh.indices.as_chunks::<3>().0[face].map(|v| v as usize);
    let area = (0..3)
        .map(|i| w[i] * f64::from(output.strain_metrics[ids[i]][3]))
        .sum();
    let gap = ids.iter().all(|&id| output.gaps_m[id] >= 0.).then(|| {
        (0..3)
            .map(|i| w[i] * f64::from(output.gaps_m[ids[i]]))
            .sum()
    });
    (area, gap)
}

fn p95(samples: &mut [f64]) -> f64 {
    assert!(!samples.is_empty() && samples.iter().all(|v| v.is_finite()));
    samples.sort_by(f64::total_cmp);
    samples[(samples.len() * 95).div_ceil(100) - 1]
}

#[test]
fn posed_shell_interior() {
    for (region, contact) in [(DynamicRegion::Knee, false), (DynamicRegion::Ankle, true)] {
        let (mut sim, _) = session(region, contact);
        let mut results: [Measurements; 3] = Default::default();
        let w = [0.25, 0.5, 0.25];
        let mappings = [Level::Medium, Level::Coarse].map(|l| {
            let map = sim.garment().transfer(l).unwrap();
            (0..sim.garment().mesh(Level::Base).tri_count())
                .map(|i| map.map(i, w, true).ok())
                .collect::<Vec<_>>()
        });
        for tick in 1..=120 {
            sim.step(1. / 60.).unwrap();
            if ![1, 30, 60, 90, 120].contains(&tick) {
                continue;
            }
            let body = sim.solver.posed_body_surface().unwrap();
            let frame = sim.capture().unwrap();
            let base = frame.render(Level::Base);
            results[0].add(&base, &body, sim.garment().faces(Level::Base));
            for (level, hits) in [Level::Medium, Level::Coarse].into_iter().zip(&mappings) {
                let output = frame.render(level);
                assert_eq!(output.level, level);
                let m = &mut results[level as usize];
                for (i, hit) in hits.iter().enumerate() {
                    let Some(hit) = hit else {
                        m.rejected += 1;
                        continue;
                    };
                    let (a, g) = sample(&base, i, w);
                    let (b, h) = sample(&output, hit.face, hit.weights);
                    if hit.exact {
                        assert_eq!((a, g), (b, h));
                        m.exact += 1;
                    } else {
                        m.matched_area.push((b / a - 1.).abs());
                        if let (Some(x), Some(y)) = (g, h) {
                            m.matched_gap_mm.push((x - y).abs() * 1000.);
                        }
                    }
                }
                results[level as usize].add(&output, &body, sim.garment().faces(level));
            }
        }
        for (level, m) in results.iter_mut().enumerate() {
            let gap = p95(&mut m.gap_errors);
            let area = p95(&mut m.area_errors);
            eprintln!(
                "{region:?} LOD{level} hits={}/{} inside={}/{} ambiguous={} depth_max_mm={:.4} gap_n={} gap_p95_mm={gap:.4} area_p95={area:.4} invalid={}",
                m.hits,
                m.faces,
                m.inside,
                m.faces * 4,
                m.ambiguous,
                m.deepest_mm,
                m.gap_errors.len(),
                m.invalid_strain
            );
            eprintln!(
                "rebuilt_hits={} mixed_free_faces={}",
                m.rebuilt_hits, m.blended
            );
            if level > 0 {
                let ratio = p95(&mut m.matched_area);
                let delta = p95(&mut m.matched_gap_mm);
                eprintln!(
                    "matched exact={} approx={} rejected={} area_rel_p95={ratio:.5} gap_n={} gap_delta_p95_mm={delta:.5}",
                    m.exact,
                    m.matched_area.len(),
                    m.rejected,
                    m.matched_gap_mm.len()
                );
                // Synthetic regression envelopes only. These bounds do not
                // certify continuous clearance or perceptual acceptability.
                assert!(ratio < 1. && delta < 0.5);
                assert!(m.exact > 0 && m.rejected * 100 < (m.exact + m.matched_area.len()) * 2);
            }
            assert!(gap < 1. && m.deepest_mm < 0.75);
            assert!(m.hits * 200 < m.faces);
            assert_eq!(m.invalid_strain, 0);
            assert!(m.gap_errors.len() > 1000 && m.ambiguous * 2 < m.faces * PROBES.len());
        }
    }
}
