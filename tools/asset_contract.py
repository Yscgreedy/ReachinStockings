# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13"]
# ///
"""Sample the Rust export or compare a host's V1 report. No GPU required."""

import argparse
import json
import math
import struct
import zlib
from pathlib import Path

from jsonschema import Draft202012Validator, ValidationError
from PIL import Image

FIXTURE = Path(__file__).resolve().parents[1] / "validation" / "asset-v1"
# Offsets into the LOD0 triangle index stream, not welded vertex IDs.
CORNERS = {
    "ankle": (2071, 6812),
    "calf": (1660, 6203),
    "knee": (1335, 5874),
    "thigh": (424, 4967),
    "welt": (180, 4719),
}
TOLERANCE = {
    "material": 1e-6,
    "position_m": 1e-5,
    "normal": 1e-4,
    "tangent": 1e-4,
    "uv": 1e-6,
    "optics_rgb8": 1,
    "alpha8": 1,
}


def load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def material_input(recipe):
    # The pose panel also stores mannequin selection. Compare that separately.
    return {k: v for k, v in recipe.items() if k not in ("pose", "style")} | {
        "profile": recipe["style"]["profile"]
    }


def read_mesh(path):
    """Only the tightly packed single-buffer layout of our engineering GLB."""
    data = path.read_bytes()
    magic, version, size, length, tag = struct.unpack_from("<4sIII4s", data)
    if (magic, version, size, tag) != (b"glTF", 2, len(data), b"JSON"):
        raise ValueError("expected GLB 2.0")
    end = 20 + length
    doc = json.loads(data[20:end])
    binary = memoryview(data)[end + 8 :]
    if struct.unpack_from("<I4s", data, end) != (len(binary), b"BIN\0"):
        raise ValueError("invalid BIN chunk")
    primitive = doc["meshes"][0]["primitives"][0]
    if primitive.get("mode", 4) != 4:
        raise ValueError("expected triangle list")

    def accessor(index, kind, fmt):
        a = doc["accessors"][index]
        v = doc["bufferViews"][a["bufferView"]]
        layout = struct.Struct("<" + fmt)
        if (
            a["type"] != kind
            or a["componentType"] != (5125 if fmt == "I" else 5126)
            or "sparse" in a
            or v["buffer"] != 0
            or v.get("byteStride", layout.size) != layout.size
        ):
            raise ValueError(f"unsupported accessor {index}")
        start = v.get("byteOffset", 0)
        offset = a.get("byteOffset", 0)
        stop = offset + a["count"] * layout.size
        if stop > v["byteLength"] or start + stop > len(binary):
            raise ValueError(f"truncated accessor {index}")
        return binary[start + offset : start + stop]

    attrs = primitive["attributes"]
    arrays = {}
    for key, width in (
        ("POSITION", 3),
        ("NORMAL", 3),
        ("TANGENT", 4),
        ("TEXCOORD_0", 2),
    ):
        raw = accessor(attrs[key], f"VEC{width}", f"{width}f")
        arrays[key] = list(struct.iter_unpack(f"<{width}f", raw))
    raw = accessor(primitive["indices"], "SCALAR", "I")
    indices = [i for (i,) in struct.iter_unpack("<I", raw)]
    count = len(arrays["POSITION"])
    if (
        len(indices) % 3
        or max(indices) >= count
        or any(len(a) != count for a in arrays.values())
    ):
        raise ValueError("inconsistent GLB indices or attributes")
    material = doc["materials"][primitive["material"]]
    return arrays, indices, f"{zlib.crc32(raw):08x}", material["extensions"]


def sample(folder):
    recipe = load(folder / "recipe.rsk.json")
    if material_input(recipe) != material_input(load(FIXTURE / "black.rsk.json")):
        raise ValueError("asset recipe differs from black.rsk.json")
    manifest = load(folder / "manifest.json")
    mesh, indices, checksum, ext = read_mesh(folder / "stocking_lod0.glb")
    pbr = load(folder / "openpbr_material.json")
    # Keep the portable subset and parameters requiring the sidecar distinct.
    material = {
        "glb_coat": ext["KHR_materials_clearcoat"]["clearcoatFactor"],
        "glb_anisotropy": ext["KHR_materials_anisotropy"]["anisotropyStrength"],
        "glb_sheen": ext["KHR_materials_sheen"]["sheenColorFactor"],
        "specular_ior": pbr["specular_ior"],
        "specular_roughness": pbr["specular_roughness"],
        **pbr["stocking_ext"],
    }
    topology = manifest["style_topology"]["lods"][0]
    if not topology["matches_style"] or manifest["optics"]["version"] != 1:
        raise ValueError("expected matching topology and Optics V1")
    samples = []
    with (
        Image.open(folder / "textures/OpticsV1.png") as optics,
        Image.open(folder / "textures/BaseColor.png") as color,
    ):
        if (optics.size, optics.mode, color.size, color.mode) != (
            (512, 512),
            "RGB",
            (512, 512),
            "RGBA",
        ):
            raise ValueError("unexpected image format")
        for region, pair in CORNERS.items():
            for side, corner in zip(("negative_x", "positive_x"), pair):
                vertex = indices[corner]
                uv = mesh["TEXCOORD_0"][vertex]
                pixel = (int((uv[0] % 1) * 512), min(511, max(0, int(uv[1] * 512))))
                samples.append(
                    {
                        "region": region,
                        "side": side,
                        "corner": corner,
                        "position_m": mesh["POSITION"][vertex],
                        "normal": mesh["NORMAL"][vertex],
                        "tangent": mesh["TANGENT"][vertex],
                        "uv": uv,
                        "pixel": pixel,
                        "optics_rgb8": optics.getpixel(pixel),
                        "alpha8": color.getpixel(pixel)[3],
                    }
                )
    return {
        "version": 1,
        "fixture": "sheer_20d_black",
        "mannequin": recipe["pose"]["mannequin"],
        "body_source": manifest["body_mesh_source"],
        "fit": recipe["export"].get("fit_basis", "preview_shape"),
        "space": "RH_Y_UP_m",
        "pose": "bind",
        "lod": 0,
        "resolution": 512,
        "vertex_count": len(mesh["POSITION"]),
        "triangles": len(indices) // 3,
        "index_crc32": checksum,
        "piece_triangles": sorted(p["triangles"] for p in topology["pieces"]),
        "material": material,
        "samples": samples,
    }


def validate(report):
    schema = load(FIXTURE / "report.schema.json")
    Draft202012Validator.check_schema(schema)
    Draft202012Validator(schema).validate(report)


def compare(report):
    expected = load(FIXTURE / "expected.json")
    validate(expected)
    validate(report)

    def visit(actual, ref, path, field):
        if isinstance(ref, dict):
            for key, value in ref.items():
                visit(
                    actual[key],
                    value,
                    f"{path}.{key}",
                    field if field == "material" else key,
                )
        elif isinstance(ref, list):
            for i, value in enumerate(ref):
                visit(actual[i], value, f"{path}[{i}]", field)
        elif field in TOLERANCE:
            if not math.isfinite(actual) or abs(actual - ref) > TOLERANCE[field]:
                raise ValueError(
                    f"{path}: {actual} vs {ref} (absolute tolerance {TOLERANCE[field]})"
                )
        elif actual != ref:
            raise ValueError(f"{path}: {actual} vs {ref}")

    visit(report, expected, "$", "")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--package", type=Path)
    source.add_argument("--report", type=Path)
    parser.add_argument(
        "--write-report", type=Path, help="write a new candidate, never overwrite"
    )
    args = parser.parse_args()
    try:
        if args.package:
            report = json.loads(json.dumps(sample(args.package), allow_nan=False))
        else:
            report = load(args.report)
        validate(report)
        if args.write_report:
            with args.write_report.open("x", encoding="utf-8") as out:
                json.dump(report, out, indent=2, allow_nan=False)
                out.write("\n")
        compare(report)
    except ValidationError as error:
        parser.exit(1, f"asset-v1: {error.json_path}: {error.message}\n")
    except (ValueError, OSError, KeyError, IndexError, struct.error) as error:
        parser.exit(1, f"asset-v1: {error}\n")
    print(
        f"asset-v1 OK: {report['triangles']} triangles, {len(report['samples'])} samples"
    )


if __name__ == "__main__":
    main()
