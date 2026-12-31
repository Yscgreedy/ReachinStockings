//! Standalone diagnostic for exactly the checked-in aligned CC0 fixtures.
//! Replays their positive-index fan parsing and f32 canonical translation;
//! never substitutes for the general body importer on external assets.
#[allow(dead_code)]
#[path = "../../crates/reachin-geometry/src/foot_frame.rs"]
mod foot_frame;
use foot_frame::{FootObservation, NeutralBodyFrame, diagnose_neutral_feet};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

const FIXTURES: [(&str, &str); 3] = [
    (
        "standard",
        include_str!("../../crates/reachin-body/assets/mannequins/cc0_female_lower.obj"),
    ),
    (
        "generic",
        include_str!("../../crates/reachin-body/assets/mannequins/cc0_female_generic_lower.obj"),
    ),
    (
        "athletic",
        include_str!("../../crates/reachin-body/assets/mannequins/cc0_female_athletic_lower.obj"),
    ),
];

fn body(source: &str) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut points = Vec::<[f32; 3]>::new();
    let mut faces = Vec::new();
    for line in source.lines() {
        let mut fields = line.split('#').next().unwrap().split_whitespace();
        match fields.next() {
            Some("v") => points.push(
                fields
                    .map(|x| x.parse::<f32>().unwrap())
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap(),
            ),
            Some("f") => {
                let ids = fields
                    .map(|x| x.split('/').next().unwrap().parse::<u32>().unwrap() - 1)
                    .collect::<Vec<_>>();
                for i in 1..ids.len() - 1 {
                    faces.push([ids[0], ids[i], ids[i + 1]]);
                }
            }
            _ => {}
        }
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in &points {
        for d in 0..3 {
            lo[d] = lo[d].min(p[d]);
            hi[d] = hi[d].max(p[d]);
        }
    }
    // Exactly these embedded meshes are already Y-up metres. Reject a changed
    // fixture rather than emulate the general importer rotation or scaling.
    let h = hi[1] - lo[1];
    assert!((0.8..1.4).contains(&h) && hi[2] - lo[2] <= 1.3 * h);
    let shift = [0.5 * (lo[0] + hi[0]), lo[1], 0.];
    let points = points
        .into_iter()
        .map(|p| std::array::from_fn(|d| f64::from(p[d] - shift[d])))
        .collect();
    (points, faces)
}

fn observation_json(out: &mut impl Write, o: &FootObservation) -> std::io::Result<()> {
    let fallback = o
        .fallback
        .map(|f| format!("\"{f:?}\""))
        .unwrap_or("null".into());
    write!(
        out,
        "{{\"fallback\":{fallback},\"confidence\":{},\"peaks\":{}",
        o.confidence,
        o.distal_peak_candidates.len()
    )?;
    if let (Some(f), Some(t)) = (&o.frame, &o.transition_candidate) {
        write!(
            out,
            ",\"origin_m\":{:?},\"lateral\":{:?},\"up\":{:?},\"forward\":{:?},\"transition_m\":{:?},\"section_s_m\":{}",
            f.ankle_band_center_m,
            f.lateral,
            f.up,
            f.forward,
            t.s_interval_m,
            t.candidate_section.s_m
        )?;
    }
    write!(out, "}}")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    let [_, dir] = args.as_slice() else {
        return Err("usage: toe_front_frames <new-directory>".into());
    };
    let dir = Path::new(dir);
    fs::create_dir(dir)?;
    for (name, source) in FIXTURES {
        let (positions, faces) = body(source);
        let o = diagnose_neutral_feet(
            &positions,
            &faces,
            NeutralBodyFrame {
                sagittal_origin_m: [0.; 3],
                up: [0., 1., 0.],
                toward_left: [1., 0., 0.],
            },
        )
        .map_err(|e| format!("{name}: {e:?}"))?;
        let d = dir.join(name);
        fs::create_dir(&d)?;
        let mut obj = BufWriter::new(File::create_new(d.join("body.obj"))?);
        for p in &positions {
            writeln!(obj, "v {} {} {}", p[0], p[1], p[2])?;
        }
        for t in &faces {
            writeln!(obj, "f {} {} {}", t[0] + 1, t[1] + 1, t[2] + 1)?;
        }
        obj.flush()?;
        let height = positions.iter().map(|p| p[1]).reduce(f64::max).unwrap();
        let mut data = BufWriter::new(File::create_new(d.join("frames.json"))?);
        write!(
            data,
            "{{\"fixture\":\"{name}\",\"units\":\"m\",\"height_ceiling_m\":{},\"left\":",
            0.11 * height
        )?;
        observation_json(&mut data, &o.left)?;
        write!(data, ",\"right\":")?;
        observation_json(&mut data, &o.right)?;
        writeln!(data, "}}")?;
        data.flush()?;
    }
    Ok(())
}
