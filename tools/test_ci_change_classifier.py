#!/usr/bin/env python3
"""Unit tests for tools/ci_change_classifier.py."""

from __future__ import annotations

import contextlib
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import textwrap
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
        self.assertFalse(result["win_studio_rust"])
        self.assertFalse(result["studio_ui"])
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
            "win_any", "win_core", "win_studio_rust", "studio_ui", "win_wear", "win_device", "blender_native",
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

    def test_blender_plugin_and_infra_classification(self) -> None:
        knit_axis = clf.classify_paths(["plugins/blender/reachin_stockings/knit_axis.py"])
        self.assert_full(knit_axis, "global-trigger:plugins/blender/reachin_stockings/knit_axis.py")
        self.assertIs(knit_axis["cpu_rust"], True)
        self.assertIs(knit_axis["win_core"], True)
        self.assertIs(knit_axis["win_wear"], True)
        self.assertIs(knit_axis["blender_native"], True)

        aux = clf.classify_paths(["plugins/blender/build_zip.py"])
        self.assert_full(aux, "blender-plugin:plugins/blender/build_zip.py")

        readme = clf.classify_paths(["plugins/blender/README.md"])
        self.assertEqual(readme["tier"], 0)
        self.assertEqual(readme["reason"], "docs-only")
        self.assertIs(readme["full_run"], False)

        infra = clf.classify_paths(["ci/blender/consume.py"])
        self.assertEqual(infra["tier"], 1)
        self.assertEqual(infra["reason"], "blender-infra")
        self.assertIs(infra["full_run"], False)
        self.assertIs(infra["cpu_python_qa"], True)
        self.assertIs(infra["cpu_rust"], False)
        self.assertIs(infra["win_any"], False)
        self.assertIs(infra["blender_native"], True)

    def test_core_reports_all_lanes(self) -> None:
        result = clf.classify_paths(["crates/reachin-core/src/recipe.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_python_qa"])
        self.assertTrue(result["cpu_rust"])
        self.assertTrue(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_studio_rust"])
        self.assertTrue(result["win_wear"])
        self.assertTrue(result["win_device"])
        self.assertTrue(result["win_any"])
        self.assertTrue(result["blender_native"])

    def test_all_six_studio_upstream_crates_trigger_win_studio_rust_and_studio_ui(self) -> None:
        for path in (
            "crates/reachin-core/src/lib.rs",
            "crates/reachin-body/src/lib.rs",
            "crates/reachin-geometry/src/lib.rs",
            "crates/reachin-textile/src/lib.rs",
            "crates/reachin-export/src/lib.rs",
            "crates/reachin-gpu/src/lib.rs",
        ):
            with self.subTest(path=path):
                result = clf.classify_paths([path])
                self.assertFalse(result["full_run"], path)
                self.assertTrue(result["win_studio_rust"], path)
                self.assertTrue(result["studio_ui"], path)
                self.assertTrue(result["win_any"], path)

    def test_cli_reports_cpu_rust_windows_replay_and_blender(self) -> None:
        result = clf.classify_paths(["crates/reachin-cli/src/main.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertFalse(result["win_studio_rust"])
        self.assertFalse(result["studio_ui"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_ffi_reports_cpu_rust_windows_core_and_blender(self) -> None:
        result = clf.classify_paths(["crates/reachin-ffi/src/lib.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertFalse(result["win_studio_rust"])
        self.assertFalse(result["studio_ui"])
        self.assertFalse(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_export_reports_cpu_rust_windows_studio_replay_and_blender(self) -> None:
        result = clf.classify_paths(["crates/reachin-export/src/lib.rs"])
        self.assertEqual(result["tier"], 2)
        self.assertTrue(result["cpu_rust"])
        self.assertFalse(result["cpu_gpu_cpu_tests"])
        self.assertTrue(result["win_core"])
        self.assertTrue(result["win_studio_rust"])
        self.assertTrue(result["studio_ui"])
        self.assertTrue(result["win_wear"])
        self.assertFalse(result["win_device"])
        self.assertTrue(result["blender_native"])

    def test_gpu_reports_cpu_gpu_studio_wear_and_device_without_win_core(self) -> None:
        result = clf.classify_paths(["crates/reachin-gpu/src/renderer.rs"])
        self.assertEqual(result["tier"], 3)
        self.assertTrue(result["cpu_python_qa"])
        self.assertTrue(result["cpu_rust"])
        self.assertTrue(result["cpu_gpu_cpu_tests"])
        self.assertFalse(result["win_core"])
        self.assertTrue(result["win_studio_rust"])
        self.assertTrue(result["studio_ui"])
        self.assertTrue(result["win_wear"])
        self.assertTrue(result["win_device"])
        self.assertTrue(result["win_any"])
        self.assertFalse(result["blender_native"])

    def test_studio_pure_tsx_ui_allowlist_keeps_rust_receipts_ui_python_qa_and_wear(self) -> None:
        for path in (
            "apps/reachin-studio/App.tsx",
            "apps/reachin-studio/App.test.tsx",
            "apps/reachin-studio/tsconfig.json",
            "apps/reachin-studio/ui/src/types.ts",
            "apps/reachin-studio/ui/src/viewport.ts",
            "apps/reachin-studio/ui/src/tabs/StyleTab.tsx",
            "apps/reachin-studio/ui/src/styles/theme.css",
            "apps/reachin-studio/ui/src/icons/logo.svg",
            "apps/reachin-studio/ui/tests/style_tab.test.tsx",
            "apps/reachin-studio/ui/tests/helpers.ts",
        ):
            with self.subTest(path=path):
                result = clf.classify_paths([path])
                self.assertEqual(result["tier"], 1)
                self.assertFalse(result["full_run"])
                self.assertEqual(result["reason"], "app:studio-ui")
                self.assertTrue(result["cpu_docs_samples"])
                self.assertTrue(result["cpu_python_qa"])
                self.assertFalse(result["cpu_rust"])
                self.assertFalse(result["cpu_gpu_cpu_tests"])
                self.assertFalse(result["win_core"])
                self.assertTrue(result["win_studio_rust"])
                self.assertTrue(result["studio_ui"])
                self.assertTrue(result["win_wear"])
                self.assertFalse(result["win_device"])
                self.assertTrue(result["win_any"])
                self.assertFalse(result["blender_native"])

    def test_studio_rust_cargo_tests_and_nsh_json_report_studio_rust_ui_and_replay(self) -> None:
        for path in (
            "apps/reachin-studio/src/ui.rs",
            "apps/reachin-studio/src/controller/mod.rs",
            "apps/reachin-studio/src/bridge/mod.rs",
            "apps/reachin-studio/tests/bridge_declarations.rs",
            "apps/reachin-studio/nsh.json",
            "apps/reachin-studio/Cargo.toml",
            "apps/reachin-studio/Cargo.lock",
        ):
            with self.subTest(path=path):
                result = clf.classify_paths([path])
                self.assertEqual(result["tier"], 2)
                self.assertFalse(result["full_run"])
                self.assertTrue(result["cpu_docs_samples"])
                self.assertTrue(result["cpu_python_qa"])
                self.assertFalse(result["cpu_rust"])
                self.assertFalse(result["cpu_gpu_cpu_tests"])
                self.assertFalse(result["win_core"])
                self.assertTrue(result["win_studio_rust"])
                self.assertTrue(result["studio_ui"])
                self.assertTrue(result["win_wear"])
                self.assertFalse(result["win_device"])
                self.assertTrue(result["win_any"])
                self.assertFalse(result["blender_native"])

    def test_studio_unknown_paths_fall_back_to_full_run(self) -> None:
        for path in (
            "apps/reachin-studio/package.json",
            "apps/reachin-studio/build.rs",
            "apps/reachin-studio/README.md",
            "apps/reachin-studio/ui/src/config.json",
            "apps/reachin-studio/ui/tests/fixture.png",
        ):
            with self.subTest(path=path):
                self.assert_full(clf.classify_paths([path]), f"unknown-studio-path:{path}")

    def test_launch_studio_cmd_triggers_win_studio_rust_and_studio_ui(self) -> None:
        for path in ("Launch-Studio.cmd", "ci/windows/studio-package.ps1"):
            with self.subTest(path=path):
                result = clf.classify_paths([path])
                self.assertEqual(result["tier"], 1)
                self.assertFalse(result["full_run"])
                self.assertEqual(result["reason"], "launch-studio-cmd")
                self.assertTrue(result["cpu_docs_samples"])
                self.assertFalse(result["cpu_python_qa"])
                self.assertFalse(result["cpu_rust"])
                self.assertFalse(result["cpu_gpu_cpu_tests"])
                self.assertFalse(result["win_core"])
                self.assertTrue(result["win_studio_rust"])
                self.assertTrue(result["studio_ui"])
                self.assertTrue(result["win_wear"])
                self.assertFalse(result["win_device"])
                self.assertTrue(result["win_any"])
                self.assertFalse(result["blender_native"])

    def test_studio_ui_always_has_wear_fixture_predecessor(self) -> None:
        for path in (
            "Launch-Studio.cmd", "apps/reachin-studio/App.tsx",
            "apps/reachin-studio/ui/src/WearPanel.tsx",
            "apps/reachin-studio/src/bridge/mod.rs",
            "crates/reachin-gpu/src/lib.rs", "crates/reachin-export/src/lib.rs",
            "crates/reachin-core/src/lib.rs", "crates/reachin-body/src/lib.rs",
            "crates/reachin-geometry/src/lib.rs", "crates/reachin-textile/src/lib.rs",
            ".github/workflows/windows-checks.yml",
        ):
            with self.subTest(path=path):
                result = clf.classify_paths([path])
                self.assertTrue(result["studio_ui"])
                self.assertTrue(result["win_wear"])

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
            with self.subTest(path=p):
                result = clf.classify_paths([p])
                self.assert_full(result, f"schema-or-contract:{p}")
                self.assertIs(result["cpu_gpu_cpu_tests"], True, p)

    def test_validation_non_doc_inputs_trigger_full_run(self) -> None:
        for p in (
            "validation/asset-v1/black.rsk.json",
            "validation/asset-v1/expected.json",
            "validation/hosiery-v1/manifest.json",
        ):
            with self.subTest(path=p):
                result = clf.classify_paths([p])
                self.assert_full(result, f"validation-input:{p}")
                self.assertIs(result["cpu_gpu_cpu_tests"], True, p)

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
            (["--event", "merge_group"], 3, "merge-group-full-run"),
            (["--event", "merge_group", "--paths", "docs/README.md"], 3, "merge-group-full-run"),
            (["--event", "push"], 3, "push-full-run"),
            (["--event", "push", "--paths", "docs/README.md"], 3, "push-full-run"),
            (["--event", "pull_request"], 3, "missing-or-invalid-base-sha"),
        ):
            with self.subTest(args=args):
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    self.assertEqual(clf.main(args), 0)
                data = json.loads(out.getvalue())
                self.assertEqual(data["mode"], "report-only")
                self.assertEqual(data["tier"], tier)
                self.assertEqual(data["reason"], reason)

    def test_github_output_active_mode_for_pr_tiers_and_fallbacks(self) -> None:
        cases = (
            (
                ["--event", "pull_request", "--paths", "docs/CI_TIERS.md"],
                {
                    "mode": "active",
                    "tier": "0",
                    "full_run": "false",
                    "reason": "docs-only",
                    "changed_count": "1",
                    "cpu_python_qa": "false",
                    "cpu_rust": "false",
                    "cpu_gpu_cpu_tests": "false",
                    "win_core": "false",
                    "win_studio_rust": "false",
                    "studio_ui": "false",
                    "win_wear": "false",
                    "win_device": "false",
                    "win_any": "false",
                    "blender_native": "false",
                },
            ),
            (
                ["--event", "pull_request", "--paths", "apps/reachin-studio/App.tsx"],
                {
                    "mode": "active",
                    "tier": "1",
                    "full_run": "false",
                    "reason": "app:studio-ui",
                    "changed_count": "1",
                    "cpu_python_qa": "true",
                    "cpu_rust": "false",
                    "cpu_gpu_cpu_tests": "false",
                    "win_core": "false",
                    "win_studio_rust": "true",
                    "studio_ui": "true",
                    "win_wear": "true",
                    "win_device": "false",
                    "win_any": "true",
                    "blender_native": "false",
                },
            ),
            (
                ["--event", "pull_request", "--paths", "apps/reachin-studio/src/ui.rs"],
                {
                    "mode": "active",
                    "tier": "2",
                    "full_run": "false",
                    "reason": "app:studio",
                    "changed_count": "1",
                    "cpu_python_qa": "true",
                    "cpu_rust": "false",
                    "cpu_gpu_cpu_tests": "false",
                    "win_core": "false",
                    "win_studio_rust": "true",
                    "studio_ui": "true",
                    "win_wear": "true",
                    "win_device": "false",
                    "win_any": "true",
                    "blender_native": "false",
                },
            ),
            (
                ["--event", "pull_request", "--paths", "Launch-Studio.cmd"],
                {
                    "mode": "active",
                    "tier": "1",
                    "full_run": "false",
                    "reason": "launch-studio-cmd",
                    "changed_count": "1",
                    "cpu_python_qa": "false",
                    "cpu_rust": "false",
                    "cpu_gpu_cpu_tests": "false",
                    "win_core": "false",
                    "win_studio_rust": "true",
                    "studio_ui": "true",
                    "win_wear": "true",
                    "win_device": "false",
                    "win_any": "true",
                    "blender_native": "false",
                },
            ),
            (
                ["--event", "pull_request", "--paths", "ci/blender/consume.py"],
                {
                    "mode": "active",
                    "tier": "1",
                    "full_run": "false",
                    "reason": "blender-infra",
                    "changed_count": "1",
                    "cpu_python_qa": "true",
                    "cpu_rust": "false",
                    "cpu_gpu_cpu_tests": "false",
                    "win_core": "false",
                    "win_studio_rust": "false",
                    "win_wear": "false",
                    "win_device": "false",
                    "win_any": "false",
                    "blender_native": "true",
                },
            ),
            (
                ["--event", "pull_request", "--paths", "plugins/blender/reachin_stockings/knit_axis.py"],
                {
                    "mode": "active",
                    "tier": "3",
                    "full_run": "true",
                    "reason": "global-trigger:plugins/blender/reachin_stockings/knit_axis.py",
                    "changed_count": "1",
                    "cpu_python_qa": "true",
                    "cpu_rust": "true",
                    "cpu_gpu_cpu_tests": "true",
                    "win_core": "true",
                    "win_studio_rust": "true",
                    "win_wear": "true",
                    "win_device": "true",
                    "win_any": "true",
                    "blender_native": "true",
                },
            ),
            (
                ["--event", "pull_request", "--base", clf.ZERO_SHA, "--head", "a" * 40, "--pr-head", "b" * 40],
                {
                    "mode": "active",
                    "tier": "3",
                    "full_run": "true",
                    "reason": "missing-or-invalid-base-sha",
                    "changed_count": "0",
                    "cpu_python_qa": "true",
                    "cpu_rust": "true",
                    "cpu_gpu_cpu_tests": "true",
                    "win_core": "true",
                    "win_studio_rust": "true",
                    "win_wear": "true",
                    "win_device": "true",
                    "win_any": "true",
                    "blender_native": "true",
                },
            ),
            (
                ["--event", "merge_group", "--paths", "docs/CI_TIERS.md"],
                {
                    "mode": "active",
                    "tier": "3",
                    "full_run": "true",
                    "reason": "merge-group-full-run",
                    "changed_count": "0",
                    "cpu_rust": "true",
                    "win_core": "true",
                    "win_studio_rust": "true",
                    "win_device": "true",
                },
            ),
            (
                ["--event", "push", "--paths", "docs/CI_TIERS.md"],
                {
                    "mode": "active",
                    "tier": "3",
                    "full_run": "true",
                    "reason": "push-full-run",
                    "changed_count": "0",
                    "cpu_rust": "true",
                    "win_core": "true",
                    "win_studio_rust": "true",
                    "win_device": "true",
                },
            ),
        )
        for args, expected in cases:
            with self.subTest(args=args), tempfile.TemporaryDirectory() as tmp:
                output_file = Path(tmp) / "github_output"
                output_file.write_text("existing=1\n", encoding="utf-8")
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    self.assertEqual(clf.main([*args, "--github-output", str(output_file)]), 0)
                data = json.loads(out.getvalue())
                self.assertEqual(data["mode"], "active")
                kv = dict(
                    line.split("=", 1)
                    for line in output_file.read_text(encoding="utf-8").splitlines()
                    if line
                )
                self.assertEqual(kv["existing"], "1")
                for key, value in expected.items():
                    self.assertEqual(kv[key], value, f"{key} mismatch for {args}")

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


def _find_bash() -> str | None:
    if os.name == "nt":
        git_bash = Path(r"C:\Program Files\Git\bin\bash.exe")
        if git_bash.exists():
            return str(git_bash)
    return shutil.which("bash")


def _extract_fanin_script(workflow_rel: str, job_name: str) -> str:
    repo_root = Path(__file__).resolve().parent.parent
    text = (repo_root / workflow_rel).read_text(encoding="utf-8")
    marker = f"  {job_name}:\n"
    start = text.index(marker)
    block = text[start:]
    run_marker = "        run: |\n"
    run_start = block.index(run_marker) + len(run_marker)
    lines: list[str] = []
    for line in block[run_start:].splitlines():
        if line and not line.startswith("          "):
            break
        lines.append(line)
    script = textwrap.dedent("\n".join(lines)).strip() + "\n"
    if "FULL_RUN" not in script or "check_lane" not in script:
        raise AssertionError(f"Failed to extract fan-in script for {workflow_rel}:{job_name}")
    return script


class WorkflowFanInScriptTests(unittest.TestCase):
    def _run_fanin(self, script: str, env_vars: dict[str, str]) -> subprocess.CompletedProcess[str]:
        bash = _find_bash()
        if not bash:
            self.skipTest("bash not available")
        env = {**os.environ, **env_vars}
        return subprocess.run(
            [bash, "-c", script],
            env=env,
            text=True,
            capture_output=True,
            timeout=10,
            check=False,
        )

    def test_cpu_asset_tests_fanin_enforces_full_run_and_event_contracts(self) -> None:
        script = _extract_fanin_script(".github/workflows/cpu-asset-checks.yml", "asset-tests")
        base_full = {
            "EVENT_NAME": "merge_group",
            "DOCS_RESULT": "success",
            "FULL_RUN": "true",
            "TIER": "3",
            "REASON": "merge-group-full-run",
            "PYTHON_ENABLED": "true",
            "PYTHON_RESULT": "success",
            "RUST_ENABLED": "true",
            "RUST_RESULT": "success",
            "RUST_RELEASE_RESULT": "success",
            "GPU_CPU_ENABLED": "true",
            "GPU_CPU_RESULT": "success",
        }
        self.assertEqual(self._run_fanin(script, base_full).returncode, 0)
        # Valid PR docs-only skip
        pr_skip = {
            **base_full,
            "EVENT_NAME": "pull_request",
            "FULL_RUN": "false",
            "TIER": "0",
            "REASON": "docs-only",
            "PYTHON_ENABLED": "false",
            "PYTHON_RESULT": "skipped",
            "RUST_ENABLED": "false",
            "RUST_RESULT": "skipped",
            "RUST_RELEASE_RESULT": "skipped",
            "GPU_CPU_ENABLED": "false",
            "GPU_CPU_RESULT": "skipped",
        }
        self.assertEqual(self._run_fanin(script, pr_skip).returncode, 0)
        # Invalid / contradictory cases must fail closed
        for label, overrides in (
            ("merge_group_contradictory_skip", {"PYTHON_ENABLED": "false", "PYTHON_RESULT": "skipped"}),
            ("push_full_run_false", {"EVENT_NAME": "push", "FULL_RUN": "false"}),
            ("workflow_dispatch_full_run_false", {"EVENT_NAME": "workflow_dispatch", "FULL_RUN": "false"}),
            ("invalid_full_run_empty", {"FULL_RUN": ""}),
            ("docs_failed", {"DOCS_RESULT": "failure"}),
        ):
            with self.subTest(case=label):
                proc = self._run_fanin(script, {**base_full, **overrides})
                self.assertNotEqual(proc.returncode, 0, f"{label} unexpectedly passed: {proc.stdout}")

    def test_windows_fanin_enforces_full_run_and_event_contracts(self) -> None:
        script = _extract_fanin_script(".github/workflows/windows-checks.yml", "windows-studio-and-exports")
        base_full = {
            "EVENT_NAME": "merge_group",
            "CLASSIFY_RESULT": "success",
            "FULL_RUN": "true",
            "TIER": "3",
            "REASON": "merge-group-full-run",
            "CORE_ENABLED": "true",
            "CORE_RESULT": "success",
            "STUDIO_RUST_ENABLED": "true",
            "STUDIO_RUST_RESULT": "success",
            "STUDIO_UI_ENABLED": "true",
            "STUDIO_UI_TYPECHECK_RESULT": "success",
            "STUDIO_UI_RESULT": "success",
            "DEVICE_ENABLED": "true",
            "DEVICE_RESULT": "success",
            "WEAR_ENABLED": "true",
            "WEAR_RESULT": "success",
        }
        self.assertEqual(self._run_fanin(script, base_full).returncode, 0)
        # Valid PR docs-only skip
        pr_skip = {
            **base_full,
            "EVENT_NAME": "pull_request",
            "FULL_RUN": "false",
            "TIER": "0",
            "REASON": "docs-only",
            "CORE_ENABLED": "false",
            "CORE_RESULT": "skipped",
            "STUDIO_RUST_ENABLED": "false",
            "STUDIO_RUST_RESULT": "skipped",
            "STUDIO_UI_ENABLED": "false",
            "STUDIO_UI_TYPECHECK_RESULT": "skipped",
            "STUDIO_UI_RESULT": "skipped",
            "DEVICE_ENABLED": "false",
            "DEVICE_RESULT": "skipped",
            "WEAR_ENABLED": "false",
            "WEAR_RESULT": "skipped",
        }
        self.assertEqual(self._run_fanin(script, pr_skip).returncode, 0)
        # Valid PR pure Studio UI slice (Rust receipts, both UI lanes, actual Wear replay)
        pr_studio_ui = {
            **pr_skip,
            "TIER": "1",
            "REASON": "app:studio-ui",
            "STUDIO_RUST_ENABLED": "true",
            "STUDIO_RUST_RESULT": "success",
            "STUDIO_UI_ENABLED": "true",
            "STUDIO_UI_TYPECHECK_RESULT": "success",
            "STUDIO_UI_RESULT": "success",
            "WEAR_ENABLED": "true",
            "WEAR_RESULT": "success",
        }
        self.assertEqual(self._run_fanin(script, pr_studio_ui).returncode, 0)
        # Valid PR Studio Rust slice (core and device skipped; Rust, both UI lanes and Wear pass)
        pr_studio = {
            **pr_studio_ui,
            "TIER": "2",
            "REASON": "app:studio",
        }
        self.assertEqual(self._run_fanin(script, pr_studio).returncode, 0)
        # Invalid / contradictory cases must fail closed
        for label, overrides in (
            ("merge_group_contradictory_skip", {"DEVICE_ENABLED": "false", "DEVICE_RESULT": "skipped"}),
            ("merge_group_studio_rust_skipped", {"STUDIO_RUST_ENABLED": "false", "STUDIO_RUST_RESULT": "skipped"}),
            ("merge_group_studio_ui_skipped", {"STUDIO_UI_ENABLED": "false", "STUDIO_UI_RESULT": "skipped"}),
            ("pr_studio_rust_required_but_failed", {**pr_studio, "STUDIO_RUST_RESULT": "failure"}),
            ("pr_studio_rust_disabled_but_succeeded", {**pr_skip, "STUDIO_RUST_RESULT": "success"}),
            ("merge_group_typecheck_missing", {"STUDIO_UI_TYPECHECK_RESULT": ""}),
            ("pr_studio_ui_without_rust_receipts", {**pr_studio_ui, "STUDIO_RUST_ENABLED": "false", "STUDIO_RUST_RESULT": "skipped"}),
            ("pr_studio_ui_typecheck_required_but_skipped", {**pr_studio_ui, "STUDIO_UI_TYPECHECK_RESULT": "skipped"}),
            ("pr_studio_ui_typecheck_required_but_canceled", {**pr_studio_ui, "STUDIO_UI_TYPECHECK_RESULT": "cancelled"}),
            ("pr_studio_ui_typecheck_disabled_but_succeeded", {**pr_skip, "STUDIO_UI_TYPECHECK_RESULT": "success"}),
            ("pr_studio_ui_required_but_failed", {**pr_studio_ui, "STUDIO_UI_RESULT": "failure"}),
            ("pr_studio_ui_wear_required_but_skipped", {**pr_studio_ui, "WEAR_RESULT": "skipped"}),
            ("pr_studio_ui_disabled_but_succeeded", {**pr_skip, "STUDIO_UI_RESULT": "success"}),
            ("push_full_run_false", {"EVENT_NAME": "push", "FULL_RUN": "false"}),
            ("workflow_dispatch_full_run_false", {"EVENT_NAME": "workflow_dispatch", "FULL_RUN": "false"}),
            ("invalid_full_run_empty", {"FULL_RUN": ""}),
            ("classify_failed", {"CLASSIFY_RESULT": "failure"}),
        ):
            with self.subTest(case=label):
                proc = self._run_fanin(script, {**base_full, **overrides})
                self.assertNotEqual(proc.returncode, 0, f"{label} unexpectedly passed: {proc.stdout}")

    def test_blender_addon_fanin_enforces_full_run_and_event_contracts(self) -> None:
        script = _extract_fanin_script(".github/workflows/blender-native.yml", "addon")
        base_full = {
            "EVENT_NAME": "merge_group",
            "CLASSIFY_RESULT": "success",
            "FULL_RUN": "true",
            "TIER": "3",
            "REASON": "merge-group-full-run",
            "BLENDER_ENABLED": "true",
            "BUILD_RESULT": "success",
            "RUST_RESULT": "success",
            "NATIVE_RIG_RESULT": "success",
            "OPTICS_LEGACY_RESULT": "success",
            "SINGLE_LEG_SEAMS_RESULT": "success",
            "CERTIFIED_STACK_CRAFT_RESULT": "success",
        }
        self.assertEqual(self._run_fanin(script, base_full).returncode, 0)
        # Valid PR skip (e.g., docs-only or Studio-only)
        pr_skip = {
            **base_full,
            "EVENT_NAME": "pull_request",
            "FULL_RUN": "false",
            "TIER": "2",
            "REASON": "app:studio",
            "BLENDER_ENABLED": "false",
            "BUILD_RESULT": "skipped",
            "RUST_RESULT": "skipped",
            "NATIVE_RIG_RESULT": "skipped",
            "OPTICS_LEGACY_RESULT": "skipped",
            "SINGLE_LEG_SEAMS_RESULT": "skipped",
            "CERTIFIED_STACK_CRAFT_RESULT": "skipped",
        }
        self.assertEqual(self._run_fanin(script, pr_skip).returncode, 0)
        # Valid PR enabled run
        pr_enabled = {
            **base_full,
            "EVENT_NAME": "pull_request",
            "FULL_RUN": "false",
            "TIER": "1",
            "REASON": "blender-infra",
        }
        self.assertEqual(self._run_fanin(script, pr_enabled).returncode, 0)
        # Invalid / contradictory cases must fail closed
        for label, overrides in (
            ("merge_group_contradictory_skip", {"BLENDER_ENABLED": "false", "BUILD_RESULT": "skipped"}),
            ("push_full_run_false", {"EVENT_NAME": "push", "FULL_RUN": "false"}),
            ("workflow_dispatch_full_run_false", {"EVENT_NAME": "workflow_dispatch", "FULL_RUN": "false"}),
            ("invalid_full_run_empty", {"FULL_RUN": ""}),
            ("classify_failed", {"CLASSIFY_RESULT": "failure"}),
            ("missing_blender_enabled", {**pr_skip, "BLENDER_ENABLED": ""}),
            ("enabled_shard_failed", {**pr_enabled, "NATIVE_RIG_RESULT": "failure"}),
            ("enabled_shard_skipped", {**pr_enabled, "OPTICS_LEGACY_RESULT": "skipped"}),
            ("disabled_shard_ran", {**pr_skip, "RUST_RESULT": "success"}),
        ):
            with self.subTest(case=label):
                proc = self._run_fanin(script, {**base_full, **overrides})
                self.assertNotEqual(proc.returncode, 0, f"{label} unexpectedly passed: {proc.stdout}")


if __name__ == "__main__":
    unittest.main()
