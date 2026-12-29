"""Reconstruct the measured scanner light/view sweep with virtual fixture optics."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys

import bpy
from mathutils import Matrix, Vector
import numpy as np

sys.path.insert(0,str(Path(__file__).resolve().parent))
from blender_highlight_profiles import image_rgb, sha_file
from highlight_profiles import LUMA
from measure_bonn_nylon_lobe import angular_profile


def project_to_plane(vec, normal):
    return (vec-normal*vec.dot(normal)).normalized()


def make_scene(cal):
    scene = bpy.data.scenes.new("Private scanner geometry comparison QA")
    scene.render.engine = "CYCLES"
    scene.render.resolution_x = scene.render.resolution_y = 40
    scene.render.resolution_percentage = 100
    scene.cycles.device = "CPU"
    scene.cycles.samples = 40
    scene.cycles.use_denoising = False
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.seed = 671
    scene.cycles.max_bounces = 4
    scene.cycles.transparent_max_bounces = 8
    scene.render.threads_mode = "FIXED"
    scene.render.threads = 2
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "32"
    scene.render.image_settings.color_mode = "RGBA"
    world = bpy.data.worlds.new("Black incident hemisphere")
    world.use_nodes = True
    world.node_tree.nodes.get("Background").inputs[1].default_value = 0
    scene.world = world
    center = Vector(cal["roi_center_mm"])*0.001
    normal = Vector(cal["roi_plane_normal"]).normalized()
    u = project_to_plane(Vector((1,0,0)),normal)
    v = normal.cross(u)
    mesh = bpy.data.meshes.new("Scanner virtual flat coupon")
    p = [center+u*x+v*y for x,y in [(-0.025,-0.02),(0.025,-0.02),(0.025,0.02),(-0.025,0.02)]]
    mesh.from_pydata(p,[],[(0,1,2,3)])
    uv = mesh.uv_layers.new(name="UVMap")
    for f in mesh.polygons:
        for l in f.loop_indices:
            idx = mesh.loops[l].vertex_index
            # Declared mid-calf neighborhood in ordinary material UV coordinates,
            # not a claim about sample 0412 yarn axes or texel registration.
            uv.data[l].uv = (0.44+(p[idx]-center).dot(u)*2, 0.39+(p[idx]-center).dot(v)*2)
    coupon = bpy.data.objects.new("Virtual coupon",mesh)
    scene.collection.objects.link(coupon)
    cd = bpy.data.cameras.new("TAC7 derived lens")
    cd.lens = 650
    cd.clip_start = 0.005
    cam = bpy.data.objects.new("Scanner view",cd)
    scene.collection.objects.link(cam)
    scene.camera = cam
    ld = bpy.data.lights.new("Measured linear light diffuser", "AREA")
    ld.shape = "RECTANGLE"
    ld.energy = 4.0
    light = bpy.data.objects.new("Scanner LLS",ld)
    scene.collection.objects.link(light)
    white = bpy.data.materials.new("Unit Lambertian for within-geometry normalization")
    nt=white.node_tree
    nt.nodes.clear()
    b=nt.nodes.new("ShaderNodeBsdfDiffuse")
    b.inputs["Color"].default_value=(1,1,1,1)
    out=nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(b.outputs["BSDF"],out.inputs["Surface"])
    coupon.data.materials.append(white)
    return scene,coupon,cam,light,white,center


def configure_light(obj, corners, target):
    a,b,c,d = [Vector(x)*0.001 for x in corners]
    x = ((b-a)+(c-d)).normalized()
    y = ((d-a)+(c-b)).normalized()
    z = x.cross(y).normalized()
    center = (a+b+c+d)/4
    if z.dot(center-target)<0:
        z=-z
    y=z.cross(x)
    obj.rotation_euler=Matrix((x,y,z)).transposed().to_euler()
    obj.location=center
    obj.data.size=((b-a).length+(c-d).length)/2
    obj.data.size_y=((d-a).length+(c-b).length)/2


def render_median(scene,path):
    scene.render.filepath=str(path)
    if "FINISHED" not in bpy.ops.render.render(scene=scene.name,write_still=True):
        raise RuntimeError("Virtual scanner render failed")
    a = image_rgb(path)
    h,w=a.shape[:2]
    return float(np.median(a[h//2-8:h//2+8,w//2-8:w//2+8]@LUMA))


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--scanner",type=Path,required=True)
    p.add_argument("--garment",required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    if bpy.app.version!=(5,3,0):
        raise ValueError("Expected Blender 5.3.0")
    cal=json.loads(a.scanner.read_text(encoding="utf8"))
    source = Path(bpy.data.filepath)
    material, = [m for m in bpy.context.scene.objects[a.garment].data.materials if m.get("reachin_managed")]
    scene,coupon,cam,light,white,center=make_scene(cal)
    a.out.mkdir(parents=True,exist_ok=False)
    results={"source_scene_sha256":sha_file(source),"scanner_receipt_sha256":sha_file(a.scanner),
             "blender":bpy.app.version_string,
             "description":"Virtual stock shader on flat coupon, black hemisphere, white-normalized within virtual angle. Normalized lobe shapes only; scanner panchromatic ≠ Rec.709, no fitted production change.",
             "curves":{}}
    for rot,q in cal["curves"].items():
        cam.location=Vector(q["view_position_mm"])*0.001
        cam.rotation_euler=(center-cam.location).to_track_quat("-Z","Y").to_euler()
        ratios=[]
        raw=[]
        for j,corners in enumerate(q["lls_corners_mm"]):
            configure_light(light,corners,center)
            values=[]
            for lane,mat in (("white",white),("native",material)):
                coupon.data.materials[0]=mat
                values.append(render_median(scene,a.out/f"{rot}-{j:02}-{lane}.exr"))
            if not np.isfinite(values).all() or values[0] <= 1e-5 or values[1] < 0:
                raise ValueError(f"Invalid white-reference signal {rot} {j}: {values}")
            ratios.append(values[1]/values[0])
            raw.append(values)
        shape=angular_profile(cal["angles_deg_lls"],ratios)
        both = q["shape"]["status"] == "single" and shape["status"] == "single"
        results["curves"][rot]={"virtual_white_normalized":ratios,"virtual_white_native":raw,
                    "measured_shape":q["shape"],"virtual_shape":shape,
                    "normalized_shape_mae":float(np.mean(np.abs(np.asarray(q["shape"]["unit_excess"])-
                       np.asarray(shape["unit_excess"])))) if both else None,
                    "width_diff_deg":shape["fwhm_deg"]-q["shape"]["fwhm_deg"] if both else None}
        (a.out/"report.json").write_text(json.dumps(results,indent=2,allow_nan=False)+"\n", encoding="utf8")
    print("BLENDER53_VIRTUAL_BONN_NYLON_COUPON_PASS",flush=True)


if __name__=="__main__":
    main()
