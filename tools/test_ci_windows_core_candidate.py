"""Synthetic tests for the default-off Windows core candidate."""
import collections
import copy
import datetime as dt
import os
import unittest
from unittest.mock import patch

import ci_main_shadow as shadow
import ci_windows_core_candidate as candidate

BASE, HEAD, MERGE, TREE = (c * 40 for c in "abcd")
NOW = dt.datetime(2027, 1, 2, 3, tzinfo=dt.timezone.utc)
REPO = {"id": candidate.REPO_ID}
RUN, PR, SUITE = 123, 45, 456
CREATED, STARTED, ENDED = (f"2027-01-02T02:00:0{i}Z" for i in range(3))


def pack(key, rows):
    return {"total_count": len(rows), key: rows}


def step(number, name):
    return {"number": number, "name": name, "status": "completed", "conclusion": "success"}


def fixture():
    runs = f"actions/runs?head_sha={HEAD}&event=pull_request&per_page=100"
    jobs = f"actions/runs/{RUN}/attempts/1/jobs?per_page=100"
    checks = f"commits/{HEAD}/check-runs?filter=all&per_page=100"
    run = {
        "id": RUN, "workflow_id": candidate.CPU_WORKFLOW_ID,
        "path": candidate.CPU_WORKFLOW_PATH, "event": "pull_request",
        "head_sha": HEAD, "head_branch": "leaf", "repository": REPO,
        "head_repository": REPO, "status": "completed", "conclusion": "success",
        "run_attempt": 1, "check_suite_id": SUITE, "created_at": CREATED,
        "pull_requests": [{"number": PR, "head": {"sha": HEAD}, "base": {"sha": BASE}}],
    }
    job_rows, check_rows = [], []
    for i, name in enumerate(("rust-core-and-export", "asset-tests"), 1000):
        steps = [step(1, "Set up job")]
        if name == "rust-core-and-export":
            steps += [step(2, shadow.CHECKOUT), step(3, candidate.LINUX_STEP)]
            steps += [step(j, n) for j, n in enumerate(sorted(shadow.WORK_WITNESSES[name]), 4)]
        job_rows.append({
            "id": i, "name": name, "run_id": RUN, "run_attempt": 1, "head_sha": HEAD,
            "status": "completed", "conclusion": "success", "labels": ["ubuntu-latest"],
            "runner_group_name": "GitHub Actions", "started_at": STARTED,
            "completed_at": ENDED, "steps": steps,
        })
        check_rows.append({
            "id": i, "name": name, "head_sha": HEAD, "app": {"id": shadow.ACTIONS_APP},
            "check_suite": {"id": SUITE}, "status": "completed", "conclusion": "success",
            "details_url": f"https://github.com/{candidate.REPOSITORY}/actions/runs/{RUN}/job/{i}",
            "completed_at": ENDED,
        })
    geom = ("Running unittests src/lib.rs (target/debug/build/reachin-geometry/X/out/reachin_geometry-X)\n"
            + "\n".join(f"test {n} ... ok" for n in sorted(candidate.OMIT))
            + f"\ntest result: ok. {len(candidate.OMIT)} passed; 0 failed; 0 ignored;\n")
    logs = {
        (1000, 2): (f"[command]/usr/bin/git fetch origin +{MERGE}:refs/remotes/pull/{PR}/merge\n"
                    f"[command]/usr/bin/git checkout --progress --force refs/remotes/pull/{PR}/merge\n"
                    f"[command]/usr/bin/git log -1 --format=%H\n{MERGE}\n"),
        (1000, 3): geom,
    }
    return {
        runs: pack("workflow_runs", [run]), jobs: pack("jobs", job_rows),
        checks: pack("check_runs", check_rows),
        f"git/commits/{MERGE}": {
            "sha": MERGE, "parents": [{"sha": BASE}, {"sha": HEAD}],
            "tree": {"sha": TREE},
            "verification": {"verified": True, "reason": "valid"},
        },
    }, logs, run, job_rows, check_rows


class Api:
    def __init__(self, data, logs):
        self.data, self.logs = data, logs

    def read(self, path):
        return self.data[path]

    def checkout_log(self, job, step_number):
        return self.logs[(job, step_number)]


class CandidateTest(unittest.TestCase):
    def setUp(self):
        self.data, self.logs, self.run, self.jobs, self.checks = fixture()

    def receipt(self):
        return candidate.linux_receipt(Api(self.data, self.logs), number=PR,
            base=BASE, head=HEAD, branch="leaf", merge=MERGE, tree=TREE, now=NOW)

    def test_same_tree_and_exact_names(self):
        self.assertEqual(self.receipt(), RUN)

    def test_non_success_or_retry_falls_back(self):
        for key, value in (("run_attempt", 2), ("conclusion", "failure"),
                           ("status", "in_progress"), ("head_sha", BASE)):
            with self.subTest(key=key):
                original = self.run[key]
                self.run[key] = value
                with self.assertRaises(shadow.KeepFull):
                    self.receipt()
                self.run[key] = original

    def test_checkout_binding(self):
        self.logs[(1000, 2)] = self.logs[(1000, 2)].replace(MERGE, BASE)
        with self.assertRaisesRegex(shadow.KeepFull, "linux-tested-different-merge"):
            self.receipt()

    def test_signed_tree_binding(self):
        self.data[f"git/commits/{MERGE}"]["tree"]["sha"] = BASE
        with self.assertRaisesRegex(shadow.KeepFull, "signed-tree-mismatch"):
            self.receipt()

    def test_linux_checks_are_authentic_and_enabled(self):
        self.checks[0]["app"]["id"] = 1
        with self.assertRaisesRegex(shadow.KeepFull, "job-check-provenance-mismatch"):
            self.receipt()
        self.checks[0]["app"]["id"] = shadow.ACTIONS_APP
        self.jobs[0]["steps"][2]["conclusion"] = "skipped"
        with self.assertRaises(shadow.KeepFull):
            self.receipt()

    def test_aggregate_required(self):
        self.jobs.pop()
        with self.assertRaises(shadow.KeepFull):
            self.receipt()

    def test_missing_or_ignored_name_is_not_execution(self):
        name = sorted(candidate.OMIT)[0]
        self.logs[(1000, 3)] = self.logs[(1000, 3)].replace(f"test {name} ... ok", f"test {name} ... ignored")
        with self.assertRaises(shadow.KeepFull):
            self.receipt()

    def test_duplicate_name_is_not_execution(self):
        name = sorted(candidate.OMIT)[0]
        self.logs[(1000, 3)] = self.logs[(1000, 3)].replace(
            f"test {name} ... ok", f"test {name} ... ok\ntest {name} ... ok")
        with self.assertRaises(shadow.KeepFull):
            self.receipt()

    def test_path_scope(self):
        self.assertTrue(candidate.eligible([("M", "crates/reachin-cli/src/commands.rs"),
                                            ("A", "crates/reachin-ffi/src/sub/a.rs")]))
        for path in ("crates/reachin-cli/tests/fixtures/explicit-legacy-decoration.rsk.json",
                     "crates/reachin-cli/Cargo.toml", "crates/reachin-body/src/lib.rs",
                     ".github/workflows/windows-checks.yml",
                     "crates/reachin-ffi/src/../outside.rs", "Cargo.lock"):
            with self.subTest(path=path):
                self.assertFalse(candidate.eligible([("M", path)]))
        self.assertFalse(candidate.eligible([("D", "crates/reachin-cli/src/commands.rs")]))
        self.assertFalse(candidate.eligible([("M", "crates/reachin-cli/src/commands.rs")] * 2))
        self.assertTrue(candidate.eligible([("A", "tools/ci_windows_core_candidate.py")], since_anchor=True))
        self.assertFalse(candidate.eligible([("M", "tools/ci_main_shadow.py")], since_anchor=True))

    def test_exact_filter_keeps_all_other_names(self):
        before = collections.Counter(candidate.OMIT)
        before["platform::path"] = 2
        after = collections.Counter({"platform::path": 2})
        self.assertEqual(candidate.exact_subset(before, after), after)
        after["platform::path"] = 1
        with self.assertRaises(shadow.KeepFull):
            candidate.exact_subset(before, after)
        before[min(candidate.OMIT)] += 1
        with self.assertRaises(shadow.KeepFull):
            candidate.exact_subset(before, after)

    def test_actual_inventory_keeps_ignored_and_excludes_doctests(self):
        log = "test a ... ok\ntest b ... ignored, diagnostic\n   Doc-tests target\ntest foo ... ok\n"
        self.assertEqual(candidate.actual_names(log), {"a": 1, "b": 1})

    def test_default_no_api_no_prebuild(self):
        env = {"REACHIN_CORE_RECEIPT_TOKEN": "synthetic-token"}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "full", return_value=7) as full:
            self.assertEqual(candidate.main(), 7)
            full.assert_called_once_with("disabled")
            self.assertNotIn("REACHIN_CORE_RECEIPT_TOKEN", os.environ)

    def test_enabled_wrong_event_full(self):
        env = {"REACHIN_WINDOWS_CORE_DEDUPE": "1", "GITHUB_EVENT_NAME": "push",
               "REACHIN_CORE_RECEIPT_TOKEN": "synthetic-token"}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "full", return_value=0) as full:
            self.assertEqual(candidate.main(), 0)
            full.assert_called_once_with("preflight-not-proven")


if __name__ == "__main__":
    unittest.main()
