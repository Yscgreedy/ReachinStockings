//! Actual opted-in authored geometric address replay. Fixture only uses a
//! public bundled CC0 source and neutral Recipe, no private scene or images.
use reachin_core::{BuiltinMannequin, ExportFitBasis, Recipe};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "reachin-source-address-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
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
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
}
fn good(r: Output) {
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}
fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn n(v: &Value) -> usize {
    v.as_u64().unwrap() as usize
}
fn run(recipe: &Path, map: &Path, out: &Path) -> Output {
    cli()
        .args(["export-source-address", "--recipe"])
        .arg(recipe)
        .arg("--map")
        .arg(map)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap()
}
fn datum() -> Recipe {
    let mut r = Recipe::from_json(include_str!(
        "../../../../validation/asset-v1/mist-tangent97.rsk.json"
    ))
    .unwrap();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleGeneric;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    r.export.export_lods = false;
    r.export.export_body_squish_morph = false;
    r.export.macro_resolution = 256;
    r.export.micro_resolution = 64;
    r
}

fn author_fixture(chart_receipt: &Value) -> Value {
    let mut authored: Value = serde_json::from_str(include_str!(
        "../../../../validation/source-address-v1/generic-neutral-address-map.json"
    ))
    .unwrap();
    // The golden ordered source topology and body ID must be exact. Fixture
    // authorship binds its explicit ordered corners to this environment's
    // regenerated floating-point source bytes (not a production stale-map
    // fallback). The production command itself never permits this rebind.
    for k in ["body", "raw_index_sha256", "body_indices_sha256"] {
        assert_eq!(authored["source"][k], chart_receipt[k]);
    }
    for k in [
        "body",
        "resolved_recipe_sha256",
        "raw_vertex_sha256",
        "raw_index_sha256",
        "body_vertices_sha256",
        "body_indices_sha256",
    ] {
        authored["source"][k] = chart_receipt[k].clone();
    }
    authored
}

#[test]
fn explicit_public_generic_address_artifact_is_exact_replay_and_has_no_material_output() {
    let tmp = Scratch::new();
    let recipe = tmp.path("recipe.json");
    let original = datum().to_json_pretty().unwrap();
    fs::write(&recipe, &original).unwrap();
    let chart = tmp.path("charted");
    good(
        cli()
            .args(["export-charted-pair", "--recipe"])
            .arg(&recipe)
            .arg("--out")
            .arg(&chart)
            .output()
            .unwrap(),
    );
    let chart_receipt = read(&chart.join("chart_delivery.json"));
    let map = tmp.path("authored.json");
    let input = author_fixture(&chart_receipt);
    let authored = serde_json::to_vec(&input).unwrap();
    fs::write(&map, &authored).unwrap();
    let a = tmp.path("a");
    let b = tmp.path("b");
    good(run(&recipe, &map, &a));
    good(run(&recipe, &map, &b));
    assert_eq!(fs::read(&recipe).unwrap(), original.as_bytes());
    assert_eq!(fs::read(&map).unwrap(), authored);
    let receipt = read(&a.join("address-receipt.json"));
    let proof = &receipt["proof"];
    assert_eq!(receipt["source"], input["source"]);
    assert_eq!(proof["raw_source_faces"], 7096);
    assert_eq!(proof["allocated_texels"], 3_276_800);
    assert_eq!(proof["covered_texels"], 2_526_778);
    assert_eq!(proof["declared_source_seams"], input["seams"]);
    assert_eq!(proof["physical_rest_chart_validated"], false);
    assert_eq!(proof["host_material_application"], false);
    assert_eq!(proof["optical_texture_mip_quality_validated"], false);
    assert_eq!(
        proof["exact_neutral_periodic_copy_groups"]
            .as_array()
            .unwrap()
            .len(),
        132
    );
    for c in proof["charts"].as_array().unwrap() {
        assert_eq!(c["continuous_exact_q24_inverse"], true);
        assert_eq!(c["exact_rational_centroid_inverse_count"], c["triangles"]);
        assert!(n(&c["sampling"]["samples_per_face"]["min"]) >= 1);
    }
    assert!(proof["charts"].as_array().unwrap().iter().any(|c| {
        c["geometric_condition_above_100_face_count"]
            .as_u64()
            .unwrap()
            > 0
    }));
    let mut names = fs::read_dir(&a)
        .unwrap()
        .map(|v| v.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(
        names,
        [
            "address-map.json",
            "address-receipt.json",
            "recipe.rsk.json"
        ]
    );
    for name in names {
        assert_eq!(
            fs::read(a.join(&name)).unwrap(),
            fs::read(b.join(&name)).unwrap()
        );
    }

    // Independent ordered raw-corner and exact original UV readback from the
    // actual legacy-pattern GLB TEXCOORD_0, not an assertion on map metadata.
    let glb = fs::read(chart.join("stocking_lod0.glb")).unwrap();
    let jlen = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let doc: Value = serde_json::from_slice(&glb[20..20 + jlen]).unwrap();
    let bin = 28 + jlen;
    let accessor = |i: usize| {
        let view = &doc["bufferViews"][n(&doc["accessors"][i]["bufferView"])];
        let start = bin + n(&view["byteOffset"]);
        &glb[start..start + n(&view["byteLength"])]
    };
    let raw_uv = proof["source_pattern_uv_by_raw_vertex"].as_array().unwrap();
    let mut source_ordinals = BTreeMap::new();
    for (chart, prim) in chart_receipt["domains"]
        .as_array()
        .unwrap()
        .iter()
        .zip(doc["meshes"][0]["primitives"].as_array().unwrap())
    {
        let vertex_uv = accessor(n(&prim["attributes"]["TEXCOORD_0"]));
        let indices = accessor(n(&prim["indices"]));
        let raw_ids = chart["raw_corner_vertex_ids"].as_array().unwrap();
        for (i, f) in chart["face_ordinals"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let mut face = [0; 3];
            for k in 0..3 {
                let raw = n(&raw_ids[i * 3 + k]);
                face[k] = raw;
                let j = u32::from_le_bytes(
                    indices[(i * 3 + k) * 4..(i * 3 + k) * 4 + 4]
                        .try_into()
                        .unwrap(),
                ) as usize;
                let expected = [
                    raw_uv[raw][0].as_f64().unwrap() as f32,
                    1. - raw_uv[raw][1].as_f64().unwrap() as f32,
                ];
                for axis in 0..2 {
                    assert_eq!(
                        expected[axis].to_bits(),
                        u32::from_le_bytes(
                            vertex_uv[8 * j + 4 * axis..8 * j + 4 * axis + 4]
                                .try_into()
                                .unwrap()
                        )
                    );
                }
            }
            assert!(source_ordinals.insert(n(f), face).is_none());
        }
    }
    for c in input["charts"].as_array().unwrap() {
        for f in c["faces"].as_array().unwrap() {
            let raw = [n(&f[1]), n(&f[2]), n(&f[3])];
            assert_eq!(source_ordinals.remove(&n(&f[0])), Some(raw));
        }
    }
    assert!(source_ordinals.is_empty());

    // Rejection obligations before destination reservation.
    let fail = tmp.path("absent");
    for flag in [
        (
            "stale source",
            ["source", "raw_index_sha256"].as_slice(),
            json!("0".repeat(64)),
        ),
        (
            "unknown chart ID",
            ["charts", "0", "id"].as_slice(),
            json!("Bad/ID"),
        ),
        (
            "noninteger UV",
            ["charts", "0", "uv_q24", "0", "0"].as_slice(),
            json!(1.5),
        ),
        (
            "raw corner mismatch",
            ["charts", "0", "faces", "0", "1"].as_slice(),
            json!(4294967295u64),
        ),
    ] {
        let mut bad = input.clone();
        let pointer = format!("/{}", flag.1.join("/"));
        *bad.pointer_mut(&pointer).unwrap() = flag.2;
        fs::write(&map, serde_json::to_vec(&bad).unwrap()).unwrap();
        let r = run(&recipe, &map, &fail);
        assert!(!r.status.success(), "{}", flag.0);
        assert!(!fail.exists());
    }
    let mut bad = input.clone();
    bad["seams"].as_array_mut().unwrap().pop();
    fs::write(&map, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert!(!run(&recipe, &map, &fail).status.success());
    assert!(!fail.exists());
    fs::write(&map, &authored).unwrap();
    assert!(!run(&recipe, &map, &a).status.success());
    assert_eq!(fs::read(a.join("address-map.json")).unwrap(), authored);
}
