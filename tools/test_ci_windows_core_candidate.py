"""Synthetic tests for the default-off Windows core candidate."""
import collections
import copy
import datetime as dt
import os
import subprocess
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
        self.assertTrue(candidate.eligible([], allow_empty=True))
        for path in ("tools/ci_windows_core_candidate.py", "tools/ci_main_shadow.py",
                     ".github/workflows/windows-checks.yml"):
            self.assertFalse(candidate.eligible([("M", path)], allow_empty=True))

    def test_exact_partition_keeps_all_other_names(self):
        before = collections.Counter(candidate.OMIT)
        before["platform::path"] = 2
        after = collections.Counter({"platform::path": 2})
        self.assertEqual(candidate.exact_partition(before, after, candidate.OMITTED), after)
        after["platform::path"] = 1
        with self.assertRaises(shadow.KeepFull):
            candidate.exact_partition(before, after, candidate.OMITTED)
        with self.assertRaises(shadow.KeepFull):
            candidate.exact_partition(before, collections.Counter({"platform::path": 2}),
                                      collections.Counter())
        before[min(candidate.OMIT)] += 1
        with self.assertRaises(shadow.KeepFull):
            candidate.exact_partition(before, after, candidate.OMITTED)

    def test_actual_inventory_keeps_ignored_and_excludes_doctests(self):
        log = "test a ... ok\ntest b ... ignored, diagnostic\n   Doc-tests target\ntest foo ... ok\n"
        self.assertEqual(candidate.actual_names(log), {"a": 1, "b": 1})

    def test_docs_all_retained_and_no_filters(self):
        output = "\n".join(
            f"Doc-tests {name}\ntest result: ok. {passed or 0} passed; 0 failed; "
            "0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
            for name, passed in candidate.DOCS.items())
        self.assertTrue(candidate.docs_complete(output))
        self.assertFalse(candidate.docs_complete(output.replace("0 filtered out", "1 filtered out", 1)))
        self.assertFalse(candidate.docs_complete(output.replace("Doc-tests reachin_body", "")))

    def test_default_no_api_no_prebuild(self):
        env = {"REACHIN_CORE_RECEIPT_TOKEN": "synthetic-token"}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "full_start", return_value=7) as full:
            self.assertEqual(candidate.start(), 7)
            full.assert_called_once_with("disabled")
            self.assertNotIn("REACHIN_CORE_RECEIPT_TOKEN", os.environ)

    def test_enabled_wrong_event_full(self):
        env = {"REACHIN_WINDOWS_CORE_DEDUPE": "1", "GITHUB_EVENT_NAME": "push"}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "full_start", return_value=0) as full:
            self.assertEqual(candidate.start(), 0)
            full.assert_called_once_with("preflight-not-proven")

    def test_start_never_waits_for_linux_and_emits_verified_remaining(self):
        listing = "\n".join(f"{n}: test" for n in sorted(candidate.OMIT))
        full_list = listing + "\nplatform::path: test"
        docs = "\n".join(
            f"Doc-tests {name}\ntest result: ok. {passed or 0} passed; 0 failed; "
            "0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
            for name, passed in candidate.DOCS.items())
        output = "test platform::path ... ok\n" + docs
        env = {"REACHIN_WINDOWS_CORE_DEDUPE": "1"}
        with patch.dict(os.environ, env, clear=True), \
                patch.object(candidate, "preflight", return_value={"merge": MERGE}), \
                patch.object(candidate, "run", side_effect=[
                    subprocess.CompletedProcess([], 0),
                    subprocess.CompletedProcess([], 0, full_list),
                    subprocess.CompletedProcess([], 0, "platform::path: test"),
                    subprocess.CompletedProcess([], 0, listing),
                    subprocess.CompletedProcess([], 0, output),
                ]) as run, patch.object(candidate, "emit") as emit, \
                patch.object(candidate, "linux_receipt") as linux, \
                patch.object(candidate, "full_start") as full:
            self.assertEqual(candidate.start(), 0)
            emit.assert_called_once_with("remaining")
            linux.assert_not_called()
            full.assert_not_called()
            self.assertEqual(run.call_args_list[0].args[0], candidate.CORE + ["--no-run"])

    def test_start_real_compilation_failure_not_hidden(self):
        with patch.dict(os.environ, {"REACHIN_WINDOWS_CORE_DEDUPE": "1"}, clear=True), \
                patch.object(candidate, "preflight", return_value={}), \
                patch.object(candidate, "run", return_value=subprocess.CompletedProcess([], 101)), \
                patch.object(candidate, "emit") as emit, patch.object(candidate, "full_start") as full:
            self.assertEqual(candidate.start(), 101)
            emit.assert_not_called()
            full.assert_not_called()

    def test_anchor_is_exact_and_no_implicit_default(self):
        with patch.dict(os.environ, {"GITHUB_SHA": MERGE}, clear=True):
            self.assertEqual(candidate.coverage_value("full"), f"full:{MERGE}")
            with self.assertRaises(KeyError):
                candidate.coverage_value("remaining")
            os.environ[candidate.ANCHOR_ENV] = BASE
            self.assertEqual(candidate.coverage_value("remaining"), f"remaining:{MERGE}:{BASE}")

    def test_late_receipt_proves_completed_partition(self):
        env = {"GITHUB_SHA": MERGE, candidate.ANCHOR_ENV: BASE,
               "REACHIN_WINDOWS_CORE_COVERAGE": f"remaining:{MERGE}:{BASE}",
               "REACHIN_CORE_RECEIPT_TOKEN": "synthetic-token"}
        info = {"number": PR, "base": BASE, "head": HEAD,
                "branch": "leaf", "merge": MERGE, "tree": TREE}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "preflight", return_value=info), \
                patch.object(candidate, "GitHub", return_value=Api(self.data, self.logs)), \
                patch.object(candidate, "linux_receipt", return_value=RUN) as receipt, \
                patch.object(candidate, "complement") as fallback:
            self.assertEqual(candidate.finish(), 0)
            receipt.assert_called_once()
            self.assertEqual(receipt.call_args.kwargs["merge"], MERGE)
            fallback.assert_not_called()
            self.assertNotIn("REACHIN_CORE_RECEIPT_TOKEN", os.environ)

    def test_late_missing_receipt_executes_complement_not_full(self):
        env = {"GITHUB_SHA": MERGE, candidate.ANCHOR_ENV: BASE,
               "REACHIN_WINDOWS_CORE_COVERAGE": f"remaining:{MERGE}:{BASE}",
               "REACHIN_CORE_RECEIPT_TOKEN": "synthetic-token"}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "preflight", return_value={}), \
                patch.object(candidate, "linux_receipt", side_effect=shadow.KeepFull("late")), \
                patch.object(candidate, "complement", return_value=9) as fallback:
            self.assertEqual(candidate.finish(), 9)
            fallback.assert_called_once()

    def test_late_missing_or_wrong_start_output_full(self):
        env = {"GITHUB_SHA": MERGE, candidate.ANCHOR_ENV: BASE,
               "REACHIN_WINDOWS_CORE_COVERAGE": f"remaining:{HEAD}:{BASE}"}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "full", return_value=0) as full:
            self.assertEqual(candidate.finish(), 0)
            full.assert_called_once_with("late-start-or-source-binding-not-proven")

    def test_full_start_does_not_repeat_at_finish(self):
        env = {"GITHUB_SHA": MERGE, "REACHIN_WINDOWS_CORE_COVERAGE": f"full:{MERGE}"}
        with patch.dict(os.environ, env, clear=True), patch.object(candidate, "run") as run:
            self.assertEqual(candidate.finish(), 0)
            run.assert_not_called()

    def test_complement_only_exact_pass_names(self):
        listing = "\n".join(f"{n}: test" for n in sorted(candidate.OMIT))
        output = "\n".join(f"test {n} ... ok" for n in sorted(candidate.OMIT))
        with patch.object(candidate, "run", side_effect=[
            subprocess.CompletedProcess([], 0, listing), subprocess.CompletedProcess([], 0, output)
        ]) as run, patch.object(candidate, "full") as full:
            self.assertEqual(candidate.complement(), 0)
            self.assertEqual(run.call_args_list[1].args[0],
                             candidate.CORE + ["--lib", "--tests", "--", *candidate.INCLUDE_ARGS])
            full.assert_not_called()

    def test_complement_ignored_or_missing_falls_back_full(self):
        listing = "\n".join(f"{n}: test" for n in sorted(candidate.OMIT))
        output = "\n".join(f"test {n} ... ignored" for n in sorted(candidate.OMIT))
        with patch.object(candidate, "run", side_effect=[
            subprocess.CompletedProcess([], 0, listing), subprocess.CompletedProcess([], 0, output)
        ]), patch.object(candidate, "full", return_value=0) as full:
            self.assertEqual(candidate.complement(), 0)
            full.assert_called_once_with("late-complement-execution-mismatch")

    def test_real_complement_failure_is_not_hidden(self):
        listing = "\n".join(f"{n}: test" for n in sorted(candidate.OMIT))
        with patch.object(candidate, "run", side_effect=[
            subprocess.CompletedProcess([], 0, listing), subprocess.CompletedProcess([], 101, "failure")
        ]), patch.object(candidate, "full") as full:
            self.assertEqual(candidate.complement(), 101)
            full.assert_not_called()


if __name__ == "__main__":
    unittest.main()
