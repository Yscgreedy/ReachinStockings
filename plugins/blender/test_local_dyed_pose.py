"""Source-preserving A/B/A and cold reopen checks for actual placed dyed pose optics."""
from __future__ import annotations

import json
from unittest.mock import patch

import bpy

import test_dyed_native_attachment_addon as dye
from test_local_bind_addon import pose
from test_native_attachment_addon import inventory, source_snapshot

BASE = "BaseColor (sRGB, linear A)"
ALPHA = "Pose Baked Alpha (linear A)"
OPTICS = "Reachin Optics V1 (replaces alpha)"


def select(obj):
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj


def samples(obj, alpha_label=ALPHA):
    mat = obj.active_material
    alpha = dye.image_data(obj, alpha_label)[3::4]
    group, = [n.node_tree for n in mat.node_tree.nodes if n.label == OPTICS]
    node, = [n for n in group.nodes if n.label == "OpticsV1 (linear RGB)"]
    packed = dye.rgba_png(node.image.packed_file.data)
    optical = bytes(c for i, c in enumerate(packed) if i % 4 != 3)
    direct_t = bytes(255 - min(255, r - g + b) for r, g, b in zip(
        optical[::3], optical[1::3], optical[2::3], strict=True))
    return alpha, optical, direct_t


def nonoptical_images(mat):
    return {n.label: n.image for n in mat.node_tree.nodes if n.type == "TEX_IMAGE" and n.label != ALPHA}


def frozen_images(mat):
    return {k: [v.name, dye.sha(v.packed_file.data)] for k, v in nonoptical_images(mat).items()}


def assert_receipt(obj, receipt):
    alpha, optics, _ = samples(obj)
    actual = receipt["blender_dyed_realization"]
    retained = json.loads(obj["reachin_native_dyed_attachment"])["dye_layers"]
    rgb = dye.image_data(obj, BASE)
    assert actual["schema"] == "reachin-blender-dyed-pose-realization.v1"
    assert dye.sha(rgb) == actual["retained_base_color_rgba8_sha256"] == retained["base_color_rgba8_sha256"]
    assert retained["document_sha256"] == actual["retained_dye_document_sha256"]
    assert dye.sha(alpha) == actual["posed_baked_alpha_u8_sha256"]
    assert dye.sha(optics) == actual["posed_optics_v1_rgb8_sha256"] == receipt["textures"]["optics_v1_rgb8"]["sha256"]


def unchanged(obj, body, arm, other, callback):
    source, shape, world = source_snapshot(body, arm), dye.data_signature(obj), dye.world(obj)
    other_mat, mesh = other.active_material, obj.data
    callback()
    assert obj.data == mesh and dye.data_signature(obj) == shape and dye.world(obj) == world
    assert source_snapshot(body, arm) == source and other.active_material == other_mat


def check_hot(out, left, right, body, arm, names, pose_optics):
    select(left)
    original = left.active_material
    images = nonoptical_images(original)
    frozen = frozen_images(original)
    original_digest = pose_optics._material_digest(original)
    pose(body, arm, names, 0, 0, 0)

    def refresh():
        def call():
            assert bpy.ops.reachin.refresh_pose_optics() == {"FINISHED"}
        unchanged(left, body, arm, right, call)
        assert nonoptical_images(left.active_material) == images and frozen_images(left.active_material) == frozen
        receipt = json.loads(left[pose_optics.RECEIPT])
        assert_receipt(left, receipt)
        return receipt

    original_samples = samples(left, BASE)
    first = refresh()
    assert first["identity_pose"]
    neutral = samples(left)
    alpha0, optics0, _ = original_samples
    assert first["changed_texels"]["base_alpha"] == sum(
        a != b for a, b in zip(alpha0, neutral[0], strict=True))
    assert first["changed_texels"]["optics_v1"] == sum(
        optics0[i:i+3] != neutral[1][i:i+3] for i in range(0, len(optics0), 3))
    assert left.active_material != original and original.use_fake_user
    assert pose_optics._material_digest(original) == original_digest
    pose(body, arm, names, 2, 0, 0)
    legacy = dye.render("dyed_pyo_bent_stale")
    bent = refresh()
    bent_samples = samples(left)
    bent_frame = dye.render("dyed_pyo_bent_refreshed")
    delta = dye.difference(legacy, bent_frame)
    alpha_a, optics_a, direct_t_a = neutral
    alpha_b, optics_b, direct_t_b = bent_samples
    assert len(optics_a) == len(optics_b) and len(optics_a) % 3 == 0
    changes = {
        "alpha_texels": sum(a != b for a, b in zip(alpha_a, alpha_b, strict=True)),
        "optical_texels": sum(optics_a[i:i+3] != optics_b[i:i+3] for i in range(0, len(optics_a), 3)),
        "direct_t_texels": sum(a != b for a, b in zip(direct_t_a, direct_t_b, strict=True)),
    }
    assert all(n > 0 for n in changes.values()), changes
    assert changes["alpha_texels"] == bent["changed_texels"]["base_alpha"]
    assert changes["optical_texels"] == bent["changed_texels"]["optics_v1"]
    assert delta["changed_pixels"] > 0 and delta["max_linear_rgb"] > 0.001, delta
    assert first["source_chart_sha256"] == bent["source_chart_sha256"]
    assert first["pose_positions_sha256"] != bent["pose_positions_sha256"]
    state = {"names": names, "bent": bent, "neutral": first,
             "frozen_images": frozen, "bent_frame": bent_frame, "affected_texels": changes,
             "linear_exr_delta": delta}
    dye.write(out / "dyed-pose-state.json", state)
    assert bpy.ops.wm.save_as_mainfile(filepath=str(out / "placed-dyed-pose.blend")) == {"FINISHED"}
    assert not (out / "retained").exists()

    def reject(reason):
        before = (inventory(), left.active_material, left[pose_optics.PROVENANCE],
                  left[pose_optics.RECEIPT], left.active_material.use_fake_user)
        def call():
            try:
                result = bpy.ops.reachin.refresh_pose_optics()
            except RuntimeError as exc:
                assert reason in str(exc), str(exc)
            else:
                assert result == {"CANCELLED"}
        unchanged(left, body, arm, right, call)
        assert before == (inventory(), left.active_material, left[pose_optics.PROVENANCE],
                          left[pose_optics.RECEIPT], left.active_material.use_fake_user)
        print("PLACED_DYED_POSE_REJECT", reason, flush=True)

    mat = left.active_material
    dye_prop = "reachin_native_dyed_attachment"
    saved = left[dye_prop]
    del left[dye_prop]
    reject("unedited captured dye provenance")
    left[dye_prop] = saved
    wrong = json.loads(saved)
    wrong["dye_layers"]["document_sha256"] = "0" * 64
    left[dye_prop] = json.dumps(wrong)
    reject("retained dye or placement binding has changed")
    left[dye_prop] = saved
    base = nonoptical_images(mat)[BASE]
    mode = base.alpha_mode
    base.alpha_mode = "STRAIGHT"
    reject("edited or replaced")
    base.alpha_mode = mode
    pose(body, arm, names, 12, 0, 0)
    reject("outside supported relative metric bounds")
    pose(body, arm, names, 0, 0, 0)
    with patch.object(pose_optics, "_effective_material", side_effect=[
        mat, ValueError("failure after assigning dyed pose copy")
    ]):
        reject("failure after assigning dyed pose copy")
    assert refresh() == first and samples(left) == neutral
    assert pose_optics._material_digest(original) == original_digest
    print("PLACED_DYED_POSE_HOT_PASS", json.dumps({
        "fixture_bone_angle_deg": 2, **changes, **delta,
    }), flush=True)


def check_cold(out, pose_optics, garments):
    state = json.loads((out / "dyed-pose-state.json").read_bytes())
    bpy.ops.wm.open_mainfile(filepath=str(out / "placed-dyed-pose.blend"))
    left = garments()["left"]
    select(left)
    before = inventory()
    material = left.active_material
    receipt = json.loads(left[pose_optics.RECEIPT])
    assert receipt == state["bent"]
    assert frozen_images(material) == state["frozen_images"]
    assert_receipt(left, receipt)
    assert bpy.ops.reachin.refresh_pose_optics() == {"FINISHED"}
    assert inventory() == before and left.active_material == material
    drift = dye.maxdelta(dye.render("dyed_pyo_cold"), state["bent_frame"])
    assert drift <= 1e-6, drift
    body, arm = bpy.data.objects["Surface"], bpy.data.objects["Control"]
    pose(body, arm, state["names"], 0, 0, 0)
    assert bpy.ops.reachin.refresh_pose_optics() == {"FINISHED"}
    restored = json.loads(left[pose_optics.RECEIPT])
    assert restored == state["neutral"]
    assert frozen_images(left.active_material) == state["frozen_images"]
    assert_receipt(left, restored)
    print("PLACED_DYED_POSE_COLD_PASS", drift, flush=True)
