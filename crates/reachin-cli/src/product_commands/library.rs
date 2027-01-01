//! Offline Product V1 catalog commands. No mutable "latest" references.
mod copy_batch;

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::Path,
    process,
};

use super::{read_text, write_json};
use reachin_core::{
    product::{AssetRef, ProductDocument},
    product_compiler::compile_product,
    product_library::{FROZEN_SNAPSHOT_LIMIT, FrozenRecipeSnapshot, ProductLibrary, Provenance},
};
use serde_json::json;
const HELP: &str = "reachin-cli product-library
  add [--library FILE] --document PRODUCT --source TEXT --license TEXT --out NEW
  import-frozen --library FILE --snapshot FROZEN.json --out NEW
  index --library FILE
  copy --library FILE --from INSTANCE --product NEW_PRODUCT --instance NEW_INSTANCE
       [--material MATERIAL] --source TEXT --license TEXT --out NEW
  copy-batch --library FILE --from INSTANCE --plan PLAN.json --out NEW
  freeze --library FILE --instance INSTANCE --out NEW
  resolve --library FILE --instance INSTANCE --out NEW
  snapshot-recipe < FROZEN.json  (checked single-project recipe and receipt on stdout)
Use id@revision for every asset selector. index writes JSON to stdout.
freeze saves a standalone library. resolve writes Product V1 for export-product.
Outputs must be fresh paths. See docs/PRODUCT_LIBRARY.md.";

fn key(text: &str) -> Result<AssetRef, String> {
    let invalid = || format!("expected id@positive-revision, got {text:?}");
    let (id, rev) = text.rsplit_once('@').ok_or_else(invalid)?;
    let revision = rev.parse::<u32>().map_err(|_| invalid())?;
    if id.is_empty() || revision == 0 || rev != revision.to_string() {
        return Err(invalid());
    }
    Ok(AssetRef {
        id: id.into(),
        revision,
    })
}

fn selector(key: &AssetRef) -> String {
    format!("{}@{}", key.id, key.revision)
}

/// Project rows reference deduplicated typed material rows. Keep rights
/// declarations on projects, even when they share a material.
fn index(library: &ProductLibrary) -> Result<String, String> {
    let mut projects = Vec::new();
    let mut materials = BTreeMap::new();
    for (instance, provenance) in library.instances() {
        let doc = library.resolve(instance)?;
        let compilation = compile_product(&doc)?;
        let report = compilation.report();
        let material = selector(&doc.material.key);
        projects.push(json!({
            "instance": selector(instance),
            "product": selector(&doc.product.key),
            "name": doc.product.data.name,
            "material": material,
            "provenance": provenance,
            "cli_product_document": report.hosts.cli_product_document,
            "diagnostics": report.diagnostics,
        }));
        materials.entry(doc.material.key).or_insert_with(|| {
            json!({
                "material": material,
                "data": doc.material.data,
            })
        });
    }
    serde_json::to_string_pretty(&json!({
        "index_version": 1,
        "projects": projects,
        "materials": materials.into_values().collect::<Vec<_>>(),
    }))
    .map_err(|e| e.to_string())
}

// Link a fully written sibling into place. A concurrent creator wins safely,
// including when the requested output aliases the input or a frozen snapshot.
fn publish(path: &Path, contents: &str) -> Result<(), String> {
    let mut name = path
        .file_name()
        .ok_or("expected an output filename")?
        .to_os_string();
    name.push(format!(".{}.tmp", process::id()));
    let temporary = path.with_file_name(name);
    let mut file =
        fs::File::create_new(&temporary).map_err(|e| format!("{}: {e}", temporary.display()))?;
    let result = file
        .write_all(contents.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::hard_link(&temporary, path));
    if let Err(e) = fs::remove_file(&temporary) {
        eprintln!("Could not clean up {}: {e}", temporary.display());
    }
    result.map_err(|e| {
        format!(
            "{}: {e} (use a new path on a filesystem supporting hard links)",
            path.display()
        )
    })
}

// Read the same bounded snapshot bytes from stdin or an offline file.
// Reuse the checked Product V1 compiler and metadata-preserving conversion.
fn snapshot_text(input: impl Read) -> Result<String, String> {
    let mut text = String::new();
    input
        .take((FROZEN_SNAPSHOT_LIMIT + 1) as u64)
        .read_to_string(&mut text)
        .map_err(|e| format!("snapshot input: {e}"))?;
    Ok(text)
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let (action, pairs) = args.split_first().ok_or(HELP)?;
    if action == "snapshot-recipe" && pairs.is_empty() {
        let text = snapshot_text(io::stdin().lock())?;
        return write_json(&FrozenRecipeSnapshot::checked(&text)?.receipt().to_string());
    }
    if action == "--help" && pairs.is_empty() {
        return writeln!(std::io::stdout().lock(), "{HELP}").map_err(|e| e.to_string());
    }
    if !matches!(
        action.as_str(),
        "add" | "import-frozen" | "index" | "copy" | "copy-batch" | "freeze" | "resolve"
    ) {
        return Err(HELP.into());
    }
    let mut flags = BTreeMap::new();
    for pair in pairs.chunks(2) {
        let [flag, value] = pair else {
            return Err(format!("missing value for {}", pair[0]));
        };
        // Values are positional. A valid AssetRef ID may start with "--".
        if flags.insert(flag.as_str(), value.as_str()).is_some() {
            return Err(format!("duplicate option {flag}"));
        }
    }
    let mut library = match flags.remove("--library") {
        Some(path) => ProductLibrary::from_json(&read_text(Path::new(path))?)?,
        None if action == "add" => ProductLibrary::default(),
        None => return Err("missing --library".into()),
    };
    let mut take = |name: &str| flags.remove(name).ok_or_else(|| format!("missing {name}"));
    let path = if action == "index" {
        None
    } else {
        Some(Path::new(take("--out")?))
    };
    let contents = match action.as_str() {
        "add" | "copy" => {
            let provenance = Provenance {
                source: take("--source")?.into(),
                license: take("--license")?.into(),
            };
            if action == "add" {
                let doc = ProductDocument::from_json(&read_text(Path::new(take("--document")?))?)?;
                library.insert(doc, provenance)?;
            } else {
                let from = key(take("--from")?)?;
                let product = key(take("--product")?)?;
                let instance = key(take("--instance")?)?;
                let material = flags.remove("--material").map(key).transpose()?;
                library.copy_variant(&from, product, instance, material.as_ref(), provenance)?;
            }
            library.to_json()?
        }
        "import-frozen" => {
            let file = fs::File::open(take("--snapshot")?)
                .map_err(|e| format!("open frozen snapshot: {e}"))?;
            let text = snapshot_text(file)?;
            let checked = FrozenRecipeSnapshot::checked(&text)?;
            // Resolve from the same bytes, never from the flattened Recipe.
            let doc = ProductLibrary::from_json(&text)?.resolve(&checked.instance)?;
            library.insert(doc, checked.provenance)?;
            if library.freeze(&checked.instance)? != text {
                return Err("import would change frozen project bytes".into());
            }
            library.to_json()?
        }
        "copy-batch" => {
            let from = key(take("--from")?)?;
            copy_batch::apply(&mut library, &from, Path::new(take("--plan")?))?;
            library.to_json()?
        }
        "index" => index(&library)?,
        "freeze" => library.freeze(&key(take("--instance")?)?)?,
        "resolve" => library
            .resolve(&key(take("--instance")?)?)?
            .to_json_pretty()?,
        _ => return Err(HELP.into()),
    };
    if let Some(flag) = flags.keys().next() {
        return Err(format!("unknown option {flag}"));
    }
    match path {
        Some(path) => publish(path, &contents),
        None => write_json(&contents),
    }
}
