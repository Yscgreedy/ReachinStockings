use std::{fs, path::Path, process::Command};

use serde_json::Value;

fn run_export(recipe: &Path, output: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("export")
        .arg("--recipe")
        .arg(recipe)
        .arg("--out")
        .arg(output)
        .args(["--resolution", "256"])
        .args(args)
        .output()
        .unwrap()
}

fn successful_export(recipe: &Path, output: &Path, args: &[&str]) {
    let result = run_export(recipe, output, args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

fn number(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

fn glb(bytes: &[u8]) -> (Value, &[u8]) {
    assert_eq!(&bytes[..4], b"glTF");
    let field = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
    assert_eq!(field(8), bytes.len());
    let json_end = 20 + field(12);
    assert_eq!(&bytes[16..20], b"JSON");
    assert_eq!(&bytes[json_end + 4..json_end + 8], b"BIN\0");
    assert_eq!(field(json_end), bytes.len() - json_end - 8);
    (serde_json::from_slice(&bytes[20..json_end]).unwrap(), &bytes[json_end + 8..])
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn display_scene_companion_preserves_the_engineering_assets() {
    let dir = std::env::temp_dir().join(format!("reachin-display-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let recipe = dir.join("seated.rsk.json");
    let mut value = reachin_core::Recipe::default();
    value.pose.preset = reachin_core::PosePreset::Seated;
    value.pose.hip_shift = -0.12;
    value.style.lighting = reachin_core::LightingPreset::StudioCobalt;
    fs::write(&recipe, value.to_json_pretty().unwrap()).unwrap();
    let engineering = dir.join("engineering");
    let display = dir.join("display");
    successful_export(&recipe, &engineering, &[]);
    successful_export(
        &recipe,
        &display,
        &["--display-scene", "--display-camera", "1.1,0.9,1.4,0,0.45,0.2"],
    );
    let old = json(&engineering.join("manifest.json"));
    let new = json(&display.join("manifest.json"));
    assert!(old.get("display_scene").is_none());
    assert!(!engineering.join("stocking_display.glb").exists());
    assert!(!engineering.join("display_scene.json").exists());
    assert!(json(&engineering.join("recipe.rsk.json"))["export"].get("display_scene").is_none());
    assert_eq!(json(&display.join("recipe.rsk.json"))["export"]["display_scene"], true);
    for file in old["files"].as_array().unwrap() {
        let file = file.as_str().unwrap();
        if matches!(file, "recipe.rsk.json" | "manifest.json") {
            continue;
        }
        assert_eq!(fs::read(engineering.join(file)).unwrap(), fs::read(display.join(file)).unwrap(), "{file}");
    }
    assert_eq!(new["display_scene"]["descriptor"], "display_scene.json");
    assert_eq!(new["files"].as_array().unwrap().len(), old["files"].as_array().unwrap().len() + 2);
    let sidecar = json(&display.join("display_scene.json"));
    assert_eq!(sidecar["schema"], "reachin.display_scene");
    assert_eq!(sidecar["version"], 1);
    assert_eq!(sidecar["pose"]["preset"], "seated");
    assert_eq!(sidecar["assets"]["includes_body_mesh"], false);
    assert_eq!(sidecar["pose"]["simulation_included"], false);
    assert_eq!(sidecar["lighting"]["application"], "advisory_only");
    assert_eq!(sidecar["lighting"]["studio_preset"], "studio_cobalt");
    let expected_eye = [1.1_f32, 0.9, 1.4];
    for (observed, expected) in sidecar["camera"]["eye_m"].as_array().unwrap().iter().zip(expected_eye) {
        assert_eq!(observed.as_f64().unwrap() as f32, expected);
    }

    let bind_bytes = fs::read(display.join("stocking_lod0.glb")).unwrap();
    let pose_bytes = fs::read(display.join("stocking_display.glb")).unwrap();
    let (bind, bind_bin) = glb(&bind_bytes);
    let (posed, posed_bin) = glb(&pose_bytes);
    assert_eq!(&posed_bin[..bind_bin.len()], bind_bin);
    assert!(bind.get("cameras").is_none() && bind.get("animations").is_none());
    assert!(posed.get("extensions").is_none());
    assert_eq!(posed["cameras"].as_array().unwrap().len(), 1);
    assert_eq!(posed["skins"], bind["skins"]);
    assert_eq!(posed["materials"], bind["materials"]);
    assert_eq!(posed["meshes"], bind["meshes"]);
    let nodes = posed["nodes"].as_array().unwrap();
    assert_eq!(&nodes[..nodes.len() - 1], bind["nodes"].as_array().unwrap());
    assert_eq!(nodes.last().unwrap()["rotation"], sidecar["camera"]["rotation_xyzw"]);
    assert_eq!(posed["animations"].as_array().unwrap().len(), 1);
    let animation = &posed["animations"][0];
    assert_eq!(animation["name"], sidecar["pose"]["action"]);
    let channels = animation["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 28);
    let values = |index: usize| {
        let accessor = &posed["accessors"][index];
        assert_eq!(accessor["count"], 2);
        assert_eq!(accessor["componentType"], 5126);
        let bv = &posed["bufferViews"][number(&accessor["bufferView"])];
        let offset = number(&bv["byteOffset"]);
        let size = number(&bv["byteLength"]);
        posed_bin[offset..offset + size].chunks_exact(4)
            .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
            .collect::<Vec<_>>()
    };
    for channel in channels {
        let joint = &sidecar["pose"]["joints"][number(&channel["target"]["node"])];
        let sampler = &animation["samplers"][number(&channel["sampler"])];
        assert_eq!(sampler["interpolation"], "STEP");
        assert_eq!(values(number(&sampler["input"])), [0.0, 1.0 / 30.0]);
        let field = match channel["target"]["path"].as_str().unwrap() {
            "translation" => "translation_m",
            "rotation" => "rotation_xyzw",
            path => panic!("unexpected path {path}"),
        };
        let sample: Vec<f32> = joint[field].as_array().unwrap().iter()
            .map(|component| component.as_f64().unwrap() as f32).collect();
        assert_eq!(values(number(&sampler["output"])), sample.repeat(2));
    }
    let thigh = &sidecar["pose"]["joints"][2];
    assert!(thigh["rotation_xyzw"][0].as_f64().unwrap().abs() > 0.2);

    for (name, options, expected) in [
        ("no-opt-in", vec!["--display-camera", "1,1,1,0,0,0"], "requires --display-scene"),
        ("singular", vec!["--display-scene", "--display-camera", "0,1,0,0,0,0"], "nonvertical"),
        ("nonfinite", vec!["--display-scene", "--display-camera", "NaN,1,1,0,0,0"], "finite metre"),
    ] {
        let output = dir.join(name);
        let result = run_export(&recipe, &output, &options);
        assert!(!result.status.success() && !output.exists());
        assert!(String::from_utf8_lossy(&result.stderr).contains(expected));
    }
    value.pose.animate_walk = true;
    fs::write(&recipe, value.to_json_pretty().unwrap()).unwrap();
    let output = dir.join("walk-rejected");
    let result = run_export(&recipe, &output, &["--display-scene"]);
    assert!(!result.status.success() && !output.exists());
    assert!(String::from_utf8_lossy(&result.stderr).contains("turn off Walk Cycle"));
    fs::remove_dir_all(dir).unwrap();
}
