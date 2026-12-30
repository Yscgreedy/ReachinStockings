"""Blender preferences, scene recipe properties, and object association links."""

from __future__ import annotations

import json
from typing import Any

import bpy
from bpy.props import (
    BoolProperty,
    EnumProperty,
    FloatProperty,
    FloatVectorProperty,
    IntProperty,
    PointerProperty,
    StringProperty,
)

from .recipe import apply_ui_overrides, default_recipe_json, parse_recipe_json
from .color_space import core_rgb_to_scene_linear, scene_linear_to_core_rgb
from .render_budget import DEFAULT_CUSTOM_TARGET, MAX_TRIANGLES

_SYNCING = False


def _on_recipe_prop_changed(self: Any, _context: Any) -> None:
    global _SYNCING
    if _SYNCING:
        return
    _SYNCING = True
    try:
        base_text = self.recipe_json or default_recipe_json()
        recipe = parse_recipe_json(base_text)
        updated = apply_ui_overrides(recipe, self)
        self.recipe_json = json.dumps(updated, indent=2)
        self.use_exact_recipe_json = False
    except Exception:
        pass
    finally:
        _SYNCING = False


def _on_base_color_changed(self: Any, context: Any) -> None:
    self.base_color_error = ""
    _on_recipe_prop_changed(self, context)


def _get_base_color_picker(self: Any) -> tuple[float, float, float]:
    return core_rgb_to_scene_linear(self.base_color)


def _set_base_color_picker(self: Any, value: Any) -> None:
    # The scene-space property is a transient UI view. In particular, opening
    # a picker or loading a blend must never rewrite canonical recipe values.
    try:
        candidate = tuple(value)
        if candidate == _get_base_color_picker(self):
            self.base_color_error = ""
            return
        canonical = scene_linear_to_core_rgb(candidate)
    except (TypeError, ValueError, OverflowError) as exc:
        self.base_color_error = str(exc)
        return
    self.base_color_error = ""
    self.base_color = canonical


def set_syncing(value: bool) -> None:
    global _SYNCING
    _SYNCING = value


class ReachinAddonPreferences(bpy.types.AddonPreferences):
    bl_idname = __package__

    body_session_cli: StringProperty(
        name="Trusted Body Session CLI",
        description="Absolute path to the trusted reachin-body-session executable",
        subtype="FILE_PATH",
        default="",
    )

    snapshot_cli: StringProperty(
        name="Trusted Product Library CLI",
        description="Absolute path to the trusted reachin-cli executable used by Generate Frozen Product",
        subtype="FILE_PATH",
        default="",
    )

    library_path: StringProperty(
        name="Core Library Path",
        description="Optional override path to libreachin_ffi.dylib / libreachin_ffi.so / reachin_ffi.dll",
        subtype="FILE_PATH",
        default="",
    )

    def draw(self, _context: bpy.types.Context) -> None:
        layout = self.layout
        layout.prop(self, "library_path")
        layout.prop(self, "snapshot_cli")
        layout.prop(self, "body_session_cli")


class ReachinObjectLink(bpy.types.PropertyGroup):
    allow_preview_indentation: BoolProperty(
        name="Allow Preview Indentation",
        description=(
            "On a known neutral reference only, allow the recipe's Preview Shape "
            "to indent the stocking. Leave off for already-shaped bodies"
        ),
        default=False,
    )
    source_object: PointerProperty(
        name="Source Body",
        type=bpy.types.Object,
        description="Body object associated with this generated stocking",
    )
    generated_object: PointerProperty(
        name="Generated Stocking",
        type=bpy.types.Object,
        description="Stocking object generated from this body",
    )
    recipe_json: StringProperty(
        name="Recipe JSON",
        description="Persisted ReachinStockings recipe JSON for rebuilds",
        default="",
    )
    body_mode: StringProperty(
        name="Body Mode",
        default="",
    )
    last_status: StringProperty(
        name="Last Status",
        default="",
    )
    material_name: StringProperty(
        name="Managed Material Name",
        default="",
    )


class ReachinSceneSettings(bpy.types.PropertyGroup):
    body_mode: EnumProperty(
        name="Body Source",
        items=[
            (
                "SELECTED_MESH",
                "Selected Body Mesh",
                "Generate from the selected static body mesh and its object transform",
            ),
            (
                "BUNDLED_MANNEQUIN",
                "Bundled #60 Mannequin",
                "Generate on the embedded CC0 female standard mannequin (matches #60 fixture)",
            ),
        ],
        default="SELECTED_MESH",
    )
    denier: FloatProperty(
        name="Denier",
        min=5.0,
        max=180.0,
        default=20.0,
        update=_on_recipe_prop_changed,
    )
    oiliness: FloatProperty(
        name="Oiliness",
        min=0.0,
        max=1.0,
        default=0.25,
        update=_on_recipe_prop_changed,
    )
    sheen: FloatProperty(
        name="Sheen",
        min=0.0,
        max=1.0,
        default=0.45,
        update=_on_recipe_prop_changed,
    )
    # Preserve the historical ID property and API in canonical core space.
    # It is not a scene color and should never be transformed by Blender's
    # change-working-space operation. Only the transient picker is COLOR.
    base_color: FloatVectorProperty(
        name="Base Color (Linear Rec.709)",
        description="Canonical recipe RGB, independent of the blend working color space",
        size=3,
        min=0.0,
        max=1.0,
        default=(0.055, 0.05, 0.062),
        update=_on_base_color_changed,
    )
    base_color_picker: FloatVectorProperty(
        name="Base Color",
        description="Scene-linear picker; wider-gamut colors outside the core Rec.709 gamut are rejected",
        subtype="COLOR",
        size=3,
        soft_min=0.0,
        soft_max=1.0,
        options={"SKIP_SAVE"},
        get=_get_base_color_picker,
        set=_set_base_color_picker,
    )
    base_color_error: StringProperty(
        name="Base Color Error",
        options={"SKIP_SAVE"},
        default="",
    )
    cut_type: EnumProperty(
        name="Cut Type",
        items=[
            ("ankle", "Ankle", "Ankle sock"),
            ("knee_high", "Knee High", "Knee-high stocking"),
            ("over_knee", "Over Knee", "Over-knee stocking"),
            ("thigh_high", "Thigh High", "Thigh-high stocking"),
            ("pantyhose", "Pantyhose", "Pantyhose"),
        ],
        default="thigh_high",
        update=_on_recipe_prop_changed,
    )
    s_end: FloatProperty(
        name="Top Height (s_end)",
        min=0.1,
        max=1.0,
        default=0.66,
        update=_on_recipe_prop_changed,
    )
    thigh_squish: FloatProperty(
        name="Thigh Squish",
        min=0.0,
        max=1.0,
        default=0.38,
        update=_on_recipe_prop_changed,
    )
    weave_type: EnumProperty(
        name="Weave Type",
        items=[
            ("plain_sheer_nylon", "Plain Sheer Nylon", "Plain knit sheer nylon"),
            ("micro_rib", "Micro Rib", "Fine vertical micro-rib"),
            ("fishnet", "Fishnet", "Open fishnet weave"),
            ("opaque_velvet", "Opaque Velvet", "High-denier velvet"),
        ],
        default="plain_sheer_nylon",
        update=_on_recipe_prop_changed,
    )
    fit_basis: EnumProperty(
        name="Fit Basis",
        items=[
            ("preview_shape", "Preview Shape", "Use paired indentation fit basis"),
            ("target_neutral", "Target Neutral", "Do not add recipe-driven thigh indentation"),
        ],
        default="preview_shape",
        update=_on_recipe_prop_changed,
    )
    require_style_topology: BoolProperty(
        name="Strict Topology",
        default=False,
        update=_on_recipe_prop_changed,
    )
    optics_v1: BoolProperty(
        name="Optics V1",
        default=True,
        update=_on_recipe_prop_changed,
    )
    macro_resolution: EnumProperty(
        name="Texture Resolution",
        items=[
            ("256", "256", "256x256 macro maps"),
            ("512", "512", "512x512 macro maps"),
            ("1024", "1024", "1024x1024 macro maps"),
        ],
        default="512",
        update=_on_recipe_prop_changed,
    )
    render_triangle_budget_mode: EnumProperty(
        name="Render Density (LOD0)",
        description="Static render-only triangle count for the entire stocking pair",
        items=[
            ("legacy", "Legacy / Off", "Use original geometry with no explicit budget request"),
            ("original", "Original", "Request the original density with a verified receipt"),
            ("4x", "4×", "Request four times the original triangle count"),
            ("16x", "16×", "Request sixteen times the original triangle count"),
            ("custom", "Custom", "Highest supported complete uniform level at or below target"),
        ],
        default="legacy",
        update=_on_recipe_prop_changed,
    )
    render_triangle_target: IntProperty(
        name="Target Triangles (Pair)",
        min=1,
        max=MAX_TRIANGLES,
        default=DEFAULT_CUSTOM_TARGET,
        update=_on_recipe_prop_changed,
    )
    recipe_json: StringProperty(
        name="Recipe JSON",
        description="Full ReachinStockings recipe JSON",
        default="",
    )
    use_exact_recipe_json: BoolProperty(
        name="Use Exact Recipe JSON",
        description="Keep authored fields until a panel edit, subject to host source and fit settings",
        default=True,
    )
    last_abi_status: StringProperty(
        name="ABI Status",
        default="Not checked",
    )
    last_generation_summary: StringProperty(
        name="Last Summary",
        default="",
    )
    last_render_budget_summary: StringProperty(
        name="Last LOD0 Budget Result",
        default="",
    )
    last_warnings: StringProperty(
        name="Last Warnings",
        default="",
    )
    micro_knit_axis: BoolProperty(
        name="Follow Knit Direction",
        description="Modulate anisotropy with the tiled loop direction for plain nylon and micro rib",
        default=False,
    )
    rebuild_material: BoolProperty(
        name="Rebuild Material",
        description="Replace the generated material; off preserves the previous material and node edits",
        default=True,
    )
    last_material_summary: StringProperty(
        name="Material Summary",
        default="",
    )
    generated_bundled_object: PointerProperty(
        name="Bundled Stocking Object",
        type=bpy.types.Object,
    )


CLASSES = (
    ReachinAddonPreferences,
    ReachinObjectLink,
    ReachinSceneSettings,
)
