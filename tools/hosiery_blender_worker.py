"""Blender 5.3 worker for the frozen bind-pose GLB diagnostics (#233)."""
import json
from pathlib import Path
import sys
import time

import bpy
from mathutils import Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check_hosiery_samples as contract
from blender_compare_worker import (connected_optics_group, find_stocking_object,
                                    load_normalized_body_obj, setup_cycles)


def import_package(package):
    # Never run arbitrary Python from a supplied CPU results directory.
    src = (contract.ROOT / "crates/reachin-export/src/templates.rs").read_text("utf8")
    template = src.split('pub const BLENDER_IMPORT_PY: &str = r#"', 1)[1].split('"#;', 1)[0]
    script = package / "import_blender.py"
    if template != script.read_text("utf8"):
        raise ValueError("unexpected Blender importer version")
    exec(compile(template, str(script), "exec"), {"__file__": str(script), "__name__": "__main__"})
    obj = find_stocking_object()
    if connected_optics_group(obj.data.materials[0]) is None:
        raise RuntimeError("missing connected Optics V1 material")


def aim(scene, data, position, target):
    obj = bpy.data.objects.new(data.name, data)
    scene.collection.objects.link(obj)
    obj.location = position
    obj.rotation_euler = (Vector(target) - Vector(position)).to_track_quat("-Z", "Y").to_euler()
    return obj


def main(package, out, body, samples):
    if bpy.app.version != (5, 3, 0):
        raise RuntimeError("requires frozen Blender 5.3.0")
    data = contract.load()
    contract.validate(data)
    inputs = data["inputs"]
    cam, light = inputs["camera"], inputs["lighting"]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if bpy.data.colorspace.working_space_interop_id != "lin_rec709_scene":
        raise RuntimeError("expected linear Rec.709 working space")
    scene = bpy.context.scene
    setup_cycles(scene, *cam["resolution_px"], samples, raw=True)
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.use_animated_seed = False
    scene.render.image_settings.color_mode = "RGB"
    scene.world = bpy.data.worlds.new("Black")
    scene.world.node_tree.nodes["Background"].inputs["Color"].default_value = (*light["world_rgb"], 1.)
    scene.view_settings.look = "None"
    scene.render.film_transparent = False
    import_package(package)
    recipe = json.loads((package / "recipe.rsk.json").read_bytes())
    load_normalized_body_obj(contract.ROOT / data["assets"][body]["path"], body,
                             recipe["textile"]["skin_color"])
    camera = bpy.data.cameras.new("Bind")
    camera.type = "ORTHO"
    camera.ortho_scale = cam["horizontal_width_m"]
    scene.camera = aim(scene, camera, cam["position_m"], cam["target_m"])
    lamp = bpy.data.lights.new("Square", "AREA")
    lamp.shape = "SQUARE"
    lamp.size = light["square_side_m"]
    lamp.energy = light["power_W"]
    lamp.color = light["color_rgb"]
    frames = []
    for group in light["groups"]:
        obj = aim(scene, lamp, group["position_m"], light["target_m"])
        for seed in inputs["repeat_seeds"]:
            scene.cycles.seed = seed
            stem = f"{group['id']}-{seed}"
            scene.render.filepath = str(out / (stem + ".exr"))
            start = time.monotonic()
            if bpy.ops.render.render(write_still=True) != {"FINISHED"}:
                raise RuntimeError("render cancelled")
            frames.append(dict(stem=stem, seconds=time.monotonic() - start))
        bpy.data.objects.remove(obj, do_unlink=True)
    (out / "worker.json").write_text(json.dumps(dict(
        version=bpy.app.version_string, device=scene.cycles.device, samples=scene.cycles.samples,
        body=body, frames=frames), allow_nan=False), encoding="utf8")


if __name__ == "__main__":
    source, dest, mannequin, spp = sys.argv[sys.argv.index("--") + 1:]
    main(Path(source), Path(dest), mannequin, int(spp))
