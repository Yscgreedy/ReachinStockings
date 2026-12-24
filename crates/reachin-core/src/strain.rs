//! Material coordinates of one relaxed tube mapped onto the garment UV chart.
use crate::{Recipe, WeaveType};

#[derive(Clone, Copy, Debug)]
pub struct Reference {
    /// Metres per full U/V interval, including the V crop.
    pub metres: [f32; 2],
    /// Integer counts on the actual garment divided by its UV extent.
    pub frequency: [f32; 2],
}

impl Reference {
    pub fn from_recipe(r: &Recipe) -> Option<Self> {
        let s = r.industrial.as_ref()?;
        s.validate().ok()?;
        if !matches!(
            r.textile.weave_type,
            WeaveType::PlainSheerNylon | WeaveType::MicroRib
        ) {
            return None;
        }
        let [lo, hi] = r.silhouette.coverage_bounds();
        let span = hi - lo;
        let metres = [
            (s.relaxed_circumference_mm / 1000.) as f32,
            (s.relaxed_length_mm / 1000.) as f32 / span,
        ];
        let frequency = [
            (s.relaxed_circumference_mm * s.wales_per_cm / 10.).round() as f32,
            (s.relaxed_length_mm * s.courses_per_cm / 10.).round() as f32 / span,
        ];
        if !metres.iter().all(|x| x.is_finite() && *x > 0.)
            || !frequency.iter().all(|x| x.is_finite() && *x >= 1.)
        {
            return None;
        }
        Some(Self { metres, frequency })
    }
}

/// Column lengths of F, normalized off-diagonal of FᵀF, and area ratio.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strain {
    pub hoop: f32,
    pub axial: f32,
    pub shear: f32,
    pub area: f32,
}

impl Strain {
    /// The existing atlas has a single opening axis. Bias its shape by
    /// transverse vs axial extension, leaving extinction driven by area.
    pub fn opening(self) -> f32 {
        (self.area.sqrt() * self.hoop / self.axial).clamp(0.75, 2.75)
    }

    // Inverse transpose of the in-plane gradient in the local U frame.
    pub fn slope(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let nx = x / self.hoop;
        [
            nx,
            (y - self.axial * self.shear * nx) * self.hoop / self.area,
        ]
        .map(|n| n.clamp(-2., 2.))
    }
}
