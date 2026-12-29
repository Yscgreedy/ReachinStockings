"""Acceptance and refusal checks against the fresh #253 native host artifacts."""
from __future__ import annotations

from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest

from build_certified_stack_blender import FIXTURE_SHA256, MAX_BYTES, build, load_fixture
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

    def test_actual_lease_geometry_and_native_pixels(self):
        self.assertEqual(hashlib.sha256(self.fixture.read_bytes()).hexdigest(), FIXTURE_SHA256)
        receipt = load_fixture(self.fixture)
        self.assertEqual([r["id"] for r in receipt["pieces"]], ["inner", "outer"])
        self.assertEqual([len(r["middle"]) for r in receipt["pieces"]], [526, 526])
        self.assertEqual(len(receipt["chart"]["physical"]), 553)
        self.assertEqual(len(receipt["chart"]["indices"]), 952 * 3)
        self.assertEqual(len(receipt["body"]["indices"]), 8184 * 3)
        self.assertEqual(receipt["lease"]["certificates"], receipt["lease"]["candidates"])
        stats = measure(self.raw, self.source)
        self.assertEqual(stats["exrs"], 31)
        self.assertEqual(stats["removed_outer_max"], 0.0)
        self.assertEqual([stats["views"][v]["visible_rays"] for v in ("front", "back")], [2769, 2764])

    def test_wrong_or_oversized_fixture_never_creates_output(self):
        raw = self.fixture.read_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            altered = Path(tmp) / "altered.json"
            target = Path(tmp) / "refused.blend"
            for invalid in (raw + b" ", b" " * (MAX_BYTES + 1)):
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
            measure(self.raw, "f" * 64)

    def assert_manifest_refusal(self, mutate, expected):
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
                measure(target, self.source)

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
