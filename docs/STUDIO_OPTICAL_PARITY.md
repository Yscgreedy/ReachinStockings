# Studio GPU 预览与 CPU 光学参考对照

[对照程序](../crates/reachin-gpu/examples/optical_parity.rs) · [CPU 光学参考](OPTICAL_REFERENCE.md) · [Optics V1](OPTICS_V1.md) · [光学诊断](../crates/reachin-gpu/src/renderer/optical_diagnostic.rs) · [单丝探针测试](../crates/reachin-gpu/src/renderer/filament_tests.rs) · [透射测试](../crates/reachin-gpu/src/renderer/transmission_tests.rs) · [实测工具](../tools/filament_reference.py)

本工具用同一份 [#60 冻结样本](../validation/asset-v1/black.rsk.json)（`sheer_20d_black`、`cc0_female_standard`、小腿角点 `1660`、512² 贴图像素 `(223, 405)`）分两层核对 Studio 生产 WGSL 与 [#62 CPU 参考](OPTICAL_REFERENCE.md)：

1. **第 1 层（线性材料探针）**：直接将生产 [`stocking.wgsl`](../crates/reachin-gpu/src/shaders/stocking.wgsl) 中的 `filament_budget`、`filament_lobe` 与 Optics V1 公式编译进 compute shader，在无灯光台、无条灯增益、无 Charlie 绒光、无色调映射的线性空间内扫 14 组 × 357 个角度（`θ ∈ [-89°, 89°]`，步长 `0.5°`）。
2. **第 2 层（Studio 屏幕合成对照）**：复用 `capture_optical_diagnostic_pair`（关闭景深、辉光、飞丝、动态、配饰），在固定 `256×256` 小腿镜头下分别抓取基准、材料变化（`denier=40, oiliness=0.75`）与仅切换灯光（`fashion_softbox → high_key`）三组对照。

## 复现命令

```sh
# 仅 CPU 基准与负向注入检查（无 GPU 环境可独立运行）
cargo run --locked --release -p reachin-gpu --example optical_parity -- --cpu-only --out target/optical-parity-cpu

# 真实 GPU 完整对照（无适配器时显式跳过；加 --require-gpu 强制失败）
cargo run --locked --release -p reachin-gpu --example optical_parity -- --require-gpu --out target/optical-parity-gpu

# 测试（强制 GPU 后端）
REACHIN_REQUIRE_GPU_TESTS=1 cargo test --locked --release -p reachin-gpu --example optical_parity
cargo test --locked --release -p reachin-gpu --example optical_diagnostic
REACHIN_REQUIRE_GPU_TESTS=1 REACHIN_REQUIRE_TEST_GPU=1 cargo test --locked --release -p reachin-gpu --lib -- optical_diagnostic filament_angular_sweep hdr_beauty_filters_each_sheet_once
cargo test --locked --release -p reachin-textile --all-targets
```

输出目录包含：
- `linear_response.csv`：带样本标识的 14 组线性角度响应对照表（CPU 与 GPU 各列）。
- `parity_report.json`：样本版本、容差、适配器信息、每组最大误差、负向注入检查与第 2 层 ROI 统计。
- `01-baseline-softbox-{bare,stocking}.png`、`02-material-40d-gloss-{bare,stocking}.png`、`03-lighting-highkey-{bare,stocking}.png`（仅 GPU 实际运行时生成）。

## 容差与负向注入

| 项目 | 容差上限 | 说明 |
| --- | --- | --- |
| `v1_t`、`hole`、`yarn`、`reflected`、`residual` | `1e-6` | 沿用 #60 材料标量容差 |
| GPU `directional` | `5e-6` | 容纳 GPU `f32` 超越函数（`sin`/`cos`/`exp`）在陡峭高斯 `filament_lobe` 上的舍入误差及 `stocking.wgsl`（`0.39894228`）与 `optics.rs`（`0.398_942_3`）常数差 |
| `peak_deg`、`fwhm_deg` | `0.5°` | 允许一个扫描步长 |
| 正视遮挡 vs `alpha` | `1/255 + 1e-6` | 允许一次 8 位量化舍入 |

负向注入（必须在 CPU 与 GPU 两组上均触发比较器报错）：
- **错误纤维方向**（用 `B` 轴对照 `T` 轴参考）：`directional max_abs_err = 4.680e-2`
- **重复乘透射**（`v1_t * (hole + yarn)`）：`v1_t max_abs_err = 2.502e-1`
- **重复施加拉伸**（对已烘焙拉伸的 V1 再次施加拉伸幂）：`v1_t max_abs_err = 2.260e-1`

## Apple M4 / Metal 实测结果

在 macOS arm64（`Apple M4`，`Metal` 后端，`IntegratedGpu`）实测：
- **第 1 层**：14 组 × 357 角度全部通过，能量分量与 `v1_t` 均 `≤ 1.0e-6`，全局最大线性误差 `worst_linear_err = 1.287e-6`（出现于 `lighting_only_50deg_T_view` 的 `directional` 列）。
- **负向注入**：CPU 3/3、GPU 3/3 全部触发失败。
- **第 2 层（`calf_center` 988/1024 有效袜面像素，`background` 0/256 袜面像素）**：
  - `baseline_softbox`：`apparent_linear_ratio = [0.4638, 0.4444, 0.4535]`
  - `material_40d_gloss_softbox`（仅改材料）：`bare_max_code_delta = 0`，`luma_delta = -0.0156`，`apparent_linear_ratio = [0.4077, 0.3951, 0.4100]`
  - `lighting_only_highkey`（仅改灯光）：`bare_luma_delta = +0.2709`，`stocking_luma_delta = +0.1570`，`apparent_linear_ratio = [0.5125, 0.5099, 0.5280]`

## 屏幕合成与参考采样的差异说明

第 2 层的表观线性比值 `srgb_to_linear(stocking_roi) / srgb_to_linear(bare_roi)` 不会等于第 1 层 CPU 线性 `v1_t` 或 `hole + yarn`，因为 Studio 屏幕合成额外叠加了：
- 纱线染色、暖色偏移与磨砂背景透射；
- 多光源（key/fill/rim）、影棚 IBL、阴影与腿间 AO；
- 双竖条柔光箱增益与 `tension_luster`；
- 涂层（clearcoat）、Charlie 绒光、Kubelka-Munk 皮肤/织物互反射、SSS 透红与微闪；
- 预设曝光与 sRGB 色调映射。

## 未验证后端与限制

- **已本地实测**：Apple M4 / Metal。
- **未本地实测**：Vulkan、DirectX 12（由 CI 覆盖 CPU 基准；GPU 后端需在对应硬件单独复跑）。
- 样本为合成冻结配方，尚未做真实丝袜成对光学标定。
