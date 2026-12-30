#!/usr/bin/env python3
"""Unit tests for tools/ci_change_classifier.py."""

from __future__ import annotations

import contextlib
import io
import json
import subprocess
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

    def test_empty_diff_is_conservative(self) -> None:
        self.assert_full(clf.classify_paths([]), "empty-diff")

    def assert_full(self, result: dict[str, object], reason: str) -> None:
        self.assertEqual(result["reason"], reason)
        self.assertIs(result["full_run"], True)
        for lane in (
            "cpu_docs_samples", "cpu_python_qa", "cpu_rust", "cpu_gpu_cpu_tests",
            "win_any", "win_core", "win_wear", "win_device", "blender_native",
        ):
            self.assertIs(result[lane], True, lane)

    def test_mapping_catalog_reports_python_qa(self) -> None:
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

    def test_unreal_reports_python_qa(self) -> None:
        result = clf.classify_paths(["plugins/unreal/qa/shadow_sort/test_analyze.py"])
        self.assertEqual(result["tier"], 1)
        self.assertTrue(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["win_any"])
        self.assertFalse(result["blender_native"])

    def test_blender_reports_blender_and_python_qa(self) -> None:
        result = clf.classify_paths(["plugins/blender/test_native_source.py"])
        self.assertEqual(result["tier"], 1)
        self.assertTrue(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["win_any"])
        self.assertTrue(result["blender_native"])

    def test_core_reports_all_lanes(self) -> None:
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

    def test_cli_reports_cpu_rust_windows_replay_and_blender(self) -> None:
        result = clf.classify_paths(["crates/reachin-cli/src/main.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_ffi_reports_cpu_rust_windows_core_and_blender(self) -> None:
        result = clf.classify_paths(["crates/reachin-ffi/src/lib.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertFalse(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_export_reports_cpu_rust_windows_replay_and_blender(self) -> None:
        result = clf.classify_paths(["crates/reachin-export/src/lib.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_gpu_reports_cpu_gpu_and_windows(self) -> None:
        result = clf.classify_paths(["crates/reachin-gpu/src/renderer.rs"])
        self.assertEqual(result["tier"], 3)
        self.assertTrue(result["cpu_rust"])
        self.assertTrue(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertTrue(result["win_device"])
        self.assertFalse(result["blender_native"])

    def test_studio_reports_python_qa_windows_core_and_replay(self) -> None:
        result = clf.classify_paths(["apps/reachin-studio/src/ui.rs"])
        self.assertEqual(result["tier"], 3)
        self.assertTrue(result["cpu_python_qa"])
        self.assertFalse(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertFalse(result["blender_native"])

    def test_workflow_edits_report_all_lanes(self) -> None:
        for name in ("cpu-asset-checks", "windows-checks", "blender-native", "joint-lod"):
            path = f".github/workflows/{name}.yml"
            self.assert_full(clf.classify_paths([path]), f"workflow-or-github-config:{path}")

    def test_cross_lane_non_rust_inputs_report_all_lanes(self) -> None:
        for path in (
            "docs/industrial-v1.json",
            "plugins/blender/reachin_stockings/abi.py",
            "plugins/blender/reachin_stockings/multi_item_abi.py",
            "validation/product-v1/plain-cotton.json",
            "validation/sizing-v1/ease.csv",
            "validation/optical-coupon-v1/scene.json",
        ):
            with self.subTest(path=path):
                self.assert_full(clf.classify_paths([path]), f"global-trigger:{path}")

    def test_unknown_nested_inputs_are_conservative(self) -> None:
        for path, reason in (
            ("docs/unmapped.json", "unclassified-path"),
            ("validation/future-fixture/snapshot.bin", "validation-input"),
            ("tools/unknown_helper.py", "unclassified-tool"),
        ):
            self.assert_full(clf.classify_paths([path]), f"{reason}:{path}")

    def test_malformed_path_cannot_be_misread_as_markdown(self) -> None:
        for path in ("", "/README.md", "docs/../README.md", "docs/a\nREADME.md", "docs\\README.md"):
            self.assert_full(clf.classify_paths([path]), "unrecognized-path-format")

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

    def test_cli_json_report_and_event_fallback(self) -> None:
        for args, tier, reason in (
            (["--paths", "docs/README.md"], 0, "docs-only"),
            (["--event", "workflow_dispatch"], 3, "forced-full-run"),
            (["--event", "unknown"], 3, "unrecognized-event"),
            (["--event", "push"], 3, "missing-or-invalid-base-sha"),
        ):
            with self.subTest(args=args):
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    self.assertEqual(clf.main(args), 0)
                data = json.loads(out.getvalue())
                self.assertEqual(data["mode"], "report-only")
                self.assertEqual(data["tier"], tier)
                self.assertEqual(data["reason"], reason)

    def test_git_sha_arguments_checked_before_diff(self) -> None:
        good = "a" * 40
        for base, head, pr_head, reason in (
            (clf.ZERO_SHA, good, None, "missing-or-invalid-base-sha"),
            ("", good, None, "missing-or-invalid-base-sha"),
            ("abcdeff", good, None, "missing-or-invalid-base-sha"),
            (good, "HEAD", None, "missing-or-invalid-head-sha"),
            (good, clf.ZERO_SHA, None, "missing-or-invalid-head-sha"),
            (good, good, "--all", "missing-or-invalid-pr-head-sha"),
        ):
            self.assertEqual(clf.git_changed_files(base, head, pr_head=pr_head), (None, reason))

    def test_real_git_diff_validates_merge_and_keeps_both_rename_paths(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def git(*args: str) -> str:
                return subprocess.check_output(["git", *args], cwd=root, text=True).strip()

            git("init", "-q", "-b", "main")
            git("config", "user.email", "fixture@example.invalid")
            git("config", "user.name", "CI report fixture")
            git("config", "commit.gpgsign", "false")
            (root / "docs").mkdir()
            src = "docs/industrial-v1.json"
            dst = "docs/renamed guide.md"
            (root / src).write_text("{}")
            git("add", ".")
            git("commit", "-q", "-m", "fork")
            fork = git("rev-parse", "HEAD")
            git("switch", "-q", "-c", "feature")
            git("mv", src, dst)
            git("commit", "-q", "-m", "move input into Markdown")
            pr_head = git("rev-parse", "HEAD")
            git("switch", "-q", "main")
            (root / "README.md").write_text("base-only change")
            git("add", ".")
            git("commit", "-q", "-m", "base advances")
            base = git("rev-parse", "HEAD")
            git("merge", "-q", "--no-ff", "-m", "fixture merge", pr_head)
            merge = git("rev-parse", "HEAD")

            expected = [src, dst]
            self.assertEqual(
                clf.git_changed_files(base, merge, pr_head=pr_head, cwd=root), (expected, None)
            )
            self.assertEqual(clf.git_changed_files(base, merge, cwd=root), (expected, None))
            self.assertEqual(
                clf.git_changed_files(fork, merge, pr_head=pr_head, cwd=root),
                (None, "pr-merge-parents-mismatch"),
            )
            self.assertEqual(
                clf.git_changed_files(base, pr_head, pr_head=pr_head, cwd=root),
                (None, "pr-merge-parents-mismatch"),
            )
            self.assertEqual(
                clf.git_changed_files("f" * 40, merge, cwd=root), (None, "git-diff-failed")
            )
            self.assertEqual(clf.git_changed_files(merge, merge, cwd=root), (None, "empty-diff"))

    def test_json_output_is_valid(self) -> None:
        # Sanity check via direct serialization
        payload = json.dumps(clf.classify_paths(["README.md"]))
        parsed = json.loads(payload)
        self.assertEqual(parsed["tier"], 0)


if __name__ == "__main__":
    unittest.main()
