#!/usr/bin/env python3
"""Build an installable ReachinStockings Blender addon ZIP archive."""

from __future__ import annotations

import argparse
import platform
import zipfile
from pathlib import Path


def platform_lib_subpath() -> tuple[str, str]:
    sysname = platform.system()
    machine = platform.machine().lower()
    if sysname == "Darwin":
        arch = "arm64" if machine in ("arm64", "aarch64") else "x64"
        return f"macos-{arch}", "libreachin_ffi.dylib"
    if sysname == "Windows":
        return "windows-x64", "reachin_ffi.dll"
    return "linux-x64", "libreachin_ffi.so"


def build_zip(out_zip: Path, lib_path: Path | None = None) -> Path:
    addon_dir = Path(__file__).resolve().parent / "reachin_stockings"
    tools_dir = Path(__file__).resolve().parents[2] / "tools"
    # Canonical sources are shared with the standalone handoff. Packaging
    # those actual files under the addon namespace avoids a second version
    # of the validator/importer and requires no checkout on the Blender host.
    shared_sources = tuple(tools_dir / name for name in (
        "reachin_single_leg_package.py", "import_single_leg_blender.py",
    ))
    for source in shared_sources:
        if not source.is_file() or (addon_dir / source.name).exists():
            raise ValueError(f"Missing or duplicate canonical single-leg module: {source.name}")
    # Share the exact audited neutral host sampler with the installed operator.
    native_source = addon_dir.parent / "native_source.py"
    if not native_source.is_file() or (addon_dir / native_source.name).exists():
        raise ValueError("Missing or duplicate canonical native rig sampler")
    out_zip = out_zip.resolve()
    out_zip.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out_zip, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for file_path in sorted(addon_dir.rglob("*")):
            if not file_path.is_file():
                continue
            if "__pycache__" in file_path.parts or file_path.suffix == ".pyc":
                continue
            arcname = Path("reachin_stockings") / file_path.relative_to(addon_dir)
            zf.write(file_path, arcname.as_posix())
        for source in shared_sources:
            zf.write(source, f"reachin_stockings/{source.name}")
        zf.write(native_source, f"reachin_stockings/{native_source.name}")
        if lib_path is not None:
            plat_dir, lib_name = platform_lib_subpath()
            zf.write(lib_path.resolve(), f"reachin_stockings/lib/{plat_dir}/{lib_name}")
    return out_zip


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--lib", type=Path, default=None)
    args = parser.parse_args()
    result = build_zip(args.out, args.lib)
    print(f"Built addon zip: {result}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
