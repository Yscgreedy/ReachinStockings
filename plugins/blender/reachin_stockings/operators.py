"""Undoable Blender operators invoking the shared ReachinStockings C ABI."""

from __future__ import annotations

import json
import math
from types import SimpleNamespace
from pathlib import Path

import bpy
from bpy.props import BoolProperty, EnumProperty, StringProperty

from . import abi, geometry, highlight_controls, materials, pose_fit, render_budget
from .frozen_snapshot import REACHIN_OT_generate_snapshot
from .properties import set_syncing
from .recipe import (
    apply_ui_overrides,
    compute_micro_normal_scale,
    default_recipe_json,
    effective_body_recipe,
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
    def in_scene(obj):
        return obj is not None and context.scene.objects.get(obj.name) == obj

    def managed(obj, mode):
        return (in_scene(obj) and obj.type == "MESH"
                and obj.reachin_stockings.body_mode == mode
                and "reachin_stockings_meta" in obj)

    def writable(obj):
        if obj.library is not None or obj.mode != "OBJECT" or len(obj.users_scene) != 1:
            raise abi.ReachinAbiError("invalid_input", "Select a local Object-mode object in one scene")

    if settings.body_mode == "BUNDLED_MANNEQUIN":
        existing = settings.generated_bundled_object
        if existing is not None:
            if not managed(existing, "BUNDLED_MANNEQUIN") or existing.reachin_stockings.source_object:
                raise abi.ReachinAbiError("invalid_input", "Bundled result association is invalid")
            writable(existing)
        return None, existing

    active = context.active_object
    if not in_scene(active) or not active.select_get() or active.type != "MESH":
        kind = active.type if active else "none"
        raise abi.ReachinAbiError("invalid_input", f"Select a static body Mesh object (active: {kind})")
    writable(active)
    linked_source = active.reachin_stockings.source_object
    if linked_source is not None or "reachin_stockings_meta" in active:
        if (not managed(active, "SELECTED_MESH") or not in_scene(linked_source)
                or linked_source.type != "MESH" or linked_source == active
                or linked_source.reachin_stockings.generated_object != active):
            raise abi.ReachinAbiError("invalid_input", "Selected result has no reciprocal source link")
        writable(linked_source)
        return linked_source, active

    existing = active.reachin_stockings.generated_object
    # Duplicating a body copies its pointer to the original body's stocking.
    # Never replace a mesh unless the result points back to this exact source.
    if not (managed(existing, "SELECTED_MESH")
            and existing.reachin_stockings.source_object == active and existing != active):
        existing = None
    if existing is not None:
        writable(existing)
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
            budget = "supported" if info["has_render_budget_receipt"] else "unsupported"
            status += f" · render budget {budget}"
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
        keys = (
            "cut_type", "s_end", "thigh_squish", "denier", "oiliness", "sheen",
            "base_color", "weave_type", "fit_basis", "require_style_topology",
            "optics_v1", "macro_resolution", "render_triangle_budget_mode",
            "render_triangle_target",
        )
        current = {key: getattr(settings, key) for key in keys}
        current["base_color"] = tuple(current["base_color"])
        staged = SimpleNamespace(**current)
        try:
            sync_props_from_recipe(staged, recipe)
            if not all(math.isfinite(float(x)) for x in
                       (staged.s_end, staged.thigh_squish, staged.denier,
                        staged.oiliness, staged.sheen, *staged.base_color)):
                raise ValueError("Nonfinite recipe panel value")
        except Exception as exc:
            self.report({"ERROR"}, f"Invalid recipe panel values: {exc}")
            return {"CANCELLED"}

        set_syncing(True)
        try:
            for key in keys:
                setattr(settings, key, getattr(staged, key))
        except Exception as exc:
            for key, value in current.items():
                setattr(settings, key, value)
            self.report({"ERROR"}, f"Invalid recipe panel values: {exc}")
            return {"CANCELLED"}
        finally:
            set_syncing(False)
        settings.recipe_json = text
        settings.use_exact_recipe_json = True

        self.report({"INFO"}, f"Loaded recipe: {recipe.get('name', path.name)}")
        return {"FINISHED"}



def _selected_single_leg_package(filepath: str, directory: str) -> Path:
    """Resolve an explicit local manifest or directory, not a guessed package."""
    raw = filepath or directory
    if not raw or "\0" in raw:
        raise ValueError("Select single_leg_manifest.json or its package directory")
    # Blender's // is file-relative, not process-current-directory-relative.
    # No ambiguous expansion for an unsaved scene or network/URL reference.
    if raw.startswith("//"):
        if not bpy.data.filepath or not Path(bpy.data.filepath).is_absolute():
            raise ValueError("Save the current .blend before using a Blender-relative path")
        raw = bpy.path.abspath(raw)
    if raw.startswith(("\\", "//")):
        raise ValueError("Select an absolute local path, not a network path")
    path = Path(raw)
    if not path.is_absolute():
        raise ValueError("Select an absolute local or saved Blender-relative path")
    if path.is_symlink():
        raise ValueError("A verified package manifest/directory must not be a symbolic link")
    if path.is_dir():
        return path
    if path.name == "single_leg_manifest.json" and path.is_file():
        return path.parent
    raise ValueError("Select single_leg_manifest.json or its existing package directory")


class REACHIN_OT_import_single_leg_package(bpy.types.Operator):
    bl_idname = "reachin.import_single_leg_package"
    bl_label = "Import Verified Single-Leg Package"
    bl_description = (
        "Import a verified selected-leg LOD0 package as new standard glTF objects; "
        "the sparse stitch chart is metadata only"
    )
    # This is a separate imported owner, not a native Generate/rebuild or an
    # operator with an advertised undo/redo contract.
    bl_options = set()

    filepath: StringProperty(
        name="Single-leg Manifest or Directory",
        subtype="FILE_PATH",
        default="",
        options={"PATH_SUPPORTS_BLEND_RELATIVE"},
    )
    directory: StringProperty(name="Package Directory", subtype="DIR_PATH", default="",
                              options={"PATH_SUPPORTS_BLEND_RELATIVE"})
    filter_glob: StringProperty(default="single_leg_manifest.json", options={"HIDDEN"})
    filter_folder: BoolProperty(default=True, options={"HIDDEN"})
    expected_sha256: StringProperty(
        name="Expected LOD0 Package SHA256 (optional)",
        description="An out-of-band trusted package digest; not an authenticity signature",
        default="",
    )

    @classmethod
    def poll(cls, context: bpy.types.Context) -> bool:
        return bool(context.mode == "OBJECT" and context.scene is not None
                    and context.view_layer is not None and bpy.app.version[:2] == (5, 3))

    def invoke(self, context: bpy.types.Context, _event: bpy.types.Event) -> set[str]:
        # Always let the user select a package; never re-import a previously
        # selected path just by clicking the panel's button.
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}

    def execute(self, context: bpy.types.Context) -> set[str]:
        try:
            path = _selected_single_leg_package(self.filepath, self.directory)
            # Lazy relative import preserves the older source-checkout ABI
            # generation workflow; installed ZIP contains both shared files.
            from .import_single_leg_blender import import_package
            collection, receipt = import_package(path, expected_sha256=self.expected_sha256 or None)
        except Exception as exc:
            self.report({"ERROR"}, f"Verified single-leg import failed: {exc}")
            return {"CANCELLED"}
        self.report({"INFO"}, f"Imported {collection.name} ({receipt['identity']['side']}, standard glTF; LOD0 chart metadata only)")
        return {"FINISHED"}


class REACHIN_OT_attach_native_stocking(bpy.types.Operator):
    bl_idname = "reachin.attach_native_stocking"
    bl_label = "Attach Stocking to Selected Rig"
    bl_description = "Attach a new LOD0 stocking to a declared neutral Standard reference rig"
    bl_options = {"REGISTER", "UNDO"}

    filepath: StringProperty(name="Binding Manifest", subtype="FILE_PATH", default="",
                             options={"PATH_SUPPORTS_BLEND_RELATIVE"})
    dyed: BoolProperty(name="Retained dyed product", default=False)
    filter_glob: StringProperty(default="*.json", options={"HIDDEN"})
    side: EnumProperty(name="Leg", items=(
        ("UNSET", "Select leg", ""), ("LEFT", "Left", ""), ("RIGHT", "Right", ""),
    ), default="UNSET")

    @classmethod
    def poll(cls, context: bpy.types.Context) -> bool:
        return bool(context.mode == "OBJECT" and context.scene is not None
                    and context.view_layer is not None and bpy.app.version[:2] == (5, 3)
                    and sorted(obj.type for obj in context.selected_objects) == ["ARMATURE", "MESH"])

    def invoke(self, context: bpy.types.Context, _event: bpy.types.Event) -> set[str]:
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}

    def execute(self, context: bpy.types.Context) -> set[str]:
        try:
            from .native_attachment import attach
            settings = context.scene.reachin_stockings
            if not self.dyed and (not settings.use_exact_recipe_json or not settings.recipe_json):
                raise ValueError("Load an exact neutral open-toe recipe before attaching")
            lib, _path, _info = abi.load_library(_configured_lib_path(context))
            obj = attach(context, lib, None if self.dyed else settings.recipe_json,
                         self.filepath, self.side.lower(), knit_axis=settings.micro_knit_axis,
                         dyed=self.dyed)
        except Exception as exc:
            self.report({"ERROR"}, f"Native stocking attachment failed: {exc}")
            return {"CANCELLED"}
        self.report({"INFO"}, f"Attached {obj.name} to the original rig")
        return {"FINISHED"}


class REACHIN_OT_attach_session_stocking(bpy.types.Operator):
    bl_idname = "reachin.attach_session_stocking"
    bl_label = "Attach from Body Session"
    bl_description = "Replay authored Standard markers and attach one plain or retained-dye open-toe stocking"
    bl_options = {"UNDO"}

    filepath: StringProperty(name="Saved Body Session", subtype="FILE_PATH", options={"SKIP_SAVE"})
    binding_path: StringProperty(name="Session Binding Manifest", subtype="FILE_PATH", options={"SKIP_SAVE"})
    dyed: BoolProperty(name="Retained dyed product", default=False, options={"SKIP_SAVE"})
    side: EnumProperty(name="Leg", items=(("UNSET", "Select leg", ""),
                                         ("LEFT", "Left", ""), ("RIGHT", "Right", "")),
                       options={"SKIP_SAVE"}, default="UNSET")

    @classmethod
    def poll(cls, context):
        return REACHIN_OT_attach_native_stocking.poll(context)

    def invoke(self, context, _event):
        return context.window_manager.invoke_props_dialog(self, width=520)

    def draw(self, _context):
        self.layout.prop(self, "side")
        self.layout.prop(self, "dyed")
        self.layout.prop(self, "filepath")
        self.layout.prop(self, "binding_path")

    def execute(self, context):
        try:
            from .native_attachment import attach
            settings = context.scene.reachin_stockings
            if not self.dyed and (not settings.use_exact_recipe_json or not settings.recipe_json):
                raise ValueError("Load an exact neutral open-toe recipe before attaching")
            lib, _, _ = abi.load_library(_configured_lib_path(context))
            obj = attach(context, lib, None if self.dyed else settings.recipe_json,
                         self.binding_path, self.side.lower(), knit_axis=settings.micro_knit_axis,
                         dyed=self.dyed, session_path=self.filepath)
        except Exception as exc:
            self.report({"ERROR"}, f"Session attachment failed: {exc}")
            return {"CANCELLED"}
        self.report({"INFO"}, f"Attached {obj.name} using saved markers")
        return {"FINISHED"}


class REACHIN_OT_generate_stocking(bpy.types.Operator):
    bl_idname = "reachin.generate_stocking"
    bl_label = "Generate / Rebuild Stocking"
    bl_description = "Generate or rebuild a static stocking mesh using the shared Rust ABI"
    bl_options = {"REGISTER", "UNDO"}

    strict_pose_fit: BoolProperty(
        name="Require Static Fit Check",
        description="Reject deep or unassessable selected-body vertex fit before changing the scene",
        default=False,
        options={"SKIP_SAVE"},
    )

    def execute(self, context: bpy.types.Context) -> set[str]:
        return self._generate(context)

    def _generate(self, context, snapshot=None):
        settings = context.scene.reachin_stockings
        unit_scale = float(context.scene.unit_settings.scale_length or 1.0)

        try:
            source_obj, existing_obj = _resolve_target_objects(context, settings)
            lib, _lib_path, lib_info = abi.load_library(_configured_lib_path(context))
            budget_supported = lib_info["has_render_budget_receipt"]
            budget_status = "supported" if budget_supported else "unsupported"
            abi_status = (
                f"OK · ABI {lib_info['abi_version']} · Core {lib_info['core_version']} "
                f"· render budget {budget_status}"
            )

            exact = snapshot is not None or settings.use_exact_recipe_json
            base_text = snapshot[0] if snapshot is not None else settings.recipe_json or default_recipe_json()
            parsed = parse_recipe_json(base_text)
            design = parsed if exact else apply_ui_overrides(parsed, settings)
            allow_preview = (
                source_obj is not None and source_obj.reachin_stockings.allow_preview_indentation
            )
            selected_as_supplied = source_obj is not None and not allow_preview
            fit_exclusion = pose_fit.selected_input_exclusion(
                source_obj, selected_as_supplied=selected_as_supplied
            )
            if self.strict_pose_fit and fit_exclusion:
                raise abi.ReachinAbiError("invalid_input", f"Static fit not checked: {fit_exclusion}")
            effective = effective_body_recipe(
                design, settings.body_mode, allow_selected_preview_indentation=allow_preview
            )
            budget_request = render_budget.request_from_recipe(effective)
            if budget_request is not None and not budget_supported:
                raise abi.ReachinAbiError(
                    "unsupported_feature",
                    "This core does not support verified render triangle budgets. "
                    "Upgrade the core, or select Legacy / Off to use original geometry.",
                )
            if snapshot is not None and effective != parsed:
                raise ValueError("Frozen body binding would change the recipe")
            recipe_json = (base_text if exact and effective == parsed
                           else json.dumps(effective, indent=2, allow_nan=False))

            if settings.body_mode == "SELECTED_MESH":
                assert source_obj is not None
                positions_m, indices, scale_abs = geometry.extract_static_body_mesh(
                    source_obj, unit_scale
                )
            else:
                positions_m, indices, scale_abs = None, None, (unit_scale, unit_scale, unit_scale)

            # Generate completely in core memory BEFORE touching any Blender data-block.
            raw_textures = {}
            with abi.generate_static_assets(lib, recipe_json, positions_m, indices) as handle:
                asset_info = handle.info()
                lod0 = handle.lod0_mesh()
                tri_count = lod0["triangle_count"]
                budget_receipt = None
                if budget_request is not None:
                    budget_receipt = render_budget.verify_receipt(
                        budget_request, handle.render_budget_receipt(), tri_count, lod0["has_tangents"]
                    )
                    if budget_receipt["subdivision_levels"] > 0 and not lod0["topology_matches"]:
                        raise abi.ReachinAbiError("invalid_result", "Refined LOD0 topology is not valid")
                budget_summary = render_budget.describe_receipt(
                    budget_request, budget_receipt, tri_count, budget_supported,
                )
                alignment = handle.alignment()
                local_from_canon, target_world = geometry.core_to_blender_transform(
                    settings.body_mode, alignment, scale_abs, unit_scale, source_obj
                )
                fit_screen = None
                if source_obj is not None or self.strict_pose_fit:
                    fit_screen = pose_fit.inspect_selected(
                        source_obj, selected_as_supplied, positions_m, indices,
                        lod0, local_from_canon, scale_abs,
                    )
                    if self.strict_pose_fit and fit_screen.status != "no_deep_vertices":
                        raise abi.ReachinAbiError("invalid_result", fit_screen.summary())
                material_data = handle.material()
                warnings = handle.warnings()
                if fit_screen and (fit_screen.status in {"deep_vertices", "inconclusive"}
                                   or (fit_screen.status == "unavailable" and selected_as_supplied)):
                    warnings = [fit_screen.summary(), *warnings]
                if settings.rebuild_material:
                    raw_textures = {
                        "base_color": handle.texture_u8(abi.REACHIN_TEXTURE_BASE_COLOR),
                        "normal": handle.texture_u8(abi.REACHIN_TEXTURE_NORMAL),
                        "orm": handle.texture_u8(abi.REACHIN_TEXTURE_ORM),
                        "micro_detail_normal": handle.texture_u8(abi.REACHIN_TEXTURE_MICRO_DETAIL_NORMAL),
                        "optics_v1": handle.texture_u8(abi.REACHIN_TEXTURE_OPTICS_V1),
                        "displacement_u16": handle.displacement_u16(),
                    }
                    if settings.micro_knit_axis and lod0["has_tangents"]:
                        try:
                            axis = handle.texture_u8(abi.REACHIN_TEXTURE_MICRO_KNIT_AXIS)
                        except abi.ReachinAbiError as exc:
                            if exc.status != abi.REACHIN_STATUS_OUT_OF_RANGE:
                                raise
                            axis = None  # Older ABI 1.x libraries lack texture kind 7.
                        if axis is None:
                            self.report({"WARNING"}, "Knit axis unavailable, using UV tangent")
                        raw_textures["micro_knit_axis"] = axis
        except Exception as exc:
            kind = exc.kind if isinstance(exc, abi.ReachinAbiError) else "error"
            if snapshot is None and isinstance(exc, abi.ReachinAbiError) and exc.kind in (
                "missing_library",
                "incompatible_version",
            ):
                settings.last_abi_status = f"ERROR ({kind}): {exc}"
            self.report({"ERROR"}, f"ReachinStockings generation failed: {exc}")
            return {"CANCELLED"}

        created_material = None
        previous_material = None
        material_summary = "Previous material preserved"
        previous_index = (
            existing_obj.data.polygons[0].material_index
            if existing_obj and existing_obj.data.polygons else 0
        )

        def prepare_material(staged):
            nonlocal created_material, previous_material, material_summary
            if not settings.rebuild_material:
                if previous_index < len(staged.data.materials):
                    for polygon in staged.data.polygons:
                        polygon.material_index = previous_index
                return
            previous_material = next(
                (m for m in staged.data.materials if m and m.get("reachin_managed")), None
            )
            material_summary, _ = materials.on_stocking_generated(
                stocking_obj=staged,
                material_data=material_data,
                asset_info=asset_info,
                textures=raw_textures,
                has_tangents=bool(lod0["has_tangents"]),
                normal_is_dx=bool(asset_info["result_flags"] & abi.REACHIN_RESULT_NORMAL_DX),
                micro_normal_scale=compute_micro_normal_scale(
                    parse_recipe_json(recipe_json),
                    asset_info["texture_resolution"],
                    has_reference=bool(asset_info["result_flags"] & abi.REACHIN_RESULT_HAS_REFERENCE),
                ),
            )
            created_material = next(
                (m for m in staged.data.materials
                 if m and m.name == staged.reachin_stockings.material_name), None
            )

        try:
            mesh_name = (
                f"{source_obj.name}_Stocking_Mesh"
                if source_obj is not None
                else "ReachinStocking_Bundled_Mesh"
            )
            new_mesh = geometry.build_native_mesh(mesh_name, lod0, local_from_canon)
            if len(new_mesh.polygons) != tri_count:
                bpy.data.meshes.remove(new_mesh)
                raise ValueError("Native Blender LOD0 triangle count does not match core geometry")
            v_count = len(lod0["positions"])
            summary = (
                f"{v_count} verts · {tri_count} tris · pieces={lod0['piece_triangles']} "
                f"· tangents={lod0['has_tangents']}"
            )
            if selected_as_supplied:
                summary += " · fit: supplied body"
            if self.strict_pose_fit:
                summary += " · static vertex screen passed"
            elif fit_screen is not None and fit_screen.status == "unavailable":
                summary += " · static fit not checked"
            if budget_request is not None:
                summary += f" · {budget_request['mode']} budget"
            metadata = {
                "fit_policy": "selected_as_supplied" if selected_as_supplied else "recipe",
                "effective_fit_basis": effective.get("export", {}).get("fit_basis", "preview_shape"),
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
            if snapshot is not None:
                metadata["frozen_product"] = snapshot[1]
            if fit_screen is not None:
                metadata["selected_pose_fit"] = {**fit_screen.receipt(), "required": self.strict_pose_fit}
            if budget_receipt is not None:
                metadata["render_triangle_budget_request"] = budget_request
                metadata["render_triangle_budget"] = budget_receipt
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
                prepare=prepare_material,
            )

        except Exception as exc:
            if created_material is not None:
                materials.discard_unused_material(created_material)
            self.report({"ERROR"}, f"ReachinStockings scene update failed: {exc}")
            return {"CANCELLED"}

        if created_material is not None:
            stocking_obj.reachin_stockings.material_name = created_material.name
        if previous_material is not None:
            materials.discard_unused_material(previous_material)
        settings.last_abi_status = abi_status
        settings.last_material_summary = material_summary
        settings.last_generation_summary = summary
        settings.last_render_budget_summary = budget_summary
        settings.last_warnings = "; ".join(warnings)
        if warnings:
            self.report({"WARNING"}, f"Generated {stocking_obj.name}: {summary} ({warnings[0]})")
        else:
            self.report({"INFO"}, f"Generated {stocking_obj.name}: {summary}")
        return {"FINISHED"}


class REACHIN_OT_generate_independent_bilateral(bpy.types.Operator):
    bl_idname = "reachin.generate_independent_bilateral"
    bl_label = "Generate Independent Left + Right Stockings"
    bl_description = "Generate two independent native LOD0 stockings and their shared neutral Standard mannequin"
    bl_options = {"REGISTER", "UNDO"}

    filepath: StringProperty(
        name="Bilateral Multi-Item Request", subtype="FILE_PATH", default="",
        options={"PATH_SUPPORTS_BLEND_RELATIVE"},
    )
    filter_glob: StringProperty(default="*.json", options={"HIDDEN"})

    @classmethod
    def poll(cls, context: bpy.types.Context) -> bool:
        return bool(context.mode == "OBJECT" and context.scene is not None
                    and bpy.app.version[:2] == (5, 3))

    def invoke(self, context: bpy.types.Context, _event: bpy.types.Event) -> set[str]:
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}

    def execute(self, context: bpy.types.Context) -> set[str]:
        from . import bilateral

        try:
            lib, _, _ = abi.load_library(_configured_lib_path(context))
            collection = bilateral.generate(context, lib, self.filepath)
        except Exception as exc:
            self.report({"ERROR"}, f"Independent bilateral generation failed: {exc}")
            return {"CANCELLED"}
        self.report({"INFO"}, f"Created {collection.name}: independent L/R and one neutral reference")
        return {"FINISHED"}


CLASSES = (
    *highlight_controls.CLASSES,
    REACHIN_OT_check_core_library,
    REACHIN_OT_load_recipe_json,
    REACHIN_OT_generate_stocking,
    REACHIN_OT_generate_snapshot,
    REACHIN_OT_import_single_leg_package,
    REACHIN_OT_attach_native_stocking,
    REACHIN_OT_attach_session_stocking,
    REACHIN_OT_generate_independent_bilateral,
)
