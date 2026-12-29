"""Recipe and receipt contract for the optional static LOD0 triangle budget."""

from __future__ import annotations

from typing import Any

__all__ = [
    "DEFAULT_CUSTOM_TARGET",
    "MAX_TRIANGLES",
    "apply_panel_request",
    "describe_receipt",
    "request_from_recipe",
    "validate_request",
    "verify_receipt",
]

FIELD = "render_triangle_budget"
MAX_TRIANGLES = 131_072
MODES = {"original": 1, "4x": 4, "16x": 16}
DEFAULT_CUSTOM_TARGET = 40_000


def validate_request(request: Any) -> dict[str, Any] | None:
    if request is None:
        return None
    if not isinstance(request, dict):
        raise ValueError(f"{FIELD} must be an object or null")
    mode = request.get("mode")
    if not isinstance(mode, str):
        raise ValueError(f"{FIELD}.mode must be original, 4x, 16x or custom")
    if mode in MODES and set(request) == {"mode"}:
        return {"mode": mode}
    if mode == "custom" and set(request) == {"mode", "triangles"}:
        triangles = request["triangles"]
        if type(triangles) is int and 1 <= triangles <= MAX_TRIANGLES:
            return {"mode": mode, "triangles": triangles}
    raise ValueError(
        f"{FIELD}: expected original, 4x, 16x, or custom with integer triangles in 1..={MAX_TRIANGLES}"
    )


def request_from_recipe(recipe: dict[str, Any]) -> dict[str, Any] | None:
    return validate_request(recipe.get("export", {}).get(FIELD))


def apply_panel_request(export: dict[str, Any], mode: str, target: int) -> None:
    if mode == "legacy":
        export.pop(FIELD, None)
    elif mode == "custom":
        export[FIELD] = validate_request({"mode": mode, "triangles": target})
    else:
        export[FIELD] = validate_request({"mode": mode})


def verify_receipt(
    request: dict[str, Any], receipt: Any, actual_triangles: int, has_tangents: bool,
) -> dict[str, Any]:
    """Reject an ignored, malformed or inconsistent request before scene mutation."""
    request = validate_request(request)
    if request is None or not isinstance(receipt, dict):
        raise ValueError("Core did not return a render triangle budget receipt")
    fields = ("original_triangles", "target_triangles", "actual_triangles", "subdivision_levels")
    if any(type(receipt.get(field)) is not int for field in fields) or "shortfall" not in receipt:
        raise ValueError("Invalid render triangle budget receipt")
    original, target, actual, levels = (receipt[field] for field in fields)
    mode = request["mode"]
    expected_target = request["triangles"] if mode == "custom" else original * MODES[mode]
    if not 1 <= original <= expected_target <= MAX_TRIANGLES or target != expected_target:
        raise ValueError("Render triangle budget receipt does not match the requested target")
    expected_actual = original
    expected_levels = 0
    while expected_levels < 2 and expected_actual * 4 <= target:
        expected_actual *= 4
        expected_levels += 1
    expected_shortfall = None
    if expected_actual != target:
        expected_shortfall = (
            "experimental_level_limit" if expected_levels == 2 else "between_uniform_steps"
        )
    if (
        actual != actual_triangles or actual != expected_actual or levels != expected_levels
        or receipt["shortfall"] != expected_shortfall or (levels > 0 and not has_tangents)
    ):
        raise ValueError("Render triangle budget receipt does not match delivered LOD0")
    return receipt


def describe_receipt(
    request: dict[str, Any] | None, receipt: dict[str, Any] | None,
    actual_triangles: int, supported: bool,
) -> str:
    if request is None:
        suffix = "" if supported else " · budget unsupported by core"
        return f"Legacy LOD0 · actual {actual_triangles:,} tris{suffix}"
    assert receipt is not None
    reason = {
        None: "",
        "between_uniform_steps": " · between uniform steps",
        "experimental_level_limit": " · experimental level limit",
    }[receipt["shortfall"]]
    return (
        f"LOD0 {request['mode']} · target {receipt['target_triangles']:,} "
        f"· actual {actual_triangles:,} tris{reason}"
    )
