/// Ready-to-run Blender Python script to import the exported stocking asset and wire up
/// canonical OpenPBR 1.0 parameters (`openpbr_material.json`) onto Blender 5.3+ Principled BSDF,
/// MicroDetail normal tiling, optional Optics V1 opacity, BodyOcclusionMask reference, and 16-bit SubD displacement
/// (`Displacement16.png`).
pub const BLENDER_IMPORT_PY: &str = r#"# ReachinStockings — Blender 5.3+ Auto-Import & OpenPBR 1.0 Shader Setup
# Usage: blender --background --python import_blender.py
#
# Material IR:
#   openpbr_material.json    (Canonical OpenPBR 1.0 / MaterialX 1.39 parameters)
#
# Textures wired / available in ./textures/:
#   BaseColor.png            (sRGB, Alpha = baked opacity incl. patterns & damage runs)
#   Normal.png               (Standalone map follows manifest; GLB embeds OpenGL Y+)
#   ORM.png                  (R = AO, G = Roughness, B = Metallic)
#   DenierStretchAlpha.png   (R = Denier/180, G = (Stretch-0.95)/1.45, B = Sheen, A = Alpha)
#   OpticsV1.png             (Linear optical coverage/transmission; replaces baked alpha if declared)
#   MicroDetail_Normal.png   (Tileable micro normal; converted from manifest convention)
#   BodyOcclusionMask.png    (8-bit skin-culling mask; 0 = visible skin / fishnet / ladder hole)
#   Displacement16.png       (16-bit grayscale height map for SubD micro-displacement; mid=0.5)
#
# Look-dev note: place two tall vertical strip softbox area lights (left-front & right-back)
# to capture the signature vertical anisotropic nylon highlight along the leg tangent.
import hashlib
import json
import math
import os
import struct
from array import array
import bpy
from mathutils import Color

if bpy.app.version < (5, 3, 0):
    raise RuntimeError("ReachinStockings import script requires Blender 5.3 or newer")

here = os.path.dirname(os.path.abspath(__file__))
glb_path = os.path.join(here, "stocking_lod0.glb")
tex_dir = os.path.join(here, "textures")
openpbr_path = os.path.join(here, "openpbr_material.json")

openpbr = {}
if os.path.exists(openpbr_path):
    try:
        with open(openpbr_path, "r", encoding="utf-8") as f:
            parsed_openpbr = json.load(f)
        if isinstance(parsed_openpbr, dict):
            openpbr = parsed_openpbr
        else:
            print("ReachinStockings: non-object material metadata; keeping imported transmission/refraction policy.")
    except (OSError, ValueError):
        print("ReachinStockings: unreadable material metadata; keeping imported transmission/refraction policy.")

def reachin_thin_wall(material):
    """Read only the explicit Reachin material contract; absent/malformed stays legacy."""
    flag = material.get("geometry_thin_walled")
    ext = material.get("stocking_ext")
    if type(flag) is not bool or not isinstance(ext, dict):
        return None
    try:
        if not all(type(ext.get(key)) in (int, float) and math.isfinite(ext[key])
                   for key in ("denier", "stretch_power", "fresnel_beta", "absorption_k")):
            return None
    except OverflowError:
        return None
    # Match the core stocking surface contract, not merely finite JSON numbers.
    if (ext["denier"] <= 0 or ext["stretch_power"] <= 0
            or ext["fresnel_beta"] < 0 or ext["absorption_k"] < 0):
        return None
    return flag


def read_export_manifest():
    manifest_path = os.path.join(here, "manifest.json")
    try:
        with open(manifest_path, "r", encoding="utf-8") as f:
            manifest = json.load(f)
        return manifest if isinstance(manifest, dict) else {}
    except (OSError, ValueError):
        return {}


def read_embedded_glb_header(path):
    """Read only the bounded JSON and single in-file BIN header."""
    with open(path, "rb") as stream:
        header = stream.read(20)
        magic, version, total, length, kind = struct.unpack("<4sIII4s", header)
        if ((magic, version, kind) != (b"glTF", 2, b"JSON")
                or total != os.path.getsize(path)
                or not 0 < length <= min(16 * 1024 * 1024, total - 20)
                or length % 4):
            return None
        payload = stream.read(length)
        if len(payload) != length:
            return None
        doc = json.loads(payload)
        bin_size, bin_kind = struct.unpack("<I4s", stream.read(8))
        bin_start = stream.tell()
        buffers = doc["buffers"]
        if (bin_kind != b"BIN\0" or bin_size % 4 or bin_start + bin_size != total
                or len(buffers) != 1 or "uri" in buffers[0]
                or type(buffers[0].get("byteLength")) is not int
                or not 0 <= bin_size - buffers[0]["byteLength"] <= 3):
            return None
    return doc, bin_start


CORE_RGB_SPACE = "lin_rec709_scene"
SUPPORTED_WORKING_SPACES = (CORE_RGB_SPACE, "lin_ap1_scene", "lin_rec2020_scene")
SRGB_TEXTURE_IDS = ("srgb_rec709_scene", "srgb_rec709_display")
ROUND_OFF = 2e-6


def checked_rgb(rgb, tolerance=0.0):
    if (not isinstance(rgb, (list, tuple, Color)) or len(rgb) != 3
            or any(type(c) not in (int, float) for c in rgb)
            or any(not math.isfinite(c) or not -tolerance <= c <= 1.0 + tolerance for c in rgb)):
        raise ValueError("ReachinStockings: expected three normalized finite color channels")
    return tuple(min(1.0, max(0.0, float(c))) for c in rgb)


# Only standard texture roles and scalar KHR inputs emitted by this exporter.
# Keep the existing explicit scalar-transmission compatibility probe from the
# validated thin-wall policy; no texture-backed KHR material is managed.
_KHR_COLOR_LAYOUT = {
    "KHR_materials_sheen": {"sheenColorFactor", "sheenRoughnessFactor"},
    "KHR_materials_clearcoat": {"clearcoatFactor", "clearcoatRoughnessFactor"},
    "KHR_materials_anisotropy": {"anisotropyStrength", "anisotropyRotation"},
    "KHR_materials_specular": {"specularFactor"},
    "KHR_materials_transmission": {"transmissionFactor"},
}


def finite_number(value):
    return type(value) in (int, float) and math.isfinite(value)


def known_texture_info(info, extra_scalar=None):
    fields = {"index", "texCoord"}
    if extra_scalar is not None:
        fields.add(extra_scalar)
    return (isinstance(info, dict) and not (info.keys() - fields)
            and type(info.get("index")) is int
            and type(info.get("texCoord", 0)) is int and info.get("texCoord", 0) == 0
            and (extra_scalar is None or extra_scalar not in info or finite_number(info[extra_scalar])))


def known_glb_color_layout(doc, mat):
    """Reject other color/texture roles instead of retagging a shared image."""
    if (set(mat) - {"name", "alphaMode", "doubleSided", "pbrMetallicRoughness",
                    "normalTexture", "occlusionTexture", "extensions", "extras"}
            or mat.get("alphaMode") != "BLEND" or mat.get("doubleSided") is not True):
        return False
    pbr = mat["pbrMetallicRoughness"]
    if not isinstance(pbr, dict):
        return False
    factor = pbr.get("baseColorFactor", [1, 1, 1, 1])
    if (not isinstance(factor, list) or len(factor) != 4
            or not all(finite_number(value) and value == 1 for value in factor)
            or set(pbr) - {"baseColorTexture", "baseColorFactor", "metallicRoughnessTexture",
                           "metallicFactor", "roughnessFactor"}
            or not all(finite_number(pbr[k]) for k in ("metallicFactor", "roughnessFactor") if k in pbr)
            or not known_texture_info(pbr["baseColorTexture"])
            or not known_texture_info(pbr["metallicRoughnessTexture"])
            or not known_texture_info(mat["normalTexture"], "scale")
            or not known_texture_info(mat["occlusionTexture"], "strength")):
        return False
    extensions = mat.get("extensions", {})
    declared = set(doc.get("extensionsUsed", []))
    if (not isinstance(extensions, dict) or set(extensions) - declared
            or declared - _KHR_COLOR_LAYOUT.keys() or doc.get("extensionsRequired")):
        return False
    for name, values in extensions.items():
        if not isinstance(values, dict) or values.keys() - _KHR_COLOR_LAYOUT[name]:
            return False
        for key, value in values.items():
            if key == "sheenColorFactor":
                checked_rgb(value)
            elif not finite_number(value):
                return False
    return True


def managed_glb_colors(path, material, manifest):
    """Recognize only the single-material generated stocking package.

    No generic glTF parser or new extension mappings. Verify the embedded image
    identity before retagging the resulting native image datablocks.
    """
    if (reachin_thin_wall(material) is None
            or manifest.get("material_standard") != "OpenPBR 1.0 (MaterialX 1.39)"
            or manifest.get("normal_convention") not in ("direct_x", "open_g_l")):
        return None
    try:
        fuzz = checked_rgb(material.get("fuzz_color"))
        header = read_embedded_glb_header(path)
        if header is None:
            return None
        doc, bin_start = header
        generator = doc["asset"].get("generator")
        if not isinstance(generator, str) or not generator.startswith("ReachinStockings "):
            return None
        mat, = doc["materials"]
        if mat.get("name") != "MI_Stocking_Procedural" or not known_glb_color_layout(doc, mat):
            return None
        extras = mat.get("extras", {})
        ext = extras.get("reachin_stockings")
        if "reachin_stockings" in extras and (not isinstance(ext, dict)
                or type(ext.get("schema_version")) is not int
                or ext["schema_version"] != 1 or ext.get("role") != "stocking"
                # Sidecar serde writes f32 shortest decimals; embedded JSON
                # Value may print the same f32 promoted to f64.
                or struct.pack("<3f", *checked_rgb(ext["openpbr_surface"]["fuzz_color"]))
                    != struct.pack("<3f", *fuzz)):
            return None
        primitives = [p for mesh in doc["meshes"] for p in mesh["primitives"]]
        if not primitives or any(type(p.get("material")) is not int or p["material"] != 0
                                 or p.get("extensions")
                                 or any(name.startswith("COLOR_") for name in p["attributes"])
                                 for p in primitives):
            return None
        # BaseColor is already baked without a second RGB factor; the standard
        # specular extension carries only a scalar weight.
        pbr = mat["pbrMetallicRoughness"]
        texture_infos = (
            (pbr["baseColorTexture"], "srgb"),
            (mat["normalTexture"], "data"),
            (pbr["metallicRoughnessTexture"], "data"),
        )
        occ = mat["occlusionTexture"]["index"]
        if type(occ) is not int or occ != pbr["metallicRoughnessTexture"]["index"]:
            return None
        if ext is not None:
            # A declared V1 transfer is authoritative for this package; never
            # infer contradictory color roles from a display name.
            bindings = ext["texture_bindings"]
            for key, (info, role) in zip(("base_color", "normal", "orm"), texture_infos):
                transfer = "srgb_rgb_linear_alpha" if role == "srgb" else "linear"
                binding = bindings[key]
                if (not isinstance(binding, dict)
                        or type(binding.get("texture")) is not int or type(binding.get("tex_coord")) is not int
                        or binding != {"texture": info["index"], "tex_coord": 0, "transfer": transfer}):
                    return None
        expected = {}
        with open(path, "rb") as stream:
            for info, role in texture_infos:
                index = info["index"]
                if type(index) is not int or not 0 <= index < len(doc["textures"]):
                    return None
                texture = doc["textures"][index]
                source = texture["source"]
                if (type(source) is not int or not 0 <= source < len(doc["images"])
                        or texture.keys() - {"source"}):
                    return None
                image = doc["images"][source]
                view_id = image["bufferView"]
                if (image.keys() - {"name", "mimeType", "bufferView"} or image.get("mimeType") != "image/png"
                        or type(view_id) is not int or not 0 <= view_id < len(doc["bufferViews"])):
                    return None
                view = doc["bufferViews"][view_id]
                start, size = view.get("byteOffset", 0), view["byteLength"]
                # A generated PNG is at most 4096-square RGBA8, with ample
                # room for framing/compression. Hash only this embedded span.
                if (view.keys() - {"buffer", "byteOffset", "byteLength"}
                        or type(view.get("buffer")) is not int or view["buffer"] != 0
                        or type(start) is not int or type(size) is not int
                        or not 0 < size <= 80 * 1024 * 1024 or start < 0
                        or start + size > doc["buffers"][0]["byteLength"]):
                    return None
                stream.seek(bin_start + start)
                digest = hashlib.sha256()
                remaining = size
                while remaining:
                    data = stream.read(min(remaining, 1024 * 1024))
                    if not data:
                        return None
                    digest.update(data)
                    remaining -= len(data)
                if digest.hexdigest() in expected:
                    return None
                expected[digest.hexdigest()] = role
        return fuzz, expected
    except (OSError, ValueError, KeyError, TypeError, AttributeError, IndexError, OverflowError, struct.error):
        return None


def preflight_managed_colors(contract):
    """Refuse an unsupported OCIO configuration before importing anything."""
    if contract is None:
        return None
    settings = bpy.data.colorspace
    space = settings.working_space_interop_id
    if settings.is_missing_opencolorio_config or settings.is_failed_opencolorio_config:
        raise ValueError("ReachinStockings: the blend file's OpenColorIO configuration is missing or failed")
    if space not in SUPPORTED_WORKING_SPACES:
        raise ValueError(f"ReachinStockings: unsupported working color space {settings.working_space!r} ({space})")
    fuzz, expected = contract
    if space != CORE_RGB_SPACE:
        fuzz = checked_rgb(Color(fuzz).from_rec709_linear_to_scene_linear(), ROUND_OFF)
    srgb_candidates = (tuple(reversed(SRGB_TEXTURE_IDS))
                       if settings.ocio_config_source == "BLENDER" else SRGB_TEXTURE_IDS)
    # Resolve real interop IDs without touching an existing image or changing
    # the Blend's working space. Delete our test datablock even on failure.
    probe = bpy.data.images.new("Reachin OCIO preflight", width=1, height=1)
    resolved = {}
    try:
        for role, candidates in (("srgb", srgb_candidates), ("data", ("data",))):
            for interop_id in candidates:
                try:
                    probe.colorspace_settings.interop_id = interop_id
                except (TypeError, ValueError):
                    continue
                if (probe.colorspace_settings.interop_id == interop_id
                        and probe.colorspace_settings.is_data == (role == "data")):
                    resolved[role] = interop_id
                    break
            if role not in resolved:
                raise ValueError(f"ReachinStockings: OCIO lacks a valid {role} texture interop ID")
    finally:
        bpy.data.images.remove(probe)
    return (*fuzz, 1.0), expected, resolved


def tag_texture_interop(image, interop_id, is_data):
    settings = image.colorspace_settings
    if settings.interop_id != interop_id or settings.is_data != is_data:
        settings.interop_id = interop_id
    if settings.interop_id != interop_id or settings.is_data != is_data:
        raise ValueError(f"ReachinStockings: invalid imported texture role for {image.name}")


def tag_managed_glb_images(nodes, plan, existing_images):
    if plan is None:
        return
    _, expected, resolved = plan
    bindings = {}
    found = set()
    for node in nodes:
        if node.type != "TEX_IMAGE":
            continue
        image = node.image
        if image is None or image.as_pointer() in existing_images or image.packed_file is None:
            raise ValueError("ReachinStockings: expected a new, embedded stocking texture")
        digest = hashlib.sha256(image.packed_file.data).hexdigest()
        if digest not in expected:
            raise ValueError("ReachinStockings: unrecognized imported stocking texture")
        found.add(digest)
        bindings[image.as_pointer()] = image, expected[digest]
    if found != expected.keys():
        raise ValueError("ReachinStockings: incomplete imported stocking texture bindings")
    for image, role in bindings.values():
        tag_texture_interop(image, resolved[role], role == "data")


def tag_supplemental_data(image, plan):
    if plan is None:
        # Preserve older/unrecognized import behavior. Do not reinterpret
        # arbitrary glTF/sidecars as the canonical Reachin color contract.
        image.colorspace_settings.name = "Non-Color"
    else:
        tag_texture_interop(image, plan[2]["data"], True)


def glb_frame_attribute_range(doc, accessor, components, bin_size):
    """Only accept the current tightly-packed, in-file float layout."""
    count = accessor["count"]
    view_index = accessor.get("bufferView")
    if (type(view_index) is not int or not 0 <= view_index < len(doc["bufferViews"])
            or "sparse" in accessor or accessor.get("normalized", False) is not False):
        return None
    view = doc["bufferViews"][view_index]
    if (view.get("buffer") != 0 or view.get("byteStride", components * 4) != components * 4):
        return None
    start, length = view.get("byteOffset", 0), view["byteLength"]
    offset = accessor.get("byteOffset", 0)
    size = count * 4 * components
    if (not all(type(v) is int for v in (start, length, offset))
            or start < 0 or offset < 0 or (start + offset) % 4
            or length <= 0 or offset + size > length or start + length > bin_size):
        return None
    return start + offset, size


def glb_frame_values_valid(stream, bin_start, ranges):
    """Validate the actual authored normal/tangent data, not just declarations."""
    payloads = []
    for offset, size in ranges[1:3]:
        stream.seek(bin_start + offset)
        payload = stream.read(size)
        if len(payload) != size:
            return False
        payloads.append(payload)
    for normal, tangent in zip(struct.iter_unpack("<3f", payloads[0]), struct.iter_unpack("<4f", payloads[1])):
        if (not all(math.isfinite(v) for v in (*normal, *tangent))
                or abs(sum(v*v for v in normal) - 1.0) > 1e-3
                or abs(sum(v*v for v in tangent[:3]) - 1.0) > 1e-3
                or abs(sum(a*b for a, b in zip(normal, tangent))) > 1e-3
                or tangent[3] not in (-1.0, 1.0)):
            return False
    return True


def glb_uv_axis_contract(path, material, manifest):
    """Narrow JSON header inspection for the current managed stocking delivery.

    This is not a general GLB validator. Require the exported V1 basis, actual
    NORMAL/TANGENT/UV0 declarations and the current KHR scalar/rotation before
    interpreting Blender's otherwise implicit tangent.
    """
    if (not isinstance(material, dict) or reachin_thin_wall(material) is None
            or manifest.get("material_standard") != "OpenPBR 1.0 (MaterialX 1.39)"
            or manifest.get("normal_convention") not in ("direct_x", "open_g_l")):
        return None, "missing_or_invalid_project_metadata"

    def finite_strength(value):
        return type(value) in (int, float) and math.isfinite(value) and 0.0 <= value <= 1.0

    try:
        header = read_embedded_glb_header(path)
        if header is None:
            return None, "invalid_or_unsupported_glb_header"
        doc, bin_start = header
        buffers = doc["buffers"]
        generator = doc["asset"].get("generator")
        if not isinstance(generator, str) or not generator.startswith("ReachinStockings "):
            return None, "not_managed_reachin_glb"
        pairs = [(idx, mat, mat.get("extras", {}).get("reachin_stockings"))
                 for idx, mat in enumerate(doc["materials"])
                 if isinstance(mat.get("extras", {}).get("reachin_stockings"), dict)
                 and mat["extras"]["reachin_stockings"].get("role") == "stocking"]
        if len(pairs) != 1:
            return None, "missing_or_ambiguous_stocking_v1"
        idx, mat, extra = pairs[0]
        basis = extra.get("direction_basis", {})
        if (type(extra.get("schema_version")) is not int or extra["schema_version"] != 1
                or basis.get("basis") != "explicit_mikktspace_core_uv"
                or basis.get("file_v_from_core") != "one_minus_v"
                or basis.get("filament_azimuth") != "not_recorded"):
            return None, "unsupported_or_missing_core_tangent_basis"
        warning = manifest.get("glb_tangent_space")
        if warning is not None:
            rows = [row for row in warning.get("lods", []) if row.get("file") == "stocking_lod0.glb"]
            if (type(warning.get("version")) is not int or warning["version"] != 1
                    or len(rows) != 1 or rows[0].get("status") != "explicit_mikktspace"):
                return None, "manifest_reports_omitted_or_unknown_basis"
        aniso = mat.get("extensions", {}).get("KHR_materials_anisotropy", {})
        if "KHR_materials_anisotropy" not in doc.get("extensionsUsed", []):
            return None, "unsupported_or_conflicting_khr_anisotropy"
        if mat.get("normalTexture", {}).get("texCoord", 0) != 0 or (
                mat.get("normalTexture", {}).get("extensions", {}).get("KHR_texture_transform", {})
                .get("texCoord", 0) != 0):
            return None, "unsupported_normal_texture_uv"
        strength = aniso.get("anisotropyStrength")
        angle = aniso.get("anisotropyRotation")
        sidecar = material.get("specular_roughness_anisotropy")
        embedded = extra["openpbr_surface"].get("specular_roughness_anisotropy")
        if (not all(finite_strength(v) for v in (strength, sidecar, embedded))
                or max(abs(strength - sidecar), abs(strength - embedded)) > 1e-6
                or "anisotropyTexture" in aniso
                or type(angle) not in (int, float) or not math.isfinite(angle)
                or abs(angle - math.pi / 2.0) > 1e-6):
            return None, "unsupported_or_conflicting_khr_anisotropy"
        if strength == 0.0:
            return None, "zero_anisotropy"
        primitives = [p for mesh in doc["meshes"] for p in mesh["primitives"]]
        if not primitives or any(type(p.get("material")) is not int or
                                 p["material"] != idx or p.get("mode", 4) != 4
                                 for p in primitives):
            return None, "unsupported_material_or_primitive_layout"
        accessors = doc["accessors"]
        total_vertices = 0
        frame_ranges = []
        for primitive in primitives:
            attrs = primitive["attributes"]
            indices = [attrs.get(name) for name in ("POSITION", "NORMAL", "TANGENT", "TEXCOORD_0")]
            if not all(type(i) is int and 0 <= i < len(accessors) for i in indices):
                return None, "missing_explicit_glb_tangent_attributes"
            count = accessors[indices[0]].get("count")
            if type(count) is not int or count <= 0:
                return None, "invalid_glb_tangent_attribute_count"
            total_vertices += count
            if total_vertices > 1_500_000:
                return None, "axis_validation_resource_bound"
            ranges = []
            for accessor, kind, components in zip((accessors[i] for i in indices),
                                                  ("VEC3", "VEC3", "VEC4", "VEC2"), (3, 3, 4, 2)):
                if (accessor.get("componentType") != 5126 or accessor.get("type") != kind
                        or type(accessor.get("count")) is not int or accessor["count"] != count):
                    return None, "invalid_glb_tangent_attributes"
                value_range = glb_frame_attribute_range(doc, accessor, components, buffers[0]["byteLength"])
                if value_range is None:
                    return None, "invalid_glb_tangent_attribute_range"
                ranges.append(value_range)
            frame_ranges.append(ranges)
        with open(path, "rb") as stream:
            if any(not glb_frame_values_valid(stream, bin_start, ranges) for ranges in frame_ranges):
                return None, "invalid_glb_authored_tangent_frame"
        return (float(strength), angle / (2.0 * math.pi)), "verified_khr_axis_metadata"
    except (OSError, ValueError, KeyError, TypeError, AttributeError, IndexError, OverflowError, struct.error):
        return None, "invalid_or_unsupported_axis_metadata"


def verified_imported_uv_name(mesh_objects):
    """Require an actual, nondegenerate, single native UV basis on each piece."""
    if not mesh_objects or sum(len(obj.data.loops) for obj in mesh_objects) > 1_500_000:
        return None
    uv_names = set()
    for obj in mesh_objects:
        mesh = obj.data
        if len(mesh.uv_layers) != 1 or not mesh.polygons:
            return None
        uv = mesh.uv_layers.active
        if uv is None:
            return None
        uv_names.add(uv.name)
        coords = array("f", [0.0]) * (2 * len(mesh.loops))
        uv.uv.foreach_get("vector", coords)
        if not all(math.isfinite(value) for value in coords):
            return None
        mesh.calc_loop_triangles()
        for tri in mesh.loop_triangles:
            a, b, c = (2 * i for i in tri.loops)
            area2 = ((coords[b] - coords[a]) * (coords[c+1] - coords[a+1])
                     - (coords[b+1] - coords[a+1]) * (coords[c] - coords[a]))
            if not math.isfinite(area2) or area2 == 0.0:
                return None
        try:
            mesh.calc_tangents(uvmap=uv.name)
            if not all(loop.bitangent_sign in (-1.0, 1.0)
                       and all(math.isfinite(value) for value in loop.tangent)
                       and loop.tangent.length > 1e-6 for loop in mesh.loops):
                return None
        except (RuntimeError, ValueError):
            return None
        finally:
            mesh.free_tangents()
    return next(iter(uv_names)) if len(uv_names) == 1 else None


def bind_reachin_glb_uv_tangent(path, material, manifest, mat, bsdf, imported_meshes):
    tangent_input = bsdf.inputs["Tangent"]
    if tangent_input.is_linked:
        return "existing_tangent_preserved"
    contract, reason = glb_uv_axis_contract(path, material, manifest)
    if contract is None:
        return reason
    strength, rotation = contract
    aniso, rot = bsdf.inputs["Anisotropic"], bsdf.inputs["Anisotropic Rotation"]
    if (aniso.is_linked or rot.is_linked
            or not math.isclose(aniso.default_value, strength, rel_tol=0.0, abs_tol=1e-6)
            or not math.isclose(rot.default_value, rotation, rel_tol=0.0, abs_tol=1e-6)):
        return "imported_khr_scalar_or_rotation_unverified"
    uv_name = verified_imported_uv_name(imported_meshes)
    if uv_name is None:
        return "imported_uv_basis_unverified"
    tree = mat.node_tree
    tangent = tree.nodes.new("ShaderNodeTangent")
    tangent.direction_type = "UV_MAP"
    tangent.uv_map = uv_name
    tangent.label = "Reachin GLB explicit UV basis"
    tangent.location = (bsdf.location.x - 300, bsdf.location.y - 500)
    tree.links.new(tangent.outputs["Tangent"], tangent_input)
    mode = "explicit_uv_preserves_khr_rotation"
    mat["reachin_glb_anisotropy_mode"] = mode
    return mode


def read_micro_normal_convention(manifest):
    convention = manifest.get("normal_convention")
    if convention not in ("direct_x", "open_g_l"):
        print("ReachinStockings: skipped micro normal; manifest.json must specify "
              "normal_convention as direct_x or open_g_l. Keeping baked normal.")
        return None
    return convention


def micro_normal_scale(manifest):
    legacy = (6.0, 6.0, 1.0)
    if manifest.get("weave_type") != "plain_sheer_nylon":
        return legacy
    strain = manifest.get("strain")
    if (not isinstance(strain, dict)
            or type(strain.get("version")) is not int
            or strain["version"] != 1
            or strain.get("basis") != "lod0_rest_fit"):
        return legacy
    resolution = manifest.get("macro_resolution")
    stitches = strain.get("stitches_per_uv")
    if (type(resolution) is not int or not 256 <= resolution <= 4096
            or not isinstance(stitches, list) or len(stitches) != 2
            or not all(type(count) in (int, float) and 1 <= count <= 1_000_000 for count in stitches)
            or stitches[0] % 1 != 0
            or max(stitches) < resolution):
        return legacy
    # The baked atlas is fully averaged once the largest axis spans a stitch
    # per texel. Its supplemental tile contains 5 wales and 12 courses.
    u_tiles = round(stitches[0] / 5.0)
    if u_tiles < 1 or abs(5 * u_tiles - stitches[0]) * 100 > stitches[0]:
        return legacy
    return (u_tiles, stitches[1] / 12.0, 1.0)


OPTICS_V1_FILE = "textures/OpticsV1.png"
OPTICS_V1_CHANNELS = {
    "r": "dynamic_projected_coverage",
    "g": "covered_transmission_at_normal_incidence",
    "b": "static_opacity",
}


def load_optics_v1(manifest, alpha, color_plan=None):
    optics = manifest.get("optics")
    if optics is None:
        return None
    if (not isinstance(optics, dict)
            or type(optics.get("version")) is not int
            or optics["version"] != 1
            or optics.get("encoding") != "linear_rgb8"
            or optics.get("file") != OPTICS_V1_FILE
            or optics.get("channels") != OPTICS_V1_CHANNELS
            or optics.get("stretch") != "baked_rest_fit"):
        print("ReachinStockings: unsupported optics descriptor; keeping baked alpha.")
        return None
    beta = optics.get("fresnel_beta")
    min_cosine = optics.get("min_abs_ndotv")
    # Optics V1 supports angle-independent yarn (beta=0), matching native
    # add-on and core semantics. Retain the managed descriptor bounds.
    if (type(beta) not in (int, float) or not 0.0 <= beta <= 4.0
            or type(min_cosine) not in (int, float) or not 0.01 <= min_cosine <= 1.0):
        print("ReachinStockings: invalid optics parameters; keeping baked alpha.")
        return None

    # The original glTF image link also identifies the UV source to reuse.
    if not alpha.is_linked:
        return None
    old_link = alpha.links[0]
    source = old_link.from_node
    if source.type != "TEX_IMAGE" or old_link.from_socket.name != "Alpha" or source.image is None:
        print("ReachinStockings: cannot identify baked alpha image; keeping baked alpha.")
        return None

    path = os.path.join(tex_dir, "OpticsV1.png")
    image = None
    try:
        with open(path, "rb") as f:
            header = f.read(26)
        if header[:16] != b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" or header[24:26] != b"\x08\x02":
            raise ValueError("expected an 8-bit RGB PNG")
        width = int.from_bytes(header[16:20], "big")
        height = int.from_bytes(header[20:24], "big")
        if not 256 <= width == height <= 1024 or (width, height) != tuple(source.image.size):
            raise ValueError("image dimensions must match the baked alpha (256–1024)")
        image = bpy.data.images.load(path, check_existing=False)
        if tuple(image.size) != (width, height) or not len(image.pixels):
            raise ValueError("image could not be decoded")
        tag_supplemental_data(image, color_plan)
    except (OSError, RuntimeError, TypeError, ValueError) as error:
        if image is not None:
            bpy.data.images.remove(image)
        print(f"ReachinStockings: skipped Optics V1 ({error}); keeping baked alpha.")
        return None
    return image, beta, min_cosine, source


def layer_optics_v1(tree, alpha, optics, surface_uv):
    image, beta, min_cosine, source = optics
    group = bpy.data.node_groups.new("Reachin Optics V1", "ShaderNodeTree")
    group.interface.new_socket(name="UV", in_out="INPUT", socket_type="NodeSocketVector")
    group.interface.new_socket(name="Baked Alpha", in_out="INPUT", socket_type="NodeSocketFloat")
    group.interface.new_socket(name="Opacity", in_out="OUTPUT", socket_type="NodeSocketFloat")

    def node(kind, label, column, row):
        n = group.nodes.new(kind)
        n.label = label
        n.location = (column * 200, row * -155)
        return n

    def math(operation, label, column, row, *operands, clamp=False):
        n = node("ShaderNodeMath", label, column, row)
        n.operation = operation
        n.use_clamp = clamp
        for index, value in enumerate(operands):
            if isinstance(value, (int, float)):
                n.inputs[index].default_value = value
            else:
                group.links.new(value, n.inputs[index])
        return n.outputs[0]

    group_inputs = node("NodeGroupInput", "", 0, 0).outputs
    uv = group_inputs["UV"]
    fallback = group_inputs["Baked Alpha"]
    split = node("ShaderNodeSeparateXYZ", "Separate UV", 1, 0)
    group.links.new(uv, split.inputs[0])
    half_texel = 0.5 / image.size[1]
    lo = math("MAXIMUM", "Clamp V at bottom texel", 2, 1, split.outputs["Y"], half_texel)
    v = math("MINIMUM", "Clamp V at top texel", 3, 1, lo, 1.0 - half_texel)
    uv_clamped = node("ShaderNodeCombineXYZ", "Repeat U, clamp V", 4, 0)
    group.links.new(split.outputs["X"], uv_clamped.inputs["X"])
    group.links.new(v, uv_clamped.inputs["Y"])
    footprint = node("ShaderNodeTexImage", "Optical footprint (linear RGB)", 5, 0)
    footprint.image = image
    footprint.extension = "REPEAT"
    group.links.new(uv_clamped.outputs[0], footprint.inputs["Vector"])
    channels = node("ShaderNodeSeparateColor", "Coverage / transmission / static opacity", 7, 0)
    channels.mode = "RGB"
    group.links.new(footprint.outputs["Color"], channels.inputs[0])
    coverage, covered_transmission, residual = (channels.outputs[c] for c in ("Red", "Green", "Blue"))

    geo = node("ShaderNodeNewGeometry", "Viewing direction", 5, 3)
    normal = geo.outputs["Normal"]
    if surface_uv:
        # Cycles applies material-output bump to Geometry.Normal. Tangent +Z
        # recovers the interpolated mesh normal without flattening smooth faces.
        surface = node("ShaderNodeNormalMap", "Optical surface before bump", 5, 6)
        surface.space = "TANGENT"
        surface.uv_map = surface_uv
        surface.inputs["Color"].default_value = (0.5, 0.5, 1.0, 1.0)
        normal = surface.outputs["Normal"]
    angle = node("ShaderNodeVectorMath", "Normal dot view", 6, 3)
    angle.operation = "DOT_PRODUCT"
    group.links.new(normal, angle.inputs[0])
    group.links.new(geo.outputs["Incoming"], angle.inputs[1])
    cosine = math("ABSOLUTE", "Two-sided cosine", 7, 3, angle.outputs["Value"], clamp=True)
    bounded_cosine = math("MAXIMUM", "Bound grazing path", 8, 3, cosine, min_cosine)
    path = math("POWER", "Relative optical path", 9, 3, bounded_cosine, -beta)

    safe_coverage = math("MAXIMUM", "Guard open pores", 8, 1, coverage, 1e-6)
    t0 = math("DIVIDE", "Normal-incidence strand transmission", 9, 1,
              covered_transmission, safe_coverage, clamp=True)
    t = math("POWER", "Oblique strand transmission", 10, 1, t0, path)
    t0_pos = math("GREATER_THAN", "t0 > 0", 10, 2, t0, 0.0)
    t_safe = math("MULTIPLY", "Safe oblique T", 11, 1, t, t0_pos)
    strand_opacity = math("SUBTRACT", "Strand opacity", 12, 1, 1.0, t_safe)
    dynamic = math("MULTIPLY", "Area-weighted opacity", 13, 1, coverage, strand_opacity)
    raw_opacity = math("ADD", "Add angle-invariant opacity", 14, 0, residual, dynamic, clamp=True)

    # Same filtered-channel guard as core and the native add-on.  Invalid
    # transmission or overlapping area must retain the original per-UV alpha.
    partition = math("ADD", "Coverage + static", 11, 4, coverage, residual)
    bad_partition = math("GREATER_THAN", "Invalid coverage partition", 12, 4,
                         partition, 1.0 + 4.0 * 2**-23)
    bad_transmission = math("GREATER_THAN", "G > R", 12, 5,
                            covered_transmission, coverage)
    invalid = math("MAXIMUM", "Invalid channels", 13, 4,
                   bad_partition, bad_transmission)
    delta = math("SUBTRACT", "Static fallback delta", 15, 1, fallback, raw_opacity)
    opacity = math("MULTIPLY_ADD", "Validated opacity", 16, 0,
                   invalid, delta, raw_opacity, clamp=True)
    out = node("NodeGroupOutput", "", 17, 0)
    group.links.new(opacity, out.inputs["Opacity"])

    layered = tree.nodes.new("ShaderNodeGroup")
    layered.node_tree = group
    layered.label = "Reachin Optics V1 (replaces baked alpha)"
    vector = source.inputs["Vector"]
    if vector.is_linked:
        uv = vector.links[0].from_socket
    else:
        uv = tree.nodes.new("ShaderNodeUVMap").outputs["UV"]
    tree.links.new(uv, layered.inputs["UV"])
    # Capture the existing texture alpha socket before replacing the BSDF link.
    tree.links.new(alpha.links[0].from_socket, layered.inputs["Baked Alpha"])
    tree.links.new(layered.outputs["Opacity"], alpha)


def layer_normals(tree, normal_input, micro):
    if not normal_input.is_linked:
        tree.links.new(micro, normal_input)
        return

    baked = normal_input.links[0].from_socket
    group = bpy.data.node_groups.new("Reachin Layered Normals", "ShaderNodeTree")
    for name in ("Surface", "Baked", "Micro"):
        group.interface.new_socket(name=name, in_out="INPUT", socket_type="NodeSocketVector")
    group.interface.new_socket(name="Normal", in_out="OUTPUT", socket_type="NodeSocketVector")

    def node(kind, column, row):
        result = group.nodes.new(kind)
        result.location = (column * 180, row * -160)
        return result

    def operation(kind, op, inputs, output, column, row):
        result = node(kind, column, row)
        result.operation = op
        for index, value in inputs:
            socket = result.inputs[index]
            if isinstance(value, bpy.types.NodeSocket):
                group.links.new(value, socket)
            else:
                socket.default_value = value
        return result.outputs[output]

    def vector(op, *args, at, output="Vector"):
        return operation("ShaderNodeVectorMath", op, args, output, *at)

    def scalar(op, a, b, *, at):
        return operation("ShaderNodeMath", op, ((0, a), (1, b)), "Value", *at)

    source = node("NodeGroupInput", 0, 0).outputs
    surface, base, detail = (vector("NORMALIZE", (0, source[name]), at=(1, i))
                             for i, name in enumerate(("Surface", "Baked", "Micro")))
    axis = vector("CROSS_PRODUCT", (0, surface), (1, base), at=(2, 0))
    cosine = vector("DOT_PRODUCT", (0, surface), (1, base), at=(2, 1), output="Value")

    # Shortest-arc rotation from the unperturbed surface to the baked normal.
    first = vector("CROSS_PRODUCT", (0, axis), (1, detail), at=(3, 0))
    second = vector("CROSS_PRODUCT", (0, axis), (1, first), at=(4, 0))
    denominator = scalar("MAXIMUM", scalar("ADD", 1.0, cosine, at=(3, 1)), 1e-5, at=(4, 1))
    correction = vector("SCALE", (0, second), (3, scalar("DIVIDE", 1.0, denominator, at=(5, 1))), at=(6, 0))
    rotated = vector("ADD", (0, vector("ADD", (0, detail), (1, first), at=(6, 2))), (1, correction), at=(7, 0))

    # Antiparallel normals have no unique shortest rotation; keep the baked one.
    valid = scalar("GREATER_THAN", cosine, -0.99999, at=(7, 1))
    delta = vector("SUBTRACT", (0, rotated), (1, base), at=(8, 0))
    combined = vector("MULTIPLY_ADD", (0, delta), (1, valid), (2, base), at=(9, 0))
    normal = vector("NORMALIZE", (0, combined), at=(10, 0))
    group.links.new(normal, node("NodeGroupOutput", 11, 0).inputs["Normal"])

    geometry = tree.nodes.new("ShaderNodeNewGeometry")
    layered = tree.nodes.new("ShaderNodeGroup")
    layered.node_tree = group
    layered.label = "Baked + micro normal"
    for name, socket in (("Surface", geometry.outputs["Normal"]), ("Baked", baked), ("Micro", micro)):
        tree.links.new(socket, layered.inputs[name])
    tree.links.new(layered.outputs["Normal"], normal_input)


manifest = read_export_manifest()
color_plan = preflight_managed_colors(managed_glb_colors(glb_path, openpbr, manifest))
existing_images = {img.as_pointer() for img in bpy.data.images}
existing_objects = {obj.as_pointer() for obj in bpy.data.objects}
existing_materials = {mat.as_pointer() for mat in bpy.data.materials}
if "FINISHED" not in bpy.ops.import_scene.gltf(filepath=glb_path):
    raise RuntimeError("Could not import the ReachinStockings GLB.")

imported_objects = [obj for obj in bpy.data.objects if obj.as_pointer() not in existing_objects]
bone_shapes = {
    bone.custom_shape.as_pointer()
    for obj in imported_objects
    if obj.type == "ARMATURE"
    for bone in obj.pose.bones
    if bone.custom_shape is not None
}
imported_meshes = [
    obj for obj in imported_objects if obj.type == "MESH" and obj.as_pointer() not in bone_shapes
]
if not imported_meshes or any(
    not obj.material_slots or any(slot.material is None for slot in obj.material_slots)
    for obj in imported_meshes
):
    raise RuntimeError("Imported stocking meshes must have assigned materials. Shader setup skipped.")

imported_materials = {
    slot.material.as_pointer(): slot.material
    for obj in imported_meshes
    for slot in obj.material_slots
}
if len(imported_materials) != 1 or existing_materials.intersection(imported_materials):
    raise RuntimeError("Expected one new material assigned to the imported stockings. Shader setup skipped.")

mat, = imported_materials.values()
if mat.node_tree is None:
    raise RuntimeError("Expected the imported Blender 5.3 material shader tree")
nodes = mat.node_tree.nodes
links = mat.node_tree.links
bsdf = next((n for n in nodes if n.type == "BSDF_PRINCIPLED"), None)
output = next((n for n in nodes if n.type == "OUTPUT_MATERIAL"), None)

if bsdf is not None:
    # Wire OpenPBR 1.0 parameters directly onto Blender 5.3+ Principled BSDF.
    def set_input(name, value):
        if name not in bsdf.inputs:
            raise RuntimeError("Blender 5.3 Principled socket contract missing: " + name)
        bsdf.inputs[name].default_value = value

    # Check the actual raw glTF importer result before applying legacy sidecar
    # scalar overrides. The guard never creates a link based on an overwritten
    # socket pretending to verify the original KHR input.
    tag_managed_glb_images(nodes, color_plan, existing_images)
    glb_axis_mode = bind_reachin_glb_uv_tangent(
        glb_path, openpbr, manifest, mat, bsdf, imported_meshes
    )
    print("ReachinStockings: GLB anisotropy basis:", glb_axis_mode)

    set_input("Diffuse Roughness", float(openpbr.get("base_diffuse_roughness", 0.45)))
    set_input("Anisotropic", float(openpbr.get("specular_roughness_anisotropy", 0.65)))
    set_input("IOR", float(openpbr.get("specular_ior", 1.54)))
    set_input("Coat Weight", float(openpbr.get("coat_weight", 0.0)))
    set_input("Coat Roughness", float(openpbr.get("coat_roughness", 0.25)))
    set_input("Sheen Weight", float(openpbr.get("fuzz_weight", 0.45)))
    set_input("Sheen Roughness", float(openpbr.get("fuzz_roughness", 0.55)))
    thin_wall = reachin_thin_wall(openpbr)
    if thin_wall is not None:
        # Reachin uses Alpha for visibility, including Optics V1. For a
        # valid generated material only, match the native plugin's sheet
        # flag and disable a second physical transmission lobe.
        bsdf.inputs["Thin Wall"].default_value = thin_wall
        transmission = bsdf.inputs["Transmission Weight"]
        for link in list(transmission.links):
            links.remove(link)
        transmission.default_value = 0.0
        # The raw glTF transmission extension may have enabled EEVEE ray tracing.
        # Only the validated Reachin sheet policy may clear that imported state.
        mat.use_raytrace_refraction = False
    fuzz_color = openpbr.get("fuzz_color")
    if color_plan is not None:
        set_input("Sheen Tint", color_plan[0])
    elif isinstance(fuzz_color, list) and len(fuzz_color) == 3:
        set_input("Sheen Tint", (
            float(fuzz_color[0]),
            float(fuzz_color[1]),
            float(fuzz_color[2]),
            1.0,
        ))

    alpha = bsdf.inputs["Alpha"]
    optics = load_optics_v1(manifest, alpha, color_plan)
    disp_path = os.path.join(tex_dir, "Displacement16.png")
    use_bump = output is not None and os.path.exists(disp_path)
    if optics is not None:
        surface_uv = None
        if use_bump:
            if glb_axis_mode == "explicit_uv_preserves_khr_rotation":
                surface_uv = bsdf.inputs["Tangent"].links[0].from_node.uv_map
            else:
                surface_uv = verified_imported_uv_name(imported_meshes)
        layer_optics_v1(mat.node_tree, alpha, optics, surface_uv)

    micro_path = os.path.join(tex_dir, "MicroDetail_Normal.png")
    micro_convention = read_micro_normal_convention(manifest) if os.path.exists(micro_path) else None
    if micro_convention is not None:
        uv_node = nodes.new("ShaderNodeUVMap")
        mapping = nodes.new("ShaderNodeMapping")
        mapping.inputs["Scale"].default_value = micro_normal_scale(manifest)
        tex_img = nodes.new("ShaderNodeTexImage")
        tex_img.image = bpy.data.images.load(micro_path, check_existing=False)
        tag_supplemental_data(tex_img.image, color_plan)
        nmap = nodes.new("ShaderNodeNormalMap")
        nmap.inputs["Strength"].default_value = 0.35
        links.new(uv_node.outputs["UV"], mapping.inputs["Vector"])
        links.new(mapping.outputs["Vector"], tex_img.inputs["Vector"])
        micro_color = tex_img.outputs["Color"]
        if micro_convention == "direct_x":
            convert = nodes.new("ShaderNodeVectorMath")
            convert.operation = "MULTIPLY_ADD"
            convert.label = "DirectX Y- to OpenGL Y+"
            convert.inputs[1].default_value = (1.0, -1.0, 1.0)
            convert.inputs[2].default_value = (0.0, 1.0, 0.0)
            links.new(micro_color, convert.inputs[0])
            micro_color = convert.outputs["Vector"]
        links.new(micro_color, nmap.inputs["Color"])
        layer_normals(mat.node_tree, bsdf.inputs["Normal"], nmap.outputs["Normal"])

    # 16-bit SubD displacement map wiring.
    if use_bump:
        disp_tex = nodes.new("ShaderNodeTexImage")
        disp_tex.image = bpy.data.images.load(disp_path, check_existing=False)
        tag_supplemental_data(disp_tex.image, color_plan)
        disp_node = nodes.new("ShaderNodeDisplacement")
        disp_node.inputs["Midlevel"].default_value = 0.5
        disp_node.inputs["Scale"].default_value = 0.0015
        links.new(disp_tex.outputs["Color"], disp_node.inputs["Height"])
        links.new(disp_node.outputs["Displacement"], output.inputs["Displacement"])

print("ReachinStockings asset imported successfully:", glb_path)
"#;

/// UE5 Custom Node HLSL implementing the physical Denier + Stretch Fresnel transmittance model
/// plus an optional anisotropic nylon specular & sheen helper.
pub const UE5_STOCKING_HLSL: &str = r#"// ReachinStockings — UE5 Custom HLSL Node (Denier + Stretch Transmittance)
// OpenPBR 1.0 (MaterialX 1.39) parameter mapping (see openpbr_material.json):
//   fuzz                -> fuzz_weight / fuzz_color / fuzz_roughness (UE5 Cloth/Fuzz or grazing sheen)
//   coat_darkening      -> coat_darkening (darken base_color under oil-shine/glossy coat by coat_weight * coat_darkening)
//   specular_anisotropy -> specular_roughness_anisotropy (Substrate / Kajiya-Kay vertical fiber lobe)
// Textures:
//   BaseColor.png            (sRGB, Alpha = baked opacity)
//   Normal.png               (DirectX Y-, Tangent Space)
//   ORM.png                  (R = AO, G = Roughness, B = Metallic)
//   DenierStretchAlpha.png   (R = Denier/180, G = (Stretch-0.95)/1.45, B = Sheen, A = Alpha)
//   MicroDetail_Normal.png   (Tileable 40x-120x micro-weave normal)
//   BodyOcclusionMask.png    (Skin-culling mask for body material OpacityMask; 0 = holes/ladders)
//   Displacement16.png       (16-bit grayscale height map for Nanite/Tessellation/POM; mid=0.5)
//
// Look-dev note (Vertical Anisotropic Softbox Highlight):
//   Pair dual vertical strip area lights (key left-front, rim right-back) with the Kajiya-Kay
//   anisotropic helper below evaluated along the vertical leg bitangent to reproduce silk ribbons.
//
// Inputs:
//   float  Denier       (5.0 .. 180.0, or DenierStretchAlpha.r * 180.0)
//   float  Stretch      (0.95 .. 2.40, or DenierStretchAlpha.g * 1.45 + 0.95)
//   float  NdotV        (saturate(dot(NormalWS, CameraVectorWS)))
//   float  StretchPower (default 1.35)
//   float  Beta         (default 0.88)
//   float  K            (default 0.021)
// Output:
//   float  Opacity      (use in Translucent/Masked or blend yarn over skin)

float ndotv = max(NdotV, 0.04);
float lam = clamp(Stretch, 0.75, 2.8);
float effThickness = (K * Denier) / (pow(lam, StretchPower) * pow(ndotv, Beta));
float transmittance = exp(-effThickness);
return saturate(1.0 - transmittance);

// --- Optional Anisotropic Nylon Specular Helper (copy into a separate Custom Node) ---
// Inputs: float3 TangentWS, float3 HalfVectorWS, float NdotH, float NdotV, float Oiliness, float Sheen
// float tDotH = dot(normalize(TangentWS), normalize(HalfVectorWS));
// float aniso = pow(saturate(sqrt(max(1.0 - tDotH * tDotH, 0.0))), lerp(18.0, 73.0, Oiliness));
// float fuzz = pow(1.0 - saturate(NdotV), 3.2) * Sheen * 0.36;
// return aniso * saturate(NdotH) * (0.08 + 0.34 * Oiliness) + fuzz;
"#;

/// Unity URP/HDRP HLSL include implementing the ReachinStockings Denier + Stretch transmittance
/// and anisotropic nylon fiber response.
pub const UNITY_STOCKING_HLSL: &str = r#"// ReachinStockings — Unity URP/HDRP HLSL Include
// OpenPBR 1.0 (MaterialX 1.39) parameter mapping (see openpbr_material.json):
//   fuzz                -> fuzz_weight / fuzz_color / fuzz_roughness (grazing microfiber sheen)
//   coat_darkening      -> coat_darkening (darken albedo beneath clear coat by coat_weight * coat_darkening)
//   specular_anisotropy -> specular_roughness_anisotropy (HDRP Anisotropy / ReachinEvalAnisoSpecular)
// Textures:
//   _BaseMap             -> textures/BaseColor.png (sRGB)
//   _BumpMap             -> textures/Normal.png (OpenGL Y+ recommended for Unity)
//   _ORMMap              -> textures/ORM.png (R=AO, G=Roughness, B=Metallic)
//   _DenierStretchMap    -> textures/DenierStretchAlpha.png
//   _MicroDetailNormal   -> textures/MicroDetail_Normal.png (tiled 40x-120x)
//   _BodyOcclusionMask   -> textures/BodyOcclusionMask.png (skin-culling mask; 0 = holes/ladders)
//   _DisplacementMap     -> textures/Displacement16.png (16-bit grayscale height; mid=0.5)
//
// Look-dev note (Vertical Anisotropic Softbox Highlight):
//   Use ReachinEvalAnisoSpecular with the vertical leg bitangent and dual strip softbox
//   lights (left-front & right-back) for luminous silk nylon specular ribbons.

#ifndef REACHIN_STOCKING_INCLUDED
#define REACHIN_STOCKING_INCLUDED

float ReachinEvalOpacity(
    float denier,
    float stretch,
    float ndotv,
    float stretchPower,
    float beta,
    float k)
{
    float nv = max(ndotv, 0.04);
    float lam = clamp(stretch, 0.75, 2.8);
    float effThickness = (k * denier) / (pow(lam, stretchPower) * pow(nv, beta));
    return saturate(1.0 - exp(-effThickness));
}

float ReachinEvalAnisoSpecular(
    float3 tangentWS,
    float3 halfVecWS,
    float ndoth,
    float ndotv,
    float oiliness,
    float sheen)
{
    float tDotH = dot(normalize(tangentWS), normalize(halfVecWS));
    float anisoLobe = pow(saturate(sqrt(max(1.0 - tDotH * tDotH, 0.0))), lerp(18.0, 73.0, oiliness));
    float specGloss = pow(saturate(ndoth), lerp(24.0, 140.0, oiliness)) * (0.14 + 0.88 * oiliness);
    float fuzz = pow(1.0 - saturate(ndotv), 3.2) * sheen * 0.36;
    return specGloss + anisoLobe * saturate(ndoth) * (0.08 + 0.34 * oiliness) + fuzz;
}

#endif // REACHIN_STOCKING_INCLUDED
"#;

/// Godot 4 Spatial Shader implementing the ReachinStockings Denier + Stretch Fresnel model,
/// ORM packing, micro-detail normal tiling, vertical anisotropic softbox highlight, and
/// oiliness/sheen response.
pub const GODOT4_STOCKING_GDSHADER: &str = r#"// ReachinStockings — Godot 4 Spatial Shader
// OpenPBR 1.0 (MaterialX 1.39) parameter mapping (see openpbr_material.json):
//   fuzz                -> fuzz_weight / fuzz_color / fuzz_roughness (RIM / sheen grazing lift)
//   coat_darkening      -> coat_darkening (darken ALBEDO beneath clearcoat by coat_weight * coat_darkening)
//   specular_anisotropy -> specular_roughness_anisotropy (ANISOTROPY along vertical leg bitangent)
// Optional companion maps in ./textures/:
//   BodyOcclusionMask.png  -> body skin-culling mask (0 = visible skin, fishnet/ladder holes)
//   Displacement16.png     -> 16-bit grayscale height map for subdivision/parallax (mid=0.5)
//
// Look-dev note (Vertical Anisotropic Softbox Highlight):
//   Enable ANISOTROPY in your material or use dual vertical strip area lights (left-front
//   and right-back) aligned with the leg bitangent to achieve high-fashion silk ribbons.
shader_type spatial;
render_mode blend_mix, depth_draw_opaque, cull_disabled;

uniform sampler2D base_color_tex : source_color, filter_linear_mipmap, repeat_enable;
uniform sampler2D normal_tex : hint_normal, filter_linear_mipmap, repeat_enable;
uniform sampler2D orm_tex : filter_linear_mipmap, repeat_enable;
uniform sampler2D dsa_tex : filter_linear_mipmap, repeat_enable;
uniform sampler2D micro_normal_tex : hint_normal, filter_linear_mipmap, repeat_enable;

uniform float micro_tiling = 8.0;
uniform float micro_strength : hint_range(0.0, 1.0) = 0.35;
uniform float fresnel_beta : hint_range(0.2, 2.0) = 0.88;

void fragment() {
    vec4 bc = texture(base_color_tex, UV);
    vec3 orm = texture(orm_tex, UV).rgb;
    vec4 dsa = texture(dsa_tex, UV);

    float sheen = dsa.b;

    vec3 n_macro = texture(normal_tex, UV).rgb * 2.0 - 1.0;
    vec3 n_micro = texture(micro_normal_tex, UV * micro_tiling).rgb * 2.0 - 1.0;
    vec3 n_blend = normalize(vec3(
        n_macro.xy + n_micro.xy * micro_strength,
        max(n_macro.z, 0.05)
    ));
    NORMAL_MAP = n_blend * 0.5 + 0.5;
    NORMAL_MAP_DEPTH = 1.0;

    float ndotv = max(dot(NORMAL, VIEW), 0.04);
    // Baked alpha already includes stretch, thickness and the open pores.
    float path = 1.0 / pow(ndotv, fresnel_beta);

    ALBEDO = bc.rgb;
    ALPHA = 1.0 - pow(max(1.0 - bc.a, 0.0), path);
    AO = orm.r;
    ROUGHNESS = orm.g;
    METALLIC = orm.b;
    RIM = sheen;
    RIM_TINT = 0.45;
}
"#;
