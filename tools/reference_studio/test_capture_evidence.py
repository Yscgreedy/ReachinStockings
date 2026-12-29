"""Run after the public smoke demo: set RS_STUDIO_CAPTURE and RS_STUDIO_FIXTURE."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import unittest


from audit import verify


@unittest.skipUnless(
    os.getenv("RS_STUDIO_CAPTURE") and os.getenv("RS_STUDIO_FIXTURE"),
    "requires rendered public fixture",
)
class CapturedEvidence(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name) / "copy"

        def link_or_copy(src, dst):
            try:
                return os.link(src, dst)
            except OSError:
                return shutil.copy2(src, dst)

        shutil.copytree(
            os.environ["RS_STUDIO_CAPTURE"], self.root, copy_function=link_or_copy
        )
        self.path = self.root / "manifest.json"
        self.case = Path(os.environ["RS_STUDIO_FIXTURE"])
        self.m = json.loads(self.path.read_text())
        self.original_sha = hashlib.sha256(self.path.read_bytes()).hexdigest()

    def save(self):
        self.path.unlink()
        self.path.write_text(json.dumps(self.m))

    def test_accepted_complete_pinned(self):
        self.assertEqual(
            verify(self.root, self.case, expected_manifest=self.original_sha)[
                "captures"
            ],
            15,
        )

    def test_edited_luminance_rejected_against_pixels(self):
        entries = [e for e in self.m["observations"] if e["lane"] == "native"]
        row = next(r for r in entries[0]["metrics"] if r["status"] == "observed")
        row["linear_luma_p05_p50_p95"][1] += 0.125
        self.save()
        with self.assertRaisesRegex(ValueError, "recomputation"):
            verify(self.root, self.case)

    def test_edited_delta_rejected_against_bare(self):
        row = next(
            r
            for e in self.m["observations"]
            if e["lane"] == "native"
            for r in e["metrics"]
            if r["status"] == "observed"
        )
        row["paired_delta_rgb_mean"][2] += 0.125
        self.save()
        with self.assertRaisesRegex(ValueError, "recomputation"):
            verify(self.root, self.case)

    def test_seed_relabel_rejected(self):
        entry = next(e for e in self.m["observations"] if e["lane"] == "repeat")
        entry["seed"] = self.m["seed"]
        self.save()
        with self.assertRaisesRegex(ValueError, "role inconsistency"):
            verify(self.root, self.case)

    def test_swapped_exr_even_with_matching_file_sha_rejected(self):
        a = next(e for e in self.m["observations"] if e["lane"] == "repeat")
        b = next(
            e
            for e in self.m["observations"]
            if e["rig"] == a["rig"] and e["lane"] == "native"
        )
        dest = self.root / a["path"] / "linear.exr"
        dest.unlink()
        shutil.copy(self.root / b["path"] / "linear.exr", dest)
        a["files_sha256"]["linear.exr"] = b["files_sha256"]["linear.exr"]
        self.save()
        with self.assertRaisesRegex(ValueError, "embedded capture role"):
            verify(self.root, self.case)

    def test_swapped_display_even_with_matching_sha_rejected(self):
        a = next(e for e in self.m["observations"] if e["lane"] == "repeat")
        b = next(
            e
            for e in self.m["observations"]
            if e["rig"] == a["rig"] and e["lane"] == "native"
        )
        dest = self.root / a["path"] / "display.png"
        dest.unlink()
        shutil.copy(self.root / b["path"] / "display.png", dest)
        a["files_sha256"]["display.png"] = b["files_sha256"]["display.png"]
        self.save()
        with self.assertRaisesRegex(ValueError, "different capture"):
            verify(self.root, self.case)

    def test_missing_lane_rejected(self):
        self.m["observations"].pop()
        self.save()
        with self.assertRaisesRegex(ValueError, "incomplete observation matrix"):
            verify(self.root, self.case)

    def test_external_receipt_pin_rejects_rewrite(self):
        self.m["runner_source"] = "rewritten"
        self.save()
        with self.assertRaisesRegex(ValueError, "independently retained"):
            verify(self.root, self.case, expected_manifest=self.original_sha)


if __name__ == "__main__":
    unittest.main()
