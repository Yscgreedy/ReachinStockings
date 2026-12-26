"""Actual Blender 5.3 emitted-importer tangent guard, synthetic and real package.

Without CLI output, run the exact Python source embedded in the Rust template
on a fixed GLB with V1-like metadata and deliberately invalid controls.
CI passes the actual exported package path and additionally verifies its emitted
script, geometry access, unchanged KHR angle, and persistent managed link.
"""
from __future__ import annotations

import copy
import json
from pathlib import Path
import runpy
import struct
import sys
import tempfile

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_blender53_material_response import (
    BASE, native, principled, render, setup, verify_plane, write_gltf_axis_fixture,
)

ROOT = Path(__file__).resolve().parents[1]
MANAGED = "explicit_uv_preserves_khr_rotation"
BASE_SURFACE = {
    **BASE, "specular_roughness_anisotropy": 0.8,
    "stocking_ext": {"denier": 20.0, "stretch_power": 1.3,
                    "fresnel_beta": 1.0, "absorption_k": 0.05},
}
MANIFEST = {
    "material_standard": "OpenPBR 1.0 (MaterialX 1.39)",
    "normal_convention": "open_g_l",
}
DIRECTION = {
    "basis": "explicit_mikktspace_core_uv",
    "file_v_from_core": "one_minus_v",
    "filament_azimuth": "not_recorded",
}


def template_text():
    source = (ROOT / "crates/reachin-export/src/templates.rs").read_text(encoding="utf-8")
    marker = 'pub const BLENDER_IMPORT_PY: &str = r#"'
    assert source.count(marker) == 1
    return source.split(marker, 1)[1].split('"#;', 1)[0]


def make_package(directory, case):
    directory.mkdir()
    path = directory / "stocking_lod0.glb"
    write_gltf_axis_fixture(path)
    raw = path.read_bytes()
    json_size, = struct.unpack_from("<I", raw, 12)
    end = 20 + json_size
    doc = json.loads(raw[20:end])
    binary = bytearray(raw[end+8:])
    gltf_mat = doc["materials"][0]
    aniso = gltf_mat["extensions"]["KHR_materials_anisotropy"]
    gltf_mat["extras"] = {"reachin_stockings": {
        "schema_version": 1, "role": "stocking",
        "direction_basis": copy.deepcopy(DIRECTION),
        "openpbr_surface": copy.deepcopy(BASE_SURFACE),
    }}
    doc["asset"]["generator"] = "ReachinStockings 0.1.0"
    sidecar = copy.deepcopy(BASE_SURFACE)
    manifest = copy.deepcopy(MANIFEST)
    extra = gltf_mat["extras"]["reachin_stockings"]
    primitive = doc["meshes"][0]["primitives"][0]
    if case == "generic":
        doc["asset"]["generator"] = "generic glTF writer"
    elif case == "missing_extra":
        del gltf_mat["extras"]
    elif case == "unknown_schema":
        extra["schema_version"] = 2
    elif case == "unavailable_basis":
        extra["direction_basis"]["basis"] = "unavailable"
    elif case == "omitted_manifest":
        manifest["glb_tangent_space"] = {"version": 1, "lods": [
            {"file": "stocking_lod0.glb", "status": "omitted_degenerate_uv"}
        ]}
    elif case == "conflicting_sidecar":
        sidecar["specular_roughness_anisotropy"] = 0.4
    elif case == "other_rotation":
        aniso["anisotropyRotation"] = 0.0
    elif case == "missing_tangent":
        del primitive["attributes"]["TANGENT"]
    elif case in ("invalid_tangent_sign", "zero_tangent", "nonunit_tangent", "nonorthogonal_tangent"):
        tangent_accessor = doc["accessors"][primitive["attributes"]["TANGENT"]]
        tangent_view = doc["bufferViews"][tangent_accessor["bufferView"]]
        offset = tangent_view["byteOffset"]
        if case == "invalid_tangent_sign":
            struct.pack_into("<f", binary, offset + 12, 0.0)
        else:
            tangent = {
                "zero_tangent": (0.0, 0.0, 0.0),
                "nonunit_tangent": (2.0, 0.0, 0.0),
                "nonorthogonal_tangent": (0.0, 1.0, 0.0),
            }[case]
            struct.pack_into("<3f", binary, offset, *tangent)
    elif case == "degenerate_uv":
        uv_accessor = doc["accessors"][primitive["attributes"]["TEXCOORD_0"]]
        uv_view = doc["bufferViews"][uv_accessor["bufferView"]]
        binary[uv_view["byteOffset"]:uv_view["byteOffset"]+uv_view["byteLength"]] = bytes(uv_view["byteLength"])
    elif case == "zero_strength":
        for surface in (sidecar, extra["openpbr_surface"]):
            surface["specular_roughness_anisotropy"] = 0.0
        aniso["anisotropyStrength"] = 0.0
    elif case == "no_manifest":
        manifest = {}
    elif case != "valid":
        raise ValueError(f"unknown synthetic case: {case}")
    data = json.dumps(doc, separators=(",", ":")).encode("utf-8")
    data += b" " * (-len(data) % 4)
    path.write_bytes(struct.pack("<4sIII4s", b"glTF", 2, 28 + len(data) + len(binary), len(data), b"JSON")
                     + data + struct.pack("<I4s", len(binary), b"BIN\0") + binary)
    (directory / "openpbr_material.json").write_text(json.dumps(sidecar), encoding="utf-8")
    (directory / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
    (directory / "import_blender.py").write_text(template_text(), encoding="utf-8")
    return sidecar


def run_import(package):
    return runpy.run_path(str(package / "import_blender.py"), run_name="__main__")


def current_axis(mat):
    node, = [node for node in mat.node_tree.nodes if node.type == "BSDF_PRINCIPLED"]
    tangent = node.inputs["Tangent"]
    link = None
    if tangent.is_linked:
        source, = tangent.links
        link = (source.from_node.bl_idname, source.from_socket.name, source.from_node.uv_map)
    return {
        "tangent": link,
        "strength": node.inputs["Anisotropic"].default_value,
        "rotation": node.inputs["Anisotropic Rotation"].default_value,
        "mode": mat.get("reachin_glb_anisotropy_mode"),
    }


def positive(package, globals_, strength):
    mat, meshes = globals_["mat"], globals_["imported_meshes"]
    before = current_axis(mat)
    assert globals_["glb_axis_mode"] == MANAGED
    assert before["mode"] == MANAGED
    assert before["tangent"] == ("ShaderNodeTangent", "Tangent", meshes[0].data.uv_layers.active.name)
    assert abs(before["strength"] - strength) < 1e-6 and abs(before["rotation"] - 0.25) < 1e-6
    # Make a deliberate existing/user-authored source label, then ask the guard
    # to run again. It must not replace even such a link or add a duplicate node.
    source = globals_["bsdf"].inputs["Tangent"].links[0].from_node
    source.label = "Test-existing UV tangent"
    num_nodes = len(mat.node_tree.nodes)
    mode = globals_["bind_reachin_glb_uv_tangent"](
        str(package / "stocking_lod0.glb"), globals_["openpbr"], globals_["manifest"],
        mat, globals_["bsdf"], meshes,
    )
    assert mode == "existing_tangent_preserved"
    assert len(mat.node_tree.nodes) == num_nodes
    assert globals_["bsdf"].inputs["Tangent"].links[0].from_node == source
    assert current_axis(mat) == before
    return before


def imported_strength_negative(package, result):
    # Clone an actual imported graph and remove only its managed link to
    # emulate a contradictory raw importer state before sidecar overrides.
    mat = result["mat"].copy()
    mat.pop("reachin_glb_anisotropy_mode", None)
    bsdf = principled_from_material(mat)
    tree = mat.node_tree
    tangent = bsdf.inputs["Tangent"]
    for link in list(tangent.links):
        tree.links.remove(link)
    bsdf.inputs["Anisotropic"].default_value = 0.4
    count = len(tree.nodes)
    bind = result["bind_reachin_glb_uv_tangent"]
    args = (str(package / "stocking_lod0.glb"), result["openpbr"], result["manifest"],
            mat, bsdf, result["imported_meshes"])
    reason = bind(*args)
    assert reason == "imported_khr_scalar_or_rotation_unverified"
    assert not tangent.is_linked and len(tree.nodes) == count
    assert abs(bsdf.inputs["Anisotropic"].default_value - 0.4) < 1e-6
    assert abs(bsdf.inputs["Anisotropic Rotation"].default_value - 0.25) < 1e-6
    assert mat.get("reachin_glb_anisotropy_mode") is None
    # A linked raw anisotropy control also cannot be verified as a scalar.
    bsdf.inputs["Anisotropic"].default_value = 0.8
    value = tree.nodes.new("ShaderNodeValue")
    value.outputs[0].default_value = 0.8
    tree.links.new(value.outputs[0], bsdf.inputs["Anisotropic"])
    reason2 = bind(*args)
    assert reason2 == "imported_khr_scalar_or_rotation_unverified"
    assert not tangent.is_linked and bsdf.inputs["Anisotropic"].is_linked
    assert len(tree.nodes) == count + 1 and mat.get("reachin_glb_anisotropy_mode") is None
    bpy.data.materials.remove(mat)
    return [reason, reason2]


def principled_from_material(mat):
    node, = [node for node in mat.node_tree.nodes if node.type == "BSDF_PRINCIPLED"]
    return node


def reopen(tmp, name, expected):
    path = tmp / f"reopen-{name}.blend"
    assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(path))
    assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(path))
    mat, = [m for m in bpy.data.materials if m.get("reachin_glb_anisotropy_mode") == MANAGED]
    assert current_axis(mat) == expected


def synthetic(temporary):
    expected = {
        "valid": MANAGED,
        "generic": "not_managed_reachin_glb",
        "missing_extra": "missing_or_ambiguous_stocking_v1",
        "unknown_schema": "unsupported_or_missing_core_tangent_basis",
        "unavailable_basis": "unsupported_or_missing_core_tangent_basis",
        "omitted_manifest": "manifest_reports_omitted_or_unknown_basis",
        "conflicting_sidecar": "unsupported_or_conflicting_khr_anisotropy",
        "other_rotation": "unsupported_or_conflicting_khr_anisotropy",
        "missing_tangent": "missing_explicit_glb_tangent_attributes",
        "invalid_tangent_sign": "invalid_glb_authored_tangent_frame",
        "zero_tangent": "invalid_glb_authored_tangent_frame",
        "nonunit_tangent": "invalid_glb_authored_tangent_frame",
        "nonorthogonal_tangent": "invalid_glb_authored_tangent_frame",
        "degenerate_uv": "imported_uv_basis_unverified",
        "zero_strength": "zero_anisotropy",
        "no_manifest": "missing_or_invalid_project_metadata",
    }
    rows = {}
    raw_importer_controls = []
    for case, reason in expected.items():
        package = temporary / case
        sidecar = make_package(package, case)
        bpy.ops.wm.read_factory_settings(use_empty=True)
        result = run_import(package)
        assert result["glb_axis_mode"] == reason, (case, result["glb_axis_mode"], reason)
        state = current_axis(result["mat"])
        expected_rotation = 0.0 if case == "other_rotation" else 0.25
        assert abs(state["rotation"] - expected_rotation) < 1e-6
        assert abs(state["strength"] - sidecar["specular_roughness_anisotropy"]) < 1e-6
        if case == "valid":
            stored = positive(package, result, 0.8)
            raw_importer_controls = imported_strength_negative(package, result)
            reopen(temporary, case, stored)
        else:
            assert state["tangent"] is None and state["mode"] is None, (case, state)
        rows[case] = {"result": reason, "state": state}

    # Test the actual emitted-script link in a real fixed material response,
    # rather than merely its graph. Compare like-for-like 0.25 rotations.
    scene, cam, light = setup()
    result = run_import(temporary / "valid")
    obj, = result["imported_meshes"]
    control = native("managed_axis_native_rotated", {"specular_roughness_anisotropy": 0.8})
    principled(control).inputs["Anisotropic Rotation"].default_value = 0.25
    assert result["glb_axis_mode"] == MANAGED
    verify_plane(obj)
    verify_plane(control)
    profiles = {}
    for name, piece in (("managed", obj), ("native_rotated", control)):
        profiles[name] = [
            sum(render(scene, cam, light, [obj, control], piece, temporary / f"managed_{name}_{azimuth}.exr",
                       view=0.0, key=18.0, azimuth=azimuth)) / 3.0
            for azimuth in (0, 45, 90)
        ]
    normalized = {k: [v / max(p) for v in p] for k, p in profiles.items()}
    delta = max(abs(a-b) for a, b in zip(normalized["managed"], normalized["native_rotated"]))
    assert delta < 0.08, (profiles, delta)
    return {"cases": rows, "raw_importer_controls": raw_importer_controls,
            "same_rotation_profiles": profiles, "profile_delta": delta}


def actual_package(package, temporary):
    source = package / "import_blender.py"
    assert source.read_text(encoding="utf-8") == template_text(), "not the actual emitted script from this source"
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(package / "stocking_lod0.glb"))
    raw, = [mat for mat in bpy.data.materials if mat.name.startswith("MI_Stocking_Procedural")]
    pre = current_axis(raw)
    assert pre["tangent"] is None and pre["mode"] is None and abs(pre["rotation"] - 0.25) < 1e-6
    bpy.ops.wm.read_factory_settings(use_empty=True)
    result = run_import(package)
    meshes = result["imported_meshes"]
    strength = result["openpbr"]["specular_roughness_anisotropy"]
    after = positive(package, result, strength)
    assert abs(after["rotation"] - pre["rotation"]) < 1e-6
    assert abs(after["strength"] - pre["strength"]) < 1e-6
    count = sum(len(obj.data.polygons) for obj in meshes)
    assert count > 0
    reopen(temporary, "actual-package", after)
    return {"mode": MANAGED, "raw": pre, "managed": after,
            "meshes": len(meshes), "polygons": count}


def main():
    if bpy.app.version[:2] != (5, 3):
        raise RuntimeError("This fixed emitted-importer regression targets Blender 5.3")
    args = sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else []
    assert len(args) <= 1
    with tempfile.TemporaryDirectory(prefix="reachin53-managed-axis-") as temp:
        temporary = Path(temp)
        report = synthetic(temporary)
        print("BLENDER53_MANAGED_AXIS_SYNTHETIC_PASS " + json.dumps(report, allow_nan=False))
        if args:
            actual = actual_package(Path(args[0]).resolve(), temporary)
            print("BLENDER53_MANAGED_AXIS_PACKAGE_PASS " + json.dumps(actual, allow_nan=False))


if __name__ == "__main__":
    main()
