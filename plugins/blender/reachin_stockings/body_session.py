"""Explicit saved-session input for unplaced Standard attachment."""
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile

import bpy

SCHEMA = "reachin-blender-session-bind.v1"
DYED_SCHEMA = "reachin-blender-session-dyed-bind.v1"
PROPERTY = "reachin_body_session"
# The native generator independently checks the entire host mesh against this
# exact reference. A matching vertex count or sixteen labels would not suffice.
STANDARD = "382e0bb7be331b40f95e9e203bf219b665accd4a36f9710c3edd354b4d663463"
REGIONS = ("waist", "crotch", "hip", "knee", "ankle", "heel", "forefoot", "toe_region")


def _require(ok, reason):
    if not ok:
        raise ValueError(reason)


def _read(path, limit):
    _require(path.is_absolute() and not str(path).startswith(("//", "\\"))
             and not path.is_symlink() and path.is_file(), "expected a local regular session input")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    _require(0 < len(data) <= limit, f"empty or oversized session input: {path.name}")
    return data


def _sibling(path, name, suffix):
    _require(isinstance(name, str) and name.lower().endswith(suffix)
             and not any(c in name for c in "/\\:\0"), "expected a sibling " + suffix + " file")
    return _read(path.with_name(name), 1024 * 1024)


def _reopen(cli, mesh, host, saved):
    # Neither .blend nor any manifest can choose an executable. Replay only
    # the bytes just read, even if the user concurrently replaces a file.
    exe = Path(cli)
    expected = "reachin-body-session.exe" if os.name == "nt" else "reachin-body-session"
    _require(exe.is_absolute() and not str(exe).startswith(("//", "\\"))
             and exe.name == expected and exe.is_file() and not exe.is_symlink(),
             "Set an absolute trusted reachin-body-session path in add-on preferences")
    with tempfile.TemporaryDirectory(prefix="reachin-session-") as directory:
        args = [str(exe), "reopen"]
        for name, raw in (("body.obj", mesh), ("host.json", host), ("session.json", saved)):
            target = Path(directory) / name
            target.write_bytes(raw)
            args.append(str(target))
        result = subprocess.run(args, cwd=exe.parent, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=30)
    _require(result.returncode == 0, "Session replay failed: " +
             result.stderr.decode("utf-8", "replace").strip()[:300])
    return json.loads(result.stdout)


def resolve(context, path, binding, session_path, *, dyed=False):
    from .native_source import FRAME
    schema = DYED_SCHEMA if dyed else SCHEMA
    fields = {"schema", "rig", "body", "host", "session_sha256"}
    if dyed:
        fields |= {"wardrobe", "leg_overrides", "dye"}
    _require(isinstance(binding, dict) and binding.get("schema") == schema
             and set(binding) == fields, "invalid session binding manifest")
    rig = binding["rig"]
    _require(isinstance(rig, dict) and set(rig) == {
        "rig_id", "rig_revision", "topology_sha256", "joint_sides", "vertex_sides"
    }, "invalid session rig fields")
    _require(session_path and (not session_path.startswith("//") or bpy.data.filepath),
             "choose a saved session")
    saved = _read(Path(bpy.path.abspath(session_path)), 8 * 1024 * 1024)
    digest = hashlib.sha256(saved).hexdigest()
    _require(binding["session_sha256"] == digest, "session SHA-256 mismatch")
    mesh = _sibling(path, binding["body"], ".obj")
    _require(hashlib.sha256(mesh).hexdigest() == STANDARD, "expected exact Standard OBJ bytes")
    host = _sibling(path, binding["host"], ".json")
    prefs = context.preferences.addons[__package__].preferences
    result = _reopen(prefs.body_session_cli, mesh, host, saved)
    session = json.loads(saved)
    doc = result["document"]
    _require(result["mesh_sha256"] == session["mesh_sha256"] == STANDARD
             and result["correction_ids"] == [c["record_id"] for c in session["corrections"]]
             and doc["semantic_revision"] == session["final_revision"]
             and doc["source"] == session["base"]["source"], "session receipt mismatch")
    _require(session["input"] == {"orientation": "y_up_positive_z", "units": "m"}
             and doc["frame"] == dict(FRAME, up=[0, 1, 0], forward=[0, 0, 1]),
             "expected Standard Y-up +Z metre frame with zero origin")
    # This OBJ already has centred, grounded canonical metre coordinates.
    # Store the source evidence untouched and convert only the FFI probe.
    semantic = copy.deepcopy(doc)
    semantic["frame"] = FRAME
    ids = [(side, region) for side in ("left", "right") for region in REGIONS]
    _require(len(doc["markers"]) == len(result["imported_markers"]) == len(ids),
             "incomplete session markers")
    for marker, point, (side, region) in zip(semantic["markers"], result["imported_markers"], ids):
        witness = marker["witness"]
        _require(marker["id"] == point["id"] == {"side": side, "region": region}
                 and witness["kind"] == "authored", "expected 16 explicit authored markers")
        x, y, z = point["position_m"]
        _require(math.dist((x, y, z), witness["source_position"]) <= 1e-8,
                 "inconsistent source and imported marker")
        witness["source_position"] = [x, -z, y]
    snapshot = dict(schema=schema, session_sha256=digest, mesh_sha256=STANDARD,
                    host_sha256=hashlib.sha256(host).hexdigest(),
                    document=doc, corrections=session["corrections"],
                    imported_markers=result["imported_markers"])
    return semantic, rig, snapshot


def check_surface(probe, session):
    mesh = probe["rig"]["bind_mesh"]
    for point in session["imported_markers"]:
        key = point["id"]
        hits = [i for i, p in enumerate(mesh["positions"])
                if math.dist(p, point["position_m"]) <= 1e-5]
        _require(hits and all(mesh["vertex_sides"][i] == key["side"] for i in hits),
                 f"missing or ambiguous host marker: {key['side']} {key['region']}")


def draw_session(layout, obj):
    if obj is None or PROPERTY not in obj:
        return
    try:
        data = json.loads(obj[PROPERTY])
        doc = data["document"]
        dye = obj.get("reachin_native_dyed_attachment")
        if dye is not None or data.get("schema") == DYED_SCHEMA:
            native = obj.get("reachin_native_attachment")
            _require(data.get("schema") == DYED_SCHEMA and isinstance(dye, str)
                     and isinstance(native, str)
                     and data["selected_side"] == obj["reachin_attachment_side"]
                     and data["dyed_attachment_sha256"] == hashlib.sha256(dye.encode()).hexdigest()
                     and data["native_attachment_sha256"] == hashlib.sha256(native.encode()).hexdigest(),
                     "inconsistent saved dyed attachment")
        box = layout.box()
        if dye is not None:
            box.label(text=f"Retained dye · {data['selected_side']}")
        box.label(text=f"Saved markers · revision {doc['semantic_revision']} · source XYZ (m)")
        edits = {}
        for correction in data["corrections"]:
            change = correction["change"]
            if change["target"] == "marker":
                key = change["id"]
                edits[key["side"], key["region"]] = correction["record_id"]
        for m in doc["markers"]:
            key = m["id"]["side"], m["id"]["region"]
            x, y, z = m["witness"]["source_position"]
            box.label(text=f"{key[0]} {key[1]}  {x:.5f}  {y:.5f}  {z:.5f}")
            if key in edits:
                box.label(text=f"Edit {edits[key]} · {m['witness']['record_id']}", icon="CHECKMARK")
        box.label(text=f"Corrections: {len(data['corrections'])}")
    except (ValueError, TypeError, KeyError, AttributeError):
        layout.label(text="Unreadable saved markers", icon="ERROR")
