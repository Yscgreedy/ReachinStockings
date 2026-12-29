"""Build an editable Blender 5.3 static lookdev scene from the single #253 certificate.

Separate background Blender/user profile and atomic, no-replace .blend delivery.
This does not extend the general multi-item API or compute new physical states.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
# Strictly limited to the accepted Generic left Relaxed #332 release replay.
FIXTURE_SHA256 = "c3eb859c95d42fdf3794afac14272770b100da478703f30495ed3da5e12fc627"
MAX_BYTES = 2 * 1024 * 1024


def load_fixture(path):
    with Path(path).open("rb") as stream:
        raw = stream.read(MAX_BYTES + 1)
    if len(raw) > MAX_BYTES or hashlib.sha256(raw).hexdigest() != FIXTURE_SHA256:
        raise ValueError("Unsupported geometry: replay the exact certified #253 fixture")
    return json.loads(raw)


def build(blender, lib, fixture, out):
    blender, lib, fixture = map(lambda p: Path(p).resolve(), (blender, lib, fixture))
    out = Path(out).absolute()
    if out.suffix.lower() != ".blend" or os.path.lexists(out):
        raise ValueError("Use a new .blend output file")
    load_fixture(fixture)
    if not (blender.is_file() and lib.is_file()):
        raise ValueError("Blender executable and matching Reachin FFI library are required")
    with tempfile.TemporaryDirectory(prefix=".reachin-stack-", dir=out.parent) as tmp:
        work = Path(tmp)
        env = dict(os.environ)
        env.pop("REACHIN_FFI_LIB", None)
        for key, name in [("BLENDER_USER_RESOURCES", "resources"),
                          ("BLENDER_USER_CONFIG", "config"), ("BLENDER_USER_SCRIPTS", "scripts"),
                          ("BLENDER_USER_DATAFILES", "datafiles")]:
            env[key] = str(work / name)
        staged = work / "packed.blend"
        subprocess.run([str(blender), "--background", "--factory-startup", "-t", "2",
                        "--python-exit-code", "1", "-P", str(ROOT / "tools/stack253_blender_host.py"),
                        "--", str(fixture), str(lib), str(staged)], check=True, env=env)
        if not staged.is_file() or not staged.stat().st_size:
            raise RuntimeError("Blender did not save the packed scene")
        os.link(staged, out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("blender", "lib", "fixture", "out"):
        parser.add_argument("--" + arg, type=Path, required=True)
    build(**vars(parser.parse_args()))
