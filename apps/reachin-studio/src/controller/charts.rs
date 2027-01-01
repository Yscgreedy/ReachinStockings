//! Pure-Rust derived KPI, OpenPBR IR, color conversion, and 2D chart DTOs
//! (zero NSH / UI framework dependencies).

use std::f32::consts::TAU;

use reachin_core::{
    OpenPbrSurface, Recipe,
    covered::Bundle,
    dynamics::DynamicConfig,
    industrial::{Covering, IndustrialSpec},
    tension::Profile,
};
use serde::{Deserialize, Serialize};

/// Display sRGB byte conversion while keeping recipe/shading colors linear.
pub fn srgb_byte(linear: f32) -> u8 {
    let v = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (255.0 * v).round() as u8
}

pub fn linear_channel(byte: f32) -> f32 {
    let v = byte.round() / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub fn srgb_hex(linear: [f32; 3]) -> u32 {
    let [r, g, b] = linear.map(srgb_byte);
    u32::from_be_bytes([0, r, g, b])
}

pub fn color_close(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02 && (a[2] - b[2]).abs() < 0.02
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndustrialUiMeta {
    pub component_summaries: Vec<String>,
    pub component_densities: Vec<f64>,
    pub covering_count: usize,
    pub has_needle_count: bool,
    pub machine_gauge_label: String,
    pub dynamics_maxima: [f64; 3],
    pub dynamics_defaults: [f32; 3],
    pub tension_defaults: [f32; 8],
}

impl IndustrialUiMeta {
    pub fn from_draft(draft: &crate::industrial::Draft) -> Self {
        let covering_count = draft.covering.count();
        let d = DynamicConfig::default();
        let profile = Profile::default();
        let dynamics_maxima = [
            DynamicConfig::FRICTION_MAX,
            DynamicConfig::BENDING_STIFFNESS_MAX,
            DynamicConfig::DAMPING_MAX,
        ];
        let dynamics_defaults = [d.friction, d.bending_stiffness, d.damping];
        let tension_defaults = [
            profile.stiffness_scale[0],
            profile.stiffness_scale[1],
            profile.previous_peak[0],
            profile.previous_peak[1],
            profile.coupling_n_m,
            profile.half_response_n_m,
            profile.shear_n_m,
            profile.poisson,
        ];
        match draft.parse() {
            Ok(spec) => {
                let g = spec
                    .machine_gauge()
                    .map_or_else(|| "—".to_owned(), |v| format!("{v:.1} 针/in"));
                let w = spec
                    .derived_wales_per_cm()
                    .map_or_else(|| "—".to_owned(), |v| format!("{v:.1} /cm"));
                Self {
                    component_summaries: spec.components.iter().map(|y| y.summary()).collect(),
                    component_densities: spec.components.iter().map(|y| y.linear_density).collect(),
                    covering_count,
                    has_needle_count: spec.needle_count.is_some(),
                    machine_gauge_label: format!("{g} · {w}"),
                    dynamics_maxima,
                    dynamics_defaults,
                    tension_defaults,
                }
            }
            Err(_) => Self {
                component_summaries: Vec::new(),
                component_densities: Vec::new(),
                covering_count,
                has_needle_count: false,
                machine_gauge_label: "—".to_owned(),
                dynamics_maxima,
                dynamics_defaults,
                tension_defaults,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricKpiSnapshot {
    pub finished_denier: Option<f64>,
    pub finished_denier_label: String,
    pub outer_dpf: Option<f32>,
    pub outer_dpf_label: String,
    pub areal_density_gsm: f32,
    pub areal_density_label: String,
    pub cover_factor: f32,
    pub cover_factor_label: String,
    pub specular_ior: f32,
    pub specular_ior_label: String,
}

impl MetricKpiSnapshot {
    pub fn from_recipe(recipe: &Recipe) -> Self {
        let spec = &recipe.industrial;
        // Report the modeled density, not the optical recipe's [5, 180] clamp.
        let finished_denier = if spec.covering == Covering::Plain {
            spec.components.first().map(|y| y.denier())
        } else {
            Bundle::from_spec(spec).map(|b| b.finished_denier())
        }
        .filter(|d| d.is_finite() && *d > 0.0);
        let outer_dpf = spec.outer_dpf();
        let areal_density_gsm = spec.areal_density_gsm();
        let cover_factor = spec.cover_factor();
        let specular_ior = OpenPbrSurface::from_recipe(recipe).specular_ior;

        Self {
            finished_denier,
            finished_denier_label: finished_denier.map_or("—".into(), |d| format!("{d:.1}")),
            outer_dpf,
            outer_dpf_label: outer_dpf.map_or("—".into(), |d| format!("{d:.2}")),
            areal_density_gsm,
            areal_density_label: format!("{areal_density_gsm:.0}g"),
            cover_factor,
            cover_factor_label: format!("{cover_factor:.2}"),
            specular_ior,
            specular_ior_label: format!("{specular_ior:.2}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenPbrSnapshot {
    pub base_diffuse_roughness: f32,
    pub specular_roughness: f32,
    pub specular_weight: f32,
    pub specular_roughness_anisotropy: f32,
    pub coat_weight: f32,
    pub coat_roughness: f32,
    pub axis_rotation_half_turns: f32,
    pub micro_normal_gain: f32,
    pub roughness_variation: f32,
    pub coat_darkening: f32,
    pub fuzz_weight: f32,
    pub fuzz_roughness: f32,
    pub specular_ior: f32,
    pub geometry_thin_walled: bool,
    pub geometry_opacity: f32,
    pub absorption_k: f32,
    pub fresnel_beta: f32,
}

impl OpenPbrSnapshot {
    pub fn from_recipe(recipe: &Recipe) -> Self {
        let m = OpenPbrSurface::from_recipe(recipe);
        Self {
            base_diffuse_roughness: m.base_diffuse_roughness,
            specular_roughness: m.specular_roughness,
            specular_weight: m.specular_weight,
            specular_roughness_anisotropy: m.specular_roughness_anisotropy,
            coat_weight: m.coat_weight,
            coat_roughness: m.coat_roughness,
            axis_rotation_half_turns: recipe.textile.axis_rotation_radians() / std::f32::consts::PI,
            micro_normal_gain: recipe.textile.micro_normal_gain(),
            roughness_variation: recipe.textile.roughness_variation(),
            coat_darkening: m.coat_darkening,
            fuzz_weight: m.fuzz_weight,
            fuzz_roughness: m.fuzz_roughness,
            specular_ior: m.specular_ior,
            geometry_thin_walled: m.geometry_thin_walled,
            geometry_opacity: m.geometry_opacity,
            absorption_k: m.stocking_ext.absorption_k,
            fresnel_beta: m.stocking_ext.fresnel_beta,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct YarnCircle {
    /// Center X normalized to the chart reference radius (`[-1, 1]`).
    pub x_norm: f32,
    /// Center Y normalized to the chart reference radius (`[-1, 1]`).
    pub y_norm: f32,
    /// Filament radius normalized to the chart reference radius.
    pub r_norm: f32,
    pub material: String,
    /// `0` for core/plain filament, `1` for inner/single cover, `2` for outer cover.
    pub layer_index: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct YarnCrossSectionData {
    pub covering: Covering,
    pub mode_label: String,
    pub summary: String,
    pub summary_lines: Vec<String>,
    pub is_covered_bundle: bool,
    pub circles: Vec<YarnCircle>,
}

pub fn yarn_cross_section_summary(spec: &IndustrialSpec) -> String {
    let Some(first) = spec.components.first() else {
        return "—".into();
    };
    if spec.covering == Covering::Plain {
        return format!(
            "单组 {:.2} D · {}F · {:.2} DPF\n{}",
            first.denier(),
            first.filaments,
            first.dpf(),
            first.material
        );
    }
    let Some(bundle) = Bundle::from_spec(spec) else {
        return format!("未提供 {:?} 包覆工艺；无包覆成纱估算", spec.covering);
    };

    let process = match (spec.covering, bundle.layers.as_slice()) {
        (Covering::SCY, [layer]) => format!("1× 螺距估算 {:.3} mm", layer.pitch(1.0)),
        (Covering::DCY, [inner, outer]) => format!(
            "1× 内 / 外螺距估算 {:.3} / {:.3} mm",
            inner.pitch(1.0),
            outer.pitch(1.0)
        ),
        (Covering::ACY, [layer]) => format!("网络点（输入）{}/m", layer.nips_per_m),
        _ => return "包覆工艺不可用".into(),
    };
    let outer_count = spec.components.last().map_or(0, |y| y.filaments);
    format!(
        "成纱估算 {:.2} D\n{process}\n外层单丝 {outer_count}F · {} 层",
        bundle.finished_denier(),
        bundle.layers.len()
    )
}

pub fn yarn_cross_section_data(spec: &IndustrialSpec) -> YarnCrossSectionData {
    let mode_label = match spec.covering {
        Covering::Plain => "无包覆 Plain",
        Covering::SCY => "单包覆 SCY",
        Covering::DCY => "双包覆 DCY",
        Covering::ACY => "空气包覆 ACY",
    }
    .to_owned();
    let summary = yarn_cross_section_summary(spec);
    let summary_lines = summary.lines().map(str::to_owned).collect();

    let mut circles = Vec::new();
    let mut is_covered_bundle = false;

    if let Some(bundle) = Bundle::from_spec(spec) {
        is_covered_bundle = true;
        let mut env_r = bundle.core_radius;
        for layer in &bundle.layers {
            for f in &layer.fibers {
                env_r = env_r.max(f.radius() + layer.filament_radius);
            }
        }
        let inv_env = if env_r > 1e-6 {
            1.0 / env_r as f32
        } else {
            1.0 / 40.0
        };
        circles.push(YarnCircle {
            x_norm: 0.0,
            y_norm: 0.0,
            r_norm: bundle.core_radius as f32 * inv_env,
            material: spec
                .components
                .first()
                .map(|y| y.material.clone())
                .unwrap_or_else(|| "PU".to_owned()),
            layer_index: 0,
        });
        for (li, layer) in bundle.layers.iter().enumerate() {
            let mat = spec
                .components
                .get(li + 1)
                .map(|y| y.material.clone())
                .unwrap_or_else(|| "PA".to_owned());
            let fr_norm = layer.filament_radius as f32 * inv_env;
            for f in &layer.fibers {
                circles.push(YarnCircle {
                    x_norm: f.y as f32 * inv_env,
                    y_norm: f.z as f32 * inv_env,
                    r_norm: fr_norm,
                    material: mat.clone(),
                    layer_index: li + 1,
                });
            }
        }
    } else if let Some(y) = spec.components.first() {
        // Centered plain multifilament hex-packing (normalized against 40px reference radius).
        let max_draw_r = 40.0f32;
        let n = y.filaments.clamp(1, 96) as usize;
        let rings = ((((12.0 * n as f32 - 3.0).sqrt() - 3.0) / 6.0).ceil()).max(0.0);
        let fr = (max_draw_r / (1.0 + 2.1 * rings)).clamp(2.2, 22.0);
        let mut drawn = 0usize;
        let mut ring = 0usize;
        while drawn < n {
            let cnt = if ring == 0 {
                1
            } else {
                (n - drawn).min(6 * ring)
            };
            let rr = if ring == 0 {
                0.0
            } else {
                2.1 * fr * ring as f32
            };
            for j in 0..cnt {
                let a = TAU * j as f32 / cnt as f32;
                circles.push(YarnCircle {
                    x_norm: (rr * a.cos()) / max_draw_r,
                    y_norm: (rr * a.sin()) / max_draw_r,
                    r_norm: (fr * 0.92) / max_draw_r,
                    material: y.material.clone(),
                    layer_index: 0,
                });
            }
            drawn += cnt;
            ring += 1;
        }
    }

    YarnCrossSectionData {
        covering: spec.covering,
        mode_label,
        summary,
        summary_lines,
        is_covered_bundle,
        circles,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TensionCurveData {
    pub enabled: bool,
    pub max_load_n_m: f32,
    pub stretches: Vec<f32>,
    pub hoop_loads_n_m: Vec<f32>,
    pub axial_loads_n_m: Vec<f32>,
    pub unload_segment: Option<[[f32; 2]; 2]>,
    pub load_at_1_5x: Option<[f32; 2]>,
    pub stiffness_scale: f32,
    pub summary_text: String,
}

pub fn tension_curve_data(spec: &IndustrialSpec) -> TensionCurveData {
    let stiffness_scale = spec.mechanical_stiffness_scale();
    let Some(profile) = spec.effective_tension_profile() else {
        return TensionCurveData {
            enabled: false,
            max_load_n_m: 10.0,
            stretches: Vec::new(),
            hoop_loads_n_m: Vec::new(),
            axial_loads_n_m: Vec::new(),
            unload_segment: None,
            load_at_1_5x: None,
            stiffness_scale,
            summary_text: "当前未启用张力本构（开启静态接触载入标称本构）".into(),
        };
    };
    let Some(table) = profile.table() else {
        return TensionCurveData {
            enabled: false,
            max_load_n_m: 10.0,
            stretches: Vec::new(),
            hoop_loads_n_m: Vec::new(),
            axial_loads_n_m: Vec::new(),
            unload_segment: None,
            load_at_1_5x: None,
            stiffness_scale,
            summary_text: "当前未启用张力本构（开启静态接触载入标称本构）".into(),
        };
    };

    const SAMPLES: usize = 32;
    let mut max_load = 10.0f32;
    let mut stretches = Vec::with_capacity(SAMPLES + 1);
    let mut hoop_loads_n_m = Vec::with_capacity(SAMPLES + 1);
    let mut axial_loads_n_m = Vec::with_capacity(SAMPLES + 1);
    for i in 0..=SAMPLES {
        let s = 1.0 + 1.5 * (i as f32 / SAMPLES as f32);
        let [hl, al] = table.loads([s; 2]);
        max_load = max_load.max(hl).max(al);
        stretches.push(s);
        hoop_loads_n_m.push(hl);
        axial_loads_n_m.push(al);
    }

    let peak = profile.previous_peak[0]
        .max(profile.previous_peak[1])
        .clamp(1.0, 2.5);
    let unload_segment = (peak > 1.05).then(|| {
        let [hp, _] = table.loads([peak; 2]);
        [[peak, hp], [1.0 + (peak - 1.0) * 0.25, 0.0]]
    });

    let [a, b] = table.loads([1.5; 2]);
    let summary_text =
        format!("1.5× 载荷：环向 {a:.1} N/m · 轴向 {b:.1} N/m · 刚度系数 {stiffness_scale:.2}×");

    TensionCurveData {
        enabled: true,
        max_load_n_m: max_load,
        stretches,
        hoop_loads_n_m,
        axial_loads_n_m,
        unload_segment,
        load_at_1_5x: Some([a, b]),
        stiffness_scale,
        summary_text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::WeaveType;

    #[test]
    fn srgb_channel_roundtrip_preserves_all_bytes() {
        for byte in 0..=255u8 {
            assert_eq!(srgb_byte(linear_channel(byte as f32)), byte);
        }
    }

    #[test]
    fn yarn_cross_section_and_tension_curve_produce_valid_serializable_dtos() {
        let spec = IndustrialSpec::for_weave_default(WeaveType::PlainSheerNylon);
        let cross = yarn_cross_section_data(&spec);
        assert!(cross.is_covered_bundle);
        assert!(!cross.circles.is_empty());
        assert_eq!(cross.circles[0].layer_index, 0);
        let json = serde_json::to_string(&cross).expect("serialize cross-section");
        let back: YarnCrossSectionData =
            serde_json::from_str(&json).expect("deserialize cross-section");
        assert_eq!(back, cross);

        let curve = tension_curve_data(&spec);
        assert!(curve.enabled);
        assert_eq!(curve.stretches.len(), 33);
        assert_eq!(curve.hoop_loads_n_m.len(), 33);
        assert_eq!(curve.axial_loads_n_m.len(), 33);
        assert!(curve.load_at_1_5x.is_some());
        assert!(curve.summary_text.contains("1.5× 载荷"));
        let curve_json = serde_json::to_string(&curve).expect("serialize tension curve");
        let curve_back: TensionCurveData =
            serde_json::from_str(&curve_json).expect("deserialize tension curve");
        assert_eq!(curve_back, curve);
    }

    #[test]
    fn plain_yarn_cross_section_packs_exact_filament_count() {
        let spec = IndustrialSpec::for_weave_default(WeaveType::MicroRib);
        assert_eq!(spec.covering, Covering::Plain);
        let cross = yarn_cross_section_data(&spec);
        assert!(!cross.is_covered_bundle);
        assert_eq!(cross.circles.len(), spec.components[0].filaments as usize);
        assert!(cross.summary.contains("单组"));
    }
}
