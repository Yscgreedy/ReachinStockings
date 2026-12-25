//! Portable, material-local ReachinStockings data in a self-contained GLB.
//!
//! Standard glTF remains the fallback. This reader does not load files, resolve
//! URIs, mutate glTF materials, or enable a host material automatically.

use std::io::Cursor;

use reachin_core::{NormalConvention, OpenPbrSurface, Recipe, WeaveType, strain::Reference};
use reachin_textile::{BakedOpticsV1, MAX_OPTICS_V1_RESOLUTION};
use serde_json::{Value, json};

pub const KEY: &str = "reachin_stockings";
pub const SCHEMA_VERSION: u32 = 1;
const CHANNELS: [&str; 3] = [
    "dynamic_projected_coverage",
    "covered_transmission_at_normal_incidence",
    "static_opacity",
];
const MIN_ABS_NDOTV: f64 = 0.09;

pub(crate) fn sampler(wrap_t: u32) -> Value {
    json!({"magFilter": 9729, "minFilter": 9729, "wrapS": 10497, "wrapT": wrap_t})
}

pub(crate) fn industrial_derived(recipe: &Recipe, pbr: &OpenPbrSurface) -> Value {
    json!({
        "estimated_denier": recipe.industrial.estimated_denier(),
        "outer_dpf": recipe.industrial.outer_dpf(),
        "areal_density_gsm": recipe.industrial.areal_density_gsm(),
        "cover_factor": recipe.industrial.cover_factor(),
        "specular_ior": pbr.specular_ior,
        "machine_gauge": recipe.industrial.machine_gauge(),
    })
}

fn channels() -> Value {
    let [r, g, b] = CHANNELS;
    json!({"r": r, "g": g, "b": b})
}

pub(crate) fn optics_descriptor() -> Value {
    json!({
        "encoding": "linear_rgb8",
        "channels": channels(),
        "min_abs_ndotv": MIN_ABS_NDOTV,
        "stretch": "baked_rest_fit",
    })
}

fn binding(texture: usize, transfer: &str) -> Value {
    json!({"texture": texture, "tex_coord": 0, "transfer": transfer})
}

fn tangent_space(stocking: bool, explicit: bool) -> Value {
    let basis = match (stocking, explicit) {
        (true, true) => "explicit_mikktspace_core_uv",
        (false, true) => "explicit_procedural_core_uv",
        (_, false) => "unavailable",
    };
    json!({
        "basis": basis,
        "filament_azimuth": "not_recorded",
        "file_v_from_core": "one_minus_v",
    })
}

fn micro_uv_scale(recipe: &Recipe, reference: Option<&Reference>) -> [f64; 2] {
    let legacy = [6.0; 2];
    if recipe.textile.weave_type != WeaveType::PlainSheerNylon {
        return legacy;
    }
    let Some(reference) = reference else {
        return legacy;
    };
    let [wales, courses] = reference.frequency.map(f64::from);
    let macro_size = recipe.export.macro_resolution;
    if !(256..=4096).contains(&macro_size)
        || ![wales, courses]
            .into_iter()
            .all(|n| (1.0..=1_000_000.0).contains(&n))
        || wales.fract() != 0.0
        || wales.max(courses) < f64::from(macro_size)
    {
        return legacy;
    }
    let u_tiles = (wales / 5.0).round();
    if u_tiles >= 1.0 && (5.0 * u_tiles - wales).abs() * 100.0 <= wales {
        [u_tiles, courses / 12.0]
    } else {
        legacy
    }
}

pub(crate) struct StockingTextures {
    pub base: usize,
    pub normal: usize,
    pub orm: usize,
    pub micro: usize,
    pub optics: Option<usize>,
}

pub(crate) fn stocking(
    material: &mut Value,
    pbr: &OpenPbrSurface,
    recipe: &Recipe,
    reference: Option<&Reference>,
    explicit_tangents: bool,
    textures: StockingTextures,
) {
    let industrial = &recipe.industrial;
    let mut optics = textures.optics.map_or_else(
        || json!({"mode": "static_alpha_only"}),
        |_| {
            let mut descriptor = optics_descriptor();
            descriptor["mode"] = json!("v1");
            descriptor
        },
    );
    optics["static_alpha"] = json!("base_color.a");
    let mut bindings = json!({
        "base_color": binding(textures.base, "srgb_rgb_linear_alpha"),
        "normal": binding(textures.normal, "linear"),
        "orm": binding(textures.orm, "linear"),
        "micro_normal": binding(textures.micro, "linear"),
    });
    if let Some(index) = textures.optics {
        bindings["optics"] = binding(index, "linear");
    }
    material["extras"][KEY] = json!({
        "schema_version": SCHEMA_VERSION,
        "role": "stocking",
        "openpbr_surface": pbr,
        "stocking_optics": optics,
        "industrial": {
            "version": industrial.version,
            "fabric_source": industrial.fabric_source,
            "covering": industrial.covering,
            "wales_per_cm": industrial.wales_per_cm,
            "courses_per_cm": industrial.courses_per_cm,
            "loop_length_mm": industrial.loop_length_mm,
            "relaxed_circumference_mm": industrial.relaxed_circumference_mm,
            "relaxed_length_mm": industrial.relaxed_length_mm,
            "derived": industrial_derived(recipe, pbr),
        },
        "texture_bindings": bindings,
        "normals": {
            "macro_y": "positive",
            "micro_y": if recipe.export.normal_convention == NormalConvention::DirectX {
                "negative"
            } else {
                "positive"
            },
            "micro_uv_scale": micro_uv_scale(recipe, reference),
        },
        "direction_basis": tangent_space(true, explicit_tangents),
    });
}

pub(crate) fn accessory(material: &mut Value, pbr: &OpenPbrSurface) {
    material["extras"][KEY] = json!({
        "schema_version": SCHEMA_VERSION,
        "role": "accessory",
        "openpbr_surface": pbr,
        "stocking_optics": {"mode": "not_applicable"},
        "texture_bindings": {},
        "direction_basis": tangent_space(false, true),
    });
}

/// One result per glTF material, in material-index order. The original glTF
/// material should still be used if the ReachinStockings payload was rejected.
#[derive(Debug)]
pub enum MaterialDelivery<'a> {
    Embedded(Box<EmbeddedMaterial<'a>>),
    StandardGltf { reason: String },
}

/// Validated payload with borrowed, in-file PNGs. An optics map, when present,
/// is decoded to file-order RGB8. It replaces baked alpha; never multiply the
/// two opacity models or apply stretch to it again.
#[derive(Debug)]
pub struct EmbeddedMaterial<'a> {
    pub surface: OpenPbrSurface,
    pub metadata: Value,
    pub base_color_png: Option<&'a [u8]>,
    pub normal_png: Option<&'a [u8]>,
    pub orm_png: Option<&'a [u8]>,
    pub micro_normal_png: Option<&'a [u8]>,
    pub optics: Option<BakedOpticsV1>,
}

impl EmbeddedMaterial<'_> {
    /// Use the canonical CPU reference, falling back to the supplied static
    /// base-color alpha when no embedded optics map is available.
    pub fn opacity(&self, xy: [u32; 2], alpha: f32, ndotv: f32) -> f32 {
        let rgb = self.optics.as_ref().and_then(|optics| {
            if xy[0] >= optics.width || xy[1] >= optics.height {
                return None;
            }
            let pixel = (xy[1] as usize)
                .checked_mul(optics.width as usize)?
                .checked_add(xy[0] as usize)?;
            let start = pixel.checked_mul(3)?;
            let bytes = optics.pixels_rgb.get(start..start.checked_add(3)?)?;
            Some(std::array::from_fn(|i| f32::from(bytes[i]) / 255.0))
        });
        reachin_textile::optics::opacity_v1(
            rgb,
            alpha,
            ndotv,
            self.surface.stocking_ext.fresnel_beta,
        )
    }
}

/// Parse a GLB 2.0 container and read its optional private material payloads.
/// Invalid containers are errors; missing or invalid payloads are per-material
/// diagnostics, leaving standard glTF intact. No external resources are read.
pub fn read_glb_materials(bytes: &[u8]) -> Result<Vec<MaterialDelivery<'_>>, String> {
    let (doc, bin) = parse_glb(bytes)?;
    let Some(materials) = doc.get("materials") else {
        return Ok(Vec::new());
    };
    let materials = materials.as_array().ok_or("invalid GLB materials array")?;
    Ok(materials
        .iter()
        .enumerate()
        .map(|(index, material)| match read_material(&doc, bin, index, material) {
            Ok(payload) => MaterialDelivery::Embedded(Box::new(payload)),
            Err(reason) => MaterialDelivery::StandardGltf { reason },
        })
        .collect())
}

fn uint(value: &Value) -> Option<usize> {
    value.as_u64()?.try_into().ok()
}

fn parse_glb(bytes: &[u8]) -> Result<(Value, &[u8]), String> {
    let field = |start: usize| {
        let raw = bytes.get(start..start.checked_add(4)?)?;
        Some(u32::from_le_bytes(raw.try_into().ok()?))
    };
    if bytes.get(..4) != Some(b"glTF")
        || field(4) != Some(2)
        || field(8).map(|n| n as usize) != Some(bytes.len())
    {
        return Err("invalid GLB 2.0 header".into());
    }
    let mut offset = 12;
    let mut doc: Option<Value> = None;
    let mut bin = None;
    while offset < bytes.len() {
        let size = field(offset).ok_or("truncated GLB chunk header")? as usize;
        let start = offset.checked_add(8).ok_or("invalid GLB chunk header")?;
        let kind = field(start - 4).ok_or("truncated GLB chunk type")?;
        let end = start
            .checked_add(size)
            .filter(|&end| end <= bytes.len() && size.is_multiple_of(4))
            .ok_or("invalid GLB chunk bounds")?;
        let chunk = &bytes[start..end];
        match kind {
            0x4e4f_534a if offset == 12 => {
                doc = Some(serde_json::from_slice(chunk).map_err(|e| e.to_string())?);
            }
            _ if offset == 12 => return Err("GLB JSON chunk must be first".into()),
            0x4e4f_534a => return Err("duplicate GLB JSON chunk".into()),
            0x004e_4942 if bin.is_none() => bin = Some(chunk),
            0x004e_4942 => return Err("duplicate GLB BIN chunk".into()),
            _ => {}
        }
        offset = end;
    }
    let doc = doc.filter(Value::is_object).ok_or("missing GLB JSON object")?;
    if doc["asset"]["version"] != "2.0" {
        return Err("invalid glTF asset version".into());
    }
    Ok((doc, bin.unwrap_or_default()))
}

fn png_bytes<'a>(
    doc: &Value,
    bin: &'a [u8],
    texture: usize,
) -> Result<&'a [u8], &'static str> {
    let tex = &doc["textures"][texture];
    let img = &doc["images"][uint(&tex["source"]).ok_or("missing embedded image")?];
    let view = &doc["bufferViews"][uint(&img["bufferView"]).ok_or("missing image bufferView")?];
    let buffer = &doc["buffers"][0];
    if img.get("uri").is_some()
        || buffer.get("uri").is_some()
        || img["mimeType"] != "image/png"
        || view["buffer"] != 0
        || view.get("byteStride").is_some()
        || view.get("target").is_some()
        || tex.get("extensions").is_some()
    {
        return Err("texture is not an embedded PNG");
    }
    let declared = uint(&buffer["byteLength"]).ok_or("invalid BIN length")?;
    if declared > bin.len() || bin.len() - declared > 3 {
        return Err("invalid BIN length");
    }
    let start = match view.get("byteOffset") {
        Some(offset) => uint(offset).ok_or("invalid image byteOffset")?,
        None => 0,
    };
    let end = start
        .checked_add(uint(&view["byteLength"]).ok_or("invalid image byteLength")?)
        .filter(|&n| n <= declared && start.is_multiple_of(4))
        .ok_or("image lies outside BIN")?;
    let bytes = &bin[start..end];
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("missing PNG signature");
    }
    Ok(bytes)
}

fn standard_texture(info: &Value, index: usize) -> bool {
    uint(&info["index"]) == Some(index)
        && info.get("texCoord").is_none_or(|v| v == 0)
        && info.get("extensions").is_none()
}

fn rgba_size(
    png: &[u8],
    sizes: std::ops::RangeInclusive<u32>,
    linear: bool,
) -> Result<[u32; 2], String> {
    let error = |e| format!("material PNG: {e}");
    let mut reader = png::Decoder::new(Cursor::new(png))
        .read_info()
        .map_err(error)?;
    let info = reader.info();
    let size = [info.width, info.height];
    if size[0] != size[1]
        || !sizes.contains(&size[0])
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
        || info.animation_control.is_some()
        || (linear && (info.srgb.is_some() || info.source_gamma.is_some() || info.icc_profile.is_some()))
    {
        return Err("material image must be a bounded RGBA8 PNG with the specified transfer".into());
    }
    while reader.next_row().map_err(error)?.is_some() {}
    reader.finish().map_err(error)?;
    Ok(size)
}

fn decode_optics(png: &[u8]) -> Result<BakedOpticsV1, String> {
    let mut reader = png::Decoder::new(Cursor::new(png))
        .read_info()
        .map_err(|e| format!("Optics V1 PNG: {e}"))?;
    let info = reader.info();
    if info.width == 0
        || info.height == 0
        || info.width > MAX_OPTICS_V1_RESOLUTION
        || info.height > MAX_OPTICS_V1_RESOLUTION
        || info.color_type != png::ColorType::Rgb
        || info.bit_depth != png::BitDepth::Eight
        || info.srgb.is_some()
        || info.source_gamma.is_some()
        || info.icc_profile.is_some()
        || info.trns.is_some()
        || info.animation_control.is_some()
    {
        return Err("Optics V1 must be bounded, untagged linear RGB8".into());
    }
    let mut pixels_rgb = vec![0; reader.output_buffer_size()];
    let output = reader
        .next_frame(&mut pixels_rgb)
        .map_err(|e| format!("Optics V1 PNG: {e}"))?;
    reader.finish().map_err(|e| format!("Optics V1 PNG: {e}"))?;
    pixels_rgb.truncate(output.buffer_size());
    if pixels_rgb.len() != (output.width * output.height * 3) as usize
        || pixels_rgb
            .chunks_exact(3)
            .any(|rgb| rgb[1] > rgb[0] || u16::from(rgb[0]) + u16::from(rgb[2]) > 255)
    {
        return Err("invalid Optics V1 coverage partition".into());
    }
    Ok(BakedOpticsV1 {
        width: output.width,
        height: output.height,
        pixels_rgb,
    })
}

fn keys_match(data: &Value, keys: &[&str]) -> bool {
    data.as_object()
        .is_some_and(|map| map.len() == keys.len() && keys.iter().all(|&key| map.contains_key(key)))
}

fn same_fields(data: &Value, canonical: &Value) -> bool {
    match (data, canonical) {
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && b.iter()
                    .all(|(k, v)| a.get(k).is_some_and(|other| same_fields(other, v)))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_fields(a, b))
        }
        (Value::Number(_), Value::Number(_)) | (Value::Bool(_), Value::Bool(_)) => true,
        _ => false,
    }
}

fn valid_surface(pbr: &OpenPbrSurface) -> bool {
    let unit_values = [
        pbr.base_weight,
        pbr.base_diffuse_roughness,
        pbr.base_metalness,
        pbr.specular_weight,
        pbr.specular_roughness,
        pbr.specular_roughness_anisotropy,
        pbr.coat_weight,
        pbr.coat_roughness,
        pbr.coat_roughness_anisotropy,
        pbr.coat_darkening,
        pbr.fuzz_weight,
        pbr.fuzz_roughness,
        pbr.geometry_opacity,
    ];
    let ext = pbr.stocking_ext;
    [pbr.base_color, pbr.specular_color, pbr.coat_color, pbr.fuzz_color]
        .into_iter()
        .flatten()
        .chain(unit_values)
        .all(|v| (0.0..=1.0).contains(&v))
        && [pbr.specular_ior, pbr.coat_ior]
            .into_iter()
            .all(|v| v.is_finite() && v >= 1.0)
        && [ext.denier, ext.stretch_power].into_iter().all(|v| v.is_finite() && v > 0.0)
        && [ext.fresnel_beta, ext.absorption_k]
            .into_iter()
            .all(|v| v.is_finite() && v >= 0.0)
}

fn valid_industrial(industrial: &Value, pbr: &OpenPbrSurface) -> bool {
    const GEOMETRY: [&str; 5] = [
        "wales_per_cm",
        "courses_per_cm",
        "loop_length_mm",
        "relaxed_circumference_mm",
        "relaxed_length_mm",
    ];
    const DERIVED: [&str; 6] = [
        "estimated_denier",
        "outer_dpf",
        "machine_gauge",
        "areal_density_gsm",
        "cover_factor",
        "specular_ior",
    ];
    let derived = &industrial["derived"];
    let mut fields = GEOMETRY.to_vec();
    fields.extend(["version", "fabric_source", "covering", "derived"]);
    keys_match(industrial, &fields)
        && industrial["version"] == 1
        && matches!(industrial["fabric_source"].as_str(), Some("nominal" | "measured"))
        && matches!(industrial["covering"].as_str(), Some("Plain" | "SCY" | "DCY" | "ACY"))
        && GEOMETRY.iter().all(|&field| industrial[field].as_f64().is_some_and(|v| v > 0.0))
        && keys_match(derived, &DERIVED)
        && DERIVED[..3].iter().all(|&field| {
            derived[field].is_null() || derived[field].as_f64().is_some_and(|v| v > 0.0)
        })
        && DERIVED[3..5].iter().all(|&field| derived[field].as_f64().is_some_and(|v| v >= 0.0))
        && derived["specular_ior"]
            .as_f64()
            .is_some_and(|v| (v - f64::from(pbr.specular_ior)).abs() <= 1e-6)
}

fn explicit_tangent_basis(
    doc: &Value,
    material_index: usize,
    stocking: bool,
) -> Result<bool, &'static str> {
    let mut tangents = true;
    let mut used = false;
    for mesh in doc["meshes"].as_array().into_iter().flatten() {
        for primitive in mesh["primitives"].as_array().into_iter().flatten() {
            if uint(&primitive["material"]) != Some(material_index) {
                continue;
            }
            used = true;
            let attributes = &primitive["attributes"];
            let count = uint(&attributes["POSITION"])
                .and_then(|n| uint(&doc["accessors"][n]["count"]))
                .filter(|&n| n > 0)
                .ok_or("missing material primitive positions")?;
            let accessor_matches = |name, shape| {
                uint(&attributes[name]).is_some_and(|n| {
                    let accessor = &doc["accessors"][n];
                    accessor["type"] == shape
                        && accessor["componentType"] == 5126
                        && uint(&accessor["count"]) == Some(count)
                })
            };
            if stocking && !accessor_matches("TEXCOORD_0", "VEC2") {
                return Err("Optics V1 binding needs floating-point TEXCOORD_0");
            }
            let has_tangent =
                accessor_matches("NORMAL", "VEC3") && accessor_matches("TANGENT", "VEC4");
            if !has_tangent && attributes.get("TANGENT").is_some() {
                return Err("invalid explicit tangent accessor");
            }
            tangents &= has_tangent;
        }
    }
    Ok(used && tangents)
}

fn read_material<'a>(
    doc: &Value,
    bin: &'a [u8],
    material_index: usize,
    material: &Value,
) -> Result<EmbeddedMaterial<'a>, String> {
    let data = material["extras"]
        .get(KEY)
        .ok_or("no ReachinStockings material payload")?;
    if data["schema_version"] != SCHEMA_VERSION {
        return Err("unsupported ReachinStockings schema_version".into());
    }
    let surface: OpenPbrSurface = serde_json::from_value(data["openpbr_surface"].clone())
        .map_err(|e| format!("invalid OpenPBR surface: {e}"))?;
    let canonical = serde_json::to_value(&surface).map_err(|e| e.to_string())?;
    if !same_fields(&data["openpbr_surface"], &canonical) || !valid_surface(&surface) {
        return Err("invalid OpenPBR fields or parameter range".into());
    }

    let role = data["role"].as_str();
    let stocking = match role {
        Some("stocking") => true,
        Some("accessory") => false,
        _ => return Err("invalid material role".into()),
    };
    let mut fields = vec![
        "schema_version",
        "role",
        "direction_basis",
        "openpbr_surface",
        "stocking_optics",
        "texture_bindings",
    ];
    if stocking {
        fields.extend(["industrial", "normals"]);
    }
    if !keys_match(data, &fields) {
        return Err("unexpected or missing ReachinStockings material field".into());
    }
    if data["direction_basis"]
        != tangent_space(stocking, explicit_tangent_basis(doc, material_index, stocking)?)
    {
        return Err("material tangent basis does not match its primitives".into());
    }
    let mut payload = EmbeddedMaterial {
        surface,
        metadata: data.clone(),
        base_color_png: None,
        normal_png: None,
        orm_png: None,
        micro_normal_png: None,
        optics: None,
    };
    let optics = &data["stocking_optics"];
    let bindings = &data["texture_bindings"];
    if !stocking {
        if optics != &json!({"mode": "not_applicable"}) || bindings != &json!({}) {
            return Err("accessory cannot inherit stocking textures or optics".into());
        }
        return Ok(payload);
    }

    if !valid_industrial(&data["industrial"], &payload.surface) {
        return Err("invalid industrial material metadata".into());
    }
    let normals = &data["normals"];
    if !keys_match(normals, &["macro_y", "micro_y", "micro_uv_scale"])
        || normals["macro_y"] != "positive"
        || !matches!(normals["micro_y"].as_str(), Some("positive" | "negative"))
        || !normals["micro_uv_scale"].as_array().is_some_and(|scale| {
            scale.len() == 2
                && scale
                    .iter()
                    .all(|n| n.as_f64().is_some_and(|n| n > 0.0 && n <= 1_000_000.0))
        })
    {
        return Err("invalid normal convention or micro UV scale".into());
    }
    let texture = |name: &str, transfer: &str| {
        let item = &bindings[name];
        let index = uint(&item["texture"]).ok_or("invalid texture index")?;
        if item != &binding(index, transfer) {
            return Err("invalid texture transfer or UV channel");
        }
        Ok(index)
    };
    let base = texture("base_color", "srgb_rgb_linear_alpha")?;
    let normal = texture("normal", "linear")?;
    let orm = texture("orm", "linear")?;
    let micro = texture("micro_normal", "linear")?;
    let standard = &material["pbrMetallicRoughness"];
    if !standard_texture(&standard["baseColorTexture"], base)
        || !standard_texture(&material["normalTexture"], normal)
        || !standard_texture(&standard["metallicRoughnessTexture"], orm)
        || !standard_texture(&material["occlusionTexture"], orm)
    {
        return Err("texture binding does not match standard glTF material".into());
    }
    let valid_sampler = |index: usize, wrap_t| {
        uint(&doc["textures"][index]["sampler"])
            .is_some_and(|n| doc["samplers"][n] == sampler(wrap_t))
    };
    if !valid_sampler(micro, 10497) {
        return Err("invalid micro normal sampling".into());
    }
    let mut texture_ids = vec![base, normal, orm, micro];
    let mut binding_keys = vec!["base_color", "normal", "orm", "micro_normal"];
    if optics["static_alpha"] != "base_color.a" {
        return Err("missing baked alpha fallback".into());
    }
    match optics["mode"].as_str() {
        Some("v1") => {
            let mut expected = optics_descriptor();
            expected["mode"] = json!("v1");
            expected["static_alpha"] = json!("base_color.a");
            if optics != &expected {
                return Err("invalid Optics V1 metadata".into());
            }
            let index = texture("optics", "linear")?;
            if !valid_sampler(index, 33071) {
                return Err("invalid Optics V1 sampling".into());
            }
            texture_ids.push(index);
            binding_keys.push("optics");
        }
        Some("static_alpha_only")
            if bindings.get("optics").is_none()
                && optics == &json!({"mode": "static_alpha_only", "static_alpha": "base_color.a"}) =>
        {}
        _ => return Err("unknown stocking opacity mode".into()),
    }
    if !keys_match(bindings, &binding_keys) {
        return Err("unexpected texture binding".into());
    }
    let mut views = Vec::with_capacity(texture_ids.len());
    for &index in &texture_ids {
        let source = uint(&doc["textures"][index]["source"]).ok_or("missing embedded image")?;
        let image = doc["images"].get(source).ok_or("missing embedded image")?;
        views.push(uint(&image["bufferView"]).ok_or("missing image bufferView")?);
    }
    views.sort_unstable();
    if views.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("material texture bindings reuse incompatible image roles".into());
    }

    let base_png = png_bytes(doc, bin, base)?;
    let normal_png = png_bytes(doc, bin, normal)?;
    let orm_png = png_bytes(doc, bin, orm)?;
    let micro_png = png_bytes(doc, bin, micro)?;
    let macro_size = rgba_size(base_png, 256..=4096, false)?;
    if rgba_size(normal_png, 256..=4096, true)? != macro_size
        || rgba_size(orm_png, 256..=4096, true)? != macro_size
    {
        return Err("macro material image sizes do not match base color".into());
    }
    rgba_size(micro_png, 64..=1024, true)?;
    payload.base_color_png = Some(base_png);
    payload.normal_png = Some(normal_png);
    payload.orm_png = Some(orm_png);
    payload.micro_normal_png = Some(micro_png);
    if let Some(&index) = texture_ids.get(4) {
        let optics = decode_optics(png_bytes(doc, bin, index)?)?;
        if [optics.width, optics.height] != macro_size {
            return Err("Optics V1 size does not match base color".into());
        }
        payload.optics = Some(optics);
    }
    Ok(payload)
}

#[cfg(test)]
mod tests;
