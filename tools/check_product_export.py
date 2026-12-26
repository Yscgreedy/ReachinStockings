"""Strict byte-parity receipt for the two actual #60 CLI entry points.

This does not validate mesh, material or rendering semantics. The existing
Asset V1, GLB delivery, and native Blender checks do that on the exported assets.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

FILES = frozenset({
    "textures/BaseColor.png", "textures/Normal.png", "textures/ORM.png",
    "textures/DenierStretchAlpha.png", "textures/MicroDetail_Normal.png",
    "textures/BodyOcclusionMask.png", "textures/Displacement16.png",
    "textures/OpticsV1.png",
    "stocking_lod0.glb", "stocking_lod1.glb", "stocking_lod2.glb",
    "stocking_subd.obj", "recipe.rsk.json", "openpbr_material.json",
    "stocking.mtlx", "import_blender.py", "UE5_Stocking_Material.hlsl",
    "Unity_Stocking.hlsl", "Godot4_Stocking.gdshader", "manifest.json",
})
BODY_ID = "builtin_cc0_female_lower"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def files(root: Path):
    require(root.is_dir() and not root.is_symlink(), f"not a package directory: {root}")
    found = set()
    for item in root.rglob("*"):
        require(not item.is_symlink(), f"unexpected symlink: {item}")
        if item.is_dir():
            require(item.relative_to(root).as_posix() == "textures", f"unexpected directory: {item}")
            continue
        require(item.is_file(), f"not a regular package file: {item}")
        found.add(item.relative_to(root).as_posix())
    require(found == FILES, f"{root}: missing={sorted(FILES - found)}, extra={sorted(found - FILES)}")
    return found


def check(legacy: Path, product: Path, report_path: Path):
    require(legacy.resolve() != product.resolve(), "two independent CLI output directories required")
    require(files(legacy) == files(product), "package inventories differ")
    report = json.loads(report_path.read_text(encoding="utf-8"))
    require(report["report_version"] == 1 and report["status"] == "exported"
            and report["route"] == "legacy_recipe", "not a successful product export")
    require(type(report["file_count"]) is int and report["file_count"] == len(FILES),
            "reported product file count differs")
    require(report["effective_recipe"] == "recipe.rsk.json", "bad effective recipe path")
    require(report["display_camera"] is None, "unexpected #60 display camera")
    compiler = report["compiler_input"]
    require(compiler["solver_input"] == "legacy_input_available"
            and compiler["geometry_input"] == "legacy_input_available"
            and compiler["material_input"] == "legacy_input_available"
            and compiler["diagnostics"] == [], "legacy solver input not available")
    require(compiler["body_binding"] == {"bundled": {
        "mannequin": "cc0_female_standard", "manifest_id": BODY_ID,
    }}, "wrong authored body binding")
    require(compiler["hosts"] == {
        "cli_product_document": "legacy_input_available",
        "studio_product_document": "not_integrated",
        "blender_product_document": "not_integrated",
        "unreal_product_document": "not_integrated",
    }, "unexpected direct ProductDocument host routes")
    manifest = json.loads((product / "manifest.json").read_text(encoding="utf-8"))
    require(manifest["body_mesh_source"] == BODY_ID, "wrong exported body source")
    require(len(manifest["files"]) == len(FILES) and set(manifest["files"]) == FILES,
            "manifest does not describe the actual package")
    hashes = {}
    for name in sorted(FILES):
        original = (legacy / name).read_bytes()
        actual = (product / name).read_bytes()
        require(original == actual and bool(actual), f"not byte-identical: {name}")
        hashes[name] = hashlib.sha256(actual).hexdigest()
    return hashes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--legacy", type=Path, required=True)
    parser.add_argument("--product", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    hashes = check(args.legacy, args.product, args.report)
    print("PRODUCT_EXPORT_BYTE_PARITY_PASS", json.dumps({
        "files": len(hashes), "body_mesh_source": BODY_ID, "sha256": hashes,
    }, sort_keys=True))


if __name__ == "__main__":
    main()
