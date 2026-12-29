//! Explicit closed-pantyhose LOD0 material domains for a bundled neutral body.
//!
//! The legacy full garment's cylindrical material coordinates are retained.
//! This is a three-material delivery, *not* a globally injective rest atlas.
//! Toe/foot and shared transition UV folds may still overlap within a domain;
//! no inverse-address, pose snapshot or collision certification is implied.
pub mod address;

use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};

use glam::{Vec2, Vec3};
use reachin_body::{BodySource, Skeleton, skeleton::bones};
use reachin_core::{
    CutType, ExportFitBasis, NormalConvention, OpenPbrSurface, PosePreset, Recipe, WeaveType,
    strain::Reference,
};
use reachin_geometry::{
    GarmentVertex, GeneratedMesh, generate_stocking_assets_for_body,
    strain::{RestField, triangle},
    style_topology::inspect_style_topology,
};
use serde_json::{Value, json};

use crate::{
    encode_png, encode_png8, garment_stretch,
    glb::{ChartMaterial, PreparedGlb, build_charted_pair_glb},
    glb_material::{MaterialDelivery, read_glb_materials},
    regional_fit::sha,
    static_assets::validate_recipe,
};

const NAMES: [&str; 3] = ["left", "right", "shared_transition"];
const MATERIAL_NAMES: [&str; 3] = [
    "RS_Chart_Left",
    "RS_Chart_Right",
    "RS_Chart_SharedTransition",
];
const MAX_FACES: usize = 32_768;

/// Optional authored material parameter on either independent exclusive leg
/// domain. Shared transition always uses the original recipe. No arbitrary
/// per-domain recipe, thickness, opacity or solver override is accepted.
#[derive(Debug, Default, Clone, Copy)]
pub struct ChartRoughness {
    pub left: Option<f32>,
    pub right: Option<f32>,
}

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Domain {
    Left,
    Right,
    Shared,
}

fn validate_scope(recipe: &Recipe, control: ChartRoughness) -> Result<Reference, String> {
    validate_recipe(recipe)?;
    let pose = &recipe.pose;
    let sil = &recipe.silhouette;
    if !recipe.uses_bundled_cc0()
        || pose.preset != PosePreset::Relaxed
        || pose.knee_bend != 0.
        || pose.hip_shift != 0.
        || pose.heel_arch != 0.
        || pose.animate_walk
        || recipe.export.fit_basis != ExportFitBasis::TargetNeutral
        || sil.cut_type != CutType::Pantyhose
        || sil.open_toe
        || sil.s_start != 0.
        || !(0.08..=1.).contains(&sil.s_end)
        || sil.thigh_squish != 0.
        || sil.coverage_bounds() != [sil.s_start, sil.s_end]
        || recipe.export.export_lods
        || recipe.export.export_body_squish_morph
        || recipe.export.render_triangle_budget.is_some()
        || recipe.export.display_scene
        || !recipe.export.optics_v1
        || !(256..=1024).contains(&recipe.export.macro_resolution)
        || !(64..=512).contains(&recipe.export.micro_resolution)
        || recipe.textile.weave_type != WeaveType::PlainSheerNylon
        || recipe.has_legacy_decoration()
        || recipe.textile.damage_runs != 0.
        || !recipe.accessories.is_empty()
        || !recipe.layer_optics.is_empty()
    {
        return Err("charted pair requires a bundled relaxed neutral closed-toe plain-sheer Pantyhose LOD0 recipe, exact coverage, OpticsV1, 256..1024 macro and 64..512 micro resolution, no decorations/layers, subdivision, morph or display scene".into());
    }
    if [control.left, control.right]
        .into_iter()
        .flatten()
        .any(|v| !(0. ..=1.).contains(&v))
    {
        return Err("per-leg specular roughness must be finite in 0..=1".into());
    }
    Reference::from_recipe(recipe)
        .ok_or_else(|| "charted pair requires a valid relaxed reference".into())
}

fn vertex_domain(v: &GarmentVertex) -> Result<Domain, String> {
    if !v
        .position
        .iter()
        .chain(&v.normal)
        .chain(&v.uv)
        .chain(&v.weights)
        .all(|x| x.is_finite())
        || !v.stretch.is_finite()
        || !v.s_param.is_finite()
        || !(0. ..=2.).contains(&v.uv[0])
        || !(0. ..=1.).contains(&v.uv[1])
        || !(0. ..=1.).contains(&v.s_param)
        || (v.weights.iter().sum::<f32>() - 1.).abs() > 2e-5
    {
        return Err("invalid charted pair vertex, coordinate or normalized skin weights".into());
    }
    let mut mask = 0u8;
    for (&joint, &weight) in v.joints.iter().zip(&v.weights) {
        let joint = usize::from(joint);
        if joint > bones::BALL_R || !(0. ..=1.).contains(&weight) {
            return Err("invalid charted pair skin influence".into());
        }
        if weight > 0. {
            mask |= match joint {
                bones::THIGH_L..=bones::BALL_L => 1,
                bones::THIGH_R..=bones::BALL_R => 2,
                _ => 4, // Root/pelvis: never claim exclusive leg support.
            };
        }
    }
    Ok(match mask {
        1 => Domain::Left,
        2 => Domain::Right,
        _ => Domain::Shared,
    })
}

struct Cut {
    mesh: GeneratedMesh,
    render_indices: Vec<u32>,
    face_ordinals: Vec<u32>,
    raw_vertex_ids: Vec<u32>,
}

fn split_domains(raw: &GeneratedMesh, render: &GeneratedMesh) -> Result<[Cut; 3], String> {
    if raw.indices.is_empty()
        || !raw.indices.len().is_multiple_of(3)
        || raw.indices.len() != render.indices.len()
        || raw.tri_count() > MAX_FACES
        || raw.vertices.len() > MAX_FACES * 3
        || render.vertices.len() > MAX_FACES * 6
    {
        return Err("invalid or unbounded charted pair source triangles".into());
    }
    let domains: Vec<_> = raw
        .vertices
        .iter()
        .map(vertex_domain)
        .collect::<Result<_, _>>()?;
    let mut cuts: [Cut; 3] = std::array::from_fn(|i| Cut {
        mesh: GeneratedMesh {
            name: NAMES[i].into(),
            vertices: Vec::new(),
            quads: Vec::new(),
            indices: Vec::new(),
            squish_morph_deltas: Vec::new(),
        },
        render_indices: Vec::new(),
        face_ordinals: Vec::new(),
        raw_vertex_ids: Vec::new(),
    });
    let mut remap: [Vec<Option<u32>>; 3] = std::array::from_fn(|_| vec![None; raw.vertices.len()]);
    let mut source_ids = vec![None; render.vertices.len()];
    for (face, (ri, si)) in raw
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(render.indices.as_chunks::<3>().0)
        .enumerate()
    {
        let mut owner = Domain::Shared;
        for (corner, (&r, &s)) in ri.iter().zip(si).enumerate() {
            let original = raw
                .vertices
                .get(r as usize)
                .ok_or("invalid raw corner index")?;
            let prepared = render
                .vertices
                .get(s as usize)
                .ok_or("invalid render corner index")?;
            let mut expected = *original;
            expected.tangent = prepared.tangent;
            if bytemuck::bytes_of(&expected) != bytemuck::bytes_of(prepared)
                || source_ids[s as usize].is_some_and(|old| old != r)
            {
                return Err(
                    "charted pair requires exact source/render corner attribute identity".into(),
                );
            }
            source_ids[s as usize] = Some(r);
            let side = domains[r as usize];
            if corner == 0 {
                owner = side;
            } else if owner != side {
                owner = Domain::Shared;
            }
        }
        let cut = &mut cuts[owner as usize];
        cut.face_ordinals.push(face as u32);
        cut.render_indices.extend(si);
        for &r in ri {
            let i = &mut remap[owner as usize][r as usize];
            let id = *i.get_or_insert_with(|| {
                let id = cut.mesh.vertices.len() as u32;
                cut.mesh.vertices.push(raw.vertices[r as usize]);
                cut.raw_vertex_ids.push(r);
                id
            });
            cut.mesh.indices.push(id);
        }
    }
    if source_ids.iter().any(Option::is_none) || cuts.iter().any(|cut| cut.face_ordinals.is_empty())
    {
        return Err(
            "charted pair requires three nonempty domains and only referenced render vertices"
                .into(),
        );
    }
    Ok(cuts)
}

struct BakedChart {
    recipe: Recipe,
    pbr: OpenPbrSurface,
    base: Vec<u8>,
    normal: Vec<u8>,
    orm: Vec<u8>,
    micro: Vec<u8>,
    optics: Vec<u8>,
    optics_raw_sha: String,
    receipt: Value,
}

fn bake_chart(
    cut: &Cut,
    recipe: &Recipe,
    reference: Reference,
    roughness: Option<f32>,
) -> Result<BakedChart, String> {
    let mut recipe = recipe.clone();
    if roughness.is_some() {
        recipe.textile.specular_roughness_override = roughness;
    }
    let field = RestField::new(&cut.mesh, reference, recipe.export.macro_resolution);
    let sampled = field.sampled_coverage();
    let skipped = cut
        .mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|indices| {
            let v = indices.map(|i| &cut.mesh.vertices[i as usize]);
            triangle(
                v.map(|v| Vec3::from_array(v.position)),
                v.map(|v| Vec2::from_array(v.uv)),
                reference,
            )
            .is_none()
        })
        .count();
    if sampled.covered_texels == 0 {
        return Err(format!(
            "charted pair {} has no valid sampled metric domain",
            cut.mesh.name
        ));
    }
    // Both the production strain scanlines and the existing fallback stretch
    // are limited to this material domain's vertices/triangles.
    let (mut textures, optics) = reachin_textile::baker::bake_with_field(
        &recipe,
        garment_stretch(&cut.mesh.vertices),
        |y, row| field.row(y, row),
        true,
    )?;
    let optics = optics.ok_or("missing charted pair OpticsV1")?;
    if recipe.export.normal_convention == NormalConvention::DirectX {
        for pixel in textures.normal.pixels.as_chunks_mut::<4>().0 {
            pixel[1] = 255 - pixel[1];
        }
    }
    let base = encode_png(&textures.base_color)?;
    let normal = encode_png(&textures.normal)?;
    let orm = encode_png(&textures.orm)?;
    let micro = encode_png(&textures.micro_detail_normal)?;
    let optics_raw_sha = sha(&optics.pixels_rgb);
    let optics = encode_png8(
        optics.width,
        optics.height,
        png::ColorType::Rgb,
        &optics.pixels_rgb,
    )?;
    let pbr = OpenPbrSurface::from_recipe(&recipe);
    let receipt = json!({
        "domain": cut.mesh.name,
        "face_ordinals": cut.face_ordinals,
        "raw_vertex_ids": cut.raw_vertex_ids,
        // Original raw generated LOD0 corner IDs for each retained face,
        // in the same order as its GLB primitive's index triples.
        "raw_corner_vertex_ids": cut.mesh.indices.iter().map(|&i| cut.raw_vertex_ids[i as usize]).collect::<Vec<_>>(),
        "compact_domain_indices_sha256": sha(bytemuck::cast_slice(&cut.mesh.indices)),
        "render_indices_sha256": sha(bytemuck::cast_slice(&cut.render_indices)),
        "triangles": cut.mesh.tri_count(),
        "sampled_metric": {
            "resolution": recipe.export.macro_resolution,
            "covered_texels": sampled.covered_texels,
            "uncovered_texels": u64::from(recipe.export.macro_resolution).pow(2) - sampled.covered_texels,
            "multi_contributor_texels": sampled.multi_contributor_texels,
            "max_contributors": sampled.max_contributors,
            "skipped_degenerate_faces": skipped,
            "policy": "legacy_periodic_field_within_domain_only",
            "unique_inverse_certified": false,
        },
        "specular_roughness_override": recipe.textile.specular_roughness_override,
        "specular_roughness": pbr.specular_roughness,
        "optics_rgb8_sha256": optics_raw_sha,
        "embedded_png_sha256": {
            "base_color": sha(&base), "normal": sha(&normal), "orm": sha(&orm),
            "micro_normal": sha(&micro), "optics_v1": sha(&optics),
        },
    });
    Ok(BakedChart {
        recipe,
        pbr,
        base,
        normal,
        orm,
        micro,
        optics,
        optics_raw_sha,
        receipt,
    })
}

struct PreparedPair {
    glb: Vec<u8>,
    recipe_bytes: Vec<u8>,
    receipt: Value,
    receipt_bytes: Vec<u8>,
}

fn prepare_charted_pair(
    recipe: &Recipe,
    control: ChartRoughness,
    reference: Reference,
) -> Result<PreparedPair, String> {
    if !cfg!(target_endian = "little") {
        return Err("charted pair v1 requires little-endian GLB vertex encoding".into());
    }
    let body = BodySource::Bundled(recipe.pose.mannequin).load()?;
    let reference_skeleton = Skeleton::ue5_lower_body_reference();
    if !body
        .skeleton()
        .joints
        .iter()
        .map(|j| &j.name)
        .eq(reference_skeleton.joints.iter().map(|j| &j.name))
    {
        return Err(
            "charted pair requires the exact bundled lower-body joint names and order".into(),
        );
    }
    let assets = generate_stocking_assets_for_body(recipe, body.as_ref());
    let raw = &assets.lod0;
    let topo = inspect_style_topology(raw, &recipe.silhouette);
    if !topo.matches_style() || raw.squish_morph_deltas.iter().flatten().any(|&d| d != 0.) {
        return Err("charted pair requires a closed style-correct one-piece neutral garment without morph deltas".into());
    }
    let prepared = PreparedGlb::new(raw, None, false)?;
    let render = prepared.mesh();
    let cuts = split_domains(raw, render)?;
    let [left, right, shared] = [control.left, control.right, None];
    let baked = [
        bake_chart(&cuts[0], recipe, reference, left)?,
        bake_chart(&cuts[1], recipe, reference, right)?,
        bake_chart(&cuts[2], recipe, reference, shared)?,
    ];
    let base_pbr = OpenPbrSurface::from_recipe(recipe);
    for chart in &baked {
        let mut other = chart.pbr.clone();
        other.specular_roughness = base_pbr.specular_roughness;
        if other != base_pbr {
            return Err(
                "charted pair permits only independent primary roughness in material factors"
                    .into(),
            );
        }
    }
    let recipe_bytes = recipe
        .to_json_pretty()
        .map_err(|e| e.to_string())?
        .into_bytes();
    let identity = json!({
        "schema": "reachin-charted-pair.v1", "lod": 0,
        "body": recipe.pose.mannequin.id(),
        "resolved_recipe_sha256": sha(&recipe_bytes),
        "authored_chart_roughness": {"left": control.left, "right": control.right},
        "reference_metres_per_uv": reference.metres,
        "reference_frequency_per_uv": reference.frequency,
        "legacy_fit_contact_applied": assets.contact.is_some(),
        "raw_vertices": raw.vertices.len(), "render_vertices": render.vertices.len(),
        "triangles": raw.tri_count(),
        "raw_index_sha256": sha(bytemuck::cast_slice(&raw.indices)),
        "render_index_sha256": sha(bytemuck::cast_slice(&render.indices)),
        "raw_vertex_sha256": sha(bytemuck::cast_slice(&raw.vertices)),
        "render_vertex_sha256": sha(bytemuck::cast_slice(&render.vertices)),
        "body_indices_sha256": sha(bytemuck::cast_slice(&assets.body_preview.indices)),
        "body_vertices_sha256": sha(bytemuck::cast_slice(&assets.body_preview.vertices)),
        "vertex_digest_encoding": "generated_garment_vertex_pod_little_endian_v1",
        "owner_policy": "all_three_corners_only_positive_weights_one_leg_else_shared_transition_v1",
        "coordinates": "unchanged_legacy_periodic_core_uv_file_v_one_minus_v",
        "shared_transition": "explicit_third_material_not_a_leg",
        "scope": "neutral_bundled_lod0_only_no_unique_intra_domain_inverse_or_pose_binding",
        "domains": baked.iter().enumerate().map(|(i, b)| {
            let mut receipt = b.receipt.clone();
            receipt["material_index"] = json!(i);
            receipt["material_name"] = json!(MATERIAL_NAMES[i]);
            receipt
        }).collect::<Vec<_>>(),
    });
    let inputs = std::array::from_fn(|i| {
        let b = &baked[i];
        ChartMaterial {
            name: MATERIAL_NAMES[i],
            indices: &cuts[i].render_indices,
            recipe: &b.recipe,
            pbr: &b.pbr,
            base: &b.base,
            normal: &b.normal,
            orm: &b.orm,
            micro: &b.micro,
            optics: &b.optics,
        }
    });
    let glb = build_charted_pair_glb(
        render,
        body.skeleton(),
        &reference,
        &inputs,
        identity.clone(),
    );
    let materials = read_glb_materials(&glb)?;
    if materials.len() != 3
        || materials.iter().zip(&baked).any(|(m, b)| match m {
            MaterialDelivery::Embedded(m) => {
                m.base_color_png != Some(b.base.as_slice())
                    || m.normal_png != Some(b.normal.as_slice())
                    || m.orm_png != Some(b.orm.as_slice())
                    || m.micro_normal_png != Some(b.micro.as_slice())
                    || m.optics
                        .as_ref()
                        .is_none_or(|o| sha(&o.pixels_rgb) != b.optics_raw_sha)
                    || m.surface != b.pbr
            }
            MaterialDelivery::StandardGltf { .. } => true,
        })
    {
        return Err("charted pair embedded material verification failed".into());
    }
    let mut receipt = identity;
    receipt["glb_sha256"] = json!(sha(&glb));
    let receipt_bytes = serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?;
    Ok(PreparedPair {
        glb,
        recipe_bytes,
        receipt,
        receipt_bytes,
    })
}

/// Emit one complete neutral closed-pantyhose GLB using three disjoint
/// material domains. Validation and bakes precede destination reservation.
pub fn export_charted_pair(
    recipe: &Recipe,
    control: ChartRoughness,
    out: &Path,
) -> Result<Value, String> {
    let reference = validate_scope(recipe, control)?;
    if out.exists() {
        return Err("charted pair requires a new output directory".into());
    }
    let PreparedPair {
        glb,
        recipe_bytes,
        receipt,
        receipt_bytes,
    } = prepare_charted_pair(recipe, control, reference)?;
    fs::create_dir(out)
        .map_err(|e| format!("charted pair requires a new output directory: {e}"))?;
    for (name, bytes) in [
        ("stocking_lod0.glb", glb.as_slice()),
        ("recipe.rsk.json", recipe_bytes.as_slice()),
        ("chart_delivery.json", receipt_bytes.as_slice()),
    ] {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out.join(name))
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|e| format!("write charted pair {name}: {e}"))?;
    }
    Ok(receipt)
}

/// Bounds for an exact retained three-file charted-pair package. The
/// verifier is memory-only; no paths, external resources or untrusted shader
/// graphs are interpreted. A different generated source/platform is stale.
pub const MAX_VERIFIED_PAIR_RECIPE_BYTES: usize = 1024 * 1024;
pub const MAX_VERIFIED_PAIR_RECEIPT_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_VERIFIED_PAIR_GLB_BYTES: usize = 96 * 1024 * 1024;

#[derive(Debug)]
pub struct ChartImage {
    pub width: u32,
    pub height: u32,
    pub channels: u32,
    pub pixels: Vec<u8>,
}

/// Per-domain decoded file-order pixels from the exact validated GLB. The
/// macro normal is already +Y; the micro normal retains its declared source
/// convention. BaseColor RGB is sRGB, Alpha is linear; others are linear.
#[derive(Debug)]
pub struct VerifiedChartTextures {
    pub base_color: ChartImage,
    pub normal: ChartImage,
    pub orm: ChartImage,
    pub micro_normal: ChartImage,
    pub optics: ChartImage,
}

#[derive(Debug)]
pub struct VerifiedChartedPair {
    pub domains: [VerifiedChartTextures; 3],
}

fn decoded_rgba(bytes: &[u8]) -> Result<ChartImage, String> {
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(|e| e.to_string())?;
    let size = reader.output_buffer_size();
    if size == 0 || size > 1024 * 1024 * 4 {
        return Err("charted pair decoded image exceeds byte bounds".into());
    }
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    if info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
        || info.width != info.height
        || !(64..=1024).contains(&info.width)
        || info.buffer_size() != size
        || size != info.width as usize * info.height as usize * 4
    {
        return Err("charted pair decoded RGBA does not match bounded image contract".into());
    }
    reader.finish().map_err(|e| e.to_string())?;
    Ok(ChartImage {
        width: info.width,
        height: info.height,
        channels: 4,
        pixels,
    })
}

/// Verify the EXACT canonical package bytes by regenerating the retained
/// resolved neutral recipe and the receipt's two authored roughness controls.
/// Hashes alone are not authority: editing a GLB/recipe/receipt and updating
/// their hashes cannot make a foreign package valid. Old/different platform
/// packages must be regenerated with the matching exporter, not rebound.
pub fn verify_charted_pair(
    recipe_bytes: &[u8],
    receipt_bytes: &[u8],
    glb: &[u8],
) -> Result<VerifiedChartedPair, String> {
    if !(1..=MAX_VERIFIED_PAIR_RECIPE_BYTES).contains(&recipe_bytes.len())
        || !(1..=MAX_VERIFIED_PAIR_RECEIPT_BYTES).contains(&receipt_bytes.len())
        || !(1..=MAX_VERIFIED_PAIR_GLB_BYTES).contains(&glb.len())
    {
        return Err("charted pair retained package exceeds byte bounds".into());
    }
    let receipt: Value = serde_json::from_slice(receipt_bytes)
        .map_err(|e| format!("charted pair retained receipt: {e}"))?;
    if receipt["schema"] != "reachin-charted-pair.v1"
        || receipt["resolved_recipe_sha256"] != sha(recipe_bytes)
        || receipt["glb_sha256"] != sha(glb)
    {
        return Err("charted pair retained receipt / package digest mismatch".into());
    }
    let controls = receipt["authored_chart_roughness"]
        .as_object()
        .filter(|m| m.len() == 2 && m.contains_key("left") && m.contains_key("right"))
        .ok_or("charted pair requires exact authored roughness control fields")?;
    let read_control = |key: &str| -> Result<Option<f32>, String> {
        let v = &controls[key];
        if v.is_null() {
            return Ok(None);
        }
        let v = v
            .as_f64()
            .filter(|x| (0. ..=1.).contains(x))
            .ok_or("invalid charted pair roughness control")?;
        Ok(Some(v as f32))
    };
    let control = ChartRoughness {
        left: read_control("left")?,
        right: read_control("right")?,
    };
    let recipe = Recipe::from_json(std::str::from_utf8(recipe_bytes).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let reference = validate_scope(&recipe, control)?;
    let prepared = prepare_charted_pair(&recipe, control, reference)?;
    if prepared.recipe_bytes != recipe_bytes
        || prepared.receipt_bytes != receipt_bytes
        || prepared.glb != glb
    {
        return Err("charted pair not the exact canonical regenerated package (edited, stale or different exporter/platform)".into());
    }
    // Only now decode source pixels for the host. The retained package was
    // verified byte-for-byte, and read_material checks descriptor, transfer,
    // material-local sampler/image indices and inline PNG CRC/shape.
    let mut domains = Vec::new();
    for item in read_glb_materials(glb)? {
        let MaterialDelivery::Embedded(m) = item else {
            return Err("charted pair validated material unavailable".into());
        };
        let optics = m.optics.ok_or("charted pair requires Optics V1")?;
        domains.push(VerifiedChartTextures {
            base_color: decoded_rgba(m.base_color_png.ok_or("missing base color")?)?,
            normal: decoded_rgba(m.normal_png.ok_or("missing normal")?)?,
            orm: decoded_rgba(m.orm_png.ok_or("missing orm")?)?,
            micro_normal: decoded_rgba(m.micro_normal_png.ok_or("missing micro normal")?)?,
            optics: ChartImage {
                width: optics.width,
                height: optics.height,
                channels: 3,
                pixels: optics.pixels_rgb,
            },
        });
    }
    Ok(VerifiedChartedPair {
        domains: domains
            .try_into()
            .map_err(|_| "charted pair requires three exact texture domains")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(uv: [f32; 2], offset: f32, side: Domain) -> GarmentVertex {
        let joint = match side {
            Domain::Left => bones::THIGH_L,
            Domain::Right => bones::THIGH_R,
            Domain::Shared => bones::PELVIS,
        };
        GarmentVertex {
            position: [uv[0] + offset, uv[1], 0.],
            normal: [0., 0., 1.],
            tangent: [1., 0., 0., 1.],
            uv,
            stretch: 1.2,
            s_param: uv[1],
            joints: [joint as u16, 0, 0, 0],
            weights: [1., 0., 0., 0.],
        }
    }

    fn coincident_uv_mesh() -> GeneratedMesh {
        let verts = [Domain::Left, Domain::Right, Domain::Shared]
            .into_iter()
            .enumerate()
            .flat_map(|(i, side)| {
                [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|uv| vertex(uv, i as f32 * 3., side))
            })
            .collect();
        GeneratedMesh {
            name: "three deliberately coincident UV domains".into(),
            vertices: verts,
            quads: Vec::new(),
            squish_morph_deltas: Vec::new(),
            indices: [0, 4, 8]
                .into_iter()
                .flat_map(|i| [i, i + 1, i + 2, i, i + 2, i + 3])
                .collect(),
        }
    }

    #[test]
    fn exact_retained_pair_verifier_yields_domain_pixels_and_refuses_rehashed_edits() {
        let mut recipe = Recipe::from_json(include_str!(
            "../../../validation/asset-v1/mist-tangent97.rsk.json"
        ))
        .unwrap();
        recipe.pose.mannequin = reachin_core::BuiltinMannequin::Cc0FemaleGeneric;
        recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
        recipe.export.export_lods = false;
        recipe.export.export_body_squish_morph = false;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        let control = ChartRoughness {
            left: Some(0.82),
            right: None,
        };
        let reference = validate_scope(&recipe, control).unwrap();
        let prepared = prepare_charted_pair(&recipe, control, reference).unwrap();
        let verified = verify_charted_pair(
            &prepared.recipe_bytes,
            &prepared.receipt_bytes,
            &prepared.glb,
        )
        .unwrap();
        for (i, chart) in verified.domains.iter().enumerate() {
            assert_eq!(chart.base_color.pixels.len(), 256 * 256 * 4);
            assert_eq!(chart.normal.pixels.len(), 256 * 256 * 4);
            assert_eq!(chart.orm.pixels.len(), 256 * 256 * 4);
            assert_eq!(chart.micro_normal.pixels.len(), 64 * 64 * 4);
            assert_eq!(chart.optics.pixels.len(), 256 * 256 * 3);
            assert_eq!(
                sha(&chart.optics.pixels),
                prepared.receipt["domains"][i]["optics_rgb8_sha256"]
            );
        }
        // Modify GLB and also recompute receipt digest: verifying only the
        // supplied hashes would accept. Exact trusted regeneration must not.
        let mut glb = prepared.glb.clone();
        let last = glb.len() - 13;
        glb[last] ^= 1;
        let mut receipt = prepared.receipt.clone();
        receipt["glb_sha256"] = json!(sha(&glb));
        assert!(matches!(verify_charted_pair(
            &prepared.recipe_bytes, &serde_json::to_vec_pretty(&receipt).unwrap(), &glb
        ), Err(e) if e.contains("not the exact canonical regenerated package")));
        assert!(
            verify_charted_pair(&prepared.recipe_bytes, &prepared.receipt_bytes, &glb).is_err()
        );
        assert!(verify_charted_pair(&[], &prepared.receipt_bytes, &prepared.glb).is_err());
    }

    #[test]
    fn domain_owner_requires_only_positive_leg_support_and_preserves_corner_identity() {
        let mesh = coincident_uv_mesh();
        let result = split_domains(&mesh, &mesh).unwrap();
        for (i, cut) in result.iter().enumerate() {
            assert_eq!(cut.face_ordinals, [(i * 2) as u32, (i * 2 + 1) as u32]);
            assert_eq!(cut.render_indices.len(), 6);
            assert_eq!(cut.mesh.vertices.len(), 4);
        }
        let mut mixed = mesh.vertices[0];
        mixed.joints[1] = bones::PELVIS as u16;
        mixed.weights = [0.9, 0.1, 0., 0.];
        assert_eq!(vertex_domain(&mixed).unwrap(), Domain::Shared);
        mixed.joints[1] = bones::THIGH_R as u16;
        assert_eq!(vertex_domain(&mixed).unwrap(), Domain::Shared);
        mixed.weights = [1., 0., 0., 0.];
        assert_eq!(vertex_domain(&mixed).unwrap(), Domain::Left);
        mixed.weights = [1., -0.1, 0., 0.];
        assert!(vertex_domain(&mixed).is_err());
        mixed.weights = [1., 0., 0., 0.];
        mixed.joints[1] = u16::MAX;
        assert!(vertex_domain(&mixed).is_err());

        let mut render = mesh.clone();
        render.vertices[4].uv[0] += 0.01;
        assert!(
            matches!(split_domains(&mesh, &render), Err(error) if error.contains("corner attribute identity"))
        );
    }

    #[test]
    fn metric_contributors_are_isolated_even_at_identical_uvs() {
        // Three physical patches have exactly coincident UVs. Perturb only
        // exclusive-left geometry/row stretch, not any coincident shared or
        // opposite-side chart. The existing baker must see solely local data.
        let mesh = coincident_uv_mesh();
        let original = split_domains(&mesh, &mesh).unwrap();
        let mut changed = mesh.clone();
        for v in &mut changed.vertices[..4] {
            v.position[1] *= 1.25;
            v.stretch = 1.5;
        }
        let after = split_domains(&changed, &changed).unwrap();
        let reference = Reference {
            metres: [1., 1.],
            frequency: [30., 40.],
        };
        let mut recipe = Recipe::default();
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.s_end = 1.;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.optics_v1 = true;
        let hashes = |cut: &Cut| {
            bake_chart(cut, &recipe, reference, None).unwrap().receipt["embedded_png_sha256"]
                .clone()
        };
        let a: Vec<_> = original.iter().map(hashes).collect();
        let b: Vec<_> = after.iter().map(hashes).collect();
        assert_ne!(a[0]["base_color"], b[0]["base_color"]);
        assert_ne!(a[0]["optics_v1"], b[0]["optics_v1"]);
        assert_eq!(&a[1..], &b[1..]);
        for cut in &original {
            let occupancy = RestField::new(&cut.mesh, reference, 256).sampled_coverage();
            assert_eq!(occupancy.covered_texels, 65_536);
            assert_eq!(occupancy.multi_contributor_texels, 0);
        }
    }
    #[test]
    fn fallback_rows_use_only_referenced_domain_vertices() {
        let mut mesh = coincident_uv_mesh();
        // Restrict actual metric coverage to the central half of UV. Keep
        // the other half available to the production row fallback, with no
        // face sampling whatsoever.
        for v in &mut mesh.vertices {
            v.uv = v.uv.map(|x| x * 0.5 + 0.25);
            v.s_param = v.uv[1];
        }
        let a = split_domains(&mesh, &mesh).unwrap();
        let mut modified = mesh.clone();
        for v in &mut modified.vertices[..4] {
            v.stretch = 2.1;
        }
        let b = split_domains(&modified, &modified).unwrap();
        let mut recipe = Recipe::default();
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.s_end = 1.;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.optics_v1 = true;
        let reference = Reference {
            metres: [1., 1.],
            frequency: [30., 40.],
        };
        let png_data = |bytes: &[u8]| {
            let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
                .read_info()
                .unwrap();
            let mut data = vec![0; reader.output_buffer_size()];
            let frame = reader.next_frame(&mut data).unwrap();
            data.truncate(frame.buffer_size());
            data
        };
        let old: Vec<_> = a
            .iter()
            .map(|cut| bake_chart(cut, &recipe, reference, None).unwrap())
            .collect();
        let new: Vec<_> = b
            .iter()
            .map(|cut| bake_chart(cut, &recipe, reference, None).unwrap())
            .collect();
        let left_old = png_data(&old[0].base);
        let left_new = png_data(&new[0].base);
        // Sample an uncovered location at the same V as a covered centre.
        // The left fallback changes, but covered samples retain actual geometry metrics.
        let alpha = |x, y| (4 * (256 * y + x) + 3) as usize;
        assert_ne!(left_old[alpha(10, 128)], left_new[alpha(10, 128)]);
        assert_eq!(left_old[alpha(128, 128)], left_new[alpha(128, 128)]);
        for i in 1..3 {
            assert_eq!(
                old[i].receipt["embedded_png_sha256"],
                new[i].receipt["embedded_png_sha256"]
            );
        }
    }
}
