//! Freeze raw neutral toe geometry for the read-only #118A metrology tool.
//! The OBJ files are QA snapshots of the generator, not engineering exports.
use reachin_body::BodySource;
use reachin_core::{BuiltinMannequin, CutType, Recipe};
use reachin_geometry::{GeneratedMesh, generate_stocking_assets_for_body};
use std::{
    env, fs,
    io::{self, BufWriter, Write},
    path::Path,
};

fn dump(path: &Path, mesh: &GeneratedMesh) -> io::Result<()> {
    let mut out = BufWriter::new(fs::File::create_new(path)?);
    for vertex in &mesh.vertices {
        let [x, y, z] = vertex.position.map(f64::from);
        // Preserve original f32 coordinates in a f64 parser.
        writeln!(out, "v {x} {y} {z}")?;
    }
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        writeln!(out, "f {} {} {}", a + 1, b + 1, c + 1)?;
    }
    out.flush()
}

fn suite(root: &Path, contact: bool) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir(root)?;
    for (id, mannequin, source_obj) in [
        (
            "standard",
            BuiltinMannequin::Cc0FemaleStandard,
            "cc0_female_lower.obj",
        ),
        (
            "generic",
            BuiltinMannequin::Cc0FemaleGeneric,
            "cc0_female_generic_lower.obj",
        ),
        (
            "athletic",
            BuiltinMannequin::Cc0FemaleAthletic,
            "cc0_female_athletic_lower.obj",
        ),
    ] {
        let path = root.join(id);
        fs::create_dir(&path)?;
        let body = BodySource::Bundled(mannequin).load()?;
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.open_toe = false;
        recipe.silhouette.s_end = 0.90;
        recipe.silhouette.thigh_squish = 0.0;
        let assets = if contact {
            let (assets, report) =
                reachin_geometry::toe_contact::generate_with_toe_contact(&recipe, body.as_ref());
            eprintln!("{id}: {report:?}");
            fs::write(path.join("toe-contact.txt"), format!("{report:#?}"))?;
            assets
        } else {
            generate_stocking_assets_for_body(&recipe, body.as_ref())
        };
        dump(&path.join("body.obj"), &assets.body_preview)?;
        for (lod, sock) in [&assets.lod0, &assets.lod1, &assets.lod2]
            .into_iter()
            .enumerate()
        {
            dump(&path.join(format!("stocking-lod{lod}.obj")), sock)?;
        }
        fs::write(path.join("recipe.rsk.json"), recipe.to_json_pretty()?)?;

        // Historical global-axis band, deliberately not an anatomical region.
        // #117 will supply local frames for rotated or asymmetrical feet.
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for v in &assets.body_preview.vertices {
            min_y = min_y.min(v.position[1]);
            max_y = max_y.max(v.position[1]);
        }
        let height = max_y - min_y;
        let mut out = BufWriter::new(fs::File::create_new(path.join("regions.json"))?);
        writeln!(
            out,
            "{{\"schema\":1,\"units\":\"m\",\"fixture\":\"{id}\",\"source_obj\":\"{source_obj}\",\"pose\":\"neutral_unskinned\",\"regions\":["
        )?;
        let sides = [("left_forefoot", 1.0f32), ("right_forefoot", -1.0)];
        for (i, (label, side)) in sides.into_iter().enumerate() {
            let (mut z_heel, mut z_toe) = (f32::INFINITY, f32::NEG_INFINITY);
            for v in &assets.body_preview.vertices {
                let [x, y, z] = v.position;
                if side * x > 0.005 && y < min_y + 0.10 * height {
                    z_heel = z_heel.min(z);
                    z_toe = z_toe.max(z);
                }
            }
            if z_toe - z_heel < 0.12 || !z_toe.is_finite() || !z_heel.is_finite() {
                return Err(format!("{id}/{label}: no usable global-axis foot band").into());
            }
            let z_floor = f64::from(z_heel + 0.66 * (z_toe - z_heel) + 0.001);
            let y_ceiling = f64::from(min_y + 0.11 * height);
            let side_limit = f64::from(0.005f32);
            let (x0, x1) = if side > 0.0 {
                (side_limit, 3.0)
            } else {
                (-3.0, -side_limit)
            };
            let comma = if i == 0 { "," } else { "" };
            writeln!(
                out,
                "{{\"name\":\"{label}\",\"min\":[{x0},-3,{z_floor}],\"max\":[{x1},{y_ceiling},3]}}{comma}"
            )?;
        }
        writeln!(out, "]}}")?;
        out.flush()?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 2 && !(args.len() == 3 && args[2] == "--contact") {
        return Err("usage: toe_gap_inputs <new-output-directory> [--contact]".into());
    }
    suite(Path::new(&args[1]), args.len() == 3)
}
