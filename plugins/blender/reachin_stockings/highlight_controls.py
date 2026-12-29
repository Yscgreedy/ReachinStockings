"""Edit only explicitly chosen optical overrides in the scene's authored recipe."""

import hashlib
import json
import math
from dataclasses import dataclass

import bpy
from bpy.props import EnumProperty, FloatProperty, StringProperty

from .recipe import default_recipe_json, parse_recipe_json


@dataclass(frozen=True)
class Control:
    key: str
    label: str
    suggestion: float
    description: str


CONTROLS = (
    Control("specular_roughness", "Main Roughness", 0.40,
            "Base of the baked ORM.G roughness; local variation still applies"),
    Control("specular_weight", "Main Specular Weight", 1.0,
            "Primary specular weight, separate from coat and sheen"),
    Control("coat_roughness", "Coat Roughness", 0.30,
            "Width of the independent coat lobe; does not enable coat"),
    Control("anisotropy", "Anisotropy", 0.65,
            "Main anisotropy strength; needs usable tangents and a supporting renderer"),
    Control("axis_rotation", "Knit Axis Rotation", 0.0,
            "Fraction of a half-turn; requires Follow Knit Direction and a supported knit"),
    Control("micro_normal", "Micro Normal", 1.0,
            "Scale only the baked micro-relief slope, not macro normals or displacement"),
    Control("roughness_variation", "Roughness Variation", 1.0,
            "Blend the baked local roughness into its uniform base; zero is uniform"),
)
FIELDS = {control.key + "_override" for control in CONTROLS}


@dataclass(frozen=True)
class Member:
    start: int
    value: int
    end: int


def _skip_space(text, pos):
    while pos < len(text) and text[pos] in " \t\r\n":
        pos += 1
    return pos


def _read_members(text, pos):
    """Index one object's raw member tokens; nested values stay opaque."""
    if text[pos:pos+1] != "{":
        raise ValueError("Expected a recipe object")
    decoder = json.JSONDecoder()
    pos = _skip_space(text, pos + 1)
    members = {}
    while text[pos:pos+1] != "}":
        key, key_end = decoder.raw_decode(text, pos)
        if not isinstance(key, str) or key in members:
            raise ValueError(f"Duplicate or invalid recipe member: {key!r}")
        colon = _skip_space(text, key_end)
        if text[colon:colon+1] != ":":
            raise ValueError("Invalid recipe member separator")
        value = _skip_space(text, colon + 1)
        _, end = decoder.raw_decode(text, value)
        members[key] = Member(pos, value, end)
        pos = _skip_space(text, end)
        if text[pos:pos+1] != ",":
            break
        pos = _skip_space(text, pos + 1)
    if text[pos:pos+1] != "}":
        raise ValueError("Invalid recipe object enclosure")
    return members, pos


def _require_unit(value):
    if type(value) not in (int, float) or not 0.0 <= value <= 1.0 or not math.isfinite(value):
        raise ValueError("Highlight overrides must be finite numbers from 0 to 1")


def edit_highlight_recipe(text: str, changes: dict[str, float | None]) -> str:
    """None deletes one override (Auto); only supplied keys can change."""
    if not changes:
        return text
    if not changes.keys() <= FIELDS:
        raise ValueError("Unrecognized highlight override")
    for value in changes.values():
        if value is not None:
            _require_unit(value)
    recipe = parse_recipe_json(text)
    root, _ = _read_members(text, _skip_space(text, 0))
    if "textile" not in root:
        raise ValueError("An authored textile object is required to edit highlights")
    begin = root["textile"].value
    members, end = _read_members(text, begin)
    old = recipe["textile"]
    edits = {k: v for k, v in changes.items()
             if (v is None and k in old) or (v is not None and
                (type(old.get(k)) not in (int, float) or old.get(k) != v))}
    if not edits:
        return text

    def number(value):
        return format(value, ".9g")

    lines = []
    for key, member in members.items():
        if key not in edits:
            lines.append(text[member.start:member.end])
        elif edits[key] is not None:
            lines.append(text[member.start:member.value] + number(edits[key]))
    lines.extend(json.dumps(key) + ": " + number(value)
                 for key, value in edits.items() if key not in members)

    if "\n" in text[begin:end] and lines:
        first = next(iter(members.values()), None)
        close_indent = text[text.rfind("\n", begin, end) + 1:end]
        if close_indent.strip():
            close_indent = ""
        indent = close_indent + "  "
        if first:
            start_line = text.rfind("\n", begin, first.start)
            if start_line >= 0:
                first_indent = text[start_line + 1:first.start]
                if not first_indent.strip():
                    indent = first_indent
        body = "\n" + indent + (",\n" + indent).join(lines) + "\n" + close_indent
    else:
        body = ", ".join(lines)
    return text[:begin+1] + body + text[end:]


def _recipe_text(settings):
    return settings.recipe_json or default_recipe_json()


def _digest(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


_MODES = (
    ("KEEP", "Keep", "Leave the authored value unchanged"),
    ("AUTO", "Auto", "Remove the override and use the core's automatic model"),
    ("SET", "Set", "Write this explicit value, including zero"),
)


class REACHIN_OT_edit_highlight_controls(bpy.types.Operator):
    bl_idname = "reachin.edit_highlight_controls"
    bl_label = "Edit Highlight Controls"
    bl_description = "Edit selected recipe overrides; the existing stocking stays intact until Generate"
    bl_options = {"UNDO"}

    expected_recipe: StringProperty(options={"HIDDEN", "SKIP_SAVE"})

    for control in CONTROLS:
        __annotations__[f"{control.key}_mode"] = EnumProperty(
            name=control.label, items=_MODES, default="KEEP", options={"SKIP_SAVE"}
        )
        __annotations__[control.key] = FloatProperty(
            name=control.label, description=control.description, default=control.suggestion,
            soft_min=0.0, soft_max=1.0, precision=3, options={"SKIP_SAVE"}
        )
    del control

    def invoke(self, context, _event):
        text = _recipe_text(context.scene.reachin_stockings)
        try:
            textile = parse_recipe_json(text).get("textile", {})
        except ValueError as exc:
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}
        self.expected_recipe = _digest(text)
        for control in CONTROLS:
            current = textile.get(control.key + "_override")
            setattr(self, control.key + "_mode", "KEEP")
            if type(current) in (int, float) and 0.0 <= current <= 1.0 and math.isfinite(current):
                setattr(self, control.key, float(current))
            else:
                setattr(self, control.key, control.suggestion)
        return context.window_manager.invoke_props_dialog(self, width=520)

    def draw(self, context):
        layout = self.layout
        try:
            textile = parse_recipe_json(_recipe_text(context.scene.reachin_stockings)).get("textile", {})
        except ValueError:
            layout.label(text="Current recipe is invalid", icon="ERROR")
            return
        layout.label(text="Auto removes an override. Keep preserves the recipe.")
        for control in CONTROLS:
            value = textile.get(control.key + "_override")
            if value is None:
                current = "Auto"
            elif type(value) in (int, float) and 0.0 <= value <= 1.0:
                current = format(value, ".3g")
            else:
                current = "Invalid"
            row = layout.row(align=True)
            row.label(text=f"{control.label} ({current})")
            row.prop(self, control.key + "_mode", text="")
            field = row.row(align=True)
            field.enabled = getattr(self, control.key + "_mode") == "SET"
            field.prop(self, control.key, text="")
        layout.label(text="Rotation requires Follow Knit Direction in Cycles.")
        layout.label(text="Use Rebuild Material + Generate after applying.")

    def execute(self, context):
        settings = context.scene.reachin_stockings
        text = _recipe_text(settings)
        if self.expected_recipe and self.expected_recipe != _digest(text):
            self.report({"ERROR"}, "Recipe changed; reopen Highlight Controls to edit the current recipe")
            return {"CANCELLED"}
        changes = {}
        for control in CONTROLS:
            mode = getattr(self, control.key + "_mode")
            if mode != "KEEP":
                changes[control.key + "_override"] = (
                    getattr(self, control.key) if mode == "SET" else None
                )
        try:
            edited = edit_highlight_recipe(text, changes)
        except (TypeError, ValueError, OverflowError) as exc:
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}
        if edited != text:
            settings.recipe_json = edited
        return {"FINISHED"}


CLASSES = (REACHIN_OT_edit_highlight_controls,)
