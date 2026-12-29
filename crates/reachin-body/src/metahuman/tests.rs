use super::*;
use std::f32::consts::TAU;

/// Build a synthetic bilateral lower-body mesh (two tapered leg tubes meeting at pelvis).
fn synthetic_lower_body_obj() -> String {
    let mut obj = String::new();
    let rings = 12usize;
    let segs = 12usize;

    for side in [-1.0f32, 1.0f32] {
        for r in 0..=rings {
            let t = r as f32 / rings as f32;
            let y = t * 1.0;
            // Slim ankle around t=0.1, wide calf around t=0.33, wider thigh above t=0.65.
            let rad = 0.045 + 0.025 * (-((t - 0.33) / 0.12).powi(2)).exp() + 0.045 * t;
            let cx = side * (0.095 - 0.04 * (t - 0.78).max(0.0) / 0.22);
            for c in 0..segs {
                let th = c as f32 * TAU / segs as f32;
                let x = cx + th.sin() * rad;
                let z = th.cos() * rad + if t < 0.08 { 0.12 * (1.0 - t / 0.08) } else { 0.0 };
                obj.push_str(&format!("v {x:.5} {y:.5} {z:.5}\n"));
            }
        }
    }

    let verts_per_leg = (rings + 1) * segs;
    for leg in 0..2 {
        let base = leg * verts_per_leg + 1;
        for r in 0..rings {
            for c in 0..segs {
                let cn = (c + 1) % segs;
                let i0 = base + r * segs + c;
                let i1 = base + r * segs + cn;
                let i2 = base + (r + 1) * segs + cn;
                let i3 = base + (r + 1) * segs + c;
                obj.push_str(&format!("f {i0} {i1} {i2} {i3}\n"));
            }
        }
    }
    obj
}

/// Build a minimal valid GLB buffer containing a synthetic cylinder mesh.
fn synthetic_glb() -> Vec<u8> {
    let mut positions = Vec::<f32>::new();
    let mut indices = Vec::<u16>::new();
    let segs = 12usize;
    for &y in &[0.0f32, 0.5, 1.0] {
        for c in 0..segs {
            let th = c as f32 * TAU / segs as f32;
            positions.extend_from_slice(&[0.09 + th.sin() * 0.06, y, th.cos() * 0.06]);
        }
    }
    for r in 0..2usize {
        for c in 0..segs {
            let cn = (c + 1) % segs;
            let i0 = (r * segs + c) as u16;
            let i1 = (r * segs + cn) as u16;
            let i2 = ((r + 1) * segs + cn) as u16;
            let i3 = ((r + 1) * segs + c) as u16;
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
    }

    let mut bin = Vec::new();
    for f in &positions {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    let pos_len = bin.len();
    for idx in &indices {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let idx_len = bin.len() - pos_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let json_str = serde_json::json!({
        "asset": { "version": "2.0" },
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": pos_len },
            { "buffer": 0, "byteOffset": pos_len, "byteLength": idx_len }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": positions.len() / 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5123, "count": indices.len(), "type": "SCALAR" }
        ],
        "meshes": [{
            "primitives": [{
                "attributes": { "POSITION": 0 },
                "indices": 1
            }]
        }]
    })
    .to_string();

    let mut json_bytes = json_str.into_bytes();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}

fn asymmetric_closed_fixture() -> (Vec<Vec3>, Vec<u32>) {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let heights = [0.0, 0.05, 0.10, 0.26, 0.41, 0.57, 0.74, 0.89, 1.0];
    for (side, foot_length) in [(1.0, 0.235), (-1.0, 0.187)] {
        let base = positions.len() as u32;
        for (r, y) in heights.into_iter().enumerate() {
            let rx = if r <= 2 { 0.045 } else { 0.06 + y * 0.018 };
            let (rz, cz) = if r <= 1 {
                (foot_length / 2.0, foot_length / 2.0 - 0.048)
            } else if r == 2 {
                (0.045, 0.025)
            } else {
                (rx, 0.0)
            };
            for c in 0..12 {
                let t = c as f32 * TAU / 12.0;
                positions.push(Vec3::new(
                    0.13 + side * 0.135 + rx * t.sin(),
                    0.20 + y,
                    0.037 + cz + rz * t.cos(),
                ));
            }
        }
        let bottom = positions.len() as u32;
        positions.push(Vec3::new(
            0.13 + side * 0.135, 0.20, 0.037 + foot_length / 2.0 - 0.048,
        ));
        let top = positions.len() as u32;
        positions.push(Vec3::new(0.13 + side * 0.135, 1.20, 0.037));
        for r in 0..8 {
            for c in 0..12 {
                let a = base + r * 12 + c;
                let b = base + r * 12 + (c + 1) % 12;
                indices.extend([a, b, b + 12, a, b + 12, a + 12]);
            }
        }
        for c in 0..12 {
            let n = (c + 1) % 12;
            indices.extend([bottom, base + n, base + c]);
            indices.extend([top, base + 96 + c, base + 96 + n]);
        }
    }
    assert_eq!((positions.len(), indices.len() / 3), (220, 432));
    (positions, indices)
}

fn fixture_obj(positions: &[Vec3], indices: &[u32]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for p in positions {
        writeln!(text, "v {} {} {}", p.x, p.y, p.z).unwrap();
    }
    for &[a, b, c] in indices.as_chunks::<3>().0 {
        writeln!(text, "f {} {} {}", a + 1, b + 1, c + 1).unwrap();
    }
    text
}

fn static_fixture_glb(positions: &[Vec3], indices: &[u32]) -> Vec<u8> {
    static_fixture_glb_with_scene(positions, indices, |_| {})
}

fn static_fixture_glb_with_scene(
    positions: &[Vec3],
    indices: &[u32],
    configure: impl FnOnce(&mut Value),
) -> Vec<u8> {
    let mut bin = Vec::new();
    for p in positions {
        for v in p.to_array() {
            bin.extend(v.to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for i in indices {
        bin.extend(i.to_le_bytes());
    }
    let mut json = serde_json::json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": pos_len},
            {"buffer": 0, "byteOffset": pos_len, "byteLength": bin.len() - pos_len}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": positions.len(), "type": "VEC3"},
            {"bufferView": 1, "componentType": 5125, "count": indices.len(), "type": "SCALAR"}
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}]
    });
    configure(&mut json);
    let mut json = json.to_string().into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bytes = Vec::new();
    bytes.extend(0x4654_6c67u32.to_le_bytes());
    bytes.extend(2u32.to_le_bytes());
    bytes.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(0x4e4f_534au32.to_le_bytes());
    bytes.extend(json);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(0x004e_4942u32.to_le_bytes());
    bytes.extend(bin);
    bytes
}

#[test]
fn semantic_glb_uses_z_up_cm_accessor_not_scene_or_authored_origin() {
    use crate::semantic::{BodySemanticV1, Witness};
    use reachin_core::BodyInputUnits;
    let cases: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../validation/body-semantic-v1/cc0_witnesses.json"
    )).unwrap();
    let doc: BodySemanticV1 = serde_json::from_value(cases[0]["semantic"].clone()).unwrap();
    let mut input = doc.input().clone();
    input.frame.units = BodyInputUnits::Cm;
    input.frame.up = [0., 0., 1.];
    input.frame.forward = [0., -1., 0.];
    input.frame.origin = [12., 2., -18.];
    for marker in &mut input.markers {
        let Witness::Authored { source_position, .. } = &mut marker.witness else { panic!() };
        *source_position = input.frame.from_canonical_m(*source_position).unwrap();
    }
    let mesh = ImportedBodyMesh::from_obj(include_str!(
        "../../assets/mannequins/cc0_female_lower.obj"
    )).unwrap();
    let raw: Vec<_> = mesh.positions.iter().map(|p| {
        Vec3::new(100. * p.x + 12., -100. * p.z + 2., 100. * p.y - 18.)
    }).collect();
    let bytes = static_fixture_glb_with_scene(&raw, &mesh.indices, |json| {
        json["nodes"][0]["translation"] = serde_json::json!([3., 4., 5.]);
    });
    let body = ImportedBodyMesh::from_glb_with_input(&bytes, Some(ExternalBodyInput {
        orientation: BodyInputOrientation::ZUpNegativeY,
        units: BodyInputUnits::Cm,
    })).unwrap();
    let bound = SemanticBody::bind_file(body, BodySemanticV1::try_from(input).unwrap()).unwrap();
    for marker in &doc.input().markers {
        let [x, y, z] = doc.position_m(marker.id).unwrap();
        // Legacy normalisation centres X, grounds Y and preserves forward translation.
        let expected = glam::DVec3::new(x, y, z - 0.02);
        assert!(expected.distance(glam::DVec3::from_array(bound.position_m(marker.id))) <= 1e-5);
    }
}

#[test]
fn explicit_input_normalizes_all_axes_and_units_without_reflection() {
    use reachin_core::{BodyInputOrientation::*, BodyInputUnits::*};
    let (canonical, indices) = asymmetric_closed_fixture();
    let reference = ImportedBodyMesh::from_obj(&fixture_obj(&canonical, &indices)).unwrap();
    for orientation in [YUpPositiveZ, YUpNegativeZ, ZUpPositiveY, ZUpNegativeY] {
        for units in [M, Dm, Cm, Mm] {
            let raw: Vec<_> = canonical.iter().map(|p| {
                let p = match orientation {
                    YUpPositiveZ => *p,
                    YUpNegativeZ => Vec3::new(-p.x, p.y, -p.z),
                    ZUpPositiveY => Vec3::new(-p.x, p.z, p.y),
                    ZUpNegativeY => Vec3::new(p.x, -p.z, p.y),
                };
                p * match units { M => 1.0, Dm => 10.0, Cm => 100.0, Mm => 1000.0 }
            }).collect();
            let selection = Some(ExternalBodyInput { orientation, units });
            let obj = ImportedBodyMesh::from_obj_with_input(
                &fixture_obj(&raw, &indices), selection,
            ).unwrap();
            let glb = ImportedBodyMesh::from_glb_with_input(
                &static_fixture_glb(&raw, &indices), selection,
            ).unwrap();
            assert_eq!(obj.positions, glb.positions);
            assert_eq!(obj.triangle_normals, glb.triangle_normals);
            assert_eq!(obj.indices, indices);
            assert_eq!(glb.indices, indices);
            let lm = obj.landmarks();
            assert!(lm.heel_z < 0.0 && lm.toe_z > 0.17);
            assert!(lm.left_leg_x > 0.05 && lm.right_leg_x < -0.05);
            for (side, expected) in [(0, 0.235), (1, 0.187)] {
                let toe_ring = &obj.positions[side * 110..side * 110 + 12];
                let min = toe_ring.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
                let max = toe_ring.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max);
                assert!((max - min - expected).abs() < 2e-6);
                assert!(toe_ring.iter().all(|p| p.x * if side == 0 { 1.0 } else { -1.0 } > 0.0));
            }
            for (pos, want) in obj.positions.iter().zip(&reference.positions) {
                assert!(pos.abs_diff_eq(*want, 2e-6), "{orientation:?}/{units:?}: {pos:?} != {want:?}");
            }
            for (n, want) in obj.triangle_normals.iter().zip(&reference.triangle_normals) {
                assert!(n.abs_diff_eq(*want, 2e-5));
            }
            let joints = &obj.skeleton().joints;
            assert!(joints[bones::THIGH_L].world_position.x > 0.0);
            assert!(joints[bones::THIGH_R].world_position.x < 0.0);
            for (ball, foot) in [(bones::BALL_L, bones::FOOT_L), (bones::BALL_R, bones::FOOT_R)] {
                assert!(joints[ball].world_position.z > joints[foot].world_position.z);
            }
            for (j, baseline) in joints.iter().zip(&reference.skeleton().joints) {
                assert_eq!((j.name, j.parent), (baseline.name, baseline.parent));
                assert!(j.world_position.abs_diff_eq(baseline.world_position, 2e-6),
                    "{orientation:?}/{units:?}: rig {} {:?} != {:?}", j.name, j.world_position, baseline.world_position);
            }
            for body in [&obj, &glb] {
                let normal = body.source_alignment().unwrap().normalization;
                assert_eq!(normal.explicit_input, selection);
                let matrix = normal.canonical_from_positions();
                let inv = matrix.inverse();
                let scale = f64::from(units.meters_per_unit());
                assert!((matrix.determinant() / scale.powi(3) - 1.0).abs() < 1e-12);
                for (&src, &dst) in raw.iter().zip(&body.positions) {
                    assert!(matrix.transform_point3(src.as_dvec3()).abs_diff_eq(dst.as_dvec3(), 2e-6));
                    assert!((scale * (inv.transform_point3(dst.as_dvec3()) - src.as_dvec3())).length() < 2e-6);
                }
            }
            assert!(matches!(
                glb.source_alignment().unwrap().scene_placement,
                BodyScenePlacement::GlbScene { .. }
            ));
        }
    }
}

#[test]
fn explicit_glb_valid_scene_reuses_verified_placement_and_rejects_unsupported_instances() {
    use serde_json::json;
    let (positions, indices) = asymmetric_closed_fixture();
    let selection = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: reachin_core::BodyInputUnits::M,
    });
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let glb = static_fixture_glb_with_scene(&positions, &indices, |j| {
        j["nodes"] = json!([
            {"children": [1], "translation": [1.0, 2.0, 3.0],
             "rotation": [0.0, q, 0.0, q], "scale": [2.0, 2.0, 2.0]},
            {"mesh": 0, "translation": [0.2, -0.1, 0.3]}
        ]);
    });
    let body = ImportedBodyMesh::from_glb_with_input(&glb, selection).unwrap();
    let alignment = body.source_alignment().unwrap();
    let BodyScenePlacement::GlbScene { scene_from_positions, scene_index, mesh_node_index } =
        alignment.scene_placement else { panic!("valid static scene") };
    assert_eq!((scene_index, mesh_node_index), (0, 1));
    let canonical_from_positions = alignment.normalization.canonical_from_positions();
    let scene_from_canonical = scene_from_positions * canonical_from_positions.inverse();
    for (&p, &canonical) in positions.iter().zip(&body.positions) {
        let p = p.as_dvec3();
        let scene = glam::DVec3::new(
            1.0 + 2.0 * (p.z + 0.3),
            2.0 + 2.0 * (p.y - 0.1),
            3.0 - 2.0 * (p.x + 0.2),
        );
        assert!(scene_from_positions.transform_point3(p).abs_diff_eq(scene, 1e-12));
        assert!(scene_from_canonical.transform_point3(canonical.as_dvec3()).abs_diff_eq(scene, 2e-6));
        assert!(scene_from_canonical.inverse().transform_point3(scene).abs_diff_eq(canonical.as_dvec3(), 2e-6));
    }

    type Case = (&'static str, fn(&mut Value));
    let negatives: [Case; 3] = [
        ("unsupported_node_transform", |j| j["nodes"][0]["scale"] = json!([1.0, 2.0, 1.0])),
        ("multiple_mesh_instances", |j| {
            j["nodes"] = json!([{"mesh": 0}, {"mesh": 0}]);
            j["scenes"][0]["nodes"] = json!([0, 1]);
        }),
        ("gpu_instances_not_evaluated", |j| {
            j["nodes"][0]["extensions"]["EXT_mesh_gpu_instancing"] =
                json!({"attributes": {"TRANSLATION": 0}});
        }),
    ];
    for (reason, mutate) in negatives {
        let glb = static_fixture_glb_with_scene(&positions, &indices, mutate);
        let legacy = ImportedBodyMesh::from_glb(&glb).unwrap();
        assert_eq!(legacy.vertex_count(), 220);
        assert!(matches!(legacy.source_alignment().unwrap().scene_placement,
            BodyScenePlacement::Unavailable { reason: actual } if actual == reason));
        let err = ImportedBodyMesh::from_glb_with_input(&glb, selection).unwrap_err();
        assert!(err.contains(reason), "{err}");
    }
}

#[test]
fn explicit_glb_rejects_unverified_placement_but_legacy_still_reads_it() {
    let bytes = synthetic_glb();
    assert!(ImportedBodyMesh::from_glb(&bytes).is_ok());
    let error = ImportedBodyMesh::from_glb_with_input(
        &bytes,
        Some(ExternalBodyInput {
            orientation: BodyInputOrientation::YUpPositiveZ,
            units: reachin_core::BodyInputUnits::M,
        }),
    ).unwrap_err();
    assert!(error.contains("verified single static GLB instance"));
    assert!(error.contains("unverified_embedded_bin"));
}

#[test]
fn obj_import_calibrates_landmarks_and_samples_leg() {
    let obj = synthetic_lower_body_obj();
    let body = ImportedBodyMesh::from_obj(&obj).expect("parse synthetic OBJ");
    let lm = body.landmarks();

    assert!(lm.sole_y.abs() < 1e-3);
    assert!((lm.waist_y - 1.0).abs() < 1e-3);
    assert!(lm.ankle_y < lm.calf_apex_y);
    assert!(lm.calf_apex_y < lm.knee_y);
    assert!(lm.knee_y < lm.crotch_y);
    assert!(lm.left_leg_x > 0.05);
    assert!(lm.right_leg_x < -0.05);
    assert_eq!(body.skeleton().joint_count(), 14);

    for s in [0.1, 0.35, 0.55, 0.8] {
        let sample = body.sample_leg(LegSide::Left, s, 0.2, Some(0.78), 0.3);
        assert!(sample.position.is_finite());
        assert!(sample.normal.is_finite());
        let wsum: f32 = sample.weights.iter().sum();
        assert!((wsum - 1.0).abs() < 1e-4);
    }
}

#[test]
fn glb_import_parses_positions_and_u16_indices() {
    let glb = synthetic_glb();
    let body = ImportedBodyMesh::from_glb(&glb).expect("parse synthetic GLB");
    assert_eq!(body.vertex_count(), 36);
    assert_eq!(body.triangle_count(), 48);
    let sample = body.sample_leg(LegSide::Left, 0.5, 0.0, None, 0.0);
    assert!(sample.position.is_finite());
    assert!(sample.position.x > 0.02);
}

#[test]
fn normalizes_cm_scale_and_z_up_orientation() {
    // Synthetic leg cylinder in centimeters, Z-up (height ~100 cm).
    let mut obj = String::new();
    let segs = 10usize;
    for &z in &[10.0f32, 60.0, 110.0] {
        for c in 0..segs {
            let th = c as f32 * TAU / segs as f32;
            let x = 20.0 + th.sin() * 6.0;
            let y = th.cos() * 6.0;
            obj.push_str(&format!("v {x:.3} {y:.3} {z:.3}\n"));
        }
    }
    for r in 0..2usize {
        for c in 0..segs {
            let cn = (c + 1) % segs;
            let i0 = 1 + r * segs + c;
            let i1 = 1 + r * segs + cn;
            let i2 = 1 + (r + 1) * segs + cn;
            let i3 = 1 + (r + 1) * segs + c;
            obj.push_str(&format!("f {i0} {i1} {i2} {i3}\n"));
        }
    }
    let body = ImportedBodyMesh::from_obj(&obj).expect("parse cm Z-up OBJ");
    let alignment = body.source_alignment().unwrap();
    assert!(matches!(alignment.position_space, BodyPositionSpace::ObjFile));
    assert!(alignment.normalization.rotated_z_up);
    let canonical = alignment.normalization.canonical_from_positions();
    let expected_source_position = glam::DVec3::new(20.0, 6.0, 10.0);
    let actual_canonical = body.positions[0].as_dvec3();
    assert!(
        canonical.transform_point3(expected_source_position).abs_diff_eq(actual_canonical, 1e-6)
    );
    assert!(
        canonical.inverse().transform_point3(actual_canonical).abs_diff_eq(expected_source_position, 1e-4)
    );

    let lm = body.landmarks();
    assert!(lm.sole_y.abs() < 1e-4, "sole_y should be 0.0, got {}", lm.sole_y);
    assert!(
        (lm.waist_y - 1.0).abs() < 1e-3,
        "height should normalize to 1.0m, got {}",
        lm.waist_y
    );
}

#[test]
fn loads_cc0_female_lower_and_samples_quickly() {
    let body = crate::source::bundled_cc0_mannequin(reachin_core::BuiltinMannequin::Cc0FemaleStandard).expect("load embedded CC0 mannequin");
    let lm = body.landmarks();

    assert_eq!(body.vertex_count(), 3900);
    assert_eq!(body.triangle_count(), 7796);
    assert!(lm.sole_y.abs() < 1e-3);
    assert!(lm.waist_y > 1.0 && lm.waist_y < 1.2);
    assert!(lm.ankle_y < lm.calf_apex_y);
    assert!(lm.calf_apex_y < lm.knee_y);
    assert!(lm.knee_y < lm.crotch_y);
    assert!(lm.left_leg_x > 0.05 && lm.right_leg_x < -0.05);

    // Sample a representative 28x24x2 grid (1344 samples) including foot/toe region.
    let t0 = std::time::Instant::now();
    for side in [LegSide::Left, LegSide::Right] {
        for r in 0..28 {
            let s = r as f32 / 27.0;
            for c in 0..24 {
                let theta = c as f32 * TAU / 24.0;
                let sample = body.sample_leg(side, s, theta, Some(0.76), 0.35);
                assert!(sample.position.is_finite());
                assert!(sample.normal.is_finite());
                let wsum: f32 = sample.weights.iter().sum();
                assert!((wsum - 1.0).abs() < 1e-4);
            }
        }
    }
    let elapsed_ms = t0.elapsed().as_secs_f32() * 1000.0;
    eprintln!("cc0_female_lower 1344 samples elapsed: {elapsed_ms:.2} ms");
    assert!(
        elapsed_ms < 250.0,
        "sampling should be accelerated (got {elapsed_ms:.2} ms)"
    );

    // Verify preview_mesh_override_with_squish displaces vertices near squish_s_end.
    let (base_pos, _, _, _, _) = body.preview_mesh_override().unwrap();
    let (squish_pos, _, _, _, _) = body
        .preview_mesh_override_with_squish(Some(0.76), 0.8)
        .unwrap();
    let max_delta = base_pos
        .iter()
        .zip(squish_pos.iter())
        .map(|(a, b)| a.distance(*b))
        .fold(0.0f32, f32::max);
    assert!(
        max_delta > 0.001,
        "expected squish displacement > 1mm, got {max_delta}"
    );
}

#[test]
fn cc0_female_lower_hip_knee_rig_and_midthigh_weights() {
    let body = crate::source::bundled_cc0_mannequin(reachin_core::BuiltinMannequin::Cc0FemaleStandard).expect("load embedded CC0 mannequin");
    let lm = body.landmarks();
    let skel = body.skeleton();
    let thigh_l = skel.joints[bones::THIGH_L].world_position;
    let calf_l = skel.joints[bones::CALF_L].world_position;

    assert!(
        (0.71..=0.76).contains(&lm.crotch_y),
        "crotch_y should be ~0.737m, got {}",
        lm.crotch_y
    );
    assert!(
        (0.79..=0.85).contains(&thigh_l.y),
        "thigh_l Y (hip_y) should be ~0.822m, got {}",
        thigh_l.y
    );
    assert!(
        thigh_l.z > 0.01,
        "thigh_l Z should follow leg centerline (>0.01m), got {}",
        thigh_l.z
    );
    assert!(
        (0.44..=0.51).contains(&calf_l.y),
        "calf_l Y (knee_y) should be ~0.472m, got {}",
        calf_l.y
    );

    let (j, w) = body.weights_for_point(LegSide::Left, Vec3::new(0.11, 0.65, 0.05));
    let mut w_thigh = 0.0f32;
    let mut w_pelvis = 0.0f32;
    for (joint, weight) in j.into_iter().zip(w) {
        if joint == bones::THIGH_L as u16 {
            w_thigh += weight;
        } else if joint == bones::PELVIS as u16 {
            w_pelvis += weight;
        }
    }
    assert!(
        w_thigh > 0.95 && w_pelvis < 0.05,
        "mid-thigh (y=0.65m) must be >95% thigh_l and <5% pelvis (got thigh={w_thigh}, pelvis={w_pelvis})"
    );
}

#[test]
fn glb_import_merges_multiple_primitives() {
    // Two triangles in two separate primitives within one mesh.
    let mut bin = Vec::new();
    let verts: [[f32; 3]; 6] = [
        [0.05, 0.0, 0.0],
        [0.15, 0.0, 0.0],
        [0.10, 0.5, 0.0],
        [-0.15, 0.5, 0.0],
        [-0.05, 0.5, 0.0],
        [-0.10, 1.0, 0.0],
    ];
    for v in verts {
        for f in v {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let pos_len = 3 * 12;
    let json_str = serde_json::json!({
        "asset": { "version": "2.0" },
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": pos_len },
            { "buffer": 0, "byteOffset": pos_len, "byteLength": pos_len }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" }
        ],
        "meshes": [{
            "primitives": [
                { "attributes": { "POSITION": 0 } },
                { "attributes": { "POSITION": 1 } }
            ]
        }]
    })
    .to_string();

    let mut json_bytes = json_str.into_bytes();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);

    let body = ImportedBodyMesh::from_glb(&glb).expect("parse multi-primitive GLB");
    assert_eq!(body.vertex_count(), 6);
    assert_eq!(body.triangle_count(), 2);
}
