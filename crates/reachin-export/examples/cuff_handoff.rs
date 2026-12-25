//! Versioned, offline cuff handoff proof for prepared static LOD0.
use std::{env, ffi::OsString, fs, io::{self, Write}, path::PathBuf, process::ExitCode};

use reachin_core::{ExportFitBasis, Recipe};
use reachin_export::{StaticBody, generate_static_assets};

mod cuff_handoff_report;
use cuff_handoff_report::{BodyKind, Pair, report};

const USAGE: &str = "Usage: cuff_handoff <recipe.rsk.json> \
[--mesh <source-mesh.json>] [--compare-neutral]\n\
Write a diagnostic JSON to stdout; provide caller positions/triangles explicitly for external recipes.";

struct Args {
    recipe: PathBuf,
    mesh: Option<PathBuf>,
    compare: bool,
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Args>, String> {
    let Some(recipe) = args.next() else { return Err(USAGE.into()) };
    if recipe == "--help" && args.next().is_none() {
        return Ok(None);
    }
    if recipe.to_string_lossy().starts_with("--") {
        return Err(USAGE.into());
    }
    let mut parsed = Args { recipe: recipe.into(), mesh: None, compare: false };
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--mesh") if parsed.mesh.is_none() => {
                let file = args.next().ok_or(USAGE)?;
                if file.to_string_lossy().starts_with("--") {
                    return Err(USAGE.into());
                }
                parsed.mesh = Some(file.into());
            }
            Some("--compare-neutral") if !parsed.compare => parsed.compare = true,
            _ => return Err(USAGE.into()),
        }
    }
    Ok(Some(parsed))
}

fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let Some(args) = parse(args)? else {
        println!("{USAGE}");
        return Ok(());
    };
    let recipe = Recipe::from_json(&fs::read_to_string(args.recipe)?)?;
    let mesh = args
        .mesh
        .map(|path| -> Result<_, Box<dyn std::error::Error>> {
            let root: serde_json::Value = serde_json::from_reader(io::BufReader::new(fs::File::open(path)?))?;
            let positions: Vec<[f32; 3]> = serde_json::from_value(root["positions"].clone())?;
            let indices: Vec<u32> = serde_json::from_value(root["triangle_indices"].clone())?;
            Ok((positions, indices))
        })
        .transpose()?;
    let body = || match &mesh {
        Some((positions, indices)) => StaticBody::Mesh { positions, indices },
        None => StaticBody::Bundled,
    };
    let kind = if mesh.is_some() { BodyKind::CallerMesh } else { BodyKind::Bundled };
    let actual = generate_static_assets(&recipe, body())?;
    let opposite = if args.compare && recipe.accessories.is_empty() {
        let mut r = recipe.clone();
        r.export.fit_basis = match recipe.export.fit_basis {
            ExportFitBasis::PreviewShape => ExportFitBasis::TargetNeutral,
            ExportFitBasis::TargetNeutral => ExportFitBasis::PreviewShape,
        };
        Some(generate_static_assets(&r, body()))
    } else {
        None
    };
    let pair = match opposite.as_ref() {
        Some(Ok(other)) => Pair::Opposite(other),
        Some(Err(error)) => {
            eprintln!("Opposite fit basis unavailable: {error}");
            Pair::GenerationFailed
        }
        None if args.compare => Pair::GenerationFailed,
        None => Pair::NotRequested,
    };
    let result = report(&recipe, &actual, kind, pair)?;
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &result)?;
    writeln!(stdout)?;
    Ok(())
}

fn main() -> ExitCode {
    match run(env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
