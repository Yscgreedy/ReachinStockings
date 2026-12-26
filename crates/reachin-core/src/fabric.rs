//! Per-strand blends and separate knitting feeds.
use crate::{
    industrial::{Covering, IndustrialSpec},
    product::Material,
    yarn_count::{System, YarnCount},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Nominal,
    Measured,
    Legacy,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Density {
    pub kg_m3: f64,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fiber {
    pub material: String,
    pub mass_fraction: f64,
    /// No density is inferred from the name.
    pub density: Option<Density>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Construction {
    Filament { filaments: u32 },
    Textured { filaments: u32 },
    Spun { staple_length_mm: Option<f64> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strand {
    /// Provenance of count, construction and composition, independent of density.
    pub source: Source,
    pub count: YarnCount,
    pub construction: Construction,
    pub fibers: Vec<Fiber>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Yarn {
    pub covering: Covering,
    /// Single strand or core followed by covers from inside out.
    pub strands: Vec<Strand>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Ground,
    Plating,
    Pile,
    Reinforcement,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FabricUse {
    pub role: Role,
    pub yarn: Yarn,
}

/// Checked, ordered feeds. Each strand owns its own mass budget.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<FabricUse>")]
pub struct Fabric(Vec<FabricUse>);

impl TryFrom<Vec<FabricUse>> for Fabric {
    type Error = String;
    fn try_from(uses: Vec<FabricUse>) -> Result<Self, String> {
        if !uses.iter().any(|u| u.role == Role::Ground) {
            return Err("fabric requires a ground yarn".into());
        }
        for (i, feed) in uses.iter().enumerate() {
            let yarn = &feed.yarn;
            if yarn.strands.len() != yarn.covering.count() {
                return Err(format!(
                    "fabric[{i}].yarn: {:?} requires {} strands",
                    yarn.covering,
                    yarn.covering.count()
                ));
            }
            for (j, strand) in yarn.strands.iter().enumerate() {
                strand
                    .validate()
                    .map_err(|e| format!("fabric[{i}].yarn.strands[{j}].{e}"))?;
            }
        }
        Ok(Self(uses))
    }
}

impl Strand {
    fn validate(&self) -> Result<(), String> {
        match self.construction {
            Construction::Filament { filaments: 0 } | Construction::Textured { filaments: 0 } => {
                return Err("construction requires positive filaments".into());
            }
            Construction::Spun {
                staple_length_mm: Some(n),
            } if !n.is_finite() || n <= 0.0 => {
                return Err(
                    "construction.spun.staple_length_mm must be finite and positive".into(),
                );
            }
            _ => {}
        }
        let mut sum = 0.0;
        for (i, f) in self.fibers.iter().enumerate() {
            if f.material.trim().is_empty() || f.material.chars().any(char::is_control) {
                return Err(format!("fibers[{i}].material is invalid"));
            }
            if !(f.mass_fraction > 0.0 && f.mass_fraction <= 1.0) {
                return Err(format!("fibers[{i}].mass_fraction must be in (0, 1]"));
            }
            if f.density
                .as_ref()
                .is_some_and(|d| !d.kg_m3.is_finite() || d.kg_m3 <= 0.0)
            {
                return Err(format!(
                    "fibers[{i}].density.kg_m3 must be finite and positive"
                ));
            }
            sum += f.mass_fraction;
        }
        // Allow one rounding step at the inclusive decimal boundaries.
        if (sum - 1.0).abs() > 1e-9 + f64::EPSILON {
            return Err(format!(
                "fibers mass fractions must sum to 1 ± 1e-9, got {sum}"
            ));
        }
        Ok(())
    }
}

impl Fabric {
    pub fn uses(&self) -> &[FabricUse] {
        &self.0
    }
    /// Missing properties do not prevent nominal product exchange.
    pub fn unknown_properties(&self) -> Vec<String> {
        let mut missing = Vec::new();
        for (i, feed) in self.0.iter().enumerate() {
            for (j, strand) in feed.yarn.strands.iter().enumerate() {
                let path = format!("fabric[{i}].yarn.strands[{j}]");
                if matches!(
                    strand.construction,
                    Construction::Spun {
                        staple_length_mm: None
                    }
                ) {
                    missing.push(format!("{path}.construction.spun.staple_length_mm"));
                }
                for (k, fiber) in strand.fibers.iter().enumerate() {
                    if fiber.density.is_none() {
                        missing.push(format!("{path}.fibers[{k}].density.kg_m3"));
                    }
                }
            }
        }
        missing
    }
}

impl Material {
    /// Read-only projection. The legacy asset retains all process settings,
    /// layer optics, machine parameters and the retired import flag.
    pub fn fabric_uses(&self) -> Result<Vec<FabricUse>, String> {
        let yarn = match self {
            Self::Fabric(fabric) => return Ok(fabric.uses().to_vec()),
            Self::Legacy { industrial, .. } => Yarn::try_from(industrial.as_ref())?,
            Self::SpunCotton { yarn_tex } => Yarn {
                covering: Covering::Plain,
                strands: vec![Strand {
                    source: Source::Nominal,
                    count: YarnCount::new(*yarn_tex, System::Tex)?,
                    construction: Construction::Spun {
                        staple_length_mm: None,
                    },
                    fibers: vec![Fiber {
                        material: "cotton".into(),
                        mass_fraction: 1.0,
                        density: None,
                    }],
                }],
            },
        };
        Ok(vec![FabricUse {
            role: Role::Ground,
            yarn,
        }])
    }
}

impl TryFrom<&IndustrialSpec> for Yarn {
    type Error = String;
    fn try_from(spec: &IndustrialSpec) -> Result<Self, String> {
        spec.validate()?;
        // fabric_source concerns relaxed dimensions, not yarn provenance.
        let densities = if let Some(p) = spec.scy {
            vec![p.core_kg_m3, p.cover_kg_m3]
        } else if let Some(p) = spec.dcy {
            vec![p.core_kg_m3, p.inner_kg_m3, p.outer_kg_m3]
        } else if let Some(p) = spec.acy {
            vec![p.core_kg_m3, p.cover_kg_m3]
        } else {
            vec![]
        };
        let mut strands = Vec::new();
        for (i, c) in spec.components.iter().enumerate() {
            strands.push(Strand {
                source: Source::Legacy,
                count: YarnCount::try_from(c)?,
                construction: Construction::Filament {
                    filaments: c.filaments,
                },
                fibers: vec![Fiber {
                    material: c.material.clone(),
                    mass_fraction: 1.0,
                    density: densities.get(i).map(|&kg_m3| Density {
                        kg_m3,
                        source: Source::Legacy,
                    }),
                }],
            });
        }
        Ok(Self {
            covering: spec.covering,
            strands,
        })
    }
}
