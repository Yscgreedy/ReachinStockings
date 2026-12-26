//! Checked opt-in budgeting for a static render copy of fitted LOD0.
use serde::{Deserialize, Serialize};

/// Whole stocking-pair LOD0, excluding body and accessory meshes.
pub const MAX_RENDER_TRIANGLES: usize = 131_072;
const MAX_SUBDIVISION_LEVELS: u8 = 2;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct RenderTriangleCount(u32);

impl TryFrom<u32> for RenderTriangleCount {
    type Error = &'static str;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        if value == 0 || value as usize > MAX_RENDER_TRIANGLES {
            return Err("render_triangle_budget.triangles must be in 1..=131072");
        }
        Ok(Self(value))
    }
}

impl From<RenderTriangleCount> for u32 {
    fn from(value: RenderTriangleCount) -> Self {
        value.0
    }
}

/// Static render geometry density, independent of knit, surface fit and physics.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "mode", deny_unknown_fields)]
pub enum RenderTriangleBudget {
    #[serde(rename = "original")]
    Original {},
    #[serde(rename = "4x")]
    Fourfold {},
    #[serde(rename = "16x")]
    Sixteenfold {},
    #[serde(rename = "custom")]
    Custom { triangles: RenderTriangleCount },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderBudgetShortfall {
    BetweenUniformSteps,
    ExperimentalLevelLimit,
}

/// A receipt only after verifying the actual prepared render mesh.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RenderBudgetReport {
    pub original_triangles: usize,
    pub target_triangles: usize,
    pub actual_triangles: usize,
    pub subdivision_levels: u8,
    pub shortfall: Option<RenderBudgetShortfall>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderBudgetPlan {
    original_triangles: usize,
    target_triangles: usize,
    expected_triangles: usize,
    subdivision_levels: u8,
    shortfall: Option<RenderBudgetShortfall>,
}

impl RenderTriangleBudget {
    /// Plan the highest complete uniform subdivision that fits the target.
    /// Exact modes reject instead of silently falling back to a lower density.
    pub fn plan(self, original_triangles: usize) -> Result<RenderBudgetPlan, String> {
        if original_triangles == 0 || original_triangles > MAX_RENDER_TRIANGLES {
            return Err(format!(
                "render_triangle_budget: original LOD0 count {original_triangles} must be in 1..={MAX_RENDER_TRIANGLES}"
            ));
        }
        let scaled = |factor| {
            original_triangles.checked_mul(factor).ok_or_else(|| {
                "render_triangle_budget: LOD0 triangle count overflow".to_owned()
            })
        };
        let target_triangles = match self {
            Self::Original {} => original_triangles,
            Self::Fourfold {} => scaled(4)?,
            Self::Sixteenfold {} => scaled(16)?,
            Self::Custom { triangles } => triangles.0 as usize,
        };
        if target_triangles > MAX_RENDER_TRIANGLES || target_triangles < original_triangles {
            return Err(format!(
                "render_triangle_budget: target {target_triangles} must be in {original_triangles}..={MAX_RENDER_TRIANGLES}"
            ));
        }

        let mut expected_triangles = original_triangles;
        let mut subdivision_levels = 0;
        while subdivision_levels < MAX_SUBDIVISION_LEVELS
            && let Some(next) = expected_triangles.checked_mul(4)
            && next <= target_triangles
        {
            expected_triangles = next;
            subdivision_levels += 1;
        }
        let shortfall = (expected_triangles != target_triangles).then_some(
            if subdivision_levels == MAX_SUBDIVISION_LEVELS {
                RenderBudgetShortfall::ExperimentalLevelLimit
            } else {
                RenderBudgetShortfall::BetweenUniformSteps
            },
        );
        Ok(RenderBudgetPlan {
            original_triangles,
            target_triangles,
            expected_triangles,
            subdivision_levels,
            shortfall,
        })
    }
}

impl RenderBudgetPlan {
    pub fn subdivision_levels(self) -> u8 {
        self.subdivision_levels
    }

    pub fn verify(self, actual_triangles: usize) -> Result<RenderBudgetReport, String> {
        if actual_triangles != self.expected_triangles {
            return Err(format!(
                "static render budget: planned {} triangles but produced {actual_triangles}",
                self.expected_triangles
            ));
        }
        Ok(RenderBudgetReport {
            original_triangles: self.original_triangles,
            target_triangles: self.target_triangles,
            actual_triangles,
            subdivision_levels: self.subdivision_levels,
            shortfall: self.shortfall,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_keep_exact_whole_pair_counts() {
        for coarse in [7096, 6390] {
            for (mode, scale, levels) in [
                (RenderTriangleBudget::Original {}, 1, 0),
                (RenderTriangleBudget::Fourfold {}, 4, 1),
                (RenderTriangleBudget::Sixteenfold {}, 16, 2),
            ] {
                let plan = mode.plan(coarse).unwrap();
                assert_eq!(plan.subdivision_levels(), levels);
                let output = plan.verify(coarse * scale).unwrap();
                assert_eq!(output.target_triangles, coarse * scale);
                assert_eq!(output.shortfall, None);
                assert!(plan.verify(coarse * scale + 1).is_err());
            }
        }
    }

    #[test]
    fn custom_budget_reports_an_explicit_uniform_shortfall() {
        let custom = |n| RenderTriangleBudget::Custom {
            triangles: RenderTriangleCount::try_from(n).unwrap(),
        };
        assert_eq!(
            custom(30_000).plan(7096).unwrap().verify(28_384).unwrap().shortfall,
            Some(RenderBudgetShortfall::BetweenUniformSteps)
        );
        assert_eq!(
            custom(120_000).plan(7096).unwrap().verify(113_536).unwrap().shortfall,
            Some(RenderBudgetShortfall::ExperimentalLevelLimit)
        );
        assert!(custom(2).plan(7096).is_err());
    }

    #[test]
    fn rejected_count_never_allocates_or_wraps() {
        assert!(RenderTriangleBudget::Sixteenfold {}.plan(8193).is_err());
        assert!(RenderTriangleBudget::Sixteenfold {}.plan(0).is_err());
        assert!(RenderTriangleBudget::Fourfold {}.plan(usize::MAX).is_err());
        assert!(RenderTriangleCount::try_from(0).is_err());
        assert!(RenderTriangleCount::try_from(131_073).is_err());
    }

    #[test]
    fn serde_rejects_unknown_missing_and_bad_values() {
        for json in [
            r#"{"mode":"unknown"}"#,
            r#"{"mode":"4x","triangles":5}"#,
            r#"{"mode":"custom"}"#,
            r#"{"mode":"custom","triangles":-1}"#,
            r#"{"mode":"custom","triangles":2.5}"#,
            r#"{"mode":"custom","triangles":131073}"#,
            r#"{"mode":"custom","triangles":30,"extra":true}"#,
        ] {
            assert!(serde_json::from_str::<RenderTriangleBudget>(json).is_err(), "{json}");
        }
        let json = r#"{"mode":"custom","triangles":30}"#;
        let value: RenderTriangleBudget = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&value).unwrap(), json);
    }
}
