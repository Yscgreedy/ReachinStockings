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
        v_offset += mesh.vertices.len();
    }

    ObjExport {
        text: out,
        // Accessory OBJ writes every render triangle, never an authored quad.
        quads: 0,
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

    // Independent local text reader for this exporter contract, not a general
    // OBJ importer. Keep all three indices separate so aliasing a UV/normal
    // or welding spatially coincident vertices cannot pass unnoticed.
    #[derive(Debug, Default)]
    struct Parsed {
        positions: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        normals: Vec<[f32; 3]>,
        faces: Vec<Vec<[usize; 3]>>,
        groups: Vec<(String, usize)>,
        materials: Vec<(String, usize)>,
    }

    fn components<'a, const N: usize>(fields: impl Iterator<Item = &'a str>) -> [f32; N] {
        let values: Vec<f32> = fields
            .map(|s| s.parse::<f32>().unwrap())
            .collect();
        let values: [f32; N] = values.try_into().unwrap();
        assert!(values.iter().all(|x| x.is_finite()));
        values
    }

    fn parse_obj(text: &str) -> Parsed {
        let mut parsed = Parsed::default();
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            match fields.next() {
                Some("v") => parsed.positions.push(components(fields)),
                Some("vt") => parsed.uvs.push(components(fields)),
                Some("vn") => {
                    let n: [f32; 3] = components(fields);
                    assert!(n.iter().map(|x| x * x).sum::<f32>() > 0.);
                    parsed.normals.push(n);
                }
                Some("f") => {
                    let face: Vec<[usize; 3]> = fields
                        .map(|corner| {
                            let ids: Vec<usize> = corner
                                .split('/')
                                .map(|id| id.parse::<usize>().unwrap().checked_sub(1).unwrap())
                                .collect();
                            let ids: [usize; 3] = ids.try_into().unwrap();
                            assert!(ids[0] < parsed.positions.len());
                            assert!(ids[1] < parsed.uvs.len());
                            assert!(ids[2] < parsed.normals.len());
                            ids
                        })
                        .collect();
                    assert!(matches!(face.len(), 3 | 4));
                    parsed.faces.push(face);
                }
                Some("g") => parsed.groups.push((fields.next().unwrap().into(), parsed.faces.len())),
                Some("usemtl") => parsed.materials.push((fields.next().unwrap().into(), parsed.faces.len())),
                Some("#" | "o") | None => (),
                other => panic!("unexpected exporter directive: {other:?}"),
            }
        }
        parsed
    }

    fn assert_vertex_streams(parsed: &Parsed, vertices: &[GarmentVertex]) {
        assert_eq!(parsed.positions.len(), vertices.len());
        assert_eq!(parsed.uvs.len(), vertices.len());
        assert_eq!(parsed.normals.len(), vertices.len());
        for (i, vertex) in vertices.iter().enumerate() {
            for (actual, source) in parsed.positions[i]
                .into_iter()
                .zip(vertex.position)
                .chain(parsed.uvs[i].into_iter().zip(vertex.uv))
                .chain(parsed.normals[i].into_iter().zip(vertex.normal))
            {
                // Six decimal legacy format, with a small allowance for
                // parsing to f32 (the fixture coordinates have |x| <= 2).
                assert!((actual - source).abs() <= 6e-7, "vertex {i}: {actual} != {source}");
            }
        }
    }

    fn vertex(position: [f32; 3], uv: [f32; 2], normal: [f32; 3]) -> GarmentVertex {
        GarmentVertex { position, uv, normal, ..GarmentVertex::zeroed() }
    }

    // Compare oriented triangle multisets through cyclic rotation only.
    // Expanding polygons by AC here is an explicit convention of the test;
    // OBJ does not require downstream triangulators to choose that diagonal.
    fn cyclic_key(mut triangle: [usize; 3]) -> [usize; 3] {
        let first = (0..3).min_by_key(|&i| triangle[i]).unwrap();
        triangle.rotate_left(first);
        triangle
    }

    #[test]
    fn legacy_mixed_obj_preserves_oriented_source_faces_and_seam_indices() {
        let mesh = GeneratedMesh {
            name: "NonPlanarMixed".into(),
            vertices: vec![
                vertex([0.12345678, 0., 0.], [0., 0.12345678], [0., 0., 1.]),
                vertex([0.9, 0., 0.], [0.4, 0.12345678], [0., 0., 1.]),
                vertex([0.9, 0.9, 0.2], [0.4, 0.8], [0.1961161, 0., 0.9805807]),
                vertex([0.12345678, 0.9, 0.], [0., 0.8], [0., 0., 1.]),
                // Duplicate source position but a separate UV and index.
                vertex([0.12345678, 0., 0.], [1., 0.12345678], [0., 0., 1.]),
                vertex([1.8, 0., 0.], [1.25, 0.12345678], [0., 0., 1.]),
                vertex([1.8, 0.9, 0.25], [1.25, 0.8], [0.2425356, 0., 0.9701425]),
                vertex([0.12345678, 0.9, 0.], [1., 0.8], [0., 0., 1.]),
                vertex([0., 0.4, 0.3], [0.02, 0.5], [1., 0., 0.]),
            ],
            quads: vec![[0, 1, 2, 3], [4, 5, 6, 7]],
            // AC cyclic rotations, BD cyclic rotations, cap, duplicate AC.
            indices: vec![1, 2, 0, 2, 3, 0, 5, 7, 4, 6, 7, 5, 0, 3, 8, 0, 1, 2],
            squish_morph_deltas: vec![],
        };
        let exported = build_obj(&mesh);
        assert_eq!(exported.text, build_obj(&mesh).text);
        let parsed = parse_obj(&exported.text);
        assert_vertex_streams(&parsed, &mesh.vertices);
        assert_eq!(parsed.positions[0], parsed.positions[4]);
        assert_ne!(parsed.uvs[0], parsed.uvs[4]);
        assert_eq!((exported.quads, exported.triangles), (1, 4));
        assert_eq!(parsed.faces.iter().filter(|f| f.len() == 4).count(), exported.quads);
        assert_eq!(parsed.faces.iter().filter(|f| f.len() == 3).count(), exported.triangles);
        let expected = [vec![0, 1, 2, 3], vec![1, 2, 0], vec![5, 7, 4], vec![6, 7, 5], vec![0, 3, 8]];
        let mut expanded = Vec::new();
        for (face, expected) in parsed.faces.iter().zip(&expected) {
            assert_eq!(*face, expected.iter().map(|&i| [i; 3]).collect::<Vec<_>>());
            let ids: Vec<_> = face.iter().map(|c| c[0]).collect();
            expanded.push(cyclic_key([ids[0], ids[1], ids[2]]));
            if ids.len() == 4 {
                expanded.push(cyclic_key([ids[0], ids[2], ids[3]]));
            }
        }
        assert_eq!(parsed.faces.len(), expected.len());
        let mut source: Vec<_> = mesh.indices.as_chunks::<3>().0.iter()
            .map(|ids| cyclic_key(ids.map(|id| id as usize))).collect();
        source.sort_unstable();
        expanded.sort_unstable();
        assert_eq!(expanded, source, "winding and duplicate multiplicity must survive");
    }

    #[test]
    fn grouped_accessory_counts_match_emitted_triangles_and_vertex_offsets() {
        let make_part = |name: &str, id: &str, hardware: bool, z: f32| reachin_geometry::AccessoryPartMesh {
            item_id: id.into(),
            name: name.into(),
            is_hardware: hardware,
            material: reachin_core::accessory::AccessoryMaterial::default(),
            mesh: GeneratedMesh {
                name: name.into(),
                vertices: vec![
                    vertex([0., 0., z], [0., 0.], [0., 0., 1.]),
                    vertex([1., 0., z], [1., 0.], [0., 0., 1.]),
                    vertex([1., 1., z + 0.1], [1., 1.], [0., 0., 1.]),
                    vertex([0., 1., z], [0., 1.], [0., 0., 1.]),
                ],
                quads: vec![[0, 1, 2, 3]],
                indices: vec![0, 1, 2, 0, 2, 3],
                squish_morph_deltas: vec![],
            },
        };
        let parts = [make_part("Primary strap", "part-a", false, 0.), make_part("Metal clasp", "part-b", true, 1.)];
        let obj = build_accessories_obj(&parts);
        assert_eq!(obj.text, build_accessories_obj(&parts).text);
        let parsed = parse_obj(&obj.text);
        let vertices: Vec<_> = parts.iter().flat_map(|p| p.mesh.vertices.iter().copied()).collect();
        assert_vertex_streams(&parsed, &vertices);
        assert_eq!(parsed.groups, [("Primary_strap".to_owned(), 0usize), ("Metal_clasp".to_owned(), 2usize)]);
        assert_eq!(parsed.materials, [("MI_Primary_strap".to_owned(), 0usize), ("MI_Metal_clasp".to_owned(), 2usize)]);
        assert_eq!((obj.quads, obj.triangles), (0, 4));
        assert_eq!(parsed.faces, [
            vec![[0; 3], [1; 3], [2; 3]], vec![[0; 3], [2; 3], [3; 3]],
            vec![[4; 3], [5; 3], [6; 3]], vec![[4; 3], [6; 3], [7; 3]],
        ]);
    }

}
