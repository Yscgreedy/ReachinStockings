"""Unit tests for ci/local-runner/pick_runner.py."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import pick_runner as pr  # noqa: E402


def _make_config(**overrides: object) -> pr.RouterConfig:
    defaults: dict[str, object] = {
        "event_name": "pull_request",
        "repository": "Yscgreedy/ReachinStockings",
        "head_repo": "Yscgreedy/ReachinStockings",
        "actor": "Yscgreedy",
        "ref": "refs/pull/401/merge",
        "pr_labels": (),
        "allow_actors": ("Yscgreedy",),
        "require_label": None,
        "cloud_win": pr.DEFAULT_CLOUD_WIN,
        "cloud_linux": pr.DEFAULT_CLOUD_LINUX,
        "local_win_labels": pr.DEFAULT_LOCAL_WIN_LABELS,
        "local_linux_labels": pr.DEFAULT_LOCAL_LINUX_LABELS,
        "busy_policy": "idle_only",
        "token": "fake-token",
    }
    defaults.update(overrides)
    return pr.RouterConfig(**defaults)  # type: ignore[arg-type]


def _runner(
    *,
    name: str,
    status: str = "online",
    busy: bool = False,
    labels: list[str],
) -> dict[str, object]:
    return {
        "name": name,
        "status": status,
        "busy": busy,
        "labels": [{"name": lbl} for lbl in labels],
    }


WIN_RUNNER_ONLINE = _runner(
    name="win-7945hx",
    status="online",
    busy=False,
    labels=["self-hosted", "windows", "x64", "local-7945hx", "rtx4060"],
)
LINUX_RUNNER_ONLINE = _runner(
    name="linux-7945hx",
    status="online",
    busy=False,
    labels=["self-hosted", "linux", "x64", "local-7945hx"],
)


class _FakeResponse:
    def __init__(self, body: bytes) -> None:
        self._body = body

    def read(self) -> bytes:
        return self._body

    def __enter__(self) -> "_FakeResponse":
        return self

    def __exit__(self, *args: object) -> bool:
        return False


class PickRunnerTests(unittest.TestCase):
    def test_external_fork_pr_rejected_even_when_runners_online(self) -> None:
        cfg = _make_config(head_repo="attacker/ReachinStockings")
        called = False

        def fetcher(*_args: object, **_kwargs: object) -> tuple[list[dict[str, object]], str]:
            nonlocal called
            called = True
            return [WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"

        decision = pr.route_runners(cfg, fetcher=fetcher)
        self.assertFalse(called, "API should not be called for external fork PRs")
        self.assertFalse(decision.gate_passed)
        self.assertFalse(decision.use_local_win)
        self.assertFalse(decision.use_local_linux)
        self.assertEqual(decision.win_runs_on, pr.DEFAULT_CLOUD_WIN)
        self.assertEqual(decision.linux_runs_on, pr.DEFAULT_CLOUD_LINUX)
        self.assertEqual(decision.reason, "external_fork_pr")

    def test_missing_head_repo_on_pr_fails_closed(self) -> None:
        cfg = _make_config(head_repo="")
        decision = pr.route_runners(cfg, fetcher=lambda *a, **k: ([], "ok"))
        self.assertFalse(decision.use_local_win)
        self.assertFalse(decision.use_local_linux)
        self.assertEqual(decision.reason, "missing_head_repo")

    def test_untrusted_actor_rejected(self) -> None:
        cfg = _make_config(actor="dependabot[bot]")
        decision = pr.route_runners(
            cfg,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(decision.gate_passed)
        self.assertFalse(decision.use_local_win)
        self.assertFalse(decision.use_local_linux)
        self.assertEqual(decision.reason, "untrusted_actor:dependabot[bot]")

    def test_empty_allowlist_fails_closed(self) -> None:
        cfg = _make_config(allow_actors=())
        decision = pr.route_runners(
            cfg,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(decision.use_local_win)
        self.assertEqual(decision.reason, "empty_allowlist")

    def test_non_main_push_rejected(self) -> None:
        cfg = _make_config(event_name="push", ref="refs/heads/feature/x")
        decision = pr.route_runners(
            cfg,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(decision.use_local_win)
        self.assertEqual(decision.reason, "non_main_push")

    def test_unsupported_event_rejected(self) -> None:
        cfg = _make_config(event_name="pull_request_target")
        decision = pr.route_runners(
            cfg,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(decision.use_local_win)
        self.assertEqual(decision.reason, "unsupported_event:pull_request_target")

    def test_missing_token_falls_back_to_cloud(self) -> None:
        cfg = _make_config(token="")
        decision = pr.route_runners(cfg)
        self.assertTrue(decision.gate_passed)
        self.assertFalse(decision.use_local_win)
        self.assertFalse(decision.use_local_linux)
        self.assertEqual(decision.reason, "missing_probe_token")

    def test_api_http_error_falls_back_to_cloud(self) -> None:
        def failing_opener(*_args: object, **_kwargs: object) -> object:
            raise urllib.error.HTTPError(
                url="https://api.github.com/repos/Yscgreedy/ReachinStockings/actions/runners",
                code=403,
                msg="Forbidden",
                hdrs=None,  # type: ignore[arg-type]
                fp=None,
            )

        runners, reason = pr.fetch_runners(
            "Yscgreedy/ReachinStockings",
            "fake-token",
            opener=failing_opener,
        )
        self.assertIsNone(runners)
        self.assertEqual(reason, "api_http_403")

    def test_api_timeout_falls_back_to_cloud(self) -> None:
        def timeout_opener(*_args: object, **_kwargs: object) -> object:
            raise TimeoutError("timed out")

        runners, reason = pr.fetch_runners(
            "Yscgreedy/ReachinStockings",
            "fake-token",
            opener=timeout_opener,
        )
        self.assertIsNone(runners)
        self.assertEqual(reason, "api_unreachable_or_timeout")

    def test_api_invalid_json_falls_back_to_cloud(self) -> None:
        runners, reason = pr.fetch_runners(
            "Yscgreedy/ReachinStockings",
            "fake-token",
            opener=lambda *a, **k: _FakeResponse(b"not-json"),
        )
        self.assertIsNone(runners)
        self.assertEqual(reason, "api_invalid_json")

    def test_api_success_parses_runners(self) -> None:
        payload = json.dumps(
            {"total_count": 2, "runners": [WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE]}
        ).encode("utf-8")
        runners, reason = pr.fetch_runners(
            "Yscgreedy/ReachinStockings",
            "fake-token",
            opener=lambda *a, **k: _FakeResponse(payload),
        )
        self.assertEqual(reason, "ok")
        assert runners is not None
        self.assertEqual(len(runners), 2)

    def test_offline_runners_fall_back_to_cloud(self) -> None:
        win_offline = _runner(
            name="win-7945hx",
            status="offline",
            busy=False,
            labels=["self-hosted", "windows", "x64", "local-7945hx"],
        )
        linux_offline = _runner(
            name="linux-7945hx",
            status="offline",
            busy=False,
            labels=["self-hosted", "linux", "x64", "local-7945hx"],
        )
        decision = pr.route_runners(
            _make_config(),
            fetcher=lambda *a, **k: ([win_offline, linux_offline], "ok"),
        )
        self.assertFalse(decision.use_local_win)
        self.assertFalse(decision.use_local_linux)
        self.assertEqual(decision.win_runs_on, pr.DEFAULT_CLOUD_WIN)
        self.assertEqual(decision.linux_runs_on, pr.DEFAULT_CLOUD_LINUX)
        self.assertEqual(decision.win_reason, "offline")
        self.assertEqual(decision.linux_reason, "offline")

    def test_busy_policy_idle_only_vs_allow_busy(self) -> None:
        win_busy = _runner(
            name="win-7945hx",
            status="online",
            busy=True,
            labels=["self-hosted", "windows", "x64", "local-7945hx"],
        )
        idle_cfg = _make_config(busy_policy="idle_only")
        d_idle = pr.route_runners(
            idle_cfg,
            fetcher=lambda *a, **k: ([win_busy, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_idle.use_local_win)
        self.assertEqual(d_idle.win_reason, "busy")
        self.assertTrue(d_idle.use_local_linux)

        busy_cfg = _make_config(busy_policy="allow_busy")
        d_busy = pr.route_runners(
            busy_cfg,
            fetcher=lambda *a, **k: ([win_busy, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_busy.use_local_win)
        self.assertEqual(d_busy.win_reason, "online_busy_allowed")
        self.assertTrue(d_busy.use_local_linux)

    def test_trusted_events_route_to_local_when_online(self) -> None:
        cases = [
            ("pull_request", "Yscgreedy/ReachinStockings", "refs/pull/401/merge"),
            ("push", "", "refs/heads/main"),
            ("merge_group", "", "refs/heads/gh-readonly-queue/main/pr-1"),
            ("workflow_dispatch", "", "refs/heads/main"),
        ]
        for event_name, head_repo, ref in cases:
            with self.subTest(event=event_name):
                cfg = _make_config(event_name=event_name, head_repo=head_repo, ref=ref)
                decision = pr.route_runners(
                    cfg,
                    fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
                )
                self.assertTrue(decision.use_local_win)
                self.assertTrue(decision.use_local_linux)
                self.assertEqual(decision.win_runs_on, pr.DEFAULT_LOCAL_WIN_LABELS)
                self.assertEqual(decision.linux_runs_on, pr.DEFAULT_LOCAL_LINUX_LABELS)

    def test_label_gated_mode(self) -> None:
        cfg_missing = _make_config(require_label="local-ci", pr_labels=("ci", "docs"))
        d_missing = pr.route_runners(
            cfg_missing,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_missing.use_local_win)
        self.assertEqual(d_missing.reason, "missing_required_label:local-ci")

        cfg_present = _make_config(require_label="local-ci", pr_labels=("ci", "Local-CI"))
        d_present = pr.route_runners(
            cfg_present,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_present.use_local_win)
        self.assertTrue(d_present.use_local_linux)

    def test_cli_writes_github_output(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out_file = Path(tmp) / "gh_output.txt"
            with mock.patch.dict("os.environ", {"RUNNER_PROBE_TOKEN": ""}, clear=False):
                rc = pr.main(
                    [
                        "--event-name",
                        "workflow_dispatch",
                        "--repository",
                        "Yscgreedy/ReachinStockings",
                        "--actor",
                        "Yscgreedy",
                        "--ref",
                        "refs/heads/main",
                        "--github-output",
                        str(out_file),
                    ]
                )
            self.assertEqual(rc, 0)
            content = out_file.read_text(encoding="utf-8")
            self.assertIn('win_runs_on=["windows-latest"]', content)
            self.assertIn('linux_runs_on=["ubuntu-24.04"]', content)
            self.assertIn("use_local_win=false", content)
            self.assertIn("use_local_linux=false", content)
            self.assertIn("reason=missing_probe_token", content)


if __name__ == "__main__":
    unittest.main()
