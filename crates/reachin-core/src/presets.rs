use crate::recipe::{CutType, Recipe, StockingSilhouette, StyleParams, StyleProfile, TextileParams, WeaveType};

/// Built-in preset metadata & factory.
#[derive(Debug, Clone, Copy)]
pub struct PresetDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub const PRESETS: [PresetDescriptor; 5] = [
    PresetDescriptor {
        id: "sheer_20d_black",
        label: "20D Sheer",
        description: "Classic 20D sheer black thigh-high nylon with scalloped lace welt & back seam",
    },
    PresetDescriptor {
        id: "glossy_oil_15d",
        label: "15D Glossy",
        description: "Ultra-sheer 15D oil-shine pantyhose with high specular anisotropy",
    },
    PresetDescriptor {
        id: "fishnet_thigh_high",
        label: "Fishnet",
        description: "Stretch-warped diamond fishnet thigh-high with thigh squish band",
    },
    PresetDescriptor {
        id: "anime_jk_overknee",
        label: "Anime OK",
        description: "Stylized NPR over-knee stocking with stepped Fresnel & sharp leg highlight",
    },
    PresetDescriptor {
        id: "velvet_120d_matte",
        label: "120D Velvet",
        description: "Opaque 120D matte velvet pantyhose with soft micro-fiber sheen",
    },
];

pub fn preset_names() -> Vec<&'static str> {
    PRESETS.iter().map(|p| p.id).collect()
}

pub fn find_preset(id: &str) -> Option<Recipe> {
    let mut recipe = match id {
        "sheer_20d_black" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::ThighHigh,
                s_end: 0.78,
                welt_height: 0.068,
                lace_welt: true,
                back_seam: true,
                thigh_squish: 0.38,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 20.0,
                base_color: [0.055, 0.05, 0.062],
                weave_type: WeaveType::PlainSheerNylon,
                micro_scale: 52.0,
                sheen: 0.45,
                oiliness: 0.25,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::PhotorealPbr,
                ..Default::default()
            },
            ..Default::default()
        },
        "glossy_oil_15d" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::Pantyhose,
                s_end: 1.0,
                lace_welt: false,
                back_seam: false,
                thigh_squish: 0.0,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 15.0,
                base_color: [0.075, 0.058, 0.052],
                weave_type: WeaveType::PlainSheerNylon,
                micro_scale: 64.0,
                sheen: 0.65,
                oiliness: 0.88,
                stretch_power: 1.5,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::PhotorealPbr,
                rim_strength: 0.42,
                ..Default::default()
            },
            ..Default::default()
        },
        "fishnet_thigh_high" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::ThighHigh,
                s_end: 0.76,
                welt_height: 0.06,
                lace_welt: true,
                back_seam: false,
                thigh_squish: 0.55,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 85.0,
                base_color: [0.04, 0.038, 0.045],
                weave_type: WeaveType::Fishnet,
                micro_scale: 24.0,
                sheen: 0.35,
                oiliness: 0.12,
                stretch_power: 1.0,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::PhotorealPbr,
                ..Default::default()
            },
            ..Default::default()
        },
        "anime_jk_overknee" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::OverKnee,
                s_end: 0.62,
                welt_height: 0.045,
                lace_welt: false,
                back_seam: false,
                thigh_squish: 0.48,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 48.0,
                base_color: [0.08, 0.085, 0.14],
                weave_type: WeaveType::MicroRib,
                micro_scale: 38.0,
                sheen: 0.5,
                oiliness: 0.3,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::AnimeNpr,
                npr_steps: 3.0,
                stylized_highlight_width: 0.18,
                rim_strength: 0.52,
                ..Default::default()
            },
            ..Default::default()
        },
        "velvet_120d_matte" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::Pantyhose,
                s_end: 1.0,
                lace_welt: false,
                back_seam: true,
                thigh_squish: 0.0,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 120.0,
                base_color: [0.09, 0.06, 0.07],
                weave_type: WeaveType::OpaqueVelvet,
                micro_scale: 72.0,
                sheen: 0.68,
                oiliness: 0.04,
                stretch_power: 1.15,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::StylizedPbr,
                stylized_highlight_width: 0.28,
                rim_strength: 0.45,
                ..Default::default()
            },
            ..Default::default()
        },
        _ => return None,
    };
    recipe.sanitize();
    Some(recipe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_load_and_roundtrip() {
        for p in PRESETS {
            let r = find_preset(p.id).expect("preset must exist");
            let j = r.to_json_pretty().expect("serialize");
            let back = Recipe::from_json(&j).expect("deserialize");
            assert_eq!(r, back);
        }
    }
}
