"""Installed ZIP entrypoint regression for the selected-leg standard-glTF handoff.

The hosted test reuses the exact actual CLI package bytes produced by the
previous standalone native gate. Local synthetic mode never asserts actual
CLI/FFI output. No native library or renderer is needed for this operator.
"""
from __future__ import annotations

import argparse
import importlib
import json
import os
from pathlib import Path
import runpy
from shutil import copytree
import struct
import sys
import tempfile
from unittest.mock import patch
import zipfile

import bpy

HERE=Path(__file__).resolve().parent
ROOT=HERE.parents[1]
SHARED=("reachin_single_leg_package","import_single_leg_blender")


def fixture_helpers():
    # Reuse the existing frozen fixture and independent scene assertions,
    # but never let its standalone absolute tool imports satisfy installed
    # addon relative imports. Test helper references are retained only for
    # constructing synthetic input and readback; later use installed modules.
    before=list(sys.path)
    assert all(name not in sys.modules for name in SHARED)
    try:
        helper=runpy.run_path(str(ROOT/"tools/test_blender_single_leg.py"))
    finally:
        sys.path[:]=before
        for name in SHARED:
            sys.modules.pop(name,None)
    return helper


def install(root):
    builder=runpy.run_path(str(HERE/"build_zip.py"))
    archive=builder["build_zip"](root/"reachin_single_leg.zip",None)
    with zipfile.ZipFile(archive) as zf:
        names=zf.namelist()
        assert len(names)==len(set(names))
        for name in SHARED:
            assert zf.read("reachin_stockings/"+name+".py")==(ROOT/"tools"/(name+".py")).read_bytes()
        assert not any(name.startswith("reachin_stockings/lib/") for name in names)
    assert bpy.ops.preferences.addon_install(filepath=str(archive),overwrite=True)=={"FINISHED"}
    assert bpy.ops.preferences.addon_enable(module="reachin_stockings")=={"FINISHED"}
    assert bpy.ops.reachin.generate_stocking.get_rna_type()
    assert bpy.ops.reachin.import_single_leg_package.poll()
    return archive


def snapshot_settings():
    s=bpy.context.scene.reachin_stockings
    return (s.recipe_json,s.use_exact_recipe_json,s.body_mode,s.last_abi_status,
            s.last_generation_summary,s.last_material_summary,s.last_render_budget_summary,
            s.last_warnings,s.generated_bundled_object,
            bpy.data.colorspace.working_space_interop_id,
            bpy.context.scene.render.engine,bpy.context.scene.unit_settings.system,
            bpy.context.scene.unit_settings.scale_length)


def snapshot_scene(imp):
    view=bpy.context.view_layer
    return (imp.snapshots(),tuple(o.name for o in bpy.context.selected_objects),
            view.objects.active,view.active_layer_collection,snapshot_settings())


def owned(imp):
    return {c[imp.OWNER]:c for c in bpy.data.collections if imp.OWNER in c}


def invoke_success(imp,package,**kw):
    before=owned(imp)
    settings=snapshot_settings()
    active=bpy.context.view_layer.objects.active
    selected=tuple(o.name for o in bpy.context.selected_objects)
    assert bpy.ops.reachin.import_single_leg_package(expected_sha256=package.package_sha256,**kw)=={"FINISHED"}
    after=owned(imp)
    assert set(before)<set(after) and len(after)==len(before)+1
    owner=after[next(iter(set(after)-set(before)))]
    assert owner["reachin_single_leg_package_sha256"]==package.package_sha256
    assert bpy.context.view_layer.objects.active==active
    assert tuple(o.name for o in bpy.context.selected_objects)==selected
    assert snapshot_settings()==settings
    mesh=next(o for o in owner.objects if o.type=="MESH")
    # This is not a generated native-result association.
    assert mesh.reachin_stockings.source_object is None
    assert mesh.reachin_stockings.generated_object is None
    assert "reachin_stockings_meta" not in mesh
    return owner


def cancelled(imp,reason,**kw):
    before=snapshot_scene(imp)
    try:
        result=bpy.ops.reachin.import_single_leg_package(**kw)
    except RuntimeError as exc:
        assert reason in str(exc),(reason,str(exc))
    else:
        assert result=={"CANCELLED"},result
    assert snapshot_scene(imp)==before,reason


def source_unchanged(path,package,pkg):
    assert all(pkg.sha((path/name).read_bytes())==digest for name,digest in package.file_hashes.items())


def full_fixture_hashes(path,pkg):
    # The runner's CLI packages are generated regular files only; verify the
    # untouched supplemental/other-LOD bytes in addition to seven consumed
    # files, without teaching the importer to read them.
    return {p.relative_to(path).as_posix():pkg.sha(p.read_bytes())
            for p in path.rglob("*") if p.is_file()}


def make_marker():
    data=bpy.data.meshes.new("unrelated-existing-mesh")
    data.from_pydata([(0,0,0),(1,0,0),(0,1,0)],[],[(0,1,2)])
    material=bpy.data.materials.new("unrelated-existing-material")
    data.materials.append(material)
    marker=bpy.data.objects.new("unrelated-existing-body",data)
    bpy.context.scene.collection.objects.link(marker)
    for o in bpy.context.selected_objects:o.select_set(False)
    marker.select_set(True)
    bpy.context.view_layer.objects.active=marker
    return marker


def run(root,originals):
    helper=fixture_helpers()
    mode="actual" if originals is not None else "synthetic"
    if originals is None:
        originals=tuple(helper["synthetic_package"](root,s) for s in ("left","right"))
    copies=[]
    for source,side in zip(originals,("left","right")):
        target=root/("private-"+side)
        copytree(source,target)
        copies.append(target)

    assert not bpy.data.filepath,"start in isolated unsaved Blender"
    install(root)
    # Canonical module paths and byte identity checked from the actual
    # installed namespace, not a repository import or monkeypatched loader.
    before_paths=tuple(sys.path)
    assert all(name not in sys.modules for name in SHARED)
    from reachin_stockings import abi
    pkg=importlib.import_module("reachin_stockings.reachin_single_leg_package")
    imp=importlib.import_module("reachin_stockings.import_single_leg_blender")
    for name,module in zip(SHARED,(pkg,imp)):
        path=Path(module.__file__).resolve()
        assert path.parent!=ROOT/"tools" and path.parent!=HERE/"reachin_stockings"
        assert path.is_relative_to(Path(bpy.utils.user_resource("SCRIPTS")).resolve())
        assert module.__package__=="reachin_stockings"
        assert path.read_bytes()==(ROOT/"tools"/(name+".py")).read_bytes()
    assert tuple(sys.path)==before_paths
    assert all(name not in sys.modules for name in SHARED)
    # Existing #284's readback function exercises the actual installed data;
    # point its helper module references at the installed sources.
    check_owner=helper["check_owner"]
    check_owner.__globals__.update(pkg=pkg,imp=imp)
    lp,rp=map(pkg.inspect_package,copies)
    original_hashes=[full_fixture_hashes(path,pkg) for path in originals]
    for path,package in zip(originals,(lp,rp)):
        source_unchanged(path,package,pkg)
    assert lp.identity["side"]=="left" and rp.identity["side"]=="right"
    assert lp.identity["piece_id"]!=rp.identity["piece_id"]

    marker=make_marker()
    marker_data=marker.data
    marker_material=marker.active_material
    settings_before=snapshot_settings()
    bpy.ops.object.mode_set(mode="EDIT")
    assert not bpy.ops.reachin.import_single_leg_package.poll()
    bpy.ops.object.mode_set(mode="OBJECT")
    assert bpy.ops.reachin.import_single_leg_package.poll()

    # The import operator must work with zero native library calls and not
    # mutate the native Scene settings. The preexisting ABI operator remains
    # registered; its actual library tests still run in their original gate.
    with patch.object(abi,"load_library",side_effect=AssertionError("single-leg import must not load FFI")) as load:
        cancelled(imp,"Save the current .blend",filepath="//private-left/single_leg_manifest.json")
        cancelled(imp,"absolute local",filepath="private-left/single_leg_manifest.json")
        cancelled(imp,"Select single_leg_manifest.json",filepath=str(copies[0]/"chart_samples.json"))
        cancelled(imp,"absolute local",filepath="https://invalid.example/single_leg_manifest.json")
        symlink=root/"symlink-private"
        symlink.symlink_to(copies[0],target_is_directory=True)
        cancelled(imp,"symbolic link",filepath=str(symlink))
        cancelled(imp,"caller-pinned package hash mismatch",filepath=str(copies[0]/"single_leg_manifest.json"),
                  expected_sha256="0"*64)
        stale=root/"stale-private"
        copytree(copies[0],stale)
        mapfile=stale/"chart_map.json"
        mapfile.write_bytes(mapfile.read_bytes()+b" ")
        cancelled(imp,"stale package hash",filepath=str(stale/"single_leg_manifest.json"))

        # Normal user entrypoint: file picker manifest and directory paths.
        a=invoke_success(imp,lp,filepath=str(copies[0]/"single_leg_manifest.json"),directory="")
        b=invoke_success(imp,rp,filepath="",directory=str(copies[1]))
        sa=check_owner(a,lp); sb=check_owner(b,rp)
        assert a[imp.OWNER]!=b[imp.OWNER]

        # Reversed temporary clone after *real* import must fail and rollback
        # through the installed operator, not just the standalone helper.
        original=imp.verified_clone
        def reversed_clone(p):
            doc,binary=pkg.unpack_glb(original(p))
            prim=doc["meshes"][0]["primitives"][0]
            bv=doc["bufferViews"][doc["accessors"][prim["indices"]]["bufferView"]]
            off=bv["byteOffset"]; raw=bytearray(binary)
            u,v=struct.unpack_from("<II",raw,off)
            struct.pack_into("<II",raw,off,v,u)
            return pkg.pack_glb(doc,bytes(raw))
        with patch.object(imp,"verified_clone",side_effect=reversed_clone):
            cancelled(imp,"reversed imported source triangle",filepath=str(copies[0]/"single_leg_manifest.json"))

        # Blender-relative filepath only after saving the current file. The
        # test uses the genuine operator in a new independent owner.
        base=root/"relative-base.blend"
        assert bpy.ops.wm.save_as_mainfile(filepath=str(base))=={"FINISHED"}
        relative="//"+os.path.relpath(copies[0]/"single_leg_manifest.json",root).replace(os.sep,"/")
        again=invoke_success(imp,lp,filepath=relative,directory="")
        assert check_owner(again,lp)==sa
        again.hide_render=True
        assert not a.hide_render and not b.hide_render and check_owner(b,rp)==sb
        for obj in list(again.objects):
            bpy.data.objects.remove(obj,do_unlink=True)
        bpy.data.collections.remove(again,do_unlink=True)
        assert check_owner(a,lp)==sa and check_owner(b,rp)==sb
        assert marker.data==marker_data and marker.active_material==marker_material
        assert snapshot_settings()==settings_before
        assert load.call_count==0
    assert tuple(sys.path)==before_paths and all(name not in sys.modules for name in SHARED)

    for path,package in zip(copies,(lp,rp)):
        source_unchanged(path,package,pkg)
    names=(a.name,b.name)
    out=root/"installed-reopen.blend"
    imp.save_new(out)
    hidden=[]
    for path in copies:
        hidden_path=path.with_name("unavailable-"+path.name)
        path.rename(hidden_path)
        assert not path.exists()
        hidden.append(hidden_path)
    assert bpy.ops.wm.open_mainfile(filepath=str(out))=={"FINISHED"}
    assert check_owner(bpy.data.collections[names[0]],lp)==sa
    assert check_owner(bpy.data.collections[names[1]],rp)==sb
    assert bpy.data.objects.get("unrelated-existing-body").active_material.name=="unrelated-existing-material"
    for path,package in zip(hidden,(lp,rp)):
        source_unchanged(path,package,pkg)
    for path,package,all_hashes in zip(originals,(lp,rp),original_hashes):
        source_unchanged(path,package,pkg)
        assert full_fixture_hashes(path,pkg)==all_hashes
    assert bpy.ops.reachin.import_single_leg_package.poll()
    result={"left":sa,"right":sb,"mode":mode,"zero_ffi_calls":True,"zip_shared_bytes":True,
            "no_global_tool_imports":True,"path_negatives":7,"post_import_rollback":1,"object_mode_poll":True,
            "relative_path_repeat":True,"reopen":True,"original_packages_unchanged":True}
    prefix="BLENDER_SINGLE_LEG_INSTALLED_ACTUAL_PASS" if mode=="actual" else "BLENDER_SINGLE_LEG_INSTALLED_SYNTHETIC_PASS"
    print(prefix+" "+json.dumps(result,sort_keys=True))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--left",type=Path); p.add_argument("--right",type=Path)
    args=p.parse_args(sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else [])
    assert (args.left is None)==(args.right is None),"provide both actual CLI packages or neither"
    originals=(args.left.resolve(),args.right.resolve()) if args.left is not None else None
    with tempfile.TemporaryDirectory(prefix="reachin-installed-single-leg-") as temp:
        run(Path(temp),originals)


if __name__=="__main__":
    main()
