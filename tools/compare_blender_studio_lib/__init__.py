"""Pure-Python helpers for tools/compare_blender_studio.py."""

from .metrics import (
    _vec_cross,
    _vec_dot,
    _vec_norm,
    _vec_sub,
    analyze_leg_region_rgb,
    compute_projected_leg_rois,
    linear_luma_from_rgb8,
    orbit_eye_m,
    project_point_y_up,
    srgb_to_linear,
)
from .reporting import (
    format_markdown_report,
    load_rgb_bytes,
    write_3col_contact_sheet,
)
from .validation import (
    EXPECTED_CORNER_KEYS,
    LEG_REGIONS,
    REQUIRED_WIRING,
    _eval_opacity_v1_py,
    _vec_max_abs_diff,
    evidence_status,
    full_comparison_verified,
    run_fault_injection_suite,
    validate_layer1_parity,
    validate_layer2_optics,
    validate_layer3_beauty,
)

__all__ = [
    "EXPECTED_CORNER_KEYS",
    "LEG_REGIONS",
    "REQUIRED_WIRING",
    "_eval_opacity_v1_py",
    "_vec_cross",
    "_vec_dot",
    "_vec_max_abs_diff",
    "_vec_norm",
    "_vec_sub",
    "analyze_leg_region_rgb",
    "compute_projected_leg_rois",
    "evidence_status",
    "format_markdown_report",
    "full_comparison_verified",
    "linear_luma_from_rgb8",
    "load_rgb_bytes",
    "orbit_eye_m",
    "project_point_y_up",
    "run_fault_injection_suite",
    "srgb_to_linear",
    "validate_layer1_parity",
    "validate_layer2_optics",
    "validate_layer3_beauty",
    "write_3col_contact_sheet",
]
