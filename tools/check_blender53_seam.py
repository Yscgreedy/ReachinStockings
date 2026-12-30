"""Run under factory-startup Blender 5.3 on blender_seam output."""
import hashlib
import json
import math
import subprocess
import sys
from pathlib import Path

import bpy
from mathutils import Vector

def require(ok, detail):
    if not ok:
        raise ValueError(detail)


def alpha(raw, uv):
    # Top-down RGBA8. The managed BaseColor image repeats with linear filtering.
    u, v = uv
    x, y = 256 * u - .5, 256 * (1 - v) - .5
    i, j = math.floor(x), math.floor(y)
    return sum(raw[4 * (((j + dy) % 256) * 256 + (i + dx) % 256) + 3] * wx * wy
               for dx, wx in enumerate((1 - (x-i), x-i))
               for dy, wy in enumerate((1 - (y-j), y-j)))


def install(archive, library):
    import os
    os.environ.pop("REACHIN_FFI_LIB", None)
    require("FINISHED" in bpy.ops.preferences.addon_install(filepath=str(archive)), "install")
    bpy.ops.wm.read_factory_settings(use_empty=True)
    require("FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings"), "enable")
    from reachin_stockings import abi
    bpy.context.preferences.addons["reachin_stockings"].preferences.library_path = ""
    lib, used, _ = abi.load_library()
    package = Path(abi.__file__).resolve().parent
    require(package.is_relative_to(Path(os.environ["BLENDER_USER_RESOURCES"]).resolve())
            and used.resolve() == package / "lib" / Path(*abi.platform_lib_subpath())
            and used.read_bytes() == library.read_bytes(), "wrong installed ABI")
    return lib


def generate(root, data, lib):
    from reachin_stockings import abi
    settings = bpy.context.scene.reachin_stockings
    settings.body_mode = "BUNDLED_MANNEQUIN"
    settings.rebuild_material = True
    face, ids = data["source"]
    lod = data["lods"][0]
    result = []
    for enabled in (False, True):
        recipe = json.loads(json.dumps(data["recipe"]))
        recipe["silhouette"]["back_seam"] = enabled
        name = str(enabled).lower()
        path = root / f"{name}.rsk.json"
        path.write_text(json.dumps(recipe))
        require("FINISHED" in bpy.ops.reachin.load_recipe_json(filepath=str(path)), "load recipe")
        settings.use_exact_recipe_json = True
        require("FINISHED" in bpy.ops.reachin.generate_stocking(), "generate")
        stock = settings.generated_bundled_object
        require(json.loads(stock.reachin_stockings.recipe_json) == recipe, "operator recipe")
        mesh = stock.data
        loops = list(mesh.polygons[face].loop_indices)
        actual = [mesh.loops[i].vertex_index for i in loops]
        for i, j, (x,y,z) in zip(loops, ids, data["original_xyz"], strict=True):
            require((mesh.vertices[mesh.loops[i].vertex_index].co - Vector((x,-z,y))).length < 1e-6,
                    "operator corner position mismatch")
            require(list(mesh.uv_layers["UVMap"].uv[i].vector) == lod["uvs"][j],
                    "operator corner UV mismatch")
        print("Installed ordered corners", name, face, actual)
        with abi.generate_static_assets(lib, path.read_text()) as handle:
            tex = handle.texture_u8(abi.REACHIN_TEXTURE_BASE_COLOR)
            require((tex["width"], tex["height"], tex["channels"]) == (256, 256, 4), "ABI size")
            (root / f"seam-{name}.rgba").write_bytes(tex["bytes"])
        result.append(stock.active_material.copy())
    bpy.ops.object.select_all(action="DESELECT")
    return result


def instrument(obj, raw, managed=None):
    if managed is not None:
        obj.data.materials.clear()
        obj.data.materials.append(managed.copy())
        obj.active_material_index = 0
    else:
        _, caps = materials.build_or_update_stocking_material(
            obj, {}, {"texture_resolution": 256},
            {"base_color": dict(width=256, height=256, channels=4, bytes=raw)},
            has_tangents=False)
        require(caps["optics_mode"] == "static_alpha_fallback", caps)
    tree = obj.active_material.node_tree
    nodes, link = tree.nodes, tree.links.new
    output, = (n for n in nodes if n.type == "OUTPUT_MATERIAL")
    bsdf = output.inputs["Surface"].links[0].from_node
    source = bsdf.inputs["Alpha"].links[0].from_socket
    tex = source.node
    uv = tex.inputs["Vector"].links[0].from_socket
    require(source.name == "Alpha" and tex.type == "TEX_IMAGE" and
            tex.interpolation == "Linear" and tex.extension == "REPEAT" and
            uv.node.uv_map == "UVMap", "unexpected managed alpha route")
    # Only replace final shading. Bake the actual upstream U,V,alpha sockets.
    separate = nodes.new("ShaderNodeSeparateXYZ")
    link(uv, separate.inputs[0])
    combine = nodes.new("ShaderNodeCombineXYZ")
    for sock, dest in zip([separate.outputs[0], separate.outputs[1], source], combine.inputs):
        link(sock, dest)
    emit = nodes.new("ShaderNodeEmission")
    link(combine.outputs[0], emit.inputs["Color"])
    link(emit.outputs[0], output.inputs["Surface"])
    target = nodes.new("ShaderNodeTexImage")
    target.image = bpy.data.images.new("Readback", 128, 128, float_buffer=True)
    target.image.colorspace_settings.name = "Non-Color"
    nodes.active = target
    return target.image


def build(lod, transform):
    neutral, squat = lod["endpoints"]
    face, ids = neutral["output"]
    require(squat["output"] == [face, ids] and lod["indices"][3*face:3*face+3] == ids,
            "destination mismatch")
    mesh = geometry.build_native_mesh(lod["level"], dict(lod, positions=neutral["positions"]), transform)
    obj = bpy.data.objects.new(lod["level"], mesh)
    bpy.context.collection.objects.link(obj)
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    obj.shape_key_add(name="Relaxed")
    key = obj.shape_key_add(name="Squat")
    for dst, p in zip(key.data, squat["positions"], strict=True):
        dst.co = transform @ Vector(p)
    # Only the selected ordered face has area in this separate bake target.
    # Its pixel (8+x, 8+y) represents weights (64-x-y,x,y)/64.
    layout = mesh.uv_layers.new(name="Readback", do_init=False)
    for i, xy in zip(mesh.polygons[face].loop_indices, [(8.5, 8.5), (72.5, 8.5), (8.5, 72.5)], strict=True):
        layout.uv[i].vector = (xy[0]/128, xy[1]/128)
    mesh.uv_layers.active = layout
    return obj, key


def bake(target):
    status = bpy.ops.object.bake(type="EMIT", margin=0, use_clear=True, uv_layer="Readback")
    require(status == {"FINISHED"}, status)
    return target.pixels[:]


def pixel(pixels, x):
    idx = 4 * ((8 + 56 - x) * 128 + 8 + x)
    return pixels[idx:idx+3]


def position_pass(obj, target):
    # Read the actual shading position to reject a static bake replay.
    tree = obj.active_material.node_tree
    emit, = (node for node in tree.nodes if node.type == "EMISSION")
    original = emit.inputs["Color"].links[0].from_socket
    geo = tree.nodes.new("ShaderNodeNewGeometry")
    add = tree.nodes.new("ShaderNodeVectorMath")
    add.operation = "ADD"
    add.inputs[1].default_value = (1, 1, 1)
    tree.links.new(geo.outputs["Position"], add.inputs[0])
    tree.links.new(add.outputs[0], emit.inputs["Color"])
    result = bake(target)
    tree.links.new(original, emit.inputs["Color"])
    tree.nodes.remove(geo)
    tree.nodes.remove(add)
    return result


def shifted_pass(obj, target, face, samples):
    # Negative control on this private object, leaving all IDs unchanged.
    layer = obj.data.uv_layers["UVMap"]
    for i in obj.data.polygons[face].loop_indices:
        layer.uv[i].vector[0] += 1/128
    obj.data.update()
    bpy.context.view_layer.update()
    pixels = bake(target)
    errors = [128 * abs(pixel(pixels, s["x"])[0] - s["uv"][0]) for s in samples]
    require(all(.99 < e < 1.01 for e in errors), "one-needle drift missed")
    print("Rejected shifted UV", len(errors), min(errors), max(errors))
    return errors


def metrics(rows):
    index = {(r["lod"], r["pose"], r["seam"], r["x"]): r for r in rows}
    require(len(index) == len(rows) == 276, "missing or duplicate samples")
    errors = [[], []]
    drift = [[], []]
    residual, delta, motion, position, contrast = [], [], [], [], []
    for lod in range(3):
        for pose in range(2):
            for x in range(6, 51, 2):
                off, on = [index[lod, pose, s, x] for s in range(2)]
                increase = on["alpha"] - off["alpha"]
                if x == (32 if athletic else 36):
                    require(increase > 100, "missing seam")
                    contrast.append(increase)
                if x in (6, 50):
                    require(abs(increase) <= 1, "unexpected seam outside band")
                if pose:
                    motion.append(math.dist(on["shading_xyz"], index[lod, 0, 1, x]["shading_xyz"]))
                for row in (off, on):
                    first = index[0, 0, row["seam"], x]
                    for i in range(2):
                        errors[i].append(128 * abs(row["uv"][i] - row["expected_uv"][i]))
                        drift[i].append(128 * abs(row["uv"][i] - first["uv"][i]))
                    residual.append(abs(row["alpha"] - row["expected_alpha"]))
                    delta.append(abs(row["alpha"] - first["alpha"]))
                    position.append(math.dist(row["position"], row["shading_xyz"]))
    require(max(map(max, errors + drift)) <= .1, "UV phase")
    require(max(residual + delta) <= 1, "alpha phase")
    require(max(position) < 2e-5 and min(motion) > .05, "static or incorrect pose")
    return dict(samples=len(rows), certified=sum(row['seam'] for row in rows), max_cpu_uv_units=list(map(max, errors)),
                max_phase_units=list(map(max, drift)), max_cpu_alpha_lsb=max(residual),
                max_phase_alpha_lsb=max(delta), min_pose_motion_m=min(motion),
                max_position_error_m=max(position), min_centre_contrast_lsb=min(contrast))


def run(root):
    require(bpy.app.version[:2] == (5, 3), bpy.app.version)
    if not athletic:
        addon.register()
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 1
    bpy.ops.object.select_all(action="DESELECT")
    transform, _ = geometry.core_to_blender_transform("BUNDLED", None, (1, 1, 1))
    data = json.loads((root / "source.json").read_text())
    require(data["source"] == ([1343, [740, 782, 784]] if athletic else [341, [244, 258, 271]]), "wrong source")
    require(data["recipe"]["pose"]["mannequin"] == ("cc0_female_athletic" if athletic else "cc0_female_standard") and
            data["recipe"]["silhouette"]["back_seam"], "wrong recipe")
    require(data["lods"][0]["endpoints"][0]["output"] == data["source"], "source order")
    managed = generate(root, data, lib) if athletic else [None, None]
    textures = [(root / f"seam-{state}.rgba").read_bytes() for state in ("false", "true")]
    rows = []
    baseline = {}
    shifted = []
    for level, lod in enumerate(data["lods"]):
        require(lod["level"] == f"Lod{level}", "LOD order")
        obj, key = build(lod, transform)
        for enabled, raw in enumerate(textures):
            target = instrument(obj, raw, managed[enabled])
            for pose, endpoint in enumerate(lod["endpoints"]):
                key.value = pose
                bpy.context.view_layer.update()
                evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get()).data
                face, ids = endpoint["output"]
                require(list(evaluated.polygons[face].vertices) == ids, "wrong ordered face")
                points = [evaluated.vertices[i].co.copy() for i in ids]
                pixels = bake(target)
                xyz = position_pass(obj, target)
                for s in endpoint["samples"]:
                    x = s["x"]
                    weights = [8/64, x/64, (56-x)/64]
                    current = sum((w*p for w,p in zip(weights,points)), Vector())
                    expected = transform @ Vector(s["xyz"])
                    require((current-expected).length < 5e-7, "posed position")
                    address = s["address"]["address"]
                    require(address["chart"]["side"] == ("left" if athletic else "right") and s["address"]["u_winding"] == 0,
                            "wrong side or winding")
                    for axis, value in zip(("needle", "course"), s["uv"], strict=True):
                        part = address[axis]
                        require(part["index"] + part["fraction"] == 128 * value, "wrong phase")
                    baseline.setdefault(x, (s["address"], s["uv"]))
                    require(baseline[x] == (s["address"], s["uv"]), "phase identity")
                    u, v, a = pixel(pixels, x)
                    shading = [c-1 for c in pixel(xyz, x)]
                    rows.append(dict(lod=level, pose=pose, seam=enabled, x=x, face=face,
                                     ids=ids, shading_xyz=shading, position=list(current), uv=[u,v], alpha=a*255,
                                     expected_uv=s["uv"], expected_alpha=alpha(raw, s["uv"])))
        shifted.extend(shifted_pass(obj, target, face, endpoint["samples"]))
        obj.select_set(False)
    require(len(shifted) == 69, 'incomplete shifted control')
    return rows, shifted


if __name__ == "__main__":
    executable, work, *extra = map(Path, sys.argv[sys.argv.index("--") + 1:])
    athletic = bool(extra)
    if athletic:
        archive, library = [p.resolve(strict=True) for p in extra]
        lib = install(archive, library)
    else:
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins/blender"))
    import reachin_stockings as addon
    from reachin_stockings import geometry, materials
    work.mkdir()
    root = work / "input"
    subprocess.run([str(executable.resolve(strict=True)), str(root)] + (["--athletic-left"] if athletic else []), check=True, timeout=120)
    rows, shifted = run(root)
    (root.parent/"readback.json").write_text(json.dumps(rows, allow_nan=False))
    report = metrics(rows)
    report['shifted_controls'] = len(shifted)
    report['shifted_needle_range'] = [min(shifted), max(shifted)]
    # Replay the neutral pass in place of the moving pass, then remove the
    # seam. Each must fail through the same gate as a real regression.
    for key, reason in (("pose", "static or incorrect pose"), ("seam", "missing seam")):
        base = {(r["lod"], r["pose"], r["seam"], r["x"]): r for r in rows}
        bad = []
        for r in rows:
            src = base[r["lod"], 0 if key == "pose" else r["pose"],
                       0 if key == "seam" else r["seam"], r["x"]]
            bad.append(dict(src, **{key: r[key]}))
        try:
            metrics(bad)
        except ValueError as exc:
            require(str(exc) == reason, exc)
            print("Rejected", reason)
        else:
            raise ValueError(f"missed {reason}")
    report["blender"] = bpy.app.version_string
    report["build"] = bpy.app.build_hash.decode()
    report["sha256"] = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in
                        [executable, root/"source.json", root/"seam-true.rgba", root/"seam-false.rgba",
                         root.parent/"readback.json", *extra]}
    (root.parent/"report.json").write_text(json.dumps(report, indent=2, sort_keys=True)+"\n")
    print("PASS", json.dumps(report, sort_keys=True))
