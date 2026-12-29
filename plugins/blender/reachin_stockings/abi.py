"""Thin ctypes bridge to the versioned ReachinStockings C ABI (v1.0.0)."""

from __future__ import annotations

import ctypes
import json
from array import array
import os
import platform
from pathlib import Path
from typing import Any

EXPECTED_ABI_MAJOR = 1
EXPECTED_ABI_MINOR = 0
RENDER_BUDGET_RECEIPT_SYMBOL = "reachin_assets_get_render_budget_json_v1"
MAX_RENDER_BUDGET_RECEIPT_BYTES = 16 * 1024

REACHIN_STATUS_OK = 0
REACHIN_STATUS_INVALID_ARGUMENT = 1
REACHIN_STATUS_INCOMPATIBLE_VERSION = 2
REACHIN_STATUS_INVALID_RECIPE = 3
REACHIN_STATUS_INVALID_BODY = 4
REACHIN_STATUS_GENERATION_FAILED = 5
REACHIN_STATUS_OUT_OF_RANGE = 6
REACHIN_STATUS_NOT_AVAILABLE = 7
REACHIN_STATUS_INTERNAL_PANIC = 99

REACHIN_BODY_BUNDLED = 0
REACHIN_BODY_MESH = 1

REACHIN_RESULT_HAS_OPTICS_V1 = 1 << 0
REACHIN_RESULT_HAS_ALIGNMENT = 1 << 1
REACHIN_RESULT_HAS_REFERENCE = 1 << 2
REACHIN_RESULT_HAS_CONTACT = 1 << 3
REACHIN_RESULT_NORMAL_DX = 1 << 4

REACHIN_LOD_HAS_TANGENTS = 1 << 0
REACHIN_LOD_TOPOLOGY_MATCHES = 1 << 1

REACHIN_TEXTURE_BASE_COLOR = 0
REACHIN_TEXTURE_NORMAL = 1
REACHIN_TEXTURE_ORM = 2
REACHIN_TEXTURE_DENIER_STRETCH_ALPHA = 3
REACHIN_TEXTURE_MICRO_DETAIL_NORMAL = 4
REACHIN_TEXTURE_BODY_OCCLUSION_MASK = 5
REACHIN_TEXTURE_OPTICS_V1 = 6
REACHIN_TEXTURE_MICRO_KNIT_AXIS = 7

REQUIRED_SYMBOLS = (
    "reachin_abi_version",
    "reachin_abi_is_compatible",
    "reachin_last_error_message",
    "reachin_last_error_len",
    "reachin_clear_last_error",
    "reachin_live_handle_count",
    "reachin_generate_static_assets",
    "reachin_static_assets_free",
    "reachin_assets_get_info",
    "reachin_assets_get_lod_mesh",
    "reachin_assets_get_alignment",
    "reachin_assets_get_material",
    "reachin_assets_get_texture_u8",
    "reachin_assets_get_displacement_u16",
    "reachin_assets_get_topology_warning",
    "reachin_assets_get_tangent_warning",
    "reachin_eval_opacity_v1",
    "reachin_filament_from_v1_rgb8",
    "reachin_sample_filament",
)


class ReachinAbiError(RuntimeError):
    """Typed error raised by the ReachinStockings C ABI adapter."""

    def __init__(self, kind: str, message: str, status: int | None = None) -> None:
        super().__init__(message)
        self.kind = kind
        self.status = status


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


class ReachinBodyAlignment(ctypes.Structure):
    _fields_ = [
        ("canonical_from_positions", ctypes.c_double * 16),
        ("positions_from_canonical", ctypes.c_double * 16),
        ("meters_per_position_unit", ctypes.c_float),
        ("shift_meters", ctypes.c_float * 3),
        ("rotated_z_up", ctypes.c_uint32),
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


def platform_lib_subpath() -> tuple[str, str]:
    sysname = platform.system()
    machine = platform.machine().lower()
    if sysname == "Darwin":
        arch = "arm64" if machine in ("arm64", "aarch64") else "x64"
        return f"macos-{arch}", "libreachin_ffi.dylib"
    if sysname == "Windows":
        return "windows-x64", "reachin_ffi.dll"
    return "linux-x64", "libreachin_ffi.so"


def discover_library(preferred_path: str = "") -> Path:
    """Resolve the shared reachin_ffi library path without silent fallback on explicit override."""
    if preferred_path and preferred_path.strip():
        candidate = Path(preferred_path).expanduser()
        if not candidate.is_file():
            raise ReachinAbiError(
                "missing_library",
                f"Configured ReachinStockings core library was not found: {candidate}",
            )
        return candidate

    env_path = os.environ.get("REACHIN_FFI_LIB", "").strip()
    if env_path:
        candidate = Path(env_path).expanduser()
        if not candidate.is_file():
            raise ReachinAbiError(
                "missing_library",
                f"REACHIN_FFI_LIB points to a missing file: {candidate}",
            )
        return candidate

    plat_dir, lib_name = platform_lib_subpath()
    addon_root = Path(__file__).resolve().parent
    candidates = [addon_root / "lib" / plat_dir / lib_name]

    # Dev checkout fallback: plugins/blender/reachin_stockings -> repo root
    if addon_root.parent.name == "blender" and addon_root.parent.parent.name == "plugins":
        repo_root = addon_root.parent.parent.parent
        if (repo_root / "crates" / "reachin-ffi" / "Cargo.toml").is_file():
            candidates.extend(repo_root / "target" / mode / lib_name for mode in ("release", "debug"))

    for candidate in candidates:
        if candidate.is_file():
            return candidate

    searched = ", ".join(str(p) for p in candidates[:3])
    raise ReachinAbiError(
        "missing_library",
        f"ReachinStockings core library ({lib_name}) not found. "
        f"Set Add-on Preferences > Library Path, REACHIN_FFI_LIB, or bundle under lib/{plat_dir}/. "
        f"Searched: {searched}",
    )


def supports_render_budget(lib: ctypes.CDLL) -> bool:
    return getattr(lib, RENDER_BUDGET_RECEIPT_SYMBOL, None) is not None


def _bind_symbols(lib: ctypes.CDLL) -> None:
    missing = [name for name in REQUIRED_SYMBOLS if not hasattr(lib, name)]
    if missing:
        raise ReachinAbiError(
            "incompatible_version",
            f"Loaded core library is missing required ABI symbols: {', '.join(missing)}",
        )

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
    lib.reachin_assets_get_alignment.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ReachinBodyAlignment),
    ]
    lib.reachin_assets_get_alignment.restype = ctypes.c_int32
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
    lib.reachin_assets_get_topology_warning.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_char_p),
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.reachin_assets_get_topology_warning.restype = ctypes.c_int32
    lib.reachin_assets_get_tangent_warning.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_char_p),
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.reachin_assets_get_tangent_warning.restype = ctypes.c_int32
    if supports_render_budget(lib):
        receipt = getattr(lib, RENDER_BUDGET_RECEIPT_SYMBOL)
        receipt.argtypes = [
            ctypes.c_void_p,
            ctypes.POINTER(ctypes.c_void_p),
            ctypes.POINTER(ctypes.c_size_t),
        ]
        receipt.restype = ctypes.c_int32
    lib.reachin_assets_get_displacement_u16.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.POINTER(ctypes.c_uint16)),
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.reachin_assets_get_displacement_u16.restype = ctypes.c_int32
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


def check_abi_compatibility(major: int, minor: int, lib: ctypes.CDLL) -> None:
    """Validate that the loaded shared library supports the requested ABI version."""
    ver = lib.reachin_abi_version()
    if not lib.reachin_abi_is_compatible(major, minor):
        raise ReachinAbiError(
            "incompatible_version",
            f"Incompatible reachin_ffi ABI: addon requires {major}.{minor}.x, "
            f"library reports {ver.abi_major}.{ver.abi_minor}.{ver.abi_patch}",
        )


def load_library(preferred_path: str = "") -> tuple[ctypes.CDLL, Path, dict[str, Any]]:
    lib_path = discover_library(preferred_path)
    try:
        lib = ctypes.CDLL(str(lib_path))
    except OSError as exc:
        raise ReachinAbiError(
            "missing_library",
            f"Failed to load ReachinStockings core library at {lib_path}: {exc}",
        ) from exc
    _bind_symbols(lib)
    check_abi_compatibility(EXPECTED_ABI_MAJOR, EXPECTED_ABI_MINOR, lib)
    ver = lib.reachin_abi_version()
    info = {
        "path": str(lib_path),
        "abi_version": f"{ver.abi_major}.{ver.abi_minor}.{ver.abi_patch}",
        "core_version": (ver.core_version or b"").decode("utf-8", errors="replace"),
        "recipe_schema_version": (ver.recipe_schema_version or b"").decode(
            "utf-8", errors="replace"
        ),
        "capabilities": int(ver.capabilities),
        "has_render_budget_receipt": supports_render_budget(lib),
    }
    return lib, lib_path, info


def _last_error(lib: ctypes.CDLL) -> str:
    msg = lib.reachin_last_error_message()
    if not msg:
        return "unknown core error"
    return msg.decode("utf-8", errors="replace")


def _status_kind(status: int) -> str:
    if status == REACHIN_STATUS_INCOMPATIBLE_VERSION:
        return "incompatible_version"
    if status in (
        REACHIN_STATUS_INVALID_ARGUMENT,
        REACHIN_STATUS_INVALID_RECIPE,
        REACHIN_STATUS_INVALID_BODY,
    ):
        return "invalid_input"
    return "generation_failed"


class StaticAssetsView:
    """Read-only static asset buffers, valid only during their owning handle."""

    def __init__(self, lib: ctypes.CDLL, handle: ctypes.c_void_p) -> None:
        self._lib = lib
        self._handle = handle

    def info(self) -> dict[str, int]:
        out = ReachinAssetsInfo()
        status = self._lib.reachin_assets_get_info(self._handle, ctypes.byref(out))
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        return {
            "lod_count": int(out.lod_count),
            "result_flags": int(out.result_flags),
            "topology_warning_count": int(out.topology_warning_count),
            "tangent_warning_count": int(out.tangent_warning_count),
            "texture_resolution": int(out.texture_resolution),
            "micro_detail_resolution": int(out.micro_detail_resolution),
            "optics_v1_width": int(out.optics_v1_width),
            "optics_v1_height": int(out.optics_v1_height),
            "displacement_width": int(out.displacement_width),
            "displacement_height": int(out.displacement_height),
        }

    def lod0_mesh(self) -> dict[str, Any]:
        view = ReachinLodMeshView()
        status = self._lib.reachin_assets_get_lod_mesh(self._handle, 0, ctypes.byref(view))
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        v_count = int(view.vertex_count)
        i_count = int(view.index_count)
        triangle_count = int(view.triangle_count)
        if i_count != triangle_count * 3:
            raise ReachinAbiError("invalid_result", "Core LOD0 triangle and index counts disagree")
        positions = []
        normals = []
        tangents = []
        uvs = []
        stretches = []
        s_params = []
        for idx in range(v_count):
            v = view.vertices[idx]
            positions.append((float(v.position[0]), float(v.position[1]), float(v.position[2])))
            normals.append((float(v.normal[0]), float(v.normal[1]), float(v.normal[2])))
            tangents.append(
                (float(v.tangent[0]), float(v.tangent[1]), float(v.tangent[2]), float(v.tangent[3]))
            )
            uvs.append((float(v.uv[0]), float(v.uv[1])))
            stretches.append(float(v.stretch))
            s_params.append(float(v.s_param))
        indices = [int(view.indices[i]) for i in range(i_count)]
        piece_triangles = [int(view.piece_triangles[i]) for i in range(int(view.piece_count))]
        return {
            "flags": int(view.flags),
            "has_tangents": bool(view.flags & REACHIN_LOD_HAS_TANGENTS),
            "topology_matches": bool(view.flags & REACHIN_LOD_TOPOLOGY_MATCHES),
            "expected_pieces": int(view.expected_pieces),
            "triangle_count": triangle_count,
            "piece_triangles": piece_triangles,
            "positions": positions,
            "normals": normals,
            "tangents": tangents,
            "uvs": uvs,
            "stretches": stretches,
            "s_params": s_params,
            "indices": indices,
        }

    def render_budget_receipt(self) -> dict[str, Any] | None:
        """Copy the optional borrowed JSON before the asset handle is released."""
        if not self._handle or not self._handle.value:
            raise ReachinAbiError("invalid_input", "Render budget receipt requires a live handle")
        if not supports_render_budget(self._lib):
            return None
        fn = getattr(self._lib, RENDER_BUDGET_RECEIPT_SYMBOL)
        out = ctypes.c_void_p()
        length = ctypes.c_size_t()
        status = fn(self._handle, ctypes.byref(out), ctypes.byref(length))
        if status == REACHIN_STATUS_NOT_AVAILABLE:
            return None
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        if not out.value or not 0 < length.value <= MAX_RENDER_BUDGET_RECEIPT_BYTES:
            raise ReachinAbiError("invalid_result", "Invalid render budget receipt pointer or length")
        try:
            result = json.loads(ctypes.string_at(out, length.value).decode("utf-8"))
            if not isinstance(result, dict):
                raise ValueError("receipt is not an object")
            # Prevent nonfinite values in optional fields reaching Blender metadata.
            json.dumps(result, allow_nan=False)
        except (UnicodeError, ValueError) as exc:
            raise ReachinAbiError("invalid_result", f"Invalid render budget JSON: {exc}") from exc
        return result

    def native_attachment_receipt(self) -> dict[str, Any]:
        """Copy the optional borrowed native LOD0 binding data while alive."""
        if not self._handle or not self._handle.value:
            raise ReachinAbiError("invalid_input", "Native attachment receipt requires a live handle")
        fn = _native_attachment_symbols(self._lib)[1]
        out = ctypes.c_void_p()
        length = ctypes.c_size_t()
        status = fn(self._handle, ctypes.byref(out), ctypes.byref(length))
        if status == REACHIN_STATUS_NOT_AVAILABLE:
            raise ReachinAbiError("unsupported_feature", "Asset has no native attachment receipt", status)
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        if not out.value or not 0 < length.value <= 24 * 1024 * 1024:
            raise ReachinAbiError("invalid_result", "Invalid native attachment receipt pointer or length")
        try:
            document = json.loads(ctypes.string_at(out, length.value).decode("utf-8"))
            if not isinstance(document, dict):
                raise ValueError("receipt is not an object")
            return document
        except (UnicodeError, ValueError) as exc:
            raise ReachinAbiError("invalid_result", f"Invalid native attachment JSON: {exc}") from exc

    def alignment(self) -> dict[str, Any] | None:
        out = ReachinBodyAlignment()
        status = self._lib.reachin_assets_get_alignment(self._handle, ctypes.byref(out))
        if status == REACHIN_STATUS_NOT_AVAILABLE:
            return None
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        return {
            "canonical_from_positions": [float(x) for x in out.canonical_from_positions],
            "positions_from_canonical": [float(x) for x in out.positions_from_canonical],
            "meters_per_position_unit": float(out.meters_per_position_unit),
            "shift_meters": [float(x) for x in out.shift_meters],
            "rotated_z_up": bool(out.rotated_z_up),
        }

    def material(self) -> dict[str, Any]:
        out = ReachinOpenPbrSurface()
        status = self._lib.reachin_assets_get_material(self._handle, ctypes.byref(out))
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        return {
            "base_weight": float(out.base_weight),
            "base_color": [float(x) for x in out.base_color],
            "base_diffuse_roughness": float(out.base_diffuse_roughness),
            "base_metalness": float(out.base_metalness),
            "specular_weight": float(out.specular_weight),
            "specular_color": [float(x) for x in out.specular_color],
            "specular_roughness": float(out.specular_roughness),
            "specular_roughness_anisotropy": float(out.specular_roughness_anisotropy),
            "specular_ior": float(out.specular_ior),
            "coat_weight": float(out.coat_weight),
            "coat_color": [float(x) for x in out.coat_color],
            "coat_roughness": float(out.coat_roughness),
            "coat_roughness_anisotropy": float(out.coat_roughness_anisotropy),
            "coat_ior": float(out.coat_ior),
            "coat_darkening": float(out.coat_darkening),
            "fuzz_weight": float(out.fuzz_weight),
            "fuzz_color": [float(x) for x in out.fuzz_color],
            "fuzz_roughness": float(out.fuzz_roughness),
            "geometry_thin_walled": bool(out.geometry_thin_walled),
            "geometry_opacity": float(out.geometry_opacity),
            "stocking_ext": {
                "denier": float(out.stocking_ext.denier),
                "stretch_power": float(out.stocking_ext.stretch_power),
                "fresnel_beta": float(out.stocking_ext.fresnel_beta),
                "absorption_k": float(out.stocking_ext.absorption_k),
            },
        }

    def texture_u8(self, kind: int) -> dict[str, Any] | None:
        view = ReachinImageView()
        status = self._lib.reachin_assets_get_texture_u8(self._handle, kind, ctypes.byref(view))
        if status == REACHIN_STATUS_NOT_AVAILABLE:
            return None
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        raw = ctypes.string_at(view.data, int(view.byte_len))
        return {
            "width": int(view.width),
            "height": int(view.height),
            "channels": int(view.channels),
            "color_space": int(view.color_space),
            "bytes": raw,
        }

    def displacement_u16(self) -> dict[str, Any] | None:
        data_ptr = ctypes.POINTER(ctypes.c_uint16)()
        width = ctypes.c_uint32()
        height = ctypes.c_uint32()
        count = ctypes.c_size_t()
        status = self._lib.reachin_assets_get_displacement_u16(
            self._handle,
            ctypes.byref(data_ptr),
            ctypes.byref(width),
            ctypes.byref(height),
            ctypes.byref(count),
        )
        if status == REACHIN_STATUS_NOT_AVAILABLE:
            return None
        if status != REACHIN_STATUS_OK:
            raise ReachinAbiError(_status_kind(status), _last_error(self._lib), status)
        n = int(count.value)
        if n == 0 or not data_ptr:
            return None
        if n != int(width.value) * int(height.value):
            raise ReachinAbiError("invalid_output", "Invalid ABI displacement length")
        values = array("H")
        values.frombytes(ctypes.string_at(data_ptr, n * ctypes.sizeof(ctypes.c_uint16)))
        return {
            "width": int(width.value),
            "height": int(height.value),
            "values": values,
        }

    def warnings(self) -> list[str]:
        info = self.info()
        messages: list[str] = []
        for fn, count in (
            (self._lib.reachin_assets_get_topology_warning, info["topology_warning_count"]),
            (self._lib.reachin_assets_get_tangent_warning, info["tangent_warning_count"]),
        ):
            for idx in range(count):
                msg_ptr = ctypes.c_char_p()
                msg_len = ctypes.c_size_t()
                if fn(self._handle, idx, ctypes.byref(msg_ptr), ctypes.byref(msg_len)) == REACHIN_STATUS_OK:
                    if msg_ptr.value:
                        messages.append(msg_ptr.value.decode("utf-8", errors="replace"))
        return messages


class StaticAssetsHandle(StaticAssetsView):
    """Context-managed owner of an opaque ReachinStaticAssets* handle."""

    def __enter__(self) -> "StaticAssetsHandle":
        return self

    def __exit__(self, _exc_type, _exc, _tb) -> None:
        self.close()

    def close(self) -> None:
        if self._handle and self._handle.value:
            self._lib.reachin_static_assets_free(self._handle)
            self._handle = ctypes.c_void_p()

def _native_attachment_symbols(lib: ctypes.CDLL):
    """Do not make the extension a requirement for existing static ABI callers."""
    try:
        generate = lib.reachin_generate_native_attachment_v1
        receipt = lib.reachin_assets_get_native_attachment_json_v1
    except AttributeError as exc:
        raise ReachinAbiError("unsupported_feature", "Core lacks native attachment v1") from exc
    generate.argtypes = [
        ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t,
        ctypes.c_uint32, ctypes.POINTER(ctypes.c_void_p),
    ]
    generate.restype = ctypes.c_int32
    receipt.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p),
                        ctypes.POINTER(ctypes.c_size_t)]
    receipt.restype = ctypes.c_int32
    return generate, receipt


def generate_native_attachment(lib, recipe_json, probe, side) -> StaticAssetsHandle:
    if side not in ("left", "right"):
        raise ReachinAbiError("invalid_input", "Expected an explicit left or right leg")
    generate = _native_attachment_symbols(lib)[0]
    recipe = recipe_json.encode("utf-8")
    source = json.dumps(probe, allow_nan=False, separators=(",", ":")).encode("utf-8")
    handle = ctypes.c_void_p()
    status = generate(recipe, len(recipe), source, len(source), int(side == "right"),
                      ctypes.byref(handle))
    if status != REACHIN_STATUS_OK or not handle.value:
        raise ReachinAbiError(_status_kind(status), _last_error(lib), status)
    return StaticAssetsHandle(lib, handle)


def generate_dyed_native_attachment(lib, request, probe, side) -> StaticAssetsHandle:
    """Require the opt-in symbol; never silently generate an undyed garment."""
    if side not in ("left", "right"):
        raise ReachinAbiError("invalid_input", "Expected an explicit left or right leg")
    _native_attachment_symbols(lib)
    try:
        generate = lib.reachin_generate_dyed_native_attachment_v1
    except AttributeError as exc:
        raise ReachinAbiError("unsupported_feature", "Core lacks dyed native attachment v1") from exc
    generate.argtypes = [
        ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t,
        ctypes.c_uint32, ctypes.POINTER(ctypes.c_void_p),
    ]
    generate.restype = ctypes.c_int32
    document = json.dumps(request, allow_nan=False, separators=(",", ":")).encode("utf-8")
    source = json.dumps(probe, allow_nan=False, separators=(",", ":")).encode("utf-8")
    handle = ctypes.c_void_p()
    status = generate(document, len(document), source, len(source), int(side == "right"),
                      ctypes.byref(handle))
    if status != REACHIN_STATUS_OK or not handle.value:
        raise ReachinAbiError(_status_kind(status), _last_error(lib), status)
    return StaticAssetsHandle(lib, handle)


def generate_native_pose_optics(lib, recipe_json, snapshot, side) -> StaticAssetsHandle:
    """Opt-in same-side snapshot bake, with no fallback to neutral assets."""
    if side not in ("left", "right"):
        raise ReachinAbiError("invalid_input", "Expected an explicit left or right leg")
    _native_attachment_symbols(lib)
    try:
        generate = lib.reachin_generate_native_pose_optics_v1
    except AttributeError as exc:
        raise ReachinAbiError("unsupported_feature", "Core lacks native pose optics v1") from exc
    generate.argtypes = [
        ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t,
        ctypes.c_uint32, ctypes.POINTER(ctypes.c_void_p),
    ]
    generate.restype = ctypes.c_int32
    recipe = recipe_json.encode("utf-8")
    coordinates = json.dumps(snapshot, allow_nan=False, separators=(",", ":")).encode("utf-8")
    handle = ctypes.c_void_p()
    status = generate(recipe, len(recipe), coordinates, len(coordinates), int(side == "right"),
                      ctypes.byref(handle))
    if status != REACHIN_STATUS_OK or not handle.value:
        raise ReachinAbiError(_status_kind(status), _last_error(lib), status)
    return StaticAssetsHandle(lib, handle)


def generate_static_assets(
    lib: ctypes.CDLL,
    recipe_json: str,
    body_positions: list[float] | None = None,
    body_indices: list[int] | None = None,
) -> StaticAssetsHandle:
    """Invoke reachin_generate_static_assets and return an owned handle."""
    recipe_bytes = recipe_json.encode("utf-8")
    if not recipe_bytes:
        raise ReachinAbiError("invalid_input", "Recipe JSON is empty")
    recipe_buf = (ctypes.c_uint8 * len(recipe_bytes)).from_buffer_copy(recipe_bytes)

    req = ReachinGenerateRequest()
    req.abi_major = EXPECTED_ABI_MAJOR
    req.abi_minor = EXPECTED_ABI_MINOR
    req.struct_size = ctypes.sizeof(ReachinGenerateRequest)
    req.recipe_json = ctypes.cast(recipe_buf, ctypes.POINTER(ctypes.c_uint8))
    req.recipe_json_len = len(recipe_bytes)

    if body_positions is None and body_indices is None:
        req.body_kind = REACHIN_BODY_BUNDLED
        pos_buf = None
        idx_buf = None
    else:
        if not body_positions or not body_indices:
            raise ReachinAbiError("invalid_input", "Explicit body mesh has no vertices or triangles")
        req.body_kind = REACHIN_BODY_MESH
        pos_buf = (ctypes.c_float * len(body_positions))(*body_positions)
        idx_buf = (ctypes.c_uint32 * len(body_indices))(*body_indices)
        req.body_positions = ctypes.cast(pos_buf, ctypes.POINTER(ctypes.c_float))
        req.body_position_floats = len(body_positions)
        req.body_indices = ctypes.cast(idx_buf, ctypes.POINTER(ctypes.c_uint32))
        req.body_index_count = len(body_indices)

    handle = ctypes.c_void_p()
    status = lib.reachin_generate_static_assets(ctypes.byref(req), ctypes.byref(handle))
    if status != REACHIN_STATUS_OK or not handle.value:
        raise ReachinAbiError(_status_kind(status), _last_error(lib), status)
    return StaticAssetsHandle(lib, handle)


def eval_opacity_v1(
    lib: ctypes.CDLL,
    optics_rgb: tuple[float, float, float] | None,
    fallback_alpha: float,
    ndotv: float,
    fresnel_beta: float,
) -> float:
    """Evaluate the #62 CPU Optics V1 opacity reference via reachin_ffi."""
    out = ctypes.c_float()
    if optics_rgb is None:
        rgb_ptr = ctypes.POINTER(ctypes.c_float)()
    else:
        arr = (ctypes.c_float * 3)(float(optics_rgb[0]), float(optics_rgb[1]), float(optics_rgb[2]))
        rgb_ptr = ctypes.cast(arr, ctypes.POINTER(ctypes.c_float))
    status = lib.reachin_eval_opacity_v1(
        rgb_ptr,
        ctypes.c_float(fallback_alpha),
        ctypes.c_float(ndotv),
        ctypes.c_float(fresnel_beta),
        ctypes.byref(out),
    )
    if status != REACHIN_STATUS_OK:
        raise ReachinAbiError(_status_kind(status), _last_error(lib), status)
    return float(out.value)


def sample_filament_from_v1(
    lib: ctypes.CDLL,
    rgb8: tuple[int, int, int],
    ior: float,
    roughness: float,
    spread: float,
    axis_rad: float | None,
    view_tbn: tuple[float, float, float],
    light_tbn: tuple[float, float, float],
) -> dict[str, Any] | None:
    """Evaluate the #62 CPU single-filament probe from an unfiltered V1 texel."""
    rgb_arr = (ctypes.c_uint8 * 3)(int(rgb8[0]), int(rgb8[1]), int(rgb8[2]))
    fil_in = ReachinFilamentInput()
    has_axis = 1 if axis_rad is not None else 0
    status = lib.reachin_filament_from_v1_rgb8(
        rgb_arr,
        ctypes.c_float(ior),
        ctypes.c_float(roughness),
        ctypes.c_float(spread),
        ctypes.c_uint32(has_axis),
        ctypes.c_float(axis_rad if axis_rad is not None else 0.0),
        ctypes.byref(fil_in),
    )
    if status == REACHIN_STATUS_NOT_AVAILABLE:
        return None
    if status != REACHIN_STATUS_OK:
        raise ReachinAbiError(_status_kind(status), _last_error(lib), status)
    v_arr = (ctypes.c_float * 3)(*view_tbn)
    l_arr = (ctypes.c_float * 3)(*light_tbn)
    resp = ReachinFilamentResponse()
    status = lib.reachin_sample_filament(
        ctypes.byref(fil_in),
        v_arr,
        l_arr,
        ctypes.byref(resp),
    )
    if status != REACHIN_STATUS_OK:
        raise ReachinAbiError(_status_kind(status), _last_error(lib), status)
    return {
        "hole": float(resp.hole),
        "yarn": float(resp.yarn),
        "reflected": float(resp.reflected),
        "residual": float(resp.residual),
        "directional": float(resp.directional) if resp.has_directional else None,
    }
