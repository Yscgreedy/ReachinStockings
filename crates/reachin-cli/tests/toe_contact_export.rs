use reachin_core::{BuiltinMannequin, CutType, Recipe};
use std::{fs, path::{Path, PathBuf}, process::{Command, Output}, time::{SystemTime, UNIX_EPOCH}};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("reachin-toe-export-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn invoke(recipe: &Path, out: &Path, fitted: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_reachin-cli"));
    cmd.arg("export").arg("--recipe").arg(recipe).arg("--out").arg(out);
    if fitted { cmd.arg("--toe-contact"); }
    cmd.output().unwrap()
}

fn u32_at(bytes: &[u8], pos: usize) -> usize {
    u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize
}

fn glb_position_bytes(path: &Path) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let json_len = u32_at(&bytes, 12);
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let number = |v: &serde_json::Value| v.as_u64().unwrap() as usize;
    let attr = &json["meshes"][0]["primitives"][0]["attributes"]["POSITION"];
    let acc = &json["accessors"][number(attr)];
    let view = &json["bufferViews"][number(&acc["bufferView"])];
    assert_eq!(number(&acc["componentType"]), 5126);
    assert_eq!(acc["type"], "VEC3");
    let start = 20 + json_len + 8 + view["byteOffset"].as_u64().unwrap_or(0) as usize
        + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = view["byteStride"].as_u64().unwrap_or(12) as usize;
    let mut positions = Vec::new();
    for i in 0..number(&acc["count"]) {
        positions.extend_from_slice(&bytes[start+i*stride..start+i*stride+12]);
    }
    positions
}

#[test]
fn toe_contact_cli_delivers_changed_glb_and_obj_and_refuses_unsupported_recipe() {
    let tmp = Scratch::new();
    let recipe_path = tmp.0.join("recipe.rsk.json");
    let baseline = tmp.0.join("baseline");
    let fitted = tmp.0.join("fitted");
    let refused = tmp.0.join("refused");
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = 0.90;
    recipe.silhouette.thigh_squish = 0.0;
    recipe.silhouette.open_toe = false;
    recipe.export.macro_resolution = 256;
    fs::write(&recipe_path, recipe.to_json_pretty().unwrap()).unwrap();

    for (dir, use_fit) in [(&baseline, false), (&fitted, true)] {
        let result = invoke(&recipe_path, dir, use_fit);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    }
    let manifest = |dir: &Path| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap()
    };
    let old = manifest(&baseline);
    let new = manifest(&fitted);
    assert!(old.get("toe_contact").is_none());
    let fit = &new["toe_contact"];
    assert!(fit["changed_area_m2"].as_f64().unwrap() > 0.0);
    assert!(fit["contact_mean_after_m"].as_f64().unwrap() < fit["contact_mean_before_m"].as_f64().unwrap());
    assert_eq!(old["lod_budgets"], new["lod_budgets"]);
    if !new["static_contact_lod0"].is_null() {
        assert_eq!(new["static_contact_lod0"]["geometry_basis"], "pre_toe_contact_lod0");
    }
    for level in 0..3 {
        let name = format!("stocking_lod{level}.glb");
        assert_ne!(glb_position_bytes(&baseline.join(&name)), glb_position_bytes(&fitted.join(&name)));
    }
    let old_obj = fs::read_to_string(baseline.join("stocking_subd.obj")).unwrap();
    let new_obj = fs::read_to_string(fitted.join("stocking_subd.obj")).unwrap();
    assert!(old_obj.lines().filter(|l| l.starts_with("f ")).eq(new_obj.lines().filter(|l| l.starts_with("f "))));
    assert!(!old_obj.lines().filter(|l| l.starts_with("v ")).eq(new_obj.lines().filter(|l| l.starts_with("v "))));

    // No successful baseline fallback, no overwrite, no directory from a refused request.
    let before = fs::read(fitted.join("manifest.json")).unwrap();
    assert!(!invoke(&recipe_path, &fitted, true).status.success());
    assert_eq!(fs::read(fitted.join("manifest.json")).unwrap(), before);
    recipe.silhouette.open_toe = true;
    fs::write(&recipe_path, recipe.to_json_pretty().unwrap()).unwrap();
    let result = invoke(&recipe_path, &refused, true);
    assert!(!result.status.success());
    assert!(!refused.exists());
}

#[path = "toe_contact_export/linear_budget.rs"]
mod linear_budget;
