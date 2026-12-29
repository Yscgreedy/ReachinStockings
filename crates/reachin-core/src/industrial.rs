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
        "SILK" | "MULBERRY" => 1340.0,
        "COTTON" | "MODAL" => 1520.0,
        "WOOL" => 1310.0,
        _ => 1140.0,
    }
}

/// Derived optical modifiers compiled from industrial yarn polymer, DPF, covering,
/// and stitch tightness. Applied inside `OpenPbrSurface::from_recipe`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YarnOpticalProfile {
    pub ior: f32,
    pub roughness_bias: f32,
    pub diffuse_bias: f32,
    pub fuzz_mult: f32,
    pub aniso_mult: f32,
    pub absorption_mult: f32,
}

impl Default for YarnOpticalProfile {
    fn default() -> Self {
        Self {
            ior: 1.54,
            roughness_bias: 0.0,
            diffuse_bias: 0.0,
            fuzz_mult: 1.0,
            aniso_mult: 1.0,
            absorption_mult: 1.0,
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum Hand {
    S,
    Z,
}

impl Hand {
    pub fn sign(self) -> f64 {
        match self {
            Self::S => -1.,
            Self::Z => 1.,
        }
    }
}

/// Single-covered yarn (SCY) process parameters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Process {
    pub draft: f64,
    pub turns_per_m: f64,
    pub hand: Hand,
    pub reference_mm: f64,
    pub core_kg_m3: f64,
    pub cover_kg_m3: f64,
}

impl Process {
    pub(crate) fn validate(self, s: &IndustrialSpec) -> Result<(), String> {
        if s.covering != Covering::SCY {
            return Err("scy requires SCY covering".into());
        }
        for (name, x, lo, hi) in [
            ("draft", self.draft, 1., 20.),
            ("turns_per_m", self.turns_per_m, 1., 20000.),
            ("reference_mm", self.reference_mm, 0.01, 1000.),
            ("core_kg_m3", self.core_kg_m3, 100., 10000.),
            ("cover_kg_m3", self.cover_kg_m3, 100., 10000.),
        ] {
            if !(lo..=hi).contains(&x) {
                return Err(format!("scy.{name} must be in {lo}..={hi}"));
            }
        }
        if s.components[1].filaments > 512
            || s.components
                .iter()
                .any(|y| !(0.001..=100000.).contains(&y.denier()))
        {
            return Err(
                "SCY supports up to 512 cover filaments and 0.001..100000 D per component".into(),
            );
        }
        Ok(())
    }
    pub fn sign(self) -> f64 {
        self.hand.sign()
    }
}

/// Double-covered yarn (DCY) process parameters (inner + outer helical covers).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DcyProcess {
    pub draft: f64,
    pub inner_turns_per_m: f64,
    pub inner_hand: Hand,
    pub outer_turns_per_m: f64,
    pub outer_hand: Hand,
    pub reference_mm: f64,
    pub core_kg_m3: f64,
    pub inner_kg_m3: f64,
    pub outer_kg_m3: f64,
}

impl DcyProcess {
    pub(crate) fn validate(self, s: &IndustrialSpec) -> Result<(), String> {
        if s.covering != Covering::DCY {
            return Err("dcy requires DCY covering".into());
        }
        for (name, x, lo, hi) in [
            ("draft", self.draft, 1., 20.),
            ("inner_turns_per_m", self.inner_turns_per_m, 1., 20000.),
            ("outer_turns_per_m", self.outer_turns_per_m, 1., 20000.),
            ("reference_mm", self.reference_mm, 0.01, 1000.),
            ("core_kg_m3", self.core_kg_m3, 100., 10000.),
            ("inner_kg_m3", self.inner_kg_m3, 100., 10000.),
            ("outer_kg_m3", self.outer_kg_m3, 100., 10000.),
        ] {
            if !(lo..=hi).contains(&x) {
                return Err(format!("dcy.{name} must be in {lo}..={hi}"));
            }
        }
        if s.components[1].filaments.saturating_add(s.components[2].filaments) > 512
            || s.components
                .iter()
                .any(|y| !(0.001..=100000.).contains(&y.denier()))
        {
            return Err(
                "DCY supports up to 512 total cover filaments and 0.001..100000 D per component"
                    .into(),
            );
        }
        Ok(())
    }
}

/// Air-covered yarn (ACY) process parameters (torque-free intermingled nips).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AcyProcess {
    pub draft: f64,
    pub nips_per_m: f64,
    pub entangle_factor: f64,
    pub reference_mm: f64,
    pub core_kg_m3: f64,
    pub cover_kg_m3: f64,
}

impl AcyProcess {
    pub(crate) fn validate(self, s: &IndustrialSpec) -> Result<(), String> {
        if s.covering != Covering::ACY {
            return Err("acy requires ACY covering".into());
        }
        for (name, x, lo, hi) in [
            ("draft", self.draft, 1., 20.),
            ("nips_per_m", self.nips_per_m, 1., 1000.),
            ("entangle_factor", self.entangle_factor, 0.05, 2.0),
            ("reference_mm", self.reference_mm, 0.01, 1000.),
            ("core_kg_m3", self.core_kg_m3, 100., 10000.),
            ("cover_kg_m3", self.cover_kg_m3, 100., 10000.),
        ] {
            if !(lo..=hi).contains(&x) {
                return Err(format!("acy.{name} must be in {lo}..={hi}"));
            }
        }
        if s.components[1].filaments > 512
            || s.components
                .iter()
                .any(|y| !(0.001..=100000.).contains(&y.denier()))
        {
            return Err(
                "ACY supports up to 512 cover filaments and 0.001..100000 D per component".into(),
            );
        }
        Ok(())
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
    /// Optional local knee/ankle VBD dynamic simulation settings (#24).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamics: Option<crate::dynamics::DynamicConfig>,
    /// Provenance of the relaxed fabric data, not of the machine settings.
    pub fabric_source: Source,
    pub covering: Covering,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scy: Option<Process>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dcy: Option<DcyProcess>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acy: Option<AcyProcess>,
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

    /// Derived wales/cm from cylinder needle count and relaxed circumference.
    pub fn derived_wales_per_cm(&self) -> Option<f64> {
        let needles = self.needle_count? as f64;
        let circ_cm = self.relaxed_circumference_mm / 10.0;
        if needles > 0.0 && circ_cm.is_finite() && circ_cm > 0.0 {
            Some((needles / circ_cm).clamp(0.3, 100.0))
        } else {
            None
        }
    }

    /// Sync `wales_per_cm` from machine needle count and relaxed circumference.
    pub fn sync_wales_from_machine(&mut self) -> bool {
        if let Some(w) = self.derived_wales_per_cm() {
            self.wales_per_cm = w;
            true
        } else {
            false
        }
    }

    /// Relative total yarn length per cm² compared to the 20D sheer baseline.
    /// Invariant when `(wales_per_cm, courses_per_cm, loop_length_mm)` are scaled
    /// to preserve constant yarn length per unit area.
    fn relative_yarn_length_density(&self) -> f32 {
        let len_per_cm2 = (self.loop_length_mm * self.wales_per_cm * self.courses_per_cm) as f32;
        let baseline = 1.8 * 20.0 * 36.0;
        (len_per_cm2 / baseline).clamp(0.2, 5.0)
    }

    /// Effective nominal mechanical stiffness multiplier derived from core elastane
    /// denier × draft and fabric yarn length density. Returns `1.0` for `Source::Measured`
    /// so externally calibrated lab curves are never altered.
    pub fn mechanical_stiffness_scale(&self) -> f32 {
        if self.fabric_source == Source::Measured {
            return 1.0;
        }
        let core_d = self.components.first().map_or(18.0, |y| y.denier() as f32);
        let draft = match self.covering {
            Covering::SCY => self.scy.map_or(1.0, |p| p.draft as f32),
            Covering::DCY => self.dcy.map_or(1.0, |p| p.draft as f32),
            Covering::ACY => self.acy.map_or(1.0, |p| p.draft as f32),
            Covering::Plain => 1.0,
        };
        let core_factor = ((core_d * draft.sqrt()) / (18.0 * 3.0_f32.sqrt())).powf(0.45);
        let density_factor = self.relative_yarn_length_density().powf(0.30);
        (core_factor * density_factor).clamp(0.45, 2.4)
    }

    /// Return the tension profile with nominal industrial stiffness coupling applied.
    /// Auto-tuning cannot extend an explicit value farther outside its nominal band.
    /// Leaves `Source::Measured` profiles bit-exact.
    pub fn effective_tension_profile(&self) -> Option<crate::tension::Profile> {
        let mut profile = self.tension.clone()?;
        let scale = self.mechanical_stiffness_scale();
        if (scale - 1.0).abs() > 1e-6 {
            for stiffness in &mut profile.stiffness_scale {
                let authored = *stiffness;
                *stiffness = (authored * scale).clamp(authored.min(0.05), authored.max(20.0));
            }
        }
        Some(profile)
    }

    /// Compile outermost polymer, DPF, covering process, and stitch tightness into
    /// bounded OpenPBR 1.0 optical modifiers.
    pub fn optical_profile(&self) -> YarnOpticalProfile {
        let mat = self
            .components
            .last()
            .map(|y| y.material.trim().to_ascii_uppercase())
            .unwrap_or_default();
        let (ior, mut rough_bias, mut diff_bias, mut fuzz_mult, mut aniso_mult, mut abs_mult) =
            match mat.as_str() {
                "PET" | "POLYESTER" => (1.60_f32, -0.05_f32, -0.06_f32, 0.90_f32, 1.08_f32, 1.02_f32),
                "PU" | "SPANDEX" | "ELASTANE" => (1.49, 0.04, 0.06, 1.05, 0.82, 0.96),
                "SILK" | "MULBERRY" => (1.56, -0.03, 0.02, 1.25, 1.16, 1.04),
                "COTTON" | "MODAL" => (1.53, 0.18, 0.22, 1.45, 0.45, 1.18),
                "WOOL" => (1.54, 0.22, 0.28, 1.65, 0.35, 1.24),
                _ => (1.54, 0.0, 0.0, 1.0, 1.0, 1.0),
            };

        // DPF softness: low-DPF multifilament softens specular & boosts Charlie fuzz;
        // high-DPF monofilament sharpens crystal glint and anisotropy.
        let dpf_delta = self.dpf_softness() - 0.50;
        rough_bias += 0.10 * dpf_delta;
        fuzz_mult *= (1.0 + 0.35 * dpf_delta).clamp(0.65, 1.50);
        aniso_mult *= (1.0 - 0.18 * dpf_delta).clamp(0.65, 1.25);

        // Covering structure modulation.
        match self.covering {
            Covering::ACY => {
                if let Some(acy) = self.acy {
                    let ent = (acy.entangle_factor as f32).clamp(0.05, 2.0);
                    let nips = (acy.nips_per_m as f32 / 120.0).clamp(0.2, 2.5);
                    rough_bias += 0.03 * ent;
                    diff_bias += 0.05 * ent;
                    fuzz_mult *= (1.0 + 0.16 * ent * nips.sqrt()).clamp(0.9, 1.5);
                    aniso_mult *= (1.0 - 0.14 * ent).clamp(0.55, 1.0);
                }
            }
            Covering::DCY => {
                abs_mult *= 1.06;
                rough_bias -= 0.02;
            }
            Covering::SCY => {
                if let Some(scy) = self.scy {
                    let twist_ratio = (scy.turns_per_m as f32 / 1800.0).clamp(0.2, 2.5);
                    rough_bias += 0.025 * (twist_ratio - 1.0).clamp(-0.6, 1.0);
                }
            }
            Covering::Plain => {}
        }

        // Stitch density modulation (invariant when total yarn length/cm² is held constant).
        abs_mult *= self.relative_yarn_length_density().powf(0.28).clamp(0.75, 1.35);

        YarnOpticalProfile {
            ior: ior.clamp(1.35, 1.85),
            roughness_bias: rough_bias.clamp(-0.15, 0.35),
            diffuse_bias: diff_bias.clamp(-0.15, 0.40),
            fuzz_mult: fuzz_mult.clamp(0.5, 2.0),
            aniso_mult: aniso_mult.clamp(0.3, 1.4),
            absorption_mult: abs_mult.clamp(0.70, 1.50),
        }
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

    #[test]
    fn optical_and_mechanical_profiles_respond_to_polymer_covering_and_density() {
        let pa = IndustrialSpec::for_weave_default(crate::WeaveType::PlainSheerNylon);
        let mut pet = pa.clone();
        pet.components[1].material = "PET".into();
        let mut cotton = pa.clone();
        cotton.components[1].material = "Cotton".into();
        let mut dense = pa.clone();
        dense.wales_per_cm *= 1.6;
        dense.courses_per_cm *= 1.5;

        let o_pa = pa.optical_profile();
        let o_pet = pet.optical_profile();
        let o_cotton = cotton.optical_profile();
        let o_dense = dense.optical_profile();

        assert!(o_pet.ior > o_pa.ior);
        assert!(o_pet.roughness_bias < o_pa.roughness_bias);
        assert!(o_cotton.roughness_bias > o_pa.roughness_bias + 0.12);
        assert!(o_cotton.fuzz_mult > o_pa.fuzz_mult);
        assert!(o_cotton.aniso_mult < o_pa.aniso_mult);
        assert!(dense.areal_density_gsm() > pa.areal_density_gsm() * 2.0);
        assert!(o_dense.absorption_mult > o_pa.absorption_mult);

        // Scaling wales/courses down and loop length up at constant yarn length/cm²
        // must keep optical absorption_mult invariant.
        let mut same_len = pa.clone();
        same_len.wales_per_cm = 10.0;
        same_len.courses_per_cm = 18.0;
        same_len.loop_length_mm = pa.loop_length_mm * 4.0;
        assert!((same_len.optical_profile().absorption_mult - o_pa.absorption_mult).abs() < 1e-5);

        let mut tighter = pa.clone();
        tighter.loop_length_mm = 1.1;
        assert!(tighter.cover_factor() > pa.cover_factor());

        // Measured provenance must leave mechanical stiffness scale untouched.
        let mut measured = tighter;
        measured.fabric_source = Source::Measured;
        assert_eq!(measured.mechanical_stiffness_scale(), 1.0);
        assert_eq!(measured.effective_tension_profile(), measured.tension);

        let mut with_machine = pa.clone();
        with_machine.needle_count = Some(400);
        assert!(with_machine.sync_wales_from_machine());
        assert!((with_machine.wales_per_cm - 400.0 / 24.0).abs() < 1e-6);
    }
    #[test]
    fn nominal_stiffness_is_continuous_across_unity_for_authored_extremes() {
        let mut spec = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        spec.components[0].linear_density = 18.0;
        spec.components[0].unit = Unit::D;
        spec.wales_per_cm = 20.0;
        spec.tension.as_mut().unwrap().stiffness_scale = [0.01, 75.0];
        assert_eq!(spec.mechanical_stiffness_scale(), 1.);
        let baseline = spec.effective_tension_profile().unwrap();
        assert_eq!(baseline.stiffness_scale, [0.01, 75.0]);

        for ratio in [0.999, 1.001] {
            let mut nearby = spec.clone();
            nearby.wales_per_cm *= ratio;
            assert!(nearby.validate().is_ok());
            let multiplier = nearby.mechanical_stiffness_scale();
            let effective = nearby.effective_tension_profile().unwrap();
            assert!(effective.validate().is_ok());
            let [soft, stiff] = effective.stiffness_scale;
            assert_eq!(soft, 0.01 * multiplier.max(1.));
            assert_eq!(stiff, 75. * multiplier.min(1.));
            assert!((soft - 0.01).abs() < 0.00001 && (stiff - 75.).abs() < 0.03);
            for (a, b) in effective.table().unwrap().loads([1.5; 2])
                .into_iter().zip(baseline.table().unwrap().loads([1.5; 2])) {
                assert!((a - b).abs() < 2.);
            }

            nearby.fabric_source = Source::Measured;
            assert_eq!(nearby.effective_tension_profile(), nearby.tension);
        }

        spec.tension.as_mut().unwrap().stiffness_scale = [0.05, 20.];
        spec.wales_per_cm *= 2.;
        let effective = spec.effective_tension_profile().unwrap();
        assert_eq!(effective.stiffness_scale, [0.05 * spec.mechanical_stiffness_scale(), 20.]);
    }

}
