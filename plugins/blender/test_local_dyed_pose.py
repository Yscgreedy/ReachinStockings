"""Source-preserving A/B/A and cold reopen checks for actual placed dyed pose optics."""
from __future__ import annotations

import copy
import json
from unittest.mock import patch

import bpy

import test_dyed_native_attachment_addon as dye
from test_local_bind_addon import pose
from test_native_attachment_addon import inventory, source_snapshot

BASE = "BaseColor (sRGB, linear A)"
ALPHA = "Pose Baked Alpha (linear A)"
OPTICS = "Reachin Optics V1 (replaces alpha)"
ORM = "ORM (Non-Color)"
ROUGHNESS = "Pose Roughness G (Non-Color)"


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
    return {n.label: n.image for n in mat.node_tree.nodes if n.type == "TEX_IMAGE" and n.label not in (ALPHA, ROUGHNESS)}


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
    check_roughness_hot(out, left, right, body, arm, names, pose_optics, bent, bent_frame)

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
    check_roughness_cold(out, pose_optics, garments)


def optical_ids(obj):
    nodes = obj.active_material.node_tree.nodes
    alpha, = [n.image for n in nodes if n.label == ALPHA]
    group, = [n.node_tree for n in nodes if n.label == OPTICS]
    footprint, = [n.image for n in group.nodes if n.label == "OpticsV1 (linear RGB)"]
    return alpha, group, footprint


def assert_roughness(obj, receipt, expected_g=None):
    mat = obj.active_material
    bsdf, = [n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"]
    original_separator = bsdf.inputs["Metallic"].links[0].from_node
    original_image = original_separator.inputs["Color"].links[0].from_node
    assert original_image.label == ORM
    orm = original_image.image
    assert orm.packed_file and orm.colorspace_settings.name == "Non-Color"
    roughness_input = bsdf.inputs["Roughness"].links[0]
    applied = receipt["blender_dyed_realization"].get("posed_roughness")
    if applied is None:
        assert roughness_input.from_socket == original_separator.outputs["Green"]
        assert not [n for n in mat.node_tree.nodes if n.label == ROUGHNESS]
        return
    channel = roughness_input.from_node
    image = channel.inputs["Color"].links[0].from_node
    assert roughness_input.from_socket == channel.outputs["Red"]
    assert image.label == ROUGHNESS and image.image.colorspace_settings.name == "Non-Color"
    assert image.inputs["Vector"].links[0].from_socket == original_image.inputs["Vector"].links[0].from_socket
    rgba = dye.image_data(obj, ROUGHNESS)
    g = rgba[1::4]
    assert rgba[0::4] == rgba[2::4] == g and all(a == 255 for a in rgba[3::4])
    if expected_g is not None:
        assert g == expected_g
    assert applied["schema"] == "reachin-blender-dyed-pose-roughness.v1"
    assert applied["applied_g_u8_sha256"] == dye.sha(g)
    assert applied["source_orm_rgba8_sha256"] == receipt["textures"]["orm"]["sha256"]
    assert applied["retained_orm_packed_sha256"] == dye.sha(orm.packed_file.data)


def check_roughness_hot(out, left, right, body, arm, names, pose_optics, bent, bent_frame):
    from reachin_stockings import abi
    old = left.active_material
    frozen = frozen_images(old)
    images = nonoptical_images(old)
    stable = pose_optics._material_digest(old)
    bent_samples = samples(left)
    lib, _, _ = abi.load_library()
    meta, provenance, _, _, snapshot = pose_optics._validated(bpy.context, left)
    with abi.generate_native_pose_optics(lib, provenance["recipe"], snapshot, meta["side"]) as handle:
        raw_orm = handle.texture_u8(abi.REACHIN_TEXTURE_ORM)
        assert handle.native_attachment_receipt()["textures"]["orm"] == bent["textures"]["orm"]
    assert raw_orm["channels"] == 4 and raw_orm["color_space"] == 0
    expected_g = raw_orm["bytes"][1::4]
    original_g = dye.image_data(left, ORM)[1::4]
    changed = sum(a != b for a, b in zip(original_g, expected_g, strict=True))
    assert changed > 0, "pose fixture has no actual roughness G response"
    assert_roughness(left, bent)

    def refresh(enabled):
        def call():
            assert bpy.ops.reachin.refresh_pose_optics(refresh_roughness=enabled) == {"FINISHED"}
        unchanged(left, body, arm, right, call)
        receipt = json.loads(left[pose_optics.RECEIPT])
        stripped = copy.deepcopy(receipt)
        stripped["blender_dyed_realization"].pop("posed_roughness", None)
        assert stripped == bent and samples(left) == bent_samples
        assert nonoptical_images(left.active_material) == images and frozen_images(left.active_material) == frozen
        assert_roughness(left, receipt, expected_g if enabled else None)
        return receipt

    original_optics = optical_ids(left)
    enabled = refresh(True)
    assert optical_ids(left) == original_optics
    current = left.active_material
    assert current != old and old.use_fake_user and pose_optics._material_digest(old) == stable
    before = inventory()
    assert refresh(True) == enabled and left.active_material == current and inventory() == before
    # Refresh an actual changed pose without leaving the roughness mode. The
    # exact return to neutral must use the original G codes, not a stale B bake.
    pose(body, arm, names, 0, 0, 0)
    def refresh_neutral():
        assert bpy.ops.reachin.refresh_pose_optics(refresh_roughness=True) == {"FINISHED"}
    unchanged(left, body, arm, right, refresh_neutral)
    neutral = json.loads(left[pose_optics.RECEIPT])
    assert neutral["identity_pose"]
    assert_roughness(left, neutral, original_g)
    assert frozen_images(left.active_material) == frozen
    pose(body, arm, names, 2, 0, 0)
    assert refresh(True) == enabled
    current = left.active_material
    enabled_frame = dye.render("dyed_pose_roughness_enabled")
    delta = dye.difference(bent_frame, enabled_frame)
    assert delta["changed_pixels"] > 0 and delta["max_linear_rgb"] > 0.001, delta

    prior = (inventory(), left.active_material, left[pose_optics.PROVENANCE],
             left[pose_optics.RECEIPT], left.active_material.use_fake_user)
    with patch.object(pose_optics, "_effective_material", side_effect=[
        current, ValueError("roughness mode swap fault")
    ]):
        def refuse():
            try:
                result = bpy.ops.reachin.refresh_pose_optics(refresh_roughness=False)
            except RuntimeError as exc:
                assert "roughness mode swap fault" in str(exc), str(exc)
            else:
                assert result == {"CANCELLED"}
        unchanged(left, body, arm, right, refuse)
    assert prior == (inventory(), left.active_material, left[pose_optics.PROVENANCE],
                     left[pose_optics.RECEIPT], left.active_material.use_fake_user)
    assert_roughness(left, enabled, expected_g)
    print("PLACED_DYED_ROUGHNESS_ROLLBACK_PASS", flush=True)
    dye.write(out / "dyed-pose-roughness-state.json", {
        "enabled": enabled, "disabled": bent, "frozen_images": frozen,
        "enabled_frame": enabled_frame, "disabled_frame": bent_frame,
        "changed_g_texels": changed,
    })
    assert bpy.ops.wm.save_as_mainfile(filepath=str(out / "placed-dyed-roughness.blend")) == {"FINISHED"}
    current_optics = optical_ids(left)
    assert refresh(False) == bent and optical_ids(left) == current_optics
    assert dye.maxdelta(dye.render("dyed_pose_roughness_disabled"), bent_frame) <= 1e-6
    print("PLACED_DYED_ROUGHNESS_HOT_PASS", json.dumps({
        "changed_g_texels": changed, **delta,
    }), flush=True)


def check_roughness_cold(out, pose_optics, garments):
    state = json.loads((out / "dyed-pose-roughness-state.json").read_bytes())
    bpy.ops.wm.open_mainfile(filepath=str(out / "placed-dyed-roughness.blend"))
    left = garments()["left"]
    select(left)
    assert frozen_images(left.active_material) == state["frozen_images"]
    before = inventory()
    mat = left.active_material
    assert json.loads(left[pose_optics.RECEIPT]) == state["enabled"]
    assert_roughness(left, state["enabled"])
    assert bpy.ops.reachin.refresh_pose_optics(refresh_roughness=True) == {"FINISHED"}
    assert left.active_material == mat and before == inventory()
    drift = dye.maxdelta(dye.render("dyed_pose_roughness_cold_enabled"), state["enabled_frame"])
    assert drift <= 1e-6
    current_optics = optical_ids(left)
    assert bpy.ops.reachin.refresh_pose_optics(refresh_roughness=False) == {"FINISHED"}
    assert optical_ids(left) == current_optics and json.loads(left[pose_optics.RECEIPT]) == state["disabled"]
    assert frozen_images(left.active_material) == state["frozen_images"]
    assert_roughness(left, state["disabled"])
    restored = dye.maxdelta(dye.render("dyed_pose_roughness_cold_disabled"), state["disabled_frame"])
    assert restored <= 1e-6
    print("PLACED_DYED_ROUGHNESS_COLD_PASS", json.dumps([drift, restored]), flush=True)
