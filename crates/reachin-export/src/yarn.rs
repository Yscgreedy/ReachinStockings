use reachin_core::{covered::Bundle, industrial::IndustrialSpec};
use reachin_geometry::yarn::{Strand, swatch};
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
};

fn obj(path: &Path, strands: &[Strand]) -> std::io::Result<()> {
    let mut out = BufWriter::new(fs::File::create(path)?);
    writeln!(out, "# mm, core followed by individual cover filaments")?;
    let mut first = 1;
    for (i, strand) in strands.iter().enumerate() {
        if i == 0 {
            writeln!(out, "o core")?;
        } else if strand.layer >= 2 {
            writeln!(out, "o outer_filament_{i}")?;
        } else {
            writeln!(out, "o filament_{i}")?;
        }
        for (k, ring) in strand.rings().enumerate() {
            for [x, y, z] in ring {
                writeln!(out, "v {x:.9} {y:.9} {z:.9}")?;
            }
            if k > 0 {
                for j in 0..8 {
                    let a = first - 8 + j;
                    let b = first - 8 + (j + 1) % 8;
                    writeln!(out, "f {a} {b} {} {}", b + 8, a + 8)?;
                }
            }
            first += 8;
        }
    }
    out.flush()
}

// Orthographic diagnostic of the actual paths. Gold core and blue cover.
fn preview(strands: &[Strand], w: usize, h: usize) -> Result<Vec<u8>, String> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for s in strands {
        for p in &s.points {
            for i in 0..2 {
                lo[i] = lo[i].min(p[i] - s.radius);
                hi[i] = hi[i].max(p[i] + s.radius);
            }
        }
    }
    let zoom = 0.94 * (w as f64 / (hi[0] - lo[0])).min(h as f64 / (hi[1] - lo[1]));
    let mut depth = vec![f64::NEG_INFINITY; w * h];
    let mut rgb = [17, 23, 34].repeat(w * h);
    for s in strands.iter() {
        let r = s.radius * zoom;
        let color = match s.layer {
            0 => [255., 174., 64.],
            1 => [115., 193., 234.],
            _ => [186., 148., 255.],
        };
        let project = |[x, y, z]: [f64; 3]| {
            [
                (x - (lo[0] + hi[0]) * 0.5) * zoom + w as f64 * 0.5,
                ((lo[1] + hi[1]) * 0.5 - y) * zoom + h as f64 * 0.5,
                z * zoom,
            ]
        };
        for pair in s.points.windows(2) {
            let [a, b, c] = project(pair[0]);
            let [x, y, z] = project(pair[1]);
            let (dx, dy) = (x - a, y - b);
            for j in (b.min(y) - r) as usize..((b.max(y) + r).ceil() as usize).min(h) {
                for i in (a.min(x) - r) as usize..((a.max(x) + r).ceil() as usize).min(w) {
                    let (u, v) = (i as f64 + 0.5 - a, j as f64 + 0.5 - b);
                    let inv = 1. / (dx * dx + dy * dy).max(1e-15);
                    let nearest = (u * dx + v * dy) * inv;
                    let chord = r * r - (u - nearest * dx).powi(2) - (v - nearest * dy).powi(2);
                    if chord <= 0. {
                        continue;
                    }
                    let dz = (z - c) / s.aspect;
                    let t =
                        (nearest + dz * inv * (chord / (1. + dz * dz * inv)).sqrt()).clamp(0., 1.);
                    let (nx, ny) = ((u - t * dx) / r, (v - t * dy) / r);
                    let nz2 = 1. - nx * nx - ny * ny;
                    if nz2 <= 0. {
                        continue;
                    }
                    let nz = nz2.sqrt();
                    let d = c + (z - c) * t + r * nz * s.aspect;
                    let k = j * w + i;
                    if d <= depth[k] {
                        continue;
                    }
                    depth[k] = d;
                    let light = 0.24 + 0.76 * (0.72 * nz - 0.66 * ny - 0.2 * nx).max(0.);
                    for ch in 0..3 {
                        rgb[3 * k + ch] = (color[ch] * light + 48. * nz.powi(24)) as u8;
                    }
                }
            }
        }
    }
    super::encode_png8(w as u32, h as u32, png::ColorType::Rgb, &rgb)
}

pub fn export_sample(s: &IndustrialSpec, stretch: f64, out: &Path) -> Result<(), String> {
    let b = Bundle::from_spec(s)
        .ok_or("Expected a valid SCY/DCY/ACY specification with covering process data")?;
    let straight = swatch(&b, None, stretch)?;
    let path = s.tension.as_ref().and_then(|t| t.table()).map(|table| {
        let [load, bias] = table.response([stretch as f32; 2]);
        reachin_core::knit::loop_path(stretch as f32 * (1. + 0.25 * bias), load)
    });
    let stitch = reachin_geometry::yarn::swatch_with_path(
        &b,
        Some(s.loop_length_mm),
        stretch,
        path.as_ref(),
    )?;
    let start = std::time::Instant::now();
    let table = b.table();
    let elapsed = start.elapsed();
    let width = b.mean_width(2048, stretch);
    let mut error = [0f64; 4];
    for i in 0..=128 {
        let x = 0.75 + i as f64 / 64.;
        let a = table.sample(x as f32);
        let target = b.moments(x, b.mean_width(2048, x));
        for j in 0..4 {
            error[j] = error[j].max((a[j] - target[j]).abs() as f64);
        }
    }
    let angles: Vec<_> = b
        .fibers
        .iter()
        .map(|&f| b.angle(f, stretch).to_degrees() * b.process.sign())
        .collect();
    let length = b.reference_mm;
    let layers_report: Vec<_> = b
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            serde_json::json!({
                "layer": i + 1,
                "air_covered": l.is_air_covered(),
                "cover_input_D": l.cover_d,
                "pitch_mm": l.pitch(stretch),
                "feed_mm": length * l.feed_ratio(),
                "filament_radii_mm": l.fibers.iter().map(|&f| l.radius_at(f, stretch)).collect::<Vec<_>>(),
                "cover_angles_deg": l.fibers.iter().map(|&f| l.angle(f, stretch).to_degrees() * l.sign).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut report = serde_json::json!({
        "covering": s.covering,
        "loop_section_aspect":stitch[0].aspect,
        "spec":s,"stretch":stretch,"pitch_mm":b.pitch(stretch),"turns":length / b.pitch(1.),
        "core_radius_mm":b.core_radius/stretch.sqrt(),"filament_radii_mm":b.fibers.iter().map(|&f|b.radius_at(f,stretch)).collect::<Vec<_>>(),
        "cover_angles_deg":angles,"core_feed_mm":length/b.draft,"cover_mean_feed_mm":length*b.cover_feed_ratio(),
        "core_input_D":b.core_d,"cover_input_D":b.cover_d,"finished_reference_D":b.finished_denier(),
        "layers": layers_report,
        "mass_micrograms":b.finished_denier()*length/9.,
        "mean_projected_width_mm":width,
        "estimated_coverage_isotropic":1.-(-b.moments(stretch,width)[0] as f64/(stretch*stretch)).exp(),
        "table":table.0,"table_bytes":std::mem::size_of_val(&table),"max_abs_error":error
    });
    if let Some(average) = b.dcy_phase_average() {
        report["projection_phase_average"] = serde_json::json!(average);
    }
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    for (name, data, w, h) in [
        ("straight", &straight, 1600, 220),
        ("loop", &stitch, 800, 900),
    ] {
        obj(&out.join(format!("{name}.obj")), data).map_err(|e| e.to_string())?;
        fs::write(out.join(format!("{name}.png")), preview(data, w, h)?)
            .map_err(|e| e.to_string())?;
    }
    fs::write(
        out.join("report.json"),
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("{:?} table 9 x 4 f32 built in {elapsed:?}, max abs errors {error:?}", s.covering);
    Ok(())
}
