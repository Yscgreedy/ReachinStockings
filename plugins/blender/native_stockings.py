"""Opt-in exact-reference pair. Use only the trusted matching local Rust example."""
import json
import subprocess

import bpy

from native_source import require, sample


def host(p):
    return p[0], -p[2], p[1]


def oracle(bridge, probe):
    result = subprocess.run([bridge], text=True, capture_output=True, timeout=120,
                            input=json.dumps(probe, allow_nan=False))
    require(result.returncode == 0, result.stderr)
    return json.loads(result.stdout)


def populate(obj, arm, body, item):
    mesh = obj.data
    indices = item["indices"]
    mesh.from_pydata([host(p) for p in item["positions"]], [],
                     list(zip(*[iter(indices)] * 3, strict=True)))
    require(not mesh.validate(), "invalid garment")
    groups = {b["rs_id"]: obj.vertex_groups.new(name=b.name) for b in arm.data.bones}
    obj.shape_key_add(name="Basis")
    keys = {}
    for source in list(body.data.shape_keys.key_blocks)[1:]:
        key = obj.shape_key_add(name=source.name, from_mix=False)
        require(key.name == source.name, "shape name conflict")
        key.slider_min, key.slider_max = source.slider_min, source.slider_max
        driver = key.driver_add("value").driver
        driver.type = "AVERAGE"
        variable = driver.variables.new()
        variable.type = "SINGLE_PROP"
        target = variable.targets[0]
        target.id_type = "KEY"
        target.id = body.data.shape_keys
        target.data_path = source.path_from_id("value")
        keys[source.name] = key

    obj["rs_reference_stocking"] = True
    obj["rs_lod"] = item["lod"]
    obj["rs_source_rig_sha256"] = item["source_rig_sha256"]
    obj["rs_side"] = item["side"]
    for i, (p, row) in enumerate(zip(item["positions"], item["vertices"], strict=True)):
        require(row["status"] == {"state": "bound"} and row["side"] == item["side"]
                and row["provenance"]["kind"] == "source_triangle", "missing attachment")
        weights = row["influences"]
        require(abs(sum(w["weight"] for w in weights) - 1) <= 1e-6, "invalid weights")
        for w in weights:
            require(0 < w["weight"] <= 1, "invalid influence")
            groups[w["joint_id"]].add([i], w["weight"], "REPLACE")
        for delta in row["shape_deltas"]:
            keys[delta["target_id"]].data[i].co = host(
                [a+b for a, b in zip(p, delta["position_delta"], strict=True)])
    mod = obj.modifiers.new("Source rig", "ARMATURE")
    mod.object = arm


def attach(context, body, arm, semantic, manifest, bridge):
    """Build both sides at all three levels from a neutral pair or roll back newly created data."""
    context.view_layer.update()
    probe, _ = sample(context, body, arm, semantic, manifest)
    require(probe["rig"]["shape_targets"], "relative shape target required")
    require(not any(o.get("rs_reference_stocking") for o in bpy.data.objects),
            "existing garment")
    items = oracle(bridge, probe)
    require([(i["side"], i["lod"]) for i in items] ==
            [(s, level) for s in ("left", "right") for level in range(3)], "expected pair")
    names = [f"RS reference {i['side']} LOD{i['lod']}" for i in items]
    require(all(n not in bpy.data.objects for n in names), "existing garment")
    objects, meshes = [], []
    try:
        for name, item in zip(names, items, strict=True):
            meshes.append(bpy.data.meshes.new(name))
            obj = bpy.data.objects.new(name, meshes[-1])
            objects.append(obj)
            context.collection.objects.link(obj)
            populate(obj, arm, body, item)
        context.view_layer.update()
        for obj in objects:
            if obj["rs_lod"]:
                obj.hide_render = True
                obj.hide_set(True)
        return objects, probe["rig"], items
    except Exception:
        for obj in objects:
            bpy.data.objects.remove(obj, do_unlink=True)
        for mesh in meshes:
            bpy.data.meshes.remove(mesh)
        raise


def register_reference_operator(semantic, manifest, bridge):
    """Scope trusted inputs to this session. No executable path comes from the scene."""
    class REACHIN_OT_attach_reference(bpy.types.Operator):
        bl_idname = "reachin.attach_reference"
        bl_label = "Attach Reachin Reference Stockings"
        bl_options = {"REGISTER", "UNDO"}

        @classmethod
        def poll(cls, context):
            return context.mode == "OBJECT" and sorted(
                o.type for o in context.selected_objects) == ["ARMATURE", "MESH"]

        def execute(self, context):
            arm, body = sorted(context.selected_objects, key=lambda o: o.type)
            try:
                attach(context, body, arm, semantic, manifest, bridge)
            except (ValueError, KeyError, RuntimeError, OSError, subprocess.SubprocessError) as exc:
                self.report({"WARNING"}, str(exc))
                return {"CANCELLED"}
            return {"FINISHED"}

    bpy.utils.register_class(REACHIN_OT_attach_reference)
    return REACHIN_OT_attach_reference
