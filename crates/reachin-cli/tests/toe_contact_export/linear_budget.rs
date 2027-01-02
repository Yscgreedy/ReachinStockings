//! End-to-end oracle over the *exported* indexed triangles, after tangent splits.
//! No collision solver is re-run by the density switch.
use super::{Scratch, invoke, u32_at};
use reachin_core::{BuiltinMannequin, CutType, Recipe};
use reachin_core::render_budget::RenderTriangleBudget::{Fourfold, Original, Sixteenfold};
use serde_json::Value;
use std::{fs, path::Path};

type P = [f32; 3];
type Tri = [P; 3];

fn triangles(path: &Path) -> Vec<Tri> {
    let data = fs::read(path).unwrap();
    assert_eq!(&data[..4], b"glTF");
    let end = 20 + u32_at(&data, 12);
    let j: Value = serde_json::from_slice(&data[20..end]).unwrap();
    let n = |v: &Value| v.as_u64().unwrap() as usize;
    let prim = &j["meshes"][0]["primitives"][0];
    let span = |id: &Value, component, shape, default_stride| {
        let a = &j["accessors"][n(id)];
        assert_eq!(n(&a["componentType"]), component);
        assert_eq!(a["type"].as_str().unwrap(), shape);
        let view = &j["bufferViews"][n(&a["bufferView"])];
        (end + 8 + view["byteOffset"].as_u64().unwrap_or(0) as usize
            + a["byteOffset"].as_u64().unwrap_or(0) as usize,
         view["byteStride"].as_u64().map(|v| v as usize).unwrap_or(default_stride), n(&a["count"]))
    };
    let (p0, ps, pc) = span(&prim["attributes"]["POSITION"], 5126, "VEC3", 12);
    let (i0, is, ic) = span(&prim["indices"], 5125, "SCALAR", 4);
    assert_eq!(ic % 3, 0);
    (0..ic/3).map(|tri| std::array::from_fn(|corner| {
        let i = u32_at(&data, i0 + (3*tri + corner)*is);
        assert!(i < pc);
        std::array::from_fn(|axis| f32::from_bits(u32_at(&data, p0+i*ps+4*axis) as u32))
    })).collect()
}

fn obj_triangles(path: &Path) -> Vec<Tri> {
    let mut points = Vec::<P>::new();
    let mut tris = Vec::new();
    for line in fs::read_to_string(path).unwrap().lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => points.push(std::array::from_fn(|_| fields.next().unwrap().parse().unwrap())),
            Some("f") => {
                tris.push(std::array::from_fn(|_| {
                    let index: usize = fields.next().unwrap().split('/').next().unwrap().parse().unwrap();
                    points[index-1]
                }));
                assert!(fields.next().is_none(), "refined render OBJ must consist of triangles");
            }
            _ => (),
        }
    }
    tris
}

fn face_key(tri: Tri) -> [[u32; 3]; 3] {
    // Cyclic permutations preserve winding; never sort individual corners.
    let [a,b,c] = tri.map(|p| p.map(|v| if v == 0.0 { 0 } else { v.to_bits() }));
    [a,b,c].min([b,c,a]).min([c,a,b])
}

fn verify_partition(parent: &[Tri], rendered: &[Tri], n: usize) {
    assert_eq!(rendered.len(), parent.len()*n*n);
    for (i, (src, children)) in parent.iter().zip(rendered.chunks_exact(n*n)).enumerate() {
        // Compute directly from the exported original fitted face, independently
        // of production vertex IDs, edge tables, tangent splits and source refs.
        let p = |b: usize, c: usize| -> P {
            let w = [n-b-c, b, c];
            std::array::from_fn(|k| {
                (src.iter().zip(w).map(|(v,w)| f64::from(v[k])*w as f64).sum::<f64>() / n as f64) as f32
            })
        };
        let mut expected = Vec::with_capacity(n*n);
        for c in 0..n {
            for b in 0..n-c {
                expected.push(face_key([p(b,c),p(b+1,c),p(b,c+1)]));
                if b+c+1 < n {
                    expected.push(face_key([p(b+1,c),p(b+1,c+1),p(b,c+1)]));
                }
            }
        }
        let mut actual: Vec<_> = children.iter().copied().map(face_key).collect();
        expected.sort_unstable();
        actual.sort_unstable();
        assert_eq!(actual, expected, "LOD0 parent face {i}: missing, moved or rewound child");
    }
}

fn receipt(dir: &Path) -> Value {
    serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap()
}

#[test]
fn toe_contact_linear_budget_delivers_same_fitted_surface() {
    let tmp = Scratch::new();
    let file = tmp.0.join("request.json");
    for (idx, body) in [BuiltinMannequin::Cc0FemaleStandard, BuiltinMannequin::Cc0FemaleAthletic].into_iter().enumerate() {
        let mut r = Recipe::default();
        r.pose.mannequin = body;
        r.silhouette.cut_type = CutType::Pantyhose;
        r.silhouette.s_end = 0.90;
        r.silhouette.thigh_squish = 0.0;
        r.silhouette.open_toe = false;
        r.export.macro_resolution = 128;
        r.export.micro_resolution = 32;
        r.export.export_lods = true;
        let run = |recipe: &Recipe, dir: &Path| {
            fs::write(&file, recipe.to_json_pretty().unwrap()).unwrap();
            let result = invoke(&file, dir, true);
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        };
        let coarse = tmp.0.join(format!("coarse-{idx}"));
        run(&r, &coarse);
        let baseline = receipt(&coarse);
        let faces = triangles(&coarse.join("stocking_lod0.glb"));
        for (mode,n) in [(Original {},1), (Fourfold {},2), (Sixteenfold {},4)] {
            let dir = tmp.0.join(format!("density-{idx}-{n}"));
            r.export.render_triangle_budget = Some(mode);
            run(&r, &dir);
            let j = receipt(&dir);
            assert_eq!(j["toe_contact"], baseline["toe_contact"]);
            assert_eq!(j["static_contact_lod0"], baseline["static_contact_lod0"]);
            let budget = &j["render_triangle_budget"];
            assert_eq!(budget["geometry_basis"], "toe_contact_fitted_lod0");
            assert_eq!(budget["actual_triangles"].as_u64(), Some((faces.len()*n*n) as u64));
            assert_eq!(budget["original_triangles"].as_u64(), Some(faces.len() as u64));
            let rendered = triangles(&dir.join("stocking_lod0.glb"));
            verify_partition(&faces, &rendered, n);
            if n > 1 {
                assert_eq!(j["style_topology"]["lod0_weld_basis"], "inherited_original_dyadic");
                assert_eq!(obj_triangles(&dir.join("stocking_subd.obj")), rendered);
            } else {
                assert_eq!(fs::read(dir.join("stocking_subd.obj")).unwrap(),
                           fs::read(coarse.join("stocking_subd.obj")).unwrap());
            }
            for level in [1,2] {
                let lod = format!("stocking_lod{level}.glb");
                assert_eq!(triangles(&dir.join(&lod)), triangles(&coarse.join(&lod)));
            }
            let material = "openpbr_material.json";
            assert_eq!(fs::read(dir.join(material)).unwrap(), fs::read(coarse.join(material)).unwrap());
        }
        let mut request = serde_json::to_value(&r).unwrap();
        request["export"]["render_triangle_budget"] = serde_json::json!({"mode":"custom", "triangles":50000});
        fs::write(&file, serde_json::to_vec(&request).unwrap()).unwrap();
        let refused = tmp.0.join(format!("refused-{idx}"));
        let result = invoke(&file, &refused, true);
        assert!(!result.status.success() && !refused.exists());
        assert!(String::from_utf8_lossy(&result.stderr).contains("custom targets"));
    }
}
