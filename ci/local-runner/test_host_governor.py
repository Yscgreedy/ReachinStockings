"""Unit tests for ci/local-runner/host_governor.py."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import host_governor as hg  # noqa: E402


def _idle_sample(**overrides: object) -> hg.HostSample:
    defaults: dict[str, object] = {
        "timestamp": 1000.0,
        "cpu_util_pct": 5.0,
        "cpu_power_w": 25.0,
        "cpu_temp_c": 60.0,
        "free_ram_gb": 16.0,
        "total_ram_gb": 32.0,
        "ac_online": True,
        "gpu_temp_c": 46.0,
        "gpu_power_w": 9.0,
        "vram_used_mib": 2100.0,
        "vram_total_mib": 8188.0,
        "gpu_util_pct": 12.0,
        "running_busy_processes": (),
        "manual_pause_reason": None,
    }
    defaults.update(overrides)
    return hg.HostSample(**defaults)  # type: ignore[arg-type]


class _FakeResponse:
    def __init__(self, body: bytes = b"", status: int = 200) -> None:
        self._body = body
        self.status = status

    def read(self) -> bytes:
        return self._body

    def __enter__(self) -> "_FakeResponse":
        return self

    def __exit__(self, *args: object) -> bool:
        return False


class HostGovernorTests(unittest.TestCase):
    def test_idle_sample_passes(self) -> None:
        cfg = hg.GovernorConfig()
        ev = hg.evaluate_sample(_idle_sample(), cfg)
        self.assertFalse(ev.sample_busy)
        self.assertFalse(ev.immediate_busy)
        self.assertEqual(ev.reasons, ())

    def test_each_individual_busy_rule(self) -> None:
        cfg = hg.GovernorConfig(busy_processes=("blender",))
        cases = [
            ("vram_used_mib", {"vram_used_mib": 4200.0}, True),
            ("gpu_temp_c", {"gpu_temp_c": 70.0}, False),
            ("gpu_power_w", {"gpu_power_w": 40.0}, False),
            ("cpu_power_w", {"cpu_power_w": 55.0}, False),
            ("cpu_temp_c", {"cpu_temp_c": 85.0}, False),
            ("cpu_util_pct", {"cpu_util_pct": 60.0}, False),
            ("free_ram_gb", {"free_ram_gb": 5.5}, False),
            ("on_battery", {"ac_online": False}, True),
            ("busy_process", {"running_busy_processes": ("blender",)}, True),
            ("manual_pause", {"manual_pause_reason": "manual_pause:gaming"}, True),
        ]
        for rule_name, override, expect_immediate in cases:
            with self.subTest(rule=rule_name):
                ev = hg.evaluate_sample(_idle_sample(**override), cfg)
                self.assertTrue(ev.sample_busy)
                self.assertIn(rule_name, ev.active_rules)
                self.assertEqual(ev.immediate_busy, expect_immediate)

    def test_missing_required_telemetry_fails_closed_unavailable(self) -> None:
        cfg = hg.GovernorConfig(idle_samples=4)
        sample = hg.HostSample(
            timestamp=1000.0,
            cpu_util_pct=None,
            cpu_power_w=None,
            cpu_temp_c=None,
            free_ram_gb=None,
            ac_online=None,
            gpu_temp_c=None,
            gpu_power_w=None,
            vram_used_mib=None,
        )
        ev = hg.evaluate_sample(sample, cfg)
        self.assertTrue(ev.sample_busy)
        self.assertTrue(ev.immediate_busy)
        self.assertIn("telemetry_unavailable:cpu_util_pct", ev.active_rules)
        self.assertIn("telemetry_unavailable:free_ram_gb", ev.active_rules)
        self.assertIn("telemetry_unavailable:ac_online", ev.active_rules)

        state = hg.GovernorState()
        results = [hg.step_state(state, sample, cfg)[0] for _ in range(4)]
        self.assertEqual(results, [False, False, False, False])

    def test_optional_sensors_may_be_missing_when_core_telemetry_present(self) -> None:
        cfg = hg.GovernorConfig(require_ac_power=True)
        sample = hg.HostSample(
            timestamp=1000.0,
            cpu_util_pct=12.0,
            cpu_power_w=None,
            cpu_temp_c=None,
            free_ram_gb=16.0,
            ac_online=True,
            gpu_temp_c=None,
            gpu_power_w=None,
            vram_used_mib=None,
        )
        ev = hg.evaluate_sample(sample, cfg)
        self.assertFalse(ev.sample_busy)
        self.assertEqual(ev.reasons, ())

        cfg_no_ac = hg.GovernorConfig(require_ac_power=False)
        sample_no_ac = hg.HostSample(
            timestamp=1000.0,
            cpu_util_pct=12.0,
            free_ram_gb=16.0,
            ac_online=None,
        )
        self.assertFalse(hg.evaluate_sample(sample_no_ac, cfg_no_ac).sample_busy)

    def test_hysteresis_band_prevents_flapping(self) -> None:
        cfg = hg.GovernorConfig()
        # Trigger cpu_power_w busy (>50W)
        ev1 = hg.evaluate_sample(_idle_sample(cpu_power_w=55.0), cfg)
        self.assertTrue(ev1.sample_busy)
        # Drop to 44W (inside hysteresis band 38..50W): MUST remain busy
        ev2 = hg.evaluate_sample(_idle_sample(cpu_power_w=44.0), cfg, ev1.active_rules)
        self.assertTrue(ev2.sample_busy)
        self.assertIn("cpu_power_w", ev2.active_rules)
        # Drop below recover (37W): recovers to idle
        ev3 = hg.evaluate_sample(_idle_sample(cpu_power_w=37.0), cfg, ev2.active_rules)
        self.assertFalse(ev3.sample_busy)

        # Low-direction hysteresis for free_ram_gb (<6.0 busy, >8.0 recover)
        r1 = hg.evaluate_sample(_idle_sample(free_ram_gb=5.0), cfg)
        self.assertTrue(r1.sample_busy)
        r2 = hg.evaluate_sample(_idle_sample(free_ram_gb=7.0), cfg, r1.active_rules)
        self.assertTrue(r2.sample_busy)
        r3 = hg.evaluate_sample(_idle_sample(free_ram_gb=8.5), cfg, r2.active_rules)
        self.assertFalse(r3.sample_busy)

    def test_consecutive_sample_debounce_and_immediate_override(self) -> None:
        cfg = hg.GovernorConfig(busy_samples=2, idle_samples=4)
        st = hg.GovernorState()
        # Requires 4 consecutive idle samples to become idle
        for i in range(3):
            idle, changed, _ = hg.step_state(st, _idle_sample(), cfg)
            self.assertFalse(idle, f"sample {i+1}")
            self.assertFalse(changed)
        idle, changed, _ = hg.step_state(st, _idle_sample(), cfg)
        self.assertTrue(idle)
        self.assertTrue(changed)

        # Single non-immediate busy sample stays idle (debounce busy_samples=2)
        idle, changed, _ = hg.step_state(st, _idle_sample(cpu_util_pct=70.0), cfg)
        self.assertTrue(idle)
        self.assertFalse(changed)
        # Second busy sample transitions to busy
        idle, changed, _ = hg.step_state(st, _idle_sample(cpu_util_pct=70.0), cfg)
        self.assertFalse(idle)
        self.assertTrue(changed)

        # Recover to idle, then test immediate VRAM override
        for _ in range(4):
            hg.step_state(st, _idle_sample(), cfg)
        self.assertTrue(st.is_idle)
        idle, changed, _ = hg.step_state(st, _idle_sample(vram_used_mib=5000.0), cfg)
        self.assertFalse(idle)
        self.assertTrue(changed)

    def test_manual_pause_write_read_expiry_and_clear(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            pf = Path(tmp) / "pause.json"
            hg.write_manual_pause(pf, duration_seconds=60.0, reason="gaming", now=1000.0)
            self.assertEqual(hg.read_manual_pause(pf, now=1030.0), "manual_pause:gaming")
            # After expiry, returns None and cleans up file
            self.assertIsNone(hg.read_manual_pause(pf, now=1061.0))
            self.assertFalse(pf.exists())
            # Clear returns False when absent, True when removed
            self.assertFalse(hg.clear_manual_pause(pf))
            hg.write_manual_pause(pf, reason="meeting", now=2000.0)
            self.assertTrue(hg.clear_manual_pause(pf))

    def test_parse_duration(self) -> None:
        self.assertEqual(hg.parse_duration("30s"), 30.0)
        self.assertEqual(hg.parse_duration("15m"), 900.0)
        self.assertEqual(hg.parse_duration("2h"), 7200.0)
        self.assertEqual(hg.parse_duration("1d"), 86400.0)
        with self.assertRaises(ValueError):
            hg.parse_duration("abc")

    def test_governor_scope_rejects_broad_pool_and_isolates_host(self) -> None:
        three_hosts = [
            {"id": 10, "name": "host-a-win", "labels": [{"name": "self-hosted"}, {"name": "local-ci"}, {"name": "host-a"}]},
            {"id": 20, "name": "host-b-win", "labels": [{"name": "self-hosted"}, {"name": "local-ci"}, {"name": "host-b"}]},
            {"id": 30, "name": "host-c-linux", "labels": [{"name": "self-hosted"}, {"name": "local-ci"}, {"name": "host-c"}]},
        ]
        # Empty scope rejected
        with self.assertRaises(ValueError):
            hg.match_governed_runners(three_hosts, hg.GovernorConfig())
        # Broad shared pool labels rejected
        for bad_lbl in ("local-ci", "self-hosted", "windows", "linux"):
            with self.assertRaises(ValueError):
                hg.match_governed_runners(three_hosts, hg.GovernorConfig(match_label=bad_lbl))
            with self.assertRaises(ValueError):
                hg.match_governed_runners(three_hosts, hg.GovernorConfig(host_label=bad_lbl))
        # Explicit runner_names / runner_ids / unique host_label isolate only host A
        by_name = hg.match_governed_runners(three_hosts, hg.GovernorConfig(runner_names=("host-a-win",)))
        self.assertEqual([r["name"] for r in by_name], ["host-a-win"])
        by_id = hg.match_governed_runners(three_hosts, hg.GovernorConfig(runner_ids=(10,)))
        self.assertEqual([r["id"] for r in by_id], [10])
        by_host_lbl = hg.match_governed_runners(three_hosts, hg.GovernorConfig(host_label="host-a"))
        self.assertEqual([r["name"] for r in by_host_lbl], ["host-a-win"])

    def test_sync_runner_labels_add_remove_multi_and_ignore_404(self) -> None:
        cfg = hg.GovernorConfig(
            repository="acme/demo-repo",
            runner_names=("win-devbox", "linux-devbox"),
            idle_label="host-idle",
        )
        calls: list[tuple[str, str]] = []

        def fake_opener(req: object, timeout: float = 8.0) -> _FakeResponse:
            method = getattr(req, "get_method")()
            url = getattr(req, "full_url")
            calls.append((method, url))
            if method == "GET":
                payload = {
                    "runners": [
                        {
                            "id": 10,
                            "name": "win-devbox",
                            "labels": [{"name": "self-hosted"}, {"name": "local-ci"}],
                        },
                        {
                            "id": 20,
                            "name": "linux-devbox",
                            "labels": [{"name": "self-hosted"}, {"name": "local-ci"}, {"name": "host-idle"}],
                        },
                        {
                            "id": 30,
                            "name": "unrelated-runner",
                            "labels": [{"name": "self-hosted"}, {"name": "other"}],
                        },
                    ]
                }
                return _FakeResponse(json.dumps(payload).encode("utf-8"))
            if method == "DELETE":
                raise urllib.error.HTTPError(url, 404, "Not Found", None, None)  # type: ignore[arg-type]
            return _FakeResponse(b"{}", 200)

        # Target idle: should ADD only to win-devbox (id=10), ignore unrelated (id=30)
        add_actions = hg.sync_runner_labels(cfg, "tok", True, opener=fake_opener)
        self.assertEqual(add_actions, ["added 'host-idle' -> win-devbox"])
        self.assertTrue(any(m == "POST" and "/runners/10/labels" in u for m, u in calls))

        calls.clear()
        # Target busy: should DELETE only from linux-devbox (id=20), 404 ignored cleanly
        rem_actions = hg.sync_runner_labels(cfg, "tok", False, opener=fake_opener)
        self.assertEqual(rem_actions, ["removed 'host-idle' <- linux-devbox"])
        self.assertTrue(any(m == "DELETE" and "/runners/20/labels/host-idle" in u for m, u in calls))

    def test_sync_runner_labels_dry_run_skips_api(self) -> None:
        cfg = hg.GovernorConfig(repository="acme/demo-repo", runner_names=("win-devbox",))
        actions = hg.sync_runner_labels(cfg, "", True, dry_run=True)
        self.assertEqual(len(actions), 1)
        self.assertIn("[dry-run] ADD 'host-idle'", actions[0])

    def test_load_token_from_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tok_file = Path(tmp) / "governor.token"
            tok_file.write_text("  fake-governor-token-value \n", encoding="utf-8")
            try:
                tok_file.chmod(0o600)
            except OSError:
                pass
            self.assertEqual(hg.load_governor_token(str(tok_file)), "fake-governor-token-value")

    def test_load_token_from_file_rejects_world_readable_on_posix(self) -> None:
        import os

        if os.name != "posix":
            self.skipTest("POSIX mode check applies only on POSIX hosts")
        with tempfile.TemporaryDirectory() as tmp:
            tok_file = Path(tmp) / "governor.token"
            tok_file.write_text("fake-token\n", encoding="utf-8")
            tok_file.chmod(0o644)
            with self.assertRaises(PermissionError):
                hg.load_governor_token(str(tok_file))

    def test_validate_config_finite_ranges_and_selector_union(self) -> None:
        hg.validate_config(hg.GovernorConfig())
        with self.assertRaises(ValueError):
            hg.validate_config(hg.GovernorConfig(poll_seconds=float("nan")))
        with self.assertRaises(ValueError):
            hg.validate_config(hg.GovernorConfig(poll_seconds=0.0))
        with self.assertRaises(ValueError):
            hg.validate_config(hg.GovernorConfig(cpu_util_pct=hg.Threshold(120.0, 50.0, "high")))
        with self.assertRaises(ValueError):
            hg.validate_config(hg.GovernorConfig(cpu_power_w=hg.Threshold(40.0, 50.0, "high")))
        with self.assertRaises(ValueError):
            hg.validate_config(hg.GovernorConfig(free_ram_gb=hg.Threshold(8.0, 6.0, "low")))
        # Ambiguous host_label + match_label rejected
        with self.assertRaises(ValueError):
            hg.validate_target_scope(hg.GovernorConfig(host_label="host-a", match_label="custom-a"))
        # Explicit union (OR) of runner_ids + runner_names + host_label
        pool = [
            {"id": 10, "name": "host-a-win", "labels": [{"name": "self-hosted"}, {"name": "local-ci"}]},
            {"id": 20, "name": "host-a-linux", "labels": [{"name": "self-hosted"}, {"name": "local-ci"}]},
            {"id": 30, "name": "host-a-gpu", "labels": [{"name": "self-hosted"}, {"name": "host-a"}]},
            {"id": 40, "name": "host-b-win", "labels": [{"name": "self-hosted"}, {"name": "local-ci"}]},
        ]
        matched = hg.match_governed_runners(
            pool,
            hg.GovernorConfig(runner_ids=(10,), runner_names=("host-a-linux",), host_label="host-a"),
        )
        self.assertEqual([r["id"] for r in matched], [10, 20, 30])

    def test_load_config_file_overrides(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "gov.json"
            p.write_text(
                json.dumps(
                    {
                        "poll_seconds": 10,
                        "idle_label": "machine-free",
                        "cpu_power_w": {"busy": 60, "recover": 42, "direction": "high"},
                    }
                ),
                encoding="utf-8",
            )
            cfg = hg.load_config_file(p)
            self.assertEqual(cfg.poll_seconds, 10.0)
            self.assertEqual(cfg.idle_label, "machine-free")
            self.assertEqual(cfg.cpu_power_w.busy, 60.0)
            self.assertEqual(cfg.cpu_power_w.recover, 42.0)

    def test_apply_watch_overrides_preserves_threshold_objects(self) -> None:
        base = hg.GovernorConfig()
        cfg = hg._apply_watch_overrides(
            base,
            repository="acme/demo-repo",
            scope="repo",
            org="",
        )
        self.assertEqual(cfg.repository, "acme/demo-repo")
        self.assertEqual(cfg.scope, "repo")
        self.assertIsInstance(cfg.vram_used_mib, hg.Threshold)
        self.assertIsInstance(cfg.cpu_power_w, hg.Threshold)
        ev = hg.evaluate_sample(_idle_sample(), cfg)
        self.assertFalse(ev.sample_busy)


if __name__ == "__main__":
    unittest.main()
