"""Pure-Python layered parity validation and fault-injection suite.

Must remain importable with Python stdlib only for CI unit tests.
"""

from __future__ import annotations

import copy
import math
from typing import Any

from .metrics import _vec_norm, _vec_sub, orbit_eye_m, srgb_to_linear

LEG_REGIONS = ("ankle", "calf", "knee", "thigh", "welt")
EXPECTED_CORNER_KEYS = {(region, side) for region in LEG_REGIONS for side in ("negative_x", "positive_x")}
REQUIRED_WIRING = ("base_color_linked", "alpha_linked", "optics_alpha_linked", "normal_linked", "displacement_linked")


def _vec_max_abs_diff(a: list[float], b: list[float], dimensions: int) -> float:
    if len(a) != dimensions or len(b) != dimensions:
        return math.inf
    if not all(math.isfinite(x) for x in (*a, *b)):
        return math.inf
    return max(abs(x - y) for x, y in zip(a, b))


def evidence_status(passed: bool, observed: int, required: int) -> str:
    if not passed:
        return "failed"
    if observed == 0:
        return "unverified"
    return "verified" if observed == required else "partial"


def full_comparison_verified(
    *, blender_present: bool, gpu_status: str, fresh_build: bool,
    clean_unchanged_source: bool, all_samples: bool, legacy_checks: bool,
    live_fault: bool,
) -> bool:
    """Only a complete, versioned run qualifies for full comparison evidence."""
    return all((blender_present, gpu_status == "verified", fresh_build,
                clean_unchanged_source, all_samples, legacy_checks, live_fault))


def validate_layer1_parity(
    legacy_l1: dict[str, Any],
    native_l1: dict[str, Any],
    tol: dict[str, Any],
    frozen: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Compare the two host readbacks and, for the baseline, frozen #60 anchors."""
    errors: list[str] = []
    if int(legacy_l1["vertex_count"]) != int(native_l1["vertex_count"]):
        errors.append(
            f"vertex_count mismatch: legacy={legacy_l1['vertex_count']} vs native={native_l1['vertex_count']}"
        )
    if int(legacy_l1["triangles"]) != int(native_l1["triangles"]):
        errors.append(
            f"triangles mismatch: legacy={legacy_l1['triangles']} vs native={native_l1['triangles']}"
        )
    if _vec_max_abs_diff([legacy_l1["denier"]], [native_l1["denier"]], 1) > tol["material"]:
        errors.append(
            f"denier mismatch: legacy={legacy_l1.get('denier')} vs native={native_l1.get('denier')}"
        )

    # Compare corresponding sample corners (by region + side)
    legacy_map = {(s["region"], s["side"]): s for s in legacy_l1["samples"]}
    native_map = {(s["region"], s["side"]): s for s in native_l1["samples"]}
    for name, col, samples in (("legacy", legacy_l1, legacy_map), ("native", native_l1, native_map)):
        if set(samples) != EXPECTED_CORNER_KEYS or len(col["samples"]) != len(EXPECTED_CORNER_KEYS):
            errors.append(f"{name}: expected ten unique anatomical corner samples")
        if col.get("resolution") != 512:
            errors.append(f"{name}: expected the 512px Optics V1 and BaseColor textures")
    if frozen is not None:
        fixed_map = {(s["region"], s["side"]): s for s in frozen["samples"]}
        for name, col, samples in (("legacy", legacy_l1, legacy_map), ("native", native_l1, native_map)):
            for field in ("triangles", "resolution"):
                if col.get(field) != frozen[field]:
                    errors.append(f"{name}: frozen {field} mismatch")
            for key in sorted(fixed_map.keys() & samples.keys()):
                row, expected = samples[key], fixed_map[key]
                for field, dims in (("position_m", 3), ("normal", 3), ("uv", 2),
                                    ("optics_rgb8", 3), ("pixel", 2)):
                    if _vec_max_abs_diff(row[field], expected[field], dims) > tol.get(field, 0):
                        errors.append(f"{name} {key}: frozen {field} mismatch")
                if row["corner"] != expected["corner"] or abs(row["alpha8"] - expected["alpha8"]) > tol["alpha8"]:
                    errors.append(f"{name} {key}: frozen corner or alpha8 mismatch")
        for field in ("vertex_count", "index_crc32"):
            if native_l1.get(field) != frozen[field]:
                errors.append(f"native: frozen {field} mismatch")
        for name, col in (("legacy", legacy_l1), ("native", native_l1)):
            if _vec_max_abs_diff([col["denier"]], [frozen["material"]["denier"]], 1) > tol["material"]:
                errors.append(f"{name}: frozen denier mismatch")

    max_pos_err = 0.0
    max_nrm_err = 0.0
    max_uv_err = 0.0
    max_tan_err = 0.0
    max_opt_err = 0
    max_alpha_err = 0

    for key in sorted(legacy_map.keys() & native_map.keys()):
        ls, ns = legacy_map[key], native_map[key]
        pe = _vec_max_abs_diff(ls["position_m"], ns["position_m"], 3)
        ne = _vec_max_abs_diff(ls["normal"], ns["normal"], 3)
        ue = _vec_max_abs_diff(ls["uv"], ns["uv"], 2)
        te = _vec_max_abs_diff(ls["tangent"], ns["tangent"], 4)
        oe = _vec_max_abs_diff(ls["optics_rgb8"], ns["optics_rgb8"], 3)
        ae = abs(int(ls["alpha8"]) - int(ns["alpha8"]))
        max_pos_err = max(max_pos_err, pe)
        max_nrm_err = max(max_nrm_err, ne)
        max_uv_err = max(max_uv_err, ue)
        max_tan_err = max(max_tan_err, te)
        max_opt_err = max(max_opt_err, oe)
        max_alpha_err = max(max_alpha_err, ae)
        if pe > float(tol["position_m"]):
            errors.append(f"{key} position_m err {pe:.3e} > {tol['position_m']}")
        if ne > float(tol["normal"]):
            errors.append(f"{key} normal err {ne:.3e} > {tol['normal']}")
        if ue > float(tol["uv"]):
            errors.append(f"{key} uv err {ue:.3e} > {tol['uv']}")
        if te > tol["tangent"] or abs(ls["tangent"][3]) != 1 or abs(ns["tangent"][3]) != 1:
            errors.append(f"{key} Blender-recomputed tangent/sign mismatch")
        if ls["corner"] != ns["corner"] or ls["pixel"] != ns["pixel"]:
            errors.append(f"{key} corner or sampled pixel mismatch")
        if oe > int(tol["optics_rgb8"]):
            errors.append(f"{key} optics_rgb8 err {oe} > {tol['optics_rgb8']}")
        if ae > int(tol["alpha8"]):
            errors.append(f"{key} alpha8 err {ae} > {tol['alpha8']}")

    # Strict CRC32 check if legacy wasn't split by glTF importer vertices (note: Blender glTF
    # importer can reorder/split vertices at UV seams, so we record both CRC32 values and
    # strictly enforce native CRC32 against #60 asset_contract when present).
    crc_match = legacy_l1.get("index_crc32") == native_l1.get("index_crc32")

    for col_name, col in (("legacy_glb", legacy_l1), ("native_plugin", native_l1)):
        wiring = col.get("wiring") or {}
        if any(wiring.get(key) is not True for key in REQUIRED_WIRING):
            errors.append(f"{col_name} incomplete material wiring: {wiring}")

    if (native_l1.get("material") or {}).get("base_alpha_mode") != "CHANNEL_PACKED":
        errors.append("native_plugin BaseColor must keep RGB and alpha independent (CHANNEL_PACKED)")

    return {
        "passed": len(errors) == 0,
        "errors": errors,
        "max_position_err_m": max_pos_err,
        "max_normal_err": max_nrm_err,
        "max_uv_err": max_uv_err,
        "max_host_recomputed_tangent_err": max_tan_err,
        "max_optics_rgb8_err": max_opt_err,
        "max_alpha8_err": max_alpha_err,
        "legacy_index_crc32": legacy_l1.get("index_crc32"),
        "native_index_crc32": native_l1.get("index_crc32"),
        "crc32_identical": crc_match,
    }


def validate_layer2_optics(
    cpu_transmittance: dict[str, float],
    cycles_legacy: dict[str, Any] | None,
    cycles_native: dict[str, Any] | None,
    studio_parity_ok: bool | None,
    tol: dict[str, Any],
) -> dict[str, Any]:
    """Validate Layer 2 linear optical response against #62 CPU reference."""
    errors: list[str] = []
    max_cyc_err: float | None = None
    cyc_tol = float(tol["cycles_optics_v1_transmittance"])
    angle_keys = ("0", "60", "75")

    t0, t60, t75 = (float(cpu_transmittance[k]) for k in angle_keys)
    if not (1.0 >= t0 > t60 > t75 >= 0.0):
        errors.append(f"CPU transmittance out of range or not strictly decreasing: T0={t0:.5f}, T60={t60:.5f}, T75={t75:.5f}")

    details: dict[str, Any] = {}
    for col_name, col in (("legacy_glb", cycles_legacy), ("native_plugin", cycles_native)):
        if col is None:
            details[col_name] = {"status": "unverified"}
            continue
        if col.get("optics_colorspace") != "Non-Color":
            errors.append(
                f"{col_name} OpticsV1 colorspace is {col.get('optics_colorspace')!r}, expected 'Non-Color'"
            )
        t_map = col.get("transmittance_by_angle_deg") or {}
        col_errs: dict[str, float] = {}
        for k in angle_keys:
            if k not in t_map:
                errors.append(f"{col_name} missing transmittance at {k} deg")
                continue
            value = float(t_map[k])
            if not 0.0 <= value <= 1.0:
                errors.append(f"{col_name} invalid transmittance at {k} deg: {value}")
                continue
            err = abs(value - float(cpu_transmittance[k]))
            col_errs[k] = err
            max_cyc_err = err if max_cyc_err is None else max(max_cyc_err, err)
            if err > cyc_tol:
                errors.append(
                    f"{col_name} OpticsV1 {k} deg err {err:.5f} > {cyc_tol} "
                    f"(cycles={float(t_map[k]):.5f}, cpu={float(cpu_transmittance[k]):.5f})"
                )
        if all(k in t_map for k in angle_keys):
            if not (float(t_map["0"]) > float(t_map["60"]) > float(t_map["75"])):
                errors.append(f"{col_name} transmittance not strictly decreasing: {t_map}")
        details[col_name] = {
            "status": "verified" if not any(col_name in e for e in errors) else "failed",
            "abs_error_by_angle_deg": col_errs,
            "optics_colorspace": col.get("optics_colorspace"),
        }

    if studio_parity_ok is False:
        errors.append("Studio GPU optical_parity reported failure")

    return {
        "passed": len(errors) == 0,
        "errors": errors,
        "max_cycles_transmittance_err": max_cyc_err,
        "tolerance": cyc_tol,
        "columns": details,
        "studio_gpu_parity_status": (
            "unverified" if studio_parity_ok is None else ("verified" if studio_parity_ok else "failed")
        ),
    }


def validate_layer3_beauty(
    column_metrics: dict[str, list[dict[str, Any]]],
    camera_meta_by_col: dict[str, dict[str, Any]],
    scene_cfg: dict[str, Any],
    require_edge_darkening: bool = False,
) -> dict[str, Any]:
    """Validate Layer 3 beauty render alignment, camera FOV, and finite per-region metrics."""
    errors: list[str] = []
    expected_fov = float(scene_cfg["camera"]["vertical_fov_deg"])
    expected_res = [int(scene_cfg["camera"]["width"]), int(scene_cfg["camera"]["height"])]

    if set(column_metrics) != set(camera_meta_by_col):
        errors.append("beauty renderer readbacks and camera readbacks disagree")
    expected_eye = orbit_eye_m(scene_cfg["camera"])
    expected_direction = _vec_norm(_vec_sub(scene_cfg["camera"]["target_m"], expected_eye))
    for col_name, cam_meta in camera_meta_by_col.items():
        if _vec_max_abs_diff([float(cam_meta.get("vertical_fov_deg", -1.0))], [expected_fov], 1) > 0.1:
            errors.append(
                f"{col_name} vertical_fov_deg={cam_meta.get('vertical_fov_deg')} != {expected_fov}"
            )
        if list(cam_meta.get("resolution", [])) != expected_res:
            errors.append(f"{col_name} resolution={cam_meta.get('resolution')} != {expected_res}")

        for field, expected in (("eye_m", expected_eye), ("forward", expected_direction)):
            if _vec_max_abs_diff(cam_meta.get(field, []), expected, 3) > 1e-5:
                errors.append(f"{col_name} rendered camera {field} does not match the fixture")

    for col_name, regions in column_metrics.items():
        if len(regions) != len(LEG_REGIONS) or {r["label"] for r in regions} != set(LEG_REGIONS):
            errors.append(f"{col_name} must report all five unique leg regions")
        for reg in regions:
            if reg["label"] in ("ankle", "calf", "knee", "thigh") and reg["changed_pixel_count"] <= 0:
                errors.append(f"{col_name} region {reg['label']} has 0 changed pixels (bare==stocking?)")
            t_val = reg["sheerness"]["apparent_linear_transmittance"]
            e_ratio = reg["silhouette"]["edge_over_center_ratio"]
            fwhm = reg["highlight_width"]["fwhm_px"]
            if not (math.isfinite(t_val) and math.isfinite(e_ratio) and math.isfinite(fwhm)):
                errors.append(f"{col_name} region {reg['label']} contains non-finite metrics")
            if require_edge_darkening and reg["label"] == "calf" and e_ratio >= 1.0:
                errors.append(
                    f"{col_name} baseline calf edge_over_center_ratio={e_ratio:.4f} expected < 1.0"
                )

    return {"passed": len(errors) == 0, "errors": errors}


def _eval_opacity_v1_py(r: float, g: float, b: float, ndotv: float, beta: float, min_cos: float = 0.09) -> float:
    cos_v = max(abs(ndotv), min_cos)
    path = cos_v ** (-beta)
    t0 = min(1.0, max(0.0, g / max(r, 1e-6)))
    t = t0 ** path
    return min(1.0, max(0.0, b + r * (1.0 - t)))


def run_fault_injection_suite(snapshot: dict[str, Any]) -> list[dict[str, Any]]:
    """Run 4 deterministic deliberate fault-injection tests on copies of a valid snapshot."""
    results: list[dict[str, Any]] = []
    tol = snapshot["tolerances"]

    # Fault 1: Layer 1 denier & CRC32 drift
    leg_bad = copy.deepcopy(snapshot["legacy_l1"])
    nat_bad = copy.deepcopy(snapshot["native_l1"])
    nat_bad["denier"] = float(nat_bad.get("denier", 20.0)) + 20.0
    nat_bad["index_crc32"] = "00000000"
    nat_bad["samples"][0]["position_m"][0] += 0.005
    r1 = validate_layer1_parity(leg_bad, nat_bad, tol["contract_60"], snapshot["frozen"])
    results.append(
        {
            "id": "fault_layer1_denier_and_crc_drift",
            "layer": 1,
            "injected_fault": "denier +20D, index_crc32 corrupted, position_m +5mm",
            "triggered_failure": not r1["passed"],
            "errors": r1["errors"],
        }
    )

    # Fault 2: Layer 2 OpticsV1 misdecoded as sRGB instead of linear Non-Color
    calf_rgb8 = snapshot["calf_optics_rgb8"]
    beta = float(snapshot["fresnel_beta"])
    srgb_rgb = [srgb_to_linear(c / 255.0) for c in calf_rgb8]
    faulty_t_map = {
        k: 1.0 - _eval_opacity_v1_py(srgb_rgb[0], srgb_rgb[1], srgb_rgb[2], math.cos(math.radians(float(k))), beta)
        for k in ("0", "60", "75")
    }
    r2 = validate_layer2_optics(
        snapshot["cpu_transmittance"],
        None,
        {"transmittance_by_angle_deg": faulty_t_map, "optics_colorspace": "sRGB"},
        True,
        tol["optics_62_64"],
    )
    results.append(
        {
            "id": "fault_layer2_optics_v1_srgb_misdecode",
            "layer": 2,
            "injected_fault": "OpticsV1 decoded with sRGB EOTF instead of Non-Color linear",
            "triggered_failure": not r2["passed"],
            "errors": r2["errors"],
        }
    )

    # Fault 3: Layer 2 double attenuation (T * T)
    double_t_map = {k: float(v) * float(v) for k, v in snapshot["cpu_transmittance"].items()}
    r3 = validate_layer2_optics(
        snapshot["cpu_transmittance"],
        {"transmittance_by_angle_deg": double_t_map, "optics_colorspace": "Non-Color"},
        None,
        True,
        tol["optics_62_64"],
    )
    results.append(
        {
            "id": "fault_layer2_double_attenuation",
            "layer": 2,
            "injected_fault": "double-applied transmittance (T^2)",
            "triggered_failure": not r3["passed"],
            "errors": r3["errors"],
        }
    )

    # Fault 4: Layer 3 bare swapped for stocking (0 changed px) + mismatched FOV
    scene = snapshot["scene_cfg"]
    cfg = scene["camera"]
    eye = orbit_eye_m(cfg)
    valid_regions = [
        {
            "label": region,
            "changed_pixel_count": 10,
            "sheerness": {"apparent_linear_transmittance": 0.8},
            "silhouette": {"edge_over_center_ratio": 0.8},
            "highlight_width": {"fwhm_px": 4.0},
        }
        for region in LEG_REGIONS
    ]
    cam = {
        "vertical_fov_deg": cfg["vertical_fov_deg"],
        "resolution": [cfg["width"], cfg["height"]],
        "eye_m": eye,
        "forward": _vec_norm(_vec_sub(cfg["target_m"], eye)),
    }
    bad_regions = copy.deepcopy(valid_regions)
    next(row for row in bad_regions if row["label"] == "calf")["changed_pixel_count"] = 0
    swapped = validate_layer3_beauty({"col": bad_regions}, {"col": cam}, scene, require_edge_darkening=True)
    bad_cam = {"col": {**cam, "vertical_fov_deg": cfg["vertical_fov_deg"] + 15.0}}
    wrong_fov = validate_layer3_beauty({"col": valid_regions}, bad_cam, scene, require_edge_darkening=True)
    results.append(
        {
            "id": "fault_layer3_bare_swapped_and_fov_mismatch",
            "layer": 3,
            "injected_fault": "bare image swapped for stocking (0 changed px) & FOV 40°->55°",
            "triggered_failure": not swapped["passed"] and not wrong_fov["passed"],
            "errors": swapped["errors"] + wrong_fov["errors"],
        }
    )
    return results
