//! Export-only Studio budget selection and verified exporter receipt formatting.

use reachin_core::render_budget::{
    MAX_RENDER_TRIANGLES, RenderBudgetReport, RenderBudgetShortfall, RenderTriangleBudget,
    RenderTriangleCount,
};

const DEFAULT_CUSTOM_TARGET: u32 = 40_000;

pub(super) fn custom_target_text(request: Option<RenderTriangleBudget>) -> String {
    match request {
        Some(RenderTriangleBudget::Custom { triangles }) => u32::from(triangles).to_string(),
        _ => DEFAULT_CUSTOM_TARGET.to_string(),
    }
}

pub(super) fn parse_custom_target(text: &str) -> Result<RenderTriangleBudget, String> {
    let invalid = || format!("请输入 1–{MAX_RENDER_TRIANGLES} 的整数三角面数；原导出设置未修改。");
    let n = text.trim().parse::<u32>().map_err(|_| invalid())?;
    let triangles = RenderTriangleCount::try_from(n).map_err(|_| invalid())?;
    Ok(RenderTriangleBudget::Custom { triangles })
}

pub(super) fn selection_label(request: Option<RenderTriangleBudget>) -> String {
    match request {
        None => "关闭（沿用原有导出）".into(),
        Some(RenderTriangleBudget::Original {}) => "原始面数（校验回执）".into(),
        Some(RenderTriangleBudget::Fourfold {}) => "原始面数 ×4".into(),
        Some(RenderTriangleBudget::Sixteenfold {}) => "原始面数 ×16".into(),
        Some(RenderTriangleBudget::Custom { triangles }) => {
            format!("自定义上限 {} 三角面", u32::from(triangles))
        }
    }
}

pub(super) fn checked_receipt_summary(
    request: Option<RenderTriangleBudget>,
    actual_triangles: usize,
    receipt: Option<RenderBudgetReport>,
) -> Result<Option<String>, String> {
    match (request, receipt) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err("未启用面数预算但导出返回了额外回执".into()),
        (Some(_), None) => Err("导出未返回请求的面数预算回执".into()),
        (Some(request), Some(receipt)) => {
            let expected = request.plan(receipt.original_triangles)?.verify(actual_triangles)?;
            if expected != receipt {
                return Err("实际导出面数与预算回执不一致".into());
            }
            let reason = match receipt.shortfall {
                Some(RenderBudgetShortfall::BetweenUniformSteps) => {
                    "；未达目标：只能使用完整均匀细分档位"
                }
                Some(RenderBudgetShortfall::ExperimentalLevelLimit) => {
                    "；未达目标：实验细分级数上限"
                }
                None => "",
            };
            Ok(Some(format!(
                "静态袜体 LOD0 预算：原始 {} / 目标 {} / 实出 {} 三角面（细分 {} 级）{}",
                receipt.original_triangles,
                receipt.target_triangles,
                actual_triangles,
                receipt.subdivision_levels,
                reason,
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_target_is_strict_and_does_not_clamp() {
        for value in ["", "0", "-1", "1.5", "NaN", "1e3", "131073", "4294967296"] {
            assert!(parse_custom_target(value).is_err(), "{value}");
        }
        for value in [1, 40_000, 131_072] {
            let request = parse_custom_target(&format!(" {value} ")).unwrap();
            assert_eq!(custom_target_text(Some(request)), value.to_string());
        }
        assert_eq!(custom_target_text(None), "40000");
    }

    #[test]
    fn receipt_uses_actual_export_geometry_not_live_preview_estimates() {
        for (request, original, actual) in [
            (RenderTriangleBudget::Original {}, 7_096, 7_096),
            (RenderTriangleBudget::Fourfold {}, 7_096, 28_384),
            (RenderTriangleBudget::Sixteenfold {}, 6_390, 102_240),
            (parse_custom_target("30000").unwrap(), 7_096, 28_384),
            (parse_custom_target("120000").unwrap(), 7_096, 113_536),
        ] {
            let receipt = request.plan(original).unwrap().verify(actual).unwrap();
            let summary = checked_receipt_summary(Some(request), actual, Some(receipt))
                .unwrap().unwrap();
            assert!(summary.contains(&format!("实出 {actual}")));
            match receipt.shortfall {
                Some(RenderBudgetShortfall::BetweenUniformSteps) => {
                    assert!(summary.contains("完整均匀细分档位"));
                }
                Some(RenderBudgetShortfall::ExperimentalLevelLimit) => {
                    assert!(summary.contains("实验细分级数上限"));
                }
                None => assert!(!summary.contains("未达目标")),
            }
        }
    }

    #[test]
    fn disabled_missing_and_contradictory_receipts_are_not_silent_successes() {
        let request = RenderTriangleBudget::Fourfold {};
        let receipt = request.plan(5_306).unwrap().verify(21_224).unwrap();
        assert_eq!(checked_receipt_summary(None, 5_306, None).unwrap(), None);
        assert!(checked_receipt_summary(None, 21_224, Some(receipt)).is_err());
        assert!(checked_receipt_summary(Some(request), 21_224, None).is_err());
        assert!(checked_receipt_summary(Some(request), 5_306, Some(receipt)).is_err());
        let mut wrong = receipt;
        wrong.target_triangles = 21_225;
        assert!(checked_receipt_summary(Some(request), 21_224, Some(wrong)).is_err());
        assert!(checked_receipt_summary(
            Some(RenderTriangleBudget::Sixteenfold {}), 21_224, Some(receipt),
        ).is_err());
    }
}
