# 局部动力学历史基线与离线鞋内垫片实验（#24）

本文档承接 [DYNAMICS.md](DYNAMICS.md) 中拆分出的历史基线数据与离线几何可行性实验，完整保留原文、数值与复现命令。当前 `#24` 活跃模型与 CLI/Studio 说明见 [DYNAMICS.md](DYNAMICS.md)。

返回：[局部动力学与摩擦回复](DYNAMICS.md) · [文档索引](README.md)

## 原逐顶点接触的实测基线（Windows x64 / AMD Ryzen 9 7945HX，Release）

下列消融、计时和步长减半数值均来自引入面接触前的 VBD 求解，不能用来推断新版面接触的运行成本或贴合效果。

网格规模：`558` 自由顶点 / `3345` 总顶点，`1796` 拉伸边，`1822` 弯曲边，`2310` 碰撞三角形；默认 `substeps = 2`（目标 `sub_dt = 1/120 s`）、`iterations = 8`。

| 工况 | `dt` (s) | `μ` | 迟滞 | 阻尼 | 耗时 (ms/帧) | 峰值滑移 (mm) | 峰值压缩褶皱 (mm) | 最大穿透 (mm) | 复位残余均值 (mm) |
| --- | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `kinematic_baseline` | 0.01667 | 0.35 | ✓ | 0.02 | 2.96 | 0.10 | 0.19 | 0.54812 | 0.00 |
| `default_dynamic` | 0.01667 | 0.35 | ✓ | 0.02 | 13.34 | 18.39 | 1.72 | 0.00010 | 1.11 |
| `low_friction` | 0.01667 | 0.05 | ✓ | 0.02 | 14.08 | 18.74 | 1.78 | 0.00010 | 1.15 |
| `high_friction` | 0.01667 | 0.65 | ✓ | 0.02 | 16.23 | 17.83 | 1.61 | 0.00010 | 1.06 |
| `elastic_no_hysteresis` | 0.01667 | 0.05 | ✗ | 0.02 | 16.16 | 19.09 | 1.43 | 0.00010 | 0.02 |
| `undamped_low_friction` | 0.01667 | 0.05 | ✓ | 0.00 | 17.14 | 18.76 | 1.79 | 0.00035 | 1.17 |
| `dt_1_60s` | 0.01667 | 0.35 | ✓ | 0.02 | 17.95 | 18.39 | 1.72 | 0.00010 | 1.11 |
| `dt_1_120s` | 0.00833 | 0.35 | ✓ | 0.02 | 8.23 | 18.39 | 1.72 | 0.00010 | 1.11 |
| `dt_1_240s` | 0.00417 | 0.35 | ✓ | 0.02 | 8.32 | 17.94 | 1.59 | 0.00010 | 0.99 |
| `dt_1_480s` | 0.00208 | 0.35 | ✓ | 0.02 | 8.14 | 17.84 | 1.57 | 0.00010 | 0.99 |
| `dt_1_960s` | 0.00104 | 0.35 | ✓ | 0.02 | 7.89 | 17.83 | 1.56 | 0.00010 | 0.99 |

上表为内置 CC0 人台的膝部结果。运动学基线跳过约束，表中摩擦、迟滞和阻尼仅表示输入配置。默认 60 Hz 与 120 Hz 两行都执行 240 个子步。每帧耗时还需乘以输出帧数，才能比较同一段动作的总成本。

## 步长减半验证

将上面的 `--region knee` 改为 `--region ankle` 可复现脚踝结果。`report.json` 中的 `refinement` 只比较实际积分次数翻倍的相邻档位。每秒取 120 个相同时刻，按名称匹配左腿标记点，对三维位置差的模计算均方根。膝部共 1440 个样本，脚踝共 960 个。其余列是各档完整输出的指标绝对差，单位均为 mm。

| 区域 | 积分频率 Hz | 轨迹 RMS | 峰值滑移差 | 褶皱峰值差 | 复位均值差 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 膝部 | 120 → 240 | 0.6341 | 0.4492 | 0.1325 | 0.1135 |
| 膝部 | 240 → 480 | 0.1376 | 0.0961 | 0.0261 | 0.0020 |
| 膝部 | 480 → 960 | 0.0299 | 0.0063 | 0.0087 | 0.0005 |
| 脚踝 | 120 → 240 | 0.0961 | 0.0193 | 0.0000 | 0.0077 |
| 脚踝 | 240 → 480 | 0.0220 | 0.0079 | 0.0000 | 0.0015 |
| 脚踝 | 480 → 960 | 0.0053 | 0.0025 | 0.0000 | 0.0006 |

对照实验只修正地面基准并保留原 XPBD 求解器，在 480 → 960 Hz 时膝部和脚踝的轨迹 RMS 分别为 3.916 和 1.702 mm。改用 VBD 后，两处误差均随步长减半而下降。将迭代次数从 8 提高到 16，最后一档的误差分别降至 0.0197 和 0.0025 mm。由于预张力和摩擦的处理也有变化，默认膝部复位残差从约 0.19 mm 变为 1.11 mm，不能据此推断实物回复更准确。

运行 `cargo test --locked --release -p reachin-geometry --lib trajectory_converges_under_step_halving` 可在内置人台上复验两个区域。测试要求轨迹 RMS 逐档下降，最后一档的轨迹 RMS 与峰值滑移差低于 0.1 mm，褶皱峰值差和复位均值差低于 0.05 mm。以上为默认场景的数值回归容差，未涵盖任意材料、动作和网格。

## Offline nominal inner-shoe panel feasibility

The separate `shoe_contact_inputs` example and
`tools/shoe_contact_diagnostic.py` require Blender's Python BVH. They
experiment with a **local positioned inner shoe panel** over an actual
bundled CC0 mannequin and the actual stocking mesh, not a whole shoe, body
deformation, or pressure simulation. Neither tool runs in Studio, modifies
any garment file, or changes the runtime solver/export path. The experimental
output is in the selected fresh diagnostic directory only, in posed foot-local
XYZ metres. The OBJ vt records store anatomical side and source longitudinal
coordinates, **not texture UVs**. Never substitute these diagnostic OBJs for
the engineering asset or export rig.

The generator uses the selected recipe's bundled CC0 mannequin, static pose,
cut and side. It also honors the selected `export.fit_basis`: `preview_shape`
keeps the sanitized analytical thigh-squish control, while `target_neutral`
sets that control to zero before generating both body and stocking meshes,
matching the static export fit-basis policy. The schema-2 `case.json` records
`body_source`, `mannequin`, `pose`, `cut_type`, `side`, `fit_basis`,
`authored_thigh_squish` and `effective_thigh_squish` (the latter is the bounded
input to geometry, not a measured displacement). Both meshes and this metadata
are bound by the input hashes. Schema-1 diagnostic inputs lack fit provenance
and must be regenerated. The generator rejects externally supplied mannequins
and dynamic poses; it does not claim to reproduce a host mesh or rig.

The completely specified reference experiment uses 12 real posed feet
(three bundled CC0 mannequins, HighHeel and SeatedCrossed, both sides):

```sh
mkdir -p qa
cargo run --locked --release -p reachin-geometry --example shoe_contact_inputs -- \
  --reference-suite qa/foot-inputs
cargo run --locked --release -p reachin-geometry --example shoe_contact_inputs -- \
  --fit-basis-suite qa/foot-fit-basis
blender --background --factory-startup --python-exit-code 1 \
  --python tools/shoe_contact_diagnostic.py -- \
  --reference-root qa/foot-inputs \
  --fixtures tools/fixtures/shoe_contact_reference_v1.json \
  --fit-basis-root qa/foot-fit-basis \
  --out qa/foot-reference-results
```

The 12 named feet retain the Pantyhose/PreviewShape fixture with zero thigh
squish. The separate three-case ThighHigh probe retains a welt to exercise the
geometry control: PreviewShape with 0 vs 0.65 and TargetNeutral with authored
0.65. The actual complete posed body and stocking OBJ hashes must match
between zero-preview and neutral, while both authored-preview meshes must
differ. Five inconsistent provenance controls must reject. This hash comparison
is a basis-selection guard, not a measurement of shoe contact or tissue
compression; it does not apply the shoe projection to the fit-basis probe.
The results are recorded in the isolated `fit_basis_report.json`. The native
reference replay writes `reference_summary.json` with observed bounded travel,
minimum signed vertical clearances, changed-vertex distances, and the explicitly checked control counts.
All 12 source hashes must remain unchanged, rejected geometry attempts must
not create candidates, and a mismatched input hash must fail before creating
its output directory. Both reports describe geometry only.

This is a replay of named authored nominal custom-last rectangles and
interference values; it does not search for a successful solution at run time.
The replay also verifies a separately provided liner mesh and rejects loose,
invalid, interfering, unsupported or mismatched-input-hash controls. Canonical
reference labels require matching declared mannequin, pose and side; coincident
seam copies cannot move outside the selected foot region. The reference parameters were selected in a development experiment and are not
independent retail shoe measurements.

For another input, explicitly select a static HighHeel/SeatedCrossed bundled
CC0 recipe and side. Author its desired `export.fit_basis` before generating
the diagnostic input (the legacy default is `preview_shape`):

```sh
cargo run --locked --release -p reachin-geometry --example shoe_contact_inputs -- \
  --recipe design.rsk.json --side left --out qa/input
blender --background --factory-startup --python-exit-code 1 \
  --python tools/shoe_contact_diagnostic.py -- --hash-input qa/input
```

Supply a separate JSON specification with `schema: 1`, `mode:
"nominal_custom_last"`, the exact `input_sha256` object returned above,
`panel_bounds_m: [xmin, xmax, zmin, zmax]` in foot-local metres, and
`authored_interference_m` (0.0001–0.0015). Bounds must be authored for the
selected foot and pose; the reference fixture is not a universal cavity.
Run Blender with `--input qa/input --spec panel.json --out qa/fit`.

For an explicitly authored independent inner panel, choose `mode:
"provided_liner"`, omit `authored_interference_m`, and provide
`liner_sha256` plus the command argument `--liner inner_panel.obj`.
The panel must be a nondegenerate, downward-facing local surface in the
same coordinate system. This path consumes the named file, and does not
derive it from a decorative upper or synthesize a lining thickness.

The coarse geometric projection uses the actual triangulated body/stocking
and liner, preserves coincident seam positions, and rejects unsupported
regions. Maximum inward travel is 3 mm; the local skin/liner vertical
clearances are 0.2/0.25 mm, checked again after seam propagation and face
projection (1 µm numerical tolerance), and the actual nearest
changed-vertex-to-triangle distance must be at least 0.2 mm for both. The
reference replay separately rejects insufficient positive and buried negative
skin-gap control values; these controls test the signed gate, not a physical fit. Residual liner intersections, any
new body contact or body intersection in affected triangles, face reversal,
and affected-edge length ratios outside 0.8–1.2 are rejected. Face projection
is bounded to 20 steps of 0.12 mm; a rejected attempt emits a report without
candidate geometry. The panel bounds describe the initial selection footprint;
neighboring cloth triangles and coincident seam copies can move beyond it, but
all moved vertices must remain on the selected foot with longitudinal s ≤ 0.14.
These are fixed-pose static checks. Cloth self-collision is not tested.
Vertex-distance minima are samples, not continuous triangle-to-triangle
clearance guarantees; unrelated pre-existing intersections outside the affected
area are not claimed resolved.

An accepted directory contains `report.json` (including input hashes,
exact vertex displacements, before/after geometric metrics and limitations),
`inner_last.obj`, and `candidate_stocking.obj`. The nominal interference is
an authored geometric design target, not a measured pressure, stiffness or
fabric response. No stress, force, friction, hysteresis, dynamic collision,
rest material strain, mass or calibrated physical pressure is inferred.
Production integration requires a separately authored physical shoe
cavity/last, cloth rest correspondence and a validated force/constraint
model. Do not apply these diagnostic positions in an export by default.
