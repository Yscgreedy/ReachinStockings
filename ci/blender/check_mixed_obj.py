"""Read Blender's actual OBJ polygons, split corners and per-polygon triangles."""
from collections import Counter
from math import dist
from pathlib import Path
import sys


# Independent source-space landmarks. UV disambiguates the two coincident
# seam pairs. The tilted normals are authored, not computed face normals.
X = 0.12345678
UP = (0, 0, 1)
SOURCE = (
    ((X, 0, 0), (0, X), UP),
    ((.9, 0, 0), (.4, X), UP),
    ((.9, .9, .2), (.4, .8), (.1961161, 0, .9805807)),
    ((X, .9, 0), (0, .8), UP),
    ((X, 0, 0), (1, X), UP),
    ((1.8, 0, 0), (1.25, X), UP),
    ((1.8, .9, .25), (1.25, .8), (.2425356, 0, .9701425)),
    ((X, .9, 0), (1, .8), UP),
    ((0, .4, .3), (.02, .5), (1, 0, 0)),
)
QUAD = (0, 1, 2, 3)
FACES = (QUAD, (0, 1, 2), (4, 5, 7), (5, 6, 7), (0, 3, 8))
SPLITS = {
    "AC": Counter([(0, 1, 2), (0, 2, 3)]),
    "BD": Counter([(0, 1, 3), (1, 2, 3)]),
}


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def oriented(ids):
    # Cyclic shifts preserve winding. Reversal and zero-length edges fail.
    require(len(ids) in (3, 4) and len(set(ids)) == len(ids), f"invalid face {ids}")
    return min(ids[i:] + ids[:i] for i in range(len(ids)))


def identify(position, uv, normal):
    # Six decimals in legacy OBJ, with extra headroom for packed normals.
    matches = [i for i, (p, t, n) in enumerate(SOURCE)
               if dist(position, p) <= 1e-6 and dist(uv, t) <= 1e-6
               and dist(normal, n) <= 5e-4]
    require(len(matches) == 1, f"unexpected corner {position} {uv} {normal}")
    return matches[0]


def verify(rows):
    faces = Counter()
    vertices = {}
    points = {}
    split = None
    for corners, triangles in rows:
        labels = {}
        for loop, (vertex, position, uv, normal) in corners.items():
            label = identify(position, uv, normal)
            require(vertices.setdefault(vertex, label) == label, f"welded seam {vertex}")
            labels[loop] = label
            points[label] = position
        face = oriented(tuple(labels.values()))
        faces[face] += 1
        actual = Counter()
        for loops in triangles:
            require(len(loops) == 3 and all(i in labels for i in loops),
                    f"invalid triangle loops {loops} on {face}")
            actual[oriented(tuple(labels[i] for i in loops))] += 1
        if face == QUAD:
            # AC in the render mesh becomes a polygon in OBJ. Its diagonals
            # differ by 0.1 m at projected center, so report the actual split.
            split = next((k for k, v in SPLITS.items() if v == actual), None)
            require(split is not None, f"invalid quad tessellation {actual}")
        else:
            # In particular the second patch stays two authored BD triangles
            # (center z=0, versus .125 for AC). Count the extra ABC separately.
            require(actual == Counter([face]), f"{face} reconstructed as {actual}")
    require(faces == Counter(FACES), f"unexpected polygons {faces}")
    require(len(vertices) == len(SOURCE), f"unexpected vertex mapping {vertices}")
    # Compare heights at the same projected point on each patch. Both
    # diagonals bisect the projected rectangle, but not the 3D surface.
    for a, expected_gap in ((0, .1), (4, .125)):
        ac = (points[a][2] + points[a + 2][2]) / 2
        bd = (points[a + 1][2] + points[a + 3][2]) / 2
        require(abs(ac - bd - expected_gap) <= 2e-6, f"center heights {ac}, {bd}")
    return split


def read_host(path):
    import bpy

    require(bpy.app.version[:2] == (5, 3), bpy.app.version_string)
    before = set(bpy.data.objects)
    # Identity axis convention so source coordinates can be checked directly.
    result = bpy.ops.wm.obj_import(filepath=str(path.resolve(strict=True)),
                                   forward_axis='Y', up_axis='Z')
    require(result == {'FINISHED'}, result)
    obj, = set(bpy.data.objects) - before
    require(obj.type == 'MESH', obj.type)
    mesh = obj.data
    mesh.calc_loop_triangles()
    counts = len(mesh.vertices), len(mesh.polygons), len(mesh.loops), len(mesh.loop_triangles)
    require(counts == (9, 5, 16, 6), f"unexpected host counts {counts}")
    require(mesh.has_custom_normals and mesh.uv_layers.active, "missing normals or UVs")
    uv = mesh.uv_layers.active.uv
    normals = mesh.corner_normals
    normal_matrix = obj.matrix_world.to_3x3().inverted().transposed()
    triangles = [[] for _ in mesh.polygons]
    for tri in mesh.loop_triangles:
        triangles[tri.polygon_index].append(tuple(tri.loops))
    for poly in mesh.polygons:
        corners = {}
        for i in poly.loop_indices:
            vertex = mesh.loops[i].vertex_index
            corners[i] = (vertex, tuple(obj.matrix_world @ mesh.vertices[vertex].co),
                          tuple(uv[i].vector), tuple(normal_matrix @ normals[i].vector))
        yield corners, triangles[poly.index]


if __name__ == "__main__":
    diagonal = verify(read_host(Path(sys.argv[sys.argv.index("--") + 1])))
    print(f"BLENDER53_MIXED_OBJ_PASS polygons=5 triangles=6 quad={diagonal}")
