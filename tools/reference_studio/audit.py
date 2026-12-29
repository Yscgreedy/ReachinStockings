"""Independently verify #102 output names, alpha/mask/ROI identities, RGB32 channels and hashes."""

import argparse
import hashlib
import json
import struct
from pathlib import Path

import numpy as np

REGIONS = ("thigh", "knee", "calf", "ankle", "instep")
COMPONENTS = (
    "Glossy Direct",
    "Glossy Indirect",
    "Glossy Color",
    "Transmission Direct",
    "Transmission Indirect",
    "Transmission Color",
)


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def hashed(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def canonical_hash(value):
    return hashlib.sha256(
        json.dumps(
            value, sort_keys=True, separators=(",", ":"), allow_nan=False
        ).encode()
    ).hexdigest()


def linear_frames(directory, role, blender):
    # OpenEXR reads stored pixels as-is; it does not apply AgX or gamma transforms.
    import OpenEXR

    stamp = "reachin.reference-studio.v1:" + canonical_hash(role)
    rgb = None
    for filename in ("linear.exr", "passes.exr"):
        with OpenEXR.File(str(directory / filename), separate_channels=True) as f:
            check(len(f.parts) == 1, "expected single interleaved scanline part")
            header = f.header()
            check(
                header.get("Note") == stamp,
                "mismatched embedded capture role: " + filename,
            )
            check(header.get("Software") == "Blender " + blender, "wrong render host")
            sample_counts = [
                v
                for k, v in header.items()
                if k.startswith("cycles.") and k.endswith(".samples")
            ]
            check(
                sample_counts == [str(role["samples"])],
                "wrong actual Cycles sample count",
            )
            channels = f.channels()
            if filename == "linear.exr":
                check(
                    header.get("colorInteropID") == "lin_rec709_scene",
                    "not scene-linear Rec.709",
                )
                groups = [""]
            else:
                prefixes = {
                    key[: -len(".Combined.R")]
                    for key in channels
                    if key.endswith(".Combined.R")
                }
                check(len(prefixes) == 1, "render view layer count")
                prefix = prefixes.pop() + "."
                groups = [prefix + name + "." for name in ("Combined",) + COMPONENTS]
            for idx, group in enumerate(groups):
                pixels = [channels[group + ch].pixels for ch in "RGB"]
                check(
                    all(
                        p.dtype == np.float32 and p.ndim == 2 and np.isfinite(p).all()
                        for p in pixels
                    ),
                    "invalid FLOAT RGB",
                )
                if idx == 0:
                    got = np.stack(pixels, axis=2)
                    if rgb is None:
                        rgb = got
                    else:
                        check(
                            np.array_equal(rgb, got),
                            "multilayer Combined differs from linear.exr",
                        )
    return rgb


def check_metrics(entries, rgb, bare, masks):
    dims = masks["owner"].shape
    check(rgb.shape[:2] == bare.shape[:2] == dims, "camera/EXR size mismatch")
    delta = rgb - bare
    luminance = np.dot(rgb.astype(np.float64), np.array([0.2126, 0.7152, 0.0722]))
    check(len(entries) == 10, "incomplete region inventory")
    rows = {(r["side"], r["region"]): r for r in entries}
    for side_id, label in ((1, "left"), (2, "right")):
        for zone, name in enumerate(REGIONS, 1):
            row = rows[label, name]
            hit = (masks["side"] == side_id) & (masks["region"] == zone)
            use = hit & masks["paired_skin"]
            count = int(use.sum())
            check(
                row["first_hit"] == int(hit.sum()) and row["paired_skin"] == count,
                "wrong mask coverage",
            )
            check(
                row["status"] == ("observed" if count >= 16 else "insufficient"),
                "region observability mismatch",
            )
            measured = [row["linear_luma_p05_p50_p95"], row["paired_delta_rgb_mean"]]
            if count < 16:
                check(
                    measured == [None, None], "numerical claim on insufficient coverage"
                )
            else:
                truth = [
                    np.percentile(luminance[use], [5, 50, 95]),
                    delta[use].mean(axis=0, dtype=np.float64),
                ]
                for expected, given in zip(truth, measured):
                    check(
                        np.asarray(given).shape == (3,)
                        and np.allclose(expected, given, rtol=2e-6, atol=1e-8),
                        "receipt metrics disagree with independent EXR/mask recomputation",
                    )


def mask_audit(mask):
    side, region = mask["side"], mask["region"]
    hit = mask["owner"] == 1
    paired = mask["paired_skin"]
    check(hit.ndim == 2 and paired.dtype == bool, "invalid first-hit mask")
    for k in (
        "source_face",
        "source_triangle",
        "side",
        "region",
        "abs_ndotv",
        "bare_owner",
        "paired_skin",
    ):
        check(mask[k].shape == hit.shape, "camera-domain shape: " + k)
    check(
        set(np.unique(side)) <= {0, 1, 2} and set(np.unique(region)) <= set(range(6)),
        "region/side labels",
    )
    check(
        set(np.unique(mask["owner"])) <= {0, 1, 2, 3}
        and set(np.unique(mask["bare_owner"])) <= {0, 2, 3},
        "owner labels",
    )
    check(np.array_equal(paired, hit & (mask["bare_owner"] == 2)), "unpaired skin")
    check(
        np.array_equal(mask["source_face"] >= 0, hit)
        and np.array_equal(mask["source_triangle"] >= 0, hit),
        "wrong source IDs",
    )
    check(
        np.all(mask["source_triangle"][hit] < len(mask["stock_triangle_vertices"])),
        "source triangle overflow",
    )
    check(
        not np.any(side[~hit]) and not np.any(region[~hit]),
        "background labelled anatomy",
    )
    check(mask["barycentric"].shape == hit.shape + (3,), "invalid barycentric shape")
    b = mask["barycentric"][hit]
    nd = mask["abs_ndotv"][hit]
    check(
        np.isfinite(b).all()
        and b.min() >= -0.005
        and b.max() <= 1.005
        and np.max(np.abs(b.sum(axis=1) - 1)) < 1e-5,
        "unresolved barycentric",
    )
    check(
        np.isnan(mask["barycentric"][~hit]).all()
        and np.isnan(mask["abs_ndotv"][~hit]).all(),
        "invalid no-hit data",
    )
    check(
        np.isfinite(nd).all() and nd.min() >= 0 and nd.max() <= 1, "invalid view cosine"
    )
    result = {}
    for side_id, label in ((1, "left"), (2, "right")):
        table = {}
        for idx, region_name in enumerate(REGIONS, 1):
            y, x = np.where(paired & (side == side_id) & (region == idx))
            center = None
            if len(x) >= 16:
                i = np.argmin((x - np.median(x)) ** 2 + (y - np.median(y)) ** 2)
                center = [int(x[i]), int(y[i])]
            table[region_name] = dict(
                paired=int(len(x)), median_nearest_px_top_left=center
            )
        result[label] = table
    return result


def check_display(path, w, h, role):
    expected = (
        "Note" + chr(0) + "reachin.reference-studio.v1:" + canonical_hash(role)
    ).encode()
    with path.open("rb") as stream:
        check(stream.read(8) == bytes.fromhex("89504e470d0a1a0a"), "not a PNG")
        head = False
        stamp = False
        while True:
            raw = stream.read(8)
            check(len(raw) == 8, "incomplete PNG")
            size, kind = struct.unpack(">I4s", raw)
            if kind == b"IHDR":
                data = stream.read(size)
                check(
                    len(data) == 13
                    and struct.unpack_from(">II", data) == (w, h)
                    and data[8] == 8,
                    "invalid display PNG",
                )
                head = True
            elif kind == b"tEXt":
                text = stream.read(size)
                if text.startswith(b"Note" + bytes(1)):
                    check(
                        not stamp and text == expected,
                        "display PNG belongs to a different capture",
                    )
                    stamp = True
            else:
                stream.seek(size, 1)
            check(len(stream.read(4)) == 4, "incomplete PNG chunk")
            if kind == b"IEND":
                break
        check(head and stamp, "missing PNG camera geometry or capture role")


def verify(path, fixture, partial=False, expected_manifest=None):
    observed_manifest = hashed(path / "manifest.json")
    if expected_manifest is not None:
        check(
            observed_manifest == expected_manifest,
            "manifest differs from the independently retained receipt",
        )
    manifest = json.loads((path / "manifest.json").read_text())
    case = json.loads(fixture.read_text(encoding="utf-8"))
    check(
        manifest["schema"] == case["schema"] == "reachin.reference-studio.v1"
        and manifest["status"] == "complete"
        and manifest["sample"] == case["sample"],
        "wrong or incomplete capture",
    )
    check(
        manifest["original_full_lod_attempt"] == case["original_full_lod_attempt"],
        "LOD history drift",
    )
    stage = json.loads((path / "stage.json").read_text())
    check(canonical_hash(stage) == manifest["fixed_stage_sha256"], "stage mismatch")
    check(
        stage["path_settings"]["samples"] == manifest["samples"],
        "stage/receipt sample count mismatch",
    )
    check(
        set(manifest["materials"]) == set(case["sources"]), "source inventory mismatch"
    )
    read_recipe = lambda inp: json.loads(
        (fixture.parent / inp["recipe"]).read_text(encoding="utf-8-sig")
    )
    baseline = read_recipe(case["sources"]["native"])
    for key, inp in case["sources"].items():
        if key in ("low_oil_no_coat", "roughness_only"):
            changes = (
                {"oiliness": 0.0, "coat_weight_override": 0.0}
                if key == "low_oil_no_coat"
                else {"specular_roughness_override": 0.55}
            )
            candidate = read_recipe(inp)
            check(
                candidate["textile"] == baseline["textile"] | changes,
                "wrong isolated textile controls",
            )
            for section in set(candidate) | set(baseline):
                # An effective native recipe can additionally record the supplied body.
                # The actual selected source geometry is locked and reprojected independently.
                if section not in ("textile", "body_input", "body_mesh_required"):
                    check(
                        candidate.get(section) == baseline.get(section),
                        "unrelated recipe section changed: " + section,
                    )

        src = manifest["materials"][key]
        for name, actual in (
            ("recipe", "effective_recipe_sha256"),
            ("blend", "blend_sha256"),
        ):
            check(
                hashed((fixture.parent / inp[name]).resolve())
                == inp[name + "_sha256"]
                == src[actual],
                "fixture/source mismatch: " + key + "/" + name,
            )
        check(
            src["generator"] == inp["generator"] and src["material"] == inp["material"],
            "wrong source role",
        )
    mask_path = path / "first-hit.npz"
    check(
        hashed(mask_path) == manifest["first_hit_sha256"], "first-hit digest mismatch"
    )
    with np.load(mask_path, allow_pickle=False) as m:
        area = mask_audit(m)
        masks = {k: m[k] for k in ("owner", "side", "region", "paired_skin")}
    h, w = masks["owner"].shape
    check(
        [w, h] == stage["camera"]["resolution"], "camera/geometry resolution mismatch"
    )
    rigs = set(manifest["lights"])
    all_rigs = {"strip", "broad", "rim"}
    check(
        rigs and rigs <= all_rigs and (partial or rigs == all_rigs),
        "incomplete lighting inventory",
    )
    lanes = set(manifest["requested_lanes"])
    mandatory = set(case["sources"]) | {"bare", "skirt_shadow_off"}
    check(lanes in (mandatory, mandatory | {"repeat"}), "incorrect lane inventory")
    entries = {(e["rig"], e["lane"]): e for e in manifest["observations"]}
    check(
        len(entries) == len(manifest["observations"])
        and set(entries) == {(r, l) for r in rigs for l in lanes},
        "incomplete observation matrix",
    )
    repeat = {}
    for rig in sorted(rigs):
        light = manifest["lights"][rig]
        bare = None
        native = None
        check(
            light["type"] == "AREA"
            and light["shape"] == "RECTANGLE"
            and light["normalize"]
            and np.isclose(light["width_m"], 0.80 if rig == "broad" else 0.09)
            and np.isclose(light["height_m"], 1.05)
            and light["power_w"] == 55.0
            and np.allclose(light["aim"], case["target_m"], rtol=0, atol=1e-7),
            "wrong rig specification",
        )
        for lane in ["bare", "native"] + sorted(lanes - {"bare", "native"}):
            entry = entries[rig, lane]
            source = lane if lane in case["sources"] else "native"
            check(
                entry["path"] == rig + "-" + lane and entry["source"] == source,
                "ambiguous capture",
            )
            m = manifest["materials"][source]
            seed = manifest["seed"] + int(lane == "repeat")
            role = dict(
                sample=case["sample"],
                rig=rig,
                lane=lane,
                stage=manifest["fixed_stage_sha256"],
                mask_sha256=manifest["first_hit_sha256"],
                material_source=source,
                material_sha256=m["rendered_material_graph_sha256"],
                recipe_sha256=m["effective_recipe_sha256"],
                blend_sha256=m["blend_sha256"],
                light_sha256=canonical_hash(light),
                garment_hidden=lane == "bare",
                skirt_shadows={
                    k: (lane != "skirt_shadow_off")
                    for k in case["skirt_shadow_objects"]
                },
                seed=seed,
                samples=manifest["samples"],
            )
            check(
                entry["role"] == role and entry["seed"] == seed,
                "capture role inconsistency",
            )
            directory = path / entry["path"]
            files = entry["files_sha256"]
            check(
                set(files) == {"display.png", "linear.exr", "passes.exr"},
                "missing capture files",
            )
            for name, sha in files.items():
                check(
                    hashed(directory / name) == sha,
                    "digest mismatch: " + entry["path"] + "/" + name,
                )
            rgb = linear_frames(directory, role, manifest["blender"])
            check_display(directory / "display.png", w, h, role)
            if lane == "bare":
                bare = rgb
            if lane == "native":
                native = rgb
            check_metrics(entry["metrics"], rgb, bare, masks)
            if lane == "repeat":
                d = np.abs(native[masks["paired_skin"]] - rgb[masks["paired_skin"]])
                check(
                    np.any(d > 1e-7),
                    "repeat uninformative: dressed and independent seed are identical",
                )
                repeat[rig] = {
                    "mean_abs_rgb": float(d.mean(dtype="f8")),
                    "p95_abs_rgb": float(np.percentile(d, 95)),
                }
    return dict(
        sample=case["sample"],
        manifest_sha256=observed_manifest,
        dimensions=[w, h],
        captures=len(entries),
        anchors=area,
        repeat_noise=repeat,
        stage_sha256=manifest["fixed_stage_sha256"],
        mask_sha256=manifest["first_hit_sha256"],
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("directory", type=Path)
    p.add_argument("--fixture", type=Path, required=True)
    p.add_argument(
        "--expected-manifest-sha256", help="independently retained producer receipt"
    )
    p.add_argument(
        "--partial",
        action="store_true",
        help="explicitly allow a subset of the three lights",
    )
    args = p.parse_args()
    print(
        json.dumps(
            verify(
                args.directory,
                args.fixture,
                args.partial,
                args.expected_manifest_sha256,
            ),
            indent=2,
        )
    )
