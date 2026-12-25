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
    /// Optional Studio scattering experiment. Portable maps retain their original semantics.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filament_optics: bool,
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

impl IndustrialSpec {
    pub fn parse(json: &str) -> Result<Self, String> {
        let spec: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        spec.validate()?;
        Ok(spec)
    }

    pub fn machine_gauge(&self) -> Option<f64> {
        Some(self.needle_count? as f64 / (std::f64::consts::PI * self.cylinder_diameter_in?))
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
        assert!(!r.to_json_pretty().unwrap().contains("industrial"));
        let mut spec = IndustrialSpec::parse(SAMPLE).unwrap();
        spec.components[0].filaments = 0;
        r.industrial = Some(spec);
        assert!(r.to_json_pretty().is_err());
        assert!(Recipe::from_json(&serde_json::to_string(&r).unwrap()).is_err());
    }
}
