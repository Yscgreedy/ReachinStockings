use reachin_core::{
    Recipe, find_preset,
    leg_override::{EditCommand, FieldEdit, LegSide, SideState},
    product::ProductDocument,
    wardrobe::{Scope, Wardrobe},
    wardrobe_replay::{Command::*, Session},
};
use reachin_geometry::wardrobe_cache::PreviewCache;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const BLACK: &str = "sheer_20d_black";

fn design(name: &str) -> ProductDocument {
    ProductDocument::from_recipe(name, find_preset(name).unwrap()).unwrap()
}
fn start(product: ProductDocument) -> Session {
    Session::new(Wardrobe::new(product, "a", Scope::Both).unwrap())
}

struct Scratch {
    root: PathBuf,
    input: Option<PathBuf>,
}

impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self::claim(&std::env::temp_dir(), &NEXT)
    }

    fn candidate(parent: &Path, n: usize) -> PathBuf {
        parent.join(format!("wardrobe-{}-{n}", std::process::id()))
    }

    fn claim(parent: &Path, next: &AtomicUsize) -> io::Result<Self> {
        loop {
            let root = Self::candidate(parent, next.fetch_add(1, Ordering::Relaxed));
            match fs::create_dir(&root) {
                Ok(()) => return Ok(Self { root, input: None }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn write_input(&mut self, text: &str) -> io::Result<PathBuf> {
        let path = self.root.join("input.json");
        let mut file = fs::File::create_new(&path)?;
        self.input = Some(path.clone());
        file.write_all(text.as_bytes())?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(path) = &self.input {
            let _ = fs::remove_file(path);
        }
        // Never recurse into unexpected entries.
        let _ = fs::remove_dir(&self.root);
    }
}

fn invoke(mode: &str, text: &str) -> Output {
    let mut scratch = Scratch::new().unwrap();
    let path = scratch.write_input(text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_reachin-wardrobe"))
        .arg(mode)
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    output
}
fn reject(mode: &str, text: &str, expected: &str) {
    let out = invoke(mode, text);
    let error = String::from_utf8(out.stderr).unwrap();
    println!("{mode} rejected: {error}");
    assert!(
        !out.status.success() && out.stdout.is_empty() && error.contains(expected),
        "{error}"
    );
}
fn check(case: &str, s: &Session) -> Value {
    let text = s.to_json_pretty().unwrap();
    assert!(Recipe::from_json(&text).is_err());
    let output = invoke("replay", &text);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let second = invoke("replay", &text);
    assert!(second.status.success());
    assert_eq!(output.stdout, second.stdout);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    println!("{case} {report}");
    assert_eq!(report["cache_scope"], "process");
    assert_eq!(report["output"], "independent_lod0");
    assert_eq!(
        report["commands"].as_array().unwrap().len(),
        s.replay_inputs().1.len()
    );
    let cold = PreviewCache::default().render(s).unwrap();
    let warm = &report["reopened"];
    assert_eq!(warm["lod0_sha256"], cold.frame.sha256);
    assert_eq!(warm["composition_hit"], true);
    assert_eq!(warm["generation_count"], 0);
    assert_eq!(warm["hits"], warm["visible_inner_to_outer"]);
    assert_eq!(report["initial"]["composition_hit"], false);
    assert_eq!(report["initial"]["generated"], json!(["a"]));
    report
}
fn copy(s: &mut Session) {
    s.apply(Copy {
        source: "a".into(),
        id: "b".into(),
    })
    .unwrap();
}
fn add(s: &mut Session, name: &str) {
    s.apply(Add {
        id: "b".into(),
        scope: Scope::Both,
        template: Box::new(design(name)),
    })
    .unwrap();
}
#[test]
fn single_and_duplicate() {
    let mut s = start(design(BLACK));
    let one = check("single", &s);
    let legacy = invoke("single-recipe", &s.to_json_pretty().unwrap());
    assert!(legacy.status.success());
    assert_eq!(
        legacy.stdout,
        design(BLACK).to_recipe_json().unwrap().as_bytes()
    );
    reject(
        "replay",
        std::str::from_utf8(&legacy.stdout).unwrap(),
        "wardrobe_replay_version",
    );
    copy(&mut s);
    let pair = check("duplicate", &s);
    assert_eq!(pair["initial"], one["initial"]);
    assert_eq!(pair["commands"][0]["hits"], json!(["a", "b"]));
    assert_eq!(pair["commands"][0]["generation_count"], 0);
    assert_ne!(
        one["reopened"]["lod0_sha256"],
        pair["reopened"]["lod0_sha256"]
    );
    reject(
        "single-recipe",
        &s.to_json_pretty().unwrap(),
        "legacy Recipe",
    );
}
#[test]
fn add_order_hide_and_restore() {
    let mut s = start(design("sheer_nude_10d"));
    add(&mut s, "fishnet_thigh_high");
    let report = check("nude-net", &s);
    assert_eq!(report["commands"][0]["hits"], json!(["a"]));
    assert_eq!(report["commands"][0]["generated"], json!(["b"]));
    let mut s = start(design(BLACK));
    add(&mut s, "white_lace_bridal");
    s.apply(Reorder {
        inner_to_outer: vec!["b".into(), "a".into()],
    })
    .unwrap();
    s.apply(Visibility {
        id: "b".into(),
        visible: false,
    })
    .unwrap();
    reject(
        "single-recipe",
        &s.to_json_pretty().unwrap(),
        "legacy Recipe",
    );
    s.apply(Visibility {
        id: "b".into(),
        visible: true,
    })
    .unwrap();
    let r = check("black-white", &s);
    let steps = &r["commands"];
    assert_ne!(steps[0]["lod0_sha256"], steps[1]["lod0_sha256"]);
    assert_eq!(steps[1]["visible_inner_to_outer"], json!(["b", "a"]));
    assert_eq!(steps[2]["visible_inner_to_outer"], json!(["a"]));
    assert_eq!(steps[2]["lod0_sha256"], r["initial"]["lod0_sha256"]);
    assert_eq!(steps[3]["lod0_sha256"], steps[1]["lod0_sha256"]);
    for i in 1..=3 {
        assert_eq!(steps[i]["hits"], steps[i]["visible_inner_to_outer"]);
        assert_eq!(steps[i]["generation_count"], 0);
        assert_eq!(steps[i]["composition_hit"], false);
    }
}
#[test]
fn edit_only_second_instance() {
    let mut recipe = find_preset(BLACK).unwrap();
    recipe.silhouette.cut_type = reachin_core::CutType::OverKnee;
    recipe.silhouette.s_end = 0.62;
    recipe.export.fit_basis = reachin_core::ExportFitBasis::TargetNeutral;
    let mut s = start(ProductDocument::from_recipe(BLACK, recipe).unwrap());
    copy(&mut s);
    s.apply(Leg {
        id: "b".into(),
        edit: Box::new(EditCommand::Set {
            side: LegSide::Right,
            edit: FieldEdit::State {
                value: SideState::Disabled,
            },
        }),
    })
    .unwrap();
    let r = check("side-edit", &s);
    assert_eq!(r["commands"][1]["hits"], json!(["a"]));
    assert_eq!(r["commands"][1]["generated"], json!(["b"]));
    assert_ne!(
        r["commands"][0]["lod0_sha256"],
        r["commands"][1]["lod0_sha256"]
    );
}
#[test]
fn invalid_history_has_no_partial_report() {
    let s = start(design(BLACK));
    let mut h: Value = serde_json::from_str(&s.to_json_pretty().unwrap()).unwrap();
    h["commands"] = json!([{"op":"remove","id":"missing"}]);
    reject("replay", &h.to_string(), "commands[0]");
    h["commands"][0]["unknown"] = json!(1);
    reject("replay", &h.to_string(), "unknown");
    h["commands"] = Value::Array(vec![json!({"op":"remove","id":"missing"}); 129]);
    reject("replay", &h.to_string(), "128 commands");
    h["commands"] = json!([]);
    h["initial"]["pieces"][0]["product"]["revision"] = json!(999);
    reject("replay", &h.to_string(), "pieces[0].product");
}

#[test]
fn migrate_single_recipe_and_refuse_histories_as_recipes() {
    let text = design(BLACK).to_recipe_json().unwrap();
    let migrated = invoke("from-recipe", &text);
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let history = String::from_utf8(migrated.stdout).unwrap();
    let s = Session::from_json(&history).unwrap();
    assert!(s.wardrobe().piece("design/piece").is_some());
    let restored = invoke("single-recipe", &history);
    assert!(restored.status.success());
    assert_eq!(restored.stdout, text.as_bytes());
    let mut pair = start(design(BLACK));
    copy(&mut pair);
    reject(
        "from-recipe",
        &pair.to_json_pretty().unwrap(),
        "legacy Recipe",
    );
}

#[test]
fn unsupported_intermediate_step_and_limits_produce_no_report() {
    use reachin_core::leg_override::Field;
    let mut s = start(design(BLACK));
    s.apply(Leg {
        id: "a".into(),
        edit: Box::new(EditCommand::Set {
            side: LegSide::Left,
            edit: FieldEdit::Pattern {
                value: Field::Disabled {},
            },
        }),
    })
    .unwrap();
    s.apply(Leg {
        id: "a".into(),
        edit: Box::new(EditCommand::RestoreSide {
            side: LegSide::Left,
        }),
    })
    .unwrap();
    // The final design is supported, but step zero must not silently disappear.
    reject(
        "replay",
        &s.to_json_pretty().unwrap(),
        "commands[0]: pieces[a]",
    );
    let mut crowded = start(design(BLACK));
    for n in 1..=16 {
        crowded
            .apply(Copy {
                source: "a".into(),
                id: format!("piece-{n}"),
            })
            .unwrap();
    }
    reject(
        "replay",
        &crowded.to_json_pretty().unwrap(),
        "commands[15]: preview exceeds 16 pieces",
    );
    reject("replay", &" ".repeat(2 * 1024 * 1024 + 1), "2097152 bytes");
}

#[test]
fn scratch_skips_stale_file_and_directory_even_after_counter_restart() {
    let parent = Scratch::new().unwrap();
    let file = Scratch::candidate(&parent.root, 0);
    let dir = Scratch::candidate(&parent.root, 1);
    let sentinel = dir.join("input.json");
    fs::create_dir(&dir).unwrap();
    for path in [&file, &sentinel] {
        fs::File::create_new(path)
            .unwrap()
            .write_all(b"keep")
            .unwrap();
    }
    for _ in 0..2 {
        let mut scratch = Scratch::claim(&parent.root, &AtomicUsize::new(0)).unwrap();
        assert_eq!(scratch.root, Scratch::candidate(&parent.root, 2));
        let input = scratch.write_input("owned").unwrap();
        drop(scratch);
        assert!(!input.exists());
        assert_eq!(fs::read(&file).unwrap(), b"keep");
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    }
    fs::remove_file(file).unwrap();
    fs::remove_file(sentinel).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn scratch_concurrent_claims_and_foreign_input_are_isolated() {
    let parent = Scratch::new().unwrap();
    let next = AtomicUsize::new(0);
    let claims = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| Scratch::claim(&parent.root, &next).unwrap()))
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        claims
            .iter()
            .map(|s| &s.root)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        8
    );
    for mut scratch in claims {
        let path = scratch.root.join("input.json");
        fs::File::create_new(&path)
            .unwrap()
            .write_all(b"foreign")
            .unwrap();
        assert_eq!(
            scratch.write_input("replace").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        drop(scratch);
        assert_eq!(fs::read(&path).unwrap(), b"foreign");
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn scratch_missing_parent_fails_once() {
    let parent = Scratch::new().unwrap();
    let next = AtomicUsize::new(0);
    let err = Scratch::claim(&parent.root.join("missing"), &next)
        .err()
        .unwrap();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
    assert_eq!(next.load(Ordering::Relaxed), 1);
}
