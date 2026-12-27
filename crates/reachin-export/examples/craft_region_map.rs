//! Opt-in inspection of the portable toe/heel process weights on a generated LOD0.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use glam::{Vec2, Vec3};
use reachin_core::{Recipe, strain::{Reference, Strain}};
use reachin_export::{StaticBody, generate_static_assets};
use reachin_geometry::{GeneratedMesh, strain::RestField};
use reachin_textile::craft_regions::reinforcement_weights;
use serde_json::{Value, json};

const IMAGE: &str = "craft-regions-rgba16.png";
const REPORT: &str = "craft-regions-v1.json";

fn triangle_directions(p: [Vec3; 3], uv: [Vec2; 3]) -> Option<[[f32; 3]; 2]> {
    let a = uv[1] - uv[0];
    let b = uv[2] - uv[0];
    let det = a.perp_dot(b);
    if !det.is_finite() || det.abs() <= 1e-6 * a.length() * b.length() {
        return None;
    }
    let x = p[1] - p[0];
    let y = p[2] - p[0];
    let u = ((x * b.y - y * a.y) / det).try_normalize()?;
    let v = ((y * a.x - x * b.x) / det).try_normalize()?;
    (u.is_finite() && v.is_finite() && u.cross(v).length() > 1e-5)
        .then_some([u.to_array(), v.to_array()])
}

fn craft_pixel(u: f32, v: f32, [start, end]: [f32; 2], covered: bool, enabled: [bool; 2]) -> [u16; 4] {
    if !covered || !(start..=end).contains(&v) {
        return [0, 0, 0, u16::MAX];
    }
    let [toe, heel] = reinforcement_weights(u, v, enabled).map(|w| (w * 65535.0).round() as u16);
    [toe, heel, u16::MAX, u16::MAX]
}

fn raster(mesh: &GeneratedMesh, size: u32, cut: [f32; 2], enabled: [bool; 2]) -> (Vec<u8>, [usize; 3]) {
    // Unit chart lengths intentionally avoid fabric assumptions: only positive
    // area matters here. The field wraps U and unions overlapping leg samples.
    let field = RestField::new(mesh, Reference { metres: [1.0; 2], frequency: [1.0; 2] }, size);
    let mut row = vec![Strain::default(); size as usize];
    let mut bytes = Vec::with_capacity(size as usize * size as usize * 8);
    let mut counts = [0; 3];
    for y in 0..size {
        field.row(y as usize, &mut row);
        let v = 1.0 - (y as f32 + 0.5) / size as f32;
        for (x, s) in row.iter().enumerate() {
            let u = (x as f32 + 0.5) / size as f32;
            let pixel = craft_pixel(u, v, cut, s.area.is_finite() && s.area > 0.0, enabled);
            counts.iter_mut().zip(pixel).for_each(|(n, w)| *n += (w > 0) as usize);
            for channel in pixel {
                bytes.extend(channel.to_be_bytes());
            }
        }
    }
    (bytes, counts)
}

fn png_bytes(size: u32, raster: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut result = Vec::new();
    let mut encoder = png::Encoder::new(&mut result, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Sixteen);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(raster)?;
    writer.finish()?;
    Ok(result)
}

fn describe(mesh: &GeneratedMesh, recipe: &Recipe, size: u32, counts: [usize; 3]) -> Value {
    let directions: Vec<_> = mesh.indices.as_chunks::<3>().0.iter().map(|triangle| {
        let verts = triangle.map(|i| &mesh.vertices[i as usize]);
        triangle_directions(
            verts.map(|v| Vec3::from_array(v.position)),
            verts.map(|v| Vec2::from_array(v.uv)),
        )
    }).collect();
    let unsupported_directions = directions.iter().filter(|d| d.is_none()).count();
    json!({
        "schema_version": 1,
        "kind": "reachin_craft_regions",
        "scope": "static LOD0 toe and heel process annotations; not geometry displacement, pressure, or thickness",
        "size": [size, size],
        "image": IMAGE,
        "channels": {
            "r": "toe weight",
            "g": "heel weight",
            "b": "valid geometry UV coverage intersected with the effective cut",
            "a": "constant opaque; not garment opacity"
        },
        "encoding": "linear RGBA16 UNORM; read as non-color",
        "uv": {
            "basis": "native bottom-left mesh UV; row zero is near V=1",
            "pixel_center": ["(x+0.5)/width", "1-(y+0.5)/height"],
            "u": "positive circumferential chart axis, periodic",
            "v": "positive longitudinal chart axis, not periodic",
            "cut": recipe.silhouette.coverage_bounds(),
            "overlap": "union of nondegenerate UV triangles; shared weights, separate triangle directions",
        },
        "source": {
            "mannequin": recipe.pose.mannequin,
            "fit_basis": recipe.export.fit_basis,
            "triangles": mesh.tri_count(),
            "vertices": mesh.vertex_count(),
            "toe_enabled": recipe.textile.reinforced_toe,
            "heel_enabled": recipe.textile.reinforced_heel,
            "gusset_or_waist": "not represented",
        },
        "counts": {"toe": counts[0], "heel": counts[1], "valid": counts[2]},
        "triangle_direction_order": "prepared LOD0 index triplets, canonical right-handed Y-up, normalized derivatives [+dP/dU, +dP/dV]; null on degenerate faces",
        "unsupported_direction_triangles": unsupported_directions,
        "triangle_directions": directions,
    })
}

fn run(recipe_path: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut recipe = Recipe::from_json(&fs::read_to_string(recipe_path)?)?;
    recipe.sanitize();
    if recipe.body_mesh_required || recipe.body_mesh_path.is_some() || recipe.body_input.is_some() {
        return Err("craft_region_map supports bundled mannequins only".into());
    }
    let size = recipe.export.macro_resolution.clamp(256, 4096);
    if size > 1024 {
        return Err("craft_region_map requires a macro resolution at most 1024".into());
    }
    recipe.export.export_lods = false;
    let asset = generate_static_assets(&recipe, StaticBody::Bundled)?;
    let mesh = asset.lods[0].mesh();
    let cut = recipe.silhouette.coverage_bounds();
    let enabled = [recipe.textile.reinforced_toe, recipe.textile.reinforced_heel];
    let (map, counts) = raster(mesh, size, cut, enabled);
    let png = png_bytes(size, &map)?;
    let report = serde_json::to_vec_pretty(&describe(mesh, &recipe, size, counts))?;
    fs::create_dir(out)?;
    fs::File::create_new(out.join(IMAGE)).and_then(|mut f| std::io::Write::write_all(&mut f, &png))?;
    fs::File::create_new(out.join(REPORT)).and_then(|mut f| std::io::Write::write_all(&mut f, &report))?;
    println!("craft-region V1: {size}×{size}, {} valid texels, toe {}, heel {}", counts[2], counts[0], counts[1]);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [recipe, out] = args.as_slice() else {
        eprintln!("Usage: craft_region_map <recipe.rsk.json> <new-output-directory>");
        return ExitCode::FAILURE;
    };
    match run(recipe, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("craft_region_map: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use reachin_geometry::GarmentVertex;

    #[test]
    fn map_texels_distinguish_valid_off_and_cropped() {
        let both = [true; 2];
        let cut = [0.0, 0.66];
        assert_eq!(craft_pixel(0.0, 0.01, cut, true, both), [65535, 0, 65535, 65535]);
        assert_eq!(craft_pixel(0.5, 0.052, cut, true, [false, true]), [0, 65535, 65535, 65535]);
        assert_eq!(craft_pixel(0.5, 0.052, cut, true, [false, false]), [0, 0, 65535, 65535]);
        assert_eq!(craft_pixel(0.5, 0.052, cut, false, both), [0, 0, 0, 65535]);
        let mut recipe = Recipe::default();
        recipe.silhouette.open_toe = true;
        assert_eq!(craft_pixel(0.0, 0.01, recipe.silhouette.coverage_bounds(), true, both), [0, 0, 0, 65535]);
    }

    #[test]
    fn raster_wraps_seam_without_filling_the_rest_of_the_chart() {
        let vertices = [[0.875, 0.0], [1.125, 0.0], [1.125, 1.0], [0.875, 1.0]]
            .map(|uv| GarmentVertex { uv, position: [uv[0], uv[1], 0.0], ..GarmentVertex::zeroed() })
            .into();
        let mesh = GeneratedMesh {
            name: String::new(), vertices, indices: vec![0, 1, 2, 0, 2, 3],
            quads: vec![], squish_morph_deltas: vec![],
        };
        let (map, counts) = raster(&mesh, 512, [0.0, 0.66], [true; 2]);
        assert!(counts[0] > 0);
        assert_eq!(counts[1], 0);
        assert_eq!(map.len(), 512 * 512 * 8);
        for (y, row) in map.chunks_exact(512 * 8).enumerate() {
            let v = 1.0 - (y as f32 + 0.5) / 512.0;
            for (x, p) in row.chunks_exact(8).enumerate() {
                let covered = v <= 0.66 && !(64..448).contains(&x);
                assert_eq!(&p[4..6], if covered { &[255, 255] } else { &[0, 0] });
            }
        }
    }

    #[test]
    fn direction_derivatives_keep_handedness_and_reject_collapsed_faces() {
        let points = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let uv = [Vec2::new(0.875, 0.0), Vec2::new(1.125, 0.0), Vec2::new(0.875, 1.0)];
        assert_eq!(triangle_directions(points, uv), Some([Vec3::X.to_array(), Vec3::Y.to_array()]));
        assert_eq!(triangle_directions(points, uv.map(|v| Vec2::new(-v.x, v.y))), Some([(-Vec3::X).to_array(), Vec3::Y.to_array()]));
        assert!(triangle_directions(points, [Vec2::ZERO; 3]).is_none());
        assert!(triangle_directions([Vec3::ZERO; 3], uv).is_none());
    }

    #[test]
    fn frozen_asset_map_preserves_png_channels_and_directions() {
        let fixture = include_str!("../../../validation/asset-v1/black.rsk.json");
        let mut recipe = Recipe::from_json(fixture).unwrap();
        recipe.export.export_lods = false;
        let asset = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
        let mesh = asset.lods[0].mesh();
        let size = recipe.export.macro_resolution;
        let (map, counts) = raster(mesh, size, recipe.silhouette.coverage_bounds(), [true; 2]);
        assert_eq!(size, 512);
        assert!(counts[0] > 0 && counts[1] > 0 && counts[2] < 512 * 512);
        assert_eq!(mesh.tri_count(), 5306);
        let report = describe(mesh, &recipe, size, counts);
        assert_eq!(report["triangle_directions"].as_array().unwrap().len(), mesh.tri_count());
        assert!(report["unsupported_direction_triangles"].as_u64().unwrap() < mesh.tri_count() as u64);
        // Use each face's own signed derivatives, even for overlapping leg UVs.
        let mut channels = [0; 2];
        let mut legacy = recipe.clone();
        legacy.textile.reinforced_toe = true;
        legacy.textile.reinforced_heel = true;
        for (i, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let axes: Option<[[f32; 3]; 2]> =
                serde_json::from_value(report["triangle_directions"][i].clone()).unwrap();
            let uv = tri.map(|j| Vec2::from_array(mesh.vertices[j as usize].uv));
            let centre = (uv[0] + uv[1] + uv[2]) / 3.;
            let x = (centre.x.rem_euclid(1.) * size as f32).floor() as u32 % size;
            let y = ((1. - centre.y) * size as f32).floor() as u32;
            if y >= size { continue; }
            let offset = ((y * size + x) * 8) as usize;
            let covered = map[offset + 4] != 0;
            let point = [(x as f32 + 0.5) / size as f32, 1. - (y as f32 + 0.5) / size as f32];
            let sample = reachin_textile::craft_regions::legacy_zone_sample(&legacy, point, covered, axes);
            assert_eq!(sample.is_some(), covered && axes.is_some());
            if let Some(s) = sample {
                assert_eq!(Some(s.directions), axes);
                for (k, weight) in s.toe_heel.into_iter().enumerate() {
                    let at = offset + k * 2;
                    assert_eq!(((weight * 65535.).round() as u16).to_be_bytes(), map[at..at+2]);
                    channels[k] += usize::from(weight > 0.);
                }
            }
        }
        assert!(channels.into_iter().all(|n| n > 0));
        let png = png_bytes(size, &map).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(&png)).read_info().unwrap();
        let mut decoded = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        assert_eq!(&decoded[..info.buffer_size()], map.as_slice());
        let (disabled, disabled_counts) = raster(mesh, size, recipe.silhouette.coverage_bounds(), [false; 2]);
        assert_eq!(disabled_counts, [0, 0, counts[2]]);
        assert!(map.chunks_exact(8).zip(disabled.chunks_exact(8)).all(|(a, b)| a[4..] == b[4..]));
    }
}
