"""Actual neutral Generic closed garment: CLI GLB -> stock Blender 5.3 Cycles.

No stocking node edits. This validates standard-Gltf alpha/roughness delivery,
not a live pose field, a unique cylindrical inverse, or OpticsV1 host shading.
"""
from __future__ import annotations

import argparse
import collections
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_blender53_managed_visual as visual

ROOT = Path(__file__).resolve().parents[1]
NAMES = ("RS_Chart_Left", "RS_Chart_Right", "RS_Chart_SharedTransition")
visual.BODY = ROOT / "crates/reachin-body/assets/mannequins/cc0_female_generic_lower.obj"


def invoke(cli, *args):
    result = subprocess.run([str(cli), *map(str, args)], text=True, capture_output=True, timeout=120)
    assert result.returncode == 0, (result.args, result.stdout, result.stderr)
    return result.stdout


def digest(data):
    return hashlib.sha256(data).hexdigest()


def prepare(cli, old_cli, work):
    recipe = json.loads((ROOT / "validation/asset-v1/mist-tangent97.rsk.json").read_text())
    # Retain the exact MIST55 neutral garment/industrial settings; select
    # Generic explicitly, not the nominal Standard mannequin in the fixture.
    recipe["pose"]["mannequin"] = "cc0_female_generic"
    recipe["export"].update(fit_basis="target_neutral", export_lods=False,
                            export_body_squish_morph=False, macro_resolution=256,
                            micro_resolution=64, optics_v1=True)
    source = work / "mist-generic-neutral.rsk.json"
    source.write_text(json.dumps(recipe, indent=2))
    dirs = {name: work / name for name in ("legacy", "base", "left", "right")}
    invoke(cli, "export", "--recipe", source, "--out", dirs["legacy"])
    if old_cli:
        legacy_old = work / "exact-prior-legacy"
        invoke(old_cli, "export", "--recipe", source, "--out", legacy_old)
        inventory = lambda root: {p.relative_to(root).as_posix(): digest(p.read_bytes())
                                  for p in root.rglob("*") if p.is_file()}
        assert inventory(dirs["legacy"]) == inventory(legacy_old)
    for name in ("base", "left", "right"):
        flags = [] if name == "base" else [f"--{name}-specular-roughness", "0.82"]
        invoke(cli, "export-charted-pair", "--recipe", source, "--out", dirs[name], *flags)
    return dirs


def trace_image(socket):
    # Trace the standard importer-generated node wiring from the actual BSDF
    # input. A separate-color node may route G from the packed ORM image.
    seen = set()
    images = []
    def visit(s):
        for link in s.links:
            if link.is_muted:
                continue
            node = link.from_node
            if node.as_pointer() in seen:
                continue
            seen.add(node.as_pointer())
            if node.bl_idname == "ShaderNodeTexImage":
                images.append(node.image)
            else:
                for input in node.inputs:
                    visit(input)
    visit(socket)
    image, = images
    assert image.packed_file and image.packed_file.data
    return image


def material_graph(mat):
    tree = mat.node_tree
    bsdf, = [n for n in tree.nodes if n.bl_idname == "ShaderNodeBsdfPrincipled"]
    base = trace_image(bsdf.inputs["Base Color"])
    alpha = trace_image(bsdf.inputs["Alpha"])
    orm = trace_image(bsdf.inputs["Roughness"])
    normal = trace_image(bsdf.inputs["Normal"])
    assert alpha == base
    assert tuple(base.size) == tuple(orm.size) == tuple(normal.size) == (256, 256)
    assert base.colorspace_settings.interop_id in ("srgb_rec709_scene", "srgb_rec709_display")
    assert orm.colorspace_settings.interop_id == normal.colorspace_settings.interop_id == "data"
    # Same generated standard graph, with no hand-tuned material nodes.
    links = sorted((l.from_node.bl_idname, l.from_socket.identifier,
                    l.to_node.bl_idname, l.to_socket.identifier) for l in tree.links)
    return {"base_color": digest(base.packed_file.data), "orm": digest(orm.packed_file.data),
            "normal": digest(normal.packed_file.data), "links": links}


def owner(obj, vertex):
    sides = set()
    for influence in vertex.groups:
        if influence.weight <= 0:
            continue
        name = obj.vertex_groups[influence.group].name
        if name in ("root", "pelvis"):
            sides.add(2)
        elif name.endswith("_l"):
            sides.add(0)
        elif name.endswith("_r"):
            sides.add(1)
        else:
            raise AssertionError(f"Unexpected actual imported rig group: {name}")
    assert sides
    return next(iter(sides)) if len(sides) == 1 else 2


def check_partition(obj, receipt):
    counts = collections.Counter()
    assert len(obj.data.materials) == 3
    mats = {m.name: m for m in obj.data.materials}
    assert set(mats) == set(NAMES), mats.keys()
    # Independent actual imported skin group oracle for every polygon. This
    # does not trust a left/right object name, face order, or package receipt.
    for poly in obj.data.polygons:
        assert len(poly.vertices) == 3
        sides = [owner(obj, obj.data.vertices[v]) for v in poly.vertices]
        expected = sides[0] if len(set(sides)) == 1 else 2
        actual = obj.data.materials[poly.material_index].name
        assert actual == NAMES[expected], (poly.index, sides, actual)
        counts[actual] += 1
    assert counts == {name: data["triangles"] for name, data in zip(NAMES, receipt["domains"])}
    graphs = {name: material_graph(mats[name]) for name in NAMES}
    for name, data in zip(NAMES, receipt["domains"]):
        assert all(graphs[name][field] == data["embedded_png_sha256"][field]
                   for field in ("base_color", "normal", "orm"))
    return graphs, dict(counts)


def world_corner_digest(obj):
    # Importers may reindex shared vertices at material boundaries. Compare
    # the actual evaluated triangle corner coordinates, UV and winding after
    # canonical cyclic permutation (never reverse orientation).
    bpy.context.view_layer.update()
    depsgraph = bpy.context.evaluated_depsgraph_get()
    evaluated = obj.evaluated_get(depsgraph)
    mesh = evaluated.to_mesh()
    try:
        mesh.calc_loop_triangles()
        uv = mesh.uv_layers.active
        assert uv
        corner = lambda loop: struct.pack("<5f", *(evaluated.matrix_world @ mesh.vertices[mesh.loops[loop].vertex_index].co),
                                           *uv.uv[loop].vector)
        records = []
        for tri in mesh.loop_triangles:
            seq = tuple(corner(loop) for loop in tri.loops)
            records.append(min(seq[i:]+seq[:i] for i in range(3)))
        return digest(b"".join(part for seq in sorted(records) for part in seq)), len(records)
    finally:
        evaluated.to_mesh_clear()


def masks(scene, cam, obj, body):
    vertices, triangles, _ = visual.surface(obj)
    bverts, btris, _ = visual.surface(body)
    evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    mesh = evaluated.to_mesh()
    try:
        mesh.calc_loop_triangles()
        face_mats = [mesh.materials[mesh.polygons[t.polygon_index].material_index].name
                     for t in mesh.loop_triangles]
    finally:
        evaluated.to_mesh_clear()
    cloth = BVHTree.FromPolygons(vertices, triangles, all_triangles=True)
    backing = BVHTree.FromPolygons(bverts, btris, all_triangles=True)
    frame = cam.data.view_frame(scene=scene)
    x0, x1 = min(v.x for v in frame), max(v.x for v in frame)
    y0, y1 = min(v.y for v in frame), max(v.y for v in frame)
    forward = cam.matrix_world.to_quaternion() @ Vector((0, 0, -1))
    w, h = visual.WIDTH, visual.HEIGHT
    labels = [None] * (w*h)
    for row in range(h):
        for col in range(w):
            origin = cam.matrix_world @ Vector((x0+(col+.5)/w*(x1-x0),
                                                  y0+(row+.5)/h*(y1-y0),0))
            _, _, face, dist = cloth.ray_cast(origin, forward)
            _, _, body_face, bd = backing.ray_cast(origin, forward)
            if face is None and body_face is None:
                labels[row*w+col] = "background"
            elif face is not None and (body_face is None or dist < bd):
                labels[row*w+col] = face_mats[face]
    eroded = {name: [] for name in (*NAMES, "background")}
    for row in range(2,h-2):
        for col in range(2,w-2):
            name = labels[row*w+col]
            if name in eroded and all(labels[(row+dy)*w+col+dx]==name for dy in range(-2,3) for dx in range(-2,3)):
                eroded[name].append(row*w+col)
    assert all(len(ids)>100 for ids in eroded.values()), {k:len(v) for k,v in eroded.items()}
    return eroded


def import_scene(package, charted):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert "FINISHED" in bpy.ops.import_scene.gltf(filepath=str(package/"stocking_lod0.glb"))
    sock, = [o for o in bpy.context.scene.objects if o.type=="MESH" and any(s.material for s in o.material_slots)]
    sock.name = "Charted pair production garment"
    receipt = (json.loads((package/"chart_delivery.json").read_text()) if charted else None)
    state = check_partition(sock,receipt) if charted else None
    corners = world_corner_digest(sock)
    body = visual.read_bundled_body()
    scene, cam, _ = visual.setup_scene()
    return scene, cam, sock, body, state, corners


def preview(exr, scene, out):
    image = bpy.data.images.load(str(exr),check_existing=False)
    try:
        scene.view_settings.view_transform = "AgX"
        scene.render.image_settings.file_format = "PNG"
        scene.render.image_settings.color_depth = "8"
        image.save_render(str(out),scene=scene)
    finally:
        bpy.data.images.remove(image)
        scene.view_settings.view_transform = "Raw"
        scene.render.image_settings.file_format = "OPEN_EXR"
        scene.render.image_settings.color_depth = "32"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli",type=Path,required=True)
    parser.add_argument("--baseline-cli",type=Path)
    parser.add_argument("--work",type=Path,required=True)
    parser.add_argument("--save-preview",action="store_true")
    args = parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    assert bpy.app.version == (5,3,0), bpy.app.version
    work = args.work.resolve()
    work.mkdir()
    dirs = prepare(args.cli,args.baseline_cli,work)
    observations = {}
    pixels = {}
    host_vertex_instances = {}
    regions = None
    geometry = None
    for name in ("legacy","base","left","right"):
        scene,cam,sock,body,state,corners = import_scene(dirs[name],name!="legacy")
        if geometry is None:
            geometry = corners
        assert corners == geometry, (name,corners,geometry)
        # glTF importers can duplicate vertex instances from shared source
        # accessors (including at material boundaries). Equality here means
        # exact physical corner geometry, not an editable index weld guarantee.
        host_vertex_instances[name] = len(sock.data.vertices)
        if name!="legacy":
            current = masks(scene,cam,sock,body)
            if regions is None:
                regions = current
            assert current == regions
            observations[name] = state
        if name == "left":
            assert "FINISHED" in bpy.ops.file.pack_all()
            assert "FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(work/"left-packed.blend"))
        output = work/(name+".exr")
        pixels[name] = visual.render(scene,output)
        if args.save_preview:
            preview(output,scene,work/(name+".png"))
    for name, selected in (("left","RS_Chart_Left"),("right","RS_Chart_Right")):
        baseline,counts = observations["base"]
        actual,actual_counts = observations[name]
        assert actual_counts == counts
        for material in NAMES:
            for field in baseline[material]:
                if material == selected and field == "orm":
                    assert baseline[material][field] != actual[material][field]
                else:
                    assert baseline[material][field] == actual[material][field], (name,material,field)
    # Packed source-free reopen; keep generated originals as evidence under a
    # different path while ensuring Blender's actual old source path is absent.
    receipt = json.loads((dirs["left"]/"chart_delivery.json").read_text())
    dirs["left"].rename(work/"left-detached-source")
    assert not dirs["left"].exists()
    assert "FINISHED" in bpy.ops.wm.open_mainfile(filepath=str(work/"left-packed.blend"))
    sock = bpy.context.scene.objects["Charted pair production garment"]
    assert check_partition(sock,receipt) == observations["left"]
    assert world_corner_digest(sock) == geometry
    assert len(sock.data.vertices) == host_vertex_instances["left"]
    reopen = visual.render(bpy.context.scene,work/"left-reopen.exr")
    reopen_delta = max(abs(a-b) for a,b in zip(reopen,pixels["left"]))
    assert reopen_delta == 0.0, reopen_delta
    summary = {}
    for name, selected in (("left","RS_Chart_Left"),("right","RS_Chart_Right")):
        other = "RS_Chart_Right" if name=="left" else "RS_Chart_Left"
        values = {material: visual.statistics([abs(visual.luma(pixels[name],i)-visual.luma(pixels["base"],i))
                    for i in ids]) for material,ids in regions.items()}
        # The texture ownership checks above are exact; indirect lighting may
        # still alter another material's rendered pixels. Require the intended
        # leg interior to exhibit the material intervention predominately.
        assert values[selected]["mean"] > .001, (name,values)
        assert values[selected]["mean"] > 2*values[other]["mean"], (name,values)
        assert values["background"]["max"] == 0., values["background"]
        summary[name] = values
    legacy = {material:visual.statistics([abs(visual.luma(pixels["legacy"],i)-visual.luma(pixels["base"],i))
                for i in ids]) for material,ids in regions.items()}
    report = {"scope":"standard_gltf_alpha_and_roughness_no_manual_nodes", "geometry_sha256":geometry[0],
              "triangles":geometry[1], "material_faces":observations["base"][1],
              "host_index_vertex_instances":host_vertex_instances,
              "editable_vertex_weld_certified":False,
              "ray_mask_pixels":{k:len(v) for k,v in regions.items()},
              "intervention_abs_linear_luma_delta":summary,"legacy_abs_luma_delta":legacy,
              "packed_reopen_max_rgb_delta":reopen_delta}
    (work/"blender_receipt.json").write_text(json.dumps(report,indent=2))
    print("BLENDER53_CHARTED_PAIR_PASS "+json.dumps(report,sort_keys=True),flush=True)


if __name__=="__main__":
    main()
