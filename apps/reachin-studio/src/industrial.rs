use reachin_core::covered::{Hand, Process};
use reachin_core::industrial::{Covering, IndustrialSpec, Source, Unit, Yarn};

#[derive(Clone, PartialEq)]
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
}

#[derive(Clone, PartialEq)]
pub struct Draft {
    pub yarns: [YarnDraft; 3],
    pub covering: Covering,
    pub source: Source,
    pub fabric: [String; 7],
    pub scy_enabled: bool,
    pub winding: [String; 5],
    pub hand: Hand,
    pub filament_optics: bool,
    pub tension_enabled: bool,
    pub profile: Option<reachin_core::tension::Profile>,
    pub response: [String; 8],
    pub dynamics: reachin_core::dynamics::DynamicConfig,
    pub dynamics_fields: [String; 3],
}

pub const WINDING: [&str; 5] = [
    "芯丝预牵伸倍数",
    "包覆圈数 / m",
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
    pub fn new(spec: Option<&IndustrialSpec>) -> Self {
        let mut draft = Self {
            yarns: std::array::from_fn(|_| YarnDraft {
                material: String::new(),
                density: String::new(),
                filaments: String::new(),
                unit: Unit::D,
                original: None,
            }),
            covering: Covering::Plain,
            source: Source::Nominal,
            fabric: Default::default(),
            scy_enabled: false,
            winding: ["3", "1800", "5", "1200", "1140"].map(String::from),
            hand: Hand::Z,
            filament_optics: spec.is_some_and(|s| s.filament_optics),
            tension_enabled: spec.is_some_and(|s| s.tension.is_some()),
            profile: spec.and_then(|s| s.tension.clone()),
            response: Default::default(),
            dynamics: spec.and_then(|s| s.dynamics).unwrap_or_default(),
            dynamics_fields: {
                let d = spec.and_then(|s| s.dynamics).unwrap_or_default();
                [d.friction, d.bending_stiffness, d.damping].map(|v| v.to_string())
            },
        };
        if let Some(t) = &draft.profile {
            draft.response = [
                t.stiffness_scale[0],
                t.stiffness_scale[1],
                t.previous_peak[0],
                t.previous_peak[1],
                t.coupling_n_m,
                t.half_response_n_m,
                t.shear_n_m,
                t.poisson,
            ]
            .map(|x| x.to_string());
        }
        if let Some(s) = spec {
            draft.covering = s.covering;
            if let Some(p) = s.scy {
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
            draft.source = s.fabric_source;
            for (row, y) in draft.yarns.iter_mut().zip(&s.components) {
                row.material = y.material.clone();
                row.density = YarnDraft::display(y.linear_density);
                row.original = Some((y.linear_density, y.unit));
                row.unit = y.unit;
                row.filaments = y.filaments.to_string();
            }
            draft.fabric = [
                s.relaxed_circumference_mm.to_string(),
                s.relaxed_length_mm.to_string(),
                s.wales_per_cm.to_string(),
                s.courses_per_cm.to_string(),
                s.loop_length_mm.to_string(),
                s.needle_count.map(|n| n.to_string()).unwrap_or_default(),
                s.cylinder_diameter_in
                    .map(|n| n.to_string())
                    .unwrap_or_default(),
            ];
        }
        draft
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
        let mut tension = if self.tension_enabled {
            self.profile.clone()
        } else {
            None
        };
        if let Some(t) = &mut tension {
            let f = &self.response;
            t.stiffness_scale = [number(&f[0], "环向刚度")?, number(&f[1], "轴向刚度")?];
            t.previous_peak = [number(&f[2], "环向峰值")?, number(&f[3], "轴向峰值")?];
            t.coupling_n_m = number(&f[4], "耦合")?;
            t.half_response_n_m = number(&f[5], "半响应张力")?;
            t.shear_n_m = number(&f[6], "剪切刚度")?;
            t.poisson = number(&f[7], "泊松比")?;
        }
        let dynamics = if self.dynamics.enabled {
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
            filament_optics: self.filament_optics,
            tension,
            dynamics,
            scy,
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
    fn tension_draft_roundtrip() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let mut draft = Draft::new(Some(&s));
        assert_eq!(draft.parse().unwrap(), s);
        draft.filament_optics = true;
        let edited = draft.parse().unwrap();
        assert!(Draft::new(Some(&edited)).filament_optics);
        draft.response[2] = "2.1".into();
        draft.tension_enabled = false;
        assert!(draft.parse().unwrap().tension.is_none());
        draft.tension_enabled = true;
        let t = draft.parse().unwrap().tension.unwrap();
        assert_eq!(t.previous_peak, [2.1, 1.]);
        assert_eq!(t.hoop, s.tension.unwrap().hoop);
        draft.response[2] = "NaN".into();
        assert!(draft.parse().is_err());
    }

    #[test]
    fn dynamics_draft_roundtrip() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let mut draft = Draft::new(Some(&s));
        assert!(!draft.dynamics.enabled);
        assert!(draft.parse().unwrap().dynamics.is_none());

        draft.dynamics.enabled = true;
        draft.dynamics.region = reachin_core::dynamics::DynamicRegion::Ankle;
        draft.dynamics.hysteresis = false;
        draft.dynamics_fields = ["0.55".into(), "0.001".into(), "0.04".into()];
        let parsed = draft.parse().unwrap();
        let back = Draft::new(Some(&parsed));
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
        let s = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        let mut d = Draft::new(Some(&s));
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
        assert!(Draft::new(None).parse().is_err());
    }
}
