use std::{collections::HashMap, fmt::Write};

use reachin_geometry::GeneratedMesh;

pub struct ObjExport {
    pub text: String,
    pub quads: usize,
    pub triangles: usize,
}

/// Use a cyclic key so a triangle's first vertex can differ without changing its winding.
fn oriented_triangle([a, b, c]: [u32; 3]) -> [u32; 3] {
    [a, b, c].min([b, c, a]).min([c, a, b])
}

fn write_face(out: &mut String, face: &[u32]) {
    out.push('f');
    for &index in face {
        let i = index + 1;
        let _ = write!(out, " {i}/{i}/{i}");
    }
    out.push('\n');
}

/// Preserve quads backed by the render triangles, and write all remaining triangles.
pub fn build_obj(mesh: &GeneratedMesh) -> ObjExport {
    build_obj_with_precision(mesh, false)
}

/// Static render subdivision may contain submicrometre positions or UV edges.
/// Preserve exact finite f32 values in the OBJ without changing the legacy exporter.
pub(crate) fn build_refined_obj(mesh: &GeneratedMesh) -> ObjExport {
    build_obj_with_precision(mesh, true)
}

fn build_obj_with_precision(mesh: &GeneratedMesh, roundtrip: bool) -> ObjExport {
    let triangles = mesh.indices.as_chunks::<3>().0;
    let mut out = String::with_capacity(mesh.vertices.len() * 64 + triangles.len() * 32);
    let _ = writeln!(out, "# ReachinStockings OBJ");
    let _ = writeln!(out, "o {}", mesh.name);

    if roundtrip {
        for v in &mesh.vertices {
            let [x, y, z] = v.position;
            let _ = writeln!(out, "v {x} {y} {z}");
        }
        for v in &mesh.vertices {
            let [u, v] = v.uv;
            let _ = writeln!(out, "vt {u} {v}");
        }
        for v in &mesh.vertices {
            let [x, y, z] = v.normal;
            let _ = writeln!(out, "vn {x} {y} {z}");
        }
    } else {
        for v in &mesh.vertices {
            let _ = writeln!(
                out,
                "v {:.6} {:.6} {:.6}",
                v.position[0], v.position[1], v.position[2]
            );
        }
        for v in &mesh.vertices {
            let _ = writeln!(out, "vt {:.6} {:.6}", v.uv[0], v.uv[1]);
        }
        for v in &mesh.vertices {
            let _ = writeln!(
                out,
                "vn {:.6} {:.6} {:.6}",
                v.normal[0], v.normal[1], v.normal[2]
            );
        }
    }

    let mut quads = 0;
    let mut remaining = HashMap::<[u32; 3], usize>::new();
    if !mesh.quads.is_empty() {
        for &tri in triangles {
            *remaining.entry(oriented_triangle(tri)).or_default() += 1;
        }
        for &quad @ [a, b, c, d] in &mesh.quads {
            let first = oriented_triangle([a, b, c]);
            let second = oriented_triangle([a, c, d]);
            if remaining.get(&first).copied().unwrap_or_default() < 1 + usize::from(first == second)
                || remaining.get(&second).copied().unwrap_or_default() == 0
            {
                continue;
            }
            *remaining.get_mut(&first).unwrap() -= 1;
            *remaining.get_mut(&second).unwrap() -= 1;
            write_face(&mut out, &quad);
            quads += 1;
        }
    }

    let mut triangle_faces = 0;
    for &tri in triangles {
        if !mesh.quads.is_empty() {
            let count = remaining.get_mut(&oriented_triangle(tri)).unwrap();
            if *count == 0 {
                continue;
            }
            *count -= 1;
        }
        write_face(&mut out, &tri);
        triangle_faces += 1;
    }

    ObjExport {
        text: out,
        quads,
        triangles: triangle_faces,
    }
}

/// Return OBJ text while preserving both quad and triangle faces, despite the
/// historical function name. Use [build_obj] to get explicit polygon counts.
pub fn build_quad_obj(mesh: &GeneratedMesh) -> String {
    build_obj(mesh).text
}

/// Export standalone modular accessories as grouped OBJ (`g` + `usemtl`).
pub fn build_accessories_obj(parts: &[reachin_geometry::AccessoryPartMesh]) -> ObjExport {
    let mut out = String::from("# ReachinStockings Modular Accessories OBJ\n");
    let mut v_offset = 0usize;
    let mut total_quads = 0usize;
    let mut total_tris = 0usize;

    for part in parts {
        let mesh = &part.mesh;
        if mesh.indices.is_empty() {
            continue;
        }
        let safe_name = part.mesh.name.replace(' ', "_");
        let _ = writeln!(out, "g {safe_name}");
        let _ = writeln!(out, "usemtl MI_{safe_name}");
        for v in &mesh.vertices {
            let _ = writeln!(out, "v {:.6} {:.6} {:.6}", v.position[0], v.position[1], v.position[2]);
        }
        for v in &mesh.vertices {
            let _ = writeln!(out, "vt {:.6} {:.6}", v.uv[0], v.uv[1]);
        }
        for v in &mesh.vertices {
            let _ = writeln!(out, "vn {:.6} {:.6} {:.6}", v.normal[0], v.normal[1], v.normal[2]);
        }
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = tri[0] as usize + v_offset + 1;
            let b = tri[1] as usize + v_offset + 1;
            let c = tri[2] as usize + v_offset + 1;
            let _ = writeln!(out, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}");
            total_tris += 1;
        }
        total_quads += mesh.quads.len();
        v_offset += mesh.vertices.len();
    }

    ObjExport {
        text: out,
        quads: total_quads,
        triangles: total_tris,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use reachin_geometry::GarmentVertex;

    #[test]
    fn preserves_legacy_obj_builder_api() {
        let mesh = GeneratedMesh {
            name: "MixedTopology".to_owned(),
            vertices: vec![GarmentVertex::zeroed(); 5],
            quads: vec![[0, 1, 2, 3]],
            indices: vec![0, 1, 2, 0, 2, 3, 0, 3, 4],
            squish_morph_deltas: Vec::new(),
        };
        let obj = build_obj(&mesh);
        assert_eq!((obj.quads, obj.triangles), (1, 1));
        let legacy_builder: fn(&GeneratedMesh) -> String = build_quad_obj;
        assert_eq!(legacy_builder(&mesh), obj.text);
    }

    #[test]
    fn quad_consumes_only_its_own_oriented_triangles() {
        let mesh = GeneratedMesh {
            name: "QuadAndDuplicate".to_owned(),
            vertices: vec![GarmentVertex::zeroed(); 4],
            quads: vec![[0, 1, 2, 3], [0, 3, 2, 1]],
            // The first triangle starts at vertex 1. One extra copy must survive.
            indices: vec![1, 2, 0, 0, 2, 3, 0, 1, 2],
            squish_morph_deltas: Vec::new(),
        };
        let obj = build_obj(&mesh);
        assert_eq!((obj.quads, obj.triangles), (1, 1));
        let faces: Vec<_> = obj
            .text
            .lines()
            .filter(|line| line.starts_with("f "))
            .collect();
        assert_eq!(faces[0], "f 1/1/1 2/2/2 3/3/3 4/4/4");
        assert_eq!(faces[1].split_whitespace().count(), 4);
    }
}
