#!/usr/bin/env python3
"""Fail-closed, repo-agnostic hybrid GitHub Actions runner router.

Routes trusted same-repository jobs to online local self-hosted runners and
cleanly falls back to GitHub-hosted cloud runners when:
- the event is untrusted (e.g. external fork PR, non-allowed push ref, unknown event),
- the actor is not trusted under the configured --trust-mode,
- optional label gating is enabled and the required label is absent,
- RUNNER_PROBE_TOKEN is missing, or
- the GitHub API errors, times out, returns invalid JSON, or shows no eligible
  online runner (respecting the configured --busy-policy).

Routing is a point-in-time snapshot, NOT an atomic reservation: if a host loses
its idle label or goes offline between this probe and job pickup, GitHub Actions
does not automatically re-route to cloud mid-flight. Runner labels and PR labels
are scheduling selectors only, never a permission or security boundary.

When --scope org is used, probing requires org-level `Self-hosted runners:
Read-only` permission and `GET /orgs/{org}/actions/runners` does NOT filter by
repository runner-group ACLs unless scoped via --org-runner-group-id or unique
per-group labels.

Stdlib only — zero third-party dependencies, zero repo-specific hardcoding.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Sequence

DEFAULT_ALLOW_ACTORS: tuple[str, ...] = ()
DEFAULT_TRUST_MODE = "owner_or_allowlist"
TRUST_MODES = ("allowlist", "owner_or_allowlist", "write_collaborator")
SCOPES = ("repo", "org")
DEFAULT_ALLOWED_PUSH_REFS = ("refs/heads/main",)
DEFAULT_CLOUD_WIN = ("windows-latest",)
DEFAULT_CLOUD_LINUX = ("ubuntu-24.04",)
DEFAULT_LOCAL_WIN_LABELS = ("self-hosted", "windows", "local-ci")
DEFAULT_LOCAL_LINUX_LABELS = ("self-hosted", "linux", "local-ci")
DEFAULT_IDLE_LABEL = "host-idle"
DEFAULT_API_BASE = "https://api.github.com"
DEFAULT_TIMEOUT_SECONDS = 5.0
DEFAULT_BUSY_POLICY = "idle_only"
WRITE_PERMISSIONS = frozenset({"admin", "maintain", "write"})
MAX_API_PAGES = 3

REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
ORG_RE = re.compile(r"^[A-Za-z0-9_.-]+$")


@dataclass(frozen=True)
class RouterConfig:
    event_name: str
    repository: str
    head_repo: str
    actor: str
    ref: str
    pr_labels: tuple[str, ...]
    allow_actors: tuple[str, ...]
    trust_mode: str = DEFAULT_TRUST_MODE
    scope: str = "repo"
    org: str = ""
    org_runner_group_id: str = ""
    allowed_push_refs: tuple[str, ...] = DEFAULT_ALLOWED_PUSH_REFS
    require_label: str | None = None
    cloud_win: tuple[str, ...] = DEFAULT_CLOUD_WIN
    cloud_linux: tuple[str, ...] = DEFAULT_CLOUD_LINUX
    local_win_labels: tuple[str, ...] = DEFAULT_LOCAL_WIN_LABELS
    local_linux_labels: tuple[str, ...] = DEFAULT_LOCAL_LINUX_LABELS
    idle_label: str = DEFAULT_IDLE_LABEL
    busy_policy: str = DEFAULT_BUSY_POLICY
    token: str = ""
    api_base: str = DEFAULT_API_BASE
    timeout_seconds: float = DEFAULT_TIMEOUT_SECONDS


@dataclass(frozen=True)
class RouteDecision:
    win_runs_on: tuple[str, ...]
    linux_runs_on: tuple[str, ...]
    use_local_win: bool
    use_local_linux: bool
    reason: str
    gate_passed: bool
    win_reason: str
    linux_reason: str

    def to_output_dict(self) -> dict[str, str]:
        return {
            "win_runs_on": json.dumps(list(self.win_runs_on), separators=(",", ":")),
            "linux_runs_on": json.dumps(list(self.linux_runs_on), separators=(",", ":")),
            "use_local_win": "true" if self.use_local_win else "false",
            "use_local_linux": "true" if self.use_local_linux else "false",
            "reason": self.reason,
        }

    def to_json_dict(self) -> dict[str, Any]:
        return {
            "win_runs_on": list(self.win_runs_on),
            "linux_runs_on": list(self.linux_runs_on),
            "use_local_win": self.use_local_win,
            "use_local_linux": self.use_local_linux,
            "reason": self.reason,
            "gate_passed": self.gate_passed,
            "win_reason": self.win_reason,
            "linux_reason": self.linux_reason,
        }


def _parse_csv(raw: str) -> tuple[str, ...]:
    items = [part.strip() for part in raw.split(",")]
    return tuple(item for item in items if item)


def _parse_labels(csv_raw: str, json_raw: str) -> tuple[str, ...]:
    labels: list[str] = []
    if csv_raw:
        labels.extend(_parse_csv(csv_raw))
    if json_raw and json_raw.strip():
        try:
            parsed = json.loads(json_raw)
        except json.JSONDecodeError:
            parsed = None
        if isinstance(parsed, list):
            for entry in parsed:
                if isinstance(entry, str) and entry.strip():
                    labels.append(entry.strip())
                elif isinstance(entry, dict):
                    name = entry.get("name")
                    if isinstance(name, str) and name.strip():
                        labels.append(name.strip())
    seen: set[str] = set()
    unique: list[str] = []
    for label in labels:
        key = label.lower()
        if key not in seen:
            seen.add(key)
            unique.append(label)
    return tuple(unique)


def _cloud_decision(config: RouterConfig, reason: str, *, gate_passed: bool = False) -> RouteDecision:
    return RouteDecision(
        win_runs_on=config.cloud_win,
        linux_runs_on=config.cloud_linux,
        use_local_win=False,
        use_local_linux=False,
        reason=reason,
        gate_passed=gate_passed,
        win_reason=reason,
        linux_reason=reason,
    )


def _github_get_json(
    url: str,
    token: str,
    *,
    timeout_seconds: float,
    opener: Callable[..., Any] | None = None,
) -> tuple[dict[str, Any] | None, str]:
    open_fn = opener or urllib.request.urlopen
    req = urllib.request.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token.strip()}",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "hybrid-local-runner-probe/1.0",
        },
        method="GET",
    )
    try:
        with open_fn(req, timeout=timeout_seconds) as resp:
            raw = resp.read()
    except urllib.error.HTTPError as exc:
        return None, f"api_http_{exc.code}"
    except (TimeoutError, urllib.error.URLError, OSError):
        return None, "api_unreachable_or_timeout"

    try:
        payload = json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        return None, "api_invalid_json"

    if not isinstance(payload, dict):
        return None, "api_unexpected_payload"
    return payload, "ok"


def check_write_collaborator(
    repository: str,
    actor: str,
    token: str,
    *,
    api_base: str = DEFAULT_API_BASE,
    timeout_seconds: float = DEFAULT_TIMEOUT_SECONDS,
    opener: Callable[..., Any] | None = None,
) -> tuple[bool, str]:
    """Return (allowed, reason) by checking GitHub collaborator permission API."""
    if not token or not token.strip():
        return False, "missing_probe_token"
    if not repository or not REPO_RE.match(repository):
        return False, "invalid_repository"
    if not actor or not actor.strip():
        return False, "missing_actor"

    encoded_actor = urllib.parse.quote(actor.strip(), safe="")
    url = f"{api_base.rstrip('/')}/repos/{repository}/collaborators/{encoded_actor}/permission"
    payload, reason = _github_get_json(
        url, token, timeout_seconds=timeout_seconds, opener=opener
    )
    if payload is None:
        return False, reason

    permission = str(payload.get("permission", "")).strip().lower()
    if permission in WRITE_PERMISSIONS:
        return True, f"collaborator_{permission}"
    if not permission:
        return False, "collaborator_permission_missing"
    return False, f"untrusted_permission:{permission}"


def evaluate_security_gate(
    config: RouterConfig,
    *,
    permission_checker: Callable[..., tuple[bool, str]] = check_write_collaborator,
) -> tuple[bool, str]:
    """Return (allowed, reason). Strictly fail-closed."""
    event = config.event_name.strip()
    repo = config.repository.strip()
    head_repo = config.head_repo.strip()
    actor = config.actor.strip()
    ref = config.ref.strip()
    trust_mode = config.trust_mode.strip()

    if not event:
        return False, "missing_event_name"
    if not repo or not REPO_RE.match(repo):
        return False, "invalid_repository"
    if trust_mode not in TRUST_MODES:
        return False, f"invalid_trust_mode:{trust_mode}"

    # 1. Trusted event check
    if event == "push":
        allowed_refs = {r.strip() for r in config.allowed_push_refs if r.strip()}
        if not allowed_refs or ref not in allowed_refs:
            return False, "disallowed_push_ref"
    elif event in ("merge_group", "workflow_dispatch"):
        pass
    elif event == "pull_request":
        if not head_repo:
            return False, "missing_head_repo"
        if head_repo.lower() != repo.lower():
            return False, "external_fork_pr"
    else:
        return False, f"unsupported_event:{event}"

    # 2. Optional opt-in label gate (enforced on pull_request events)
    if config.require_label:
        required = config.require_label.strip().lower()
        if required and event == "pull_request":
            present = {lbl.strip().lower() for lbl in config.pr_labels if lbl.strip()}
            if required not in present:
                return False, f"missing_required_label:{config.require_label.strip()}"

    # 3. Actor trust check (zero hardcoded usernames)
    if not actor:
        return False, "missing_actor"

    allowlist = {item.strip().lower() for item in config.allow_actors if item.strip()}
    if trust_mode == "allowlist":
        if not allowlist:
            return False, "empty_allowlist"
        if actor.lower() not in allowlist:
            return False, f"untrusted_actor:{actor}"
    elif trust_mode == "owner_or_allowlist":
        effective = allowlist if allowlist else {repo.split("/", 1)[0].lower()}
        if actor.lower() not in effective:
            return False, f"untrusted_actor:{actor}"
    elif trust_mode == "write_collaborator":
        allowed, perm_reason = permission_checker(
            repo,
            actor,
            config.token,
            api_base=config.api_base,
            timeout_seconds=config.timeout_seconds,
        )
        if not allowed:
            return False, perm_reason

    return True, "gate_passed"


def fetch_runners(
    repository: str,
    token: str,
    *,
    scope: str = "repo",
    org: str = "",
    org_runner_group_id: str = "",
    api_base: str = DEFAULT_API_BASE,
    timeout_seconds: float = DEFAULT_TIMEOUT_SECONDS,
    opener: Callable[..., Any] | None = None,
) -> tuple[list[dict[str, Any]] | None, str]:
    """Fetch self-hosted runners from GitHub REST API (repo or org scope).

    In org scope, optionally narrows the query to a specific runner group via
    `org_runner_group_id` (`/orgs/{org}/actions/runner-groups/{id}/runners`).
    Returns (runners, status_reason). On any error, returns (None, reason).
    """
    if not token or not token.strip():
        return None, "missing_probe_token"
    if scope not in SCOPES:
        return None, f"invalid_scope:{scope}"

    base = api_base.rstrip("/")
    if scope == "repo":
        if not repository or not REPO_RE.match(repository):
            return None, "invalid_repository"
        endpoint = f"{base}/repos/{repository}/actions/runners"
    else:
        target_org = org.strip() or (repository.split("/", 1)[0] if REPO_RE.match(repository) else "")
        if not target_org or not ORG_RE.match(target_org):
            return None, "invalid_org"
        group_id = org_runner_group_id.strip()
        if group_id:
            if not group_id.isdigit():
                return None, "invalid_org_runner_group_id"
            endpoint = f"{base}/orgs/{target_org}/actions/runner-groups/{group_id}/runners"
        else:
            endpoint = f"{base}/orgs/{target_org}/actions/runners"

    runners: list[dict[str, Any]] = []
    for page in range(1, MAX_API_PAGES + 1):
        url = f"{endpoint}?per_page=100&page={page}"
        payload, reason = _github_get_json(
            url, token, timeout_seconds=timeout_seconds, opener=opener
        )
        if payload is None:
            return None, reason
        if not isinstance(payload.get("runners"), list):
            return None, "api_unexpected_payload"

        page_items = [item for item in payload["runners"] if isinstance(item, dict)]
        runners.extend(page_items)

        total = payload.get("total_count")
        if len(page_items) < 100 or (isinstance(total, int) and len(runners) >= total):
            break

    return runners, "ok"


def _runner_label_set(runner: dict[str, Any]) -> set[str]:
    raw_labels = runner.get("labels", [])
    result: set[str] = set()
    if isinstance(raw_labels, list):
        for entry in raw_labels:
            if isinstance(entry, str) and entry.strip():
                result.add(entry.strip().lower())
            elif isinstance(entry, dict):
                name = entry.get("name")
                if isinstance(name, str) and name.strip():
                    result.add(name.strip().lower())
    return result


def select_target(
    runners: Sequence[dict[str, Any]],
    required_labels: tuple[str, ...],
    *,
    busy_policy: str = DEFAULT_BUSY_POLICY,
    idle_label: str = "",
) -> tuple[bool, str]:
    """Return (use_local, reason) for a single runner target."""
    if not required_labels:
        return False, "no_required_labels"

    required = {lbl.strip().lower() for lbl in required_labels if lbl.strip()}
    matching = [r for r in runners if required.issubset(_runner_label_set(r))]
    if not matching:
        return False, "no_matching_runner"

    online = [r for r in matching if str(r.get("status", "")).lower() == "online"]
    if not online:
        return False, "offline"

    want_idle = idle_label.strip().lower()
    if want_idle:
        host_idle_runners = [r for r in online if want_idle in _runner_label_set(r)]
        if not host_idle_runners:
            return False, "host_busy"
        online = host_idle_runners

    idle = [r for r in online if r.get("busy") is False]
    if idle:
        return True, "online_idle"

    if busy_policy == "allow_busy":
        return True, "online_busy_allowed"

    return False, "busy"


def _with_idle_label(labels: tuple[str, ...], idle_label: str) -> tuple[str, ...]:
    """Ensure the emitted runs-on selector enforces the checked idle label."""
    want = idle_label.strip()
    if not want:
        return labels
    if any(lbl.strip().lower() == want.lower() for lbl in labels):
        return labels
    return (*labels, want)


def route_runners(
    config: RouterConfig,
    *,
    fetcher: Callable[..., tuple[list[dict[str, Any]] | None, str]] = fetch_runners,
    permission_checker: Callable[..., tuple[bool, str]] = check_write_collaborator,
) -> RouteDecision:
    """Evaluate security gates, probe runners, and compute final route."""
    gate_ok, gate_reason = evaluate_security_gate(
        config, permission_checker=permission_checker
    )
    if not gate_ok:
        return _cloud_decision(config, gate_reason, gate_passed=False)

    runners, fetch_reason = fetcher(
        config.repository,
        config.token,
        scope=config.scope,
        org=config.org,
        org_runner_group_id=config.org_runner_group_id,
        api_base=config.api_base,
        timeout_seconds=config.timeout_seconds,
    )
    if runners is None:
        return _cloud_decision(config, fetch_reason, gate_passed=True)

    use_win, win_reason = select_target(
        runners,
        config.local_win_labels,
        busy_policy=config.busy_policy,
        idle_label=config.idle_label,
    )
    use_linux, linux_reason = select_target(
        runners,
        config.local_linux_labels,
        busy_policy=config.busy_policy,
        idle_label=config.idle_label,
    )

    win_runs_on = (
        _with_idle_label(config.local_win_labels, config.idle_label)
        if use_win
        else config.cloud_win
    )
    linux_runs_on = (
        _with_idle_label(config.local_linux_labels, config.idle_label)
        if use_linux
        else config.cloud_linux
    )
    win_tag = "local" if use_win else "cloud"
    linux_tag = "local" if use_linux else "cloud"
    reason = f"win={win_tag}:{win_reason};linux={linux_tag}:{linux_reason}"

    return RouteDecision(
        win_runs_on=win_runs_on,
        linux_runs_on=linux_runs_on,
        use_local_win=use_win,
        use_local_linux=use_linux,
        reason=reason,
        gate_passed=True,
        win_reason=win_reason,
        linux_reason=linux_reason,
    )


def write_github_output(path: str, outputs: dict[str, str]) -> None:
    output_path = Path(path)
    output_path.parent.mkdir(parents=True, exist_ok=True)
    with output_path.open("a", encoding="utf-8", newline="\n") as fh:
        for key, value in outputs.items():
            safe_value = str(value).replace("\r", " ").replace("\n", " ")
            fh.write(f"{key}={safe_value}\n")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Fail-closed, repo-agnostic hybrid runner router."
    )
    parser.add_argument(
        "--event-name",
        default=os.environ.get("GITHUB_EVENT_NAME", ""),
        help="GitHub Actions event name (default: $GITHUB_EVENT_NAME).",
    )
    parser.add_argument(
        "--repository",
        default=os.environ.get("GITHUB_REPOSITORY", ""),
        help="Base repository owner/name (default: $GITHUB_REPOSITORY).",
    )
    parser.add_argument(
        "--head-repo",
        default=os.environ.get("PR_HEAD_REPO", ""),
        help="PR head repository full_name (default: $PR_HEAD_REPO).",
    )
    parser.add_argument(
        "--actor",
        default=os.environ.get("GITHUB_ACTOR", ""),
        help="Triggering GitHub login (default: $GITHUB_ACTOR).",
    )
    parser.add_argument(
        "--ref",
        default=os.environ.get("GITHUB_REF", ""),
        help="Git ref (default: $GITHUB_REF).",
    )
    parser.add_argument(
        "--labels",
        default=os.environ.get("PR_LABELS", ""),
        help="Comma-separated PR labels.",
    )
    parser.add_argument(
        "--labels-json",
        default=os.environ.get("PR_LABELS_JSON", ""),
        help="JSON array of PR label strings or objects with 'name'.",
    )
    parser.add_argument(
        "--allow-actors",
        default=os.environ.get("LOCAL_RUNNER_ALLOWLIST", ""),
        help="Comma-separated allowlist of trusted GitHub actors (default: empty).",
    )
    parser.add_argument(
        "--trust-mode",
        choices=TRUST_MODES,
        default=os.environ.get("LOCAL_RUNNER_TRUST_MODE", DEFAULT_TRUST_MODE),
        help="Actor trust policy (default: owner_or_allowlist).",
    )
    parser.add_argument(
        "--scope",
        choices=SCOPES,
        default=os.environ.get("LOCAL_RUNNER_SCOPE", "repo"),
        help="GitHub runner pool scope: repo or org (default: repo).",
    )
    parser.add_argument(
        "--org",
        default=os.environ.get("LOCAL_RUNNER_ORG", ""),
        help="Organization name for --scope org (defaults to repository owner).",
    )
    parser.add_argument(
        "--org-runner-group-id",
        default=os.environ.get("LOCAL_RUNNER_ORG_GROUP_ID", ""),
        help="Optional numeric runner group ID to narrow --scope org queries.",
    )
    parser.add_argument(
        "--allowed-push-refs",
        default=os.environ.get("LOCAL_RUNNER_ALLOWED_PUSH_REFS", ",".join(DEFAULT_ALLOWED_PUSH_REFS)),
        help="Comma-separated allowed refs for push events (default: refs/heads/main).",
    )
    parser.add_argument(
        "--require-label",
        default=os.environ.get("LOCAL_RUNNER_REQUIRE_LABEL", ""),
        help="Optional PR label required to opt into local runners.",
    )
    parser.add_argument(
        "--cloud-win",
        default=os.environ.get("CLOUD_WIN_LABELS", ",".join(DEFAULT_CLOUD_WIN)),
        help="Cloud fallback labels for Windows (default: windows-latest).",
    )
    parser.add_argument(
        "--cloud-linux",
        default=os.environ.get("CLOUD_LINUX_LABELS", ",".join(DEFAULT_CLOUD_LINUX)),
        help="Cloud fallback labels for Linux (default: ubuntu-24.04).",
    )
    parser.add_argument(
        "--local-win-labels",
        default=os.environ.get("LOCAL_WIN_LABELS", ",".join(DEFAULT_LOCAL_WIN_LABELS)),
        help="Required labels for local Windows runner.",
    )
    parser.add_argument(
        "--local-linux-labels",
        default=os.environ.get("LOCAL_LINUX_LABELS", ",".join(DEFAULT_LOCAL_LINUX_LABELS)),
        help="Required labels for local Linux runner.",
    )
    parser.add_argument(
        "--idle-label",
        default=os.environ.get("LOCAL_RUNNER_IDLE_LABEL", DEFAULT_IDLE_LABEL),
        help="Dynamic label managed by host_governor.py (empty string disables check).",
    )
    parser.add_argument(
        "--busy-policy",
        choices=("idle_only", "allow_busy"),
        default=os.environ.get("LOCAL_RUNNER_BUSY_POLICY", DEFAULT_BUSY_POLICY),
        help="Behavior when online matching runner is busy (default: idle_only).",
    )
    parser.add_argument(
        "--api-base",
        default=os.environ.get("GITHUB_API_URL", DEFAULT_API_BASE),
        help="GitHub REST API base URL (default: https://api.github.com).",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=DEFAULT_TIMEOUT_SECONDS,
        help="HTTP timeout in seconds for GitHub API probes (default: 5.0).",
    )
    parser.add_argument(
        "--github-output",
        default=os.environ.get("GITHUB_OUTPUT", ""),
        help="Path to $GITHUB_OUTPUT file.",
    )
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    config = RouterConfig(
        event_name=args.event_name,
        repository=args.repository,
        head_repo=args.head_repo,
        actor=args.actor,
        ref=args.ref,
        pr_labels=_parse_labels(args.labels, args.labels_json),
        allow_actors=_parse_csv(args.allow_actors),
        trust_mode=args.trust_mode,
        scope=args.scope,
        org=args.org.strip(),
        org_runner_group_id=args.org_runner_group_id.strip(),
        allowed_push_refs=_parse_csv(args.allowed_push_refs) or DEFAULT_ALLOWED_PUSH_REFS,
        require_label=args.require_label.strip() or None,
        cloud_win=_parse_csv(args.cloud_win) or DEFAULT_CLOUD_WIN,
        cloud_linux=_parse_csv(args.cloud_linux) or DEFAULT_CLOUD_LINUX,
        local_win_labels=_parse_csv(args.local_win_labels) or DEFAULT_LOCAL_WIN_LABELS,
        local_linux_labels=_parse_csv(args.local_linux_labels) or DEFAULT_LOCAL_LINUX_LABELS,
        idle_label=args.idle_label.strip(),
        busy_policy=args.busy_policy,
        token=os.environ.get("RUNNER_PROBE_TOKEN", ""),
        api_base=args.api_base,
        timeout_seconds=args.timeout,
    )

    decision = route_runners(config)
    if args.github_output:
        write_github_output(args.github_output, decision.to_output_dict())

    print(json.dumps(decision.to_json_dict(), indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
