"""Measure the public neutral GLB render-budget control in Blender 5.3 (#115)."""

import argparse
import hashlib
import json
import math
import struct
import sys
import time
from pathlib import Path

MODES = {"original": 1, "4x": 4, "16x": 16}
ADJACENT = (("original", "4x"), ("4x", "16x"))
MAX_TRIANGLES = 131072
TEXTURES = {
    "BaseColor.png", "Normal.png", "ORM.png", "DenierStretchAlpha.png",
    "MicroDetail_Normal.png", "BodyOcclusionMask.png", "Displacement16.png",
}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def glb_contents(path):
    # Portable proof that the ordinary importer sees the same embedded material
    # and images in every package. Only the pinned production GLB form is used.
    import numpy as np

    require(28 <= path.stat().st_size <= 96 * 1024**2, "invalid or oversized GLB")
    raw = path.read_bytes()
    magic, version, size, length, chunk = struct.unpack_from("<4sIII4s", raw)
    require((magic, version, size, chunk) == (b"glTF", 2, len(raw), b"JSON"),
            "invalid GLB header")
    doc = json.loads(raw[20:20 + length])
    binary_length, binary_kind = struct.unpack_from("<I4s", raw, 20 + length)
    binary = memoryview(raw)[28 + length:]
    require(binary_kind == b"BIN\0" and binary_length == len(binary), "invalid BIN")
    require(len(doc["buffers"]) == 1 and "uri" not in doc["buffers"][0],
            "expected one embedded GLB buffer")
    require(len(doc["meshes"]) == 1 and len(doc["materials"]) == 1,
            "only the single-stock mesh asset is supported")
    require(not doc.get("animations"), "neutral engineering GLB required")
    primitives = doc["meshes"][0]["primitives"]
    require(len(primitives) == 1 and primitives[0].get("mode", 4) == 4
            and primitives[0].get("material") == 0,
            "expected a triangle mesh with one material")
    def view_bytes(view_index):
        require(type(view_index) is int and 0 <= view_index < len(doc["bufferViews"]),
                "invalid GLB buffer view")
        view = doc["bufferViews"][view_index]
        start = view.get("byteOffset", 0)
        count = view["byteLength"]
        require(view["buffer"] == 0 and "byteStride" not in view
                and type(start) is int and type(count) is int
                and 0 <= start < start + count <= len(binary),
                "invalid or interleaved GLB buffer view")
        return binary[start:start+count]

    def accessor(index, semantic, component, width, dtype):
        require(type(index) is int and 0 <= index < len(doc["accessors"]),
                "invalid GLB accessor index")
        acc = doc["accessors"][index]
        count = acc["count"]
        data = view_bytes(acc["bufferView"])
        offset = acc.get("byteOffset", 0)
        item = np.dtype(dtype).itemsize
        require(acc["type"] == semantic and acc["componentType"] == component
                and not acc.get("normalized", False) and "sparse" not in acc
                and type(count) is int and 0 < count <= 3 * MAX_TRIANGLES
                and type(offset) is int and 0 <= offset and offset % item == 0
                and offset + count * width * item <= len(data),
                "unsupported or invalid production GLB accessor")
        return np.frombuffer(data, dtype=dtype, count=count * width, offset=offset)

    p = primitives[0]
    require("targets" not in p, "morph geometry not supported")
    positions = accessor(p["attributes"]["POSITION"], "VEC3", 5126, 3, "<f4").reshape(-1, 3)
    indices = accessor(p["indices"], "SCALAR", 5125, 1, "<u4")
    require(len(indices) % 3 == 0 and int(indices.max()) < len(positions)
            and np.isfinite(positions).all(), "invalid GLB triangle indices or positions")
    triangles = positions[indices].reshape(-1, 3, 3)
    images = []
    for img in doc["images"]:
        require("uri" not in img, "external image in GLB")
        images.append([img["mimeType"], hashlib.sha256(view_bytes(img["bufferView"])).hexdigest()])
    require(images, "missing embedded textures")
    signature = [doc["materials"], doc["textures"], doc.get("samplers", []), images]
    return triangles, signature


def package(directory):
    recipe_path = directory / "recipe.rsk.json"
    manifest_path = directory / "manifest.json"
    asset = directory / "stocking_lod0.glb"
    recipe = read(recipe_path)
    manifest = read(manifest_path)
    require(manifest["body_mesh_source"] == "builtin_cc0_female_lower",
            "only the public Standard CC0 neutral fixture is supported")
    require(manifest["accessories"]["part_count"] == 0
            and manifest["accessories"]["count"] == 0,
            "accessories are outside the single-stock control")
    pose = recipe["pose"]
    require(pose["preset"] in {"a_pose", "relaxed"}
            and all(pose.get(k) == 0 for k in ("knee_bend", "hip_shift", "heel_arch"))
            and pose.get("animate_walk") is False,
            "only a neutral engineering export (no display pose) is supported")
    require(recipe["silhouette"]["thigh_squish"] == 0
            and recipe["export"]["fit_basis"] == "target_neutral",
            "target-neutral export without squish required")
    mode = recipe["export"].pop("render_triangle_budget")["mode"]
    mode_scale = MODES[mode]
    report = manifest["render_triangle_budget"]
    original = report["original_triangles"]
    require(type(original) is int and 0 < original <= MAX_TRIANGLES, "invalid original count")
    count = original * mode_scale
    require(count <= MAX_TRIANGLES and report == {
        "original_triangles": original, "target_triangles": count, "actual_triangles": count,
        "subdivision_levels": tuple(MODES).index(mode), "shortfall": None,
    }, "invalid or short render-budget receipt")
    triangles, signature = glb_contents(asset)
    require(len(triangles) == manifest["lod_budgets"]["lod0_tris"] == count,
            "GLB triangle count differs")
    require(manifest["lod_budgets"]["accessory_lod0_tris"] == 0, "accessory geometry present")
    textures = {p.name: sha(p) for p in (directory / "textures").glob("*.png")}
    require(TEXTURES.issubset(textures), "incomplete package maps")
    material_path = directory / "openpbr_material.json"
    return {
        "asset": asset, "mode": mode, "count": count, "recipe": recipe,
        "original": original, "triangle_positions": triangles,
        "embedded_material": signature, "baked_textures": textures,
        "baked_material_sha256": sha(material_path),
        "file_sha256": {"recipe": sha(recipe_path), "manifest": sha(manifest_path), "glb": sha(asset)},
    }


def same_source(a, b):
    require(a["original"] == b["original"], "coarse triangle count changed")
    for k in ("recipe", "embedded_material", "baked_textures", "baked_material_sha256"):
        require(a[k] == b[k], "uncontrolled package change: " + k)


def dyadic_children(triangles, n, np):
    # Fixed producer face order and winding; MikkTSpace splits vertex IDs, not
    # corner POSITION or indices' order. Compute in f64 before rounding to f32
    # (a 16x mesh is divided directly from 1x, never rounded through 4x).
    coords = []
    for b in range(n):
        for c in range(n - b):
            coords.append(((b, c), (b + 1, c), (b, c + 1)))
            if c + 1 < n - b:
                coords.append(((b + 1, c), (b + 1, c + 1), (b, c + 1)))
    b, c = np.asarray(coords, dtype=np.float64).transpose(2, 0, 1) / n
    a = 1.0 - b - c
    p, q, r = triangles.astype(np.float64).transpose(1, 0, 2)
    return ((p[:, None, None, :] * a[None, :, :, None]
             + q[:, None, None, :] * b[None, :, :, None])
            + r[:, None, None, :] * c[None, :, :, None]).astype("<f4").reshape(-1, 3, 3)


def pair(a, b, origin=None):
    import numpy as np

    require((a["mode"], b["mode"]) in ADJACENT, "run adjacent tiers in order; 64x is not supported")
    same_source(a, b)
    if a["mode"] == "original":
        require(origin is None, "the first pair already includes the 1x origin")
        origin = a
    else:
        require(origin is not None and origin["mode"] == "original", "4x/16x needs the original GLB")
        same_source(origin, a)
    for entry in (a, b):
        n = math.isqrt(MODES[entry["mode"]])
        expected = dyadic_children(origin["triangle_positions"], n, np)
        require(np.array_equal(entry["triangle_positions"], expected),
                "GLB POSITION/index witness differs from ordered dyadic children: " + entry["mode"])
    return origin


def load_stock(bpy, entry, surface):
    before = set(bpy.context.scene.objects)
    require("FINISHED" in bpy.ops.import_scene.gltf(filepath=str(entry["asset"])),
            "failed ordinary glTF import")
    created = set(bpy.context.scene.objects) - before
    stock, = [o for o in created if o.type == "MESH" and any(s.material for s in o.material_slots)]
    require(len(stock.data.materials) == 1 and stock.data.shape_keys is None,
            "unsupported material slots or morph targets")
    evaluated, _, receipt = surface(stock)
    require(receipt["triangles"] == entry["count"], "imported triangle count mismatch")
    world = stock.matrix_world.copy()
    local = [world @ v.co for v in stock.data.vertices]
    # No modifiers run during the fixed-domain geometry comparison. Prove the
    # imported bind result before omitting skinning. Never use a posed asset.
    require(len(local) == len(evaluated)
            and all(math.dist(p, q) <= 1e-6 for p, q in zip(local, evaluated)),
            "asset is not an unchanged bind-pose mesh")
    mesh = stock.data
    for obj in sorted(created, key=lambda o: o.name):
        bpy.data.objects.remove(obj, do_unlink=True)
    return mesh, world


def luma(data, height, width, np):
    # Match the #102 first-hit masks' top-left indexing, once at the boundary.
    rgba = np.asarray(data, dtype=np.float32).reshape(height, width, 4)[::-1]
    return rgba[:, :, :3].astype(np.float64) @ np.array([.2126, .7152, .0722])


def delta(a, b, region, np):
    count = int(region.sum())
    if count < 16:
        return {"pixels": count, "status": "insufficient"}
    d = b[region] - a[region]
    return {
        "pixels": count, "status": "observed",
        "signed_mean_luma": float(np.mean(d)),
        "p95_abs_luma": float(np.percentile(np.abs(d), 95)),
        "max_abs_luma": float(np.max(np.abs(d))),
        "luma_p95_minus_p50": [
            float(np.percentile(x[region], 95) - np.percentile(x[region], 50))
            for x in (a, b)
        ],
    }


def compare_pixels(a, b, replay, independent, m0, m1, np):
    s0, s1 = (m["owner"] == 1 for m in (m0, m1))
    both = s0 & s1
    require(np.array_equal(m0["bare_owner"], m1["bare_owner"]), "fixed backing rays changed")
    require(int(both.sum()) >= 16, "insufficient common garment coverage")
    rows = []
    for side, label in ((1, "left"), (2, "right")):
        for zone, name in enumerate(("thigh", "knee", "calf", "ankle", "instep"), 1):
            use = both & (m0["side"] == side) & (m1["side"] == side) & (m0["region"] == zone) & (m1["region"] == zone)
            rows.append({"side": label, "region": name, "candidate": delta(a, b, use, np),
                         "same_seed_replay": delta(a, replay, use, np),
                         "independent_seed": delta(a, independent, use, np)})
    return {
        "first_hit_symmetric_difference_pixels": int((s0 ^ s1).sum()),
        "first_hit_union_pixels": int((s0 | s1).sum()),
        "first_hit_iou": float(both.sum() / (s0 | s1).sum()),
        "common_pixels": delta(a, b, both, np),
        "same_seed_replay": delta(a, replay, both, np),
        "independent_seed": delta(a, independent, both, np),
        "regions": rows,
    }


def render_pair(args, a, b, origin):
    import bpy
    import numpy as np

    require(bpy.app.version[:2] == (5, 3), "Blender 5.3 required")
    here = Path(__file__).resolve().parent
    sys.path[:0] = [str(here), str(here.parent)]
    import audit
    from capture import graph, render_lock
    from masks import first_hits
    from check_blender53_managed_visual import (
        BODY, HEIGHT, WIDTH, read_bundled_body, render, setup_scene, surface,
    )

    args.out.mkdir(parents=True, exist_ok=False)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mesh_a, world_a = load_stock(bpy, a, surface)
    mesh_b, world_b = load_stock(bpy, b, surface)
    require(world_a == world_b, "imported garment placement changed")
    material, = mesh_a.materials
    mesh_b.materials[0] = material
    stock = bpy.data.objects.new("Fixed garment", mesh_a)
    bpy.context.scene.collection.objects.link(stock)
    stock.matrix_world = world_a
    body = read_bundled_body()
    scene, _, _ = setup_scene()
    scene.cycles.samples = args.samples
    scene.cycles.seed = args.seed
    observations = {}
    geometry_domain = {}
    controls = None

    def draw(label, mesh, seed, record_mask=False):
        nonlocal controls
        stock.data = mesh
        scene.cycles.seed = seed
        bpy.context.view_layer.update()
        fixed, packed = render_lock(scene, stock, body)
        garment = fixed["geometry"].pop(stock.name)
        if label in ("a-restore", "a-independent"):
            require(garment == observations["a-baseline"]["stocking_geometry"],
                    "restored garment geometry differs from baseline")
        # render_lock fingerprints the stage, not light emitter objects. The
        # one in-memory scene contains only the fixed setup_scene emitters.
        lights = [
            {"matrix": [list(row) for row in obj.matrix_world], "power": obj.data.energy,
             "shape": obj.data.shape, "width": obj.data.size, "height": obj.data.size_y,
             "rgb": list(obj.data.color), "hidden": obj.hide_render}
            for obj in sorted(scene.objects, key=lambda o: o.name) if obj.type == "LIGHT"
        ]
        observed = audit.canonical_hash([fixed, lights, graph(material.node_tree)])
        require(controls is None or controls == observed, "camera/lighting/backing/material drift")
        controls = observed
        mask_sha = None
        if record_mask:
            mask = first_hits(scene, packed)
            geometry_domain[label] = mask
            mask_path = args.out / (label + "-first-hit.npz")
            np.savez_compressed(mask_path, **mask)
            mask_sha = sha(mask_path)
        started = time.monotonic()
        path = args.out / (label + ".exr")
        data = render(scene, path)
        observations[label] = {"seed": seed, "render_and_readback_seconds": time.monotonic() - started,
                               "linear_exr_sha256": sha(path), "first_hit_sha256": mask_sha,
                               "triangles": len(mesh.polygons), "stocking_geometry": garment}
        return luma(data, HEIGHT, WIDTH, np)

    start = draw("a-baseline", mesh_a, args.seed, True)
    candidate = draw("b-candidate", mesh_b, args.seed, True)
    restore = draw("a-restore", mesh_a, args.seed)
    repeat = draw("a-independent", mesh_a, args.seed + 1)
    score = compare_pixels(start, candidate, restore, repeat,
                           geometry_domain["a-baseline"], geometry_domain["b-candidate"], np)
    report = {
        "schema": "reachin.public-neutral-geometry-budget.v1",
        "producer_source_claim": args.source,
        "source_authentication": "caller-declared commit; package bytes and dyadic geometry independently checked",
        "origin_glb_sha256": origin["file_sha256"]["glb"],
        "blender": bpy.app.version_string,
        "build": bpy.app.build_hash.decode(), "device": "Cycles CPU",
        "scope": "ordinary GLB bind pose, fixed Standard CC0 scene, uniform linear control only",
        "does_not_measure": ["curvature reconstruction", "posed fit", "physical pressure", "photo match"],
        "body_source_sha256": sha(BODY), "shared_stage_sha256": controls,
        "width": WIDTH, "height": HEIGHT, "samples": args.samples, "observations": observations,
        "inputs": [{"mode": e["mode"], "triangles": e["count"], "sha256": e["file_sha256"]}
                   for e in (a, b)],
        "metrics": score,
    }
    with (args.out / "report.json").open("x", encoding="utf-8") as f:
        json.dump(report, f, indent=2, allow_nan=False)
        f.write("\n")
    print("GEOMETRY_BUDGET_REPORT", sha(args.out / "report.json"))


def main(argv):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("baseline", type=Path)
    p.add_argument("candidate", type=Path)
    p.add_argument("--out", type=Path)
    p.add_argument("--origin", type=Path, help="required original package for the 4x/16x pair")
    p.add_argument("--source", help="caller-declared producer commit; not a signed build receipt")
    p.add_argument("--samples", type=int, default=20)
    p.add_argument("--seed", type=int, default=37)
    p.add_argument("--inspect-only", action="store_true", help="verify packages without Blender")
    args = p.parse_args(argv)
    a, b = package(args.baseline.resolve()), package(args.candidate.resolve())
    origin = pair(a, b, package(args.origin.resolve()) if args.origin else None)
    if args.inspect_only:
        print(json.dumps([{"mode": e["mode"], "triangles": e["count"], "sha256": e["file_sha256"]}
                          for e in (a, b)], indent=2))
    else:
        require(args.out is not None and args.source is not None and len(args.source) == 40
                and all(c in "0123456789abcdef" for c in args.source)
                and 1 <= args.samples <= 128 and 0 <= args.seed < 2147483647,
                "new --out, exact --source commit, 1..128 --samples and valid --seed required")
        render_pair(args, a, b, origin)


if __name__ == "__main__":
    main(sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:])
