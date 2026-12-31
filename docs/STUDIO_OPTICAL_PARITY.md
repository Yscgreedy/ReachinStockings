# Studio GPU 预览与 CPU 光学参考对照

[对照程序](../crates/reachin-gpu/examples/optical_parity.rs) · [CPU 光学参考](OPTICAL_REFERENCE.md) · [Optics V1](OPTICS_V1.md) · [光学诊断](../crates/reachin-gpu/src/renderer/optical_diagnostic.rs) · [单丝探针测试](../crates/reachin-gpu/src/renderer/filament_tests.rs) · [透射测试](../crates/reachin-gpu/src/renderer/transmission_tests.rs) · [实测工具](../tools/filament_reference.py)

本工具用同一份 [#60 冻结样本](../validation/asset-v1/black.rsk.json)（`sheer_20d_black`、`cc0_female_standard`、小腿角点 `1660`、512² 贴图像素 `(223, 405)`）分两层核对 Studio 生产 WGSL 与 [#62 CPU 参考](OPTICAL_REFERENCE.md)：

1. **第 1 层（线性材料探针）**：复用生产 [`stocking/lighting_brdf.wgsl`](../crates/reachin-gpu/src/shaders/stocking/lighting_brdf.wgsl) 的 `filament_budget` 与 `filament_lobe`。导出遮挡使用独立的 Optics V1 WGSL 实现（有效烘焙像素），不是 Studio 片元着色路径。CPU 与 compute shader 使用同一组 `f32` 方向向量，避免把后端三角函数误差混入材质对照。在线性空间内扫 14 组 × 357 个角度（`θ ∈ [-89°, 89°]`，步长 `0.5°`），不叠加灯光台、条灯增益、Charlie 绒光或色调映射。
2. **第 2 层（Studio 屏幕合成对照）**：复用 `capture_optical_diagnostic_pair`（关闭景深、辉光、飞丝、动态、配饰），在固定 `256×256` 小腿镜头下分别抓取基准、材料变化（`denier=40, oiliness=0.75`）与仅切换灯光（`fashion_softbox → high_key`）三组对照。

## 复现命令

```sh
# 仅 CPU 基准与负向注入检查（无 GPU 环境可独立运行）
cargo run --locked --release -p reachin-gpu --example optical_parity -- --cpu-only --out target/optical-parity-cpu

# 物理 GPU 完整对照（不加 --require-gpu 时允许软件适配器，无适配器则明确跳过）
cargo run --locked --release -p reachin-gpu --example optical_parity -- --require-gpu --out target/optical-parity-gpu

# 测试（首行强制物理 GPU；无显示设备场合可省略该环境变量）
REACHIN_REQUIRE_GPU_TESTS=1 cargo test --locked --release -p reachin-gpu --example optical_parity
cargo test --locked --release -p reachin-gpu --example optical_diagnostic
REACHIN_REQUIRE_GPU_TESTS=1 REACHIN_REQUIRE_TEST_GPU=1 cargo test --locked --release -p reachin-gpu --lib -- optical_diagnostic filament_angular_sweep hdr_beauty_filters_each_sheet_once
cargo test --locked --release -p reachin-textile --all-targets
```

输出目录包含：
- `linear_response.csv`：带样本标识的 14 组线性角度响应对照表（CPU 与 GPU 各列）。
- `parity_report.json`：样本版本、容差、适配器和 `hardware` 标志、每组最大误差、负向注入检查与第 2 层 ROI 统计。跳过 GPU 时最大 GPU 误差为 `null`，不是零。
- `01-baseline-softbox-{bare,stocking}.png`、`02-material-40d-gloss-{bare,stocking}.png`、`03-lighting-highkey-{bare,stocking}.png`（仅实际执行着色器时生成，软件适配器也可执行）。

## 容差与负向注入

| 项目 | 容差上限 | 说明 |
| --- | --- | --- |
| `v1_t`、`hole`、`yarn`、`reflected`、`residual` | `1e-6` | 沿用 #60 材料标量容差 |
| GPU `directional` | `5e-6` | 容纳 GPU `f32` 超越函数（如 `exp`）在陡峭高斯 `filament_lobe` 上的舍入误差及 `stocking/lighting_brdf.wgsl`（`0.39894228`）与 `optics.rs`（`0.398_942_3`）常数差 |
| `peak_deg`、`fwhm_deg` | `0.5°` | 允许一个扫描步长 |
| 正视遮挡 vs `alpha` | `1/255 + 1e-6` | 允许一次 8 位量化舍入 |

负向注入在运行后对 CPU 和适配器各自的输出做同源对照；未执行适配器时只检查 CPU。每项必须在对应字段触发比较器报错：
- **错误纤维方向**（用 `B` 轴对照 `T` 轴参考）：`directional max_abs_err = 4.680e-2`
- **重复乘透射**（`v1_t * (hole + yarn)`）：`v1_t max_abs_err = 2.502e-1`
- **重复施加拉伸**（对已烘焙拉伸的 V1 再次施加拉伸幂）：`v1_t max_abs_err = 2.260e-1`

## Apple M4 / Metal 历史实测结果

初稿 `f53ea647` 在 macOS arm64（`Apple M4`，`Metal` 后端，`IntegratedGpu`）由作者实测。以下数值不是修订版的硬件复验：
- **第 1 层**：14 组 × 357 角度全部通过，能量分量与 `v1_t` 均 `≤ 1.0e-6`，全局最大线性误差 `worst_linear_err = 1.287e-6`（出现于 `lighting_only_50deg_T_view` 的 `directional` 列）。
- **负向注入**：初稿报告 CPU 和 GPU 各 3 个失败标签，其中 GPU 的重复乘透射误用 CPU 曲线，不计作 GPU 证据。修订版改为对适配器读回曲线执行该对照。
- **第 2 层（`calf_center` 988/1024 像素在有袜/裸腿之间出现 RGB 差异，`background` 为 0/256；差异计数不等于直接的网格覆盖率）**：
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

- CI 日志明确记录着色器是否执行、使用的适配器及是否为物理 GPU。软件后端通过不等于物理 Vulkan、DirectX 12 或修订版 Metal 硬件通过。
- 样本为合成冻结配方，尚未做真实丝袜成对光学标定。

## Studio 线性背板观测（#100）

`optical_diagnostic --linear-backplate` 复用普通 Studio Shaded beauty：前、后袜面经生产 WGSL 对内置 HDR 缓冲合成，随后直接读取同一个 `scene_hdr`。它**不是**把输出目标改成 HDR 后选中的 raw probe；也不从 PNG 反推线性辐亮度。相机、姿态、实际袜网格和灯光在每组内固定。唯一的场景改动是把不透明层 RGB 换成统一背板；人体深度与主光阴影仍由正常 draw 写入，地板仍不写深度。关闭仅作用于不透明皮肤的 SSS。袜体自身着色、遮挡和背景采样保持正常。

先用 `optical_diagnostic` 的同一 capture JSON 格式明确相机、区域和灯光。例如固定黑袜的小腿与背景负对照：

```json
{
  "width": 129,
  "height": 127,
  "camera": {"target_m": [0.185, 0.25, 0], "yaw_rad": 0, "pitch_rad": 0, "distance_m": 0.45},
  "lighting": ["fashion_softbox"],
  "regions": [
    {"label": "calf_center", "x": 56, "y": 56, "width": 16, "height": 16},
    {"label": "background", "x": 4, "y": 4, "width": 8, "height": 8}
  ]
}
```

```sh
cargo run --locked --release -p reachin-gpu --example optical_diagnostic -- \
  --linear-backplate validation/asset-v1/black.rsk.json capture.json target/backplate-black
cargo test --locked -p reachin-gpu --example optical_diagnostic -- --nocapture
```

每盏灯存五个未色调映射的 `RGBA16Float` 原始帧（小端，逐行，无 padding）：裸黑 0、裸白 1、裸灰 0.18，以及有袜黑/白。所有像素先检查有限 RGB，裸帧逐像素检查背板码值；最后生成 `linear-backplate.json`，报告旁复制逐字节一致的 `authored-recipe.rsk.json` 作为输入身份，非渲染后的实际参数；解析默认值、采集覆写与实测读数分别标注。若中途出错，不生成完整报告。灰阶只是读回标尺，不是受灯的朗伯灰卡。ROI 含全部像素，`affected_rgb_pixels` 只是黑/白任一控制下相差超过阈值的像素数，不是覆盖率；`plate_response_slope_rgb` 是逐通道 `(有袜白均值−有袜黑均值)/(裸白均值−裸黑均值)`，保留超出 0–1 的读数。它受双面、散射、RGB 背景采样等合成影响，不是材料透射率。黑板响应也不等同镜面反射率。

自动对照检查小腿正例、无袜背景单位斜率、主粗糙度改变黑板有袜响应，以及关闭主镜面后保留 coat 的不变性。Windows Hosted 要求实际适配器；WARP 只算软件着色器验证，报告不会将其标为物理 GPU。未覆盖全角度、跨宿主照片一致性、实物校准或带皮肤颜色的实际视口视觉；不替代 v1 的 37 组冻结样片。未加 `--linear-backplate` 时仍走原显示诊断及其 v1 输出。
