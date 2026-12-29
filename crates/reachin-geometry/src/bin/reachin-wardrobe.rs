//! Replay independent CPU previews. This tool never exports fitted layers.
use reachin_core::{wardrobe::Wardrobe, wardrobe_replay::Session};
use reachin_geometry::wardrobe_cache::PreviewCache;
use serde::Serialize;
use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "Usage: reachin-wardrobe from-recipe <design.rsk.json>\n       reachin-wardrobe replay <history.json>\n       reachin-wardrobe single-recipe <history.json>\nReplay reports independent CPU LOD0 previews and same-process cache reuse. No layer fitting.";
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_COMMANDS: usize = 128;
const MAX_PIECES: usize = 16;

fn read(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_BYTES {
        return Err(format!("history exceeds {MAX_BYTES} bytes"));
    }
    Ok(text)
}

#[derive(Serialize)]
struct Step {
    visible_inner_to_outer: Vec<String>,
    hits: Vec<String>,
    generated: Vec<String>,
    generation_count: usize,
    composition_hit: bool,
    lod0_sha256: String,
}

fn render(cache: &mut PreviewCache, session: &Session) -> Result<Step, String> {
    if session.wardrobe().inner_to_outer().count() > MAX_PIECES {
        return Err(format!("preview exceeds {MAX_PIECES} pieces"));
    }
    let result = cache.render(session)?;
    Ok(Step {
        visible_inner_to_outer: result
            .frame
            .layers
            .iter()
            .map(|(id, _)| id.clone())
            .collect(),
        hits: result.hits,
        generation_count: result.generated.len(),
        generated: result.generated,
        composition_hit: result.composition_hit,
        lod0_sha256: result.frame.sha256.clone(),
    })
}

fn replay(path: &Path, text: &str, validated: &Session) -> Result<String, String> {
    let (initial, commands) = validated.replay_inputs();
    let mut cache = PreviewCache::default();
    let mut current = Session::new(initial.clone());
    let start = render(&mut cache, &current).map_err(|e| format!("initial: {e}"))?;
    let mut steps = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        current.apply(command.clone())?;
        steps.push(render(&mut cache, &current).map_err(|e| format!("commands[{index}]: {e}"))?);
    }

    // Actually reopen the file. Never describe a concurrent edit as a warm replay.
    let reread = read(path)?;
    if reread != text {
        return Err("history changed during replay".into());
    }
    let reopened = Session::from_json_with_command_limit(&reread, MAX_COMMANDS)?;
    let warm = render(&mut cache, &reopened)?;
    if !warm.composition_hit
        || warm.generation_count != 0
        || warm.lod0_sha256 != steps.last().unwrap_or(&start).lod0_sha256
    {
        return Err("reopened history did not reuse the final preview".into());
    }
    serde_json::to_string_pretty(&serde_json::json!({
        "wardrobe_preview_report_version": 1,
        "cache_scope": "process",
        "output": "independent_lod0",
        "initial": start,
        "commands": steps,
        "reopened": warm
    }))
    .map_err(|e| e.to_string())
}

fn run() -> Result<String, String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if let [flag] = args.as_slice()
        && (flag == "--help" || flag == "-h")
    {
        return Ok(USAGE.into());
    }
    let [mode, file] = args.as_slice() else {
        return Err(USAGE.into());
    };
    if mode != "replay" && mode != "single-recipe" && mode != "from-recipe" {
        return Err(USAGE.into());
    }
    let path = Path::new(file);
    let process = || {
        let text = read(path)?;
        if mode == "from-recipe" {
            let history =
                Session::new(Wardrobe::migrate_json("design", &text)?).to_json_pretty()?;
            if history.len() as u64 > MAX_BYTES {
                return Err("migrated history exceeds replay size limit".into());
            }
            return Ok(history);
        }
        let session = Session::from_json_with_command_limit(&text, MAX_COMMANDS)?;
        if mode == "single-recipe" {
            return session.single_recipe_json();
        }
        replay(path, &text, &session)
    };
    process().map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    match run().and_then(|s| {
        io::stdout()
            .write_all(s.as_bytes())
            .map_err(|e| e.to_string())
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("reachin-wardrobe: {e}");
            ExitCode::FAILURE
        }
    }
}
