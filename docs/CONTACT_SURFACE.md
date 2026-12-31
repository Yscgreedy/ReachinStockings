# 静态接触约束下的渲染面重建（#110）

检查重建目标、约束和回退。文中数值对应记录的提交与样本。

Use `LinearSubdivisionPlan::reconstruct_contact(&garment, &body, &fitted)`
in reachin-geometry. The result holds a high-density triangle mesh and a
`SurfaceReport`. This opt-in step uses the existing dyadic plan and retains
indices, UVs, weights and source correspondence. Existing render budgets
continue to select linear subdivision. No recipe, host or ABI default changes.

## 接口契约

Pass a single static snapshot in metres with finite, consistently oriented
body triangles and an exterior garment. Supply one boolean per coarse face.
Enable ordinary fitted skin only. Exclude unregistered, open-toe, bridge,
reinforcement and welt regions. The function does not infer anatomy.
Original corners, exposed and split edges, and every child of a disabled face
are locked. Shared eligible edges have one variable per inserted point.
Morphs are rejected. Re-solve per snapshot and rebuild tangent domains before
export. Additional solver storage (adjacency and collider/garment BVHs) is
separate from the linear plan's byte budget.

## 目标与保护措施

Let x be a linear vertex, n its interpolated unit normal, d the distance to
the actual body, q a closest point, and h the interpolation of the three
coarse corner distances. For each free scalar u, minimize the squared
linearized residual `d + u dot(n, normalize(x-q)) - h`, plus one squared
tangent defect per undirected edge. The defect is the corrected chord
projected onto the mean of its two endpoint normals. Projected coordinate
descent runs up to 12 sweeps. The step is bounded between zero and the
linearized contact solution, with an absolute cap of 0.49 mm. This cap
bounds gap growth at every corresponding point by the triangle inequality.
It does not imply a bound on absolute gap for a poorly fitted input.

The closest face must agree with the exterior direction. Reject poor alignment
and backtrack against the exact nearest distance after f32 rounding. Accept
only non-increasing absolute residual. For each changed triangle, move one
corner at a time. Require a separating axis with 0.10 mm clearance from
the body throughout each tetrahedral sweep and at least 90% projected area.
Check the final triangle against nonincident cloth triangles. Roll rejected
fans back to linear and recheck, falling back to all-linear after eight
unsuccessful passes. Counts distinguish eligible, moved and validation-rolled-back
samples. Unchanged faces can contain pre-existing defects. A local orientation
test cannot prove global inside/outside on arbitrary meshes. The nonincident
test excludes triangles sharing a vertex and does not certify continuous cloth
self-collision or motion between poses.

## 复现步骤

Run these commands at the repository root. The audit imports the #139 Python
helpers (`tools/local_curvature_feasibility.py`, originally introduced at commit
`dd38b7fb95dd4a300bbb97592ee67c7c70fe1d2e` and now present on `main`), so put
`tools` on `PYTHONPATH` when running the audit script. The Rust solver and tests
have no dependency on those Python helpers.

```sh
cargo test --release -p reachin-geometry contact_surface -- --include-ignored --nocapture
cargo build --release -p reachin-geometry --example contact_surface
python tools/contact_surface_audit.py FIXTURES target/release/examples/contact_surface
```

On Windows use the .exe suffix. Generate a fresh FIXTURES directory via
[the #119B procedure](TOE_FRONT_OVERLAP_QA.md). Preserve the JSON stdout
with the input hashes. The example reads only the position-only triangle
OBJs from that procedure. It derives area-weighted normals, uses the selected
face IDs for this cohort, and emits exact dyadic coordinates and child positions.
The independent Python audit repeats the #139 selection and checks the IDs
against the linear positions. It reruns the old quadratic trial on these
fresh inputs without claiming they are the hash-pinned historical snapshots.

The independent audit restores the example's shortest round-trip decimal
strings to their actual f32 coordinates before checking the strict 0.49 mm
motion bound; the older #139 quadratic trial's 1.5 mm search bound is not a
valid acceptance threshold for this solver. Run its portable controls with
`python -m unittest discover -s tools -p test_contact_surface_audit.py -v`.

The existing Native Blender acceptance job explicitly runs the single ignored
connected-pose geometry test in release mode after building the shared core,
reusing its release dependencies. The named step has a five-minute time limit
and requires one passed test and all twelve distinct body/pose reports. The ordinary CPU and Windows package tests still cover
the two inexpensive contact-surface tests; they do not rerun all ignored
geometry tests. This selective gate is static-pose acceptance, not Blender
visual quality or a continuous animation/self-collision certification.

## 基于 1586744 的实验结果

On the rebuilt neutral ABI fixtures, the old quadratic trial fell back on
10 gap increases, 2 insufficient supports, 4 residuals and 2 displacement
limits. The constrained trial moved 52 of 54 interior samples across 18
parents with fixed perimeters. All 18 improved the registered RMS over the
linear control. Each patch uses 15 vertices and 16 centroids. At the actual
sample XY, compare the patch height minus body chart height to the
interpolated corner gap. All sampled signs were outside, with no possible
body or nonincident source-cloth hits under the diagnostic. The maximum
increase in sampled peak gap was below 0.00001 mm.

| Cohort | Linear RMS (mm) | Contact RMS (mm) |
| --- | ---: | ---: |
| Standard | 0.084422 | 0.079776 |
| Generic | 0.085747 | 0.079655 |
| Athletic | 0.242039 | 0.225836 |
| All 558 samples | 0.156058 | 0.145729 |

The release test also solves a connected leg band on three bundled bodies
in A-pose, squat, seated crossed and high heel. It poses the coarse mesh
first, then reconstructs each snapshot. It records unsigned forward and
reverse median/p95 distances at child centroids and their fixed body
correspondences. Both are local samples. The report's free-vertex Euclidean
gap RMS is distinct from the registered chart metric above. All 12 runs
improved that objective, with 3666–5826 moved samples, 140–336 rolled back,
and minimum changed area ratio 0.906. Some gap percentiles increased, e.g.
athletic high heel forward p95 from 3.375 to 3.417 mm. Local solver wall
times were roughly 0.36–0.65 s per snapshot in this run.

An independent 64-segment cylindrical collider and known analytic shell
give summed radial error 4.618 to 2.733 mm over 25 samples and central
section summed turning-angle error 0.180 to 0.039 rad. No independent
high-resolution human reference was available. These results establish
neither visual improvement nor real-world material accuracy.
