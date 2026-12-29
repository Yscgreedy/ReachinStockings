"""Blender 5.3 color boundary; the core recipe and ABI stay linear Rec.709."""

from __future__ import annotations

from typing import Any

import bpy
from mathutils import Color

from .recipe import canonical_recipe_rgb

__all__ = [
    "CORE_RGB_SPACE",
    "check_texture_colorspace",
    "core_rgb_to_scene_linear",
    "core_rgba_to_scene_linear",
    "scene_linear_to_core_rgb",
    "set_texture_colorspace",
    "working_space_id",
]

CORE_RGB_SPACE = "lin_rec709_scene"
SUPPORTED_WORKING_SPACES = frozenset((CORE_RGB_SPACE, "lin_ap1_scene", "lin_rec2020_scene"))
# Room for float32 matrix roundoff, not a gamut-compression or clipping policy.
ROUND_OFF = 2e-6
_SRGB_TEXTURE_IDS = ("srgb_rec709_scene", "srgb_rec709_display")


def working_space_id() -> str:
    settings = bpy.data.colorspace
    space = settings.working_space_interop_id
    if settings.is_missing_opencolorio_config or settings.is_failed_opencolorio_config:
        raise ValueError("Reachin: the blend file's OpenColorIO configuration is missing or failed")
    if space not in SUPPORTED_WORKING_SPACES:
        raise ValueError(
            "Reachin: unsupported working color space "
            f"{settings.working_space!r} ({space or 'no interop ID'}); "
            "use Linear Rec.709, ACEScg or Linear Rec.2020"
        )
    return space


def core_rgb_to_scene_linear(rgb: Any) -> tuple[float, float, float]:
    """Convert core RGB once, at a real scene-color socket or UI boundary."""
    canonical = canonical_recipe_rgb(rgb)
    if working_space_id() == CORE_RGB_SPACE:
        return canonical  # Preserve the exact legacy/default path.
    return canonical_recipe_rgb(
        Color(canonical).from_rec709_linear_to_scene_linear(),
        tolerance=ROUND_OFF, label="Scene-linear RGB",
    )


def core_rgba_to_scene_linear(rgb: Any) -> tuple[float, float, float, float]:
    return (*core_rgb_to_scene_linear(rgb), 1.0)


def scene_linear_to_core_rgb(rgb: Any) -> tuple[float, float, float]:
    """Reject wider-gamut/HDR colors outside the core's normalized gamut."""
    scene = canonical_recipe_rgb(rgb, label="Scene-linear RGB")
    if working_space_id() == CORE_RGB_SPACE:
        return scene
    return canonical_recipe_rgb(
        Color(scene).from_scene_linear_to_rec709_linear(),
        tolerance=ROUND_OFF, label="Canonical linear Rec.709 RGB",
    )


def check_texture_colorspace(image: bpy.types.Image, colorspace: str) -> None:
    settings = image.colorspace_settings
    expected_ids = ("data",) if colorspace == "Non-Color" else _SRGB_TEXTURE_IDS
    if colorspace not in ("Non-Color", "sRGB"):
        raise ValueError(f"Unknown Reachin texture color encoding: {colorspace}")
    if settings.interop_id not in expected_ids or settings.is_data != (colorspace == "Non-Color"):
        raise ValueError(
            f"Reachin texture {image.name}: expected {colorspace} ({expected_ids}), "
            f"got {settings.name!r} ({settings.interop_id}, is_data={settings.is_data})"
        )


def set_texture_colorspace(image: bpy.types.Image, colorspace: str) -> None:
    """Tag RGB8-sRGB + linear A or raw data by 5.3 interop identity, never retone pixels."""
    working_space_id()
    if colorspace == "Non-Color":
        candidates = ("data",)
    elif colorspace == "sRGB":
        # Blender's built-in profile historically used the primary sRGB display
        # ID; the alternate scene ID names the exact same encoding. Preserve
        # that default. In custom OCIO prefer the scene-referred texture ID.
        candidates = (
            tuple(reversed(_SRGB_TEXTURE_IDS))
            if bpy.data.colorspace.ocio_config_source == "BLENDER" else _SRGB_TEXTURE_IDS
        )
    else:
        raise ValueError(f"Unknown Reachin texture color encoding: {colorspace}")
    settings = image.colorspace_settings
    for interop_id in candidates:
        try:
            settings.interop_id = interop_id
        except (TypeError, ValueError):
            continue
        check_texture_colorspace(image, colorspace)
        return
    raise ValueError(f"Reachin: OCIO lacks a color space for {colorspace} ({candidates})")
