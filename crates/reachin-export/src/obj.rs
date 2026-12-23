use std::fmt::Write;

use reachin_geometry::GeneratedMesh;

/// Export a clean all-quad Wavefront OBJ suitable for SubD offline CG pipelines.
pub fn build_quad_obj(mesh: &GeneratedMesh) -> String {
    let mut out = String::with_capacity(mesh.vertices.len() * 64 + mesh.quads.len() * 32);
    let _ = writeln!(out, "# ReachinStockings All-Quad SubD-Ready OBJ");
    let _ = writeln!(out, "o {}", mesh.name);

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
    for q in &mesh.quads {
        let a = q[0] + 1;
        let b = q[1] + 1;
        let c = q[2] + 1;
        let d = q[3] + 1;
        let _ = writeln!(
            out,
            "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c} {d}/{d}/{d}"
        );
    }
    out
}
