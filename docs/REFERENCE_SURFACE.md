# 显式松弛参考面

在指定 LOD0 索引网格上评估用户提供的参考面，避免将纹理 UV 当作材料坐标。

The projected reference chart is useful for visual diagnostics, but is not a measured relaxed garment. A separate, opt-in model can evaluate an explicitly supplied reference surface on the **exact indexed static LOD0 engineering garment** without treating texture UV as material coordinates. This benchmark does not change the chart, geometry, optics, contact or mass used by the product.

```sh
cargo run --release -p reachin-export --example reference_surface -- template recipe.rsk.json > reference.json
# Author the explicit reference surface and label its domains on the exact binding.
cargo run --release -p reachin-export --example reference_surface -- report recipe.rsk.json reference.json
```

Version 1 fields:

- `coordinates` is `right_handed_y_up_metres`. Reference and target coordinates use metres; no scale or axis guessing.
- `binding` records exact source mannequin, export fit basis, IEEE f32 position and UV bits, and ordered triangle indices of the generated garment. The report requires exact equality; it never finds approximate correspondences, welds or remaps a different garment.
- `provenance` must be `synthetic_control` or `authored_unverified`. The template is deliberately unfilled and is not a relaxed pattern. These labels never establish measured calibration.
- `rest_positions_m` is one explicit 3-vector per bound vertex. Use null where the material reference is unavailable. Supplied seam copies with identical worn position and V, and identical U or a nonzero integer tile offset within 1e-6 in U, must agree within 1 µm in the assembled reference. The check rejects mismatches without rounding U into buckets or merging distinct chart coordinates.
- `face_domains` is one authored domain label per indexed triangle, for example a leg tube, foot sole/toe cap, or upper panel. Null means unspecified. No anatomical or material domain is inferred from the cropped height.
- Omit `arc_paths` or leave it as an empty array if no paths are supplied. Entries have a `label` and an ordered `vertices` list of at least two indices connected by distinct mesh edges. They support explicit circumferential/longitudinal edge-chain measurements in both the worn and assembled reference surfaces. No closing edge or seam correspondence is invented.

Each nondegenerate reference triangle is flattened isometrically and compared with the corresponding worn triangle. The singular values of the resulting deformation gradient are the min/max **principal** stretches, and their product is the area ratio J. These are intrinsic geometric metrics: they do not infer knit axes or distinguish reflection/orientation flips. Degenerate triangles (relative cross-product length at most 1e-12), missing positions and unspecified domains are unavailable, never zero strain. Report face order follows the binding. Domain totals include valid/missing counts and the fraction of worn area actually covered by valid metrics.

A shaped toe cap or a branched pelvis can be represented in the explicit assembled reference geometry, with its own material domain, rather than forced into a single cylindrical height chart. The benchmark still cannot construct a true relaxed knit from a mannequin, prove a 2D cutting pattern is injective or infer unmeasured fabric dimensions. Synthetic identity, affine stretches and arc paths are numerical controls only. Connecting an actual reference to the renderer, baker or solver requires a separately validated wale/course correspondence and physical source data.
