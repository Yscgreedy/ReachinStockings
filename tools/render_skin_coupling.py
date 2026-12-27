"""#232 controlled direct-light fixture. Run with Blender 5.3, factory startup."""

import argparse
import json
import sys
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_hosiery_samples as contract
import render_optical_coupon_blender as coupon
from blender_compare_worker import load_normalized_body_obj
from skin_metrics import MIN_REGION_PIXELS, REQUIRED_ZONES, SAMPLE_STRETCHES, edge, summary

SKINS = [(0.12, 0.052, 0.031), (0.38, 0.183, 0.108), (0.72, 0.46, 0.33)]
LIGHTS = [(0.55, -1.4, 0.85), (-0.95, -1.1, 0.85)]
W, H = 128, 384
STEP = 0.96 / H
EYE = Vector((0, -1, 0.364)).normalized()
UP = Vector((0, EYE.z, -EYE.y))
CENTER = Vector((0.127, 0, 0.38))
REGIONS = {"thigh": 0.68, "knee": 0.46, "calf": 0.30, "ankle": 0.115, "instep": 0.065}


def capture(scene, out, name):
    path = out / (name + ".exr")
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    if any(t != 2 for t in coupon.exr_channels(path).values()):
        raise ValueError("expected float EXR")
    img = bpy.data.images.load(str(path), check_existing=False)
    try:
        pixels = np.empty(len(img.pixels), dtype=np.float32)
        img.pixels.foreach_get(pixels)
        rgb = pixels.reshape(img.size[1], img.size[0], 4)[:, :, :3]
        if not np.isfinite(rgb).all():
            raise ValueError(name)
        return rgb
    finally:
        bpy.data.images.remove(img)


def zones(body, shell):
    # Only accept rays hitting the front layer before the registered skin.
    groups = {}
    for y in range(H):
        for x in range(W):
            start = CENTER + EYE * 2 + UP * ((y + 0.5 - H / 2) * STEP)
            start.x += (x + 0.5 - W / 2) * STEP
            if start.x <= 0:
                continue
            hit, p, n, _ = shell.ray_cast(start, -EYE)
            ok, q, normal, _ = body.ray_cast(start, -EYE)
            if not hit or not ok or normal.dot(EYE) <= 0 or n.dot(EYE) <= 0 or p.y >= q.y:
                continue
            for region, height in REGIONS.items():
                if abs(q.z - height) > (0.022 if region == "instep" else 0.015):
                    continue
                if region == "instep" and q.y > -0.085:
                    continue
                mu = min(1.0, n.dot(EYE))
                band = "front" if mu >= 0.8 else "middle" if mu >= 0.55 else "rim"
                groups.setdefault((region, band), []).append((y, x, mu, (q - p).length * 1000))
                break
    return groups


def observe(groups, row, bare, combined, shadow, yarn, gain):
    rows = []
    for (region, band), points in sorted(groups.items()):
        y, x, mu, depth = np.array(points).T
        idx = (y.astype(int), x.astype(int))
        # Exclude dim skin. Low transmitted signal remains a valid near-zero estimate.
        keep = bare[idx].mean(axis=1) > 0.002
        result = {
            "region": region,
            "band": band,
            "accepted": int(keep.sum()),
            "dim": int((~keep).sum()),
        }
        rows.append(result)
        if not keep.any():
            continue

        def mean(image, idx=idx, keep=keep):
            return image[idx][keep].mean(axis=0).tolist()

        expected = np.array(row["reference"])[np.rint(mu[keep] * 1000).astype(int)].mean()
        result.update(
            view_deg=float(np.degrees(np.arccos(mu[keep])).mean()),
            ray_depth_mm=float(depth[keep].mean()),
            transmission_rgb=mean(gain),
            reference=float(expected),
            error_rgb=(np.array(mean(gain)) - expected).tolist(),
            delta_rgb=mean(combined - bare),
            shadow_delta_rgb=mean(shadow - bare),
            yarn_rgb=mean(yarn),
            skin_rgb=mean(bare),
        )
    return rows


def material(row):
    from reachin_stockings import materials

    mat, caps, _ = coupon.synthetic_stocking(
        bpy.context.scene, materials, {"synthetic_material": row}
    )
    if caps["optics_mode"] != "optics_v1":
        raise ValueError(caps)
    return mat


def plane_controls(scene, cam, lamp, skin, backing, emit, rows, mats, render):
    scene.render.resolution_x, scene.render.resolution_y = 192, 32
    scene.cycles.samples = max(32, scene.cycles.samples)
    cam.data.ortho_scale = 0.024
    cam.location = (0, 0, 2)
    cam.rotation_euler = (0, 0, 0)
    coupon.locate(lamp, 0, 0, 1.5)
    receiver = coupon.plane(scene, "Receiver", 0.10, 0)
    receiver.data.materials.append(skin)
    cloth = coupon.plane(scene, "Layer", 0.06, 0)
    cloth.location.z = 0.001
    cloth.data.materials.append(mats[0])
    cloth.hide_render = True
    bare = render("plane-bare")
    cloth.hide_render = False
    cloth.data.materials[0] = material(dict(rows[0], optics_rgb8=[0, 0, 0]))
    empty = render("plane-holes")
    receiver.data.materials[0] = backing
    emit.inputs["Strength"].default_value = 1
    holes_white = render("plane-holes-white")
    emit.inputs["Strength"].default_value = 0
    holes_black = render("plane-holes-black")
    cloth.data.materials[0] = material(dict(rows[0], optics_rgb8=[255, 0, 0]))
    emit.inputs["Strength"].default_value = 0
    black = render("plane-opaque-black")
    emit.inputs["Strength"].default_value = 1
    white = render("plane-opaque-white")
    receiver.data.materials[0] = skin
    cloth.data.materials[0] = mats[0]
    both = render("plane-both")
    controls = {
        "hole_max": float(abs(holes_white - holes_black - 1).max()),
        "skin_mean_error": float(abs((empty - bare).mean(axis=(0, 1))).max()),
        "skin_pixel_max": float(abs(empty - bare).max()),
        "opaque_max": float(abs(white - black).max()),
    }
    for name, mat in [("skin", skin), ("yarn", mats[0])]:
        bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        spec = bsdf.inputs["Specular IOR Level"]
        old = spec.default_value
        spec.default_value = 0
        change = both - render("plane-no-" + name + "-spec")
        spec.default_value = old
        controls[name + "_spec_rgb"] = change.mean(axis=(0, 1)).tolist()
        if abs(change.mean()) < 1e-5:
            raise ValueError("unresponsive specular control: " + name)
    # Host-side ablation. Keep the layer visible while bypassing its direct shadow.
    cloth.visible_shadow = False
    unshadowed = render("plane-no-shadow")
    cloth.visible_shadow = True
    controls["shadow_delta_rgb"] = (both - unshadowed).mean(axis=(0, 1)).tolist()
    controls["restored_max"] = float(abs(render("plane-restored") - both).max())
    cloth.hide_render = True
    controls["disabled_max"] = float(abs(render("plane-disabled") - bare).max())
    if (
        controls["skin_mean_error"] > 0.001
        or max(controls[k] for k in ("hole_max", "opaque_max", "disabled_max", "restored_max"))
        > 1e-5
    ):
        raise ValueError(controls)
    coupon.locate(lamp, 32, 0, 1.5)
    baseline = render("edge-bare")
    cloth.hide_render = False
    cloth.visible_camera = False
    cloth.location.x = 0.03
    controls["edges"] = {}
    for ri in (0, 2):
        cloth.data.materials[0] = mats[ri]
        for gap in (0, 1, 4):
            cloth.location.z = max(0.05, gap) / 1000
            key = f"edge-r{ri}-g{gap}"
            profile = (render(key) / baseline).mean(axis=(0, 2)).tolist()
            measurement = edge(profile, 24 / 192)
            if measurement is None:
                raise ValueError("missing shadow transition: " + key)
            # A double-applied offset shifts even the contact shadow by ~0.6 mm.
            geometric = -1000 * cloth.location.z * np.tan(np.radians(32))
            if abs(measurement["center_mm"] - geometric) > 0.25:
                raise ValueError("shadow center differs from projected geometry: " + key)
            controls["edges"][key] = measurement
        widths = [controls["edges"][f"edge-r{ri}-g{g}"]["blur_10_90_mm"] for g in (0, 1, 4)]
        if not widths[0] < widths[1] < widths[2]:
            raise ValueError("unexpected shadow width response")
    return controls


def main(args):
    if not 1 <= args.samples <= 2048:
        raise ValueError("invalid samples")
    data = contract.load()
    contract.validate(data)
    rows = json.loads(args.inputs.read_bytes())
    if tuple((r["sample"], r["hoop"], r["axial"]) for r in rows) != SAMPLE_STRETCHES:
        raise ValueError("unexpected sample matrix")
    if [r["optics_rgb8"] for r in rows] != [[159, 60, 0], [116, 66, 0], [0, 0, 252], [0, 0, 216]]:
        raise ValueError("frozen #232 optics changed, review UE probes")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if bpy.data.colorspace.working_space_interop_id != "lin_rec709_scene":
        raise ValueError("expected linear Rec.709")
    sys.path.insert(0, str(contract.ROOT / "plugins/blender"))
    bpy.ops.preferences.addon_enable(module="reachin_stockings")
    scene, cam, lamp = coupon.setup(
        {
            "resolution": H,
            "ortho_width_m": 0.96,
            "blender_light_power_w": 120,
            "light_side_m": 0.55,
        },
        23101,
        args.samples,
    )
    scene.render.threads_mode = "AUTO"
    scene.render.resolution_x = W
    cam.location = CENTER + EYE * 2
    cam.rotation_euler = (CENTER - cam.location).to_track_quat("-Z", "Y").to_euler()
    body = load_normalized_body_obj(
        contract.ROOT / data["assets"]["cc0_female_standard"]["path"], "Host", [0, 0, 0]
    )
    skin = body.data.materials[0]
    base = skin.node_tree.nodes["Principled BSDF"].inputs["Base Color"]
    backing, emit = coupon.node_material("Backing", "ShaderNodeEmission")
    backing.cycles.emission_sampling = "NONE"
    shell = body.copy()
    shell.data = body.data.copy()
    scene.collection.objects.link(shell)
    shell.data.polygons.foreach_set("use_smooth", [False] * len(shell.data.polygons))
    mats = [material(row) for row in rows]
    report = {
        "camera_m": list(cam.location),
        "target_m": list(CENTER),
        "ortho_height_m": STEP * H,
        "resolution": [W, H],
        "skin_roughness": 0.58,
        "contact_bias_mm": 0.05,
        "roi_heights_m": REGIONS,
        "source": "synthetic_vertex_normal_offset",
        "color": "scene-linear Rec.709",
        "light_side_m": 0.55,
        "light_power_W": 120,
        "extra_contact_ao": False,
        "samples": args.samples,
        "blender": bpy.app.version_string,
        "seed": 23101,
        "skins": SKINS,
        "lights": LIGHTS,
        "inputs_sha256": coupon.get_digest(args.inputs),
        "adapter_sha256": coupon.get_digest(Path(__file__)),
        "ue_full_leg": "unverified",
        "physical": "uncalibrated",
        "cases": [],
    }

    def render(name):
        return capture(scene, out, name)

    geometry = {}
    for li, position in enumerate(LIGHTS):
        lamp.location = position
        lamp.rotation_euler = (CENTER - lamp.location).to_track_quat("-Z", "Y").to_euler()
        shell.hide_render = True
        bare = []
        for si, color in enumerate(SKINS):
            base.default_value = (*color, 1)
            bare.append(render(f"l{li}-s{si}-skin"))
        shell.hide_render = False
        for gap in (0, 1, 4):
            # Rebuild from the original. Small positive contact bias avoids coincident surfaces.
            for v, src in zip(shell.data.vertices, body.data.vertices):
                v.co = src.co + src.normal * (max(0.05, gap) / 1000)
            shell.data.update()
            bpy.context.view_layer.update()
            if gap not in geometry:
                geometry[gap] = zones(body, shell)
            groups = geometry[gap]
            undersampled = {
                f"{region}/{band}": len(groups.get((region, band), ()))
                for region, band in sorted(REQUIRED_ZONES)
                if len(groups.get((region, band), ())) < MIN_REGION_PIXELS
            }
            if undersampled:
                raise ValueError(f"insufficient registered rays at {gap} mm: {undersampled}")
            for ri, row in enumerate(rows):
                shell.data.materials[0] = mats[ri]
                tag = f"l{li}-g{gap}-r{ri}"
                body.data.materials[0] = backing
                emit.inputs["Strength"].default_value = 0
                yarn = render(tag + "-yarn")
                emit.inputs["Strength"].default_value = 1
                gain = render(tag + "-white") - yarn
                body.data.materials[0] = skin
                for si, color in enumerate(SKINS):
                    base.default_value = (*color, 1)
                    key = tag + f"-s{si}"
                    combined = render(key + "-combined")
                    shell.visible_camera = False
                    shadow = render(key + "-shadow")
                    shell.visible_camera = True
                    r, g, b = row["optics_rgb8"]
                    report["cases"].append(
                        {
                            "key": key,
                            "sample": row["sample"],
                            "light": li,
                            "gap_mm": gap,
                            "skin": si,
                            "hoop": row["hoop"],
                            "axial": row["axial"],
                            "optics_rgb8": row["optics_rgb8"],
                            "dynamic_coverage": r / 255,
                            "static_opacity": b / 255,
                            "normal_transmission": 1 - (r - g + b) / 255,
                            "regions": observe(groups, row, bare[si], combined, shadow, yarn, gain),
                        }
                    )
    body.hide_render = shell.hide_render = True
    report["plane"] = plane_controls(scene, cam, lamp, skin, backing, emit, rows, mats, render)
    report["plane"]["samples"] = scene.cycles.samples
    _, errors = summary(report)
    if max(errors) > 0.1:
        raise ValueError("large linear transmission discrepancy")
    (out / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--inputs", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--samples", type=int, default=16)
    main(parser.parse_args(sys.argv[sys.argv.index("--") + 1 :]))
