# 外部接触双边静态求解与动态重放（#182 / #244 / #245）

本文档说明从草稿 `#393 @ c56a115955799e4817f2f7265fdb955eb2032f55` 继承并修复后的 `#244` 双边静态求解器、`#245` 离线动障碍连续接触重放及其 CLI 入口。

`#243` 版本化外部碰撞物输入契约与 `external-contact-query` CLI 已通过 `#476` 独立合入主线，详见 [版本化外部碰撞物输入与诊断 API](EXTERNAL_CONTACT_INPUT.md)。原草稿 `#393` 保持不变以保留历史来源。

所有距离、间隙与穿透面积均为纯几何度量，**不**表示真实鞋内压力、穿着舒适度或生物力学接触力。

## 模块边界与文件拆分

外部接触求解与重放默认不介入旧的无障碍生成、默认导出、C ABI 或 Studio/GPU 路径：

| 阶段 | 核心文件 | 职责 |
| --- | --- | --- |
| `#244` 静态双边求解 | `crates/reachin-geometry/src/external_contact/static_solver.rs`、`crates/reachin-geometry/src/external_contact/static_solver/queries.rs` | 双侧硬厚度约束、精确几何检查、闭合人体网格认证、翻转/坍塌面拒绝、三通道报告 |
| `#245` 动态快照与重放 | `crates/reachin-geometry/src/external_contact/dynamic_replay.rs`、`metrics.rs`、`scenarios.rs` | 宿主快照序列、刚体变换与重复 ID 校验、复用 `continuous_contact::certify` 的 `#141` 连续接触门禁、精确三角-三角指标、认证后的移除重置 |
| CLI 门面与子命令 | `crates/reachin-export/src/external_contact.rs`、`crates/reachin-cli/src/external_contact_eval.rs` | 严格输入/工作量预算、`external-contact-static` 与 `external-contact-replay` 确定性 JSON 收据 |

## 相比原 `#393` 草稿的缺陷修复与认证边界

### `#244` 双边静态求解（`solve_bilateral_static`）

- **翻转/坍塌面严格拒绝**：求解后同时检查反向面（参考与求解法线点积 `<= 0`）与坍塌/退化/非有限面积面；若 `material_budget.flipped_faces > 0`，绝不返回 `Feasibility::Feasible`，而是 fail-closed 返回 `Infeasible` 或 `PreservedLastFeasible`。
- **零有限采样安全认证**：不再将有限重心采样点作为安全证书。
  - `AnalyticPlane`：平面距离在三角形上仿射线性，顶点处精确。
  - `AnalyticBox { interior_allowed: true }`：凸盒内部，顶点全在盒内即精确；投影方向正确指向盒内。
  - `AnalyticBox { interior_allowed: false }`：使用 13 轴 Akenine–Möller SAT 与厚度棱边 slab 测试，捕获仅切入边/面中段或厚度层的盒穿透。
  - `ThinSheet`：使用 `continuous_contact::closest_triangles` 计算精确三角-三角距离（对照 `half_thickness_m` 与 `min(inner_m, outer_m) + half_thickness_m`）并检查 `[inner, outer]` 厚度棱边穿透。
  - `BodyObstacle::Mesh`：先经 `continuous_contact::certify` 认证为连通、闭合、朝外、单扇且无自交的流形壳体，再用定向立体角判定内外、用 `closest_triangles` 检查内面穿插；开放、反向或自交人体网格直接拒绝且保持零位移。
- **`DiagnosticOnly` 拒绝与兼容**：对齐 `#476` 契约，`OpenSingleSided`（含 `from_nominal_shoe_panel`）、`ClosedSolid` 及任意携带 `SdfGrid` 的碰撞物均拒绝认证为 `Feasible`，同时继续输出三通道诊断数据。
- **保留硬厚度与空集基线**：空 `ExternalColliderSet` 返回零位移且逐字节不变的输入顶点；空间过紧时绝不减薄织物或缩脚。

### `#245` 动态重放（`run_external_contact_replay`）

- **输入严格校验**：校验 `ObstacleMotion::Rigid` 变换的有限性、单位四元数及右手正交旋转矩阵；拒绝空/空白及同帧重复 `collider_id`、重复顶点索引和退化三角形。
- **`piece_id` 无冲突分配**：`check_simultaneous_motion` 顺延分配唯一 `piece_id`，消除原草稿中回退分支可能碰撞的问题。
- **精确三角-三角重放指标**：`metrics.rs` 对所有 `(sock_tri, obs_tri)` 调用 `continuous_contact::closest_triangles`，消除仅靠顶点最小距离和单重心面积统计的盲区。
- **目标移除基线重置认证**：移除某一障碍物且 `restore_baseline_on_target_removal == true` 时，若仍有其他活跃障碍物，必须先通过 `check_simultaneous_motion` 认证 `prev_sock -> baseline_sock_vertices` 扫掠轨迹无碰撞，否则 fail-closed 回滚至 `prev_sock`。
- **连续接触负控**：保留 `#141` 同时运动中段穿越阻断、双侧开放薄面穿越阻断、拓扑版本变更重置与时间戳倒退拒绝。

## 实际 CLI 入口

- 双边静态求解：

```sh
cargo run --locked -p reachin-cli -- external-contact-static --input request.json
```

- 离线动态重放：

```sh
cargo run --locked -p reachin-cli -- external-contact-replay --input request.json
```

两个入口均实施严格 JSON 字段检查（`deny_unknown_fields`）、`schema_version == 1`、8 MiB 输入限制及网格/帧/子步/三角对预算，不修改输入文件，出错时非零退出且**不输出任何 stdout**。重放 JSON 收据省略墙钟耗时（`step_cost_us`），保证重复执行字节级确定性。

## 复跑验证命令

```sh
# #244 / #245 / #182 分组几何集成测试
cargo test --locked -p reachin-geometry --test all external_contact_

# CLI 端到端进程测试（含 #243 查询及新增 static/replay）
cargo test --locked -p reachin-cli --test all external_contact_

# 样品与映射检查
python3 tools/check_hosiery_samples.py
python3 tools/check_openpbr_mapping_catalog.py
```

## 已知限制与非声明

- **仅名义/合成夹具**：测试仅使用 `tools/fixtures/shoe_contact_reference_v1.json` 12 块名义鞋板及合成几何体，不包含实测鞋楦扫描或人体压力分布。
- **不声明物理鞋内压力、舒适度或真实材料标定（`#19`）**。
- **仅离线重放，不声明实时通用 CCD**，仅覆盖端点线性轨迹。
- **纯 CPU 范围**：未运行 GPU 渲染、Windows MSVC 构建或 Blender 5.3 宿主验收。
