//! End-to-end #111 integration checks across static asset generation,
//! LOD0/1/2, 4x/16x subdivision, endpoint parity, posed tangents, and
//! degenerate-UV controls.

use glam::Vec3;
use reachin_body::{BodySource, evaluate_pose};
use reachin_core::{CutType, PoseParams, PosePreset, Recipe, render_budget::RenderTriangleBudget};
use reachin_export::{
    StaticBody,
    attribute_audit::{audit_orthogonal_tangents, audit_paired_endpoint_tangents},
    generate_static_assets,
};
use reachin_geometry::{
    GarmentVertex, GeneratedMesh,
    attribute_consistency::{
        audit_endpoint_parity, audit_posed_mesh, audit_skin_weights,
    },
    render_subdivision::{LinearSubdivisionPlan, SubdivisionError, SubdivisionLimits},
};

fn skin_mesh(rest: &GeneratedMesh, skeleton: &reachin_body::Skeleton, preset: PosePreset) -> GeneratedMesh {
    let pose = PoseParams {
        preset,
        ..Default::default()
    };
    let pal = evaluate_pose(skeleton, &pose, 0.0);
    let mats: [glam::Mat4; 16] = std::array::from_fn(|i| glam::Mat4::from_cols_array_2d(&pal.matrices[i]));
    let mut out = rest.clone();
    for v in &mut out.vertices {
        let p = Vec3::from_array(v.position);
        let mut acc = Vec3::ZERO;
        let mut wsum = 0.0_f32;
        for (&j, &w) in v.joints.iter().zip(&v.weights) {
            if w > 0.0 {
                acc += mats[(j as usize).min(15)].transform_point3(p) * w;
                wsum += w;
            }
        }
        v.position = if wsum > 1e-6 { (acc / wsum).to_array() } else { p.to_array() };
    }
    let mut normals = vec![Vec3::ZERO; out.vertices.len()];
    for tri in out.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| Vec3::from_array(out.vertices[i as usize].position));
        let n = (b - a).cross(c - a);
        for &i in tri {
            normals[i as usize] += n;
        }
    }
    for (v, n) in out.vertices.iter_mut().zip(normals) {
        v.normal = n.normalize_or(Vec3::Y).to_array();
    }
    out
}

#[test]
fn static_exports_preserve_attributes_tangents_and_reproducibility() {
    let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
    let skeleton = body.skeleton();

    for (cut, open_toe) in [
        (CutType::Pantyhose, false),
        (CutType::ThighHigh, false),
        (CutType::ThighHigh, true),
        (CutType::KneeHigh, false),
    ] {
        let mut recipe = Recipe::default();
        recipe.silhouette.cut_type = cut;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
        recipe.silhouette.open_toe = open_toe;
        recipe.silhouette.thigh_squish = 0.5;
        recipe.export.export_body_squish_morph = true;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;

        let base = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
        let repeat = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
        assert_eq!(base.lods.len(), repeat.lods.len());
        for (a, b) in base.lods.iter().zip(&repeat.lods) {
            assert_eq!(a.mesh().indices, b.mesh().indices);
            assert_eq!(
                bytemuck::cast_slice::<GarmentVertex, u8>(&a.mesh().vertices),
                bytemuck::cast_slice::<GarmentVertex, u8>(&b.mesh().vertices),
            );
            assert!(audit_skin_weights(a.mesh()).is_valid());
        }

        // Check endpoint parity across squish basis vs released for LOD0/1/2.
        let mut release_recipe = recipe.clone();
        release_recipe.silhouette.thigh_squish = 0.0;
        let released = generate_static_assets(&release_recipe, StaticBody::Bundled).unwrap();
        for (a, b) in [
            (&base.assets.lod0, &released.assets.lod0),
            (&base.assets.lod1, &released.assets.lod1),
            (&base.assets.lod2, &released.assets.lod2),
        ] {
            let parity = audit_endpoint_parity(a, b);
            assert!(parity.is_valid(), "{cut:?} {open_toe}: {parity:?}");
            let tang = audit_paired_endpoint_tangents(a, b).unwrap();
            assert!(tang.is_valid_complete(), "{cut:?} {open_toe}: {tang:?}");
        }

        // Verify posed tangents and seams on LOD0/1/2.
        for preset in [PosePreset::APose, PosePreset::Squat, PosePreset::SeatedCrossed, PosePreset::HighHeel] {
            let pose = PoseParams {
                preset,
                ..Default::default()
            };
            for raw in [&base.assets.lod0, &base.assets.lod1, &base.assets.lod2] {
                let pa = audit_posed_mesh(raw, skeleton, &pose).unwrap();
                assert!(pa.is_valid(1e-3), "{cut:?} {open_toe} {preset:?}: {pa:?}");
                let posed = skin_mesh(raw, skeleton, preset);
                let tang = audit_orthogonal_tangents(&posed).unwrap();
                assert!(tang.is_valid_complete(), "{cut:?} {open_toe} {preset:?}: {tang:?}");
            }
        }
    }
}

#[test]
fn render_budget_4x_and_16x_preserve_tangents_and_skin_weights() {
    let mut recipe = Recipe::default();
    recipe.silhouette.cut_type = CutType::ThighHigh;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::ThighHigh);
    recipe.silhouette.thigh_squish = 0.4;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;

    for budget in [
        RenderTriangleBudget::Original {},
        RenderTriangleBudget::Fourfold {},
        RenderTriangleBudget::Sixteenfold {},
    ] {
        recipe.export.render_triangle_budget = Some(budget);
        let assets = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
        let lod0 = assets.lods[0].mesh();
        assert!(audit_skin_weights(lod0).is_valid());
        let tang = audit_orthogonal_tangents(lod0).unwrap();
        assert!(tang.is_valid_complete(), "{budget:?}: {tang:?}");
    }
}

#[test]
fn degenerate_uv_omits_tangents_cleanly_and_subdivision_rejects_new_uv_collapse() {
    let v = |position: [f32; 3], uv: [f32; 2]| GarmentVertex {
        position,
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
        stretch: 1.0,
        s_param: uv[1],
        joints: [0, 0, 0, 0],
        weights: [1.0, 0.0, 0.0, 0.0],
    };
    let mesh = GeneratedMesh {
        name: "mixed_uv".into(),
        vertices: vec![
            v([0.0, 0.0, 0.0], [0.0, 0.0]),
            v([1.0, 0.0, 0.0], [1.0, 0.0]),
            v([0.0, 1.0, 0.0], [0.0, 1.0]),
            // Geometrically valid triangle with exact-zero UV area.
            v([2.0, 0.0, 0.0], [0.5, 0.5]),
            v([3.0, 0.0, 0.0], [0.5, 0.5]),
            v([2.0, 1.0, 0.0], [0.5, 0.5]),
        ],
        quads: Vec::new(),
        indices: vec![0, 1, 2, 3, 4, 5],
        squish_morph_deltas: Vec::new(),
    };
    let audit = audit_orthogonal_tangents(&mesh).unwrap();
    assert!(!audit.has_complete_tangents);
    assert_eq!(audit.degenerate_uv_triangles, 1);
    assert!(audit.missing_corners > 0);

    // Near-collinear UV that collapses under midpoint subdivision must be rejected.
    let sliver = GeneratedMesh {
        name: "uv_sliver".into(),
        vertices: vec![
            v([0.0, 0.0, 0.0], [1.0, 0.0]),
            v([1.0, 0.0, 0.0], [1.0 + f32::EPSILON, 0.0]),
            v([0.0, 1.0, 0.0], [1.0, 1.0]),
        ],
        quads: Vec::new(),
        indices: vec![0, 1, 2],
        squish_morph_deltas: Vec::new(),
    };
    let plan = LinearSubdivisionPlan::new(&sliver.indices, 3, 1, SubdivisionLimits::default()).unwrap();
    assert_eq!(plan.apply_pair(&sliver, None).unwrap_err(), SubdivisionError::CollapsedUv { triangle: 0 });
}
