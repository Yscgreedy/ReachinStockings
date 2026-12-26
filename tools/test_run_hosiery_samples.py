# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13"]
# ///
"""Synthetic fault controls for #233. No CLI/renderer output is claimed."""
from copy import deepcopy
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from jsonschema import ValidationError
from PIL import Image

import asset_contract
import check_hosiery_samples as contract
import run_hosiery_samples as runner


def synthetic_glb(path):
    views, accessors, binary = [], [], bytearray()
    attributes = {}
    for name, fmt, kind, values in (
        ("POSITION", "3f", "VEC3", [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.)]),
        ("NORMAL", "3f", "VEC3", [(0., 0., 1.)] * 3),
        ("TANGENT", "4f", "VEC4", [(1., 0., 0., 1.)] * 3),
        ("TEXCOORD_0", "2f", "VEC2", [(0., 0.), (1., 0.), (0., 1.)]),
        ("indices", "I", "SCALAR", [(0,), (1,), (2,)]),
    ):
        raw = b"".join(struct.pack("<" + fmt, *row) for row in values)
        i = len(accessors)
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(raw)})
        binary.extend(raw)
        accessors.append({"bufferView": i, "type": kind, "count": len(values),
                          "componentType": 5125 if name == "indices" else 5126})
        if name == "indices":
            indices = i
        else:
            attributes[name] = i
    doc = {"meshes": [{"primitives": [{"attributes": attributes, "indices": indices,
                                     "material": 0}]}],
           "bufferViews": views, "accessors": accessors, "materials": [{"extensions": {}}]}
    encoded = json.dumps(doc).encode()
    encoded += b" " * (-len(encoded) % 4)
    path.write_bytes(struct.pack("<4sII", b"glTF", 2, 28 + len(encoded) + len(binary)) +
                     struct.pack("<I4s", len(encoded), b"JSON") + encoded +
                     struct.pack("<I4s", len(binary), b"BIN\0") + binary)


def synthetic_package(package, recipe):
    package.mkdir()
    (package / "textures").mkdir()
    runner.write_json(package / "recipe.rsk.json", recipe)
    manifest = {
        "body_mesh_source": runner.BODY_SOURCES[recipe["pose"]["mannequin"]],
        "macro_resolution": 512, "micro_resolution": 256,
        "lod_budgets": {"lod0_tris": 1},
        "optics": {"version": 1, "encoding": "linear_rgb8", "channels": {
            "r": "dynamic_projected_coverage", "g": "covered_transmission_at_normal_incidence",
            "b": "static_opacity",
        }},
        "industrial_derived": {"estimated_denier": 20.0, "areal_density_gsm": 5.0,
                               "cover_factor": 0.2},
        "static_contact_lod0": {"reference": "mesher offset envelope",
                                "mean_gap_m": 0.001, "max_gap_m": 0.002},
    }
    if recipe["export"].get("fit_basis") == "target_neutral":
        manifest["garment_fit"] = {"basis": "target_neutral", "design_thigh_squish": 0.38,
                                   "generation_thigh_squish": 0.0}
    runner.write_json(package / "manifest.json", manifest)
    runner.write_json(package / "openpbr_material.json",
                      {"stocking_ext": {"denier": recipe["textile"]["denier"]},
                       "specular_roughness": 0.3, "specular_roughness_anisotropy": 0.5,
                       "specular_ior": 1.54})
    synthetic_glb(package / "stocking_lod0.glb")
    Image.new("RGB", (512, 512), (100, 50, 0)).save(package / "textures/OpticsV1.png")
    Image.new("RGBA", (512, 512), (0, 0, 0, 50)).save(package / "textures/BaseColor.png")


class RunnerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = contract.load()
        contract.validate(cls.data)

    def setUp(self):
        self.definitions = runner.plan(self.data)
        self.cases = [runner.initial_case(d) for d in self.definitions]
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.binary = self.root / "mock-cli"

    def fake_cli(self, command, **kwargs):
        synthetic_package(Path(command[5]), runner.load_json(Path(command[3])))
        return subprocess.CompletedProcess(command, 0)

    def simulated_report(self):
        # Explicit mock subprocess receipts for schema/status tests only.
        with patch.object(runner.subprocess, "run", side_effect=self.fake_cli), patch.object(
                asset_contract, "sample", return_value=asset_contract.load(
                    asset_contract.FIXTURE / "expected.json")):
            for case in self.cases:
                runner.run_case(self.data, case, self.binary, self.root, 10)
        return runner.report(self.data, self.cases, "a" * 64)

    def test_plan_covers_bodies_but_leaves_unsupported_products_unknown(self):
        receipt = runner.report(self.data, self.cases, None)
        runner.validate_report(receipt, self.data)
        self.assertEqual(len(receipt["cases"]), 5)
        self.assertEqual(receipt["samples"]["white_rib"]["actual_status"]["geometry"], "unsupported")
        self.assertEqual(receipt["samples"]["black_20d"]["actual_status"]["geometry"], "not_run")
        self.assertEqual(receipt["samples"]["terry_sport"]["planned_frames_per_host"], 120)
        self.assertEqual(receipt["samples"]["black_20d"]["executed_frames"], 0)

    def test_recipes_preserve_legacy_bytes_and_derive_independent_neutral_inputs(self):
        self.assertEqual(runner.recipe_for(self.data, self.definitions[0]),
                         (runner.ROOT / self.data["assets"]["black"]["path"]).read_bytes())
        self.assertEqual(self.definitions[0]["fit_basis"], "preview_shape")
        for definition in self.definitions[1:]:
            recipe = json.loads(runner.recipe_for(self.data, definition))
            self.assertEqual(recipe["export"]["fit_basis"], "target_neutral")
            self.assertFalse(recipe["export"]["export_lods"])
            self.assertEqual(recipe["silhouette"]["thigh_squish"], 0.38)
            self.assertEqual(recipe["pose"]["mannequin"], definition["body"])
            self.assertEqual(recipe["pose"]["preset"], "relaxed")
            if definition["sample"] == "opaque_100d":
                self.assertEqual(recipe["textile"]["denier"], 100)
                self.assertEqual(recipe["industrial"]["components"][1]["linear_density"], 94)
            else:
                self.assertEqual(recipe["textile"]["denier"], 20)
                self.assertEqual(recipe["industrial"]["components"][1]["linear_density"], 15)

    def test_plan_cannot_claim_host_or_physical_success(self):
        receipt = runner.report(self.data, self.cases, None)
        for backend in ("studio_required_device", "blender", "unreal", "physical", "linear_exr"):
            corrupted = deepcopy(receipt)
            corrupted["backends"][backend]["actual_status"] = "pass"
            with self.assertRaises((ValueError, ValidationError)):
                runner.validate_report(corrupted, self.data)

    def test_report_rejects_version_duplicate_case_and_fake_plan_execution(self):
        receipt = runner.report(self.data, self.cases, None)
        for mutate in (
            lambda r: r.update(schema="reachin.hosiery-runner-report.v2"),
            lambda r: r["cases"].__setitem__(1, deepcopy(r["cases"][0])),
            lambda r: r["cases"][0].update(actual_status="pass"),
        ):
            bad = deepcopy(receipt)
            mutate(bad)
            with self.assertRaises((ValueError, ValidationError)):
                runner.validate_report(bad, self.data)

    def test_package_diagnostics_source_units_and_optical_domain(self):
        case = self.cases[1]
        recipe = json.loads(runner.recipe_for(self.data, case))
        package = self.root / "package"
        synthetic_package(package, recipe)
        measured = runner.checked_package(self.data, case, recipe, package)
        self.assertEqual(measured["geometry"]["triangles"], 1)
        self.assertEqual(measured["geometry"]["surface_area_m2"], 0.5)
        self.assertEqual(measured["geometry"]["generation_thigh_squish"], 0.0)
        self.assertEqual(measured["geometry"]["offset_envelope_gap"]["reference"],
                         "mesher offset envelope")
        self.assertEqual(measured["optics"]["coverage_mean"], 100 / 255)
        self.assertEqual(measured["optics"]["domain"], "all_texture_texels_not_surface_or_camera")
        self.assertEqual(len(measured["files_sha256"]), 6)
        self.assertEqual(measured["material"]["nominal_industrial"]["areal_density_gsm"], 5.0)

    def test_raw_optics_accepts_static_dynamic_and_one_code_rounding(self):
        with (Image.new("RGB", (2, 2), (100, 50, 0)) as optics,
              Image.new("RGBA", (2, 2), (0, 0, 0, 50)) as color):
            optics.putpixel((0, 0), (0, 0, 70))
            color.putpixel((0, 0), (0, 0, 0, 70))
            color.putpixel((1, 0), (0, 0, 0, 49))
            color.putpixel((0, 1), (0, 0, 0, 51))
            optics.putpixel((1, 1), (0, 0, 0))
            color.putpixel((1, 1), (0, 0, 0, 0))
            runner.check_raw_optics(optics, color)

    def test_package_rejects_corrupt_optics_texels_even_away_from_samples(self):
        case = self.cases[1]
        recipe = json.loads(runner.recipe_for(self.data, case))
        package = self.root / "package"
        synthetic_package(package, recipe)
        # One bad texel at the last image position, so a summary or sparse
        # corner sample cannot establish full-image validity.
        for rgb, alpha, reason in (
            ((60, 61, 0), 0, "G exceeds R"),
            ((200, 100, 80), 180, r"R\+B exceeds 255"),
            ((100, 50, 25), 75, "static/dynamic coverage overlap"),
            ((100, 50, 0), 52, "normal-incidence alpha mismatch"),
        ):
            with self.subTest(rgb=rgb, alpha=alpha):
                with (Image.new("RGB", (512, 512), (100, 50, 0)) as optics,
                      Image.new("RGBA", (512, 512), (0, 0, 0, 50)) as color):
                    optics.putpixel((511, 511), rgb)
                    color.putpixel((511, 511), (0, 0, 0, alpha))
                    optics.save(package / "textures/OpticsV1.png")
                    color.save(package / "textures/BaseColor.png")
                with self.assertRaisesRegex(ValueError, reason + r".*262143"):
                    runner.checked_package(self.data, case, recipe, package)

    def test_package_rejects_wrong_body_and_neutral_receipt(self):
        case = self.cases[1]
        recipe = json.loads(runner.recipe_for(self.data, case))
        package = self.root / "package"
        synthetic_package(package, recipe)
        path = package / "manifest.json"
        original = runner.load_json(path)
        for mutate in (
            lambda m: m.update(body_mesh_source="external"),
            lambda m: m["garment_fit"].update(generation_thigh_squish=0.38),
            lambda m: m.update(lod_budgets={"lod0_tris": 2}),
            lambda m: m["static_contact_lod0"].update(reference="body surface"),
            lambda m: m["static_contact_lod0"].update(mean_gap_m=0.003),
            lambda m: m["optics"]["channels"].update(g="some other channel"),
        ):
            bad = deepcopy(original)
            mutate(bad)
            path.write_text(json.dumps(bad))
            with self.assertRaises(ValueError):
                runner.checked_package(self.data, case, recipe, package)

    def test_mocked_run_cannot_turn_exploratory_observation_into_regression(self):
        receipt = self.simulated_report()
        runner.validate_report(receipt, self.data)
        self.assertEqual(receipt["cases"][0]["actual_status"], "pass")
        self.assertEqual(receipt["cases"][1]["actual_status"], "observed")
        self.assertEqual(receipt["samples"]["opaque_100d"]["expected_status"]["geometry"], "not_run")
        self.assertEqual(receipt["samples"]["opaque_100d"]["actual_status"]["geometry"], "observed")
        receipt["cases"][1]["actual_status"] = "pass"
        receipt["cases"][1]["comparison"] = deepcopy(receipt["cases"][0]["comparison"])
        with self.assertRaises(ValueError):
            runner.validate_report(receipt, self.data)

    def test_mocked_failure_is_not_pass(self):
        with patch.object(runner.subprocess, "run",
                          return_value=subprocess.CompletedProcess([], 7)):
            result = runner.run_case(self.data, self.cases[0], self.binary, self.root, 10)
        self.assertEqual(result["actual_status"], "failed")
        self.assertEqual(result["failure"]["classification"], "cli_execution")
        self.assertEqual(result["failure"]["returncode"], 7)
        self.assertIsNone(result["metrics"])

    def test_mocked_timeout_is_reported(self):
        with patch.object(runner.subprocess, "run", side_effect=subprocess.TimeoutExpired([], 1)):
            result = runner.run_case(self.data, self.cases[0], self.binary, self.root, 1)
        self.assertEqual(result["actual_status"], "failed")
        self.assertEqual(result["failure"]["classification"], "cli_timeout")

    def test_baseline_tolerance_and_zero_reference(self):
        expected = asset_contract.load(asset_contract.FIXTURE / "expected.json")
        actual = deepcopy(expected)
        actual["samples"][0]["optics_rgb8"][0] += 1
        errors = runner.baseline_errors(actual, expected)
        self.assertEqual(errors["optics_rgb8"]["max_absolute_error"], 1)
        self.assertGreater(errors["optics_rgb8"]["zero_reference_components"], 0)
        asset_contract.compare(actual)
        actual["samples"][0]["optics_rgb8"][0] += 1
        with self.assertRaises(ValueError):
            asset_contract.compare(actual)

    def test_report_cannot_weaken_frozen_tolerance(self):
        receipt = self.simulated_report()
        receipt["cases"][0]["comparison"]["material"]["absolute_tolerance"] = 0.5
        with self.assertRaisesRegex(ValueError, "tolerance"):
            runner.validate_report(receipt, self.data)

    def test_receipt_is_not_allowed_to_claim_a_render(self):
        receipt = self.simulated_report()
        receipt["samples"]["black_20d"]["executed_frames"] = 1
        with self.assertRaises((ValueError, ValidationError)):
            runner.validate_report(receipt, self.data)


if __name__ == "__main__":
    unittest.main()
