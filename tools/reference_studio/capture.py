"""Run with Blender 5.3 --background --disable-autoexec --python-exit-code 1 --python ... -- --help."""

import argparse
import hashlib
import json
import re
import sys
import time
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
from masks import camera_lock, canon, digest, first_hits, gather, widths

SCHEMA = "reachin.reference-studio.v1"
RIGS = {
    "strip": (0.66, 0.85, 0.09, 1.05),
    "broad": (0.66, 0.85, 0.80, 1.05),
    "rim": (-0.69, -0.64, 0.09, 1.05),
}
MATERIALS = (
    "native",
    "material",
    "low_oil_no_coat",
    "roughness_only",
    "micro_normal_toggle",
)
CHANNELS = (
    "glossy_direct",
    "glossy_indirect",
    "glossy_color",
    "transmission_direct",
    "transmission_indirect",
    "transmission_color",
)


def filehash(p):
    with Path(p).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write(path, payload):
    tmp = path.with_suffix(".part")
    tmp.write_text(
        json.dumps(payload, ensure_ascii=False, indent=2, allow_nan=False) + "\n",
        encoding="utf-8",
    )
    tmp.replace(path)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def norm(value):
    if isinstance(value, (bool, int, float, str)) or value is None:
        return value
    if hasattr(value, "name"):
        return value.name
    try:
        return [norm(v) for v in value]
    except TypeError:
        return str(value)


def graph(tree):
    if not tree:
        return None
    result = []
    for n in sorted(tree.nodes, key=lambda n: n.name):
        item = {
            "id": n.name,
            "type": n.bl_idname,
            "inputs": [
                (s.identifier, norm(s.default_value))
                for s in n.inputs
                if hasattr(s, "default_value")
            ],
            "settings": {
                p.identifier: norm(getattr(n, p.identifier))
                for p in n.bl_rna.properties
                if p.type in ("BOOLEAN", "ENUM", "INT", "FLOAT", "STRING")
                and not p.is_readonly
                and p.identifier
                not in (
                    "name",
                    "label",
                    "location",
                    "color",
                    "width",
                    "height",
                    "select",
                    "show_options",
                    "show_preview",
                    "show_texture",
                )
            },
        }
        if n.type == "TEX_IMAGE" and n.image:
            im = n.image
            require(
                im.packed_file is not None, "pack all image textures before capture"
            )
            item["image"] = [
                im.name,
                im.colorspace_settings.name,
                digest(bytes(im.packed_file.data)),
            ]
        if n.type == "GROUP":
            item["group"] = graph(n.node_tree)
        if hasattr(n, "color_ramp"):
            item["ramp"] = [
                n.color_ramp.interpolation,
                [(p.position, list(p.color)) for p in n.color_ramp.elements],
            ]
        result.append(item)
    return dict(
        nodes=result,
        links=sorted(
            (
                l.from_node.name,
                l.from_socket.identifier,
                l.to_node.name,
                l.to_socket.identifier,
            )
            for l in tree.links
        ),
    )


def render_lock(scene, stock, body):
    packed = gather(scene, stock, body)
    stage = packed[0]
    for name, row in stage.items():
        obj = scene.objects[name]
        if obj != stock:
            row["materials"] = [
                digest(canon(graph(m.node_tree))) if m else None
                for m in obj.data.materials
            ]
        row["object_ray_types"] = [
            bool(getattr(obj, "visible_" + r))
            for r in (
                "camera",
                "diffuse",
                "glossy",
                "transmission",
                "volume_scatter",
                "shadow",
            )
        ]
    return dict(
        camera=camera_lock(scene),
        geometry=stage,
        world=digest(canon(graph(scene.world.node_tree))),
        view=[
            scene.view_settings.view_transform,
            scene.view_settings.look,
            scene.view_settings.exposure,
            scene.view_settings.gamma,
        ],
        engine=scene.render.engine,
        path_settings={
            k: norm(getattr(scene.cycles, k))
            for k in (
                "samples",
                "max_bounces",
                "diffuse_bounces",
                "glossy_bounces",
                "transmission_bounces",
                "transparent_max_bounces",
                "sample_clamp_direct",
                "sample_clamp_indirect",
                "use_adaptive_sampling",
                "use_denoising",
                "use_animated_seed",
                "device",
            )
        },
        display_device=scene.display_settings.display_device,
        film_transparent=scene.render.film_transparent,
        frame=scene.frame_current,
    ), packed


def config(case, variant, args):
    inp = case["sources"][variant]
    blend = Path(inp["blend"]).resolve(strict=True)
    recipe = Path(inp["recipe"]).resolve(strict=True)
    require(
        filehash(blend) == inp["blend_sha256"]
        and filehash(recipe) == inp["recipe_sha256"],
        "source or recipe digest mismatch",
    )
    bpy.ops.wm.open_mainfile(filepath=str(blend), load_ui=False, use_scripts=False)
    scene = bpy.context.scene
    require(
        len(scene.view_layers) == 1 and scene.view_layers[0].use,
        "single enabled view layer required",
    )
    require(
        not any(o.library for o in scene.objects),
        "pack fixtures without linked objects",
    )
    stock = scene.objects[case["garment"]]
    body = scene.objects[case["mannequin"]]
    require(
        stock != body and stock.type == "MESH" and body.type == "MESH",
        "invalid stock/body selections",
    )
    # Background dependency graph is VIEWPORT; use actual render subdivision/resolution for geometric masks.
    for obj in scene.objects:
        for mod in obj.modifiers:
            if mod.type == "SUBSURF":
                mod.levels = mod.render_levels
        if obj.type == "CURVE" and obj.data.render_resolution_u:
            obj.data.resolution_u = obj.data.render_resolution_u
    bpy.context.view_layer.update()
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = args.samples
    scene.cycles.seed = args.seed
    scene.cycles.use_animated_seed = False
    scene.cycles.use_denoising = False
    scene.cycles.use_adaptive_sampling = False
    scene.render.resolution_percentage = args.percent
    scene.render.use_compositing = False
    scene.render.use_sequencer = False
    scene.render.use_motion_blur = False
    scene.render.image_settings.color_mode = "RGBA"
    for prop in CHANNELS:
        setattr(scene.view_layers[0], "use_pass_" + prop, True)
    for obj in scene.objects:
        if obj.type == "LIGHT":
            obj.hide_render = True
    world = bpy.data.worlds.new("RS fixed reference world")
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.18, 0.18, 0.18, 1)
    bg.inputs["Strength"].default_value = 0.3
    scene.world = world
    require(
        all(scene.objects[k].visible_shadow for k in case["skirt_shadow_objects"]),
        "baseline skirt already has shadow disabled",
    )
    return (
        scene,
        stock,
        body,
        dict(
            blend_sha256=inp["blend_sha256"],
            effective_recipe_sha256=inp["recipe_sha256"],
            generator=inp["generator"],
            material=inp["material"],
        ),
    )


def light(scene, rig, target):
    x, front, width, height = RIGS[rig]
    up = Vector((0, 0, 1))
    tow = scene.camera.matrix_world.translation - target
    tow.z = 0
    tow.normalize()
    right = up.cross(tow)
    pos = target + tow * front + right * x + up * 0.58
    data = bpy.data.lights.new("RS normalized softbox", type="AREA")
    data.shape = "RECTANGLE"
    data.size = width
    data.size_y = height
    data.energy = 55.0
    data.color = (1, 1, 1)
    data.normalize = True
    data.use_temperature = False
    obj = bpy.data.objects.new("RS fixed light", data)
    scene.collection.objects.link(obj)
    obj.location = pos
    obj.rotation_euler = (target - pos).to_track_quat("-Z", "Y").to_euler()
    bpy.context.view_layer.update()
    return obj, dict(
        type="AREA",
        shape=data.shape,
        matrix=[list(r) for r in obj.matrix_world],
        aim=list(target),
        width_m=data.size,
        height_m=data.size_y,
        power_w=data.energy,
        color_linear=list(data.color),
        normalize=data.normalize,
        spread_rad=data.spread,
        world_color_linear=[0.18, 0.18, 0.18],
        world_strength=0.3,
        temperature_mode="linear neutral RGB; blackbody disabled",
        temperature_use=data.use_temperature,
        temperature_ui_k=data.temperature,
    )


def capture(scene, path):
    path.mkdir()
    render = scene.render
    fmt = render.image_settings
    fmt.media_type = "MULTI_LAYER_IMAGE"
    fmt.use_exr_interleave = True
    fmt.color_depth = "32"
    fmt.exr_codec = "ZIP"
    render.filepath = str(path / "passes.exr")
    require(
        "FINISHED" in bpy.ops.render.render(write_still=True), "Cycles render failed"
    )
    result = bpy.data.images["Render Result"]
    fmt.media_type = "IMAGE"
    fmt.file_format = "OPEN_EXR"
    fmt.color_depth = "32"
    fmt.exr_codec = "ZIP"
    result.save_render(str(path / "linear.exr"), scene=scene)
    fmt.file_format = "PNG"
    fmt.color_depth = "8"
    result.save_render(str(path / "display.png"), scene=scene)
    w, h = widths(scene)
    image = bpy.data.images.load(str(path / "linear.exr"), check_existing=False)
    try:
        require(
            tuple(image.size) == (w, h)
            and image.is_float
            and image.colorspace_settings.interop_id == "lin_rec709_scene",
            "expected float scene-linear Rec.709 EXR",
        )
        pixels = np.empty(w * h * 4, np.float32)
        image.pixels.foreach_get(pixels)
        rgb = pixels.reshape(h, w, 4)[::-1, :, :3].copy()
    finally:
        bpy.data.images.remove(image)
    require(np.isfinite(rgb).all(), "nonfinite linear.EXR")
    return rgb, {f.name: filehash(f) for f in sorted(path.iterdir())}


def stats(rgb, bare, mask):
    y = np.einsum("...c,c->...", rgb, [0.2126, 0.7152, 0.0722])
    d = rgb - bare
    rows = []
    for i, label in enumerate(("thigh", "knee", "calf", "ankle", "instep"), 1):
        for s, side in ((1, "left"), (2, "right")):
            hit = (mask["region"] == i) & (mask["side"] == s)
            paired = hit & mask["paired_skin"]
            n = int(paired.sum())
            rows.append(
                dict(
                    region=label,
                    side=side,
                    first_hit=int(hit.sum()),
                    paired_skin=n,
                    status="observed" if n >= 16 else "insufficient",
                    linear_luma_p05_p50_p95=np.percentile(
                        y[paired], [5, 50, 95]
                    ).tolist()
                    if n >= 16
                    else None,
                    paired_delta_rgb_mean=d[paired].mean(axis=0, dtype="f8").tolist()
                    if n >= 16
                    else None,
                )
            )
    return rows


def run(args):
    require(bpy.app.version[:2] == (5, 3), "Blender 5.3 required")
    require(
        0 < args.percent <= 100 and args.samples >= 1 and args.seed >= 0,
        "invalid render settings",
    )
    case = json.loads(args.fixture.read_text(encoding="utf-8"))
    for source in case["sources"].values():
        for key in ("blend", "recipe"):
            source[key] = str(
                (args.fixture.resolve().parent / source[key]).resolve(strict=True)
            )
    require(len(set(args.rigs)) == len(args.rigs), "duplicate rig")
    require(
        case["schema"] == SCHEMA and re.fullmatch(r"[A-Za-z0-9_-]+", case["sample"]),
        "bad fixture",
    )
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    lock = None
    mask = None
    manifest = dict(
        schema=SCHEMA,
        sample=case["sample"],
        status="running",
        orient="top-left pixel centers",
        captured_garment_source="provided packed scene; not regenerated by this benchmark",
        original_full_lod_attempt=case["original_full_lod_attempt"],
        runner_source=args.runner_source,
        runner_files={
            p.name: filehash(p)
            for p in (Path(__file__), Path(__file__).with_name("masks.py"))
        },
        blender=bpy.app.version_string,
        build=bpy.app.build_hash.decode(),
        percent=args.percent,
        samples=args.samples,
        seed=args.seed,
        device="Cycles CPU",
        display_control="source view transform and exposure",
        regions="neutral source basis metre ranges; not authored anatomical IDs",
        lights={},
        materials={},
        observations=[],
    )
    write(out / "manifest.json", manifest)
    require(
        "native" in case["sources"] and set(case["sources"]) <= set(MATERIALS),
        "unknown or missing source control",
    )
    manifest["unmeasured_controls"] = {
        name: "no verified paired source supplied"
        for name in MATERIALS[1:]
        if name not in case["sources"]
    }
    manifest["unmeasured_controls"].update(
        near_far="fixed-framing matrix; near/far are a separate cohort",
        physical_textile="no measured textile calibration",
    )
    manifest["requested_lanes"] = (
        ["bare", "native", "skirt_shadow_off"]
        + (["repeat"] if args.repeat else [])
        + [n for n in MATERIALS[1:] if n in case["sources"]]
    )
    for variant in MATERIALS:
        if variant not in case["sources"]:
            continue
        scene, stock, body, source = config(case, variant, args)
        fixed, packed = render_lock(scene, stock, body)
        stage_hash = digest(canon(fixed))
        source["garment_material_graph_sha256"] = digest(
            canon([graph(m.node_tree) for m in stock.data.materials if m])
        )
        if lock is None:
            lock = stage_hash
            manifest["fixed_stage_sha256"] = lock
            write(out / "stage.json", fixed)
            mask = first_hits(scene, packed)
            np.savez_compressed(out / "first-hit.npz", **mask)
            manifest["first_hit_sha256"] = filehash(out / "first-hit.npz")
        else:
            require(
                stage_hash == lock,
                "material scene altered camera/geometry/UV/pose/world/other materials",
            )
        # Render only the baseline scene. The second packed scene supplies a verified
        # material datablock, never a subtly altered camera, prop, body or garment mesh.
        if variant != "native":
            require(len(stock.data.materials) == 1, "single material garment required")
            candidate_name = stock.data.materials[0].name
            scene, stock, body, _ = config(case, "native", args)
            require(len(stock.data.materials) == 1, "single material garment required")
            with bpy.data.libraries.load(
                case["sources"][variant]["blend"], link=False
            ) as (available, loaded):
                require(
                    candidate_name in available.materials, "missing generated material"
                )
                loaded.materials = [candidate_name]
            stock.data.materials[0] = loaded.materials[0]
        source["rendered_material_graph_sha256"] = digest(
            canon([graph(m.node_tree) for m in stock.data.materials if m])
        )
        effective = json.loads(
            Path(case["sources"][variant]["recipe"]).read_text(encoding="utf-8-sig")
        )
        source["recipe_requests_export_lods"] = effective.get("export", {}).get(
            "export_lods"
        )
        source["captured_lod"] = "single frozen in-scene mesh; export chain not run"
        manifest["materials"][variant] = source
        for rig in args.rigs:
            lamp, meta = light(scene, rig, Vector(case["target_m"]))
            if rig in manifest["lights"]:
                require(meta == manifest["lights"][rig], "rig identity changed")
            manifest["lights"][rig] = meta
            lanes = (
                ("bare", "native", "skirt_shadow_off", "repeat")
                if variant == "native"
                else (variant,)
            )
            for lane in lanes:
                if lane == "repeat" and not args.repeat:
                    continue
                stock.hide_render = lane == "bare"
                skirts = [scene.objects[n] for n in case["skirt_shadow_objects"]]
                require(
                    skirts and all(o not in (stock, body) for o in skirts),
                    "invalid skirt ablation",
                )
                for o in skirts:
                    o.visible_shadow = lane != "skirt_shadow_off"
                scene.cycles.seed = args.seed + (lane == "repeat")
                dst = out / f"{rig}-{lane}"
                start = time.monotonic()
                active_lights = [
                    o for o in scene.objects if o.type == "LIGHT" and not o.hide_render
                ]
                require(active_lights == [lamp], "unexpected active emitters")
                role = dict(
                    sample=case["sample"],
                    rig=rig,
                    lane=lane,
                    stage=lock,
                    mask_sha256=manifest["first_hit_sha256"],
                    material_source=variant,
                    material_sha256=source["rendered_material_graph_sha256"],
                    recipe_sha256=source["effective_recipe_sha256"],
                    blend_sha256=source["blend_sha256"],
                    light_sha256=digest(canon(meta)),
                    garment_hidden=bool(stock.hide_render),
                    skirt_shadows={o.name: bool(o.visible_shadow) for o in skirts},
                    seed=int(scene.cycles.seed),
                    samples=int(scene.cycles.samples),
                )
                scene.render.use_stamp = False
                scene.render.use_stamp_note = True
                scene.render.stamp_note_text = "reachin.reference-studio.v1:" + digest(
                    canon(role)
                )
                rgb, files = capture(scene, dst)
                if lane == "bare":
                    np.save(out / (rig + "-bare-linear.tmp.npy"), rgb)
                bare = np.load(out / (rig + "-bare-linear.tmp.npy"))
                manifest["observations"].append(
                    dict(
                        rig=rig,
                        lane=lane,
                        source=variant,
                        path=dst.name,
                        files_sha256=files,
                        role=role,
                        seconds=round(time.monotonic() - start, 3),
                        seed=scene.cycles.seed,
                        metrics=stats(rgb, bare, mask),
                    )
                )
                write(out / "manifest.json", manifest)
            bpy.data.objects.remove(lamp, do_unlink=True)
            stock.hide_render = False
            for o in skirts:
                o.visible_shadow = True
    for rig in args.rigs:
        (out / (rig + "-bare-linear.tmp.npy")).unlink()
    manifest["status"] = "complete"
    write(out / "manifest.json", manifest)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixture", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--percent", type=int, default=50)
    p.add_argument("--samples", type=int, default=32)
    p.add_argument("--seed", type=int, default=31)
    p.add_argument("--repeat", action="store_true")
    p.add_argument("--rigs", choices=tuple(RIGS), nargs="+", default=list(RIGS))
    p.add_argument("--runner-source", required=True)
    run(p.parse_args(sys.argv[sys.argv.index("--") + 1 :]))
