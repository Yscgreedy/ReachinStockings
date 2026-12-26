//! Nominal yarn counts and equal-ply constructions, independent of legacy optics.
use crate::industrial::{Unit, Yarn};
use serde::{Deserialize, Serialize};

// One English cotton hank is 840 yd. Convert lb/hank to g/km.
const COTTON_FACTOR: f64 = 453.59237 * 1000.0 / (840.0 * 0.9144);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum System {
    D,
    #[serde(rename = "dtex")]
    Dtex,
    #[serde(rename = "tex")]
    Tex,
    NeCotton,
    NmMetric,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    value: f64,
    system: System,
}

/// Keep the authored count intact. Only the derived tex (g/km) enters calculations.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "Input")]
pub struct YarnCount {
    #[serde(flatten)]
    input: Input,
    #[serde(skip)]
    tex: f64,
}

fn positive(value: f64) -> Result<f64, &'static str> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err("yarn count must be finite and positive")
    }
}

impl TryFrom<Input> for YarnCount {
    type Error = &'static str;

    fn try_from(input: Input) -> Result<Self, Self::Error> {
        let value = positive(input.value)?;
        let tex = match input.system {
            System::D => value / 9.0,
            System::Dtex => value / 10.0,
            System::Tex => value,
            System::NeCotton => COTTON_FACTOR / value,
            System::NmMetric => 1000.0 / value,
        };
        Ok(Self {
            input,
            tex: positive(tex)?,
        })
    }
}

impl TryFrom<&Yarn> for YarnCount {
    type Error = &'static str;

    fn try_from(yarn: &Yarn) -> Result<Self, Self::Error> {
        let system = match yarn.unit {
            Unit::D => System::D,
            Unit::Dtex => System::Dtex,
        };
        Self::new(yarn.linear_density, system)
    }
}

impl YarnCount {
    pub fn new(value: f64, system: System) -> Result<Self, &'static str> {
        Input { value, system }.try_into()
    }

    pub fn authored(self) -> (f64, System) {
        (self.input.value, self.input.system)
    }

    pub fn tex(self) -> f64 {
        self.tex
    }

    pub fn in_system(self, system: System) -> Result<f64, &'static str> {
        if system == self.input.system {
            return Ok(self.input.value);
        }
        positive(match system {
            System::D => self.tex * 9.0,
            System::Dtex => self.tex * 10.0,
            System::Tex => self.tex,
            System::NeCotton => COTTON_FACTOR / self.tex,
            System::NmMetric => 1000.0 / self.tex,
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    Single,
    Finished,
}

/// Identical singles, with no mass loss. Contraction is (L_single − L_finished)/L_single.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlyInput {
    pub count: YarnCount,
    pub basis: Basis,
    pub plies: u32,
    /// None means unknown. Set Some(0.0) for an ideal no-contraction calculation.
    pub contraction: Option<f64>,
}

/// Resolved nominal linear densities. Unknown contraction leaves the other basis unknown.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "PlyInput")]
pub struct PlySpec {
    #[serde(flatten)]
    input: PlyInput,
    #[serde(skip)]
    single_tex: Option<f64>,
    #[serde(skip)]
    finished_tex: Option<f64>,
}

impl TryFrom<PlyInput> for PlySpec {
    type Error = &'static str;

    fn try_from(input: PlyInput) -> Result<Self, Self::Error> {
        if input.plies == 0 {
            return Err("plies must be positive");
        }
        if let Some(c) = input.contraction {
            if !(0.0..1.0).contains(&c) {
                return Err("contraction must be in [0, 1)");
            }
            if input.plies == 1 && c != 0.0 {
                return Err("a single yarn cannot have plying contraction");
            }
        }
        let tex = input.count.tex();
        let (single_tex, finished_tex) = match (input.plies, input.basis) {
            (1, _) => (Some(tex), Some(tex)),
            (_, Basis::Single) => (
                Some(tex),
                input
                    .contraction
                    .map(|c| positive(tex * f64::from(input.plies) / (1.0 - c)))
                    .transpose()?,
            ),
            (_, Basis::Finished) => (
                input
                    .contraction
                    .map(|c| positive(tex * (1.0 - c) / f64::from(input.plies)))
                    .transpose()?,
                Some(tex),
            ),
        };
        Ok(Self {
            input,
            single_tex,
            finished_tex,
        })
    }
}

impl PlySpec {
    pub fn authored(self) -> PlyInput {
        self.input
    }

    pub fn single_tex(self) -> Option<f64> {
        self.single_tex
    }

    pub fn finished_tex(self) -> Option<f64> {
        self.finished_tex
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual / expected - 1.0).abs() <= 1e-9,
            "{actual} vs {expected}"
        );
    }

    #[test]
    fn counts_convert_through_mass_per_length_both_ways() {
        let equivalents = [
            (System::Tex, 1.0, "tex"),
            (System::D, 9.0, "D"),
            (System::Dtex, 10.0, "dtex"),
            (System::NeCotton, 590.5412474482356, "NeCotton"),
            (System::NmMetric, 1000.0, "NmMetric"),
        ];
        for (system, value, label) in equivalents {
            let raw = json!({"value":value, "system":label});
            let count: YarnCount = serde_json::from_value(raw.clone()).unwrap();
            assert_eq!(count.authored(), (value, system));
            assert_eq!(serde_json::to_value(count).unwrap(), raw);
            close(count.tex(), 1.0);
            for (other, expected, _) in equivalents {
                let converted = count.in_system(other).unwrap();
                close(converted, expected);
                close(
                    YarnCount::new(converted, other)
                        .unwrap()
                        .in_system(system)
                        .unwrap(),
                    value,
                );
            }
        }
        let count = YarnCount::new(25.0, System::Tex).unwrap();
        close(
            count.in_system(System::NeCotton).unwrap(),
            23.621649897929423,
        );
        close(count.in_system(System::NmMetric).unwrap(), 40.0);
        close(YarnCount::new(40.0, System::NmMetric).unwrap().tex(), 25.0);
    }

    fn ne30(plies: u32, contraction: Option<f64>) -> PlyInput {
        PlyInput {
            count: YarnCount::new(30.0, System::NeCotton).unwrap(),
            basis: Basis::Single,
            plies,
            contraction,
        }
    }

    #[test]
    fn cotton_singles_and_finished_counts_use_distinct_bases() {
        let single = 19.68470824827452;
        let one = PlySpec::try_from(ne30(1, None)).unwrap();
        close(one.finished_tex().unwrap(), single);
        let two = PlySpec::try_from(ne30(2, Some(0.0))).unwrap();
        close(two.single_tex().unwrap(), single);
        close(two.finished_tex().unwrap(), 2.0 * single);
        let twisted = PlySpec::try_from(ne30(2, Some(0.05))).unwrap();
        let resultant = 2.0 * single / 0.95;
        close(twisted.finished_tex().unwrap(), resultant);
        let from_finished = PlySpec::try_from(PlyInput {
            basis: Basis::Finished,
            count: YarnCount::new(resultant, System::Tex).unwrap(),
            ..twisted.authored()
        })
        .unwrap();
        close(from_finished.single_tex().unwrap(), single);
        close(from_finished.finished_tex().unwrap(), resultant);
    }

    #[test]
    fn unknown_contraction_survives_round_trip_in_both_directions() {
        for basis in [Basis::Single, Basis::Finished] {
            let input = PlyInput {
                basis,
                ..ne30(2, None)
            };
            let spec = PlySpec::try_from(input).unwrap();
            assert_eq!(
                spec.single_tex(),
                (basis == Basis::Single).then_some(input.count.tex())
            );
            assert_eq!(
                spec.finished_tex(),
                (basis == Basis::Finished).then_some(input.count.tex())
            );
            let json = serde_json::to_value(spec).unwrap();
            assert_eq!(json, serde_json::to_value(input).unwrap());
            assert_eq!(serde_json::from_value::<PlySpec>(json).unwrap(), spec);
        }
    }

    #[test]
    fn rejects_ambiguous_counts_and_invalid_numbers() {
        for value in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(YarnCount::new(value, System::NeCotton).is_err());
        }
        for raw in [
            r#"{"value":30}"#,
            r#"{"value":30,"system":"Ne"}"#,
            r#"{"value":30,"system":"tex","system":"D"}"#,
            r#"{"value":0,"system":"tex"}"#,
            r#"{"value":30,"system":"tex","plies":2}"#,
        ] {
            assert!(serde_json::from_str::<YarnCount>(raw).is_err());
        }
        let huge = YarnCount::new(f64::MAX, System::Tex).unwrap();
        assert!(huge.in_system(System::D).is_err());
        assert!(
            PlySpec::try_from(PlyInput {
                count: huge,
                ..ne30(2, Some(0.0))
            })
            .is_err()
        );
        assert!(PlySpec::try_from(ne30(2, Some(f64::NAN))).is_err());
        for input in [
            ne30(0, None),
            ne30(1, Some(0.2)),
            ne30(2, Some(-0.1)),
            ne30(2, Some(1.0)),
        ] {
            assert!(
                serde_json::from_value::<PlySpec>(serde_json::to_value(input).unwrap()).is_err()
            );
        }
        let mut raw = serde_json::to_value(ne30(2, None)).unwrap();
        raw.as_object_mut().unwrap().remove("basis");
        assert!(serde_json::from_value::<PlySpec>(raw).is_err());
    }

    #[test]
    fn legacy_preset_components_keep_authored_count_and_unit() {
        for name in crate::preset_names() {
            let recipe = crate::find_preset(name).unwrap();
            for yarn in &recipe.industrial.components {
                let count = YarnCount::try_from(yarn).unwrap();
                let old = serde_json::to_value(yarn).unwrap();
                let new = serde_json::to_value(count).unwrap();
                assert_eq!(old["linear_density"], new["value"]);
                assert_eq!(old["unit"], new["system"]);
                close(count.in_system(System::D).unwrap(), yarn.denier());
            }
        }
    }
}
