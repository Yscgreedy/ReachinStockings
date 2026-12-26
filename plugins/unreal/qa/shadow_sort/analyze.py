"""Linear EXR analyzer for the UE shadow/sort diagnostic; no display transforms."""
import argparse
import hashlib
import json
import math
import re
import struct
import sys
import zlib
from pathlib import Path

import numpy as np

from combine_runs import load_verified_receipts

LUMA = np.array([.2126, .7152, .0722])
LOOK_CELLS = ("socks-on", "socks-off", "bare-on", "bare-off")
LAYERS = ("bare", "near", "far", "pair-ab", "pair-ba")
SAMPLE_COUNT = 4
NATIVE_PROFILES = {"base": (1, 2), "novsm": (0, 2), "noaa": (1, 0)}
ENGINE_COUPON_ASSETS = {
    "Engine/Content/BasicShapes/Plane.uasset",
    "Engine/Content/EngineMaterials/DefaultMaterial.uasset",
    "Engine/Content/EngineMaterials/WorldGridMaterial.uasset",
}
KNOWN_HARDWARE_VENDORS = {0x10de, 0x1002, 0x8086}
GARMENT_BASE = "Reachin native garment with shared display pose: baseline"
GARMENT_MAT = "Reachin native garment with shared display pose: mat"


def check_manifest(path, profiles):
    manifest = (path.parent / "run-inputs.json").read_bytes()
    digest = hashlib.sha256(manifest).hexdigest()
    d = json.loads(manifest)
    if d.get("schema") != "reachin-shadow-inputs-v1":
        raise ValueError("invalid native input manifest")
    keys, groups = set(), {}
    for entry in d["entries"]:
        kind, file, sha = entry["kind"], entry["path"], entry["sha256"]
        if (kind, file) in keys or Path(file).is_absolute() or ".." in Path(file).parts or not re.fullmatch("[a-f0-9]{64}", sha):
            raise ValueError("invalid/duplicate input hash")
        keys.add((kind, file))
        groups.setdefault(kind, set()).add(file)
    required = {"build", "config", "fixture", "map", "material_and_mesh_asset", "engine_coupon_asset"}
    if not required <= groups.keys():
        raise ValueError("input manifest missing build/config/fixture/map/material/coupon hashes")
    for name in ("UnrealEditor-Cmd.exe", "reachin_ffi.dll", "UnrealEditor-ReachinStockingsEditor.dll",
                 "ReachinShadowSortQA.cpp", "ReachinQA.uproject"):
        if not any(Path(file).name.casefold() == name.casefold() for file in groups["build"]):
            raise ValueError(f"input manifest missing build {name}")
    for look in ("charcoal", "mist"):
        if not {f"{look}.json", f"{look}_baseline.rsk.json", f"{look}_mat.rsk.json"} <= groups["fixture"]:
            raise ValueError("input manifest missing frozen fixture recipes")
        if f"Content/RSLookdev/final/{look}/Lookdev.umap" not in groups["map"]:
            raise ValueError("input manifest missing frozen map")
        if not any(file.startswith(f"Content/RSLookdev/final/{look}/") and file.endswith(".uasset")
                   for file in groups["material_and_mesh_asset"]):
            raise ValueError("input manifest missing frozen asset dependencies")
    if not ENGINE_COUPON_ASSETS <= groups["engine_coupon_asset"]:
        raise ValueError("input manifest missing coupon engine assets")
    if any(p.get("inputs_sha256") != digest for p in profiles.values()):
        raise ValueError("native profile input manifest hash mismatch")
    return groups


def pose_vector(value, label):
    if not isinstance(value, list) or len(value) != 3 or not all(
        isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v) for v in value
    ):
        raise ValueError(f"invalid {label}")
    return tuple(value)


def transform(obj):
    return (pose_vector(obj["location_cm"], "location"),
            pose_vector(obj["rotation_pitch_yaw_roll_deg"], "rotation"),
            pose_vector(obj["scale"], "scale"))


def camera_signature(obj):
    out = transform(obj)
    if any(not isinstance(obj[k], int) or isinstance(obj[k], bool) or not (0 < obj[k] <= 4096)
           for k in ("width", "height")) or obj["projection"] not in ("orthographic", "perspective"):
        raise ValueError("invalid camera projection/size")
    for k in ("ortho_width_cm", "fov_deg"):
        if not isinstance(obj[k], (int, float)) or not math.isfinite(obj[k]) or obj[k] <= 0:
            raise ValueError("invalid camera extent")
    return (*out, obj["projection"], obj["width"], obj["height"], obj["ortho_width_cm"], obj["fov_deg"])


def signatures(scene):
    if not isinstance(scene, list) or not scene:
        raise ValueError("missing actual scene transforms")
    actors = {}
    for obj in scene:
        name, kind = obj["label"], obj["kind"]
        if not isinstance(name, str) or not name or name in actors or kind not in ("mesh", "light"):
            raise ValueError("ambiguous scene actor")
        signature = (kind, transform(obj))
        if kind == "mesh":
            if not isinstance(obj["mesh"], str) or not obj["mesh"] or not isinstance(obj["materials"], list) or not obj["materials"] or any(not isinstance(v, str) or not v for v in obj["materials"]):
                raise ValueError("missing mesh/material identity")
            if type(obj["hidden"]) is not bool or type(obj["cast_shadow"]) is not bool or type(obj["sort_priority"]) is not int:
                raise ValueError("missing scene mesh flags")
            signature = (*signature, obj["mesh"], tuple(obj["materials"]), obj["hidden"], obj["cast_shadow"], obj["sort_priority"])
        actors[name] = signature
    return actors


def verify_native_alignment(by, input_groups):
    cameras, scenes, flags = {}, {}, {}
    for (d, p, u, case), seq in by.items():
        for row, _ in seq:
            sample = row["sample"]
            sig = camera_signature(row["camera"])
            # Sweeps use a fixed path; every case and profile must record the same pose.
            key = d, u, sample
            if key in cameras and cameras[key] != sig:
                raise ValueError("nonaligned capture camera or projection")
            cameras[key] = sig
            if d == "sort":
                location = sig[0]
                expected = (8*sample-12., 0, 100) if u == "swept" else (0, 0, 100)
                if location != expected or sig[3:6] != ("orthographic", 256, 256) or sig[6] != 124:
                    raise ValueError("missing or incorrect coupon camera sweep pose")
            actors = signatures(row["scene_actors"])
            for signature in actors.values():
                if signature[0] != "mesh":
                    continue
                for asset in (signature[2], *signature[3]):
                    package = asset.split(".", 1)[0]
                    if package.startswith("/Game/"):
                        path = "Content/" + package.removeprefix("/Game/") + ".uasset"
                        if path not in input_groups["material_and_mesh_asset"]:
                            raise ValueError(f"missing captured mesh/material asset hash: {path}")
                    elif package.startswith("/Engine/"):
                        path = "Engine/Content/" + package.removeprefix("/Engine/") + ".uasset"
                        if path not in input_groups["engine_coupon_asset"]:
                            raise ValueError(f"missing captured engine asset hash: {path}")
                    else:
                        raise ValueError("captured mesh/material asset is not a frozen package")
            # TAA pass use is unknown (record show flag; never infer enabled from requested AA CVar).
            if type(row.get("taa_show_flag")) is not bool or row.get("taa_pass") != "not_instrumented":
                raise ValueError("missing actual capture show flag / TAA uncertainty")
            flag_key = p, d, u
            if flag_key in flags and flags[flag_key] != row["taa_show_flag"]:
                raise ValueError("TAA show flag changed within condition")
            flags[flag_key] = row["taa_show_flag"]
            if d == "look":
                if GARMENT_BASE not in actors or GARMENT_MAT not in actors:
                    raise ValueError("missing frozen garment control")
                if actors[GARMENT_BASE][-3] != case.startswith("bare-") or actors[GARMENT_MAT][-3] is not True:
                    raise ValueError("garment visibility does not match factorial cell")
                props = [n for n in actors if "skirt" in n.lower() or "hem" in n.lower()]
                if not props or any(actors[n][-2] != case.endswith("-on") for n in props):
                    raise ValueError("skirt/hem shadow state does not match factorial cell")
                # Strip only the deliberately controlled flags before comparison.
                normalized = {
                    n: v[:-3] + (None, v[-2], v[-1]) if n == GARMENT_BASE else
                       v[:-2] + (None, v[-1]) if n in props else v
                    for n, v in actors.items()
                }
                other_key = d, u
                if other_key in scenes and scenes[other_key] != normalized:
                    raise ValueError("nonaligned frozen scene transform/material/flags")
                scenes[other_key] = normalized
            else:
                expected_labels = {"coupon-backdrop", "coupon-light"}
                if case == "near" or case.startswith("pair-"):
                    expected_labels.add("coupon-near")
                if case == "far" or case.startswith("pair-"):
                    expected_labels.add("coupon-far")
                if not expected_labels <= actors.keys() or any(
                    label in actors and label not in expected_labels for label in ("coupon-near", "coupon-far")
                ):
                    raise ValueError("coupon layer presence differs from requested case")
                for label, z in (("coupon-backdrop", -12), ("coupon-near", 6), ("coupon-far", 0)):
                    if label in actors:
                        a = actors[label]
                        if a[1][0] != (0, 0, z) or a[1][1] != (0, 0, 0) or a[1][2] != (1, 1, 1) or a[-3:] != (False, False, 0):
                            raise ValueError("coupon layer pose or flags changed")
                # Each named actor's pose, material and flags must be identical whenever present.
                for label, value in actors.items():
                    key = d, label
                    if key in scenes and scenes[key] != value:
                        raise ValueError("coupon layer/material/transform changed between cases")
                    scenes[key] = value
    if scenes[("sort", "coupon-near")][3] == scenes[("sort", "coupon-far")][3]:
        raise ValueError("coupon pair materials are not distinguishable")
    for d, u in (("look", "charcoal"), ("look", "mist"), ("sort", "front")):
        if len({cameras[(d, u, i)] for i in range(SAMPLE_COUNT)}) != 1:
            raise ValueError("fixed camera moved between samples")



def cstring(f):
    out = bytearray()
    while (byte := f.read(1)) and byte != b"\0":
        out.extend(byte)
        if len(out) > 255:
            raise ValueError("EXR attribute/channel name too long")
    if not byte:
        raise ValueError("truncated EXR attributes")
    return out.decode("ascii")


def read_linear_exr(path):
    """Read bounded RGB scanline EXR (uncompressed, ZIPS, ZIP; half/float)."""
    with Path(path).open("rb") as f:
        if f.read(4) != b"\x76\x2f\x31\x01" or struct.unpack("<I", f.read(4))[0] != 2:
            raise ValueError("requires regular single-part scanline EXR v2")
        h = {}
        while name := cstring(f):
            kind = cstring(f)
            size, = struct.unpack("<I", f.read(4))
            if size > 65536 or name in h or len(h) >= 256:
                raise ValueError("invalid EXR header")
            h[name] = (kind, f.read(size))
        method, = h["compression"][1]
        if method not in (0, 2, 3):
            raise ValueError("EXR compression must be uncompressed, ZIPS or ZIP")
        xmin, ymin, xmax, ymax = struct.unpack("<iiii", h["dataWindow"][1])
        w, height = xmax - xmin + 1, ymax - ymin + 1
        if not (0 < w <= 4096 and 0 < height <= 4096 and w * height <= 4_194_304):
            raise ValueError("EXR dataWindow outside diagnostic bounds")
        import io
        c = io.BytesIO(h["channels"][1])
        channels = []
        while name := cstring(c):
            sample, _, sx, sy = struct.unpack("<iB3xii", c.read(16))
            if sample not in (1, 2) or (sx, sy) != (1, 1) or len(channels) >= 8:
                raise ValueError("requires nonsubsampled half/float EXR channels")
            channels.append((name, np.dtype("<f2" if sample == 1 else "<f4")))
        names = [n for n, _ in channels]
        if len(names) != len(set(names)) or not {"R", "G", "B"} <= set(names):
            raise ValueError("requires unambiguous unlayered RGB")
        block = 16 if method == 3 else 1
        num = (height + block - 1) // block
        offsets = struct.unpack(f"<{num}Q", f.read(8 * num))
        body = f.tell()
        f.seek(0, 2)
        end = f.tell()
        used, seen = np.zeros(height, dtype=bool), set()
        rgb = np.empty((height, w, 3), dtype=np.float32)
        row_bytes = w * sum(dt.itemsize for _, dt in channels)
        for offset in offsets:
            if not body <= offset <= end - 8 or offset in seen:
                raise ValueError("invalid EXR chunk offset")
            seen.add(offset)
            f.seek(offset)
            y, size = struct.unpack("<iI", f.read(8))
            y -= ymin
            rows = min(block, height - y)
            expected = rows * row_bytes
            if not 0 <= y < height or y % block or used[y:y+rows].any() or not 0 < size <= expected or offset + 8 + size > end:
                raise ValueError("invalid EXR chunk")
            data = f.read(size)
            if method and size < expected:
                z = zlib.decompressobj()
                data = z.decompress(data, expected + 1)
                if len(data) != expected or not z.eof or z.unused_data:
                    raise ValueError("invalid EXR ZIP payload")
                a = np.frombuffer(data, dtype=np.uint8).astype(np.int64)
                a[1:] -= 128
                a = np.cumsum(a).astype(np.uint8)
                restore = np.empty(expected, dtype=np.uint8)
                restore[::2], restore[1::2] = a[:(expected+1)//2], a[(expected+1)//2:]
                data = restore.tobytes()
            if len(data) != expected:
                raise ValueError("incorrect EXR block length")
            cursor = 0
            for i in range(y, y+rows):
                for name, dt in channels:
                    if name in ("R", "G", "B"):
                        rgb[i, :, "RGB".index(name)] = np.frombuffer(data, dtype=dt, count=w, offset=cursor)
                    cursor += w * dt.itemsize
            used[y:y+rows] = True
        if not used.all() or not np.isfinite(rgb).all():
            raise ValueError("incomplete or nonfinite linear image")
        return rgb


def crop(rgb, bounds):
    x, y, w, h = bounds
    if w < 3 or h < 3 or min(x, y) < 0 or x+w > rgb.shape[1] or y+h > rgb.shape[0]:
        raise ValueError(f"invalid top-left ROI {bounds} for {rgb.shape}")
    return rgb[y:y+h, x:x+w]


def stats(frames):
    rgba = np.array(frames)
    a = rgba @ LUMA
    med = np.median(a, axis=(1, 2))
    # A local high-pass diagnostic, not an unbiased noise estimator: edges/texture contribute.
    spatial = a[:, 1:-1, 1:-1] - (a[:, :-2, 1:-1] + a[:, 2:, 1:-1] + a[:, 1:-1, :-2] + a[:, 1:-1, 2:]) / 4
    return {
        "linear_y_median": float(np.median(med)),
        "linear_rgb_median": np.median(rgba, axis=(0, 1, 2)).tolist(),
        "rgb_sample_medians": np.median(rgba, axis=(1, 2)).tolist(),
        "spatial_highpass_abs_p95": float(np.percentile(np.abs(spatial), 95)),
        "spatial_highpass_variance": float(np.var(spatial)),
        "temporal_median_span": float(np.ptp(med)) if len(a) > 1 else None,
        "temporal_pixel_std_median": float(np.median(np.std(a, axis=0, ddof=1))) if len(a) > 1 else None,
        "temporal_pixel_std_p95": float(np.percentile(np.std(a, axis=0, ddof=1), 95)) if len(a) > 1 else None,
        "linear_y_mean": float(a.mean()),
    }


def read_ledger(path, kind):
    path = Path(path).resolve(strict=True)
    data = json.loads(path.read_bytes())  # UE may emit UTF-16LE with a BOM.
    if data.get("schema") != "reachin-ue-shadow-sort-v1" or data.get("capture") != "SCS_SceneColorHDR":
        raise ValueError("wrong capture schema/domain")
    items = data.get("frames")
    if not isinstance(items, list) or not items or len(items) > 2048:
        raise ValueError("invalid frame ledger")
    profiles = data.get("profiles")
    if not isinstance(profiles, dict) or not profiles:
        raise ValueError("missing renderer controls")
    measured = {name: (d["vsm"], d["aa"]) for name, d in profiles.items()}
    if kind in ("native", "native-base"):
        expected_profiles = NATIVE_PROFILES if kind == "native" else {"base": NATIVE_PROFILES["base"]}
        if measured != expected_profiles:
            raise ValueError("requires measured " + ("independent VSM/TAA settings: (1,2), (0,2), (1,0)" if kind == "native" else "baseline setting: (1,2) only"))
        for p in profiles.values():
            if p.get("exposure") != "manual_fixed" or p.get("rhi") != "D3D12_SM6":
                raise ValueError("native run missing fixed exposure/DX12 SM6 receipt")
            if (p.get("hardware_adapter") is not True or p.get("adapter_pci_vendor") not in KNOWN_HARDWARE_VENDORS
                or not isinstance(p.get("adapter_name"), str) or not p["adapter_name"].strip()
                or "warp" in p["adapter_name"].lower() or "software" in p["adapter_name"].lower()
                or p.get("taa_pass") != "not_instrumented"):
                raise ValueError("native hardware adapter or TAA pass evidence missing")
        if len({(p["adapter_name"], p["adapter_pci_vendor"]) for p in profiles.values()}) != 1:
            raise ValueError("native adapter changed across profile runs")
        check_manifest(path, profiles)
    by = {}
    files = set()
    for row in items:
        domain, profile, unit, case = (row[k] for k in ("domain", "profile", "unit", "case"))
        if profile not in profiles or (
            domain == "look" and (unit not in ("mist", "charcoal") or case not in LOOK_CELLS)
        ) or (
            domain == "sort" and (unit not in ("front", "swept") or case not in LAYERS)
        ) or domain not in ("look", "sort"):
            raise ValueError("unknown frame case")
        fn = (path.parent / row["file"]).resolve(strict=True)
        if not fn.is_relative_to(path.parent) or fn.suffix.lower() != ".exr" or fn in files:
            raise ValueError("nonlocal or duplicate EXR")
        files.add(fn)
        if type(row["sample"]) is not int or row["sample"] < 0:
            raise ValueError("invalid capture sample index")
        if kind != "historical" and (type(row.get("engine_frame")) is not int or row["engine_frame"] <= 0):
            raise ValueError("missing engine frame counter")
        gpu_ms = row.get("gpu_ms")
        if gpu_ms is not None and (not isinstance(gpu_ms, (int, float)) or not math.isfinite(gpu_ms) or gpu_ms < 0):
            raise ValueError("invalid GPU timing")
        by.setdefault((domain, profile, unit, case), []).append((row, fn))
    for seq in by.values():
        seq.sort(key=lambda q: q[0]["sample"])
        if [r["sample"] for r, _ in seq] != list(range(len(seq))):
            raise ValueError("missing/duplicate capture samples")
        engine = [r.get("engine_frame") for r, _ in seq]
        if len(engine) > 1 and (any(not isinstance(k, int) for k in engine) or
                               any(a >= b for a, b in zip(engine, engine[1:]))):
            raise ValueError("repeated captures must use distinct increasing engine frames")
    return profiles, by


def analyze(ledger, regions, kind):
    profiles, by = read_ledger(ledger, kind)
    expected = {
        (d, p, u, c)
        for p in profiles
        for d, units, cases in (
            ("look", ("mist", "charcoal"), LOOK_CELLS),
            ("sort", ("front", "swept"), LAYERS),
        )
        for u in units for c in cases
    }
    missing = sorted(expected - set(by))
    short = sorted(key for key, seq in by.items() if len(seq) < SAMPLE_COUNT)
    wrong_count = sorted(key for key, seq in by.items() if len(seq) != SAMPLE_COUNT)
    if kind in ("native", "native-base"):
        if missing or wrong_count:
            raise ValueError(f"incomplete native diagnostic: missing={missing}, wrong_count={wrong_count}")
        path = Path(ledger).resolve()
        verify_native_alignment(by, check_manifest(path, profiles))
        if path.name != "ledger.json":
            raise ValueError("native analysis requires combined ledger.json and original automation receipts")
        expected_profiles = NATIVE_PROFILES if kind == "native" else {"base": NATIVE_PROFILES["base"]}
        verified = load_verified_receipts(path.parent, expected_profiles.items())
        if json.loads(path.read_bytes()) != verified:
            raise ValueError("combined ledger differs from verified worker/automation receipts")
    sets, interaction, sorting, sort_pixels = {}, {}, {}, {}
    for (d, p, u, c), seq in by.items():
        vals = {name: [] for name in regions[d][u]["boxes"]}
        gpu, wall = [], []
        for row, fn in seq:
            rgb = read_linear_exr(fn)
            if [rgb.shape[1], rgb.shape[0]] != regions[d][u]["size"]:
                raise ValueError(f"image dimensions changed: {fn.name}")
            for name, box in regions[d][u]["boxes"].items():
                vals[name].append(crop(rgb, box))
            if row.get("gpu_ms") is not None:
                gpu.append(row["gpu_ms"])
            if row.get("capture_and_readback_wall_ms") is not None:
                ms = row["capture_and_readback_wall_ms"]
                if not isinstance(ms, (int, float)) or not math.isfinite(ms) or ms < 0:
                    raise ValueError("invalid capture/readback wall timing")
                wall.append(ms)
        if d == "sort":
            sort_pixels[p, u, c] = np.array(vals["center"], dtype=np.float64)
        sets[f"{d}/{p}/{u}/{c}"] = {
            "frames": len(seq),
            "roi": {name: stats(v) for name, v in vals.items()},
            "capture_and_readback_wall_ms_median": float(np.median(wall)) if len(wall) == len(seq) else None,
            "gpu_ms_median": float(np.median(gpu)) if len(gpu) == len(seq) else None,
        }
    for p in profiles:
        for u in ("charcoal", "mist"):
            prefix = f"look/{p}/{u}/"
            if all(prefix+c in sets for c in LOOK_CELLS):
                a, b, c, d = (sets[prefix+k]["roi"] for k in LOOK_CELLS)
                interaction[f"{p}/{u}"] = {
                    roi: {
                        "shadow_gain_socks": b[roi]["linear_y_median"] - a[roi]["linear_y_median"],
                        "shadow_gain_bare": d[roi]["linear_y_median"] - c[roi]["linear_y_median"],
                        "material_shadow_interaction": (b[roi]["linear_y_median"] - a[roi]["linear_y_median"])
                                                       - (d[roi]["linear_y_median"] - c[roi]["linear_y_median"]),
                    } for roi in a
                }
        for u in ("front", "swept"):
            prefix = f"sort/{p}/{u}/"
            if all(prefix+c in sets for c in LAYERS):
                bare, near, far, ab, ba = (sets[prefix+k]["roi"]["center"] for k in LAYERS)
                pixels_ab = sort_pixels[p, u, "pair-ab"]
                pixels_ba = sort_pixels[p, u, "pair-ba"]
                if len({len(sort_pixels[p, u, k]) for k in LAYERS}) != 1 or pixels_ab.shape != pixels_ba.shape:
                    sorting[f"{p}/{u}"] = {"classification": "inconclusive_nonmatching_sample_or_roi_count"}
                    continue
                paired = np.abs(np.array(ab["rgb_sample_medians"]) - np.array(ba["rgb_sample_medians"]))
                delta = float(paired.max())
                pixel_delta = np.abs(pixels_ab - pixels_ba)
                pixel_max = float(pixel_delta.max())
                fixed_ab = sets.get(f"sort/{p}/front/pair-ab", {"roi": {"center": ab}})["roi"]["center"]
                fixed_ba = sets.get(f"sort/{p}/front/pair-ba", {"roi": {"center": ba}})["roi"]["center"]
                floor = max(.002, 3 * max(fixed_ab["temporal_pixel_std_p95"] or 0,
                                          fixed_ba["temporal_pixel_std_p95"] or 0))
                visible = all(np.max(np.abs(np.array(layer["linear_rgb_median"]) - bare["linear_rgb_median"])) > floor
                              for layer in (near, far))
                sorting[f"{p}/{u}"] = {
                    "pair_order_max_rgb_median_delta_aligned_samples": delta,
                    "paired_pixel_abs_rgb_p95": float(np.percentile(pixel_delta, 95)),
                    "paired_pixel_abs_rgb_p99": float(np.percentile(pixel_delta, 99)),
                    "paired_pixel_abs_rgb_max": pixel_max,
                    "paired_pixel_fraction_above_diagnostic_floor": float(np.mean(np.max(pixel_delta, axis=-1) > floor)),
                    "diagnostic_floor_not_release_gate": floor,
                    "both_single_layers_visible": bool(visible),
                    "classification": ("inconclusive_invisible_control" if not visible else
                                       "order_sensitive_observed" if max(delta, pixel_max) > floor else "no_order_signal_above_floor"),
                }
    return {"status": ("observed_baseline_not_full_profile" if kind == "native-base" else
                       f"{kind}_observed_not_parity_certified"), "profiles": profiles, "sets": sets,
            "factorial": interaction, "sorting": sorting, "missing": missing, "short": short, "wrong_count": wrong_count}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--ledger", type=Path, required=True)
    ap.add_argument("--regions", type=Path, required=True)
    ap.add_argument("--kind", choices=("native", "native-base", "historical", "synthetic"), required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    try:
        report = analyze(a.ledger, json.loads(a.regions.read_text(encoding="utf-8")), a.kind)
        with a.out.open("x", encoding="utf-8") as f:
            json.dump(report, f, indent=2, allow_nan=False)
            f.write("\n")
    except (OSError, KeyError, TypeError, ValueError, struct.error, zlib.error) as e:
        print(f"invalid UE diagnostic input: {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
