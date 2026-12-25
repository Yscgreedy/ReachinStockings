"""Canonical recipe defaults (#60 sheer_20d_black) and UI synchronization helpers."""

from __future__ import annotations

import copy
import json
from typing import Any

# Matches validation/asset-v1/black.rsk.json (schema 0.1.0).
DEFAULT_RECIPE: dict[str, Any] = {
    "schema_version": "0.1.0",
    "name": "Sheer 20D Black",
    "garment_class": "stocking",
    "silhouette": {
        "cut_type": "thigh_high",
        "s_start": 0.0,
        "s_end": 0.78,
        "welt_width": 0.06,
        "thigh_squish": 0.35,
        "normal_offset_mm": 0.38,
        "open_toe": False,
        "back_seam": False,
        "lace_welt": False,
        "reinforce_toe": True,
        "reinforce_heel": True,
        "reinforce_welt": True,
        "toe_reinforce_len": 0.095,
        "heel_reinforce_span": 0.052,
    },
    "textile": {
        "denier": 20.0,
        "oiliness": 0.25,
        "sheen": 0.55,
        "stretch_power": 1.35,
        "base_color": [0.025, 0.025, 0.03],
        "weave_type": "plain_sheer_nylon",
        "tile_scale": 10.0,
        "fiber_relief": 0.5,
        "dye_variation": 0.35,
        "pattern": "none",
        "pattern_scale": 1.0,
        "pattern_contrast": 0.85,
        "ladder_damage": 0.0,
        "ladder_seed": 7,
        "ladder_count": 2,
    },
    "industrial": {
        "version": 1,
        "gauge": 400,
        "stitch_density": 1.0,
        "stitch_length_mm": None,
        "knitting": "Plain",
        "elasticity": 1.0,
        "covering": "Dcy",
        "twist_tpi": 0.0,
        "twist_direction": "Z",
        "covering_turns_per_m": None,
        "covering_second_turns_per_m": None,
        "covering_second_direction": None,
        "components": [
            {
                "role": "Core",
                "material": "Spandex",
                "denier": 20.0,
                "filaments": 1,
                "cross_section": "Round",
                "luster": "Bright",
            },
            {
                "role": "Cover1",
                "material": "Pa66",
                "denier": 20.0,
                "filaments": 7,
                "cross_section": "Round",
                "luster": "SemiDull",
            },
        ],
        "tension": {
            "version": 1,
            "kind": "Synthetic",
            "modulus": 0.3,
            "contact": True,
            "loop_gain": 1.0,
            "area_ratio": 1.0,
            "band_compression": 1.0,
        },
        "source": "Synthetic",
        "notes": "Blender native plugin baseline (#60 sheer_20d_black)",
    },
    "pose": {
        "mannequin": "cc0_female_standard",
        "preset": "a_pose",
        "knee_bend": 0.0,
        "hip_shift": 0.0,
        "heel_arch": 0.0,
        "transition_duration": 0.65,
        "animate_walk": False,
        "walk_speed": 1.0,
    },
    "style": {
        "profile": "photoreal_pbr",
        "lighting": "fashion_softbox",
        "debug_view": "shaded",
        "macro_dof": 0.0,
        "bloom_strength": 0.0,
        "flyaway_fuzz": 0.0,
    },
    "export": {
        "normal_convention": "direct_x",
        "macro_resolution": 512,
        "micro_resolution": 256,
        "export_lods": True,
        "export_body_squish_morph": True,
        "optics_v1": True,
        "gltf_weighted_sheen": False,
        "require_style_topology": False,
        "display_scene": False,
        "fit_basis": "preview_shape",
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
