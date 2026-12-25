"""Validate an opted-in package from a non-bind static pose in native Blender."""
import json
import math
import pathlib
import sys
import tempfile

import bpy
from mathutils import Matrix, Quaternion, Vector

directory = pathlib.Path(sys.argv[sys.argv.index("--") + 1])
descriptor = json.loads((directory / "display_scene.json").read_text())
axis = Matrix.Rotation(math.pi / 2, 4, "X")
world = []
for joint in descriptor["pose"]["joints"]:
    qx, qy, qz, qw = joint["rotation_xyzw"]
    local = Quaternion((qw, qx, qy, qz)).to_matrix().to_4x4()
    local.translation = Vector(joint["translation_m"])
    parent = joint["parent_index"]
    world.append(local if parent is None else world[parent] @ local)

def rig_in_scene():
    rig, = [obj for obj in bpy.context.scene.objects if obj.type == "ARMATURE"]
    return rig

def import_asset(filename):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    status = bpy.ops.import_scene.gltf(filepath=str(directory / filename))
    assert "FINISHED" in status, status

def posed_positions():
    rig = rig_in_scene()
    return [rig.matrix_world @ rig.pose.bones[joint["name"]].head for joint in descriptor["pose"]["joints"]]

def check_pose():
    expected_positions = [axis @ matrix.translation for matrix in world]
    errors = [(a - b).length for a, b in zip(posed_positions(), expected_positions)]
    assert max(errors) < 2e-5, (errors, [(list(a), list(b)) for a, b in zip(posed_positions(), expected_positions)])
    return max(errors)

import_asset("stocking_lod0.glb")
assert not [obj for obj in bpy.context.scene.objects if obj.type == "CAMERA"]
assert not bpy.data.actions
bind_positions = posed_positions()

import_asset("stocking_display.glb")
rig = rig_in_scene()
action, = [
    item for item in bpy.data.actions if item.name.startswith(descriptor["pose"]["action"])
]
assert rig.animation_data and rig.animation_data.action == action
bpy.context.scene.frame_set(math.ceil(action.frame_range[0]))
max_pose_error_m = check_pose()
min_frame, max_frame = map(round, action.frame_range)
for frame in (min_frame, max_frame, max_frame + 1):
    bpy.context.scene.frame_set(frame)
    max_pose_error_m = max(max_pose_error_m, check_pose())

pose_displacement_m = max((a - b).length for a, b in zip(posed_positions(), bind_positions))
assert pose_displacement_m > 0.05, pose_displacement_m
camera, = [obj for obj in bpy.context.scene.objects if obj.type == "CAMERA"]
assert camera.name == descriptor["camera"]["name"], camera.name
origin = camera.matrix_world.translation
target = axis @ Vector(descriptor["camera"]["target_m"])
expected_eye = axis @ Vector(descriptor["camera"]["eye_m"])
ray = camera.matrix_world.to_quaternion() @ Vector((0, 0, -1))
camera_location_error_m = (origin - expected_eye).length
camera_aim_error = (ray - (target - origin).normalized()).length
assert camera_location_error_m < 2e-6, camera_location_error_m
assert camera_aim_error < 2e-6, camera_aim_error
assert abs(camera.data.clip_start - descriptor["camera"]["near_m"]) < 2e-6
assert abs(camera.data.clip_end - descriptor["camera"]["far_m"]) < 2e-6
assert abs(camera.data.angle - descriptor["camera"]["vertical_fov_rad"]) < 2e-6
assert not [obj for obj in bpy.context.scene.objects if obj.type == "LIGHT"]
bpy.context.scene.camera = camera
with tempfile.TemporaryDirectory() as tmp:
    path = str(pathlib.Path(tmp) / "copy.blend")
    bpy.ops.wm.save_as_mainfile(filepath=path)
    bpy.ops.wm.open_mainfile(filepath=path)
    assert bpy.context.scene.camera.name == descriptor["camera"]["name"]
    max_pose_error_m = max(max_pose_error_m, check_pose())

print("DISPLAY_SCENE_NATIVE_PASS", json.dumps({
    "preset": descriptor["pose"]["preset"],
    "joints": len(world),
    "pose_displacement_m": pose_displacement_m,
    "max_pose_error_m": max_pose_error_m,
    "camera_location_error_m": camera_location_error_m,
    "camera_aim_error": camera_aim_error,
    "blender": bpy.app.version_string,
}, sort_keys=True))
