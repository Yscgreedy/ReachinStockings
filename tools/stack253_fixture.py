"""Strict identity for the one certified #253 fixture, not a general mesh importer.

The Ubuntu diagnostic receipt differed from the local fixture ONLY in 38 chart
U values: 34 at one, four at two Float32 ULP. Every other field (including V,
f64 middles, body, certificate and recipe) matched exactly. The frozen
per-index comparison admits only this measured numeric representation budget.
The original raw bytes still identify each actual input and host observation.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import struct

MAX_BYTES = 2 * 1024 * 1024
LEGACY_RAW_SHA256 = "c3eb859c95d42fdf3794afac14272770b100da478703f30495ed3da5e12fc627"
SEMANTIC_VERSION = "reachin.qa.stack253-semantic/1"
U_REFERENCE = Path(__file__).resolve().parent / "fixtures/stack253_chart_u_v1.json"
U_REFERENCE_SHA256 = "135a5f2a85d35040f37ffbec9346840071f24ad7b609092d3b5f41d801ed463e"
FIXTURE_SEMANTIC_SHA256 = "75b329f6369e690148bfff51107d5af7d8e7449743d8a923c85c24ffa414933b"
U_COUNT = 553
MAX_U_ULPS = 2


def _reject_constant(value):
    raise ValueError(f"Nonfinite fixture numeric constant: {value}")


def _unique_object(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError(f"Duplicate fixture field: {key}")
        obj[key] = value
    return obj


def strict_json(raw):
    return json.loads(raw, object_pairs_hook=_unique_object, parse_constant=_reject_constant)


def _canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=True, allow_nan=False).encode("utf-8")


def _read_reference():
    raw = U_REFERENCE.read_bytes()
    if hashlib.sha256(raw).hexdigest() != U_REFERENCE_SHA256:
        raise ValueError("Frozen U reference digest mismatch")
    ref = strict_json(raw.decode("utf-8"))
    if (set(ref) != {"schema", "source_raw_sha256", "u_f32_bits"}
        or ref["schema"] != "reachin.qa.stack253-chart-u-reference/1"
        or ref["source_raw_sha256"] != LEGACY_RAW_SHA256
        or len(ref["u_f32_bits"]) != U_COUNT
        or any(type(v) is not int or not 0 < v < 0x7f800000 for v in ref["u_f32_bits"])):
        raise ValueError("Wrong frozen U reference")
    return ref["u_f32_bits"]


def _positive_f32_bits(value):
    # U is seam-unwrapped (some legitimate values exceed 1). Its accepted range
    # is bound per coordinate by the frozen Float32 vector, not a global [0,1].
    if type(value) is not float or not math.isfinite(value) or value <= 0:
        raise ValueError("Expected positive finite Float32 chart U")
    try:
        packed = struct.pack(">f", value)
    except OverflowError as exc:
        raise ValueError("Expected finite Float32 chart U") from exc
    if struct.unpack(">f", packed)[0] != value:
        raise ValueError("Chart U must be exactly representable as Float32")
    return struct.unpack(">I", packed)[0]


def semantic_digest(doc):
    """Normalize ONLY approved U coordinates for identity; do not change rendered data."""
    try:
        uv = doc["chart"]["uv"]
    except (KeyError, TypeError) as exc:
        raise ValueError("No certified chart") from exc
    if not isinstance(uv, list) or len(uv) != U_COUNT:
        raise ValueError("Wrong chart vertex count")
    ref = _read_reference()
    stable_uv = []
    for index, (pair, frozen_bits) in enumerate(zip(uv, ref)):
        if type(pair) is not list or len(pair) != 2:
            raise ValueError("Invalid chart coordinate")
        bits = _positive_f32_bits(pair[0])
        if abs(bits - frozen_bits) > MAX_U_ULPS:
            raise ValueError(f"Chart U at index {index} differs by more than 2 Float32 ULP")
        # V remains the original, exact value for the whole-document identity.
        stable_uv.append([struct.unpack(">f", struct.pack(">I", frozen_bits))[0], pair[1]])
    normalized = {**doc, "chart": {**doc["chart"], "uv": stable_uv}}
    packet = {
        "schema": SEMANTIC_VERSION,
        "reference_raw_sha256": LEGACY_RAW_SHA256,
        "u_reference_sha256": U_REFERENCE_SHA256,
        "receipt": normalized,
    }
    digest = hashlib.sha256(_canonical(packet)).hexdigest()
    if digest != FIXTURE_SEMANTIC_SHA256:
        raise ValueError("Unsupported geometry or altered certified fixture semantics")
    return digest


def read_fixture(path, expected_raw_sha256=None):
    with Path(path).open("rb") as stream:
        raw = stream.read(MAX_BYTES + 1)
    if not 0 < len(raw) <= MAX_BYTES:
        raise ValueError("Unsupported geometry: invalid certified receipt size")
    digest = hashlib.sha256(raw).hexdigest()
    if expected_raw_sha256 is not None and digest != expected_raw_sha256:
        raise ValueError("Actual fixture raw SHA-256 differs from the independently pinned source")
    doc = strict_json(raw.decode("utf-8"))
    semantic = semantic_digest(doc)
    return doc, {
        "version": SEMANTIC_VERSION,
        "raw_sha256": digest,
        "semantic_sha256": semantic,
        "u_reference_sha256": U_REFERENCE_SHA256,
    }


def validate_identity(identity):
    if (type(identity) is not dict
        or set(identity) != {"version", "raw_sha256", "semantic_sha256", "u_reference_sha256"}
        or identity["version"] != SEMANTIC_VERSION
        or identity["semantic_sha256"] != FIXTURE_SEMANTIC_SHA256
        or identity["u_reference_sha256"] != U_REFERENCE_SHA256
        or type(identity["raw_sha256"]) is not str
        or not re.fullmatch("[0-9a-f]{64}", identity["raw_sha256"])):
        raise ValueError("Wrong certified semantic fixture or raw source identity")
    return identity


def note_binding(schema, source, fixture_identity, view, seed, role):
    if schema == "stack253/native/1":
        return json.dumps([schema, source, view, seed, role], separators=(",", ":"))
    if schema != "stack253/native/2":
        raise ValueError("Unsupported native stack capture")
    ident = validate_identity(fixture_identity)
    return json.dumps([schema, source, ident["raw_sha256"], ident["semantic_sha256"],
                       ident["version"], ident["u_reference_sha256"], view, seed, role],
                      separators=(",", ":"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("--expected-raw-sha256", required=True)
    args = parser.parse_args()
    _, identity = read_fixture(args.fixture, args.expected_raw_sha256)
    print(json.dumps(identity, sort_keys=True))
