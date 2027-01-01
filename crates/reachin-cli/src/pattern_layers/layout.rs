use reachin_core::pattern_layer::{AddressMode, PatternLayers};
use serde::{Deserialize, Deserializer};

/// Omitted fields preserve the existing layout; explicit JSON null is an error.
fn present<'de, D, T>(input: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(input).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutPatch {
    #[serde(default, deserialize_with = "present")]
    offset: Option<[f64; 2]>,
    #[serde(default, deserialize_with = "present")]
    scale: Option<[f64; 2]>,
    #[serde(default, deserialize_with = "present")]
    rotation_deg: Option<f64>,
    #[serde(default, deserialize_with = "present")]
    mirror_u: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    mirror_v: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    address: Option<[AddressMode; 2]>,
}

pub(super) fn apply(doc: &mut PatternLayers, id: &str, input: &str) -> Result<(), String> {
    // A separate bounded named object, not a generic JSON/document mutation.
    if input.len() > 1024 || !input.trim_start().starts_with('{') {
        return Err("layout patch must be a JSON object of at most 1024 bytes".into());
    }
    let LayoutPatch {
        offset,
        scale,
        rotation_deg,
        mirror_u,
        mirror_v,
        address,
    } = serde_json::from_str(input).map_err(|e| format!("invalid layout patch: {e}"))?;
    if offset.is_none()
        && scale.is_none()
        && rotation_deg.is_none()
        && mirror_u.is_none()
        && mirror_v.is_none()
        && address.is_none()
    {
        return Err("layout patch must set at least one field".into());
    }
    let mut layers = doc.layers().to_vec();
    let layer = layers
        .iter_mut()
        .find(|layer| layer.id == id)
        .ok_or_else(|| format!("unknown layout layer {id:?}"))?;
    let t = &mut layer.transform;
    t.offset = offset.unwrap_or(t.offset);
    t.scale = scale.unwrap_or(t.scale);
    t.rotation_deg = rotation_deg.unwrap_or(t.rotation_deg);
    t.mirror_u = mirror_u.unwrap_or(t.mirror_u);
    t.mirror_v = mirror_v.unwrap_or(t.mirror_v);
    t.address = address.unwrap_or(t.address);
    doc.replace_content(doc.assets().to_vec(), layers)
}
