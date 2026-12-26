# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.20,<5", "Pillow>=10,<13"]
# ///
"""#233 bounded CPU CLI runner for the frozen #231 contract; no host renderer."""
from __future__ import annotations

import argparse
from copy import deepcopy
import hashlib
import json
import math
from pathlib import Path
import struct
import subprocess
import time

from jsonschema import Draft202012Validator
from PIL import Image, ImageStat

import asset_contract
import check_hosiery_samples as contract

ROOT = contract.ROOT
SCHEMA = ROOT / "validation/hosiery-runner-v1/report.schema.json"
BODY_SOURCES = {
    "cc0_female_standard": "builtin_cc0_female_lower",
    "cc0_female_athletic": "builtin_cc0_female_athletic_lower",
}
FABRIC_EXECUTABLE = ("black_20d", "opaque_100d")
CASE_FIELDS = ("id", "sample", "body", "rig_pose", "state", "fit_basis", "gate")
STATIC_LAYERS = ("product", "state", "geometry", "optics")


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def load_json(path):
    def nonfinite(token):
        raise ValueError(f"nonfinite JSON number: {token}")
    return json.loads(path.read_bytes(), object_pairs_hook=contract.unique_fields,
                      parse_constant=nonfinite)


def write_json(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, allow_nan=False, indent=2)
        stream.write("\n")


def merge_patch(base, patch):
    """Object recursion, arrays and scalar values replace as the manifest specifies."""
    if isinstance(base, dict) and isinstance(patch, dict):
        out = deepcopy(base)
        for key, value in patch.items():
            out[key] = merge_patch(out.get(key), value)
        return out
    return deepcopy(patch)


def plan(data):
    cases = [{
        "id": "asset_v1_black_legacy",
        "sample": "black_20d",
        "body": "cc0_female_standard",
        "rig_pose": "bind",
        "state": "fitted",
        "fit_basis": "preview_shape",
        "gate": "asset_v1_frozen",
    }]
    for sample in FABRIC_EXECUTABLE:
        for body in data["inputs"]["bodies"]:
            cases.append({
                "id": f"{sample}-{body}-neutral",
                "sample": sample,
                "body": body,
                "rig_pose": "bind",
                "state": "fitted",
                "fit_basis": "target_neutral",
                "gate": "diagnostic_only",
            })
    return cases


def recipe_for(data, definition):
    sample = data["samples"][definition["sample"]]
    source = ROOT / data["assets"][sample["recipe"]]["path"]
    if definition["gate"] == "asset_v1_frozen":
        return source.read_bytes()
    recipe = merge_patch(load_json(source), sample.get("patch", {}))
    recipe["pose"]["mannequin"] = definition["body"]
    recipe["export"]["fit_basis"] = definition["fit_basis"]
    # The #231 capture contract selects LOD0; #60 still exports its original LOD set.
    recipe["export"]["export_lods"] = False
    return (json.dumps(recipe, indent=2, allow_nan=False) + "\n").encode()


def finite(value):
    return type(value) in (int, float) and math.isfinite(value)


def same_float32(a, b):
    return finite(a) and finite(b) and struct.pack("<f", a) == struct.pack("<f", b)


def check_raw_optics(optics, color):
    """Check original texels, not the mixtures produced by runtime filtering."""
    pixels = struct.iter_unpack("3B", optics.tobytes())
    alphas = color.tobytes()[3::4]
    for index, ((r, g, b), alpha) in enumerate(zip(pixels, alphas, strict=True)):
        # Same integer normal-incidence contract as baker.rs and OPTICS_V1.md.
        if g > r:
            raise ValueError(f"Optics V1 G exceeds R at texel {index}")
        if r + b > 255:
            raise ValueError(f"Optics V1 R+B exceeds 255 at texel {index}")
        if r and b:
            raise ValueError(f"Optics V1 static/dynamic coverage overlap at raw texel {index}")
        if abs(b + r - g - alpha) > 1:
            raise ValueError(f"Optics V1 normal-incidence alpha mismatch at texel {index}")


def checked_package(data, definition, recipe, package):
    # Source geometry is in core RH Y-up metres on the bind rig. Target-neutral
    # fitting is distinct from the rig pose and from #60's legacy preview fit.
    delivered = load_json(package / "recipe.rsk.json")
    manifest = load_json(package / "manifest.json")
    pbr = load_json(package / "openpbr_material.json")
    require(delivered == recipe, "exported recipe differs from requested input")
    require(delivered["pose"]["preset"] == "relaxed" and
            delivered["pose"]["mannequin"] == definition["body"],
            "unexpected bind rig or selected mannequin")
    require(manifest["body_mesh_source"] == BODY_SOURCES[definition["body"]],
            "unexpected (including fallback) mannequin source")
    capture = data["inputs"]["capture"]
    require(manifest["macro_resolution"] == capture["macro_px"] and
            manifest["micro_resolution"] == capture["micro_px"] and
            delivered["silhouette"]["lod0_rings"] == capture["rings"] and
            delivered["silhouette"]["lod0_segments"] == capture["segments"],
            "capture resolution or mesh grid drift")
    design_squish = delivered["silhouette"]["thigh_squish"]
    if definition["fit_basis"] == "target_neutral":
        fit = manifest["garment_fit"]
        require(fit["basis"] == "target_neutral" and
                same_float32(fit["design_thigh_squish"], design_squish) and
                fit["generation_thigh_squish"] == 0.0,
                "neutral fitting receipt disagrees with design")
        generation_squish = 0.0
    else:
        require("garment_fit" not in manifest and
                delivered["export"].get("fit_basis", "preview_shape") == "preview_shape",
                "legacy Asset V1 preview basis changed")
        generation_squish = design_squish

    mesh, indices, crc, _ = asset_contract.read_mesh(package / "stocking_lod0.glb")
    require(all(finite(v) for values in mesh.values() for row in values for v in row),
            "nonfinite GLB attributes")
    positions = mesh["POSITION"]
    faces = len(indices) // 3
    require(faces > 0 and faces == manifest["lod_budgets"]["lod0_tris"],
            "GLB triangle count differs from export receipt")

    def triangle_area(a, b, c):
        u = [y - x for x, y in zip(a, b)]
        v = [y - x for x, y in zip(a, c)]
        return 0.5 * math.hypot(u[1] * v[2] - u[2] * v[1],
                                u[2] * v[0] - u[0] * v[2],
                                u[0] * v[1] - u[1] * v[0])

    area = sum(triangle_area(*(positions[i] for i in indices[n:n+3]))
               for n in range(0, len(indices), 3))
    require(finite(area) and area > 0, "invalid GLB surface area")
    optical_manifest = manifest["optics"]
    require(type(optical_manifest["version"]) is int and optical_manifest["version"] == 1 and
            optical_manifest["encoding"] == "linear_rgb8" and
            optical_manifest["channels"] == {
                "r": "dynamic_projected_coverage",
                "g": "covered_transmission_at_normal_incidence",
                "b": "static_opacity",
            }, "Optics V1 layout or channel meaning changed")
    ext = pbr["stocking_ext"]
    require(same_float32(ext["denier"], recipe["textile"]["denier"]),
            "unexpected optical denier")
    with (Image.open(package / "textures/OpticsV1.png") as optics,
          Image.open(package / "textures/BaseColor.png") as color):
        size = (capture["macro_px"],) * 2
        require(optics.mode == "RGB" and color.mode == "RGBA" and
                optics.size == color.size == size, "unexpected optical texture layout")
        check_raw_optics(optics, color)
        texture_means = [x / 255 for x in ImageStat.Stat(optics).mean]
        alpha_mean = ImageStat.Stat(color).mean[3] / 255

    nominal = {key: manifest["industrial_derived"][key] for key in
               ("estimated_denier", "areal_density_gsm", "cover_factor")}
    require(all(value is None or (finite(value) and value >= 0)
                for value in nominal.values()), "invalid nominal industrial estimate")
    compiled = {key: pbr[key] for key in
                ("specular_roughness", "specular_roughness_anisotropy", "specular_ior")}
    require(all(finite(value) for value in compiled.values()),
            "nonfinite compiled material parameter")

    contact = manifest.get("static_contact_lod0")
    if contact is None:
        gap = {"status": "not_run", "reason": "no static contact envelope receipt"}
    else:
        require(contact["reference"] == "mesher offset envelope",
                "unknown contact gap reference")
        values = [contact["mean_gap_m"], contact["max_gap_m"]]
        require(all(finite(x) and x >= 0 for x in values) and values[0] <= values[1],
                "invalid offset-envelope gap")
        gap = {"status": "observed", "reference": contact["reference"],
               "mean_m": values[0], "max_m": values[1]}
    return {
        "geometry": {
            "space": "RH_Y_UP_m", "vertex_count": len(positions), "triangles": faces,
            "index_crc32": crc, "surface_area_m2": area,
            "bounds_m": [[fn(column) for column in zip(*positions)] for fn in (min, max)],
            "design_thigh_squish": design_squish,
            "generation_thigh_squish": generation_squish,
            "offset_envelope_gap": gap,
        },
        "optics": {
            "domain": "all_texture_texels_not_surface_or_camera",
            "nominal_denier": ext["denier"],
            "coverage_mean": texture_means[0],
            "coverage_weighted_normal_transmission_mean": texture_means[1],
            "static_obstruction_mean": texture_means[2],
            "basecolor_alpha_mean": alpha_mean,
        },
        "material": {"nominal_industrial": nominal, "compiled_openpbr": compiled},
        "files_sha256": {path: sha256(package / path) for path in (
            "recipe.rsk.json", "manifest.json", "stocking_lod0.glb",
            "openpbr_material.json", "textures/OpticsV1.png", "textures/BaseColor.png",
        )},
    }


def baseline_errors(actual, expected):
    """Report errors only under the existing #60 field tolerances, not new ones."""
    groups = {}

    def visit(a, e, field=None):
        if isinstance(e, dict):
            for key, value in e.items():
                visit(a[key], value, field if field == "material" else key)
        elif isinstance(e, list):
            for x, y in zip(a, e, strict=True):
                visit(x, y, field)
        elif field in asset_contract.TOLERANCE:
            require(finite(a) and finite(e), "nonfinite Asset V1 comparison")
            row = groups.setdefault(field, {
                "absolute_tolerance": asset_contract.TOLERANCE[field],
                "max_absolute_error": 0.0, "max_relative_error_nonzero_ref": None,
                "components": 0, "zero_reference_components": 0,
            })
            absolute = abs(a - e)
            row["max_absolute_error"] = max(row["max_absolute_error"], absolute)
            row["components"] += 1
            if e == 0:
                row["zero_reference_components"] += 1
            else:
                relative = absolute / abs(e)
                old = row["max_relative_error_nonzero_ref"]
                row["max_relative_error_nonzero_ref"] = (
                    relative if old is None else max(old, relative)
                )

    visit(actual, expected)
    return groups


def initial_case(definition):
    return dict(definition, actual_status="not_run", command=None, recipe_sha256=None,
                elapsed_seconds=None, output_bytes=None, metrics=None, comparison=None,
                failure=None)


def run_case(data, case, binary, root, timeout):
    folder = root / case["id"]
    folder.mkdir()
    requested = folder / "requested.rsk.json"
    requested.write_bytes(recipe_for(data, case))
    case["recipe_sha256"] = sha256(requested)
    package = folder / "package"
    command = [str(binary), "export", "--recipe", str(requested), "--out", str(package)]
    case["command"] = command
    start = time.monotonic()
    stage = "cli_execution"
    returncode = None
    try:
        with (folder / "cli.log").open("wb") as log:
            proc = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT,
                                  cwd=ROOT, timeout=timeout, check=False)
        returncode = proc.returncode
        require(returncode == 0, f"CLI returned {returncode}; see cli.log")
        stage = "package_validation"
        case["metrics"] = checked_package(data, case, load_json(requested), package)
        if case["gate"] == "asset_v1_frozen":
            stage = "asset_v1_comparison"
            actual = json.loads(json.dumps(asset_contract.sample(package), allow_nan=False))
            asset_contract.validate(actual)
            write_json(folder / "asset-v1.json", actual)
            case["comparison"] = baseline_errors(
                actual, load_json(asset_contract.FIXTURE / "expected.json"))
            asset_contract.compare(actual)
            case["actual_status"] = "pass"
        else:
            case["actual_status"] = "observed"
    except subprocess.TimeoutExpired:
        case["actual_status"] = "failed"
        case["failure"] = {"classification": "cli_timeout",
                           "message": f"CLI exceeded {timeout}s; see cli.log", "returncode": None}
    except (OSError, ValueError, TypeError, IndexError, KeyError, ArithmeticError,
            struct.error, asset_contract.ValidationError) as error:
        case["actual_status"] = "failed"
        case["failure"] = {"classification": stage, "message": str(error),
                           "returncode": returncode}
    finally:
        case["elapsed_seconds"] = time.monotonic() - start
        case["output_bytes"] = sum(p.stat().st_size for p in package.rglob("*")
                                   if p.is_file())
    return case


def sample_receipts(data, cases):
    result = {}
    for name, sample in data["samples"].items():
        expected = sample["expected_status"]
        neutral = [c for c in cases if c["sample"] == name and c["gate"] == "diagnostic_only"]
        # Only neutral-target diagnostics describe the matrix's bind cases.
        # One #60 pass never upgrades a product's unsupported/untested scopes.
        if name not in FABRIC_EXECUTABLE:
            static = "unsupported"
        elif any(c["actual_status"] == "failed" for c in neutral):
            static = "failed"
        elif neutral and all(c["actual_status"] == "observed" for c in neutral):
            static = "observed"
        else:
            static = "not_run"
        inputs = data["inputs"]
        renders = (len(sample["states"]) * len(inputs["bodies"]) *
                   len(inputs["poses"]) * len(inputs["lighting"]["groups"]) *
                   len(inputs["repeat_seeds"]))
        result[name] = {
            "source": sample["source"], "expected_status": expected,
            "actual_status": dict.fromkeys(STATIC_LAYERS, static) | {
                "host": "not_run", "physical": "uncalibrated",
            },
            "planned_frames_per_host": renders, "executed_frames": 0,
        }
    return result


def backends(mode, binary_hash, cases):
    status = "not_run" if mode == "plan" else (
        "failed" if any(c["actual_status"] == "failed" for c in cases) else "executed")
    return {
        "cli_cpu": {"actual_status": status, "binary_sha256": binary_hash},
        "studio_required_device": {"actual_status": "not_run", "reason": "no device runner in this stage"},
        "blender": {"actual_status": "not_run", "version": "5.3.0", "reason": "no renderer in this stage"},
        "unreal": {"actual_status": "not_run", "version": "5.9", "reason": "no UE runner in this stage"},
        "linear_exr": {"actual_status": "not_run", "reason": "no rendered frames"},
        "display_png": {"actual_status": "not_run", "reason": "no rendered frames"},
        "physical": {"actual_status": "uncalibrated", "reason": "nominal and synthetic inputs only"},
        "material_mass": {"actual_status": "not_run", "reason": "no measured material-consumption receipt"},
        "deformation_recovery": {"actual_status": "unsupported", "reason": "rib/terry trajectories not implemented"},
    }


def report(data, cases, binary_hash):
    mode = "plan" if binary_hash is None else "cli"
    return {
        "schema": "reachin.hosiery-runner-report.v1",
        "input_schema": data["schema"], "input_lock_sha256": contract.V1_SHA256,
        "input_asset_revision": data["asset_revision"], "mode": mode,
        "backends": backends(mode, binary_hash, cases),
        "samples": sample_receipts(data, cases), "cases": cases,
    }


def validate_report(receipt, data):
    schema = load_json(SCHEMA)
    Draft202012Validator.check_schema(schema)
    Draft202012Validator(schema).validate(receipt)
    # In addition to shape, enforce exact frozen coverage and internal status
    # consistency. This reader is not a cryptographic proof of executable runs.
    definitions = [{k: c[k] for k in CASE_FIELDS} for c in receipt["cases"]]
    require(definitions == plan(data), "missing, duplicated or changed planned cases")
    binary_hash = receipt["backends"]["cli_cpu"]["binary_sha256"]
    require(receipt == report(data, receipt["cases"], binary_hash),
            "report capability/status summary disagrees with frozen contract")
    for case in receipt["cases"]:
        status = case["actual_status"]
        values = ("command", "elapsed_seconds", "output_bytes", "recipe_sha256")
        if receipt["mode"] == "plan":
            require(status == "not_run" and all(case[k] is None for k in values) and
                    all(case[k] is None for k in ("comparison", "failure", "metrics")),
                    "plan cannot contain run evidence")
            continue
        require(status != "not_run" and all(case[k] is not None for k in values),
                "CLI run must receipt every planned case")
        require(len(case["command"]) == 6 and case["command"][1] == "export" and
                case["command"][2::2] == ["--recipe", "--out"],
                "unexpected CLI command")
        expected = "pass" if case["gate"] == "asset_v1_frozen" else "observed"
        if status == "failed":
            require(case["failure"] is not None, "failure reason missing")
        else:
            require(status == expected and case["metrics"] is not None and
                    case["failure"] is None and
                    (case["comparison"] is not None) == (expected == "pass"),
                    "unsupported pass or missing evidence")
            if status == "pass":
                require(set(case["comparison"]) == set(asset_contract.TOLERANCE),
                        "Asset V1 comparison fields changed")
                require(all(row["absolute_tolerance"] == asset_contract.TOLERANCE[field] and
                            row["max_absolute_error"] <= row["absolute_tolerance"]
                            for field, row in case["comparison"].items()),
                        "Asset V1 tolerance was exceeded or changed")
    # Disallow nonfinite numbers even if created by a direct Python caller.
    json.dumps(receipt, allow_nan=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--plan-only", action="store_true", help="receipt without running any backend")
    mode.add_argument("--cli-bin", type=Path, help="existing locally built reachin-cli")
    mode.add_argument("--check-report", type=Path, help="validate receipt shape and status consistency")
    parser.add_argument("--out", type=Path, help="new output directory (never overwritten)")
    parser.add_argument("--timeout", type=int, default=90, help="per-CLI-export timeout in seconds")
    args = parser.parse_args()
    try:
        data = contract.load()
        contract.validate(data)
        if args.check_report:
            require(args.out is None, "--out not used with --check-report")
            validate_report(load_json(args.check_report), data)
            print("Hosiery runner receipt shape/status OK (not re-execution)")
            return
        require(args.out is not None and 1 <= args.timeout <= 600, "need --out and positive bounded timeout")
        binary = args.cli_bin.resolve() if args.cli_bin else None
        if binary:
            require(binary.is_file(), "missing CLI executable; use --plan-only for an unavailable run")
        binary_hash = sha256(binary) if binary else None
        root = args.out.resolve()
        root.mkdir(parents=True, exist_ok=False)
        cases = [initial_case(d) for d in plan(data)]
        if binary:
            for case in cases:
                run_case(data, case, binary, root, args.timeout)
            require(sha256(binary) == binary_hash, "CLI binary changed during execution")
        receipt = report(data, cases, binary_hash)
        validate_report(receipt, data)
        write_json(root / "report.json", receipt)
        statuses = ", ".join(f"{c['id']}={c['actual_status']}" for c in cases)
        print(f"Hosiery CPU runner ({receipt['mode']}): {statuses}. No host/physical results.")
        if any(c["actual_status"] == "failed" for c in cases):
            parser.exit(1, f"Inspect failed cases in {root / 'report.json'}\n")
    except (ValueError, OSError, KeyError, TypeError, asset_contract.ValidationError) as error:
        parser.exit(1, f"Hosiery runner: {error}\n")


if __name__ == "__main__":
    main()
