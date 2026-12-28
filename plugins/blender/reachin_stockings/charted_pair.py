"""Explicit static charted-pair V1 import from an exact retained package.

No glTF importer, source-object rebind, user-material edit or live pose solver.
The optional core verifier compares retained recipe, receipt and GLB bytes to
the actual regenerated same-source neutral package before any Blender mutation.
"""
from __future__ import annotations

import ctypes
import hashlib
import json
import math
import stat
import struct
from array import array
from pathlib import Path

import bpy
from bpy.props import StringProperty

from . import abi, materials

PACKAGE_FILES = {"recipe.rsk.json": 1024 * 1024,
                 "chart_delivery.json": 12 * 1024 * 1024,
                 "stocking_lod0.glb": 96 * 1024 * 1024}
DOMAINS = ("left", "right", "shared_transition")
MATERIAL_NAMES = ("RS_Chart_Left", "RS_Chart_Right", "RS_Chart_SharedTransition")
TEXTURES = {
    "base_color": ("base_color", abi.REACHIN_TEXTURE_BASE_COLOR, 4),
    "normal": ("normal", abi.REACHIN_TEXTURE_NORMAL, 4),
    "orm": ("orm", abi.REACHIN_TEXTURE_ORM, 4),
    "micro_detail_normal": ("micro_normal", abi.REACHIN_TEXTURE_MICRO_DETAIL_NORMAL, 4),
    "optics_v1": ("optics", abi.REACHIN_TEXTURE_OPTICS_V1, 3),
}
META = "reachin_charted_pair_import_v1"
MAT_META = "reachin_charted_pair_domain_v1"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(value):
    return hashlib.sha256(value).hexdigest()


def _read_package(filepath):
    require(filepath and "\0" not in filepath, "Select the retained chart_delivery.json")
    if filepath.startswith("//"):
        require(bool(bpy.data.filepath), "Save the .blend before relative package paths")
        filepath = bpy.path.abspath(filepath)
    path = Path(filepath)
    require(path.name == "chart_delivery.json" and path.is_absolute()
            and not filepath.startswith(("//", "\\\\")), "Expected a local chart_delivery.json file")
    require(not path.parent.is_symlink() and path.parent.is_dir(),
            "Expected a regular retained package directory")
    result = {}
    for name, limit in PACKAGE_FILES.items():
        source = path.parent / name
        require(stat.S_ISREG(source.lstat().st_mode), f"Expected a regular local {name}")
        with source.open("rb") as stream:
            raw = stream.read(limit + 1)
        require(0 < len(raw) <= limit, f"Charted pair {name} exceeds byte bounds")
        result[name] = raw
    return result


def _texture_handle(lib, package):
    """Verified ABI is opt-in; old core without these symbols fails closed."""
    try:
        verify = lib.reachin_verify_charted_pair_v1
        tex = lib.reachin_charted_pair_get_texture_v1
        free = lib.reachin_charted_pair_free_v1
    except AttributeError as exc:
        raise ValueError("Core lacks exact charted-pair V1 verification ABI") from exc
    pointer = ctypes.POINTER(ctypes.c_uint8)
    verify.argtypes = [pointer, ctypes.c_size_t, pointer, ctypes.c_size_t,
                       pointer, ctypes.c_size_t, ctypes.POINTER(ctypes.c_void_p)]
    verify.restype = ctypes.c_int32
    tex.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.POINTER(abi.ReachinImageView)]
    tex.restype = ctypes.c_int32
    free.argtypes = [ctypes.c_void_p]
    free.restype = None
    payload = []
    for name in ("recipe.rsk.json", "chart_delivery.json", "stocking_lod0.glb"):
        raw = package[name]  # bytes kept live throughout the synchronous call
        payload.extend((ctypes.cast(ctypes.c_char_p(raw), pointer), len(raw)))
    handle = ctypes.c_void_p()
    status = verify(*payload, ctypes.byref(handle))
    if status != abi.REACHIN_STATUS_OK or not handle.value:
        if handle.value:
            free(handle)
        raise ValueError(f"Exact charted-pair verification failed: {abi._last_error(lib)}")
    try:
        textures = []
        for domain in range(3):
            chart = {}
            for name, (_, kind, channels) in TEXTURES.items():
                view = abi.ReachinImageView()
                status = tex(handle, domain, kind, ctypes.byref(view))
                require(status == abi.REACHIN_STATUS_OK, f"Verified domain texture unavailable: {name}")
                expected_cs = int(name == "base_color")
                limit = 512 if name == "micro_detail_normal" else 1024
                minimum = 64 if name == "micro_detail_normal" else 256
                require(view.data and minimum <= view.width == view.height <= limit
                        and view.channels == channels and view.color_space == expected_cs
                        and view.byte_len == view.width * view.height * channels,
                        f"Invalid verified domain image view: {name}")
                chart[name] = {
                    "width": view.width, "height": view.height, "channels": channels,
                    "color_space": expected_cs,
                    "bytes": ctypes.string_at(view.data, view.byte_len),
                }
            textures.append(chart)
        return textures
    finally:
        free(handle)


def _glb(raw):
    """Interpret only canonical bytes already verified by the core."""
    magic, version, length, json_len, json_kind = struct.unpack_from("<4s4I", raw)
    require(magic == b"glTF" and version == 2 and length == len(raw)
            and json_kind == 0x4E4F534A and json_len % 4 == 0,
            "Invalid verified GLB header")
    doc = json.loads(raw[20:20 + json_len])
    bin_len, bin_kind = struct.unpack_from("<2I", raw, 20 + json_len)
    require(bin_kind == 0x004E4942 and bin_len % 4 == 0
            and 28 + json_len + bin_len == len(raw), "Invalid verified GLB BIN")
    return doc, memoryview(raw)[28 + json_len:]


def _view(doc, binary, index):
    view = doc["bufferViews"][index]
    start, size = view.get("byteOffset", 0), view["byteLength"]
    require(view["buffer"] == 0 and "byteStride" not in view
            and start % 4 == 0 and 0 <= start <= start + size <= len(binary),
            "Unexpected verified GLB buffer view")
    return binary[start:start + size]


def _accessor(doc, binary, index, kind, component, fmt, count):
    acc = doc["accessors"][index]
    require(acc["componentType"] == component and acc["type"] == kind
            and acc["count"] == count and acc.get("byteOffset", 0) == 0
            and not acc.get("normalized") and "sparse" not in acc,
            "Unexpected verified GLB accessor type or layout")
    raw = _view(doc, binary, acc["bufferView"])
    require(len(raw) == struct.calcsize(fmt) * count, "Verified GLB accessor size mismatch")
    return list(struct.iter_unpack(fmt, raw)), sha(raw)


def _host_payload(package, textures):
    """Read exact render buffers + source-face/material correspondence."""
    recipe = json.loads(package["recipe.rsk.json"])
    receipt = json.loads(package["chart_delivery.json"])
    glb = package["stocking_lod0.glb"]
    doc, binary = _glb(glb)
    require(sha(glb) == receipt["glb_sha256"]
            and sha(package["recipe.rsk.json"]) == receipt["resolved_recipe_sha256"]
            and len(doc["meshes"]) == len(doc["skins"]) == 1
            and len(doc["materials"]) == 3, "Charted pair retained identity mismatch")
    identity = doc["meshes"][0]["extras"]["reachin_charted_pair_v1"]
    require(identity == {k: v for k, v in receipt.items() if k != "glb_sha256"},
            "Embedded chart identity disagrees with retained receipt")
    primitives = doc["meshes"][0]["primitives"]
    require(len(primitives) == len(receipt["domains"]) == 3,
            "Expected exactly three verified material domains")
    count = receipt["render_vertices"]
    face_count = receipt["triangles"]
    require(0 < face_count <= 32768 and 0 < count <= 6 * face_count,
            "Verified chart geometry exceeds source bounds")
    attrs = primitives[0]["attributes"]
    formats = {
        "POSITION": ("VEC3", 5126, "<3f"), "NORMAL": ("VEC3", 5126, "<3f"),
        "TEXCOORD_0": ("VEC2", 5126, "<2f"), "TANGENT": ("VEC4", 5126, "<4f"),
        "JOINTS_0": ("VEC4", 5123, "<4H"), "WEIGHTS_0": ("VEC4", 5126, "<4f"),
    }
    require(set(attrs) == set(formats), "Unexpected verified charted vertex streams")
    arrays, hashes = {}, {}
    for name, fmt in formats.items():
        arrays[name], hashes[name] = _accessor(doc, binary, attrs[name], *fmt, count)
        require(all(all(math.isfinite(x) for x in row) for row in arrays[name]),
                f"Nonfinite chart vertex stream: {name}")
    require(all(0 <= u <= 2 and 0 <= v <= 1 for u, v in arrays["TEXCOORD_0"]),
            "Verified GLB UV out of scope")
    skin = doc["skins"][0]
    names = [doc["nodes"][i]["name"] for i in skin["joints"]]
    require(len(names) == len(set(names)) == 14, "Expected bundled lower-body skin names")
    matrices, ibm_sha = _accessor(doc, binary, skin["inverseBindMatrices"],
                                  "MAT4", 5126, "<16f", len(names))
    require(all(all(math.isfinite(x) for x in row) for row in matrices), "Invalid bind matrices")
    for joints, weights in zip(arrays["JOINTS_0"], arrays["WEIGHTS_0"], strict=True):
        require(all(0 <= j < len(names) for j in joints)
                and all(0 <= w <= 1 for w in weights) and abs(sum(weights) - 1) < 2e-5
                and len(set(j for j, w in zip(joints, weights) if w > 0)) == sum(w > 0 for w in weights),
                "Unexpected verified skin weight stream")
    faces, slots = [None] * face_count, [None] * face_count
    data = []
    used_images = set()
    for i, (domain, primitive, contract, tex) in enumerate(zip(
            DOMAINS, primitives, receipt["domains"], textures, strict=True)):
        require(primitive["attributes"] == attrs and primitive.get("mode", 4) == 4
                and "targets" not in primitive and primitive["material"] == i
                and contract["domain"] == domain and contract["material_index"] == i
                and contract["material_name"] == MATERIAL_NAMES[i],
                "Verified charted domain / primitive identity mismatch")
        flat, index_sha = _accessor(doc, binary, primitive["indices"],
                                    "SCALAR", 5125, "<I", 3 * contract["triangles"])
        indices = [x[0] for x in flat]
        require(index_sha == contract["render_indices_sha256"]
                and min(indices) >= 0 and max(indices) < count
                and len(contract["face_ordinals"]) == contract["triangles"],
                "Verified chart draw indices mismatch")
        for k, f in enumerate(contract["face_ordinals"]):
            require(0 <= f < face_count and faces[f] is None, "Duplicate/missing source face mapping")
            faces[f] = tuple(indices[3*k:3*k+3])
            require(len(set(faces[f])) == 3, "Degenerate chart draw face")
            slots[f] = i
        material = doc["materials"][i]
        meta = material["extras"]["reachin_stockings"]
        require(material["name"] == MATERIAL_NAMES[i]
                and meta["schema_version"] == 1 and meta["role"] == "stocking"
                and meta["stocking_optics"]["mode"] == "v1"
                and meta["stocking_optics"]["stretch"] == "baked_rest_fit"
                and meta["stocking_optics"]["static_alpha"] == "base_color.a"
                and meta["stocking_optics"]["min_abs_ndotv"] == 0.09
                and meta["direction_basis"]["basis"] == "explicit_mikktspace_core_uv"
                and meta["direction_basis"]["file_v_from_core"] == "one_minus_v"
                and meta["normals"]["macro_y"] == "positive"
                and meta["normals"]["micro_y"] in ("positive", "negative"),
                "Unsupported material-local optics / tangent contract")
        raw_hashes = {}
        for name, (key, _, channels) in TEXTURES.items():
            binding = meta["texture_bindings"][key]
            texture = doc["textures"][binding["texture"]]
            image_index = texture["source"]
            require(image_index not in used_images and binding["tex_coord"] == 0,
                    "Aliased or non-primary chart texture")
            used_images.add(image_index)
            png_bytes = _view(doc, binary, doc["images"][image_index]["bufferView"])
            receipt_key = "micro_normal" if name == "micro_detail_normal" else name
            require(sha(png_bytes) == contract["embedded_png_sha256"][receipt_key],
                    "Verified per-domain PNG digest mismatch")
            raw_hashes[name] = sha(tex[name]["bytes"])
        require(raw_hashes["optics_v1"] == contract["optics_rgb8_sha256"],
                "Verified raw OpticsV1 digest mismatch")
        macro = recipe["export"]["macro_resolution"]
        micro = recipe["export"]["micro_resolution"]
        for name, t in tex.items():
            require(t["width"] == (micro if name == "micro_detail_normal" else macro),
                    "Verified domain texture resolution mismatch")
        scale = meta["normals"]["micro_uv_scale"]
        require(len(scale) == 2 and all(math.isfinite(x) and x > 0 for x in scale),
                "Invalid charted micro UV scale")
        data.append({
            "domain": domain, "material": meta["openpbr_surface"], "textures": tex,
            "texture_raw_sha256": raw_hashes, "micro_scale": (*scale, 1.),
            "micro_dx": meta["normals"]["micro_y"] == "negative", "draw_index_sha256": index_sha,
        })
    require(len(used_images) == 15 and all(f is not None for f in faces)
            and sha(b"".join(struct.pack("<3I", *f) for f in faces)) == receipt["render_index_sha256"],
            "Verified complete ordered draw stream mismatch")
    return recipe, receipt, arrays, hashes, faces, slots, names, matrices, ibm_sha, data


def _rot(v):
    return (v[0], -v[2], v[1])


def _attribute(mesh, name, kind, prop, values):
    attr = mesh.attributes.new(name=name, type=kind, domain="POINT")
    attr.data.foreach_set(prop, values)


def _make_mesh(mesh, obj, arrays, faces, slots, names):
    mesh.from_pydata([_rot(p) for p in arrays["POSITION"]], [], faces)
    require(len(mesh.vertices) == len(arrays["POSITION"]) and len(mesh.polygons) == len(faces)
            and all(tuple(p.vertices) == f for p, f in zip(mesh.polygons, faces, strict=True)),
            "Blender changed verified source face/corner topology")
    mesh.polygons.foreach_set("use_smooth", [True] * len(faces))
    mesh.normals_split_custom_set_from_vertices([_rot(n) for n in arrays["NORMAL"]])
    uv = mesh.uv_layers.new(name="UVMap")
    file_uv = arrays["TEXCOORD_0"]
    uv.uv.foreach_set("vector", [x for loop in mesh.loops
                                for x in (file_uv[loop.vertex_index][0], 1.0 - file_uv[loop.vertex_index][1])])
    # Explicit raw file convention streams survive Blender's normalized custom
    # normals and the file V -> host V conversion. Skin groups retain every
    # positive weight; raw lane IDs/weights also preserve zeros/order.
    for name, kind, prop, values in (
        ("reachin_chart_file_normal", "FLOAT_VECTOR", "vector", [x for row in arrays["NORMAL"] for x in row]),
        ("reachin_chart_file_uv", "FLOAT2", "vector", [x for row in file_uv for x in row]),
        ("reachin_chart_file_tangent", "FLOAT_VECTOR", "vector", [x for row in arrays["TANGENT"] for x in row[:3]]),
        ("reachin_chart_file_tangent_sign", "FLOAT", "value", [row[3] for row in arrays["TANGENT"]]),
    ):
        _attribute(mesh, name, kind, prop, values)
    for lane in range(4):
        _attribute(mesh, f"reachin_chart_joint_{lane}", "INT", "value",
                   [row[lane] for row in arrays["JOINTS_0"]])
        _attribute(mesh, f"reachin_chart_weight_{lane}", "FLOAT", "value",
                   [row[lane] for row in arrays["WEIGHTS_0"]])
    groups = [obj.vertex_groups.new(name=name) for name in names]
    for i, (joints, weights) in enumerate(zip(arrays["JOINTS_0"], arrays["WEIGHTS_0"], strict=True)):
        for joint, weight in zip(joints, weights, strict=True):
            if weight > 0:
                groups[joint].add([i], weight, "REPLACE")
    mesh.update()
    require(all(tuple(v.co) == _rot(p) for v, p in zip(mesh.vertices, arrays["POSITION"], strict=True)),
            "Blender changed retained position stream")
    for i, v in enumerate(mesh.vertices):
        expected = {j: w for j, w in zip(arrays["JOINTS_0"][i], arrays["WEIGHTS_0"][i], strict=True) if w > 0}
        require({g.group: g.weight for g in v.groups} == expected, "Blender changed retained skin weights")


def _new_domain_material(obj, chart, macro, staged):
    mat = bpy.data.materials.new(f"{obj.name} · {chart['domain']}")
    resources = []
    staged.append((mat, resources))
    mat[materials._MANAGED] = True
    _, caps = materials._build_material_nodes(
        mat, resources, chart["material"],
        {"result_flags": abi.REACHIN_RESULT_HAS_OPTICS_V1,
         "texture_resolution": macro, "optics_v1_width": macro, "optics_v1_height": macro},
        chart["textures"], True, False, chart["micro_scale"], micro_normal_is_dx=chart["micro_dx"],
    )
    require(caps["optics_mode"] == "optics_v1"
            and caps["optics_v1_input"] == "verified_abi_v1"
            and caps["normal_mode"] == "layered_macro_micro"
            and caps["tangent_mode"] == "uv_tangent_anisotropic"
            and caps["displacement_mode"] == "none"
            and len([r for r in resources if isinstance(r, bpy.types.Image)]) == 5
            and all(r.packed_file is not None for r in resources if isinstance(r, bpy.types.Image)),
            "Verified domain native material failed to provide packed optical graph")
    principled = [n for n in mat.node_tree.nodes if n.bl_idname == "ShaderNodeBsdfPrincipled"]
    require(len(principled) == 1, "Expected one managed chart Principled surface")
    bsdf = principled[0]
    alpha = bsdf.inputs["Alpha"].links
    require(len(alpha) == 1 and alpha[0].from_node.bl_idname == "ShaderNodeGroup"
            and alpha[0].from_socket.name == "Opacity" and not alpha[0].is_muted
            and not bsdf.inputs["Transmission Weight"].is_linked
            and bsdf.inputs["Transmission Weight"].default_value == 0.0,
            "Managed chart OpticsV1 must replace alpha exactly once")
    group = alpha[0].from_node
    baked = group.inputs["Baked Alpha"].links
    require(len(baked) == 1 and baked[0].from_node.bl_idname == "ShaderNodeTexImage"
            and baked[0].from_socket.name == "Alpha" and not baked[0].is_muted,
            "Managed chart baked-alpha fallback link mismatch")
    mat[MAT_META] = json.dumps({
        "schema": "reachin-charted-pair-managed-material.v1",
        "domain": chart["domain"], "source_draw_indices_sha256": chart["draw_index_sha256"],
        "raw_texture_sha256": chart["texture_raw_sha256"],
        "alpha_model": "OpticsV1_replaces_baked_alpha_no_additional_transmission",
    }, sort_keys=True)
    return mat


def generate(context, lib, filepath):
    """Create a new independent neutral static object; never update existing."""
    require(bpy.app.version[:2] == (5, 3) and context.mode == "OBJECT"
            and context.scene.library is None and context.collection.library is None
            and context.scene.unit_settings.scale_length == 1
            and context.scene.render.engine == "CYCLES",
            "Use Blender 5.3 Cycles in a local meter-scale Object-mode scene")
    package = _read_package(filepath)
    textures = _texture_handle(lib, package)
    recipe, receipt, arrays, hashes, faces, slots, names, matrices, ibm_sha, charts = _host_payload(package, textures)
    mesh = obj = None
    staged = []
    old_active = context.view_layer.objects.active
    try:
        mesh = bpy.data.meshes.new("Reachin Charted Neutral")
        obj = bpy.data.objects.new("Reachin Charted Neutral", mesh)
        _make_mesh(mesh, obj, arrays, faces, slots, names)
        for chart in charts:
            mesh.materials.append(_new_domain_material(obj, chart, recipe["export"]["macro_resolution"], staged))
        mesh.polygons.foreach_set("material_index", slots)
        mesh.update()
        require([p.material_index for p in mesh.polygons] == slots
                and len(set(mesh.materials)) == 3 and all(m.get(MAT_META) for m in mesh.materials),
                "Blender changed verified per-face material assignment")
        # No generic native generation/attachment associations: this object is
        # intentionally not a source mesh or a live native rig result.
        obj[META] = json.dumps({
            "schema": "reachin-charted-pair-managed-static.v1",
            "source": receipt, "source_recipe": recipe,
            "source_retained_receipt_sha256": sha(package["chart_delivery.json"]),
            "source_file_stream_sha256": hashes, "source_inverse_bind_matrices_sha256": ibm_sha,
            "source_joint_names": names, "source_inverse_bind_matrices_column_major": matrices,
            "source_space": "RH Y-up metres; Blender RH Z-up (x,-z,y); UVMap=(u,1-file_v)",
            "all_faces_preserved": True, "skin_weights_retained": True,
            "geometry_scope": "static neutral render vertices; no welded edit or armature/posed binding",
            "optical_scope": "material-local legacy periodic metric; no unique intra-domain inverse",
        }, sort_keys=True)
        context.collection.objects.link(obj)
        obj.select_set(True)
        context.view_layer.objects.active = obj
        return obj
    except Exception:
        if obj is not None:
            bpy.data.objects.remove(obj, do_unlink=True)
        if mesh is not None and not mesh.users:
            bpy.data.meshes.remove(mesh)
        for mat, resources in staged:
            materials.discard_unused_material(mat, resources)
        context.view_layer.objects.active = old_active
        raise


class REACHIN_OT_import_charted_pair(bpy.types.Operator):
    bl_idname = "reachin.import_charted_pair"
    bl_label = "Import Verified Charted Pair (Static Optics)"
    bl_description = "Validate retained neutral export and create three independent packed Optics V1 materials"
    bl_options = {"REGISTER", "UNDO"}

    filepath: StringProperty(subtype="FILE_PATH")
    filter_glob: StringProperty(default="chart_delivery.json", options={"HIDDEN"})

    @classmethod
    def poll(cls, context):
        return context.mode == "OBJECT" and context.scene.render.engine == "CYCLES"

    def invoke(self, context, _event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}

    def execute(self, context):
        from .operators import _configured_lib_path
        try:
            lib, _, _ = abi.load_library(_configured_lib_path(context))
            obj = generate(context, lib, self.filepath)
        except Exception as exc:
            self.report({"ERROR"}, f"Verified charted-pair import failed: {exc}")
            return {"CANCELLED"}
        self.report({"INFO"}, f"Created {obj.name}: neutral static, three independent packed optical materials")
        return {"FINISHED"}


class REACHIN_PT_charted_pair(bpy.types.Panel):
    bl_label = "Verified Charted Pair"
    bl_idname = "REACHIN_PT_charted_pair"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Reachin"

    def draw(self, context):
        self.layout.label(text="Neutral static · Cycles · 3 materials")
        self.layout.operator("reachin.import_charted_pair")


CLASSES = (REACHIN_OT_import_charted_pair, REACHIN_PT_charted_pair)
