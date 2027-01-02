#!/usr/bin/env python3
"""Report potentially duplicate main CI work. Never supplies job-gating outputs."""

from __future__ import annotations

import concurrent.futures
from contextlib import contextmanager
import datetime as dt
import http.client
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

from ci_change_classifier import classify_paths

REPOSITORY = "Yscgreedy/ReachinStockings"
REPO_ID = 1509435992
OWNER_ID = 85041364
RULESET_ID = 30935737
ACTIONS_APP = 15368
CHECKOUT = "Run actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683"
SHA = re.compile(r"[0-9a-f]{40}")
STAMP = re.compile(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z ")
GATES = {"asset-tests", "windows-studio-and-exports", "addon"}
POLICY = Path(__file__).with_name("ci_main_shadow_policy.json")
WORKFLOW = ".github/workflows/main-ci-shadow.yml"
FRESHNESS = dt.timedelta(days=3)
MAIN_REF = "refs/heads/main"
API_VERSION = "2026-03-10"
PR_DETAIL_VERSION = "2022-11-28"
# Fixed, already-merged natural PR. Never checkout or execute that sample.
REPLAY_BEFORE = "861d6962f5239d23cfa3ce21d21ada27d35331eb"
REPLAY_AFTER = "b0392390772a9182d22aa3cbaf86dd90232a8efa"
REPLAY_LABEL = "historical-pr-411"
LIVE_PROFILE = "2027-01-02-ed1ba30e"

# Only these job classes are considered. The rule/CI scaffolding, smoke,
# device, specialized audits and Blender artifact chain are never candidates.
# Jobs in the third column may still be needed for trusted cache publication.
CANDIDATES = {
    "python-qa": ("portable QA", False),
    "rust-core-and-export": ("CPU Rust and export", True),
    "rust-release-receipts": ("CPU Release controls", True),
    "gpu-cpu-controls": ("GPU CPU controls", True),
    "windows-core-and-existing-gates": ("Windows core", True),
    "windows-studio-rust": ("Studio Rust", True),
    "studio-ui-typecheck": ("Studio typecheck", True),
    "studio-ui-checks": ("Studio QuickJS", True),
    "windows-static-wear-replay": ("400 mm replay", True),
}

OPTIONAL_PR_STEPS = {
    "studio-ui-checks": {
        "Save NSH Rust build cache from successful main checks",
        "Run Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
    },
    "studio-ui-typecheck": {
        "Save NSH Rust build cache from successful main checks",
        "Save pinned NSH CLI from successful main type checks",
        "Save NSH Go TypeScript compiler from successful main type checks",
        "Run Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
    },
    "native-knee-drive": {
        "Install pinned official Blender 5.3 for preselected external fork PR",
    },
}

# For these lanes, require direct successful named work in addition to the
# unchanged/pinned workflow and aggregate result. Keep the full job in shadow.
WORK_WITNESSES = {
    "python-qa": {"Run portable optical and geometry QA controls"},
    "rust-core-and-export": {
        "Run hosiery sample CPU static receipts (#233)",
        "Verify C ABI header, C++17 client, and Python ctypes client",
    },
    "rust-release-receipts": {
        "Certify retained material points in Release",
        "Verify retained zone samples and fallback controls in Release",
    },
    "gpu-cpu-controls": {
        "Run reachin-gpu CPU unit tests",
        "Verify stocking WGSL source binding and uniform layout contract",
    },
    "windows-core-and-existing-gates": {"Run 7-crate Windows core test suite"},
    "windows-studio-rust": {"Run standalone Studio Rust tests and verify the bridge receipts"},
    "studio-ui-typecheck": {"Type-check TSX and verify generated native declarations"},
    "studio-ui-checks": {"Run native QuickJS TSX headless tests"},
    "windows-static-wear-replay": {
        "Replay both actual 400 mm CLI packages in the Studio controller",
    },
}

# The live profile adds new semantic receipts as well as new policy blobs.
# Keep the historical fixed sample on its original step contract.
LIVE_WITNESSES = {
    "windows-core-and-existing-gates": {
        "Verify Windows core execution route finished",
        "Execute additive multi-item Python client against the Windows DLL",
        "Export and replay from a Windows path with Unicode and spaces",
    },
    "windows-studio-rust": {"Build standalone Studio native library", "Verify Launch-Studio.cmd CLI help"},
    "studio-ui-typecheck": {
        "Restore independent NSH Windows package runner cache",
        "Test deterministic package validation and build real Windows Studio package",
    },
    "studio-ui-checks": {
        "Run actions/download-artifact@d3f86a106a0bac45b974a628896c90dbdf5c8093",
        "Verify exact same-attempt mounted fixture inputs",
        "Verify mounted TSX exports against the original CLI reports",
    },
    "windows-required-device-bundle": {
        "Verify renderer-local resource receipts on a required device",
        "Verify optical diagnostics on a required device",
    },
    "native-knee-drive": {
        "Pull exact private GHCR carrier (data only)",
        "Verify carrier archive, provenance and actual Blender 5.3 on host",
        "Require exactly the preselected verified Blender installation",
    },
    "shard-native-rig": {"Check full-leg capture and replay handoff guards"},
    "shard-optics-legacy": {"Verify native mixed OBJ corners and oriented tessellation"},
}
FULL_LEG_STEPS = (
    "Capture and independently replay full-leg v2 with source-face reporting",
    "Retain full-leg evidence and both process logs",
)
PACKAGE_CACHE_SAVE = "Save independent package runner cache from successful main checks"
RUST_CACHE_SAVE = "Save NSH Rust build cache from successful main checks"
TYPECHECK_MAIN_SAVES = {
    PACKAGE_CACHE_SAVE, RUST_CACHE_SAVE,
    "Save pinned NSH CLI from successful main type checks",
    "Save NSH Go TypeScript compiler from successful main type checks",
}
FORK_CARRIER = "Install pinned official Blender 5.3 for preselected external fork PR"
WEAR_UPLOAD = "Run actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02"
WINDOWS_WORKFLOW = ".github/workflows/windows-checks.yml"
WINDOWS_CORE_LEGACY = "Run 7-crate Windows core test suite"
WINDOWS_CORE_START = "Evaluate opt-in Windows core remaining partition or run full suite"
WINDOWS_CORE_FINISH = "Complete opt-in Windows core partition after Linux receipt or exact complement"
WINDOWS_CORE_ROUTE = "Verify Windows core execution route finished"
WINDOWS_CORE_CLASSIFIER = "Verify Windows core candidate synthetic controls"


def live_optional_steps(name, steps, route):
    """Accept only the exact conditional PR steps introduced by the new profile."""
    def conclusion(step_name):
        matches = [step["conclusion"] for step in steps if step["name"] == step_name]
        require(len(matches) == 1, "missing-or-duplicate-conditional-step")
        return matches[0]

    if name == "windows-core-and-existing-gates":
        # The current Windows PR workflow can choose an experimental partition.
        # Only an actual original full run with both alternate steps skipped is
        # reusable evidence. A successful candidate (including its full fallback)
        # is not the legacy receipt. Never infer coverage from the aggregate alone.
        require(conclusion(WINDOWS_CORE_LEGACY) == "success"
                and conclusion(WINDOWS_CORE_START) == "skipped"
                and conclusion(WINDOWS_CORE_FINISH) == "skipped"
                and conclusion(WINDOWS_CORE_ROUTE) == "success",
                "windows-core-nonlegacy-route-not-reusable")
        return {WINDOWS_CORE_START, WINDOWS_CORE_FINISH}
    if name == "shard-native-rig":
        capture, retention = (conclusion(step_name) for step_name in FULL_LEG_STEPS)
        require(capture == retention and capture in ("success", "skipped"),
                "full-leg-capture-retention-mismatch")
        return set(FULL_LEG_STEPS)
    if name in ("studio-ui-typecheck", "studio-ui-checks"):
        saves = TYPECHECK_MAIN_SAVES if name == "studio-ui-typecheck" else {RUST_CACHE_SAVE}
        require(all(conclusion(step_name) == "skipped" for step_name in sorted(saves)),
                "unexpected-pr-main-cache-publication")
        return saves
    if name == "native-knee-drive":
        require(conclusion(FORK_CARRIER) == "skipped", "unexpected-owner-pr-fork-carrier")
        return {FORK_CARRIER}
    if name == "windows-static-wear-replay":
        expected = "success" if route["studio_ui"] is True else "skipped"
        require(conclusion(WEAR_UPLOAD) == expected, "wear-artifact-route-mismatch")
        return {WEAR_UPLOAD}
    return set()


def activation_constraints(candidates):
    """Expose blockers for any future activation; this never authorizes a skip."""
    names = {row["job"] for row in candidates}
    producer, consumer = "windows-static-wear-replay", "studio-ui-checks"
    blocked = []
    if producer in names and consumer not in names:
        # Main currently runs the consumer even on PR routes that omitted it.
        blocked.append({"job": producer, "reason": "main-consumer-not-proven-in-pr"})
    if consumer in names and producer not in names:
        blocked.append({"job": consumer, "reason": "same-attempt-producer-not-proven-in-pr"})
    return {
        "report_only": True,
        "main_cache_scope_not_proven": sorted(names),
        "same_attempt_artifact_group": [producer, consumer],
        "blocked_split_reuse": blocked,
        "note": "Do not skip a producer while its consumer runs. Verified PR jobs do not prove main-scoped cache readiness or authorize any reuse.",
    }


JOB_SWITCH = {
    "python-qa": "cpu_python_qa",
    "rust-core-and-export": "cpu_rust",
    "rust-release-receipts": "cpu_rust",
    "gpu-cpu-controls": "cpu_gpu_cpu_tests",
    "windows-core-and-existing-gates": "win_core",
    "windows-studio-rust": "win_studio_rust",
    "studio-ui-typecheck": "studio_ui",
    "studio-ui-checks": "studio_ui",
    "windows-static-wear-replay": "win_wear",
    "windows-required-device-bundle": "win_device",
    "build-blender-artifacts": "blender_native",
    "rust-release-controls": "blender_native",
    "shard-native-rig": "blender_native",
    "shard-optics-legacy": "blender_native",
    "shard-single-leg-seams": "blender_native",
    "shard-certified-stack-craft": "blender_native",
}


class KeepFull(RuntimeError):
    """Only constant, redacted reason codes are exposed."""


class PolicyMismatch(KeepFull):
    def __init__(self, diagnostic):
        super().__init__("unreviewed-workflow-or-classifier-revision")
        self.diagnostic = diagnostic


class EvidenceUnavailable(Exception):
    def __init__(self, stage, cause, http_status=None):
        self.diagnostic = {"stage": stage, "cause": cause}
        if type(http_status) is int and 100 <= http_status <= 599:
            self.diagnostic["http_status"] = http_status


@contextmanager
def evidence_stage(stage):
    # Never serialize exception messages, request paths, response fields, or raw logs.
    try:
        yield
    except urllib.error.HTTPError as error:
        raise EvidenceUnavailable(stage, "http-error", error.code) from None
    except http.client.HTTPException:
        raise EvidenceUnavailable(stage, "http-protocol-error") from None
    except (urllib.error.URLError, TimeoutError):
        raise EvidenceUnavailable(stage, "network-or-timeout") from None
    except OSError:
        raise EvidenceUnavailable(stage, "io-error") from None
    except (json.JSONDecodeError, UnicodeError):
        raise EvidenceUnavailable(stage, "invalid-encoding-or-json") from None
    except (ValueError, KeyError, TypeError, AttributeError, IndexError, OverflowError):
        raise EvidenceUnavailable(stage, "invalid-shape") from None


def require(condition, reason):
    if not condition:
        raise KeepFull(reason)


def oid(value):
    require(isinstance(value, str) and SHA.fullmatch(value) and int(value, 16), "bad-sha")
    return value


def positive(value):
    require(type(value) is int and value > 0, "bad-api-id")
    return value


def timestamp(value):
    result = dt.datetime.fromisoformat(value.replace("Z", "+00:00"))
    require(result.utcoffset() is not None, "missing-timestamp-offset")
    return result


def payload_list(payload, key):
    rows = payload[key]
    require(isinstance(rows, list) and len(rows) < 100 and payload["total_count"] == len(rows),
            "incomplete-api-page")
    return rows


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class GitHub:
    """Read only. Auth goes exclusively to api.github.com, never log storage."""

    def __init__(self, token):
        self.token = token
        self.opener = urllib.request.build_opener(NoRedirect())

    def _open(self, url, auth, version=API_VERSION, accept="application/vnd.github+json"):
        headers = {"User-Agent": "ReachinStockings-main-ci-shadow"}
        if auth:
            headers.update({
                "Accept": accept,
                "Authorization": f"Bearer {self.token}",
                "X-GitHub-Api-Version": version,
            })
        return self.opener.open(urllib.request.Request(url, headers=headers), timeout=12)

    @staticmethod
    def _read(response, limit):
        data = response.read(limit + 1)
        require(len(data) <= limit, "oversized-api-response")
        return data

    def _api(self, path):
        return self._open(f"https://api.github.com/repos/{REPOSITORY}/{path}", auth=True)

    def pull_request(self, number):
        # The live 2026-03-10 PR shape omits merge_commit_sha. Pin PR detail
        # separately and keep exact merge SHA validation. raw+json is a supported
        # PR detail representation and separates it from generic JSON requests.
        url = f"https://api.github.com/repos/{REPOSITORY}/pulls/{positive(number)}"
        with self._open(url, auth=True, version=PR_DETAIL_VERSION,
                        accept="application/vnd.github.raw+json") as response:
            selected = response.headers.get("X-GitHub-Api-Version-Selected")
            require(selected in (None, PR_DETAIL_VERSION), "pr-detail-api-version-mismatch")
            return json.loads(self._read(response, 8_000_000))

    def read(self, path):
        with self._api(path) as response:
            # Callers bound first-page requests to 100 items. A next link is
            # never silently ignored, including endpoints with no total_count.
            require('rel="next"' not in response.headers.get("Link", ""), "incomplete-api-page")
            return json.loads(self._read(response, 8_000_000))

    def checkout_log(self, job, step):
        path = f"actions/jobs/{positive(job)}/steps/{positive(step)}/logs"
        try:
            with self._api(path) as response:
                return self._read(response, 128_000).decode("utf-8-sig")
        except urllib.error.HTTPError as error:
            with error:
                if error.code != 302:
                    raise
                target = error.headers.get("Location", "")
        uri = urllib.parse.urlsplit(target)
        host = uri.hostname or ""
        # GitHub Actions log storage. Unknown storage is a conservative miss.
        require(uri.scheme == "https" and not uri.username and not uri.password
                and uri.port in (None, 443)
                and (host.endswith(".blob.core.windows.net")
                     or host.endswith(".actions.githubusercontent.com")
                     or host.endswith(".githubusercontent.com")),
                "unrecognized-log-storage")
        with self._open(target, auth=False) as response:
            return self._read(response, 128_000).decode("utf-8-sig")


def checkout_head(log, pr_number):
    """Extract only the service-selected pinned action's checkout step."""
    lines = [STAMP.sub("", line).strip() for line in log.splitlines()]
    ref = f"refs/remotes/pull/{pr_number}/merge"
    matches = [
        lines[i + 1] for i, line in enumerate(lines[:-1])
        if line.startswith("[command]") and re.search(r'git(?:\.exe)?"? log -1 --format=%H$', line)
    ]
    require(len(matches) == 1, "ambiguous-checkout-sha")
    head = oid(matches[0])
    require(any(line.startswith("[command]") and
                f"+{head}:{ref}" in line for line in lines)
            and any(line.startswith("[command]") and " checkout " in line
                    and line.endswith(ref) for line in lines),
            "checkout-not-exact-pr-merge-ref")
    return head


def validate_commit(commit, sha, parents):
    require(commit["sha"] == sha and [p["sha"] for p in commit["parents"]] == parents
            and commit["verification"]["verified"] is True
            and commit["verification"]["reason"] == "valid", "invalid-commit-provenance")
    return oid(commit["tree"]["sha"])


def validate_ruleset(ruleset, merged_at):
    require(ruleset["id"] == RULESET_ID and ruleset["source"] == REPOSITORY
            and ruleset["enforcement"] == "active"
            and ruleset["conditions"]["ref_name"] == {"include": ["~DEFAULT_BRANCH"], "exclude": []}
            and timestamp(ruleset["updated_at"]) <= merged_at
            and ruleset.get("bypass_actors", []) == [], "ruleset-not-current-or-strict")
    rules = {rule["type"]: rule.get("parameters", {}) for rule in ruleset["rules"]}
    require({"deletion", "non_fast_forward", "required_linear_history"} <= rules.keys()
            and rules["pull_request"]["allowed_merge_methods"] == ["squash"], "ruleset-not-squash")
    checks = rules["required_status_checks"]
    require(checks["strict_required_status_checks_policy"] is True
            and len(checks["required_status_checks"]) == len(GATES)
            and {(c["context"], c["integration_id"]) for c in checks["required_status_checks"]}
            == {(g, ACTIONS_APP) for g in GATES}, "ruleset-check-set-changed")
    # GitHub hides bypass_actors for read-only callers. This observer does not
    # turn that omission into evidence of no bypass or grant enforcement.
    return "visible-empty" if "bypass_actors" in ruleset else "not-visible-read-only"


def matches_pattern(path, pattern):
    require(not any(c in pattern for c in "![]?+"), "unsupported-workflow-path-pattern")
    regex = "".join(".*" if part == "**" else "[^/]*" if part == "*" else re.escape(part)
                    for part in re.split(r"(\*\*|\*)", pattern))
    return re.fullmatch(regex, path) is not None


def workflow_paths_match(paths, patterns):
    # GitHub path lists use ordered positive/negative entries. A later positive
    # can re-include a path. Validate every pattern before any path short circuit.
    rules = []
    for pattern in patterns:
        exclude = pattern.startswith("!")
        value = pattern[1:] if exclude else pattern
        require(bool(value), "unsupported-workflow-path-pattern")
        matches_pattern("", value)
        rules.append((exclude, value))
    require(any(not exclude for exclude, _ in rules), "missing-workflow-path-inclusion")
    for path in paths:
        included = False
        for exclude, value in rules:
            if matches_pattern(path, value):
                included = not exclude
        if included:
            return True
    return False


def compare_paths(comp, before, after, pr):
    require(comp["status"] == "ahead" and comp["ahead_by"] == comp["total_commits"] == 1
            and comp["base_commit"]["sha"] == comp["merge_base_commit"]["sha"] == before
            and [item["sha"] for item in comp["commits"]] == [after],
            "not-a-single-squash-diff")
    files = comp["files"]
    require(0 < len(files) == pr["changed_files"] < 300, "incomplete-change-list")
    paths = [f["filename"] for f in files]
    require(len(set(paths)) == len(paths) and all(f["status"] in ("added", "modified") for f in files),
            "ambiguous-or-destructive-diff")
    # Even recognized paths can invalidate toolchain/cache/host assumptions.
    require(not any(p.startswith((".github/", "ci/")) or p.rsplit("/", 1)[-1] in {
        "Cargo.toml", "Cargo.lock", "rust-toolchain", "rust-toolchain.toml",
        "nsh.json", "tsconfig.json", "package.json", "package-lock.json",
    } for p in paths), "workflow-toolchain-or-cache-change")
    return paths


def fingerprint(entry):
    if entry is None:
        return None
    mode, sha = entry
    # Never echo arbitrary API strings to logs or the Markdown summary.
    return {
        "mode": mode if mode in ("040000", "100644", "100755", "120000", "160000") else None,
        "sha": sha if isinstance(sha, str) and SHA.fullmatch(sha) else None,
    }


def verify_policy_entries(source_tree, policy):
    require(source_tree["truncated"] is False, "truncated-tree")
    entries = {e["path"]: (e["mode"], e["sha"]) for e in source_tree["tree"]}
    if len(entries) != len(source_tree["tree"]):
        raise ValueError("duplicate tree path")
    actual = {
        path: entry for path, entry in entries.items()
        if path.startswith(".github/workflows/") and path != WORKFLOW
    }
    expected = {path: ("100644", spec["blob"]) for path, spec in policy["workflows"].items()}
    # Keep the original trust predicates separate, including short-circuit order.
    if actual == expected and all(entries.get(path) == tuple(value)
                                  for path, value in policy["inputs"].items()):
        return

    # A malformed later input must never supersede an established rejection.
    try:
        diagnostic = policy_diagnostic(actual, expected, entries, policy["inputs"])
    except (AttributeError, KeyError, TypeError, ValueError):
        raise KeepFull("unreviewed-workflow-or-classifier-revision") from None
    raise PolicyMismatch(diagnostic)


def policy_diagnostic(actual, expected, entries, inputs):
    """Compare each scope independently, only after the trust check failed."""
    differences = [
        (path, expected.get(path), actual.get(path))
        for path in actual.keys() | expected.keys() if actual.get(path) != expected.get(path)
    ]
    for path, value in inputs.items():
        pinned = tuple(value)
        if entries.get(path) != pinned:
            differences.append((path, pinned, entries.get(path)))

    differences.sort(key=lambda row: row[0])
    changes = []
    for path, before, after in differences[:32]:
        changes.append({
            "path": path if re.fullmatch(r"[A-Za-z0-9_./-]{1,256}", path) else "[redacted]",
            "change": "added" if before is None else "removed" if after is None else "changed",
            "expected": fingerprint(before),
            "actual": fingerprint(after),
        })
    return {"stage": "policy-tree", "total": len(differences),
            "truncated": len(differences) > len(changes), "changes": changes}


def validate_job(job, run, checks, enabled, merged_at, policy, route):
    job_id, name = positive(job["id"]), job["name"]
    require(job["run_id"] == run["id"] and job["run_attempt"] == 1
            and job["head_sha"] == run["head_sha"] and job["status"] == "completed",
            "job-run-identity-mismatch")
    check = checks[job_id]
    require(check["id"] == job_id and check["name"] == name
            and check["head_sha"] == run["head_sha"] and check["app"]["id"] == ACTIONS_APP
            and check["check_suite"]["id"] == run["check_suite_id"]
            and check["status"] == "completed" and check["conclusion"] == job["conclusion"]
            and check["details_url"] == f"https://github.com/{REPOSITORY}/actions/runs/{run['id']}/job/{job_id}",
            "job-check-provenance-mismatch")
    if not enabled:
        require(job["conclusion"] == "skipped" and not job["steps"], "unexpected-disabled-job")
        return None
    require(job["conclusion"] == "success" and job["runner_group_name"] == "GitHub Actions"
            and set(job["labels"]) in ({"ubuntu-latest"}, {"ubuntu-24.04"}, {"windows-latest"}),
            "required-job-not-successful-hosted")
    started, ended = timestamp(job["started_at"]), timestamp(job["completed_at"])
    require(timestamp(run["created_at"]) <= started < ended <= merged_at
            and timestamp(check["completed_at"]) <= merged_at, "job-not-tested-before-merge")
    steps = job["steps"]
    optional = set(OPTIONAL_PR_STEPS.get(name, set()))
    witnesses = set(WORK_WITNESSES.get(name, set()))
    if policy.get("profile") == LIVE_PROFILE:
        optional.update(live_optional_steps(name, steps, route))
        witnesses.update(LIVE_WITNESSES.get(name, set()))
        if run.get("path") == WINDOWS_WORKFLOW and name == "classify":
            witnesses.add(WINDOWS_CORE_CLASSIFIER)
    require(bool(steps) and len({s["number"] for s in steps}) == len(steps)
            and all(s["status"] == "completed" and
                    (s["conclusion"] == "success" or
                     s["conclusion"] == "skipped" and s["name"] in optional)
                    for s in steps), "unexpected-skipped-or-incomplete-step")
    passed = {s["name"] for s in steps if s["conclusion"] == "success"}
    require(witnesses <= passed, "missing-job-work-witness")
    checkout = [s for s in steps if s["name"] == CHECKOUT and s["conclusion"] == "success"]
    if name in GATES:
        require(not checkout, "unexpected-aggregate-checkout")
        return None
    # Only the first post-setup checkout can bind this lane. No later job
    # output, PR-authored JSON, or transferred executable is considered.
    require(len(checkout) == 1 and checkout[0]["number"] == 2
            and steps[0]["name"] == "Set up job", "missing-pinned-first-checkout")
    return job_id, 2, int((ended - started).total_seconds())


def observe(api, event_name, event, expected_head, policy):
    with evidence_stage("push-event"):
        require(event_name == "push" and event["ref"] == MAIN_REF
                and event["repository"]["id"] == REPO_ID
                and event["repository"]["full_name"] == REPOSITORY
                and event["repository"]["default_branch"] == "main"
                and event["forced"] is False and event["deleted"] is False and event["created"] is False,
                "not-a-normal-main-push")
        before, after = oid(event["before"]), oid(event["after"])
        require(after == expected_head and before != after, "push-head-mismatch")
    with evidence_stage("squash-commit"):
        squash = api.read(f"git/commits/{after}")
        tree = validate_commit(squash, after, [before])
    with evidence_stage("pr-association"):
        related = api.read(f"commits/{after}/pulls?per_page=100")
        require(isinstance(related, list) and len(related) == 1, "ambiguous-associated-pr")
        number = positive(related[0]["number"])
    with evidence_stage("pr-detail"):
        pr = api.pull_request(number)
        require(pr["number"] == number and pr["merged"] is True and pr["state"] == "closed"
                and pr["merge_commit_sha"] == after and pr["base"]["ref"] == "main"
                and pr["base"]["sha"] == before and pr["base"]["repo"]["id"] == REPO_ID
                and pr["head"]["repo"]["id"] == REPO_ID and pr["user"]["id"] == OWNER_ID,
                "pr-not-exact-owner-squash")
        merged_at, created_at = timestamp(pr["merged_at"]), timestamp(pr["created_at"])
        head = oid(pr["head"]["sha"])
    with evidence_stage("commit-diff"):
        paths = compare_paths(api.read(f"compare/{before}...{after}?per_page=100"), before, after, pr)
    with evidence_stage("classifier"):
        route = classify_paths(paths)
        require(route["full_run"] is False, "classifier-conservative-full-run")
    with evidence_stage("ruleset"):
        bypass_visibility = validate_ruleset(api.read(f"rulesets/{RULESET_ID}"), merged_at)
    with evidence_stage("policy-tree"):
        verify_policy_entries(api.read(f"git/trees/{tree}?recursive=1"), policy)

        require(policy.get("profile") in (None, LIVE_PROFILE), "unknown-policy-profile")
        expected = {
            path: spec for path, spec in policy["workflows"].items()
            if "pr_paths" in spec and (not spec["pr_paths"] or workflow_paths_match(paths, spec["pr_paths"]))
        }
    with evidence_stage("workflow-runs"):
        runs = payload_list(api.read(f"actions/runs?head_sha={head}&event=pull_request&per_page=100"),
                            "workflow_runs")
        by_path = {run["path"]: run for run in runs}
        require(len(by_path) == len(runs) and by_path.keys() == expected.keys(),
                "missing-ambiguous-or-unexpected-pr-workflow")
    with evidence_stage("check-runs"):
        check_rows = payload_list(api.read(f"commits/{head}/check-runs?filter=all&per_page=100"), "check_runs")
        checks = {row["id"]: row for row in check_rows}
        require(len(checks) == len(check_rows), "ambiguous-check-runs")

    with evidence_stage("workflow-jobs"):
        proofs, candidates, verified_runs, not_executed = [], [], [], []
        for path, spec in sorted(expected.items()):
            run = by_path[path]
            run_id = positive(run["id"])
            require(run["workflow_id"] == spec["id"] and run["event"] == "pull_request"
                    and run["status"] == "completed" and run["conclusion"] == "success"
                    and run["head_sha"] == head and run["head_branch"] == pr["head"]["ref"]
                    and run["repository"]["id"] == run["head_repository"]["id"] == REPO_ID
                    and run["run_attempt"] == 1 and not run.get("referenced_workflows")
                    and max(created_at, merged_at - FRESHNESS) <= timestamp(run["created_at"])
                    <= timestamp(run["updated_at"]) <= merged_at, "untrusted-stale-or-retried-pr-run")
            require(all(link["number"] == number and link["head"]["sha"] == head
                        and link["base"]["sha"] == before for link in run.get("pull_requests", [])),
                    "run-pull-request-mismatch")
            jobs = payload_list(api.read(f"actions/runs/{run_id}/attempts/1/jobs?per_page=100"), "jobs")
            require({j["name"] for j in jobs} == set(spec["jobs"]) and len(jobs) == len(spec["jobs"]),
                    "required-job-set-changed")
            for job in jobs:
                name = job["name"]
                enabled = route[JOB_SWITCH[name]] if name in JOB_SWITCH else True
                evidence = validate_job(job, run, checks, enabled, merged_at, policy, route)
                if evidence:
                    jid, step, seconds = evidence
                    proofs.append((jid, step))
                    if name in CANDIDATES:
                        lane, preserve_cache = CANDIDATES[name]
                        if policy.get("profile") == LIVE_PROFILE:
                            # Even the Python lane uses a scoped Actions cache.
                            # A PR cache hit does NOT establish main-scope readiness.
                            preserve_cache = True
                        candidates.append({"job": name, "lane": lane, "pr_job_seconds": seconds,
                                           "preserve_trusted_cache_build_if_needed": preserve_cache})
                elif not enabled:
                    not_executed.append(f"{path.rsplit('/', 1)[-1]}:{name}")
            verified_runs.append({"workflow": path, "run_id": run_id})
    with evidence_stage("checkout-step-logs"):
        require(bool(proofs), "no-checkout-proof")
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            merge_heads = set(pool.map(lambda x: checkout_head(api.checkout_log(*x), number), proofs))
        require(len(merge_heads) == 1, "jobs-tested-different-merge-commits")
        tested = merge_heads.pop()
    with evidence_stage("tested-merge-commit"):
        require(validate_commit(api.read(f"git/commits/{tested}"), tested, [before, head]) == tree,
                "tested-tree-does-not-match-squash")
    report = {
        "mode": "shadow-only", "assessment": "exact-pr-test-receipts",
        "pr": number, "base": before, "main": after, "test_merge": tested, "tree": tree,
        "bypass_list": bypass_visibility, "workflows": verified_runs, "not_executed": sorted(not_executed),
        "candidates": sorted(candidates, key=lambda x: x["job"]),
        "candidate_pr_runner_seconds_proxy": sum(row["pr_job_seconds"] for row in candidates),
        "note": "PR job time is a rough duplicate-work proxy, not actual main wall-clock or savings. "
                "Keep smoke, protected checks, trusted caches, releases and scheduled full CI.",
    }
    if policy.get("profile") == LIVE_PROFILE:
        report["policy_profile"] = LIVE_PROFILE
        report["activation_constraints"] = activation_constraints(candidates)
    return report


def assess(api, event_name, event, expected_head, policy):
    try:
        report = observe(api, event_name, event, expected_head, policy)
    except PolicyMismatch as error:
        report = {"mode": "shadow-only", "assessment": "keep-full",
                  "reason": str(error), "diagnostic": error.diagnostic}
    except KeepFull as error:
        report = {"mode": "shadow-only", "assessment": "keep-full", "reason": str(error)}
    except EvidenceUnavailable as error:
        report = {"mode": "shadow-only", "assessment": "keep-full",
                  "reason": "evidence-unavailable-or-invalid", "diagnostic": error.diagnostic}
    return report


def assess_event(api, event_name, event, ref, expected_head, policy):
    if event_name != "workflow_dispatch":
        return assess(api, event_name, event, expected_head, policy)
    try:
        with evidence_stage("historical-replay-event"):
            repo = event["repository"]
            require(ref == MAIN_REF and repo["id"] == REPO_ID
                    and repo["full_name"] == REPOSITORY and repo["default_branch"] == "main"
                    and not event.get("inputs"), "not-a-main-only-historical-replay")
            oid(expected_head)
        sample = {"ref": MAIN_REF, "repository": repo, "forced": False,
                  "deleted": False, "created": False, "before": REPLAY_BEFORE, "after": REPLAY_AFTER}
        report = assess(api, "push", sample, REPLAY_AFTER, policy)
    except KeepFull as error:
        report = {"mode": "shadow-only", "assessment": "keep-full", "reason": str(error)}
    except EvidenceUnavailable as error:
        report = {"mode": "shadow-only", "assessment": "keep-full",
                  "reason": "evidence-unavailable-or-invalid", "diagnostic": error.diagnostic}
    # Historical success is separate from live merge eligibility and savings.
    report["sample"] = REPLAY_LABEL
    return report


def policy_for_event(policy, event_name):
    if event_name == "workflow_dispatch":
        # The fixed historical sample must retain its original reviewed policy.
        # Never rebaseline history using the live profile or trust a blob merely
        # because it was supplied by the replayed PR.
        return policy["historical_pr_411"]
    return policy


def main():
    try:
        event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
        event_name = os.environ["GITHUB_EVENT_NAME"]
        policy = policy_for_event(json.loads(POLICY.read_text(encoding="utf-8")), event_name)
        api = GitHub(os.environ["GH_TOKEN"])
        report = assess_event(api, event_name, event,
                              os.environ["GITHUB_REF"], os.environ["GITHUB_SHA"], policy)
    except (OSError, ValueError, KeyError):
        report = {"mode": "shadow-only", "assessment": "keep-full", "reason": "observer-input-unavailable"}
    result = json.dumps(report, indent=2, sort_keys=True)
    print(result)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(summary).open("a", encoding="utf-8") as output:
            fence = chr(96) * 3
            output.write(f"### Main CI shadow (report only)\n\n{fence}json\n{result}\n{fence}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
