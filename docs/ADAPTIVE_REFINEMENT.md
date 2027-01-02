# 自适应渲染细分与固定预算对比（#113）

本文记录 #113 自适应渲染细分（错误场评估、2:1 Red-Green 一致性细分、固定三角形预算对比基准）以及 `reachin-cli adaptive-refinement` 子命令的设计契约、复现命令、实测数据与已知限制。下方数值为初版实际运行的历史对照，不代替修复后提交的验收回执。

## 目标与边界

- **关联任务**：Issue #113，基于上游配置契约（#109）、静态接触约束渲染面重建（#110）与属性/拓扑/接缝一致性审计（#111）。
- **核心边界**：
  - 仅作用于静态渲染网格快照，不修改物理模拟网格、配方默认值、C ABI 或宿主默认渲染管线。
  - 通过 `reachin-export::adaptive_refinement` 保持 `reachin-cli` 仅依赖 `reachin-core` / `reachin-textile` / `reachin-export` 的 CPU 边界，不引入 `wgpu` 或新外部依赖。
  - 导出时仍需在宿主/导出管线前按常规流程重建切线域（tangent domain）。
  - 仅在指定 `--contact-reconstruct` 时运行静态接触重建，并输出 `uniform_contact_reconstruct` 和 `adaptive_contact_reconstruct` 两个对照变体；`adaptive_geometry_only` 也仅在该标志开启时重建。默认只生成线性对照，从线性自适应结果做跨姿势检查。这个开关不控制细分评分使用的接触距离信号。

## 误差信号与区域优先级

错误场由 `reachin_geometry::adaptive_subdivision::AdaptiveErrorMap` 逐粗面计算，三个信号通道在各自 95 分位（`NORM_CLAMP = 2.0`，下限 `NORM_FLOOR = 1e-6`）处做鲁棒归一化：

1. **静息曲率（`curvature`）**：物理焊缝邻接面的二面角法线差异与顶点法线离散度之和。
2. **身体接触距离变化（`contact`）**：基于 `BodySurface::closest` 的三角面角点/质心间隙变化，及可选的 `contact_gap_m` 顶点抬升量。
3. **代表性姿势应变（`strain`）**：在 `Squat` 与 `HighHeel` 代表性姿势下计算的局部方向应变或边长/面积变化率。

默认权重（`AdaptiveMetricWeights::default()`）与纯几何模式（`--geometry-only`）：

| 模式 | `curvature` | `contact` | `strain` | `used_strain_input` |
| --- | ---: | ---: | ---: | --- |
| 默认 | `0.45` | `0.30` | `0.25` | `true`（有代表性姿势输入时） |
| `--geometry-only` | `0.60` | `0.40` | `0.00` | `false`（跳过姿势/应变输入） |

任一通道权重设为 `0.0` 即严格关闭该通道（避免 `0 * inf`）；全零权重合法且确定性地输出 0 级基准。负值、`NaN` 或无穷大权重在参数校验阶段失败关闭。

默认优先区域倍率（`AdaptivePriorityMultipliers::default()`）：

- `toe_transition`（足尖过渡区）：`1.85`
- `knee`（膝部）：`1.75`
- `ankle`（踝部）：`1.75`
- `cuff`（袜口）：`1.50`
- `default_zone`（默认区）：`1.00`

## 2:1 Red-Green 一致性细分

- **物理边焊缝邻接，图集索引域发射**：`PhysicalAdjacency` 在 `STYLE_WELD_TOLERANCE` 容差下的焊缝位置域建立邻接关系，使 UV 接缝两侧副本互为邻居并获得一致的边细分等级；而发射出的新顶点与三角形仍保留在原始 UV 图集索引域内，避免跨接缝 T 形裂缝且不焊接 UV。
- **2:1 渐变封闭与 Red-Green 过渡**：规划器强制任意物理相邻面的细分等级差 `max_physical_level_delta <= 1`，对仅有一条边被相邻高等级面剖分的粗面使用 Green 过渡分裂；网格质量仍以实际审计为准。
- **固定细分方案跨姿势检查**：`compare_fixed_budget` 比较代表性姿势蒙皮前后的索引缓冲区、顶点数与接缝间隙，不验证每帧独立重新规划仍会得到相同拓扑。

## 复现命令

```sh
cargo build --locked --release -p reachin-cli

# 4x 预算（5306 -> 21224 三角面）
./target/release/reachin-cli adaptive-refinement \
  --preset sheer_20d_black \
  --budget 4x \
  --max-level 2 \
  --contact-reconstruct \
  --out /path/to/new-dir-4x

# 自定义固定预算 16000 三角面（展示 Red/Green 过渡面）
./target/release/reachin-cli adaptive-refinement \
  --preset sheer_20d_black \
  --budget 16000 \
  --max-level 2 \
  --contact-reconstruct \
  --out /path/to/new-dir-16000
```

可选参数：`--recipe <path.rsk.json>`（与 `--preset` 互斥）、`--curvature-weight`、`--contact-weight`、`--strain-weight`、`--geometry-only`、`--body` / `--body-axes` / `--body-units`。输出路径 `--out` 必须尚不存在。并发使用同一路径时，只有一次运行可取得该目录；已存在的路径和报告文件均不会被覆盖。失败后的清理仅尝试移除本次创建的报告和空目录；若清理失败，错误会提示可能留有部分输出。成功后写入：

- `<out>/comparison_report.json`（`FixedBudgetComparisonReport`）
- `<out>/error_map.json`（`AdaptiveErrorMap`）

## 可选：输出线性对照 OBJ

```sh
./target/release/reachin-cli adaptive-refinement \
  --preset sheer_20d_black --geometry-only --budget 4x --max-level 2 \
  --write-linear-objs --out /path/to/new-linear-comparison
```

默认仍只写两份 JSON。新增开关限制为内置 Standard、人台 Relaxed 且无附加姿势控制、闭趾长筒袜、沿用现有 preview-shape 基准、无配饰/展示场景/生产导出预算覆盖、最多两级；不能与`--contact-reconstruct` 同用。保留已有基准的静态源网格（包括原配方已烘入的贴合与压缩），不重算曲率、不移动源表面。

输出 `coarse_source.obj`、`uniform_linear.obj` 和 `adaptive_linear.obj`（右手系 Y-up，米，静态 LOD0）。对每个 OBJ 按实际三角面顺序提供 `linear_obj_receipt.json`，其二进制可精确表示的重心分子与公共分母绑定到同一粗面，面编号为从零开始的 OBJ 面序。回执记录各 OBJ、规范化配方和两份报告的 SHA-256，以及请求预算和真实面数是否相同；**同一上限不等于同一实际面数**。发布前要求通过已有拓扑、退化、焊缝和静态属性审计，并检查各粗面覆盖、内部边配对、有向边界以及实际位置与 UV 的来源；不能证明则不创建目标目录。输出使用与现有报告一致的无覆盖保留和失败清理规则。

OBJ 仅含位置、UV、顶点法线和三角索引；未输出切线、骨架/权重、应变、物理网格或材质。该入口用于实际资产的几何分配、渲染负控和区域级比较；不证明体表接触安全、曲率恢复或宿主视觉改善。

## 报告指标的口径

- 间隙 RMS/P95 使用有效袜体三角面质心到最近身体表面的**绝对距离**，每面一票；它不是对拟合目标、物理厚度或轮廓的误差。穿透列统计与身体表面发生三角形相交的面，不是连续碰撞认证。
- `estimated_bytes` 是细分规划自身的估算，不代表整个基准进程的内存峰值。`total_ms` 为规划、应用和接触重建的分项之和，不包含全部审计、I/O 或 CLI 墙钟耗时。
- `seam_witnesses_checked` 是预期接缝组中非代表条目参与核验的数量；为零时不代表存在接缝且已验证通过。

### 同一粗网格位置的额外对照（`variants[].common_source`）

旧质心列会受输出三角面数的空间分布影响：同一片平面在足尖多切几刀，整网格每面一票的均值也能变。本列对所有变体固定在同一源三角面及其三个重心坐标（`(16,20,61)/97` 的循环排列）采样，每个点按源三角面面积的三分之一加权。通过细分 provenance 找到每个点所在的实际输出面，在实际三维位置（含可选重建）上测量。

- `body_distance_rms_mm`：到同一身体三角面网格的无符号最近距离 RMS。共面线性细分几何不变，此值应与粗面一致（除顶点浮点舍入）。
- `source_displacement_rms_mm`：距同一粗面重心坐标位置的实际位移 RMS。它测的是重建造成多少几何改动，不是贴合误差。
- `body_normal_mean_deg` 对比实际输出面的几何法线与最近身体面的几何法线。若 1 nm 距离内的最近面法线互相冲突，或输出面法线退化，则不计入法线均值。
- `negative_local_side_fraction` 是可判定点中相对最近面法线朝负侧的**源面积权重**比例。法线冲突、法线投影绝对值不超过 1 nm，或距离与所选最近面相差不超过 1 nm 的近邻面得出不同符号判定时，该点不参与符号统计；近邻面的法线仍一致时，可以独立计入法线均值。没有可判定点时，相应指标为 `null`。同时给出各指标有效点数与占源总面积的比例。法线均值和负侧比例以各自有效覆盖为条件，覆盖变化本身可改变均值，不能直接解释为几何质量改善；无符号距离和源位置位移仍覆盖全部固定探针且不依赖符号判定。此局部符号不判断开口/非流形身体的内外，也不代替三角面相交、全表面穿透或连续碰撞检查。

这个静态稀疏诊断不生成图像，不是轮廓、曲率收敛、目标间隙或物理校准，也不让不同实际面数变成同面数。每个报告自带预算与实际面数，应先确认实际面数再比较；原有构建时间列仍不含这些审计。

## 历史固定预算对比（初版 macOS release，`sheer_20d_black`）

输入：内置 `sheer_20d_black` 预设与默认 CC0 人台，`coarse_triangles = 5306`，`max_level = 2`，启用 `--contact-reconstruct`。表格仅保留初版预算、误差与耗时供对照；初版未执行的粗网格质量审计及自参照接缝检查不构成有效证据，修复结果请按上方命令重测。

### 场景 A：`--budget 4x`（`target_triangles = 21224`，`uniform_level = 1`）

`assign_levels` 使用按 `error / 4^level` 排序的确定性 `BinaryHeap` 分配预算，并单独校验封闭后实际面数；排序分数不包含封闭成本。初版回执中 `used_contact_input = true`，`used_strain_input = true`，`level_face_counts = [2280, 2544, 482, 0]`，`green_transition_faces = 726`，`max_physical_level_delta = 1`，预算利用率 `100.00%`。

| 变体 | 三角面数 | 间隙 RMS (mm) | 间隙 P95 (mm) | 法线均值误差 (°) | 穿透面 | 构建计时 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `coarse_1x` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0.00 |
| `uniform_linear` | 21224 | 4.2097 | 8.4066 | 12.813 | 0 | 1.38 |
| `uniform_contact_reconstruct` | 21224 | 4.2137 | 8.4336 | 12.854 | 0 | 63.45 |
| `adaptive_linear` | 21224 | 4.8583 | 8.4784 | 23.398 | 0 | 27.20 |
| `adaptive_contact_reconstruct` | 21224 | 4.8606 | 8.4789 | 23.414 | 0 | 69.36 |
| `adaptive_geometry_only` | 21223 | 4.7865 | 8.3418 | 24.240 | 0 | 68.41 |

#### `--budget 4x` 区域面数与误差对比（`uniform_contact_reconstruct` vs `adaptive_contact_reconstruct`）

| 分区 | 均匀面数 | 自适应面数 | 均匀间隙 RMS (mm) | 自适应间隙 RMS (mm) | 均匀法线误差 (°) | 自适应法线误差 (°) | 穿透面 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `toe_box` | 8816 | 14822 | 5.4700 | 5.3149 | 26.464 | 31.034 | 0 |
| `foot` | 3704 | 3022 | 4.8035 | 4.7127 | 7.447 | 9.941 | 0 |
| `calf` | 2568 | 910 | 1.5506 | 1.7079 | 1.071 | 1.818 | 0 |
| `knee` | 1936 | 782 | 1.3914 | 1.3832 | 0.149 | 0.142 | 0 |
| `ankle` | 1328 | 660 | 2.5524 | 3.5768 | 2.035 | 4.516 | 0 |
| `heel` | 1320 | 538 | 1.9379 | 1.7726 | 3.849 | 3.244 | 0 |
| `welt` | 1112 | 378 | 1.6970 | 1.7244 | 0.963 | 1.123 | 0 |
| `shaft` | 440 | 112 | 1.3908 | 1.3846 | 0.093 | 0.068 | 0 |

### 场景 B：`--budget 16000`（`target_triangles = 16000`，`uniform_level = 0`）

由于均匀 1 级细分需要 `21224 > 16000` 三角面，均匀细分只能停留在 `5306` 面；自适应细分通过 `level_face_counts = [2640, 2499, 167, 0]` 与 `green_transition_faces = 547` 精确达到 `16000` 面（100.00% 预算利用率），`max_physical_level_delta = 1`。

| 变体 | 三角面数 | 间隙 RMS (mm) | 间隙 P95 (mm) | 法线均值误差 (°) | 穿透面 | 构建计时 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `coarse_1x` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0.00 |
| `uniform_linear` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0.09 |
| `uniform_contact_reconstruct` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0.16 |
| `adaptive_linear` | 16000 | 4.8480 | 8.6561 | 23.282 | 0 | 26.23 |
| `adaptive_contact_reconstruct` | 16000 | 4.8506 | 8.6561 | 23.300 | 0 | 58.67 |
| `adaptive_geometry_only` | 15999 | 4.8851 | 8.7486 | 24.456 | 0 | 57.03 |

跨帧检查使用 `Squat` / `HighHeel` 两个姿势；接缝与拓扑审计以重测回执为准。

#### `--budget 16000` 区域面数分布（`uniform_contact_reconstruct` vs `adaptive_contact_reconstruct`）

| 分区 | `coarse_1x` / 均匀面数 | `adaptive_contact_reconstruct` 面数 | 均匀间隙 RMS (mm) | 自适应间隙 RMS (mm) | 穿透面 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `toe_box` | 2204 | 10657 | 5.4304 | 5.3512 | 0 |
| `foot` | 926 | 2450 | 4.7745 | 4.8726 | 0 |
| `calf` | 642 | 800 | 1.5316 | 1.6952 | 0 |
| `knee` | 484 | 636 | 1.3830 | 1.3820 | 0 |
| `ankle` | 332 | 576 | 2.5198 | 3.4862 | 0 |
| `heel` | 330 | 451 | 1.9147 | 1.8024 | 0 |
| `welt` | 278 | 320 | 1.6950 | 1.6970 | 0 |
| `shaft` | 110 | 110 | 1.3848 | 1.3848 | 0 |

注：由于 `toe_box` 区域本身的原始间隙和法线误差显著高于 `shaft`/`knee`/`calf`，在预算主要向 `toe_box`（4x：`14822` 面；16000：`10657` 面）与 `foot` 倾斜时，全网格按面数加权的均值指标会更多反映足尖高误差面的占比。分区域看，4x 下 `toe_box`（`5.4700 -> 5.3149 mm`）、`foot`（`4.8035 -> 4.7127 mm`）与 `heel`（`1.9379 -> 1.7726 mm`）间隙 RMS 均下降，平整区域（`knee` / `shaft`）以低面数保持 `~1.38 mm` 误差和 `< 0.15°` 法线误差。

## 已知限制

- **仅静态快照**：规划器与接触重建均针对单帧静态网格运行，未接入实时 GPU 自适应细分管线或连续动画自碰撞认证。
- **T-junction 检查口径**：`attribute_consistency::audit_adaptive_mesh_quality` 仅在开放边界边（`incidence == 1`）与边界顶点间执行 T-junction 邻近检查，避免把内置人台上极窄的合法内部三角形误报为裂缝；此项是开放边界几何诊断，不是连续无碰撞认证。
- **未在本地运行的宿主检查**：本次仅在 macOS CPU 环境完成 `reachin-cli` 集成测试、clippy 检查与 release 基准测量；未运行 GPU 渲染、Windows MSVC、Unreal Engine 或 Blender 5.3 宿主验收。
