"""Read-only Blender 5.3 source probe. See docs/RIG_TRANSFER.md for the input contract."""
import hashlib
import json
import struct

import numpy as np

FRAME = dict(units="m", handedness="right_handed", origin=[0, 0, 0],
             toward_left=[1, 0, 0], up=[0, 0, 1], forward=[0, -1, 0])
WORLD_TO_M = np.eye(4)[[0, 2, 1, 3]]
WORLD_TO_M[2] *= -1


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def flat(matrix):
    return matrix.flatten(order="F").tolist()


def rigid(matrix):
    m = np.array(matrix, dtype=np.float64)
    r = m[:3, :3]
    require(np.isfinite(m).all() and np.linalg.det(r) > 0 and
            np.allclose(r.T @ r, np.eye(3), atol=1e-6, rtol=0), "non-rigid transform")
    return m


def points(world, vertices):
    return [(world @ [*v.co, 1])[:3].tolist() for v in vertices]


def topology(data):
    require(len(data.polygons) and all(len(p.vertices) == 3 for p in data.polygons),
            "raw triangles required")
    indices = [i for p in data.polygons for i in p.vertices]
    require(set(indices) == set(range(len(data.vertices))), "unused vertex")
    digest = hashlib.sha256(struct.pack("<QQ", len(data.vertices), len(indices)))
    digest.update(np.asarray(indices, dtype="<u4").tobytes())
    return indices, digest.hexdigest()


def targets(mesh, world, neutral):
    keys = mesh.data.shape_keys
    result, values = [], {}
    if keys:
        basis = keys.reference_key
        require(not keys.animation_data and keys.use_relative and not mesh.show_only_shape_key and
                all(a.co[:] == b.co[:] for a, b in zip(basis.data, mesh.data.vertices, strict=True)),
                "relative Basis required")
        for key in list(keys.key_blocks)[1:]:
            require(key.relative_key == basis and not key.vertex_group and not key.mute
                    and (not neutral or key.value == 0), "unsupported or active shape")
            values[key.name] = key.value
            deltas = []
            for i, (a, b) in enumerate(zip(key.data, basis.data, strict=True)):
                delta = world[:3, :3] @ (np.array(a.co) - np.array(b.co))
                if delta.any():
                    deltas.append(dict(vertex=i, position_delta=delta.tolist(), normal_delta=None))
            result.append(dict(id=key.name, deltas=deltas))
    return result, values


def _check_placement(placement, body_world, arm_world):
    require(isinstance(placement, dict) and set(placement) == {"body_world", "arm_world"},
            "expected both neutral placement matrices")
    for name, actual in (("body_world", body_world), ("arm_world", arm_world)):
        values = placement[name]
        require(isinstance(values, list) and len(values) == 16
                and all(type(x) in (int, float) and np.isfinite(float(x)) for x in values)
                and values[12:] == [0, 0, 0, 1], f"invalid {name} placement")
        declared = rigid(np.array(values).reshape(4, 4))
        require(np.allclose(declared, actual, atol=1e-6, rtol=0), f"stale {name} placement")


def sample(context, mesh, arm, semantic, manifest, *, previous=None, placement=None):
    """Capture neutral first. Pass that rig as previous to sample an evaluated pose."""
    require(mesh.type == "MESH" and arm.type == "ARMATURE" and
            all(o.mode == "OBJECT" and context.view_layer.objects.get(o.name) == o
                for o in (mesh, arm)), "explicit object-mode pair required")
    require(context.scene.unit_settings.scale_length == 1 and semantic["frame"] == FRAME and
            semantic["pose"] == "neutral_bind", "unsupported frame or declaration")
    source = {k: mesh.data.get("rs_" + k) for k in
              ("mesh_id", "mesh_revision", "neutral_pose_id", "neutral_pose_revision")}
    require(source == semantic["source"] and
            semantic["semantic_revision"] == mesh.data.get("rs_semantic_revision") and
            all(arm.data.get("rs_" + k) == manifest[k] for k in ("rig_id", "rig_revision"))
            and all(arm.data.get("rs_" + k) == source[k]
                    for k in ("neutral_pose_id", "neutral_pose_revision")), "revision mismatch")

    graph = context.evaluated_depsgraph_get()
    body, skeleton = mesh.evaluated_get(graph), arm.evaluated_get(graph)
    require(len(mesh.modifiers) == len(body.modifiers) == 1 and
            arm.data.pose_position == "POSE", "unsupported stack")
    for mod in (mesh.modifiers[0], body.modifiers[0]):
        require(mod.type == "ARMATURE" and mod.object in (arm, skeleton)
                and mod.show_viewport and mod.show_render and mod.use_vertex_groups
                and not (mod.use_bone_envelopes or mod.use_deform_preserve_volume
                         or mod.use_multi_modifier or mod.vertex_group), "unsupported modifier")
    body_world, arm_world = rigid(body.matrix_world), rigid(skeleton.matrix_world)
    if placement is None:
        world, root = WORLD_TO_M @ body_world, WORLD_TO_M @ arm_world
    else:
        # Keep exact local reference coordinates. Cancelling two f32 object
        # transforms on every vertex would break the Rust neutral equality gate.
        _check_placement(placement, body_world, arm_world)
        world = WORLD_TO_M
        root = WORLD_TO_M @ np.linalg.inv(body_world) @ arm_world
    indices, digest = topology(mesh.data)
    require(digest == manifest["topology_sha256"] == topology(body.data)[1], "topology mismatch")
    sides = manifest["vertex_sides"]
    require(len(sides) == len(mesh.data.vertices) and all(s in ("left", "right") for s in sides),
            "invalid vertex sides")

    neutral = previous is None
    ids = {b.name: b.get("rs_id") for b in arm.data.bones}
    require(len(ids) == len(set(ids.values())) and set(ids.values()) == set(manifest["joint_sides"]),
            "missing or duplicate joint")
    joints, matrices = [], {}
    for bone in arm.data.bones:
        uid = ids[bone.name]
        side = bone.get("rs_side")
        require(side in ("left", "right", "center") and side == manifest["joint_sides"][uid],
                "joint side mismatch")
        require(bone.bbone_segments == 1, "B-Bone unsupported")
        bind = root @ rigid(bone.matrix_local)
        posed = root @ rigid(skeleton.pose.bones[bone.name].matrix)
        require(not neutral or np.allclose(bind, posed, rtol=0, atol=1e-6), "not neutral")
        matrices[uid] = flat(posed)
        joints.append(dict(id=uid, side=side, parent_id=ids[bone.parent.name] if bone.parent else None,
                           bind_world_matrix=flat(bind), inverse_bind_matrix=flat(np.linalg.inv(bind))))

    influences = []
    for v, side in zip(mesh.data.vertices, sides, strict=True):
        row = []
        for group in v.groups:
            if group.weight == 0:
                continue
            name = mesh.vertex_groups[group.group].name
            require(name in ids and arm.data.bones[name].use_deform, "missing deform bone")
            uid = ids[name]
            require(manifest["joint_sides"][uid] in ("center", side), "cross-side influence")
            row.append(dict(joint_id=uid, weight=group.weight))
        require(abs(sum(x["weight"] for x in row) - 1) <= 1e-6, "weight normalization")
        influences.append(sorted(row, key=lambda x: x["joint_id"]))

    shapes, values = targets(mesh, world, neutral)
    rig = dict(version=1, origin="external_host", source=source,
               rig_id=manifest["rig_id"], rig_revision=manifest["rig_revision"],
               joints=sorted(joints, key=lambda x: x["id"]), vertex_influences=influences,
               shape_targets=shapes, bind_mesh=dict(positions=points(world, mesh.data.vertices),
               indices=indices, topology_sha256=digest, vertex_sides=list(sides)))
    require(neutral or previous == rig, "bind source changed")
    probe = dict(semantic=semantic, semantic_revision=mesh.data["rs_semantic_revision"],
                 expected_topology=manifest["topology_sha256"], rig=rig,
                 pose=dict(joint_world_matrices=matrices, shape_weights=values))
    observed = points(world, body.data.vertices)
    if neutral:
        require(all(np.linalg.norm(np.subtract(a, b)) <= 1e-5 for a, b in
                    zip(observed, rig["bind_mesh"]["positions"], strict=True)), "neutral drift")
    json.dumps([probe, observed], allow_nan=False)
    return probe, observed
