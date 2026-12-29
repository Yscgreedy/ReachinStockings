"""ReachinStockings native Blender addon (Issue #65: static mesh generation)."""

# Packaging note: plugins/blender/build_zip.py injects 3 external canonical
# modules into this package at build time: tools/reachin_single_leg_package.py,
# tools/import_single_leg_blender.py, and plugins/blender/native_source.py.

from __future__ import annotations

import bpy

from . import operators, properties, ui, pose_optics, charted_pair, dye_editor

bl_info = {
    "name": "ReachinStockings",
    "author": "ReachinStockings",
    "version": (0, 1, 0),
    "blender": (5, 3, 0),
    "location": "View3D > Sidebar > Reachin",
    "description": "Generate undoable static stocking meshes directly via the shared Rust C ABI",
    "category": "Mesh",
}

_ALL_CLASSES = (
    *properties.CLASSES,
    *operators.CLASSES,
    *ui.CLASSES,
    *pose_optics.CLASSES,
    *charted_pair.CLASSES,
    *dye_editor.CLASSES,
)


def register() -> None:
    if bpy.app.version < (5, 3, 0):
        raise RuntimeError("ReachinStockings requires Blender 5.3 or newer")
    for cls in _ALL_CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.Scene.reachin_dye = bpy.props.PointerProperty(type=dye_editor.ReachinDyeDraft)
    bpy.types.Scene.reachin_stockings = bpy.props.PointerProperty(
        type=properties.ReachinSceneSettings
    )
    bpy.types.Object.reachin_stockings = bpy.props.PointerProperty(
        type=properties.ReachinObjectLink
    )


def unregister() -> None:
    if hasattr(bpy.types.Scene, "reachin_dye"):
        del bpy.types.Scene.reachin_dye
    if hasattr(bpy.types.Object, "reachin_stockings"):
        del bpy.types.Object.reachin_stockings
    if hasattr(bpy.types.Scene, "reachin_stockings"):
        del bpy.types.Scene.reachin_stockings
    for cls in reversed(_ALL_CLASSES):
        bpy.utils.unregister_class(cls)
