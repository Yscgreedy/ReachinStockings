"""Canonical recipe defaults (#60 sheer_20d_black) and UI synchronization helpers."""

from __future__ import annotations

import copy
import json
import math
from typing import Any

# Verbatim match with validation/asset-v1/black.rsk.json (schema 0.1.0).
DEFAULT_RECIPE: dict[str, Any] = {
    "schema_version": "0.1.0",
    "garment_class": "stocking",
    "silhouette": {
        "cut_type": "thigh_high",
        "s_start": 0.0,
        "s_end": 0.66,
        "open_toe": False,
        "welt_height": 0.068,
        "lace_welt": False,
        "back_seam": False,
        "thigh_squish": 0.38,
        "lod0_rings": 32,
        "lod0_segments": 20,
    },
    "textile": {
        "denier": 20.0,
        "base_color": [0.055, 0.05, 0.062],
        "top_color": None,
        "pattern_color": None,
        "fiber_relief": 1.0,
        "yarn_variation": 0.25,
        "skin_color": [0.89, 0.72, 0.62],
        "weave_type": "plain_sheer_nylon",
        "sheen": 0.45,
        "oiliness": 0.25,
        "stretch_power": 1.35,
        "reinforced_toe": True,
        "reinforced_heel": True,
        "reinforced_gusset": True,
        "pattern": "none",
        "pattern_scale": 1.0,
        "pattern_opacity": 0.85,
        "damage_runs": 0.0,
        "damage_seed": 42,
    },
    "industrial": {
        "version": 1,
        "tension": {
            "hoop": {
                "gauge_mm": 100.0,
                "width_mm": 50.0,
                "springs": [
                    {"slack_mm": 100.0, "gain": 1.0, "stiffness_n_per_mm": 0.01},
                    {"slack_mm": 100.0, "gain": 0.4, "stiffness_n_per_mm": 0.05},
                    {"slack_mm": 135.0, "gain": 0.5, "stiffness_n_per_mm": 0.1},
                ],
            },
            "axial": {
                "gauge_mm": 100.0,
                "width_mm": 50.0,
                "springs": [
                    {"slack_mm": 100.0, "gain": 1.0, "stiffness_n_per_mm": 0.015},
                    {"slack_mm": 100.0, "gain": 0.4, "stiffness_n_per_mm": 0.075},
                    {"slack_mm": 135.0, "gain": 0.5, "stiffness_n_per_mm": 0.15},
                ],
            },
            "stiffness_scale": [1.0, 1.0],
            "previous_peak": [1.0, 1.0],
            "coupling_n_m": 5.0,
            "shear_n_m": 4.0,
            "poisson": 0.3,
            "contact": True,
            "half_response_n_m": 30.0,
        },
        "fabric_source": "nominal",
        "covering": "SCY",
        "scy": {
            "draft": 3.0,
            "turns_per_m": 1800.0,
            "hand": "Z",
            "reference_mm": 5.0,
            "core_kg_m3": 1200.0,
            "cover_kg_m3": 1140.0,
        },
        "components": [
            {"material": "PU", "linear_density": 18.0, "unit": "D", "filaments": 1},
            {"material": "PA", "linear_density": 15.0, "unit": "D", "filaments": 10},
        ],
        "relaxed_circumference_mm": 240.0,
        "relaxed_length_mm": 600.0,
        "wales_per_cm": 20.0,
        "courses_per_cm": 36.0,
        "loop_length_mm": 1.8,
    },
    "style": {
        "profile": "photoreal_pbr",
        "npr_steps": 3.0,
        "stylized_highlight_width": 0.22,
        "rim_strength": 0.35,
        "debug_view": "shaded",
        "lighting": "fashion_softbox",
    },
    "export": {
        "normal_convention": "direct_x",
        "macro_resolution": 512,
        "micro_resolution": 256,
        "export_lods": True,
        "export_body_squish_morph": True,
        "optics_v1": True,
    },
    "body_mesh_path": None,
    "pose": {
        "preset": "relaxed",
        "knee_bend": 0.0,
        "hip_shift": 0.0,
        "heel_arch": 0.0,
        "animate_walk": False,
        "mannequin_finish": "natural_skin",
        "transition_duration": 0.55,
        "mannequin": "cc0_female_standard",
    },
}


def default_recipe_json() -> str:
    return json.dumps(DEFAULT_RECIPE, indent=2)


def parse_recipe_json(text: str) -> dict[str, Any]:
    data = json.loads(text)
    if not isinstance(data, dict):
        raise ValueError("Recipe JSON root must be an object")
    if data.get("garment_class") != "stocking":
        raise ValueError(f"Unsupported garment_class: {data.get('garment_class')!r}")
    return data


def compute_micro_normal_scale(
    recipe: dict[str, Any], macro_resolution: int
) -> tuple[float, float, float]:
    """Match templates.rs::micro_normal_scale and reachin-core Reference::from_recipe."""
    legacy = (6.0, 6.0, 1.0)
    tex = recipe.get("textile") or {}
    if tex.get("weave_type") != "plain_sheer_nylon":
        return legacy
    ind = recipe.get("industrial") or {}
    sil = recipe.get("silhouette") or {}
    try:
        circ_mm = float(ind["relaxed_circumference_mm"])
        len_mm = float(ind["relaxed_length_mm"])
        wales_cm = float(ind["wales_per_cm"])
        courses_cm = float(ind["courses_per_cm"])
        s_start = float(sil.get("s_start", 0.0))
        s_end = float(sil.get("s_end", 0.78))
    except (KeyError, TypeError, ValueError):
        return legacy
    span = s_end - s_start
    if not (
        span > 0.0
        and all(math.isfinite(x) and x > 0.0 for x in (circ_mm, len_mm, wales_cm, courses_cm))
        and 256 <= macro_resolution <= 4096
    ):
        return legacy
    wales = round(circ_mm * wales_cm / 10.0)
    courses = round(len_mm * courses_cm / 10.0) / span
    if not (1 <= wales <= 1_000_000 and 1.0 <= courses <= 1_000_000.0):
        return legacy
    if max(wales, courses) < macro_resolution:
        return legacy
    u_tiles = round(wales / 5.0)
    if u_tiles < 1 or abs(5 * u_tiles - wales) * 100 > wales:
        return legacy
    return (float(u_tiles), float(courses / 12.0), 1.0)


def apply_ui_overrides(recipe: dict[str, Any], props: Any) -> dict[str, Any]:
    """Return a copy of recipe updated with interactive Blender panel controls."""
    out = copy.deepcopy(recipe)
    sil = out.setdefault("silhouette", {})
    tex = out.setdefault("textile", {})
    exp = out.setdefault("export", {})

    sil["cut_type"] = props.cut_type
    sil["s_end"] = float(props.s_end)
    sil["thigh_squish"] = float(props.thigh_squish)

    tex["denier"] = float(props.denier)
    tex["oiliness"] = float(props.oiliness)
    tex["sheen"] = float(props.sheen)
    tex["base_color"] = [float(c) for c in props.base_color]
    tex["weave_type"] = props.weave_type

    exp["fit_basis"] = props.fit_basis
    exp["require_style_topology"] = bool(props.require_style_topology)
    exp["optics_v1"] = bool(props.optics_v1)
    exp["macro_resolution"] = int(props.macro_resolution)
    return out


def sync_props_from_recipe(props: Any, recipe: dict[str, Any]) -> None:
    """Copy fields from a parsed recipe JSON dict into Blender scene properties."""
    sil = recipe.get("silhouette", {})
    tex = recipe.get("textile", {})
    exp = recipe.get("export", {})

    if sil.get("cut_type") in ("ankle", "knee_high", "over_knee", "thigh_high", "pantyhose"):
        props.cut_type = sil["cut_type"]
    if "s_end" in sil:
        props.s_end = float(sil["s_end"])
    if "thigh_squish" in sil:
        props.thigh_squish = float(sil["thigh_squish"])

    if "denier" in tex:
        props.denier = float(tex["denier"])
    if "oiliness" in tex:
        props.oiliness = float(tex["oiliness"])
    if "sheen" in tex:
        props.sheen = float(tex["sheen"])
    if isinstance(tex.get("base_color"), list) and len(tex["base_color"]) == 3:
        props.base_color = tuple(float(c) for c in tex["base_color"])
    if tex.get("weave_type") in ("plain_sheer_nylon", "micro_rib", "fishnet", "opaque_velvet"):
        props.weave_type = tex["weave_type"]

    if exp.get("fit_basis") in ("preview_shape", "target_neutral"):
        props.fit_basis = exp["fit_basis"]
    if "require_style_topology" in exp:
        props.require_style_topology = bool(exp["require_style_topology"])
    if "optics_v1" in exp:
        props.optics_v1 = bool(exp["optics_v1"])
    res_str = str(int(exp.get("macro_resolution", 512)))
    if res_str in ("256", "512", "1024"):
        props.macro_resolution = res_str
