//! Regression for the shared static-asset entry point used by UE (#97).
use glam::{DVec3, Vec3};
use reachin_core::{
    BodyInputOrientation, BodyInputUnits, ExportFitBasis, ExternalBodyInput, Recipe,
};
use reachin_export::{StaticAssets, StaticBody, generate_static_assets};

const MIST: &str = include_str!("../../../validation/asset-v1/mist-tangent97.rsk.json");
const MIST_BODY: &str =
    include_str!("../../reachin-body/assets/mannequins/cc0_female_generic_lower.obj");
const CHARCOAL: &str = include_str!("../../../validation/asset-v1/charcoal-tangent97.rsk.json");
const CHARCOAL_BODY: &str =
    include_str!("../../reachin-body/assets/mannequins/cc0_female_lower.obj");

fn selected_body(obj: &str, alternate_diagonal: &[usize]) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut points = Vec::new();
    let mut indices = Vec::new();
    let mut face = 0;
    for line in obj.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => {
                let mut read = || fields.next().unwrap().parse::<f64>().unwrap();
                points.push(DVec3::new(read(), read(), read()));
            }
            Some("f") => {
                let vertices = fields
                    .map(|v| v.split('/').next().unwrap().parse::<u32>().unwrap() - 1)
                    .collect::<Vec<_>>();
                match vertices.as_slice() {
                    [a, b, c] => indices.extend([*a, *b, *c]),
                    [a, b, c, d] if alternate_diagonal.contains(&face) => {
                        indices.extend([*a, *b, *d, *b, *c, *d]);
                    }
                    [a, b, c, d] => indices.extend([*a, *b, *c, *a, *c, *d]),
                    _ => panic!("fixture asset topology changed"),
                }
                face += 1;
            }
            _ => {}
        }
    }
    let (min, max) = points.iter().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(min, max), &p| (min.min(p), max.max(p)),
    );
    let center_x = (min.x + max.x) * 0.5;
    let positions = points
        .into_iter()
        .map(|p| {
            let centered = DVec3::new(p.x - center_x, p.y - min.y, p.z);
            // Neutral Blender mesh has f32 metre positions. The fixture goes through
            // UE5.9's f32 centimetre source mesh and double-precision cm->m conversion.
            centered.to_array().map(|v| {
                let meters = (v as f32) as f64;
                let centimeters = (meters * 100.0) as f32;
                (f64::from(centimeters) * 0.01) as f32
            })
        })
        .collect();
    (positions, indices)
}

fn selected_recipe(json: &str) -> Recipe {
    let mut recipe = Recipe::from_json(json).unwrap();
    recipe.body_mesh_required = true;
    recipe.body_mesh_path = None;
    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: BodyInputUnits::M,
    });
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    assert!(recipe.export.export_lods);
    recipe
}

fn body_crc32(positions: &[[f32; 3]], indices: &[u32]) -> u32 {
    let mut crc = crc32fast::Hasher::new();
    for v in positions.iter().flatten() {
        crc.update(&v.to_le_bytes());
    }
    for i in indices {
        crc.update(&i.to_le_bytes());
    }
    crc.finalize()
}

fn assert_lods(assets: &StaticAssets, expected_triangles: [usize; 3]) {
    assert_eq!(assets.lods.len(), 3);
    assert!(assets.tangent_warnings.is_empty());
    for (lod, expected_triangles) in assets.lods.iter().zip(expected_triangles) {
        assert!(lod.has_tangents());
        assert!(lod.topology.matches_style());
        let mesh = lod.mesh();
        assert_eq!(mesh.tri_count(), expected_triangles);
        for v in &mesh.vertices {
            let normal = Vec3::from_array(v.normal);
            let [x, y, z, w] = v.tangent;
            let tangent = Vec3::new(x, y, z);
            assert!(normal.is_normalized() && tangent.is_normalized());
            assert!(normal.dot(tangent).abs() <= 1e-3);
            assert!(matches!(w, -1.0 | 1.0));
        }
        for ids in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = ids.map(|i| &mesh.vertices[i as usize]);
            let bottom_left = |[u, v]: [f32; 2]| [f64::from(u), f64::from(1.0 - (1.0 - v))];
            let [[u0, v0], [u1, v1], [u2, v2]] = [a, b, c].map(|v| bottom_left(v.uv));
            let det = (u1 - u0) * (v2 - v0) - (u2 - u0) * (v1 - v0);
            assert!(det.is_finite() && det != 0.0);
            assert_eq!(a.tangent[3], b.tangent[3]);
            assert_eq!(a.tangent[3], c.tangent[3]);
        }
    }
}

#[test]
fn mist_selected_body_with_ue_position_round_trip_exports_all_lods() {
    let (positions, indices) = selected_body(
        MIST_BODY,
        &[293, 393, 574, 699, 1715, 1817, 3201, 3203, 3222, 3296],
    );
    assert_eq!((positions.len(), indices.len() / 3), (4094, 8184));
    assert_eq!(body_crc32(&positions, &indices), 0x4ba76cbc);
    let body = || StaticBody::Mesh {
        positions: &positions,
        indices: &indices,
    };
    let mut recipe = selected_recipe(MIST);
    let all = generate_static_assets(&recipe, body()).unwrap();
    assert_lods(&all, [7096, 4258, 3694]);

    recipe.export.export_lods = false;
    let lod0 = generate_static_assets(&recipe, body()).unwrap();
    assert_eq!(lod0.lods.len(), 1);
    let reference = lod0.lods[0].mesh();
    assert_eq!(all.lods[0].mesh().indices, reference.indices);
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&all.lods[0].mesh().vertices),
        bytemuck::cast_slice::<_, u8>(&reference.vertices),
    );
}

#[test]
fn charcoal_selected_body_control_exports_all_lods() {
    let (positions, indices) = selected_body(
        CHARCOAL_BODY,
        &[691, 869, 1007, 1036, 2680, 2860, 3000, 3029],
    );
    assert_eq!((positions.len(), indices.len() / 3), (3900, 7796));
    assert_eq!(body_crc32(&positions, &indices), 0x57406fcb);
    let assets = generate_static_assets(
        &selected_recipe(CHARCOAL),
        StaticBody::Mesh {
            positions: &positions,
            indices: &indices,
        },
    )
    .unwrap();
    assert_lods(&assets, [6390, 3834, 3356]);
}
