# 湿态数据契约、光学与力学参考（#234、#235、#238、#184）

[数据契约](../crates/reachin-core/src/wetness.rs) · [光学参考](../crates/reachin-textile/src/optics/wetness.rs) · [力学耦合](../crates/reachin-core/src/wetness_mechanics.rs) · [集成测试](../crates/reachin-textile/tests/all/wetness_integration.rs)

本文说明独立的 CPU 湿态参考链路。所有内置参数、样片与干燥轨迹均为**合成（`synthetic`）**输入，未经过实物标定，不得宣称为 `measured` 或用于预测真实穿着压/摩擦。

## 模块分层

| 任务 | 模块 | 职责 |
| --- | --- | --- |
| `#234` | `reachin_core::wetness` | 穿着实例级湿态数据契约、材料坐标采样、干燥轨迹与确定性会话 `WetnessSession` |
| `#235` | `reachin_textile::optics::wetness` | 能量守恒的四通道解耦 CPU 光学参考 `evaluate_wet_optics` |
| `#238` | `reachin_core::wetness_mechanics` | 基于 `ThicknessProfile` 与库仑摩擦的材料点两通道力学耦合 `WetMechanicsSession` |
| `#184` | `crates/reachin-textile/tests/all/wetness_integration.rs` | 端到端合成样片矩阵集成测试（光学与力学复用同一初始湿态定义和规定时间轴） |

该链路作为独立可选模块存在，不修改 `Product`、`Yarn`、`Recipe` 或 `ThicknessProfile` 资产定义。

## 单位、量纲隔离与来源

全部物理量使用 SI 单位：`m`、`N`、`Pa`、`kg`、`J`、`s`。

- **`artistic_wetness: Option<f64>`**：无量纲艺术控制量，范围 `[0.0, 1.0]`。**不会**与物理含水率静默互相换算。
- **`moisture_ratio_kg_per_kg: Option<f64>`**：物理含水率（`kg_water / kg_dry`，`>= 0.0`）。缺失时保持 `None`。
- **`SurfaceFilm`**：独立表面水膜，包含 `coverage: f64`（`[0.0, 1.0]`）和 `thickness_m: Option<f64>`（SI 米，`None` 表示未知，禁止捏造）。表面水膜**不等价于** Oil/Coat 层。
- **来源标签 `WetnessProvenance`**：`synthetic` / `derived` / `measured`。跨输入合并遵循保守原则：`synthetic > derived > measured`。采样合并实例及活动场来源；光学回执还合并干样片及响应表；力学回执还合并干厚度曲线、响应表及已接受步骤的来源。来源标签描述输入，不把模型预测标成实物测量。

空间场 `WetnessField`（`Dry` / `Uniform` / `AxialBand` / `LocalSpot` / `Grid`）均在姿态和拉伸无关的 `MaterialCoord { u, v, mirrored }` 上求值，圆周接缝 `u = 0.0 / 1.0` 支持周期连续（`WrapMode::Periodic`）。`WetnessSession` 仅允许时间单调非递减推进，`reset()` 可精确恢复初态、`current_time_s = 0.0` 与 `step_count = 0`。

## 光学四通道消融（#235）

`WetOpticsChannels` 独立控制四个正交开关：

1. `body_absorption`：内部湿态 `w` 对纱线本体 Beer 消光的调制。
2. `surface_film`：纱线表面水膜的第一表面 Fresnel 反射及透射衰减。
3. `pore_liquid`：开放孔隙中液膜对透射光线的衰减。
4. `fuzz_clumping`：湿态绒毛倒伏/并拢导致的反射减弱与等效粗糙度偏移。

`WetOpticalBudget` 的七项分量（`hole_direct`、`hole_through_film`、`yarn_through`、`surface_film_reflected`、`yarn_reflected`、`fuzz_reflected`、`residual`）全部有限且非负，逐 RGB 通道之和在误差内等于 `1.0`（CPU 参考的 `f64` 验收误差 ≤ 1e-9；各分量独立量化再以 `f32` 累加验收 ≤ 1e-6，并非 `f32` 求解器或 GPU 验收）。当 `wetness.is_dry()` 或 `WetOpticsChannels::none()` 时，数值结果退回本参考入口的干态基准，不代表生产渲染链路的干态对照。

## 力学两通道耦合（#238）

`WetMechanicsChannels` 独立控制两个开关：

1. `friction`：将内部湿态叠加至干态 `(dry_mu_static, dry_mu_kinetic)`，并乘以独立表面水膜润滑因子 `1.0 + coverage * (film_lubrication_factor - 1.0)`，全程强制 `0.0 <= mu_kinetic <= mu_static`。
2. `compression_recovery`：按 `softening_factor` 缩放压力节点、按 `hysteresis_retention_delta` 提高卸载保持度；关闭耦合或全程干态时，与 `thickness::Session` 保持一致；从湿态返回干态不会清除历史。

`WetMechanicsReceipt` 记录每步回执：`dry_mass_kg` 恒定、`thickness_m >= solid_thickness_m`、摩擦耗散 `friction_dissipation_j` 非负。`compression_net_work_j_m2` 是有符号的压缩控制净功，包含可能随卸载返还的弹性功；不估算不可逆压缩耗散，也不把湿度变化引起的模型曲线重放当作外部控制做功。`advance_drying` 在不施加新压缩控制时保留上一回执的滑移、残余、净功与摩擦耗散；下一次压缩控制回执按重映射后的当前卸载分支报告零载残余（不取历史最大值，也不宣称永久变形），`reset()` 恢复初态。累计结果溢出时拒绝该步，不推进时间，也不部分更新回执。

## 端到端合成样片矩阵（#184）

集成测试从同一初始湿态会话复制，光学与力学分别沿相同时间轴推进（`dry -> local wet spot -> saturated -> prescribed drying -> reset()`），驱动以下三类内置合成样片：

| 光学样片 (`DryCouponOptics`) | 力学样片 (`WetCouponKind`) | 来源 |
| --- | --- | --- |
| `thin_silk_20d` | `ThinSilk` | `synthetic` |
| `plain_cotton` | `PlainCotton` | `synthetic` |
| `terry_sole` | `TerrySole` | `synthetic` |

测试断言覆盖：

- 周期接缝连续性（`u = 0.0` vs `u = 1.0`，`u = -0.05` vs `u = 0.95`）与材料点拉伸不变性；
- 光学能量守恒（`|channel_sum - 1.0| <= 1e-6`）及分量非负；
- 摩擦耗散非负、压缩控制净功有限且能在弹性卸载中返还、`dry_mass_kg` 严格不变、`thickness_m >= solid_thickness_m` 与干燥期历史保留；
- `reset()` 后光学与力学精确恢复干态；
- 全程保持 `WetnessProvenance::Synthetic`，不宣称 `Measured`。

## 明确非目标与边界

- 不做通用流体仿真或自由液面求解。
- 不将湿态或 `SurfaceFilm` 等价为 Oil / Coat 材质层。
- 不包含实物湿态标定数据（由 `#19` 负责）。
- 力学会话持有自己的湿态会话。在另一会话上调用 `apply_external_field` 不会实时传入力学，也不会更新已累积的力学历史；外部场变更的联动不在这版范围。
- 尚未接入 Studio GPU 实时预览、`reachin-ffi` C ABI、Blender 或 UE 宿主导出。

## 复验命令

```sh
cargo test --locked -p reachin-core --test all -- wetness_contract:: wetness_mechanics::
cargo test --locked -p reachin-textile --test all -- wetness_optics:: wetness_integration::
```
