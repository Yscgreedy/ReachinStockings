use reachin_core::{
    fabric::Fabric,
    staple::{Profile, generate},
};
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn run(input: &Path, output: &Path, extra: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .args(["yarn-sample", "--staple"])
        .arg(input)
        .arg("--out").arg(output)
        .args(extra)
        .output().unwrap()
}

#[test]
fn source_staple_paths_become_meter_scale_obj_surfaces() {
    let root = std::env::temp_dir().join(format!(
        "reachin-staple-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let input = root.join("input.json");
    let a = root.join("a");
    let b = root.join("b");
    // Real generator with a small valid deterministic source, keeping CI I/O bounded.
    let mut doc: Value = serde_json::from_str(include_str!(
        "../../../../validation/staple-v1/sheer-plated.json"
    )).unwrap();
    doc["fabric"][0]["yarn"]["strands"][0]["construction"]["spun"]["staple_length_mm"] = 2.into();
    doc["profile"]["length_mm"]["min"] = 2.into();
    doc["profile"]["length_mm"]["max"] = 2.into();
    doc["profile"]["hair_mm"]["min"] = 0.5.into();
    doc["profile"]["hair_mm"]["max"] = 0.5.into();
    doc["profile"]["hairs_per_mm"]["min"] = 0.02.into();
    doc["profile"]["hairs_per_mm"]["max"] = 0.02.into();
    let bytes = serde_json::to_vec(&doc).unwrap();
    fs::write(&input, &bytes).unwrap();
    let fabric: Fabric = serde_json::from_value(doc["fabric"].clone()).unwrap();
    let profile: Profile = serde_json::from_value(doc["profile"].clone()).unwrap();
    let coupon = generate(&fabric, &profile, doc["seed"].as_u64().unwrap(),
        doc["material_id"].as_u64().unwrap()).unwrap();
    for dest in [&a, &b] {
        let result = run(&input, dest, &[]);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert_eq!(fs::read(dest.join("source.json")).unwrap(), bytes);
    }
    for file in ["staple.obj", "source.json", "report.json"] {
        assert_eq!(fs::read(a.join(file)).unwrap(), fs::read(b.join(file)).unwrap());
    }
    let report: Value = serde_json::from_slice(&fs::read(a.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["source"], "derived");
    assert_eq!(report["units"], "m");
    assert_eq!(report["plating_geometry"], false);
    assert!((report["plating_ug"].as_f64().unwrap() - coupon.plating_ug).abs() < 1e-9);
    let text = fs::read_to_string(a.join("staple.obj")).unwrap();
    assert!(text.contains("g body\n") && text.contains("g hair\n"));
    let mut objects = text.split("\no ").skip(1);
    let metadata = report["objects"].as_array().unwrap();
    assert_eq!(metadata.len(), coupon.body.len() + coupon.hairs.len());
    let mut first = 1usize;
    for (i, path) in coupon.body.iter().chain(&coupon.hairs).enumerate() {
        let obj = objects.next().unwrap();
        let m = &metadata[i];
        let lines: Vec<_> = obj.lines().collect();
        assert_eq!(lines[0], m["object"].as_str().unwrap());
        assert!((m["mass_ug"].as_f64().unwrap() - path.mass_ug).abs() < 1e-9);
        let vertices: Vec<Vec<f64>> = lines.iter().filter_map(|line| line.strip_prefix("v "))
            .map(|s| s.split_whitespace().map(|v| v.parse().unwrap()).collect()).collect();
        let faces: Vec<Vec<usize>> = lines.iter().filter_map(|line| line.strip_prefix("f "))
            .map(|s| s.split_whitespace().map(|v| v.parse().unwrap()).collect()).collect();
        assert_eq!(vertices.len(), path.points_mm.len() * 8);
        assert_eq!(faces.len(), (path.points_mm.len() - 1) * 8 + 2);
        assert_eq!(m["vertices"].as_u64().unwrap(), vertices.len() as u64);
        assert_eq!(m["polygons"].as_u64().unwrap(), faces.len() as u64);
        assert!(faces.iter().all(|f| (f.len() == 4 || f.len() == 8)
            && f.iter().all(|v| (first..first + vertices.len()).contains(v))));
        for (ring, center) in vertices.as_chunks::<8>().0.iter().zip(&path.points_mm) {
            for vertex in ring {
                let r = center.iter().zip(vertex).map(|(v,c)| (v / 1000. - c).powi(2)).sum::<f64>().sqrt();
                assert!((r - path.diameter_um * 0.5e-6).abs() < 2e-12);
            }
            for k in 0..3 {
                let mean = ring.iter().map(|v| v[k]).sum::<f64>() / 8.;
                assert!((mean - center[k] / 1000.).abs() < 1e-12);
            }
        }
        first += vertices.len();
    }
    assert!(objects.next().is_none());

    // Replays never replace an output directory. Unsupported input/flags
    // must not create or modify output.
    assert!(!run(&input, &a, &[]).status.success());
    assert_eq!(fs::read(a.join("source.json")).unwrap(), bytes);
    let denied = root.join("denied");
    assert!(!run(&input, &denied, &["--stretch", "1.5"]).status.success());
    assert!(!denied.exists());
    doc["profile"]["version"] = 2.into();
    fs::write(&input, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(!run(&input, &denied, &[]).status.success());
    assert!(!denied.exists());
    fs::remove_dir_all(root).unwrap();
}
