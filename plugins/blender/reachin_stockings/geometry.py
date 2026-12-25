"""Coordinate conversion, static body extraction, and native Blender mesh builder."""

from __future__ import annotations

import json
import math
from typing import Any

import bpy
from mathutils import Matrix, Vector

from .abi import ReachinAbiError


def _matrix_from_cols(cols16: list[float]) -> Matrix:
    """Convert a column-major 16-element array (glam DMat4) into Blender Matrix."""
    return Matrix(
        [
            [cols16[0], cols16[4], cols16[8], cols16[12]],
            [cols16[1], cols16[5], cols16[9], cols16[13]],
            [cols16[2], cols16[6], cols16[10], cols16[14]],
            [cols16[3], cols16[7], cols16[11], cols16[15]],
        ]
    )


def matrix_to_rows(mat: Matrix) -> list[list[float]]:
    return [[float(mat[r][c]) for c in range(4)] for r in range(4)]


def extract_static_body_mesh(
    body_obj: bpy.types.Object, unit_scale: float = 1.0
) -> tuple[list[float], list[int], tuple[float, float, float]]:
    """Read static bind-pose vertices and triangles from a Blender mesh object.

    Applies positive object scale and scene unit_scale so the core receives a
    right-handed Z-up mesh in meters while leaving the original object untouched.
    """
    if body_obj is None or body_obj.type != "MESH" or body_obj.data is None:
        raise ReachinAbiError("invalid_input", "Select a valid static Mesh object as the body")

    mesh: bpy.types.Mesh = body_obj.data
    if len(mesh.vertices) == 0 or len(mesh.polygons) == 0:
        raise ReachinAbiError("invalid_input", f"Body mesh '{body_obj.name}' has no geometry")

    _, _, scale = body_obj.matrix_world.decompose()
    sx = abs(float(scale.x)) * float(unit_scale)
    sy = abs(float(scale.y)) * float(unit_scale)
    sz = abs(float(scale.z)) * float(unit_scale)
    if sx <= 1e-6 or sy <= 1e-6 or sz <= 1e-6:
        raise ReachinAbiError(
            "invalid_input", f"Body object '{body_obj.name}' has near-zero scale"
        )

    mesh.calc_loop_triangles()
    if len(mesh.loop_triangles) == 0:
        raise ReachinAbiError("invalid_input", f"Body mesh '{body_obj.name}' has no triangles")

    positions_m: list[float] = []
    for v in mesh.vertices:
        positions_m.extend((float(v.co.x) * sx, float(v.co.y) * sy, float(v.co.z) * sz))

    indices: list[int] = []
    for tri in mesh.loop_triangles:
        v0, v1, v2 = tri.vertices
        indices.extend((int(v0), int(v1), int(v2)))

    return positions_m, indices, (sx, sy, sz)


def core_to_blender_transform(
    body_mode: str,
    alignment: dict[str, Any] | None,
    scale_abs: tuple[float, float, float],
    unit_scale: float = 1.0,
    source_obj: bpy.types.Object | None = None,
) -> tuple[Matrix, Matrix]:
    """Compute (local_from_canonical, target_matrix_world)."""
    if body_mode == "SELECTED_MESH" and source_obj is not None:
        if alignment is None:
            raise ReachinAbiError(
                "generation_failed",
                "Core did not return body alignment for explicit mesh input",
            )
        sx, sy, sz = scale_abs
        pos_from_canon = _matrix_from_cols(alignment["positions_from_canonical"])
        unscale = Matrix.Diagonal((1.0 / sx, 1.0 / sy, 1.0 / sz, 1.0))
        local_from_canon = unscale @ pos_from_canon
        return local_from_canon, source_obj.matrix_world.copy()

    # Bundled CC0 mannequin: canonical RH Y-up meters -> Blender RH Z-up scene units.
    axis_blender_from_canon = Matrix.Rotation(math.pi / 2.0, 4, "X")
    inv_unit = Matrix.Diagonal((1.0 / unit_scale, 1.0 / unit_scale, 1.0 / unit_scale, 1.0))
    return inv_unit @ axis_blender_from_canon, Matrix.Identity(4)


def build_native_mesh(
    mesh_name: str, lod0: dict[str, Any], local_from_canon: Matrix
) -> bpy.types.Mesh:
    """Create a native Blender Mesh from LOD0 core buffers preserving normals, UVs, and winding."""
    rot3 = local_from_canon.to_3x3()
    det = rot3.determinant()
    normal_mat = rot3.inverted_safe().transposed()
    flip_winding = det < 0.0

    positions = [tuple(local_from_canon @ Vector(p)) for p in lod0["positions"]]
    normals: list[tuple[float, float, float]] = []
    for n in lod0["normals"]:
        nv = normal_mat @ Vector(n)
        if nv.length > 1e-8:
            nv.normalize()
        normals.append((float(nv.x), float(nv.y), float(nv.z)))

    raw_indices = lod0["indices"]
    faces = []
    for i in range(0, len(raw_indices), 3):
        a, b, c = raw_indices[i], raw_indices[i + 1], raw_indices[i + 2]
        faces.append((a, c, b) if flip_winding else (a, b, c))

    mesh = bpy.data.meshes.new(mesh_name)
    mesh.from_pydata(positions, [], faces)

    if len(mesh.polygons) > 0:
        mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))

    uv_layer = mesh.uv_layers.new(name="UVMap")
    core_uvs = lod0["uvs"]
    uv_flat: list[float] = []
    for loop in mesh.loops:
        u, v = core_uvs[loop.vertex_index]
        uv_flat.extend((u, v))
    uv_layer.data.foreach_set("uv", uv_flat)

    # Preserve custom vertex normals (no legacy use_auto_smooth required in Blender 4.1+/5.x).
    mesh.normals_split_custom_set_from_vertices(normals)

    # Store per-vertex engineering attributes as clean seams for #66 material nodes.
    for attr_name, values in (
        ("reachin_stretch", lod0["stretches"]),
        ("reachin_s_param", lod0["s_params"]),
    ):
        attr = mesh.attributes.new(name=attr_name, type="FLOAT", domain="POINT")
        attr.data.foreach_set("value", values)

    mesh.update()
    return mesh


def upsert_stocking_object(
    context: bpy.types.Context,
    source_obj: bpy.types.Object | None,
    existing_obj: bpy.types.Object | None,
    new_mesh: bpy.types.Mesh,
    target_matrix_world: Matrix,
    metadata: dict[str, Any],
    recipe_json: str,
    body_mode: str,
    summary: str,
) -> bpy.types.Object:
    """Create or replace a stocking object in place without stacking duplicates."""
    target_obj = existing_obj
    if target_obj is not None and target_obj.name not in bpy.data.objects:
        target_obj = None

    if target_obj is not None:
        old_mesh = target_obj.data
        existing_mats = [slot.material for slot in target_obj.material_slots]
        target_obj.data = new_mesh
        for mat in existing_mats:
            if mat is not None:
                target_obj.data.materials.append(mat)
        if old_mesh is not None and old_mesh != new_mesh and old_mesh.users == 0:
            bpy.data.meshes.remove(old_mesh)
    else:
        name = (
            f"{source_obj.name}_Stocking"
            if source_obj is not None
            else "ReachinStocking_Bundled"
        )
        target_obj = bpy.data.objects.new(name, new_mesh)
        collection = context.collection or context.scene.collection
        collection.objects.link(target_obj)

    target_obj.matrix_world = target_matrix_world
    if source_obj is not None:
        source_obj.reachin_stockings.generated_object = target_obj
        target_obj.reachin_stockings.source_object = source_obj
    else:
        target_obj.reachin_stockings.source_object = None
        context.scene.reachin_stockings.generated_bundled_object = target_obj

    target_obj.reachin_stockings.recipe_json = recipe_json
    target_obj.reachin_stockings.body_mode = body_mode
    target_obj.reachin_stockings.last_status = summary
    target_obj["reachin_stockings_meta"] = json.dumps(metadata)
    return target_obj
