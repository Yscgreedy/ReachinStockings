//! Optional optical overrides keyed by industrial component and material.
use crate::industrial::IndustrialSpec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Measured,
    Derived,
    Example,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerOptics {
    pub component: usize,
    pub material: String,
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ior: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    /// Beer coefficient in inverse millimetres, linear RGB channels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption_per_mm: Option<[f32; 3]>,
    /// Linear sRGB transmission tint over one normal chord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_linear: Option<[f32; 3]>,
}

pub fn validate(spec: &IndustrialSpec, entries: &[LayerOptics]) -> Result<(), String> {
    for (i, e) in entries.iter().enumerate() {
        let key = e.component;
        if spec
            .components
            .get(key)
            .is_none_or(|c| c.material != e.material)
            || entries[..i].iter().any(|other| other.component == key)
        {
            return Err(format!(
                "layer_optics[{i}] duplicate or stale component {key}"
            ));
        }
        if e.ior.is_some_and(|x| !(1.0..=10.).contains(&x))
            || e.roughness.is_some_and(|x| !(0.0..=1.).contains(&x))
            || e.absorption_per_mm
                .is_some_and(|a| a.iter().any(|v| !(0.0..=1e6).contains(v)))
            || e.color_linear
                .is_some_and(|a| a.iter().any(|v| !(0.0..=1.).contains(v)))
        {
            return Err(format!("layer_optics[{i}] coefficient out of range"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::Recipe;
    use serde_json::json;
    #[test]
    fn strict_identity_and_roundtrip() {
        let r = Recipe {
            industrial: crate::industrial::IndustrialSpec::parse(include_str!(
                "../../../docs/industrial-v1.json"
            ))
            .unwrap(),
            ..Recipe::default()
        };
        let mut doc = serde_json::to_value(&r).unwrap();
        assert!(doc.get("layer_optics").is_none());
        let entry = json!({"component":0,"material":"PU","source":"example","ior":1.6});
        doc["layer_optics"] = json!([entry]);
        let edited = Recipe::from_json(&doc.to_string()).unwrap();
        assert_eq!(edited.industrial, r.industrial);
        assert_eq!(
            Recipe::from_json(&edited.to_json_pretty().unwrap()).unwrap(),
            edited
        );
        for (k, v) in [
            ("component", json!(2)),
            ("material", json!("PA66")),
            ("source", json!("unknown")),
            ("ior", json!(0.9)),
            ("color_linear", json!([255, 0, 0])),
            ("roughness", json!(1.1)),
            ("absorption_per_mm", json!([0, -1, 0])),
            ("color_srgb", json!([1, 1, 1])),
        ] {
            let mut bad = doc.clone();
            bad["layer_optics"][0][k] = v;
            assert!(Recipe::from_json(&bad.to_string()).is_err(), "{k}");
        }
        doc["layer_optics"] = json!([entry, entry]);
        assert!(Recipe::from_json(&doc.to_string()).is_err());
    }
}
