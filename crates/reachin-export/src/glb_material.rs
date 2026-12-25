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

fn tangent_space(explicit: bool) -> Value {
    json!({
        "basis": if explicit { "explicit_mikktspace_core_uv" } else { "unavailable" },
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
        "direction_basis": tangent_space(explicit_tangents),
    });
}

pub(crate) fn accessory(material: &mut Value, pbr: &OpenPbrSurface) {
    material["extras"][KEY] = json!({
        "schema_version": SCHEMA_VERSION,
        "role": "accessory",
        "openpbr_surface": pbr,
        "stocking_optics": {"mode": "not_applicable"},
        "texture_bindings": {},
        "direction_basis": tangent_space(true),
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
    {
        return Err("Optics V1 must be bounded, untagged linear RGB8".into());
    }
    let mut pixels_rgb = vec![0; reader.output_buffer_size()];
    let output = reader
        .next_frame(&mut pixels_rgb)
        .map_err(|e| format!("Optics V1 PNG: {e}"))?;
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

fn no_null(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Array(values) => values.iter().all(no_null),
        Value::Object(values) => values.values().all(no_null),
        _ => true,
    }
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
            let accessor_exists = |name| {
                uint(&attributes[name]).is_some_and(|n| doc["accessors"][n].is_object())
            };
            if stocking && !accessor_exists("TEXCOORD_0") {
                return Err("Optics V1 binding needs TEXCOORD_0");
            }
            tangents &= accessor_exists("NORMAL") && accessor_exists("TANGENT");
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
    if !no_null(&serde_json::to_value(&surface).map_err(|e| e.to_string())?) {
        return Err("non-finite OpenPBR surface".into());
    }

    let role = data["role"].as_str();
    let stocking = match role {
        Some("stocking") => true,
        Some("accessory") => false,
        _ => return Err("invalid material role".into()),
    };
    if data["direction_basis"]
        != tangent_space(explicit_tangent_basis(doc, material_index, stocking)?)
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

    let industrial = &data["industrial"];
    if industrial["version"] != 1
        || !matches!(industrial["fabric_source"].as_str(), Some("nominal" | "measured"))
        || !matches!(industrial["covering"].as_str(), Some("Plain" | "SCY" | "DCY" | "ACY"))
        || ![
            "wales_per_cm",
            "courses_per_cm",
            "loop_length_mm",
            "relaxed_circumference_mm",
            "relaxed_length_mm",
        ]
        .iter()
        .all(|&field| industrial[field].as_f64().is_some_and(|v| v > 0.0))
        || !industrial["derived"].is_object()
    {
        return Err("invalid industrial material metadata".into());
    }
    let normals = &data["normals"];
    if normals["macro_y"] != "positive"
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
        if item["transfer"] != transfer || item["tex_coord"] != 0 {
            return Err("invalid texture transfer or UV channel");
        }
        uint(&item["texture"]).ok_or("invalid texture index")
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
    if optics["static_alpha"] != "base_color.a" {
        return Err("missing baked alpha fallback".into());
    }
    match optics["mode"].as_str() {
        Some("v1") => {
            let mut expected = optics_descriptor();
            expected["mode"] = json!("v1");
            expected["static_alpha"] = json!("base_color.a");
            if optics != &expected || payload.surface.stocking_ext.fresnel_beta < 0.0 {
                return Err("invalid Optics V1 metadata".into());
            }
            let index = texture("optics", "linear")?;
            if !valid_sampler(index, 33071) {
                return Err("invalid Optics V1 sampling".into());
            }
            texture_ids.push(index);
        }
        Some("static_alpha_only")
            if bindings.get("optics").is_none()
                && optics == &json!({"mode": "static_alpha_only", "static_alpha": "base_color.a"}) =>
        {}
        _ => return Err("unknown stocking opacity mode".into()),
    }
    let mut images = Vec::with_capacity(texture_ids.len());
    for &index in &texture_ids {
        images.push(uint(&doc["textures"][index]["source"]).ok_or("missing embedded image")?);
    }
    images.sort_unstable();
    if images.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("material texture bindings reuse incompatible image roles".into());
    }

    payload.base_color_png = Some(png_bytes(doc, bin, base)?);
    payload.normal_png = Some(png_bytes(doc, bin, normal)?);
    payload.orm_png = Some(png_bytes(doc, bin, orm)?);
    payload.micro_normal_png = Some(png_bytes(doc, bin, micro)?);
    if let Some(&index) = texture_ids.get(4) {
        payload.optics = Some(decode_optics(png_bytes(doc, bin, index)?)?);
    }
    Ok(payload)
}

#[cfg(test)]
mod tests;
