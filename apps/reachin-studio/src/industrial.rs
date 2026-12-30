use reachin_core::covered::{AcyProcess, DcyProcess, Hand, Process};
use reachin_core::industrial::{Covering, IndustrialSpec, Source, Unit, Yarn};
use serde::{Deserialize, Serialize};

pub const MATERIAL_PRESETS: [(&str, f64); 7] = [
    ("PU", 1200.0),
    ("PA66", 1140.0),
    ("PA6", 1140.0),
    ("PA", 1140.0),
    ("PET", 1380.0),
    ("Silk", 1340.0),
    ("Cotton", 1520.0),
];

/// Cohesive industrial yarn craft quick-presets for one-click Material tab setup.
pub struct YarnCraftPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub summary: &'static str,
}

pub const YARN_CRAFT_PRESETS: [YarnCraftPreset; 5] = [
    YarnCraftPreset {
        id: "crystal_10d",
        label: "10D 水晶单丝",
        summary: "高透单丝微闪，无包覆 10D/1F PA",
    },
    YarnCraftPreset {
        id: "classic_scy_20d",
        label: "20D 经典SCY",
        summary: "日常薄透单包覆纱，PU 18D + PA 15D/10F",
    },
    YarnCraftPreset {
        id: "double_dcy_40d",
        label: "40D 双包DCY",
        summary: "高弹抗扭双包覆纱，平衡 S/Z 捻",
    },
    YarnCraftPreset {
        id: "air_velvet_80d",
        label: "80D 空气包绒",
        summary: "哑光厚密空气包覆天鹅绒，高单丝数",
    },
    YarnCraftPreset {
        id: "coarse_fishnet",
        label: "粗纱渔网",
        summary: "大网眼高强渔网纱线，SCY 40D+70D",
    },
];

pub fn build_yarn_craft_preset(
    id: &str,
) -> Option<(reachin_core::WeaveType, IndustrialSpec, f32, f32, f32)> {
    use reachin_core::WeaveType;
    let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
        material: material.to_owned(),
        linear_density,
        unit,
        filaments,
    };
    let tension = Some(reachin_core::tension::default_nominal_profile());
    match id {
        "crystal_10d" => {
            let spec = IndustrialSpec {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::Plain,
                scy: None,
                dcy: None,
                acy: None,
                components: vec![yarn("PA", 10.0, Unit::D, 1)],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 600.0,
                wales_per_cm: 22.0,
                courses_per_cm: 38.0,
                loop_length_mm: 1.7,
                needle_count: Some(400),
                cylinder_diameter_in: Some(4.0),
            };
            Some((WeaveType::PlainSheerNylon, spec, 10.0, 0.55, 0.35))
        }
        "classic_scy_20d" => {
            let mut spec = IndustrialSpec::for_weave_default(WeaveType::PlainSheerNylon);
            spec.needle_count = Some(400);
            spec.cylinder_diameter_in = Some(4.0);
            Some((WeaveType::PlainSheerNylon, spec, 20.0, 0.30, 0.45))
        }
        "double_dcy_40d" => {
            let spec = IndustrialSpec {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::DCY,
                scy: None,
                dcy: Some(DcyProcess {
                    draft: 3.2,
                    inner_turns_per_m: 1500.0,
                    inner_hand: Hand::S,
                    outer_turns_per_m: 1500.0,
                    outer_hand: Hand::Z,
                    reference_mm: 5.0,
                    core_kg_m3: 1200.0,
                    inner_kg_m3: 1140.0,
                    outer_kg_m3: 1140.0,
                }),
                acy: None,
                components: vec![
                    yarn("PU", 20.0, Unit::D, 1),
                    yarn("PA66", 15.0, Unit::D, 12),
                    yarn("PA66", 15.0, Unit::D, 12),
                ],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 620.0,
                wales_per_cm: 24.0,
                courses_per_cm: 40.0,
                loop_length_mm: 1.7,
                needle_count: Some(400),
                cylinder_diameter_in: Some(4.0),
            };
            let d = spec.estimated_denier().unwrap_or(40.0);
            Some((WeaveType::PlainSheerNylon, spec, d, 0.22, 0.55))
        }
        "air_velvet_80d" => {
            let mut spec = IndustrialSpec::for_weave_default(WeaveType::OpaqueVelvet);
            spec.needle_count = Some(320);
            spec.cylinder_diameter_in = Some(4.0);
            let d = spec.estimated_denier().unwrap_or(80.0);
            Some((WeaveType::OpaqueVelvet, spec, d, 0.08, 0.72))
        }
        "coarse_fishnet" => {
            let spec = IndustrialSpec::for_weave_default(WeaveType::Fishnet);
            let d = spec.estimated_denier().unwrap_or(85.0);
            Some((WeaveType::Fishnet, spec, d, 0.28, 0.30))
        }
        _ => None,
    }
}

/// One-click editorial look presets reproducing the three reference targets.
pub struct ReferenceLookPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub summary: &'static str,
}

pub const REFERENCE_LOOK_PRESETS: [ReferenceLookPreset; 3] = [
    ReferenceLookPreset {
        id: "diamond_glint_20d",
        label: "菱格微闪 20D",
        summary: "参考图1：深咖黑 20D 菱格点阵暗纹提花 + 微距单丝微闪",
    },
    ReferenceLookPreset {
        id: "white_eyelet_25d",
        label: "白丝镂空 25D",
        summary: "参考图2：象牙白 25D 全身镂空蕾丝 + 暗底透肤与拉伸畸变",
    },
    ReferenceLookPreset {
        id: "studio_cobalt_30d",
        label: "影棚黑丝 30D",
        summary: "参考图3：影棚钴蓝连裤袜，丝绒暗边、深色脚踝与腿间 AO",
    },
];

pub fn apply_reference_look(id: &str, rc: &mut reachin_core::Recipe) -> bool {
    use reachin_core::{CutType, LightingPreset, PatternType, PosePreset, StyleProfile, WeaveType};
    let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
        material: material.to_owned(),
        linear_density,
        unit,
        filaments,
    };
    let tension = Some(reachin_core::tension::default_nominal_profile());
    match id {
        "diamond_glint_20d" => {
            rc.textile.weave_type = WeaveType::PlainSheerNylon;
            rc.textile.base_color = [0.062, 0.036, 0.032];
            rc.textile.top_color = None;
            rc.textile.denier = 34.0;
            rc.textile.sheen = 0.78;
            rc.textile.oiliness = 0.62;
            rc.textile.stretch_power = 1.40;
            rc.textile.fiber_relief = 1.35;
            rc.textile.yarn_variation = 0.30;
            rc.textile.pattern = PatternType::DiamondJacquard;
            rc.textile.pattern_scale = 1.6;
            rc.textile.pattern_opacity = 0.88;
            rc.textile.pattern_color = None;
            rc.style.profile = StyleProfile::PhotorealPbr;
            rc.style.lighting = LightingPreset::FashionSoftbox;
            rc.style.macro_dof = 0.40;
            rc.style.bloom_strength = 0.22;
            rc.style.flyaway_fuzz = 0.45;
            rc.industrial = IndustrialSpec {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::SCY,
                scy: Some(Process {
                    draft: 3.0,
                    turns_per_m: 1850.0,
                    hand: Hand::Z,
                    reference_mm: 5.0,
                    core_kg_m3: 1200.0,
                    cover_kg_m3: 1140.0,
                }),
                dcy: None,
                acy: None,
                components: vec![
                    yarn("PU", 18.0, Unit::D, 1),
                    yarn("PA66", 15.0, Unit::D, 7),
                ],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 620.0,
                wales_per_cm: 22.0,
                courses_per_cm: 36.0,
                loop_length_mm: 1.8,
                needle_count: Some(400),
                cylinder_diameter_in: Some(4.0),
            };
            true
        }
        "white_eyelet_25d" => {
            rc.textile.weave_type = WeaveType::PlainSheerNylon;
            rc.textile.base_color = [0.98, 0.93, 0.93];
            rc.textile.skin_color = [0.95, 0.76, 0.70];
            rc.textile.top_color = None;
            rc.textile.denier = 28.0;
            rc.textile.sheen = 0.82;
            rc.textile.oiliness = 0.12;
            rc.textile.stretch_power = 1.30;
            rc.textile.fiber_relief = 1.28;
            rc.textile.yarn_variation = 0.52;
            rc.textile.pattern = PatternType::EyeletLace;
            rc.textile.pattern_scale = 1.35;
            rc.textile.pattern_opacity = 0.92;
            rc.textile.pattern_color = None;
            rc.style.profile = StyleProfile::PhotorealPbr;
            rc.style.lighting = LightingPreset::DramaticDark;
            rc.style.macro_dof = 0.45;
            rc.style.bloom_strength = 0.25;
            rc.style.flyaway_fuzz = 0.50;
            rc.industrial = IndustrialSpec {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::SCY,
                scy: Some(Process {
                    draft: 3.1,
                    turns_per_m: 1650.0,
                    hand: Hand::Z,
                    reference_mm: 5.0,
                    core_kg_m3: 1200.0,
                    cover_kg_m3: 1140.0,
                }),
                dcy: None,
                acy: None,
                components: vec![
                    yarn("PU", 20.0, Unit::D, 1),
                    yarn("PA66", 20.0, Unit::D, 24),
                ],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 640.0,
                wales_per_cm: 20.0,
                courses_per_cm: 34.0,
                loop_length_mm: 1.9,
                needle_count: Some(400),
                cylinder_diameter_in: Some(4.0),
            };
            true
        }
        "studio_cobalt_30d" => {
            rc.silhouette.cut_type = CutType::Pantyhose;
            rc.silhouette.s_end = rc.default_s_end_for_cut(CutType::Pantyhose);
            rc.silhouette.thigh_squish = 0.0;
            rc.textile.weave_type = WeaveType::PlainSheerNylon;
            rc.textile.base_color = [0.028, 0.026, 0.031];
            rc.textile.skin_color = [0.93, 0.76, 0.69];
            rc.textile.top_color = None;
            rc.textile.denier = 38.0;
            rc.textile.sheen = 0.30;
            rc.textile.oiliness = 0.02;
            rc.textile.stretch_power = 1.65;
            rc.textile.fiber_relief = 1.0;
            rc.textile.yarn_variation = 0.16;
            rc.textile.pattern = PatternType::None;
            rc.textile.pattern_opacity = 0.85;
            rc.textile.pattern_color = None;
            rc.style.profile = StyleProfile::PhotorealPbr;
            rc.style.lighting = LightingPreset::StudioCobalt;
            rc.style.rim_strength = 0.10;
            rc.style.macro_dof = 0.08;
            rc.style.bloom_strength = 0.08;
            rc.style.flyaway_fuzz = 0.18;
            rc.pose.preset = PosePreset::Relaxed;
            rc.pose.heel_arch = 0.45;
            rc.pose.knee_bend = 0.10;
            rc.pose.hip_shift = 0.16;
            rc.industrial = IndustrialSpec {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::DCY,
                scy: None,
                dcy: Some(DcyProcess {
                    draft: 2.8,
                    inner_turns_per_m: 1400.0,
                    inner_hand: Hand::S,
                    outer_turns_per_m: 1400.0,
                    outer_hand: Hand::Z,
                    reference_mm: 5.0,
                    core_kg_m3: 1200.0,
                    inner_kg_m3: 1140.0,
                    outer_kg_m3: 1140.0,
                }),
                acy: None,
                components: vec![
                    yarn("PU", 20.0, Unit::D, 1),
                    yarn("PA66", 20.0, Unit::D, 24),
                    yarn("PA66", 20.0, Unit::D, 24),
                ],
                relaxed_circumference_mm: 245.0,
                relaxed_length_mm: 800.0,
                wales_per_cm: 30.0,
                courses_per_cm: 48.0,
                loop_length_mm: 1.9,
                needle_count: Some(600),
                cylinder_diameter_in: Some(4.0),
            };
            true
        }
        _ => false,
    }
}

pub const NEEDLE_PRESETS: [Option<u32>; 6] =
    [None, Some(200), Some(400), Some(600), Some(800), Some(1000)];

pub const CYLINDER_PRESETS: [Option<f64>; 5] =
    [None, Some(3.5), Some(3.75), Some(4.0), Some(4.5)];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YarnDraft {
    pub material: String,
    pub density: String,
    pub filaments: String,
    pub unit: Unit,
    original: Option<(f64, Unit)>,
}

impl YarnDraft {
    fn display(value: f64) -> String {
        if value.abs() < 1e-6 {
            return value.to_string();
        }
        format!("{value:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }

    // Preserve the source value across unit changes until the text is edited.
    fn source(&self) -> Result<(f64, Unit), String> {
        if let Some((n, u)) = self.original
            && self.density == Self::display(u.convert(n, self.unit))
        {
            return Ok((n, u));
        }
        Ok((number(&self.density, "线密度")?, self.unit))
    }

    pub fn switch_unit(&mut self, unit: Unit) {
        if self.unit == unit {
            return;
        }
        if let Ok((n, u)) = self.source() {
            self.original = Some((n, u));
            self.density = Self::display(u.convert(n, unit));
        }
        self.unit = unit;
    }

    pub fn set_density_value(&mut self, value: f64) {
        self.density = Self::display(value);
        self.original = Some((value, self.unit));
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub yarns: [YarnDraft; 3],
    pub covering: Covering,
    pub source: Source,
    pub fabric: [String; 7],
    pub scy_enabled: bool,
    pub winding: [String; 5],
    pub hand: Hand,
    pub dcy_enabled: bool,
    pub dcy_fields: [String; 7],
    pub dcy_hands: [Hand; 2],
    pub acy_enabled: bool,
    pub acy_fields: [String; 6],
    pub profile: Option<reachin_core::tension::Profile>,
    pub response: [String; 8],
    pub dynamics: reachin_core::dynamics::DynamicConfig,
    pub dynamics_fields: [String; 3],
    had_dynamics: bool,
}

pub const WINDING: [&str; 5] = [
    "芯丝预牵伸倍数",
    "包覆圈数 / m",
    "参考长度 mm",
    "芯丝密度 kg/m³",
    "外包丝密度 kg/m³",
];

pub const DCY_FIELDS: [&str; 7] = [
    "芯丝预牵伸倍数",
    "内层圈数 / m",
    "外层圈数 / m",
    "参考长度 mm",
    "芯丝密度 kg/m³",
    "内包丝密度 kg/m³",
    "外包丝密度 kg/m³",
];

pub const ACY_FIELDS: [&str; 6] = [
    "芯丝预牵伸倍数",
    "网络点 / m",
    "缠结系数",
    "参考长度 mm",
    "芯丝密度 kg/m³",
    "外包丝密度 kg/m³",
];

pub const FIELDS: [&str; 7] = [
    "松弛周长 mm",
    "松弛长度 mm",
    "纵行数 / cm",
    "横列数 / cm",
    "线圈长度 mm",
    "总针数（选填）",
    "针筒直径 in（选填）",
];

fn number<T: std::str::FromStr>(s: &str, name: &str) -> Result<T, String> {
    s.trim().parse().map_err(|_| format!("请检查{name}"))
}

impl Draft {
    pub fn new(spec: &IndustrialSpec) -> Self {
        let profile = spec
            .tension
            .clone()
            .unwrap_or_else(reachin_core::tension::default_nominal_profile);
        let d = spec.dynamics.unwrap_or_default();
        let mut draft = Self {
            yarns: std::array::from_fn(|_| YarnDraft {
                material: String::new(),
                density: String::new(),
                filaments: String::new(),
                unit: Unit::D,
                original: None,
            }),
            covering: spec.covering,
            source: spec.fabric_source,
            fabric: [
                spec.relaxed_circumference_mm.to_string(),
                spec.relaxed_length_mm.to_string(),
                spec.wales_per_cm.to_string(),
                spec.courses_per_cm.to_string(),
                spec.loop_length_mm.to_string(),
                spec.needle_count.map(|n| n.to_string()).unwrap_or_default(),
                spec.cylinder_diameter_in
                    .map(|n| n.to_string())
                    .unwrap_or_default(),
            ],
            scy_enabled: false,
            winding: ["3", "1800", "5", "1200", "1140"].map(String::from),
            hand: Hand::Z,
            dcy_enabled: false,
            dcy_fields: ["3", "1200", "1200", "5", "1200", "1140", "1140"].map(String::from),
            dcy_hands: [Hand::S, Hand::Z],
            acy_enabled: false,
            acy_fields: ["2.8", "120", "0.6", "20", "1200", "1140"].map(String::from),
            response: [
                profile.stiffness_scale[0],
                profile.stiffness_scale[1],
                profile.previous_peak[0],
                profile.previous_peak[1],
                profile.coupling_n_m,
                profile.half_response_n_m,
                profile.shear_n_m,
                profile.poisson,
            ]
            .map(|x| x.to_string()),
            profile: spec.tension.clone(),
            had_dynamics: spec.dynamics.is_some(),
            dynamics: d,
            dynamics_fields: [d.friction, d.bending_stiffness, d.damping].map(|v| v.to_string()),
        };
        if let Some(p) = spec.scy {
            draft.scy_enabled = true;
            draft.hand = p.hand;
            draft.winding = [
                p.draft,
                p.turns_per_m,
                p.reference_mm,
                p.core_kg_m3,
                p.cover_kg_m3,
            ]
            .map(|x| x.to_string());
        }
        if let Some(p) = spec.dcy {
            draft.dcy_enabled = true;
            draft.dcy_hands = [p.inner_hand, p.outer_hand];
            draft.dcy_fields = [
                p.draft,
                p.inner_turns_per_m,
                p.outer_turns_per_m,
                p.reference_mm,
                p.core_kg_m3,
                p.inner_kg_m3,
                p.outer_kg_m3,
            ]
            .map(|x| x.to_string());
        }
        if let Some(p) = spec.acy {
            draft.acy_enabled = true;
            draft.acy_fields = [
                p.draft,
                p.nips_per_m,
                p.entangle_factor,
                p.reference_mm,
                p.core_kg_m3,
                p.cover_kg_m3,
            ]
            .map(|x| x.to_string());
        }
        for (row, y) in draft.yarns.iter_mut().zip(&spec.components) {
            row.material = y.material.clone();
            row.density = YarnDraft::display(y.linear_density);
            row.original = Some((y.linear_density, y.unit));
            row.unit = y.unit;
            row.filaments = y.filaments.to_string();
        }
        draft
    }

    pub fn set_component_material(&mut self, idx: usize, material: &str) {
        if idx >= self.yarns.len() {
            return;
        }
        self.yarns[idx].material = material.to_owned();
        if let Some((_, kg_m3)) = MATERIAL_PRESETS.iter().find(|(name, _)| *name == material) {
            let density_text = YarnDraft::display(*kg_m3);
            match idx {
                0 => {
                    self.winding[3] = density_text.clone();
                    self.dcy_fields[4] = density_text.clone();
                    self.acy_fields[4] = density_text;
                }
                1 => {
                    self.winding[4] = density_text.clone();
                    self.dcy_fields[5] = density_text.clone();
                    self.acy_fields[5] = density_text;
                }
                2 => {
                    self.dcy_fields[6] = density_text;
                }
                _ => {}
            }
        }
    }

    pub fn set_covering(&mut self, kind: Covering) {
        self.covering = kind;
        self.scy_enabled = kind == Covering::SCY;
        self.dcy_enabled = kind == Covering::DCY;
        self.acy_enabled = kind == Covering::ACY;
        for row in self.yarns.iter_mut().take(kind.count()).skip(1) {
            if row.material.trim().is_empty()
                || row.density.trim().is_empty()
                || row.filaments.trim().is_empty()
            {
                let (mat, den, fil) = if kind == Covering::ACY {
                    ("PA66", "40", "36")
                } else {
                    ("PA66", "20", "24")
                };
                row.material = mat.to_owned();
                row.density = den.to_owned();
                row.filaments = fil.to_owned();
                row.unit = Unit::D;
                row.original = None;
            }
        }
    }

    pub fn parse(&self) -> Result<IndustrialSpec, String> {
        let mut components = Vec::new();
        for row in &self.yarns[..self.covering.count()] {
            let (value, unit) = row.source()?;
            components.push(Yarn {
                material: row.material.clone(),
                unit: row.unit,
                linear_density: unit.convert(value, row.unit),
                filaments: number(&row.filaments, "单丝数")?,
            });
        }
        let f = &self.fabric;
        let w = &self.winding;
        let scy = if self.scy_enabled && self.covering == Covering::SCY {
            Some(Process {
                draft: number(&w[0], WINDING[0])?,
                turns_per_m: number(&w[1], WINDING[1])?,
                reference_mm: number(&w[2], WINDING[2])?,
                core_kg_m3: number(&w[3], WINDING[3])?,
                cover_kg_m3: number(&w[4], WINDING[4])?,
                hand: self.hand,
            })
        } else {
            None
        };
        let dcy_f = &self.dcy_fields;
        let dcy = if self.dcy_enabled && self.covering == Covering::DCY {
            Some(DcyProcess {
                draft: number(&dcy_f[0], DCY_FIELDS[0])?,
                inner_turns_per_m: number(&dcy_f[1], DCY_FIELDS[1])?,
                inner_hand: self.dcy_hands[0],
                outer_turns_per_m: number(&dcy_f[2], DCY_FIELDS[2])?,
                outer_hand: self.dcy_hands[1],
                reference_mm: number(&dcy_f[3], DCY_FIELDS[3])?,
                core_kg_m3: number(&dcy_f[4], DCY_FIELDS[4])?,
                inner_kg_m3: number(&dcy_f[5], DCY_FIELDS[5])?,
                outer_kg_m3: number(&dcy_f[6], DCY_FIELDS[6])?,
            })
        } else {
            None
        };
        let acy_f = &self.acy_fields;
        let acy = if self.acy_enabled && self.covering == Covering::ACY {
            Some(AcyProcess {
                draft: number(&acy_f[0], ACY_FIELDS[0])?,
                nips_per_m: number(&acy_f[1], ACY_FIELDS[1])?,
                entangle_factor: number(&acy_f[2], ACY_FIELDS[2])?,
                reference_mm: number(&acy_f[3], ACY_FIELDS[3])?,
                core_kg_m3: number(&acy_f[4], ACY_FIELDS[4])?,
                cover_kg_m3: number(&acy_f[5], ACY_FIELDS[5])?,
            })
        } else {
            None
        };
        let mut tension = self.profile.clone().unwrap_or_else(|| {
            let mut nominal = reachin_core::tension::default_nominal_profile();
            nominal.contact = false;
            nominal
        });
        let initial = tension.clone();
        {
            let f = &self.response;
            tension.stiffness_scale = [number(&f[0], "环向刚度")?, number(&f[1], "轴向刚度")?];
            tension.previous_peak = [number(&f[2], "环向峰值")?, number(&f[3], "轴向峰值")?];
            tension.coupling_n_m = number(&f[4], "耦合")?;
            tension.half_response_n_m = number(&f[5], "半响应张力")?;
            tension.shear_n_m = number(&f[6], "剪切刚度")?;
            tension.poisson = number(&f[7], "泊松比")?;
        }
        let dynamics = if self.dynamics.enabled || self.had_dynamics {
            let mut d = self.dynamics;
            d.friction = number(&self.dynamics_fields[0], "摩擦系数 μ")?;
            d.bending_stiffness = number(&self.dynamics_fields[1], "弯曲刚度")?;
            d.damping = number(&self.dynamics_fields[2], "数值阻尼")?;
            d.validate()?;
            Some(d)
        } else {
            None
        };
        let spec = IndustrialSpec {
            tension: (self.profile.is_some() || tension != initial).then_some(tension),
            dynamics,
            scy,
            dcy,
            acy,
            version: 1,
            covering: self.covering,
            fabric_source: self.source,
            components,
            relaxed_circumference_mm: number(&f[0], FIELDS[0])?,
            relaxed_length_mm: number(&f[1], FIELDS[1])?,
            wales_per_cm: number(&f[2], FIELDS[2])?,
            courses_per_cm: number(&f[3], FIELDS[3])?,
            loop_length_mm: number(&f[4], FIELDS[4])?,
            needle_count: (!f[5].trim().is_empty())
                .then(|| number(&f[5], FIELDS[5]))
                .transpose()?,
            cylinder_diameter_in: (!f[6].trim().is_empty())
                .then(|| number(&f[6], FIELDS[6]))
                .transpose()?,
        };
        spec.validate()?;
        Ok(spec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing_structure_preserves_absent_tension_and_disabled_motion() {
        let mut spec = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        spec.dynamics = Some(reachin_core::dynamics::DynamicConfig {
            friction: 0.72, ..Default::default()
        });
        let mut draft = Draft::new(&spec);
        draft.fabric[4] = "2.3".into();
        spec.loop_length_mm = 2.3;
        assert_eq!(draft.parse().unwrap(), spec);
        draft.response[0] = "1.4".into();
        assert!(!draft.parse().unwrap().tension.unwrap().contact);
    }

    #[test]
    fn tension_draft_roundtrip() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let mut draft = Draft::new(&s);
        assert_eq!(draft.parse().unwrap(), s);
        draft.response[2] = "2.1".into();
        let t = draft.parse().unwrap().tension.unwrap();
        assert_eq!(t.previous_peak, [2.1, 1.]);
        assert_eq!(t.hoop, s.tension.unwrap().hoop);
        draft.response[2] = "NaN".into();
        assert!(draft.parse().is_err());
    }

    #[test]
    fn dcy_and_acy_draft_roundtrip() {
        let mut s =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        s.scy = None;
        s.covering = Covering::DCY;
        s.components.push(s.components[1].clone());
        s.dcy = Some(DcyProcess {
            draft: 3.0,
            inner_turns_per_m: 1200.0,
            inner_hand: Hand::S,
            outer_turns_per_m: 1400.0,
            outer_hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            inner_kg_m3: 1140.0,
            outer_kg_m3: 1140.0,
        });
        s.tension = Some(reachin_core::tension::default_nominal_profile());
        assert_eq!(Draft::new(&s).parse().unwrap(), s);

        let mut a =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        a.scy = None;
        a.covering = Covering::ACY;
        a.acy = Some(AcyProcess {
            draft: 2.8,
            nips_per_m: 120.0,
            entangle_factor: 0.6,
            reference_mm: 20.0,
            core_kg_m3: 1200.0,
            cover_kg_m3: 1140.0,
        });
        a.tension = Some(reachin_core::tension::default_nominal_profile());
        assert_eq!(Draft::new(&a).parse().unwrap(), a);
    }

    #[test]
    fn dynamics_draft_roundtrip() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let mut draft = Draft::new(&s);
        assert!(!draft.dynamics.enabled);
        assert!(draft.parse().unwrap().dynamics.is_none());

        draft.dynamics.enabled = true;
        draft.dynamics.region = reachin_core::dynamics::DynamicRegion::Ankle;
        draft.dynamics.hysteresis = false;
        draft.dynamics_fields = ["0.55".into(), "0.001".into(), "0.04".into()];
        let parsed = draft.parse().unwrap();
        let back = Draft::new(&parsed);
        assert!(back.dynamics.enabled);
        assert_eq!(back.dynamics.region, reachin_core::dynamics::DynamicRegion::Ankle);
        assert!(!back.dynamics.hysteresis);
        assert_eq!(back.dynamics.friction, 0.55);
        assert_eq!(back.dynamics.bending_stiffness, 0.001);
        assert_eq!(back.dynamics.damping, 0.04);

        draft.dynamics_fields[0] = "9.0".into();
        assert!(draft.parse().is_err());
    }

    #[test]
    fn industrial_draft_roundtrip() {
        let mut s = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        s.tension = Some(reachin_core::tension::default_nominal_profile());
        let mut d = Draft::new(&s);
        assert_eq!(d.parse().unwrap(), s);
        for _ in 0..10 {
            d.yarns[1].switch_unit(Unit::Dtex);
            assert_eq!(d.yarns[1].density, "22.222222");
            assert_eq!(d.parse().unwrap().components[1].linear_density, 20.0 / 0.9);
            d.yarns[1].switch_unit(Unit::D);
        }
        assert_eq!(d.parse().unwrap(), s);
        d.yarns[1].density = "18".into();
        d.yarns[1].switch_unit(Unit::Dtex);
        assert_eq!(d.parse().unwrap().components[1].linear_density, 20.0);
        d.yarns[1].filaments = "0".into();
        assert!(d.parse().is_err());
        d.covering = Covering::Plain;
        d.fabric[6].clear();
        assert!(d.parse().unwrap().machine_gauge().is_none());
    }

    #[test]
    fn switching_covering_from_plain_seeds_valid_draft() {
        let mut plain = IndustrialSpec::for_weave_default(reachin_core::WeaveType::MicroRib);
        assert_eq!(plain.covering, Covering::Plain);
        plain.tension = Some(reachin_core::tension::default_nominal_profile());
        for kind in [Covering::SCY, Covering::DCY, Covering::ACY, Covering::Plain] {
            let mut draft = Draft::new(&plain);
            draft.set_covering(kind);
            let parsed = draft.parse().unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            assert_eq!(parsed.covering, kind);
            assert_eq!(parsed.components.len(), kind.count());
        }
    }

    #[test]
    fn material_preset_syncs_polymer_density() {
        let mut s = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        s.covering = Covering::SCY;
        let mut draft = Draft::new(&s);
        draft.set_component_material(0, "PU");
        assert_eq!(draft.winding[3], "1200");
        assert_eq!(draft.dcy_fields[4], "1200");
        assert_eq!(draft.acy_fields[4], "1200");

        draft.set_component_material(1, "PET");
        assert_eq!(draft.winding[4], "1380");
        assert_eq!(draft.dcy_fields[5], "1380");
        assert_eq!(draft.acy_fields[5], "1380");

        draft.set_component_material(1, "PA66");
        assert_eq!(draft.winding[4], "1140");
        let parsed = draft.parse().unwrap();
        assert_eq!(parsed.components[0].material, "PU");
        assert_eq!(parsed.components[1].material, "PA66");
        assert_eq!(parsed.scy.unwrap().cover_kg_m3, 1140.0);
    }

    #[test]
    fn density_slider_value_roundtrips_with_unit_switch() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let mut draft = Draft::new(&s);
        draft.yarns[1].unit = Unit::D;
        draft.yarns[1].set_density_value(30.0);
        assert_eq!(draft.yarns[1].density, "30");
        draft.yarns[1].switch_unit(Unit::Dtex);
        let parsed = draft.parse().unwrap();
        assert_eq!(parsed.components[1].unit, Unit::Dtex);
        assert!((parsed.components[1].linear_density - 30.0 / 0.9).abs() < 1e-6);
        draft.yarns[1].switch_unit(Unit::D);
        let back = draft.parse().unwrap();
        assert_eq!(back.components[1].unit, Unit::D);
        assert!((back.components[1].linear_density - 30.0).abs() < 1e-6);
    }

    #[test]
    fn all_yarn_craft_presets_validate_and_roundtrip() {
        for preset in YARN_CRAFT_PRESETS {
            let (_weave, spec, denier, oil, sheen) =
                build_yarn_craft_preset(preset.id).expect("preset must build");
            assert!(spec.validate().is_ok(), "{}: invalid spec", preset.id);
            assert!((5.0..=180.0).contains(&denier));
            assert!((0.0..=1.0).contains(&oil));
            assert!((0.0..=1.0).contains(&sheen));
            let draft = Draft::new(&spec);
            assert!(draft.parse().is_ok(), "{}: draft parse failed", preset.id);
        }
    }

    #[test]
    fn all_reference_look_presets_validate_and_roundtrip() {
        for preset in REFERENCE_LOOK_PRESETS {
            let mut r = reachin_core::Recipe::default();
            assert!(apply_reference_look(preset.id, &mut r), "{}", preset.id);
            assert!(r.industrial.validate().is_ok(), "{}: invalid spec", preset.id);
            let json = r.to_json_pretty().expect("serialize");
            let back = reachin_core::Recipe::from_json(&json).expect("deserialize");
            assert_eq!(r, back, "{}: roundtrip mismatch", preset.id);
        }
    }
}
