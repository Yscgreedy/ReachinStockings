# 连续接触与子步保护实验记录（#292）

本文档是 [CONTINUOUS_CONTACT.md](CONTINUOUS_CONTACT.md) 中 `#292` 独立实验系列的索引与阶梯汇总。完整原文、数据表、哈希与复现命令已按阶段拆分为三个子文档，全部原始数值与限制声明逐字保留。

返回：[连续接触与子步检查](CONTINUOUS_CONTACT.md) · [局部动力学与摩擦回复](DYNAMICS.md) · [文档索引](README.md)

## 实验阶梯总览

| 阶段 | 子文档 | 核心模块（`crates/reachin-geometry/src/`） | 实验范围与边界 |
| :--- | :--- | :--- | :--- |
| 静态重采样 | [rim-and-handoff.md](continuous-contact/rim-and-handoff.md) | `dynamics/guarded/initial_resample.rs` | 仅静态；Athletic 0.15 mm 455→453 顶点、813→811 面通过 `CertifiedClear`；Standard 0.15 mm 与 Generic 0.6 mm 保持拒绝。 |
| 冻结源回放 | [rim-and-handoff.md](continuous-contact/rim-and-handoff.md) | `dynamics/guarded/frozen_replay.rs` | 仅运动学源跟随；`evaluate_motion` 固定使用绑定姿态的地面基准（非预览地面）；Ankle 达到 `flex=1.000`（0.8666665 s），Knee 最后通过状态为 0.3753907 s，后续步请求因 0.015 mm 边缘预算被拒绝。 |
| 目标约束交接 | [rim-and-handoff.md](continuous-contact/rim-and-handoff.md) | `dynamics/guarded/frozen_replay/kinematic_targets.rs` | 只读区分 `Pinned`（边缘与带外）与 `FreeReference`（内部自由参考），不施加力或移动节点。 |
| 原始动态审计 | [rim-and-handoff.md](continuous-contact/rim-and-handoff.md) | `dynamics/guarded.rs` | Generic 0.15 mm 运动审计（Stationary 2.0 s / Ankle 0.275264 s / Knee 0.259913 s / Crossed leg 0.316608 s）。 |
| 名义材料/质量交接 | [rim-and-handoff.md](continuous-contact/rim-and-handoff.md) | `envelope/resampled_rim/material_handoff.rs` | 由不可变中性源推导 `rho * sum(A0)` 守恒的名义面积与质量账本；不定义无应力参考管或实测纱线质量。 |
| C2 固定体惯性壳 | [inertial-shell-c2.md](continuous-contact/inertial-shell-c2.md) | `dynamics/guarded/frozen_replay/inertial_shell.rs` | 固定源与固定 pin，f64 Armijo L-BFGS 求解穿戴增量本构；`dt=1/60 s` 单步及 `1/60–1/240 s` 敏感性，双门禁（中面 + 1,812 面显式壳 CCD）全通过。 |
| C2.2 运动源惯性壳 | [inertial-shell-c2.md](continuous-contact/inertial-shell-c2.md) | `dynamics/guarded/frozen_replay/inertial_shell/moving_body.rs` | 短时原子事务（两步 `0.266666681→0.283333331 s`）+ 逆向速度矩阵；无接触力、无摩擦、无 VBD。 |
| C3a 静态端点势垒 | [contact-barrier-c3.md](continuous-contact/contact-barrier-c3.md) | `continuous_contact/endpoint_barrier.rs`、`dynamics/guarded/frozen_replay/endpoint_contact.rs` | 仅力/能量诊断，不推进时间；名义 `κ=20 N/m` 对数势垒与 17 组激活接触（含 4 组自由支撑）解析梯度验证。 |
| C3b 接触激活隐式 | [contact-barrier-c3.md](continuous-contact/contact-barrier-c3.md) | `dynamics/guarded/frozen_replay/inertial_shell/contact_active.rs` | 固定源、`κ=20/40 N/m`、`dt=1/15360, 1/7680, 1/3840 s` 零初速单步隐式证明；显式壳 #318 双门禁与原子回滚均独立复核。 |

## 共享不变量

- **opt-in 与默认隔离**：所有 `#292` 实验均为显式按需启用，不修改默认 `GuardedSolver::new`、常规动态求解器、静态导出、渲染管线或 C ABI。
- **通过才提交**：动态实验按各自门禁决定接受或拒绝；拒绝的候选不提交，不推进已接受状态的时间。
- **源身份与材料隔离**：`SourceIdentity` 仅绑定源人体、拓扑与图集，不代表材料参数等价；下游必须显式绑定不可变的名义材料/质量账本。
- **诚实边界**：全部实验均为工程可行性与数值一致性诊断，不包含摩擦、实测织物标定、整件耦合、宿主适配器验证或实时帧率承诺。

## 动态门禁按夹具区分

C2、C2.2 与 C3b 报告的动态步在完整中面线性 CCD 后，还须通过独立的显式内外表面及切口壁壳 CCD；所列 Athletic 夹具的显式壳有 1,812 个三角面（含 190 个切口壁面），不是所有 `#292` 路径的门禁。冻结回放与原始 `GuardedSolver` 运动审计各自保留原有的接触与独立检查，详见子文档；C3a 的显式壳检查是静态端点对照，不推进时间。

## 子文档路由

1. **[rim-and-handoff.md](continuous-contact/rim-and-handoff.md)**
   - Separate physical-rim resampling experiment (#292, static only)
   - Frozen physical rim: prescribed source pose replay (#292)
   - Source-driven pin/free target handoff (#292)
   - Original GuardedSolver motion audit
   - Nominal material/mass handoff (separate #292 reference)
2. **[inertial-shell-c2.md](continuous-contact/inertial-shell-c2.md)**
   - Fixed-body inertial shell experiment (#292, C2)
   - C2.2 · Moving-source inertial shell transaction (#292)
3. **[contact-barrier-c3.md](continuous-contact/contact-barrier-c3.md)**
   - Static endpoint contact barrier (#292 C3a, force diagnostic only)
   - C3b fixed-source contact-active implicit experiment (#292)

## 常用复现命令速查

各阶段的完整前置条件、负对照与输出判据见对应子文档；下列命令来自原文，未改动阈值或默认行为：

```bash
# 名义材料/质量交接（rim-and-handoff.md）
cargo +stable test --locked --release -p reachin-geometry --lib \
  envelope::resampled_rim::material_handoff::tests -- --include-ignored --show-output --test-threads=1

# C2.2 运动源惯性壳事务（inertial-shell-c2.md）
cargo +stable test --locked --release -p reachin-geometry --lib \
  inertial_shell::moving_body::tests -- --include-ignored --show-output --test-threads=1

# Guarded dynamics 完整发布审计（见 CONTINUOUS_CONTACT.md）
cargo test --locked --release -p reachin-geometry --lib dynamics::guarded -- --include-ignored --nocapture
```
