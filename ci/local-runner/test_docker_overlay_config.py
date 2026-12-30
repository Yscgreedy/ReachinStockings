"""Tests for Docker overlay default build args and Node.js URL resolution."""

from __future__ import annotations

import os
import shutil
import subprocess
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
BASE_COMPOSE = REPO_ROOT / "ci" / "local-runner" / "linux-docker" / "docker-compose.yml"
REACHIN_COMPOSE = REPO_ROOT / "ci" / "local-runner" / "overlays" / "reachin" / "docker-compose.reachin.yml"
REACHIN_DOCKERFILE = REPO_ROOT / "ci" / "local-runner" / "overlays" / "reachin" / "Dockerfile.reachin"


def _find_bash() -> str | None:
    for candidate in (
        r"C:\Program Files\Git\bin\bash.exe",
        shutil.which("bash"),
    ):
        if candidate and Path(candidate).is_file():
            return candidate
    return None


class DockerOverlayConfigTests(unittest.TestCase):
    def test_compose_overlay_has_non_empty_node_dist_default(self) -> None:
        text = REACHIN_COMPOSE.read_text(encoding="utf-8")
        self.assertIn("NODE_DIST_URL: ${NODE_DIST_URL:-https://nodejs.org/dist}", text)

    def test_dockerfile_node_url_expansion_never_drops_host(self) -> None:
        bash = _find_bash()
        if not bash:
            self.skipTest("bash not available")
        dockerfile_text = REACHIN_DOCKERFILE.read_text(encoding="utf-8")
        self.assertIn('NODE_BASE="${NODE_DIST_URL:-https://nodejs.org/dist}"', dockerfile_text)
        self.assertIn("${NODE_BASE%/}/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${NODE_ARCH}.tar.xz", dockerfile_text)

        cases = [
            ("", "https://nodejs.org/dist/v22.14.0/node-v22.14.0-linux-x64.tar.xz"),
            ("https://nodejs.org/dist", "https://nodejs.org/dist/v22.14.0/node-v22.14.0-linux-x64.tar.xz"),
            ("https://npmmirror.com/mirrors/node/", "https://npmmirror.com/mirrors/node/v22.14.0/node-v22.14.0-linux-x64.tar.xz"),
        ]
        for raw_url, expected in cases:
            with self.subTest(NODE_DIST_URL=raw_url):
                proc = subprocess.run(
                    [
                        bash,
                        "-c",
                        'NODE_BASE="${NODE_DIST_URL:-https://nodejs.org/dist}"; '
                        'echo "${NODE_BASE%/}/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${NODE_ARCH}.tar.xz"',
                    ],
                    env={
                        **os.environ,
                        "NODE_DIST_URL": raw_url,
                        "NODE_VERSION": "22.14.0",
                        "NODE_ARCH": "x64",
                    },
                    capture_output=True,
                    text=True,
                    check=True,
                )
                self.assertEqual(proc.stdout.strip(), expected)

    def test_docker_compose_config_default_and_override(self) -> None:
        docker_bin = shutil.which("docker")
        if not docker_bin:
            self.skipTest("docker CLI not available")
        check = subprocess.run([docker_bin, "compose", "version"], capture_output=True, text=True, check=False)
        if check.returncode != 0:
            self.skipTest("docker compose plugin not available")

        base_env = {k: v for k, v in os.environ.items() if k != "NODE_DIST_URL"}
        default_proc = subprocess.run(
            [
                docker_bin,
                "compose",
                "--env-file",
                os.devnull,
                "-f",
                str(BASE_COMPOSE),
                "-f",
                str(REACHIN_COMPOSE),
                "config",
            ],
            env=base_env,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(default_proc.returncode, 0, msg=default_proc.stderr)
        self.assertIn("NODE_DIST_URL: https://nodejs.org/dist", default_proc.stdout)
        self.assertIn("BASE_IMAGE: hybrid-local-runner:ubuntu24.04", default_proc.stdout)
        self.assertNotIn("additional_contexts", default_proc.stdout)
        self.assertNotIn("runner-base", default_proc.stdout)

        override_url = "https://npmmirror.com/mirrors/node"
        override_proc = subprocess.run(
            [
                docker_bin,
                "compose",
                "--env-file",
                os.devnull,
                "-f",
                str(BASE_COMPOSE),
                "-f",
                str(REACHIN_COMPOSE),
                "config",
            ],
            env={**base_env, "NODE_DIST_URL": override_url},
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(override_proc.returncode, 0, msg=override_proc.stderr)
        self.assertIn(f"NODE_DIST_URL: {override_url}", override_proc.stdout)


if __name__ == "__main__":
    unittest.main()
