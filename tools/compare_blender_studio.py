# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13"]
# ///
"""Reproducible 3-column layered comparison runner for Issue #67.

Compares:
  1. Legacy GLB import (`import_blender.py` in Blender Cycles)
  2. Native Blender plugin (`reachin_stockings` via `libreachin_ffi` in Blender Cycles)
  3. Studio GPU (`reachin-gpu` `optical_parity` + `optical_diagnostic`)

Across 3 strict layers:
  Layer 1: #60 recipe & geometry/material contract readback
  Layer 2: #62 linear optical response (transmittance at 0/60/75 deg & specular)
  Layer 3: Beauty renders with per-leg-region sheerness, silhouette, & highlight width
"""

from __future__ import annotations

import argparse
import copy
import json
import math
import os
import platform
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

from compare_blender_studio_lib.metrics import (  # noqa: E402
    _vec_cross,
    _vec_dot,
    _vec_norm,
    _vec_sub,
    analyze_leg_region_rgb,
    compute_projected_leg_rois,
    linear_luma_from_rgb8,
    orbit_eye_m,
    project_point_y_up,
    srgb_to_linear,
)
from compare_blender_studio_lib.reporting import (  # noqa: E402
    format_markdown_report,
    load_rgb_bytes,
    write_3col_contact_sheet,
)
from compare_blender_studio_lib.validation import (  # noqa: E402
    EXPECTED_CORNER_KEYS,
    LEG_REGIONS,
    REQUIRED_WIRING,
    _eval_opacity_v1_py,
    _vec_max_abs_diff,
    evidence_status,
    full_comparison_verified,
    run_fault_injection_suite,
    validate_layer1_parity,
    validate_layer2_optics,
    validate_layer3_beauty,
)

REPO_ROOT = TOOLS_DIR.parent
SCENE_JSON = REPO_ROOT / "validation" / "comparison-v1" / "scene.json"
ASSET_V1_FIXTURE = REPO_ROOT / "validation" / "asset-v1"
BUNDLED_OBJ = REPO_ROOT / "crates" / "reachin-body" / "assets" / "mannequins" / "cc0_female_lower.obj"

__all__ = [
    "ASSET_V1_FIXTURE",
    "BUNDLED_OBJ",
    "EXPECTED_CORNER_KEYS",
    "LEG_REGIONS",
    "REPO_ROOT",
    "REQUIRED_WIRING",
    "SCENE_JSON",
    "_eval_opacity_v1_py",
    "_vec_cross",
    "_vec_dot",
    "_vec_max_abs_diff",
    "_vec_norm",
    "_vec_sub",
    "analyze_leg_region_rgb",
    "compute_projected_leg_rois",
    "cpu_optics_reference_ffi",
    "detect_blender",
    "discover_target_dir",
    "evidence_status",
    "format_markdown_report",
    "full_comparison_verified",
    "get_version_line",
    "linear_luma_from_rgb8",
    "load_rgb_bytes",
    "main",
    "orbit_eye_m",
    "project_point_y_up",
    "run_cmd",
    "run_fault_injection_suite",
    "shared_lib_name",
    "source_receipt",
    "srgb_to_linear",
    "validate_layer1_parity",
    "validate_layer2_optics",
    "validate_layer3_beauty",
    "write_3col_contact_sheet",
]


# ---------------------------------------------------------------------------
# Host discovery, FFI CPU reference, and CLI orchestration
# ---------------------------------------------------------------------------

def discover_target_dir() -> Path:
    proc = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return Path(json.loads(proc.stdout)["target_directory"])


def shared_lib_name() -> str:
    if sys.platform == "darwin":
        return "libreachin_ffi.dylib"
    if sys.platform == "win32":
        return "reachin_ffi.dll"
    return "libreachin_ffi.so"


def detect_blender(explicit: str | None) -> str | None:
    if explicit:
        return explicit if Path(explicit).is_file() else None
    found = shutil.which("blender")
    if found:
        return found
    mac_default = Path("/Applications/Blender.app/Contents/MacOS/Blender")
    if mac_default.is_file():
        return str(mac_default)
    return None


def get_version_line(cmd: list[str]) -> str:
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=15)
        out = (proc.stdout or proc.stderr or "").strip().splitlines()
        return out[0] if out else "unknown"
    except Exception as exc:
        return f"error: {exc}"


def source_receipt() -> tuple[str, str]:
    """Read the tracked source revision/state without refreshing the Git index."""
    try:
        head = run_cmd(["git", "rev-parse", "HEAD"]).stdout.strip()
        if len(head) != 40 or any(ch not in "0123456789abcdef" for ch in head):
            return "unknown", "unknown"
        state = run_cmd(["git", "--no-optional-locks", "status", "--porcelain=v1", "--untracked-files=no"]).stdout
        return head, "dirty" if state.strip() else "clean"
    except (OSError, subprocess.SubprocessError):
        return "unknown", "unknown"


def _load_abi_module():
    import importlib.util

    abi_path = REPO_ROOT / "plugins" / "blender" / "reachin_stockings" / "abi.py"
    spec = importlib.util.spec_from_file_location("reachin_stockings_abi_standalone", abi_path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)
    return mod


def cpu_optics_reference_ffi(
    lib_path: Path, calf_rgb8: list[int], fresnel_beta: float
) -> dict[str, Any]:
    """Query #62 CPU reference via reachin-ffi C ABI."""
    abi = _load_abi_module()

    lib, _, info = abi.load_library(str(lib_path))
    calf_lin = (calf_rgb8[0] / 255.0, calf_rgb8[1] / 255.0, calf_rgb8[2] / 255.0)
    t_map = {}
    for deg in (0.0, 60.0, 75.0):
        ndotv = math.cos(math.radians(deg))
        t_map[f"{int(deg)}"] = 1.0 - abi.eval_opacity_v1(lib, calf_lin, 0.0, ndotv, fresnel_beta)

    view_tbn = (-0.5, 0.0, math.sqrt(0.75))
    light_tbn = (0.5, 0.0, math.sqrt(0.75))
    fil_low = abi.sample_filament_from_v1(lib, tuple(calf_rgb8), 1.54, 0.435, 0.048, 0.0, view_tbn, light_tbn)
    fil_high = abi.sample_filament_from_v1(lib, tuple(calf_rgb8), 1.54, 0.25, 0.048, 0.0, view_tbn, light_tbn)
    return {
        "core_abi": info,
        "transmittance_by_angle_deg": t_map,
        "filament_sample_low_gloss": fil_low,
        "filament_sample_high_gloss": fil_high,
    }


def run_cmd(cmd: list[str], env: dict[str, str] | None = None, check: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(cmd, cwd=REPO_ROOT, env=env, capture_output=True, text=True, check=check)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--samples", choices=("black_sheer_baseline", "all"), default="all")
    parser.add_argument("--cycles-samples", type=int, default=24)
    parser.add_argument("--blender", default=None)
    blender_mode = parser.add_mutually_exclusive_group()
    blender_mode.add_argument("--skip-blender", action="store_true")
    blender_mode.add_argument("--require-blender", action="store_true")
    gpu_mode = parser.add_mutually_exclusive_group()
    gpu_mode.add_argument("--skip-gpu", action="store_true")
    gpu_mode.add_argument("--require-gpu", action="store_true")
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--skip-legacy-tests", action="store_true")
    parser.add_argument("--skip-live-blender-fault", action="store_true")
    args = parser.parse_args()

    # Require an unused directory. Never recursively delete old results or unrelated files.
    out_dir = args.out.absolute()
    out_dir.mkdir(parents=True, exist_ok=False)

    scene_cfg = json.loads(SCENE_JSON.read_text(encoding="utf-8"))
    expected_60 = json.loads((ASSET_V1_FIXTURE / "expected.json").read_text(encoding="utf-8"))

    start_commit, start_tracked_state = source_receipt()
    target_dir = discover_target_dir()
    release_dir = target_dir / "release"
    if not args.skip_build:
        run_cmd(["cargo", "build", "--locked", "--release", "-p", "reachin-cli", "-p", "reachin-ffi"])
        run_cmd(
            [
                "cargo",
                "build",
                "--locked",
                "--release",
                "-p",
                "reachin-gpu",
                "--example",
                "optical_parity",
                "--example",
                "optical_diagnostic",
            ]
        )

    cli_bin = release_dir / ("reachin-cli.exe" if sys.platform == "win32" else "reachin-cli")
    lib_path = release_dir / shared_lib_name()
    parity_bin = release_dir / "examples" / ("optical_parity.exe" if sys.platform == "win32" else "optical_parity")
    diag_bin = release_dir / "examples" / ("optical_diagnostic.exe" if sys.platform == "win32" else "optical_diagnostic")

    blender_bin = None if args.skip_blender else detect_blender(args.blender)
    if args.require_blender and not blender_bin:
        raise RuntimeError("Blender required (--require-blender) but not found")
    blender_version = get_version_line([blender_bin, "--version"]) if blender_bin else "unverified (not found/skipped)"

    # Studio GPU parity check (#64)
    gpu_status = "unverified"
    gpu_adapter_str = "unverified"
    studio_parity_ok: bool | None = None
    parity_out = out_dir / "optical-parity"
    if args.skip_gpu:
        run_cmd([str(parity_bin), "--cpu-only", "--out", str(parity_out)])
    else:
        p_cmd = [str(parity_bin), "--out", str(parity_out)]
        if args.require_gpu:
            p_cmd.append("--require-gpu")
        proc = run_cmd(p_cmd, check=False)
        if proc.returncode != 0:
            raise RuntimeError(f"optical_parity failed:\n{proc.stdout}\n{proc.stderr}")
        p_report = json.loads((parity_out / "parity_report.json").read_text(encoding="utf-8"))
        adapter = p_report.get("adapter")
        if p_report.get("schema") != "reachin.studio-optical-parity.v1":
            raise RuntimeError("unrecognized Studio GPU parity report schema")
        if p_report.get("gpu_status") == "passed" and adapter and p_report.get("gpu_deviations"):
            hardware = adapter.get("hardware", adapter.get("device_type") in ("IntegratedGpu", "DiscreteGpu")) is True
            if args.require_gpu and not hardware:
                raise RuntimeError(f"Hardware GPU required, but optical_parity used {adapter}")
            gpu_status = "verified" if hardware else "software_or_unknown"
            gpu_adapter_str = f"{adapter.get('name')} ({adapter.get('backend')})"
            studio_parity_ok = True
        else:
            if args.require_gpu or p_report.get("gpu_status") != "skipped_no_adapter":
                raise RuntimeError(f"Studio GPU parity did not complete: {p_report.get('gpu_status')!r}")
            gpu_status = "unverified"

    # Compute fixed 3D-projected ROIs once for all samples
    cam_cfg = scene_cfg["camera"]
    w = int(cam_cfg["width"])
    h = int(cam_cfg["height"])
    rois = compute_projected_leg_rois(expected_60["samples"], cam_cfg, w, h)

    # Read Core ABI metadata
    abi = _load_abi_module()

    _, _, abi_info = abi.load_library(str(lib_path))

    env_meta = {
        "git_commit": start_commit,
        "git_tracked_state": start_tracked_state,
        "binary_source": "reused_unverified" if args.skip_build else "cargo_build_this_run",
        "platform": platform.platform(),
        "rustc_version": get_version_line(["rustc", "--version"]),
        "blender_version": blender_version,
        "blender_status": "verified" if blender_bin else "unverified",
        "gpu_status": gpu_status,
        "gpu_adapter": gpu_adapter_str,
        "core_abi": f"v{abi_info['abi_version']} (core {abi_info['core_version']})",
    }

    selected_samples = scene_cfg["samples"]
    if args.samples == "black_sheer_baseline":
        selected_samples = [s for s in selected_samples if s["id"] == "black_sheer_baseline"]

    sample_reports: list[dict[str, Any]] = []
    baseline_fault_snapshot: dict[str, Any] | None = None
    extra_checks: dict[str, Any] = {}

    for s_cfg in selected_samples:
        sid = s_cfg["id"]
        recipe_path = REPO_ROOT / s_cfg["recipe_path"]
        recipe = json.loads(recipe_path.read_text(encoding="utf-8"))
        s_dir = out_dir / sid
        s_dir.mkdir(parents=True, exist_ok=True)
        pkg_dir = s_dir / "pkg"

        # Export engineering package (without --display-scene so #60 recipe stays exact)
        run_cmd(
            [
                str(cli_bin),
                "export",
                "--recipe",
                str(recipe_path),
                "--out",
                str(pkg_dir),
                "--optics-v1",
            ]
        )

        # Layer 1 #60 contract check on black baseline
        pkg_contract_ok = None
        if s_cfg["is_baseline"]:
            run_cmd([sys.executable, "-m", "uv", "run", str(REPO_ROOT / "tools" / "asset_contract.py"), "--package", str(pkg_dir)]
                    if shutil.which("uv") is None
                    else ["uv", "run", str(REPO_ROOT / "tools" / "asset_contract.py"), "--package", str(pkg_dir)])
            pkg_contract_ok = True

        # Legacy Blender regression checks & DISPLAY_SCENE seated replay check on baseline
        if s_cfg["is_baseline"] and blender_bin and not args.skip_legacy_tests:
            with tempfile.TemporaryDirectory() as bt:
                b_env = {**os.environ, "BLENDER_USER_RESOURCES": bt}
                run_cmd(
                    [
                        blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                        "--python", str(REPO_ROOT / "tools" / "test_blender_import_fit.py"),
                        "--", str(pkg_dir), str(BUNDLED_OBJ),
                    ],
                    env=b_env,
                )
                run_cmd(
                    [
                        blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                        "--python", str(REPO_ROOT / "tools" / "test_blender_micro_normal.py"),
                        "--", str(pkg_dir),
                    ],
                    env=b_env,
                )
                seated_recipe = copy.deepcopy(recipe)
                seated_recipe["pose"]["preset"] = "seated"
                seated_recipe["pose"]["animate_walk"] = False
                seated_path = s_dir / "seated_display.rsk.json"
                seated_path.write_text(json.dumps(seated_recipe, indent=2) + "\n", encoding="utf-8")
                seated_pkg = s_dir / "pkg_seated"
                run_cmd(
                    [
                        str(cli_bin), "export", "--recipe", str(seated_path),
                        "--out", str(seated_pkg), "--display-scene", "--optics-v1",
                    ]
                )
                run_cmd(
                    [
                        blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                        "--python", str(REPO_ROOT / "tools" / "check_display_scene_blender.py"),
                        "--", str(seated_pkg),
                    ],
                    env=b_env,
                )
                extra_checks = {
                    "legacy_import_fit": "passed",
                    "legacy_micro_normal": "passed",
                    "display_scene_seated_replay": "passed",
                }

        # Prepare a_pose recipe copy for Layer 3 Studio capture so pose matches bind pose
        diag_recipe = copy.deepcopy(recipe)
        diag_recipe["pose"]["preset"] = "a_pose"
        diag_recipe["pose"]["knee_bend"] = 0.0
        diag_recipe["pose"]["hip_shift"] = 0.0
        diag_recipe["pose"]["heel_arch"] = 0.0
        diag_recipe["pose"]["animate_walk"] = False
        diag_recipe_path = s_dir / "a_pose.rsk.json"
        diag_recipe_path.write_text(json.dumps(diag_recipe, indent=2) + "\n", encoding="utf-8")

        # Run Blender worker (Columns 1 & 2)
        b_worker_res: dict[str, Any] | None = None
        if blender_bin:
            b_out = s_dir / "blender"
            with tempfile.TemporaryDirectory() as bt:
                b_env = {**os.environ, "BLENDER_USER_RESOURCES": bt}
                cmd = [
                    blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                    "--python", str(REPO_ROOT / "tools" / "blender_compare_worker.py"),
                    "--",
                    "--recipe", str(recipe_path),
                    "--pkg", str(pkg_dir),
                    "--lib", str(lib_path),
                    "--scene", str(SCENE_JSON),
                    "--out", str(b_out),
                    "--sample-id", sid,
                    "--samples", str(args.cycles_samples),
                ]
                if s_cfg["is_baseline"]:
                    cmd.append("--is-baseline")
                run_cmd(cmd, env=b_env)
            b_worker_res = json.loads((b_out / "blender_worker_result.json").read_text(encoding="utf-8"))
            if (b_worker_res.get("schema") != "reachin.blender-compare-worker.v1"
                    or b_worker_res.get("sample_id") != sid or b_worker_res.get("fault_srgb_optics") is not False):
                raise RuntimeError(f"Unexpected Blender worker report for {sid}")

        # Run Studio optical_diagnostic (Column 3)
        studio_out = s_dir / "studio"
        studio_pair_info: dict[str, Any] | None = None
        studio_camera: dict[str, Any] | None = None
        if studio_parity_ok is True:
            cap_cfg = {
                "width": w,
                "height": h,
                "camera": {
                    "target_m": cam_cfg["target_m"],
                    "yaw_rad": cam_cfg["yaw_rad"],
                    "pitch_rad": cam_cfg["pitch_rad"],
                    "distance_m": cam_cfg["distance_m"],
                },
                "lighting": [scene_cfg["lighting"]["preset"]],
                "regions": [
                    {"label": r["label"], "x": r["x"], "y": r["y"], "width": r["width"], "height": r["height"]}
                    for r in rois
                ],
            }
            cap_path = s_dir / "capture.json"
            cap_path.write_text(json.dumps(cap_cfg, indent=2) + "\n", encoding="utf-8")
            run_cmd([str(diag_bin), str(diag_recipe_path), str(cap_path), str(studio_out)])
            studio_manifest = json.loads((studio_out / "optical-diagnostic.json").read_text(encoding="utf-8"))
            capture = studio_manifest["capture"]
            eye = orbit_eye_m(capture["camera"])
            studio_camera = {
                "vertical_fov_deg": studio_manifest["output"]["fov_y_deg"],
                "resolution": [capture["width"], capture["height"]],
                "eye_m": eye,
                "forward": _vec_norm(_vec_sub(capture["camera"]["target_m"], eye)),
                "source": "Studio diagnostic manifest: requested orbit and declared renderer FOV (not measured camera matrix)",
            }
            matching_adapter = all(studio_manifest["adapter"].get(k) == adapter.get(k) for k in ("name", "backend"))
            if (studio_manifest.get("schema") != "reachin.optical-diagnostic.v1"
                    or not matching_adapter or len(studio_manifest["pairs"]) != 1
                    or studio_manifest["pairs"][0]["lighting"] != scene_cfg["lighting"]["preset"]):
                raise RuntimeError("Studio diagnostic report does not match the requested lighting")
            studio_pair_info = studio_manifest["pairs"][0]

        # Read calf OpticsV1 RGB8 + Fresnel beta from exported package manifest/OpticsV1
        pkg_manifest = json.loads((pkg_dir / "manifest.json").read_text(encoding="utf-8"))
        fresnel_beta = float(pkg_manifest["optics"]["fresnel_beta"])
        from PIL import Image

        calf_corner = next(s for s in expected_60["samples"] if s["region"] == "calf" and s["side"] == "negative_x")
        calf_px = calf_corner["pixel"]
        with Image.open(pkg_dir / "textures" / "OpticsV1.png") as oi:
            calf_rgb8 = list(oi.getpixel((calf_px[0], calf_px[1])))

        # Layer 1 validation
        if b_worker_res is not None:
            leg_l1 = b_worker_res["legacy_glb"]["layer1"]
            nat_l1 = b_worker_res["native_plugin"]["layer1"]
            l1_res = validate_layer1_parity(
                leg_l1, nat_l1, scene_cfg["tolerances"]["contract_60"],
                expected_60 if s_cfg["is_baseline"] else None,
            )
            l1_res["status"] = "verified" if l1_res["passed"] else "failed"
            l1_res["package_asset_contract_60"] = pkg_contract_ok
        else:
            l1_res = {
                "status": "unverified",
                "passed": True,
                "errors": [],
                "package_asset_contract_60": pkg_contract_ok,
            }

        # Layer 2 validation
        cpu_ref = cpu_optics_reference_ffi(lib_path, calf_rgb8, fresnel_beta)
        cyc_leg_l2 = b_worker_res["legacy_glb"]["layer2"] if b_worker_res else None
        cyc_nat_l2 = b_worker_res["native_plugin"]["layer2"] if b_worker_res else None
        l2_res = validate_layer2_optics(
            cpu_ref["transmittance_by_angle_deg"],
            cyc_leg_l2,
            cyc_nat_l2,
            studio_parity_ok,
            scene_cfg["tolerances"]["optics_62_64"],
        )
        l2_res["cpu_transmittance_by_angle_deg"] = cpu_ref["transmittance_by_angle_deg"]
        l2_res["calf_optics_rgb8"] = calf_rgb8
        l2_res["fresnel_beta"] = fresnel_beta
        if cyc_leg_l2:
            l2_res["columns"]["legacy_glb"]["transmittance_by_angle_deg"] = cyc_leg_l2["transmittance_by_angle_deg"]
            l2_res["columns"]["legacy_glb"]["specular_coupon_linear_luma"] = cyc_leg_l2["specular_coupon_linear_luma"]
        if cyc_nat_l2:
            l2_res["columns"]["native_plugin"]["transmittance_by_angle_deg"] = cyc_nat_l2["transmittance_by_angle_deg"]
            l2_res["columns"]["native_plugin"]["specular_coupon_linear_luma"] = cyc_nat_l2["specular_coupon_linear_luma"]
        l2_res["status"] = evidence_status(
            l2_res["passed"], 2 * (b_worker_res is not None) + (studio_parity_ok is True), 3
        )
        l2_res["studio_scope"] = "Independent #64 fixture/sweep; not this sample's rendered material"
        for col_name, col in (("legacy_glb", cyc_leg_l2), ("native_plugin", cyc_nat_l2)):
            if col is not None and (
                not _vec_max_abs_diff([col["fresnel_beta"]], [fresnel_beta], 1) <= 1e-6
                or not _vec_max_abs_diff([col["min_cosine"]], [0.09], 1) <= 1e-6
                or col["calf_pixel"] != calf_px
            ):
                l2_res["errors"].append(f"{col_name}: optical coupon metadata differs from the package input")
        if l2_res["errors"]:
            l2_res["passed"] = False
            l2_res["status"] = "failed"

        # Layer 3 per-region metrics
        regions_by_col: dict[str, list[dict[str, Any]]] = {}
        cam_meta_by_col: dict[str, dict[str, Any]] = {}
        col_pngs: list[tuple[str, Path | None, str]] = []

        if b_worker_res is not None:
            for col_name, title in (("legacy_glb", "1. Legacy GLB (Cycles AgX)"), ("native_plugin", "2. Native Plugin (Cycles AgX)")):
                bare_p = s_dir / "blender" / b_worker_res[col_name]["layer3"]["bare_png"]
                stock_p = s_dir / "blender" / b_worker_res[col_name]["layer3"]["stocking_png"]
                bare_bytes, bw, bh = load_rgb_bytes(bare_p)
                stock_bytes, sw, sh = load_rgb_bytes(stock_p)
                if (bw, bh) != (w, h) or (sw, sh) != (w, h):
                    raise RuntimeError(f"{col_name}: render dimensions differ from the fixture")
                regions_by_col[col_name] = [analyze_leg_region_rgb(bare_bytes, stock_bytes, w, h, r) for r in rois]
                cam_meta_by_col[col_name] = b_worker_res[col_name]["layer3"]["camera"]
                col_pngs.append((title, stock_p, "UNVERIFIED"))
        else:
            col_pngs.append(("1. Legacy GLB (Cycles AgX)", None, "UNVERIFIED (Blender skipped/missing)"))
            col_pngs.append(("2. Native Plugin (Cycles AgX)", None, "UNVERIFIED (Blender skipped/missing)"))

        if studio_pair_info is not None:
            bare_p = studio_out / studio_pair_info["bare_png"]
            stock_p = studio_out / studio_pair_info["stocking_png"]
            bare_bytes, bw, bh = load_rgb_bytes(bare_p)
            stock_bytes, sw, sh = load_rgb_bytes(stock_p)
            if (bw, bh) != (w, h) or (sw, sh) != (w, h):
                raise RuntimeError("Studio render dimensions differ from the fixture")
            regions_by_col["studio_gpu"] = [analyze_leg_region_rgb(bare_bytes, stock_bytes, w, h, r) for r in rois]
            cam_meta_by_col["studio_gpu"] = studio_camera
            col_pngs.append(("3. Studio GPU (PBR Neutral)", stock_p, "UNVERIFIED"))
        else:
            col_pngs.append(("3. Studio GPU (PBR Neutral)", None, "UNVERIFIED (GPU skipped/missing)"))

        l3_res = validate_layer3_beauty(
            regions_by_col,
            cam_meta_by_col,
            scene_cfg,
            require_edge_darkening=bool(s_cfg["require_edge_darkening"]),
        )
        l3_res["regions_by_column"] = regions_by_col
        l3_res["rois"] = rois
        l3_res["camera_by_column"] = cam_meta_by_col
        l3_res["status"] = evidence_status(l3_res["passed"], len(regions_by_col), 3)

        # Generate 3-column contact sheet PNGs
        sheet_plain = s_dir / "3col_comparison.png"
        sheet_rois = s_dir / "3col_comparison_rois.png"
        write_3col_contact_sheet(col_pngs, rois, w, h, sheet_plain, sheet_rois)

        sample_reports.append(
            {
                "id": sid,
                "label": s_cfg["label"],
                "is_baseline": bool(s_cfg["is_baseline"]),
                "recipe_path": s_cfg["recipe_path"],
                "layer1": l1_res,
                "layer2": l2_res,
                "layer3": l3_res,
                "contact_sheet_png": str(sheet_plain.relative_to(out_dir)),
                "contact_sheet_rois_png": str(sheet_rois.relative_to(out_dir)),
                "unmeasured_items": s_cfg["unmeasured_items"],
            }
        )

        if not all(layer["passed"] for layer in (l1_res, l2_res, l3_res)):
            raise RuntimeError(
                f"{sid} failed.\n"
                f"L1={l1_res['errors']}\nL2={l2_res['errors']}\nL3={l3_res['errors']}"
            )
        if s_cfg["is_baseline"]:
            if b_worker_res is not None:
                baseline_fault_snapshot = {
                    "tolerances": scene_cfg["tolerances"],
                    "frozen": expected_60,
                    "legacy_l1": b_worker_res["legacy_glb"]["layer1"],
                    "native_l1": b_worker_res["native_plugin"]["layer1"],
                    "calf_optics_rgb8": calf_rgb8,
                    "fresnel_beta": fresnel_beta,
                    "cpu_transmittance": cpu_ref["transmittance_by_angle_deg"],
                    "scene_cfg": scene_cfg,
                }

    # Fault injection suite
    if baseline_fault_snapshot is None:
        baseline_fault_snapshot = {
            "tolerances": scene_cfg["tolerances"],
            "frozen": expected_60,
            "legacy_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": expected_60["index_crc32"],
                "resolution": expected_60["resolution"],
                "denier": 20.0,
                "samples": expected_60["samples"],
                "wiring": dict.fromkeys(REQUIRED_WIRING, True),
            },
            "native_l1": {
                "vertex_count": 3164,
                "triangles": 5306,
                "index_crc32": expected_60["index_crc32"],
                "resolution": expected_60["resolution"],
                "denier": 20.0,
                "samples": expected_60["samples"],
                "material": {"base_alpha_mode": "CHANNEL_PACKED"},
                "wiring": dict.fromkeys(REQUIRED_WIRING, True),
            },
            "calf_optics_rgb8": [121, 66, 0],
            "fresnel_beta": 0.45,
            "cpu_transmittance": sample_reports[0]["layer2"]["cpu_transmittance_by_angle_deg"],
            "scene_cfg": scene_cfg,
        }

    fault_checks = run_fault_injection_suite(baseline_fault_snapshot)

    # Live Blender Cycles sRGB OpticsV1 fault check
    if blender_bin and not args.skip_live_blender_fault:
        f_out = out_dir / "fault-live-srgb-optics"
        b_cfg = scene_cfg["samples"][0]
        with tempfile.TemporaryDirectory() as bt:
            b_env = {**os.environ, "BLENDER_USER_RESOURCES": bt}
            run_cmd(
                [
                    blender_bin, "--background", "--factory-startup", "--python-exit-code", "1",
                    "--python", str(REPO_ROOT / "tools" / "blender_compare_worker.py"),
                    "--",
                    "--recipe", str(REPO_ROOT / b_cfg["recipe_path"]),
                    "--pkg", str(out_dir / b_cfg["id"] / "pkg"),
                    "--lib", str(lib_path),
                    "--scene", str(SCENE_JSON),
                    "--out", str(f_out),
                    "--sample-id", b_cfg["id"],
                    "--samples", "8",
                    "--fault-srgb-optics",
                ],
                env=b_env,
            )
        f_res = json.loads((f_out / "blender_worker_result.json").read_text(encoding="utf-8"))
        if (f_res.get("schema") != "reachin.blender-compare-worker.v1"
                or f_res.get("sample_id") != b_cfg["id"] or f_res.get("fault_srgb_optics") is not True):
            raise RuntimeError("Unexpected Blender live fault report")
        f_l2 = validate_layer2_optics(
            baseline_fault_snapshot["cpu_transmittance"],
            None,
            f_res["native_plugin"]["layer2"],
            True,
            scene_cfg["tolerances"]["optics_62_64"],
        )
        measured_err = f_l2["max_cycles_transmittance_err"]
        numeric_fault = measured_err is not None and measured_err > f_l2["tolerance"]
        fault_checks.append(
            {
                "id": "fault_live_cycles_optics_v1_srgb",
                "layer": 2,
                "injected_fault": "live Blender Cycles OpticsV1 image colorspace flipped to sRGB",
                "triggered_failure": not f_l2["passed"] and numeric_fault,
                "errors": f_l2["errors"],
            }
        )

    all_faults_triggered = all(fc["triggered_failure"] for fc in fault_checks)
    if not all_faults_triggered:
        raise RuntimeError(f"Some fault injection checks did NOT trigger failure: {fault_checks}")

    end_commit, end_tracked_state = source_receipt()
    source_unchanged = (
        start_tracked_state == end_tracked_state == "clean" and start_commit == end_commit
    )
    env_meta["source_matches_start"] = source_unchanged
    env_meta["git_commit_after"] = end_commit
    env_meta["git_tracked_state_after"] = end_tracked_state
    env_meta["sample_scope"] = args.samples
    full_evidence = full_comparison_verified(
        blender_present=blender_bin is not None,
        gpu_status=gpu_status,
        fresh_build=not args.skip_build,
        clean_unchanged_source=source_unchanged,
        all_samples=args.samples == "all",
        legacy_checks=not args.skip_legacy_tests,
        live_fault=not args.skip_live_blender_fault,
    )
    report = {
        "schema": "reachin.blender-studio-comparison.v1",
        "status": "verified" if full_evidence else "partial",
        "version": 1,
        "environment": env_meta,
        "scene": scene_cfg,
        "extra_checks": extra_checks,
        "samples": sample_reports,
        "fault_injection_checks": fault_checks,
    }
    (out_dir / "comparison_report.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n", encoding="utf-8"
    )
    (out_dir / "comparison_report.md").write_text(
        format_markdown_report(report), encoding="utf-8"
    )
    print(
        f"COMPARE_BLENDER_STUDIO_{'OK' if full_evidence else 'PARTIAL'} samples={len(sample_reports)} "
        f"blender={env_meta['blender_status']} gpu={env_meta['gpu_status']} "
        f"faults={len(fault_checks)}/{len(fault_checks)} out={out_dir}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
