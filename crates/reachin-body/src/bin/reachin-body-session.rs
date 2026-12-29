//! File-backed neutral annotation replay. Every output is a new snapshot.
mod session_temp;

use reachin_body::{
    ImportedBodyMesh,
    metahuman::SemanticBody,
    semantic::{BodySemanticV1, Correction, NeutralAsset},
};
use reachin_core::ExternalBodyInput;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet, env, fs, path::Path, process::ExitCode, sync::atomic::AtomicUsize,
};

const USAGE: &str = "reachin-body-session save BODY HOST BASE EDITS OUT
reachin-body-session reopen BODY HOST SESSION
reachin-body-session append BODY HOST SESSION EDITS OUT
BODY is an explicit OBJ or GLB. Other files are JSON. OUT must be new.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Host {
    source: NeutralAsset,
    input: ExternalBodyInput,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    version: u32,
    mesh_sha256: String,
    input: ExternalBodyInput,
    base: BodySemanticV1,
    corrections: Vec<Correction>,
    final_revision: u32,
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))
}

fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

// Read typed JSON first so duplicate fields are never collapsed by Value.
// Serde structs also accept positional arrays. Require named wrapper fields,
// as the existing V1 readers already do for the base and every correction.
fn named<T: DeserializeOwned>(bytes: &[u8], fields: &[&str]) -> Result<T, String> {
    let result = parse(bytes)?;
    let wire: Value = parse(bytes)?;
    if !fields.iter().all(|&key| wire[key].is_object()) {
        return Err("expected named JSON objects".into());
    }
    Ok(result)
}

impl Session {
    fn reopen(bytes: &[u8]) -> Result<Self, String> {
        let session: Self = named(bytes, &["input", "base"])?;
        if session.version != 1 {
            return Err("unsupported body session version".into());
        }
        Ok(session)
    }

    fn bind(&self, host: &Host, path: &Path, bytes: &[u8]) -> Result<SemanticBody, String> {
        if host.input != self.input {
            return Err("host axes or units changed".into());
        }
        if self.mesh_sha256 != digest(bytes) {
            return Err("mesh SHA-256 mismatch: restore the exact source file".into());
        }
        let mut ids = HashSet::new();
        for edit in &self.corrections {
            if !ids.insert(&edit.record_id) {
                return Err(format!("duplicate correction ID {}", edit.record_id));
            }
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let body = match ext.to_ascii_lowercase().as_str() {
            "obj" => ImportedBodyMesh::from_obj_with_input(
                std::str::from_utf8(bytes).map_err(|e| e.to_string())?,
                Some(self.input),
            )?,
            "glb" => ImportedBodyMesh::from_glb_with_input(bytes, Some(self.input))?,
            _ => return Err("expected .obj or .glb body".into()),
        };
        let bound = SemanticBody::from_imported(body, &host.source, &self.base, &self.corrections)?;
        if bound.document().input().semantic_revision != self.final_revision {
            return Err("final revision mismatch: incomplete correction history".into());
        }
        Ok(bound)
    }
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--help" {
        println!("{USAGE}");
        return Ok(());
    }
    let [op, body, host, source, rest @ ..] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let output = match (op.to_str(), rest) {
        (Some("save" | "append"), [edits, out]) => Some((Path::new(edits), Path::new(out))),
        (Some("reopen"), []) => None,
        _ => return Err(USAGE.into()),
    };
    let body = Path::new(body);
    let host: Host =
        named(&read(Path::new(host))?, &["source", "input"]).map_err(|e| format!("host: {e}"))?;
    let mesh = read(body)?;
    let original = read(Path::new(source))?;
    let mut session = if op == "save" {
        let base: BodySemanticV1 = parse(&original).map_err(|e| format!("base: {e}"))?;
        Session {
            version: 1,
            mesh_sha256: digest(&mesh),
            input: host.input,
            final_revision: base.input().semantic_revision,
            base,
            corrections: vec![],
        }
    } else {
        Session::reopen(&original).map_err(|e| format!("session: {e}"))?
    };

    let bound = if let Some((edits, out)) = output {
        if op == "append" {
            // Never let a later edit hide an invalid saved snapshot.
            session.bind(&host, body, &mesh)?;
        }
        let changes: Vec<Correction> = parse(&read(edits)?).map_err(|e| format!("edits: {e}"))?;
        if let Some(last) = changes.last() {
            session.final_revision = last.to_revision;
        } else if op == "append" {
            return Err("append requires at least one correction".into());
        }
        session.corrections.extend(changes);
        let encoded = serde_json::to_vec_pretty(&session).map_err(|e| e.to_string())?;
        // Certify exactly the representation that the next process will read.
        let reopened = Session::reopen(&encoded)?;
        let checked = reopened.bind(&host, body, &mesh)?;
        static STAGING_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        session_temp::publish(out, &encoded, &STAGING_SEQUENCE)?;
        checked
    } else {
        session.bind(&host, body, &mesh)?
    };
    let imported: Vec<_> = bound
        .document()
        .input()
        .markers
        .iter()
        .map(|m| json!({"id":m.id,"position_m":bound.position_m(m.id)}))
        .collect();
    println!(
        "{}",
        json!({
            "mesh_sha256":session.mesh_sha256,
            "correction_ids":session.corrections.iter().map(|e|&e.record_id).collect::<Vec<_>>(),
            "document":bound.document(),
            "imported_markers":imported,
            "vertex_count":bound.body().vertex_count(),
            "triangle_count":bound.body().triangle_count(),
        })
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
