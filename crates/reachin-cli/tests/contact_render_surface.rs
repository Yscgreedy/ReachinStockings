use reachin_core::{
    BuiltinMannequin, CutType, ExportFitBasis, PosePreset, Recipe,
    render_budget::RenderTriangleBudget,
};
use serde_json::Value;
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
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("reachin-curved-{}-{stamp}", std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(root: &Path, recipe: &Recipe, out: &Path, extras: &[&str]) -> Output {
    let input = root.join("recipe.rsk.json");
    fs::write(&input, recipe.to_json_pretty().unwrap()).unwrap();
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .arg("export").arg("--recipe").arg(input).arg("--out").arg(out)
        .args(extras).output().unwrap()
}

fn baseline_recipe() -> Recipe {
    let mut r = Recipe::default();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    r.silhouette.cut_type = CutType::Pantyhose;
    r.silhouette.s_end = 0.90;
    r.silhouette.open_toe = false;
    r.silhouette.thigh_squish = 0.0;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    r.export.export_body_squish_morph = false;
    r.export.render_triangle_budget = Some(RenderTriangleBudget::Fourfold {});
    r.export.macro_resolution = 256;
    r.export.micro_resolution = 32;
    r
}

fn num(x: &Value) -> usize { x.as_u64().unwrap() as usize }
fn read_u32(b: &[u8]) -> u32 { u32::from_le_bytes(b[..4].try_into().unwrap()) }
fn floats<const N: usize>(b: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_bits(read_u32(&b[4*i..])))
}

struct Glb {
    json: Value,
    bytes: Vec<u8>,
    binary: usize,
}
impl Glb {
    fn new(p: &Path) -> Self {
        let bytes = fs::read(p).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        let j_end = 20 + read_u32(&bytes[12..]) as usize;
        let json = serde_json::from_slice(&bytes[20..j_end]).unwrap();
        Self { json, bytes, binary: j_end + 8 }
    }
    fn primitive(&self) -> &Value { &self.json["meshes"][0]["primitives"][0] }
    fn accessor(&self, id: &Value, component: usize, shape: &str, width: usize) -> Vec<&[u8]> {
        let a = &self.json["accessors"][num(id)];
        assert_eq!(num(&a["componentType"]), component);
        assert_eq!(a["type"], shape);
        let v = &self.json["bufferViews"][num(&a["bufferView"])];
        let offset = self.binary + v["byteOffset"].as_u64().unwrap_or(0) as usize
            + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let stride = v["byteStride"].as_u64().map_or(width, |x| x as usize);
        (0..num(&a["count"]))
            .map(|i| &self.bytes[offset + i*stride..offset + i*stride + width])
            .collect()
    }
    fn per_corner(&self, key: &str, component: usize, shape: &str, width: usize) -> Vec<&[u8]> {
        let vertices = self.accessor(&self.primitive()["attributes"][key], component, shape, width);
        self.accessor(&self.primitive()["indices"], 5125, "SCALAR", 4)
            .into_iter().map(|b| vertices[read_u32(b) as usize]).collect()
    }
}

#[derive(Debug, PartialEq)]
struct Corner {
    position: [f32; 3],
    uv: [f32; 2],
    normal: [f32; 3],
}

fn obj_corners(path: &Path) -> Vec<Corner> {
    let (mut points, mut uv, mut normals) = (Vec::new(), Vec::new(), Vec::new());
    let mut corners = Vec::new();
    for line in fs::read_to_string(path).unwrap().lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => points.push(std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap())),
            Some("vt") => uv.push(std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap())),
            Some("vn") => normals.push(std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap())),
            Some("f") => {
                let face: Vec<_> = fields.map(|v| {
                    let [p, u, n]: [usize; 3] = v.split('/').map(|i| i.parse().unwrap())
                        .collect::<Vec<_>>().try_into().unwrap();
                    let [u, v] = uv[u - 1];
                    Corner { position: points[p - 1], uv: [u, 1.0 - v], normal: normals[n - 1] }
                }).collect();
                assert_eq!(face.len(), 3);
                corners.extend(face);
            }
            _ => (),
        }
    }
    corners
}

fn read_glb(glb: &Glb) -> Vec<Corner> {
    glb.per_corner("POSITION", 5126, "VEC3", 12).into_iter().map(floats::<3>)
        .zip(glb.per_corner("TEXCOORD_0", 5126, "VEC2", 8).into_iter().map(floats::<2>))
        .zip(glb.per_corner("NORMAL", 5126, "VEC3", 12).into_iter().map(floats::<3>))
        .map(|((position,uv),normal)| Corner { position, uv, normal }).collect()
}

fn area(tri: &[Corner]) -> [f64; 3] {
    let delta = |k: usize| std::array::from_fn::<_, 3, _>(|j| {
        f64::from(tri[k].position[j]) - f64::from(tri[0].position[j])
    });
    let [a,b,c] = delta(1usize);
    let [d,e,f] = delta(2usize);
    [b*f-c*e, c*d-a*f, a*e-b*d]
}

fn verify_refinement_scope(recipe: &Recipe, linear: &[Corner], curved: &[Corner]) -> usize {
    // Generate the trusted ordinary source from the request, not the curve
    // receipt. Independently reconstruct the four ordered child triangles.
    let source = reachin_geometry::generate_stocking_assets(recipe).lod0;
    let faces = source.indices.as_chunks::<3>().0;
    assert_eq!(faces.len() * 12, linear.len());
    assert_eq!(linear.len(), curved.len());
    let pair = |a: u32, b: u32| [a.min(b), a.max(b)];
    let eligible = |f: &[u32;3]| f.iter().all(|&i| {
        (0.28..0.58).contains(&source.vertices[i as usize].s_param)
    });
    let mut incident = BTreeMap::<[u32;2], (usize,bool)>::new();
    for f in faces {
        let [a,b,c] = *f;
        for edge in [pair(a,b),pair(b,c),pair(c,a)] {
            let status = incident.entry(edge).or_insert((0,true));
            status.0 += 1;
            status.1 &= eligible(f);
        }
    }
    let bits = |v: [f32;3]| v.map(f32::to_bits);
    let midpoint = |a: [f32;3], b: [f32;3]| std::array::from_fn(|i| {
        ((f64::from(a[i]) + f64::from(b[i])) * 0.5) as f32
    });
    let (mut moved, mut protected) = (0,0);
    let mut changed_faces = 0;
    for ((f, old), new) in faces.iter().zip(linear.chunks_exact(12)).zip(curved.chunks_exact(12)) {
        let [a,b,c] = *f;
        let [p,q,r] = f.map(|i| source.vertices[i as usize].position);
        let ab = (midpoint(p,q), Some(pair(a,b)));
        let bc = (midpoint(q,r), Some(pair(b,c)));
        let ca = (midpoint(r,p), Some(pair(c,a)));
        let expected = [(p,None),ab,ca, ab,bc,ca, ca,bc,(r,None), ab,(q,None),bc];
        for ((old,new),(expect,edge)) in old.iter().zip(new).zip(expected) {
            assert_eq!(old.position, expect, "linear parent and dyadic child differ");
            if edge.is_none_or(|e| incident[&e] != (2,true)) {
                assert_eq!(bits(old.position), bits(new.position), "protected corner moved");
                assert_eq!(bits(old.normal), bits(new.normal), "protected corner normal changed");
                protected += 1;
            } else if bits(old.position) != bits(new.position) {
                moved += 1;
            }
        }
        for (ta,tb) in old.chunks_exact(3).zip(new.chunks_exact(3)) {
            if ta.iter().zip(tb).any(|(a,b)| bits(a.position) != bits(b.position)) {
                let (a,b) = (area(ta),area(tb));
                let p = a.iter().zip(b).map(|(&x,y)| x*y).sum::<f64>();
                let n = a.into_iter().map(|x| x*x).sum::<f64>();
                assert!(n > 0.0 && p >= 0.9*n, "changed face altered orientation/area");
                changed_faces += 1;
            }
        }
    }
    assert!(moved > 0 && protected > 0);
    changed_faces
}

#[test]
fn contact_render_surface_changes_actual_4x_glb_and_obj_without_changing_domains() {
    let tmp = Scratch::new();
    let linear = tmp.0.join("linear");
    let curved = tmp.0.join("curved");
    let recipe = baseline_recipe();
    for (out, args) in [(&linear, &[][..]), (&curved, &["--contact-render-surface"][..])] {
        let result = run(&tmp.0, &recipe, out, args);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    }
    let manifest = |out: &Path| -> Value {
        serde_json::from_slice(&fs::read(out.join("manifest.json")).unwrap()).unwrap()
    };
    let l = manifest(&linear);
    let c = manifest(&curved);
    assert!(l.get("contact_render_surface").is_none());
    assert_eq!(l["lod_budgets"], c["lod_budgets"]);
    assert_eq!(c["render_triangle_budget"]["geometry_basis"], "bounded_curved_lod0");
    let receipt = &c["contact_render_surface"]["geometry"];
    assert!(num(&receipt["moved_samples"]) > 0 && num(&receipt["protected_render_vertices"]) > 0);
    assert!(receipt["gap_target_rms_after_m"].as_f64().unwrap() < receipt["gap_target_rms_before_m"].as_f64().unwrap());
    assert!(receipt["min_projected_area_ratio"].as_f64().unwrap() >= 0.9);
    assert!(receipt["max_move_m"].as_f64().unwrap() <= 0.00049);
    let a = Glb::new(&linear.join("stocking_lod0.glb"));
    let b = Glb::new(&curved.join("stocking_lod0.glb"));
    let before = read_glb(&a);
    let after = read_glb(&b);
    let changed_faces = verify_refinement_scope(&recipe, &before, &after);
    assert!(changed_faces > 0 && changed_faces < after.len()/3);
    assert_eq!(changed_faces, num(&receipt["changed_triangles"]));
    assert_eq!(after.len()/3, num(&c["lod_budgets"]["lod0_tris"]));
    for (key, comp, shape, width) in [("TEXCOORD_0",5126,"VEC2",8),("JOINTS_0",5123,"VEC4",8),("WEIGHTS_0",5126,"VEC4",16)] {
        assert!(a.per_corner(key, comp, shape, width) == b.per_corner(key, comp, shape, width), "{key}");
    }
    assert!(before.iter().zip(&after).any(|(a,b)| a.normal != b.normal));
    for (v,t) in after.iter().zip(b.per_corner("TANGENT", 5126, "VEC4", 16).into_iter().map(floats::<4>)) {
        let n = v.normal;
        assert!(n.into_iter().chain(t).all(f32::is_finite));
        assert!((n.iter().map(|x| x*x).sum::<f32>() - 1.0).abs() < 1e-4);
        assert!((t[..3].iter().map(|x| x*x).sum::<f32>() - 1.0).abs() < 1e-4);
        assert!((n[0]*t[0] + n[1]*t[1] + n[2]*t[2]).abs() < 1e-4);
        assert_eq!(t[3].abs(), 1.0);
    }
    assert_eq!(obj_corners(&linear.join("stocking_subd.obj")), before);
    assert_eq!(obj_corners(&curved.join("stocking_subd.obj")), after);
    for filename in ["stocking_lod1.glb","stocking_lod2.glb","openpbr_material.json"] {
        assert!(fs::read(linear.join(filename)).unwrap() == fs::read(curved.join(filename)).unwrap(), "{filename}");
    }
    for entry in fs::read_dir(linear.join("textures")).unwrap() {
        let entry = entry.unwrap();
        assert!(fs::read(entry.path()).unwrap() == fs::read(curved.join("textures").join(entry.file_name())).unwrap());
    }
    let saved = fs::read(curved.join("manifest.json")).unwrap();
    assert!(!run(&tmp.0, &recipe, &curved, &["--contact-render-surface"]).status.success());
    assert_eq!(fs::read(curved.join("manifest.json")).unwrap(), saved);
}

#[test]
fn contact_render_surface_refuses_unsupported_scope_before_output() {
    let tmp = Scratch::new();
    let valid = baseline_recipe();
    let variants: [fn(&mut Recipe); 8] = [
        |r| r.pose.mannequin = BuiltinMannequin::Cc0FemaleAthletic,
        |r| r.pose.preset = PosePreset::HighHeel,
        |r| r.silhouette.open_toe = true,
        |r| r.export.render_triangle_budget = Some(RenderTriangleBudget::Sixteenfold {}),
        |r| r.export.fit_basis = ExportFitBasis::PreviewShape,
        |r| r.export.export_body_squish_morph = true,
        |r| r.export.display_scene = true,
        |r| r.body_mesh_path = Some("not-read.obj".into()),
    ];
    for (i, mutate) in variants.into_iter().enumerate() {
        let mut recipe = valid.clone();
        mutate(&mut recipe);
        let out = tmp.0.join(i.to_string());
        let result = run(&tmp.0, &recipe, &out, &["--contact-render-surface"]);
        assert!(!result.status.success() && !out.exists(), "variant {i}");
    }
    for conflicting in ["--toe-contact","--blender-knit-axis"] {
        let out = tmp.0.join("conflict");
        assert!(!run(&tmp.0, &valid, &out, &["--contact-render-surface", conflicting]).status.success());
        assert!(!out.exists());
    }
}
