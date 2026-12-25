"""3D Viewport sidebar panel for ReachinStockings."""

from __future__ import annotations

import bpy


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
        if settings.body_mode == "SELECTED_MESH":
            active = context.active_object
            if active is None:
                layout.label(text="Active: (none)", icon="ERROR")
            else:
                layout.label(text=f"Active: {active.name} ({active.type})")

        layout.separator()
        col = layout.column(align=True)
        col.label(text="Recipe")
        col.operator("reachin.load_recipe_json", icon="FILE_FOLDER")
        col.prop(settings, "cut_type")
        col.prop(settings, "s_end")
        col.prop(settings, "thigh_squish")
        col.prop(settings, "weave_type")
        col.prop(settings, "denier")
        col.prop(settings, "oiliness")
        col.prop(settings, "sheen")
        col.prop(settings, "base_color")
        col.prop(settings, "fit_basis")
        col.prop(settings, "optics_v1")
        col.prop(settings, "macro_resolution")
        col.prop(settings, "require_style_topology")

        layout.separator()
        layout.prop(settings, "rebuild_material")
        layout.operator("reachin.generate_stocking", icon="MOD_CLOTH")
        if settings.last_generation_summary:
            summary_box = layout.box()
            summary_box.label(text=settings.last_generation_summary)
            if settings.last_material_summary:
                summary_box.label(text=settings.last_material_summary, icon="MATERIAL")
            if settings.last_warnings:
                summary_box.label(text=settings.last_warnings, icon="INFO")


CLASSES = (VIEW3D_PT_reachin_stockings,)
