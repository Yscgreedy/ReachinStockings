"""Tests for opt-in REACHIN_BLENDER_CARRIER_CACHE_DIR in ci/blender/pull-carrier.sh."""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[4]
PULL_SCRIPT = REPO_ROOT / "ci" / "blender" / "pull-carrier.sh"
PUBLISH_SCRIPT = Path(__file__).resolve().parent / "publish-cache-entry.sh"
TEST_DIGEST = "52303134c7928c0d7461762755df8a9db5e94a73b4873b33b9e006cafcbe80b5"
TEST_REF = f"ghcr.io/yscgreedy/reachinstockings-blender-carrier@sha256:{TEST_DIGEST}"


def _find_bash() -> str | None:
    for candidate in (
        r"C:\Program Files\Git\bin\bash.exe",
        shutil.which("bash"),
    ):
        if candidate and Path(candidate).is_file():
            return candidate
    return None


def _posix_path(path: Path) -> str:
    text = str(path.resolve()).replace("\\", "/")
    if len(text) >= 2 and text[1] == ":":
        return f"/{text[0].lower()}{text[2:]}"
    return text


class PullCarrierCacheTests(unittest.TestCase):
    def setUp(self) -> None:
        self.bash = _find_bash()
        if not self.bash:
            self.skipTest("bash not available")

    def _run_pull(
        self,
        out_dir: Path,
        *,
        env_overrides: dict[str, str | None],
        ref: str = TEST_REF,
    ) -> subprocess.CompletedProcess[str]:
        env = os.environ.copy()
        for key, value in env_overrides.items():
            if value is None:
                env.pop(key, None)
            else:
                env[key] = value
        return subprocess.run(
            [self.bash, _posix_path(PULL_SCRIPT), ref, _posix_path(out_dir)],  # type: ignore[list-item]
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )

    def test_cache_hit_copies_verified_entry_without_docker(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_dir = root / "cache"
            entry = cache_dir / TEST_DIGEST
            (entry / "carrier").mkdir(parents=True)
            (entry / "matched-ref.txt").write_text(f"{TEST_REF}\n", encoding="utf-8")
            (entry / "labels.json").write_text('{"org.opencontainers.image.title":"carrier"}\n', encoding="utf-8")
            (entry / "carrier" / "payload.bin").write_bytes(b"blender-archive-bytes")
            out_dir = root / "out"

            proc = self._run_pull(
                out_dir,
                env_overrides={
                    "REACHIN_BLENDER_CARRIER_CACHE_DIR": _posix_path(cache_dir),
                    "GHCR_TOKEN": "should-be-unset-and-never-used",
                    "PATH": "/usr/bin:/bin",
                },
            )
            self.assertEqual(proc.returncode, 0, msg=proc.stderr)
            self.assertEqual((out_dir / "matched-ref.txt").read_text(encoding="utf-8"), f"{TEST_REF}\n")
            self.assertEqual(
                (out_dir / "labels.json").read_text(encoding="utf-8"),
                '{"org.opencontainers.image.title":"carrier"}\n',
            )
            self.assertEqual((out_dir / "carrier" / "payload.bin").read_bytes(), b"blender-archive-bytes")

    def test_digest_mismatch_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_dir = root / "cache"
            entry = cache_dir / TEST_DIGEST
            (entry / "carrier").mkdir(parents=True)
            wrong_ref = "ghcr.io/yscgreedy/reachinstockings-blender-carrier@sha256:" + ("0" * 64)
            (entry / "matched-ref.txt").write_text(f"{wrong_ref}\n", encoding="utf-8")
            (entry / "labels.json").write_text("{}\n", encoding="utf-8")
            out_dir = root / "out"

            proc = self._run_pull(
                out_dir,
                env_overrides={
                    "REACHIN_BLENDER_CARRIER_CACHE_DIR": _posix_path(cache_dir),
                },
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("ref mismatch", proc.stderr)
            self.assertFalse(out_dir.exists())

    def test_incomplete_cache_entry_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_dir = root / "cache"
            entry = cache_dir / TEST_DIGEST
            entry.mkdir(parents=True)
            (entry / "matched-ref.txt").write_text(f"{TEST_REF}\n", encoding="utf-8")
            out_dir = root / "out"

            proc = self._run_pull(
                out_dir,
                env_overrides={
                    "REACHIN_BLENDER_CARRIER_CACHE_DIR": _posix_path(cache_dir),
                },
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("Incomplete Blender carrier cache entry", proc.stderr)

    def test_cache_miss_without_docker_reports_seed_instruction(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_dir = root / "cache"
            cache_dir.mkdir(parents=True)
            out_dir = root / "out"

            # Build a deterministic isolated PATH containing NO `docker` binary
            # (even on hosts where docker is installed in /usr/bin).
            isolated_bin = root / "no-docker-bin"
            isolated_bin.mkdir()
            for tool in ("bash", "sh", "tr", "cat", "cp", "rm", "mkdir", "chmod", "awk", "mktemp", "dirname", "basename", "grep", "sed"):
                src = shutil.which(tool)
                if src:
                    dst = isolated_bin / tool
                    try:
                        os.symlink(src, dst)
                    except OSError:
                        dst.write_text(f'#!/bin/sh\nexec "{_posix_path(Path(src))}" "$@"\n', encoding="utf-8")
                        dst.chmod(0o755)

            proc = self._run_pull(
                out_dir,
                env_overrides={
                    "REACHIN_BLENDER_CARRIER_CACHE_DIR": _posix_path(cache_dir),
                    "PATH": _posix_path(isolated_bin),
                },
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("seed-blender-cache.ps1", proc.stderr)
            self.assertFalse(out_dir.exists())

    def test_publish_cache_entry_verifies_sha256_and_publishes_atomically(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_root = root / "cache"
            cache_root.mkdir()
            staging = cache_root / f".staging-{TEST_DIGEST}-1"
            (staging / "carrier").mkdir(parents=True)
            payload = b"verified-blender-archive-bytes"
            expected_sha = hashlib.sha256(payload).hexdigest()
            (staging / "matched-ref.txt").write_text(f"{TEST_REF}\n", encoding="utf-8")
            (staging / "labels.json").write_text('{"ok":true}\n', encoding="utf-8")
            (staging / "carrier" / "receipt.json").write_text('{"r":1}\n', encoding="utf-8")
            (staging / "carrier" / "licenses.json").write_text('{"l":1}\n', encoding="utf-8")
            (staging / "carrier" / "blender-5.3.0-linux-x64.tar.xz").write_bytes(payload)

            proc = subprocess.run(
                [
                    self.bash,  # type: ignore[list-item]
                    _posix_path(PUBLISH_SCRIPT),
                    _posix_path(cache_root),
                    TEST_DIGEST,
                    TEST_REF,
                    _posix_path(staging),
                    "blender-5.3.0-linux-x64.tar.xz",
                    expected_sha,
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, msg=proc.stderr)
            self.assertFalse(staging.exists())
            dest = cache_root / TEST_DIGEST
            self.assertEqual(
                (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").read_bytes(),
                payload,
            )

    def test_publish_cache_entry_failure_preserves_previous_verified_cache(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_root = root / "cache"
            dest = cache_root / TEST_DIGEST
            (dest / "carrier").mkdir(parents=True)
            good_payload = b"good-previous-blender-archive"
            good_sha = hashlib.sha256(good_payload).hexdigest()
            (dest / "matched-ref.txt").write_text(f"{TEST_REF}\n", encoding="utf-8")
            (dest / "labels.json").write_text('{"version":"good"}\n', encoding="utf-8")
            (dest / "carrier" / "receipt.json").write_text('{"ok":true}\n', encoding="utf-8")
            (dest / "carrier" / "licenses.json").write_text('{"ok":true}\n', encoding="utf-8")
            (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").write_bytes(good_payload)

            # Stage a corrupt/interrupted candidate with mismatched archive SHA-256
            staging = cache_root / f".staging-{TEST_DIGEST}-bad"
            (staging / "carrier").mkdir(parents=True)
            (staging / "matched-ref.txt").write_text(f"{TEST_REF}\n", encoding="utf-8")
            (staging / "labels.json").write_text('{"version":"bad"}\n', encoding="utf-8")
            (staging / "carrier" / "receipt.json").write_text('{"ok":false}\n', encoding="utf-8")
            (staging / "carrier" / "licenses.json").write_text('{"ok":false}\n', encoding="utf-8")
            (staging / "carrier" / "blender-5.3.0-linux-x64.tar.xz").write_bytes(b"corrupt")

            proc = subprocess.run(
                [
                    self.bash,  # type: ignore[list-item]
                    _posix_path(PUBLISH_SCRIPT),
                    _posix_path(cache_root),
                    TEST_DIGEST,
                    TEST_REF,
                    _posix_path(staging),
                    "blender-5.3.0-linux-x64.tar.xz",
                    good_sha,
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("SHA-256 mismatch", proc.stderr)
            self.assertFalse(staging.exists())
            self.assertEqual(
                (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").read_bytes(),
                good_payload,
            )
            self.assertEqual((dest / "labels.json").read_text(encoding="utf-8"), '{"version":"good"}\n')

    def test_unset_cache_dir_passes_through_to_docker_path(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            runner_temp = root / "runner-temp"
            runner_temp.mkdir()
            out_dir = root / "out"
            log_file = root / "docker.log"
            fake_bin = root / "bin"
            fake_bin.mkdir()
            fake_docker = fake_bin / "docker"
            fake_docker.write_text(
                f"""#!/usr/bin/env bash
echo "$@" >> "{_posix_path(log_file)}"
case "$1" in
  login) exit 0 ;;
  pull) exit 0 ;;
  logout) exit 0 ;;
  image)
    if [[ "$3" == "--format" && "$4" == *"RepoDigests"* ]]; then
      echo "{TEST_REF}"
    else
      echo '{{"ok":true}}'
    fi
    exit 0
    ;;
  create) echo "cid123"; exit 0 ;;
  cp)
    dest="$3"
    mkdir -p "$dest"
    echo "copied" > "$dest/dummy.txt"
    exit 0
    ;;
  rm) exit 0 ;;
  *) exit 0 ;;
esac
""",
                encoding="utf-8",
            )
            fake_docker.chmod(0o755)

            proc = self._run_pull(
                out_dir,
                env_overrides={
                    "REACHIN_BLENDER_CARRIER_CACHE_DIR": None,
                    "GHCR_TOKEN": "fake-token",
                    "GITHUB_ACTOR": "alice",
                    "RUNNER_TEMP": _posix_path(runner_temp),
                    "PATH": f"{_posix_path(fake_bin)}:/usr/bin:/bin",
                },
            )
            self.assertEqual(proc.returncode, 0, msg=proc.stderr)
            calls = log_file.read_text(encoding="utf-8")
            self.assertIn("login ghcr.io", calls)
            self.assertIn(f"pull --platform linux/amd64 {TEST_REF}", calls)
            self.assertEqual((out_dir / "carrier" / "dummy.txt").read_text(encoding="utf-8").strip(), "copied")


if __name__ == "__main__":
    unittest.main()
