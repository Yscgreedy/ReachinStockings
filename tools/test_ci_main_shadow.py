"""Fail-closed and report-only unit tests; do not use real credentials or APIs."""

import copy
import unittest
from unittest.mock import patch

import ci_main_shadow as shadow

BEFORE, AFTER, HEAD, MERGE, TREE, BLOB = (char * 40 for char in "abcdef")
RUN, JOB, SUITE, PR = 123, 456, 789, 11
WF = ".github/workflows/cpu-asset-checks.yml"
CREATED, STARTED, ENDED, COMPLETED, MERGED = (
    f"2026-12-30T01:{minute:02}:00Z" for minute in (0, 1, 2, 3, 4)
)
REPOSITORY = {
    "id": shadow.REPO_ID, "full_name": shadow.REPOSITORY, "default_branch": "main",
}
WORKFLOW_JOBS = ["docs-and-samples", "python-qa", "asset-tests"]
RUNS = f"actions/runs?head_sha={HEAD}&event=pull_request&per_page=100"
JOBS = f"actions/runs/{RUN}/attempts/1/jobs?per_page=100"
CHECKS = f"commits/{HEAD}/check-runs?filter=all&per_page=100"
DIFF = f"compare/{BEFORE}...{AFTER}?per_page=100"
ASSOCIATION = f"commits/{AFTER}/pulls?per_page=100"
RULES = f"rulesets/{shadow.RULESET_ID}"


def commit(sha, parents):
    return {
        "sha": sha, "parents": [{"sha": p} for p in parents], "tree": {"sha": TREE},
        "verification": {"verified": True, "reason": "valid"},
    }


def step(number, name, conclusion="success"):
    return {"status": "completed", "number": number, "name": name, "conclusion": conclusion}


def log(sha=MERGE, pr=PR):
    return (
        f"[command]/usr/bin/git fetch origin +{sha}:refs/remotes/pull/{pr}/merge\n"
        f"[command]/usr/bin/git checkout --progress --force refs/remotes/pull/{pr}/merge\n"
        f"[command]/usr/bin/git log -1 --format=%H\n{sha}\n"
    )


def fixture():
    jobs, checks = [], []
    for offset, name in enumerate(WORKFLOW_JOBS):
        jid = JOB + offset
        steps = [step(1, "Set up job")]
        if name not in shadow.GATES:
            steps.append(step(2, shadow.CHECKOUT))
        steps.extend(step(3 + n, witness) for n, witness in enumerate(shadow.WORK_WITNESSES.get(name, ())))
        jobs.append({
            "id": jid, "run_id": RUN, "run_attempt": 1, "head_sha": HEAD, "name": name,
            "started_at": STARTED, "completed_at": ENDED, "runner_group_name": "GitHub Actions",
            "labels": ["ubuntu-latest"], "status": "completed", "conclusion": "success", "steps": steps,
        })
        checks.append({
            "id": jid, "name": name, "head_sha": HEAD, "app": {"id": shadow.ACTIONS_APP},
            "check_suite": {"id": SUITE}, "status": "completed", "conclusion": "success",
            "details_url": f"https://github.com/{shadow.REPOSITORY}/actions/runs/{RUN}/job/{jid}",
            "completed_at": ENDED,
        })
    policy = {
        "inputs": {},
        "workflows": {WF: {"id": 55, "blob": BLOB, "pr_paths": [], "jobs": WORKFLOW_JOBS}},
    }
    event = {
        "ref": "refs/heads/main", "repository": REPOSITORY, "forced": False, "deleted": False,
        "created": False, "before": BEFORE, "after": AFTER,
    }
    data = {
        f"git/commits/{AFTER}": commit(AFTER, [BEFORE]),
        f"git/commits/{MERGE}": commit(MERGE, [BEFORE, HEAD]),
        ASSOCIATION: [{"number": PR}],
        f"pulls/{PR}": {
            "number": PR, "merged": True, "state": "closed", "merge_commit_sha": AFTER,
            "base": {"ref": "main", "sha": BEFORE, "repo": REPOSITORY},
            "head": {"ref": "test", "sha": HEAD, "repo": REPOSITORY},
            "user": {"id": shadow.OWNER_ID}, "created_at": CREATED, "merged_at": MERGED,
            "changed_files": 1,
        },
        DIFF: {
            "status": "ahead", "ahead_by": 1, "total_commits": 1,
            "base_commit": {"sha": BEFORE}, "merge_base_commit": {"sha": BEFORE},
            "commits": [{"sha": AFTER}],
            "files": [{"status": "modified", "filename": "tools/compare_blender_studio.py"}],
        },
        RULES: {
            "id": shadow.RULESET_ID, "source": shadow.REPOSITORY, "enforcement": "active",
            "updated_at": CREATED, "bypass_actors": [],
            "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
            "rules": [
                {"type": name} for name in ("deletion", "non_fast_forward", "required_linear_history")
            ] + [
                {"type": "pull_request", "parameters": {"allowed_merge_methods": ["squash"]}},
                {"type": "required_status_checks", "parameters": {
                    "strict_required_status_checks_policy": True,
                    "required_status_checks": [
                        {"context": name, "integration_id": shadow.ACTIONS_APP} for name in sorted(shadow.GATES)
                    ],
                }},
            ],
        },
        f"git/trees/{TREE}?recursive=1": {
            "truncated": False, "tree": [{"path": WF, "mode": "100644", "sha": BLOB}],
        },
        RUNS: {"total_count": 1, "workflow_runs": [{
            "id": RUN, "workflow_id": 55, "check_suite_id": SUITE, "path": WF,
            "event": "pull_request", "status": "completed", "conclusion": "success",
            "head_sha": HEAD, "head_branch": "test", "repository": REPOSITORY,
            "head_repository": REPOSITORY, "run_attempt": 1, "created_at": CREATED,
            "updated_at": COMPLETED, "pull_requests": [],
        }]},
        JOBS: {"total_count": len(jobs), "jobs": jobs},
        CHECKS: {"total_count": len(checks), "check_runs": checks},
    }
    return policy, event, data


class FakeGitHub:
    def __init__(self, data):
        self.data = data
        self.logs = {JOB: log(), JOB + 1: log()}

    def read(self, path):
        return self.data[path]

    def pull_request(self, number):
        return self.read(f"pulls/{number}")

    def checkout_log(self, job, step_number):
        assert step_number == 2
        return self.logs[job]


class ShadowTest(unittest.TestCase):
    def setUp(self):
        self.policy, self.event, self.data = copy.deepcopy(fixture())
        self.api = FakeGitHub(self.data)

    def assess(self):
        return shadow.assess(self.api, "push", self.event, AFTER, self.policy)

    def rejects(self, reason):
        report = self.assess()
        self.assertEqual(report, {
            "mode": "shadow-only", "assessment": "keep-full", "reason": reason,
        })

    def test_exact_result_estimates_no_activation(self):
        report = self.assess()
        self.assertEqual(report["assessment"], "exact-pr-test-receipts")
        self.assertNotIn("diagnostic", report)
        self.assertEqual(report["test_merge"], MERGE)
        self.assertEqual(report["candidate_pr_runner_seconds_proxy"], 60)
        self.assertEqual([row["job"] for row in report["candidates"]], ["python-qa"])
        self.assertNotIn("skip", report)
        self.assertNotIn("github_output", report)

    def test_direct_or_ambiguous_push_keeps_all(self):
        self.data[ASSOCIATION] = []
        self.rejects("ambiguous-associated-pr")
        self.data[ASSOCIATION] = [{"number": PR}, {"number": PR + 1}]
        self.rejects("ambiguous-associated-pr")

    def test_multi_commit_push_keeps_all(self):
        self.data[f"git/commits/{AFTER}"]["parents"] = [{"sha": HEAD}]
        self.rejects("invalid-commit-provenance")

    def test_changed_protection_keeps_all(self):
        rule = self.data[RULES]["rules"][-1]["parameters"]
        rule["strict_required_status_checks_policy"] = False
        self.rejects("ruleset-check-set-changed")

    def test_readonly_bypass_visibility_is_not_proof(self):
        self.data[RULES].pop("bypass_actors")
        self.assertEqual(self.assess()["bypass_list"], "not-visible-read-only")

    def test_diff_workflow_changes_keeps_all(self):
        self.data[DIFF]["files"][0]["filename"] = ".github/workflows/a.yml"
        self.rejects("workflow-toolchain-or-cache-change")

    def test_destructive_or_truncated_diff_keeps_all(self):
        self.data[DIFF]["files"][0]["status"] = "renamed"
        self.rejects("ambiguous-or-destructive-diff")
        self.data[DIFF]["files"] = []
        self.rejects("incomplete-change-list")

    def mismatch(self):
        report = self.assess()
        diagnostic = report.pop("diagnostic")
        self.assertEqual(report, {
            "mode": "shadow-only", "assessment": "keep-full",
            "reason": "unreviewed-workflow-or-classifier-revision",
        })
        self.assertEqual(diagnostic["stage"], "policy-tree")
        return diagnostic

    def test_pinned_input_cannot_mask_nonworkflow_in_workflows(self):
        path = "tools/ci_change_classifier.py"
        tree = self.data[f"git/trees/{TREE}?recursive=1"]
        tree["tree"].append({"path": path, "mode": "100644", "sha": AFTER})
        self.policy["inputs"][path] = ["100644", AFTER]
        with patch.object(shadow, "policy_diagnostic") as diagnostic:
            shadow.verify_policy_entries(tree, self.policy)
            diagnostic.assert_not_called()

        self.policy["workflows"][path] = {"blob": BLOB}
        with self.assertRaisesRegex(shadow.KeepFull, "^unreviewed-workflow-or-classifier-revision$"):
            shadow.verify_policy_entries(tree, self.policy)
        change, = self.mismatch()["changes"]
        self.assertEqual((change["path"], change["change"]), (path, "removed"))

        self.policy["inputs"][path] = ["100644", BEFORE]
        changes = self.mismatch()["changes"]
        self.assertEqual([(row["path"], row["change"]) for row in changes],
                         [(path, "removed"), (path, "changed")])

    def test_diagnostic_cannot_override_prior_rejection(self):
        self.data[f"git/trees/{TREE}?recursive=1"]["tree"][0]["sha"] = BEFORE
        del self.policy["inputs"]
        self.rejects("unreviewed-workflow-or-classifier-revision")

    def test_workflow_and_pinned_input_both_changed(self):
        rows = self.data[f"git/trees/{TREE}?recursive=1"]["tree"]
        path = "tools/ci_change_classifier.py"
        rows[0]["sha"] = BEFORE
        rows.append({"path": path, "mode": "100644", "sha": AFTER})
        self.policy["inputs"][path] = ["100644", BLOB]
        changes = self.mismatch()["changes"]
        self.assertEqual([(row["path"], row["actual"]["sha"]) for row in changes],
                         [(WF, BEFORE), (path, AFTER)])

    def test_all_policy_scopes_reported_in_path_order(self):
        actions, classifier = ".github/actions", "tools/ci_change_classifier.py"
        extra = ".github/workflows/new.yml"
        self.policy["inputs"] = {actions: ["040000", TREE], classifier: ["100644", BLOB]}
        rows = self.data[f"git/trees/{TREE}?recursive=1"]["tree"]
        rows[0]["sha"] = BEFORE
        rows.extend([
            {"path": extra, "mode": "100644", "sha": HEAD},
            {"path": shadow.WORKFLOW, "mode": "100644", "sha": HEAD},
            {"path": actions, "mode": "040000", "sha": AFTER},
            {"path": actions + "/test/action.yml", "mode": "100644", "sha": HEAD},
        ])
        result = self.mismatch()
        rows.reverse()
        self.assertEqual(self.mismatch(), result)
        self.assertEqual(result["total"], 4)
        self.assertFalse(result["truncated"])
        changes = result["changes"]
        self.assertEqual([(c["path"], c["change"]) for c in changes], [
            (actions, "changed"), (WF, "changed"), (extra, "added"), (classifier, "removed"),
        ])
        self.assertEqual(changes[0]["expected"], {"mode": "040000", "sha": TREE})
        self.assertEqual(changes[0]["actual"], {"mode": "040000", "sha": AFTER})
        self.assertEqual(changes[1]["actual"], {"mode": "100644", "sha": BEFORE})
        self.assertIsNone(changes[2]["expected"])
        self.assertIsNone(changes[3]["actual"])

    def test_pinned_input_alone_and_missing_evidence(self):
        path = "tools/ci_change_classifier.py"
        self.policy["inputs"][path] = ["100644", BLOB]
        rows = self.data[f"git/trees/{TREE}?recursive=1"]["tree"]
        rows.append({"path": path, "mode": "100644", "sha": BLOB})
        self.assertEqual(self.assess()["assessment"], "exact-pr-test-receipts")
        rows[-1]["sha"] = AFTER
        change, = self.mismatch()["changes"]
        self.assertEqual((change["path"], change["change"]), (path, "changed"))
        del rows[-1]["sha"]
        report = self.assess()
        self.assertEqual(report["assessment"], "keep-full")
        self.assertEqual(report["reason"], "evidence-unavailable-or-invalid")
        self.assertEqual(report["diagnostic"], {"stage": "policy-tree", "cause": "invalid-shape"})

    def test_mode_only_and_missing_workflow(self):
        rows = self.data[f"git/trees/{TREE}?recursive=1"]["tree"]
        rows[0]["mode"] = "100755"
        change, = self.mismatch()["changes"]
        self.assertEqual(change["change"], "changed")
        self.assertEqual(change["actual"], {"mode": "100755", "sha": BLOB})
        rows.clear()
        self.assertEqual(self.mismatch()["changes"][0]["change"], "removed")

    def test_policy_diagnostic_bound(self):
        rows = self.data[f"git/trees/{TREE}?recursive=1"]["tree"]
        rows.extend({"path": f".github/workflows/{i:02}.yml", "mode": "100644", "sha": BLOB}
                    for i in reversed(range(32)))
        result = self.mismatch()
        self.assertFalse(result["truncated"])
        rows.append({"path": ".github/workflows/z.yml", "mode": "100644", "sha": HEAD})
        more = self.mismatch()
        self.assertEqual(more["total"], 33)
        self.assertTrue(more["truncated"])
        self.assertEqual(len(more["changes"]), 32)
        self.assertEqual(more["changes"], result["changes"])

    def test_unreliable_tree_and_earlier_rejection(self):
        tree = self.data[f"git/trees/{TREE}?recursive=1"]
        tree["tree"].append({"path": ".github/workflows/secret\n", "mode": "secret", "sha": "secret"})
        self.assertNotIn("secret", str(self.mismatch()))
        tree["truncated"] = True
        self.rejects("truncated-tree")
        tree["truncated"] = False
        tree["tree"].append(tree["tree"][0])
        self.assertEqual(self.assess()["diagnostic"], {"stage": "policy-tree", "cause": "invalid-shape"})
        self.data[DIFF]["files"][0]["status"] = "removed"
        self.rejects("ambiguous-or-destructive-diff")

    def test_missing_specialty_run_keeps_all(self):
        new = ".github/workflows/specialty.yml"
        self.policy["workflows"][new] = {
            "id": 99, "blob": BLOB, "jobs": ["specialty"], "pr_paths": ["tools/**"],
        }
        self.data[f"git/trees/{TREE}?recursive=1"]["tree"].append(
            {"path": new, "mode": "100644", "sha": BLOB}
        )
        self.rejects("missing-ambiguous-or-unexpected-pr-workflow")

    def test_job_skip_hidden_by_green_aggregate_keeps_all(self):
        self.data[JOBS]["jobs"][1]["conclusion"] = "skipped"
        self.data[CHECKS]["check_runs"][1]["conclusion"] = "skipped"
        self.rejects("required-job-not-successful-hosted")

    def test_wrong_check_app_keeps_all(self):
        self.data[CHECKS]["check_runs"][2]["app"]["id"] = 42
        self.rejects("job-check-provenance-mismatch")

    def test_required_step_skip_keeps_all(self):
        self.data[JOBS]["jobs"][1]["steps"][-1]["conclusion"] = "skipped"
        self.rejects("unexpected-skipped-or-incomplete-step")

    def test_incomplete_paging_keeps_all(self):
        self.data[CHECKS]["total_count"] += 1
        self.rejects("incomplete-api-page")

    def test_rerun_and_late_run_keep_all(self):
        run = self.data[RUNS]["workflow_runs"][0]
        run["run_attempt"] = 2
        self.rejects("untrusted-stale-or-retried-pr-run")
        run["run_attempt"] = 1
        run["updated_at"] = "2026-12-31T00:00:00Z"
        self.rejects("untrusted-stale-or-retried-pr-run")

    def test_wrong_checkout_and_different_merge_sha_keep_all(self):
        self.api.logs[JOB + 1] = log(pr=99)
        self.rejects("checkout-not-exact-pr-merge-ref")
        self.api.logs[JOB + 1] = log(sha=HEAD)
        self.rejects("jobs-tested-different-merge-commits")

    def test_matching_commit_parents_but_wrong_tree_keeps_all(self):
        self.data[f"git/commits/{MERGE}"]["tree"]["sha"] = BLOB
        self.rejects("tested-tree-does-not-match-squash")

    def test_ambiguous_checkout_output_keeps_all(self):
        self.api.logs[JOB] += f"[command]/usr/bin/git log -1 --format=%H\n{MERGE}\n"
        self.rejects("ambiguous-checkout-sha")

    def test_missing_step_log_keeps_all(self):
        self.api.logs.pop(JOB)
        self.assertEqual(self.assess()["diagnostic"], {
            "stage": "checkout-step-logs", "cause": "invalid-shape",
        })


    def test_wrong_exact_merge_sha_keeps_full(self):
        self.data[f"pulls/{PR}"]["merge_commit_sha"] = HEAD
        self.rejects("pr-not-exact-owner-squash")

    def test_pr_detail_requests_legacy_api_on_only_that_endpoint(self):
        import json
        api = shadow.GitHub("test-only")
        with patch.object(api, "_open") as request:
            response = request.return_value.__enter__.return_value
            response.headers = {"X-GitHub-Api-Version-Selected": shadow.PR_DETAIL_VERSION}
            response.read.return_value = json.dumps(self.data[f"pulls/{PR}"]).encode()
            self.assertEqual(api.pull_request(PR)["merge_commit_sha"], AFTER)
            request.assert_called_once_with(f"https://api.github.com/repos/{shadow.REPOSITORY}/pulls/{PR}",
                                            auth=True, version="2022-11-28",
                                            accept="application/vnd.github.raw+json")
            response.headers["X-GitHub-Api-Version-Selected"] = "2026-03-10"
            with self.assertRaisesRegex(shadow.KeepFull, "^pr-detail-api-version-mismatch$"):
                api.pull_request(PR)

    def test_http_error_diagnostic_never_echoes_url_or_reason(self):
        import urllib.error
        error = urllib.error.HTTPError("https://api.github.com/?secret=do-not-print", 403,
                                       "raw error do-not-print", {}, None)
        with patch.object(self.api, "read", side_effect=error):
            self.assertEqual(self.assess(), {
                "mode": "shadow-only", "assessment": "keep-full",
                "reason": "evidence-unavailable-or-invalid",
                "diagnostic": {"stage": "squash-commit", "cause": "http-error", "http_status": 403},
            })

    def test_http_protocol_error_never_echoes_response_line(self):
        import http.client
        error = http.client.BadStatusLine("untrusted-response-do-not-print")
        with patch.object(self.api, "read", side_effect=error):
            self.assertEqual(self.assess(), {
                "mode": "shadow-only", "assessment": "keep-full",
                "reason": "evidence-unavailable-or-invalid",
                "diagnostic": {"stage": "squash-commit", "cause": "http-protocol-error"},
            })

    def test_missing_pull_field_reports_redacted_schema_stage(self):
        self.data[f"pulls/{PR}"].pop("merge_commit_sha")
        self.assertEqual(self.assess()["diagnostic"], {
            "stage": "pr-detail", "cause": "invalid-shape",
        })

    def test_replay_uses_only_fixed_historical_sample(self):
        import json
        with patch.object(shadow, "assess", return_value={"assessment": "keep-full"}) as assessed:
            report = shadow.assess_event(self.api, "workflow_dispatch",
                                         {"repository": REPOSITORY, "inputs": {}},
                                         shadow.MAIN_REF, HEAD, self.policy)
            self.assertEqual(report["sample"], "historical-pr-411")
            args = assessed.call_args.args
            self.assertEqual(args[1], "push")
            self.assertEqual(args[2]["before"], shadow.REPLAY_BEFORE)
            self.assertEqual(args[2]["after"], shadow.REPLAY_AFTER)
            self.assertEqual(args[3], shadow.REPLAY_AFTER)
            self.assertFalse(args[2]["forced"])
        self.assertNotIn(HEAD, json.dumps(report))

    def test_replay_rejects_branch_repo_or_input_override(self):
        for repo, ref, inputs in (
            (REPOSITORY, "refs/heads/untrusted", {}),
            (dict(REPOSITORY, id=99), shadow.MAIN_REF, {}),
            (REPOSITORY, shadow.MAIN_REF, {"sha": HEAD}),
        ):
            with self.subTest(repo=repo, ref=ref, inputs=inputs), patch.object(shadow, "assess") as assessed:
                report = shadow.assess_event(self.api, "workflow_dispatch", {"repository": repo, "inputs": inputs},
                                             ref, HEAD, self.policy)
                self.assertEqual(report["reason"], "not-a-main-only-historical-replay")
                self.assertEqual(report["assessment"], "keep-full")
                assessed.assert_not_called()

    def test_credential_redirect_is_rejected_and_never_followed(self):
        import email.message
        import urllib.error
        for host in ("evil.invalid", "blob.core.windows.net.evil.invalid", "user@abc.blob.core.windows.net"):
            with self.subTest(host=host):
                api = shadow.GitHub("test-only")
                headers = email.message.Message()
                headers["Location"] = f"https://{host}/hidden"
                error = urllib.error.HTTPError("https://api.github.com/", 302, "", headers, None)
                with patch.object(api, "_api", side_effect=error), patch.object(api, "_open") as follow:
                    with self.assertRaisesRegex(shadow.KeepFull, "^unrecognized-log-storage$"):
                        api.checkout_log(1, 2)
                    follow.assert_not_called()

    def test_storage_redirect_uses_no_auth_and_preserves_step(self):
        import email.message
        import urllib.error
        api = shadow.GitHub("test-only")
        headers = email.message.Message()
        headers["Location"] = "https://abc.blob.core.windows.net/log"
        error = urllib.error.HTTPError("https://api.github.com/", 302, "", headers, None)
        with patch.object(api, "_api", side_effect=error) as request, patch.object(api, "_open") as follow:
            follow.return_value.__enter__.return_value.read.return_value = log().encode()
            self.assertEqual(api.checkout_log(456, 2), log())
            request.assert_called_once_with("actions/jobs/456/steps/2/logs")
            follow.assert_called_once_with(headers["Location"], auth=False)


class LiveRebaselineTest(unittest.TestCase):
    def steps(self, names, statuses):
        return [step(i + 2, name, status) for i, (name, status) in enumerate(zip(names, statuses))]

    def check(self, job, names, statuses, studio_ui=False):
        return shadow.live_optional_steps(job, self.steps(names, statuses), {"studio_ui": studio_ui})

    def windows_core_job(self, *, live=True):
        _, _, data = fixture()
        job = data[JOBS]["jobs"][1]
        check = data[CHECKS]["check_runs"][1]
        job["name"] = check["name"] = "windows-core-and-existing-gates"
        job["labels"] = ["windows-latest"]
        run = data[RUNS]["workflow_runs"][0]
        run["path"] = shadow.WINDOWS_WORKFLOW
        names = [shadow.CHECKOUT, shadow.WINDOWS_CORE_LEGACY]
        if live:
            names += [shadow.WINDOWS_CORE_START,
                      "Execute additive multi-item Python client against the Windows DLL",
                      "Export and replay from a Windows path with Unicode and spaces",
                      shadow.WINDOWS_CORE_FINISH, shadow.WINDOWS_CORE_ROUTE]
        optional = {shadow.WINDOWS_CORE_START, shadow.WINDOWS_CORE_FINISH}
        job["steps"] = [step(1, "Set up job")] + [
            step(i + 2, name, "skipped" if name in optional else "success")
            for i, name in enumerate(names)]
        return job, run, {job["id"]: check}

    def test_windows_core_default_off_only_exact_alternate_skips(self):
        names = [shadow.WINDOWS_CORE_LEGACY, shadow.WINDOWS_CORE_START,
                 shadow.WINDOWS_CORE_FINISH, shadow.WINDOWS_CORE_ROUTE]
        self.assertEqual(self.check("windows-core-and-existing-gates", names,
                         ["success", "skipped", "skipped", "success"]), set(names[1:3]))
        for statuses in (
            ("skipped", "success", "success", "success"),  # active candidate
            ("success", "success", "success", "success"),  # both run
            ("success", "skipped", "success", "success"),  # unmatched finish
            ("success", "skipped", "skipped", "skipped"),  # assertion absent
        ):
            with self.subTest(statuses=statuses):
                with self.assertRaisesRegex(shadow.KeepFull, "windows-core-nonlegacy-route-not-reusable"):
                    self.check("windows-core-and-existing-gates", names, statuses)
        with self.assertRaisesRegex(shadow.KeepFull, "missing-or-duplicate-conditional-step"):
            self.check("windows-core-and-existing-gates", names + [names[1]],
                       ["success", "skipped", "skipped", "success", "skipped"])

    def test_windows_core_exact_default_receipt_gate_and_actual_abi_path(self):
        job, run, checks = self.windows_core_job()
        args = (job, run, checks, True, shadow.timestamp(MERGED), {"profile": shadow.LIVE_PROFILE}, {})
        self.assertIsNotNone(shadow.validate_job(*args))
        original = list(job["steps"])
        # The original named work and route assertion cannot be replaced by a
        # successful aggregate or an alternate candidate's success.
        for witness in (shadow.WINDOWS_CORE_LEGACY, shadow.WINDOWS_CORE_ROUTE,
                        "Execute additive multi-item Python client against the Windows DLL",
                        "Export and replay from a Windows path with Unicode and spaces"):
            job["steps"] = [s for s in original if s["name"] != witness]
            with self.subTest(witness=witness), self.assertRaises(shadow.KeepFull):
                shadow.validate_job(*args)
        job["steps"] = original + [step(99, "unreviewed conditional", "skipped")]
        with self.assertRaisesRegex(shadow.KeepFull, "unexpected-skipped-or-incomplete-step"):
            shadow.validate_job(*args)

    def test_windows_core_historical_does_not_acquire_live_route(self):
        job, run, checks = self.windows_core_job(live=False)
        args = (job, run, checks, True, shadow.timestamp(MERGED), {}, {})
        self.assertIsNotNone(shadow.validate_job(*args))
        job["steps"].append(step(99, shadow.WINDOWS_CORE_START, "skipped"))
        with self.assertRaisesRegex(shadow.KeepFull, "unexpected-skipped-or-incomplete-step"):
            shadow.validate_job(*args)

    def test_windows_classifier_candidate_controls_live_only(self):
        _, _, data = fixture()
        job = data[JOBS]["jobs"][1]
        check = data[CHECKS]["check_runs"][1]
        job["name"] = check["name"] = "classify"
        run = data[RUNS]["workflow_runs"][0]
        run["path"] = shadow.WINDOWS_WORKFLOW
        job["steps"] = [step(1, "Set up job"), step(2, shadow.CHECKOUT)]
        args = (job, run, {job["id"]: check}, True, shadow.timestamp(MERGED))
        self.assertIsNotNone(shadow.validate_job(*args, {}, {}))
        with self.assertRaisesRegex(shadow.KeepFull, "missing-job-work-witness"):
            shadow.validate_job(*args, {"profile": shadow.LIVE_PROFILE}, {})
        job["steps"].append(step(3, shadow.WINDOWS_CORE_CLASSIFIER))
        self.assertIsNotNone(shadow.validate_job(*args, {"profile": shadow.LIVE_PROFILE}, {}))

    def test_new_main_only_cache_saves_must_not_run_in_pr(self):
        names = sorted(shadow.TYPECHECK_MAIN_SAVES)
        self.assertEqual(self.check("studio-ui-typecheck", names, ["skipped"] * len(names)), set(names))
        with self.assertRaisesRegex(shadow.KeepFull, "unexpected-pr-main-cache-publication"):
            self.check("studio-ui-typecheck", names, ["success"] + ["skipped"] * (len(names) - 1))
        with self.assertRaisesRegex(shadow.KeepFull, "missing-or-duplicate-conditional-step"):
            self.check("studio-ui-typecheck", names[:-1], ["skipped"] * (len(names) - 1))
        self.assertEqual(self.check("studio-ui-checks", [shadow.RUST_CACHE_SAVE], ["skipped"]),
                         {shadow.RUST_CACHE_SAVE})

    def test_full_leg_capture_and_retention_paired_receipts(self):
        for status in ("success", "skipped"):
            self.assertEqual(self.check("shard-native-rig", shadow.FULL_LEG_STEPS, [status] * 2),
                             set(shadow.FULL_LEG_STEPS))
        for statuses in (("success", "skipped"), ("skipped", "success"), ("failed", "failed")):
            with self.assertRaisesRegex(shadow.KeepFull, "full-leg-capture-retention-mismatch"):
                self.check("shard-native-rig", shadow.FULL_LEG_STEPS, statuses)
        with self.assertRaisesRegex(shadow.KeepFull, "missing-or-duplicate-conditional-step"):
            self.check("shard-native-rig", [shadow.FULL_LEG_STEPS[0]], ["success"])

    def test_wear_upload_requires_matching_route_and_unique_receipt(self):
        for ui, status in ((True, "success"), (False, "skipped")):
            self.assertEqual(self.check("windows-static-wear-replay", [shadow.WEAR_UPLOAD], [status], ui),
                             {shadow.WEAR_UPLOAD})
            with self.assertRaisesRegex(shadow.KeepFull, "wear-artifact-route-mismatch"):
                self.check("windows-static-wear-replay", [shadow.WEAR_UPLOAD],
                           ["skipped" if ui else "success"], ui)
        with self.assertRaisesRegex(shadow.KeepFull, "missing-or-duplicate-conditional-step"):
            self.check("windows-static-wear-replay", [shadow.WEAR_UPLOAD] * 2, ["success"] * 2, True)

    def test_owner_pr_cannot_substitute_fork_carrier(self):
        self.assertEqual(self.check("native-knee-drive", [shadow.FORK_CARRIER], ["skipped"]),
                         {shadow.FORK_CARRIER})
        with self.assertRaisesRegex(shadow.KeepFull, "unexpected-owner-pr-fork-carrier"):
            self.check("native-knee-drive", [shadow.FORK_CARRIER], ["success"])

    def test_ordered_path_exclusion_and_later_reinclusion(self):
        patterns = ["ci/blender/**", "!ci/blender/carrier.lock.json",
                    ".github/workflows/publish-blender-carrier.yml"]
        self.assertFalse(shadow.workflow_paths_match(["ci/blender/carrier.lock.json"], patterns))
        self.assertTrue(shadow.workflow_paths_match(["ci/blender/carrier.lock.json", "ci/blender/pull-carrier.sh"], patterns))
        self.assertTrue(shadow.workflow_paths_match(["ci/blender/carrier.lock.json"], patterns + ["ci/blender/carrier.lock.json"]))
        with self.assertRaisesRegex(shadow.KeepFull, "unsupported-workflow-path-pattern"):
            shadow.workflow_paths_match(["ci/blender/pull-carrier.sh"], patterns + ["[bad]"])
        with self.assertRaisesRegex(shadow.KeepFull, "missing-workflow-path-inclusion"):
            shadow.workflow_paths_match(["ignored"], ["!ignored"])

    def test_replay_has_original_policy_and_cannot_use_live_profile(self):
        old = {"inputs": {}, "workflows": {}}
        live = {"profile": shadow.LIVE_PROFILE, "historical_pr_411": old}
        self.assertIs(shadow.policy_for_event(live, "push"), live)
        self.assertIs(shadow.policy_for_event(live, "workflow_dispatch"), old)
        with self.assertRaises(KeyError):
            shadow.policy_for_event({"profile": shadow.LIVE_PROFILE}, "workflow_dispatch")

    def test_current_policy_requirements_do_not_become_activation(self):
        producer, consumer = "windows-static-wear-replay", "studio-ui-checks"
        report = shadow.activation_constraints([{"job": producer}, {"job": "python-qa"}])
        self.assertTrue(report["report_only"])
        self.assertEqual(report["main_cache_scope_not_proven"], ["python-qa", producer])
        self.assertEqual(report["blocked_split_reuse"], [
            {"job": producer, "reason": "main-consumer-not-proven-in-pr"}
        ])
        self.assertEqual(shadow.activation_constraints([{"job": producer}, {"job": consumer}])[
            "blocked_split_reuse"], [])
        self.assertEqual(shadow.activation_constraints([{"job": consumer}])["blocked_split_reuse"], [
            {"job": consumer, "reason": "same-attempt-producer-not-proven-in-pr"}
        ])
        self.assertNotIn("github_output", report)

    def test_live_profile_validates_new_policy_and_cache_blocker_end_to_end(self):
        policy, event, data = fixture()
        policy["profile"] = shadow.LIVE_PROFILE
        report = shadow.assess(FakeGitHub(data), "push", event, AFTER, policy)
        self.assertEqual(report["assessment"], "exact-pr-test-receipts")
        self.assertEqual(report["policy_profile"], shadow.LIVE_PROFILE)
        self.assertTrue(report["candidates"][0]["preserve_trusted_cache_build_if_needed"])
        self.assertEqual(report["activation_constraints"]["main_cache_scope_not_proven"], ["python-qa"])
        policy["profile"] = "unreviewed"
        self.assertEqual(shadow.assess(FakeGitHub(data), "push", event, AFTER, policy)["reason"],
                         "unknown-policy-profile")

    def test_live_mounted_witnesses_are_required_not_optional(self):
        _, _, data = fixture()
        job = data[JOBS]["jobs"][1]
        check = data[CHECKS]["check_runs"][1]
        job["name"] = check["name"] = "studio-ui-checks"
        run = data[RUNS]["workflow_runs"][0]
        names = [shadow.CHECKOUT] + sorted(shadow.WORK_WITNESSES["studio-ui-checks"]) + sorted(
            shadow.LIVE_WITNESSES["studio-ui-checks"]) + [shadow.RUST_CACHE_SAVE]
        job["steps"] = [step(1, "Set up job")] + [
            step(i + 2, name, "skipped" if name == shadow.RUST_CACHE_SAVE else "success")
            for i, name in enumerate(names)]
        policy = {"profile": shadow.LIVE_PROFILE}
        route = {"studio_ui": True}
        checks = {job["id"]: check}
        self.assertIsNotNone(shadow.validate_job(job, run, checks, True, shadow.timestamp(MERGED), policy, route))
        job["steps"] = [s for s in job["steps"] if s["name"] != "Verify exact same-attempt mounted fixture inputs"]
        with self.assertRaisesRegex(shadow.KeepFull, "missing-job-work-witness"):
            shadow.validate_job(job, run, checks, True, shadow.timestamp(MERGED), policy, route)
