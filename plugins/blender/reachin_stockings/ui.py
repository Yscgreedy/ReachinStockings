"""3D Viewport sidebar panel for ReachinStockings."""

from __future__ import annotations

import bpy

from .body_session import draw_session
from .color_space import working_space_id


class VIEW3D_PT_reachin_stockings(bpy.types.Panel):
    bl_label = "ReachinStockings"
    bl_idname = "VIEW3D_PT_reachin_stockings"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Reachin"

    def draw(self, context: bpy.types.Context) -> None:
        layout = self.layout
        settings = context.scene.reachin_stockings

        box = layout.box()
        box.label(text="Core ABI")
        box.label(text=settings.last_abi_status)
        box.operator("reachin.check_core_library", icon="PLUGIN")

        layout.separator()
        layout.prop(settings, "body_mode")
        recipe_fit_enabled = settings.body_mode != "SELECTED_MESH"
        if settings.body_mode == "SELECTED_MESH":
            active = context.active_object
            if active is None:
                layout.label(text="Active: (none)", icon="ERROR")
            else:
                layout.label(text=f"Active: {active.name} ({active.type})")
                if active.type == "MESH":
                    source = active.reachin_stockings.source_object
                    if source is not None and source.reachin_stockings.generated_object != active:
                        source = None
                    elif source is None and "reachin_stockings_meta" not in active:
                        source = active
                    if source is not None and source.type == "MESH" and source.library is None:
                        layout.prop(source.reachin_stockings, "allow_preview_indentation")
                        recipe_fit_enabled = source.reachin_stockings.allow_preview_indentation
                        if not recipe_fit_enabled:
                            layout.label(text="Fit: supplied body (no added thigh indentation)")

        layout.separator()
        col = layout.column(align=True)
        col.label(text="Recipe")
        col.operator("reachin.load_recipe_json", icon="FILE_FOLDER")
        col.operator("reachin.generate_snapshot", icon="PACKAGE")
        col.prop(settings, "cut_type")
        col.prop(settings, "s_end")
        fit = col.row()
        fit.enabled = recipe_fit_enabled
        fit.prop(settings, "thigh_squish")
        col.prop(settings, "weave_type")
        col.prop(settings, "denier")
        col.prop(settings, "oiliness")
        col.prop(settings, "sheen")
        try:
            working_space_id()
        except ValueError as exc:
            col.label(text=str(exc), icon="ERROR")
        else:
            col.prop(settings, "base_color_picker")
        if settings.base_color_error:
            col.label(text=settings.base_color_error, icon="ERROR")
        fit = col.row()
        fit.enabled = recipe_fit_enabled
        fit.prop(settings, "fit_basis")
        col.prop(settings, "optics_v1")
        col.prop(settings, "macro_resolution")
        col.prop(settings, "require_style_topology")

        density = layout.box()
        density.label(text="Static Render Density")
        density.prop(settings, "render_triangle_budget_mode")
        if settings.render_triangle_budget_mode == "custom":
            density.prop(settings, "render_triangle_target")
        density.label(text="Whole stocking pair · LOD0 only")
        if settings.last_render_budget_summary:
            for part in settings.last_render_budget_summary.split(" · "):
                density.label(text=part)

        layout.separator()
        layout.prop(settings, "rebuild_material")
        if settings.rebuild_material:
            layout.prop(settings, "micro_knit_axis")
            layout.operator("reachin.edit_highlight_controls", icon="MATERIAL")
        layout.operator("reachin.generate_stocking", icon="MOD_CLOTH").strict_pose_fit = False
        if settings.body_mode == "SELECTED_MESH":
            layout.operator(
                "reachin.generate_stocking", text="Generate with Static Fit Check", icon="CHECKMARK"
            ).strict_pose_fit = True
        if settings.last_generation_summary:
            summary_box = layout.box()
            summary_box.label(text=settings.last_generation_summary)
            if settings.last_material_summary:
                summary_box.label(text=settings.last_material_summary, icon="MATERIAL")
            if settings.last_warnings:
                summary_box.label(text=settings.last_warnings, icon="INFO")

        attachment = layout.box()
        attachment.label(text="Native Rig Attachment · LOD0")
        attachment.label(text="Neutral Standard mesh + Armature + manifest")
        row = attachment.row(align=True)
        for side in ("LEFT", "RIGHT"):
            op = row.operator("reachin.attach_native_stocking", text=f"Attach {side.title()}")
            op.side, op.dyed = side, False
        row = attachment.row(align=True)
        for side in ("LEFT", "RIGHT"):
            row.operator("reachin.attach_session_stocking", text=f"Session {side.title()}").side = side
        draw_session(attachment, context.active_object)
        attachment.prop(settings, "micro_knit_axis", text="Knit axis (Cycles for dyed)")
        attachment.label(text="Retained dye · product manifest (no recipe override)")
        row = attachment.row(align=True)
        for side in ("LEFT", "RIGHT"):
            op = row.operator("reachin.attach_native_stocking", text=f"Dyed {side.title()}")
            op.side, op.dyed = side, True

        bilateral = layout.box()
        bilateral.label(text="Independent Bilateral · LOD0")
        bilateral.label(text="Two recipe items, one neutral Standard mannequin")
        bilateral.operator("reachin.generate_independent_bilateral", icon="FILE_FOLDER")

        handoff = layout.box()
        handoff.label(text="Verified Single-Leg Package · LOD0")
        handoff.operator("reachin.import_single_leg_package", icon="FILE_FOLDER")
        handoff.label(text="Standard glTF; chart metadata only")


CLASSES = (VIEW3D_PT_reachin_stockings,)
