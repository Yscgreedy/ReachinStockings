"""Capture two tagged material frames on the exact finished #102 strip studio."""
from __future__ import annotations

import argparse
import importlib.util
import json
from pathlib import Path
import sys
from types import SimpleNamespace

import bpy
from mathutils import Vector
import numpy as np

sys.path.insert(0,str(Path(__file__).resolve().parent))
from material_repeat_proof import SCHEMA, RIG, SUPPLEMENT_LANES, expected_roles, supplement_note
from measure_reference_studio_highlights import bound_meta, checked_file, observations_for_rig


def import_exact_studio_runner(root, manifest):
    root=root.resolve(strict=True)
    # The same producer's retained manifest selects both A implementation files;
    # this is a compatibility contract, not permission to execute arbitrary code.
    for name in ("capture.py","masks.py"):
        checked_file(root/name,manifest["runner_files"][name],root=root)
    sys.path.insert(0,str(root))
    spec=importlib.util.spec_from_file_location("reference_studio_exact_capture",root/"capture.py")
    runner=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(runner)
    if Path(sys.modules["masks"].__file__).resolve() != root/"masks.py":
        raise ValueError("Unexpected geometry-mask module")
    return runner


def check_mask(mask_path, found):
    with np.load(mask_path,allow_pickle=False) as source:
        if set(source.files)!=set(found):
            raise ValueError("Actual source mask channel set differs")
        for key, array in found.items():
            expected=source[key]
            if expected.dtype!=array.dtype or expected.shape!=array.shape or not np.array_equal(expected,array,equal_nan=True):
                raise ValueError(f"Actual source mask differs: {key}")


def run(args):
    root=args.studio.resolve(strict=True)
    manifest=bound_meta(root,args.studio_manifest_sha256)
    if (bpy.app.version_string != manifest["blender"]
            or bpy.app.build_hash.decode() != manifest["build"]):
        raise ValueError("Blender host differs from source capture")
    a=import_exact_studio_runner(args.studio_runner,manifest)
    source_roles=expected_roles(manifest,args.studio_manifest_sha256)
    source_material=observations_for_rig(manifest,RIG)["material"]
    checked_file(root/source_material["path"]/"passes.exr",source_material["files_sha256"]["passes.exr"],root=root)
    source_mask=checked_file(root/"first-hit.npz",manifest["first_hit_sha256"],root=root)
    case=json.loads(args.fixture.read_text(encoding="utf8"))
    if case["sample"]!=manifest["sample"]:
        raise ValueError("Unexpected fixture sample")
    # Resolve only the packed files; A.config verifies the file SHA before opening.
    for name in ("native","material"):
        src=case["sources"][name]
        proven=manifest["materials"][name]
        if (src["blend_sha256"]!=proven["blend_sha256"]
                or src["recipe_sha256"]!=proven["effective_recipe_sha256"]
                or src["generator"]!=proven["generator"]):
            raise ValueError(f"Fixture provenance differs: {name}")
        for field in ("blend","recipe"):
            src[field]=str((args.fixture.resolve().parent/src[field]).resolve(strict=True))

    settings=SimpleNamespace(samples=manifest["samples"],percent=manifest["percent"],seed=manifest["seed"])
    candidate, garment, body, _=a.config(case,"material",settings)
    lock,_=a.render_lock(candidate,garment,body)
    if a.digest(a.canon(lock))!=manifest["fixed_stage_sha256"] or len(garment.data.materials)!=1:
        raise ValueError("Candidate differs from frozen stage")
    material_name=garment.data.materials[0].name
    scene,garment,body,_=a.config(case,"native",settings)
    locked, packed=a.render_lock(scene,garment,body)
    if a.digest(a.canon(locked))!=manifest["fixed_stage_sha256"]:
        raise ValueError("Native differs from frozen stage")
    check_mask(source_mask,a.first_hits(scene,packed))

    with bpy.data.libraries.load(case["sources"]["material"]["blend"],link=False) as (available,loaded):
        if material_name not in available.materials:
            raise ValueError("Missing exact generated material")
        loaded.materials=[material_name]
    garment.data.materials[0]=loaded.materials[0]
    loaded_stage,_=a.render_lock(scene,garment,body)
    graph_sha=a.digest(a.canon([a.graph(garment.data.materials[0].node_tree)]))
    if (a.digest(a.canon(loaded_stage))!=manifest["fixed_stage_sha256"]
            or graph_sha!=manifest["materials"]["material"]["rendered_material_graph_sha256"]):
        raise ValueError("Material append altered frozen stage or source graph")

    lamp, light=a.light(scene,RIG,Vector(case["target_m"]))
    if light != manifest["lights"][RIG]:
        raise ValueError("Light differs from source studio")
    skirts=[scene.objects[n] for n in case["skirt_shadow_objects"]]
    garment.hide_render=False
    for skirt in skirts:
        skirt.visible_shadow=True
    if [o for o in scene.objects if o.type=="LIGHT" and not o.hide_render] != [lamp]:
        raise ValueError("Unexpected active emitter")
    if any({o.name:bool(o.visible_shadow) for o in skirts}!=role["skirt_shadows"]
           for role in source_roles.values()):
        raise ValueError("Skirt state differs from source studio")

    args.out.mkdir(parents=True,exist_ok=False)
    result={"schema":SCHEMA,"status":"complete",
            "source_studio_manifest_sha256":args.studio_manifest_sha256,
            "source_mask_sha256":manifest["first_hit_sha256"],
            "source_stage_sha256":manifest["fixed_stage_sha256"],
            "source_runner_files":manifest["runner_files"],
            "observations":[]}
    for lane in SUPPLEMENT_LANES:
        role=source_roles[lane]
        scene.cycles.seed=role["seed"]
        scene.render.use_stamp=False
        scene.render.use_stamp_note=True
        scene.render.stamp_note_text=supplement_note(role)
        directory=args.out/("strip-"+lane)
        _,files=a.capture(scene,directory)
        result["observations"].append({"lane":lane,"role":role,"path":directory.name,
                                      "files_sha256":files})
    a.write(args.out/"manifest.json",result)
    print("BLENDER53_MATERIAL_REPEAT_CAPTURE_PASS",manifest["sample"],flush=True)


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--fixture",type=Path,required=True)
    p.add_argument("--studio",type=Path,required=True)
    p.add_argument("--studio-manifest-sha256",required=True)
    p.add_argument("--studio-runner",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    run(p.parse_args(sys.argv[sys.argv.index("--")+1:]))


if __name__=="__main__":
    main()
