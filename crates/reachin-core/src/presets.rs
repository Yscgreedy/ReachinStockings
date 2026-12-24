use crate::covered::{Hand, Process};
use crate::industrial::{Covering, IndustrialSpec, Source, Unit, Yarn};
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

/// Explicit generation policy for a fresh design, never for deserializing a saved recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PresetGeneration {
    Legacy,
    #[default]
    Industrial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetCutDefaults {
    BundledCc0,
    Nominal,
}

/// Create a new user-facing design. The original preset factories and Recipe::default
/// remain the compatibility path for low-level callers and legacy fixtures.
pub fn create_design(
    preset: Option<&str>,
    cut_defaults: PresetCutDefaults,
    generation: PresetGeneration,
) -> Option<Recipe> {
    let mut recipe = match (preset, cut_defaults) {
        (Some(id), PresetCutDefaults::BundledCc0) => find_preset(id)?,
        (Some(id), PresetCutDefaults::Nominal) => find_preset_with_nominal_cut(id)?,
        (None, PresetCutDefaults::BundledCc0) => Recipe::default(),
        (None, PresetCutDefaults::Nominal) => Recipe::with_nominal_default_cut(),
    };
    if generation == PresetGeneration::Industrial {
        recipe.industrial = nominal_industrial_spec(preset);
    }
    Some(recipe)
}

/// Apply a new design on the already selected body, not on a replacement mannequin.
/// The preset chooses its cut; its relaxed reference dimensions do not scale with the body.
pub fn create_design_for_body(
    id: &str,
    current: &Recipe,
    generation: PresetGeneration,
) -> Option<Recipe> {
    let cut = if current.uses_bundled_cc0() {
        PresetCutDefaults::BundledCc0
    } else {
        PresetCutDefaults::Nominal
    };
    let mut recipe = create_design(Some(id), cut, generation)?;
    recipe.body_mesh_path = current.body_mesh_path.clone();
    recipe.body_mesh_required = current.body_mesh_required;
    recipe.body_input = current.body_input;
    recipe.pose = current.pose.clone();
    Some(recipe)
}

fn yarn(material: &str, linear_density: f64, unit: Unit, filaments: u32) -> Yarn {
    Yarn {
        material: material.to_owned(),
        linear_density,
        unit,
        filaments,
    }
}

fn nominal_scy(length: f64, core: Yarn, cover: Yarn, draft: f64, turns_per_m: f64) -> IndustrialSpec {
    IndustrialSpec {
        version: 1,
        filament_optics: false,
        tension: None,
        dynamics: None,
        fabric_source: Source::Nominal,
        covering: Covering::SCY,
        scy: Some(Process {
            draft,
            turns_per_m,
            hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            cover_kg_m3: 1140.0,
        }),
        dcy: None,
        acy: None,
        components: vec![core, cover],
        relaxed_circumference_mm: 240.0,
        relaxed_length_mm: length,
        wales_per_cm: 20.0,
        courses_per_cm: 36.0,
        loop_length_mm: 1.8,
        needle_count: None,
        cylinder_diameter_in: None,
    }
}

fn nominal_rib(length: f64, count_dtex: f64, filaments: u32) -> IndustrialSpec {
    IndustrialSpec {
        version: 1,
        filament_optics: false,
        tension: None,
        dynamics: None,
        fabric_source: Source::Nominal,
        covering: Covering::Plain,
        scy: None,
        dcy: None,
        acy: None,
        components: vec![yarn("PA", count_dtex, Unit::Dtex, filaments)],
        relaxed_circumference_mm: 240.0,
        relaxed_length_mm: length,
        wales_per_cm: 20.0,
        courses_per_cm: 30.0,
        loop_length_mm: 2.5,
        needle_count: None,
        cylinder_diameter_in: None,
    }
}

// Authored nominal references, not measurements or conversions from optical denier.
// Sources and sizing assumptions are listed in docs/INDUSTRIAL.md.
fn nominal_industrial_spec(preset: Option<&str>) -> Option<IndustrialSpec> {
    use Unit::{D, Dtex};
    Some(match preset {
        None | Some("sheer_20d_black") => {
            nominal_scy(600.0, yarn("PU", 18.0, D, 1), yarn("PA", 15.0, D, 10), 3.0, 1800.0)
        }
        Some("glossy_oil_15d") => {
            nominal_scy(800.0, yarn("PU", 20.0, Dtex, 1), yarn("PA6", 13.0, Dtex, 7), 2.9, 2000.0)
        }
        Some("sheer_nude_10d") => {
            nominal_scy(800.0, yarn("PU", 20.0, D, 1), yarn("PA6", 7.0, D, 5), 2.9, 2300.0)
        }
        Some("white_lace_bridal") => {
            nominal_scy(600.0, yarn("PU", 17.0, Dtex, 1), yarn("PA66", 20.0, D, 24), 3.0, 1800.0)
        }
        Some("anime_jk_overknee") => nominal_rib(540.0, 40.0, 40),
        Some("jk_striped_overknee") => nominal_rib(560.0, 60.0, 60),
        _ => return None,
    })
}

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
    fn fresh_generation_is_explicit_and_keeps_legacy_designs_unchanged() {
        use crate::{covered::Bundle, strain::Reference};
        let cases = [
            (None, Some((600.0, Covering::SCY, 10))),
            (Some("sheer_20d_black"), Some((600.0, Covering::SCY, 10))),
            (Some("glossy_oil_15d"), Some((800.0, Covering::SCY, 7))),
            (Some("fishnet_thigh_high"), None),
            (Some("anime_jk_overknee"), Some((540.0, Covering::Plain, 40))),
            (Some("velvet_120d_matte"), None),
            (Some("sheer_nude_10d"), Some((800.0, Covering::SCY, 5))),
            (Some("white_lace_bridal"), Some((600.0, Covering::SCY, 24))),
            (Some("jk_striped_overknee"), Some((560.0, Covering::Plain, 60))),
            (Some("ripped_fishnet_punk"), None),
        ];
        for (id, expected) in cases {
            let mut nominal = None;
            for cut in [PresetCutDefaults::BundledCc0, PresetCutDefaults::Nominal] {
                let mut fresh = create_design(id, cut, PresetGeneration::Industrial).unwrap();
                let compatible = create_design(id, cut, PresetGeneration::Legacy).unwrap();
                let base = match (id, cut) {
                    (Some(id), PresetCutDefaults::BundledCc0) => find_preset(id).unwrap(),
                    (Some(id), PresetCutDefaults::Nominal) => find_preset_with_nominal_cut(id).unwrap(),
                    (None, PresetCutDefaults::BundledCc0) => Recipe::default(),
                    (None, PresetCutDefaults::Nominal) => Recipe::with_nominal_default_cut(),
                };
                assert_eq!(compatible, base);
                assert!(compatible.industrial.is_none());
                assert_eq!(
                    Recipe::from_json(&compatible.to_json_pretty().unwrap()).unwrap(),
                    compatible
                );

                if let Some((length, covering, filaments)) = expected {
                    let spec = fresh.industrial.as_ref().unwrap();
                    assert!(spec.validate().is_ok());
                    assert_eq!(spec.fabric_source, Source::Nominal);
                    assert_eq!(spec.covering, covering);
                    assert_eq!(spec.components.last().unwrap().filaments, filaments);
                    assert_eq!(spec.relaxed_circumference_mm, 240.0);
                    assert_eq!(spec.relaxed_length_mm, length);
                    assert_eq!(spec.wales_per_cm, 20.0);
                    assert!(spec.needle_count.is_none() && spec.cylinder_diameter_in.is_none());
                    assert!(spec.tension.is_none() && !spec.filament_optics);
                    let reference = Reference::from_recipe(&fresh).unwrap();
                    assert_eq!(reference.frequency[0], 480.0);
                    let [lo, hi] = fresh.silhouette.coverage_bounds();
                    let course_count = (length * spec.courses_per_cm / 10.0).round() as f32;
                    assert_eq!(reference.frequency[1], course_count / (hi - lo));
                    assert_eq!(Bundle::from_spec(spec).is_some(), covering == Covering::SCY);
                    assert_eq!(
                        Recipe::from_json(&fresh.to_json_pretty().unwrap()).unwrap(),
                        fresh
                    );
                } else {
                    assert!(fresh.industrial.is_none());
                    assert!(Reference::from_recipe(&fresh).is_none());
                }

                let spec = fresh.industrial.take();
                // Selecting a different body cut does not manufacture a different relaxed fabric.
                if cut == PresetCutDefaults::BundledCc0 {
                    nominal = spec;
                } else {
                    assert_eq!(spec, nominal);
                }
                assert_eq!(fresh, compatible);
                assert_eq!(fresh.to_json_pretty().unwrap(), compatible.to_json_pretty().unwrap());
            }
        }
        assert!(create_design(Some("invalid"), PresetCutDefaults::BundledCc0, PresetGeneration::Industrial).is_none());
    }

    #[test]
    fn fresh_preset_keeps_selected_mannequin_and_pose_without_scaling_reference() {
        use crate::{BodyInputOrientation, BodyInputUnits, ExternalBodyInput};
        let mut current = Recipe {
            body_mesh_path: Some("chosen.glb".into()),
            body_mesh_required: true,
            body_input: Some(ExternalBodyInput {
                orientation: BodyInputOrientation::ZUpPositiveY,
                units: BodyInputUnits::Mm,
            }),
            ..Recipe::default()
        };
        current.pose.knee_bend = 0.4;
        let chosen = create_design_for_body("sheer_20d_black", &current, PresetGeneration::Industrial).unwrap();
        assert_eq!(chosen.body_mesh_path, current.body_mesh_path);
        assert_eq!(chosen.body_mesh_required, current.body_mesh_required);
        assert_eq!(chosen.body_input, current.body_input);
        assert_eq!(chosen.pose, current.pose);
        assert_eq!(chosen.silhouette.s_end, 0.78);
        let bundled = create_design_for_body("sheer_20d_black", &Recipe::default(), PresetGeneration::Industrial).unwrap();
        assert_eq!(bundled.silhouette.s_end, 0.66);
        assert_eq!(chosen.industrial, bundled.industrial);
        current.body_mesh_path = None;
        let pending = create_design_for_body("sheer_20d_black", &current, PresetGeneration::Industrial).unwrap();
        assert!(pending.body_mesh_path.is_none() && pending.body_mesh_required);
        assert_eq!(pending.body_input, current.body_input);
        assert_eq!(pending.silhouette.s_end, 0.78);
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
