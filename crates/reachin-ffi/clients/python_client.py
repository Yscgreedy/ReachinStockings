#!/usr/bin/env python3
"""Minimal pure-stdlib Python ctypes client for reachin_ffi C ABI v1.0.0."""

from __future__ import annotations

import argparse
import ctypes
import json
import math
import os
import platform
import struct
import sys
import zlib
from pathlib import Path

REACHIN_ABI_MAJOR = 1
REACHIN_ABI_MINOR = 0

REACHIN_STATUS_OK = 0
REACHIN_STATUS_INVALID_ARGUMENT = 1
REACHIN_STATUS_INCOMPATIBLE_VERSION = 2
REACHIN_STATUS_INVALID_RECIPE = 3
REACHIN_STATUS_INVALID_BODY = 4
REACHIN_STATUS_OUT_OF_RANGE = 6
REACHIN_STATUS_NOT_AVAILABLE = 7

REACHIN_CAP_BUNDLED_BODY = 1 << 0
REACHIN_CAP_EXPLICIT_BODY = 1 << 1
REACHIN_CAP_OPTICS_V1 = 1 << 2
REACHIN_CAP_FILAMENT_PROBE = 1 << 3

REACHIN_RESULT_HAS_OPTICS_V1 = 1 << 0
REACHIN_LOD_HAS_TANGENTS = 1 << 0
REACHIN_LOD_TOPOLOGY_MATCHES = 1 << 1

REACHIN_BODY_BUNDLED = 0
REACHIN_BODY_MESH = 1

REACHIN_TEXTURE_BASE_COLOR = 0
REACHIN_TEXTURE_OPTICS_V1 = 6

CORNERS = (
    ("ankle", "negative_x", 2071),
    ("ankle", "positive_x", 6812),
    ("calf", "negative_x", 1660),
    ("calf", "positive_x", 6203),
    ("knee", "negative_x", 1335),
    ("knee", "positive_x", 5874),
    ("thigh", "negative_x", 424),
    ("thigh", "positive_x", 4967),
    ("welt", "negative_x", 180),
    ("welt", "positive_x", 4719),
)


class ReachinAbiVersion(ctypes.Structure):
    _fields_ = [
        ("abi_major", ctypes.c_uint32),
        ("abi_minor", ctypes.c_uint32),
        ("abi_patch", ctypes.c_uint32),
        ("capabilities", ctypes.c_uint32),
        ("core_version", ctypes.c_char_p),
        ("recipe_schema_version", ctypes.c_char_p),
    ]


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


class ReachinAssetsInfo(ctypes.Structure):
    _fields_ = [
        ("lod_count", ctypes.c_uint32),
        ("result_flags", ctypes.c_uint32),
        ("topology_warning_count", ctypes.c_uint32),
        ("tangent_warning_count", ctypes.c_uint32),
        ("texture_resolution", ctypes.c_uint32),
        ("micro_detail_resolution", ctypes.c_uint32),
        ("optics_v1_width", ctypes.c_uint32),
        ("optics_v1_height", ctypes.c_uint32),
        ("displacement_width", ctypes.c_uint32),
        ("displacement_height", ctypes.c_uint32),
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


class ReachinStockingOpticalExt(ctypes.Structure):
    _fields_ = [
        ("denier", ctypes.c_float),
        ("stretch_power", ctypes.c_float),
        ("fresnel_beta", ctypes.c_float),
        ("absorption_k", ctypes.c_float),
    ]


class ReachinOpenPbrSurface(ctypes.Structure):
    _fields_ = [
        ("base_weight", ctypes.c_float),
        ("base_color", ctypes.c_float * 3),
        ("base_diffuse_roughness", ctypes.c_float),
        ("base_metalness", ctypes.c_float),
        ("specular_weight", ctypes.c_float),
        ("specular_color", ctypes.c_float * 3),
        ("specular_roughness", ctypes.c_float),
        ("specular_roughness_anisotropy", ctypes.c_float),
        ("specular_ior", ctypes.c_float),
        ("coat_weight", ctypes.c_float),
        ("coat_color", ctypes.c_float * 3),
        ("coat_roughness", ctypes.c_float),
        ("coat_roughness_anisotropy", ctypes.c_float),
        ("coat_ior", ctypes.c_float),
        ("coat_darkening", ctypes.c_float),
        ("fuzz_weight", ctypes.c_float),
        ("fuzz_color", ctypes.c_float * 3),
        ("fuzz_roughness", ctypes.c_float),
        ("geometry_thin_walled", ctypes.c_uint32),
        ("geometry_opacity", ctypes.c_float),
        ("stocking_ext", ReachinStockingOpticalExt),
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


class ReachinFilamentInput(ctypes.Structure):
    _fields_ = [
        ("coverage", ctypes.c_float),
        ("beer_normal", ctypes.c_float),
        ("ior", ctypes.c_float),
        ("roughness", ctypes.c_float),
        ("spread", ctypes.c_float),
        ("axis_rad", ctypes.c_float),
        ("has_axis", ctypes.c_uint32),
    ]


class ReachinFilamentResponse(ctypes.Structure):
    _fields_ = [
        ("hole", ctypes.c_float),
        ("yarn", ctypes.c_float),
        ("reflected", ctypes.c_float),
        ("residual", ctypes.c_float),
        ("directional", ctypes.c_float),
        ("has_directional", ctypes.c_uint32),
    ]


def default_lib_path(repo_root: Path) -> Path:
    env = os.environ.get("REACHIN_FFI_LIB")
    if env:
        return Path(env)
    sysname = platform.system()
    if sysname == "Darwin":
        name = "libreachin_ffi.dylib"
    elif sysname == "Windows":
        name = "reachin_ffi.dll"
    else:
        name = "libreachin_ffi.so"
    for profile in ("release", "debug"):
        cand = repo_root / "target" / profile / name
        if cand.exists():
            return cand
    return repo_root / "target" / "release" / name


def bind_library(lib_path: Path) -> ctypes.CDLL:
    lib = ctypes.CDLL(str(lib_path))
    lib.reachin_abi_version.argtypes = []
    lib.reachin_abi_version.restype = ReachinAbiVersion
    lib.reachin_abi_is_compatible.argtypes = [ctypes.c_uint32, ctypes.c_uint32]
    lib.reachin_abi_is_compatible.restype = ctypes.c_bool
    lib.reachin_last_error_message.argtypes = []
    lib.reachin_last_error_message.restype = ctypes.c_char_p
    lib.reachin_last_error_len.argtypes = []
    lib.reachin_last_error_len.restype = ctypes.c_size_t
    lib.reachin_clear_last_error.argtypes = []
    lib.reachin_clear_last_error.restype = None
    lib.reachin_live_handle_count.argtypes = []
    lib.reachin_live_handle_count.restype = ctypes.c_size_t

    lib.reachin_generate_static_assets.argtypes = [
        ctypes.POINTER(ReachinGenerateRequest),
        ctypes.POINTER(ctypes.c_void_p),
    ]
    lib.reachin_generate_static_assets.restype = ctypes.c_int32
    lib.reachin_static_assets_free.argtypes = [ctypes.c_void_p]
    lib.reachin_static_assets_free.restype = None
    lib.reachin_assets_get_info.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ReachinAssetsInfo),
    ]
    lib.reachin_assets_get_info.restype = ctypes.c_int32
    lib.reachin_assets_get_lod_mesh.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ReachinLodMeshView),
    ]
    lib.reachin_assets_get_lod_mesh.restype = ctypes.c_int32
    lib.reachin_assets_get_material.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ReachinOpenPbrSurface),
    ]
    lib.reachin_assets_get_material.restype = ctypes.c_int32
    lib.reachin_assets_get_texture_u8.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ReachinImageView),
    ]
    lib.reachin_assets_get_texture_u8.restype = ctypes.c_int32
    lib.reachin_eval_opacity_v1.argtypes = [
        ctypes.POINTER(ctypes.c_float),
        ctypes.c_float,
        ctypes.c_float,
        ctypes.c_float,
        ctypes.POINTER(ctypes.c_float),
    ]
    lib.reachin_eval_opacity_v1.restype = ctypes.c_int32
    lib.reachin_filament_from_v1_rgb8.argtypes = [
        ctypes.POINTER(ctypes.c_uint8),
        ctypes.c_float,
        ctypes.c_float,
        ctypes.c_float,
        ctypes.c_uint32,
        ctypes.c_float,
        ctypes.POINTER(ReachinFilamentInput),
    ]
    lib.reachin_filament_from_v1_rgb8.restype = ctypes.c_int32
    lib.reachin_sample_filament.argtypes = [
        ctypes.POINTER(ReachinFilamentInput),
        ctypes.POINTER(ctypes.c_float),
        ctypes.POINTER(ctypes.c_float),
        ctypes.POINTER(ReachinFilamentResponse),
    ]
    lib.reachin_sample_filament.restype = ctypes.c_int32
    return lib


def require_close(actual: float, expected: float, tol: float, label: str) -> None:
    if not (math.isfinite(actual) and math.isfinite(expected)) or abs(actual - expected) > tol:
        raise AssertionError(f"{label}: got {actual}, expected {expected} (tol {tol})")


def make_bundled_req(recipe_buf: ctypes.Array) -> ReachinGenerateRequest:
    req = ReachinGenerateRequest()
    req.abi_major = REACHIN_ABI_MAJOR
    req.abi_minor = REACHIN_ABI_MINOR
    req.struct_size = ctypes.sizeof(ReachinGenerateRequest)
    req.body_kind = REACHIN_BODY_BUNDLED
    req.recipe_json = ctypes.cast(recipe_buf, ctypes.POINTER(ctypes.c_uint8))
    req.recipe_json_len = len(recipe_buf)
    return req


def run_negative_and_lifecycle_tests(lib: ctypes.CDLL, recipe_bytes: bytes) -> None:
    baseline = lib.reachin_live_handle_count()
    out = ctypes.c_void_p()

    assert lib.reachin_generate_static_assets(None, ctypes.byref(out)) == REACHIN_STATUS_INVALID_ARGUMENT
    assert lib.reachin_generate_static_assets(None, None) == REACHIN_STATUS_INVALID_ARGUMENT

    recipe_buf = (ctypes.c_uint8 * len(recipe_bytes)).from_buffer_copy(recipe_bytes)

    bad_major = make_bundled_req(recipe_buf)
    bad_major.abi_major = 2
    assert (
        lib.reachin_generate_static_assets(ctypes.byref(bad_major), ctypes.byref(out))
        == REACHIN_STATUS_INCOMPATIBLE_VERSION
    )
    assert not out.value

    bad_minor = make_bundled_req(recipe_buf)
    bad_minor.abi_minor = 99
    assert (
        lib.reachin_generate_static_assets(ctypes.byref(bad_minor), ctypes.byref(out))
        == REACHIN_STATUS_INCOMPATIBLE_VERSION
    )

    bad_size = make_bundled_req(recipe_buf)
    bad_size.struct_size -= 4
    assert (
        lib.reachin_generate_static_assets(ctypes.byref(bad_size), ctypes.byref(out))
        == REACHIN_STATUS_INVALID_ARGUMENT
    )

    empty_req = ReachinGenerateRequest(
        abi_major=REACHIN_ABI_MAJOR,
        abi_minor=REACHIN_ABI_MINOR,
        struct_size=ctypes.sizeof(ReachinGenerateRequest),
        body_kind=REACHIN_BODY_BUNDLED,
    )
    assert (
        lib.reachin_generate_static_assets(ctypes.byref(empty_req), ctypes.byref(out))
        == REACHIN_STATUS_INVALID_ARGUMENT
    )

    bad_json = b"{broken"
    bad_json_buf = (ctypes.c_uint8 * len(bad_json)).from_buffer_copy(bad_json)
    bad_json_req = make_bundled_req(bad_json_buf)
    assert (
        lib.reachin_generate_static_assets(ctypes.byref(bad_json_req), ctypes.byref(out))
        == REACHIN_STATUS_INVALID_RECIPE
    )

    tri_pos = (ctypes.c_float * 9)(0, 0, 0, 1, 0, 0, 0, 1, 0)
    tri_idx = (ctypes.c_uint32 * 3)(0, 1, 2)
    empty_mesh = make_bundled_req(recipe_buf)
    empty_mesh.body_kind = REACHIN_BODY_MESH
    assert (
        lib.reachin_generate_static_assets(ctypes.byref(empty_mesh), ctypes.byref(out))
        == REACHIN_STATUS_INVALID_BODY
    )

    bad_len = make_bundled_req(recipe_buf)
    bad_len.body_kind = REACHIN_BODY_MESH
    bad_len.body_positions = ctypes.cast(tri_pos, ctypes.POINTER(ctypes.c_float))
    bad_len.body_position_floats = 5
    bad_len.body_indices = ctypes.cast(tri_idx, ctypes.POINTER(ctypes.c_uint32))
    bad_len.body_index_count = 3
    assert (
        lib.reachin_generate_static_assets(ctypes.byref(bad_len), ctypes.byref(out))
        == REACHIN_STATUS_INVALID_ARGUMENT
    )

    assert lib.reachin_last_error_len() > 0

    ok_req = make_bundled_req(recipe_buf)
    for _ in range(3):
        h1 = ctypes.c_void_p()
        h2 = ctypes.c_void_p()
        assert (
            lib.reachin_generate_static_assets(ctypes.byref(ok_req), ctypes.byref(h1))
            == REACHIN_STATUS_OK
        ), lib.reachin_last_error_message()
        assert lib.reachin_last_error_len() == 0
        assert (
            lib.reachin_generate_static_assets(ctypes.byref(ok_req), ctypes.byref(h2))
            == REACHIN_STATUS_OK
        ), lib.reachin_last_error_message()
        assert lib.reachin_live_handle_count() == baseline + 2
        lib.reachin_static_assets_free(h1)
        lib.reachin_static_assets_free(h2)
        assert lib.reachin_live_handle_count() == baseline
    lib.reachin_static_assets_free(None)
    assert lib.reachin_live_handle_count() == baseline


def main() -> int:
    repo_root = Path(__file__).resolve().parents[3]
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", type=Path, default=default_lib_path(repo_root))
    parser.add_argument(
        "--fixture", type=Path, default=repo_root / "validation/asset-v1/black.rsk.json"
    )
    parser.add_argument(
        "--expected", type=Path, default=repo_root / "validation/asset-v1/expected.json"
    )
    parser.add_argument("--write-report", type=Path, default=None)
    args = parser.parse_args()

    assert ctypes.sizeof(ReachinVertex) == 80
    lib = bind_library(args.lib)

    ver = lib.reachin_abi_version()
    assert (ver.abi_major, ver.abi_minor) == (1, 0)
    assert lib.reachin_abi_is_compatible(1, 0)
    assert not lib.reachin_abi_is_compatible(2, 0)
    assert ver.capabilities & REACHIN_CAP_BUNDLED_BODY
    assert ver.capabilities & REACHIN_CAP_EXPLICIT_BODY
    assert ver.capabilities & REACHIN_CAP_OPTICS_V1
    assert ver.capabilities & REACHIN_CAP_FILAMENT_PROBE

    recipe_bytes = args.fixture.read_bytes()
    expected = json.loads(args.expected.read_text(encoding="utf-8"))
    run_negative_and_lifecycle_tests(lib, recipe_bytes)

    recipe_buf = (ctypes.c_uint8 * len(recipe_bytes)).from_buffer_copy(recipe_bytes)
    req = make_bundled_req(recipe_buf)
    handle = ctypes.c_void_p()
    rc = lib.reachin_generate_static_assets(ctypes.byref(req), ctypes.byref(handle))
    assert rc == REACHIN_STATUS_OK, lib.reachin_last_error_message()

    try:
        info = ReachinAssetsInfo()
        assert lib.reachin_assets_get_info(handle, ctypes.byref(info)) == REACHIN_STATUS_OK
        assert info.lod_count == 3
        assert info.texture_resolution == 512
        assert info.result_flags & REACHIN_RESULT_HAS_OPTICS_V1

        lod0 = ReachinLodMeshView()
        assert lib.reachin_assets_get_lod_mesh(handle, 0, ctypes.byref(lod0)) == REACHIN_STATUS_OK
        assert lod0.flags & REACHIN_LOD_HAS_TANGENTS
        assert lod0.flags & REACHIN_LOD_TOPOLOGY_MATCHES
        assert lod0.vertex_count == expected["vertex_count"]
        assert lod0.triangle_count == expected["triangles"]
        pieces = [lod0.piece_triangles[i] for i in range(lod0.piece_count)]
        assert pieces == expected["piece_triangles"]

        idx_bytes = b"".join(struct.pack("<I", lod0.indices[i]) for i in range(lod0.index_count))
        crc_hex = f"{zlib.crc32(idx_bytes) & 0xFFFFFFFF:08x}"
        assert crc_hex == expected["index_crc32"], f"{crc_hex} != {expected['index_crc32']}"

        mat = ReachinOpenPbrSurface()
        assert lib.reachin_assets_get_material(handle, ctypes.byref(mat)) == REACHIN_STATUS_OK
        em = expected["material"]
        require_close(mat.coat_weight, em["glb_coat"], 1e-6, "glb_coat")
        require_close(mat.specular_roughness_anisotropy, em["glb_anisotropy"], 1e-6, "glb_anisotropy")
        for i in range(3):
            require_close(mat.fuzz_color[i], em["glb_sheen"][i], 1e-6, f"glb_sheen[{i}]")
        require_close(mat.specular_ior, em["specular_ior"], 1e-6, "specular_ior")
        require_close(mat.specular_roughness, em["specular_roughness"], 1e-6, "specular_roughness")
        require_close(mat.stocking_ext.denier, em["denier"], 1e-6, "denier")
        require_close(mat.stocking_ext.stretch_power, em["stretch_power"], 1e-6, "stretch_power")
        require_close(mat.stocking_ext.fresnel_beta, em["fresnel_beta"], 1e-6, "fresnel_beta")
        require_close(mat.stocking_ext.absorption_k, em["absorption_k"], 1e-6, "absorption_k")

        base_tex = ReachinImageView()
        opt_tex = ReachinImageView()
        assert (
            lib.reachin_assets_get_texture_u8(handle, REACHIN_TEXTURE_BASE_COLOR, ctypes.byref(base_tex))
            == REACHIN_STATUS_OK
        )
        assert (
            lib.reachin_assets_get_texture_u8(handle, REACHIN_TEXTURE_OPTICS_V1, ctypes.byref(opt_tex))
            == REACHIN_STATUS_OK
        )

        samples_out = []
        for spec, es in zip(CORNERS, expected["samples"]):
            region, side, corner = spec
            v = lod0.vertices[lod0.indices[corner]]
            pos = [float(v.position[i]) for i in range(3)]
            nrm = [float(v.normal[i]) for i in range(3)]
            tan = [float(v.tangent[i]) for i in range(4)]
            uv = [float(v.uv[0]), float(1.0 - v.uv[1])]
            for i in range(3):
                require_close(pos[i], es["position_m"][i], 1e-5, f"{region}.{side}.pos[{i}]")
                require_close(nrm[i], es["normal"][i], 1e-4, f"{region}.{side}.nrm[{i}]")
            for i in range(4):
                require_close(tan[i], es["tangent"][i], 1e-4, f"{region}.{side}.tan[{i}]")
            for i in range(2):
                require_close(uv[i], es["uv"][i], 1e-6, f"{region}.{side}.uv[{i}]")

            px = min(int(math.floor((uv[0] % 1.0) * base_tex.width)), base_tex.width - 1)
            py = max(0, min(int(math.floor(uv[1] * base_tex.height)), base_tex.height - 1))
            assert [px, py] == es["pixel"]
            idx = px + py * base_tex.width
            rgb8 = [int(opt_tex.data[3 * idx + c]) for c in range(3)]
            alpha8 = int(base_tex.data[4 * idx + 3])
            assert abs(alpha8 - es["alpha8"]) <= 1
            for c in range(3):
                assert abs(rgb8[c] - es["optics_rgb8"][c]) <= 1

            samples_out.append(
                {
                    "region": region,
                    "side": side,
                    "corner": corner,
                    "position_m": pos,
                    "normal": nrm,
                    "tangent": tan,
                    "uv": uv,
                    "pixel": [px, py],
                    "optics_rgb8": rgb8,
                    "alpha8": alpha8,
                }
            )

        # #62 Optical sampling check on calf pixel (223, 405)
        calf_idx = 223 + 405 * 512
        calf_rgb8 = (ctypes.c_uint8 * 3)(
            opt_tex.data[3 * calf_idx],
            opt_tex.data[3 * calf_idx + 1],
            opt_tex.data[3 * calf_idx + 2],
        )
        calf_rgb_f = (ctypes.c_float * 3)(*(b / 255.0 for b in calf_rgb8))
        alpha_f = base_tex.data[4 * calf_idx + 3] / 255.0
        opacity = ctypes.c_float()
        assert (
            lib.reachin_eval_opacity_v1(
                calf_rgb_f, alpha_f, 1.0, mat.stocking_ext.fresnel_beta, ctypes.byref(opacity)
            )
            == REACHIN_STATUS_OK
        )
        require_close(opacity.value, alpha_f, 1.0 / 255.0 + 1e-6, "calf normal opacity")

        fil_in = ReachinFilamentInput()
        assert (
            lib.reachin_filament_from_v1_rgb8(
                calf_rgb8,
                mat.specular_ior,
                mat.specular_roughness,
                0.048,
                1,
                0.0,
                ctypes.byref(fil_in),
            )
            == REACHIN_STATUS_OK
        )
        view = (ctypes.c_float * 3)(-0.5, 0.0, math.sqrt(0.75))
        light = (ctypes.c_float * 3)(0.5, 0.0, math.sqrt(0.75))
        resp = ReachinFilamentResponse()
        assert (
            lib.reachin_sample_filament(
                ctypes.byref(fil_in), view, light, ctypes.byref(resp)
            )
            == REACHIN_STATUS_OK
        )
        assert resp.has_directional == 1
        require_close(resp.hole + resp.yarn + resp.reflected + resp.residual, 1.0, 1e-5, "budget sum")

        # Analytical reference point from docs/OPTICAL_REFERENCE.md
        ref_in = ReachinFilamentInput(
            coverage=0.6,
            beer_normal=math.exp(-0.45),
            ior=1.53,
            roughness=0.32,
            spread=0.048,
            axis_rad=0.0,
            has_axis=1,
        )
        ref_resp = ReachinFilamentResponse()
        assert (
            lib.reachin_sample_filament(
                ctypes.byref(ref_in), view, light, ctypes.byref(ref_resp)
            )
            == REACHIN_STATUS_OK
        )
        require_close(ref_resp.directional, 0.08644887, 1e-6, "analytical directional")

        # Static welt pixel (213, 193) cannot decompose
        welt_idx = 213 + 193 * 512
        welt_rgb8 = (ctypes.c_uint8 * 3)(
            opt_tex.data[3 * welt_idx],
            opt_tex.data[3 * welt_idx + 1],
            opt_tex.data[3 * welt_idx + 2],
        )
        dummy = ReachinFilamentInput()
        assert (
            lib.reachin_filament_from_v1_rgb8(
                welt_rgb8, 1.54, 0.34, 0.048, 1, 0.0, ctypes.byref(dummy)
            )
            == REACHIN_STATUS_NOT_AVAILABLE
        )

        # Isotropic fallback
        ref_in.has_axis = 0
        iso_resp = ReachinFilamentResponse()
        assert (
            lib.reachin_sample_filament(
                ctypes.byref(ref_in), view, light, ctypes.byref(iso_resp)
            )
            == REACHIN_STATUS_OK
        )
        assert iso_resp.has_directional == 0

        if args.write_report is not None:
            args.write_report.parent.mkdir(parents=True, exist_ok=True)
            report = {
                "version": 1,
                "fixture": "sheer_20d_black",
                "mannequin": "cc0_female_standard",
                "body_source": "builtin_cc0_female_lower",
                "fit": "preview_shape",
                "space": "RH_Y_UP_m",
                "pose": "bind",
                "lod": 0,
                "resolution": int(base_tex.width),
                "vertex_count": int(lod0.vertex_count),
                "triangles": int(lod0.triangle_count),
                "index_crc32": crc_hex,
                "piece_triangles": pieces,
                "material": {
                    "glb_coat": float(mat.coat_weight),
                    "glb_anisotropy": float(mat.specular_roughness_anisotropy),
                    "glb_sheen": [float(mat.fuzz_color[i]) for i in range(3)],
                    "specular_ior": float(mat.specular_ior),
                    "specular_roughness": float(mat.specular_roughness),
                    "denier": float(mat.stocking_ext.denier),
                    "stretch_power": float(mat.stocking_ext.stretch_power),
                    "fresnel_beta": float(mat.stocking_ext.fresnel_beta),
                    "absorption_k": float(mat.stocking_ext.absorption_k),
                },
                "samples": samples_out,
            }
            args.write_report.write_text(json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8")

        bad_lod = ReachinLodMeshView()
        assert lib.reachin_assets_get_lod_mesh(handle, 9, ctypes.byref(bad_lod)) == REACHIN_STATUS_OUT_OF_RANGE
        bad_tex = ReachinImageView()
        assert lib.reachin_assets_get_texture_u8(handle, 99, ctypes.byref(bad_tex)) == REACHIN_STATUS_OUT_OF_RANGE
    finally:
        lib.reachin_static_assets_free(handle)

    assert lib.reachin_live_handle_count() == 0
    print(
        f"Python ABI client OK: abi={ver.abi_major}.{ver.abi_minor}.{ver.abi_patch} "
        f"core={ver.core_version.decode()} schema={ver.recipe_schema_version.decode()} "
        f"verts={lod0.vertex_count} tris={lod0.triangle_count} crc32={crc_hex} "
        f"calf_rgb8=({calf_rgb8[0]},{calf_rgb8[1]},{calf_rgb8[2]}) "
        f"ref_dir={ref_resp.directional:.8f}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
