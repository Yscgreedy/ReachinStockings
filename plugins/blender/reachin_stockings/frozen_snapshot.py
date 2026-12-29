"""Explicit, digest-pinned ProductLibrary import via a trusted local CLI."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

import bpy
from bpy.props import StringProperty


def _resolve(path, expected, cli):
    # Never take an executable from a .blend, the snapshot, PATH or its directory.
    executable = Path(cli)
    if (not executable.is_absolute() or not executable.is_file()
            or executable.name.lower() != ("reachin-cli.exe" if os.name == "nt" else "reachin-cli")):
        raise ValueError("Set an absolute trusted reachin-cli path in add-on preferences")
    if not re.fullmatch(r"[0-9a-fA-F]{64}", expected):
        raise ValueError("Supply the trusted SHA-256 of the frozen file")
    if not path.is_file():
        raise ValueError("Choose a frozen ProductLibrary file")
    limit = 1024 * 1024
    with path.open("rb") as source:
        data = source.read(limit + 1)
    if len(data) > limit:
        raise ValueError("Frozen file exceeds 1 MiB")
    digest = hashlib.sha256(data).hexdigest()
    if digest != expected.lower():
        raise ValueError("Frozen file SHA-256 mismatch")
    # Pass the very bytes checked above. No filename is reopened by the CLI.
    result = subprocess.run(
        [str(executable), "product-library", "snapshot-recipe"],
        input=data, capture_output=True, timeout=30, cwd=executable.parent,
    )
    if result.returncode:
        raise ValueError(result.stderr.decode("utf-8", "replace").strip()[:300]
                         or "Snapshot rejected by reachin-cli")
    receipt = json.loads(result.stdout)
    recipe = receipt.pop("recipe_json")
    if (receipt["version"] != 1 or receipt["snapshot_sha256"] != digest
            or receipt["recipe_sha256"] != hashlib.sha256(recipe.encode()).hexdigest()):
        raise ValueError("Incompatible snapshot receipt or recipe mismatch")
    return recipe, receipt


class REACHIN_OT_generate_snapshot(bpy.types.Operator):
    bl_idname = "reachin.generate_snapshot"
    bl_label = "Generate Frozen Product"
    bl_description = "Generate the exact frozen recipe on its bundled mannequin without editing the panel recipe"
    bl_options = {"UNDO"}

    filepath: StringProperty(subtype="FILE_PATH", options={"SKIP_SAVE"})
    filter_glob: StringProperty(default="*.json", options={"HIDDEN"})
    expected_sha256: StringProperty(name="Trusted SHA-256", options={"SKIP_SAVE"})
    strict_pose_fit = False

    def invoke(self, context, _event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}

    def draw(self, _context):
        self.layout.prop(self, "expected_sha256")

    def execute(self, context):
        from .operators import REACHIN_OT_generate_stocking

        settings = context.scene.reachin_stockings
        try:
            if settings.body_mode != "BUNDLED_MANNEQUIN" or not settings.rebuild_material:
                raise ValueError("Choose Bundled Mannequin and enable Rebuild Material")
            prefs = context.preferences.addons[__package__].preferences
            snapshot = _resolve(Path(bpy.path.abspath(self.filepath)), self.expected_sha256,
                                prefs.snapshot_cli)
        except Exception as exc:
            self.report({"ERROR"}, f"Frozen product rejected: {exc}")
            return {"CANCELLED"}
        return REACHIN_OT_generate_stocking._generate(self, context, snapshot)
