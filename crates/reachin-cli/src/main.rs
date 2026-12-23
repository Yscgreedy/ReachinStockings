use std::{env, fs, path::PathBuf, process::ExitCode};

use reachin_core::{PRESETS, Recipe, find_preset};
use reachin_export::export_package;

fn print_usage() {
    eprintln!("ReachinStockings CLI 0.1.0");
    eprintln!("Usage:");
    eprintln!("  reachin-cli list-presets");
    eprintln!("  reachin-cli export --preset <id> --out <dir>");
    eprintln!("  reachin-cli export --recipe <path.rsk.json> --out <dir>");
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return ExitCode::FAILURE;
    }

    match args[0].as_str() {
        "list-presets" => {
            for p in PRESETS {
                println!("{:<22} {:<14} {}", p.id, p.label, p.description);
            }
            ExitCode::SUCCESS
        }
        "export" => {
            let mut preset_id: Option<String> = None;
            let mut recipe_path: Option<PathBuf> = None;
            let mut out_dir: Option<PathBuf> = None;

            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--preset" if i + 1 < args.len() => {
                        preset_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--recipe" if i + 1 < args.len() => {
                        recipe_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--out" if i + 1 < args.len() => {
                        out_dir = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other => {
                        eprintln!("Unknown or incomplete argument: {other}");
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
            }

            let Some(out_dir) = out_dir else {
                eprintln!("Missing required --out <dir>");
                return ExitCode::FAILURE;
            };

            let recipe = if let Some(path) = recipe_path {
                match fs::read_to_string(&path).and_then(|s| {
                    Recipe::from_json(&s)
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
                }) {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("Failed to load recipe {}: {e}", path.display());
                        return ExitCode::FAILURE;
                    }
                }
            } else if let Some(id) = preset_id {
                match find_preset(&id) {
                    Some(r) => r,
                    None => {
                        eprintln!("Unknown preset: {id}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                Recipe::default()
            };

            match export_package(&recipe, &out_dir) {
                Ok(report) => {
                    println!(
                        "Exported {} files to {}",
                        report.files.len(),
                        report.out_dir.display()
                    );
                    println!(
                        "LOD0: {} tris ({} quads) | LOD1: {} tris | LOD2: {} tris",
                        report.lod0_tris, report.lod0_quads, report.lod1_tris, report.lod2_tris
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Export failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            print_usage();
            ExitCode::FAILURE
        }
    }
}
