#!/usr/bin/env python3
"""Report potentially duplicate main CI work. Never supplies job-gating outputs."""

from __future__ import annotations

import concurrent.futures
import datetime as dt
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

    def _open(self, url, auth):
        headers = {
            "Accept": "application/vnd.github+json",
            "User-Agent": "ReachinStockings-main-ci-shadow",
            "X-GitHub-Api-Version": "2026-03-10",
        }
        if auth:
            headers["Authorization"] = f"Bearer {self.token}"
        return self.opener.open(urllib.request.Request(url, headers=headers), timeout=12)

    @staticmethod
    def _read(response, limit):
        data = response.read(limit + 1)
        require(len(data) <= limit, "oversized-api-response")
        return data

    def _api(self, path):
        return self._open(f"https://api.github.com/repos/{REPOSITORY}/{path}", auth=True)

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
                require(error.code == 302, "checkout-step-log-unavailable")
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


def verify_policy_entries(source_tree, policy):
    require(source_tree["truncated"] is False, "truncated-tree")
    entries = {e["path"]: (e["mode"], e["sha"]) for e in source_tree["tree"]}
    actual = {
        path: blob for path, blob in entries.items()
        if path.startswith(".github/workflows/") and path != WORKFLOW
    }
    require(actual == {path: ("100644", spec["blob"]) for path, spec in policy["workflows"].items()}
            and all(entries.get(path) == tuple(value) for path, value in policy["inputs"].items()),
            "unreviewed-workflow-or-classifier-revision")


def validate_job(job, run, checks, enabled, merged_at):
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
    require(bool(steps) and len({s["number"] for s in steps}) == len(steps)
            and all(s["status"] == "completed" and
                    (s["conclusion"] == "success" or
                     s["conclusion"] == "skipped" and s["name"] in OPTIONAL_PR_STEPS.get(name, set()))
                    for s in steps), "unexpected-skipped-or-incomplete-step")
    passed = {s["name"] for s in steps if s["conclusion"] == "success"}
    require(WORK_WITNESSES.get(name, set()) <= passed, "missing-job-work-witness")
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
    require(event_name == "push" and event["ref"] == "refs/heads/main"
            and event["repository"]["id"] == REPO_ID
            and event["repository"]["full_name"] == REPOSITORY
            and event["repository"]["default_branch"] == "main"
            and event["forced"] is False and event["deleted"] is False and event["created"] is False,
            "not-a-normal-main-push")
    before, after = oid(event["before"]), oid(event["after"])
    require(after == expected_head and before != after, "push-head-mismatch")
    squash = api.read(f"git/commits/{after}")
    tree = validate_commit(squash, after, [before])
    related = api.read(f"commits/{after}/pulls?per_page=100")
    require(isinstance(related, list) and len(related) == 1, "ambiguous-associated-pr")
    number = positive(related[0]["number"])
    pr = api.read(f"pulls/{number}")
    require(pr["number"] == number and pr["merged"] is True and pr["state"] == "closed"
            and pr["merge_commit_sha"] == after and pr["base"]["ref"] == "main"
            and pr["base"]["sha"] == before and pr["base"]["repo"]["id"] == REPO_ID
            and pr["head"]["repo"]["id"] == REPO_ID and pr["user"]["id"] == OWNER_ID,
            "pr-not-exact-owner-squash")
    merged_at, created_at = timestamp(pr["merged_at"]), timestamp(pr["created_at"])
    head = oid(pr["head"]["sha"])
    paths = compare_paths(api.read(f"compare/{before}...{after}?per_page=100"), before, after, pr)
    route = classify_paths(paths)
    require(route["full_run"] is False, "classifier-conservative-full-run")
    bypass_visibility = validate_ruleset(api.read(f"rulesets/{RULESET_ID}"), merged_at)
    verify_policy_entries(api.read(f"git/trees/{tree}?recursive=1"), policy)

    expected = {
        path: spec for path, spec in policy["workflows"].items()
        if "pr_paths" in spec and (not spec["pr_paths"] or any(
            matches_pattern(p, rule) for p in paths for rule in spec["pr_paths"]
        ))
    }
    runs = payload_list(api.read(f"actions/runs?head_sha={head}&event=pull_request&per_page=100"),
                        "workflow_runs")
    by_path = {run["path"]: run for run in runs}
    require(len(by_path) == len(runs) and by_path.keys() == expected.keys(),
            "missing-ambiguous-or-unexpected-pr-workflow")
    check_rows = payload_list(api.read(f"commits/{head}/check-runs?filter=all&per_page=100"), "check_runs")
    checks = {row["id"]: row for row in check_rows}
    require(len(checks) == len(check_rows), "ambiguous-check-runs")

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
            evidence = validate_job(job, run, checks, enabled, merged_at)
            if evidence:
                jid, step, seconds = evidence
                proofs.append((jid, step))
                if name in CANDIDATES:
                    lane, preserve_cache = CANDIDATES[name]
                    candidates.append({"job": name, "lane": lane, "pr_job_seconds": seconds,
                                       "preserve_trusted_cache_build_if_needed": preserve_cache})
            elif not enabled:
                not_executed.append(f"{path.rsplit('/', 1)[-1]}:{name}")
        verified_runs.append({"workflow": path, "run_id": run_id})
    require(bool(proofs), "no-checkout-proof")
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        merge_heads = set(pool.map(lambda x: checkout_head(api.checkout_log(*x), number), proofs))
    require(len(merge_heads) == 1, "jobs-tested-different-merge-commits")
    tested = merge_heads.pop()
    require(validate_commit(api.read(f"git/commits/{tested}"), tested, [before, head]) == tree,
            "tested-tree-does-not-match-squash")
    return {
        "mode": "shadow-only", "assessment": "exact-pr-test-receipts",
        "pr": number, "base": before, "main": after, "test_merge": tested, "tree": tree,
        "bypass_list": bypass_visibility, "workflows": verified_runs, "not_executed": sorted(not_executed),
        "candidates": sorted(candidates, key=lambda x: x["job"]),
        "candidate_pr_runner_seconds_proxy": sum(row["pr_job_seconds"] for row in candidates),
        "note": "PR job time is a rough duplicate-work proxy, not actual main wall-clock or savings. "
                "Keep smoke, protected checks, trusted caches, releases and scheduled full CI.",
    }


def assess(api, event_name, event, expected_head, policy):
    try:
        report = observe(api, event_name, event, expected_head, policy)
    except KeepFull as error:
        report = {"mode": "shadow-only", "assessment": "keep-full", "reason": str(error)}
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        # Do not log response bodies, redirect URLs, tokens or untrusted fields.
        report = {"mode": "shadow-only", "assessment": "keep-full", "reason": "evidence-unavailable-or-invalid"}
    return report


def main():
    try:
        event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
        policy = json.loads(POLICY.read_text(encoding="utf-8"))
        api = GitHub(os.environ["GH_TOKEN"])
        report = assess(api, os.environ["GITHUB_EVENT_NAME"], event, os.environ["GITHUB_SHA"], policy)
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
