import hashlib
import json
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

import numpy as np

from analyze import NATIVE_PROFILES, GARMENT_BASE, GARMENT_MAT, LOOK_CELLS, LAYERS, analyze, read_linear_exr, read_ledger, stats, verify_native_alignment


def write_exr(path, rgb, compression=3, sample=1):
    """Generate a minimal regular scanline EXR for an independent parser control."""
    h, w, _ = rgb.shape
    dtype = np.dtype("<f2" if sample == 1 else "<f4")
    header = bytearray(struct.pack("<II", 20000630, 2))
    channels = ("B", "G", "R")

    def attr(name, kind, payload):
        header.extend(name.encode() + b"\0" + kind.encode() + b"\0" + struct.pack("<I", len(payload)) + payload)
    attr("channels", "chlist", b"".join(
        n.encode() + b"\0" + struct.pack("<iB3xii", sample, 0, 1, 1) for n in channels
    ) + b"\0")
    attr("dataWindow", "box2i", struct.pack("<4i", -3, 2, w-4, h+1))
    attr("compression", "compression", bytes([compression]))
    header.extend(b"\0")
    n = 16 if compression == 3 else 1
    chunks = []
    for y in range(0, h, n):
        raw = b"".join(rgb[yy, :, "RGB".index(c)].astype(dtype).tobytes()
                       for yy in range(y, min(h, y+n)) for c in channels)
        if compression:
            swapped = np.frombuffer(raw[::2]+raw[1::2], dtype=np.uint8).astype(np.int16)
            predicted = swapped.copy()
            predicted[1:] = swapped[1:] - swapped[:-1] + 128
            compressed = zlib.compress(predicted.astype(np.uint8).tobytes())
            if len(compressed) < len(raw):
                raw = compressed
        chunks.append(struct.pack("<iI", y+2, len(raw)) + raw)
    pos = len(header) + 8*len(chunks)
    for chunk in chunks:
        header.extend(struct.pack("<Q", pos))
        pos += len(chunk)
    path.write_bytes(bytes(header)+b"".join(chunks))


class Diagnostics(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.ledger_path = self.root / "ledger.json"
        self.d = {"schema": "reachin-ue-shadow-sort-v1", "capture": "SCS_SceneColorHDR",
                  "profiles": {"base": {"vsm": 1, "aa": 2}}, "frames": []}

    def add_frame(self, domain, unit, case, value, sample=0, frame=23, profile="base"):
        name = f"{profile}-{domain}-{unit}-{case}-{sample}.exr"
        write_exr(self.root / name, np.tile(value, (12, 12, 1)))
        self.d["frames"].append(dict(domain=domain, unit=unit, case=case, profile=profile,
                                      sample=sample, engine_frame=frame, file=name))

    def save(self):
        self.ledger_path.write_text(json.dumps(self.d), encoding="utf-8")

    def test_exr_channels_compression_and_negative_data_window(self):
        y, x = np.indices((18, 23))
        ref = np.stack([x/13, y/11, (x+y)/30], axis=-1)
        for compress in (0, 2, 3):
            for pixel_type in (1, 2):
                f = self.root / f"case-{compress}-{pixel_type}.exr"
                write_exr(f, ref, compress, pixel_type)
                np.testing.assert_array_equal(read_linear_exr(f), ref.astype(np.float16 if pixel_type == 1 else np.float32))

    def test_nonfinite_is_not_a_render(self):
        f = self.root / "bad.exr"
        write_exr(f, np.full((8, 8, 3), np.nan))
        with self.assertRaisesRegex(ValueError, "nonfinite"):
            read_linear_exr(f)

    def test_old_single_frame_data_does_not_become_factorial_or_temporal(self):
        self.add_frame("look", "charcoal", "socks-on", [.2]*3)
        self.d["frames"][0].pop("engine_frame")
        self.save()
        report = analyze(self.ledger_path, {"look":{"charcoal":{"size":[12,12],"boxes":{"center":[1,1,8,8]}}}}, "historical")
        self.assertEqual(report["factorial"], {})
        self.assertIsNone(report["sets"]["look/base/charcoal/socks-on"]["roi"]["center"]["temporal_pixel_std_p95"])
        self.assertIn(("look", "base", "charcoal", "bare-off"), report["missing"])

    def test_paired_frame_repetition_must_be_distinct(self):
        self.add_frame("look", "mist", "bare-on", [.1]*3)
        self.add_frame("look", "mist", "bare-on", [.1]*3, 1)
        self.save()
        with self.assertRaisesRegex(ValueError, "distinct"):
            read_ledger(self.ledger_path, "synthetic")

    def test_factorial_and_sort_controls(self):
        for case, v in (("socks-on", .125), ("socks-off", .375), ("bare-on", .25), ("bare-off", .75)):
            self.add_frame("look", "charcoal", case, [v]*3)
        for case, rgb in (("bare", [.125]*3), ("near", [.25,.125,.125]), ("far", [.125,.125,.25]),
                          ("pair-ab", [.25,.125,.375]), ("pair-ba", [.375,.125,.25])):
            self.add_frame("sort", "front", case, rgb)
        self.save()
        cfg = {"size": [12,12], "boxes": {"center": [1,1,8,8]}}
        r = analyze(self.ledger_path, {"look":{"charcoal":cfg}, "sort":{"front":cfg}}, "synthetic")
        f = r["factorial"]["base/charcoal"]["center"]
        self.assertAlmostEqual(f["shadow_gain_socks"], .25)
        self.assertAlmostEqual(f["shadow_gain_bare"], .50)
        self.assertAlmostEqual(f["material_shadow_interaction"], -.25)
        row = r["sorting"]["base/front"]
        self.assertAlmostEqual(row["pair_order_max_rgb_median_delta_aligned_samples"], .125)
        self.assertEqual(row["classification"], "order_sensitive_observed")

    def native_manifest(self):
        entries = {
            "build": ["UnrealEditor-Cmd.exe", "ReachinQA.uproject", "ReachinShadowSortQA.cpp",
                      "UnrealEditor-ReachinStockingsEditor.dll", "reachin_ffi.dll"],
            "config": ["Config/DefaultEngine.ini"],
            "fixture": [name for look in ("charcoal", "mist")
                        for name in (f"{look}.json", f"{look}_baseline.rsk.json", f"{look}_mat.rsk.json")],
            "map": [f"Content/RSLookdev/final/{look}/Lookdev.umap" for look in ("charcoal", "mist")],
            "material_and_mesh_asset": [f"Content/RSLookdev/final/{look}/Native_baseline.uasset" for look in ("charcoal", "mist")],
            "engine_coupon_asset": ["Engine/Content/BasicShapes/Plane.uasset", "Engine/Content/EngineMaterials/DefaultMaterial.uasset",
                                    "Engine/Content/EngineMaterials/WorldGridMaterial.uasset"],
        }
        raw = json.dumps({"schema": "reachin-shadow-inputs-v1", "entries": [
            dict(kind=kind, path=name, sha256="a"*64) for kind, names in entries.items() for name in names
        ]})
        f = self.root / "run-inputs.json"
        f.write_text(raw, encoding="utf-8")
        digest = hashlib.sha256(f.read_bytes()).hexdigest()
        self.d["profiles"] = {
            name: dict(vsm=vsm, aa=aa, rhi="D3D12_SM6", exposure="manual_fixed",
                       hardware_adapter=True, adapter_name="synthetic adapter negative-control fixture",
                       adapter_pci_vendor=0x10de, taa_pass="not_instrumented", inputs_sha256=digest)
            for name, (vsm, aa) in NATIVE_PROFILES.items()
        }
        return entries

    def test_worker_ledger_encodings_preserve_unicode_and_identity(self):
        self.add_frame("look", "mist", "bare-on", [.1]*3)
        self.d["frames"][0]["label"] = "测试"
        for encoding in ("utf-8", "utf-8-sig", "utf-16"):
            self.ledger_path.write_bytes(json.dumps(self.d, ensure_ascii=False).encode(encoding))
            _, by = read_ledger(self.ledger_path, "synthetic")
            self.assertEqual(by["look", "base", "mist", "bare-on"][0][0]["label"], "测试")

    def test_baseline_mode_never_satisfies_full_native_or_missing_samples(self):
        self.native_manifest()
        self.d["profiles"] = {"base": self.d["profiles"]["base"]}
        self.add_frame("look", "mist", "bare-on", [.1]*3)
        self.ledger_path.write_bytes(json.dumps(self.d).encode("utf-16"))
        read_ledger(self.ledger_path, "native-base")
        with self.assertRaisesRegex(ValueError, "independent VSM/TAA"):
            read_ledger(self.ledger_path, "native")
        with self.assertRaisesRegex(ValueError, "incomplete native"):
            analyze(self.ledger_path, {}, "native-base")

    def test_worldgrid_manifest_required_even_with_matching_digest(self):
        self.native_manifest()
        self.add_frame("look", "mist", "bare-on", [.1]*3)
        path = self.root / "run-inputs.json"
        d = json.loads(path.read_bytes())
        d["entries"] = [e for e in d["entries"] if not e["path"].endswith("WorldGridMaterial.uasset")]
        path.write_text(json.dumps(d), encoding="utf-8")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        for profile in self.d["profiles"].values():
            profile["inputs_sha256"] = digest
        self.save()
        with self.assertRaisesRegex(ValueError, "coupon engine assets"):
            read_ledger(self.ledger_path, "native")

    def test_base_combiner_accepts_utf16_receipt_but_not_full_profile(self):
        self.native_manifest()
        self.d["profiles"] = {"base": self.d["profiles"]["base"]}
        self.add_frame("look", "mist", "bare-on", [.1]*3)
        (self.root / "base.json").write_bytes(json.dumps(self.d).encode("utf-16"))
        report = self.root / "base-automation"
        report.mkdir()
        (report / "index.json").write_bytes(json.dumps({
            "tests": [{"fullTestPath": "ReachinStockings.Lookdev.ShadowSort101", "state": "Success", "errors": 0}],
            "devices": [{"gPU": self.d["profiles"]["base"]["adapter_name"], "renderMode": "D3D12_SM6"}]
        }).encode("utf-16"))
        cmd = [sys.executable, str(Path(__file__).with_name("combine_runs.py")), str(self.root)]
        self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
        self.assertFalse(self.ledger_path.exists())
        result = subprocess.run(cmd + ["--base-only"], capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        read_ledger(self.ledger_path, "native-base")
        with self.assertRaisesRegex(ValueError, "independent VSM/TAA"):
            read_ledger(self.ledger_path, "native")

    def test_strict_native_incomplete_fails_closed(self):
        self.native_manifest()
        self.add_frame("look", "mist", "bare-on", [.1]*3)
        self.save()
        with self.assertRaisesRegex(ValueError, "incomplete native"):
            analyze(self.ledger_path, {}, "native")

    def test_missing_fourth_sweep_sample_rejected(self):
        self.native_manifest()
        for profile in NATIVE_PROFILES:
            for domain, units, cases in (("look", ("charcoal", "mist"), LOOK_CELLS),
                                         ("sort", ("front", "swept"), LAYERS)):
                for unit in units:
                    for case in cases:
                        count = 3 if (profile, domain, unit, case) == ("noaa", "sort", "swept", "pair-ba") else 4
                        for sample in range(count):
                            self.add_frame(domain, unit, case, [.1]*3, sample, sample+1, profile)
        self.save()
        with self.assertRaisesRegex(ValueError, "wrong_count=.*pair-ba"):
            analyze(self.ledger_path, {}, "native")

    def test_input_identity_and_hardware_are_required(self):
        self.native_manifest()
        self.add_frame("look", "mist", "bare-on", [.1]*3)
        self.d["profiles"]["base"]["hardware_adapter"] = False
        self.save()
        with self.assertRaisesRegex(ValueError, "hardware"):
            read_ledger(self.ledger_path, "native")
        self.d["profiles"]["base"]["hardware_adapter"] = True
        (self.root / "run-inputs.json").write_text("{}", encoding="utf-8")
        self.save()
        with self.assertRaisesRegex(ValueError, "input manifest"):
            read_ledger(self.ledger_path, "native")

    def native_alignment_rows(self, profiles):
        def pose(z=0, x=0):
            return dict(location_cm=[x,0,z], rotation_pitch_yaw_roll_deg=[0,0,0], scale=[1,1,1])
        engine_plane = "/Engine/BasicShapes/Plane.Plane"
        board = "/Engine/EngineMaterials/DefaultMaterial.DefaultMaterial"
        def material(unit):
            return f"/Game/RSLookdev/final/{unit}/Native_baseline.Native_baseline"
        def mesh(label, z, mat, hidden=False, shadow=False):
            return dict(**pose(z), kind="mesh", label=label, mesh=engine_plane, materials=[mat],
                        hidden=hidden, cast_shadow=shadow, sort_priority=0)
        by = {}
        for p in profiles:
            for d, units, cases in (("look", ("charcoal", "mist"), LOOK_CELLS),
                                    ("sort", ("front", "swept"), LAYERS)):
                for u in units:
                    for case in cases:
                        if d == "look":
                            scene = [mesh(GARMENT_BASE, 0, material(u), hidden=case.startswith("bare-")),
                                     mesh(GARMENT_MAT, 0, material(u), hidden=True),
                                     mesh("skirt", 0, board, shadow=case.endswith("-on"))]
                        else:
                            scene = [mesh("coupon-backdrop", -12, board)]
                            if case == "near" or case.startswith("pair-"):
                                scene.append(mesh("coupon-near", 6, material("charcoal")))
                            if case == "far" or case.startswith("pair-"):
                                scene.append(mesh("coupon-far", 0, material("mist")))
                            scene.append(dict(**pose(60), kind="light", label="coupon-light"))
                        rows = []
                        for i in range(4):
                            x = 8*i-12 if u == "swept" else 0
                            camera = dict(**pose(100, x), projection="orthographic", width=256, height=256,
                                          ortho_width_cm=124, fov_deg=90)
                            rows.append((dict(sample=i, camera=camera, scene_actors=scene,
                                              taa_show_flag=True, taa_pass="not_instrumented"), None))
                        by[d,p,u,case] = rows
        return by

    def test_alignment_checks_actual_sweep_poses_and_flags(self):
        groups = self.native_manifest()
        by = self.native_alignment_rows(NATIVE_PROFILES)
        verify_native_alignment(by, groups)
        bad = by["sort", "noaa", "swept", "pair-ba"][3][0]["camera"]
        bad["location_cm"][0] += 1
        with self.assertRaisesRegex(ValueError, "nonaligned|sweep"):
            verify_native_alignment(by, groups)
        bad["location_cm"][0] -= 1
        by["look", "base", "charcoal", "bare-off"][3][0]["scene_actors"][2]["cast_shadow"] = True
        with self.assertRaisesRegex(ValueError, "shadow state"):
            verify_native_alignment(by, groups)

    def test_native_baseline_complete_receipt_and_automation_required(self):
        self.native_manifest()
        self.d["profiles"] = {"base": self.d["profiles"]["base"]}
        for (domain, profile, unit, case), seq in self.native_alignment_rows(["base"]).items():
            for row, _ in seq:
                sample = row["sample"]
                file = f"{domain}-{unit}-{case}-{sample}.exr"
                write_exr(self.root / file, np.full((256, 256, 3), .25))
                self.d["frames"].append(dict(**row, domain=domain, profile=profile, unit=unit,
                                              case=case, file=file, engine_frame=sample+1))
        self.assertEqual(len(self.d["frames"]), 72)
        raw = self.root / "base.json"
        raw.write_bytes(json.dumps(self.d).encode("utf-16"))
        self.save()
        cfg = {"size": [256, 256], "boxes": {"center": [1, 1, 8, 8]}}
        regions = {"look": {"charcoal": cfg, "mist": cfg}, "sort": {"front": cfg, "swept": cfg}}
        with self.assertRaisesRegex(ValueError, "combined ledger"):
            analyze(raw, regions, "native-base")
        with self.assertRaises(FileNotFoundError):
            analyze(self.ledger_path, regions, "native-base")
        report = self.root / "base-automation"
        report.mkdir()
        index = {"tests": [{"fullTestPath": "ReachinStockings.Lookdev.ShadowSort101", "state": "Fail", "errors": 1}],
                 "devices": [{"gPU": self.d["profiles"]["base"]["adapter_name"], "renderMode": "D3D12_SM6"}]}
        receipt = report / "index.json"
        receipt.write_bytes(json.dumps(index).encode("utf-16"))
        with self.assertRaisesRegex(ValueError, "missing native receipt"):
            analyze(self.ledger_path, regions, "native-base")
        index["tests"][0].update(state="Success", errors=0)
        index["devices"][0]["gPU"] = "Unexpected adapter"
        receipt.write_bytes(json.dumps(index).encode("utf-16"))
        with self.assertRaisesRegex(ValueError, "missing native receipt"):
            analyze(self.ledger_path, regions, "native-base")
        index["devices"][0]["gPU"] = self.d["profiles"]["base"]["adapter_name"]
        receipt.write_bytes(json.dumps(index).encode("utf-16"))
        report = analyze(self.ledger_path, regions, "native-base")
        self.assertEqual(report["status"], "observed_baseline_not_full_profile")
        self.assertEqual(len(report["sets"]), 18)
        self.assertEqual(sum(v["frames"] for v in report["sets"].values()), 72)
        self.assertEqual(report["missing"], [])
        with self.assertRaisesRegex(ValueError, "independent VSM/TAA"):
            analyze(self.ledger_path, regions, "native")
        # Full valid frames but a changed ledger is not the worker's combined receipt.
        self.d["frames"][0]["capture_and_readback_wall_ms"] = 1.0
        self.save()
        with self.assertRaisesRegex(ValueError, "combined ledger differs"):
            analyze(self.ledger_path, regions, "native-base")

    def test_localized_order_difference_survives_equal_medians(self):
        for case, rgb in (("bare", [.125]*3), ("near", [.25,.125,.125]), ("far", [.125,.125,.25]),
                          ("pair-ab", [.25]*3), ("pair-ba", [.25]*3)):
            self.add_frame("sort", "front", case, rgb)
        a = np.full((12,12,3), .25)
        a[2,2] = .55
        b = np.full((12,12,3), .25)
        b[2,3] = .55
        write_exr(self.root / "base-sort-front-pair-ab-0.exr", a)
        write_exr(self.root / "base-sort-front-pair-ba-0.exr", b)
        self.save()
        cfg = {"size":[12,12], "boxes":{"center":[1,1,8,8]}}
        r = analyze(self.ledger_path, {"sort":{"front":cfg}}, "synthetic")["sorting"]["base/front"]
        self.assertEqual(r["pair_order_max_rgb_median_delta_aligned_samples"], 0.)
        self.assertGreater(r["paired_pixel_abs_rgb_max"], .29)
        self.assertGreater(r["paired_pixel_fraction_above_diagnostic_floor"], 0.)
        self.assertEqual(r["classification"], "order_sensitive_observed")

    def test_spatial_pattern_is_not_temporal_variation(self):
        frame = np.tile(np.arange(6) % 2, (6,1))[:, :, None] * np.ones(3)
        r = stats([frame, frame.copy(), frame.copy()])
        self.assertGreater(r["spatial_highpass_variance"], 0)
        self.assertEqual(r["temporal_pixel_std_p95"], 0)


if __name__ == "__main__":
    unittest.main()
