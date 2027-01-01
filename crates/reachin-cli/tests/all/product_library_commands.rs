use reachin_core::{
    Recipe,
    product::{Material, ProductDocument},
};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self::allocate(
            &std::env::temp_dir(),
            &format!("catalog-{}", process::id()),
            &NEXT,
        )
    }

    fn allocate(parent: &Path, stem: &str, next: &AtomicU64) -> Self {
        loop {
            let serial = next.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!("{stem}-{serial}"));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create scratch directory {}: {e}", dir.display()),
            }
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> Vec<u8> {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }
    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }
    fn create(&self) -> ProductDocument {
        fs::write(
            self.0.join("black.rsk.json"),
            include_str!("../../../../validation/asset-v1/black.rsk.json"),
        )
        .unwrap();
        let json = self.ok(&[
            "migrate-product",
            "--recipe",
            "black.rsk.json",
            "--namespace",
            "base",
        ]);
        fs::write(self.0.join("base.json"), &json).unwrap();
        self.ok(&[
            "product-library",
            "add",
            "--document",
            "base.json",
            "--source",
            "fixture",
            "--license",
            "unknown",
            "--out",
            "one",
        ]);
        ProductDocument::from_json(std::str::from_utf8(&json).unwrap()).unwrap()
    }
    fn copy(&self, library: &str, material: &str, out: &str) -> Output {
        self.run(&[
            "product-library",
            "copy",
            "--library",
            library,
            "--from",
            "base/instance@1",
            "--product",
            "trial/product@1",
            "--instance",
            "trial/instance@1",
            "--material",
            material,
            "--source",
            "synthetic edit",
            "--license",
            "unknown",
            "--out",
            out,
        ])
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn files(root: &Path) -> Vec<PathBuf> {
    let mut result = vec![];
    for child in fs::read_dir(root).unwrap() {
        let entry = child.unwrap();
        let name = PathBuf::from(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            result.extend(files(&entry.path()).into_iter().map(|path| name.join(path)));
        } else {
            result.push(name);
        }
    }
    result.sort();
    result
}

#[test]
fn index_select_copy_freeze_reopen_and_repeat_export() {
    let s = Scratch::new();
    let original = s.create();
    s.ok(&[
        "product-library",
        "freeze",
        "--library",
        "one",
        "--instance",
        "base/instance@1",
        "--out",
        "old",
    ]);
    let old = s.read("old");
    let mut revised = original.clone();
    revised.instance.key.revision = 2;
    revised.instance.data.product.revision = 2;
    revised.product.key.revision = 2;
    revised.product.data.material.revision = 2;
    revised.material.key.revision = 2;
    let Material::Legacy { industrial, .. } = &mut revised.material.data else {
        panic!()
    };
    industrial.components[1].linear_density = 16.0;
    fs::write(s.0.join("revision"), revised.to_json_pretty().unwrap()).unwrap();
    s.ok(&[
        "product-library",
        "add",
        "--library",
        "one",
        "--document",
        "revision",
        "--source",
        "synthetic edit",
        "--license",
        "unknown",
        "--out",
        "two",
    ]);
    let index = ["product-library", "index", "--library", "two"];
    let bytes = s.ok(&index);
    assert_eq!(bytes, s.ok(&index));
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["materials"][0]["material"], "base/material@1");
    assert_eq!(report["materials"][1]["material"], "base/material@2");
    let selected = report["materials"][1]["material"].as_str().unwrap();
    let copied = s.copy("two", selected, "three");
    assert!(
        copied.status.success(),
        "{}",
        String::from_utf8_lossy(&copied.stderr)
    );
    let report: Value =
        serde_json::from_slice(&s.ok(&["product-library", "index", "--library", "three"])).unwrap();
    assert_eq!(report["materials"].as_array().unwrap().len(), 2);
    assert_eq!(report["projects"].as_array().unwrap().len(), 3);
    assert_eq!(report["projects"][2]["material"], selected);
    assert_eq!(report["projects"][2]["provenance"]["license"], "unknown");
    s.ok(&[
        "product-library",
        "freeze",
        "--library",
        "three",
        "--instance",
        "base/instance@1",
        "--out",
        "again",
    ]);
    assert_eq!(s.read("old"), old);
    assert_eq!(s.read("again"), old);
    s.ok(&[
        "product-library",
        "freeze",
        "--library",
        "three",
        "--instance",
        "trial/instance@1",
        "--out",
        "trial",
    ]);
    fs::remove_file(s.0.join("three")).unwrap();
    for (input, output) in [("a.json", "a"), ("b.json", "b")] {
        s.ok(&[
            "product-library",
            "resolve",
            "--library",
            "trial",
            "--instance",
            "trial/instance@1",
            "--out",
            input,
        ]);
        let doc = ProductDocument::from_json(&s.read(input)).unwrap();
        assert_eq!(doc.material, revised.material);
        assert_eq!(doc.rest_pattern, original.rest_pattern);
        s.ok(&["export-product", "--document", input, "--out", output]);
    }
    assert_eq!(s.read("a.json"), s.read("b.json"));
    let a = s.0.join("a");
    let b = s.0.join("b");
    let paths = files(&a);
    assert_eq!(paths, files(&b));
    assert!(paths.len() >= 20);
    for path in paths {
        assert!(
            fs::read(a.join(&path)).unwrap() == fs::read(b.join(&path)).unwrap(),
            "{path:?}"
        );
    }
    assert_eq!(
        Recipe::from_json(&s.read("a/recipe.rsk.json")).unwrap(),
        revised.into_recipe().unwrap()
    );
}

#[test]
fn reject_missing_wrong_kind_conflict_and_existing_output_without_mutation() {
    let s = Scratch::new();
    let mut doc = s.create();
    let before = s.read("one");
    let listing = files(&s.0);
    for (material, reason) in [
        ("missing@1", "missing exact"),
        ("base/material@2", "missing exact"),
        ("base/product@1", "expected material"),
        ("base/material", "revision"),
        ("base/material@0", "revision"),
    ] {
        let result = s.copy("one", material, "result");
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(reason));
    }
    assert!(!s.copy("one", "base/material@1", "one").status.success());
    assert_eq!(files(&s.0), listing);
    doc.product.data.name = Some("conflict".into());
    fs::write(s.0.join("bad"), doc.to_json_pretty().unwrap()).unwrap();
    let out = s.run(&[
        "product-library",
        "add",
        "--library",
        "one",
        "--document",
        "bad",
        "--source",
        "fixture",
        "--license",
        "unknown",
        "--out",
        "result",
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("immutable revision conflict"));
    assert!(!s.0.join("result").exists());
    assert_eq!(s.read("one"), before);
}

#[test]
fn nominal_material_index_preserves_units_and_reports_unsupported_route() {
    let s = Scratch::new();
    let mut doc = ProductDocument::from_json(include_str!(
        "../../../../validation/product-v1/plain-cotton.json"
    ))
    .unwrap();
    doc.material.data = serde_json::from_str(include_str!(
        "../../../../validation/product-v1/cotton-plating.json"
    ))
    .unwrap();
    fs::write(s.0.join("nominal"), doc.to_json_pretty().unwrap()).unwrap();
    s.ok(&[
        "product-library",
        "add",
        "--document",
        "nominal",
        "--source",
        "nominal fixture",
        "--license",
        "unknown",
        "--out",
        "catalog",
    ]);
    let index: Value =
        serde_json::from_slice(&s.ok(&["product-library", "index", "--library", "catalog"]))
            .unwrap();
    let project = &index["projects"][0];
    assert_eq!(project["cli_product_document"], "unsupported");
    assert!(!project["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(
        index["materials"][0]["data"],
        serde_json::to_value(doc.material.data).unwrap()
    );
    let mut package: Value = serde_json::from_str(&s.read("catalog")).unwrap();
    package["assets"]
        .as_array_mut()
        .unwrap()
        .retain(|asset| asset["data"]["material"].is_null());
    fs::write(s.0.join("broken"), package.to_string()).unwrap();
    let result = s.run(&[
        "product-library",
        "resolve",
        "--library",
        "broken",
        "--instance",
        "plain-cotton/instance@1",
        "--out",
        "missing",
    ]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("missing exact"));
    assert!(!s.0.join("missing").exists());
}

#[test]
fn indexed_dash_and_at_selectors_round_trip_with_or_without_material() {
    let s = Scratch::new();
    let doc = ProductDocument::migrate_json(
        "--line@east",
        include_str!("../../../../validation/asset-v1/black.rsk.json"),
    )
    .unwrap();
    fs::write(s.0.join("doc"), doc.to_json_pretty().unwrap()).unwrap();
    s.ok(&[
        "product-library",
        "add",
        "--document",
        "doc",
        "--source",
        "fixture",
        "--license",
        "unknown",
        "--out",
        "catalog",
    ]);
    let index: Value =
        serde_json::from_slice(&s.ok(&["product-library", "index", "--library", "catalog"]))
            .unwrap();
    let from = index["projects"][0]["instance"].as_str().unwrap();
    let material = index["materials"][0]["material"].as_str().unwrap();
    assert_eq!(from, "--line@east/instance@1");
    assert_eq!(material, "--line@east/material@1");
    let instance = "--copy@west@2";
    for out in ["explicit", "inherited"] {
        let mut args = vec![
            "product-library",
            "copy",
            "--library",
            "catalog",
            "--from",
            from,
            "--product",
            "--product@west@2",
            "--instance",
            instance,
            "--source",
            "fixture",
            "--license",
            "unknown",
            "--out",
            out,
        ];
        if out == "explicit" {
            args.extend(["--material", material]);
        }
        s.ok(&args);
    }
    assert_eq!(s.read("explicit"), s.read("inherited"));
    s.ok(&[
        "product-library",
        "freeze",
        "--library",
        "inherited",
        "--instance",
        instance,
        "--out",
        "frozen",
    ]);
    s.ok(&[
        "product-library",
        "resolve",
        "--library",
        "frozen",
        "--instance",
        instance,
        "--out",
        "resolved",
    ]);
    let copy = ProductDocument::from_json(&s.read("resolved")).unwrap();
    assert_eq!(copy.instance.key.id, "--copy@west");
    assert_eq!(copy.instance.key.revision, 2);
    assert_eq!(copy.product.key.id, "--product@west");
    assert_eq!(copy.material, doc.material);
}

#[test]
fn flag_positions_still_reject_unknown_missing_and_duplicate_options() {
    let s = Scratch::new();
    s.create();
    for extra in [
        &["--bogus", "bad"][..],
        &["--library"],
        &["--library", "one"],
    ] {
        let mut args = vec!["product-library", "index", "--library", "one"];
        args.extend_from_slice(extra);
        let result = s.run(&args);
        assert!(!result.status.success(), "{args:?}");
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn concurrent_scratch_allocations_skip_existing_file_and_directory() {
    let root = Scratch::new();
    fs::write(root.0.join("same-0"), "file").unwrap();
    fs::create_dir(root.0.join("same-1")).unwrap();
    fs::write(root.0.join("same-1/marker"), "directory").unwrap();

    const COUNT: usize = 8;
    let start = std::sync::Barrier::new(COUNT);
    let next = AtomicU64::new(0);
    let dirs = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..COUNT)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    Scratch::allocate(&root.0, "same", &next)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });
    let mut paths: Vec<_> = dirs.iter().map(|d| d.0.clone()).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), COUNT);
    assert!(paths.iter().all(|p| p.is_dir()));
    assert_eq!(next.load(Ordering::Relaxed), COUNT as u64 + 2);
    drop(dirs);
    assert_eq!(root.read("same-0"), "file");
    assert_eq!(root.read("same-1/marker"), "directory");
}

#[test]
fn import_frozen_then_share_material_across_cuts() {
    let s = Scratch::new();
    let donor = s.create();
    let freeze = |library: &str, instance: &str, out: &str| {
        s.ok(&[
            "product-library", "freeze", "--library", library, "--instance", instance, "--out", out,
        ]);
    };
    freeze("one", "base/instance@1", "donor");
    let frozen = s.read("donor");
    fs::remove_file(s.0.join("one")).unwrap();
    let mist = Recipe::from_json(include_str!(
        "../../../../validation/asset-v1/mist-tangent97.rsk.json"
    )).unwrap();
    let mut target = ProductDocument::from_recipe("mist", mist).unwrap();
    assert_ne!(target.rest_pattern.data, donor.rest_pattern.data);
    assert_ne!(target.material.data, donor.material.data);
    fs::write(s.0.join("mist.json"), target.to_json_pretty().unwrap()).unwrap();
    s.ok(&[
        "product-library", "add", "--document", "mist.json", "--source", "mist fixture",
        "--license", "unknown", "--out", "catalog",
    ]);
    let catalog = s.read("catalog");
    let import = |snapshot: &str, out: &str| {
        s.run(&[
            "product-library", "import-frozen", "--library", "catalog",
            "--snapshot", snapshot, "--out", out,
        ])
    };
    let result = import("donor", "joined");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    freeze("joined", "base/instance@1", "again");
    assert_eq!(s.read("again"), frozen);
    s.ok(&[
        "product-library", "copy", "--library", "joined", "--from", "mist/instance@1",
        "--material", "base/material@1", "--product", "mix/product@2",
        "--instance", "mix/instance@2", "--source", "fixture mix", "--license", "unknown",
        "--out", "shared",
    ]);
    freeze("shared", "mix/instance@2", "standalone");
    fs::remove_file(s.0.join("joined")).unwrap();
    s.ok(&[
        "product-library", "resolve", "--library", "standalone", "--instance", "mix/instance@2",
        "--out", "resolved",
    ]);
    target.material = donor.material;
    target.product.data.material = target.material.key.clone();
    target.product.key.id = "mix/product".into();
    target.product.key.revision = 2;
    target.instance.data.product = target.product.key.clone();
    target.instance.key.id = "mix/instance".into();
    target.instance.key.revision = 2;
    assert_eq!(ProductDocument::from_json(&s.read("resolved")).unwrap(), target);

    // Same instance key, different provenance must not silently replace the root.
    s.ok(&[
        "product-library", "add", "--document", "mist.json", "--source", "other",
        "--license", "unknown", "--out", "conflict",
    ]);
    freeze("conflict", "mist/instance@1", "collision");
    fs::write(s.0.join("padded"), format!("{frozen} ")).unwrap();
    fs::write(s.0.join("oversize"), vec![b' '; 1024 * 1024 + 1]).unwrap();
    for path in ["collision", "padded", "oversize", "shared", "missing"] {
        assert!(!import(path, "bad").status.success(), "{path}");
        assert!(!s.0.join("bad").exists());
    }
    for path in ["donor", "catalog"] {
        assert!(!import("donor", path).status.success());
    }
    assert_eq!(s.read("catalog"), catalog);
    assert_eq!(s.read("donor"), frozen);
}
