#!/usr/bin/env python3
"""Classify ReachinStockings change tiers for CI reporting and active skipping.

When ``--github-output`` is supplied, the classifier emits ``mode=active`` and
writes lowercase boolean/string ``key=value`` outputs for GitHub Actions job
gating. Without ``--github-output``, it emits ``mode=report-only`` JSON to
stdout so existing diagnostic callers keep the same contract.

Events ``merge_group``, ``push``, and ``workflow_dispatch`` always classify as
``full_run=true``. Unknown paths, workflow edits, global invalidators, or
missing/invalid SHAs conservatively fall back to ``full_run=true``.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import re
import subprocess
from pathlib import Path
from typing import Iterable

ZERO_SHA = "0" * 40
FULL_SHA = re.compile(r"[0-9a-f]{40}")

# Files under docs/ that are NOT pure documentation.
NON_DOC_DOCS_PREFIXES = ("docs/schemas/",)
NON_DOC_DOCS_EXACT = (
    "docs/reachin-stockings-material-v1.schema.json",
    "docs/tension-v1.json",
)

# Exact global and cross-lane inputs that need conservative full runs.
GLOBAL_FULL_RUN_EXACT = (
    "Cargo.toml",
    "Cargo.lock",
    "tools/ci_change_classifier.py",
    "tools/test_ci_change_classifier.py",
    # These non-Rust inputs have checked consumers across lane boundaries.
    "docs/industrial-v1.json",
    "plugins/blender/reachin_stockings/abi.py",
    "plugins/blender/reachin_stockings/knit_axis.py",
    "plugins/blender/reachin_stockings/multi_item_abi.py",
    "validation/product-v1/plain-cotton.json",
    "validation/sizing-v1/ease.csv",
    "validation/optical-coupon-v1/scene.json",
)

# Tools consumed by cpu-asset-checks Rust/contract steps.
CPU_RUST_TOOLS = (
    "tools/asset_contract.py",
    "tools/check_glb_delivery.cjs",
    "tools/run_hosiery_samples.py",
    "tools/test_run_hosiery_samples.py",
    "tools/check_hosiery_samples.py",
)

# Tools consumed by blender-native.yml.
BLENDER_TOOL_PATTERNS = (
    "tools/*blender*",
    "tools/measure_*",
    "tools/verify_blender53_*",
    "tools/verify_native_craft_capture.py",
    "tools/check_glb_delivery.cjs",
    "tools/check_hosiery_samples.py",
    "tools/asset_contract.py",
    "tools/stack253_fixture.py",
    "tools/native_craft_fixture.py",
    "tools/shoe_contact_diagnostic.py",
    "tools/check_product_export.py",
    "tools/check_yarn_compression_cycle.py",
    "tools/contact_surface_audit.py",
    "tools/test_contact_surface_audit.py",
    "tools/test_check_product_export.py",
    "tools/test_check_yarn_compression_cycle.py",
    "tools/test_measure_optical_coupon.py",
    "tools/test_certified_stack_blender.py",
    "tools/fixtures/shoe_contact_reference_v1.json",
)

# Pure TSX/UI allowlist under apps/reachin-studio/ (zero Node.js / zero package.json).
STUDIO_PURE_UI_EXACT = (
    "apps/reachin-studio/App.tsx",
    "apps/reachin-studio/App.test.tsx",
    "apps/reachin-studio/tsconfig.json",
)


def _is_studio_pure_ui(path: str) -> bool:
    if path in STUDIO_PURE_UI_EXACT:
        return True
    if path.startswith("apps/reachin-studio/ui/src/"):
        return path.endswith((".tsx", ".ts", ".css", ".svg"))
    if path.startswith("apps/reachin-studio/ui/tests/"):
        return path.endswith((".tsx", ".ts"))
    return False


def _valid_path(path: str) -> bool:
    return (
        bool(path)
        and not any(ord(char) < 32 or char == "\\" for char in path)
        and all(part not in ("", ".", "..") for part in path.split("/"))
    )


def is_schema_or_contract_doc(path: str) -> bool:
    return path in NON_DOC_DOCS_EXACT or path.startswith(NON_DOC_DOCS_PREFIXES)


def is_tier0_doc(path: str) -> bool:
    """Return True if path is strictly documentation / markdown only."""
    if not path.lower().endswith(".md") or is_schema_or_contract_doc(path):
        return False
    if path in ("AGENTS.md", "CLAUDE.md", "tools/README.md"):
        return True
    if "/" not in path:
        return True
    if path.startswith("docs/"):
        return True
    if path.startswith("validation/"):
        return True
    if path.startswith("plugins/") and (
        "/docs/" in path or path.endswith("/README.md")
    ):
        return True
    if path.startswith("ci/") and path.endswith("/README.md"):
        return True
    return False


def _matches_any_prefix(path: str, prefixes: Iterable[str]) -> bool:
    return any(path.startswith(prefix) for prefix in prefixes)


def _matches_any_pattern(path: str, patterns: Iterable[str]) -> bool:
    return any(fnmatch.fnmatch(path, pat) for pat in patterns)


def _full_run(reason: str, changed_count: int = 0) -> dict[str, object]:
    return {
        "tier": 3,
        "full_run": True,
        "reason": reason,
        "changed_count": changed_count,
        "cpu_docs_samples": True,
        "cpu_python_qa": True,
        "cpu_rust": True,
        "cpu_gpu_cpu_tests": True,
        "win_core": True,
        "win_studio_rust": True,
        "studio_ui": True,
        "win_wear": True,
        "win_device": True,
        "win_any": True,
        "blender_native": True,
    }


def classify_paths(
    paths: Iterable[str],
    *,
    force_full: bool = False,
    fallback_reason: str | None = None,
) -> dict[str, object]:
    """Classify a list of repository-relative changed paths."""
    if force_full:
        return _full_run("forced-full-run")
    if fallback_reason:
        return _full_run(fallback_reason)

    norm = list(paths)
    if not norm:
        return _full_run("empty-diff")
    if not all(_valid_path(path) for path in norm):
        return _full_run("unrecognized-path-format", len(norm))

    # Global invalidators trigger a full run across all workflows.
    for p in norm:
        if p in GLOBAL_FULL_RUN_EXACT:
            return _full_run(f"global-trigger:{p}", len(norm))

    if all(is_tier0_doc(p) for p in norm):
        return {
            "tier": 0,
            "full_run": False,
            "reason": "docs-only",
            "changed_count": len(norm),
            "cpu_docs_samples": True,
            "cpu_python_qa": False,
            "cpu_rust": False,
            "cpu_gpu_cpu_tests": False,
            "win_core": False,
            "win_studio_rust": False,
            "studio_ui": False,
            "win_wear": False,
            "win_device": False,
            "win_any": False,
            "blender_native": False,
        }

    tier = 1
    cpu_python_qa = False
    cpu_rust = False
    cpu_gpu_cpu_tests = False
    win_core = False
    win_studio_rust = False
    studio_ui = False
    win_wear = False
    win_device = False
    blender_native = False
    reasons: set[str] = set()

    for p in norm:
        if is_tier0_doc(p):
            continue

        if p.startswith(".github/"):
            return _full_run(f"workflow-or-github-config:{p}", len(norm))

        # Schemas / contract JSONs (consumed across Rust/GPU/host lanes).
        if is_schema_or_contract_doc(p):
            return _full_run(f"schema-or-contract:{p}", len(norm))

        # Non-doc validation datasets (e.g. validation/asset-v1/black.rsk.json
        # is embedded via include_str! by reachin-gpu examples and tests).
        if p.startswith("validation/"):
            return _full_run(f"validation-input:{p}", len(norm))

        # Windows launcher script (invokes `nsh package`, `nsh run`, and `nsh run --release`).
        if p in ("Launch-Studio.cmd", "ci/windows/studio-package.ps1"):
            win_studio_rust = True
            studio_ui = True
            win_wear = True
            tier = max(tier, 1)
            reasons.add("launch-studio-cmd")
            continue

        # Initial crate-level estimates; not a cross-language dependency proof.
        if p.startswith("crates/reachin-core/"):
            cpu_python_qa = True
            cpu_rust = True
            cpu_gpu_cpu_tests = True
            win_core = True
            win_studio_rust = True
            studio_ui = True
            win_wear = True
            win_device = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:core")
            continue
        if p.startswith("crates/reachin-body/"):
            cpu_python_qa = True
            cpu_rust = True
            cpu_gpu_cpu_tests = True
            win_core = True
            win_studio_rust = True
            studio_ui = True
            win_wear = True
            win_device = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:body")
            continue
        if p.startswith("crates/reachin-geometry/"):
            cpu_python_qa = True
            cpu_rust = True
            cpu_gpu_cpu_tests = True
            win_core = True
            win_studio_rust = True
            studio_ui = True
            win_wear = True
            win_device = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:geometry")
            continue
        if p.startswith("crates/reachin-textile/"):
            cpu_python_qa = True
            cpu_rust = True
            cpu_gpu_cpu_tests = True
            win_core = True
            win_studio_rust = True
            studio_ui = True
            win_wear = True
            win_device = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:textile")
            continue
        if p.startswith("crates/reachin-export/"):
            cpu_python_qa = True
            cpu_rust = True
            # reachin-gpu does NOT depend on reachin-export.
            win_core = True
            win_studio_rust = True
            studio_ui = True
            win_wear = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:export")
            continue
        if p.startswith("crates/reachin-cli/"):
            cpu_python_qa = True
            cpu_rust = True
            # reachin-gpu and reachin-studio do NOT depend on reachin-cli.
            win_core = True
            win_wear = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:cli")
            continue
        if p.startswith("crates/reachin-ffi/"):
            cpu_python_qa = True
            cpu_rust = True
            # reachin-cli, reachin-studio, and reachin-gpu do NOT depend on reachin-ffi.
            win_core = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:ffi")
            continue
        if p.startswith("crates/reachin-gpu/"):
            cpu_python_qa = True
            cpu_rust = True
            cpu_gpu_cpu_tests = True
            # No crate in windows-core-and-existing-gates depends on reachin-gpu;
            # reachin-studio depends on reachin-gpu, so Studio Rust, Studio UI, wear, and device run.
            win_studio_rust = True
            studio_ui = True
            win_wear = True
            win_device = True
            # blender-native does NOT depend on reachin-gpu.
            tier = max(tier, 3)
            reasons.add("crate:gpu")
            continue
        if p.startswith("apps/reachin-studio/"):
            if _is_studio_pure_ui(p):
                cpu_python_qa = True
                studio_ui = True
                # The QuickJS lane runs TSX only; keep the separate Rust bridge receipts.
                win_studio_rust = True
                # Mounted TSX replay consumes the actual CLI fixture predecessor.
                win_wear = True
                tier = max(tier, 1)
                reasons.add("app:studio-ui")
                continue
            if (
                p.startswith("apps/reachin-studio/src/")
                or p.startswith("apps/reachin-studio/tests/")
                or p
                in (
                    "apps/reachin-studio/nsh.json",
                    "apps/reachin-studio/Cargo.toml",
                    "apps/reachin-studio/Cargo.lock",
                )
            ):
                cpu_python_qa = True
                # reachin-gpu and the 7 core workspace crates do NOT depend on reachin-studio.
                win_studio_rust = True
                studio_ui = True
                win_wear = True
                tier = max(tier, 2)
                reasons.add("app:studio")
                continue
            return _full_run(f"unknown-studio-path:{p}", len(norm))

        # Any unknown crate/app path falls back safely to full run.
        if p.startswith("crates/") or p.startswith("apps/"):
            return _full_run(f"unknown-rust-path:{p}", len(norm))

        # Plugins & CI Blender infra.
        # Non-doc files under plugins/blender/ conservatively trigger a full run
        # because Rust crates embed plugin sources via include_str! (e.g. knit_axis.py).
        if p.startswith("plugins/blender/"):
            return _full_run(f"blender-plugin:{p}", len(norm))
        if p.startswith("ci/blender/"):
            cpu_python_qa = True
            blender_native = True
            reasons.add("blender-infra")
            continue
        if p.startswith("plugins/unreal/"):
            cpu_python_qa = True
            reasons.add("unreal")
            continue

        # Tools & scripts.
        if p.startswith("tools/"):
            rust_tool = p in CPU_RUST_TOOLS
            blender_tool = _matches_any_pattern(p, BLENDER_TOOL_PATTERNS)
            if not (rust_tool or blender_tool or p == "tools/check_openpbr_mapping_catalog.py"):
                return _full_run(f"unclassified-tool:{p}", len(norm))
            cpu_python_qa = True
            cpu_rust |= rust_tool
            blender_native |= blender_tool
            reasons.add("tools")
            continue

        # Unknown top-level path -> conservative full run.
        return _full_run(f"unclassified-path:{p}", len(norm))

    win_any = win_core or win_studio_rust or studio_ui or win_wear or win_device
    return {
        "tier": tier,
        "full_run": False,
        "reason": ",".join(sorted(reasons)) or "tier1",
        "changed_count": len(norm),
        "cpu_docs_samples": True,
        "cpu_python_qa": cpu_python_qa,
        "cpu_rust": cpu_rust,
        "cpu_gpu_cpu_tests": cpu_gpu_cpu_tests,
        "win_core": win_core,
        "win_studio_rust": win_studio_rust,
        "studio_ui": studio_ui,
        "win_wear": win_wear,
        "win_device": win_device,
        "win_any": win_any,
        "blender_native": blender_native,
    }


def git_changed_files(
    base: str,
    head: str,
    *,
    pr_head: str | None = None,
    cwd: Path | None = None,
) -> tuple[list[str] | None, str | None]:
    """Read a net diff, verifying the PR merge candidate's two parents when given."""
    if not FULL_SHA.fullmatch(base) or base == ZERO_SHA:
        return None, "missing-or-invalid-base-sha"
    if not FULL_SHA.fullmatch(head) or head == ZERO_SHA:
        return None, "missing-or-invalid-head-sha"
    if pr_head is not None and (not FULL_SHA.fullmatch(pr_head) or pr_head == ZERO_SHA):
        return None, "missing-or-invalid-pr-head-sha"

    try:
        if pr_head is not None:
            parents = _git(["rev-list", "--parents", "-n", "1", head, "--"], cwd)
            if parents.returncode or parents.stdout.split() != [
                head.encode(), base.encode(), pr_head.encode()
            ]:
                return None, "pr-merge-parents-mismatch"
        diff = _git(["diff", "--no-renames", "--name-only", "-z", base, head, "--"], cwd)
    except (OSError, subprocess.TimeoutExpired):
        return None, "git-unavailable"
    if diff.returncode:
        return None, "git-diff-failed"
    if not diff.stdout:
        return None, "empty-diff"
    if not diff.stdout.endswith(b"\0"):
        return None, "invalid-git-path-records"
    try:
        paths = diff.stdout[:-1].decode("utf-8").split("\0")
    except UnicodeDecodeError:
        return None, "invalid-git-path-encoding"
    return paths, None


def _git(args: list[str], cwd: Path | None) -> subprocess.CompletedProcess[bytes]:
    return subprocess.run(
        ["git", *args], cwd=cwd, check=False, capture_output=True, timeout=15
    )


def _format_output_value(value: object) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    return str(value).replace("\r", " ").replace("\n", " ")


def write_github_output(path: Path, payload: dict[str, object]) -> None:
    """Append key=value lines to a GitHub Actions output file."""
    lines = [f"{key}={_format_output_value(value)}" for key, value in payload.items()]
    with path.open("a", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(lines) + "\n")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--event", default="", help="GitHub event name")
    parser.add_argument("--base", default="", help="Base commit SHA")
    parser.add_argument("--head", default="", help="Test merge or push head commit SHA")
    parser.add_argument("--pr-head", default="", help="Original PR head SHA")
    parser.add_argument(
        "--github-output",
        default="",
        help="Path to GITHUB_OUTPUT file (switches mode to active and appends key=value lines)",
    )
    parser.add_argument(
        "--paths",
        nargs="*",
        default=None,
        help="Explicit changed paths (skips git diff when provided)",
    )
    parser.add_argument(
        "--force-full",
        action="store_true",
        help="Force full-run classification",
    )
    args = parser.parse_args(argv)

    if args.force_full or args.event == "workflow_dispatch":
        result = classify_paths([], force_full=True)
    elif args.event == "merge_group":
        result = classify_paths([], fallback_reason="merge-group-full-run")
    elif args.event == "push":
        result = classify_paths([], fallback_reason="push-full-run")
    elif args.paths is not None:
        result = classify_paths(args.paths)
    elif args.event not in ("", "pull_request"):
        result = classify_paths([], fallback_reason="unrecognized-event")
    else:
        pr_head = args.pr_head if args.event == "pull_request" else None
        paths, err = git_changed_files(args.base, args.head, pr_head=pr_head)
        result = classify_paths(paths or [], fallback_reason=err)

    mode = "active" if args.github_output else "report-only"
    payload = {"mode": mode, **result}
    if args.github_output:
        write_github_output(Path(args.github_output), payload)

    print(json.dumps(payload, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
