"""First geometric hit in the frozen render camera; not filtered radiance or optical opacity."""

import hashlib
import json

import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree


def digest(data):
    return hashlib.sha256(data).hexdigest()


def canon(data):
    return json.dumps(
        data, sort_keys=True, separators=(",", ":"), allow_nan=False
    ).encode()


def points(vertices):
    return np.asarray([list(v.co) for v in vertices], dtype="<f4")


def widths(scene):
    render = scene.render
    return (
        render.resolution_x * render.resolution_percentage // 100,
        render.resolution_y * render.resolution_percentage // 100,
    )


def camera_lock(scene):
    camera = scene.camera
    data = camera.data
    if (
        data.type not in ("PERSP", "ORTHO")
        or data.dof.use_dof
        or scene.render.use_border
    ):
        raise ValueError("only fixed pinhole/orthographic uncropped cameras supported")
    if not np.allclose(camera.matrix_world.to_scale(), (1, 1, 1), atol=1e-5):
        raise ValueError("scaled camera not supported")
    return dict(
        projection=data.type,
        matrix=[list(r) for r in camera.matrix_world],
        local_frame=[list(v) for v in data.view_frame(scene=scene)],
        clip=[data.clip_start, data.clip_end],
        resolution=widths(scene),
        pixel_aspect=[scene.render.pixel_aspect_x, scene.render.pixel_aspect_y],
    )


def gather(scene, stock, body):
    deps = bpy.context.evaluated_depsgraph_get()
    buffers, sources, locks = [], [], {}
    for obj in sorted(scene.objects, key=lambda x: x.name):
        if (
            obj.hide_render
            or not obj.visible_camera
            or obj.type in ("LIGHT", "CAMERA", "EMPTY", "ARMATURE")
        ):
            if obj.instance_type != "NONE":
                raise ValueError("instanced geometry not supported")
            continue
        if (
            not obj.visible_get()
            or obj.type not in ("MESH", "CURVE", "SURFACE", "FONT")
            or obj.instance_type != "NONE"
        ):
            raise ValueError(
                "unsupported render/viewport visibility or geometry: " + obj.name
            )
        if any(m.show_render != m.show_viewport for m in obj.modifiers):
            raise ValueError(
                "different render and viewport modifier stacks: " + obj.name
            )
        ev = obj.evaluated_get(deps)
        mesh = ev.to_mesh()
        try:
            mesh.calc_loop_triangles()
            vs = [ev.matrix_world @ v.co for v in mesh.vertices]
            ts = [tuple(t.vertices) for t in mesh.loop_triangles]
            if not ts:
                continue
            owner = 1 if obj == stock else 2 if obj == body else 3
            base = None
            if owner == 1:
                if obj.modifiers or len(vs) != len(obj.data.vertices):
                    raise ValueError(
                        "source-face attribution needs unmodified stocking topology"
                    )
                obj.data.calc_loop_triangles()
                if ts != [tuple(t.vertices) for t in obj.data.loop_triangles]:
                    raise ValueError("source triangles differ")
                base = points(obj.data.vertices)
            author = obj.data if obj.type == "MESH" else None
            uvs = (
                {
                    layer.name: digest(
                        np.asarray(
                            [list(uv.uv) for uv in layer.data], dtype="<f4"
                        ).tobytes()
                    )
                    for layer in author.uv_layers
                }
                if author
                else {}
            )
            topo = np.asarray(ts, dtype="<i4")
            xyz = np.asarray(vs, dtype="<f4")
            locks[obj.name] = dict(
                owner=owner,
                vertex_count=len(vs),
                world_positions=digest(xyz.tobytes()),
                triangles=digest(topo.tobytes()),
                source_uv=uvs,
            )
            if base is not None:
                locks[obj.name]["rest_positions"] = digest(base.tobytes())
            buffers.append((owner, vs, ts))
            sources.append(
                (owner, topo, xyz, base, [t.polygon_index for t in mesh.loop_triangles])
            )
        finally:
            ev.to_mesh_clear()
    if not {1, 2}.issubset({s[0] for s in sources}):
        raise ValueError("garment or mannequin not present")

    def build(omit):
        vs, ts, lookup = [], [], []
        for i, (owner, v, t) in enumerate(buffers):
            if owner == omit:
                continue
            n = len(vs)
            vs.extend(v)
            ts.extend(tuple(j + n for j in tri) for tri in t)
            lookup.extend((i, j) for j in range(len(t)))
        return BVHTree.FromPolygons(vs, ts, all_triangles=True), lookup

    return locks, sources, build(None), build(1)


def classify(rest):
    # Frozen neutral stock basis: metres, +X anatomical left, Y posterior, Z up.
    x, y, z = rest
    side = np.where(x > 0.006, 1, np.where(x < -0.006, 2, 0)).astype("u1")
    region = np.select(
        [z >= 0.54, z >= 0.40, z >= 0.17, z >= 0.087, (z >= 0.005) & (y < -0.015)],
        [1, 2, 3, 4, 5],
        default=0,
    ).astype("u1")
    return side, region


def first_hits(scene, packed):
    locks, sources, (bvh, idx), (bare, bidx) = packed
    cam = scene.camera
    frame = camera_lock(scene)
    w, h = frame["resolution"]
    vs = [Vector(p) for p in frame["local_frame"]]
    lo = min(p.x for p in vs)
    hi = max(p.x for p in vs)
    bot = min(p.y for p in vs)
    top = max(p.y for p in vs)
    plane = vs[0].z
    m = cam.matrix_world
    rotation = m.to_3x3()
    forward = rotation @ Vector((0, 0, -1))
    loc = m.translation
    near, far = frame["clip"]
    face = np.full((h, w), -1, "<i4")
    tri = face.copy()
    bary = np.full((h, w, 3), np.nan, "<f4")
    nd = np.full((h, w), np.nan, "<f4")
    side = np.zeros((h, w), "u1")
    region = side.copy()
    owner = side.copy()
    bare_owner = side.copy()
    hit_rows = []
    hit_cols = []
    hit_positions = []
    tri_ids = []
    for r in range(h):
        y = top - (r + 0.5) * (top - bot) / h
        for c in range(w):
            x = lo + (c + 0.5) * (hi - lo) / w
            if frame["projection"] == "ORTHO":
                direction = forward
                origin = m @ Vector((x, y, -near))
                length = far - near
            else:
                direction = (rotation @ Vector((x, y, plane))).normalized()
                slope = direction.dot(forward)
                origin = loc + direction * (near / slope)
                length = (far - near) / slope
            p, n, k, _ = bvh.ray_cast(origin, direction, length)
            if k is None:
                continue
            s, t = idx[k]
            left = sources[s]
            owner[r, c] = left[0]
            if left[0] != 1:
                bare_owner[r, c] = left[0]
                continue
            _, _, b, _ = bare.ray_cast(origin, direction, length)
            bare_owner[r, c] = 0 if b is None else sources[bidx[b][0]][0]
            face[r, c] = left[4][t]
            tri[r, c] = t
            nd[r, c] = min(1.0, abs(n.dot(direction)))
            hit_rows.append(r)
            hit_cols.append(c)
            hit_positions.append(tuple(p))
            tri_ids.append(t)
    if not tri_ids:
        raise ValueError("no first-hit garment")
    _, topology, posed, rest, _ = next(s for s in sources if s[0] == 1)
    corners = topology[tri_ids]
    triangles = posed[corners].astype("f8")
    a, b, c = triangles[:, 0], triangles[:, 1], triangles[:, 2]
    e, f = b - a, c - a
    d = np.asarray(hit_positions) - a
    dot = lambda i, j: np.einsum("ij,ij->i", i, j)
    ee, ff, ef, de, df = dot(e, e), dot(f, f), dot(e, f), dot(d, e), dot(d, f)
    det = ee * ff - ef * ef
    if not np.all(det > 0):
        raise ValueError("degenerate first-hit triangles")
    v = (ff * de - ef * df) / det
    u = (ee * df - ef * de) / det
    weights = np.column_stack((1 - v - u, v, u))
    if (
        not np.isfinite(weights).all()
        or weights.min() < -0.005
        or weights.max() > 1.005
    ):
        raise ValueError("unreliable geometric first hit")
    bary[hit_rows, hit_cols] = weights
    point = np.einsum("ij,ijk->ik", weights, rest[corners])
    side[hit_rows, hit_cols], region[hit_rows, hit_cols] = classify(point.T)
    return dict(
        owner=owner,
        source_face=face,
        source_triangle=tri,
        stock_triangle_vertices=topology,
        barycentric=bary,
        side=side,
        region=region,
        abs_ndotv=nd,
        bare_owner=bare_owner,
        paired_skin=(owner == 1) & (bare_owner == 2),
    )
