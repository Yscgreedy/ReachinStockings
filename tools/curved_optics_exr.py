"""Read the small float32 scanline EXRs emitted by the curved Cycles fixture.

Only the declared 64x64 RGB/RGBA, uncompressed/ZIP scanline subset is accepted.
A native Scene stamp binds the planned capture; payload hashes ignore the header.
This reader intentionally has no Blender or third-party image dependencies.
"""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import math
import struct
import zlib

MAX_FILE_BYTES = 256 * 1024


@dataclass(frozen=True)
class FloatCapture:
    mean: tuple[float, float, float]
    pixel_sha256: str
    roi_rgb: tuple[float, ...]
    header: dict[str, str]


def _cstring(data, start):
    end = data.find(b"\0", start)
    if end == -1 or end-start > 255:
        raise ValueError("malformed EXR string")
    return data[start:end].decode("ascii"), end+1


def _attributes(raw):
    if len(raw)<9 or len(raw)>MAX_FILE_BYTES:
        raise ValueError("invalid bounded EXR file size")
    magic, version = struct.unpack_from("<II", raw)
    if magic!=20000630 or version not in (2, 1026):
        raise ValueError("expected single-part scanline OpenEXR v2")
    attrs = {}
    p = 8
    while p<len(raw) and raw[p]:
        key,p = _cstring(raw,p)
        kind,p = _cstring(raw,p)
        if p+4>len(raw):
            raise ValueError("truncated EXR attribute")
        n, = struct.unpack_from("<I",raw,p)
        p += 4
        if key in attrs or n>4096 or p+n>len(raw):
            raise ValueError("duplicate/oversize/truncated EXR attribute")
        attrs[key] = (kind, raw[p:p+n])
        p += n
    if p>=len(raw):
        raise ValueError("unterminated EXR attributes")
    return attrs,p+1


def _required(attrs,key,kind):
    if key not in attrs or attrs[key][0]!=kind:
        raise ValueError(f"missing or invalid EXR {key}")
    return attrs[key][1]


def _channel_names(data, expected_names):
    names = []
    cursor = 0
    while cursor<len(data) and data[cursor]:
        name,cursor = _cstring(data,cursor)
        if cursor+16>len(data):
            raise ValueError("truncated EXR channel descriptor")
        pixel_type, linear, xs, ys = struct.unpack_from("<iB3xii",data,cursor)
        if pixel_type!=2 or linear not in (0,1) or xs!=1 or ys!=1:
            raise ValueError("expected unsampled float32 EXR channels")
        if data[cursor+5:cursor+8]!=b"\0\0\0":
            raise ValueError("invalid reserved EXR channel bytes")
        names.append(name)
        cursor+=16
    if cursor!=len(data)-1 or data[cursor:]!=b"\0" or tuple(names)!=expected_names:
        raise ValueError("unexpected EXR capture-role channels")
    return names


def _unzip_scanlines(stored, size):
    # ZIP scanline files may store uncompressed bytes if compression is no gain.
    if len(stored)==size:
        return stored
    if len(stored)>size:
        raise ValueError("oversized EXR ZIP scanline payload")
    decoder = zlib.decompressobj()
    try:
        unpacked = decoder.decompress(stored,size+1)
    except zlib.error as error:
        raise ValueError("invalid ZIP scanline stream") from error
    if len(unpacked)!=size or not decoder.eof or decoder.unused_data or decoder.unconsumed_tail:
        raise ValueError("invalid bounded ZIP scanline payload")
    predicted = bytearray(unpacked)
    for i in range(1,size):
        predicted[i] = (predicted[i-1]+predicted[i]-128)&255
    midpoint = (size+1)//2
    result = bytearray(size)
    result[0::2] = predicted[:midpoint]
    result[1::2] = predicted[midpoint:]
    return bytes(result)


def read_float_capture(raw, *, resolution, half_roi, glossy):
    if not 0<half_roi<resolution//2 or resolution!=64:
        raise ValueError("unsupported fixed curved EXR dimensions")
    attrs,offsets = _attributes(raw)
    expected_names = ("B","G","R") if glossy else ("A","B","G","R")
    names = _channel_names(_required(attrs,"channels","chlist"),expected_names)
    window = struct.pack("<4i",0,0,resolution-1,resolution-1)
    for key in ("dataWindow","displayWindow"):
        if _required(attrs,key,"box2i")!=window:
            raise ValueError("EXR dimensions or data window mismatch")
    if _required(attrs,"lineOrder","lineOrder")!=b"\0":
        raise ValueError("unsupported EXR row order")
    codec = _required(attrs,"compression","compression")
    if codec not in (b"\0",b"\3"):
        raise ValueError("unsupported EXR compression")
    if _required(attrs,"type","string")!=b"scanlineimage":
        raise ValueError("expected scanline image type")
    header = {}
    for key in ("Scene","Camera","colorInteropID","Software"):
        header[key] = _required(attrs,key,"string").decode("ascii")
    if not glossy:
        header["cycles.ViewLayer.samples"] = _required(attrs,"cycles.ViewLayer.samples","string").decode("ascii")
    if header["colorInteropID"]!="lin_rec709_scene":
        raise ValueError("EXR is not scene-linear Rec.709")
    lines_per_block = 16 if codec==b"\3" else 1
    block_count = (resolution+lines_per_block-1)//lines_per_block
    start = offsets+block_count*8
    if start>len(raw):
        raise ValueError("truncated EXR block table")
    blocks = struct.unpack_from(f"<{block_count}Q",raw,offsets)
    row_bytes = len(names)*resolution*4
    words = {name:[] for name in ("R","G","B")}
    payload_hash = hashlib.sha256()
    lo,hi = resolution//2-half_roi,resolution//2+half_roi
    for i,block in enumerate(blocks):
        # Capture writer always emits increasing scanline chunks, without holes.
        if block!=start or block+8>len(raw):
            raise ValueError("noncanonical EXR block offset")
        y,n = struct.unpack_from("<iI",raw,block)
        first_row = i*lines_per_block
        if y!=first_row or block+8+n>len(raw):
            raise ValueError("EXR Y/block size mismatch")
        row_count = min(lines_per_block,resolution-y)
        stored = raw[block+8:block+8+n]
        size = row_count*row_bytes
        decoded = _unzip_scanlines(stored,size) if codec==b"\3" else stored
        if len(decoded)!=size:
            raise ValueError("wrong EXR scanline byte count")
        payload_hash.update(decoded)
        for oy in range(row_count):
            for channel,name in enumerate(names):
                begin = oy*row_bytes+channel*resolution*4
                values = struct.unpack_from(f"<{resolution}f",decoded,begin)
                if not all(math.isfinite(v) for v in values):
                    raise ValueError("nonfinite EXR pixel")
                if name!="A" and lo<=y+oy<hi:
                    words[name].extend(values[lo:hi])
        start = block+8+n
    if start!=len(raw):
        raise ValueError("trailing EXR data")
    flattened = tuple(v for name in ("R","G","B") for v in words[name])
    means = tuple(math.fsum(words[name])/len(words[name]) for name in ("R","G","B"))
    return FloatCapture(means,payload_hash.hexdigest(),flattened,header)


def verify_capture_identity(capture, *, scene, version, samples, glossy):
    expected = {
        "Scene":scene, "Camera":"<none>" if glossy else "Coupon Camera",
        "colorInteropID":"lin_rec709_scene", "Software":"Blender "+version,
    }
    if not glossy:
        expected["cycles.ViewLayer.samples"] = str(samples)
    if capture.header!=expected:
        raise ValueError("native EXR scene, role, renderer or sample stamp mismatch")


def verify_independent_sample(first,second,context):
    """For declared stochastic positive-signal probes, never accept header-only changes."""
    delta = max(abs(a-b) for a,b in zip(first.roi_rgb,second.roi_rgb))
    if first.pixel_sha256==second.pixel_sha256 or delta<=1e-7:
        raise ValueError(f"{context}: reused/non-distinct stochastic EXR pixels")
    return delta
