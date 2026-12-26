//! Fixed SCY compression cycle, using the same #144 visibility query throughout.
use glam::DVec3 as V;
use reachin_core::{covered::Bundle, industrial::IndustrialSpec};
use reachin_geometry::yarn::compression::{Load, solve};

fn main() {
    let mut spec = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
    println!(
        "F,loop_mm,refinement,stage,stretch,compression,pull_mm,slip_mm,ratio,fill,overlap_mm,plate_mm,reorder_rms_mm,volume_mm3,volume_rel_error,tilt_deg,core_joint,cover_joint,hole"
    );
    let mut failures = 0;
    for count in [7, 24] {
        spec.components[1].filaments = count;
        let b = Bundle::from_spec(&spec).unwrap();
        for length in [None, Some(spec.loop_length_mm)] {
            for refinement in [1, 2, 4] {
                let mut prev = 0.;
                for (stage, stretch, compression, pull_mm) in [
                    ("rest", 1., 0., 0.),
                    ("low", 1., 0.08, 0.),
                    ("high", 1., 0.16, 0.),
                    ("stretch", 1.3, 0.16, 0.),
                    ("pull", 1.3, 0.16, 0.08),
                    ("return", 1.3, 0.16, 0.),
                    ("unload", 1., 0., 0.),
                ] {
                    let load = Load {
                        stretch,
                        compression,
                        pull_mm,
                        friction_mm: 0.15,
                    };
                    let c = match solve(&b, length, load, prev, refinement) {
                        Ok(c) => c,
                        Err(e) => {
                            eprintln!("{count} {length:?} {refinement} {stage} {e}");
                            failures += 1;
                            continue;
                        }
                    };
                    let m = c.metrics();
                    prev = m.slip_mm;
                    let r = c.visibility(V::new(0., 0.6, 0.8), V::Z, 4096).unwrap();
                    println!(
                        "{count},{},{refinement},{stage},{stretch},{compression},{pull_mm},{:.6},{:.8},{:.8},{:.10},{:.10},{:.9},{:.10},{:.3e},{:.6},{:.8},{:.8},{:.8}",
                        length.unwrap_or(0.),
                        m.slip_mm,
                        m.width_mm / m.thickness_mm,
                        m.fill,
                        m.overlap_mm,
                        m.plate_error_mm,
                        m.rearrangement_rms_mm,
                        m.volume_mm3,
                        m.volume_error,
                        m.cover_rms_deg,
                        r.layers[0].joint,
                        r.layers[1].joint,
                        r.observed.hole
                    );
                }
            }
        }
    }
    assert_eq!(failures, 0);
}
