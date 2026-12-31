"""Read back an exact trusted capture: Blender --background --python this_file -- ..."""

import argparse
import hashlib
import json
from pathlib import Path
import sys

import bpy
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from render_optical_coupon_blender import exr_channels
from blender_full_leg_alpha_closure import CLOSURE_MATERIAL_NAMES, check_isolated_closure
from strain_gradient_metrics import (
    ABSOLUTE_VISIBILITY_LIMIT, BANDS, INTERVENTION_LIMIT, REGIONS_M, SKIN_MIN_LUMA,
    CLOSURE_PROTOCOL, closure_capture_identity, closure_exr_note, closure_frame_note, closure_measurements, isolated_gradient_proof,
    direct_visibility, face_metrics, independent_seeds, relative_metrics, roi_masks,
    sample_repeat_u_clamp_v, summary,
)


def require(condition, label):
    if not bool(condition):
        raise ValueError(label)


def checked_file(folder, name, expected):
    require(Path(name).name == name, f"invalid artifact basename: {name}")
    path = folder / name
    require(path.is_file() and not path.is_symlink(), f"missing or nonlocal artifact: {name}")
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    require(digest == expected, f"artifact digest mismatch: {name}")
    return path


def exr(path, resolution):
    require(exr_channels(path) == dict(R=2, G=2, B=2), "must read float RGB EXR")
    im = bpy.data.images.load(str(path), check_existing=False)
    try:
        w, h = im.size
        require([w, h] == resolution and im.colorspace_settings.name == "Linear Rec.709",
                f"incorrect linear RGB EXR dimensions: {path.name}")
        data = np.empty(w * h * 4, np.float32)
        im.pixels.foreach_get(data)
        rgb = data.reshape(h, w, 4)[::-1, :, :3].copy()
        require(np.isfinite(rgb).all(), f"nonfinite EXR: {path.name}")
        return rgb
    finally:
        bpy.data.images.remove(im)


def check_packed_chart(blend, chart, receipt):
    bpy.ops.wm.open_mainfile(filepath=str(blend), load_ui=False, use_scripts=False)
    obj, = [o for o in bpy.context.scene.objects if o.get("reachin_native_pose_optics_source")]
    require(json.loads(obj["reachin_native_pose_optics"]) == receipt, "packed receipt disagrees")
    mesh = obj.data
    ev = obj.evaluated_get(bpy.context.evaluated_depsgraph_get()).data

    def positions(m):
        return np.array([(v.co.x, v.co.z, -v.co.y) for v in m.vertices], np.float32)

    for m, state in ((mesh, "neutral"), (ev, "posed")):
        require(np.array_equal(positions(m), chart[state + "_positions_m"]),
                f"packed native source positions differ: {state}")
        tris = np.array([tuple(f.vertices) for f in m.polygons], np.int32)
        require(np.array_equal(tris, chart["source_faces"]), f"packed native chart topology differs: {state}")
        uv = m.uv_layers["UVMap"].uv
        for p in m.polygons:
            corners = [tuple(uv[i].vector) for i in p.loop_indices]
            require(np.array_equal(corners, chart["uv"][tris[p.index]]),
                    f"packed native chart corner UV differs: {state}")


    meta = json.loads(obj["reachin_native_pose_optics_source"])
    previous = bpy.data.materials.get(meta["previous_material"])
    require(previous is not None and previous != obj.data.materials[0], "packed legacy material missing")
    require(bpy.data.colorspace.working_space_interop_id == "lin_rec709_scene",
            "packed scene is not using scene-linear Rec.709")
    return {"legacy": previous, "refreshed": obj.data.materials[0]}


def material_inputs(material, uv, mu):
    shader, = [n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    link, = shader.inputs["Alpha"].links
    angle = link.from_node
    require(link.from_socket.name == "Opacity" and angle.type == "GROUP", "packed optics graph does not control Alpha")
    image, = [n.image for n in angle.node_tree.nodes if n.type == "TEX_IMAGE"]
    fallback, = [link.from_node.image for link in angle.inputs["Baked Alpha"].links]

    def packed_pixels(texture):
        require(texture.packed_file is not None, "unpacked reference texture")
        w, h = texture.size
        out = np.empty(w * h * 4, np.float32)
        texture.pixels.foreach_get(out)
        return out.reshape(h, w, 4)

    rgb = sample_repeat_u_clamp_v(packed_pixels(image), uv)[:, :3]
    alpha = sample_repeat_u_clamp_v(packed_pixels(fallback), uv)[:, 3]
    visible, invalid = direct_visibility(rgb, alpha, mu, angle.inputs["Fresnel Beta"].default_value,
                                        angle.inputs["Min Cosine"].default_value)
    return rgb, alpha, visible, invalid


def check_summary(values, declared, label):
    computed = summary(values)
    require(declared.keys() == computed.keys()
            and all(np.allclose(x, declared[k], atol=3e-7, rtol=0) for k, x in computed.items()),
            f"reported {label} does not match raw evidence")


def check_optics_row(row, keep, captures, optics, closure_isolation=False):
    key = row["region"] + "/" + row["view"]
    for state, (rgb, alpha, model, invalid) in optics.items():
        claimed = row["optics"][state]
        a, b = (frame[state][keep] for frame in captures)
        for values, item in ((rgb[keep, 0], "sampled_coverage_r"), (rgb[keep, 2], "sampled_residual_b"),
                             (alpha[keep], "sampled_baked_alpha"),
                             (model[keep], "analytic_first_hit_visibility"), (a, "measured_camera_visibility_rgb")):
            check_summary(values, claimed[item], key + "/" + state + "/" + item)
        bias = (a - model[keep, None]).mean(axis=0)
        require(np.allclose(bias, claimed["mean_signed_error_rgb"], atol=3e-7, rtol=0)
                and np.allclose((b - a).mean(axis=0), claimed["repeat_mean_delta_rgb"], atol=3e-7, rtol=0)
                and int(invalid[keep].sum()) == claimed["optics_invalid_fallback_pixels"],
                f"reported {key}/{state} absolute bias or fallback differs")
        status = "within_engineering_tolerance" if max(abs(bias)) <= ABSOLUTE_VISIBILITY_LIMIT else "unresolved"
        require(status == claimed["absolute_visibility_status"], "absolute visibility status inconsistent")
    e = float((optics["refreshed"][2][keep] - optics["legacy"][2][keep]).mean())
    d = []
    for i, label in enumerate(("measured_material_delta_rgb", "repeated_material_delta_rgb")):
        y = captures[i]["refreshed"][keep] - captures[i]["legacy"][keep]
        check_summary(y, row[label], key + "/" + label)
        d.append(y.mean(axis=0, dtype=np.float64))
    max_error = max(abs(float(x) - e) for y in d for x in y)
    require(abs(e - row["analytic_material_delta"]) < 3e-7 and
            abs(max_error - row["material_delta_mean_abs_error_rgb_max"]) < 3e-7,
            "paired intervention error differs from the raw control")
    if not closure_isolation:
        require(max_error < INTERVENTION_LIMIT, "legacy paired intervention exceeds tolerance")
    o = [float(y.mean()) for y in d]
    resolved = min(map(abs, o)) >= 0.003 and o[0] * o[1] > 0 and e * o[0] > 0 and abs(o[0] - o[1]) < 0.002
    status = "resolved_engineering_effect" if resolved else "unresolved_small_difference"
    require(status == row["material_delta_status"], "paired intervention resolution status inconsistent")


def check_beauty_row(claimed, frames, keep):
    require(len(claimed) == len(frames) == 2, "missing light controls")
    for row, rgb in zip(claimed, frames, strict=True):
        bare = rgb["skin_only"][keep]
        check_summary(bare, row["bare_rgb"], "skin-only")
        for state in ("legacy", "refreshed"):
            check_summary(rgb[state][keep] - bare, row["combined_minus_bare_rgb"][state], "combined-minus-bare")
            check_summary(rgb[state + "_shadow"][keep] - bare, row["shadow_only_minus_bare_rgb"][state], "shadow-only")
            check_summary(rgb[state + "_yarn"][keep], row["yarn_only_rgb"][state], "yarn-only")
        check_summary(rgb["refreshed"][keep] - rgb["legacy"][keep],
                      row["refreshed_minus_legacy_rgb"], "beauty material delta")


def compare_claim(actual, claimed, label):
    if isinstance(actual, dict):
        require(isinstance(claimed, dict) and actual.keys() == claimed.keys(), f"{label}: measurement contract differs")
        for key in actual:
            compare_claim(actual[key], claimed[key], label + "/" + key)
    elif isinstance(actual, list):
        require(isinstance(claimed, list) and len(actual) == len(claimed), f"{label}: measurement shape differs")
        for i, (a, b) in enumerate(zip(actual, claimed, strict=True)):
            compare_claim(a, b, label + "/" + str(i))
    elif isinstance(actual, float):
        require(type(claimed) in (float, int) and np.isfinite(claimed) and abs(actual - claimed) <= 3e-7,
                f"{label}: measured value differs from raw evidence")
    else:
        require(type(actual) is type(claimed) and actual == claimed, f"{label}: measurement status differs")


def check_view(name, settings, folder, report, chart, materials, face_rows=None):
    closure_isolation = report["schema"] == "reachin-blender-full-leg-strain.v2"
    seed0, seed1 = report["sample_settings"]["seeds"]
    require(seed0 != seed1, "duplicate seed labels")
    shape = settings["camera"]["resolution"]
    with np.load(folder / f"ray_address_{name}.npz", allow_pickle=False) as masks:
        mask = masks["measurement_mask"]
        accepted = masks["usable_signal_mask"]
        require(mask.shape == tuple(reversed(shape)) and mask.dtype == accepted.dtype == np.bool_
                and not np.any(accepted & ~mask), "invalid measurement masks")
        fi = masks["source_face"][mask]
        bary = masks["barycentric"][mask]
        require(np.min(fi) >= 0 and np.max(fi) < len(chart["source_faces"])
                and np.allclose(bary.sum(axis=1), 1, atol=1e-6, rtol=0)
                and np.all(masks["paired_skin"][mask]) and np.all(masks["side"][mask] == 1),
                "selected source-ray correspondence is invalid")
        corner_uv = chart["uv"][chart["source_faces"][fi]]
        require(np.allclose(np.einsum("ij,ijk->ik", bary, corner_uv), masks["uv"][mask], atol=2e-7, rtol=0),
                "registered ray UV does not reconstruct from the source chart")
        mu = masks["abs_ndotv"][mask]
        gap = masks["camera_ray_gap_m"][mask]
        regions = masks["region"][mask]
        optics = {state: material_inputs(mat, masks["uv"][mask], mu) for state, mat in materials.items()}
    identity = None
    if closure_isolation:
        identity = closure_capture_identity(report["outputs"]["source_chart.npz"], report["recipe_sha256"],
                                            report["binding_sha256"], report["native_pose_optics_receipt"],
                                            settings["camera"], mask)
        require(identity == settings["closure_isolation"]["source_identity"], "closure source identity changed")

    def read_role(stage, seed, state, backing):
        filename = f"{name}_{stage}_{seed}_{state}_{backing}.exr"
        if closure_isolation:
            require(filename in report["outputs"], "missing role artifact hash")
            note = closure_frame_note(identity, name, seed, stage, state, backing)
            require(closure_exr_note(folder / filename) == note, f"raw EXR role mismatch: {filename}")
        return exr(folder / filename, shape)

    with np.load(folder / f"measurement_samples_{name}.npz", allow_pickle=False) as samples:
        captures = []
        isolated = []
        full_backing = np.ones(len(fi), dtype=bool)
        for i, seed in enumerate((seed0, seed1)):
            data = {}
            pore = {}
            for state in ("bare", "legacy", "refreshed"):
                black, white = (read_role("direct", seed, state, v) for v in ("black", "white"))
                require(np.abs(black[mask]).max() <= 1e-6, f"raw direct black leak: {name}/{seed}/{state}")
                data[state] = white[mask] - black[mask]
                if state != "bare":
                    require(np.array_equal(data[state], samples[f"{state}_direct_seed{i}"]),
                            f"raw EXR readback differs from registered pixels: {name}/{seed}/{state}")
                if closure_isolation:
                    p_black, p_white = (read_role("isolated_alpha", seed, state, v) for v in ("black", "white"))
                    require(np.abs(p_black[mask]).max() <= 1e-6, f"isolated Alpha black leak: {name}/{seed}/{state}")
                    pore[state] = p_white[mask] - p_black[mask]
                    if state == "bare":
                        require(np.array_equal(black, p_black) and np.array_equal(white, p_white),
                                "isolated bare backing differs from full control")
                    else:
                        require(np.array_equal(pore[state], samples[f"{state}_isolated_alpha_seed{i}"]),
                                "isolated raw evidence differs from registered samples")
                    if seed == seed0 and state in ("bare", "refreshed"):
                        r_black, r_white = (read_role("restored", seed, state, v) for v in ("black", "white"))
                        require(np.array_equal(black, r_black) and np.array_equal(white, r_white)
                                and settings["closure_isolation"]["full_camera_restore_max_rgb"] == 0,
                                "full camera A/B/A restore differs from raw EXR")
            full_backing &= np.max(abs(data["bare"] - 1), axis=1) <= 1e-6
            captures.append(data)
            if closure_isolation:
                isolated.append(pore)
        y = np.array([0.2126, 0.7152, 0.0722])
        labels = ("skin_only", "legacy", "refreshed", "legacy_shadow", "refreshed_shadow",
                  "legacy_yarn", "refreshed_yarn")
        frames = [{k: exr(folder / f"{name}_light_{i}_{k}.exr", shape) for k in labels} for i in (0, 1)]
        cold = exr(folder / f"{name}_light_0_legacy_restored.exr", shape)
        require(np.array_equal(cold, frames[0]["legacy"])
                and report["legacy_beauty_restore_max_rgb"] == 0, "beauty A/B/A mismatch")
        if name == "whole_leg":
            reopen = exr(folder / "whole_leg_light_0_refreshed_packed_reopen.exr", shape)
            require(np.array_equal(reopen, frames[0]["refreshed"])
                    and report["addon_disabled_packed_reopen_max_rgb"] == 0, "packed reopen frame differs")
        frames = [{k: rgb[mask] for k, rgb in f.items()} for f in frames]
        signal = np.logical_and.reduce([f["skin_only"] @ y > SKIN_MIN_LUMA for f in frames])
        valid = signal & full_backing
        require(np.array_equal(valid, accepted[mask])
                and int((~signal).sum()) == settings["dim_excluded"]
                and int((~full_backing).sum()) == settings["partial_backing_excluded"],
                "registered accepted mask or excluded counts disagree with raw controls")
        for state in ("legacy", "refreshed"):
            seed_proof = independent_seeds(samples[state + "_direct_seed0"][valid],
                                           samples[state + "_direct_seed1"][valid])
            require(seed_proof == settings["independent_seed_readback"][state], "seed proof differs from raw data")
            if closure_isolation:
                proof = independent_seeds(isolated[0][state][valid], isolated[1][state][valid])
                require(proof == settings["closure_isolation"]["independent_seed_readback"][state],
                        "isolated seed proof differs from raw data")
        if closure_isolation:
            for data in captures:
                require(np.max(abs(data["legacy"][valid] - data["refreshed"][valid])) >= 0.02,
                        "full camera controls are insensitive to the material intervention")
            for frame in frames:
                require(np.max(abs(frame["legacy"][valid] - frame["refreshed"][valid])) > 0.002,
                        "full beauty controls are insensitive to the material intervention")
        by_key = {(r["region"], r["view"]): r for r in settings["regions"]}
        require(len(by_key) == len(settings["regions"]) == len(settings["required_regions"]) * len(BANDS),
                "duplicate or missing reported cohort")
        by_camera = settings["required_regions"]
        candidates = {r + "/" + b: int(g.sum()) for r, b, g in
                      roi_masks(regions, np.ones(len(fi), bool), mu, required_regions=by_camera)}
        require(candidates == settings["registered_roi_counts"], "candidate ROI count differs from registered rays")
        neutral = chart["neutral_metric"]
        posed = chart["posed_metric"]
        rel = relative_metrics(neutral, posed)
        for region, band, sel in roi_masks(regions, valid, mu, required_regions=by_camera):
            row = by_key[(region, band)]
            require(row["pixels"] == int(sel.sum()), "reported ROI sample count mismatch")
            k = fi[sel]
            check_summary(neutral[k], row["neutral_nominal_strain"], "neutral face metric")
            check_summary(posed[k], row["posed_nominal_strain"], "posed face metric")
            check_summary(rel[k], row["relative_change"], "relative face metric")
            check_summary(np.degrees(np.arccos(mu[sel])), row["view_deg"], "shading-angle")
            check_summary(gap[sel], row["ray_gap_m"], "camera-ray gap")
            keep = np.flatnonzero(sel)
            check_optics_row(row, keep, captures, optics, closure_isolation=closure_isolation)
            if closure_isolation:
                control = closure_measurements(
                    {state: optics[state][2][keep] for state in materials},
                    {state: [d[state][keep] for d in captures] for state in materials},
                    {state: [d[state][keep] for d in isolated] for state in materials},
                )
                compare_claim(control, row["closure_isolation"], region + "/" + band + "/closure")
                require(all(r["isolated_status"] == "within_engineering_tolerance" for r in control["states"].values())
                        and control["isolated_material_delta_status"] == "within_engineering_tolerance",
                        "isolated Alpha first-hit or paired intervention exceeds tolerance")
            check_beauty_row(row["lights"], frames, keep)
            if face_rows is not None:
                from strain_face_response import face_response
                face_rows.append(face_response(name, region, band, keep, fi, rel, mu, optics, captures, isolated))
    return int(accepted.sum()), set(by_key)


def run(folder, pinned_receipt, face_report=None):
    require(bpy.app.version[:2] == (5, 3), "replay requires Blender 5.3")
    path = checked_file(folder, "full_leg_strain_receipt.json", pinned_receipt)
    report = json.loads(path.read_bytes())
    require(report["schema"] in ("reachin-blender-full-leg-strain.v1", "reachin-blender-full-leg-strain.v2"),
            "unexpected report schema")
    closure_isolation = report["schema"] == "reachin-blender-full-leg-strain.v2"
    face_rows = None
    if face_report is not None:
        require(closure_isolation, "face report requires v2 isolated Alpha controls")
        require(not face_report.resolve().is_relative_to(folder.resolve()), "write face report outside evidence")
        require(not face_report.exists(), "face report already exists")
        face_rows = []
    if closure_isolation:
        require(report["closure_protocol"] == {
            "id": CLOSURE_PROTOCOL, "materials": CLOSURE_MATERIAL_NAMES,
            "neutral_backing": "black_or_unit_white_emission_no_sampling",
            "alpha_closure": "native_Opacity_mixes_white_Transparent_and_black_Diffuse",
            "scene_controls": {"world_energy": 0, "lamp_energy": 0, "max_bounces": 0},
            "full_camera_response_is_not_direct_transmittance": True,
        }, "unexpected closure protocol")
        checked_file(folder, "recipe.rsk.json", report["recipe_sha256"])
        checked_file(folder, "binding.json", report["binding_sha256"])
        require(set(report["camera_views"]) == {"whole_leg", "instep"} and report["sample_settings"]["seeds"] == [251021, 251022]
                and report["sample_settings"]["direct_spp"] == 128, "unexpected registered closure cameras or sampling")
        expected_exrs = set()
        for view in ("whole_leg", "instep"):
            for stage in ("direct", "isolated_alpha", "restored"):
                seeds = (251021,) if stage == "restored" else (251021, 251022)
                states = ("bare", "refreshed") if stage == "restored" else ("bare", "legacy", "refreshed")
                expected_exrs.update(f"{view}_{stage}_{seed}_{state}_{back}.exr" for seed in seeds
                                     for state in states for back in ("black", "white"))
            expected_exrs.update(f"{view}_light_{i}_{state}.exr" for i in (0, 1)
                                 for state in ("skin_only", "legacy", "refreshed", "legacy_shadow", "refreshed_shadow",
                                               "legacy_yarn", "refreshed_yarn"))
            expected_exrs.add(f"{view}_light_0_legacy_restored.exr")
        expected_exrs.add("whole_leg_light_0_refreshed_packed_reopen.exr")
        require(expected_exrs == {name for name in report["outputs"] if name.endswith(".exr")},
                "incomplete or unexpected EXR role manifest")
        expected_npz = {"source_chart.npz"} | {f"{kind}_{view}.npz" for kind in ("ray_address", "measurement_samples")
                                                  for view in ("whole_leg", "instep")}
        require(expected_npz == {name for name in report["outputs"] if name.endswith(".npz")},
                "incomplete or unexpected source registration manifest")
    else:
        require("closure_protocol" not in report and all("closure_isolation" not in view and
                all("closure_isolation" not in row for row in view["regions"]) for view in report["camera_views"].values()),
                "v2 closure claims cannot be replayed as v1")
    require(report["blender"] == bpy.app.version_string, "capture and replay Blender versions differ")
    require(report["visibility_limits"] == {"absolute_mean_bias": ABSOLUTE_VISIBILITY_LIMIT,
                                            "paired_intervention_max_mean_error": INTERVENTION_LIMIT},
            "reported optical acceptance bounds changed")
    for name, digest in report["outputs"].items():
        checked_file(folder, name, digest)
    blend = checked_file(folder, "full_leg_strain_snapshot.blend", report["packed_scene_sha256"])
    with np.load(folder / "source_chart.npz", allow_pickle=False) as chart:
        materials = check_packed_chart(blend, chart, report["native_pose_optics_receipt"])
        if closure_isolation:
            for state, material in materials.items():
                name = CLOSURE_MATERIAL_NAMES[state]
                isolated = bpy.data.materials.get(name)
                require(isolated is not None, "packed isolated Alpha graph missing")
                check_isolated_closure(material, isolated, name)
        faces = chart["source_faces"]
        for phase in ("neutral", "posed"):
            metric = face_metrics(chart[phase + "_positions_m"][faces], chart["uv"][faces],
                                  report["relaxed_chart_metres_per_uv"])
            require(np.allclose(metric, chart[phase + "_metric"], atol=2e-8, rtol=0),
                    "source chart metric mismatch")
        covered, groups = 0, set()
        for name, settings in report["camera_views"].items():
            n, measured = check_view(name, settings, folder, report, chart, materials, face_rows)
            require(not groups & measured, "duplicate ROI reported across camera views")
            covered += n
            groups |= measured
    require(groups == {(r, b) for r in REGIONS_M for b in BANDS}, "incomplete actual ROI readback")
    if closure_isolation:
        rows = [row for view in report["camera_views"].values() for row in view["regions"]]
        print("FULL_LEG_ISOLATED_GRADIENT_REPLAY", json.dumps(isolated_gradient_proof(rows)), flush=True)
    if face_rows is not None:
        payload = dict(schema="reachin-strain-face-response.v1", receipt_sha256=pinned_receipt,
                       seeds=report["sample_settings"]["seeds"], states=["legacy", "refreshed"],
                       metric_columns=["hoop_ratio", "axial_ratio", "area_ratio", "shear_cos_difference"],
                       cohorts=face_rows, unobserved_regions=["toe_tip", "upper_thigh"])
        encoded = json.dumps(payload, allow_nan=False, sort_keys=True)
        with face_report.open("x", encoding="utf-8") as output:
            output.write(encoded + "\n")
    print("BLENDER53_FULL_LEG_STRAIN_REPLAY_PASS", json.dumps({
        "cohorts": len(groups), "pixels": covered, "receipt_sha256": pinned_receipt,
        "closure_isolation": closure_isolation,
    }), flush=True)


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("--evidence", type=Path, required=True)
    args.add_argument("--receipt-sha256", required=True,
                      help="trusted hash from the original successful host run, not the evidence folder")
    args.add_argument("--face-report", type=Path, help="new JSON path outside v2 evidence")
    parsed = args.parse_args(sys.argv[sys.argv.index("--") + 1:])
    run(parsed.evidence.resolve(), parsed.receipt_sha256, parsed.face_report)
