"""Opt-in controlled real Blender 5.3 capture, separate from existing 217-frame matrix."""
import argparse
import json
from pathlib import Path
import sys

import bpy
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from blender_full_leg_alpha_closure import make_isolated_closure, check_isolated_closure
from render_skin_coupling import (
    CENTER, EYE, H, W, LIGHTS, capture, contract, coupon, load_normalized_body_obj, material, zones,
)
from skin_metrics import REGION_NAMES, VIEW_BANDS
from skin_lit_response_metrics import (
    SCHEMA, SEEDS, GAPS, SAMPLES, SKINS, MODES, SPP, PLANE_SHAPE, LEG_SHAPE,
    LAMP_ANGLE_DEG, plan, digest, frame_note, identity, gap_m, require,
)
from strain_gradient_metrics import closure_exr_note

def set_mode(scene, mode):
    scene.cycles.max_bounces = 2 if mode == "direct" else 4
    scene.cycles.diffuse_bounces = scene.cycles.glossy_bounces = 0 if mode == "direct" else 4

def set_gap(body,shell,gap):
    for v,src in zip(shell.data.vertices,body.data.vertices,strict=True):
        v.co = src.co + src.normal * gap_m(gap)
    shell.data.update()
    bpy.context.view_layer.update()

def main(args):
    require(bpy.app.version[:2]==(5,3),"Blender 5.3 required")
    require(1 <= args.threads <= 8, "thread count outside bounded fixture")
    source_dir=contract.ROOT
    rows=json.loads(args.inputs.read_bytes())
    require([r["optics_rgb8"] for r in rows]==[[159,60,0],[116,66,0],[0,0,252],[0,0,216]],
            "unexpected frozen input matrix")
    require([(r["sample"],r["hoop"],r["axial"]) for r in rows]
            == [("black_20d",1,1),("black_20d",1.5,1.25),("opaque_100d",1,1),("opaque_100d",1.5,1.25)],
            "unexpected material sample or strain")
    data=contract.load()
    contract.validate(data)
    out=args.out.resolve()
    out.mkdir(parents=True,exist_ok=False)
    (out/"inputs.json").write_bytes(args.inputs.read_bytes())
    bpy.ops.wm.read_factory_settings(use_empty=True)
    require(bpy.data.colorspace.working_space_interop_id=="lin_rec709_scene","expected linear Rec.709")
    sys.path.insert(0,str(source_dir/"plugins/blender"))
    bpy.ops.preferences.addon_enable(module="reachin_stockings")
    scene,cam,lamp=coupon.setup({"resolution":H,"ortho_width_m":.96,
                                 "blender_light_power_w":120,"light_side_m":.55},SEEDS[0],SPP["leg"])
    scene.render.threads=args.threads
    scene.render.resolution_x=W
    scene.render.image_settings.color_mode="RGB"
    scene.render.use_stamp=False
    scene.render.use_stamp_note=True
    cam.location=CENTER+EYE*2
    cam.rotation_euler=(CENTER-cam.location).to_track_quat("-Z","Y").to_euler()
    lamp.location=LIGHTS[0]
    lamp.rotation_euler=(CENTER-lamp.location).to_track_quat("-Z","Y").to_euler()
    body_path=source_dir/data["assets"]["cc0_female_standard"]["path"]
    body=load_normalized_body_obj(body_path,"Registered receiver",[0,0,0])
    skin=body.data.materials[0]
    skin_color=skin.node_tree.nodes["Principled BSDF"].inputs["Base Color"]
    back,emit=coupon.node_material("Unit backing","ShaderNodeEmission")
    back.cycles.emission_sampling="NONE"
    shell=body.copy()
    shell.data=body.data.copy()
    scene.collection.objects.link(shell)
    shell.data.polygons.foreach_set("use_smooth",[False]*len(shell.data.polygons))
    mats={r:material(rows[r]) for r in SAMPLES}
    iso={r:make_isolated_closure(mats[r],f"Skin diagnostic isolated {r}") for r in SAMPLES}
    # Register each nominal offset once, using the same source mesh and camera.
    records=[]
    for gap in GAPS:
        set_gap(body,shell,gap)
        for (region,band),points in zones(body,shell).items():
            for y,x,mu,depth in points:
                records.append((gap,REGION_NAMES.index(region),VIEW_BANDS.index(band),H-1-y,x,mu,depth))
    rec=np.asarray(records)
    names=("gap","region","band","y","x","mu","depth_mm")
    np.savez_compressed(out/"registration.npz",**{k:rec[:,i].astype(np.int32 if i<5 else np.float64)
                                                   for i,k in enumerate(names)})
    source={
        "blender":bpy.app.version_string,
        "source_adapters": {p.name:digest(p) for p in (
            Path(__file__),Path(__file__).with_name("skin_lit_response_metrics.py"),
            Path(__file__).with_name("render_skin_coupling.py"),Path(__file__).with_name("skin_metrics.py"),
            Path(__file__).with_name("render_optical_coupon_blender.py"),
            Path(__file__).with_name("blender_full_leg_alpha_closure.py"),
            source_dir/"plugins/blender/reachin_stockings/materials.py",
        )},
        "inputs_sha256":digest(out/"inputs.json"),
        "registration_sha256":digest(out/"registration.npz"),
        "cc0_body_sha256":digest(body_path),
        "spp":SPP,"seeds":list(SEEDS),"gaps":list(GAPS),"samples":list(SAMPLES),
        "skins":[list(x) for x in SKINS],
        "leg_camera":{"location":list(cam.location),"rotation":list(cam.rotation_euler),"ortho_scale":cam.data.ortho_scale},
        "leg_lamp":{"location":list(lamp.location),"rotation":list(lamp.rotation_euler),"power_w":120,"side_m":.55},
        "leg_resolution":list(LEG_SHAPE),
        "plane_resolution":list(PLANE_SHAPE),
        "plane_camera":{"location":[0,0,2],"rotation":[0,0,0],"ortho_scale":.024},
        "plane_lamp":{"angle_deg":LAMP_ANGLE_DEG,"distance_m":1.5,"power_w":120,"side_m":.55},
        "skin_roughness":.58,"contact_bias_mm":.05,"extra_contact_ao":False,
        "bounce_modes":{"direct":[2,0,0],"gi":[4,4,4],"transparent":8},
        "color":"scene-linear Rec.709","exposure":0.0,
    }
    pin=identity(source)
    outputs={}
    planned=dict(plan())
    def render(role):
        require(role in planned and role+".exr" not in outputs, "duplicate/unplanned capture role")
        scene.render.stamp_note_text=frame_note(pin,role)
        capture(scene,out,role)
        path=out/(role+".exr")
        require(closure_exr_note(path)==frame_note(pin,role),"raw EXR did not retain expected role")
        outputs[path.name]=digest(path)
    body.data.materials[0]=back
    set_mode(scene,"direct")
    for seed in SEEDS:
        scene.cycles.seed=seed
        for gap in GAPS:
            set_gap(body,shell,gap)
            for r in SAMPLES:
                for stage,energy,mat in (
                        ("lit_full",120,mats[r]),("dark_full",0,mats[r]),("dark_alpha",0,iso[r])):
                    shell.data.materials[0]=mat
                    lamp.data.energy=energy
                    for backing,strength in (("black",0),("white",1)):
                        emit.inputs["Strength"].default_value=strength
                        render(f"leg-{seed}-{gap}-{r}-{stage}-{backing}")
    for r in SAMPLES:
        check_isolated_closure(mats[r],iso[r],f"Skin diagnostic isolated {r}")
    body.hide_render=shell.hide_render=True
    # Independent real projected edge on the same supported synthetic sample materials.
    scene.render.resolution_x,scene.render.resolution_y=PLANE_SHAPE[::-1]
    scene.cycles.samples=SPP["plane"]
    cam.data.ortho_scale=.024
    cam.location=(0,0,2)
    cam.rotation_euler=(0,0,0)
    coupon.locate(lamp,LAMP_ANGLE_DEG,0,1.5)
    receiver=coupon.plane(scene,"Planar skin receiver",.10,0)
    receiver.data.materials.append(skin)
    cloth=coupon.plane(scene,"Planar half shadow caster",.06,0)
    cloth.location.x=.03
    cloth.data.materials.append(mats[0])
    extremes={n:material(dict(rows[0],optics_rgb8=rgb)) for n,rgb in
              (("hole",[0,0,0]),("opaque",[255,0,0]))}
    for seed in SEEDS:
        scene.cycles.seed=seed
        lamp.data.energy=0
        set_mode(scene,"direct")
        receiver.data.materials[0]=back
        cloth.location.z=gap_m(1)
        for n,mat in extremes.items():
            cloth.data.materials[0]=mat
            for b,strength in (("black",0),("white",1)):
                emit.inputs["Strength"].default_value=strength
                render(f"plane-{seed}-{n}-{b}")
        lamp.data.energy=120
        for mode in MODES:
            set_mode(scene,mode)
            receiver.data.materials[0]=skin
            cloth.hide_render=True
            for si,color in enumerate(SKINS):
                skin_color.default_value=(*color,1)
                render(f"plane-{seed}-{mode}-s{si}-bare")
            cloth.hide_render=False
            for gap in GAPS:
                cloth.location.z=gap_m(gap)
                for r in SAMPLES:
                    cloth.data.materials[0]=mats[r]
                    key=f"plane-{seed}-{mode}-g{gap}-r{r}"
                    receiver.data.materials[0]=back
                    emit.inputs["Strength"].default_value=0
                    render(key+"-yarn")
                    receiver.data.materials[0]=skin
                    for si,color in enumerate(SKINS):
                        skin_color.default_value=(*color,1)
                        tag=key+f"-s{si}"
                        render(tag+"-combined")
                        cloth.visible_camera=False
                        render(tag+"-shadow")
                        cloth.visible_camera=True
                        if si==1:
                            cloth.visible_shadow=False
                            render(tag+"-no_shadow")
                            cloth.visible_shadow=True
                            render(tag+"-restored")
    require(set(outputs)=={key+".exr" for key in planned},"incomplete capture inventory")
    # The portable verifier performs OpenEXR decoding in a separate Python environment.
    capture_receipt={"schema":SCHEMA,"source":source,"source_sha256":pin,"outputs":outputs}
    (out/"capture.json").write_text(json.dumps(capture_receipt,indent=2,sort_keys=True,allow_nan=False)+"\n")
    print("SKIN_LIT_RESPONSE_CAPTURE_PASS",digest(out/"capture.json"),len(outputs),flush=True)

if __name__=="__main__":
    cli=argparse.ArgumentParser()
    cli.add_argument("--inputs",required=True,type=Path)
    cli.add_argument("--out",required=True,type=Path)
    cli.add_argument("--threads",type=int,default=2)
    main(cli.parse_args(sys.argv[sys.argv.index("--")+1:]))
