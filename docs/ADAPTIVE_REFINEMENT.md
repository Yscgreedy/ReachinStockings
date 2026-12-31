# 自适应渲染细分与固定预算对比（#113）

本文记录 #113 自适应渲染细分（错误场评估、2:1 Red-Green 一致性细分、固定三角形预算对比基准）以及 `reachin-cli adaptive-refinement` 子命令的设计契约、复现命令、实测数据与已知限制。文中数值来自本次实际运行记录。

## 目标与边界

- **关联任务**：Issue #113，基于上游配置契约（#109）、静态接触约束渲染面重建（#110）与属性/拓扑/接缝一致性审计（#111）。
- **核心边界**：
  - 仅作用于静态渲染网格快照，不修改物理模拟网格、配方默认值、C ABI 或宿主默认渲染管线。
  - 通过 `reachin-export::adaptive_refinement` 保持 `reachin-cli` 仅依赖 `reachin-core` / `reachin-textile` / `reachin-export` 的 CPU 边界，不引入 `wgpu` 或新外部依赖。
  - 导出时仍需在宿主/导出管线前按常规流程重建切线域（tangent domain）。
  - 静态接触重建（`--contact-reconstruct`）为显式可选步骤，运行时在静态工作副本上剥离 `squish_morph_deltas` 以满足 #110 契约。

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
- **2:1 渐变封闭与 Red-Green 过渡**：规划器强制任意物理相邻面的细分等级差 `max_physical_level_delta <= 1`，对仅有一条边被相邻高等级面剖分的粗面使用 Green 过渡分裂，保证流形性（`nonmanifold_edges == 0`）。
- **跨帧拓扑不变性**：`compare_fixed_budget` 在代表性姿势下验证蒙皮变形前后索引缓冲区、顶点数及接缝间隙一致性。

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

可选参数：`--recipe <path.rsk.json>`（与 `--preset` 互斥）、`--curvature-weight`、`--contact-weight`、`--strain-weight`、`--geometry-only`、`--body` / `--body-axes` / `--body-units`。输出目录 `--out` 必须为尚不存在的新目录，否则命令失败关闭；成功后写入：

- `<out>/comparison_report.json`（`FixedBudgetComparisonReport`）
- `<out>/error_map.json`（`AdaptiveErrorMap`）

## 实测固定预算对比（macOS release，`sheer_20d_black`）

输入：内置 `sheer_20d_black` 预设与默认 CC0 人台，`coarse_triangles = 5306`，`max_level = 2`，启用 `--contact-reconstruct`。

### 场景 A：`--budget 4x`（`target_triangles = 21224`，`uniform_level = 1`）

`used_contact_input = true`，`used_strain_input = true`，`green_transition_faces = 0`，`level_face_counts = [0, 5306, 0, 0]`。

| 变体 | 三角面数 | 间隙 RMS (mm) | 间隙 P95 (mm) | 法线均值误差 (°) | 穿透面 | 非流形边 | T-junction 代理 | 总耗时 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `coarse_1x` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0 | 0 | 0.00 |
| `uniform_linear` | 21224 | 4.2097 | 8.4066 | 12.813 | 0 | 0 | 48 | 1.38 |
| `uniform_contact_reconstruct` | 21224 | 4.2137 | 8.4336 | 12.854 | 0 | 0 | 48 | 62.99 |
| `adaptive_linear` | 21224 | 4.2097 | 8.4066 | 12.813 | 0 | 0 | 48 | 28.09 |
| `adaptive_contact_reconstruct` | 21224 | 4.2137 | 8.4336 | 12.854 | 0 | 0 | 48 | 89.63 |
| `adaptive_geometry_only` | 21224 | 4.2137 | 8.4336 | 12.854 | 0 | 0 | 48 | 90.40 |

### 场景 B：`--budget 16000`（`target_triangles = 16000`，`uniform_level = 0`）

由于均匀 1 级细分需要 `21224 > 16000` 三角面，均匀细分只能停留在 `5306` 面；自适应细分通过 `level_face_counts = [1914, 3392, 0, 0]` 与 `green_transition_faces = 516` 达到 `15998` 面（99.99% 预算利用率），`max_physical_level_delta = 1`，`skin_valid = true`，`seam_valid = true`，`max_seam_gap_mm = 0.0`。

| 变体 | 三角面数 | 间隙 RMS (mm) | 间隙 P95 (mm) | 法线均值误差 (°) | 穿透面 | 非流形边 | T-junction 代理 | 总耗时 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `coarse_1x` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0 | 0 | 0.00 |
| `uniform_linear` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0 | 0 | 0.09 |
| `uniform_contact_reconstruct` | 5306 | 4.1835 | 8.3672 | 12.749 | 0 | 0 | 0 | 0.17 |
| `adaptive_linear` | 15998 | 4.7065 | 9.0508 | 16.649 | 0 | 0 | 48 | 32.22 |
| `adaptive_contact_reconstruct` | 15998 | 4.7101 | 9.0550 | 16.680 | 0 | 0 | 48 | 71.08 |
| `adaptive_geometry_only` | 16000 | 4.7002 | 9.0550 | 16.598 | 0 | 0 | 48 | 62.23 |

跨帧拓扑检查（`Squat` / `HighHeel` 共 2 个姿势）：`all_indices_identical = true`，`all_vertex_counts_identical = true`，`all_seams_valid = true`，`max_seam_gap_mm = 0.0`。

#### `--budget 16000` 区域面数分布

| 分区 | `coarse_1x` 面数 | `adaptive_contact_reconstruct` 面数 | `adaptive_geometry_only` 面数 | 自适应间隙 RMS (mm) | 穿透面 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `toe_box` | 2204 | 8816 | 8655 | 5.4700 | 0 |
| `foot` | 926 | 2970 | 2836 | 5.0121 | 0 |
| `calf` | 642 | 1182 | 1100 | 1.6506 | 0 |
| `knee` | 484 | 982 | 1072 | 1.3884 | 0 |
| `ankle` | 332 | 765 | 871 | 3.1356 | 0 |
| `heel` | 330 | 689 | 760 | 1.8115 | 0 |
| `welt` | 278 | 470 | 564 | 1.7265 | 0 |
| `shaft` | 110 | 124 | 142 | 1.3840 | 0 |

注：由于 `toe_box` 区域本身的原始间隙和法线误差显著高于 `shaft`/`knee`/`calf`，在预算主要向 `toe_box`（4x 细分，8816 面）与 `foot` 倾斜时，全网格按面数加权的均值指标会更多反映足尖高误差面的占比。

## 已知限制

- **仅静态快照**：规划器与接触重建均针对单帧静态网格运行，未接入实时 GPU 自适应细分管线或连续动画自碰撞认证。
- **T-junction 代理邻近检测误报**：`attribute_consistency::audit_adaptive_mesh_quality` 使用 `T_JUNCTION_EPS = 1e-5` 的几何邻近检查。在 `Cc0FemaleStandard` 人台的极窄三角形（最小角约 `0.12°`）上，即使完全一致的 `uniform_linear` 1 级细分也会报告 `t_junction_count = 48`；该数值并非真实拓扑裂缝（物理边等级差始终 `<= 1` 且 `nonmanifold_edges == 0`）。
- **未在本地运行的宿主检查**：本次仅在 macOS CPU 环境完成 `reachin-cli` 集成测试、clippy 检查与 release 基准测量；未运行 GPU 渲染、Windows MSVC、Unreal Engine 或 Blender 5.3 宿主验收。
