use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use reachin_core::{Recipe, find_preset};
use serde_json::{Value, json};

const ROUGHNESS: &str = "specular_roughness_override";
const WEIGHT: &str = "specular_weight_override";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stem = format!(
            "reachin-material-look-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        Self::allocate(&std::env::temp_dir(), &stem, &NEXT).unwrap()
    }

    fn allocate(parent: &Path, stem: &str, next: &AtomicU64) -> io::Result<Self> {
        loop {
            let id = next.fetch_add(1, Ordering::Relaxed);
            let root = parent.join(format!("{stem}-{id}"));
            match fs::create_dir(&root) {
                Ok(()) => return Ok(Self(root)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn material_look_scratch_allocations_are_exclusive_even_with_a_shared_clock_tick() {
    use std::{sync::Barrier, thread};

    const WORKERS: usize = 8;
    let tmp = Scratch::new();
    let next = AtomicU64::new(0);
    let stem = "identical-clock-tick";
    let existing_dir = tmp.path(&format!("{stem}-0"));
    let existing_file = tmp.path(&format!("{stem}-1"));
    fs::create_dir(&existing_dir).unwrap();
    fs::write(existing_dir.join("owner"), b"unrelated directory data").unwrap();
    fs::write(&existing_file, b"unrelated file data").unwrap();
    let ready = Barrier::new(WORKERS);

    let scratches = thread::scope(|scope| {
        (0..WORKERS)
            .map(|worker| {
                let (parent, next, ready) = (&tmp.0, &next, &ready);
                scope.spawn(move || {
                    ready.wait();
                    let scratch = Scratch::allocate(parent, stem, next).unwrap();
                    fs::write(scratch.path("owner"), [worker as u8]).unwrap();
                    scratch
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });

    let paths: BTreeSet<_> = scratches.iter().map(|scratch| scratch.0.clone()).collect();
    let expected: BTreeSet<_> = (2..2 + WORKERS)
        .map(|id| tmp.path(&format!("{stem}-{id}")))
        .collect();
    assert_eq!(paths, expected);
    assert_eq!(next.load(Ordering::Relaxed), (2 + WORKERS) as u64);
    for (worker, scratch) in scratches.iter().enumerate() {
        assert_eq!(fs::read(scratch.path("owner")).unwrap(), [worker as u8]);
    }
    drop(scratches);
    assert_eq!(
        fs::read(existing_dir.join("owner")).unwrap(),
        b"unrelated directory data"
    );
    assert_eq!(fs::read(&existing_file).unwrap(), b"unrelated file data");

    let rejected = AtomicU64::new(0);
    let Err(error) = Scratch::allocate(&existing_file, stem, &rejected) else {
        panic!("scratch allocation accepted a non-directory parent");
    };
    assert_ne!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(rejected.load(Ordering::Relaxed), 1);
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
}

fn edit(input: &Path, output: &Path, args: &[&str]) -> Output {
    cli()
        .args(["material-look", "apply", "--recipe"])
        .arg(input)
        .arg("--out")
        .arg(output)
        .args(args)
        .output()
        .unwrap()
}

fn ok(result: Output) {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn small_recipe() -> Recipe {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    recipe
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn material_look_profiles_edit_only_requested_fields_and_preserve_raw_metadata() {
    let list = cli().args(["material-look", "list"]).output().unwrap();
    assert!(list.status.success());
    let listing = String::from_utf8(list.stdout).unwrap();
    assert!(listing.contains("not measured textile calibration"));
    assert!(
        listing.contains("soft-highlight-v1")
            && listing.contains("roughness=0.50")
            && listing.contains("specular-weight=0.65")
    );
    assert!(
        listing.contains("muted-highlight-v1")
            && listing.contains("roughness=0.53")
            && listing.contains("specular-weight=0.36")
    );

    let scratch = Scratch::new();
    let input = scratch.path("original.rsk.json");
    let mut authored: Value =
        serde_json::from_str(&small_recipe().to_json_pretty().unwrap()).unwrap();
    authored["name"] = json!("user-authored recipe");
    authored["textile"]["extension"] = json!({"label":"preserve", "values":[1, null, true]});
    authored["custom_metadata"] = json!({"body":"external metadata", "revision":7});
    authored["textile"][ROUGHNESS] = json!(0.37);
    authored["textile"][WEIGHT] = Value::Null;
    authored["textile"]["coat_roughness_override"] = json!(0.27);
    authored["textile"]["anisotropy_override"] = json!(0.81);
    let raw = serde_json::to_string_pretty(&authored).unwrap();
    fs::write(&input, &raw).unwrap();

    let soft = scratch.path("soft.rsk.json");
    ok(edit(&input, &soft, &["--profile", "soft-highlight-v1"]));
    let mut expected = authored.clone();
    expected["textile"][ROUGHNESS] = json!(0.50);
    expected["textile"][WEIGHT] = json!(0.65);
    assert_eq!(read_json(&soft), expected);
    let resolved = Recipe::from_json(&fs::read_to_string(&soft).unwrap()).unwrap();
    let mut typed_expected = Recipe::from_json(&raw).unwrap();
    typed_expected.textile.specular_roughness_override = Some(0.50);
    typed_expected.textile.specular_weight_override = Some(0.65);
    assert_eq!(resolved, typed_expected);

    let muted = scratch.path("muted.rsk.json");
    ok(edit(&soft, &muted, &["--profile", "muted-highlight-v1"]));
    expected["textile"][ROUGHNESS] = json!(0.53);
    expected["textile"][WEIGHT] = json!(0.36);
    assert_eq!(read_json(&muted), expected);

    let individual = scratch.path("explicit-zero.rsk.json");
    ok(edit(&input, &individual, &["--specular-roughness", "0"]));
    let mut individual_expected = authored.clone();
    individual_expected["textile"][ROUGHNESS] = json!(0.0);
    assert_eq!(read_json(&individual), individual_expected);
    assert!(read_json(&individual)["textile"][WEIGHT].is_null());
    assert!(
        read_json(&individual)["textile"]
            .as_object()
            .unwrap()
            .contains_key(WEIGHT)
    );
    assert_eq!(
        Recipe::from_json(&fs::read_to_string(&individual).unwrap())
            .unwrap()
            .textile
            .specular_roughness_override,
        Some(0.0)
    );

    let customized = scratch.path("customized.rsk.json");
    ok(edit(
        &muted,
        &customized,
        &[
            "--specular-weight",
            "0",
            "--profile",
            "soft-highlight-v1",
            "--specular-roughness",
            "auto",
        ],
    ));
    expected["textile"]
        .as_object_mut()
        .unwrap()
        .remove(ROUGHNESS);
    expected["textile"][WEIGHT] = json!(0.0);
    assert_eq!(read_json(&customized), expected);
    let cleared = scratch.path("clear.rsk.json");
    ok(edit(&customized, &cleared, &["--specular-weight", "auto"]));
    expected["textile"].as_object_mut().unwrap().remove(WEIGHT);
    assert_eq!(read_json(&cleared), expected);
    assert_eq!(fs::read_to_string(&input).unwrap(), raw);
}

#[test]
fn material_look_rejects_invalid_or_ambiguous_inputs_without_output_mutation() {
    let scratch = Scratch::new();
    let input = scratch.path("source.rsk.json");
    let raw = small_recipe().to_json_pretty().unwrap();
    fs::write(&input, &raw).unwrap();
    let missing = scratch.path("missing.rsk.json");
    for args in [
        vec![],
        vec!["--profile", "unknown"],
        vec![
            "--profile",
            "soft-highlight-v1",
            "--profile",
            "muted-highlight-v1",
        ],
        vec!["--specular-weight", "0.3", "--specular-weight", "auto"],
        vec!["--specular-roughness", "-0.1"],
        vec!["--specular-weight", "1.1"],
        vec!["--specular-weight", "NaN"],
        vec!["--specular-weight", "1e999"],
        vec!["--specular-roughness", "inf"],
        vec!["--specular-weight"],
        vec!["--opacity", "0.4"],
        vec!["--specular-weight", "--profile"],
    ] {
        let result = edit(&input, &missing, &args);
        assert!(!result.status.success(), "unexpected success: {args:?}");
        assert!(!missing.exists());
    }
    let valid = ["--profile", "soft-highlight-v1"];
    let existing = scratch.path("existing.rsk.json");
    fs::write(&existing, b"do not overwrite").unwrap();
    assert!(!edit(&input, &existing, &valid).status.success());
    assert_eq!(fs::read(&existing).unwrap(), b"do not overwrite");
    assert!(!edit(&input, &input, &valid).status.success());
    assert_eq!(fs::read_to_string(&input).unwrap(), raw);
    let existing_dir = scratch.path("existing-dir");
    fs::create_dir(&existing_dir).unwrap();
    assert!(!edit(&input, &existing_dir, &valid).status.success());
    assert_eq!(fs::read_dir(&existing_dir).unwrap().count(), 0);
    #[cfg(unix)]
    {
        let symlink = scratch.path("symlink.rsk.json");
        std::os::unix::fs::symlink(&existing, &symlink).unwrap();
        assert!(!edit(&input, &symlink, &valid).status.success());
        assert_eq!(fs::read(&existing).unwrap(), b"do not overwrite");
        assert!(
            fs::symlink_metadata(&symlink)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    let mut invalid: Value = serde_json::from_str(&raw).unwrap();
    invalid["schema_version"] = json!("999");
    let malformed = scratch.path("bad.rsk.json");
    fs::write(&malformed, serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(!edit(&malformed, &missing, &valid).status.success());
    invalid = serde_json::from_str(&raw).unwrap();
    invalid["textile"][WEIGHT] = json!(2);
    fs::write(&malformed, serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(!edit(&malformed, &missing, &valid).status.success());
    fs::write(&malformed, b"{invalid JSON").unwrap();
    assert!(!edit(&malformed, &missing, &valid).status.success());
    assert!(!missing.exists());
    assert_eq!(fs::read_to_string(&input).unwrap(), raw);
}

fn export(input: &Path, out: &Path, extra: &[&str]) {
    ok(cli()
        .args(["export", "--recipe"])
        .arg(input)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .unwrap());
}

fn files(root: &Path, path: &Path, rows: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(path).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            files(root, &p, rows);
        } else {
            rows.push(p.strip_prefix(root).unwrap().to_owned());
        }
    }
}

fn inventory(root: &Path) -> Vec<PathBuf> {
    let mut rows = Vec::new();
    files(root, root, &mut rows);
    rows.sort();
    rows
}

fn exact_package(a: &Path, b: &Path) {
    let names = inventory(a);
    assert_eq!(names, inventory(b));
    for file in names {
        assert!(
            fs::read(a.join(&file)).unwrap() == fs::read(b.join(&file)).unwrap(),
            "changed file {file:?}"
        );
    }
}

#[test]
fn material_look_replays_through_actual_export_and_auto_recovers_legacy_bytes() {
    let scratch = Scratch::new();
    let source = scratch.path("source.rsk.json");
    let recipe = small_recipe();
    assert!(recipe.textile.specular_roughness_override.is_none());
    assert!(recipe.textile.specular_weight_override.is_none());
    fs::write(&source, recipe.to_json_pretty().unwrap()).unwrap();
    let look = scratch.path("look.rsk.json");
    ok(edit(&source, &look, &["--profile", "soft-highlight-v1"]));
    let reset = scratch.path("reset.rsk.json");
    ok(edit(
        &look,
        &reset,
        &["--specular-roughness", "auto", "--specular-weight", "auto"],
    ));
    assert_eq!(read_json(&source), read_json(&reset));

    let legacy = scratch.path("legacy");
    let restored = scratch.path("restored");
    let profiled = scratch.path("profiled");
    let manual = scratch.path("manual");
    export(&source, &legacy, &[]);
    export(&reset, &restored, &[]);
    export(&look, &profiled, &[]);
    export(
        &source,
        &manual,
        &["--specular-roughness", "0.5", "--specular-weight", "0.65"],
    );
    exact_package(&legacy, &restored);
    exact_package(&profiled, &manual);
    let orm = Path::new("textures/ORM.png");
    assert!(fs::read(legacy.join(orm)).unwrap() != fs::read(profiled.join(orm)).unwrap());
    for path in inventory(&legacy) {
        if path.starts_with("textures") && path != orm {
            assert!(
                fs::read(legacy.join(&path)).unwrap() == fs::read(profiled.join(&path)).unwrap(),
                "non-target texture changed: {path:?}"
            );
        }
    }
}

#[test]
fn material_look_preserves_opaque_numeric_lexemes_and_rejects_duplicate_edited_members() {
    let scratch = Scratch::new();
    let source = scratch.path("precise.rsk.json");
    let original = small_recipe().to_json_pretty().unwrap();
    let opaque_top = r#"{"large_id":123456789012345678901234567890123456789,"fraction":0.123456789012345678901234567890123456789,"nested":{"duplicate":1,"duplicate":2}}"#;
    let opaque_textile = r#"[99999999999999999999999999999999999,0.999999999999999999999999999999999999,{"escaped":"\u0062"}]"#;
    let raw = original
        .replacen('{', &format!("{{\n  \"opaque_top\": {opaque_top},"), 1)
        .replacen(
            "\"textile\": {",
            &format!("\"textile\": {{\n    \"opaque_textile\": {opaque_textile},"),
            1,
        );
    assert_ne!(raw, original);
    fs::write(&source, &raw).unwrap();

    let profiled = scratch.path("precise-profile.rsk.json");
    ok(edit(
        &source,
        &profiled,
        &["--profile", "soft-highlight-v1"],
    ));
    let written = fs::read_to_string(&profiled).unwrap();
    assert!(
        written.contains(opaque_top),
        "root opaque value was changed"
    );
    assert!(
        written.contains(opaque_textile),
        "textile opaque value was changed"
    );
    let typed = Recipe::from_json(&written).unwrap();
    let mut expected = Recipe::from_json(&raw).unwrap();
    expected.textile.specular_roughness_override = Some(0.50);
    expected.textile.specular_weight_override = Some(0.65);
    assert_eq!(typed, expected);

    let reset = scratch.path("precise-reset.rsk.json");
    ok(edit(
        &profiled,
        &reset,
        &["--specular-roughness", "auto", "--specular-weight", "auto"],
    ));
    let restored = fs::read_to_string(&reset).unwrap();
    assert!(restored.contains(opaque_top) && restored.contains(opaque_textile));
    assert_eq!(
        Recipe::from_json(&restored).unwrap(),
        Recipe::from_json(&raw).unwrap()
    );
    assert_eq!(fs::read_to_string(&source).unwrap(), raw);

    let bad = scratch.path("duplicates.rsk.json");
    let absent = scratch.path("must-not-create.rsk.json");
    let existing = scratch.path("must-not-overwrite.rsk.json");
    fs::write(&existing, b"keep").unwrap();
    for bad_raw in [
        original.replacen('{', r#"{"schema_version":"0.1.0","#, 1),
        original.replacen('{', r#"{"opaque":1,"opaque":2,"#, 1),
        original.replacen('{', r#"{"opaque":1,"\u006fpaque":2,"#, 1),
        original.replacen(
            r#""textile": {"#,
            r#""textile": {"specular_roughness_override":0.1,"specular_roughness_override":0.2,"#,
            1,
        ),
        original.replacen(
            r#""textile": {"#,
            r#""textile": {"opaque":1,"opaque":2,"#,
            1,
        ),
        original.replacen(
            r#""textile": {"#,
            r#""textile": {"opaque":1,"\u006fpaque":2,"#,
            1,
        ),
    ] {
        assert_ne!(bad_raw, original);
        fs::write(&bad, &bad_raw).unwrap();
        for path in [&absent, &existing] {
            let result = edit(&bad, path, &["--profile", "muted-highlight-v1"]);
            assert!(
                !result.status.success(),
                "duplicate edited member was accepted"
            );
            assert!(String::from_utf8_lossy(&result.stderr).contains("duplicate JSON member"));
        }
        assert!(!absent.exists());
        assert_eq!(fs::read(&existing).unwrap(), b"keep");
        assert_eq!(fs::read_to_string(&bad).unwrap(), bad_raw);
    }
}
