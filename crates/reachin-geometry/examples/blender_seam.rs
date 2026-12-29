//! Export a fixed retained calf triangle, its complete LOD meshes and posed
//! endpoints for tools/check_blender53_seam.py. No host binding is installed.
use glam::{Mat4, Vec3};
use reachin_body::{
    BodySource,
    pose::{SkinPalette, evaluate_pose},
};
use reachin_core::{
    BuiltinMannequin, PosePreset, Recipe,
    leg_override::LegSide,
    product::AssetRef,
    sizing::{Dimensions, Region, RestRegion},
    stitch_chart::{
        ChartIdentity, CourseEnd, IndexFraction, PatchKind, StitchChart, TriangleReference, UParity,
    },
};
use reachin_geometry::{
    GeneratedMesh, generate_stocking_assets_with_provenance, stitch_tracking::*,
};
use reachin_textile::bake_textile_maps;
use serde_json::json;
use std::{env, fs, path::PathBuf};

// Evaluate the whole shape key. The three queried positions must also agree
// bit for bit with the production PosedFace skinning and retention checks.
fn posed(mesh: &GeneratedMesh, palette: &SkinPalette) -> Vec<[f32; 3]> {
    let matrices = palette.matrices.map(|m| Mat4::from_cols_array_2d(&m));
    mesh.vertices
        .iter()
        .map(|v| {
            let p = Vec3::from(v.position);
            let mut out = Vec3::ZERO;
            let mut sum = 0.;
            for (j, w) in v.joints.into_iter().zip(v.weights) {
                if w > 0. {
                    out += matrices[j as usize].transform_point3(p) * w;
                    sum += w;
                }
            }
            assert!(sum > 1e-6);
            (out / sum).to_array()
        })
        .collect()
}

fn main() {
    let mut args = env::args_os().skip(1);
    let root = PathBuf::from(args.next().expect("new output directory"));
    let athletic = match args.next() {
        None => false,
        Some(arg) if arg == "--athletic-left" => true,
        _ => panic!("expected --athletic-left"),
    };
    assert!(args.next().is_none());
    let (mannequin, side, source, vertices) = if athletic {
        (
            BuiltinMannequin::Cc0FemaleAthletic,
            LegSide::Left,
            1343,
            [740, 782, 784],
        )
    } else {
        (
            BuiltinMannequin::Cc0FemaleStandard,
            LegSide::Right,
            341,
            [244, 258, 271],
        )
    };
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = mannequin;
    if athletic {
        recipe.export.optics_v1 = false;
    }
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.silhouette.back_seam = true;
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let (assets, prov) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
    // Diagnostic units on the actual affine UV triangle. No physical sizing.
    let region = Region::Calf;
    let chart = StitchChart::try_new(
        ChartIdentity {
            piece_id: "stocking".into(),
            side,
            chart_id: "raw-uv".into(),
            region,
            mapping_version: 1,
        },
        AssetRef {
            id: "phase-only".into(),
            revision: 1,
        },
        RestRegion {
            dimensions: Dimensions {
                region,
                start_mm: 0.,
                length_mm: 128.,
                circumference_mm: 128.,
            },
            needles: 128.try_into().unwrap(),
            courses: 128.try_into().unwrap(),
        },
        CourseEnd::HalfOpen,
    )
    .unwrap();
    let reference = TriangleReference {
        patch: PatchKind::SingleLegRegion,
        corners: vertices.map(|i| {
            let [u, v] = assets.lod0.vertices[i as usize]
                .uv
                .map(|x| 128. * f64::from(x));
            chart
                .from_indices(
                    u.floor() as i64,
                    u.fract(),
                    IndexFraction {
                        index: v.floor() as u32,
                        fraction: v.fract(),
                    },
                )
                .unwrap()
        }),
    };
    let binding = Binding {
        source_triangle: source,
        vertices,
        reference: Reference::Leg(&chart, &reference),
    };
    let poses = [PosePreset::Relaxed, PosePreset::Squat].map(|preset| {
        let mut pose = recipe.pose.clone();
        pose.preset = preset;
        evaluate_pose(body.skeleton(), &pose, 0.)
    });
    if athletic {
        // Reordering and changing the owner must fail before any sampling.
        for (id, ordered, reason) in [
            (source, [740, 784, 782], Failure::InvalidProvenance),
            (1354, [744, 788, 790], Failure::WrongOwner),
        ] {
            let wrong = Binding {
                source_triangle: id,
                vertices: ordered,
                reference: Reference::Leg(&chart, &reference),
            };
            assert_eq!(
                PosedFace::bind(&assets, &prov, &wrong, Level::Lod0, &poses[0]).err(),
                Some(reason)
            );
        }
    }
    let mut lods = vec![];
    for (level, mesh) in [
        (Level::Lod0, &assets.lod0),
        (Level::Lod1, &assets.lod1),
        (Level::Lod2, &assets.lod2),
    ] {
        let mut endpoints = vec![];
        for palette in &poses {
            let positions = posed(mesh, palette);
            let face = || PosedFace::bind(&assets, &prov, &binding, level, palette).unwrap();
            let mut samples = vec![];
            let mut output = None;
            for x in (6..=50).step_by(2) {
                let weights = [8, x, 56 - x].map(|n| f64::from(n) / 64.);
                let Outcome::Mapped {
                    output_triangle,
                    position,
                    material: MaterialPoint::Leg(sample),
                    ..
                } = track(Ok(face()), weights, UParity::Native, None)
                else {
                    panic!("missing anchor")
                };
                let ids = mesh.indices.as_chunks::<3>().0[output_triangle as usize];
                assert_eq!(
                    ids.map(|id| positions[id as usize].map(f64::from)),
                    face().positions()
                );
                assert_eq!(face().lookup_certified_leg(position).unwrap(), sample);
                let uv: [f64; 2] = std::array::from_fn(|k| {
                    (0..3)
                        .map(|i| weights[i] * f64::from(mesh.vertices[ids[i] as usize].uv[k]))
                        .sum()
                });
                assert_eq!(sample.canonical_uv, uv);
                output = Some((output_triangle, ids));
                samples.push(json!({"x":x,"xyz":position,"uv":uv,"address":sample.reference}));
            }
            endpoints
                .push(json!({"output":output.unwrap(),"positions":positions,"samples":samples}));
        }
        let vertices = &mesh.vertices;
        lods.push(
            json!({"level":level,"indices":mesh.indices,"endpoints":endpoints,
        "uvs":vertices.iter().map(|v|v.uv).collect::<Vec<_>>(),
        "normals":vertices.iter().map(|v|v.normal).collect::<Vec<_>>(),
        "stretches":vertices.iter().map(|v|v.stretch).collect::<Vec<_>>(),
        "s_params":vertices.iter().map(|v|v.s_param).collect::<Vec<_>>(),"has_tangents":false}),
        );
    }
    fs::create_dir(&root).unwrap();
    let mut receipt = json!({"source":[source,vertices],"recipe":recipe,"lods":lods});
    if athletic {
        receipt["original_xyz"] = json!(vertices.map(|i| assets.lod0.vertices[i as usize].position));
    }
    fs::write(root.join("source.json"), serde_json::to_vec(&receipt).unwrap()).unwrap();
    // The installed case obtains both textures from the packaged static ABI.
    if athletic {
        return;
    }
    for enabled in [false, true] {
        recipe.silhouette.back_seam = enabled;
        let image = bake_textile_maps(&recipe).base_color;
        assert_eq!((image.width, image.height), (256, 256));
        fs::write(root.join(format!("seam-{enabled}.rgba")), image.pixels).unwrap();
    }
}
