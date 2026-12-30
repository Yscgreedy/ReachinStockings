"""Unit tests for generic ci/local-runner/pick_runner.py."""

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
        "repository": "acme/demo-repo",
        "head_repo": "acme/demo-repo",
        "actor": "acme",
        "ref": "refs/pull/42/merge",
        "pr_labels": (),
        "allow_actors": (),
        "trust_mode": "owner_or_allowlist",
        "scope": "repo",
        "org": "",
        "allowed_push_refs": ("refs/heads/main",),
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
    name="win-devbox",
    status="online",
    busy=False,
    labels=["self-hosted", "windows", "x64", "local-ci", "host-idle"],
)
LINUX_RUNNER_ONLINE = _runner(
    name="linux-devbox",
    status="online",
    busy=False,
    labels=["self-hosted", "linux", "x64", "local-ci", "host-idle"],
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
        cfg = _make_config(head_repo="external-user/demo-repo")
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
        self.assertEqual(decision.reason, "missing_head_repo")

    def test_trust_mode_owner_or_allowlist_defaults_to_repo_owner(self) -> None:
        cfg_owner = _make_config(trust_mode="owner_or_allowlist", allow_actors=(), actor="acme")
        d_owner = pr.route_runners(
            cfg_owner,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_owner.use_local_win)
        self.assertTrue(d_owner.use_local_linux)

        cfg_other = _make_config(trust_mode="owner_or_allowlist", allow_actors=(), actor="bob")
        d_other = pr.route_runners(
            cfg_other,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_other.use_local_win)
        self.assertEqual(d_other.reason, "untrusted_actor:bob")

        cfg_list = _make_config(
            trust_mode="owner_or_allowlist", allow_actors=("alice",), actor="alice"
        )
        d_list = pr.route_runners(
            cfg_list,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_list.use_local_win)

    def test_trust_mode_allowlist_requires_non_empty_list(self) -> None:
        cfg_empty = _make_config(trust_mode="allowlist", allow_actors=(), actor="acme")
        d_empty = pr.route_runners(
            cfg_empty,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_empty.use_local_win)
        self.assertEqual(d_empty.reason, "empty_allowlist")

        cfg_match = _make_config(trust_mode="allowlist", allow_actors=("alice", "bob"), actor="Bob")
        d_match = pr.route_runners(
            cfg_match,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_match.use_local_win)

        cfg_miss = _make_config(trust_mode="allowlist", allow_actors=("alice",), actor="bob")
        d_miss = pr.route_runners(
            cfg_miss,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_miss.use_local_win)
        self.assertEqual(d_miss.reason, "untrusted_actor:bob")

    def test_trust_mode_write_collaborator(self) -> None:
        def fake_write(_repo: str, _actor: str, _token: str, **_kw: object) -> tuple[bool, str]:
            return True, "collaborator_write"

        def fake_read(_repo: str, _actor: str, _token: str, **_kw: object) -> tuple[bool, str]:
            return False, "untrusted_permission:read"

        cfg = _make_config(trust_mode="write_collaborator", actor="alice")
        d_ok = pr.route_runners(
            cfg,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
            permission_checker=fake_write,
        )
        self.assertTrue(d_ok.use_local_win)

        d_deny = pr.route_runners(
            cfg,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
            permission_checker=fake_read,
        )
        self.assertFalse(d_deny.use_local_win)
        self.assertEqual(d_deny.reason, "untrusted_permission:read")

    def test_check_write_collaborator_api_parsing_and_errors(self) -> None:
        ok_resp = json.dumps({"permission": "maintain"}).encode("utf-8")
        allowed, reason = pr.check_write_collaborator(
            "acme/demo-repo",
            "alice",
            "fake-token",
            opener=lambda *a, **k: _FakeResponse(ok_resp),
        )
        self.assertTrue(allowed)
        self.assertEqual(reason, "collaborator_maintain")

        ro_resp = json.dumps({"permission": "read"}).encode("utf-8")
        allowed_ro, reason_ro = pr.check_write_collaborator(
            "acme/demo-repo",
            "bob",
            "fake-token",
            opener=lambda *a, **k: _FakeResponse(ro_resp),
        )
        self.assertFalse(allowed_ro)
        self.assertEqual(reason_ro, "untrusted_permission:read")

        allowed_no_tok, reason_no_tok = pr.check_write_collaborator(
            "acme/demo-repo", "alice", ""
        )
        self.assertFalse(allowed_no_tok)
        self.assertEqual(reason_no_tok, "missing_probe_token")

    def test_allowed_push_refs_custom_and_default(self) -> None:
        cfg_reject = _make_config(event_name="push", ref="refs/heads/feature/x")
        d_reject = pr.route_runners(
            cfg_reject,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_reject.use_local_win)
        self.assertEqual(d_reject.reason, "disallowed_push_ref")

        cfg_allow = _make_config(
            event_name="push",
            ref="refs/heads/release/v1",
            allowed_push_refs=("refs/heads/main", "refs/heads/release/v1"),
        )
        d_allow = pr.route_runners(
            cfg_allow,
            fetcher=lambda *a, **k: ([WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_allow.use_local_win)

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
        self.assertEqual(decision.reason, "missing_probe_token")

    def test_api_errors_fall_back_to_cloud(self) -> None:
        def http_fail(*_args: object, **_kwargs: object) -> object:
            raise urllib.error.HTTPError(
                url="https://api.github.com/repos/acme/demo-repo/actions/runners",
                code=403,
                msg="Forbidden",
                hdrs=None,  # type: ignore[arg-type]
                fp=None,
            )

        runners, reason = pr.fetch_runners("acme/demo-repo", "fake-token", opener=http_fail)
        self.assertIsNone(runners)
        self.assertEqual(reason, "api_http_403")

        def timeout_fail(*_args: object, **_kwargs: object) -> object:
            raise TimeoutError("timed out")

        runners_t, reason_t = pr.fetch_runners(
            "acme/demo-repo", "fake-token", opener=timeout_fail
        )
        self.assertIsNone(runners_t)
        self.assertEqual(reason_t, "api_unreachable_or_timeout")

        runners_j, reason_j = pr.fetch_runners(
            "acme/demo-repo",
            "fake-token",
            opener=lambda *a, **k: _FakeResponse(b"not-json"),
        )
        self.assertIsNone(runners_j)
        self.assertEqual(reason_j, "api_invalid_json")

    def test_scope_org_uses_org_endpoint(self) -> None:
        seen_urls: list[str] = []

        def fake_opener(req: object, timeout: float = 5.0) -> _FakeResponse:
            seen_urls.append(getattr(req, "full_url"))
            payload = json.dumps(
                {"total_count": 2, "runners": [WIN_RUNNER_ONLINE, LINUX_RUNNER_ONLINE]}
            ).encode("utf-8")
            return _FakeResponse(payload)

        runners, reason = pr.fetch_runners(
            "acme/demo-repo",
            "fake-token",
            scope="org",
            org="acme-org",
            opener=fake_opener,
        )
        self.assertEqual(reason, "ok")
        assert runners is not None
        self.assertEqual(len(runners), 2)
        self.assertIn("/orgs/acme-org/actions/runners", seen_urls[0])

    def test_offline_and_busy_policies(self) -> None:
        win_offline = _runner(
            name="win-devbox",
            status="offline",
            busy=False,
            labels=["self-hosted", "windows", "x64", "local-ci"],
        )
        d_off = pr.route_runners(
            _make_config(),
            fetcher=lambda *a, **k: ([win_offline, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_off.use_local_win)
        self.assertEqual(d_off.win_reason, "offline")
        self.assertTrue(d_off.use_local_linux)

        win_busy = _runner(
            name="win-devbox",
            status="online",
            busy=True,
            labels=["self-hosted", "windows", "x64", "local-ci", "host-idle"],
        )
        d_idle = pr.route_runners(
            _make_config(busy_policy="idle_only"),
            fetcher=lambda *a, **k: ([win_busy, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_idle.use_local_win)
        self.assertEqual(d_idle.win_reason, "busy")

        d_busy = pr.route_runners(
            _make_config(busy_policy="allow_busy"),
            fetcher=lambda *a, **k: ([win_busy, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_busy.use_local_win)
        self.assertEqual(d_busy.win_reason, "online_busy_allowed")

    def test_host_idle_label_required_by_default_and_disableable(self) -> None:
        win_host_busy = _runner(
            name="win-devbox",
            status="online",
            busy=False,
            labels=["self-hosted", "windows", "x64", "local-ci"],
        )
        d_busy = pr.route_runners(
            _make_config(idle_label="host-idle"),
            fetcher=lambda *a, **k: ([win_host_busy, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertFalse(d_busy.use_local_win)
        self.assertEqual(d_busy.win_reason, "host_busy")
        self.assertTrue(d_busy.use_local_linux)

        d_disabled = pr.route_runners(
            _make_config(idle_label=""),
            fetcher=lambda *a, **k: ([win_host_busy, LINUX_RUNNER_ONLINE], "ok"),
        )
        self.assertTrue(d_disabled.use_local_win)
        self.assertNotIn("host-idle", d_disabled.win_runs_on)

    def test_two_host_pool_emits_idle_label_in_runs_on(self) -> None:
        host_a_idle = _runner(
            name="linux-host-a",
            status="online",
            busy=False,
            labels=["self-hosted", "linux", "x64", "local-ci", "host-idle"],
        )
        host_b_paused = _runner(
            name="linux-host-b",
            status="online",
            busy=False,
            labels=["self-hosted", "linux", "x64", "local-ci"],
        )
        decision = pr.route_runners(
            _make_config(idle_label="host-idle"),
            fetcher=lambda *a, **k: ([host_a_idle, host_b_paused], "ok"),
        )
        self.assertTrue(decision.use_local_linux)
        self.assertEqual(
            decision.linux_runs_on,
            ("self-hosted", "linux", "local-ci", "host-idle"),
        )
        # No duplicate when local labels already include the idle label
        decision_dup = pr.route_runners(
            _make_config(
                idle_label="host-idle",
                local_linux_labels=("self-hosted", "linux", "local-ci", "host-idle"),
            ),
            fetcher=lambda *a, **k: ([host_a_idle, host_b_paused], "ok"),
        )
        self.assertEqual(
            decision_dup.linux_runs_on,
            ("self-hosted", "linux", "local-ci", "host-idle"),
        )
        # Empty idle_label omits the constraint
        decision_no_idle = pr.route_runners(
            _make_config(idle_label=""),
            fetcher=lambda *a, **k: ([host_a_idle, host_b_paused], "ok"),
        )
        self.assertEqual(
            decision_no_idle.linux_runs_on,
            ("self-hosted", "linux", "local-ci"),
        )

    def test_scope_org_runner_group_endpoint(self) -> None:
        seen_urls: list[str] = []

        def fake_opener(req: object, timeout: float = 5.0) -> _FakeResponse:
            seen_urls.append(getattr(req, "full_url"))
            payload = json.dumps(
                {"total_count": 1, "runners": [LINUX_RUNNER_ONLINE]}
            ).encode("utf-8")
            return _FakeResponse(payload)

        runners, reason = pr.fetch_runners(
            "acme/demo-repo",
            "fake-token",
            scope="org",
            org="acme-org",
            org_runner_group_id="42",
            opener=fake_opener,
        )
        self.assertEqual(reason, "ok")
        assert runners is not None
        self.assertEqual(len(runners), 1)
        self.assertIn("/orgs/acme-org/actions/runner-groups/42/runners", seen_urls[0])

        bad_runners, bad_reason = pr.fetch_runners(
            "acme/demo-repo",
            "fake-token",
            scope="org",
            org="acme-org",
            org_runner_group_id="not-a-number",
            opener=fake_opener,
        )
        self.assertIsNone(bad_runners)
        self.assertEqual(bad_reason, "invalid_org_runner_group_id")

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
                        "acme/demo-repo",
                        "--actor",
                        "acme",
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
