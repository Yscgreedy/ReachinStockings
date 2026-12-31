#!/usr/bin/env python3
"""Snapshot baseline prepared LOD0 via an explicitly SHA-pinned existing ABI."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
FIXTURES = {
    "standard":"cc0_female_standard",
    "generic":"cc0_female_generic",
    "athletic":"cc0_female_athletic",
}


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f,"sha256").hexdigest()


def write_new(path, text):
    with path.open("x",encoding="utf-8",newline="\n") as f:
        f.write(text)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library",required=True,type=Path)
    parser.add_argument("--sha256",required=True)
    parser.add_argument("--build-id",required=True,help="Caller-recorded build provenance, not inferred")
    parser.add_argument("--fixtures",required=True,type=Path,help="Existing output of tools/archive/toe_front_frames.rs")
    args=parser.parse_args()
    libpath=args.library.resolve(strict=True)
    if sha(libpath)!=args.sha256:
        raise ValueError("library SHA-256 mismatch")
    for name in FIXTURES:
        d=args.fixtures/name
        for file in ("body.obj","frames.json"):
            if not (d/file).is_file():
                raise ValueError("missing exact frame/body fixture")
        for file in ("stocking-lod0.obj","recipe.rsk.json","snapshot.json"):
            if (d/file).exists():
                raise ValueError("refusing to overwrite fixture")
    spec=importlib.util.spec_from_file_location("reachin_abi",ROOT/"plugins/blender/reachin_stockings/abi.py")
    abi=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(abi)
    lib,actual_path,version=abi.load_library(str(libpath))
    if Path(actual_path).resolve()!=libpath:
        raise ValueError("ABI chose a different library")
    source=ROOT/"validation/asset-v1/black.rsk.json"
    for name,mannequin in FIXTURES.items():
        d=args.fixtures/name
        recipe=json.loads(source.read_text())
        recipe["silhouette"].update(cut_type="pantyhose",s_end=.90,thigh_squish=0.,open_toe=False)
        recipe["pose"].update(mannequin=mannequin,knee_bend=0.,hip_shift=0.,heel_arch=0.,animate_walk=False)
        recipe["export"].update(macro_resolution=256,micro_resolution=128,export_lods=False,
                                export_body_squish_morph=False,render_triangle_budget=None)
        payload=json.dumps(recipe,sort_keys=True,allow_nan=False)
        with abi.generate_static_assets(lib,payload) as handle:
            mesh=handle.lod0_mesh()
            receipt=handle.render_budget_receipt() if hasattr(handle,"render_budget_receipt") else None
            if receipt is not None:
                raise ValueError("expected no opt-in render budget receipt")
            positions=mesh["positions"]; ids=mesh["indices"]
            if not positions or not ids or len(ids)%3:
                raise ValueError("invalid returned mesh")
            with (d/"stocking-lod0.obj").open("x",encoding="utf-8",newline="\n") as f:
                for p in positions: f.write(f"v {p[0]} {p[1]} {p[2]}\n")
                for a,b,c in zip(ids[::3],ids[1::3],ids[2::3]):
                    f.write(f"f {a+1} {b+1} {c+1}\n")
            write_new(d/"recipe.rsk.json",payload+"\n")
            # s_param=0 internal ridge marker is a diagnostic clue, not stable
            # seam identity; endpoints may have nonzero param and copies exist.
            marker=[i for i,s in enumerate(mesh["s_params"]) if s==0.]
            receipt={"caller_build_id":args.build_id,"library_sha256":args.sha256,
                     "abi":version,"recipe_source_sha256":sha(source),
                     "pose":"neutral prepared (unskinned) ABI LOD0",
                     "fixture":name,"render_budget":"absent",
                     "vertices":len(positions),"triangles":len(ids)//3,
                     "topology_matches":mesh["topology_matches"],
                     "zero_s_param_vertices":len(marker),
                     "zero_s_param_exact_positions":len({positions[i] for i in marker}),
                     "hashes":{f:sha(d/f) for f in ("body.obj","frames.json","stocking-lod0.obj","recipe.rsk.json")}}
            write_new(d/"snapshot.json",json.dumps(receipt,indent=2,allow_nan=False)+"\n")
            print(name,receipt["vertices"],receipt["triangles"],receipt["zero_s_param_vertices"])
    if lib.reachin_live_handle_count():
        raise ValueError("native handles not released")


if __name__=="__main__":
    main()
