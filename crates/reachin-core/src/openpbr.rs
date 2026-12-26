//! Canonical OpenPBR 1.0 (MaterialX 1.39 `open_pbr_surface`) material IR.
//!
//! All ReachinStockings backends—real-time `wgpu` preview (`stocking.wgsl`),
//! MaterialX 1.39 `.mtlx` export, glTF 2.0 extensions (`KHR_materials_sheen`,
//! `KHR_materials_clearcoat`, `KHR_materials_anisotropy`), Blender 4.3+
//! Principled BSDF, UE5 Substrate/Custom HLSL, Unity, and Godot—compile from
//! this single deterministic parameter contract.

use serde::{Deserialize, Serialize};

use crate::accessory::{AccessoryMaterial, AccessoryMaterialPreset};
use crate::recipe::{Recipe, StyleProfile, WeaveType};

/// Domain-specific optical thickness extension layered underneath OpenPBR's
/// standard BRDF stack to model dynamic Denier × Stretch × Fresnel skin
/// bleed-through.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StockingOpticalExt {
    pub denier: f32,
    pub stretch_power: f32,
    pub fresnel_beta: f32,
    pub absorption_k: f32,
}

/// Standardized ASWF OpenPBR 1.0 (`open_pbr_surface`) material parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenPbrSurface {
    // Base layer
    pub base_weight: f32,
    pub base_color: [f32; 3],
    pub base_diffuse_roughness: f32,
    pub base_metalness: f32,

    // Specular layer (dielectric nylon / silk fiber lobe)
    pub specular_weight: f32,
    pub specular_color: [f32; 3],
    pub specular_roughness: f32,
    pub specular_roughness_anisotropy: f32,
    pub specular_ior: f32,

    // Coat layer (oil-shine / glossy finish / silicone stay-up band)
    pub coat_weight: f32,
    pub coat_color: [f32; 3],
    pub coat_roughness: f32,
    pub coat_roughness_anisotropy: f32,
    pub coat_ior: f32,
    pub coat_darkening: f32,

    // Fuzz layer (top micro-fiber velvet / nylon grazing sheen)
    pub fuzz_weight: f32,
    pub fuzz_color: [f32; 3],
    pub fuzz_roughness: f32,

    // Geometry modifiers
    pub geometry_thin_walled: bool,
    pub geometry_opacity: f32,

    // ReachinStockings domain optical extension
    pub stocking_ext: StockingOpticalExt,
}

impl OpenPbrSurface {
    /// Compile a deterministic [`Recipe`] into a physically grounded [`OpenPbrSurface`].
    pub fn from_recipe(recipe: &Recipe) -> Self {
        let tex = &recipe.textile;
        let oil = tex.oiliness.clamp(0.0, 1.0);
        let sheen = tex.sheen.clamp(0.0, 1.0);
        let denier = tex.denier.clamp(5.0, 180.0);
        let base_color = [
            tex.base_color[0].clamp(0.0, 1.0),
            tex.base_color[1].clamp(0.0, 1.0),
            tex.base_color[2].clamp(0.0, 1.0),
        ];

        // Lift fuzz tint gently toward neutral warm fiber sheen.
        let fuzz_color = [
            (base_color[0] * 0.45 + 0.55 * 0.88).clamp(0.0, 1.0),
            (base_color[1] * 0.45 + 0.55 * 0.84).clamp(0.0, 1.0),
            (base_color[2] * 0.45 + 0.55 * 0.87).clamp(0.0, 1.0),
        ];

        let (
            base_diffuse_roughness,
            specular_roughness,
            specular_roughness_anisotropy,
            coat_weight,
            coat_roughness,
            coat_darkening,
            fuzz_weight,
            fuzz_roughness,
            absorption_k,
            fresnel_beta,
        ) = match tex.weave_type {
            WeaveType::PlainSheerNylon => (
                0.45,
                (0.42 - 0.28 * oil).clamp(0.08, 0.90),
                0.65,
                (oil * 0.85).clamp(0.0, 1.0),
                (0.30 - 0.22 * oil).clamp(0.04, 0.65),
                (0.35 + 0.45 * oil).clamp(0.0, 1.0),
                (sheen * 0.55).clamp(0.0, 1.0),
                0.52,
                0.030,
                1.05,
            ),
            WeaveType::MicroRib => (
                0.62,
                (0.46 - 0.24 * oil).clamp(0.10, 0.90),
                0.78,
                (oil * 0.65).clamp(0.0, 1.0),
                (0.34 - 0.20 * oil).clamp(0.06, 0.68),
                (0.30 + 0.40 * oil).clamp(0.0, 1.0),
                (sheen * 0.62).clamp(0.0, 1.0),
                0.58,
                0.034,
                1.10,
            ),
            WeaveType::Fishnet => (
                0.50,
                (0.48 - 0.16 * oil).clamp(0.12, 0.90),
                0.42,
                (oil * 0.40).clamp(0.0, 1.0),
                (0.32 - 0.16 * oil).clamp(0.08, 0.70),
                (0.20 + 0.35 * oil).clamp(0.0, 1.0),
                (sheen * 0.35).clamp(0.0, 1.0),
                0.60,
                0.042,
                0.95,
            ),
            WeaveType::OpaqueVelvet => (
                0.85,
                (0.64 - 0.16 * oil).clamp(0.28, 0.95),
                0.18,
                (oil * 0.25).clamp(0.0, 1.0),
                (0.42 - 0.14 * oil).clamp(0.12, 0.78),
                0.20,
                (0.55 + sheen * 0.45).clamp(0.0, 1.0),
                0.72,
                0.044,
                1.15,
            ),
        };

        // Stylized / Anime profiles slightly tighten fuzz and boost crispness.
        let style_spec_scale = match recipe.style.profile {
            StyleProfile::PhotorealPbr => 1.0,
            StyleProfile::StylizedPbr => 0.92,
            StyleProfile::AnimeNpr => 0.85,
        };

        let opt = recipe.industrial.optical_profile();
        let effective_absorption_k = (absorption_k * opt.absorption_mult).clamp(0.015, 0.095);

        // Nominal mid-leg opacity estimate (static fallback for engines without dynamic Fresnel).
        let nominal_opacity = (1.0
            - (-effective_absorption_k * denier / 1.32_f32.powf(tex.stretch_power)).exp())
        .clamp(0.12, 0.99);

        Self {
            base_weight: 1.0,
            base_color,
            base_diffuse_roughness: (base_diffuse_roughness + opt.diffuse_bias).clamp(0.0, 1.0),
            base_metalness: 0.0,

            specular_weight: tex
                .specular_weight_override
                .filter(|value| (0.0..=1.0).contains(value))
                .unwrap_or(1.0),
            specular_color: [1.0, 1.0, 1.0],
            specular_roughness: tex
                .specular_roughness_override
                .filter(|value| (0.0..=1.0).contains(value))
                .unwrap_or_else(|| {
                    ((specular_roughness + opt.roughness_bias) * style_spec_scale).clamp(0.06, 0.95)
                }),
            specular_roughness_anisotropy: tex
                .specular_anisotropy_override
                .filter(|value| (0.0..=1.0).contains(value))
                .unwrap_or_else(|| (specular_roughness_anisotropy * opt.aniso_mult).clamp(0.05, 0.95)),
            specular_ior: opt.ior,

            coat_weight: tex
                .coat_weight_override
                .filter(|value| (0.0..=1.0).contains(value))
                .unwrap_or(coat_weight),
            coat_color: [1.0, 1.0, 1.0],
            coat_roughness: tex
                .coat_roughness_override
                .filter(|value| (0.0..=1.0).contains(value))
                .unwrap_or(coat_roughness),
            coat_roughness_anisotropy: 0.35,
            coat_ior: 1.50,
            coat_darkening,

            fuzz_weight: (fuzz_weight * opt.fuzz_mult).clamp(0.0, 1.0),
            fuzz_color,
            fuzz_roughness,

            geometry_thin_walled: true,
            geometry_opacity: nominal_opacity,

            stocking_ext: StockingOpticalExt {
                denier,
                stretch_power: tex.stretch_power.clamp(0.2, 3.0),
                fresnel_beta,
                absorption_k: effective_absorption_k,
            },
        }
    }

    /// Compile an independent [`AccessoryMaterial`] into canonical OpenPBR 1.0.
    pub fn from_accessory_material(mat: &AccessoryMaterial, style: StyleProfile) -> Self {
        let base_color = mat.base_color.map(|c| c.clamp(0.0, 1.0));
        let metalness = mat.metalness.clamp(0.0, 1.0);
        let style_spec_scale = match style {
            StyleProfile::PhotorealPbr => 1.0,
            StyleProfile::StylizedPbr => 0.92,
            StyleProfile::AnimeNpr => 0.85,
        };
        let roughness = (mat.roughness.clamp(0.04, 1.0) * style_spec_scale).clamp(0.04, 1.0);
        let coat_weight = mat.coat_weight.clamp(0.0, 1.0);
        let fuzz_weight = mat.fuzz_weight.clamp(0.0, 1.0);
        let opacity = mat.opacity.clamp(0.05, 1.0);

        let fuzz_color = [
            (base_color[0] * 0.55 + 0.45 * 0.92).clamp(0.0, 1.0),
            (base_color[1] * 0.55 + 0.45 * 0.90).clamp(0.0, 1.0),
            (base_color[2] * 0.55 + 0.45 * 0.92).clamp(0.0, 1.0),
        ];
        let (aniso, spec_ior, coat_rough, coat_dark, fuzz_rough) = match mat.preset {
            AccessoryMaterialPreset::SilkSatin => (0.55, 1.54, 0.22, 0.30, 0.46),
            AccessoryMaterialPreset::Velvet => (0.20, 1.48, 0.45, 0.20, 0.72),
            AccessoryMaterialPreset::MatteLeather => (0.12, 1.52, 0.34, 0.38, 0.60),
            AccessoryMaterialPreset::PatentLeather => (0.08, 1.56, 0.08, 0.52, 0.45),
            AccessoryMaterialPreset::LaceRibbon => (0.30, 1.52, 0.40, 0.15, 0.62),
            AccessoryMaterialPreset::Gold
            | AccessoryMaterialPreset::Silver
            | AccessoryMaterialPreset::RoseGold
            | AccessoryMaterialPreset::Gunmetal => (0.18, 2.0, 0.10, 0.05, 0.40),
            AccessoryMaterialPreset::PearlGem => (0.10, 1.62, 0.08, 0.12, 0.35),
        };

        Self {
            base_weight: 1.0,
            base_color,
            base_diffuse_roughness: (0.25 + roughness * 0.55).clamp(0.0, 1.0),
            base_metalness: metalness,

            specular_weight: 1.0,
            specular_color: if metalness > 0.5 { base_color } else { [1.0, 1.0, 1.0] },
            specular_roughness: roughness,
            specular_roughness_anisotropy: aniso,
            specular_ior: spec_ior,

            coat_weight,
            coat_color: [1.0, 1.0, 1.0],
            coat_roughness: coat_rough,
            coat_roughness_anisotropy: 0.15,
            coat_ior: 1.50,
            coat_darkening: coat_dark,

            fuzz_weight,
            fuzz_color,
            fuzz_roughness: fuzz_rough,

            geometry_thin_walled: mat.is_lace(),
            geometry_opacity: opacity,

            stocking_ext: StockingOpticalExt {
                denier: 180.0,
                stretch_power: 1.0,
                fresnel_beta: 1.0,
                absorption_k: 0.05,
            },
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::{PRESETS, find_preset};

    #[test]
    fn base_coat_weight_override_changes_only_the_coat_weight() {
        let mut recipe = Recipe::default();
        for weave in WeaveType::ALL {
            recipe.textile.weave_type = weave;
            for style in StyleProfile::ALL {
                recipe.style.profile = style;
                for oil in [0.0, 0.25, 0.88, 1.0] {
                    recipe.textile.oiliness = oil;
                    recipe.textile.coat_weight_override = None;
                    let auto = OpenPbrSurface::from_recipe(&recipe);
                    for weight in [0.0, 0.25, 0.5, 1.0, auto.coat_weight] {
                        recipe.textile.coat_weight_override = Some(weight);
                        let mut expected = auto.clone();
                        expected.coat_weight = weight;
                        assert_eq!(OpenPbrSurface::from_recipe(&recipe), expected);
                    }
                    recipe.textile.coat_weight_override = None;
                    assert_eq!(OpenPbrSurface::from_recipe(&recipe), auto);
                }
            }
        }
        recipe.textile.coat_weight_override = Some(f32::NAN);
        assert!(OpenPbrSurface::from_recipe(&recipe).coat_weight.is_finite());
    }

    #[test]
    fn base_specular_roughness_override_changes_only_the_main_lobe_roughness() {
        let mut recipe = Recipe::default();
        for weave in WeaveType::ALL {
            recipe.textile.weave_type = weave;
            for style in StyleProfile::ALL {
                recipe.style.profile = style;
                for oil in [0.0, 0.25, 1.0] {
                    recipe.textile.oiliness = oil;
                    let auto = OpenPbrSurface::from_recipe(&recipe);
                    for value in [0.0, 0.2, 0.5, 0.8, 1.0] {
                        recipe.textile.specular_roughness_override = Some(value);
                        let mut expected = auto.clone();
                        expected.specular_roughness = value;
                        assert_eq!(OpenPbrSurface::from_recipe(&recipe), expected);
                    }
                    for invalid in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
                        recipe.textile.specular_roughness_override = Some(invalid);
                        assert_eq!(OpenPbrSurface::from_recipe(&recipe), auto);
                    }
                    recipe.textile.specular_roughness_override = None;
                }
            }
        }
    }

    #[test]
    fn independent_specular_weight_changes_no_other_openpbr_field() {
        let mut recipe = Recipe::default();
        for weave in WeaveType::ALL {
            recipe.textile.weave_type = weave;
            for style in StyleProfile::ALL {
                recipe.style.profile = style;
                recipe.textile.coat_weight_override = Some(0.4);
                recipe.textile.specular_roughness_override = Some(0.55);
                let auto = OpenPbrSurface::from_recipe(&recipe);
                for value in [0.0, 0.25, 0.5, 1.0] {
                    recipe.textile.specular_weight_override = Some(value);
                    let mut expected = auto.clone();
                    expected.specular_weight = value;
                    assert_eq!(OpenPbrSurface::from_recipe(&recipe), expected);
                }
                for invalid in [-0.1, 1.1, f32::INFINITY, f32::NAN] {
                    recipe.textile.specular_weight_override = Some(invalid);
                    assert_eq!(OpenPbrSurface::from_recipe(&recipe), auto);
                }
                recipe.textile.specular_weight_override = None;
            }
        }
    }

    #[test]
    fn independent_coat_roughness_changes_no_other_openpbr_field() {
        let mut recipe = Recipe::default();
        for weave in WeaveType::ALL {
            recipe.textile.weave_type = weave;
            for oil in [0.0, 0.25, 1.0] {
                recipe.textile.oiliness = oil;
                recipe.textile.specular_weight_override = Some(0.6);
                recipe.textile.specular_roughness_override = Some(0.55);
                recipe.textile.coat_weight_override = Some(0.3);
                let auto = OpenPbrSurface::from_recipe(&recipe);
                for value in [0.0, 0.2, 0.5, 0.8, 1.0] {
                    recipe.textile.coat_roughness_override = Some(value);
                    let mut expected = auto.clone();
                    expected.coat_roughness = value;
                    assert_eq!(OpenPbrSurface::from_recipe(&recipe), expected);
                }
                for invalid in [-0.1, 1.1, f32::INFINITY, f32::NAN] {
                    recipe.textile.coat_roughness_override = Some(invalid);
                    assert_eq!(OpenPbrSurface::from_recipe(&recipe), auto);
                }
                recipe.textile.coat_roughness_override = None;
            }
        }
    }

    #[test]
    fn independent_specular_anisotropy_changes_no_other_openpbr_field() {
        let mut recipe = Recipe::default();
        for weave in WeaveType::ALL {
            recipe.textile.weave_type = weave;
            for oil in [0.0, 0.25, 1.0] {
                recipe.textile.oiliness = oil;
                recipe.textile.specular_weight_override = Some(0.6);
                recipe.textile.specular_roughness_override = Some(0.55);
                recipe.textile.coat_weight_override = Some(0.3);
                recipe.textile.coat_roughness_override = Some(0.4);
                let auto = OpenPbrSurface::from_recipe(&recipe);
                for value in [0.0, 0.2, 0.5, 0.8, 1.0] {
                    recipe.textile.specular_anisotropy_override = Some(value);
                    let mut expected = auto.clone();
                    expected.specular_roughness_anisotropy = value;
                    assert_eq!(OpenPbrSurface::from_recipe(&recipe), expected);
                }
                for invalid in [-0.1, 1.1, f32::INFINITY, f32::NAN] {
                    recipe.textile.specular_anisotropy_override = Some(invalid);
                    assert_eq!(OpenPbrSurface::from_recipe(&recipe), auto);
                }
                recipe.textile.specular_anisotropy_override = None;
            }
        }
    }

    #[test]
    fn all_presets_compile_to_valid_openpbr_and_roundtrip() {
        for p in PRESETS {
            let recipe = find_preset(p.id).expect("preset exists");
            let mat = OpenPbrSurface::from_recipe(&recipe);

            assert!(mat.geometry_thin_walled);
            assert!((0.0..=1.0).contains(&mat.base_diffuse_roughness));
            assert!((0.0..=1.0).contains(&mat.specular_roughness));
            assert!((0.0..=1.0).contains(&mat.specular_roughness_anisotropy));
            assert!((1.0..=2.5).contains(&mat.specular_ior));
            assert!((0.0..=1.0).contains(&mat.coat_weight));
            assert!((0.0..=1.0).contains(&mat.coat_roughness));
            assert!((0.0..=1.0).contains(&mat.coat_darkening));
            assert!((0.0..=1.0).contains(&mat.fuzz_weight));
            assert!((0.0..=1.0).contains(&mat.fuzz_roughness));
            assert!((0.0..=1.0).contains(&mat.geometry_opacity));

            let json = mat.to_json_pretty().expect("serialize openpbr");
            let back: OpenPbrSurface = serde_json::from_str(&json).expect("deserialize openpbr");
            assert_eq!(mat, back);
        }
    }

    #[test]
    fn openpbr_reflects_industrial_polymer_and_covering() {
        let base = Recipe::default();
        let p_base = OpenPbrSurface::from_recipe(&base);

        let mut cotton = base.clone();
        cotton.industrial.components[1].material = "Cotton".into();
        let p_cotton = OpenPbrSurface::from_recipe(&cotton);
        assert!(p_cotton.specular_roughness > p_base.specular_roughness);
        assert!(p_cotton.base_diffuse_roughness > p_base.base_diffuse_roughness);
        assert!(p_cotton.fuzz_weight > p_base.fuzz_weight);

        let mut pet = base.clone();
        pet.industrial.components[1].material = "PET".into();
        let p_pet = OpenPbrSurface::from_recipe(&pet);
        assert!(p_pet.specular_ior > p_base.specular_ior);
        assert!(p_pet.specular_roughness < p_base.specular_roughness);
    }

    #[test]
    fn all_accessory_material_presets_compile_to_valid_openpbr() {
        for preset in AccessoryMaterialPreset::ALL {
            let mat = AccessoryMaterial::from_preset(preset);
            for style in StyleProfile::ALL {
                let pbr = OpenPbrSurface::from_accessory_material(&mat, style);
                assert!((0.0..=1.0).contains(&pbr.base_metalness));
                assert!((0.0..=1.0).contains(&pbr.specular_roughness));
                assert!((0.0..=1.0).contains(&pbr.coat_weight));
                assert!((0.0..=1.0).contains(&pbr.fuzz_weight));
                assert!((0.0..=1.0).contains(&pbr.geometry_opacity));
            }
        }
    }
}
