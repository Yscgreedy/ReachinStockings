#!/usr/bin/env python3
"""Cross-platform, repo-agnostic Host Load Governor for GitHub Actions self-hosted runners.

Dynamically adds/removes an availability label (default: `host-idle`) on matching
self-hosted runners so CI automatically routes to local hardware only when the host
is genuinely idle (low CPU/GPU power, VRAM, temp, ample free RAM, on AC power, not
manually paused). When busy, missing core telemetry, or stopping gracefully, the
label is removed.

Failure-boundary note: graceful shutdown cleanup (`SIGINT`/`SIGTERM`) is
best-effort only. Hard crashes (`SIGKILL`), power loss, or GitHub `DELETE` API
errors can leave a stale `host-idle` label until the governor restarts and
reconciles (or GitHub marks the runner unreachable).

Stdlib only — zero third-party dependencies, zero repo/user/hardware hardcoding.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import platform
import re
import shutil
import signal
import stat
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import asdict, dataclass, field, replace
from pathlib import Path
from typing import Any, Callable, Sequence

DEFAULT_IDLE_LABEL = "host-idle"
DEFAULT_API_BASE = "https://api.github.com"
DEFAULT_PAUSE_FILE = Path.home() / ".local-ci-pause"
DISALLOWED_SHARED_MATCH_LABELS = frozenset(
    {
        "self-hosted",
        "local-ci",
        "windows",
        "linux",
        "macos",
        "x64",
        "arm64",
        "host-idle",
    }
)
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
ORG_RE = re.compile(r"^[A-Za-z0-9_.-]+$")
DURATION_RE = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*([smhd]?)\s*$", re.IGNORECASE)


@dataclass(frozen=True)
class Threshold:
    """Single hysteresis threshold.

    When direction == 'high': busy when value > busy, recovers when value < recover.
    When direction == 'low':  busy when value < busy, recovers when value > recover.
    """

    busy: float
    recover: float
    direction: str = "high"

    def is_busy(self, value: float, currently_busy: bool) -> bool:
        if self.direction == "high":
            if currently_busy:
                return value >= self.recover
            return value > self.busy
        # direction == "low" (e.g. free RAM)
        if currently_busy:
            return value <= self.recover
        return value < self.busy


@dataclass(frozen=True)
class GovernorConfig:
    poll_seconds: float = 15.0
    busy_samples: int = 2
    idle_samples: int = 4
    reconcile_seconds: float = 120.0
    idle_label: str = DEFAULT_IDLE_LABEL
    host_label: str = ""
    match_label: str = ""
    runner_ids: tuple[int, ...] = ()
    runner_names: tuple[str, ...] = ()
    scope: str = "repo"
    repository: str = ""
    org: str = ""
    api_base: str = DEFAULT_API_BASE
    timeout_seconds: float = 8.0
    require_ac_power: bool = True
    busy_processes: tuple[str, ...] = ()
    pause_file: str = str(DEFAULT_PAUSE_FILE)
    vram_used_mib: Threshold = field(default_factory=lambda: Threshold(4096.0, 3400.0, "high"))
    gpu_temp_c: Threshold = field(default_factory=lambda: Threshold(68.0, 58.0, "high"))
    gpu_power_w: Threshold = field(default_factory=lambda: Threshold(35.0, 20.0, "high"))
    cpu_power_w: Threshold = field(default_factory=lambda: Threshold(50.0, 38.0, "high"))
    cpu_temp_c: Threshold = field(default_factory=lambda: Threshold(82.0, 72.0, "high"))
    cpu_util_pct: Threshold = field(default_factory=lambda: Threshold(55.0, 35.0, "high"))
    free_ram_gb: Threshold = field(default_factory=lambda: Threshold(6.0, 8.0, "low"))


@dataclass(frozen=True)
class HostSample:
    timestamp: float
    cpu_util_pct: float | None = None
    cpu_power_w: float | None = None
    cpu_temp_c: float | None = None
    free_ram_gb: float | None = None
    total_ram_gb: float | None = None
    ac_online: bool | None = None
    gpu_temp_c: float | None = None
    gpu_power_w: float | None = None
    vram_used_mib: float | None = None
    vram_total_mib: float | None = None
    gpu_util_pct: float | None = None
    running_busy_processes: tuple[str, ...] = ()
    manual_pause_reason: str | None = None


@dataclass
class GovernorState:
    """Mutable hysteresis & debounce state across polls."""

    is_idle: bool = False
    active_reasons: dict[str, str] = field(default_factory=dict)
    consecutive_busy: int = 0
    consecutive_idle: int = 0
    last_synced_idle: bool | None = None
    last_reconcile_ts: float = 0.0
    last_verdict_reasons: tuple[str, ...] = ()


@dataclass(frozen=True)
class SampleEvaluation:
    sample_busy: bool
    immediate_busy: bool
    reasons: tuple[str, ...]
    active_rules: dict[str, str]


def parse_duration(raw: str) -> float:
    match = DURATION_RE.match(raw)
    if not match:
        raise ValueError(f"Invalid duration '{raw}'. Expected formats like '30m', '2h', '1d', '90s'.")
    amount = float(match.group(1))
    unit = (match.group(2) or "s").lower()
    scale = {"s": 1.0, "m": 60.0, "h": 3600.0, "d": 86400.0}[unit]
    return amount * scale


def read_manual_pause(pause_file: str | Path, *, now: float | None = None) -> str | None:
    path = Path(pause_file).expanduser()
    if not path.is_file():
        return None
    current_ts = time.time() if now is None else now
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return "manual_pause_file_unreadable"

    if not isinstance(data, dict):
        return "manual_pause"

    until = data.get("until")
    if until is not None:
        try:
            until_ts = float(until)
        except (TypeError, ValueError):
            until_ts = None
        if until_ts is not None and current_ts >= until_ts:
            try:
                path.unlink(missing_ok=True)
            except OSError:
                pass
            return None

    reason = str(data.get("reason") or "").strip()
    return f"manual_pause:{reason}" if reason else "manual_pause"


def write_manual_pause(
    pause_file: str | Path,
    *,
    duration_seconds: float | None = None,
    reason: str = "",
    now: float | None = None,
) -> dict[str, Any]:
    path = Path(pause_file).expanduser()
    current_ts = time.time() if now is None else now
    payload: dict[str, Any] = {
        "created_at": current_ts,
        "until": (current_ts + duration_seconds) if duration_seconds is not None else None,
        "reason": reason.strip(),
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    return payload


def clear_manual_pause(pause_file: str | Path) -> bool:
    path = Path(pause_file).expanduser()
    if path.exists():
        path.unlink()
        return True
    return False


def evaluate_sample(
    sample: HostSample,
    config: GovernorConfig,
    prev_active_rules: dict[str, str] | None = None,
) -> SampleEvaluation:
    """Pure hysteresis evaluation for a single telemetry sample."""
    prev = prev_active_rules or {}
    active: dict[str, str] = {}
    immediate = False

    if sample.manual_pause_reason:
        active["manual_pause"] = sample.manual_pause_reason
        immediate = True

    # Core host capacity/power telemetry is required: missing values fail closed.
    if sample.cpu_util_pct is None:
        active["telemetry_unavailable:cpu_util_pct"] = "missing"
        immediate = True
    if sample.free_ram_gb is None:
        active["telemetry_unavailable:free_ram_gb"] = "missing"
        immediate = True
    if config.require_ac_power:
        if sample.ac_online is None:
            active["telemetry_unavailable:ac_online"] = "missing"
            immediate = True
        elif sample.ac_online is False:
            active["on_battery"] = "ac_power_offline"
            immediate = True

    if sample.running_busy_processes:
        active["busy_process"] = ",".join(sample.running_busy_processes)
        immediate = True

    numeric_checks: tuple[tuple[str, float | None, Threshold, str], ...] = (
        ("vram_used_mib", sample.vram_used_mib, config.vram_used_mib, "MiB"),
        ("gpu_temp_c", sample.gpu_temp_c, config.gpu_temp_c, "C"),
        ("gpu_power_w", sample.gpu_power_w, config.gpu_power_w, "W"),
        ("cpu_power_w", sample.cpu_power_w, config.cpu_power_w, "W"),
        ("cpu_temp_c", sample.cpu_temp_c, config.cpu_temp_c, "C"),
        ("cpu_util_pct", sample.cpu_util_pct, config.cpu_util_pct, "%"),
        ("free_ram_gb", sample.free_ram_gb, config.free_ram_gb, "GB"),
    )

    for key, value, threshold, unit in numeric_checks:
        if value is None:
            continue
        currently_busy = key in prev
        if threshold.is_busy(value, currently_busy):
            op = ">" if threshold.direction == "high" else "<"
            active[key] = f"{value:.1f}{unit} ({op} {threshold.busy:.1f}{unit})"
            if key == "vram_used_mib" and value > threshold.busy:
                immediate = True

    reasons = tuple(f"{k}:{v}" for k, v in active.items())
    return SampleEvaluation(
        sample_busy=bool(active),
        immediate_busy=immediate,
        reasons=reasons,
        active_rules=active,
    )


def step_state(
    state: GovernorState,
    sample: HostSample,
    config: GovernorConfig,
) -> tuple[bool, bool, SampleEvaluation]:
    """Advance state machine by one sample.

    Returns (target_idle, changed, evaluation).
    """
    evaluation = evaluate_sample(sample, config, state.active_reasons)
    state.active_reasons = evaluation.active_rules
    state.last_verdict_reasons = evaluation.reasons

    was_idle = state.is_idle
    if evaluation.sample_busy:
        state.consecutive_busy += 1
        state.consecutive_idle = 0
        if evaluation.immediate_busy or state.consecutive_busy >= max(1, config.busy_samples):
            state.is_idle = False
    else:
        state.consecutive_idle += 1
        state.consecutive_busy = 0
        if state.consecutive_idle >= max(1, config.idle_samples):
            state.is_idle = True

    return state.is_idle, (state.is_idle != was_idle), evaluation


def _parse_float(raw: str) -> float | None:
    cleaned = raw.strip()
    if not cleaned or cleaned.upper() in ("N/A", "[N/A]", "NOT SUPPORTED", "[NOT SUPPORTED]"):
        return None
    try:
        return float(cleaned)
    except ValueError:
        return None


def collect_nvidia_gpu(timeout_seconds: float = 5.0) -> dict[str, float | None]:
    result: dict[str, float | None] = {
        "gpu_temp_c": None,
        "gpu_power_w": None,
        "vram_used_mib": None,
        "vram_total_mib": None,
        "gpu_util_pct": None,
    }
    if shutil.which("nvidia-smi") is None:
        return result

    cmd = [
        "nvidia-smi",
        "--query-gpu=temperature.gpu,power.draw,memory.used,memory.total,utilization.gpu",
        "--format=csv,noheader,nounits",
    ]
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout_seconds, check=False)
    except (OSError, subprocess.SubprocessError):
        return result

    if proc.returncode != 0 or not proc.stdout.strip():
        return result

    temps: list[float] = []
    powers: list[float] = []
    vram_used: list[float] = []
    vram_total: list[float] = []
    utils: list[float] = []

    for line in proc.stdout.splitlines():
        parts = [p.strip() for p in line.split(",")]
        if len(parts) < 5:
            continue
        t, p, vu, vt, u = (_parse_float(parts[i]) for i in range(5))
        if t is not None:
            temps.append(t)
        if p is not None:
            powers.append(p)
        if vu is not None:
            vram_used.append(vu)
        if vt is not None:
            vram_total.append(vt)
        if u is not None:
            utils.append(u)

    if temps:
        result["gpu_temp_c"] = max(temps)
    if powers:
        result["gpu_power_w"] = max(powers)
    if vram_used:
        result["vram_used_mib"] = max(vram_used)
    if vram_total:
        result["vram_total_mib"] = max(vram_total)
    if utils:
        result["gpu_util_pct"] = max(utils)
    return result


def collect_windows_host(
    busy_processes: tuple[str, ...] = (),
    timeout_seconds: float = 8.0,
) -> dict[str, Any]:
    ps_script = r"""
$ErrorActionPreference = 'SilentlyContinue'
$out = [ordered]@{
  cpu_util_pct = $null
  cpu_power_w  = $null
  cpu_temp_c   = $null
  free_ram_gb  = $null
  total_ram_gb = $null
  ac_online    = $null
  processes    = @()
}

# CPU utilization
$cpuCounter = Get-Counter '\Processor(_Total)\% Processor Time' -SampleInterval 1 -MaxSamples 1
if ($cpuCounter -and $cpuCounter.CounterSamples.Count -gt 0) {
  $out.cpu_util_pct = [math]::Round([double]$cpuCounter.CounterSamples[0].CookedValue, 2)
}

# Native RAPL package power (mW -> W)
$rapl = Get-Counter '\Energy Meter(*)\Power' -SampleInterval 1 -MaxSamples 1
if ($rapl -and $rapl.CounterSamples.Count -gt 0) {
  $pkgSum = 0.0
  $foundPkg = $false
  foreach ($s in $rapl.CounterSamples) {
    if ($s.InstanceName -match '^rapl_package\d*_pkg$' -or $s.InstanceName -match 'rapl_package.*pkg') {
      $pkgSum += [double]$s.CookedValue
      $foundPkg = $true
    }
  }
  if ($foundPkg) {
    $out.cpu_power_w = [math]::Round($pkgSum / 1000.0, 2)
  }
}

# RAM
$os = Get-CimInstance Win32_OperatingSystem
if ($os) {
  $out.free_ram_gb  = [math]::Round(([double]$os.FreePhysicalMemory) / 1MB, 2)
  $out.total_ram_gb = [math]::Round(([double]$os.TotalVisibleMemorySize) / 1MB, 2)
}

# AC power status
Add-Type -AssemblyName System.Windows.Forms
$ps = [System.Windows.Forms.SystemInformation]::PowerStatus
if ($ps) {
  $out.ac_online = ($ps.PowerLineStatus -eq [System.Windows.Forms.PowerLineStatus]::Online)
}

# Optional CPU temperature (gracefully null when no thermal provider is present)
foreach ($ns in @('root/LibreHardwareMonitor', 'root/OpenHardwareMonitor')) {
  $sensors = Get-CimInstance -Namespace $ns -ClassName Sensor | Where-Object {
    $_.SensorType -eq 'Temperature' -and ($_.Name -match 'CPU|Tctl|Tdie|Package')
  }
  if ($sensors) {
    $maxT = ($sensors | Measure-Object -Property Value -Maximum).Maximum
    if ($null -ne $maxT -and $maxT -gt 0 -and $maxT -lt 130) {
      $out.cpu_temp_c = [math]::Round([double]$maxT, 1)
      break
    }
  }
}
if ($null -eq $out.cpu_temp_c) {
  $tz = Get-CimInstance -Namespace 'root/wmi' -ClassName MSAcpi_ThermalZoneTemperature
  if ($tz) {
    $maxK = ($tz | Measure-Object -Property CurrentTemperature -Maximum).Maximum
    if ($null -ne $maxK) {
      $c = ($maxK / 10.0) - 273.15
      if ($c -gt 0 -and $c -lt 130) {
        $out.cpu_temp_c = [math]::Round([double]$c, 1)
      }
    }
  }
}
"""
    if busy_processes:
        ps_script += "\n$out.processes = @(Get-Process | Select-Object -ExpandProperty ProcessName -Unique)\n"
    ps_script += "\n$out | ConvertTo-Json -Compress -Depth 3\n"

    shell = shutil.which("powershell.exe") or shutil.which("pwsh")
    if not shell:
        return {}
    try:
        proc = subprocess.run(
            [shell, "-NoProfile", "-NonInteractive", "-Command", ps_script],
            capture_output=True,
            text=True,
            timeout=timeout_seconds,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return {}

    raw = proc.stdout.strip()
    if not raw:
        return {}
    try:
        return json.loads(raw)
    except json.JSONDecodeError:
        return {}


_LINUX_PREV_CPU: tuple[int, int] | None = None
_LINUX_PREV_RAPL: tuple[float, int] | None = None


def collect_linux_host(busy_processes: tuple[str, ...] = ()) -> dict[str, Any]:
    global _LINUX_PREV_CPU, _LINUX_PREV_RAPL
    out: dict[str, Any] = {
        "cpu_util_pct": None,
        "cpu_power_w": None,
        "cpu_temp_c": None,
        "free_ram_gb": None,
        "total_ram_gb": None,
        "ac_online": None,
        "processes": [],
    }
    now = time.monotonic()

    # CPU util from /proc/stat
    try:
        first = Path("/proc/stat").read_text(encoding="utf-8").splitlines()[0]
        nums = [int(x) for x in first.split()[1:]]
        idle = nums[3] + (nums[4] if len(nums) > 4 else 0)
        total = sum(nums)
        if _LINUX_PREV_CPU is not None:
            dt = total - _LINUX_PREV_CPU[0]
            di = idle - _LINUX_PREV_CPU[1]
            if dt > 0:
                out["cpu_util_pct"] = round(100.0 * (1.0 - (di / dt)), 2)
        _LINUX_PREV_CPU = (total, idle)
    except (OSError, ValueError, IndexError):
        pass

    # RAM from /proc/meminfo
    try:
        meminfo: dict[str, int] = {}
        for line in Path("/proc/meminfo").read_text(encoding="utf-8").splitlines():
            if ":" in line:
                k, v = line.split(":", 1)
                parts = v.strip().split()
                if parts:
                    meminfo[k.strip()] = int(parts[0])
        if "MemAvailable" in meminfo:
            out["free_ram_gb"] = round(meminfo["MemAvailable"] / (1024.0 * 1024.0), 2)
        if "MemTotal" in meminfo:
            out["total_ram_gb"] = round(meminfo["MemTotal"] / (1024.0 * 1024.0), 2)
    except (OSError, ValueError):
        pass

    # RAPL energy delta
    try:
        rapl_paths = sorted(Path("/sys/class/powercap").glob("intel-rapl:*/energy_uj"))
        if rapl_paths:
            energy_sum = sum(int(p.read_text(encoding="utf-8").strip()) for p in rapl_paths)
            if _LINUX_PREV_RAPL is not None:
                dt = now - _LINUX_PREV_RAPL[0]
                de = energy_sum - _LINUX_PREV_RAPL[1]
                if dt > 0 and de >= 0:
                    out["cpu_power_w"] = round((de / 1_000_000.0) / dt, 2)
            _LINUX_PREV_RAPL = (now, energy_sum)
    except (OSError, ValueError):
        pass

    # Thermal zones
    try:
        temps: list[float] = []
        for tz in Path("/sys/class/thermal").glob("thermal_zone*/temp"):
            val = float(tz.read_text(encoding="utf-8").strip())
            if val > 1000:
                val /= 1000.0
            if 0 < val < 130:
                temps.append(val)
        if temps:
            out["cpu_temp_c"] = round(max(temps), 1)
    except (OSError, ValueError):
        pass

    # AC power
    try:
        ac_files = list(Path("/sys/class/power_supply").glob("AC*/online")) + list(
            Path("/sys/class/power_supply").glob("ADP*/online")
        )
        if ac_files:
            out["ac_online"] = any(f.read_text(encoding="utf-8").strip() == "1" for f in ac_files)
    except OSError:
        pass

    if busy_processes:
        procs: list[str] = []
        for comm in Path("/proc").glob("[0-9]*/comm"):
            try:
                procs.append(comm.read_text(encoding="utf-8").strip())
            except OSError:
                continue
        out["processes"] = procs

    return out


def collect_sample(config: GovernorConfig) -> HostSample:
    system = platform.system()
    if system == "Windows":
        host = collect_windows_host(config.busy_processes, timeout_seconds=max(8.0, config.timeout_seconds))
    else:
        host = collect_linux_host(config.busy_processes)

    gpu = collect_nvidia_gpu(timeout_seconds=min(5.0, config.timeout_seconds))
    pause_reason = read_manual_pause(config.pause_file)

    matched_procs: tuple[str, ...] = ()
    if config.busy_processes:
        want = {p.strip().lower() for p in config.busy_processes if p.strip()}
        running = {str(p).strip().lower() for p in host.get("processes", []) if str(p).strip()}
        matched_procs = tuple(sorted(want & running))

    return HostSample(
        timestamp=time.time(),
        cpu_util_pct=host.get("cpu_util_pct"),
        cpu_power_w=host.get("cpu_power_w"),
        cpu_temp_c=host.get("cpu_temp_c"),
        free_ram_gb=host.get("free_ram_gb"),
        total_ram_gb=host.get("total_ram_gb"),
        ac_online=host.get("ac_online"),
        gpu_temp_c=gpu["gpu_temp_c"],
        gpu_power_w=gpu["gpu_power_w"],
        vram_used_mib=gpu["vram_used_mib"],
        vram_total_mib=gpu["vram_total_mib"],
        gpu_util_pct=gpu["gpu_util_pct"],
        running_busy_processes=matched_procs,
        manual_pause_reason=pause_reason,
    )


def detect_repo_from_git() -> str:
    try:
        proc = subprocess.run(
            ["git", "remote", "get-url", "origin"],
            capture_output=True,
            text=True,
            timeout=3.0,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return ""
    raw = proc.stdout.strip()
    m = re.search(r"github\.com[:/]([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+?)(?:\.git)?$", raw)
    return m.group(1) if m else ""


def _runners_base_endpoint(config: GovernorConfig) -> str:
    base = config.api_base.rstrip("/")
    if config.scope == "org":
        org = config.org.strip() or (
            config.repository.split("/", 1)[0] if REPO_RE.match(config.repository) else ""
        )
        if not org or not ORG_RE.match(org):
            raise ValueError(f"Invalid org '{org}' for scope=org")
        return f"{base}/orgs/{org}/actions/runners"
    repo = config.repository.strip() or detect_repo_from_git()
    if not repo or not REPO_RE.match(repo):
        raise ValueError(f"Invalid or missing repository '{repo}' for scope=repo")
    return f"{base}/repos/{repo}/actions/runners"


def _api_request(
    method: str,
    url: str,
    token: str,
    *,
    body: dict[str, Any] | None = None,
    timeout_seconds: float = 8.0,
    ignore_404: bool = False,
    opener: Callable[..., Any] | None = None,
) -> tuple[int, dict[str, Any] | None]:
    open_fn = opener or urllib.request.urlopen
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {token.strip()}",
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "hybrid-local-runner-governor/1.0",
    }
    if data is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with open_fn(req, timeout=timeout_seconds) as resp:
            status = getattr(resp, "status", 200)
            raw = resp.read()
    except urllib.error.HTTPError as exc:
        if ignore_404 and exc.code == 404:
            return 404, None
        raise
    if not raw:
        return status, None
    try:
        return status, json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        return status, None


def _runner_label_set(runner: dict[str, Any]) -> set[str]:
    result: set[str] = set()
    raw = runner.get("labels", [])
    if isinstance(raw, list):
        for entry in raw:
            if isinstance(entry, dict) and isinstance(entry.get("name"), str):
                result.add(entry["name"].strip().lower())
            elif isinstance(entry, str):
                result.add(entry.strip().lower())
    return result


def validate_config(config: GovernorConfig) -> None:
    """Validate finite numeric bounds and hysteresis ordering for all thresholds."""
    if not math.isfinite(config.poll_seconds) or config.poll_seconds <= 0:
        raise ValueError(f"poll_seconds must be finite and > 0 (got {config.poll_seconds}).")
    if not math.isfinite(config.timeout_seconds) or config.timeout_seconds <= 0:
        raise ValueError(f"timeout_seconds must be finite and > 0 (got {config.timeout_seconds}).")
    if not math.isfinite(config.reconcile_seconds) or config.reconcile_seconds < 0:
        raise ValueError(f"reconcile_seconds must be finite and >= 0 (got {config.reconcile_seconds}).")
    if config.busy_samples < 1 or config.idle_samples < 1:
        raise ValueError("busy_samples and idle_samples must be >= 1.")

    thresholds = (
        ("vram_used_mib", config.vram_used_mib, None),
        ("gpu_temp_c", config.gpu_temp_c, None),
        ("gpu_power_w", config.gpu_power_w, None),
        ("cpu_power_w", config.cpu_power_w, None),
        ("cpu_temp_c", config.cpu_temp_c, None),
        ("cpu_util_pct", config.cpu_util_pct, 100.0),
        ("free_ram_gb", config.free_ram_gb, None),
    )
    for name, th, upper in thresholds:
        if not (math.isfinite(th.busy) and math.isfinite(th.recover)):
            raise ValueError(f"Threshold '{name}' values must be finite.")
        if th.busy < 0 or th.recover < 0:
            raise ValueError(f"Threshold '{name}' values must be >= 0.")
        if upper is not None and (th.busy > upper or th.recover > upper):
            raise ValueError(f"Threshold '{name}' values must be <= {upper}.")
        if th.direction not in ("high", "low"):
            raise ValueError(f"Threshold '{name}' direction must be 'high' or 'low'.")
        if th.direction == "high" and th.recover > th.busy:
            raise ValueError(
                f"Threshold '{name}' (high): recover ({th.recover}) must be <= busy ({th.busy})."
            )
        if th.direction == "low" and th.recover < th.busy:
            raise ValueError(
                f"Threshold '{name}' (low): recover ({th.recover}) must be >= busy ({th.busy})."
            )


def validate_target_scope(config: GovernorConfig) -> None:
    """Require explicit host-scoped runner targeting; reject broad shared pool labels.

    Selector union semantics: `runner_ids`, `runner_names`, and `host_label` (or
    its legacy alias `match_label`) are combined with logical OR. Specifying both
    `host_label` and `match_label` simultaneously is rejected as ambiguous.
    """
    has_ids = any(isinstance(i, int) and i > 0 for i in config.runner_ids)
    has_names = any(n.strip() for n in config.runner_names)
    host_lbl = config.host_label.strip().lower()
    match_lbl = config.match_label.strip().lower()

    if host_lbl and match_lbl:
        raise ValueError(
            "Specify either host_label or match_label, not both (ambiguous selector)."
        )
    if host_lbl in DISALLOWED_SHARED_MATCH_LABELS:
        raise ValueError(
            f"Refusing broad shared pool label '{config.host_label}' for host_label; "
            "bind governor to explicit runner_ids, runner_names, or a unique per-host label."
        )
    if match_lbl in DISALLOWED_SHARED_MATCH_LABELS:
        raise ValueError(
            f"Refusing broad shared pool label '{config.match_label}' for match_label; "
            "bind governor to explicit runner_ids, runner_names, or a unique per-host label."
        )
    if not (has_ids or has_names or host_lbl or match_lbl):
        raise ValueError(
            "Governor must explicitly target host-specific runner_ids, runner_names, "
            "or a unique host_label (refusing unscoped selection)."
        )


def match_governed_runners(
    runners: Sequence[dict[str, Any]],
    config: GovernorConfig,
) -> list[dict[str, Any]]:
    validate_config(config)
    validate_target_scope(config)
    ids = {int(i) for i in config.runner_ids if int(i) > 0}
    names = {n.strip().lower() for n in config.runner_names if n.strip()}
    host_lbl = config.host_label.strip().lower()
    match_lbl = config.match_label.strip().lower()
    matched: list[dict[str, Any]] = []
    for r in runners:
        r_id = r.get("id")
        r_name = str(r.get("name", "")).strip().lower()
        labels = _runner_label_set(r)
        if (
            (isinstance(r_id, int) and r_id in ids)
            or (names and r_name in names)
            or (host_lbl and host_lbl in labels)
            or (match_lbl and match_lbl in labels)
        ):
            matched.append(r)
    return matched


def sync_runner_labels(
    config: GovernorConfig,
    token: str,
    target_idle: bool,
    *,
    dry_run: bool = False,
    opener: Callable[..., Any] | None = None,
) -> list[str]:
    """Ensure every governed runner has (target_idle=True) or lacks (target_idle=False) idle_label."""
    validate_config(config)
    validate_target_scope(config)
    endpoint = _runners_base_endpoint(config)
    idle_lbl = config.idle_label.strip()
    actions: list[str] = []

    if dry_run:
        verb = "ADD" if target_idle else "REMOVE"
        scope_desc = (
            config.runner_ids
            or config.runner_names
            or config.host_label
            or config.match_label
        )
        actions.append(f"[dry-run] {verb} '{idle_lbl}' on runners matching {scope_desc} at {endpoint}")
        return actions

    if not token or not token.strip():
        raise ValueError("RUNNER_GOVERNOR_TOKEN is required (or pass --dry-run).")

    _, payload = _api_request(
        "GET", f"{endpoint}?per_page=100", token, timeout_seconds=config.timeout_seconds, opener=opener
    )
    if not isinstance(payload, dict) or not isinstance(payload.get("runners"), list):
        raise RuntimeError("Unexpected response from GitHub runners API.")

    governed = match_governed_runners(payload["runners"], config)
    encoded_lbl = urllib.parse.quote(idle_lbl, safe="")

    for runner in governed:
        rid = runner.get("id")
        rname = runner.get("name", rid)
        has_label = idle_lbl.lower() in _runner_label_set(runner)
        if target_idle and not has_label:
            _api_request(
                "POST",
                f"{endpoint}/{rid}/labels",
                token,
                body={"labels": [idle_lbl]},
                timeout_seconds=config.timeout_seconds,
                opener=opener,
            )
            actions.append(f"added '{idle_lbl}' -> {rname}")
        elif not target_idle and has_label:
            _api_request(
                "DELETE",
                f"{endpoint}/{rid}/labels/{encoded_lbl}",
                token,
                timeout_seconds=config.timeout_seconds,
                ignore_404=True,
                opener=opener,
            )
            actions.append(f"removed '{idle_lbl}' <- {rname}")
    return actions


def load_config_file(path: str | Path | None) -> GovernorConfig:
    if not path:
        return GovernorConfig()
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError("Governor config JSON must be an object.")

    def _thresh(key: str, default: Threshold) -> Threshold:
        raw = data.get(key)
        if not isinstance(raw, dict):
            return default
        return Threshold(
            busy=float(raw.get("busy", default.busy)),
            recover=float(raw.get("recover", default.recover)),
            direction=str(raw.get("direction", default.direction)),
        )

    base = GovernorConfig()
    cfg = GovernorConfig(
        poll_seconds=float(data.get("poll_seconds", base.poll_seconds)),
        busy_samples=int(data.get("busy_samples", base.busy_samples)),
        idle_samples=int(data.get("idle_samples", base.idle_samples)),
        reconcile_seconds=float(data.get("reconcile_seconds", base.reconcile_seconds)),
        idle_label=str(data.get("idle_label", base.idle_label)),
        host_label=str(data.get("host_label", base.host_label)),
        match_label=str(data.get("match_label", base.match_label)),
        runner_ids=tuple(int(x) for x in data.get("runner_ids", base.runner_ids)),
        runner_names=tuple(str(x) for x in data.get("runner_names", base.runner_names)),
        scope=str(data.get("scope", base.scope)),
        repository=str(data.get("repository", base.repository)),
        org=str(data.get("org", base.org)),
        api_base=str(data.get("api_base", base.api_base)),
        timeout_seconds=float(data.get("timeout_seconds", base.timeout_seconds)),
        require_ac_power=bool(data.get("require_ac_power", base.require_ac_power)),
        busy_processes=tuple(str(x) for x in data.get("busy_processes", base.busy_processes)),
        pause_file=str(data.get("pause_file", base.pause_file)),
        vram_used_mib=_thresh("vram_used_mib", base.vram_used_mib),
        gpu_temp_c=_thresh("gpu_temp_c", base.gpu_temp_c),
        gpu_power_w=_thresh("gpu_power_w", base.gpu_power_w),
        cpu_power_w=_thresh("cpu_power_w", base.cpu_power_w),
        cpu_temp_c=_thresh("cpu_temp_c", base.cpu_temp_c),
        cpu_util_pct=_thresh("cpu_util_pct", base.cpu_util_pct),
        free_ram_gb=_thresh("free_ram_gb", base.free_ram_gb),
    )
    validate_config(cfg)
    return cfg


def _format_val(val: Any, unit: str = "") -> str:
    if val is None:
        return "n/a"
    if isinstance(val, bool):
        return "yes" if val else "no"
    if isinstance(val, float):
        return f"{val:.1f}{unit}"
    return f"{val}{unit}"


def _print_probe_report(sample: HostSample, evaluation: SampleEvaluation) -> None:
    verdict = "BUSY" if evaluation.sample_busy else "IDLE"
    print(f"=== Host Load Governor Probe ({platform.system()}) ===")
    print(f"  CPU util    : {_format_val(sample.cpu_util_pct, '%')}")
    print(f"  CPU power   : {_format_val(sample.cpu_power_w, ' W')}")
    print(f"  CPU temp    : {_format_val(sample.cpu_temp_c, ' C')}")
    print(f"  Free RAM    : {_format_val(sample.free_ram_gb, ' GB')} / {_format_val(sample.total_ram_gb, ' GB')}")
    print(f"  AC online   : {_format_val(sample.ac_online)}")
    print(f"  GPU temp    : {_format_val(sample.gpu_temp_c, ' C')}")
    print(f"  GPU power   : {_format_val(sample.gpu_power_w, ' W')}")
    print(f"  GPU util    : {_format_val(sample.gpu_util_pct, '%')}")
    print(f"  VRAM used   : {_format_val(sample.vram_used_mib, ' MiB')} / {_format_val(sample.vram_total_mib, ' MiB')}")
    print(f"  Manual pause: {sample.manual_pause_reason or 'none'}")
    print(f"  Verdict     : {verdict}" + (f" ({', '.join(evaluation.reasons)})" if evaluation.reasons else ""))
    print(
        json.dumps(
            {
                "sample": asdict(sample),
                "verdict": verdict,
                "reasons": list(evaluation.reasons),
            },
            indent=2,
        )
    )


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Generic Host Load Governor for self-hosted GitHub runners.")
    sub = parser.add_subparsers(dest="command", required=True)

    p_probe = sub.add_parser("probe", help="Collect live host sensors and print JSON verdict (no API calls).")
    p_probe.add_argument("--config", default="", help="Optional JSON config file path.")

    p_pause = sub.add_parser("pause", help="Manually mark host busy (creates pause file).")
    p_pause.add_argument("--duration", default="", help="Optional expiry duration (e.g. 30m, 2h, 1d).")
    p_pause.add_argument("--reason", default="manual", help="Short reason recorded in pause file.")
    p_pause.add_argument("--pause-file", default=str(DEFAULT_PAUSE_FILE), help="Path to pause file.")

    p_resume = sub.add_parser("resume", help="Remove manual pause file.")
    p_resume.add_argument("--pause-file", default=str(DEFAULT_PAUSE_FILE), help="Path to pause file.")

    p_status = sub.add_parser("status", help="Show manual pause state and current host probe.")
    p_status.add_argument("--config", default="", help="Optional JSON config file path.")

    p_watch = sub.add_parser("watch", help="Continuously monitor host load and sync runner idle label.")
    p_watch.add_argument("--config", default="", help="Optional JSON config file path.")
    p_watch.add_argument("--dry-run", action="store_true", help="Log intended API changes without calling GitHub.")
    p_watch.add_argument("--repository", default="", help="Override repository owner/name.")
    p_watch.add_argument("--scope", choices=("repo", "org"), default="", help="Override scope.")
    p_watch.add_argument("--org", default="", help="Override org name for --scope org.")
    p_watch.add_argument("--runner-names", default="", help="Comma-separated runner names managed by this host.")
    p_watch.add_argument("--runner-ids", default="", help="Comma-separated numeric runner IDs managed by this host.")
    p_watch.add_argument("--host-label", default="", help="Unique per-host label bound to this machine only.")
    p_watch.add_argument("--token-file", default="", help="Optional path to ACL-protected file containing governor token.")
    return parser


def load_governor_token(token_file: str = "") -> str:
    if token_file and token_file.strip():
        path = Path(token_file).expanduser()
        if os.name == "posix":
            mode = stat.S_IMODE(path.stat().st_mode)
            if mode & 0o077:
                raise PermissionError(
                    f"Governor token file '{path}' is too permissive ({oct(mode)}); run 'chmod 600' first."
                )
        return path.read_text(encoding="utf-8").strip()
    return os.environ.get("RUNNER_GOVERNOR_TOKEN", "").strip()


def _parse_csv_names(raw: str) -> tuple[str, ...]:
    return tuple(part.strip() for part in raw.split(",") if part.strip())


def _parse_csv_ids(raw: str) -> tuple[int, ...]:
    items: list[int] = []
    for part in raw.split(","):
        cleaned = part.strip()
        if not cleaned:
            continue
        if not cleaned.isdigit() or int(cleaned) <= 0:
            raise ValueError(f"Invalid runner ID '{cleaned}'; expected positive integers.")
        items.append(int(cleaned))
    return tuple(items)


def _apply_watch_overrides(
    config: GovernorConfig,
    *,
    repository: str = "",
    scope: str = "",
    org: str = "",
    runner_names: tuple[str, ...] = (),
    runner_ids: tuple[int, ...] = (),
    host_label: str = "",
) -> GovernorConfig:
    overrides: dict[str, Any] = {}
    if repository:
        overrides["repository"] = repository
    if scope:
        overrides["scope"] = scope
    if org:
        overrides["org"] = org
    if runner_names:
        overrides["runner_names"] = runner_names
    if runner_ids:
        overrides["runner_ids"] = runner_ids
    if host_label:
        overrides["host_label"] = host_label
    return replace(config, **overrides) if overrides else config


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if args.command == "pause":
        dur = parse_duration(args.duration) if args.duration else None
        payload = write_manual_pause(args.pause_file, duration_seconds=dur, reason=args.reason)
        print(json.dumps({"paused": True, "pause_file": args.pause_file, **payload}, indent=2))
        return 0

    if args.command == "resume":
        removed = clear_manual_pause(args.pause_file)
        print(json.dumps({"resumed": True, "removed_file": removed, "pause_file": args.pause_file}))
        return 0

    config = load_config_file(getattr(args, "config", "") or None)
    if args.command in ("probe", "status"):
        sample = collect_sample(config)
        evaluation = evaluate_sample(sample, config)
        _print_probe_report(sample, evaluation)
        return 0

    # watch mode
    config = _apply_watch_overrides(
        config,
        repository=args.repository,
        scope=args.scope,
        org=args.org,
        runner_names=_parse_csv_names(args.runner_names),
        runner_ids=_parse_csv_ids(args.runner_ids),
        host_label=args.host_label.strip(),
    )
    validate_config(config)
    validate_target_scope(config)

    token = load_governor_token(args.token_file)
    state = GovernorState()
    stop_flag = {"stop": False}

    def _handle_stop(_signum: int, _frame: Any) -> None:
        stop_flag["stop"] = True

    signal.signal(signal.SIGINT, _handle_stop)
    if hasattr(signal, "SIGTERM"):
        signal.signal(signal.SIGTERM, _handle_stop)

    print(
        f"[governor] Starting watch: poll={config.poll_seconds}s "
        f"busy_samples={config.busy_samples} idle_samples={config.idle_samples} "
        f"idle_label='{config.idle_label}' dry_run={args.dry_run}"
    )
    try:
        while not stop_flag["stop"]:
            now = time.monotonic()
            sample = collect_sample(config)
            target_idle, changed, evaluation = step_state(state, sample, config)
            needs_reconcile = (
                state.last_synced_idle is None
                or (now - state.last_reconcile_ts) >= config.reconcile_seconds
            )
            if changed or needs_reconcile or state.last_synced_idle != target_idle:
                try:
                    actions = sync_runner_labels(config, token, target_idle, dry_run=args.dry_run)
                    state.last_synced_idle = target_idle
                    state.last_reconcile_ts = now
                    status_tag = "IDLE" if target_idle else "BUSY"
                    reason_str = f" ({', '.join(evaluation.reasons)})" if evaluation.reasons else ""
                    print(f"[governor] {status_tag}{reason_str} | actions={actions}", flush=True)
                except Exception as exc:
                    print(f"[governor] Sync warning (will retry next poll): {exc}", file=sys.stderr, flush=True)
            # Sleep in small increments for responsive shutdown
            deadline = time.monotonic() + max(0.5, config.poll_seconds)
            while not stop_flag["stop"] and time.monotonic() < deadline:
                time.sleep(0.5)
    finally:
        # Fail closed on graceful shutdown: remove host-idle label
        if not args.dry_run and token:
            try:
                actions = sync_runner_labels(config, token, False, dry_run=False)
                print(f"[governor] Shutdown fail-closed cleanup: {actions}", flush=True)
            except Exception as exc:
                print(f"[governor] Shutdown cleanup warning: {exc}", file=sys.stderr, flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
