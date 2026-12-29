"""Capture the #253 packed native scene in Cycles. Run in a fresh background session."""
from __future__ import annotations
import hashlib
import json
from pathlib import Path
import sys

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from stack253_fixture import LEGACY_RAW_SHA256, note_binding, strict_json, validate_identity


def surfaces(obj):
    mesh = obj.data
    return BVHTree.FromPolygons([obj.matrix_world @ v.co for v in mesh.vertices],
        [list(f.vertices) for f in mesh.polygons], all_triangles=True)


def visible_both(scene, parts, width, height):
    camera = scene.camera
    view = camera.data.view_frame(scene=scene)
    bounds = [[min(v[c] for v in view), max(v[c] for v in view)] for c in (0,1)]
    normal = camera.matrix_world.to_3x3() @ Vector((0,0,-1))
    trees = [surfaces(o) for o in parts]
    if any(trees[a].overlap(trees[b]) for a,b in ((0,1),(1,2),(0,2))):
        raise ValueError("The actual Blender piece meshes intersect each other or the body")
    visible, reversed_count = [],0
    for y in range(height):
        for x in range(width):
            coord = [(1-t)*a+t*b for (a,b),t in zip(bounds,((x+.5)/width,1-(y+.5)/height))]
            origin = camera.matrix_world @ Vector((*coord, 0))
            hits = [t.ray_cast(origin, normal) for t in trees]
            if any(h[0] is None for h in hits) or min(-normal.dot(h[1]) for h in hits)<.25:
                continue
            outside, inside, skin = [h[3] for h in hits]
            if skin > min(outside, inside):
                if not (outside < inside < skin):
                    reversed_count += 1
                else:
                    visible.append(y*width+x)
    if reversed_count or len(visible) < 100:
        raise ValueError(f"Insufficient verified outer/inner/body rays: {len(visible)}, reversed={reversed_count}")
    return visible


def descendants(mat):
    todo, visited, images = [mat.node_tree],set(),set()
    while todo:
        group = todo.pop()
        if group in visited: continue
        visited.add(group)
        for node in group.nodes:
            if node.type == "GROUP": todo.append(node.node_tree)
            if node.type == "TEX_IMAGE" and node.image: images.add(node.image)
    return images


def capture(out):
    if not bpy.app.background or bpy.app.version[:2] != (5,3) or not bpy.data.filepath:
        raise ValueError("Expected packed #253 file opened in Blender 5.3 background")
    if bpy.context.preferences.addons.get("reachin_stockings") is not None:
        raise ValueError("Reopen the packed result without the Reachin addon")
    scene = bpy.context.scene
    fixture_raw = scene.get("stack253_fixture_sha256")
    if "stack253_fixture_identity" in scene:
        identity = validate_identity(strict_json(scene["stack253_fixture_identity"]))
        if fixture_raw != identity["raw_sha256"]:
            raise ValueError("Packed raw fixture identity differs from semantic receipt")
        schema = "stack253/native/2"
    elif fixture_raw == LEGACY_RAW_SHA256:
        identity = None
        schema = "stack253/native/1"
    else:
        raise ValueError("Wrong scene input")
    out.mkdir(exist_ok=False)
    file_sha = hashlib.sha256(Path(bpy.data.filepath).read_bytes()).hexdigest()
    outer,inner,body = [scene.objects[name] for name in
                        ("Stack253.outer","Stack253.inner","Stack253.UnmodifiedBody")]
    if (len(outer.data.polygons) != 952 or len(inner.data.polygons) != 952
        or len(body.data.polygons) != 8184
        or len(inner.data.vertices) != 526 or len(outer.data.vertices) != 526
        or [obj.get("stack253_order") for obj in (inner, outer)] != [0, 1]
        or [obj.get("stack253_role") for obj in (inner, outer)] != ["inner", "outer"]):
        raise ValueError("Wrong packed layer or body identity")
    for attr in ("reachin_stretch", "reachin_s_param"):
        a, b = [obj.data.attributes[attr] for obj in (inner, outer)]
        if (a.domain != "CORNER" or b.domain != "CORNER"
            or [x.value for x in a.data] != [x.value for x in b.data]):
            raise ValueError(f"Packed {attr} bindings differ across the certified layers")
    a, b = [obj.data.uv_layers["UVMap"].uv for obj in (inner, outer)]
    if [tuple(x.vector) for x in a] != [tuple(x.vector) for x in b]:
        raise ValueError("Packed per-corner UV bindings differ across the certified layers")
    original = [x.data.materials[0] for x in (outer,inner)]
    imgs = [descendants(m) for m in original]
    if (not all(len(s) == 6 and all(i.packed_file for i in s) for s in imgs)
        or original[0] == original[1] or imgs[0] & imgs[1]):
        raise ValueError("Expected two independent six-channel packed materials")
    scene.render.resolution_x,scene.render.resolution_y = 112,144
    scene.render.resolution_percentage,scene.cycles.samples = 100,64
    scene.render.image_settings.file_format="OPEN_EXR"
    scene.render.image_settings.color_depth="32"
    scene.render.image_settings.color_mode="RGBA"
    inner_bounds = [Vector(v) for v in inner.bound_box]
    center = (inner_bounds[0]+inner_bounds[6])*.5
    records, masks = [],{}
    def render(view,seed,role):
        scene.cycles.seed = seed
        tag = note_binding(schema, file_sha, identity, view, seed, role)
        name = f"{view}-{seed}-{role}.exr"
        scene.render.use_stamp=False;scene.render.use_stamp_note=True
        scene.render.stamp_note_text=tag
        scene.render.filepath=str(out/name)
        assert bpy.ops.render.render(write_still=True)=={"FINISHED"}
        records.append({"view":view,"seed":seed,"role":role,"name":name,"note":tag,
                        "sha256":hashlib.sha256((out/name).read_bytes()).hexdigest()})
    for view in ("front","back"):
        if view=="back":
            scene.camera.location = center + Vector((.35,1.4,.18))
            scene.camera.rotation_euler=(center-scene.camera.location).to_track_quat("-Z","Y").to_euler()
        bpy.context.view_layer.update()
        masks[view]=visible_both(scene, [outer,inner,body],112,144)
        for seed in (23,61):
            for role,showout,showin,swap,bounces in (
                ("both",True,True,False,16),("inner",False,True,False,16),
                ("outer",True,False,False,16),("bare",False,False,False,16),
                ("swap",True,True,True,16),("limited",True,True,False,0),
                ("restore",True,True,False,16)):
                outer.hide_render,inner.hide_render=not showout,not showin
                outer.data.materials[0],inner.data.materials[0] = original[::-1] if swap else original
                scene.cycles.transparent_max_bounces=bounces
                render(view,seed,role)
        # Re-link the same named datablocks in the opposite scene submission order.
        collection=scene.collection
        existing = [obj for obj in collection.objects if obj in (outer, inner)]
        assert len(existing) == 2
        for obj in existing: collection.objects.unlink(obj)
        for obj in reversed(existing): collection.objects.link(obj)
        assert [obj for obj in collection.objects if obj in (outer, inner)] == existing[::-1]
        render(view,23,"relink")
    # Removing the outer object does not alter the original inner/body datablocks.
    bpy.data.objects.remove(outer,do_unlink=True)
    render("back",23,"removed")
    assert inner.data.materials[0] == original[1] and descendants(original[1])==imgs[1]
    doc={"schema":schema,"file_sha256":file_sha,"fixture_sha256":fixture_raw,
         "width":112,"height":144,"roi_indices":masks,"frames":records}
    if identity is not None:
        doc["fixture_identity"] = identity
    (out/"manifest.json").write_text(json.dumps(doc,sort_keys=True),encoding="utf8")


if __name__=="__main__":
    capture(Path(sys.argv[sys.argv.index("--")+1]).resolve())
