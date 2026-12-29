"""Validate the opt-in package before using its line field in the managed shader."""

KNIT_AXIS_FILE = "textures/MicroKnitAxis.png"
KNIT_AXIS_SOURCE_LIMITS = {
    "stocking_lod0.glb": 256 * 1024 * 1024,
    "openpbr_material.json": 64 * 1024,
    "recipe.rsk.json": 1024 * 1024,
    "textures/MicroDetail_Normal.png": 8 * 1024 * 1024,
    KNIT_AXIS_FILE: 8 * 1024 * 1024,
}


def checked_knit_axis_source(directory, filename, limit):
    path = os.path.join(directory, *filename.split("/"))
    if not os.path.isfile(path) or not 0 < os.path.getsize(path) <= limit:
        raise ValueError("ReachinStockings Blender knit-axis package refused: missing or oversized " + filename)
    return path


def check_knit_axis_input_sizes(directory):
    checked_knit_axis_source(directory, "manifest.json", 1024 * 1024)
    for filename, limit in KNIT_AXIS_SOURCE_LIMITS.items():
        checked_knit_axis_source(directory, filename, limit)


def embedded_knit_png_digest(doc, bin_start, metadata, role, image_name, wrap_t, header, limit):
    binding = metadata["texture_bindings"][role]
    index = binding["texture"]
    if (type(index) is not int or not 0 <= index < len(doc["textures"])
            or type(binding.get("tex_coord")) is not int
            or binding != {"texture": index, "tex_coord": 0, "transfer": "linear"}):
        raise ValueError("invalid embedded " + role + " binding")
    texture = doc["textures"][index]
    source, sampler = texture["source"], texture["sampler"]
    if (texture.keys() != {"source", "sampler"}
            or type(source) is not int or not 0 <= source < len(doc["images"])
            or type(sampler) is not int or not 0 <= sampler < len(doc["samplers"])
            or doc["samplers"][sampler] != {
                "magFilter": 9729, "minFilter": 9729, "wrapS": 10497, "wrapT": wrap_t,
            }):
        raise ValueError("invalid embedded " + role + " texture")
    image = doc["images"][source]
    view_id = image["bufferView"]
    if (type(view_id) is not int or not 0 <= view_id < len(doc["bufferViews"])
            or image != {"name": image_name, "mimeType": "image/png", "bufferView": view_id}):
        raise ValueError("invalid embedded " + role + " image")
    view = doc["bufferViews"][view_id]
    start, size = view.get("byteOffset", 0), view["byteLength"]
    if (view.keys() - {"buffer", "byteOffset", "byteLength"}
            or type(view.get("buffer")) is not int or view["buffer"] != 0
            or type(start) is not int or type(size) is not int
            or not len(header) < size <= limit or start < 0
            or start + size > doc["buffers"][0]["byteLength"]):
        raise ValueError("invalid embedded " + role + " PNG span")
    with open(glb_path, "rb") as stream:
        stream.seek(bin_start + start)
        data = stream.read(size)
    if len(data) != size or not data.startswith(header):
        raise ValueError("invalid embedded " + role + " PNG grid")
    return hashlib.sha256(data).hexdigest()


def knit_png_header(size, color):
    return (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
            + struct.pack(">IIBBBBB", size, size, 8, color, 0, 0, 0))


def verify_knit_axis_metadata(manifest, digests, size):
    """Match every manifest input used by the existing normal/optics graphs."""
    doc, bin_start = read_embedded_glb_header(glb_path)
    material, = doc["materials"]
    metadata = material["extras"]["reachin_stockings"]
    with open(os.path.join(here, "recipe.rsk.json"), "rb") as stream:
        recipe = json.load(stream)
    export = recipe["export"]
    normals = metadata["normals"]
    convention = manifest["normal_convention"]
    expected_y = {"direct_x": "negative", "open_g_l": "positive"}.get(convention)
    if (expected_y is None or normals.get("macro_y") != "positive"
            or normals.get("micro_y") != expected_y or export["normal_convention"] != convention):
        raise ValueError("normal convention disagrees with the GLB/recipe")
    macro = manifest["macro_resolution"]
    if (type(macro) is not int or type(export["macro_resolution"]) is not int
            or macro != export["macro_resolution"] or not 256 <= macro <= 4096
            or type(export["micro_resolution"]) is not int or export["micro_resolution"] != size
            or recipe["textile"]["weave_type"] != manifest["weave_type"]):
        raise ValueError("bake grid/weave disagrees with the recipe")
    if normals["micro_uv_scale"] != list(micro_normal_scale(manifest)[:2]):
        raise ValueError("micro tiling does not match this GLB")

    micro = "textures/MicroDetail_Normal.png"
    if embedded_knit_png_digest(doc, bin_start, metadata, "micro_normal", "MicroDetail_Normal",
                                10497, knit_png_header(size, 6), KNIT_AXIS_SOURCE_LIMITS[micro]) != digests[micro]:
        raise ValueError("standalone micro normal differs from embedded PNG")

    enabled = export.get("optics_v1", False)
    embedded = metadata["stocking_optics"]
    bindings = metadata["texture_bindings"]
    if type(enabled) is not bool:
        raise ValueError("invalid recipe optics mode")
    if not enabled:
        if ("optics" in manifest or "optics" in bindings
                or OPTICS_V1_FILE in manifest["files"]
                or embedded != {"mode": "static_alpha_only", "static_alpha": "base_color.a"}):
            raise ValueError("optics mode disagrees with the GLB/recipe")
        return

    optical = manifest["optics"]
    beta = metadata["openpbr_surface"]["stocking_ext"]["fresnel_beta"]
    sidecar_beta = openpbr["stocking_ext"]["fresnel_beta"]
    min_cosine = embedded["min_abs_ndotv"]
    if (not 256 <= macro <= 1024
            or not all(finite_number(value) for value in (beta, sidecar_beta, min_cosine))
            or not 0.01 <= beta <= 4.0 or not 0.01 <= min_cosine <= 1.0
            or struct.pack("<f", beta) != struct.pack("<f", sidecar_beta)
            or embedded != {
                "mode": "v1", "static_alpha": "base_color.a", "encoding": "linear_rgb8",
                "channels": OPTICS_V1_CHANNELS, "min_abs_ndotv": min_cosine, "stretch": "baked_rest_fit",
            }
            or not isinstance(optical, dict) or type(optical.get("version")) is not int
            or optical != {
                "version": 1, "encoding": "linear_rgb8", "file": OPTICS_V1_FILE,
                "channels": OPTICS_V1_CHANNELS, "min_abs_ndotv": min_cosine,
                "stretch": "baked_rest_fit", "fresnel_beta": beta,
            }
            or manifest["files"].count(OPTICS_V1_FILE) != 1):
        raise ValueError("Optics V1 descriptor disagrees with the GLB/recipe/material")

    # Optics V1 is not a new knit-axis texture. The generated standard GLB
    # already contains its canonical copy; bind the active standalone path to
    # that SHA-bound, bounded embedded PNG rather than add a second authority.
    limit = 4 * 1024 * 1024
    header = knit_png_header(macro, 2)
    expected = embedded_knit_png_digest(doc, bin_start, metadata, "optics", "OpticsV1", 33071, header, limit)
    path = checked_knit_axis_source(here, OPTICS_V1_FILE, limit)
    with open(path, "rb") as stream:
        data = stream.read(limit + 1)
    if len(data) > limit or not data.startswith(header) or hashlib.sha256(data).hexdigest() != expected:
        raise ValueError("standalone Optics V1 differs from embedded PNG")


def preflight_knit_axis(manifest, color_plan):
    try:
        desc = manifest["blender_knit_axis"]
        files = manifest["files"]
        if (not isinstance(desc, dict)
                or desc.keys() != {"version", "file", "encoding", "resolution", "sha256"}
                or type(desc["version"]) is not int or desc["version"] != 1
                or desc["file"] != KNIT_AXIS_FILE
                or desc["encoding"] != "rgba8_core_uv_line_moment"
                or manifest.get("weave_type") not in ("plain_sheer_nylon", "micro_rib")
                or not isinstance(files, list) or any(files.count(name) != 1 for name in KNIT_AXIS_SOURCE_LIMITS)
                or color_plan is None):
            raise ValueError("unsupported package or descriptor")
        size = desc["resolution"]
        if (type(size) is not int or not 64 <= size <= 1024
                or type(manifest.get("micro_resolution")) is not int
                or size != manifest["micro_resolution"]):
            raise ValueError("invalid micro grid")
        digests = desc["sha256"]
        if not isinstance(digests, dict) or digests.keys() != KNIT_AXIS_SOURCE_LIMITS.keys():
            raise ValueError("incomplete package digest set")
        axis_bytes = None
        for filename, limit in KNIT_AXIS_SOURCE_LIMITS.items():
            path = os.path.join(here, *filename.split("/"))
            with open(path, "rb") as stream:
                if filename.endswith(".png"):
                    png_header = knit_png_header(size, 6)
                    if stream.read(len(png_header)) != png_header:
                        raise ValueError("expected the matching linear RGBA8 grid for " + filename)
                    stream.seek(0)
                if filename == KNIT_AXIS_FILE:
                    axis_bytes = stream.read(limit + 1)
                    if len(axis_bytes) > limit:
                        raise ValueError("oversized " + filename)
                    digest = hashlib.sha256(axis_bytes).hexdigest()
                else:
                    digest = hashlib.file_digest(stream, "sha256").hexdigest()
                if digest != digests[filename]:
                    raise ValueError("package SHA-256 mismatch for " + filename)

        contract, reason = glb_uv_axis_contract(glb_path, openpbr, manifest)
        if contract is None and reason != "zero_anisotropy":
            raise ValueError(reason)
        # The samples are in core UV, not glTF file V. The managed importer
        # restores Blender's bottom-up UV; use its existing micro tile mapping.
        # Verify that mapping against the same GLB that the descriptor binds.
        verify_knit_axis_metadata(manifest, digests, size)
        return size, axis_bytes, contract is None
    except (OSError, KeyError, TypeError, ValueError, AttributeError, IndexError, OverflowError, struct.error) as exc:
        raise ValueError("ReachinStockings Blender knit-axis package refused: " + str(exc)) from exc


def bind_managed_knit_axis(axis, color_plan, mat, bsdf, vector, mode):
    size, axis_bytes, disabled = axis
    if disabled:
        # A valid zero-strength package stays isotropic, without extra nodes.
        if mode != "zero_anisotropy":
            raise ValueError("Blender knit axis: imported zero-strength material mismatch")
        return

    if mode != "explicit_uv_preserves_khr_rotation":
        raise ValueError("Blender knit axis: imported UV basis not verified: " + mode)
    tangent = bsdf.inputs["Tangent"].links[0].from_socket
    path = os.path.join(here, *KNIT_AXIS_FILE.split("/"))
    image = bpy.data.images.load(path, check_existing=False)
    try:
        if tuple(image.size) != (size, size) or image.channels != 4:
            raise ValueError("Blender knit axis: decoded image does not match RGBA8 grid")
        tag_supplemental_data(image, color_plan)
        image.alpha_mode = "CHANNEL_PACKED"
        image.pack(data=axis_bytes, data_len=len(axis_bytes))
        link_knit_axis(mat.node_tree, image, vector, tangent, bsdf, tangent.node.uv_map)
    except (ValueError, RuntimeError):
        bpy.data.images.remove(image)
        raise
    mat["reachin_glb_anisotropy_mode"] = "managed_baked_micro_knit_axis"
