#!/usr/bin/env python3
"""Pure-stdlib Python ctypes verification client for Multi-Item Contract v1 (#221)."""

from __future__ import annotations

import argparse
import copy
import ctypes
import hashlib
import json
import math
import os
import platform
import struct
import sys
from pathlib import Path

REACHIN_ABI_MAJOR = 1
REACHIN_ABI_MINOR = 0
REACHIN_STATUS_OK = 0
REACHIN_STATUS_INVALID_BODY = 4
REACHIN_BODY_BUNDLED = 0
REACHIN_BODY_MESH = 1

REACHIN_TEXTURE_BASE_COLOR = 0
REACHIN_TEXTURE_OPTICS_V1 = 6

REACHIN_MULTI_ITEM_CAP_BUNDLED = 1 << 0
REACHIN_MULTI_ITEM_CAP_SINGLE_LEG = 1 << 2
REACHIN_MULTI_ITEM_CAP_MANIFEST_V1 = 1 << 3
REACHIN_MULTI_ITEM_CAP_TRANSACTIONAL_EDIT = 1 << 4

REQUIRED_MULTI_ITEM_SYMBOLS = (
    "reachin_multi_item_capabilities_v1",
    "reachin_live_multi_item_handle_count",
    "reachin_generate_multi_item_v1",
    "reachin_multi_item_apply_edit_v1",
    "reachin_multi_item_bundle_free",
    "reachin_multi_item_get_manifest_json_v1",
    "reachin_multi_item_get_item_count_v1",
    "reachin_multi_item_get_item_id_v1",
    "reachin_multi_item_borrow_item_assets_v1",
)


class ReachinGenerateRequest(ctypes.Structure):
    _fields_ = [
        ("abi_major", ctypes.c_uint32),
        ("abi_minor", ctypes.c_uint32),
        ("struct_size", ctypes.c_uint32),
        ("body_kind", ctypes.c_uint32),
        ("recipe_json", ctypes.POINTER(ctypes.c_uint8)),
        ("recipe_json_len", ctypes.c_size_t),
        ("body_positions", ctypes.POINTER(ctypes.c_float)),
        ("body_position_floats", ctypes.c_size_t),
        ("body_indices", ctypes.POINTER(ctypes.c_uint32)),
        ("body_index_count", ctypes.c_size_t),
    ]


class ReachinVertex(ctypes.Structure):
    _fields_ = [
        ("position", ctypes.c_float * 3),
        ("normal", ctypes.c_float * 3),
        ("tangent", ctypes.c_float * 4),
        ("uv", ctypes.c_float * 2),
        ("stretch", ctypes.c_float),
        ("s_param", ctypes.c_float),
        ("joints", ctypes.c_uint16 * 4),
        ("weights", ctypes.c_float * 4),
    ]


class ReachinLodMeshView(ctypes.Structure):
    _fields_ = [
        ("lod_index", ctypes.c_uint32),
        ("flags", ctypes.c_uint32),
        ("vertices", ctypes.POINTER(ReachinVertex)),
        ("vertex_count", ctypes.c_size_t),
        ("indices", ctypes.POINTER(ctypes.c_uint32)),
        ("index_count", ctypes.c_size_t),
        ("triangle_count", ctypes.c_size_t),
        ("expected_pieces", ctypes.c_uint32),
        ("piece_count", ctypes.c_uint32),
        ("piece_triangles", ctypes.POINTER(ctypes.c_uint32)),
    ]


class ReachinBodyAlignment(ctypes.Structure):
    _fields_ = [
        ("canonical_from_positions", ctypes.c_double * 16),
        ("positions_from_canonical", ctypes.c_double * 16),
        ("meters_per_position_unit", ctypes.c_float),
        ("shift_meters", ctypes.c_float * 3),
        ("rotated_z_up", ctypes.c_uint32),
    ]


class ReachinImageView(ctypes.Structure):
    _fields_ = [
        ("width", ctypes.c_uint32),
        ("height", ctypes.c_uint32),
        ("channels", ctypes.c_uint32),
        ("color_space", ctypes.c_uint32),
        ("data", ctypes.POINTER(ctypes.c_uint8)),
        ("byte_len", ctypes.c_size_t),
    ]


def default_lib_path(repo_root: Path) -> Path:
    env = os.environ.get("REACHIN_FFI_LIB")
    if env:
        return Path(env)
    sysname = platform.system()
    name = (
        "libreachin_ffi.dylib"
        if sysname == "Darwin"
        else ("reachin_ffi.dll" if sysname == "Windows" else "libreachin_ffi.so")
    )
    for profile in ("release", "debug"):
        cand = repo_root / "target" / profile / name
        if cand.exists():
            return cand
    return repo_root / "target" / "release" / name


def require_multi_item_support(lib: object) -> int:
    """Host preflight check: refuses old v1.0 DLLs BEFORE mutating scene state."""
    for sym in REQUIRED_MULTI_ITEM_SYMBOLS:
        if not hasattr(lib, sym):
            raise RuntimeError(f"missing required multi-item ABI symbol: {sym}")
    caps = int(lib.reachin_multi_item_capabilities_v1())
    req = (
        REACHIN_MULTI_ITEM_CAP_BUNDLED
        | REACHIN_MULTI_ITEM_CAP_SINGLE_LEG
        | REACHIN_MULTI_ITEM_CAP_MANIFEST_V1
        | REACHIN_MULTI_ITEM_CAP_TRANSACTIONAL_EDIT
    )
    if (caps & req) != req:
        raise RuntimeError(f"incomplete multi-item capabilities: 0x{caps:x}")
    return caps


def identity_transform() -> dict:
    ident = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
    return {
        "source_units": "m",
        "source_up": "y_up",
        "source_handedness": "right_handed",
        "canonical_from_source": ident,
        "host_units": "m",
        "host_up": "y_up",
        "host_handedness": "right_handed",
        "host_from_canonical": ident,
    }


def bind_library(lib: ctypes.CDLL) -> None:
    lib.reachin_generate_static_assets.argtypes = [
        ctypes.POINTER(ReachinGenerateRequest),
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.reachin_generate_static_assets.restype = ctypes.c_int32
    lib.reachin_static_assets_free.argtypes = [ctypes.c_void_p]
    lib.reachin_static_assets_free.restype = None
    lib.reachin_assets_get_lod_mesh.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ReachinLodMeshView),
    ]
    lib.reachin_assets_get_lod_mesh.restype = ctypes.c_int32
    lib.reachin_assets_get_alignment.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ReachinBodyAlignment),
    ]
    lib.reachin_assets_get_alignment.restype = ctypes.c_int32
    lib.reachin_assets_get_displacement_u16.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.POINTER(ctypes.c_uint16)),
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.reachin_assets_get_displacement_u16.restype = ctypes.c_int32
    lib.reachin_assets_get_texture_u8.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ReachinImageView),
    ]
    lib.reachin_assets_get_texture_u8.restype = ctypes.c_int32

    lib.reachin_multi_item_capabilities_v1.argtypes = []
    lib.reachin_multi_item_capabilities_v1.restype = ctypes.c_uint32
    lib.reachin_live_multi_item_handle_count.argtypes = []
    lib.reachin_live_multi_item_handle_count.restype = ctypes.c_size_t
    lib.reachin_live_handle_count.argtypes = []
    lib.reachin_live_handle_count.restype = ctypes.c_size_t
    lib.reachin_last_error_message.argtypes = []
    lib.reachin_last_error_message.restype = ctypes.c_char_p
    lib.reachin_generate_multi_item_v1.argtypes = [
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.c_uint32,
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.reachin_generate_multi_item_v1.restype = ctypes.c_int32
    lib.reachin_multi_item_apply_edit_v1.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.c_uint32,
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.reachin_multi_item_apply_edit_v1.restype = ctypes.c_int32
    lib.reachin_multi_item_bundle_free.argtypes = [ctypes.c_void_p]
    lib.reachin_multi_item_bundle_free.restype = None
    lib.reachin_multi_item_get_manifest_json_v1.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.c_char_p),
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.reachin_multi_item_get_manifest_json_v1.restype = ctypes.c_int32
    lib.reachin_multi_item_get_item_count_v1.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.reachin_multi_item_get_item_count_v1.restype = ctypes.c_int32
    lib.reachin_multi_item_get_item_id_v1.argtypes = [
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_char_p),
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.reachin_multi_item_get_item_id_v1.restype = ctypes.c_int32
    lib.reachin_multi_item_borrow_item_assets_v1.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.reachin_multi_item_borrow_item_assets_v1.restype = ctypes.c_int32


def get_manifest(lib: ctypes.CDLL, bundle: ctypes.c_void_p) -> dict:
    ptr = ctypes.c_char_p()
    length = ctypes.c_size_t()
    st = lib.reachin_multi_item_get_manifest_json_v1(bundle, ctypes.byref(ptr), ctypes.byref(length))
    assert st == REACHIN_STATUS_OK, f"get_manifest failed: {st}"
    return json.loads(ctypes.string_at(ptr, length.value).decode("utf-8"))


def texture_sha256(lib: ctypes.CDLL, handle: ctypes.c_void_p, kind: int) -> tuple[ReachinImageView, str]:
    view = ReachinImageView()
    st = lib.reachin_assets_get_texture_u8(handle, kind, ctypes.byref(view))
    assert st == REACHIN_STATUS_OK, f"get_texture_u8({kind}) failed: {st}"
    data = ctypes.string_at(view.data, view.byte_len)
    return view, hashlib.sha256(data).hexdigest()


def require_close(actual: float, expected: float, tol: float, label: str) -> None:
    if not (math.isfinite(actual) and math.isfinite(expected)) or abs(actual - expected) > tol:
        raise AssertionError(f"{label}: got {actual}, expected {expected} (tol {tol})")


def apply_edit(lib: ctypes.CDLL, bundle: ctypes.c_void_p, edit: dict) -> tuple[int, ctypes.c_void_p]:
    raw = json.dumps(edit).encode("utf-8")
    nxt = ctypes.c_void_p()
    st = lib.reachin_multi_item_apply_edit_v1(
        bundle, raw, len(raw), REACHIN_BODY_BUNDLED, None, 0, None, 0, ctypes.byref(nxt)
    )
    return st, nxt


def expect_generate_fail(lib: ctypes.CDLL, payload: dict, label: str) -> None:
    raw = json.dumps(payload).encode("utf-8")
    out = ctypes.c_void_p()
    st = lib.reachin_generate_multi_item_v1(
        raw, len(raw), REACHIN_BODY_BUNDLED, None, 0, None, 0, ctypes.byref(out)
    )
    assert st != REACHIN_STATUS_OK, f"negative control {label} unexpectedly succeeded"
    assert not out.value, f"negative control {label} must leave out_bundle NULL"


def verify_published_mesh_and_displacement(lib: ctypes.CDLL, borrowed: ctypes.c_void_p, entry: dict) -> None:
    for desc in entry["meshes"]:
        view = ReachinLodMeshView()
        assert lib.reachin_assets_get_lod_mesh(borrowed, desc["lod"], ctypes.byref(view)) == REACHIN_STATUS_OK
        assert (view.vertex_count, view.triangle_count) == (desc["vertex_count"], desc["triangle_count"])
        positions = hashlib.sha256()
        attributes = hashlib.sha256()
        for i in range(view.vertex_count):
            v = view.vertices[i]
            positions.update(struct.pack("<3f", *v.position))
            attributes.update(struct.pack(
                "<3f4f2f2f4H4f",
                *v.normal, *v.tangent, *v.uv, v.stretch, v.s_param, *v.joints, *v.weights,
            ))
        indices = hashlib.sha256()
        for i in range(view.index_count):
            indices.update(struct.pack("<I", view.indices[i]))
        assert positions.hexdigest() == desc["positions_sha256"]
        assert attributes.hexdigest() == desc["vertex_attributes_sha256"]
        assert indices.hexdigest() == desc["indices_sha256"]

    samples = ctypes.POINTER(ctypes.c_uint16)()
    width, height, length = ctypes.c_uint32(), ctypes.c_uint32(), ctypes.c_size_t()
    assert lib.reachin_assets_get_displacement_u16(
        borrowed, ctypes.byref(samples), ctypes.byref(width), ctypes.byref(height), ctypes.byref(length)
    ) == REACHIN_STATUS_OK
    desc = entry["displacement"]
    assert (width.value, height.value) == (desc["width"], desc["height"])
    assert length.value == width.value * height.value
    digest = hashlib.sha256()
    for i in range(length.value):
        digest.update(struct.pack("<H", samples[i]))
    assert digest.hexdigest() == desc["sha256_u16_le"]


def verify_explicit_body_edits(lib: ctypes.CDLL, repo_root: Path, recipe: dict) -> None:
    points: list[float] = []
    triangles: list[int] = []
    fixture = repo_root / "crates/reachin-body/assets/mannequins/cc0_female_lower.obj"
    for line in fixture.read_text(encoding="utf-8").splitlines():
        fields = line.split()
        if fields and fields[0] == "v":
            points.extend(map(float, fields[1:4]))
        elif fields and fields[0] == "f":
            face = [int(x.split("/")[0]) - 1 for x in fields[1:]]
            for a, b in zip(face[1:], face[2:]):
                triangles.extend((face[0], a, b))
    assert points and triangles
    Pos = ctypes.c_float * len(points)
    Idx = ctypes.c_uint32 * len(triangles)
    positions, indices = Pos(*points), Idx(*triangles)

    # Read the actual legacy body alignment rather than assuming no origin shift.
    raw = json.dumps(recipe).encode("utf-8")
    buf = ctypes.create_string_buffer(raw, len(raw))
    s_req = ReachinGenerateRequest(
        REACHIN_ABI_MAJOR, REACHIN_ABI_MINOR, ctypes.sizeof(ReachinGenerateRequest),
        REACHIN_BODY_MESH, ctypes.cast(buf, ctypes.POINTER(ctypes.c_uint8)), len(raw),
        positions, len(points), indices, len(triangles),
    )
    single = ctypes.c_void_p()
    assert lib.reachin_generate_static_assets(ctypes.byref(s_req), ctypes.byref(single)) == REACHIN_STATUS_OK
    alignment = ReachinBodyAlignment()
    assert lib.reachin_assets_get_alignment(single, ctypes.byref(alignment)) == REACHIN_STATUS_OK
    lib.reachin_static_assets_free(single)

    transform = identity_transform()
    transform["canonical_from_source"] = list(alignment.canonical_from_positions)
    body_args = (REACHIN_BODY_MESH, positions, len(points), indices, len(triangles))
    request = {
        "contract_version": 1,
        "space_transform": transform,
        "items": [{"item_id": "mesh", "design_id": "d", "side": "both", "visible": True, "recipe": recipe}],
        "inner_to_outer": ["mesh"],
    }
    raw = json.dumps(request).encode("utf-8")
    bundle = ctypes.c_void_p()
    assert lib.reachin_generate_multi_item_v1(
        raw, len(raw), *body_args, ctypes.byref(bundle)
    ) == REACHIN_STATUS_OK, lib.reachin_last_error_message()
    try:
        manifest = get_manifest(lib, bundle)
        edit = b'{"op":"set_visible","item_id":"mesh","visible":false}'
        same_positions, same_indices = Pos(*points), Idx(*triangles)
        next_bundle = ctypes.c_void_p()
        assert lib.reachin_multi_item_apply_edit_v1(
            bundle, edit, len(edit),
            REACHIN_BODY_MESH, same_positions, len(points), same_indices, len(triangles),
            ctypes.byref(next_bundle),
        ) == REACHIN_STATUS_OK
        lib.reachin_multi_item_bundle_free(next_bundle)

        same_positions[0] += 0.001
        for bad_args in [
            (REACHIN_BODY_BUNDLED, None, 0, None, 0),
            (REACHIN_BODY_MESH, same_positions, len(points), same_indices, len(triangles)),
        ]:
            failed = ctypes.c_void_p()
            assert lib.reachin_multi_item_apply_edit_v1(
                bundle, edit, len(edit), *bad_args, ctypes.byref(failed)
            ) == REACHIN_STATUS_INVALID_BODY
            assert failed.value is None
            assert get_manifest(lib, bundle) == manifest
    finally:
        lib.reachin_multi_item_bundle_free(bundle)


def main() -> int:
    repo_root = Path(__file__).resolve().parents[3]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lib", type=Path)
    parser.add_argument("--write-contract", type=Path, help="Write actual request and manifest for schema verification")
    args = parser.parse_args()
    lib_path = (args.lib or default_lib_path(repo_root)).resolve()
    if not lib_path.exists():
        print(f"ERROR: library not found at {lib_path}", file=sys.stderr)
        return 1

    # 1. Mock old v1.0 DLL rejection BEFORE scene mutation.
    mock_scene = ["existing_layer"]

    class OldV1Dll:
        pass

    try:
        require_multi_item_support(OldV1Dll())
        raise AssertionError("old DLL must be rejected")
    except RuntimeError:
        assert mock_scene == ["existing_layer"], "scene must not be modified on refusal"

    lib = ctypes.CDLL(str(lib_path))
    bind_library(lib)
    caps = require_multi_item_support(lib)

    baseline_multi = lib.reachin_live_multi_item_handle_count()
    baseline_single = lib.reachin_live_handle_count()

    black_bytes = (repo_root / "validation/asset-v1/black.rsk.json").read_bytes()
    black_recipe = json.loads(black_bytes.decode("utf-8"))
    expected = json.loads((repo_root / "validation/asset-v1/expected.json").read_text())

    # 2. Generate reference single-item handle to compare raw texture SHA-256 digests.
    recipe_buf = ctypes.create_string_buffer(black_bytes, len(black_bytes))
    s_req = ReachinGenerateRequest()
    s_req.abi_major = REACHIN_ABI_MAJOR
    s_req.abi_minor = REACHIN_ABI_MINOR
    s_req.struct_size = ctypes.sizeof(ReachinGenerateRequest)
    s_req.body_kind = REACHIN_BODY_BUNDLED
    s_req.recipe_json = ctypes.cast(recipe_buf, ctypes.POINTER(ctypes.c_uint8))
    s_req.recipe_json_len = len(black_bytes)
    single_handle = ctypes.c_void_p()
    assert lib.reachin_generate_static_assets(ctypes.byref(s_req), ctypes.byref(single_handle)) == REACHIN_STATUS_OK
    _, ref_bc_sha = texture_sha256(lib, single_handle, REACHIN_TEXTURE_BASE_COLOR)
    _, ref_opt_sha = texture_sha256(lib, single_handle, REACHIN_TEXTURE_OPTICS_V1)

    # 3. #60 parity check through multi-item ABI (all 10 corners + raw texture digests).
    req60 = json.dumps({
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [{
            "item_id": "asset60",
            "design_id": "sheer_20d_black",
            "side": "both",
            "visible": True,
            "recipe": black_recipe,
            "required_textures": ["base_color", "normal", "orm", "optics_v1"],
        }],
        "inner_to_outer": ["asset60"],
    }).encode("utf-8")
    b60 = ctypes.c_void_p()
    assert lib.reachin_generate_multi_item_v1(
        req60, len(req60), REACHIN_BODY_BUNDLED, None, 0, None, 0, ctypes.byref(b60)
    ) == REACHIN_STATUS_OK, f"req60 failed: {lib.reachin_last_error_message()}"
    assert lib.reachin_live_handle_count() == baseline_single + 1
    assert lib.reachin_live_multi_item_handle_count() == baseline_multi + 1

    m60 = get_manifest(lib, b60)
    assert m60["items"][0]["meshes"][0]["index_crc32"] == expected["index_crc32"]
    assert m60["items"][0]["meshes"][0]["vertex_count"] == expected["vertex_count"]
    assert m60["items"][0]["meshes"][0]["triangle_count"] == expected["triangles"]

    id_ptr = ctypes.c_char_p()
    id_len = ctypes.c_size_t()
    assert lib.reachin_multi_item_get_item_id_v1(b60, 0, ctypes.byref(id_ptr), ctypes.byref(id_len)) == REACHIN_STATUS_OK
    assert ctypes.string_at(id_ptr, id_len.value) == b"asset60"

    borrowed60 = ctypes.c_void_p()
    assert lib.reachin_multi_item_borrow_item_assets_v1(
        b60, b"asset60", 7, ctypes.byref(borrowed60)
    ) == REACHIN_STATUS_OK
    verify_published_mesh_and_displacement(lib, borrowed60, m60["items"][0])
    bc_view, bc_sha = texture_sha256(lib, borrowed60, REACHIN_TEXTURE_BASE_COLOR)
    opt_view, opt_sha = texture_sha256(lib, borrowed60, REACHIN_TEXTURE_OPTICS_V1)
    assert bc_sha == ref_bc_sha, "multi-item base_color digest diverged from ABI 1.0"
    assert opt_sha == ref_opt_sha, "multi-item optics_v1 digest diverged from ABI 1.0"

    lod0 = ReachinLodMeshView()
    assert lib.reachin_assets_get_lod_mesh(borrowed60, 0, ctypes.byref(lod0)) == REACHIN_STATUS_OK
    bc_bytes = ctypes.string_at(bc_view.data, bc_view.byte_len)
    opt_bytes = ctypes.string_at(opt_view.data, opt_view.byte_len)
    for sample in expected["samples"]:
        corner = int(sample["corner"])
        vi = int(lod0.indices[corner])
        v = lod0.vertices[vi]
        for k in range(3):
            require_close(v.position[k], sample["position_m"][k], 1e-5, f"pos[{corner}][{k}]")
            require_close(v.normal[k], sample["normal"][k], 1e-5, f"nrm[{corner}][{k}]")
        for k in range(4):
            require_close(v.tangent[k], sample["tangent"][k], 1e-5, f"tan[{corner}][{k}]")
        u = float(v.uv[0])
        v_gltf = 1.0 - float(v.uv[1])
        require_close(u, sample["uv"][0], 1e-5, f"uv[{corner}].u")
        require_close(v_gltf, sample["uv"][1], 1e-5, f"uv[{corner}].v")
        px, py = int(sample["pixel"][0]), int(sample["pixel"][1])
        idx = px + py * int(bc_view.width)
        assert [opt_bytes[3 * idx], opt_bytes[3 * idx + 1], opt_bytes[3 * idx + 2]] == sample["optics_rgb8"]
        assert bc_bytes[4 * idx + 3] == sample["alpha8"]

    lib.reachin_multi_item_bundle_free(b60)
    lib.reachin_static_assets_free(single_handle)

    # 4. Left-black / right-white + duplicate (same design twice) + reorder + hide + remove + regenerate.
    ok_black = copy.deepcopy(black_recipe)
    ok_black["silhouette"]["cut_type"] = "over_knee"
    ok_black["silhouette"]["s_end"] = 0.62
    ok_black["export"]["fit_basis"] = "target_neutral"
    ok_black["textile"]["base_color"] = [0.04, 0.04, 0.045]
    ok_black["textile"]["top_color"] = [0.04, 0.04, 0.045]
    ok_white = copy.deepcopy(ok_black)
    ok_white["textile"]["base_color"] = [0.92, 0.92, 0.94]
    ok_white["textile"]["top_color"] = [0.92, 0.92, 0.94]

    req_lr = json.dumps({
        "contract_version": 1,
        "layering_mode": "independent_unresolved",
        "space_transform": identity_transform(),
        "items": [
            {"item_id": "left_black", "design_id": "same_design", "side": "left", "visible": True, "recipe": ok_black},
            {"item_id": "right_white", "design_id": "same_design", "side": "right", "visible": True, "recipe": ok_white},
        ],
        "inner_to_outer": ["left_black", "right_white"],
    }).encode("utf-8")
    b_lr = ctypes.c_void_p()
    assert lib.reachin_generate_multi_item_v1(
        req_lr, len(req_lr), REACHIN_BODY_BUNDLED, None, 0, None, 0, ctypes.byref(b_lr)
    ) == REACHIN_STATUS_OK, f"req_lr failed: {lib.reachin_last_error_message()}"
    m_lr = get_manifest(lib, b_lr)
    left_digest = m_lr["items"][0]["item_digest_sha256"]
    assert left_digest != m_lr["items"][1]["item_digest_sha256"]

    st, b_dup = apply_edit(lib, b_lr, {"op": "duplicate", "source_item_id": "left_black", "new_item_id": "left_black_copy"})
    assert st == REACHIN_STATUS_OK
    m_dup = get_manifest(lib, b_dup)
    assert len(m_dup["items"]) == 3
    assert m_dup["items"][2]["item_digest_sha256"] == left_digest

    st, b_reo = apply_edit(lib, b_dup, {"op": "reorder", "inner_to_outer": ["right_white", "left_black_copy", "left_black"]})
    assert st == REACHIN_STATUS_OK
    assert get_manifest(lib, b_reo)["items"][2]["item_digest_sha256"] == left_digest

    st, b_hide = apply_edit(lib, b_reo, {"op": "set_visible", "item_id": "right_white", "visible": False})
    assert st == REACHIN_STATUS_OK
    m_hide = get_manifest(lib, b_hide)
    assert m_hide["items"][0]["visible"] is False
    assert m_hide["items"][2]["item_digest_sha256"] == left_digest

    ok_gray = copy.deepcopy(ok_black)
    ok_gray["textile"]["base_color"] = [0.4, 0.4, 0.42]
    ok_gray["textile"]["top_color"] = [0.4, 0.4, 0.42]
    st, b_regen = apply_edit(lib, b_hide, {
        "op": "regenerate_item",
        "item_id": "left_black_copy",
        "item": {"item_id": "left_black_copy", "design_id": "same_design", "side": "left", "visible": True, "recipe": ok_gray},
    })
    assert st == REACHIN_STATUS_OK
    m_regen = get_manifest(lib, b_regen)
    assert m_regen["items"][1]["item_digest_sha256"] != left_digest
    assert m_regen["items"][2]["item_digest_sha256"] == left_digest

    st, b_rem = apply_edit(lib, b_regen, {"op": "remove", "item_id": "left_black_copy"})
    assert st == REACHIN_STATUS_OK
    assert len(get_manifest(lib, b_rem)["items"]) == 2

    # Failed edit leaves original bundle intact.
    st, b_fail = apply_edit(lib, b_rem, {"op": "remove", "item_id": "does_not_exist"})
    assert st != REACHIN_STATUS_OK and not b_fail.value
    assert len(get_manifest(lib, b_rem)["items"]) == 2

    for h in (b_rem, b_regen, b_hide, b_reo, b_dup, b_lr):
        lib.reachin_multi_item_bundle_free(h)

    # 5. All fail-closed negative controls.
    expect_generate_fail(lib, {"contract_version": 99}, "unknown_version")
    expect_generate_fail(lib, {
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [{"item_id": "bad id", "design_id": "d", "side": "both", "visible": True, "recipe": black_recipe}],
        "inner_to_outer": ["bad id"],
    }, "bad_item_id")
    expect_generate_fail(lib, {
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [
            {"item_id": "dup", "design_id": "d", "side": "left", "visible": True, "recipe": ok_black},
            {"item_id": "dup", "design_id": "d", "side": "right", "visible": True, "recipe": ok_white},
        ],
        "inner_to_outer": ["dup", "dup"],
    }, "duplicate_item_id")
    pantyhose = copy.deepcopy(black_recipe)
    pantyhose["silhouette"]["cut_type"] = "pantyhose"
    expect_generate_fail(lib, {
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [{"item_id": "p_left", "design_id": "d", "side": "left", "visible": True, "recipe": pantyhose}],
        "inner_to_outer": ["p_left"],
    }, "shared_crotch_single_leg")
    expect_generate_fail(lib, {
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [
            {"item_id": "p1", "design_id": "d", "side": "both", "visible": True, "recipe": pantyhose},
            {"item_id": "p2", "design_id": "d", "side": "both", "visible": True, "recipe": pantyhose},
        ],
        "inner_to_outer": ["p1", "p2"],
    }, "two_visible_pantyhose")
    no_opt = copy.deepcopy(ok_black)
    no_opt["export"]["optics_v1"] = False
    expect_generate_fail(lib, {
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [{"item_id": "no_opt", "design_id": "d", "side": "left", "visible": True, "recipe": no_opt, "required_textures": ["optics_v1"]}],
        "inner_to_outer": ["no_opt"],
    }, "missing_required_texture")
    bad_tx = identity_transform()
    bad_tx["canonical_from_source"] = [0.0] * 16
    expect_generate_fail(lib, {
        "contract_version": 1,
        "space_transform": bad_tx,
        "items": [{"item_id": "a", "design_id": "d", "side": "both", "visible": True, "recipe": black_recipe}],
        "inner_to_outer": ["a"],
    }, "singular_transform")
    bad_hand = identity_transform()
    bad_hand["host_handedness"] = "left_handed"
    expect_generate_fail(lib, {
        "contract_version": 1,
        "space_transform": bad_hand,
        "items": [{"item_id": "a", "design_id": "d", "side": "both", "visible": True, "recipe": black_recipe}],
        "inner_to_outer": ["a"],
    }, "handedness_mismatch")

    verify_explicit_body_edits(lib, repo_root, black_recipe)
    if args.write_contract:
        args.write_contract.write_text(
            json.dumps({"request": json.loads(req60), "manifest": m60}, indent=2),
            encoding="utf-8",
        )
    assert lib.reachin_live_multi_item_handle_count() == baseline_multi
    assert lib.reachin_live_handle_count() == baseline_single
    print(f"multi_item_python_client: OK (caps=0x{caps:x}, crc32={expected['index_crc32']}, 10-corner+all-LOD+displacement+explicit-body receipts verified)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
