"""Build an opt-in packed planar lookdev coupon and verify native V1 response.

Only the explicitly pinned nine-swatch hand-off from the Rust fixture test is
supported. Planes visualize local stitch projections, not yarn geometry or
a production garment. No user scene is read or modified.
"""
import argparse
from array import array
import hashlib
import json
import math
from pathlib import Path
import sys

import bpy
import numpy as np
from mathutils import Matrix, Vector
from bpy_extras.object_utils import world_to_camera_view

sys.path.insert(0, str(Path(__file__).resolve().parent))
import native_craft_fixture as cf

REPO = Path(__file__).resolve().parents[1]
SEEDS = (17, 59)
CELL = 40
BETA = 1.0


def sha(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def image_bytes(p):
    # The certified fixture declares row 0 at the top; Blender pixel order is bottom-up.
    packed = np.column_stack((p[:, cf.R:cf.B + 1], np.full(cf.PIXELS, 255))).astype(np.uint8)
    tint = np.column_stack((cf.byte(p[:, cf.RED:cf.BLUE + 1]), np.full(cf.PIXELS, 255))).astype(np.uint8)
    roughness = np.column_stack((np.repeat(cf.byte(p[:, cf.ROUGH : cf.ROUGH+1]),3,axis=1),
                                 np.full(cf.PIXELS, 255))).astype(np.uint8)
    return {"Optics": packed, "Tint": tint, "Roughness": roughness}


def make_image(materials, name, values):
    pixels = values.reshape(cf.SIDE, cf.SIDE, 4)[::-1].astype(np.float32) / 255.
    return materials._new_packed_image([], name, cf.SIDE, cf.SIDE,
                                      array("f", pixels.ravel()), colorspace="Non-Color")


def make_material(materials, name, p):
    mat = bpy.data.materials.new("Craft coupon " + name)
    mat.use_nodes = True
    mat.surface_render_method = "DITHERED"
    mat["reachin_craft_coupon_only"] = True
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()
    uv = nodes.new("ShaderNodeUVMap")
    uv.uv_map = "UVMap"
    images = {lane: make_image(materials, mat.name+" "+lane, values)
              for lane, values in image_bytes(p).items()}
    optics = nodes.new("ShaderNodeGroup")
    optics.name = "Native Optics V1"
    optics.node_tree = materials._ensure_optics_v1_group(mat.name+" angular", images["Optics"])
    optics.inputs["Fresnel Beta"].default_value = BETA
    # Deliberately distinct from valid packed Alpha; falling back would fail.
    optics.inputs["Baked Alpha"].default_value = .89
    links.new(uv.outputs["UV"], optics.inputs["UV"])
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.name = "Coupon Principled"
    for lane, socket in (("Tint","Base Color"),("Roughness","Roughness")):
        node = nodes.new("ShaderNodeTexImage")
        node.name = "Coupon "+lane
        node.image = images[lane]
        node.extension = "REPEAT"
        links.new(uv.outputs["UV"], node.inputs["Vector"])
        links.new(node.outputs["Color"], bsdf.inputs[socket])
    links.new(optics.outputs["Opacity"], bsdf.inputs["Alpha"])
    out = nodes.new("ShaderNodeOutputMaterial")
    out.name = "Coupon Output"
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    # The source axis and nominal thickness stay in the hand-off; no tangent,
    # micro-normal, displaced geometry or yarn roughness model is fabricated.
    return mat


def verify_material(mat, p):
    nodes = mat.node_tree.nodes
    optics=nodes["Native Optics V1"]
    bsdf=nodes["Coupon Principled"]
    alpha = bsdf.inputs["Alpha"].links
    require(len(alpha)==1 and alpha[0].from_node==optics and alpha[0].from_socket.name=="Opacity"
            and not bsdf.inputs["Normal"].is_linked, "material no longer has one native alpha route")
    require(len(nodes["Coupon Output"].inputs["Surface"].links)==1
            and nodes["Coupon Output"].inputs["Surface"].links[0].from_node==bsdf,
            "wrong original closure")
    optics_textures=[n.image for n in optics.node_tree.nodes if n.type=="TEX_IMAGE"]
    require(len(optics_textures)==1, "unexpected extra optical image")
    images={"Optics":optics_textures[0], "Tint":nodes["Coupon Tint"].image,
            "Roughness":nodes["Coupon Roughness"].image}
    for lane, expected in image_bytes(p).items():
        img=images[lane]
        require(img.packed_file is not None and tuple(img.size)==(cf.SIDE,cf.SIDE)
                and img.colorspace_settings.name=="Non-Color", "image source unavailable")
        raw=np.empty(cf.PIXELS*4,np.float32)
        img.pixels.foreach_get(raw)
        actual=np.rint(raw.reshape(cf.SIDE,cf.SIDE,4)[::-1]*255)
        require(np.array_equal(actual.reshape(-1,4),expected), "packed map changed: "+lane)
    return tuple(im.name for im in images.values())


def plane(scene, name, center, width, height, mat, uv=None):
    x,y,z=center
    w,h=width/2,height/2
    mesh=bpy.data.meshes.new(name)
    mesh.from_pydata([(x-w,y-h,z),(x+w,y-h,z),(x+w,y+h,z),(x-w,y+h,z)],[],[(0,1,2,3)])
    uv_layer=mesh.uv_layers.new(name="UVMap")
    flat=([0,0,1,0,1,1,0,1] if uv is None else list(uv)*4)
    uv_layer.data.foreach_set("uv",flat)
    mesh.update()
    obj=bpy.data.objects.new(name,mesh)
    scene.collection.objects.link(obj)
    mesh.materials.append(mat)


def camera(scene, target, ortho, angle):
    cam=scene.camera
    if cam is None:
        data=bpy.data.cameras.new("Craft view")
        cam=bpy.data.objects.new("Craft view", data)
        scene.collection.objects.link(cam)
        scene.camera=cam
    cam.data.type="ORTHO"
    cam.data.ortho_scale=ortho
    cam.data.clip_end=1000.
    radians=math.radians(angle)
    cam.location=Vector(target)+Vector((math.sin(radians)*20.,0,math.cos(radians)*20.))
    # Preserve the world-Y coupon row direction at every tilt, including 0°.
    c, s = math.cos(radians), math.sin(radians)
    cam.rotation_euler=Matrix(((c,0.,s),(0.,1.,0.),(-s,0.,c))).to_euler()
    bpy.context.view_layer.update()
    return cam


def setup_scene(scene, width, height):
    scene.render.engine="CYCLES"
    scene.cycles.device="CPU"
    scene.cycles.use_adaptive_sampling=False
    scene.cycles.use_denoising=False
    scene.cycles.use_animated_seed=False
    scene.cycles.transparent_max_bounces=8
    scene.render.threads_mode="FIXED"
    scene.render.threads=2
    scene.render.resolution_x=width
    scene.render.resolution_y=height
    scene.render.resolution_percentage=100
    scene.render.film_transparent=False
    scene.view_settings.view_transform="Raw"
    scene.view_settings.exposure=0.
    scene.view_settings.gamma=1.
    scene.world=bpy.data.worlds.new("Craft coupon backing")
    scene.world.use_nodes=True


def set_world(scene, white):
    bg=scene.world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value=(1.,1.,1.,1.)
    bg.inputs["Strength"].default_value=float(white)


def area(scene, energy):
    lamp=bpy.data.lights.new("Craft coupon area",type="AREA")
    lamp.energy=energy
    lamp.shape="DISK"
    lamp.size=15.
    obj=bpy.data.objects.new("Craft coupon area",lamp)
    scene.collection.objects.link(obj)
    obj.location=(0.,2.,15.)
    obj.rotation_euler=(Vector((0.,0.,0.))-obj.location).to_track_quat("-Z","Y").to_euler()
    return obj


def gallery(output, cases, materials):
    # Fresh process, factory settings. Never operate on the user's project.
    scene=bpy.context.scene
    for obj in list(scene.objects):
        bpy.data.objects.remove(obj,do_unlink=True)
    scene.name="Local craft coupon (planar projection only)"
    setup_scene(scene,768,768)
    scene.view_settings.view_transform="AgX"
    set_world(scene,.7)
    area(scene,900)
    mats={}
    for idx,(name,(summary,p)) in enumerate(cases.items()):
        mat=make_material(materials,name,p)
        mat["source_nominal_size_mm"]=list(summary[:3])
        mat["source_retained_gsm"]=summary[3]
        mats[name]=mat.name
        plane(scene,name,((idx%3-1)*1.5,(1-idx//3)*1.5,0.),1.25,1.,mat)
        verify_material(mat,p)
    camera(scene,(0.,0.,0.),5.0,0.)
    scene.cycles.samples=32
    bpy.ops.wm.save_as_mainfile(filepath=str(output/"certified-local-craft.blend"))
    require("certified-local-craft.blend" in bpy.data.filepath, "packed scene not saved")
    return mats


def set_route(mat, route):
    nodes=mat.node_tree.nodes
    links=mat.node_tree.links
    out=nodes["Coupon Output"]
    for link in list(out.inputs["Surface"].links): links.remove(link)
    if route=="full":
        links.new(nodes["Coupon Principled"].outputs["BSDF"],out.inputs["Surface"])
        return
    alpha=nodes["Native Optics V1"].outputs["Opacity"]
    emission=nodes.get("Measurement emission") or nodes.new("ShaderNodeEmission")
    emission.name="Measurement emission"
    for link in list(emission.inputs["Color"].links): links.remove(link)
    emission.inputs["Strength"].default_value=1.
    if route in ("alpha","tint"):
        links.new(alpha if route=="alpha" else nodes["Coupon Tint"].outputs["Color"],emission.inputs["Color"])
        links.new(emission.outputs["Emission"],out.inputs["Surface"])
    else:
        require(route=="direct","unknown closure route")
        emission.inputs["Color"].default_value=(0.,0.,0.,1.)
        trans=nodes.get("Measurement transparency") or nodes.new("ShaderNodeBsdfTransparent")
        trans.name="Measurement transparency"
        trans.inputs["Color"].default_value=(1.,1.,1.,1.)
        mix=nodes.get("Measurement mix") or nodes.new("ShaderNodeMixShader")
        mix.name="Measurement mix"
        links.new(alpha,mix.inputs[0])
        links.new(trans.outputs["BSDF"],mix.inputs[1])
        links.new(emission.outputs["Emission"],mix.inputs[2])
        links.new(mix.outputs["Shader"],out.inputs["Surface"])


def capture(scene, mats, route, white, seed, spp, angle, output, centers, fixture_sha):
    for mat in mats.values(): set_route(mat,route)
    scene.cycles.samples=spp
    scene.cycles.seed=seed
    set_world(scene,white)
    cam=camera(scene,(0.,0.,0.),max(scene.render.resolution_x,scene.render.resolution_y)/CELL,angle)
    stamp=f"reachin.craft-coupon.v1:{route}:{white}:{seed}:{spp}:{angle}:{fixture_sha}"
    scene.render.use_stamp_note=True
    scene.render.use_stamp=False
    scene.render.stamp_note_text=stamp
    fmt=scene.render.image_settings
    fmt.file_format="OPEN_EXR"
    fmt.color_depth="32"
    fmt.color_mode="RGBA"
    fmt.exr_codec="ZIP"
    path=output/f"{route}-{int(white)}-s{seed}-a{angle}.exr"
    scene.render.filepath=str(path)
    require("FINISHED" in bpy.ops.render.render(write_still=True),"render failed")
    img=bpy.data.images.load(str(path),check_existing=False)
    try:
        w,h=img.size
        require(img.is_float and (w,h)==(scene.render.resolution_x,scene.render.resolution_y),"unexpected image format")
        raw=np.empty(w*h*4,np.float32)
        img.pixels.foreach_get(raw)
        raw=raw.reshape(h,w,4)
        require(np.isfinite(raw).all(),"nonfinite render")
        result=[]
        sample_pixels=[]
        for center in centers:
            uv=world_to_camera_view(scene,cam,Vector(center))
            x,y=int(uv.x*w),int(uv.y*h)
            require(2<=x<w-2 and 2<=y<h-2,"projected witness outside frame")
            sample_pixels.append([x,y])
            result.append(raw[y-2:y+2,x-2:x+2,:3].mean(axis=(0,1)))
    finally:
        bpy.data.images.remove(img)
    return np.asarray(result), {"file":path.name,"sha256":sha(path),"stamp":stamp,
                                 "angle":angle,"route":route,"white":white,"seed":seed,"samples":spp,
                                 "resolution":[w,h],"sample_pixels_xy_bottom_up":sample_pixels}


def verify_probe(output, cases, names, fixture_sha):
    # No addon module or disk texture is needed after opening the packed result.
    require("FINISHED" in bpy.ops.preferences.addon_disable(module="reachin_stockings"),"disable addon failed")
    bpy.ops.wm.open_mainfile(filepath=str(output/"certified-local-craft.blend"),load_ui=False,use_scripts=False)
    require("reachin_stockings" not in bpy.context.preferences.addons,"addon unexpectedly active")
    mats={name:bpy.data.materials[mat] for name,mat in names.items()}
    identities=[]
    for name,mat in mats.items():
        identities.extend(verify_material(mat,cases[name][1]))
    require(len(set(identities))==3*len(names),"material images were shared")
    pixels=cf.observation_indices(cases)
    scene=bpy.data.scenes.new("Fixed texel camera verification")
    bpy.context.window.scene=scene
    setup_scene(scene,CELL*(len(pixels)+1), CELL*(len(mats)+1))
    area(scene,850)
    centers=[]
    expected=[]
    for idx,(name,mat) in enumerate(mats.items()):
        for j,pix in enumerate(pixels):
            x=j-(len(pixels)-1)/2
            y=(len(mats)-1)/2-idx
            center=(x,y,0.)
            centers.append(center)
            p=cases[name][1][pix]
            expected.append(p)
            tx,ty=pix%cf.SIDE,pix//cf.SIDE
            uv=((tx+.5)/cf.SIDE,1.-(ty+.5)/cf.SIDE)
            plane(scene,f"{name}-texel-{pix}",center,.98,.98,mat,uv)
    expected=np.asarray(expected)
    receipt={"schema":1,"scope":"fixed synthetic planar swatch, actual Blender 5.3 V1 material group; not physical yarn or production garment",
             "fixture_sha256":fixture_sha,"blend_sha256":sha(output/"certified-local-craft.blend"),
             "blender_build":bpy.app.build_hash.decode(),"texels":pixels,"cases":list(mats),
             "samples_per_probe":16,"seed_pair":SEEDS,"captures":[]}
    direct_peaks=[]
    full_pairs={}
    def run(route,white,seed,spp,angle):
        result, stamp=capture(scene,mats,route,white,seed,spp,angle,output,centers,fixture_sha)
        stamp["linear_rgb"]=result.tolist()
        receipt["captures"].append(stamp)
        return result
    tint=run("tint",False,SEEDS[0],1,0)
    require(np.max(abs(tint-cf.byte(expected[:,cf.RED:cf.BLUE+1])/255.))<2e-5,"linear tint readback differs")
    for angle,col in zip(cf.ANGLES,(cf.A0,cf.A45,cf.A75)):
        alpha=run("alpha",False,SEEDS[0],1,angle)
        require(np.max(abs(alpha-expected[:,col:col+1]))<2e-5,"native alpha differs from checked packed model")
        direct=[]
        for seed in SEEDS:
            got=run("direct",True,seed,128,angle)
            err=float(np.max(abs(got-(1.-expected[:,col:col+1]))))
            require(err<2e-5,"direct camera transmission beyond predeclared absolute tolerance")
            direct_peaks.append(err)
            # Complete apertures and fixed-sheet zeros are deterministic.
            require(np.allclose(got[expected[:,col]==0.],1.,atol=3e-6,rtol=0.),"pure opening did not transmit")
            direct.append(got)
        require(np.max(abs(direct[0]-direct[1]))<2e-5,"direct repeated render differs")
        if angle in (0,75):
            for seed in SEEDS:
                black=run("full",False,seed,64,angle)
                white=run("full",True,seed,64,angle)
                require(np.allclose(black[expected[:,col]==0.],0.,atol=3e-6,rtol=0.)
                        and np.allclose(white[expected[:,col]==0.],1.,atol=3e-6,rtol=0.),
                        "full camera response leaks into a true opening")
                gain=white-black
                # This is a full material backing response; never compare it
                # TO the V1 scalar as though both were transmission.
                full_pairs[(angle,seed)]={"black":black,"white":white,
                    "full_minus_direct_max":float(np.max(abs(gain-(1.-expected[:,col:col+1]))))}
    receipt["direct_max_absolute_error"]=max(direct_peaks)
    receipt["full_backing_minus_direct_max"]={f"{angle}/{seed}":v["full_minus_direct_max"] for (angle,seed),v in full_pairs.items()}
    receipt["source_support_ledger"]={k:v[0].tolist() for k,v in cases.items()}
    (output/"receipt.json").write_text(json.dumps(receipt,allow_nan=False,indent=2)+"\n")
    print("NATIVE_CRAFT_COUPON_PASS",len(mats),len(pixels),len(receipt["captures"]),
          receipt["direct_max_absolute_error"],receipt["full_backing_minus_direct_max"],flush=True)


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--fixture",type=Path,required=True)
    parser.add_argument("--fixture-sha256",required=True)
    parser.add_argument("--addon",type=Path,required=True)
    parser.add_argument("--addon-sha256",required=True)
    parser.add_argument("--out",type=Path,required=True)
    args=parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    require(bpy.app.version[:2]==(5,3),"requires Blender 5.3")
    cases=cf.load(args.fixture,args.fixture_sha256)
    require(not args.out.exists(),"output directory already exists")
    require(args.addon.is_file() and sha(args.addon)==args.addon_sha256,"addon digest differs")
    require("FINISHED" in bpy.ops.preferences.addon_install(filepath=str(args.addon),overwrite=True),"install failed")
    require("FINISHED" in bpy.ops.preferences.addon_enable(module="reachin_stockings"),"enable failed")
    from reachin_stockings import materials
    require(sha(materials.__file__)==sha(REPO/"plugins/blender/reachin_stockings/materials.py"),
            "installed material construction differs from source checkout")
    args.out.mkdir(parents=True,exist_ok=False)
    names=gallery(args.out,cases,materials)
    verify_probe(args.out,cases,names,args.fixture_sha256)


if __name__=="__main__":
    main()
