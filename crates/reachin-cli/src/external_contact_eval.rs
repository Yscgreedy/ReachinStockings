//! Explicit V1 CLI handlers for bilateral static external-contact solving (#244)
//! and offline dynamic continuous-contact replay (#245).
//!
//! Never modifies input files and emits no stdout on error.

use reachin_export::external_contact::{MAX_INPUT_BYTES, eval_replay_json, eval_static_json};
use serde_json::Value;
use std::{fs::File, io::Read, path::Path};

fn run_json_command(
    command: &str,
    args: &[String],
    eval: fn(&[u8]) -> Result<Value, String>,
) -> Result<(), String> {
    let [flag, path] = args else {
        return Err(format!("expected {command} --input <request.json>"));
    };
    if flag != "--input" {
        return Err(format!("expected {command} --input <request.json>"));
    }
    let mut raw = Vec::new();
    File::open(Path::new(path))
        .map_err(|e| format!("cannot open {command} request: {e}"))?
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("cannot read {command} request: {e}"))?;
    if raw.len() as u64 > MAX_INPUT_BYTES {
        return Err(format!("{command} exceeds byte budget"));
    }
    let receipt = eval(&raw)?;
    let output = serde_json::to_string(&receipt).map_err(|e| e.to_string())?;
    println!("{output}");
    Ok(())
}

pub(super) fn run_static(args: &[String]) -> Result<(), String> {
    run_json_command("external-contact-static", args, eval_static_json)
}

pub(super) fn run_replay(args: &[String]) -> Result<(), String> {
    run_json_command("external-contact-replay", args, eval_replay_json)
}
