"""Synthetic checker tests; these are not exports or native host receipts."""
import json
from pathlib import Path
import tempfile
import unittest

from check_product_export import BODY_ID, FILES, check


class TestProductExportParity(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        self.legacy = root / "legacy"
        self.product = root / "product"
        self.report = root / "report.json"
        self.receipt = {
            "report_version": 1, "status": "exported", "route": "legacy_recipe",
            "effective_recipe": "recipe.rsk.json", "file_count": 20, "display_camera": None,
            "compiler_input": {
                "solver_input": "legacy_input_available",
                "geometry_input": "legacy_input_available",
                "material_input": "legacy_input_available",
                "diagnostics": [],
                "body_binding": {"bundled": {
                    "mannequin": "cc0_female_standard", "manifest_id": BODY_ID,
                }},
                "hosts": {
                    "cli_product_document": "legacy_input_available",
                    "studio_product_document": "not_integrated",
                    "blender_product_document": "not_integrated",
                    "unreal_product_document": "not_integrated",
                },
            },
        }
        self.write_report()
        self.manifest = {"body_mesh_source": BODY_ID, "files": sorted(FILES)}
        for package in [self.legacy, self.product]:
            for name in FILES:
                path = package / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(("synthetic:" + name).encode())
            (package / "manifest.json").write_text(json.dumps(self.manifest), encoding="utf-8")

    def write_report(self):
        self.report.write_text(json.dumps(self.receipt), encoding="utf-8")

    def check(self):
        return check(self.legacy, self.product, self.report)

    def test_exact_inventory_and_bytes(self):
        hashes = self.check()
        self.assertEqual(len(hashes), 20)
        self.assertEqual(set(hashes), FILES)
        self.assertTrue(all(len(digest) == 64 for digest in hashes.values()))

    def test_single_byte_difference(self):
        (self.product / "stocking.mtlx").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "not byte-identical: stocking.mtlx"):
            self.check()

    def test_both_missing_same_file_is_not_a_pass(self):
        for package in [self.legacy, self.product]:
            (package / "textures/OpticsV1.png").unlink()
        with self.assertRaisesRegex(ValueError, "missing="):
            self.check()

    def test_extra_sidecar_in_both_packages_fails(self):
        for package in [self.legacy, self.product]:
            (package / "product.json").write_bytes(b"unexpected")
        with self.assertRaisesRegex(ValueError, "extra="):
            self.check()

    def test_same_directory_is_not_two_independent_exports(self):
        with self.assertRaisesRegex(ValueError, "independent"):
            check(self.product, self.product, self.report)

    def test_wrong_manifest_body_in_identical_outputs(self):
        self.manifest["body_mesh_source"] = "external"
        for package in [self.legacy, self.product]:
            (package / "manifest.json").write_text(json.dumps(self.manifest), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "wrong exported body source"):
            self.check()

    def test_unsupported_or_invented_host_route_receipts_fail(self):
        self.receipt["status"] = "unsupported"
        self.write_report()
        with self.assertRaisesRegex(ValueError, "not a successful"):
            self.check()
        self.receipt["status"] = "exported"
        self.receipt["compiler_input"]["hosts"]["blender_product_document"] = "legacy_input_available"
        self.write_report()
        with self.assertRaisesRegex(ValueError, "unexpected direct"):
            self.check()

    def test_report_count_and_manifest_inventory_must_match(self):
        self.receipt["file_count"] = 19
        self.write_report()
        with self.assertRaisesRegex(ValueError, "file count differs"):
            self.check()
        self.receipt["file_count"] = 20
        self.write_report()
        self.manifest["files"] = sorted(FILES)[:-1]
        (self.product / "manifest.json").write_text(json.dumps(self.manifest), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "manifest does not describe"):
            self.check()


if __name__ == "__main__":
    unittest.main()
