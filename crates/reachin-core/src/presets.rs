use crate::recipe::{
    CutType, LightingPreset, Recipe, StockingSilhouette, StyleParams, StyleProfile,
    TextileParams, WeaveType,
};

/// Built-in preset metadata & factory.
#[derive(Debug, Clone, Copy)]
pub struct PresetDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub const PRESETS: [PresetDescriptor; 9] = [
    PresetDescriptor {
        id: "sheer_20d_black",
        label: "20D Sheer",
        description: "Classic 20D sheer black thigh-high nylon with a solid welt",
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
    PresetDescriptor {
        id: "sheer_nude_10d",
        label: "10D Nude",
        description: "Invisible ultra-sheer 10D nude pantyhose blending seamlessly with natural skin",
    },
    PresetDescriptor {
        id: "white_lace_bridal",
        label: "25D Ivory",
        description: "Sheer ivory-white 25D thigh-high with a wide solid welt",
    },
    PresetDescriptor {
        id: "jk_striped_overknee",
        label: "65D Ribbed",
        description: "65D micro-rib over-knee stocking with AnimeKey lighting",
    },
    PresetDescriptor {
        id: "ripped_fishnet_punk",
        label: "95D Fishnet",
        description: "95D diamond fishnet thigh-high with DramaticDark lighting",
    },
];

pub fn preset_names() -> Vec<&'static str> {
    PRESETS.iter().map(|p| p.id).collect()
}

pub fn find_preset(id: &str) -> Option<Recipe> {
    let mut recipe = find_preset_with_nominal_cut(id)?;
    let cut = recipe.silhouette.cut_type;
    if matches!(cut, CutType::ThighHigh | CutType::Pantyhose) {
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
    }
    Some(recipe)
}

/// Original nominal preset cuts for explicitly selected external or procedural bodies.
pub fn find_preset_with_nominal_cut(id: &str) -> Option<Recipe> {
    let mut recipe = match id {
        "sheer_20d_black" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::ThighHigh,
                s_end: 0.78,
                welt_height: 0.068,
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
        "sheer_nude_10d" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::Pantyhose,
                s_end: 1.0,
                thigh_squish: 0.0,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 10.0,
                base_color: [0.76, 0.56, 0.44],
                weave_type: WeaveType::PlainSheerNylon,
                micro_scale: 68.0,
                sheen: 0.42,
                oiliness: 0.32,
                stretch_power: 1.45,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::PhotorealPbr,
                rim_strength: 0.28,
                ..Default::default()
            },
            ..Default::default()
        },
        "white_lace_bridal" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::ThighHigh,
                s_end: 0.77,
                welt_height: 0.075,
                thigh_squish: 0.36,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 25.0,
                base_color: [0.88, 0.85, 0.82],
                weave_type: WeaveType::PlainSheerNylon,
                micro_scale: 56.0,
                sheen: 0.52,
                oiliness: 0.18,
                stretch_power: 1.3,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::PhotorealPbr,
                rim_strength: 0.38,
                ..Default::default()
            },
            ..Default::default()
        },
        "jk_striped_overknee" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::OverKnee,
                s_end: 0.64,
                welt_height: 0.055,
                thigh_squish: 0.50,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 65.0,
                base_color: [0.06, 0.068, 0.11],
                weave_type: WeaveType::MicroRib,
                micro_scale: 42.0,
                sheen: 0.45,
                oiliness: 0.25,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::AnimeNpr,
                lighting: LightingPreset::AnimeKey,
                npr_steps: 3.0,
                stylized_highlight_width: 0.20,
                rim_strength: 0.58,
                ..Default::default()
            },
            ..Default::default()
        },
        "ripped_fishnet_punk" => Recipe {
            silhouette: StockingSilhouette {
                cut_type: CutType::ThighHigh,
                s_end: 0.78,
                welt_height: 0.062,
                thigh_squish: 0.58,
                ..Default::default()
            },
            textile: TextileParams {
                denier: 95.0,
                base_color: [0.035, 0.032, 0.04],
                weave_type: WeaveType::Fishnet,
                micro_scale: 24.0,
                sheen: 0.32,
                oiliness: 0.18,
                stretch_power: 1.0,
                ..Default::default()
            },
            style: StyleParams {
                profile: StyleProfile::PhotorealPbr,
                lighting: LightingPreset::DramaticDark,
                rim_strength: 0.55,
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
    use crate::{GarmentCutTemplate, PatternType};
    use std::collections::HashSet;

    #[test]
    fn all_presets_load_and_roundtrip() {
        for p in PRESETS {
            let r = find_preset(p.id).expect("preset must exist");
            let j = r.to_json_pretty().expect("serialize");
            let back = Recipe::from_json(&j).expect("deserialize");
            assert_eq!(r, back);
        }
    }

    #[test]
    fn preset_ids_are_unique_and_complete() {
        let ids: HashSet<&str> = preset_names().into_iter().collect();
        assert_eq!(ids.len(), PRESETS.len());
        assert_eq!(PRESETS.len(), 9);
        for expected in [
            "sheer_20d_black",
            "glossy_oil_15d",
            "fishnet_thigh_high",
            "anime_jk_overknee",
            "velvet_120d_matte",
            "sheer_nude_10d",
            "white_lace_bridal",
            "jk_striped_overknee",
            "ripped_fishnet_punk",
        ] {
            assert!(ids.contains(expected), "missing preset {expected}");
        }
        assert!(find_preset("does_not_exist").is_none());
    }


    #[test]
    fn defaults_and_presets_start_without_decoration() {
        assert!(!Recipe::default().has_legacy_decoration());
        for preset in PRESETS {
            let recipe = find_preset(preset.id).unwrap();
            assert!(!recipe.has_legacy_decoration(), "{}", preset.id);
            assert_eq!(recipe.textile.pattern, PatternType::None);
        }
    }

    #[test]
    fn bundled_preset_cuts_only_change_incompatible_nominal_heights() {
        for (id, nominal_end, bundled_end) in [
            ("sheer_20d_black", 0.78, 0.66),
            ("glossy_oil_15d", 1.0, 0.90),
            ("fishnet_thigh_high", 0.76, 0.66),
            ("anime_jk_overknee", 0.62, 0.62),
            ("velvet_120d_matte", 1.0, 0.90),
            ("sheer_nude_10d", 1.0, 0.90),
            ("white_lace_bridal", 0.77, 0.66),
            ("jk_striped_overknee", 0.64, 0.64),
            ("ripped_fishnet_punk", 0.78, 0.66),
        ] {
            let nominal = find_preset_with_nominal_cut(id).unwrap();
            let mut bundled = find_preset(id).unwrap();
            assert_eq!(nominal.silhouette.s_end, nominal_end, "{id}");
            assert_eq!(bundled.silhouette.s_end, bundled_end, "{id}");
            bundled.silhouette.s_end = nominal_end;
            assert_eq!(bundled, nominal, "{id} non-cut parameters");
        }
    }

    #[test]
    fn presets_keep_their_structural_and_material_characteristics() {
        let nude = find_preset("sheer_nude_10d").unwrap();
        assert_eq!(nude.silhouette.cut_type, CutType::Pantyhose);
        assert_eq!(nude.textile.denier, 10.0);

        let ivory = find_preset("white_lace_bridal").unwrap();
        assert_eq!(ivory.silhouette.cut_type, CutType::ThighHigh);
        assert!(ivory.silhouette.has_welt());
        assert_eq!(ivory.silhouette.welt_height, 0.075);
        assert_eq!(ivory.textile.base_color, [0.88, 0.85, 0.82]);
        assert!(ivory.textile.reinforced_toe && ivory.textile.reinforced_heel);

        let ribbed = find_preset("jk_striped_overknee").unwrap();
        assert_eq!(ribbed.silhouette.cut_type, CutType::OverKnee);
        assert_eq!(ribbed.textile.weave_type, WeaveType::MicroRib);
        assert_eq!(ribbed.textile.denier, 65.0);

        let fishnet = find_preset("ripped_fishnet_punk").unwrap();
        assert_eq!(fishnet.textile.weave_type, WeaveType::Fishnet);
        assert_eq!(fishnet.textile.denier, 95.0);
    }
}
