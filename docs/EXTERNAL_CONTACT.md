# 外部接触双边静态求解与动态重放（#182 / #244 / #245）

本文档说明从草稿 `#393 @ c56a115955799e4817f2f7265fdb955eb2032f55` 继承并修复后的 `#244` 双边静态求解器、`#245` 离线动障碍连续接触重放及其 CLI 入口。

`#243` 版本化外部碰撞物输入契约与 `external-contact-query` CLI 已通过 `#476` 独立合入主线，详见 [版本化外部碰撞物输入与诊断 API](EXTERNAL_CONTACT_INPUT.md)。原草稿 `#393` 已因输入契约与静态／重放入口分别由 `#476`、`#480` 交付而关闭，仍保留为历史来源；不代表已完成实物校准或通用实时接触。

报告距离、间隙和候选受影响面积的几何诊断；未测项不等于零。这些量**不**表示真实鞋内压力、穿着舒适度或生物力学接触力。

## 模块边界与文件拆分

外部接触求解与重放默认不介入旧的无障碍生成、默认导出、C ABI 或 Studio/GPU 路径：

| 阶段 | 核心文件 | 职责 |
| --- | --- | --- |
| `#244` 静态双边求解 | `crates/reachin-geometry/src/external_contact/static_solver.rs`、`crates/reachin-geometry/src/external_contact/static_solver/queries.rs` | 双侧硬厚度约束、保守整层几何检查、闭合人体网格认证、翻转/坍塌面拒绝、三通道报告 |
| `#245` 动态快照与重放 | `crates/reachin-geometry/src/external_contact/dynamic_replay.rs`、`metrics.rs`、`scenarios.rs` | 宿主快照序列、刚体变换与重复 ID 校验、复用 `continuous_contact::certify` 的 `#141` 连续接触门禁、候选接触诊断、认证后的移除重置 |
| CLI 门面与子命令 | `crates/reachin-export/src/external_contact.rs`、`crates/reachin-cli/src/external_contact_eval.rs` | 严格输入/工作量预算、`external-contact-static` 与 `external-contact-replay` 确定性 JSON 收据 |

## 相比原 `#393` 草稿的缺陷修复与认证边界

### `#244` 双边静态求解（`solve_bilateral_static`）

- **翻转/坍塌面严格拒绝**：求解后同时检查反向面（参考与求解法线点积 `<= 0`）与坍塌/退化/非有限面积面；若 `material_budget.flipped_faces > 0`，绝不返回 `Feasibility::Feasible`，而是 fail-closed 返回 `Infeasible` 或 `PreservedLastFeasible`。
- **整片占用厚度的保守证书**：将每个面的内、外端点组成保守凸包，不用有限重心采样或只看中面/外面。平面、凸盒容量以及有效范围检查全部六个端点；禁入盒用投影分离轴排除整个凸包，厚薄片须找到足以证明半厚度间隙的分离下界；无法证明即拒绝，可能保守地产生误拒。闭合人体先做壳体认证与点内外检查，再排除凸包与壳体相交。
- **数值边界**：静态证书只支持有界的世界/碰撞物局部坐标及平移（每轴 ±100 m），与连续接触域一致；认证容差必须在 `(0, 1e-5] m`，默认 1 μm。拒绝超域或不可表达的厚度，不把调用者放宽的收敛容差作为硬厚度豁免。
- **拒绝不可信的厚度映射与回退**：拒绝切向或相消法线、翻转或退化的层。调用方给出的上次位置只有通过当前场景的厚度、固定点、面朝向与碰撞检查，才报告 `PreservedLastFeasible`；否则原样返回输入基线与 `Infeasible`。通道诊断对应返回几何，不把尝试失败的位移变成输出。
- **`DiagnosticOnly` 拒绝与兼容**：对齐 `#476` 契约，`OpenSingleSided`（含 `from_nominal_shoe_panel`）、`ClosedSolid` 及任意携带 `SdfGrid` 的碰撞物均拒绝认证为 `Feasible`，同时继续输出三通道诊断数据。
- **保留硬厚度与空集基线**：空 `ExternalColliderSet` 返回零位移且逐字节不变的输入顶点；空间过紧时绝不减薄织物或缩脚。

### `#245` 动态重放（`run_external_contact_replay`）

- **输入严格校验**：校验 `ObstacleMotion::Rigid` 变换的有限性、单位四元数及右手正交旋转矩阵；拒绝空/空白及同帧重复 `collider_id`、重复顶点索引和退化三角形。
- **`piece_id` 无冲突分配**：`check_simultaneous_motion` 顺延分配唯一 `piece_id`，消除原草稿中回退分支可能碰撞的问题。
- **连续轨迹及版本边界**：同一版本的障碍必须保持顶点数量、三角面顺序/连接和表面类别；新增、改版、移除均为离散事件，新快照按静态端点处理，不推断未观测运动。同一段使用相邻端点中较大的厚度半径，接触时间下界按整段帧间进度归一化，不是子步局部时间。
- **认证实际应用的路径**：启用移除重置时只认证 `prev_sock -> baseline_sock_vertices`，否则认证请求目标。即使没有外部障碍，也做袜体自身的连续接触检查；未获证书时回滚。
- **指标是诊断而非精确穿透或滑移**：无分离证据的三角对将下界记为零并单独计数；穿透面积字段是可能接触的整片面面积，不是裁剪后的真实交叠面积；`slip_m` 是激活袜片的绝对位移，不是相对切向滑移。裸肤至障碍只有点样本，CLI 将未测面积写为 `null`。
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

两个入口均实施严格 JSON 字段检查（`deny_unknown_fields`）、`schema_version == 1`、8 MiB 输入限制及网格、帧、子步、全候选对与几何查询预算（保守最坏情形上限，超限稀疏网格也会拒绝。静态人体壳体认证、重放单子步各最多 100 万候选对，累计最多 2000 万组配额；不是运行时长保证），不修改输入文件，出错时非零退出且**不输出任何 stdout**。重放 JSON 收据省略墙钟耗时（`step_cost_us`），保证重复执行字节级确定性。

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
- **静态证书拒绝不是无解证明**：投影求解不是全局优化；保守凸包或厚度数值检查不能证明间隙时，可拒绝一个实际可行的目标。
- **仅离线重放，不声明实时通用 CCD**，仅覆盖端点线性轨迹。
- **入口证据是 CPU 几何与 CLI**：[#480](https://github.com/Yscgreedy/ReachinStockings/pull/480) 的相同候选树在 [Linux](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53252496045/job/164912934148) 和 [Windows](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53252496033/job/164912865573) 执行相关命名测试。同期 Hosted GPU/Blender 是既有回归门禁，不证明新外部接触入口已接入 Studio、UE 或 Blender。
