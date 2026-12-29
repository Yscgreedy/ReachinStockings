"""Edit retained PNG dye bindings without mutating recipes or attached objects."""
import copy
import hashlib
import json
from pathlib import Path
import struct
import uuid

import bpy
from bpy.props import (BoolProperty, CollectionProperty, EnumProperty, FloatProperty,
                       FloatVectorProperty, IntProperty, StringProperty)

from . import abi
from .operators import _configured_lib_path


def require(condition, message):
    if not condition:
        raise ValueError(message)


def _bytes(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, indent=2).encode()


def _sha(data):
    return hashlib.sha256(data).hexdigest()


def _read(path, limit, digest):
    require(path.is_file() and not path.is_symlink(), "Expected a regular retained file")
    with path.open("rb") as f:
        data = f.read(limit + 1)
    require(len(data) <= limit and _sha(data) == digest, f"Changed or oversized {path.name}")
    return data


def _source(path):
    from . import native_attachment as native
    semantic, rig, request = native.load_dyed_manifest(str(path), False)
    layers = Path(request["dye_layers_path"])
    data = _read(layers, 2 << 20, request["dye_layers_sha256"])
    doc = json.loads(data.decode(), object_pairs_hook=native._unique_fields,
                     parse_constant=native._bad_constant)
    manifest = dict(schema=native.DYED_MANIFEST_SCHEMA, semantic=semantic, rig=rig,
                    wardrobe=request["wardrobe"], leg_overrides=request["leg_overrides"],
                    dye=dict(document=layers.name, document_sha256=_sha(data),
                             filter=request["dye_filter"]))
    return manifest, doc, request


def _check(context, path, side):
    from . import native_attachment as native
    from .native_source import sample
    manifest, doc, request = _source(path)
    body, arm = native.selected_pair(context)
    context.view_layer.update()
    probe, _ = sample(context, body, arm, manifest["semantic"], manifest["rig"])
    probe["version"] = 1
    lib, _, _ = abi.load_library(_configured_lib_path(context))
    # The actual native generator validates the original wire bytes, piece,
    # side, mask hashes and filter limits. Never install a preview object.
    with abi.generate_dyed_native_attachment(lib, request, probe, side) as handle:
        receipt = handle.native_attachment_receipt()["dyed"]["dye_layers"]
        require(receipt["document_sha256"] == request["dye_layers_sha256"]
                and receipt["selected_side"] == side, "Dye receipt mismatch")
    require(doc["layers"] and all(layer["dye"] is not None
            and layer["source"]["kind"] == "asset" and layer["craft_intensity"] == 0
            for layer in doc["layers"]), "Editor requires PNG dye layers with zero craft intensity")
    return manifest, doc


class ReachinDyeRow(bpy.types.PropertyGroup):
    layer_id: StringProperty()
    source_id: StringProperty()
    scope: StringProperty()
    enabled: BoolProperty(name="Enabled")
    # Canonical data must not be transformed when the blend working space changes.
    rgb: FloatVectorProperty(name="Dye (Linear Rec.709)", size=3, min=0, max=1)
    weight: FloatProperty(name="Dye weight", min=0, max=1)
    mirror_u: BoolProperty(name="Mirror U")
    mirror_v: BoolProperty(name="Mirror V")


class ReachinDyeDraft(bpy.types.PropertyGroup):
    rows: CollectionProperty(type=ReachinDyeRow)
    source: StringProperty()
    fingerprint: StringProperty()
    side: StringProperty()
    output: StringProperty(name="New folder", subtype="DIR_PATH")


def _populate(draft, path, side, manifest, doc):
    draft.rows.clear()
    for layer in doc["layers"]:
        row = draft.rows.add()
        row.layer_id = row.source_id = layer["id"]
        row.enabled, row.scope = layer["enabled"], layer["scope"]
        row.rgb, row.weight = layer["dye"]["color_linear_rgb"], layer["dye"]["weight"]
        row.mirror_u = layer["transform"]["mirror_u"]
        row.mirror_v = layer["transform"]["mirror_v"]
    draft.source, draft.side = str(path), side
    draft.fingerprint = _sha(_bytes(manifest))
    draft.output = ""


def _edited(row, originals):
    layer = copy.deepcopy(originals[row.source_id])
    layer["id"], layer["enabled"] = row.layer_id, row.enabled
    layer["transform"].update(mirror_u=row.mirror_u, mirror_v=row.mirror_v)

    # RNA stores floats in single precision. Keep untouched JSON numbers exact.
    def changed(old, value):
        return old if struct.unpack("f", struct.pack("f", old))[0] == value else value

    dye = layer["dye"]
    dye["weight"] = changed(dye["weight"], row.weight)
    dye["color_linear_rgb"] = [changed(old, new) for old, new in
                               zip(dye["color_linear_rgb"], row.rgb, strict=True)]
    return layer


def _unchanged(draft):
    manifest, doc, _ = _source(Path(draft.source))
    require(_sha(_bytes(manifest)) == draft.fingerprint, "Source changed. Reopen the binding")
    return manifest, doc


def _save(context, draft):
    require(draft.output, "Choose a new local directory")
    out = Path(bpy.path.abspath(draft.output))
    require(out.is_absolute() and not str(out).startswith(("//", "\\")),
            "Choose an absolute local directory")
    source = Path(draft.source)
    manifest, doc = _unchanged(draft)
    originals = {layer["id"]: layer for layer in doc["layers"]}
    require(1 <= len(draft.rows) <= 8, "Expected one to eight dye layers")
    doc["layers"] = [_edited(row, originals) for row in draft.rows]
    data = _bytes(doc)
    manifest["dye"].update(document="layers.json", document_sha256=_sha(data))
    target = out / "binding.json"
    created = []

    def write(path, content):
        with path.open("xb") as f:
            created.append(path)
            f.write(content)

    out.mkdir()  # Never reuse an existing revision, including an empty folder.
    try:
        for digest in sorted({asset["content_sha256"] for asset in doc["assets"]}):
            require(len(digest) == 64 and all(c in "0123456789abcdef" for c in digest),
                    "Invalid PNG digest")
            name = f"png-mask-v1-{digest}.png"
            write(out / name, _read(source.parent / name, 4 << 20, digest))
        write(out / "layers.json", data)
        write(target, _bytes(manifest))
        checked = _check(context, target, draft.side)
    except Exception:
        for path in reversed(created):
            path.unlink(missing_ok=True)
        out.rmdir()
        raise
    _populate(draft, target, draft.side, *checked)


class REACHIN_OT_open_dye(bpy.types.Operator):
    bl_idname = "reachin.open_dye"
    bl_label = "Open Dye Binding"
    bl_options = {"UNDO"}

    filepath: StringProperty(name="Binding", subtype="FILE_PATH")
    filter_glob: StringProperty(default="*.json", options={"HIDDEN"})
    side: EnumProperty(name="Leg", items=(("left", "Left", ""), ("right", "Right", "")))

    def invoke(self, context, _event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}

    def execute(self, context):
        try:
            path = Path(bpy.path.abspath(self.filepath))
            checked = _check(context, path, self.side)
            _populate(context.scene.reachin_dye, path, self.side, *checked)
        except Exception as exc:
            self.report({"ERROR"}, f"Open dye binding: {exc}")
            return {"CANCELLED"}
        return {"FINISHED"}


class REACHIN_OT_dye_row(bpy.types.Operator):
    bl_idname = "reachin.dye_row"
    bl_label = "Edit Dye Order"
    bl_options = {"UNDO"}

    index: IntProperty()
    action: EnumProperty(items=(("COPY", "Copy", ""), ("UP", "Earlier", ""), ("DOWN", "Later", "")))

    def execute(self, context):
        rows = context.scene.reachin_dye.rows
        i = self.index
        if not 0 <= i < len(rows):
            return {"CANCELLED"}
        if self.action == "COPY":
            if len(rows) >= 8:
                self.report({"ERROR"}, "At most eight dye layers")
                return {"CANCELLED"}
            new = rows.add()
            new.layer_id = "copy-" + uuid.uuid4().hex
            for field in ("source_id", "scope", "enabled", "rgb", "weight", "mirror_u", "mirror_v"):
                setattr(new, field, getattr(rows[i], field))
            rows.move(len(rows) - 1, i + 1)
        else:
            dest = i + (-1 if self.action == "UP" else 1)
            if not 0 <= dest < len(rows):
                return {"CANCELLED"}
            rows.move(i, dest)
        return {"FINISHED"}


class REACHIN_OT_save_dye(bpy.types.Operator):
    bl_idname = "reachin.save_dye"
    bl_label = "Validate & Save New Binding"

    def execute(self, context):
        try:
            _save(context, context.scene.reachin_dye)
        except Exception as exc:
            self.report({"ERROR"}, f"Save dye binding: {exc}")
            return {"CANCELLED"}
        self.report({"INFO"}, "Dye revision saved. Existing attachments unchanged")
        return {"FINISHED"}


class REACHIN_OT_attach_saved_dye(bpy.types.Operator):
    bl_idname = "reachin.attach_saved_dye"
    bl_label = "Attach Saved Binding"
    bl_description = "Attach the saved revision, excluding any unsaved draft edits"
    bl_options = {"UNDO"}

    def execute(self, context):
        draft = context.scene.reachin_dye
        try:
            _unchanged(draft)
            return bpy.ops.reachin.attach_native_stocking(
                filepath=draft.source, side=draft.side.upper(), dyed=True)
        except Exception as exc:
            self.report({"ERROR"}, f"Attach saved binding: {exc}")
            return {"CANCELLED"}


class REACHIN_PT_dye_editor(bpy.types.Panel):
    bl_label = "Native Dye Layers"
    bl_idname = "REACHIN_PT_dye_editor"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Reachin"
    bl_options = {"DEFAULT_CLOSED"}

    def draw(self, context):
        layout = self.layout
        draft = context.scene.reachin_dye
        layout.label(text="Select neutral mesh + armature")
        buttons = layout.row(align=True)
        for side in ("left", "right"):
            buttons.operator("reachin.open_dye", text="Open " + side.title()).side = side
        if not draft.source:
            return
        layout.label(text=f"{draft.side.title()} · Base color only · Back to front")
        for i, layer in enumerate(draft.rows):
            box = layout.box()
            box.prop(layer, "enabled", text=f"{layer.scope} · {layer.layer_id}")
            buttons = box.row(align=True)
            for action, icon, active in (("UP", "TRIA_UP", i > 0),
                                         ("DOWN", "TRIA_DOWN", i + 1 < len(draft.rows)),
                                         ("COPY", "DUPLICATE", len(draft.rows) < 8)):
                cell = buttons.row(align=True)
                cell.enabled = active
                op = cell.operator("reachin.dye_row", text="", icon=icon)
                op.action, op.index = action, i
            box.label(text="Dye · Linear Rec.709")
            rgb = box.row(align=True)
            for channel, name in enumerate("RGB"):
                rgb.prop(layer, "rgb", index=channel, text=name)
            box.prop(layer, "weight", slider=True)
            mirrors = box.row(align=True)
            mirrors.prop(layer, "mirror_u")
            mirrors.prop(layer, "mirror_v")
        layout.prop(draft, "output")
        layout.operator("reachin.save_dye")
        layout.label(text="Saved binding (excludes draft edits)")
        layout.label(text=draft.source)
        layout.operator("reachin.attach_saved_dye")


CLASSES = (ReachinDyeRow, ReachinDyeDraft, REACHIN_OT_open_dye, REACHIN_OT_dye_row,
           REACHIN_OT_save_dye, REACHIN_OT_attach_saved_dye, REACHIN_PT_dye_editor)
