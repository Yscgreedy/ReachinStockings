#!/usr/bin/env python3
"""Unit tests for tools/ci_change_classifier.py."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_change_classifier as clf  # noqa: E402


class CiChangeClassifierTests(unittest.TestCase):
    def test_docs_only_tier0(self) -> None:
        result = clf.classify_paths(
            [
                "README.md",
                "AGENTS.md",
                "docs/ARCHITECTURE.md",
                "docs/nested/guide.md",
                "validation/asset-v1/README.md",
                "plugins/blender/README.md",
                "plugins/unreal/docs/NATIVE_MATERIAL_V1.md",
                "ci/blender/README.md",
                "tools/README.md",
            ]
        )
        self.assertEqual(result["tier"], 0)
        self.assertFalse(result["full_run"])
        self.assertTrue(result["cpu_docs_samples"])
        self.assertFalse(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertFalse(result["win_any"])
        self.assertFalse(result["win_core"])
        self.assertFalse(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertFalse(result["blender_native"])

    def test_empty_diff_is_tier0(self) -> None:
        result = clf.classify_paths([])
        self.assertEqual(result["tier"], 0)
        self.assertEqual(result["reason"], "empty-diff")
        self.assertTrue(result["cpu_docs_samples"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["win_any"])
        self.assertFalse(result["blender_native"])

    def test_tools_only_unrelated_skips_windows_and_blender(self) -> None:
        result = clf.classify_paths(["tools/check_openpbr_mapping_catalog.py"])
        self.assertEqual(result["tier"], 1)
        self.assertTrue(result["cpu_docs_samples"])
        self.assertTrue(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertFalse(result["win_any"])
        self.assertFalse(result["blender_native"])

    def test_tools_contract_triggers_cpu_rust_and_blender(self) -> None:
        result = clf.classify_paths(["tools/asset_contract.py"])
        self.assertTrue(result["cpu_python_qa"])
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["win_any"])
        self.assertTrue(result["blender_native"])

    def test_unreal_only_runs_python_qa_only(self) -> None:
        result = clf.classify_paths(["plugins/unreal/qa/shadow_sort/test_analyze.py"])
        self.assertEqual(result["tier"], 1)
        self.assertTrue(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["win_any"])
        self.assertFalse(result["blender_native"])

    def test_blender_only_triggers_blender_and_python_qa(self) -> None:
        result = clf.classify_paths(["plugins/blender/test_native_source.py"])
        self.assertEqual(result["tier"], 1)
        self.assertTrue(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["win_any"])
        self.assertTrue(result["blender_native"])

    def test_core_only_triggers_all_suites(self) -> None:
        result = clf.classify_paths(["crates/reachin-core/src/recipe.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_python_qa"])
        self.assertTrue(result["cpu_rust"])
        self.assertTrue(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertTrue(result["win_device"])
        self.assertTrue(result["win_any"])
        self.assertTrue(result["blender_native"])

    def test_cli_only_skips_gpu_tests_and_win_device(self) -> None:
        result = clf.classify_paths(["crates/reachin-cli/src/main.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_ffi_only_skips_win_wear_and_win_device(self) -> None:
        result = clf.classify_paths(["crates/reachin-ffi/src/lib.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertFalse(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_export_only_skips_gpu_and_win_device(self) -> None:
        result = clf.classify_paths(["crates/reachin-export/src/lib.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_gpu_only_skips_blender_native(self) -> None:
        result = clf.classify_paths(["crates/reachin-gpu/src/renderer.rs"])
        self.assertEqual(result["tier"], 3)
        self.assertTrue(result["cpu_rust"])
        self.assertTrue(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertTrue(result["win_device"])
        self.assertFalse(result["blender_native"])

    def test_studio_only_skips_blender_cpu_rust_and_win_device(self) -> None:
        result = clf.classify_paths(["apps/reachin-studio/src/ui.rs"])
        self.assertEqual(result["tier"], 3)
        self.assertTrue(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertFalse(result["blender_native"])

    def test_workflow_edits_trigger_their_own_workflow(self) -> None:
        cpu = clf.classify_paths([".github/workflows/cpu-asset-checks.yml"])
        self.assertTrue(cpu["cpu_rust"])
        self.assertTrue(cpu["cpu_gpu_cpu_tests"])
        self.assertFalse(cpu["win_any"])
        self.assertFalse(cpu["blender_native"])

        win = clf.classify_paths([".github/workflows/windows-checks.yml"])
        self.assertTrue(win["win_core"])
        self.assertTrue(win["win_wear"])
        self.assertTrue(win["win_device"])
        self.assertFalse(win["cpu_rust"])
        self.assertFalse(win["blender_native"])

        bl = clf.classify_paths([".github/workflows/blender-native.yml"])
        self.assertTrue(bl["blender_native"])
        self.assertFalse(bl["cpu_rust"])
        self.assertFalse(bl["win_any"])

    def test_schema_and_tension_json_not_tier0(self) -> None:
        for p in (
            "docs/schemas/multi-item-request.v1.schema.json",
            "docs/reachin-stockings-material-v1.schema.json",
            "docs/tension-v1.json",
        ):
            result = clf.classify_paths([p])
            self.assertGreaterEqual(result["tier"], 1, p)
            self.assertTrue(result["cpu_rust"], p)
            self.assertTrue(result["win_any"], p)
            self.assertTrue(result["blender_native"], p)

    def test_unknown_path_and_cargo_lock_force_full_run(self) -> None:
        for p in ("Cargo.toml", "Cargo.lock", "scripts/mystery.sh", "crates/new-crate/src/lib.rs"):
            result = clf.classify_paths([p])
            self.assertTrue(result["full_run"], p)
            self.assertEqual(result["tier"], 3, p)
            self.assertTrue(result["cpu_rust"], p)
            self.assertTrue(result["win_device"], p)
            self.assertTrue(result["blender_native"], p)

    def test_fallback_and_force_full(self) -> None:
        for result in (
            clf.classify_paths(["README.md"], force_full=True),
            clf.classify_paths(["README.md"], fallback_reason="missing-or-zero-base-sha"),
        ):
            self.assertTrue(result["full_run"])
            self.assertTrue(result["cpu_rust"])
            self.assertTrue(result["win_core"])
            self.assertTrue(result["win_wear"])
            self.assertTrue(result["win_device"])
            self.assertTrue(result["blender_native"])

    def test_mixed_docs_and_cli_uses_cli(self) -> None:
        result = clf.classify_paths(["docs/README.md", "crates/reachin-cli/src/main.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])

    def test_cli_github_output_and_workflow_dispatch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "gh_out.txt"
            rc = clf.main(
                [
                    "--event",
                    "workflow_dispatch",
                    "--format",
                    "github-output",
                    "--github-output",
                    str(out),
                ]
            )
            self.assertEqual(rc, 0)
            text = out.read_text(encoding="utf-8")
            self.assertIn("full_run=true\n", text)
            self.assertIn("blender_native=true\n", text)

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "gh_out.txt"
            rc = clf.main(
                [
                    "--paths",
                    "docs/README.md",
                    "--format",
                    "github-output",
                    "--github-output",
                    str(out),
                ]
            )
            self.assertEqual(rc, 0)
            data = dict(
                line.split("=", 1) for line in out.read_text(encoding="utf-8").splitlines()
            )
            self.assertEqual(data["tier"], "0")
            self.assertEqual(data["win_any"], "false")
            self.assertEqual(data["cpu_docs_samples"], "true")

    def test_git_changed_files_zero_sha_fallback(self) -> None:
        paths, err = clf.git_changed_files(clf.ZERO_SHA, "HEAD")
        self.assertIsNone(paths)
        self.assertEqual(err, "missing-or-zero-base-sha")

        paths, err = clf.git_changed_files("", "HEAD")
        self.assertIsNone(paths)
        self.assertEqual(err, "missing-or-zero-base-sha")

    def test_json_output_is_valid(self) -> None:
        # Sanity check via direct serialization
        payload = json.dumps(clf.classify_paths(["README.md"]))
        parsed = json.loads(payload)
        self.assertEqual(parsed["tier"], 0)


if __name__ == "__main__":
    unittest.main()
