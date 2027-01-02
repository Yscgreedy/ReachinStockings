//! B6 mixed OBJ roundtrip and B7 MikkTSpace verification on real generated
//! shaft/cuff control meshes (#422).

use glam::Vec3;
use reachin_core::{BuiltinMannequin, CutType, Recipe};
use reachin_geometry::{
    GarmentVertex,
    quad_control::{
        ControlMeshConfig, build_control_mesh, demote_anomalous_quads, extract,
    },
};

use super::{build_obj, build_refined_obj};

#[derive(Debug, Default)]
struct ParsedObj {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
    faces: Vec<Vec<[usize; 3]>>,
}

fn parse_vec<'a, const N: usize>(fields: impl Iterator<Item = &'a str>) -> [f32; N] {
    let vals: Vec<f32> = fields.map(|s| s.parse::<f32>().unwrap()).collect();
    let arr: [f32; N] = vals.try_into().unwrap();
    assert!(arr.iter().all(|x| x.is_finite()));
    arr
}

fn parse_obj(text: &str) -> ParsedObj {
    let mut out = ParsedObj::default();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => out.positions.push(parse_vec(fields)),
            Some("vt") => out.uvs.push(parse_vec(fields)),
            Some("vn") => {
                let n: [f32; 3] = parse_vec(fields);
                assert!(Vec3::from_array(n).length() > 0.5);
                out.normals.push(n);
            }
            Some("f") => {
                let face: Vec<[usize; 3]> = fields
                    .map(|tok| {
                        let ids: Vec<usize> = tok
                            .split('/')
                            .map(|id| id.parse::<usize>().unwrap().checked_sub(1).unwrap())
                            .collect();
                        let ids: [usize; 3] = ids.try_into().unwrap();
                        assert!(ids[0] < out.positions.len());
                        assert!(ids[1] < out.uvs.len());
                        assert!(ids[2] < out.normals.len());
                        ids
                    })
                    .collect();
                assert!(matches!(face.len(), 3 | 4));
                out.faces.push(face);
            }
            Some("#" | "o") | None => {}
            other => panic!("unexpected OBJ directive: {other:?}"),
        }
    }
    out
}

fn assert_stream_accuracy(parsed: &ParsedObj, vertices: &[GarmentVertex], exact: bool) {
    assert_eq!(parsed.positions.len(), vertices.len());
    assert_eq!(parsed.uvs.len(), vertices.len());
    assert_eq!(parsed.normals.len(), vertices.len());
    for (i, v) in vertices.iter().enumerate() {
        if exact {
            assert_eq!(parsed.positions[i], v.position, "position mismatch at {i}");
            assert_eq!(parsed.uvs[i], v.uv, "uv mismatch at {i}");
            assert_eq!(parsed.normals[i], v.normal, "normal mismatch at {i}");
        } else {
            for (actual, source) in parsed.positions[i]
                .into_iter()
                .zip(v.position)
                .chain(parsed.uvs[i].into_iter().zip(v.uv))
                .chain(parsed.normals[i].into_iter().zip(v.normal))
            {
                assert!((actual - source).abs() <= 6e-7, "vertex {i}: {actual} != {source}");
            }
        }
    }
}

fn cyclic_tri(tri: [u32; 3]) -> [u32; 3] {
    [tri[0], tri[1], tri[2]]
        .min([tri[1], tri[2], tri[0]])
        .min([tri[2], tri[0], tri[1]])
}

fn reconstruct_and_verify(
    text: &str,
    built: &reachin_geometry::quad_control::BuiltControlMesh,
    exact: bool,
) {
    let source_vertices = &built.mesh.vertices;
    let expected_quads = &built.mesh.quads;
    let expected_remaining_tris = built.control.remaining_triangles.len();
    let expected_tri_count = built.mesh.tri_count();
    let parsed = parse_obj(text);
    assert_stream_accuracy(&parsed, source_vertices, exact);

    let quad_faces: Vec<&Vec<[usize; 3]>> = parsed.faces.iter().filter(|f| f.len() == 4).collect();
    let tri_faces: Vec<&Vec<[usize; 3]>> = parsed.faces.iter().filter(|f| f.len() == 3).collect();
    assert_eq!(quad_faces.len(), expected_quads.len());
    assert_eq!(tri_faces.len(), expected_remaining_tris);
    assert_eq!(2 * quad_faces.len() + tri_faces.len(), expected_tri_count);

    for (face, &expected) in quad_faces.iter().zip(expected_quads) {
        let ids: Vec<u32> = face.iter().map(|c| c[0] as u32).collect();
        assert!(face.iter().all(|c| c[0] == c[1] && c[1] == c[2]));
        assert_eq!(ids.as_slice(), &expected, "quad corner order drifted in OBJ");

        let p = ids
            .iter()
            .map(|&id| Vec3::from_array(parsed.positions[id as usize]))
            .collect::<Vec<_>>();
        let n_avg = ids
            .iter()
            .fold(Vec3::ZERO, |acc, &id| {
                acc + Vec3::from_array(parsed.normals[id as usize])
            })
            .normalize();
        let qn = (p[2] - p[0]).cross(p[3] - p[1]);
        assert!(qn.dot(n_avg) > 0.0, "quad winding disagrees with parsed vertex normal");
    }

    for face in &tri_faces {
        assert!(face.iter().all(|c| c[0] == c[1] && c[1] == c[2]));
        let p = face
            .iter()
            .map(|c| Vec3::from_array(parsed.positions[c[0]]))
            .collect::<Vec<_>>();
        let n_avg = face
            .iter()
            .fold(Vec3::ZERO, |acc, c| {
                acc + Vec3::from_array(parsed.normals[c[2]])
            })
            .normalize();
        let fn_raw = (p[1] - p[0]).cross(p[2] - p[0]);
        assert!(
            fn_raw.dot(n_avg) > 0.0,
            "triangle winding disagrees with parsed vertex normal"
        );
    }

    let source_tris = built.mesh.indices.as_chunks::<3>().0;
    let tri_domain_map: std::collections::HashMap<[u32; 3], _> = built
        .control
        .remaining_triangles
        .iter()
        .map(|&ti| (cyclic_tri(source_tris[ti]), built.face_domains[ti]))
        .collect();

    // Reconstruct a GeneratedMesh from parsed OBJ polygons and re-run B1 extract.
    let mut recon_verts = Vec::with_capacity(source_vertices.len());
    for i in 0..source_vertices.len() {
        recon_verts.push(GarmentVertex {
            position: parsed.positions[i],
            uv: parsed.uvs[i],
            normal: parsed.normals[i],
            ..source_vertices[i]
        });
    }
    let mut recon_quads = Vec::with_capacity(quad_faces.len());
    let mut recon_indices = Vec::with_capacity(expected_tri_count * 3);
    let mut recon_domains = Vec::with_capacity(expected_tri_count);
    for (qi, face) in quad_faces.iter().enumerate() {
        let [a, b, c, d] = [
            face[0][0] as u32,
            face[1][0] as u32,
            face[2][0] as u32,
            face[3][0] as u32,
        ];
        recon_quads.push([a, b, c, d]);
        recon_indices.extend_from_slice(&[a, b, c, a, c, d]);
        let domain = built.control.quads[qi].domain;
        recon_domains.extend([domain, domain]);
    }
    for face in &tri_faces {
        let tri = [face[0][0] as u32, face[1][0] as u32, face[2][0] as u32];
        recon_indices.extend_from_slice(&tri);
        let domain = *tri_domain_map
            .get(&cyclic_tri(tri))
            .expect("parsed triangle must match original remaining triangle");
        recon_domains.push(domain);
    }
    let recon_mesh = reachin_geometry::GeneratedMesh {
        name: "Roundtrip".into(),
        vertices: recon_verts,
        quads: recon_quads,
        indices: recon_indices,
        squish_morph_deltas: Vec::new(),
    };
    let extracted = extract(&recon_mesh, &recon_domains).unwrap();
    assert!(
        extracted.rejected.is_empty(),
        "B1 re-extraction rejected OBJ quads: {:?}",
        extracted.rejected
    );
    assert_eq!(extracted.quads.len(), expected_quads.len());
    assert_eq!(extracted.remaining_triangles.len(), expected_remaining_tris);
    for (eq, orig_q) in extracted.quads.iter().zip(&built.control.quads) {
        assert_eq!(eq.corners, orig_q.corners);
        assert_eq!(eq.domain, orig_q.domain);
    }
}

#[test]
fn generated_mixed_control_mesh_legacy_and_refined_obj_roundtrip() {
    let recipe = Recipe::default();
    let cfg = ControlMeshConfig {
        lower_segments: 16,
        shaft_segments: 24,
        cuff_segments: 36,
        ..ControlMeshConfig::default()
    };
    let built = build_control_mesh(&recipe, &cfg).unwrap();
    assert!(built.report.transition_triangles > 0);

    let legacy = build_obj(&built.mesh);
    assert_eq!(legacy.text, build_obj(&built.mesh).text);
    assert_eq!(legacy.quads, built.control.quads.len());
    assert_eq!(legacy.triangles, built.control.remaining_triangles.len());
    assert_eq!(2 * legacy.quads + legacy.triangles, built.mesh.tri_count());

    let refined = build_refined_obj(&built.mesh);
    assert_eq!(refined.text, build_refined_obj(&built.mesh).text);
    assert_eq!(refined.quads, built.control.quads.len());
    assert_eq!(refined.triangles, built.control.remaining_triangles.len());

    reconstruct_and_verify(&legacy.text, &built, false);
    reconstruct_and_verify(&refined.text, &built, true);

    // Check seam separation in parsed OBJ streams.
    let parsed_refined = parse_obj(&refined.text);
    for pair in &built.seam_pairs {
        let lo = pair.lower_u_vertex as usize;
        let hi = pair.upper_u_vertex as usize;
        assert_ne!(lo, hi);
        assert_eq!(parsed_refined.positions[lo], parsed_refined.positions[hi]);
        assert_eq!(parsed_refined.normals[lo], parsed_refined.normals[hi]);
        assert_eq!(parsed_refined.uvs[lo][0], 0.0);
        assert_eq!(parsed_refined.uvs[hi][0], 1.0);
    }
}

#[test]
fn generated_mixed_control_mesh_all_mannequins_cuts_and_mikktspace() {
    for mannequin in [
        BuiltinMannequin::Cc0FemaleStandard,
        BuiltinMannequin::Cc0FemaleAthletic,
        BuiltinMannequin::Cc0FemaleGeneric,
    ] {
        for (cut, open_toe) in [
            (CutType::ThighHigh, false),
            (CutType::KneeHigh, false),
            (CutType::Ankle, false),
            (CutType::Pantyhose, false),
            (CutType::ThighHigh, true),
        ] {
            let mut recipe = Recipe::default();
            recipe.pose.mannequin = mannequin;
            recipe.silhouette.cut_type = cut;
            recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
            recipe.silhouette.open_toe = open_toe;
            if open_toe {
                recipe.silhouette.s_start = 0.065;
            }
            let built = build_control_mesh(&recipe, &ControlMeshConfig::default())
                .unwrap_or_else(|e| panic!("{mannequin:?} {cut:?} open={open_toe}: {e}"));

            let legacy = build_obj(&built.mesh);
            let refined = build_refined_obj(&built.mesh);
            assert_eq!(legacy.quads, built.control.quads.len());
            assert_eq!(legacy.triangles, built.control.remaining_triangles.len());
            assert_eq!(refined.quads, built.control.quads.len());
            assert_eq!(refined.triangles, built.control.remaining_triangles.len());
            assert_eq!(2 * legacy.quads + legacy.triangles, built.mesh.tri_count());

            let tangents = crate::tangent_domains::corner_tangents(&built.mesh)
                .unwrap_or_else(|e| panic!("{mannequin:?} {cut:?} open={open_toe} mikktspace: {e}"));
            assert_eq!(tangents.len(), built.mesh.indices.len());
            for (fi, tri) in built.mesh.indices.as_chunks::<3>().0.iter().enumerate() {
                let ts = &tangents[fi * 3..fi * 3 + 3];
                assert_eq!(ts[0][3], ts[1][3]);
                assert_eq!(ts[0][3], ts[2][3]);
                for (ci, t) in ts.iter().enumerate() {
                    let n = Vec3::from_array(built.mesh.vertices[tri[ci] as usize].normal);
                    let dir = Vec3::new(t[0], t[1], t[2]);
                    assert!((dir.length() - 1.0).abs() <= 1e-3);
                    assert!(n.dot(dir).abs() <= 1e-3);
                    assert!(matches!(t[3], -1.0 | 1.0));
                }
            }
        }
    }
}

#[test]
fn demoted_fallback_cells_stay_triangles_in_obj_roundtrip() {
    let recipe = Recipe::default();
    let cfg = ControlMeshConfig {
        sides: [true, false],
        ..ControlMeshConfig::default()
    };
    let built = build_control_mesh(&recipe, &cfg).unwrap();
    let target = built.control.quads[built.control.quads.len() / 2];

    // 1. Single-cell DomainMismatch demotion.
    let mut domains_bad = built.face_domains.clone();
    domains_bad[target.source_triangles[1]].chart = 999;
    let (demoted_dom, cert_dom, fb_dom) =
        demote_anomalous_quads(&built.mesh, &domains_bad, &cfg.quality).unwrap();
    assert_eq!(fb_dom.len(), 1);
    assert_eq!(cert_dom.quads.len(), built.control.quads.len() - 1);
    assert_eq!(
        cert_dom.remaining_triangles.len(),
        built.control.remaining_triangles.len() + 2
    );
    let legacy_dom = build_obj(&demoted_dom);
    let refined_dom = build_refined_obj(&demoted_dom);
    assert_eq!(legacy_dom.quads, cert_dom.quads.len());
    assert_eq!(legacy_dom.triangles, cert_dom.remaining_triangles.len());
    assert_eq!(refined_dom.quads, cert_dom.quads.len());
    assert_eq!(refined_dom.triangles, cert_dom.remaining_triangles.len());
    assert_eq!(2 * legacy_dom.quads + legacy_dom.triangles, demoted_dom.tri_count());

    // 2. Geometric warp demotion (may also affect neighboring quads sharing the displaced vertex).
    let mut mutated = built.mesh.clone();
    let n = Vec3::from_array(mutated.vertices[target.corners[2] as usize].normal);
    let p = Vec3::from_array(mutated.vertices[target.corners[2] as usize].position) + n * 0.25;
    mutated.vertices[target.corners[2] as usize].position = p.to_array();

    let (demoted, cert, fallbacks) =
        demote_anomalous_quads(&mutated, &built.face_domains, &cfg.quality).unwrap();
    assert!(!fallbacks.is_empty());
    assert_eq!(cert.quads.len(), built.control.quads.len() - fallbacks.len());
    assert_eq!(
        cert.remaining_triangles.len(),
        built.control.remaining_triangles.len() + 2 * fallbacks.len()
    );

    let legacy = build_obj(&demoted);
    let refined = build_refined_obj(&demoted);
    assert_eq!(legacy.quads, cert.quads.len());
    assert_eq!(legacy.triangles, cert.remaining_triangles.len());
    assert_eq!(refined.quads, cert.quads.len());
    assert_eq!(refined.triangles, cert.remaining_triangles.len());
    assert_eq!(2 * legacy.quads + legacy.triangles, demoted.tri_count());
}
