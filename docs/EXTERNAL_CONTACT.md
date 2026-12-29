# 外部接触契约、双边静态求解与动态重放（#182）

本文档说明外部接触链路（`#243` / `#244` / `#245`）的模块边界、输入校验契约、双边静态可行解与动障碍连续接触重放接口。

所有距离与穿透指标均为纯几何间隙度量，**不**表示真实鞋内压力、穿着舒适度或生物力学接触力。

## 概述与模块边界

外部接触链路按职责拆分为三层，默认不介入旧的无障碍生成与导出路径：

| 阶段 | 层级 | 核心文件 | 职责 |
| --- | --- | --- | --- |
| `#243` | 输入契约与查询 | `crates/reachin-core/src/external_contact.rs`、`crates/reachin-core/src/external_contact/geometry.rs` | 版本化 `ExternalColliderSet`、刚体变换校验、表面语义校验、SDF 降级、点查询 `query_point` |
| `#244` | 双边静态可行解 | `crates/reachin-geometry/src/external_contact/static_solver.rs` | 基于 `inner_m`/`outer_m` 的双侧几何约束、面/边中段穿透检测、三通道报告、不可行时保留上一可行解 |
| `#245` | 动障碍快照与重放 | `crates/reachin-geometry/src/external_contact/dynamic_replay.rs` | 宿主障碍物快照序列、复用 `continuous_contact::certify` 的 `#141` 同时运动中段穿越门禁、移除与拓扑版本重置 |

端到端集成测试位于 `crates/reachin-geometry/tests/external_contact_integration.rs`，覆盖 `#243 -> #244 -> #245 -> 移除障碍` 完整生命周期。

## `#243` 输入契约

`reachin_core::external_contact` 统一采用右手系 Y-up、米制（`+X` 左、`+Z` 前）。验证入口为 `validate_collider_set`，版本号由 `EXTERNAL_CONTACT_SCHEMA_VERSION`（当前为 `1`）约束。

- **刚体变换校验**：`RigidTransform` 仅接受纯旋转（单位四元数或正交行列式为 `+1` 的 3×3/4×4 矩阵）与有限平移。非均匀缩放、剪切、反射、透视行及非有限数值均被拒绝。
- **表面类型（`ColliderSurface`）**：
  - `ClosedSolid`：闭合且定向一致的流形三角网格；支持 `expected_inward`。
  - `OpenSingleSided`：仅在 `valid_domain_bounds` 内有效的单侧接触面，需显式给出 `contact_normal_sign`（`+1.0` 或 `-1.0`）；越界查询返回 `SignedStatus::Unknown`。
  - `ThinSheet`：双侧薄片，显式指定 `half_thickness_m` 与 `valid_domain_bounds`，不推断全局内外。
  - `AnalyticPlane` / `AnalyticBox`：解析平面与局部轴对齐盒，支持可选有效域边界。
- **`ExteriorShellOnly` 显式拒绝**：不允许从鞋类外表面推断鞋衬内腔；传入 `ColliderSurface::ExteriorShellOnly` 时返回 `ExternalContactError::ExteriorShellOnlyRejected`。
- **无误差界 SDF 降级**：`SdfGrid` 若缺少 `error_bound_m`（`None`），验证阶段将其能力等级降级为 `ColliderCapability::DiagnosticOnly` 并记录 `missing_sdf_error_bound` 告警，后续约束求解器不得将其静默视为 `ConstraintGrade`。
- **名义夹具构造函数**：`from_nominal_shoe_panel` 将 `tools/fixtures/shoe_contact_reference_v1.json` 中的 12 块名义鞋板构造为 `OpenSingleSided` 碰撞体，不执行任何参数搜索。

## `#244` 双边静态可行解

`reachin_geometry::external_contact::static_solver::solve_bilateral_static` 在人体（`BodyObstacle`）与外部碰撞体（`ValidatedColliderSet`）之间求解织物中面位置。厚度偏移通过 `offsets_from_profile` 从 `ThicknessProfile`（如 `#172`/`#175` 的全毛圈样片 `ThicknessProfile::coupons(true)[3]`，`caliper_mm == 2.0`）和 `Policy` 构造得到。

- **双侧约束**：同时约束 `sock_to_skin`（不低于 `inner_m`）与 `sock_to_obstacle`（不低于 `outer_m`），不减薄织物厚度，不收缩人体表面。
- **面/边中段穿透检测**：除顶点查询外，报告包含内部穿透计数、穿透面积与溯源三角面索引（`provenance_triangles`），用于捕获细长薄片穿透面中段的情况。
- **三通道报告（`BilateralStaticReport`）**：
  - `sock_to_skin`：袜体中面到人体的间隙与穿透统计。
  - `sock_to_obstacle`：袜体中面到外部障碍物的间隙与未知覆盖率（`unknown_fraction`）。
  - `bare_skin_to_obstacle`：裸皮肤到外部障碍物的间隙统计。
- **可行性语义（`Feasibility`）**：
  - `Feasible`：三通道满足硬界且无未知覆盖、无翻转面。
  - `PreservedLastFeasible`：当空间过紧、存在 `DiagnosticOnly` 障碍或出现未知覆盖时，若调用方提供了 `last_feasible_positions`，原样保留上一可行解并返回原因。
  - `Infeasible`：无上一可行解可供保留时返回不可行诊断，绝不静默认证。
- **移除障碍恢复**：传入空的 `ExternalColliderSet::empty(t)` 时，求解器返回零位移、零迭代、与输入顶点逐字节一致的基线（`max_diff == 0.0`）。

## `#245` 动障碍快照与连续接触重放

`reachin_geometry::external_contact::dynamic_replay` 面向离线宿主快照序列，复用 `#251` 的 `reachin_geometry::continuous_contact::certify` 门禁（参见 [连续接触与子步检查](CONTINUOUS_CONTACT.md)）。

- **`#141` 同时运动中段穿越阻断**：`check_simultaneous_motion` 对袜体与所有活跃障碍物的线性扫掠同时送入连续接触认证。即使 `t=0` 与 `t=1` 端点均无穿透，只要中段发生穿越或无法证明分离，即返回非 `CertifiedClear` 并触发回滚，保留上一已验证状态。
- **2 秒屈膝/踝合成轨迹**：`build_knee_ankle_flex_scenario` 生成固定 2 s 屈膝/踝合成回放场景，支持指定帧步长、子步数与中途移除障碍时刻。
- **移除障碍与拓扑版本重置**：
  - 当障碍物从活跃变为失活（`active == false`）或消失时，不读取其陈旧变换，触发 `StepOutcome::TargetRemoved` 并将状态标记为 `FeasibilityStatus::ResetToBaseline`。
  - 当 `topology_revision` 发生变化时，触发 `StepOutcome::TopologyReset`，重置插值状态而不是跨拓扑插值。
  - 时间戳回退（`t_i < t_{i-1}`）直接返回 `DynamicReplayError::InvalidTimestampSequence`。

## 复跑验证命令

```sh
# 端到端集成测试（#243 -> #244 -> #245）
cargo test --locked -p reachin-geometry --test external_contact_integration

# 分层测试
cargo test --locked -p reachin-core external_contact
cargo test --locked -p reachin-geometry --test external_contact_static
cargo test --locked -p reachin-geometry --test external_contact_dynamic

# 文档与样片校验
python3 tools/check_hosiery_samples.py
```

## 已知限制与非声明

- **仅名义/合成夹具**：测试与示例仅使用 `tools/fixtures/shoe_contact_reference_v1.json` 的 12 块名义鞋板及合成几何体，不包含实测鞋楦扫描或人体压力分布。
- **不声明物理鞋内压力或舒适度**：`BilateralStaticReport` 中的间隙、面积与余量均为纯几何量，不表示真实接触压力、摩擦舒适度或穿脱力。
- **仅离线重放，不声明实时通用 CCD**：`dynamic_replay` 仅对预设离线快照与线性顶点轨迹进行保守认证，不提供实时通用连续碰撞检测，也不声明非线性动画的全局证书。
- **不涉及宿主或 GPU 验收**：本链路为纯 CPU 几何与契约实现，未执行 GPU 渲染、Windows MSVC 构建或 Blender 5.3 宿主验收。
