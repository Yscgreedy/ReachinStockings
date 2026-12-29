"""Optional Blender 5.3 capture/replay against a trusted native full-leg v2 host run."""
import argparse
import hashlib
import json
import sys
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
from backing_path_metrics import CLASSES, CODES, ROLES, SCHEMA, SEEDS, STATES, VIEWS, cohort_rows, frame_key, require
from replay_blender53_full_leg_strain import checked_file, exr, run as replay_source
from strain_gradient_metrics import closure_exr_note

RECEIPT = "backing_paths.json"


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def checked_input(folder, pin):
    source = json.loads(checked_file(folder, "full_leg_strain_receipt.json", pin).read_bytes())
    require(source["schema"] == "reachin-blender-full-leg-strain.v2", "expected actual v2 packed source")
    replay_source(folder, pin)
    return source


def register_camera(scene, settings):
    config = settings["camera"]
    cam = scene.camera
    mat = np.array(config["matrix_world"])
    cam.location = mat[:3, 3].tolist()
    cam.rotation_euler = (Vector(config["target_m"]) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = config["ortho_scale_m"]
    bpy.context.view_layer.update()
    require(np.array_equal(np.array(cam.matrix_world), mat), "camera registration differs")
    require([scene.render.resolution_x, scene.render.resolution_y] == config["resolution"]
            and scene.render.resolution_percentage == 100, "wrong capture resolution")


def material_states(obj):
    current = obj.data.materials[0]
    metadata = json.loads(obj["reachin_native_pose_optics_source"])
    legacy = bpy.data.materials[metadata["previous_material"]]
    require(current != legacy, "native material states alias")
    return {"legacy": legacy, "refreshed": current}


def make_backing(body):
    """Only the emissive backing graph changes. Do not edit either real garment material."""
    backing = bpy.data.materials.new("Diagnostic unit backing by arrival class")
    backing.use_nodes = True
    backing.cycles.emission_sampling = "NONE"
    tree = backing.node_tree
    tree.nodes.clear()
    light_path = tree.nodes.new("ShaderNodeLightPath")
    emit = tree.nodes.new("ShaderNodeEmission")
    emit.inputs["Color"].default_value = (1, 1, 1, 1)
    tree.links.new(emit.outputs[0], tree.nodes.new("ShaderNodeOutputMaterial").inputs["Surface"])
    body.data.materials[0] = backing

    def op(name, a, b):
        n = tree.nodes.new("ShaderNodeMath")
        n.operation = name
        for arg, target in zip((a, b), n.inputs[:2], strict=True):
            if isinstance(arg, (int, float)):
                target.default_value = arg
            else:
                tree.links.new(arg, target)
        return n.outputs[0]

    raw = [light_path.outputs[n] for n in ("Is Camera Ray", "Is Diffuse Ray", "Is Glossy Ray")]
    paths = {}
    remaining = 1
    for label, flag in zip(CLASSES[:3], raw, strict=True):
        paths[label] = op("MULTIPLY", remaining, flag)
        remaining = op("MULTIPLY", remaining, op("SUBTRACT", 1, flag))
    paths["other"] = remaining
    # A second, separately encoded witness distinguishes swapped class labels even if sums match.
    weighted = 0
    for label, socket in paths.items():
        weighted = op("ADD", weighted, op("MULTIPLY", socket, CODES[label]))
    paths["coded"] = weighted
    strength = emit.inputs["Strength"]

    def select(label):
        for link in list(strength.links):
            tree.links.remove(link)
        if label in paths:
            tree.links.new(paths[label], strength)
        else:
            require(label in ("black", "unit", "restored"), "unknown backing lane")
            strength.default_value = float(label != "black")

    return select


def file_name(view, seed, state, role):
    return f"{view}_{state}_{seed}_{role}.exr"


def capture(folder, pin, dest, source):
    dest.mkdir(exist_ok=False)
    scene = bpy.context.scene
    obj, = [o for o in scene.objects if o.get("reachin_native_pose_optics_source")]
    mats = material_states(obj)
    body = obj["reachin_native_attachment_source"]
    scene.world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0
    for lamp in (o for o in scene.objects if o.type == "LIGHT"):
        lamp.data.energy = 0
    scene.cycles.max_bounces = 0
    scene.cycles.samples = source["sample_settings"]["direct_spp"]
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.render.image_settings.color_mode = "RGB"
    scene.render.use_stamp = False
    scene.render.use_stamp_note = True
    select = make_backing(body)
    manifest = {}
    for view in VIEWS:
        register_camera(scene, source["camera_views"][view])
        for state in STATES:
            obj.data.materials[0] = mats[state]
            for seed in SEEDS:
                scene.cycles.seed = seed
                for role in ROLES:
                    select(role)
                    note = frame_key(pin, view, seed, state, role)
                    scene.render.stamp_note_text = note
                    name = file_name(view, seed, state, role)
                    path = dest / name
                    scene.render.filepath = str(path)
                    bpy.ops.render.render(write_still=True)
                    require(closure_exr_note(path) == note, f"host did not stamp expected frame: {name}")
                    manifest[name] = sha(path)
    report = measure(folder, pin, dest, source, manifest)
    data = {"schema": SCHEMA, "source_receipt_sha256": pin, "outputs": manifest, "result": report}
    (dest / RECEIPT).write_text(json.dumps(data, indent=2, sort_keys=True, allow_nan=False) + "\n")
    print("BACKING_PATHS_CAPTURE_PASS", sha(dest / RECEIPT), flush=True)


def measure(folder, pin, dest, source, manifest):
    names = {file_name(v, s, m, r) for v in VIEWS for m in STATES for s in SEEDS for r in ROLES}
    require(set(manifest) == names, "incorrect frame inventory")
    result = {}
    for view in VIEWS:
        with np.load(folder / f"ray_address_{view}.npz", allow_pickle=False) as rays:
            mask = rays["measurement_mask"]
            valid = rays["usable_signal_mask"][mask]
            regions = rays["region"][mask]
            mu = rays["abs_ndotv"][mask]
        by_state = {}
        shape = source["camera_views"][view]["camera"]["resolution"]
        with np.load(folder / f"measurement_samples_{view}.npz", allow_pickle=False) as stored:
            for state in STATES:
                captures = {}
                for i, seed in enumerate(SEEDS):
                    frames = {}
                    for role in ROLES:
                        name = file_name(view, seed, state, role)
                        path = checked_file(dest, name, manifest[name])
                        require(closure_exr_note(path) == frame_key(pin, view, seed, state, role),
                                f"incorrect raw EXR source/role/seed: {name}")
                        frames[role] = exr(path, shape)[mask]
                    captures[seed] = (frames, stored[f"{state}_direct_seed{i}"],
                                      stored[f"{state}_isolated_alpha_seed{i}"])
                by_state[state] = cohort_rows(view, regions, mu, valid, captures)
        result[view] = by_state
    return result


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("operation", choices=("capture", "replay"))
    cli.add_argument("--source", required=True, type=Path)
    cli.add_argument("--source-sha256", required=True)
    cli.add_argument("--output", required=True, type=Path)
    cli.add_argument("--receipt-sha256", help="trusted backing-path receipt hash (required for replay)")
    args = cli.parse_args(sys.argv[sys.argv.index("--") + 1:])
    src, out = args.source.resolve(), args.output.resolve()
    require(not (out == src or src in out.parents), "keep the original evidence unchanged")
    source = checked_input(src, args.source_sha256)
    if args.operation == "capture":
        require(args.receipt_sha256 is None, "unexpected output receipt pin during capture")
        capture(src, args.source_sha256, out, source)
    else:
        require(args.receipt_sha256 is not None, "a trusted output receipt pin is required")
        report = json.loads(checked_file(out, RECEIPT, args.receipt_sha256).read_bytes())
        require(report["schema"] == SCHEMA and report["source_receipt_sha256"] == args.source_sha256,
                "unexpected path report or changed source")
        result = measure(src, args.source_sha256, out, source, report["outputs"])
        require(result == report["result"], "reported path classification disagrees with raw frames")
        print("BACKING_PATHS_REPLAY_PASS", args.receipt_sha256, flush=True)


if __name__ == "__main__":
    main()
