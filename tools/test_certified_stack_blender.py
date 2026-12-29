"""Acceptance and refusal checks against the fresh #253 native host artifacts."""
from __future__ import annotations

from copy import deepcopy
import hashlib
import json
import math
import os
from pathlib import Path
import struct
import tempfile
import unittest

from build_certified_stack_blender import build
from stack253_fixture import (FIXTURE_SEMANTIC_SHA256, MAX_BYTES, U_REFERENCE, read_fixture, note_binding)
from measure_certified_stack import measure


class CertifiedStackTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        root = Path(os.environ["REACHIN_STACK253_TEST_ROOT"])
        cls.blender = Path(os.environ["REACHIN_STACK253_TEST_BLENDER"])
        cls.library = Path(os.environ["REACHIN_STACK253_TEST_LIBRARY"])
        cls.fixture = root / "accepted.json"
        cls.packed = root / "packed.blend"
        cls.raw = root / "raw"
        cls.manifest = json.loads((cls.raw / "manifest.json").read_text(encoding="utf8"))
        cls.source = hashlib.sha256(cls.packed.read_bytes()).hexdigest()
        cls.fixture_raw = hashlib.sha256(cls.fixture.read_bytes()).hexdigest()

    def test_actual_lease_geometry_and_native_pixels(self):
        receipt, identity = read_fixture(self.fixture, self.fixture_raw)
        self.assertEqual(identity["semantic_sha256"], FIXTURE_SEMANTIC_SHA256)
        self.assertEqual(identity, self.manifest["fixture_identity"])
        self.assertEqual([r["id"] for r in receipt["pieces"]], ["inner", "outer"])
        self.assertEqual([len(r["middle"]) for r in receipt["pieces"]], [526, 526])
        self.assertEqual(len(receipt["chart"]["physical"]), 553)
        self.assertEqual(len(receipt["chart"]["indices"]), 952 * 3)
        self.assertEqual(len(receipt["body"]["indices"]), 8184 * 3)
        self.assertEqual(receipt["lease"]["certificates"], receipt["lease"]["candidates"])
        stats = measure(self.raw, self.source, self.fixture_raw)
        self.assertEqual(stats["exrs"], 31)
        self.assertEqual(stats["removed_outer_max"], 0.0)
        self.assertEqual([stats["views"][v]["visible_rays"] for v in ("front", "back")], [2769, 2764])

    def test_wrong_or_oversized_fixture_never_creates_output(self):
        receipt, _ = read_fixture(self.fixture, self.fixture_raw)
        receipt["recipe"]["body_mesh_path"] = "../unapproved.obj"
        raw = json.dumps(receipt).encode()
        with tempfile.TemporaryDirectory() as tmp:
            altered = Path(tmp) / "altered.json"
            target = Path(tmp) / "refused.blend"
            for invalid in (raw, b" " * (MAX_BYTES + 1)):
                altered.write_bytes(invalid)
                with self.assertRaisesRegex(ValueError, "Unsupported geometry"):
                    build(self.blender, self.library, altered, target)
                self.assertFalse(target.exists())

    def test_output_file_remains_unchanged(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "existing.blend"
            target.write_bytes(b"original")
            with self.assertRaisesRegex(ValueError, "new .blend"):
                build(self.blender, self.library, self.fixture, target)
            self.assertEqual(target.read_bytes(), b"original")

    def test_dangling_output_link_is_not_followed(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "missing.blend"
            alias = Path(tmp) / "alias.blend"
            alias.symlink_to(target)
            with self.assertRaisesRegex(ValueError, "new .blend"):
                build(self.blender, self.library, self.fixture, alias)
            self.assertFalse(target.exists())
            self.assertTrue(alias.is_symlink())

    def test_binding_rejects_foreign_packed_source(self):
        with self.assertRaisesRegex(ValueError, "Wrong fixture or scope"):
            measure(self.raw, "f" * 64, self.fixture_raw)

    def assert_manifest_refusal(self, mutate, expected, raw_pin=None):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp)
            manifest = deepcopy(self.manifest)
            replacements = mutate(manifest) or {}
            for item in manifest["frames"]:
                name = item["name"]
                copy = target / name
                if not copy.is_symlink():
                    copy.symlink_to(self.raw / replacements.get(name, name))
            (target / "manifest.json").write_text(json.dumps(manifest), encoding="utf8")
            with self.assertRaisesRegex(ValueError, expected):
                measure(target, self.source, self.fixture_raw if raw_pin is None else raw_pin)

    def test_missing_and_duplicate_observations(self):
        def remove_last(manifest):
            manifest["frames"].pop()
        self.assert_manifest_refusal(remove_last, "Missing observation")
        self.assert_manifest_refusal(lambda m: m["frames"].append(m["frames"][0]), "duplicate role")

    def test_role_and_seed_crosswiring_rejected_even_with_updated_file_hash(self):
        def crosswire(m, substitute):
            item = next(row for row in m["frames"] if row["name"] == "front-23-both.exr")
            item["sha256"] = hashlib.sha256((self.raw / substitute).read_bytes()).hexdigest()
            return {item["name"]: substitute}
        for substitute in ("front-23-swap.exr", "front-61-both.exr"):
            with self.subTest(substitute=substitute):
                self.assert_manifest_refusal(lambda m: crosswire(m, substitute),
                                             "role, seed, or source mismatch")

    def test_shifted_camera_mask_rejected(self):
        def change_roi(m):
            del m["roi_indices"]["front"][0]
        self.assert_manifest_refusal(change_roi, "Wrong actual two-layer camera rays")


    def test_equivalent_serialization_preserves_distinct_raw_identity(self):
        raw = self.fixture.read_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            other = Path(tmp) / "reformatted.json"
            other.write_bytes(raw + b" ")
            current, identity = read_fixture(self.fixture, self.fixture_raw)
            decoded, formatted = read_fixture(other)
            self.assertEqual(current, decoded)
            self.assertEqual(formatted["semantic_sha256"], identity["semantic_sha256"])
            self.assertNotEqual(formatted["raw_sha256"], identity["raw_sha256"])
            with self.assertRaisesRegex(ValueError, "independently pinned source"):
                read_fixture(other, self.fixture_raw)

    def test_only_frozen_per_index_bounded_u_is_allowed(self):
        base, _ = read_fixture(self.fixture)
        reference = json.loads(U_REFERENCE.read_bytes())["u_f32_bits"]
        index = 202
        u = lambda delta: struct.unpack(">f", struct.pack(">I", reference[index] + delta))[0]
        with tempfile.TemporaryDirectory() as tmp:
            other = Path(tmp) / "variant.json"
            for delta in (-2, 2):
                variant = deepcopy(base)
                variant["chart"]["uv"][index][0] = u(delta)
                other.write_text(json.dumps(variant), encoding="utf8")
                result, identity = read_fixture(other)
                self.assertEqual(result["chart"]["uv"][index][0], u(delta))
                self.assertEqual(identity["semantic_sha256"], FIXTURE_SEMANTIC_SHA256)
            for bad in (u(3), u(-3), True, 0.0, math.nextafter(u(0), math.inf),
                        float("nan"), u(0) + 0.03):
                variant = deepcopy(base)
                variant["chart"]["uv"][index][0] = bad
                other.write_text(json.dumps(variant), encoding="utf8")
                with self.subTest(bad=bad), self.assertRaises(ValueError):
                    read_fixture(other)
            variant = deepcopy(base)
            variant["chart"]["uv"][index][0] = variant["chart"]["uv"][index + 1][0]
            other.write_text(json.dumps(variant), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "index"):
                read_fixture(other)

    def test_non_u_fields_and_duplicate_json_remain_exact(self):
        base, _ = read_fixture(self.fixture)
        paths = (
            ("chart", "uv", 0, 1), ("chart", "s", 0), ("chart", "stretch", 0),
            ("chart", "physical", 0), ("chart", "indices", 0),
            ("body", "positions", 0, 0), ("body", "indices", 0),
            ("pieces", 0, "middle", 0, 0), ("pieces", 1, "middle", 0, 0),
            ("pieces", 0, "order"), ("pieces", 1, "side"),
            ("recipe", "silhouette", "s_end"), ("recipe", "body_mesh_path"),
            ("lease", "certificates"), ("lease", "min_middle_m"),
            ("lease", "status"),
        )
        with tempfile.TemporaryDirectory() as tmp:
            other = Path(tmp) / "wrong.json"
            for keys in paths:
                value = deepcopy(base)
                container = value
                for key in keys[:-1]:
                    container = container[key]
                old = container[keys[-1]]
                if type(old) is float:
                    modified = math.nextafter(old, math.inf)
                elif type(old) is int:
                    modified = old + 1
                elif old is None:
                    modified = "../unapproved.obj"
                else:
                    modified = "different"
                container[keys[-1]] = modified
                other.write_text(json.dumps(value), encoding="utf8")
                with self.subTest(keys=keys), self.assertRaises(ValueError):
                    read_fixture(other)
            unknown = {**base, "extra": 1}
            other.write_text(json.dumps(unknown), encoding="utf8")
            with self.assertRaises(ValueError):
                read_fixture(other)
            other.write_text('{"schema":"duplicate",' + json.dumps(base)[1:], encoding="utf8")
            with self.assertRaisesRegex(ValueError, "Duplicate fixture field"):
                read_fixture(other)

    def test_raw_pin_and_native_note_bind_actual_source(self):
        with self.assertRaisesRegex(ValueError, "independently pinned raw"):
            measure(self.raw, self.source, "f" * 64)
        def swap_raw(m):
            m["fixture_sha256"] = "f" * 64
            m["fixture_identity"]["raw_sha256"] = "f" * 64
            for item in m["frames"]:
                item["note"] = note_binding(m["schema"], m["file_sha256"], m["fixture_identity"],
                                            item["view"], item["seed"], item["role"])
        self.assert_manifest_refusal(swap_raw, "independently pinned raw")
        # Even an alternate *claimed* pin and rewritten manifest cannot rewrite native Notes.
        self.assert_manifest_refusal(swap_raw, "role, seed, or source mismatch", raw_pin="f" * 64)
        def wrong_version(m):
            m["fixture_identity"]["version"] = "unsupported"
        self.assert_manifest_refusal(wrong_version, "Wrong certified semantic fixture")
