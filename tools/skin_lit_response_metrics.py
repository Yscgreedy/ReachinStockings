"""Replay a bounded skin/backing and directional-shadow fixture from stamped linear EXRs."""
import argparse
import hashlib
import itertools
import json
import math
from pathlib import Path

import numpy as np

from skin_metrics import edge, MIN_REGION_PIXELS, REGION_NAMES, VIEW_BANDS
from strain_gradient_metrics import independent_seeds

SCHEMA = "reachin-skin-lit-response.v1"
SEEDS = (23101, 23102)
GAPS = (0, 1, 4)
SAMPLES = (0, 2)  # frozen relaxed 20D/100D; existing four-row matrix retained
SKINS = ((0.12, 0.052, 0.031), (0.38, 0.183, 0.108), (0.72, 0.46, 0.33))
MODES = ("direct", "gi")
LEG_SHAPE = (384, 128)
PLANE_SHAPE = (32, 192)
SPP = {"leg": 32, "plane": 128}
BAND_STEP_MM = 24 / PLANE_SHAPE[1]
LAMP_ANGLE_DEG = 32
CONTROLS = ("hole", "opaque")

def require(ok, label):
    if not ok:
        raise ValueError(label)

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def identity(source):
    return hashlib.sha256(json.dumps(source, sort_keys=True, separators=(",", ":"),
                                     allow_nan=False).encode()).hexdigest()

def gap_m(gap):
    require(gap in GAPS, "wrong nominal gap")
    return max(0.05, gap) / 1000

def plan():
    """Every expected frame and its exact role/resolution; shared controls are deliberate."""
    for seed, gap, sample in itertools.product(SEEDS, GAPS, SAMPLES):
        for stage in ("lit_full", "dark_full", "dark_alpha"):
            for backing in ("black", "white"):
                yield f"leg-{seed}-{gap}-{sample}-{stage}-{backing}", "leg"
    for seed in SEEDS:
        for control, backing in itertools.product(CONTROLS, ("black", "white")):
            yield f"plane-{seed}-{control}-{backing}", "plane"
        for mode in MODES:
            for skin in range(len(SKINS)):
                yield f"plane-{seed}-{mode}-s{skin}-bare", "plane"
            for gap, sample in itertools.product(GAPS, SAMPLES):
                k = f"plane-{seed}-{mode}-g{gap}-r{sample}"
                yield k + "-yarn", "plane"
                for skin in range(len(SKINS)):
                    for role in ("combined", "shadow"):
                        yield k + f"-s{skin}-{role}", "plane"
                # Mid-tone explicit bypass and A/B/A restoration controls.
                for role in ("no_shadow", "restored"):
                    yield k + "-s1-" + role, "plane"

def frame_note(source_pin, key):
    require(len(source_pin) == 64 and all(c in "0123456789abcdef" for c in source_pin),
            "invalid source pin")
    require(key in dict(plan()), "unknown frame role")
    return "|".join((SCHEMA, source_pin, key))

def checked_file(folder, name, expected):
    require(Path(name).name == name, "invalid artifact basename")
    path = folder / name
    require(path.is_file() and not path.is_symlink(), f"missing or nonlocal artifact: {name}")
    require(digest(path) == expected, f"artifact digest mismatch: {name}")
    return path

def validate_frame(rgb, header, key, source_pin, shape):
    kind = dict(plan()).get(key)
    require(kind in SPP, "unknown frame")
    require(rgb.shape == (*shape, 3) and rgb.dtype == np.float32 and np.isfinite(rgb).all(),
            f"invalid raw float RGB dimensions or values: {key}")
    require(header.get("Note") == frame_note(source_pin, key)
            and header.get("colorInteropID") == "lin_rec709_scene"
            and header.get("Software") == "Blender 5.3.0"
            and str(header.get("cycles.ViewLayer.samples")) == str(SPP[kind]),
            f"incorrect EXR source / role / renderer / samples: {key}")

def load_frame(path, key, source_pin, shape):
    import OpenEXR
    f = OpenEXR.File(str(path), separate_channels=True)
    channels = f.channels()
    require(set(channels) == {"R", "G", "B"}, "EXR must contain exactly RGB")
    rgb = np.stack([channels[k].pixels for k in "RGB"], axis=-1)
    validate_frame(rgb, f.header(), key, source_pin, shape)
    return rgb.astype(np.float64)

def load_registered(path):
    with np.load(path, allow_pickle=False) as f:
        require(set(f.files) == {"gap", "region", "band", "y", "x", "mu", "depth_mm"}, "wrong registration arrays")
        rows = {key: f[key] for key in f.files}
    shape = rows["x"].shape
    require(len(shape) == 1 and all(v.shape == shape for v in rows.values()), "inconsistent registration columns")
    require(all(np.issubdtype(rows[k].dtype, np.integer) for k in ("gap", "region", "band", "y", "x"))
            and np.isfinite(rows["mu"]).all() and np.isfinite(rows["depth_mm"]).all()
            and np.all((rows["mu"] > 0) & (rows["mu"] <= 1))
            and np.all(rows["depth_mm"] > 0)
            and np.all((rows["y"] >= 0) & (rows["y"] < LEG_SHAPE[0]))
            and np.all((rows["x"] >= 0) & (rows["x"] < LEG_SHAPE[1]))
            and set(rows["gap"]) == set(GAPS), "invalid registration values")
    groups = {}
    for gap in GAPS:
        g = rows["gap"] == gap
        require(len(set(zip(rows["y"][g], rows["x"][g]))) == np.count_nonzero(g),
                "duplicate registered ray address")
        for r, b in itertools.product(range(len(REGION_NAMES)), range(len(VIEW_BANDS))):
            keep = g & (rows["region"] == r) & (rows["band"] == b)
            mu = rows["mu"][keep]
            require(len(mu) >= MIN_REGION_PIXELS, "missing registered region/view cohort")
            require(np.all(mu >= .8) if b == 0 else np.all((mu >= .55) & (mu < .8)) if b == 1
                    else np.all(mu < .55), "wrong registered view band")
            groups[gap, r, b] = (rows["y"][keep], rows["x"][keep], mu)
        require(sum(len(mu) for (gap_, _, _), (_, _, mu) in groups.items() if gap_ == gap)
                == int(g.sum()), "unclassified registered ray")
    return groups

def mean(rgb):
    return rgb.mean(axis=(0, 1) if rgb.ndim == 3 else 0).tolist()

def gain(white, black):
    require(white.shape == black.shape and np.isfinite(white).all() and np.isfinite(black).all(),
            "invalid black/white pair")
    return white - black

def leg_row(full_lit, full_dark, pure_alpha, reference):
    # The total camera response is deliberately NOT forced to equal pure transmission.
    return {"full_lit_rgb": mean(full_lit), "full_dark_rgb": mean(full_dark),
            "isolated_alpha_rgb": mean(pure_alpha), "reference": float(reference),
            "lit_minus_dark_rgb": mean(full_lit - full_dark),
            "full_minus_alpha_rgb": mean(full_dark - pure_alpha),
            "alpha_error_rgb": (np.asarray(mean(pure_alpha)) - reference).tolist()}

def shadow_edge(shadow, bare):
    require(shadow.shape == bare.shape == (*PLANE_SHAPE, 3)
            and np.isfinite(shadow).all() and np.isfinite(bare).all()
            and np.min(bare) > 1e-6, "invalid or dim directional-edge backing")
    profile = (shadow / bare).mean(axis=(0, 2)).tolist()
    value = edge(profile, BAND_STEP_MM)
    require(value is not None and value["blur_10_90_mm"] > 0, "missing shadow edge")
    return value

def checked_edge(shadow, bare, gap):
    value = shadow_edge(shadow, bare)
    expected = -1000 * gap_m(gap) * math.tan(math.radians(LAMP_ANGLE_DEG))
    require(abs(value["center_mm"] - expected) <= .25, "projected shadow center disagrees with geometry")
    return value

def compare_appearance(bare, yarn, combined, shadow):
    require(bare.shape == yarn.shape == combined.shape == shadow.shape
            and all(np.isfinite(a).all() for a in (bare, yarn, combined, shadow)), "invalid appearance frames")
    # Covered area, excluding penumbra/edge; no RGB multiplication presumed.
    covered = np.s_[:, 144:176, :]
    return {"skin_rgb": mean(bare[covered]), "yarn_black_rgb": mean(yarn[covered]),
            "combined_rgb": mean(combined[covered]), "shadow_camera_off_rgb": mean(shadow[covered]),
            "combined_minus_bare_rgb": mean((combined-bare)[covered]),
            "shadow_camera_off_minus_bare_rgb": mean((shadow-bare)[covered])}

def summarize(read, groups, inputs):
    leg, plane, controls = {}, {}, {}
    for g, r in itertools.product(GAPS, SAMPLES):
        observations = []
        for s in SEEDS:
            tag = f"leg-{s}-{g}-{r}"
            fields = {stage: gain(read(f"{tag}-{stage}-white"), read(f"{tag}-{stage}-black"))
                      for stage in ("lit_full", "dark_full", "dark_alpha")}
            cohort = {}
            for ri, bi in itertools.product(range(len(REGION_NAMES)), range(len(VIEW_BANDS))):
                y,x,mu = groups[g,ri,bi]
                ref = np.asarray(inputs[r]["reference"])[np.rint(mu*1000).astype(int)].mean()
                key = f"{REGION_NAMES[ri]}/{VIEW_BANDS[bi]}"
                row = leg_row(*(a[y,x] for a in fields.values()), ref)
                row["pixels"] = len(mu)
                # A guarded, loose geometry/subpixel diagnostic, not calibration.
                require(max(abs(a) for a in row["alpha_error_rgb"]) <= .1,
                        f"large isolated Alpha reference discrepancy: {tag}/{key}")
                if bi == 0 and r == 2:
                    require(min(row["isolated_alpha_rgb"]) > .005,
                            f"near opaque 100D collapsed to zero: {tag}/{key}")
                cohort[key] = row
            observations.append({"seed":s, "cohorts":cohort})
        # Acknowledged independent stochastic probes: both material curves' actual full gain.
        y = np.concatenate([groups[g,ri,bi][0] for ri,bi in itertools.product(range(5), range(3))])
        x = np.concatenate([groups[g,ri,bi][1] for ri,bi in itertools.product(range(5), range(3))])
        witness = []
        for s in SEEDS:
            tag=f"leg-{s}-{g}-{r}-dark_full"
            witness.append(gain(read(tag+"-white"),read(tag+"-black"))[y,x])
        proof = independent_seeds(*witness)
        leg[f"g{g}-r{r}"] = {"observations": observations, "independent_full": proof}
    for seed in SEEDS:
        for name in CONTROLS:
            k=f"plane-{seed}-{name}"
            value=gain(read(k+"-white"),read(k+"-black"))[:,144:176]
            error=float(np.max(np.abs(value-(name=="hole"))))
            require(error <= 1e-5, f"pure aperture/opaque regression: {k}")
            controls[k] = error
        for g,r,skin in itertools.product(GAPS,SAMPLES,range(len(SKINS))):
            out={}
            for mode in MODES:
                tag=f"plane-{seed}-{mode}-g{g}-r{r}"
                bare=read(f"plane-{seed}-{mode}-s{skin}-bare")
                yarn=read(tag+"-yarn")
                combined=read(tag+f"-s{skin}-combined")
                shadow=read(tag+f"-s{skin}-shadow")
                row=compare_appearance(bare,yarn,combined,shadow)
                if mode=="direct":
                    row["geometry_edge"] = checked_edge(shadow,bare,g)
                if skin==1:
                    no_shadow=read(tag+"-s1-no_shadow")
                    restored=read(tag+"-s1-restored")
                    require(np.array_equal(restored,combined), f"shadow restoration mismatch: {tag}")
                    row["combined_minus_no_shadow_rgb"] = mean((combined-no_shadow)[:,144:176])
                    row["restored_max"] = 0
                out[mode]=row
            out["gi_on_minus_direct_rgb"] = (np.asarray(out["gi"]["combined_rgb"])
                                                - out["direct"]["combined_rgb"]).tolist()
            plane[f"{seed}-g{g}-r{r}-s{skin}"] = out
        for r,skin in itertools.product(SAMPLES,range(len(SKINS))):
            widths=[plane[f"{seed}-g{g}-r{r}-s{skin}"]["direct"]["geometry_edge"]["blur_10_90_mm"] for g in GAPS]
            require(widths[0]<widths[1]<widths[2], "direct shadow width did not increase with gap")
    # Actual direct lane must have distinct samples; GI difference is reported separately.
    mid=[read(f"plane-{s}-direct-g4-r0-s1-combined").reshape(-1,3) for s in SEEDS]
    independent = independent_seeds(*mid)
    return {"leg":leg,"plane":plane,"controls":controls,"plane_seed_witness":independent}

def measure_capture(folder, report):
    source = report["source"]
    source_pin = identity(source)
    require(report["schema"]==SCHEMA and report["source_sha256"]==source_pin, "source identity mismatch")
    require(source["spp"]==SPP and source["blender"]=="5.3.0" and source["gaps"]==list(GAPS)
            and source["samples"]==list(SAMPLES) and source["seeds"]==list(SEEDS)
            and source["skins"]==[list(x) for x in SKINS], "wrong fixed scene manifest")
    inp=checked_file(folder,"inputs.json",source["inputs_sha256"])
    inputs=json.loads(inp.read_bytes())
    require([r["optics_rgb8"] for r in inputs]==[[159,60,0],[116,66,0],[0,0,252],[0,0,216]],
            "unexpected frozen source optics")
    groups=load_registered(checked_file(folder,"registration.npz",source["registration_sha256"]))
    captures=report["outputs"]
    expected={key+".exr" for key,_ in plan()}
    require(set(captures)==expected, "incomplete or unexpected raw frame inventory")
    frames={}
    for key,kind in plan():
        path=checked_file(folder,key+".exr",captures[key+".exr"])
        frames[key] = load_frame(path,key,source_pin,LEG_SHAPE if kind=="leg" else PLANE_SHAPE)
    result=summarize(frames.__getitem__,groups,inputs)
    return len(frames),result

def finalize(folder, capture_pin):
    capture=checked_file(folder,"capture.json",capture_pin)
    report=json.loads(capture.read_bytes())
    require(set(report)=={"schema","source","source_sha256","outputs"},"unexpected capture receipt fields")
    count,result=measure_capture(folder,report)
    report["result"]=result
    output=folder/"skin_lit_response.json"
    with output.open("x",encoding="utf8") as stream:
        json.dump(report,stream,sort_keys=True,indent=2,allow_nan=False)
        stream.write("\n")
    return digest(output),count,result

def replay(folder,pin):
    report=json.loads(checked_file(folder,"skin_lit_response.json",pin).read_bytes())
    count,result=measure_capture(folder,report)
    require(result==report["result"], "receipt summary differs from raw replay")
    return pin,count,result

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("folder",type=Path)
    group=parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--receipt-sha256")
    group.add_argument("--capture-sha256")
    args=parser.parse_args()
    if args.capture_sha256 is not None:
        pin,count,_=finalize(args.folder,args.capture_sha256)
        print("SKIN_LIT_RESPONSE_FINALIZE_PASS",pin,count)
    else:
        pin,count,_=replay(args.folder,args.receipt_sha256)
        print("SKIN_LIT_RESPONSE_REPLAY_PASS",pin,count)

if __name__=="__main__":
    main()
