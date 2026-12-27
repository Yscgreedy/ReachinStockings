//! Needle-centre sampling and two-carrier stitch selection on a declared chart.
//! Only supported knit/purl spans are routed. Eyelets are optical equivalents.
use super::{Boundary, Chart, Extra, Face, Pattern, Swatch, swatch::SIDE};
use crate::{
    fabric::{Fabric, FabricUse, Role, Yarn},
    leg_override::LegSide,
    pattern_layer::{MaskRequest, MaskValue, PatternLayers, PatternSample, SamplePoint},
    product::Asset,
    stitch_chart::{IndexFraction, ReferenceCorner, StitchChart},
    wardrobe::Scope,
};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct YarnSlot {
    pub yarn: Yarn,
    pub linear_rgb: [f64; 3],
}

#[derive(Debug)]
pub struct Program {
    pub base: Pattern,
    pub ground: Asset<YarnSlot>,
    /// One independent decorative carrier, shared by all selected layers.
    pub decoration: Option<Asset<YarnSlot>>,
    pub diameter_mm: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Window {
    /// Canonical start needle/course. A window may cross the U seam once.
    pub start: [u32; 2],
    pub count: [u32; 2],
    pub boundary: Boundary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Ground,
    /// Only the decorative carrier forms this loop.
    Jacquard,
    /// Both carriers form this loop.
    Plating,
}

/// Per-carrier instruction on the composite chart. A float still consumes
/// material, whereas an absent carrier supplies no yarn on this course.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Form,
    Float,
    Absent,
}

impl Selection {
    pub(super) fn knits(self, role: Role) -> bool {
        match role {
            Role::Ground => self != Self::Jacquard,
            Role::Plating => self != Self::Ground,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Cell {
    pub reference: ReferenceCorner,
    pub selection: Selection,
    /// Ground followed by decorative carrier.
    pub actions: [Action; 2],
    pub intent: PatternSample,
    /// No transfer geometry or change to retained mass is implied.
    pub equivalent_aperture: f64,
}

/// Frontmost projected capsule at a base atlas texel.
#[derive(Clone, Copy, Debug)]
pub(super) struct Surface {
    pub role: Role,
    pub z_mm: f64,
    pub axis_rad: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    pub role: Role,
    pub axis_rad: f64,
    pub linear_rgb: [f64; 3],
    /// Already includes equivalent aperture. No other opacity multiplier.
    pub coverage: f64,
}

#[derive(Debug)]
pub struct LocalSwatch {
    chart: Chart,
    cells: Vec<Cell>,
    slots: Vec<Asset<YarnSlot>>,
    geometry: Swatch,
    surface: Vec<Option<Surface>>,
}

impl LocalSwatch {
    pub fn chart(&self) -> &Chart {
        &self.chart
    }
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }
    /// Slots are ordered exactly as the material ledger feeds.
    pub fn slots(&self) -> &[Asset<YarnSlot>] {
        &self.slots
    }
    pub fn geometry(&self) -> &Swatch {
        &self.geometry
    }

    /// One hit per texel at most. An empty texel contributes a pure hole.
    pub fn footprints(&self) -> impl ExactSizeIterator<Item = Option<Footprint>> + '_ {
        let w = self.chart.wales;
        let h = self.cells.len() / w;
        self.surface.iter().enumerate().map(move |(i, hit)| {
            let hit = (*hit)?;
            let x = (2 * (i % SIDE) + 1) * w / (2 * SIDE);
            let y = (2 * (i / SIDE) + 1) * h / (2 * SIDE);
            let cell = &self.cells[y * w + x];
            let slot = &self.slots[usize::from(hit.role == Role::Plating)].data;
            let dye = &cell.intent;
            let linear_rgb = std::array::from_fn(|k| {
                (dye.dye_premul_linear_rgb[k] + (1. - dye.dye_coverage) * slot.linear_rgb[k])
                    .clamp(0., 1.)
            });
            Some(Footprint {
                role: hit.role,
                axis_rad: hit.axis_rad,
                linear_rgb,
                coverage: 1. - cell.equivalent_aperture,
            })
        })
    }
}

impl Program {
    /// The mask provider sees the checked layer's transformed source coordinate.
    /// Binary routing is decided once, after PatternLayer overlap composition.
    pub fn compile(
        &self,
        chart: &StitchChart,
        window: Window,
        layers: &PatternLayers,
        mut mask: impl FnMut(&MaskRequest) -> Result<f64, String>,
    ) -> Result<LocalSwatch, String> {
        let rest = chart.rest();
        let [n, h] = [rest.needles.get(), rest.courses.get()];
        let Window {
            start: [x0, y0],
            count: [w, courses],
            boundary,
        } = window;
        if x0 >= n || y0 >= h || w > n || courses > h - y0 {
            return Err("stitch window outside declared chart".into());
        }
        if self.base == Pattern::TuckMesh {
            return Err(
                "unsupported local geometry: held loops require a multi-course model".into(),
            );
        }
        let mut knit = Chart::repeat(self.base, w as usize, courses as usize, boundary)?;
        let period = match self.base {
            Pattern::Rib1 => 2,
            Pattern::Rib2 => 4,
            _ => 1,
        };
        if x0 + w > n && !n.is_multiple_of(period) {
            return Err("rib repeat does not close across chart seam".into());
        }
        // Align cropped rib windows with the source chart, even at odd starts.
        let repeat = Chart::repeat(self.base, period as usize, 1, Boundary::Finite)?;
        let id = chart.identity();
        let side = match id.side {
            LegSide::Left => Scope::Left,
            LegSide::Right => Scope::Right,
        };
        let mut cells = Vec::with_capacity(knit.needles.len());
        let mut extra = vec![Extra::None; courses as usize];
        for (i, needle) in knit.needles.iter_mut().enumerate() {
            let x = x0 + i as u32 % w;
            let y = i as u32 / w;
            *needle = repeat.needles[(x % period) as usize];
            let reference = chart
                .from_indices(
                    i64::from(x),
                    0.5,
                    IndexFraction {
                        index: y0 + y,
                        fraction: 0.5,
                    },
                )
                .map_err(|e| format!("invalid needle: {e:?}"))?;
            let design_uv = chart
                .project(&reference)
                .map_err(|e| format!("invalid chart: {e:?}"))?
                .canonical_uv;
            let point = SamplePoint {
                piece_id: &id.piece_id,
                side,
                design_uv,
            };
            let values = layers
                .mask_requests(&point)?
                .into_iter()
                .map(|request| {
                    let coverage = mask(&request)?;
                    Ok(MaskValue { request, coverage })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let intent = layers.evaluate(&point, &values)?;
            let [_, jacquard, plating, eyelet] = intent.craft_intent;
            let selection = if jacquard >= 0.5 && plating >= 0.5 {
                return Err("ambiguous equal jacquard and plating support".into());
            } else if jacquard >= 0.5 {
                Selection::Jacquard
            } else if plating >= 0.5 {
                Selection::Plating
            } else {
                Selection::Ground
            };
            if selection != Selection::Ground {
                extra[y as usize] = Extra::Plate(Face::Front)
            }
            cells.push(Cell {
                reference,
                selection,
                actions: [Action::Absent; 2],
                intent,
                equivalent_aperture: eyelet.clamp(0., 1.),
            });
        }
        for row in cells.chunks_mut(w as usize) {
            for (k, role) in [Role::Ground, Role::Plating].into_iter().enumerate() {
                if row.iter().any(|c| c.selection.knits(role)) {
                    for cell in row.iter_mut() {
                        cell.actions[k] = if cell.selection.knits(role) {
                            Action::Form
                        } else {
                            Action::Float
                        };
                    }
                }
            }
        }
        let mut slots = vec![self.ground.clone()];
        if cells.iter().any(|c| c.selection != Selection::Ground) {
            let other = self
                .decoration
                .as_ref()
                .ok_or("missing independent decorative yarn")?;
            if other.key == self.ground.key {
                return Err("duplicate yarn assignment".into());
            }
            slots.push(other.clone());
        }
        if slots.iter().any(|s| {
            !s.key.has_valid_identity() || s.data.linear_rgb.iter().any(|v| !(0.0..=1.).contains(v))
        }) {
            return Err("invalid yarn identity or linear colour".into());
        }
        let feeds = slots
            .iter()
            .zip([Role::Ground, Role::Plating])
            .map(|(slot, role)| FabricUse {
                role,
                yarn: slot.data.yarn.clone(),
            })
            .collect::<Vec<_>>();
        let fabric = Fabric::try_from(feeds)?;
        let pitch = [
            rest.dimensions.circumference_mm / f64::from(n),
            rest.dimensions.length_mm / f64::from(h),
        ];
        let mut surface = vec![None; SIDE * SIDE];
        let geometry = knit.build(
            &fabric,
            pitch,
            self.diameter_mm,
            &extra,
            Some(&cells),
            Some(&mut surface),
        )?;
        Ok(LocalSwatch {
            chart: knit,
            cells,
            slots,
            geometry,
            surface,
        })
    }
}
