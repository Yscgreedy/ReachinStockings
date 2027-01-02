"""Opt-in Windows execution deduplication for a reviewed, unchanged geometry test scope.

Default CI does not invoke this script. Every uncertain receipt or selection
falls back to the original seven-crate command; a real test/compile failure
is never converted to success. This is a candidate, not a speed claim.
"""
from __future__ import annotations

import collections
import datetime as dt
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

from ci_main_shadow import (
    REPOSITORY, REPO_ID, OWNER_ID, LIVE_PROFILE,
    GitHub, KeepFull, checkout_head, oid, payload_list, positive,
    require, validate_commit, validate_job,
)

ANCHOR_ENV = "REACHIN_WINDOWS_CORE_DEDUPE_ANCHOR"
CPU_WORKFLOW_ID = 466239239
CPU_WORKFLOW_PATH = ".github/workflows/cpu-asset-checks.yml"
CPU_WORKFLOW_BLOB = "ac30bbd031648978e556337869888ef7e4d65774"
RUSTC = "rustc 1.101.0 (4fe83d837 2026-12-22)"
# The reviewed baseline already executed these exact in-memory geometry
# libtests on both OSes. Keep all other Windows tests (including geometry
# integration tests, platform/path/DLL checks and all ignored controls).
OMIT = frozenset((
    "mesher::quad_probe::affine_and_unwrapped_seam_agree",
    "mesher::quad_probe::bilinear_stretch_survives_winding_change",
    "mesher::quad_probe::cross_resolution_parametric_ring_vertex_aggregate_report",
    "mesher::quad_probe::default_crop_has_no_authored_diagonal_correspondence",
    "mesher::quad_probe::parametric_leg_diagonal_report",
    "mesher::quad_probe::parametric_ring_vertex_aggregate_vs_face_gradient_report",
    "mesher::quad_probe::posed_degenerate_triangle_is_rejected",
    "mesher::quad_probe::posed_parametric_ring_vertex_aggregate_report",
    "mesher::quad_probe::reject_ambiguous_or_degenerate_samples",
    "mesher::quad_probe::vertex_aggregate_affine_and_non_affine_controls",
    "mesher::tests::adaptive_rings_stay_ordered_within_narrow_intervals",
    "mesher::tests::all_cut_types_generate_valid_lods_and_normalized_weights",
    "mesher::tests::body_preview_has_smooth_normals_and_capped_waist",
    "mesher::tests::bundled_mannequin_garment_uses_exact_cut_bounds_at_all_lods",
    "mesher::tests::closed_toe_has_no_pinhole_and_open_toe_starts_further_back",
    "mesher::tests::conformal_lods_decimate_cleanly_on_all_cc0_mannequins",
    "mesher::tests::imported_body_preview_passthrough_preserves_original_mesh",
    "mesher::tests::material_origins::bundled_pantyhose_audit_every_vertex_before_contact",
    "mesher::tests::material_origins::coincident_collapse_cannot_overwrite_exact_owner",
    "mesher::tests::material_origins::seam_copies_share_only_their_source_and_collapses_never_claim_it",
    "mesher::tests::neutral_conformal_lods_do_not_add_body_crossings_on_bundled_mannequins",
    "mesher::tests::open_toe_at_minimum_coverage_can_generate_all_lods",
    "mesher::tests::pantyhose_and_body_preview_close_pelvis_midline",
    "mesher::tests::retained_face_replay_distinguishes_identity_collapse_replacement_and_accidental_match",
    "mesher::tests::seated_conformal_lods_do_not_create_body_crossings",
    "mesher::tests::single_source_side_is_independent_of_current_position_and_keeps_full_reference",
    "mesher::tests::toe_closure_actual_bundled_provenance_preserves_generated_meshes",
    "mesher::tests::toe_closure_open_and_partial_coverage_do_not_invent_missing_seam",
    "render_binding::shell::tests::changing_render_budget_cannot_drive_the_solver",
    "render_binding::shell::tests::interior::posed_shell_interior",
    "render_binding::shell::tests::invalid_roots_reject_the_whole_budget_and_keep_identity_available",
    "style_topology::tests::actual_bundled_body_discriminates_styles_and_waist_opening",
    "style_topology::tests::all_builtin_cc0_mannequins_match_style_topology_for_all_cuts",
    "style_topology::tests::ambiguous_weld_is_inconclusive_in_strict_mode",
    "style_topology::tests::detects_duplicate_nonmanifold_and_invalid_faces",
    "style_topology::tests::detects_unexpected_interior_boundary",
    "style_topology::tests::fresh_bundled_presets_and_default_match_their_label_at_every_lod",
    "style_topology::tests::inherited_subdivision_topology_preserves_submicrometre_edges_and_checks_witnesses",
    "style_topology::tests::twin_tubes_weld_uv_seams_without_merging_pieces",
    "toe_box::tests::toe_box_is_noop_on_synthetic_cylinder",
    "toe_box::tests::toe_box_replaces_individual_toes_with_smooth_watertight_cap_on_all_cc0",
    "toe_closure::tests::corner_copies_reject_conflicting_or_reordered_domain_claim",
    "toe_closure::tests::source_chain_requires_unique_ids_and_real_edges",
    "toe_closure::tests::true_original_copies_and_missing_intersection_ancestry",
    "toe_contact::tests::actual_caps",
    "toe_contact::tests::final_incident_guard_detects_shared_vertex_interior_overlap",
    "toe_contact::tests::open_toe_is_unchanged",
    "toe_contact::tests::peak_binding_fails_closed_on_differently_skinned_coincident_edges",
    "toe_contact::tests::protected_chord_detects_interior_dip",
    "toe_contact::tests::synchronous_guard_blocks_reported_shared_edge_midpath_collision",
))
CORE = ["cargo", "+stable-x86_64-pc-windows-msvc", "test", "--locked"] + [
    part for crate in (
        "reachin-core", "reachin-body", "reachin-geometry", "reachin-textile",
        "reachin-export", "reachin-ffi", "reachin-cli",
    ) for part in ("-p", crate)
]
LINUX_STEP = "Run cargo +stable test --locked -p reachin-core -p reachin-body -p reachin-geometry -p reachin-textile -p reachin-export -p reachin-ffi -p reachin-cli"
LEAF = re.compile(r"crates/reachin-(?:cli|ffi)/src/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_-]+\.rs")
STAMP = re.compile(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z ")


def git(*args):
    return subprocess.check_output(["git", *args], timeout=20)


def delta(before, after):
    # NUL-delimited exact statuses; --no-renames makes rename/delete refusal
    # deterministic. The selector never uses an untrusted path as a command.
    raw = git("diff", "--no-renames", "--name-status", "-z", before, after, "--")
    require(not raw or raw.endswith(b"\0"), "invalid-diff")
    fields = raw[:-1].decode("utf-8").split("\0") if raw else []
    require(len(fields) % 2 == 0, "invalid-diff")
    return list(zip(fields[::2], fields[1::2]))


def eligible(rows, *, allow_empty=False):
    return bool(rows or allow_empty) and all(
        status in ("A", "M") and LEAF.fullmatch(path)
        for status, path in rows
    ) and len({path for _, path in rows}) == len(rows)


def identity(event, merge, anchor):
    pr = event["pull_request"]
    number = positive(pr["number"])
    base, head = oid(pr["base"]["sha"]), oid(pr["head"]["sha"])
    require(event["number"] == number
            and event["repository"]["id"] == REPO_ID
            and event["repository"]["full_name"] == REPOSITORY
            and pr["base"]["ref"] == "main"
            and pr["base"]["repo"]["id"] == pr["head"]["repo"]["id"] == REPO_ID
            and pr["user"]["id"] == OWNER_ID
            and pr["state"] == "open", "not-owner-pr")
    require(git("rev-list", "--parents", "-n", "1", merge).decode().split()
            == [merge, base, head]
            and git("rev-parse", "HEAD").decode().strip() == merge,
            "local-merge-mismatch")
    require(git("rev-parse", f"{merge}:{CPU_WORKFLOW_PATH}").decode().strip()
            == CPU_WORKFLOW_BLOB, "cpu-workflow-drift")
    changed = delta(base, merge)
    require(eligible(changed), "not-leaf-rust-source-only")
    require(git("merge-base", anchor, base).decode().strip() == anchor,
            "review-anchor-not-ancestor")
    since_anchor = delta(anchor, base)
    require(eligible(since_anchor, allow_empty=True), "reviewed-upstream-anchor-drift")
    for end, rows in ((merge, changed), (base, since_anchor)):
        for _status, path in rows:
            require(git("ls-tree", end, "--", path).startswith(b"100644 blob "),
                    "not-regular-leaf-rust-source")
    require(not git("status", "--porcelain", "--untracked-files=no"), "dirty-source")
    return number, base, head, pr["head"]["ref"]


def passed_geometry_names(log):
    lines = [STAMP.sub("", x).strip() for x in log.splitlines()]
    starts = [i for i, line in enumerate(lines)
              if line.startswith("Running unittests src/lib.rs ")
              and "target/debug/build/reachin-geometry/" in line]
    require(len(starts) == 1, "missing-or-ambiguous-geometry-harness")
    results = []
    for line in lines[starts[0] + 1:]:
        if line.startswith("test result:"):
            summary = re.match(r"test result: ok\. (\d+) passed; 0 failed;", line)
            require(summary and int(summary.group(1)) == len(results), "geometry-harness-failed")
            require(set(OMIT) <= set(results) and len(results) == len(set(results)),
                    "geometry-name-receipt-mismatch")
            return set(results)
        match = re.fullmatch(r"test (\S+) \.\.\. ok", line)
        if match:
            results.append(match.group(1))
    raise KeepFull("missing-geometry-summary")


def linux_receipt(api, *, number, base, head, branch, merge, tree, now):
    runs = payload_list(api.read(
        f"actions/runs?head_sha={head}&event=pull_request&per_page=100"), "workflow_runs")
    rows = [r for r in runs if r["path"] == CPU_WORKFLOW_PATH]
    require(len(rows) == 1, "missing-or-ambiguous-linux-run")
    run = rows[0]
    rid = positive(run["id"])
    require(run["workflow_id"] == CPU_WORKFLOW_ID and run["event"] == "pull_request"
            and run["head_sha"] == head and run["head_branch"] == branch
            and run["repository"]["id"] == run["head_repository"]["id"] == REPO_ID
            and run["status"] == "completed" and run["conclusion"] == "success"
            and run["run_attempt"] == 1 and not run.get("referenced_workflows"),
            "linux-run-not-exact-success")
    prs = run.get("pull_requests", [])
    # Some Actions REST responses omit associations; the pinned checkout
    # log and signed merge parents still bind the run in that case.
    require(len(prs) <= 1 and all(p["number"] == number
            and p["head"]["sha"] == head and p["base"]["sha"] == base for p in prs),
            "linux-pr-association-mismatch")
    jobs = payload_list(api.read(f"actions/runs/{rid}/attempts/1/jobs?per_page=100"), "jobs")
    checks = payload_list(api.read(f"commits/{head}/check-runs?filter=all&per_page=100"), "check_runs")
    check_map = {j["id"]: j for j in checks}
    require(len(check_map) == len(checks), "ambiguous-check-runs")
    for name in ("rust-core-and-export", "asset-tests"):
        candidates = [j for j in jobs if j["name"] == name]
        require(len(candidates) == 1, "missing-or-ambiguous-linux-job")
        job = candidates[0]
        # Match the current live-profile receipt predicates; CPU core and
        # aggregate have no optional Windows route. Historical profile is not
        # a substitute for the reviewed current Linux workflow.
        proof = validate_job(job, run, check_map, True, now,
                             {"profile": LIVE_PROFILE}, {})
        if name == "asset-tests":
            continue
        require(set(job["labels"]) in ({"ubuntu-latest"}, {"ubuntu-24.04"}),
                "not-hosted-linux")
        jid, step, _seconds = proof
        require(checkout_head(api.checkout_log(jid, step), number) == merge,
                "linux-tested-different-merge")
        required = [s for s in job["steps"]
                    if s["name"] == LINUX_STEP and s["conclusion"] == "success"]
        require(len(required) == 1, "missing-linux-full-core-step")
        passed_geometry_names(api.checkout_log(jid, required[0]["number"]))
    require(validate_commit(api.read(f"git/commits/{merge}"), merge, [base, head]) == tree,
            "signed-tree-mismatch")
    return rid


def list_names(stdout):
    return collections.Counter(
        match.group(1) for line in stdout.splitlines()
        if (match := re.fullmatch(r"(.+): test", line.strip()))
    )


OMITTED = collections.Counter(OMIT)
SKIP_ARGS = ["--exact"] + [
    part for n in sorted(OMIT) for part in ("--skip", n)
]
INCLUDE_ARGS = ["--exact", *sorted(OMIT)]
LIST = CORE + ["--lib", "--tests", "--", "--list"]


def exact_partition(before, after, complement):
    require(bool(before) and all(before[name] == 1 for name in OMIT),
            "windows-omit-name-missing-or-duplicate")
    expected = before.copy()
    for name in OMIT:
        del expected[name]
    require(after == expected and complement == OMITTED,
            "windows-filters-do-not-form-exact-partition")
    return expected


def actual_names(output, *, passed_only=False):
    # Doc-tests follow ordinary test targets; keep them in the original
    # command, but don't mix source-path names with libtest inventory.
    result = collections.Counter()
    for line in output.splitlines():
        if "Doc-tests " in line:
            break
        m = re.fullmatch(r"test (.+) \.\.\. (ok|ignored(?:,.*)?)", line.strip())
        if m and (not passed_only or m.group(2) == "ok"):
            result[m.group(1)] += 1
    return result


# Actual unchanged upstream doc-harness counts from #469; FFI src changes
# can add doctests, but all six doc targets must run with no filtered tests.
DOCS = {"reachin_body": 0, "reachin_core": 0, "reachin_export": 1,
        "reachin_ffi": None, "reachin_geometry": 1, "reachin_textile": 0}


def docs_complete(output):
    found = {}
    current = None
    for line in output.splitlines():
        line = line.strip()
        m = re.fullmatch(r"Doc-tests (\S+)", line)
        if m:
            if current is not None or m.group(1) not in DOCS or m.group(1) in found:
                return False
            current = m.group(1)
        elif current is not None and line.startswith("test result:"):
            summary = re.match(
                r"test result: ok\. (\d+) passed; 0 failed; (\d+) ignored; "
                r"0 measured; 0 filtered out;", line)
            if not summary:
                return False
            passed, ignored = map(int, summary.groups())
            if DOCS[current] is not None and (passed != DOCS[current] or ignored):
                return False
            found[current] = passed
            current = None
    return current is None and set(found) == set(DOCS)


def run(command, *, capture=False):
    start = time.monotonic()
    # Cargo/rustc/test binaries never receive the receipt token or write-only
    # Actions step-output environment; the parent writes the coverage receipt.
    env = {k: v for k, v in os.environ.items() if k not in {
        "REACHIN_CORE_RECEIPT_TOKEN", "GITHUB_OUTPUT", "GITHUB_ENV",
        "GITHUB_PATH", "GITHUB_STATE", "GITHUB_STEP_SUMMARY",
        "REACHIN_WINDOWS_CORE_COVERAGE",
    }}
    result = subprocess.run(command, check=False, text=True, encoding="utf-8",
                            errors="replace", env=env,
                            stdout=subprocess.PIPE if capture else None,
                            stderr=subprocess.STDOUT if capture else None)
    print(f"Windows core command elapsed: {time.monotonic()-start:.2f}s", flush=True)
    return result


def full(reason):
    print(f"Windows core route: full ({reason})", flush=True)
    return run(CORE).returncode


def coverage_value(mode):
    # Bound the earlier step output to the exact candidate and approved
    # anchor; this is an in-job GitHub output, not a transferable artifact.
    merge = oid(os.environ["GITHUB_SHA"])
    if mode == "full":
        return f"full:{merge}"
    anchor = oid(os.environ[ANCHOR_ENV])
    require(mode == "remaining", "invalid-coverage-mode")
    return f"remaining:{merge}:{anchor}"


def emit(mode):
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
        output.write(f"coverage={coverage_value(mode)}\n")


def full_start(reason):
    status = full(reason)
    if status == 0:
        emit("full")
    return status


def preflight():
    require(os.environ.get("REACHIN_WINDOWS_CORE_DEDUPE") == "1"
            and os.environ.get("GITHUB_EVENT_NAME") == "pull_request"
            and os.environ.get("GITHUB_RUN_ATTEMPT") == "1",
            "unsupported-event")
    require(all(os.environ.get(key) == value for key, value in {
        "CARGO_INCREMENTAL": "0", "CARGO_PROFILE_DEV_DEBUG": "0",
        "CARGO_PROFILE_DEV_OPT_LEVEL": "1",
    }.items()), "reviewed-msvc-profile-drift")
    merge = oid(os.environ["GITHUB_SHA"])
    anchor = oid(os.environ[ANCHOR_ENV])
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
    number, base, head, branch = identity(event, merge, anchor)
    version = subprocess.check_output(
        ["rustc", "+stable-x86_64-pc-windows-msvc", "--version"],
        text=True, timeout=20).strip()
    require(version == RUSTC, "reviewed-msvc-toolchain-drift")
    tree = oid(git("rev-parse", f"{merge}^{{tree}}").decode().strip())
    return {"number": number, "base": base, "head": head,
            "branch": branch, "merge": merge, "tree": tree}


def start():
    # No Linux receipt lookup before the substantial Windows work.
    os.environ.pop("REACHIN_CORE_RECEIPT_TOKEN", None)
    if os.environ.get("REACHIN_WINDOWS_CORE_DEDUPE") != "1":
        return full_start("disabled")
    try:
        info = preflight()
    except Exception:
        return full_start("preflight-not-proven")

    # Same seven-package default test build, including all candidates.
    prebuild = run(CORE + ["--no-run"])
    if prebuild.returncode:
        return prebuild.returncode
    try:
        listed = run(LIST, capture=True)
        filtered = run(LIST + SKIP_ARGS, capture=True)
        complement = run(LIST + INCLUDE_ARGS, capture=True)
        require(listed.returncode == filtered.returncode == complement.returncode == 0,
                "windows-list-failed")
        expected = exact_partition(list_names(listed.stdout), list_names(filtered.stdout),
                                   list_names(complement.stdout))
    except Exception:
        return full_start("exact-partition-not-proven")
    print(f"Windows core provisional remaining: exact merge {info['merge']}; "
          f"{len(OMIT)} deferred names, {sum(expected.values())} current Windows names", flush=True)
    result = run(CORE + ["--", *SKIP_ARGS], capture=True)
    print(result.stdout, flush=True)
    if result.returncode:
        return result.returncode
    if actual_names(result.stdout) != expected or not docs_complete(result.stdout):
        return full_start("actual-remaining-or-doc-inventory-mismatch")
    emit("remaining")
    return 0


def complement():
    # Receipt unavailable *after* ABI/path checks. Prove exact inclusion
    # again before executing only the 50 deferred tests with the same seven
    # package feature selection. No doctest or already-run test repetition.
    try:
        listing = run(LIST + INCLUDE_ARGS, capture=True)
        require(listing.returncode == 0 and list_names(listing.stdout) == OMITTED,
                "late-complement-list-mismatch")
    except Exception:
        return full("late-complement-not-proven")
    result = run(CORE + ["--lib", "--tests", "--", *INCLUDE_ARGS], capture=True)
    print(result.stdout, flush=True)
    if result.returncode:
        return result.returncode
    if actual_names(result.stdout) != OMITTED or actual_names(result.stdout, passed_only=True) != OMITTED:
        return full("late-complement-execution-mismatch")
    print("Windows core route: complete Windows partition; no Linux reuse", flush=True)
    return 0


def finish():
    # This step runs only after normal CLI/FFI build, the two DLL Python
    # clients and Unicode/space replay succeeded. No aggregate passes early.
    token = os.environ.pop("REACHIN_CORE_RECEIPT_TOKEN", "")
    value = os.environ.get("REACHIN_WINDOWS_CORE_COVERAGE", "")
    try:
        if value == coverage_value("full"):
            return 0
        require(value == coverage_value("remaining"), "missing-start-output")
        info = preflight()
    except Exception:
        return full("late-start-or-source-binding-not-proven")
    try:
        require(bool(token), "missing-linux-token")
        rid = linux_receipt(GitHub(token), **info, now=dt.datetime.now(dt.timezone.utc))
    except Exception:
        # Linux is optional for dedup, never optional for its own required
        # gate. No polling. A real Windows test failure stays a failure.
        return complement()
    print(f"Windows core route: late exact Linux run {rid}; "
          f"{len(OMIT)} named tests covered by same-tree Linux execution", flush=True)
    return 0


if __name__ == "__main__":
    if sys.argv[1:] == ["start"]:
        raise SystemExit(start())
    if sys.argv[1:] == ["finish"]:
        raise SystemExit(finish())
    raise SystemExit("Expected explicit start or finish phase")
