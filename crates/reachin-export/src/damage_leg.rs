//! Opt-in LOD0 material damage on one explicitly authored, unambiguous source
//! face. No production chart inference, geometric tear or cross-LOD replay.

use crate::{
    StaticAssets,
    chart_reference::{ChartMap, unique_json},
    encode_png, encode_png8, garment_stretch,
    glb::SheenMapping,
    regional_fit::sha,
    single_leg::resolve_recipe,
    static_assets::compile_single_leg,
};
use reachin_core::{
    NormalConvention, PatternType, Recipe,
    damage::{DamageLayer, Field, Kind, Mark, Sample},
    leg_override::LegOverrides,
    stitch_chart::{StitchChart, TriangleReference, UParity},
    wardrobe::Wardrobe,
};
use reachin_geometry::{GeneratedMesh, SourceFaceReference};
use reachin_textile::{
    BakedOpticsV1, BakedTextureSet,
    baker::{DamagePixel, DamageRaster, bake_with_field_and_damage, damage_height_signal},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

pub const MAX_DAMAGE_DOCUMENT_BYTES: usize = 64 * 1024;
pub const MAX_DAMAGE_MACRO_RESOLUTION: u32 = 1024;
const UV_MARGIN: f64 = 1e-8;
const FILTER_PAD_TEXELS: f64 = 2.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoundDamage {
    version: u32,
    wardrobe_sha256: String,
    leg_overrides_sha256: String,
    chart_map_sha256: String,
    baseline_lod0_glb_sha256: String,
    layer: DamageLayer,
}

type Point = [f64; 2];
type Triangle = [Point; 3];

struct Patch<'a> {
    source_id: u32,
    source_vertices: [u32; 3],
    output_id: usize,
    uv: Triangle,
    needle_course: Triangle,
    reference: &'a TriangleReference,
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn barycentric(t: Triangle, p: Point) -> Result<[f64; 3], String> {
    let a = sub(t[1], t[0]);
    let b = sub(t[2], t[0]);
    let q = sub(p, t[0]);
    let det = cross(a, b);
    let scale = dot(a, a).max(dot(b, b)).max(dot(sub(a, b), sub(a, b)));
    let magnitude = t
        .iter()
        .chain(std::iter::once(&p))
        .flatten()
        .map(|x| x.abs())
        .fold(0.0_f64, f64::max);
    let coordinate_roundoff = 64.0 * f64::EPSILON * magnitude;
    if !det.is_finite()
        || scale <= 0.
        || det.abs() <= 1e-7 * scale
        || coordinate_roundoff * scale.sqrt() >= det.abs() * UV_MARGIN / 8.0
    {
        return Err("local damage triangle is degenerate or ill-conditioned".into());
    }
    let w1 = cross(q, b) / det;
    let w2 = cross(a, q) / det;
    let w = [1. - w1 - w2, w1, w2];
    if w.iter().any(|x| !x.is_finite()) {
        return Err("invalid local chart weights".into());
    }
    Ok(w)
}
fn affine(t: Triangle, b: [f64; 3]) -> Point {
    std::array::from_fn(|i| (0..3).map(|j| t[j][i] * b[j]).sum())
}

fn face_uv(mesh: &GeneratedMesh, triangle: usize) -> Result<Triangle, String> {
    let ids = mesh
        .indices
        .as_chunks::<3>()
        .0
        .get(triangle)
        .ok_or("missing LOD0 triangle")?;
    let mut uv = [[0.; 2]; 3];
    for (i, id) in ids.iter().enumerate() {
        uv[i] = mesh
            .vertices
            .get(*id as usize)
            .ok_or("invalid LOD0 vertex")?
            .uv
            .map(f64::from);
    }
    if uv
        .iter()
        .any(|[u, v]| !(-1.0..=2.0).contains(u) || !(0.0..=1.0).contains(v))
        || uv.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max)
            - uv.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min)
            > 1.0
    {
        return Err("unsupported LOD0 periodic UV lift".into());
    }
    Ok(uv)
}

fn checked_patch<'a>(
    map: &'a ChartMap,
    faces: &[SourceFaceReference],
    raw: &GeneratedMesh,
    prepared: &GeneratedMesh,
) -> Result<Patch<'a>, String> {
    let (source_id, source_vertices, reference) = map.local_damage_face()?;
    if faces.len() != raw.tri_count() || raw.indices.len() != prepared.indices.len() {
        return Err("local damage source/output corner-stream mismatch".into());
    }
    let matched: Vec<_> = faces
        .iter()
        .enumerate()
        .filter(|(_, f)| f.source_triangle == source_id)
        .collect();
    let [(output_id, face)] = matched.as_slice() else {
        return Err("local damage requires exactly one fully retained source triangle".into());
    };
    if face.source_vertices != source_vertices
        || face.barycentric != [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
    {
        return Err("local damage source face is clipped or reordered".into());
    }
    // Check *every* raw/prepared corner: the actual UV uniqueness proof
    // must cover all imported LOD0 triangles, not just the authored face.
    for (&r, &p) in raw.indices.iter().zip(&prepared.indices) {
        let a = raw
            .vertices
            .get(r as usize)
            .ok_or("invalid raw LOD0 corner")?;
        let b = prepared
            .vertices
            .get(p as usize)
            .ok_or("invalid prepared LOD0 corner")?;
        if a.position != b.position
            || a.uv != b.uv
            || a.normal != b.normal
            || a.joints != b.joints
            || a.weights != b.weights
            || a.s_param != b.s_param
            || a.stretch != b.stretch
        {
            return Err("prepared LOD0 damage corner differs".into());
        }
    }
    let uv = face_uv(raw, *output_id)?;
    if uv.iter().flatten().any(|&v| !(0.0..1.0).contains(&v)) {
        return Err("local damage source UV must stay off the periodic seam/cut endpoints".into());
    }
    let chart = map.checked_chart();
    let corners = &reference.corners;
    let mut needle_course = [[0.; 2]; 3];
    for (i, c) in corners.iter().enumerate() {
        chart
            .project(c)
            .map_err(|e| format!("damage chart corner: {e:?}"))?;
        if c.u_winding != 0 {
            return Err("local damage does not support chart winding".into());
        }
        let a = &c.address;
        needle_course[i] = [
            f64::from(a.needle.index) + a.needle.fraction,
            f64::from(a.course.index) + a.course.fraction,
        ];
    }
    // Both affine directions must be valid.
    barycentric(uv, uv[0])?;
    barycentric(needle_course, needle_course[0])?;
    Ok(Patch {
        source_id,
        source_vertices,
        output_id: *output_id,
        uv,
        needle_course,
        reference,
    })
}

/// Axis-aligned production UV box expanded by a conservative filter margin.
#[derive(Clone, Copy, Debug)]
struct Box2 {
    lo: Point,
    hi: Point,
}
impl Box2 {
    fn include(&mut self, p: Point) {
        for i in 0..2 {
            self.lo[i] = self.lo[i].min(p[i]);
            self.hi[i] = self.hi[i].max(p[i]);
        }
    }
    fn corners(&self) -> [Point; 4] {
        [
            [self.lo[0], self.lo[1]],
            [self.lo[0], self.hi[1]],
            [self.hi[0], self.lo[1]],
            [self.hi[0], self.hi[1]],
        ]
    }
    fn contains(&self, p: Point) -> bool {
        (0..2).all(|i| (self.lo[i]..=self.hi[i]).contains(&p[i]))
    }
}

// The CPU DamageLayer still supports composition. This narrow production
// route proves a quantized effect for one mark only; a union raster could
// otherwise hide a second active mark with no samples of its own.
fn local_active_mark(marks: &[Mark]) -> Result<Option<&Mark>, String> {
    let mut active = None;
    for mark in marks {
        if !matches!(mark.kind, Kind::Hole | Kind::Thinning) {
            return Err("local damage supports hole and thinning marks only".into());
        }
        if mark.severity > 0. {
            if active.is_some() {
                return Err("local damage supports at most one active mark".into());
            }
            active = Some(mark);
        }
    }
    Ok(active)
}

fn support_box(
    layer: &DamageLayer,
    active_mark: Option<&Mark>,
    patch: &Patch<'_>,
    size: u32,
    coverage: [f32; 2],
) -> Result<Option<Box2>, String> {
    let Some(mark) = active_mark else {
        return Ok(None);
    };
    let mut out = Box2 {
        lo: [f64::INFINITY; 2],
        hi: [f64::NEG_INFINITY; 2],
    };
    let n = f64::from(layer.rest.needles.get());
    let h = f64::from(layer.rest.courses.get());
    let (s, c) = mark.angle_deg.to_radians().sin_cos();
    // Published damage uses |along| < .7 length and
    // |across + .08*sin(...)| < 1.4 in normalized transverse space.
    let along = 0.7 * mark.length;
    let across = 0.74 * mark.width;
    let extent = [
        along * s.abs() + across * c.abs(),
        along * c.abs() + across * s.abs(),
    ];
    for i in 0..2 {
        if mark.center[i] - extent[i] <= 0. || mark.center[i] + extent[i] >= [n, h][i] {
            return Err("damage support crosses a chart seam or terminal course".into());
        }
    }
    let mark_box = Box2 {
        lo: [mark.center[0] - extent[0], mark.center[1] - extent[1]],
        hi: [mark.center[0] + extent[0], mark.center[1] + extent[1]],
    };
    for p in mark_box.corners() {
        let b = barycentric(patch.needle_course, p)?;
        if b.iter().any(|&w| w <= UV_MARGIN) {
            return Err("mark support exceeds the single authored chart triangle".into());
        }
        out.include(affine(patch.uv, b));
    }
    let pad = FILTER_PAD_TEXELS / f64::from(size);
    for i in 0..2 {
        out.lo[i] -= pad;
        out.hi[i] += pad;
    }
    if !(0.0 < out.lo[0]
        && out.hi[0] < 1.0
        && f64::from(coverage[0]) < out.lo[1]
        && out.hi[1] < f64::from(coverage[1]))
    {
        return Err("padded damage support crosses UV seam or cut".into());
    }
    for corner in out.corners() {
        if barycentric(patch.uv, corner)?
            .iter()
            .any(|&w| w <= UV_MARGIN)
        {
            return Err("padded damage support exceeds the actual UV triangle".into());
        }
    }
    Ok(Some(out))
}

fn separated(t: Triangle, rect: Box2) -> bool {
    let edges = [sub(t[1], t[0]), sub(t[2], t[1]), sub(t[0], t[2])];
    let axes = [
        [1., 0.],
        [0., 1.],
        [-edges[0][1], edges[0][0]],
        [-edges[1][1], edges[1][0]],
        [-edges[2][1], edges[2][0]],
    ];
    axes.into_iter().any(|axis| {
        let norm = dot(axis, axis).sqrt();
        if norm <= 1e-15 {
            return false;
        }
        let intervals = |values: &[Point]| {
            values
                .iter()
                .map(|&p| dot(p, axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                    (lo.min(x), hi.max(x))
                })
        };
        let (a, b) = intervals(&t);
        let (c, d) = intervals(&rect.corners());
        c - b > UV_MARGIN * norm || a - d > UV_MARGIN * norm
    })
}

fn prove_unique_uv(raw: &GeneratedMesh, patch: &Patch<'_>, support: Box2) -> Result<(), String> {
    for i in 0..raw.tri_count() {
        if i == patch.output_id {
            continue;
        }
        let tri = face_uv(raw, i)?;
        // Bounded actual UV lifts are in [-1,2], with span <= one turn.
        // The support is strictly within [0,1].
        for winding in -2..=2 {
            let t = tri.map(|[u, v]| [u + f64::from(winding), v]);
            if !separated(t, support) {
                return Err(format!(
                    "damage support overlaps or touches another LOD0 UV face {i}"
                ));
            }
        }
    }
    Ok(())
}

fn sample_at(
    chart: &StitchChart,
    field: &Field<'_>,
    patch: &Patch<'_>,
    p: Point,
) -> Result<Sample, String> {
    let b = barycentric(patch.uv, p)?;
    if b.iter().any(|&w| w <= UV_MARGIN) {
        return Err("damage footprint escaped authored source triangle".into());
    }
    let sample = chart
        .lookup(patch.reference, b, UParity::Native)
        .map_err(|e| format!("local damage address lookup: {e:?}"))?;
    field.at(&sample.reference)
}

fn rasterize(
    size: u32,
    map: &ChartMap,
    field: &Field<'_>,
    patch: &Patch<'_>,
    support: Option<Box2>,
) -> Result<DamageRaster, String> {
    let Some(box2) = support else {
        return DamageRaster::new(size, vec![]);
    };
    let chart = map.checked_chart();
    let n = size as f64;
    let x0 = (box2.lo[0] * n).floor().max(0.) as u32;
    let x1 = (box2.hi[0] * n).ceil().min(n) as u32;
    let y0 = ((1. - box2.hi[1]) * n).floor().max(0.) as u32;
    let y1 = ((1. - box2.lo[1]) * n).ceil().min(n) as u32;
    let mut pixels = Vec::new();
    let delta = 0.5 / n;
    // The center coordinates are exactly the existing production baker's
    // f32 grid, including its reversed row order.
    for y in y0..y1 {
        let v = f64::from(1.0 - (y as f32 + 0.5) / size as f32);
        for x in x0..x1 {
            let u = f64::from((x as f32 + 0.5) / size as f32);
            if !box2.contains([u, v]) {
                continue;
            }
            let d = sample_at(chart, field, patch, [u, v])?;
            if d == Sample::default() {
                continue;
            }
            let slope = |du: f64, dv: f64| -> Result<f32, String> {
                Ok(damage_height_signal(sample_at(
                    chart,
                    field,
                    patch,
                    [u + du, v + dv],
                )?))
            };
            pixels.push((
                (y * size + x) as usize,
                DamagePixel {
                    sample: d,
                    normal_delta: [
                        slope(-delta, 0.)? - slope(delta, 0.)?,
                        slope(0., -delta)? - slope(0., delta)?,
                    ],
                },
            ));
        }
    }
    if pixels.is_empty() {
        return Err("damage mark has no supported macro texel samples".into());
    }
    DamageRaster::new(size, pixels)
}

type EncodedGlb = (Vec<u8>, Vec<u8>, Vec<u8>);

fn encode_glb(
    compiled: &StaticAssets,
    recipe: &Recipe,
    identity: Value,
    textures: &BakedTextureSet,
    optics: &BakedOpticsV1,
) -> Result<EncodedGlb, String> {
    let bc = encode_png(&textures.base_color)?;
    let orm = encode_png(&textures.orm)?;
    let mut normal = textures.normal.clone();
    if recipe.export.normal_convention == NormalConvention::DirectX {
        for pixel in normal.pixels.as_chunks_mut::<4>().0 {
            pixel[1] = 255 - pixel[1];
        }
    }
    let normal = encode_png(&normal)?;
    let micro = encode_png(&textures.micro_detail_normal)?;
    let optics = encode_png8(
        optics.width,
        optics.height,
        png::ColorType::Rgb,
        &optics.pixels_rgb,
    )?;
    let sheen = if recipe.export.gltf_weighted_sheen {
        SheenMapping::WeightedFuzz
    } else {
        SheenMapping::LegacyTint
    };
    let glb = compiled.lods[0]
        .prepared
        .document_with_accessories(
            &compiled.skeleton,
            &compiled.pbr,
            sheen,
            &bc,
            &normal,
            &orm,
            &[],
        )
        .with_material_delivery(
            &compiled.pbr,
            recipe,
            compiled.reference.as_ref(),
            &micro,
            Some(&optics),
        )
        .with_single_leg_identity(identity)
        .pack();
    Ok((glb, bc, optics))
}

fn compare_maps(
    before: &BakedTextureSet,
    before_optics: &BakedOpticsV1,
    after: &BakedTextureSet,
    after_optics: &BakedOpticsV1,
    raster: &DamageRaster,
) -> Result<Value, String> {
    use std::collections::BTreeSet;
    let active: BTreeSet<_> = raster.indices().collect();
    let mut alpha = 0;
    let mut normal = 0;
    let mut orm = 0;
    let mut optics = 0;
    let mut occ = 0;
    let mut height = 0;
    let n = before.base_color.pixels.len() / 4;
    if [
        &before.base_color,
        &before.normal,
        &before.orm,
        &before.denier_stretch_alpha,
        &before.body_occlusion_mask,
        &after.base_color,
        &after.normal,
        &after.orm,
        &after.denier_stretch_alpha,
        &after.body_occlusion_mask,
    ]
    .iter()
    .any(|image| image.pixels.len() != 4 * n)
        || before.displacement_u16.len() != n
        || after.displacement_u16.len() != n
        || before_optics.pixels_rgb.len() != 3 * n
        || after_optics.pixels_rgb.len() != 3 * n
    {
        return Err("unexpected damage bake grid".into());
    }
    if before.micro_detail_normal.pixels != after.micro_detail_normal.pixels
        || before.micro_knit_axis.as_ref().map(|x| &x.pixels)
            != after.micro_knit_axis.as_ref().map(|x| &x.pixels)
    {
        return Err("local damage changed the independent micro material".into());
    }
    for i in 0..n {
        let p = 4 * i;
        let rgb = &before.base_color.pixels[p..p + 3];
        if rgb != &after.base_color.pixels[p..p + 3] {
            return Err("local damage changed yarn color".into());
        }
        let a = before.base_color.pixels[p + 3] != after.base_color.pixels[p + 3];
        let nr = before.normal.pixels[p..p + 4] != after.normal.pixels[p..p + 4];
        let o = before.orm.pixels[p..p + 4] != after.orm.pixels[p..p + 4];
        let s =
            before_optics.pixels_rgb[3 * i..3 * i + 3] != after_optics.pixels_rgb[3 * i..3 * i + 3];
        let oc = before.body_occlusion_mask.pixels[p..p + 4]
            != after.body_occlusion_mask.pixels[p..p + 4];
        let h = before.displacement_u16[i] != after.displacement_u16[i];
        let d = before.denier_stretch_alpha.pixels[p..p + 4]
            != after.denier_stretch_alpha.pixels[p..p + 4];
        if (a || nr || o || s || oc || h || d) && !active.contains(&i) {
            return Err("local damage altered an unsupported texel".into());
        }
        if a && after_optics.pixels_rgb[3 * i..3 * i + 3] != [0, 0, after.base_color.pixels[p + 3]]
        {
            return Err("damage alpha and static Optics V1 disagree".into());
        }
        alpha += usize::from(a);
        normal += usize::from(nr);
        orm += usize::from(o);
        optics += usize::from(s);
        occ += usize::from(oc);
        height += usize::from(h);
    }
    if !active.is_empty() && alpha == 0 {
        return Err("local damage has no quantized opacity effect".into());
    }
    Ok(
        json!({"active_raster":active.len(),"alpha":alpha,"normal":normal,"orm":orm,
              "optics_v1":optics,"body_occlusion_proxy":occ,"height_proxy":height,
              "outside_support_changed":0}),
    )
}

/// Generate a standalone LOD0 GLB and retained receipt, not a regular
/// multi-LOD managed package. Inputs bind exactly to a prior ordinary
/// single-leg export's canonical replay documents and LOD0 GLB.
pub fn export_local_damage(
    wardrobe: &Wardrobe,
    overrides: &LegOverrides,
    chart_text: &str,
    damage_bytes: &[u8],
    out: &Path,
) -> Result<(), String> {
    match fs::symlink_metadata(out) {
        Ok(_) => return Err("damage output directory already exists".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("inspect damage destination: {e}")),
    }
    if damage_bytes.len() > MAX_DAMAGE_DOCUMENT_BYTES {
        return Err("damage binding exceeds input byte limit".into());
    }
    let binding: BoundDamage =
        serde_json::from_value(unique_json(damage_bytes)?).map_err(|e| e.to_string())?;
    let wd = wardrobe.to_json_pretty()?.into_bytes();
    let ov = overrides.to_json_pretty()?.into_bytes();
    if binding.version != 1
        || binding.wardrobe_sha256 != sha(&wd)
        || binding.leg_overrides_sha256 != sha(&ov)
        || binding.chart_map_sha256 != sha(chart_text.as_bytes())
    {
        return Err("damage replay document/chart SHA mismatch".into());
    }
    let (side, recipe) = resolve_recipe(wardrobe, overrides)?;
    if !recipe.silhouette.open_toe
        || !recipe.export.optics_v1
        || !(256..=MAX_DAMAGE_MACRO_RESOLUTION).contains(&recipe.export.macro_resolution)
        || recipe.textile.pattern != PatternType::None
        || recipe.textile.damage_runs != 0.0
    {
        return Err(
            "local damage requires open-toe plain neutral selected-leg optics, without legacy runs"
                .into(),
        );
    }
    let map = ChartMap::parse(chart_text)?;
    let piece = wardrobe
        .piece(&overrides.input().piece_id)
        .ok_or("unknown damage piece")?;
    let template = wardrobe
        .template(&piece.product)
        .ok_or("unknown damage product")?;
    map.validate_binding(piece, template, side)?;
    map.local_damage_face()?;
    let field = binding.layer.compile(map.checked_chart())?;
    let active_mark = local_active_mark(&binding.layer.marks)?;
    let (compiled, _, faces, _) = compile_single_leg(&recipe, side, Some(&map), false)?;
    if !compiled.lods[0].has_tangents() {
        return Err("local damage needs an existing LOD0 tangent basis".into());
    }
    let faces = faces.ok_or("missing production damage source references")?;
    let patch = checked_patch(&map, &faces, &compiled.assets.lod0, compiled.lods[0].mesh())?;
    let size = recipe.export.macro_resolution;
    let support = support_box(
        &binding.layer,
        active_mark,
        &patch,
        size,
        recipe.silhouette.coverage_bounds(),
    )?;
    if let Some(b) = support {
        prove_unique_uv(&compiled.assets.lod0, &patch, b)?;
    }
    let raster = rasterize(size, &map, &field, &patch, support)?;
    let identity = json!({"piece_id":piece.id,"product":piece.product,"side":side,
        "body_asset":template.body.key,"bundled_body":recipe.pose.mannequin.id(),"lod":0,
        "source_domain":"exclusive_bundled_neutral_bind_leg"});
    let before_optics = compiled
        .optical_footprint
        .as_ref()
        .ok_or("missing baseline Optics V1")?;
    let (before_glb, _, _) = encode_glb(
        &compiled,
        &recipe,
        identity.clone(),
        &compiled.textures,
        before_optics,
    )?;
    if binding.baseline_lod0_glb_sha256 != sha(&before_glb) {
        return Err("damage baseline LOD0 GLB SHA mismatch".into());
    }
    // Same fit recipe and RestField as the ordinary selected-leg production
    // bake. The geometry/tangent/index/rig streams are never touched.
    let mut neutral = recipe.clone();
    neutral.silhouette.thigh_squish = 0.0;
    let strain = compiled
        .reference
        .map(|r| reachin_geometry::strain::RestField::new(&compiled.assets.lod0, r, size));
    let (textures, optics) = bake_with_field_and_damage(
        &neutral,
        garment_stretch(&compiled.assets.lod0.vertices),
        |y, row| {
            if let Some(field) = &strain {
                field.row(y, row);
            }
        },
        &raster,
    )?;
    let changes = compare_maps(
        &compiled.textures,
        before_optics,
        &textures,
        &optics,
        &raster,
    )?;
    let (glb, base, optics_png) =
        encode_glb(&compiled, &recipe, identity.clone(), &textures, &optics)?;
    if support.is_none() && glb != before_glb {
        return Err("empty damage changed baseline GLB bytes".into());
    }
    let occ = encode_png(&textures.body_occlusion_mask)?;
    let report = json!({"version":1,"meaning":"one authored LOD0 source-face material damage, not a mesh fracture or calibrated pressure",
        "identity":identity,"chart_map_sha256":binding.chart_map_sha256,
        "damage_binding_sha256":sha(damage_bytes),"wardrobe_sha256":binding.wardrobe_sha256,
        "leg_overrides_sha256":binding.leg_overrides_sha256,"baseline_lod0_glb_sha256":sha(&before_glb),
        "damaged_lod0_glb_sha256":sha(&glb),"source_triangle":patch.source_id,
        "source_vertices":patch.source_vertices,"output_triangle":patch.output_id,
        "actual_uv_corners":patch.uv,"authored_needle_course_corners":patch.needle_course,
        "padded_support_uv":support.map(|b|json!({"lo":b.lo,"hi":b.hi})),
        "grid":size,"filter_pad_texels":FILTER_PAD_TEXELS,"active_marks":usize::from(active_mark.is_some()),"changes":changes,
        "base_color_png_sha256":sha(&base),"optics_v1_png_sha256":sha(&optics_png),
        "body_occlusion_proxy_png_sha256":sha(&occ),
        "scope":"LOD0 native texels, local bilinear padding; coarse mip and other LODs unverified; body occlusion proxy sidecar not consumed by stock GLB",
        "chart":map.checked_chart().identity()});
    let json = serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?;
    let files = [
        ("stocking_lod0.glb", glb.as_slice()),
        ("damage_manifest.json", json.as_slice()),
        ("wardrobe.json", wd.as_slice()),
        ("leg_overrides.json", ov.as_slice()),
        ("chart_map.json", chart_text.as_bytes()),
        ("damage_binding.json", damage_bytes),
        ("OpticsV1.png", optics_png.as_slice()),
        ("BodyOcclusionMask.png", occ.as_slice()),
    ];
    fs::create_dir(out).map_err(|e| format!("create local damage output: {e}"))?;
    let mut written = vec![];
    for (name, bytes) in files {
        let path = out.join(name);
        let result = fs::File::create_new(&path).and_then(|mut f| {
            written.push(path);
            f.write_all(bytes)
        });
        if let Err(e) = result {
            for file in written {
                let _ = fs::remove_file(file);
            }
            let _ = fs::remove_dir(out);
            return Err(format!("write local damage {name}: {e}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_uv_support_refuses_touch_and_periodic_overlap() {
        let support = Box2 {
            lo: [0.2, 0.2],
            hi: [0.3, 0.3],
        };
        assert!(!separated([[0.1, 0.1], [0.4, 0.1], [0.1, 0.4]], support));
        assert!(!separated([[0.3, 0.25], [0.4, 0.2], [0.4, 0.3]], support));
        assert!(separated([[0.31, 0.25], [0.4, 0.2], [0.4, 0.3]], support));
        let seam = [[1.2, 0.2], [1.3, 0.2], [1.2, 0.3]];
        assert!(separated(seam, support));
        assert!(!separated(seam.map(|[u, v]| [u - 1., v]), support));
        // A diagonal rectangle AABB overlap which is actually separated.
        assert!(separated([[0.1, 0.21], [0.21, 0.1], [0.1, 0.1]], support));
    }

    #[test]
    fn local_chart_inversion_rejects_near_collinear_and_large_coordinate_slivers() {
        assert!(barycentric([[0., 0.], [1., 0.], [0.5, 1e-12]], [0.5, 1e-13]).is_err());
        assert!(
            barycentric(
                [
                    [999999., 999999.],
                    [999999.1, 999999.],
                    [999999.05, 999999.00000001]
                ],
                [999999.05, 999999.]
            )
            .is_err()
        );
        assert_eq!(
            barycentric([[0., 0.], [1., 0.], [0., 1.]], [0.25, 0.25]).unwrap(),
            [0.5, 0.25, 0.25]
        );
    }

    #[test]
    fn one_active_mark_is_the_explicit_production_scope() {
        let hole = Mark {
            kind: Kind::Hole,
            center: [40., 40.],
            angle_deg: 0.,
            length: 8.,
            width: 8.,
            severity: 1.,
            seed: 17,
        };
        let tiny = Mark {
            center: [44.5, 44.5],
            length: 0.125,
            width: 0.125,
            seed: 91,
            ..hole
        };
        let zero = Mark {
            severity: 0.,
            ..tiny
        };
        assert_eq!(local_active_mark(&[]).unwrap(), None);
        assert_eq!(local_active_mark(&[zero, zero]).unwrap(), None);
        assert_eq!(local_active_mark(&[zero, hole, zero]).unwrap(), Some(&hole));
        assert!(local_active_mark(&[hole, tiny]).is_err());
        assert!(local_active_mark(&[tiny, hole]).is_err());
        assert!(local_active_mark(&[hole, hole]).is_err());
        assert!(
            local_active_mark(&[Mark {
                kind: Kind::Run,
                ..zero
            }])
            .is_err()
        );
    }

    #[test]
    fn raster_budget_and_invalid_proxy_refusal() {
        let pixel = DamagePixel {
            sample: Sample {
                opening: 0.5,
                ..Sample::default()
            },
            normal_delta: [0.0, 0.2],
        };
        assert!(DamageRaster::new(256, vec![(0, pixel), (1, pixel)]).is_ok());
        assert!(DamageRaster::new(256, vec![(1, pixel), (1, pixel)]).is_err());
        assert!(DamageRaster::new(256, vec![(65536, pixel)]).is_err());
        assert!(DamageRaster::new(2048, vec![]).is_err());
        assert!(
            DamageRaster::new(
                256,
                vec![(
                    0,
                    DamagePixel {
                        normal_delta: [f32::NAN, 0.],
                        ..pixel
                    }
                )]
            )
            .is_err()
        );
    }
}
