//! Configuration, validation, and reporting types for adaptive mesh refinement.

use serde::{Deserialize, Serialize};

use crate::render_budget::{MAX_RENDER_TRIANGLES, RenderTriangleCount};

/// Hard ceiling on per-face adaptive subdivision depth.
pub const MAX_ADAPTIVE_SUBDIVISION_LEVEL: u8 = 3;

/// Relative weights for the refinement signal channels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptiveMetricWeights {
    pub curvature: f32,
    pub contact: f32,
    pub strain: f32,
}

impl Default for AdaptiveMetricWeights {
    fn default() -> Self {
        Self {
            curvature: 0.45,
            contact: 0.30,
            strain: 0.25,
        }
    }
}

impl AdaptiveMetricWeights {
    /// Preset using purely geometric signals with strain disabled.
    pub fn geometry_only() -> Self {
        Self {
            curvature: 0.60,
            contact: 0.40,
            strain: 0.0,
        }
    }

    /// Returns `true` when every signal channel weight is zero.
    pub fn is_all_zero(&self) -> bool {
        self.curvature == 0.0 && self.contact == 0.0 && self.strain == 0.0
    }

    /// Validates that each weight is finite and non-negative.
    ///
    /// Individual channels may be `0.0` to disable them, and all-zero weights
    /// are permitted so callers can deterministically emit a level-0 baseline
    /// without dividing by zero or producing `NaN`.
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("curvature", self.curvature),
            ("contact", self.contact),
            ("strain", self.strain),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!(
                    "adaptive_refinement.weights.{name} must be finite and >= 0.0, got {value}"
                ));
            }
        }
        Ok(())
    }
}

/// Per-zone priority multipliers applied to the combined refinement metric.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptivePriorityMultipliers {
    pub knee: f32,
    pub ankle: f32,
    pub cuff: f32,
    pub toe_transition: f32,
    pub default_zone: f32,
}

impl Default for AdaptivePriorityMultipliers {
    fn default() -> Self {
        Self {
            knee: 1.75,
            ankle: 1.75,
            cuff: 1.50,
            toe_transition: 1.85,
            default_zone: 1.0,
        }
    }
}

impl AdaptivePriorityMultipliers {
    /// Preset assigning equal priority (`1.0`) to every anatomical zone.
    pub fn uniform() -> Self {
        Self {
            knee: 1.0,
            ankle: 1.0,
            cuff: 1.0,
            toe_transition: 1.0,
            default_zone: 1.0,
        }
    }

    /// Validates that all multipliers are finite and non-negative, with `default_zone > 0.0`.
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("knee", self.knee),
            ("ankle", self.ankle),
            ("cuff", self.cuff),
            ("toe_transition", self.toe_transition),
            ("default_zone", self.default_zone),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!(
                    "adaptive_refinement.zone_multipliers.{name} must be finite and >= 0.0, got {value}"
                ));
            }
        }
        if self.default_zone <= 0.0 {
            return Err(format!(
                "adaptive_refinement.zone_multipliers.default_zone must be > 0.0, got {}",
                self.default_zone
            ));
        }
        Ok(())
    }
}

/// Configuration controlling adaptive subdivision under a target triangle budget.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptiveRefinementConfig {
    pub target_triangles: RenderTriangleCount,
    pub max_level: u8,
    pub weights: AdaptiveMetricWeights,
    pub zone_multipliers: AdaptivePriorityMultipliers,
    pub contact_reconstruct: bool,
}

impl AdaptiveRefinementConfig {
    /// Validates the configuration against an input coarse triangle count.
    pub fn validate(&self, original_triangles: usize) -> Result<(), String> {
        if original_triangles == 0 || original_triangles > MAX_RENDER_TRIANGLES {
            return Err(format!(
                "adaptive_refinement: original_triangles {original_triangles} must be in 1..={MAX_RENDER_TRIANGLES}"
            ));
        }
        let target = u32::from(self.target_triangles) as usize;
        if target < original_triangles {
            return Err(format!(
                "adaptive_refinement: target_triangles {target} must be >= original_triangles {original_triangles}"
            ));
        }
        if self.max_level == 0 || self.max_level > MAX_ADAPTIVE_SUBDIVISION_LEVEL {
            return Err(format!(
                "adaptive_refinement: max_level {} must be in 1..={MAX_ADAPTIVE_SUBDIVISION_LEVEL}",
                self.max_level
            ));
        }
        self.weights.validate()?;
        self.zone_multipliers.validate()?;
        Ok(())
    }
}

/// Reason why adaptive refinement stopped short of the requested triangle budget.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdaptiveBudgetShortfall {
    GradingClosureLimit,
    MaxLevelLimit,
    ZeroSignal,
}

/// Verification receipt describing the realized adaptive mesh refinement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdaptiveBudgetReport {
    pub original_triangles: usize,
    pub target_triangles: usize,
    pub actual_triangles: usize,
    pub budget_utilization: f32,
    pub max_level_requested: u8,
    pub max_level_used: u8,
    /// Number of coarse faces assigned subdivision level 0, 1, 2, or 3.
    pub level_face_counts: [usize; 4],
    pub green_transition_faces: usize,
    pub shortfall: Option<AdaptiveBudgetShortfall>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config(target: u32) -> AdaptiveRefinementConfig {
        AdaptiveRefinementConfig {
            target_triangles: RenderTriangleCount::try_from(target).unwrap(),
            max_level: MAX_ADAPTIVE_SUBDIVISION_LEVEL,
            weights: AdaptiveMetricWeights::default(),
            zone_multipliers: AdaptivePriorityMultipliers::default(),
            contact_reconstruct: true,
        }
    }

    #[test]
    fn default_and_presets_validate() {
        let weights = AdaptiveMetricWeights::default();
        assert_eq!(weights.curvature, 0.45);
        assert_eq!(weights.contact, 0.30);
        assert_eq!(weights.strain, 0.25);
        assert!(!weights.is_all_zero());
        weights.validate().unwrap();

        let geom = AdaptiveMetricWeights::geometry_only();
        assert_eq!(geom.curvature, 0.60);
        assert_eq!(geom.contact, 0.40);
        assert_eq!(geom.strain, 0.0);
        assert!(!geom.is_all_zero());
        geom.validate().unwrap();

        let zero = AdaptiveMetricWeights {
            curvature: 0.0,
            contact: 0.0,
            strain: 0.0,
        };
        assert!(zero.is_all_zero());
        zero.validate().unwrap();

        let mult = AdaptivePriorityMultipliers::default();
        assert_eq!(mult.knee, 1.75);
        assert_eq!(mult.ankle, 1.75);
        assert_eq!(mult.cuff, 1.50);
        assert_eq!(mult.toe_transition, 1.85);
        assert_eq!(mult.default_zone, 1.0);
        mult.validate().unwrap();

        let uniform = AdaptivePriorityMultipliers::uniform();
        assert_eq!(uniform.knee, 1.0);
        assert_eq!(uniform.ankle, 1.0);
        assert_eq!(uniform.cuff, 1.0);
        assert_eq!(uniform.toe_transition, 1.0);
        assert_eq!(uniform.default_zone, 1.0);
        uniform.validate().unwrap();

        sample_config(16_000).validate(7_096).unwrap();
    }

    #[test]
    fn serde_round_trip_and_deny_unknown_fields() {
        let config = sample_config(24_000);
        let json = serde_json::to_string(&config).unwrap();
        let decoded: AdaptiveRefinementConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, config);

        let report = AdaptiveBudgetReport {
            original_triangles: 7_096,
            target_triangles: 24_000,
            actual_triangles: 23_800,
            budget_utilization: 23_800.0 / 24_000.0,
            max_level_requested: 3,
            max_level_used: 2,
            level_face_counts: [1_000, 3_500, 2_596, 0],
            green_transition_faces: 412,
            shortfall: Some(AdaptiveBudgetShortfall::GradingClosureLimit),
        };
        let report_json = serde_json::to_string(&report).unwrap();
        assert!(report_json.contains(r#""shortfall":"grading_closure_limit""#));
        let decoded_report: AdaptiveBudgetReport = serde_json::from_str(&report_json).unwrap();
        assert_eq!(decoded_report, report);

        assert!(
            serde_json::from_str::<AdaptiveMetricWeights>(
                r#"{"curvature":0.5,"contact":0.5,"strain":0.0,"extra":1.0}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<AdaptivePriorityMultipliers>(
                r#"{"knee":1.0,"ankle":1.0,"cuff":1.0,"toe_transition":1.0,"default_zone":1.0,"extra":1.0}"#
            )
            .is_err()
        );
        let unknown_config = format!(r#"{},"extra":true}}"#, &json[..json.len() - 1]);
        assert!(serde_json::from_str::<AdaptiveRefinementConfig>(&unknown_config).is_err());
    }

    #[test]
    fn rejects_invalid_weights() {
        for bad in [-0.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(
                AdaptiveMetricWeights {
                    curvature: bad,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
            assert!(
                AdaptiveMetricWeights {
                    contact: bad,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
            assert!(
                AdaptiveMetricWeights {
                    strain: bad,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
    }

    #[test]
    fn rejects_invalid_zone_multipliers() {
        for bad in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(
                AdaptivePriorityMultipliers {
                    knee: bad,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
            assert!(
                AdaptivePriorityMultipliers {
                    default_zone: bad,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }

        assert!(
            AdaptivePriorityMultipliers {
                default_zone: 0.0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn rejects_invalid_levels_and_triangle_counts() {
        let mut zero_level = sample_config(16_000);
        zero_level.max_level = 0;
        assert!(zero_level.validate(7_096).is_err());

        let mut high_level = sample_config(16_000);
        high_level.max_level = MAX_ADAPTIVE_SUBDIVISION_LEVEL + 1;
        assert!(high_level.validate(7_096).is_err());

        let cfg = sample_config(5_000);
        assert!(cfg.validate(7_096).is_err());
        assert!(cfg.validate(0).is_err());
        assert!(cfg.validate(MAX_RENDER_TRIANGLES + 1).is_err());
    }
}
