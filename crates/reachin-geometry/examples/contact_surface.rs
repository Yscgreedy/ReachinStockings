//! Apply the contact solver to the fixed #139 mid-calf cohort on fresh #119B snapshots.
use glam::Vec3;
use reachin_geometry::{GarmentVertex, GeneratedMesh, render_subdivision::LinearSubdivisionPlan};
use std::{fs, path::Path};

fn read(path: &Path) -> GeneratedMesh {
    let mut vertices: Vec<GarmentVertex> = vec![];
    let mut indices = vec![];
    for line in fs::read_to_string(path).unwrap().lines() {
        let mut cols = line.split_whitespace();
        match cols.next() {
            Some("v") => vertices.push(GarmentVertex {
                position: std::array::from_fn(|_| cols.next().unwrap().parse().unwrap()),
                weights: [1., 0., 0., 0.],
                ..bytemuck::Zeroable::zeroed()
            }),
            Some("f") => {
                let face: [u32; 3] =
                    std::array::from_fn(|_| cols.next().unwrap().parse::<u32>().unwrap() - 1);
                let [a, b, c] = face.map(|i| Vec3::from(vertices[i as usize].position));
                let n = (b - a).cross(c - a);
                for i in face {
                    let v = &mut vertices[i as usize];
                    v.normal = (Vec3::from(v.normal) + n).to_array();
                }
                indices.extend(face);
            }
            _ => panic!("expected #119B triangle OBJ"),
        }
        assert!(cols.next().is_none());
    }
    for v in &mut vertices {
        v.normal = Vec3::from(v.normal).normalize_or(Vec3::Y).to_array();
    }
    GeneratedMesh {
        name: String::new(),
        vertices,
        indices,
        quads: vec![],
        squish_morph_deltas: vec![],
    }
}
fn main() {
    let root = std::env::args().nth(1).expect("path to #119B fixtures");
    for (name, faces) in [
        ("standard", [910, 856, 697, 3050, 2996, 2835]),
        ("generic", [3711, 3613, 3338, 657, 847, 1175]),
        ("athletic", [2749, 2535, 2281, 2708, 2466, 2220]),
    ] {
        let dir = Path::new(&root).join(name);
        let body = read(&dir.join("body.obj"));
        let src = read(&dir.join("stocking-lod0.obj"));
        let fitted: Vec<_> = (0..src.tri_count()).map(|i| faces.contains(&i)).collect();
        let plan =
            LinearSubdivisionPlan::new(&src.indices, src.vertex_count(), 2, Default::default())
                .unwrap();
        let linear = plan.apply_pair(&src, None).unwrap().0;
        let solved = plan.reconstruct_contact(&src, &body, &fitted).unwrap();
        eprintln!("{name} {:?}", solved.report);
        for (f, r) in solved
            .mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip(plan.reference_triangles())
        {
            if fitted[r.source_triangle as usize] {
                for (&i, [a, b, c]) in f.iter().zip(r.corners) {
                    let [x, y, z] = solved.mesh.vertices[i as usize].position;
                    let [u, v, w] = linear.vertices[i as usize].position;
                    println!(
                        "{name} {} {a} {b} {c} {u} {v} {w} {x} {y} {z}",
                        r.source_triangle
                    );
                }
            }
        }
    }
}
