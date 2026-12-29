"""Probe both projections using the independent Blender camera API and audited first-hit barycentrics."""

import argparse
import json
import sys
from pathlib import Path

import numpy as np
from bpy_extras.object_utils import world_to_camera_view
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).parent))
from capture import config, render_lock
from masks import widths, canon, digest, first_hits


def verify(fixture, output):
    case = json.loads(fixture.read_text())
    for src in case["sources"].values():
        for key in ("blend", "recipe"):
            src[key] = str((fixture.parent / src[key]).resolve())
    m = json.loads((output / "manifest.json").read_text())
    opts = argparse.Namespace(
        percent=m["percent"], samples=m["samples"], seed=m["seed"]
    )
    scene, stock, body, _ = config(case, "native", opts)
    fixed, packed = render_lock(scene, stock, body)
    if digest(canon(fixed)) != m["fixed_stage_sha256"]:
        raise ValueError("fixture scene differs from recorded stage")
    reconstructed = first_hits(scene, packed)
    _, tris, posed, _, _ = next(s for s in packed[1] if s[0] == 1)
    w, h = widths(scene)
    with np.load(output / "first-hit.npz", allow_pickle=False) as mask:
        for name, data in reconstructed.items():
            if not np.array_equal(data, mask[name], equal_nan=True):
                raise ValueError("source reprojection differs: " + name)
        if not np.array_equal(tris, mask["stock_triangle_vertices"]):
            raise ValueError("source triangle map drift")
        r, c = np.where(mask["owner"] == 1)
        if len(r) < 16:
            raise ValueError("too few geometric samples")
        indices = np.linspace(0, len(r) - 1, min(1000, len(r))).astype(int)
        max_error = 0.0
        errors = []
        for y, x in zip(r[indices], c[indices]):
            t = tris[mask["source_triangle"][y, x]]
            xyz = np.einsum("i,ij->j", mask["barycentric"][y, x], posed[t])
            proj = world_to_camera_view(scene, scene.camera, Vector(xyz))
            dx = proj.x * w - (x + 0.5)
            dy = (1.0 - proj.y) * h - (y + 0.5)
            errors.append(float(np.hypot(dx, dy)))
        max_error = max(errors)
        if not max_error < 0.02:
            raise ValueError(f"pixel-center reprojection error {max_error:.7f}")
    print(
        json.dumps(
            {
                "sample": m["sample"],
                "projection": scene.camera.data.type,
                "samples": len(indices),
                "max_reprojection_error_pixels": max_error,
            }
        )
    )


p = argparse.ArgumentParser(description=__doc__)
p.add_argument("--fixture", type=Path, required=True)
p.add_argument("--capture", type=Path, required=True)
args = p.parse_args(sys.argv[sys.argv.index("--") + 1 :])
verify(args.fixture.resolve(), args.capture.resolve())
