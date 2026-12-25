"""Undoable Blender operators invoking the shared ReachinStockings C ABI."""

from __future__ import annotations

import json
from pathlib import Path

import bpy
from bpy.props import StringProperty

from . import abi, geometry, materials
from .properties import set_syncing
from .recipe import (
    apply_ui_overrides,
    compute_micro_normal_scale,
    default_recipe_json,
    parse_recipe_json,
    sync_props_from_recipe,
)


def _configured_lib_path(context: bpy.types.Context) -> str:
    addon = context.preferences.addons.get(__package__)
    if addon and addon.preferences:
        return getattr(addon.preferences, "library_path", "") or ""
    return ""


def _resolve_target_objects(
    context: bpy.types.Context, settings: bpy.types.PropertyGroup
) -> tuple[bpy.types.Object | None, bpy.types.Object | None]:
    """Return (source_body_obj, existing_stocking_obj) for the active mode."""
    if settings.body_mode == "BUNDLED_MANNEQUIN":
        existing = settings.generated_bundled_object
        if existing is not None and existing.name not in bpy.data.objects:
            existing = None
        return None, existing

    active = context.active_object
    if active is None:
        raise abi.ReachinAbiError(
            "invalid_input", "Select a static body Mesh object before generating"
        )
    if active.type != "MESH":
        raise abi.ReachinAbiError(
            "invalid_input",
            f"Active object '{active.name}' is {active.type}, not a MESH",
        )

    # Allow rebuilding while the generated stocking itself is selected.
    linked_source = active.reachin_stockings.source_object
    if linked_source is not None and linked_source.name in bpy.data.objects:
        return linked_source, active

    existing = active.reachin_stockings.generated_object
    if existing is not None and existing.name not in bpy.data.objects:
        existing = None
    return active, existing


class REACHIN_OT_check_core_library(bpy.types.Operator):
    bl_idname = "reachin.check_core_library"
    bl_label = "Check Core Library"
    bl_description = "Load libreachin_ffi and verify ABI compatibility"

    def execute(self, context: bpy.types.Context) -> set[str]:
        settings = context.scene.reachin_stockings
        try:
            _lib, _path, info = abi.load_library(_configured_lib_path(context))
            status = (
                f"OK · ABI {info['abi_version']} · Core {info['core_version']} "
                f"· Schema {info['recipe_schema_version']}"
            )
            settings.last_abi_status = status
            self.report({"INFO"}, f"{status} ({info['path']})")
            return {"FINISHED"}
        except abi.ReachinAbiError as exc:
            settings.last_abi_status = f"ERROR ({exc.kind}): {exc}"
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}


class REACHIN_OT_load_recipe_json(bpy.types.Operator):
    bl_idname = "reachin.load_recipe_json"
    bl_label = "Load Recipe JSON"
    bl_description = "Load a ReachinStockings .rsk.json recipe file"

    filepath: StringProperty(
        name="Recipe File",
        subtype="FILE_PATH",
        default="",
    )
    filter_glob: StringProperty(
        default="*.json",
        options={"HIDDEN"},
    )

    def invoke(self, context: bpy.types.Context, _event: bpy.types.Event) -> set[str]:
        if self.filepath:
            return self.execute(context)
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}

    def execute(self, context: bpy.types.Context) -> set[str]:
        path = Path(self.filepath)
        if not path.is_file():
            self.report({"ERROR"}, f"Recipe file not found: {path}")
            return {"CANCELLED"}
        try:
            text = path.read_text(encoding="utf-8")
            recipe = parse_recipe_json(text)
        except Exception as exc:
            self.report({"ERROR"}, f"Invalid recipe JSON: {exc}")
            return {"CANCELLED"}

        settings = context.scene.reachin_stockings
        set_syncing(True)
        try:
            settings.recipe_json = text
            settings.use_exact_recipe_json = True
            sync_props_from_recipe(settings, recipe)
        finally:
            set_syncing(False)

        self.report({"INFO"}, f"Loaded recipe: {recipe.get('name', path.name)}")
        return {"FINISHED"}


class REACHIN_OT_generate_stocking(bpy.types.Operator):
    bl_idname = "reachin.generate_stocking"
    bl_label = "Generate / Rebuild Stocking"
    bl_description = "Generate or rebuild a static stocking mesh using the shared Rust ABI"
    bl_options = {"REGISTER", "UNDO"}

    def execute(self, context: bpy.types.Context) -> set[str]:
        settings = context.scene.reachin_stockings
        unit_scale = float(context.scene.unit_settings.scale_length or 1.0)

        try:
            source_obj, existing_obj = _resolve_target_objects(context, settings)
            lib, _lib_path, lib_info = abi.load_library(_configured_lib_path(context))
            settings.last_abi_status = (
                f"OK · ABI {lib_info['abi_version']} · Core {lib_info['core_version']}"
            )

            base_text = settings.recipe_json or default_recipe_json()
            parsed = parse_recipe_json(base_text)
            if settings.use_exact_recipe_json:
                recipe_json = base_text
            else:
                recipe_json = json.dumps(apply_ui_overrides(parsed, settings), indent=2)

            if settings.body_mode == "SELECTED_MESH":
                assert source_obj is not None
                positions_m, indices, scale_abs = geometry.extract_static_body_mesh(
                    source_obj, unit_scale
                )
            else:
                positions_m, indices, scale_abs = None, None, (unit_scale, unit_scale, unit_scale)

            # Generate completely in core memory BEFORE touching any Blender data-block.
            raw_textures: dict[str, object] | None = None
            with abi.generate_static_assets(lib, recipe_json, positions_m, indices) as handle:
                asset_info = handle.info()
                lod0 = handle.lod0_mesh()
                alignment = handle.alignment()
                material_data = handle.material()
                warnings = handle.warnings()
                if settings.rebuild_material:
                    raw_textures = {
                        "base_color": handle.texture_u8(abi.REACHIN_TEXTURE_BASE_COLOR),
                        "normal": handle.texture_u8(abi.REACHIN_TEXTURE_NORMAL),
                        "orm": handle.texture_u8(abi.REACHIN_TEXTURE_ORM),
                        "micro_detail_normal": handle.texture_u8(
                            abi.REACHIN_TEXTURE_MICRO_DETAIL_NORMAL
                        ),
                        "optics_v1": handle.texture_u8(abi.REACHIN_TEXTURE_OPTICS_V1),
                        "displacement_u16": handle.displacement_u16(),
                    }
        except Exception as exc:
            kind = exc.kind if isinstance(exc, abi.ReachinAbiError) else "error"
            if isinstance(exc, abi.ReachinAbiError) and exc.kind in (
                "missing_library",
                "incompatible_version",
            ):
                settings.last_abi_status = f"ERROR ({kind}): {exc}"
            self.report({"ERROR"}, f"ReachinStockings generation failed: {exc}")
            return {"CANCELLED"}

        local_from_canon, target_world = geometry.core_to_blender_transform(
            settings.body_mode, alignment, scale_abs, unit_scale, source_obj
        )
        mesh_name = (
            f"{source_obj.name}_Stocking_Mesh"
            if source_obj is not None
            else "ReachinStocking_Bundled_Mesh"
        )
        new_mesh = geometry.build_native_mesh(mesh_name, lod0, local_from_canon)
        tri_count = len(lod0["indices"]) // 3
        v_count = len(lod0["positions"])
        summary = (
            f"{v_count} verts · {tri_count} tris · pieces={lod0['piece_triangles']} "
            f"· tangents={lod0['has_tangents']}"
        )
        metadata = {
            "abi_version": lib_info["abi_version"],
            "core_version": lib_info["core_version"],
            "body_mode": settings.body_mode,
            "source_name": source_obj.name if source_obj is not None else "bundled_cc0",
            "vertex_count": v_count,
            "triangle_count": tri_count,
            "piece_triangles": lod0["piece_triangles"],
            "has_tangents": lod0["has_tangents"],
            "topology_matches": lod0["topology_matches"],
            "canonical_from_local": geometry.matrix_to_rows(local_from_canon.inverted_safe()),
            "alignment": alignment,
        }
        stocking_obj = geometry.upsert_stocking_object(
            context=context,
            source_obj=source_obj,
            existing_obj=existing_obj,
            new_mesh=new_mesh,
            target_matrix_world=target_world,
            metadata=metadata,
            recipe_json=recipe_json,
            body_mode=settings.body_mode,
            summary=summary,
        )
        if settings.rebuild_material:
            effective_recipe = parse_recipe_json(recipe_json)
            micro_scale = compute_micro_normal_scale(
                effective_recipe, int(asset_info.get("texture_resolution", 512))
            )
            normal_is_dx = bool(
                asset_info.get("result_flags", 0) & abi.REACHIN_RESULT_NORMAL_DX
            )
            mat_summary, _caps = materials.on_stocking_generated(
                stocking_obj=stocking_obj,
                material_data=material_data,
                asset_info=asset_info,
                textures=raw_textures,
                has_tangents=bool(lod0["has_tangents"]),
                normal_is_dx=normal_is_dx,
                micro_normal_scale=micro_scale,
            )
            settings.last_material_summary = mat_summary

        settings.last_generation_summary = summary
        settings.last_warnings = "; ".join(warnings)
        if warnings:
            self.report({"WARNING"}, f"Generated {stocking_obj.name}: {summary} ({warnings[0]})")
        else:
            self.report({"INFO"}, f"Generated {stocking_obj.name}: {summary}")
        return {"FINISHED"}


CLASSES = (
    REACHIN_OT_check_core_library,
    REACHIN_OT_load_recipe_json,
    REACHIN_OT_generate_stocking,
)
