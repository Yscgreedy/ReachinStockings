//! Explicit asset delivery for the already supported V1 finite staple coupon.
//! The exported representative paths are not a full yarn or garment mesh.
use reachin_core::{
    fabric::Fabric,
    staple::{Path as FiberPath, Profile, generate},
};
use reachin_geometry::yarn::Strand;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io::{BufWriter, Write}, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    fabric: Fabric,
    profile: Profile,
    seed: u64,
    material_id: u64,
}

fn write_fiber(
    out: &mut impl Write, fiber: FiberPath, name: &str, first: &mut usize,
) -> Result<Value, String> {
    let io_error = |e: std::io::Error| e.to_string();
    let FiberPath { points_mm, diameter_um, mass_ug } = fiber;
    let rings = points_mm.len();
    let strand = Strand {
        layer: 0,
        points: points_mm,
        radius: diameter_um / 2000.,
        aspect: 1.,
    };
    writeln!(out, "o {name}\ns 1").map_err(io_error)?;
    let start = *first;
    for (k, ring) in strand.rings().enumerate() {
        for p in ring {
            if p.iter().any(|v| !v.is_finite()) {
                return Err("invalid staple ring".into());
            }
            // Strand::rings works in mm. Asset coordinates are meters.
            let [x,y,z] = p.map(|v| v / 1000.);
            writeln!(out, "v {x:.12} {y:.12} {z:.12}").map_err(io_error)?;
        }
        if k != 0 {
            for j in 0..8 {
                let a = *first - 8 + j;
                let b = *first - 8 + (j + 1) % 8;
                writeln!(out, "f {a} {b} {} {}", b + 8, a + 8).map_err(io_error)?;
            }
        }
        *first += 8;
    }
    // Flat end caps. Do not weld distinct finite paths together.
    writeln!(out, "s off").map_err(io_error)?;
    write!(out, "f").map_err(io_error)?;
    for j in (0..8).rev() { write!(out, " {}", start + j).map_err(io_error)?; }
    writeln!(out).map_err(io_error)?;
    write!(out, "f").map_err(io_error)?;
    for j in 0..8 { write!(out, " {}", *first - 8 + j).map_err(io_error)?; }
    writeln!(out).map_err(io_error)?;
    Ok(json!({
        "object": name, "diameter_um": diameter_um, "mass_ug": mass_ug,
        "centerline_points": rings, "vertices": rings * 8,
        "polygons": (rings - 1) * 8 + 2
    }))
}

/// Export the existing, explicitly authored V1 staple coupon as actual
/// renderable tube surfaces and a per-object mass ledger. Refuse existing
/// directories and validate the input before creating any asset files.
pub fn export(input: &[u8], out: &Path) -> Result<(), String> {
    const MAX_BYTES: usize = 2 * 1024 * 1024;
    if input.len() > MAX_BYTES { return Err("staple input exceeds 2 MiB".into()); }
    let doc: Input = serde_json::from_slice(input).map_err(|e| e.to_string())?;
    let coupon = generate(&doc.fabric, &doc.profile, doc.seed, doc.material_id)?;
    let source = coupon.source;
    let ground = coupon.ground_ug;
    let plating = coupon.plating_ug;
    let body_count = coupon.body.len();
    let hair_count = coupon.hairs.len();
    fs::create_dir(out).map_err(|e| format!("create {}: {e}", out.display()))?;
    let mut created = Vec::new();
    let mut create = |name: &str| -> Result<fs::File, String> {
        let path = out.join(name);
        let file = fs::File::options().write(true).create_new(true).open(&path)
            .map_err(|e| format!("create {}: {e}", path.display()))?;
        created.push(path);
        Ok(file)
    };
    let result = (|| {
        let mut obj = BufWriter::new(create("staple.obj")?);
        writeln!(obj, "# V1 derived representative staple coupon; meters, X axis, right-handed Y-up")
            .map_err(|e| e.to_string())?;
        let mut first = 1usize;
        let mut objects = Vec::with_capacity(body_count + hair_count);
        for (label, fibers) in [("body", coupon.body), ("hair", coupon.hairs)] {
            writeln!(obj, "g {label}").map_err(|e| e.to_string())?;
            for (i, fiber) in fibers.into_iter().enumerate() {
                objects.push(write_fiber(&mut obj, fiber, &format!("{label}_{i}"), &mut first)?);
            }
        }
        obj.flush().map_err(|e| e.to_string())?;
        let report = json!({
            "schema": "reachin-staple-sample-asset.v1",
            "scope": "derived_representative_straight_coupon",
            "source": source,
            "units": "m",
            "axes": "right_handed_y_up_x_yarn",
            "seed": doc.seed,
            "material_id": doc.material_id,
            "body_count": body_count,
            "hair_count": hair_count,
            "ground_ug": ground,
            "plating_ug": plating,
            "plating_geometry": false,
            "mass_semantics": "body weights include quadrature; hairs are already included in ground mass",
            "objects": objects,
        });
        let mut report_file = create("report.json")?;
        serde_json::to_writer_pretty(&mut report_file, &report).map_err(|e| e.to_string())?;
        create("source.json")?.write_all(input).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if result.is_err() {
        for path in created { let _ = fs::remove_file(path); }
        let _ = fs::remove_dir(out);
    }
    result
}
