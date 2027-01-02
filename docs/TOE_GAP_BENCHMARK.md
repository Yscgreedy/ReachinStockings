# 多姿态与多 LOD 足尖分区间隙、穿透与轮廓基准（#118B）

在 [#118A 前足间隙基线](TOE_GAP_QA.md) 的基础上，建立覆盖多内置人台、多 LOD、多静态姿态与足部局部解剖分区的只读几何回归基准与轮廓切片输出。

本基准仅对既有生成网格做只读几何观测与回归筛查，不修改默认袜体求解器、材质参数、LOD 预算或 C ABI。所有数值门限均为**未标定工程代理（uncalibrated engineering proxies）**，不代表实物贴合度、皮肤接触压力或织物张力标定（实物标定见 `#19`）。本阶段作为 `Part of #118` 落地，**不关闭 `#118`**。

## 范围与设计契约

- **100% 向后兼容 `#118A`**：`toe_gap_inputs <new-output-dir> [--contact]` 保持原有扁平目录与 `schema: 1` 全局轴向包络清单；`tools/toe_gap_diagnostic.py` 完整保留 `schema: 1` 行为与全部 8 项既有单测。
- **多姿态同源蒙皮快照**：通过可选参数 `--poses <neutral|all|csv>`（支持 `neutral`、`a_pose`、`seated`、`seated_crossed`、`high_heel`）对单次生成的 `body_preview` 与 `lod0`/`lod1`/`lod2` 使用同一套 `evaluate_pose` 骨架调色板执行线性混合蒙皮（`neutral` 保持未蒙皮原始休息态，与 `#118A` 逐字节一致）。
- **消费 `#117A` 局部足部坐标系（`schema: 2`）**：调用 `foot_frame::diagnose_neutral_feet` 获取左右足独立局部坐标系 `(lateral, up, forward)`、过渡区 `transition_candidate` 与远端峰见证 `distal_peak_candidates`，在保留 `left_forefoot`/`right_forefoot` 历史波段的同时，输出每侧 7 个定向足部局部分区：
  - `cut_ring`（角色 `cut_ring`）：围绕包覆过渡截面 `s_cut` 的环带（全周无面法向限制）。
  - `toe_peak`（角色 `contact_expected`）：`s >= s_split` 且局部面法向朝前（`n_local · forward >= 0.45`）的远端趾尖区。
  - `toe_dorsal`（角色 `contact_expected`）：`s >= s_cut` 且局部面法向朝上（`n_local · up >= 0.45`）的趾背区。
  - `toe_plantar`（角色 `contact_expected`）：`s >= s_cut` 且局部面法向朝下（`n_local · (-up) >= 0.45`）的趾底区。
  - `toe_medial_margin`（角色 `contact_expected`）：内侧（拇趾侧，`u < u_mid` 且 `n_local · (-lateral) >= 0.45`）边缘区。
  - `toe_lateral_margin`（角色 `contact_expected`）：外侧（小趾侧，`u > u_mid` 且 `n_local · lateral >= 0.45`）边缘区。
  - `inter_toe_span`（角色 `span_suspension_allowed`，`span_suspension_allowed: true`）：相邻 `#117A` 远端峰见证之间的趾间沟廊道。针织袜体在趾间沟上方允许悬空桥接（不按 `contact_expected` 贴合距离惩罚），同时通过 `span_bridge_metrics` 沿峰间弦测量袜面相对弦线的局部高度差（`min_stocking_vs_chord_up_mm`），以显式识别“未穿透但塌陷进趾间沟”的失效模式。
- **姿态下局部坐标传递与法向投影**：姿态快照使用 `BALL_L` / `BALL_R` 刚体变换传递局部足部坐标（在 `a_pose`/`seated`/`seated_crossed` 中与 `FOOT_*` 等价；在 `high_heel` 脚掌背屈场景下准确跟随反旋趾段）。法向扇区先在右手世界空间求面法向再投影到 `(lateral, up, forward)`，避免右足 `lateral ≈ -X` 反射翻转外法向符号。
- **`Generic` 人台显式回退（绝不臆测解剖）**：`Generic` 缺乏可靠的 `#117A` 远端过渡证据（`fallback = UnsupportedDistalTransition`, `confidence = 0.0`）。`schema: 2` 保留其部分足部框架用于历史 `left_forefoot`/`right_forefoot` 观测与轮廓图渲染，但将全部 14 个局部分区显式标为 `kind: "unsupported"`、`unsupported_reason: "UnsupportedDistalTransition"`，样本数为 `0`、统计量均为 `null`，不伪造解剖读数。
- **确定性独立 SVG 轮廓与截面叠加（`--svg-dir <new-dir>`）**：为每侧有效足部框架生成 2×2 面板独立 SVG（俯视轮廓、侧视轮廓、横截面 `s_cut`/`s_distal` 切片与矢状截面 `u_sagittal` 切片），对比人台（蓝）与袜体（橙）壳体轮廓；目录或文件已存在时 fail-closed 拒绝覆写。

## 复现命令

在具备 Rust 工具链与 Python 3 标准库环境的仓库根目录中，使用全新 `/tmp/` 目录执行（切勿提交临时输出）：

```sh
# 1. 创建尚不存在的父目录，再编译并导出 baseline 与 --contact 快照（schema: 2）
mkdir /tmp/reachin-118b
CARGO_BUILD_JOBS=2 cargo build --locked --release -p reachin-geometry --example toe_gap_inputs
./target/release/examples/toe_gap_inputs /tmp/reachin-118b/v2-baseline --schema-v2 --poses all
./target/release/examples/toe_gap_inputs /tmp/reachin-118b/v2-contact --contact --schema-v2 --poses all

# 2. 单例详细诊断 + 独立 SVG 轮廓切片
python3 tools/toe_gap_diagnostic.py \
  --body /tmp/reachin-118b/v2-baseline/standard/high_heel/body.obj \
  --stocking /tmp/reachin-118b/v2-baseline/standard/high_heel/stocking-lod0.obj \
  --regions /tmp/reachin-118b/v2-baseline/standard/high_heel/regions.json \
  --samples 512 --near-mm 2 \
  --svg-dir /tmp/reachin-118b/svg-standard-high-heel \
  --output /tmp/reachin-118b/standard-high-heel-lod0.json

# 3. 运行全量 3 人台 × 3 LOD × 5 姿态套件（45 组/模式，512 样本/分区）
python3 tools/toe_gap_suite.py \
  --input-dir /tmp/reachin-118b/v2-baseline \
  --samples 512 --near-mm 2 \
  --svg-dir /tmp/reachin-118b/svgs-baseline \
  --output-json /tmp/reachin-118b/suite-baseline.json \
  --output-md /tmp/reachin-118b/suite-baseline.md

python3 tools/toe_gap_suite.py \
  --input-dir /tmp/reachin-118b/v2-contact \
  --samples 512 --near-mm 2 \
  --svg-dir /tmp/reachin-118b/svgs-contact \
  --baseline-json /tmp/reachin-118b/suite-baseline.json \
  --output-json /tmp/reachin-118b/suite-contact.json \
  --output-md /tmp/reachin-118b/suite-contact.md

# 4. 运行合成几何、旋转不变性、负对照、SVG 与套件单测
python3 -m unittest discover -s tools -p 'test_toe_gap_*.py' -v
```

## 未标定工程代理门限说明（物理标定见 `#19`）

`tools/toe_gap_suite.py` 将门限显式分为**硬性 fail-closed 回归门禁**与**参考贴合代理目标**两层，并在 JSON 与 Markdown 报告中逐项写出：

| 类别 | 指标 | 阈值 | 说明（均非实物标定） |
| --- | --- | ---: | --- |
| 硬门禁（失败退出码 `2`） | 输入文件完整性与清单校验 | 全部必需文件存在 | 空/重复/未支持的清单维度、快照身份或侧别不符、双侧分区缺失、必需文件缺失或输出路径已存在均拒绝 |
| 硬门禁（失败退出码 `1`） | 正向有符号穿透样本 `inside` | `0` 样本 | 任意有效分区出现负有符号穿透即 fail-closed |
| 硬门禁（失败退出码 `1`） | 最小有符号正向距离 | `>= -0.10 mm` | 对应 `#119` 最小安全间隙工程代理，非压力或厚度标定 |
| 硬门禁（失败退出码 `1`） | `inter_toe_span` 峰间弦最低相对高度 | `>= -4.0 mm` | 每条声明峰间弦必须取得全部 5 个袜面站点；缺证据不视为通过，同时筛查未穿透的桥接塌陷 |
| 硬门禁（失败退出码 `1`） | `contact_expected` 极端膨胀 `p50` | `<= 18.0 mm` | 捕获包络异常膨胀回归 |
| 硬门禁（失败退出码 `1`） | 闭合人台正向分类率 | `>= 95.0%` | 人台必须满足带朝向的闭合边拓扑检查且有正向符号证据；开放、非流形或缺样本不得通过。袜腰开放造成的反向符号未知仍只作诊断 |
| 硬门禁（失败退出码 `1`） | 预期双侧支持人台（`standard`/`athletic`） | 全部局部分区非空且无意外回退 | 两侧坐标系必须声明与人台类型一致的回退状态和有效置信度（Standard/Athletic：无回退且 `0 < confidence <= 1`；Generic：`UnsupportedDistalTransition` 且 `confidence = 0`）；两侧 2 个历史波段 + 14 个局部分区必须齐备；有效分区有双向样本（趾间沟无人体表面时允许反向为空，仍须正向符号及全部袜面桥接站点），`Generic` 的 14 个局部回退明确记为 `unsupported_fallback` |
| 参考代理目标（`--fail-on-proxy-targets` 可选启用） | `contact_expected` `p50` / `p95` / `cut_ring` `p50` | `<= 3.0` / `<= 6.0` / `<= 4.0 mm` | 供 `#119`/`#121` 迭代跟踪的工程代理目标；当前基线普遍在 `3.4–7.2 mm`，实际物理验收待 `#19` |

> `--baseline-json` 仅按人台、姿态、LOD 和分区名附加未验证的差值，不能证明两次输入或参数相同，也不参与门禁。

## 实测结果（Linux CPU VM，512 样本 / 分区，2 mm 邻近阈值）

以下是覆盖门禁收紧前保留的原始实测，由本分支编译的 `--release` `toe_gap_inputs` 与 `tools/toe_gap_suite.py` 在当前主机实际生成（共 `90` 组网格对、`522,240` 个面积分层正向采样点、`60` 张 LOD0 独立轮廓 SVG）。

### 汇总概览

| 运行模式 | 覆盖范围 | 硬门禁通过 | 正向 `inside` 穿透样本 | 正向样本分类统计 | 反向 `body_to_stocking` 符号 | 全局最小有符号间隙 (mm) | `contact_expected` `p50` 范围 (mm) | 最低趾间桥接相对弦高 (mm) | `Generic` 回退用例 |
| --- | --- | ---: | ---: | --- | --- | ---: | --- | ---: | ---: |
| `baseline` | 3 人台 × 3 LOD × 5 姿态 | `45 / 45` | `0` | `outside: 261,120` | `unknown_topology: 261,120`（开放腰口） | `+0.1124` | `3.42 – 7.24` | `+7.99` | `15 / 15` |
| `--contact` | 3 人台 × 3 LOD × 5 姿态 | `45 / 45` | `0` | `outside: 261,118`, `unknown_ray_boundary: 2` | `unknown_topology: 261,120`（开放腰口） | `+0.1342` | `3.01 – 6.27` | `+7.52` | `15 / 15` |

> 说明：`--contact` 全部 `261,120` 个正向样本中的 `2` 个 `unknown_ray_boundary` 均出现在 `athletic` LOD2 `left_forefoot`（`neutral` 与 `a_pose` 各 1 个，`511 outside + 1 unknown_ray_boundary`），与 `docs/TOE_CONTACT_3D.md` 记录的既有观测一致。`Generic` 在 `--contact` 下与 `baseline` 在全部姿态与 LOD 上保持 **OBJ SHA-256 逐字节一致**。

### 1. 中立姿态跨人台与跨 LOD 历史前足波段（`left_forefoot` / `right_forefoot`，mm）

| Body | LOD | Baseline L p50 / p95 | Baseline R p50 / p95 | `--contact` L p50 / p95 | `--contact` R p50 / p95 | 反向 L p50 (Base → Contact) | 前伸差 L / R (Base → Contact) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `standard` | 0 | 5.505 / 9.757 | 5.526 / 9.988 | 4.871 / 9.262 | 4.946 / 8.682 | 6.766 → 5.973 | 4.089 / 4.092 → 3.680 / 4.090 |
| `standard` | 1 | 4.924 / 9.629 | 4.801 / 8.206 | 4.396 / 9.306 | 4.460 / 7.483 | 6.062 → 5.406 | 4.089 / 4.092 → 3.680 / 4.090 |
| `standard` | 2 | 4.641 / 9.434 | 4.865 / 8.206 | 4.224 / 9.143 | 4.460 / 7.565 | 5.930 → 5.391 | 4.089 / 4.092 → 3.680 / 4.090 |
| `generic` | 0 | 5.330 / 9.403 | 5.274 / 9.600 | 5.330 / 9.403 | 5.274 / 9.600 | 6.503 → 6.503 | 4.026 / 4.002 → 4.026 / 4.002 |
| `generic` | 1 | 4.722 / 8.830 | 4.312 / 8.307 | 4.722 / 8.830 | 4.312 / 8.307 | 5.595 → 5.595 | 4.026 / 4.026 → 4.026 / 4.026 |
| `generic` | 2 | 4.332 / 8.862 | 4.083 / 8.229 | 4.332 / 8.862 | 4.083 / 8.229 | 5.563 → 5.563 | 4.026 / 4.026 → 4.026 / 4.026 |
| `athletic` | 0 | 5.433 / 9.934 | 5.472 / 9.675 | 4.830 / 9.039 | 4.824 / 8.689 | 6.736 → 5.839 | 4.089 / 4.090 → 3.678 / 4.090 |
| `athletic` | 1 | 5.359 / 9.741 | 4.712 / 7.908 | 4.575 / 9.038 | 4.269 / 7.220 | 6.120 → 5.435 | 4.089 / 4.328 → 3.678 / 4.090 |
| `athletic` | 2 | 4.930 / 9.707 | 4.703 / 7.908 | 4.518 / 9.319 | 4.269 / 7.220 | 5.946 → 5.435 | 4.089 / 4.323 → 3.678 / 4.090 |

### 2. 多姿态 LOD0 前足波段对比（3 人台 × 5 姿态，`Baseline → --contact`，mm）

| Body | Pose | Left p50 / p95 | Left near@2mm | Right p50 / p95 | 最小有符号间隙 L/R (mm) | `inside` |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `standard` | `neutral` | 5.50 / 9.76 → 4.87 / 9.26 | 5.1% → 9.0% | 5.53 / 9.99 → 4.95 / 8.68 | 0.634 → 0.178 | 0 |
| `standard` | `a_pose` | 5.50 / 9.76 → 4.87 / 9.26 | 5.1% → 9.0% | 5.53 / 9.99 → 4.95 / 8.68 | 0.634 → 0.178 | 0 |
| `standard` | `seated` | 5.43 / 9.90 → 4.79 / 9.21 | 6.4% → 7.8% | 5.44 / 9.86 → 4.77 / 8.59 | 0.409 → 0.326 | 0 |
| `standard` | `seated_crossed` | 5.43 / 9.90 → 4.79 / 9.21 | 6.4% → 7.8% | 5.44 / 9.86 → 4.77 / 8.59 | 0.409 → 0.326 | 0 |
| `standard` | `high_heel` | 5.42 / 9.65 → 4.80 / 9.00 | 4.5% → 8.2% | 5.57 / 9.60 → 4.86 / 8.59 | 0.535 → 0.426 | 0 |
| `generic` | `neutral` / `a_pose` | 5.33 / 9.40 → 5.33 / 9.40 | 4.3% → 4.3% | 5.27 / 9.60 → 5.27 / 9.60 | 0.507 → 0.507 | 0 |
| `generic` | `seated` / `seated_crossed` | 5.19 / 9.25 → 5.19 / 9.25 | 5.1% → 5.1% | 5.24 / 9.81 → 5.24 / 9.81 | 0.627 → 0.627 | 0 |
| `generic` | `high_heel` | 5.19 / 9.30 → 5.19 / 9.30 | 5.5% → 5.5% | 5.12 / 9.32 → 5.12 / 9.32 | 0.463 → 0.463 | 0 |
| `athletic` | `neutral` / `a_pose` | 5.43 / 9.93 → 4.83 / 9.04 | 4.9% → 8.0% | 5.47 / 9.67 → 4.82 / 8.69 | 0.481 → 0.266 | 0 |
| `athletic` | `seated` / `seated_crossed` | 5.65 / 9.89 → 4.83 / 9.02 | 5.3% → 9.4% | 5.41 / 9.71 → 4.64 / 8.76 | 0.375 → 0.463 | 0 |
| `athletic` | `high_heel` | 5.51 / 9.84 → 4.77 / 8.81 | 5.3% → 8.2% | 5.50 / 9.49 → 4.78 / 8.66 | 0.375 → 0.480 | 0 |

### 3. 足部局部定向分区细目（LOD0，`standard` 与 `athletic` 左足，`Baseline → --contact`，mm）

| Body | Pose | Subregion | Role | 候选袜面数 | p50 (mm) | p95 (mm) | Near@2mm | 最小有符号间隙 (mm) | 桥接相对弦高 (mm) |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `standard` | `neutral` | `cut_ring` | `cut_ring` | 305 | 4.48 → 4.45 | 7.79 → 7.66 | 3.9% → 3.9% | 1.434 → 1.434 | — |
| `standard` | `neutral` | `toe_peak` | `contact_expected` | 356 | 4.18 → 3.44 | 7.37 → 6.46 | 9.0% → 22.3% | 0.112 → 0.203 | — |
| `standard` | `neutral` | `toe_dorsal` | `contact_expected` | 311 | 7.12 → 6.26 | 10.64 → 9.80 | 0.6% → 1.2% | 0.674 → 0.298 | — |
| `standard` | `neutral` | `toe_plantar` | `contact_expected` | 336 | 4.85 → 3.98 | 8.02 → 7.25 | 8.2% → 18.8% | 0.513 → 0.518 | — |
| `standard` | `neutral` | `toe_medial_margin` | `contact_expected` | 90 | 4.87 → 4.09 | 7.29 → 5.46 | 7.8% → 9.4% | 0.490 → 0.190 | — |
| `standard` | `neutral` | `toe_lateral_margin` | `contact_expected` | 143 | 4.15 → 3.69 | 7.54 → 6.86 | 2.3% → 10.7% | 1.430 → 0.619 | — |
| `standard` | `neutral` | `inter_toe_span` | `span_suspension_allowed` | 109 | 7.44 → 6.89 | 10.30 → 9.73 | 2.3% → 7.0% | 1.765 → 1.196 | +8.81 → +8.12 |
| `standard` | `high_heel` | `cut_ring` | `cut_ring` | 334 | 4.34 → 4.20 | 7.56 → 7.22 | 10.4% → 10.9% | 1.019 → 1.019 | — |
| `standard` | `high_heel` | `toe_peak` | `contact_expected` | 356 | 4.18 → 3.44 | 7.37 → 6.46 | 9.0% → 22.3% | 0.112 → 0.203 | — |
| `standard` | `high_heel` | `toe_dorsal` | `contact_expected` | 328 | 7.10 → 6.23 | 10.58 → 9.76 | 1.0% → 1.2% | 0.674 → 0.298 | — |
| `standard` | `high_heel` | `toe_plantar` | `contact_expected` | 321 | 4.79 → 3.96 | 8.03 → 7.20 | 8.6% → 18.6% | 0.668 → 0.364 | — |
| `standard` | `high_heel` | `toe_medial_margin` | `contact_expected` | 91 | 4.92 → 4.04 | 7.27 → 5.45 | 8.4% → 9.8% | 0.490 → 0.206 | — |
| `standard` | `high_heel` | `toe_lateral_margin` | `contact_expected` | 143 | 4.17 → 3.73 | 7.46 → 7.09 | 2.0% → 11.1% | 1.444 → 0.458 | — |
| `standard` | `high_heel` | `inter_toe_span` | `span_suspension_allowed` | 109 | 7.33 → 6.91 | 10.24 → 9.66 | 2.1% → 7.0% | 1.765 → 1.196 | +8.81 → +8.12 |
| `athletic` | `neutral` | `toe_peak` | `contact_expected` | 353 | 4.34 → 3.41 | 7.42 → 6.61 | 10.4% → 19.3% | 0.318 → 0.318 | — |
| `athletic` | `neutral` | `toe_dorsal` | `contact_expected` | 307 | 7.24 → 6.13 | 10.68 → 9.59 | 0.4% → 1.6% | 0.691 → 0.691 | — |
| `athletic` | `neutral` | `toe_plantar` | `contact_expected` | 337 | 4.74 → 4.22 | 7.99 → 7.22 | 7.8% → 14.3% | 0.697 → 0.517 | — |
| `athletic` | `neutral` | `inter_toe_span` | `span_suspension_allowed` | 106 | 7.38 → 6.61 | 10.34 → 9.58 | 2.3% → 5.7% | 1.757 → 1.194 | +8.72 → +7.95 |
| `athletic` | `high_heel` | `cut_ring` | `cut_ring` | 336 | 4.24 → 4.12 | 7.43 → 7.16 | 11.3% → 12.1% | 1.041 → 1.041 | — |
| `athletic` | `high_heel` | `toe_dorsal` | `contact_expected` | 324 | 7.04 → 5.91 | 10.44 → 9.51 | 0.6% → 1.4% | 0.691 → 0.691 | — |

关键结构性观测：

1. **姿态不变性与高跟局部形变**：在 `a_pose`、`seated` 与 `seated_crossed` 中，`BALL_*` 相对 `FOOT_*` 无额外旋转，足尖整体呈刚体运动，7 个足部局部分区读数与 `neutral` 一致（`f32` 蒙皮舍入差 `<= 0.001 mm`）；而在 `high_heel` 中，`FOOT_*` 与 `BALL_*` 的反旋使跖趾弯折带 `cut_ring` 发生真实线性混合蒙皮形变（`standard` 左足 `cut_ring` 最小有符号间隙由 `1.434 mm` 降至 `1.019 mm`，仍保持无穿透）。
2. **`toe_dorsal` 为当前主要剩余空鼓**：`--contact` 将 `toe_peak`（`4.18 → 3.44 mm`，`near@2mm` `9.0% → 22.3%`）与 `toe_plantar`（`4.85 → 3.98 mm`，`8.2% → 18.8%`）显著收紧，但 `toe_dorsal` 仍保留 `6.26 mm` 中位数间隙（`p95 = 9.80 mm`），为后续 `#119`/`#121` 的重点观测目标。
3. **跨 LOD 保持有效覆盖**：在最粗的 `LOD2` 上，`standard`/`athletic` 全部 14 个局部分区仍保留充足采样面（如 `standard` 左足 `LOD2`：`toe_peak` 209 面、`toe_dorsal` 74 面、`toe_plantar` 160 面、`cut_ring` 44 面、`inter_toe_span` 62 面、`toe_medial_margin` 22 面、`toe_lateral_margin` 73 面）。

## 局限与未运行验证边界

- **本地未运行项**：本记录在 Linux CPU 虚拟环境中完成，**未本地运行 GPU 渲染、Windows MSVC 构建或 Blender 5.3 宿主验收**。
- **未标定几何代理**：所有距离、邻近率与桥接相对弦高均属纯几何观测，未包含实物织物张力、厚度压缩、皮肤软组织顺应性或鞋衬交互（物理标定见 `#19`）。
- **开放壳体与离散采样边界**：连裤袜腰口天然开放，因此反向 `body_to_stocking` 无法证明内外符号（诚实输出 `unknown_topology`）；面积分层离散采样与三射线奇偶校验不能替代连续碰撞检测（CCD）或全局无自交证明。
- **`Generic` 人台与外部人台**：`Generic` 因缺少远端趾裂过渡证据而保持显式 `UnsupportedDistalTransition` 回退；本基准覆盖内置三套 CC0 人台，尚未纳入自定义外部 MetaHuman/扫描体验收。


## #119 同源面配对诊断（单独输出，不参与门禁）

同一分区在拟合前后可能选择不同的三角面，面积变化也会重排分层采样。原 `suite-*.json` 的 P50/P95 描述各自分区的距离分布；即使输入来源一致，差值也不等于同一面点的位移。对两份由同一生产器保序生成的 schema 2 快照，另行执行：

```sh
python3 tools/toe_gap_paired.py \
  --baseline-dir /tmp/reachin-118b/v2-baseline \
  --contact-dir /tmp/reachin-118b/v2-contact \
  --baseline-receipt /tmp/reachin-118b/suite-baseline.json \
  --contact-receipt /tmp/reachin-118b/suite-contact.json \
  --poses neutral,high_heel --lods 1,2 --regions right_toe_peak --samples 4096 \
  --output /tmp/reachin-118b/paired-toe-peak.json
```

报告为独立的 `reachin.toe-gap-paired-diagnostic.v1`，保留两份 #118 原分区读数，同时提供两个固定面选样对照：整个 baseline 选区，以及 baseline/contact 选区交集。两个对照均按 baseline 面积冻结面序号与重心权重，以同一人体曲面的无符号距离比较两种姿态快照输出。列出增/退面序号、共同面积覆盖比例、分位数变化及逐点距离差。0.001 mm 只用于近/远/持平的诊断分箱，不是物理容差。

要求两套清单/区域定义除路由一致、人体/配方字节相同，且两份 #118 收据逐用例的 OBJ/区域 SHA 匹配。配对还要求顶点数及有序面角点索引完全一致。任何缺证据、共同面为空或固定面退化均拒绝；不会覆盖现有输出。仅限已支持的 Standard/Athletic 和局部区域，不以 Generic 回退冒充材料地址。相同序号与权重不证明任意两份资产的材料身份；只在可信同生产器保序约定下解释。维持 #118 原始统计、报告契约和硬门限；不视为穿透、实物贴合、逐姿态重求解或宿主验收。
