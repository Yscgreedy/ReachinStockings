#!/usr/bin/env python3
"""#240 V1: validate offline image observation inputs; never fit or infer physics."""
from __future__ import annotations

import argparse
from collections import defaultdict
import hashlib
import json
import math
from pathlib import Path, PurePosixPath
import sys
import subprocess

from jsonschema import Draft202012Validator, ValidationError

# Reuse the descriptive Rec.709 weighting; do not import the calibration solver.
from measure_dual_reference import luma

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = ROOT / "validation/image-observation-v1/schema.json"
REFERENCES = {
    "hosiery_v1": ROOT / "validation/hosiery-v1/samples.json",
    "dual_reference_v1": ROOT / "validation/dual-reference-v1/scene.json",
    "optical_coupon_v1": ROOT / "validation/optical-coupon-v1/scene.json",
}
MAX_JSON = 16 * 1024 * 1024
MAX_IMAGE = 128 * 1024 * 1024
WINDOW = 11
ROLES = ("sample_black", "sample_white", "bare_black", "bare_white")
CAPTURE_FIELDS = ("body", "pose", "camera", "scale", "lighting", "photometry", "skin", "occlusion")
ADVICE = {
    "body": "Record the authorized body/mesh identity, metric units and frame.",
    "pose": "Record neutral binding or already-posed state separately from fit basis.",
    "camera": "Record camera projection, pose, image dimensions and framing.",
    "scale": "Capture a metric reference at the ROI or a known orthographic scale.",
    "lighting": "Record light directions, intensity units and apparent angular sizes.",
    "photometry": "Lock exposure, white balance and tone mapping; retain linear originals.",
    "skin": "Record compatible skin/reference backing or an authorized bare mannequin capture.",
    "occlusion": "Register visible anatomy and document the occluders.",
    "background": "Capture known background and matched bare/black/white references if available.",
    "registration": "Register each ROI to the same projected visible anatomical anchor.",
    "linear": "Retain unclipped scene-linear float originals and registered ROI samples.",
}


class ContractError(ValueError):
    pass


def require(condition, message):
    if not condition:
        raise ContractError(message)


def exact_keys(value, keys, context):
    require(isinstance(value, dict) and set(value) == set(keys), f"{context}: unexpected or missing fields")


def unique(pairs):
    out = {}
    for key, value in pairs:
        require(key not in out, "duplicate JSON field")
        out[key] = value
    return out


def reject_special(value):
    if type(value) is float:
        require(math.isfinite(value), "non-finite JSON number")
    elif type(value) is int:
        require(value.bit_length()<=53,"integer exceeds exact numeric bound")
    elif isinstance(value, dict):
        for item in value.values():
            reject_special(item)
    elif isinstance(value, list):
        for item in value:
            reject_special(item)


def parse_json(payload):
    obj=json.loads(payload,object_pairs_hook=unique)
    reject_special(obj)
    return obj


def read_json_bytes(path):
    require(path.is_file(),"JSON input must be a regular file")
    require(path.stat().st_size <= MAX_JSON, "JSON input exceeds V1 bound")
    with path.open("rb") as stream:
        payload=stream.read(MAX_JSON+1)
    require(len(payload)<=MAX_JSON,"JSON input exceeds V1 bound")
    return payload


def read_json(path):
    return parse_json(read_json_bytes(path))


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False)


def physical_canonical(v):
    # Compare declared numeric values independent of JSON 1 vs 1.0 or -0.0.
    def normalize(item):
        if type(item) is float and item.is_integer():
            return int(item)
        if isinstance(item,list):
            return [normalize(x) for x in item]
        if isinstance(item,dict):
            return {k:normalize(x) for k,x in item.items()}
        return item
    return canonical(normalize(v))


def hash_file(path, bound=MAX_IMAGE):
    require(path.is_file() and path.stat().st_size <= bound, "missing or oversized input artifact")
    digest=hashlib.sha256()
    total=0
    with path.open("rb") as stream:
        for chunk in iter(lambda:stream.read(1024*1024),b""):
            total+=len(chunk)
            require(total<=bound,"input artifact exceeds V1 bound")
            digest.update(chunk)
    return digest.hexdigest()


def is_inside(path, root):
    return path == root or root in path.parents


class Dataset:
    """Resolve only manifest-root-relative regular files, with hashes and no symlinks."""
    def __init__(self, root, private=False):
        self.root = root.resolve(strict=True)
        self.private=private
        if private:
            checkout=ROOT.resolve()
            require(not is_inside(self.root,checkout) and not is_inside(checkout,self.root),
                    "authorized local dataset root must be disjoint from public checkout")
        self.cache = {}
        self.json_cache = {}

    def resolve(self, reference, bound=MAX_IMAGE):
        name = reference["path"]
        rel = PurePosixPath(name)
        require(not rel.is_absolute() and rel.as_posix() == name and
                not any(p in ("", ".", "..") or ":" in p or "\\" in p or "\0" in p for p in rel.parts),
                "invalid relative artifact path")
        current = self.root
        for part in rel.parts:
            current = current / part
            require(not current.is_symlink(), "symlink artifact path rejected")
        path = current.resolve(strict=True)
        require(is_inside(path, self.root) and path.is_file() and path.stat().st_size <= bound,
                "artifact outside dataset, non-file or oversized")
        if self.private:
            require(not is_inside(path,ROOT.resolve()),"authorized artifact inside public checkout")
        if path not in self.cache:
            self.cache[path] = hash_file(path, bound)
        require(self.cache[path] == reference["sha256"], "artifact SHA-256 mismatch")
        return path

    def json(self, ref):
        path = self.resolve(ref, MAX_JSON)
        if path not in self.json_cache:
            payload=read_json_bytes(path)
            require(hashlib.sha256(payload).hexdigest()==self.cache[path],"JSON artifact changed after hashing")
            self.json_cache[path]=parse_json(payload)
        return self.json_cache[path]


def load_references():
    refs = {key: hash_file(path, MAX_JSON) for key, path in REFERENCES.items()}
    samples = read_json(REFERENCES["hosiery_v1"])
    dual = read_json(REFERENCES["dual_reference_v1"])
    bodies = {key: value["sha256"] for key, value in samples["assets"].items() if key.startswith("cc0_")}
    for row in dual["samples"]:
        name = "cc0_female_generic" if row["id"] == "MIST55D" else "cc0_female_standard"
        bodies[name] = row["body"]["sha256"]
    return refs, samples["samples"], bodies


def unit_vector(v):
    return abs(sum(x*x for x in v)-1.0) <= 1e-4


def int_frame(frame):
    require(len(frame) == 2 and all(type(v) is int and 1 <= v <= 8192 for v in frame), "invalid integer frame")


def known(field):
    return field["kind"] != "unknown"


def qualified(field, synthetic):
    # Nominal values are useful for declared synthetic controls, not assume
    # they are known acquisition conditions for a real photo.
    return known(field) and field["confidence"] != "low" and (synthetic or field["kind"] != "nominal")


def value(field):
    return field["value"]


def check_provenance(field, synthetic):
    require(not (synthetic and field["kind"] == "measured"), "synthetic metadata cannot claim measurement")


def check_condition(obs, synthetic, catalog, bodies):
    condition = obs["condition"]
    frame = obs["frame_px"]
    int_frame(frame)
    for field in (*condition.values(), obs["background"]):
        check_provenance(field, synthetic)
    body, pose, camera, scale, lighting = (condition[k] for k in ("body", "pose", "camera", "scale", "lighting"))
    if known(body):
        b = value(body)
        if b["body_id"] in bodies:
            require(b["asset_sha256"] == bodies[b["body_id"]], "catalog body SHA mismatch")
        elif synthetic:
            raise ValueError("unknown synthetic catalog body")
    sample = obs["sample_id"]
    if sample in catalog:
        require(obs["state_id"] in {s["id"] for s in catalog[sample]["states"]}, "unknown catalog sample state")
    elif sample in ("MIST55D", "CHARCOAL82D"):
        require(obs["state_id"] == "fitted", "unknown dual sample state")
    elif synthetic:
        raise ValueError("synthetic sample must name a catalog fixture")
    if known(pose):
        p = value(pose)
        requires_squish = p["fit_basis"] in ("preview_shape", "target_neutral")
        require((p["thigh_squish"] is not None) == requires_squish, "fit basis/squish mismatch")
        if p["fit_basis"] == "target_neutral":
            require(p["thigh_squish"] == 0, "target_neutral cannot claim preview squish")
        if synthetic:
            if sample in ("black_20d", "opaque_100d"):
                require(p["fit_basis"] == "preview_shape" and abs(p["thigh_squish"]-.38)<1e-6,
                        "#60 neutral bind is not TargetNeutral; preserve preview_shape .38")
            elif sample in ("MIST55D", "CHARCOAL82D"):
                require(p["fit_basis"] == "target_neutral", "dual exact neutral recipe fit basis")
            else:
                require(p["fit_basis"] == "unavailable", "unsupported sock fit basis cannot claim implementation")
    if known(camera):
        c = value(camera)
        int_frame(c["frame_px"])
        require(c["frame_px"] == frame, "camera frame differs from capture")
        require(unit_vector(c["forward"]) and unit_vector(c["up"]) and
                abs(sum(a*b for a,b in zip(c["forward"],c["up"]))) <= 1e-4,
                "camera forward/up must be orthogonal unit vectors")
        w = c["horizontal_extent"]
        require((c["projection"] == "orthographic" and w["unit"] == "m") or
                (c["projection"] == "perspective" and w["unit"] == "deg" and w["value"] < 180),
                "camera projection/extent unit mismatch")
    if known(scale) and value(scale)["method"] == "orthographic_width":
        require(known(camera) and value(camera)["projection"] == "orthographic",
                "orthographic scale requires known orthographic camera")
        s, c = value(scale), value(camera)
        require(math.isclose(s["reference_length_m"], c["horizontal_extent"]["value"],rel_tol=1e-6)
                and math.isclose(s["reference_length_px"],frame[0],rel_tol=1e-6),
                "orthographic metric scale disagrees with camera")
    if known(lighting):
        require(all(unit_vector(light["direction"]) for light in value(lighting)["lights"]),
                "light direction not unit length")
    photometry=condition["photometry"]
    if known(photometry):
        p=value(photometry)
        if p["tone_mapping"]=="none":
            require(p["tone_mapping_id"]=="none" and p["tone_mapping_sha256"] is None,
                    "no tone map requires explicit none identity")
        else:
            require(p["tone_mapping_id"]!="none" and p["tone_mapping_sha256"] is not None,
                    "declared display transform requires profile/settings fingerprint")


def rgb_pixels(values,count,encoding):
    require(isinstance(values,list) and len(values)==count,"pixel count differs from declared rectangle/frame")
    encoded=encoding!="scene_linear_rec709_float32"
    for p in values:
        require(isinstance(p,list) and len(p)==3,"expected RGB triplets")
        if encoded:
            require(all(type(v) is int and 0<=v<=255 for v in p),"encoded RGB must be integer 0..255")
        else:
            require(all(type(v) in (int,float) and math.isfinite(v) and 0<=v<=1e6 for v in p),
                    "scene-linear RGB must be finite nonnegative within V1 bound")
    return values


def checked_domain(name, domain, obs, data, synthetic):
    if domain is None:
        return None
    require(not (synthetic and domain["kind"]=="measured"),"synthetic image cannot claim measurement")
    encoding=domain["encoding"]
    require((name=="linear")==(encoding=="scene_linear_rec709_float32"),"linear/encoded domain mismatch")
    container=domain["container"]
    ref=domain["file"]
    path=data.resolve(ref)
    if synthetic:
        require(container=="analytic_json" and domain["kind"]=="derived","synthetic fixture needs explicit analytic data")
        raw=data.json(ref)
        exact_keys(raw,("schema","encoding","frame_px","pixels"),"analytic image")
        require(raw["schema"]=="reachin.analytic-image.v1" and raw["encoding"]==encoding and raw["frame_px"]==obs["frame_px"],
                "analytic image metadata mismatch")
        int_frame(raw["frame_px"])
        w,h=raw["frame_px"]
        require(w*h<=65536,"analytic full image exceeds fixture bound")
        return rgb_pixels(raw["pixels"],w*h,encoding)
    require((name=="linear" and container=="openexr") or (name=="encoded" and container in ("png","jpeg")),
            "image container/encoding mismatch")
    # Never decode private images or claim their pixels equal the adapter sidecar.
    # Verify only declared file content hash and known container signature.
    magic={"openexr":b"\x76\x2f\x31\x01","png":b"\x89PNG\r\n\x1a\n","jpeg":b"\xff\xd8\xff"}[container]
    with path.open("rb") as stream:
        require(stream.read(len(magic))==magic,"image container signature mismatch")
    return None


def mask_roi(mask,obs,roi):
    exact_keys(mask,("schema","frame_px","anchor_id","coordinates","registration_id"),"ROI mask")
    require(mask["schema"]=="reachin.image-roi-mask.v1" and mask["frame_px"]==obs["frame_px"]
            and mask["anchor_id"]==roi["anchor_id"],"mask provenance/frame/anchor mismatch")
    int_frame(mask["frame_px"])
    registration=roi["registration"]
    require(mask["registration_id"] == (value(registration)["reference_id"] if known(registration) else None),
            "mask registration ID mismatch")
    w,h=obs["frame_px"]; coords=mask["coordinates"]
    require(isinstance(coords,list) and 9<=len(coords)<=1_000_000,"too few or unbounded mask pixels")
    for point in coords:
        require(isinstance(point,list) and len(point)==2 and all(type(v) is int for v in point)
                and 0<=point[0]<w and 0<=point[1]<h,"invalid mask pixel coordinate")
    ids=[y*w+x for x,y in coords]
    require(ids==sorted(set(ids)),"mask must be unique row-major coordinates")
    n=len(coords); sx=sum(x for x,_ in coords); sy=sum(y for _,y in coords)
    cx,cy=min(coords,key=lambda p:((p[0]*n-sx)**2+(p[1]*n-sy)**2,p[1],p[0]))
    x0,y0=cx-WINDOW//2,cy-WINDOW//2
    require(0<=x0<=w-WINDOW and 0<=y0<=h-WINDOW,"ROI window out of frame; mark unavailable")
    indices=[(y-y0)*WINDOW+x-x0 for x,y in coords if x0<=x<x0+WINDOW and y0<=y<y0+WINDOW]
    require(len(indices)>=9,"insufficient valid mask pixels in ROI; mark unavailable")
    return [cx,cy],[x0,y0,WINDOW,WINDOW],indices


def crop_values(ref,data,domain,name,obs,rect,raw):
    require(domain is not None,"ROI pixels without source image domain")
    require(ref["path"]!=domain["file"]["path"],"ROI sidecar must be separate from original")
    crop=data.json(ref)
    exact_keys(crop,("schema","image_sha256","frame_px","rect_xywh","encoding","pixels"),"ROI pixel sidecar")
    require(crop["schema"]=="reachin.image-roi-pixels.v1" and crop["image_sha256"]==domain["file"]["sha256"]
            and crop["frame_px"]==obs["frame_px"] and crop["rect_xywh"]==rect
            and all(type(v) is int for v in crop["rect_xywh"]) and crop["encoding"]==domain["encoding"],
            "ROI image/rect/frame/encoding mismatch")
    int_frame(crop["frame_px"])
    pixels=rgb_pixels(crop["pixels"],WINDOW*WINDOW,domain["encoding"])
    if raw is not None:
        x,y,_,_=rect; w,_=obs["frame_px"]
        expected=[raw[(y+dy)*w+x+dx] for dy in range(WINDOW) for dx in range(WINDOW)]
        require(expected==pixels,"analytic ROI pixels differ from original image")
    return pixels


def color_summary(pixels,indices,encoding):
    selected=[pixels[i] for i in indices]
    encoded=encoding!="scene_linear_rec709_float32"
    out={"mean_rgb":[math.fsum(p[k] for p in selected)/len(selected) for k in range(3)],
         "mean_luma":math.fsum(luma(p) for p in selected)/len(selected),
         "unit":("RGB8_code_values_Yprime" if encoding=="srgb_rgb8" else
                 "RGB8_Rec709_weighted_codes_unknown_transfer_descriptive_only" if encoded else
                 "scene_linear_Rec709_D65")}
    if encoded:
        out["pixels_with_max_code"]=sum(255 in p for p in selected)
        out["pixels_with_zero_code"]=sum(0 in p for p in selected)
    return out


def verified_exr_crops(obs, data, binding, interpreter):
    domain = obs["domains"]["linear"]
    if domain is None:
        require(binding is None, "unexpected EXR capture receipt")
        return {}
    require(binding is not None, "missing EXR capture receipt")
    exact_keys(binding, ("capture_id", "source_event_id", "role", "sha256", "frame_px", "note"), "EXR capture receipt")
    require(all(binding[k] == obs[k] for k in ("capture_id", "source_event_id", "role", "frame_px"))
            and binding["sha256"] == domain["file"]["sha256"], "EXR capture receipt identity mismatch")
    note = binding["note"]
    require(note is None or isinstance(note, str) and 0 < len(note) <= 1024, "invalid EXR capture note")
    rects = {}
    for roi in obs["rois"]:
        if roi["status"] != "unavailable" and roi["pixels"]["linear"] is not None:
            _, rect, _ = mask_roi(data.json(roi["mask"]), obs, roi)
            rects[roi["anchor_id"]] = rect
    require(rects, "EXR verification requires at least one linear crop")
    path = data.resolve(domain["file"])
    request = {"path": str(path), "sha256": binding["sha256"], "frame_px": obs["frame_px"],
               "rects": list(rects.values()), "note": note}
    try:
        completed = subprocess.run([str(interpreter), str(ROOT / "tools/observation_exr_decode.py")],
                                   input=json.dumps(request), text=True, capture_output=True,
                                   timeout=30, check=False)
    except (OSError, subprocess.TimeoutExpired):
        raise ContractError("local EXR decoder unavailable") from None
    require(completed.returncode == 0 and len(completed.stdout) <= 2_000_000, "local EXR decode rejected")
    values = parse_json(completed.stdout.encode("utf-8"))
    require(isinstance(values, list) and len(values) == len(rects), "invalid EXR decode response")
    return {anchor: rgb_pixels(pixels, WINDOW*WINDOW, domain["encoding"])
            for anchor, pixels in zip(rects, values)}


def check_observation(obs,data,synthetic,catalog,bodies,exr_binding=None,exr_python=None):
    check_condition(obs,synthetic,catalog,bodies)
    missing=[k for k in CAPTURE_FIELDS if not qualified(obs["condition"][k],synthetic)]
    if not qualified(obs["background"],synthetic):
        missing.append("background")
    domains=obs["domains"]
    if domains["linear"] and domains["encoded"]:
        require(domains["linear"]["file"]!=domains["encoded"]["file"],"linear and encoded originals must differ")
    raw={name:checked_domain(name,d,obs,data,synthetic) for name,d in domains.items()}
    decoded=verified_exr_crops(obs,data,exr_binding,exr_python) if exr_python else {}
    result={}
    regions=set()
    for roi in obs["rois"]:
        anchor=roi["anchor_id"]
        require(anchor not in result and (roi["region"],roi["side"]) not in regions,"duplicate ROI anchor or region/side")
        regions.add((roi["region"],roi["side"]))
        for k in ("mask_origin","registration"):
            check_provenance(roi[k],synthetic)
        if roi["status"]=="unavailable":
            require(roi["reason"] is not None and roi["mask"] is None and
                    not any(roi["pixels"].values()),"unavailable ROI may not contain invented pixels")
            result[anchor]={"status":"unavailable","region":roi["region"],"side":roi["side"],
                            "reason":"declared_missing_region","missing_or_unqualified":["registration"],
                            "recapture_advice":[ADVICE["registration"]],
                            "linear_metrics":None,"display_metrics":None}
            continue
        require(roi["reason"] is None and roi["mask"] is not None and known(roi["mask_origin"])
                and any(roi["pixels"].values()),"available ROI requires a real mask and sample payload")
        center,rect,indices=mask_roi(data.json(roi["mask"]),obs,roi)
        problems=list(missing)
        reg=roi["registration"]
        if not qualified(reg,synthetic) or value(reg)["transform"]!="identity_pixel_frame" or value(reg)["residual_px"]>.5:
            problems.append("registration")
        if not qualified(roi["mask_origin"],synthetic):
            problems.append("registration")
        if not domains["linear"] or domains["linear"]["sensor_clipped"] is not False or not roi["pixels"]["linear"]:
            problems.append("linear")
        elif domains["linear"]["confidence"]=="low":
            problems.append("linear")
        display=None; linear=None
        for name,ref in roi["pixels"].items():
            if ref is None:
                continue
            values=crop_values(ref,data,domains[name],name,obs,rect,raw[name])
            if name=="linear" and anchor in decoded:
                require(decoded[anchor]==values,"decoded EXR crop differs from declared sidecar")
            if name=="encoded":
                display=color_summary(values,indices,domains[name]["encoding"])
            elif not problems:
                linear=color_summary(values,indices,domains[name]["encoding"])
        problems=sorted(set(problems))
        status="linear_input_candidate" if linear is not None else "display_only" if display is not None else "unqualified"
        result[anchor]={"status":status,"region":roi["region"],"side":roi["side"],
                        "center_xy":center,"rect_xywh":rect,"visible_count":len(indices),
                        "mask_sha256":roi["mask"]["sha256"],"registration_id":value(reg)["reference_id"] if known(reg) else None,
                        "missing_or_unqualified":problems,"recapture_advice":[ADVICE[k] for k in problems],
                        "pixel_evidence":"analytic_exact_crop" if synthetic else ("verified_local_exr_exact_crop" if anchor in decoded else "declared_adapter_crop_not_decoded"),
                        "linear_metrics":linear,"display_metrics":display}
    return result


def condition_values(obs):
    return {k:value(v) for k,v in obs["condition"].items()}


def pair_report(observations, records):
    pairs=defaultdict(list)
    for obs in observations:
        if obs["pair_id"] is not None:
            require(obs["role"] in ROLES,"only paired backing roles may form a backing group")
            pairs[obs["pair_id"]].append(obs)
        else:
            require(obs["role"] not in ROLES,"backing role needs pair_id")
    output={}
    for pair,rows in pairs.items():
        by_role={o["role"]:o for o in rows}
        require(len(rows)==len(by_role),"duplicate paired backing role")
        require(len({(o["group_id"],o["split"]) for o in rows})==1,"paired backing group crosses splits")
        issues=[]
        if set(by_role)!=set(ROLES):
            issues.append("missing_matched_backing_roles")
        first=rows[0]
        for o in rows:
            for k in ("sample_id","state_id","group_id","split","burst_id","repeat_id","frame_px"):
                if o[k]!=first[k]:
                    issues.append("mismatch_"+k)
            for k,v in condition_values(first).items():
                if condition_values(o)[k]!=v:
                    issues.append("mismatch_"+k)
            bg=o["background"]
            target=0 if o["role"].endswith("black") else 1
            if not known(bg) or value(bg)["kind"]!=("black" if target==0 else "white") or value(bg)["rgb_linear_rec709"]!=[target]*3:
                issues.append("mismatch_backing_color")
        anchors=set(records[first["capture_id"]])
        for o in rows:
            if set(records[o["capture_id"]])!=anchors:
                issues.append("mismatch_roi_anchors")
        per_roi={}
        for anchor in sorted(anchors):
            local=[]
            a=records[first["capture_id"]][anchor]
            for o in rows:
                b=records[o["capture_id"]].get(anchor)
                if b is None or b["status"]!="linear_input_candidate" or a["status"]!="linear_input_candidate":
                    local.append("unqualified_linear_roi")
                    continue
                if any(a[k]!=b[k] for k in ("region","side","center_xy","rect_xywh","mask_sha256","registration_id")):
                    local.append("mismatch_registered_mask")
            if not issues and not local:
                bare_b=records[by_role["bare_black"]["capture_id"]][anchor]["linear_metrics"]["mean_rgb"]
                bare_w=records[by_role["bare_white"]["capture_id"]][anchor]["linear_metrics"]["mean_rgb"]
                if any(w-b<=1e-4 for b,w in zip(bare_b,bare_w)):
                    local.append("insufficient_bare_backing_contrast")
            per_roi[anchor]={"status":"paired_input_candidate" if not issues and not local else "blocked",
                             "reasons":sorted(set(issues+local)),"transmittance":None}
        output[pair]={"status":"paired_input_candidate" if per_roi and all(v["status"]=="paired_input_candidate" for v in per_roi.values()) else "blocked",
                      "group_id":first["group_id"],"split":first["split"],
                      "issues":sorted(set(issues)),"rois":per_roi,"transmittance":None}
    return output


def axis_signature(axis,field):
    v=value(field)
    if axis=="camera":
        # Resolution is an independent sampling parameter, not a new viewpoint.
        v={k:item for k,item in v.items() if k!="frame_px"}
    elif axis=="lighting":
        # The same set of lights in a different array order is not heldout.
        v={**v,"lights":sorted(v["lights"],key=physical_canonical)}
    elif axis=="pose":
        # Explicit physical-pose identity; do not split by recipe fit basis or
        # by aliases of a pose label.
        v={"pose_transform_sha256":v["pose_transform_sha256"]}
    return physical_canonical(v)


def validate(manifest_path, *, exr_receipt=None, exr_receipt_sha=None, exr_python=None,
             expected_synthetic_sha256=None):
    require(manifest_path.is_file() and not manifest_path.is_symlink(),"manifest must be a regular file, not a symlink")
    manifest_path=manifest_path.resolve(strict=True)
    manifest_payload=read_json_bytes(manifest_path)
    info=parse_json(manifest_payload)
    schema=read_json(SCHEMA)
    validator=Draft202012Validator(schema)
    validator.validate(info)
    origin=info["origin"]; synthetic=origin["kind"]=="synthetic"
    require(origin["redistributable"]==synthetic,"authorized local data must remain non-redistributable")
    if expected_synthetic_sha256 is not None:
        # Bind the same payload we parsed, before resolving any referenced file.
        require(synthetic and exr_receipt is None and
                hashlib.sha256(manifest_payload).hexdigest() == expected_synthetic_sha256,
                "expected the pinned analytic control")
    data=Dataset(manifest_path.parent,private=not synthetic)
    bindings={}
    if exr_receipt is not None:
        require(not synthetic and exr_python is not None, "EXR verification is opt-in for local images only")
        require(exr_receipt.is_file() and not exr_receipt.is_symlink()
                and not is_inside(exr_receipt.resolve(), ROOT.resolve()), "EXR receipt must stay outside checkout")
        payload=read_json_bytes(exr_receipt)
        require(hashlib.sha256(payload).hexdigest()==exr_receipt_sha,"EXR receipt SHA mismatch")
        receipt=parse_json(payload)
        exact_keys(receipt,("schema","captures"),"EXR verification receipt")
        require(receipt["schema"]=="reachin.local-exr-receipt.v1" and isinstance(receipt["captures"],list)
                and 1<=len(receipt["captures"])<=len(info["observations"]), "invalid EXR receipt")
        for binding in receipt["captures"]:
            cid=binding["capture_id"]
            require(cid not in bindings,"duplicate EXR capture receipt")
            bindings[cid]=binding
        require(set(bindings)=={o["capture_id"] for o in info["observations"] if o["domains"]["linear"] is not None},
                "EXR receipt capture set mismatch")
    refs,catalog,bodies=load_references()
    require(info["references"]==refs,"sample/dual/coupon reference SHA mismatch")
    axis=info["holdout_axis"]
    signatures={}; groups={}; bursts={}; events=set(); image_groups={}; records={}
    unqualified_axis=[]
    rows=info["observations"]
    for obs in rows:
        cid,event=obs["capture_id"],obs["source_event_id"]
        require(cid not in records and event not in events,"duplicate capture or source event")
        events.add(event)
        group,split=obs["group_id"],obs["split"]
        require(groups.setdefault(group,split)==split,"holdout group crosses splits")
        require(bursts.setdefault(obs["burst_id"],(group,split))==(group,split),"repeat burst crosses groups/splits")
        if axis=="none":
            require(split=="train","no-axis dataset may not claim heldout observations")
        else:
            field=obs["condition"][axis]
            require(known(field),"holdout axis must have known group conditions")
            if not qualified(field,synthetic):
                unqualified_axis.append(cid)
            # Group by actual declared capture condition, not a convenient ID.
            signature=axis_signature(axis,field)
            require(signatures.setdefault(signature,(group,split))==(group,split),"holdout condition alias crosses groups/splits")
            key=canonical([axis,group])
            require(signatures.setdefault(key,signature)==signature,"one holdout group has different axis conditions")
        for d in obs["domains"].values():
            if d is not None:
                sha=d["file"]["sha256"]
                require(image_groups.setdefault(sha,(group,split))==(group,split),
                        "image bytes reused across holdout-axis groups/splits")
        records[cid]=check_observation(obs,data,synthetic,catalog,bodies,bindings.get(cid),exr_python if exr_receipt else None)
    if axis!="none":
        require(set(groups.values())=={"train","holdout"},"missing complete train or holdout group")
    paired=pair_report(rows,records)
    return {"schema":"reachin.image-observations-report.v1","dataset_id":info["dataset_id"],
            "evidence":"synthetic_analytic_only" if synthetic else ("authorized_local_exr_crop_verified" if exr_receipt else "authorized_local_declared_adapter_pixels_not_decoded"),
            **({"local_exr_receipt_sha256":exr_receipt_sha} if exr_receipt else {}),
            "references":refs,"manifest_sha256":hashlib.sha256(manifest_payload).hexdigest(),
            "holdout_axis":axis,"groups":groups,"capture_count":len(rows),
            "holdout_status":("no_holdout" if axis=="none" else
                              "declared_groups_unqualified_conditions" if unqualified_axis else
                              "qualified_declared_input_groups"),
            "unqualified_holdout_axis_capture_ids":unqualified_axis,
            "train_capture_ids":[o["capture_id"] for o in rows if o["split"]=="train"],
            "holdout_capture_ids":[o["capture_id"] for o in rows if o["split"]=="holdout"],
            "observations":{o["capture_id"]:{"sample_id":o["sample_id"],"group_id":o["group_id"],"split":o["split"],
                               "expected_product_status":catalog.get(o["sample_id"],{}).get("expected_status"),
                               "condition_provenance":{k:{"kind":v["kind"],"confidence":v["confidence"]}
                                                       for k,v in {**o["condition"],"background":o["background"]}.items()},
                               "pose_stage":(value(o["condition"]["pose"]) or {}).get("stage"),
                               "fit_basis":(value(o["condition"]["pose"]) or {}).get("fit_basis"),
                               "thigh_squish":(value(o["condition"]["pose"]) or {}).get("thigh_squish"),
                               "domain_provenance":{k: None if v is None else
                                                    {"kind":v["kind"],"confidence":v["confidence"],
                                                     "encoding":v["encoding"],"container":v["container"],
                                                     "sensor_clipped":v["sensor_clipped"],"raw_sha256":v["file"]["sha256"],
                                                     "analytic_raw_array_validated":synthetic,
                                                     "native_image_decoder_verified":bool(exr_receipt and k=="linear")}
                                                    for k,v in o["domains"].items()},
                               "rois":records[o["capture_id"]]} for o in rows},
            "matched_backing_inputs":paired,"single_image_or_no_holdout":axis=="none",
            "registration_evidence":"declared_mask_identity_and_projected_window_checks_not_actual_image_registration",
            "renderer":"not_run","physical_calibration":"not_performed","inverse_design":"not_performed","transmittance":None}


def write_new(path,payload):
    # Exclusive creation; never replace a report, source file or dangling link.
    require(not path.exists() and not path.is_symlink() and path.parent.is_dir(),"output exists or parent unavailable")
    encoded=json.dumps(payload,indent=2,allow_nan=False,sort_keys=True)+"\n"
    with path.open("x",encoding="utf-8") as stream:
        stream.write(encoded)


def field(value_, source="fixture:analytic-v1", kind="nominal", confidence="high"):
    return {"kind":kind,"value":value_,"source_id":source,"confidence":confidence,"missing_reason":None}


def unknown(reason):
    return {"kind":"unknown","value":None,"source_id":None,"confidence":"unknown","missing_reason":reason}


def make_synthetic(root, *, paired_gains=(.23, .23)):
    """Create small reproducible numerical images, not scene renders or material truth."""
    require(len(paired_gains)==2 and all(type(g) in (float,int) and 0 <= g <= .6 for g in paired_gains),
            "expected two bounded synthetic backing gains")
    require(not root.exists() and not root.is_symlink(),"synthetic destination exists")
    root.mkdir(parents=False,exist_ok=False)
    refs,catalog,bodies=load_references()
    output={"schema":"reachin.image-observations.v1","dataset_id":"contract-analytic-v1",
            "origin":{"kind":"synthetic","permission_ref":"public-synthetic-controls","redistributable":True},
            "references":refs,"holdout_axis":"lighting","observations":[]}
    frame=[17,17]; w,h=frame

    def artifact(name,obj):
        path=root/name
        write_new(path,obj)
        return {"path":name,"sha256":hash_file(path,MAX_JSON)}

    def registration(anchor):
        return field({"reference_id":"analytic-frame:"+anchor,"method":"analytic_projection",
                      "transform":"identity_pixel_frame","residual_px":0},kind="derived")

    # Two independent non-symmetric region masks, deliberately with holes.
    masks={}
    for anchor,coords in (
        ("calf",[[x,y] for y in range(5,12) for x in range(5,12) if (x+y)%4!=0]),
        ("cuff",[[x,y] for y in range(6,12) for x in range(7,14) if (2*x+y)%5!=0]),
    ):
        masks[anchor]=artifact(f"mask-{anchor}.json",{"schema":"reachin.image-roi-mask.v1","frame_px":frame,
                             "anchor_id":anchor,"coordinates":coords,"registration_id":"analytic-frame:"+anchor})

    bind_digest=hashlib.sha256(b"analytic_bind_identity").hexdigest()
    for sample_index,sample in enumerate((*catalog,"MIST55D","CHARCOAL82D")):
        body_id=("cc0_female_generic" if sample=="MIST55D" else
                 "cc0_female_athletic" if sample in ("opaque_100d","terry_sport") else "cc0_female_standard")
        fit,squish=(("preview_shape",.38) if sample in ("black_20d","opaque_100d") else
                    ("target_neutral",0) if sample in ("MIST55D","CHARCOAL82D") else ("unavailable",None))
        for light_index,(group,split,direction) in enumerate((
            ("front","train",[0,-1,0]),("raking","holdout",[1,0,0]))):
            condition={
                "body":field({"body_id":body_id,"asset_sha256":bodies[body_id],"frame":"core_RH_Y_up","unit":"m"},
                             source="catalog:body"),
                "pose":field({"pose_id":"bind","stage":"bind","fit_basis":fit,"thigh_squish":squish,
                              "pose_transform_sha256":bind_digest},source="catalog:pose"),
                "camera":field({"projection":"orthographic","frame":"Blender_RH_Z_up_m",
                                "position_m":[0,-3,.55],"forward":[0,1,0],"up":[0,0,1],
                                "frame_px":frame,"horizontal_extent":{"value":1.2,"unit":"m"}}),
                "scale":field({"reference_length_m":1.2,"reference_length_px":w,"method":"orthographic_width","unit":"m"}),
                "lighting":field({"frame":"Blender_RH_Z_up_m","lights":[{"direction":direction,"strength":150,
                                  "strength_unit":"renderer_W","angular_extent_deg":20,"color_linear_rec709":[1,1,1]}],
                                  "world_rgb_linear_rec709":[0,0,0]}),
                "photometry":field({"exposure_EV":0,"white_balance_gains":[1,1,1],"tone_mapping":"none",
                                   "tone_mapping_id":"none","tone_mapping_sha256":None}),
                "skin":field({"subject_id":"analytic-backing","rgb_linear_rec709":[.7,.52,.41]}),
                "occlusion":field({"policy":"visible_anatomy_only","occluder_ids":[]}),
            }
            for repeat in ("r0","r1"):
                # Full matched black/white pair only for one known sample. No
                # artificial measurement lanes for unsupported product models.
                roles=ROLES if sample=="CHARCOAL82D" else ("garment",)
                for role in roles:
                    cid=f"{sample}:{group}:{repeat}:{role}"
                    stem=cid.replace(":","-")
                    bg=0 if role.endswith("black") else 1 if role.endswith("white") else .18
                    obs={"capture_id":cid,"source_event_id":cid,"sample_id":sample,"state_id":"fitted",
                         "group_id":group,"split":split,"burst_id":f"{sample}:{group}","repeat_id":repeat,
                         "pair_id":f"{sample}:{group}:{repeat}" if role in ROLES else None,
                         "role":role,"frame_px":frame,"condition":condition,
                         "background":field({"kind":"black" if bg==0 else "white" if bg==1 else "neutral",
                                              "rgb_linear_rec709":[bg]*3}),
                         "domains":{},"rois":[]}
                    # Pure analytic RGB gradient. The different source fixture,
                    # backing role, light and repeat give distinct raw hashes.
                    # Values are not derived from historical images or a renderer.
                    bias=.08+.017*sample_index+.035*light_index+.004*(repeat=="r1")
                    gain=.6 if role.startswith("bare") else .23
                    if role == "sample_white":
                        gain = paired_gains[light_index]
                    linear=[[round(bias+.002*x+.001*y+gain*bg+.01*k,7) for k in range(3)]
                            for y in range(h) for x in range(w)]
                    def srgb(v):
                        n=min(1,max(0,v)); return math.floor(255*(12.92*n if n<=.0031308 else 1.055*n**(1/2.4)-.055)+.5)
                    encoded=[[srgb(v) for v in p] for p in linear]
                    for channel,enc,pixels in (("linear","scene_linear_rec709_float32",linear),("encoded","srgb_rgb8",encoded)):
                        original=artifact(f"{stem}-{channel}-raw.json",{"schema":"reachin.analytic-image.v1","encoding":enc,
                                                                       "frame_px":frame,"pixels":pixels})
                        obs["domains"][channel]={"file":original,"container":"analytic_json","encoding":enc,
                                                  "source_id":cid,"kind":"derived","confidence":"high","sensor_clipped":False}
                    for anchor,mask in masks.items():
                        roi={"anchor_id":anchor,"region":anchor,"side":"positive_x","status":"available","reason":None,
                             "mask":mask,"mask_origin":field("analytic_projection",kind="derived"),
                             "registration":registration(anchor),"pixels":{}}
                        _,rect,_=mask_roi(Dataset(root).json(mask),obs,roi)
                        x,y,_,_=rect
                        for domain,pixels in (("linear",linear),("encoded",encoded)):
                            crop=[pixels[(y+dy)*w+x+dx] for dy in range(WINDOW) for dx in range(WINDOW)]
                            roi["pixels"][domain]=artifact(f"{stem}-{anchor}-{domain}-roi.json",
                                                           {"schema":"reachin.image-roi-pixels.v1",
                                                            "image_sha256":obs["domains"][domain]["file"]["sha256"],
                                                            "frame_px":frame,"rect_xywh":rect,
                                                            "encoding":obs["domains"][domain]["encoding"],"pixels":crop})
                        obs["rois"].append(roi)
                    output["observations"].append(obs)
    write_new(root/"manifest.json",output)
    return root/"manifest.json"


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    group=parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--manifest",type=Path)
    group.add_argument("--make-synthetic",type=Path)
    parser.add_argument("--out",type=Path,help="new JSON report path (never overwrite)")
    parser.add_argument("--verify-local-exr", type=Path, help="explicit opt-in capture receipt outside checkout")
    parser.add_argument("--exr-receipt-sha256", help="expected SHA-256 of the local capture receipt")
    parser.add_argument("--exr-python", type=Path, help="Python with NumPy/OpenEXR; defaults to current interpreter")
    args=parser.parse_args()
    try:
        require(bool(args.verify_local_exr)==bool(args.exr_receipt_sha256) and
                (args.exr_python is None or args.verify_local_exr is not None),
                "EXR verification requires receipt and expected SHA")
        if args.make_synthetic:
            require(args.verify_local_exr is None,"EXR verification requires local manifest")
            require(args.out is None,"synthetic generation does not write a report; validate the generated manifest")
            path=make_synthetic(args.make_synthetic)
            print("Generated analytic fixture:",path)
            return
        require(args.out is not None,"--manifest requires --out")
        require(not args.out.exists() and not args.out.is_symlink(),"output exists; refusing overwrite")
        report=validate(args.manifest, exr_receipt=args.verify_local_exr,
                        exr_receipt_sha=args.exr_receipt_sha256, exr_python=args.exr_python or sys.executable) if args.verify_local_exr else validate(args.manifest)
        if report["evidence"].startswith("authorized_local_"):
            require(not is_inside(args.out.resolve(),ROOT.resolve()),"authorized local report must stay outside public checkout")
        write_new(args.out,report)
        # No path, source ID, observed pixels or raw photo details on stdout.
        print("IMAGE_OBSERVATION_V1_PASS",json.dumps({"evidence":report["evidence"],"captures":report["capture_count"],
                 "groups":len(report["groups"]),"paired":len(report["matched_backing_inputs"]),"physical_calibration":"not_performed"}))
    except ContractError as exc:
        # These are controlled static messages, not captured values or paths.
        raise SystemExit(f"Invalid observation contract: {exc}") from None
    except ValidationError:
        # Schema exceptions can include the offending private observation.
        raise SystemExit("Invalid observation contract: schema/required fields/units") from None
    except (OSError,ValueError,TypeError,KeyError,AttributeError,OverflowError) as exc:
        raise SystemExit(f"Invalid observation contract: {type(exc).__name__}") from None


if __name__=="__main__":
    main()
