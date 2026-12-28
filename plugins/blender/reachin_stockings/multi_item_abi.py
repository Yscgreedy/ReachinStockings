"""Optional multi-item ABI. Only copied buffers survive the bundle context."""

from __future__ import annotations

import ctypes as C
import json
from contextlib import contextmanager

from . import abi

U32 = C.c_uint32
SIZE = C.c_size_t
PTR = C.c_void_p
STD_BODY_MAX_VERTICES = 100_000
STD_BODY_MAX_INDICES = 600_000
MAX_MANIFEST_BYTES = 128 * 1024

MULTI_ITEM_CAP_BUNDLED = 1 << 0
MULTI_ITEM_CAP_SINGLE_LEG = 1 << 2
MULTI_ITEM_CAP_MANIFEST_V1 = 1 << 3
REQUIRED_CAPS = MULTI_ITEM_CAP_BUNDLED | MULTI_ITEM_CAP_SINGLE_LEG | MULTI_ITEM_CAP_MANIFEST_V1


class BodyVertex(C.Structure):
    _fields_ = [("position", C.c_float * 3), ("normal", C.c_float * 3)]


class BodyView(C.Structure):
    _fields_ = [
        ("vertices", C.POINTER(BodyVertex)), ("vertex_count", SIZE),
        ("indices", C.POINTER(U32)), ("index_count", SIZE),
    ]


def _bind(lib):
    signatures = {
        "reachin_multi_item_capabilities_v1": ([], U32),
        "reachin_generate_multi_item_v1": (
            [C.c_char_p, SIZE, U32, PTR, SIZE, PTR, SIZE, C.POINTER(PTR)], C.c_int32,
        ),
        "reachin_multi_item_bundle_free": ([PTR], None),
        "reachin_multi_item_get_manifest_json_v1": (
            [PTR, C.POINTER(PTR), C.POINTER(SIZE)], C.c_int32,
        ),
        "reachin_multi_item_get_item_count_v1": ([PTR, C.POINTER(SIZE)], C.c_int32),
        "reachin_multi_item_get_item_id_v1": (
            [PTR, SIZE, C.POINTER(PTR), C.POINTER(SIZE)], C.c_int32,
        ),
        "reachin_multi_item_borrow_item_assets_v1": (
            [PTR, C.c_char_p, SIZE, C.POINTER(PTR)], C.c_int32,
        ),
        "reachin_multi_item_borrow_bilateral_body_v1": (
            [PTR, C.POINTER(BodyView)], C.c_int32,
        ),
    }
    for name, (arguments, result) in signatures.items():
        fn = getattr(lib, name, None)
        if fn is None:
            raise abi.ReachinAbiError("unsupported_feature", f"Core lacks {name}")
        fn.argtypes, fn.restype = arguments, result
    if lib.reachin_multi_item_capabilities_v1() & REQUIRED_CAPS != REQUIRED_CAPS:
        raise abi.ReachinAbiError("unsupported_feature", "Core lacks bilateral multi-item capabilities")


def _checked(lib, status):
    if status != abi.REACHIN_STATUS_OK:
        raise abi.ReachinAbiError(abi._status_kind(status), abi._last_error(lib), status)


def _copy_utf8(lib, getter, bound, *args):
    ptr, length = PTR(), SIZE()
    _checked(lib, getter(*args, C.byref(ptr), C.byref(length)))
    if not ptr.value or not 0 < length.value <= bound:
        raise abi.ReachinAbiError("invalid_result", "Invalid multi-item ABI text pointer or length")
    return C.string_at(ptr, length.value).decode("utf-8")


class BundleView:
    """Synchronous readbacks, valid until the enclosing generate() exits."""

    def __init__(self, lib, bundle):
        self._lib, self._bundle = lib, bundle

    def manifest(self):
        return json.loads(_copy_utf8(
            self._lib, self._lib.reachin_multi_item_get_manifest_json_v1,
            MAX_MANIFEST_BYTES, self._bundle,
        ))

    def ids(self):
        count = SIZE()
        lib = self._lib
        _checked(lib, lib.reachin_multi_item_get_item_count_v1(self._bundle, C.byref(count)))
        if count.value != 2:
            raise abi.ReachinAbiError("invalid_result", "Expected exactly two independent owned items")
        return [_copy_utf8(lib, lib.reachin_multi_item_get_item_id_v1, 256, self._bundle, i)
                for i in range(count.value)]

    def copy_item(self, item_id, texture_kinds):
        lib = self._lib
        assets, key = PTR(), item_id.encode("utf-8")
        _checked(lib, lib.reachin_multi_item_borrow_item_assets_v1(
            self._bundle, key, len(key), C.byref(assets),
        ))
        if not assets.value:
            raise abi.ReachinAbiError("invalid_result", "Null borrowed item assets")
        source = abi.StaticAssetsView(lib, assets)
        textures = {name: source.texture_u8(kind) for name, kind in texture_kinds.items()}
        textures["displacement_u16"] = source.displacement_u16()
        return source.info(), source.lod0_mesh(), source.material(), textures

    def copy_body(self):
        view = BodyView()
        lib = self._lib
        _checked(lib, lib.reachin_multi_item_borrow_bilateral_body_v1(self._bundle, C.byref(view)))
        if not (view.vertices and view.indices
                and 0 < view.vertex_count <= STD_BODY_MAX_VERTICES
                and 0 < view.index_count <= STD_BODY_MAX_INDICES and view.index_count % 3 == 0):
            raise abi.ReachinAbiError("invalid_result", "Invalid shared mannequin view")
        points = [tuple(view.vertices[i].position) for i in range(view.vertex_count)]
        normals = [tuple(view.vertices[i].normal) for i in range(view.vertex_count)]
        indices = [view.indices[i] for i in range(view.index_count)]
        return points, normals, indices


@contextmanager
def generate(lib, request):
    _bind(lib)
    data = json.dumps(request, allow_nan=False, separators=(",", ":")).encode("utf-8")
    bundle = PTR()
    _checked(lib, lib.reachin_generate_multi_item_v1(
        data, len(data), abi.REACHIN_BODY_BUNDLED, None, 0, None, 0, C.byref(bundle),
    ))
    if not bundle.value:
        raise abi.ReachinAbiError("invalid_result", "Null multi-item bundle")
    try:
        yield BundleView(lib, bundle)
    finally:
        lib.reachin_multi_item_bundle_free(bundle)
        bundle.value = None
