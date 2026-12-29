#!/usr/bin/env python3
"""Classify changed files into CI execution tiers for ReachinStockings.

Used by `.github/workflows/cpu-asset-checks.yml`, `windows-checks.yml`, and
`blender-native.yml` to skip irrelevant heavy runners safely while keeping
required fan-in gate jobs green.

Tier overview (soundness-first, derived from the workspace Cargo.toml DAG):
  - Tier 0: Docs / Markdown only (excluding schemas and docs/tension-v1.json).
            Runs only lightweight `docs-and-samples` checks.
  - Tier 1: Non-Rust QA / tools / Unreal / schemas / validation data.
            Runs Python QA + contract checks; Rust only when affected.
  - Tier 2: Crate-scoped Rust changes.
            Runs affected crates and transitive reverse-dependents only.
  - Tier 3: GPU / Studio / Cargo.* / workflow / classifier / fallback.
            Runs full affected suites (or all suites on fallback).

Verified Cargo workspace dependency DAG (direct deps):
  - reachin-core:     []
  - reachin-body:     [core]
  - reachin-textile:  [core]
  - reachin-geometry: [core, body] (dev: [textile])
  - reachin-export:   [core, body, geometry, textile]
  - reachin-cli:      [core, textile, export] (transitive: body, geometry)
  - reachin-ffi:      [core, geometry, textile, export] (dev: [body])
  - reachin-gpu:      [core, body, geometry, textile]
  - reachin-studio:   [core, export, gpu] (transitive: body, geometry, textile)
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Iterable

ZERO_SHA = "0" * 40

# Files under docs/ that are NOT pure documentation.
NON_DOC_DOCS_PREFIXES = ("docs/schemas/",)
NON_DOC_DOCS_EXACT = (
    "docs/reachin-stockings-material-v1.schema.json",
    "docs/tension-v1.json",
)

# Exact or prefix paths that affect Cargo resolution or CI gating itself.
GLOBAL_FULL_RUN_EXACT = ("Cargo.toml", "Cargo.lock", "tools/ci_change_classifier.py")

# Validation directories consumed by CPU Rust export/asset contract checks.
CPU_RUST_VALIDATION_PREFIXES = (
    "validation/asset-v1/",
    "validation/hosiery-v1/",
    "validation/hosiery-runner-v1/",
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

# Crates that reachin-gpu transitively depends on.
GPU_DEP_CRATES = (
    "crates/reachin-core/",
    "crates/reachin-body/",
    "crates/reachin-geometry/",
    "crates/reachin-textile/",
    "crates/reachin-gpu/",
)

# Crates exercised by blender-native.yml (excludes reachin-gpu and studio).
BLENDER_CRATES = (
    "crates/reachin-core/",
    "crates/reachin-body/",
    "crates/reachin-geometry/",
    "crates/reachin-textile/",
    "crates/reachin-export/",
    "crates/reachin-ffi/",
    "crates/reachin-cli/",
)


def _normalize(path: str) -> str:
    p = path.strip().replace("\\", "/")
    while p.startswith("./"):
        p = p[2:]
    return p


def is_schema_or_contract_doc(path: str) -> bool:
    return path in NON_DOC_DOCS_EXACT or path.startswith(NON_DOC_DOCS_PREFIXES)


def is_tier0_doc(path: str) -> bool:
    """Return True if path is strictly documentation / markdown only."""
    if is_schema_or_contract_doc(path):
        return False
    if path in ("AGENTS.md", "CLAUDE.md", "tools/README.md"):
        return True
    if "/" not in path and path.lower().endswith(".md"):
        return True
    if path.startswith("docs/"):
        return True
    if path.startswith("validation/") and path.lower().endswith(".md"):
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

    norm = [_normalize(p) for p in paths if _normalize(p)]
    if not norm:
        return {
            "tier": 0,
            "full_run": False,
            "reason": "empty-diff",
            "changed_count": 0,
            "cpu_docs_samples": True,
            "cpu_python_qa": False,
            "cpu_rust": False,
            "cpu_gpu_cpu_tests": False,
            "win_core": False,
            "win_wear": False,
            "win_device": False,
            "win_any": False,
            "blender_native": False,
        }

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
    win_wear = False
    win_device = False
    blender_native = False
    reasons: set[str] = set()

    for p in norm:
        if is_tier0_doc(p):
            continue

        # Workflow self-triggers.
        if p == ".github/workflows/cpu-asset-checks.yml":
            cpu_python_qa = True
            cpu_rust = True
            cpu_gpu_cpu_tests = True
            tier = max(tier, 3)
            reasons.add("workflow:cpu-asset-checks")
            continue
        if p == ".github/workflows/windows-checks.yml":
            win_core = True
            win_wear = True
            win_device = True
            tier = max(tier, 3)
            reasons.add("workflow:windows-checks")
            continue
        if p == ".github/workflows/blender-native.yml":
            blender_native = True
            tier = max(tier, 3)
            reasons.add("workflow:blender-native")
            continue

        # Any other workflow change stays conservative on Python QA only;
        # each path-filtered workflow already self-triggers on its own file.
        if p.startswith(".github/"):
            cpu_python_qa = True
            reasons.add("github-meta")
            continue

        # Schemas / contract JSONs.
        if is_schema_or_contract_doc(p):
            cpu_python_qa = True
            cpu_rust = True
            win_core = True
            win_wear = True
            win_device = True
            blender_native = True
            reasons.add("schema-or-contract")
            continue

        # Validation datasets.
        if p.startswith("validation/"):
            cpu_python_qa = True
            if _matches_any_prefix(p, CPU_RUST_VALIDATION_PREFIXES):
                cpu_rust = True
            win_core = True
            win_wear = True
            win_device = True
            blender_native = True
            reasons.add("validation-data")
            continue

        # Windows launcher script.
        if p == "Launch-Studio.cmd":
            win_core = True
            tier = max(tier, 1)
            reasons.add("launch-studio-cmd")
            continue

        # Rust crates (DAG-verified per-crate rules).
        if p.startswith("crates/reachin-core/"):
            cpu_python_qa = True
            cpu_rust = True
            cpu_gpu_cpu_tests = True
            win_core = True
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
            win_wear = True
            blender_native = True
            tier = max(tier, 2)
            reasons.add("crate:export")
            continue
        if p.startswith("crates/reachin-cli/"):
            cpu_python_qa = True
            cpu_rust = True
            # reachin-gpu does NOT depend on reachin-cli.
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
            # reachin-studio depends on reachin-gpu, so core and wear run.
            win_core = True
            win_wear = True
            win_device = True
            # blender-native does NOT depend on reachin-gpu.
            tier = max(tier, 3)
            reasons.add("crate:gpu")
            continue
        if p.startswith("apps/reachin-studio/"):
            cpu_python_qa = True
            # reachin-gpu and reachin-cli do NOT depend on reachin-studio.
            win_core = True
            win_wear = True
            tier = max(tier, 3)
            reasons.add("app:studio")
            continue

        # Any unknown crate/app path falls back safely to full run.
        if p.startswith("crates/") or p.startswith("apps/"):
            return _full_run(f"unknown-rust-path:{p}", len(norm))

        # Plugins & CI Blender infra.
        if p.startswith("plugins/blender/") or p.startswith("ci/blender/"):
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
            cpu_python_qa = True
            if p in CPU_RUST_TOOLS:
                cpu_rust = True
            if _matches_any_pattern(p, BLENDER_TOOL_PATTERNS):
                blender_native = True
            reasons.add("tools")
            continue

        # Unknown top-level path -> conservative full run.
        return _full_run(f"unclassified-path:{p}", len(norm))

    win_any = win_core or win_wear or win_device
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
        "win_wear": win_wear,
        "win_device": win_device,
        "win_any": win_any,
        "blender_native": blender_native,
    }


def git_changed_files(base: str, head: str) -> tuple[list[str] | None, str | None]:
    """Return (paths, error_reason) from `git diff --name-only base head`."""
    base = (base or "").strip()
    head = (head or "HEAD").strip()
    if not base or base == ZERO_SHA:
        return None, "missing-or-zero-base-sha"
    try:
        proc = subprocess.run(
            ["git", "diff", "--name-only", base, head],
            check=False,
            capture_output=True,
            text=True,
        )
    except OSError as exc:
        return None, f"git-exec-error:{exc}"
    if proc.returncode != 0:
        return None, f"git-diff-failed:{proc.returncode}"
    lines = [line for line in proc.stdout.splitlines() if line.strip()]
    return lines, None


def _write_github_output(result: dict[str, object], output_path: Path) -> None:
    with output_path.open("a", encoding="utf-8") as handle:
        for key, value in result.items():
            if isinstance(value, bool):
                encoded = "true" if value else "false"
            else:
                encoded = str(value)
            handle.write(f"{key}={encoded}\n")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--event", default="", help="GitHub event name")
    parser.add_argument("--base", default="", help="Base commit SHA")
    parser.add_argument("--head", default="HEAD", help="Head commit SHA")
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
    parser.add_argument(
        "--format",
        choices=("json", "github-output"),
        default="json",
        help="Output format",
    )
    parser.add_argument(
        "--github-output",
        default="",
        help="Optional path to append key=value outputs (defaults to $GITHUB_OUTPUT)",
    )
    args = parser.parse_args(argv)

    if args.force_full or args.event == "workflow_dispatch":
        result = classify_paths([], force_full=True)
    elif args.paths is not None:
        result = classify_paths(args.paths)
    else:
        paths, err = git_changed_files(args.base, args.head)
        result = classify_paths(paths or [], fallback_reason=err)

    if args.format == "github-output":
        out = args.github_output or os.environ.get("GITHUB_OUTPUT", "")
        if out:
            _write_github_output(result, Path(out))
        for key, value in result.items():
            encoded = str(value).lower() if isinstance(value, bool) else str(value)
            print(f"{key}={encoded}")
    else:
        print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
