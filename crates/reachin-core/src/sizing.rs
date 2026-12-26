//! Optional regional sizing. Rest patterns are independent of body selection.
use crate::product::{Asset, AssetRef, Material, ProductDocument, RestPattern};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, num::NonZeroU32};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Foot,
    Ankle,
    Calf,
    Knee,
    Shaft,
    Cuff,
}

const ORDER: [Region; 6] = [
    Region::Foot,
    Region::Ankle,
    Region::Calf,
    Region::Knee,
    Region::Shaft,
    Region::Cuff,
];

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dimensions {
    pub region: Region,
    /// Distance along the neutral chart from the toe, not a world-space height.
    pub start_mm: f64,
    pub length_mm: f64,
    pub circumference_mm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RestRegion {
    pub dimensions: Dimensions,
    pub needles: NonZeroU32,
    pub courses: NonZeroU32,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub label: String,
    pub body_table: AssetRef,
    /// Both positions use the toe origin. Allowance is included in the foot.
    pub heel_position_mm: f64,
    pub toe_allowance_mm: f64,
    pub regions: [RestRegion; 6],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BodyTable {
    pub source: String,
    pub bodies: Vec<Asset<[Dimensions; 6]>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChartInput {
    pub version: u32,
    pub body_table: Asset<BodyTable>,
    /// Independent pattern identities, compatible with product rest-pattern keys.
    /// This chart does not resolve a ProductDocument's inline rest_pattern.
    pub sizes: Vec<Asset<Size>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "ChartInput")]
pub struct SizeChart(ChartInput);

fn validate_regions(regions: &[Dimensions; 6]) -> Result<(), String> {
    let mut end = 0.0;
    let mut previous_start = None;
    for (d, expected) in regions.iter().zip(ORDER) {
        if d.region != expected {
            return Err(format!("expected {expected:?}, got {:?}", d.region));
        }
        if !d.start_mm.is_finite()
            || d.start_mm < 0.0
            || (d.start_mm - end).abs() > 1e-9
            || (expected == Region::Foot && d.start_mm != 0.0)
        {
            return Err(format!("{expected:?} must start at {end} mm"));
        }
        if previous_start.is_some_and(|start| d.start_mm <= start) {
            return Err(format!(
                "{expected:?} region starts must be strictly increasing"
            ));
        }
        let next_end = d.start_mm + d.length_mm;
        if !next_end.is_finite()
            || next_end <= d.start_mm
            || !d.circumference_mm.is_finite()
            || d.circumference_mm <= 0.0
        {
            return Err(format!("invalid {expected:?} length or circumference"));
        }
        if next_end <= end {
            return Err(format!(
                "{expected:?} region ends must be strictly increasing"
            ));
        }
        previous_start = Some(d.start_mm);
        end = next_end;
    }
    Ok(())
}

impl TryFrom<ChartInput> for SizeChart {
    type Error = String;
    fn try_from(input: ChartInput) -> Result<Self, String> {
        let table = &input.body_table;
        if input.version != 1 {
            return Err(format!("unsupported sizing version {}", input.version));
        }
        if table.data.source.trim().is_empty()
            || table.data.bodies.is_empty()
            || input.sizes.is_empty()
        {
            return Err("sizing requires a source, bodies and sizes".into());
        }
        let mut ids = HashSet::new();
        for key in std::iter::once(&table.key)
            .chain(table.data.bodies.iter().map(|b| &b.key))
            .chain(input.sizes.iter().map(|s| &s.key))
        {
            if key.id.is_empty()
                || key.id.chars().any(|c| c.is_whitespace() || c.is_control())
                || key.revision == 0
                || !ids.insert(&key.id)
            {
                return Err(format!("invalid or conflicting sizing identity {key:?}"));
            }
        }
        for body in &table.data.bodies {
            validate_regions(&body.data).map_err(|e| format!("{}: {e}", body.key.id))?;
        }
        let mut labels = HashSet::new();
        for entry in &input.sizes {
            let size = &entry.data;
            if size.label.is_empty()
                || size.label.trim() != size.label
                || size.label.chars().any(char::is_control)
                || !labels.insert(&size.label)
            {
                return Err(format!(
                    "invalid or conflicting size label {:?}",
                    size.label
                ));
            }
            if size.body_table != table.key {
                return Err(format!(
                    "{}: unresolved body table {:?}",
                    size.label, size.body_table
                ));
            }
            let regions = size.regions.map(|r| r.dimensions);
            validate_regions(&regions).map_err(|e| format!("{}: {e}", size.label))?;
            if !(0.0 <= size.toe_allowance_mm
                && size.toe_allowance_mm < size.heel_position_mm
                && size.heel_position_mm <= regions[0].length_mm)
            {
                return Err(format!(
                    "{}: toe allowance or heel outside foot",
                    size.label
                ));
            }
        }
        Ok(Self(input))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Ease {
    pub mm: f64,
    pub ratio: f64,
}

impl Ease {
    fn between(rest: f64, body: f64) -> Self {
        let mm = rest - body;
        Self {
            mm,
            ratio: mm / body,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RegionEase {
    pub region: Region,
    pub length: Ease,
    pub circumference: Ease,
}

impl SizeChart {
    pub fn input(&self) -> &ChartInput {
        &self.0
    }

    /// Compare the same frozen pattern with any body in its referenced table.
    pub fn compare(&self, label: &str, body_key: &AssetRef) -> Result<[RegionEase; 6], String> {
        let size = self
            .0
            .sizes
            .iter()
            .find(|s| s.data.label == label)
            .ok_or_else(|| format!("unknown size {label}"))?;
        let body = self
            .0
            .body_table
            .data
            .bodies
            .iter()
            .find(|b| &b.key == body_key)
            .ok_or_else(|| format!("unknown body {body_key:?}"))?;
        let report = std::array::from_fn(|i| {
            let rest = size.data.regions[i].dimensions;
            let target = body.data[i];
            RegionEase {
                region: rest.region,
                length: Ease::between(rest.length_mm, target.length_mm),
                circumference: Ease::between(rest.circumference_mm, target.circumference_mm),
            }
        });
        if report
            .iter()
            .any(|r| !r.length.ratio.is_finite() || !r.circumference.ratio.is_finite())
        {
            return Err("unrepresentable ease ratio".into());
        }
        Ok(report)
    }
}

/// A global tube has no evidence for the six individual regions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobalRest {
    pub length_mm: f64,
    pub circumference_mm: f64,
}

impl ProductDocument {
    pub fn global_rest(&self) -> Result<GlobalRest, String> {
        self.validate()?;
        match (&self.rest_pattern.data, &self.material.data) {
            (RestPattern::Legacy(_), Material::Legacy { industrial, .. }) => Ok(GlobalRest {
                length_mm: industrial.relaxed_length_mm,
                circumference_mm: industrial.relaxed_circumference_mm,
            }),
            (
                RestPattern::Nominal {
                    length_mm,
                    circumference_mm,
                },
                _,
            ) => Ok(GlobalRest {
                length_mm: *length_mm,
                circumference_mm: *circumference_mm,
            }),
            _ => Err("missing legacy industrial dimensions".into()),
        }
    }
}
