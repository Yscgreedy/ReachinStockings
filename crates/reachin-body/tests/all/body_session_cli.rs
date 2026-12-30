//! Each action runs a new process with only its explicit on-disk inputs.
#[path = "../../src/bin/session_temp/mod.rs"]
mod session_temp;

use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Case(PathBuf);

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Case {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let (dir, ()) = session_temp::claim(&std::env::temp_dir(), label, &SEQUENCE, |p| {
            fs::create_dir(p)
        })
        .unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, data: &Value) {
        fs::write(self.0.join(name), serde_json::to_vec(data).unwrap()).unwrap();
    }
    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_reachin-body-session"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
    fn fail(&self, args: &[&str], reason: &str) {
        let output = self.run(args);
        assert!(!output.status.success() && output.stdout.is_empty());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(reason), "{args:?}: {error}");
        assert!(!self.0.join("bad").exists());
    }
    fn setup(&self, index: usize) -> Value {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../../validation/body-semantic-v1/cc0_witnesses.json"
        ))
        .unwrap();
        let fixture = &fixtures[index];
        let base = &fixture["semantic"];
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/mannequins")
            .join(fixture["file"].as_str().unwrap());
        fs::copy(path, self.0.join("body.obj")).unwrap();
        self.write(
            "host",
            &json!({"source":base["source"],"input":{"orientation":"y_up_positive_z","units":"m"}}),
        );
        self.write("base", base);
        self.write("empty", &json!([]));
        base.clone()
    }
}

fn edit(base: &Value, i: usize, from: u32, expected: &Value) -> Value {
    let marker = &base["markers"][i];
    let mut replacement = marker["witness"].clone();
    replacement["record_id"] = json!(format!("author-{i}"));
    json!({"version":1,"source":base["source"],"from_revision":from,"to_revision":from+1,
        "record_id":format!("edit-{i}"),
        "change":{"target":"marker","id":marker["id"],"expected":expected,"replacement":replacement}})
}

const SAVE: &[&str] = &["save", "body.obj", "host", "base", "empty", "saved"];
const OPEN: &[&str] = &["reopen", "body.obj", "host", "saved"];
const APPEND: &[&str] = &["append", "body.obj", "host", "saved", "edits", "bad"];

#[test]
fn cc0_save_reopen_append_independent_sides_and_relocate() {
    for i in 0..3 {
        let c = Case::new("cc0");
        let doc = c.setup(i);
        let mut base = doc.clone();
        let missing = json!({"kind":"unknown","reason":"not_annotated"});
        base["markers"][3]["witness"] = missing.clone();
        c.write("base", &base);
        c.fail(SAVE, "Knee");
        assert!(!c.0.join("saved").exists());
        let left = edit(&doc, 3, 1, &missing);
        c.write("left", &json!([left]));
        let first = c.ok(&["save", "body.obj", "host", "base", "left", "saved"]);
        assert_eq!(first, c.ok(OPEN));
        assert_eq!(first["document"]["semantic_revision"], 2);
        assert_eq!(
            first["document"]["markers"][3]["witness"]["record_id"],
            "author-3"
        );
        assert_eq!(first["document"]["markers"][15], doc["markers"][15]);
        let original = c.read("saved");
        let right = edit(&doc, 15, 2, &doc["markers"][15]["witness"]);
        c.write("right", &json!([right]));
        let second = c.ok(&["append", "body.obj", "host", "saved", "right", "next"]);
        assert_eq!(second["correction_ids"], json!(["edit-3", "edit-15"]));
        assert_eq!(second["document"]["semantic_revision"], 3);
        assert_eq!(
            second["document"]["markers"][3],
            first["document"]["markers"][3]
        );
        assert_eq!(
            second["document"]["markers"][15]["witness"]["record_id"],
            "author-15"
        );
        let session: Value = serde_json::from_slice(&c.read("next")).unwrap();
        assert_eq!(session["base"]["markers"][3]["witness"], missing);
        assert_eq!(session["corrections"], json!([left, right]));
        c.fail(
            &["append", "body.obj", "host", "saved", "right", "saved"],
            "publish new session",
        );
        assert_eq!(c.read("saved"), original);
        fs::rename(c.0.join("body.obj"), c.0.join("moved.OBJ")).unwrap();
        for name in ["base", "left", "right", "saved"] {
            fs::remove_file(c.0.join(name)).unwrap();
        }
        assert_eq!(second, c.ok(&["reopen", "moved.OBJ", "host", "next"]));
    }
}

#[test]
fn refuse_wrong_references_stale_edits_and_incomplete_history() {
    let c = Case::new("negative");
    let doc = c.setup(0);
    c.ok(SAVE);
    c.fail(
        &["reopen", "missing.obj", "host", "saved"],
        "read missing.obj",
    );
    c.fail(&["reopen", "body.obj", "missing", "saved"], "read missing");
    c.fail(&["reopen", "body.obj", "host", "missing"], "read missing");
    let mut mesh = c.read("body.obj");
    mesh.extend(b"\n# same geometry, new bytes\n");
    fs::write(c.0.join("changed.obj"), mesh).unwrap();
    c.fail(
        &["reopen", "changed.obj", "host", "saved"],
        "SHA-256 mismatch",
    );
    let mut host: Value = serde_json::from_slice(&c.read("host")).unwrap();
    host["source"]["neutral_pose_revision"] = json!(2);
    c.write("other", &host);
    c.fail(
        &["reopen", "body.obj", "other", "saved"],
        "identity mismatch",
    );
    host["input"]["units"] = json!("cm");
    c.write("other", &host);
    c.fail(&["reopen", "body.obj", "other", "saved"], "axes or units");
    let edit1 = edit(&doc, 3, 1, &doc["markers"][3]["witness"]);
    let mut invalid = edit1.clone();
    invalid["change"]["replacement"]["source_position"][0] = json!(0.111111);
    c.write("edits", &json!([invalid]));
    c.fail(APPEND, "surface vertex");
    invalid["change"]["replacement"]["source_position"][0] = json!(-0.111111);
    c.write("edits", &json!([invalid]));
    c.fail(APPEND, "sagittal plane");
    c.write("edits", &json!([edit1]));
    c.ok(&["append", "body.obj", "host", "saved", "edits", "next"]);
    c.fail(
        &["append", "body.obj", "host", "next", "edits", "bad"],
        "duplicate correction ID",
    );
    invalid["record_id"] = json!("new-id");
    c.write("edits", &json!([invalid]));
    c.fail(
        &["append", "body.obj", "host", "next", "edits", "bad"],
        "stale",
    );
    let mut next: Value = serde_json::from_slice(&c.read("next")).unwrap();
    next["corrections"] = json!([]);
    c.write("saved", &next);
    c.fail(OPEN, "incomplete correction history");
    c.fail(APPEND, "incomplete correction history");
    next["version"] = json!(2);
    c.write("saved", &next);
    c.fail(OPEN, "unsupported body session version");
    let duplicate = String::from_utf8(c.read("next"))
        .unwrap()
        .replacen('{', "{\"version\":1,", 1);
    fs::write(c.0.join("saved"), duplicate).unwrap();
    c.fail(OPEN, "duplicate field");
}

#[test]
fn transformed_asymmetric_glb_reopens_corrected_vertex_in_imported_metres() {
    use reachin_body::{BodyProfile, ImportedBodyMesh};
    let c = Case::new("glb");
    let mut base = c.setup(0);
    let mesh = ImportedBodyMesh::from_file(&c.0.join("body.obj")).unwrap();
    let (vertices, _, indices, _, _) = mesh.preview_mesh_override().unwrap();
    // Stretch anatomical left only. Convert to translated Z-up centimetres.
    let raw = |[x, y, z]: [f64; 3]| {
        [
            12. + if x > 0. { 108. * x } else { 100. * x },
            2. - 100. * z,
            100. * y - 18.,
        ]
    };
    let mut bin = vec![];
    for &i in &indices {
        for v in raw(vertices[i as usize].as_dvec3().to_array()) {
            bin.extend((v as f32).to_le_bytes());
        }
    }
    let mut scene = serde_json::to_vec(&json!({
        "asset":{"version":"2.0"},"buffers":[{"byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteLength":bin.len()}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":indices.len(),"type":"VEC3"}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"translation":[3,4,5]}]
    }))
    .unwrap();
    while !scene.len().is_multiple_of(4) {
        scene.push(b' ');
    }
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend(((28 + scene.len() + bin.len()) as u32).to_le_bytes());
    for (kind, chunk) in [(b"JSON", scene), (b"BIN\0", bin)] {
        glb.extend((chunk.len() as u32).to_le_bytes());
        glb.extend(kind);
        glb.extend(chunk);
    }
    fs::write(c.0.join("body.glb"), glb).unwrap();
    base["source"]["mesh_id"] = json!("warped-cc0");
    base["frame"] = json!({"units":"cm","handedness":"right_handed","origin":[12,2,-18],
        "toward_left":[1,0,0],"up":[0,0,1],"forward":[0,-1,0]});
    c.write(
        "host",
        &json!({"source":base["source"],"input":{"orientation":"z_up_negative_y","units":"cm"}}),
    );
    let mut expected = vec![];
    for marker in base["markers"].as_array_mut().unwrap() {
        let pos = &mut marker["witness"]["source_position"];
        let [x, y, z]: [f64; 3] = serde_json::from_value(pos.clone()).unwrap();
        *pos = json!(raw([x, y, z]));
        expected.push([
            (if x > 0. { 1.08 * x } else { x }) - 0.04 * 0.21927,
            y,
            z - 0.02,
        ]);
    }
    let mut wrong = base["markers"][3]["witness"].clone();
    wrong["source_position"][0] = json!(wrong["source_position"][0].as_f64().unwrap() + 0.1);
    c.write("fix", &json!([edit(&base, 3, 1, &wrong)]));
    base["markers"][3]["witness"] = wrong;
    c.write("base", &base);
    c.fail(
        &["save", "body.glb", "host", "base", "empty", "bad"],
        "surface vertex",
    );
    let saved = c.ok(&["save", "body.glb", "host", "base", "fix", "saved"]);
    let reopened = c.ok(&["reopen", "body.glb", "host", "saved"]);
    assert_eq!(saved, reopened);
    assert_eq!(saved["triangle_count"], indices.len() / 3);
    let markers = saved["imported_markers"].as_array().unwrap();
    assert_eq!(markers.len(), 16);
    let mut max_error = 0.0_f64;
    for (i, (marker, p)) in markers.iter().zip(expected).enumerate() {
        assert_eq!(marker["id"], base["markers"][i]["id"]);
        let actual: [f64; 3] = serde_json::from_value(marker["position_m"].clone()).unwrap();
        max_error =
            max_error.max(glam::DVec3::from_array(actual).distance(glam::DVec3::from_array(p)));
    }
    eprintln!("GLB max marker error {max_error:e} m across 16 witnesses");
    assert!(max_error <= 1e-5);
}

#[test]
fn reused_pid_skips_foreign_files_and_directories_and_propagates_other_errors() {
    let c = Case::new("reuse");
    let seq = AtomicUsize::new(0);
    let pid = std::process::id();
    let stale_file = c.0.join(format!(".body-session-save-{pid}-0.tmp"));
    fs::write(&stale_file, b"foreign file").unwrap();
    session_temp::publish(&c.0.join("saved"), b"new", &seq).unwrap();
    assert_eq!(seq.load(Ordering::Relaxed), 2);
    assert_eq!(fs::read(&stale_file).unwrap(), b"foreign file");
    assert_eq!(c.read("saved"), b"new");
    #[cfg(unix)]
    assert!(!c.0.join(format!(".body-session-save-{pid}-1.tmp")).exists());

    let stale_dir = c.0.join(format!(".body-session-case-{pid}-2.tmp"));
    fs::create_dir(&stale_dir).unwrap();
    fs::write(stale_dir.join("keep"), b"foreign directory").unwrap();
    let (fresh, ()) = session_temp::claim(&c.0, "case", &seq, |p| fs::create_dir(p)).unwrap();
    assert_ne!(fresh, stale_dir);
    drop(Case(fresh));
    assert_eq!(
        fs::read(stale_dir.join("keep")).unwrap(),
        b"foreign directory"
    );
    assert_eq!(seq.load(Ordering::Relaxed), 4);

    let missing = c.0.join("missing");
    let error = session_temp::publish(&missing.join("out"), b"bytes", &seq).unwrap_err();
    assert!(error.contains("stage session"));
    assert_eq!(seq.load(Ordering::Relaxed), 5);
    let error = session_temp::claim(&missing, "case", &seq, |p| fs::create_dir(p)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(seq.load(Ordering::Relaxed), 6);
}

#[test]
fn concurrent_publish_has_one_winner_and_never_replaces_it() {
    let c = Case::new("concurrent");
    let out = c.0.join("saved");
    let seq = AtomicUsize::new(0);
    let barrier = std::sync::Barrier::new(2);
    let publish = |value: &[u8]| {
        barrier.wait();
        session_temp::publish(&out, value, &seq)
    };
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| publish(b"first"));
        let b = publish(b"second");
        (a.join().unwrap(), b)
    });
    assert_ne!(a.is_ok(), b.is_ok());
    assert!(
        a.as_ref()
            .err()
            .or(b.as_ref().err())
            .unwrap()
            .contains("publish new session")
    );
    let expected: &[u8] = if a.is_ok() { b"first" } else { b"second" };
    assert_eq!(c.read("saved"), expected);
    assert_eq!(seq.load(Ordering::Relaxed), 2);
}
