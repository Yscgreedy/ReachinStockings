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

    linear = body_obj.matrix_world.to_3x3()
    axes = [linear.col[i].copy() for i in range(3)]
    sx, sy, sz = (v.length * unit_scale for v in axes)
    if not all(math.isfinite(s) and s > 1e-6 for s in (sx, sy, sz)):
        raise ReachinAbiError("invalid_input", "Body scale must be finite and nonzero")
    if linear.determinant() <= 0 or any(
        abs(axes[i].normalized().dot(axes[j].normalized())) > 1e-5
        for i, j in ((0, 1), (0, 2), (1, 2))
    ):
        raise ReachinAbiError("invalid_input", "Apply reflected or sheared body transforms first")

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
    try:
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

        if lod0["has_tangents"]:
            directions = []
            signs = []
            for t in lod0["tangents"]:
                direction = rot3 @ Vector(t[:3])
                direction.normalize()
                directions.extend(direction)
                signs.append(-t[3] if flip_winding else t[3])
            tangent = mesh.attributes.new(name="reachin_tangent", type="FLOAT_VECTOR", domain="POINT")
            tangent.data.foreach_set("vector", directions)
            sign = mesh.attributes.new(name="reachin_tangent_sign", type="FLOAT", domain="POINT")
            sign.data.foreach_set("value", signs)

        mesh.update()
    except Exception:
        bpy.data.meshes.remove(mesh)
        raise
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
    prepare=None,
) -> bpy.types.Object:
    """Prepare an unlinked candidate before publishing its mesh and associations."""
    name = f"{source_obj.name}_Stocking" if source_obj else "ReachinStocking_Bundled"
    owner = source_obj.reachin_stockings if source_obj else context.scene.reachin_stockings
    owner_attr = "generated_object" if source_obj else "generated_bundled_object"
    previous_link = getattr(owner, owner_attr)
    old_mesh = existing_obj.data if existing_obj else None
    old_world = existing_obj.matrix_world.copy() if existing_obj else None
    link_attrs = ("source_object", "body_mode", "recipe_json", "last_status")
    old_settings = ({k: getattr(existing_obj.reachin_stockings, k) for k in link_attrs}
                    if existing_obj else {})
    old_meta = existing_obj.get("reachin_stockings_meta") if existing_obj else None
    staged = None
    swapping = False
    try:
        staged = bpy.data.objects.new(name, new_mesh)
        if existing_obj:
            for mat in old_mesh.materials:
                new_mesh.materials.append(mat)
        if prepare is not None:
            prepare(staged)
        encoded_meta = json.dumps(metadata, allow_nan=False)
        target_obj = existing_obj or staged
        swapping = True
        if existing_obj:
            target_obj.data = new_mesh
        target_obj.matrix_world = target_matrix_world
        link = target_obj.reachin_stockings
        link.source_object, link.body_mode = source_obj, body_mode
        link.recipe_json, link.last_status = recipe_json, summary
        target_obj["reachin_stockings_meta"] = encoded_meta
        if not existing_obj:
            (context.collection or context.scene.collection).objects.link(target_obj)
        setattr(owner, owner_attr, target_obj)
    except Exception:
        if swapping:
            setattr(owner, owner_attr, previous_link)
            if existing_obj:
                existing_obj.data = old_mesh
                existing_obj.matrix_world = old_world
                for key, value in old_settings.items():
                    setattr(existing_obj.reachin_stockings, key, value)
                if old_meta is not None:
                    existing_obj["reachin_stockings_meta"] = old_meta
        if staged is not None:
            bpy.data.objects.remove(staged, do_unlink=True)
        if new_mesh.users == 0:
            bpy.data.meshes.remove(new_mesh)
        raise
    if existing_obj:
        bpy.data.objects.remove(staged, do_unlink=True)
        if old_mesh.users == 0:
            bpy.data.meshes.remove(old_mesh)
    return target_obj
