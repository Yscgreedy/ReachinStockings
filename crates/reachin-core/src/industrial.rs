//! Authored yarn and fabric measurements, independent of appearance controls.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    D,
    #[serde(rename = "dtex")]
    Dtex,
}

impl Unit {
    pub fn convert(self, value: f64, to: Self) -> f64 {
        match (self, to) {
            (Self::D, Self::Dtex) => value / 0.9,
            (Self::Dtex, Self::D) => value * 0.9,
            _ => value,
        }
    }
}

/// Nominal polymer density (kg/m³) by common hosiery material label.
pub fn polymer_kg_m3(material: &str) -> f64 {
    match material.trim().to_ascii_uppercase().as_str() {
        "PU" | "SPANDEX" | "ELASTANE" => 1200.0,
        "PET" | "POLYESTER" => 1380.0,
        _ => 1140.0,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Yarn {
    pub material: String,
    pub linear_density: f64,
    pub unit: Unit,
    pub filaments: u32,
}

impl Yarn {
    pub fn denier(&self) -> f64 {
        self.unit.convert(self.linear_density, Unit::D)
    }
    pub fn dpf(&self) -> f64 {
        self.denier() / self.filaments as f64
    }
    pub fn summary(&self) -> String {
        format!(
            "{} · {:.2} D · {:.2} dtex · {:.2} DPF",
            self.material,
            self.denier(),
            self.unit.convert(self.linear_density, Unit::Dtex),
            self.dpf()
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Covering {
    Plain,
    SCY,
    DCY,
    ACY,
}

impl Covering {
    pub fn count(self) -> usize {
        match self {
            Self::Plain => 1,
            Self::SCY | Self::ACY => 2,
            Self::DCY => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Nominal,
    Measured,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndustrialSpec {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tension: Option<crate::tension::Profile>,
    /// Optional local knee/ankle XPBD dynamic simulation settings (#24).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamics: Option<crate::dynamics::DynamicConfig>,
    /// Provenance of the relaxed fabric data, not of the machine settings.
    pub fabric_source: Source,
    pub covering: Covering,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scy: Option<crate::covered::Process>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dcy: Option<crate::covered::DcyProcess>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acy: Option<crate::covered::AcyProcess>,
    /// Plain yarn, or core followed by covers from inside out.
    pub components: Vec<Yarn>,
    pub relaxed_circumference_mm: f64,
    pub relaxed_length_mm: f64,
    pub wales_per_cm: f64,
    pub courses_per_cm: f64,
    pub loop_length_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needle_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cylinder_diameter_in: Option<f64>,
}

impl Default for IndustrialSpec {
    fn default() -> Self {
        Self::for_weave_default(crate::WeaveType::PlainSheerNylon)
    }
}

impl IndustrialSpec {
    pub fn for_weave_default(weave: crate::WeaveType) -> Self {
        use crate::covered::{AcyProcess, Hand, Process};
        use crate::WeaveType;
        let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
            material: material.to_owned(),
            linear_density,
            unit,
            filaments,
        };
        let tension = Some(crate::tension::default_nominal_profile());
        match weave {
            WeaveType::PlainSheerNylon => Self {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::SCY,
                scy: Some(Process {
                    draft: 3.0,
                    turns_per_m: 1800.0,
                    hand: Hand::Z,
                    reference_mm: 5.0,
                    core_kg_m3: 1200.0,
                    cover_kg_m3: 1140.0,
                }),
                dcy: None,
                acy: None,
                components: vec![yarn("PU", 18.0, Unit::D, 1), yarn("PA", 15.0, Unit::D, 10)],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 600.0,
                wales_per_cm: 20.0,
                courses_per_cm: 36.0,
                loop_length_mm: 1.8,
                needle_count: None,
                cylinder_diameter_in: None,
            },
            WeaveType::MicroRib => Self {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::Plain,
                scy: None,
                dcy: None,
                acy: None,
                components: vec![yarn("PA", 40.0, Unit::Dtex, 40)],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 540.0,
                wales_per_cm: 20.0,
                courses_per_cm: 30.0,
                loop_length_mm: 2.5,
                needle_count: None,
                cylinder_diameter_in: None,
            },
            WeaveType::Fishnet => Self {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::SCY,
                scy: Some(Process {
                    draft: 3.0,
                    turns_per_m: 1400.0,
                    hand: Hand::Z,
                    reference_mm: 5.0,
                    core_kg_m3: 1200.0,
                    cover_kg_m3: 1140.0,
                }),
                dcy: None,
                acy: None,
                components: vec![yarn("PU", 40.0, Unit::D, 1), yarn("PA66", 70.0, Unit::D, 24)],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 600.0,
                wales_per_cm: 0.65,
                courses_per_cm: 0.40,
                loop_length_mm: 14.0,
                needle_count: None,
                cylinder_diameter_in: None,
            },
            WeaveType::OpaqueVelvet => Self {
                version: 1,
                tension,
                dynamics: None,
                fabric_source: Source::Nominal,
                covering: Covering::ACY,
                scy: None,
                dcy: None,
                acy: Some(AcyProcess {
                    draft: 2.8,
                    nips_per_m: 120.0,
                    entangle_factor: 0.55,
                    reference_mm: 20.0,
                    core_kg_m3: 1200.0,
                    cover_kg_m3: 1140.0,
                }),
                components: vec![yarn("PU", 40.0, Unit::D, 1), yarn("PA66", 70.0, Unit::D, 72)],
                relaxed_circumference_mm: 240.0,
                relaxed_length_mm: 800.0,
                wales_per_cm: 28.0,
                courses_per_cm: 48.0,
                loop_length_mm: 1.6,
                needle_count: None,
                cylinder_diameter_in: None,
            },
        }
    }

    pub fn parse(json: &str) -> Result<Self, String> {
        let spec: Self = serde_json::from_str(json)
            .or_else(|error| {
                let mut value: serde_json::Value = serde_json::from_str(json)?;
                if !Self::migrate_optics_flag(&mut value) {
                    return Err(error);
                }
                serde_json::from_value(value)
            })
            .map_err(|e| e.to_string())?;
        spec.validate()?;
        Ok(spec)
    }

    // Import only. Never emit the retired switch or relax unknown-field validation.
    pub(crate) fn migrate_optics_flag(value: &mut serde_json::Value) -> bool {
        if let Some(fields) = value.as_object_mut()
            && fields.get("filament_optics").is_some_and(serde_json::Value::is_boolean)
        {
            fields.remove("filament_optics");
            return true;
        }
        false
    }

    pub fn machine_gauge(&self) -> Option<f64> {
        Some(self.needle_count? as f64 / (std::f64::consts::PI * self.cylinder_diameter_in?))
    }

    /// Estimated finished yarn denier clamped to optical range `[5, 180]`.
    pub fn estimated_denier(&self) -> Option<f32> {
        let d = if let Some(b) = crate::covered::Bundle::from_spec(self) {
            b.finished_denier()
        } else {
            self.components.first()?.denier()
        };
        (d.is_finite() && d > 0.0).then_some((d as f32).clamp(5.0, 180.0))
    }

    /// Denier per filament (DPF) of the outermost yarn component.
    pub fn outer_dpf(&self) -> Option<f32> {
        let dpf = self.components.last()?.dpf();
        (dpf.is_finite() && dpf > 0.0).then_some(dpf as f32)
    }

    /// Normalized DPF softness factor in `[0.05, 0.95]` (higher = finer/softer filaments).
    pub fn dpf_softness(&self) -> f32 {
        self.outer_dpf()
            .map_or(0.0, |dpf| (1.0 / (1.0 + dpf.max(0.05).sqrt())).clamp(0.05, 0.95))
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(profile) = &self.tension {
            profile.validate()?;
        }
        if let Some(dynamics) = &self.dynamics {
            dynamics.validate()?;
        }
        if self.version != 1 {
            return Err(format!("unsupported industrial.version {}", self.version));
        }
        if self.components.len() != self.covering.count() {
            return Err(format!(
                "{:?} requires {} components",
                self.covering,
                self.covering.count()
            ));
        }
        let positive = |name: &str, x: f64| {
            if x.is_finite() && x > 0.0 {
                Ok(())
            } else {
                Err(format!("{name} must be finite and positive"))
            }
        };
        for (i, yarn) in self.components.iter().enumerate() {
            if yarn.material.trim().is_empty() || yarn.material.chars().any(char::is_control) {
                return Err(format!("components[{i}].material is invalid"));
            }
            if yarn.filaments == 0 {
                return Err(format!("components[{i}].filaments must be positive"));
            }
            positive(
                &format!("components[{i}].linear_density"),
                yarn.linear_density,
            )?;
            positive("dtex", yarn.unit.convert(yarn.linear_density, Unit::Dtex))?;
            positive("DPF", yarn.dpf())?;
        }
        if let Some(process) = self.scy {
            process.validate(self)?;
        }
        if let Some(process) = self.dcy {
            process.validate(self)?;
        }
        if let Some(process) = self.acy {
            process.validate(self)?;
        }
        positive("relaxed_circumference_mm", self.relaxed_circumference_mm)?;
        positive("relaxed_length_mm", self.relaxed_length_mm)?;
        positive("wales_per_cm", self.wales_per_cm)?;
        positive("courses_per_cm", self.courses_per_cm)?;
        positive("loop_length_mm", self.loop_length_mm)?;
        if let Some(x) = self.needle_count {
            positive("needle_count", x as f64)?;
        }
        if let Some(x) = self.cylinder_diameter_in {
            positive("cylinder_diameter_in", x)?;
        }
        if let Some(x) = self.machine_gauge() {
            positive("machine gauge", x)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Recipe;
    const SAMPLE: &str = include_str!("../../../docs/industrial-v1.json");

    #[test]
    fn industrial_unit_and_filament_math() {
        let mut spec = IndustrialSpec::parse(SAMPLE).unwrap();
        assert_eq!(format!("{:.2}", spec.machine_gauge().unwrap()), "31.83");
        let y = &mut spec.components[1];
        assert_eq!(format!("{:.2}", y.dpf()), "0.83");
        y.filaments = 7;
        assert_eq!(format!("{:.2}", y.dpf()), "2.86");
        let dtex = Unit::D.convert(y.linear_density, Unit::Dtex);
        assert!((dtex - 200.0 / 9.0).abs() < 1e-12);
        y.linear_density = dtex;
        y.unit = Unit::Dtex;
        assert!((y.denier() - 20.0).abs() < 1e-12);
    }

    #[test]
    fn industrial_rejects_missing_conflicting_or_invalid_fields() {
        for (key, value) in [
            ("version", "2"),
            ("covering", r#""Plain""#),
            ("loop_length_mm", "0"),
            ("needle_count", "-1"),
            ("cylinder_diameter_in", "0"),
            ("dpf", "0.83"),
        ] {
            let mut doc: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
            doc[key] = serde_json::from_str(value).unwrap();
            assert!(IndustrialSpec::parse(&doc.to_string()).is_err(), "{key}");
        }
        let mut doc: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
        doc["components"][0].as_object_mut().unwrap().remove("unit");
        assert!(IndustrialSpec::parse(&doc.to_string()).is_err());
        let mut r = Recipe::default();
        assert!(r.to_json_pretty().unwrap().contains("\"industrial\""));
        let mut spec = IndustrialSpec::parse(SAMPLE).unwrap();
        spec.components[0].filaments = 0;
        r.industrial = spec;
        assert!(r.to_json_pretty().is_err());
        assert!(Recipe::from_json(&serde_json::to_string(&r).unwrap()).is_err());
    }

    #[test]
    fn estimated_denier_and_dpf_softness_work_across_coverings() {
        let scy = IndustrialSpec::parse(SAMPLE).unwrap();
        let scy_d = scy.estimated_denier().unwrap();
        assert!(scy_d > 20.0 && scy_d <= 180.0);
        let mut fine = scy.clone();
        fine.components[1].filaments = 72;
        let mut coarse = scy;
        coarse.components[1].filaments = 1;
        assert!(fine.outer_dpf().unwrap() < coarse.outer_dpf().unwrap());
        assert!(fine.dpf_softness() > coarse.dpf_softness());

        let rib = IndustrialSpec::for_weave_default(crate::WeaveType::MicroRib);
        assert_eq!(rib.covering, Covering::Plain);
        assert!((rib.estimated_denier().unwrap() - 36.0).abs() < 1e-4);
    }
}
