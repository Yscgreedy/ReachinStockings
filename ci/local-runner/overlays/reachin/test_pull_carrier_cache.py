"""Tests for opt-in REACHIN_BLENDER_CARRIER_CACHE_DIR in ci/blender/pull-carrier.sh."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[4]
PULL_SCRIPT = REPO_ROOT / "ci" / "blender" / "pull-carrier.sh"
PUBLISH_SCRIPT = Path(__file__).resolve().parent / "publish-cache-entry.sh"
TEST_DIGEST = "52303134c7928c0d7461762755df8a9db5e94a73b4873b33b9e006cafcbe80b5"
TEST_REF = f"ghcr.io/yscgreedy/reachinstockings-blender-carrier@sha256:{TEST_DIGEST}"
RELEASE_PATH = REPO_ROOT / "ci" / "blender" / "release-5.3.0-linux-x64.json"


def _carrier_metadata(payload: bytes) -> tuple[str, str, str]:
    """Use the pinned release's metadata schema with a synthetic tiny archive."""
    release = json.loads(RELEASE_PATH.read_text(encoding="utf-8"))
    sources = release["corresponding_source"]["receipt"]["sources"]
    labels = {
        "org.opencontainers.image.source": "https://github.com/Yscgreedy/ReachinStockings",
        "org.opencontainers.image.documentation": (
            "https://github.com/Yscgreedy/ReachinStockings/blob/main/ci/blender/README.md"
        ),
        "io.reachinstockings.blender.license-info": "https://www.blender.org/about/license/",
    }
    for kind, source in zip(("plain", "complete"), sources, strict=True):
        for field in ("url", "sha256"):
            labels[f"io.reachinstockings.blender.source.{kind}.{field}"] = source[field]
    licenses = json.dumps([{"path": "license/COPYING", "sha256": "a" * 64}]) + "\n"
    source_urls = ", ".join(source["url"] for source in sources)
    receipt = {
        "schema": 1,
        "version": release["version"],
        "archive": release["archive"],
        "archive_url": release["archive_url"],
        "archive_sha256": hashlib.sha256(payload).hexdigest(),
        "archive_bytes": len(payload),
        "checksum_url": release["checksum_url"],
        "checksum_file_sha256": "b" * 64,
        "version_output": f"Blender {release['version']}\n build hash: {sources[0]['tag_commit'][:12]}",
        "licenses_sha256": hashlib.sha256(licenses.encode("utf-8")).hexdigest(),
        "corresponding_source": release["corresponding_source"],
        "source_access": (
            f"Corresponding source: {source_urls}; see verified source manifest and bundled licenses. "
            "Source access must remain equivalent and no-cost while distributing this carrier."
        ),
    }
    return json.dumps(labels) + "\n", json.dumps(receipt) + "\n", licenses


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

    def _write_entry(
        self,
        entry_dir: Path,
        *,
        payload: bytes,
        ref: str = TEST_REF,
        labels: str | None = None,
        receipt: str | None = None,
        licenses: str | None = None,
    ) -> str:
        expected_labels, expected_receipt, expected_licenses = _carrier_metadata(payload)
        labels = expected_labels if labels is None else labels
        receipt = expected_receipt if receipt is None else receipt
        licenses = expected_licenses if licenses is None else licenses
        (entry_dir / "carrier").mkdir(parents=True, exist_ok=True)
        (entry_dir / "matched-ref.txt").write_text(f"{ref}\n", encoding="utf-8")
        (entry_dir / "labels.json").write_text(labels, encoding="utf-8")
        (entry_dir / "carrier" / "receipt.json").write_text(receipt, encoding="utf-8")
        (entry_dir / "carrier" / "licenses.json").write_text(licenses, encoding="utf-8")
        (entry_dir / "carrier" / "blender-5.3.0-linux-x64.tar.xz").write_bytes(payload)
        return hashlib.sha256(payload).hexdigest()

    def _run_publish(
        self,
        cache_root: Path,
        staging: Path,
        expected_sha: str,
        *,
        repair: bool = False,
    ) -> subprocess.CompletedProcess[str]:
        cmd = [self.bash, _posix_path(PUBLISH_SCRIPT)]  # type: ignore[list-item]
        if repair:
            cmd.append("--repair")
        cmd.extend(
            [
                _posix_path(cache_root),
                TEST_DIGEST,
                TEST_REF,
                _posix_path(staging),
                "blender-5.3.0-linux-x64.tar.xz",
                expected_sha,
            ]
        )
        env = os.environ.copy()
        py_dir = _posix_path(Path(sys.executable).resolve().parent)
        env["PATH"] = f"{py_dir}:{env.get('PATH', '')}"
        return subprocess.run(cmd, env=env, capture_output=True, text=True, check=False)

    def test_publish_cache_entry_verifies_sha256_and_publishes_atomically(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_root = root / "cache"
            cache_root.mkdir()
            staging = cache_root / f".staging-{TEST_DIGEST}-1"
            payload = b"verified-blender-archive-bytes"
            expected_sha = self._write_entry(staging, payload=payload)

            proc = self._run_publish(cache_root, staging, expected_sha)
            self.assertEqual(proc.returncode, 0, msg=proc.stderr)
            self.assertFalse(staging.exists())
            dest = cache_root / TEST_DIGEST
            self.assertEqual(
                (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").read_bytes(),
                payload,
            )

    def test_publish_cache_entry_existing_valid_is_noop(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_root = root / "cache"
            dest = cache_root / TEST_DIGEST
            good_payload = b"already-verified-archive"
            good_sha = self._write_entry(dest, payload=good_payload)
            orig_stat = dest.stat()

            for repair in (False, True):
                with self.subTest(repair=repair):
                    staging = cache_root / f".staging-{TEST_DIGEST}-dup"
                    self._write_entry(staging, payload=good_payload)
                    proc = self._run_publish(cache_root, staging, good_sha, repair=repair)
                    self.assertEqual(proc.returncode, 0, msg=proc.stderr)
                    self.assertIn("no-op", proc.stdout)
                    self.assertFalse(staging.exists())
                    self.assertEqual(dest.stat().st_ino, orig_stat.st_ino)
            self.assertEqual(
                (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").read_bytes(),
                good_payload,
            )

    def test_publish_cache_entry_rejects_bad_metadata_and_cleans_staging(self) -> None:
        cases = [
            ("bad_labels_json", {"labels": "{not: valid json}"}, "invalid JSON object"),
            ("receipt_not_object", {"receipt": "[]\n"}, "invalid JSON object"),
            ("licenses_is_object", {"licenses": '{"l":1}\n'}, "non-empty JSON array"),
            ("licenses_empty_array", {"licenses": "[]\n"}, "non-empty JSON array"),
        ]
        for label, overrides, expected_err in cases:
            with self.subTest(case=label):
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp)
                    cache_root = root / "cache"
                    cache_root.mkdir()
                    staging = cache_root / f".staging-{TEST_DIGEST}-{label}"
                    payload = b"valid-payload-bad-json"
                    expected_sha = self._write_entry(staging, payload=payload, **overrides)

                    proc = self._run_publish(cache_root, staging, expected_sha)
                    self.assertNotEqual(proc.returncode, 0)
                    self.assertIn(expected_err, proc.stderr)
                    self.assertFalse(staging.exists())
                    self.assertFalse((cache_root / TEST_DIGEST).exists())

    def test_publish_cache_entry_lock_blocks_concurrent_seeder(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_root = root / "cache"
            cache_root.mkdir()
            lock_dir = cache_root / f".lock-{TEST_DIGEST}"
            lock_dir.mkdir()
            staging = cache_root / f".staging-{TEST_DIGEST}-locked"
            expected_sha = self._write_entry(staging, payload=b"locked-payload")

            proc = self._run_publish(cache_root, staging, expected_sha)
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("locked", proc.stderr)
            self.assertFalse(staging.exists())
            self.assertTrue(lock_dir.exists())

    def test_publish_cache_entry_corrupt_existing_requires_repair_flag(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_root = root / "cache"
            dest = cache_root / TEST_DIGEST
            good_payload = b"good-repaired-archive"
            good_sha = hashlib.sha256(good_payload).hexdigest()
            self._write_entry(dest, payload=b"corrupted-existing-bytes")

            staging = cache_root / f".staging-{TEST_DIGEST}-fix"
            self._write_entry(staging, payload=good_payload)

            refused = self._run_publish(cache_root, staging, good_sha, repair=False)
            self.assertNotEqual(refused.returncode, 0)
            self.assertIn("--repair", refused.stderr)
            self.assertEqual(
                (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").read_bytes(),
                b"corrupted-existing-bytes",
            )

            # Re-stage and repair explicitly in maintenance window
            self._write_entry(staging, payload=good_payload)
            repaired = self._run_publish(cache_root, staging, good_sha, repair=True)
            self.assertEqual(repaired.returncode, 0, msg=repaired.stderr)
            self.assertFalse(staging.exists())
            self.assertEqual(
                (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").read_bytes(),
                good_payload,
            )

    def test_publish_cache_entry_detects_valid_json_metadata_drift(self) -> None:
        cases = (
            ("labels.json", "{}\n"),
            ("carrier/receipt.json", "{}\n"),
            ("carrier/licenses.json", '[{"path":"license/COPYING","sha256":"' + "f" * 64 + '"}]\n'),
        )
        for filename, altered in cases:
            with self.subTest(filename=filename), tempfile.TemporaryDirectory() as tmp:
                cache_root = Path(tmp) / "cache"
                dest = cache_root / TEST_DIGEST
                staging = cache_root / f".staging-{TEST_DIGEST}-metadata"
                payload = b"correct-archive-with-altered-metadata"
                good_sha = self._write_entry(dest, payload=payload)
                original = (dest / filename).read_bytes()
                (dest / filename).write_text(altered, encoding="utf-8")
                original_inode = dest.stat().st_ino

                self._write_entry(staging, payload=payload)
                refused = self._run_publish(cache_root, staging, good_sha)
                self.assertNotEqual(refused.returncode, 0)
                self.assertIn(f"{filename} differs from staged carrier", refused.stderr)
                self.assertIn("--repair", refused.stderr)
                self.assertFalse(staging.exists())
                self.assertEqual(dest.stat().st_ino, original_inode)
                self.assertEqual((dest / filename).read_text(encoding="utf-8"), altered)

                self._write_entry(staging, payload=b"wrong replacement archive")
                refused_repair = self._run_publish(cache_root, staging, good_sha, repair=True)
                self.assertNotEqual(refused_repair.returncode, 0)
                self.assertIn("staged replacement failed verification", refused_repair.stderr)
                self.assertFalse(staging.exists())
                self.assertEqual(dest.stat().st_ino, original_inode)
                self.assertEqual((dest / filename).read_text(encoding="utf-8"), altered)

                self._write_entry(staging, payload=payload)
                repaired = self._run_publish(cache_root, staging, good_sha, repair=True)
                self.assertEqual(repaired.returncode, 0, msg=repaired.stderr)
                self.assertIn("Repaired verified cache entry", repaired.stdout)
                self.assertFalse(staging.exists())
                self.assertEqual((dest / filename).read_bytes(), original)
                self.assertEqual(
                    (dest / "carrier" / "blender-5.3.0-linux-x64.tar.xz").read_bytes(),
                    payload,
                )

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
