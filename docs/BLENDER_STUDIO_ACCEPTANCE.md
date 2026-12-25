# Blender 与 Studio 分层对照验收（#67）

[主控脚本](../tools/compare_blender_studio.py) · [Blender 工作脚本](../tools/blender_compare_worker.py) · [单元测试](../tools/test_compare_blender_studio.py) · [固定场景夹具](../validation/comparison-v1/scene.json) · [展示场景规范](DISPLAY_SCENE.md) · [Studio GPU/CPU 对照](STUDIO_OPTICAL_PARITY.md) · [CPU 光学参考](OPTICAL_REFERENCE.md)

本验收建立了一套可复跑的三栏、三层对照流程，用于对比：
1. **Legacy GLB**（`import_blender.py` + Blender Cycles `AgX`）
2. **Native Plugin**（`reachin_stockings` 通过 C ABI `libreachin_ffi` 直接生成 + Blender Cycles `AgX`）
3. **Studio GPU**（`reachin-gpu` `optical_parity` + `optical_diagnostic` / Khronos PBR Neutral）

严格按三层推进：
- **第 1 层**：验证 CLI 包的 #60 完整契约。两条 Blender 路径另各自回读 10 个冻结锚点、贴图、法线、UV 与连线；两条路径互比 Blender 重算的切线和底左 UV 符号（Y-up/Z-up 为保持手性的旋转）；原生 BaseColor 必须为 `CHANNEL_PACKED`。GLB 导入可能重排顶点，冻结的索引 CRC32 只对原生网格要求一致。
- **第 2 层**：从两条 Blender 路径实际连到 Alpha 的节点组分别取样，比较 `0° / 60° / 75°` Raw EXR 线性透射与 #62。另运行 Studio #64 固定夹具扫角，不把它冒充为对三个成片样本的逐材质线性测量。
- **第 3 层**：成片与 5 个腿部 ROI（`ankle`、`calf`、`knee`、`thigh`、`welt`）。PNG 反解 sRGB 的亮度比、边缘/中心比及高光半峰宽代理均是显示端描述指标，不是光学透射率或摄影标定。当前轮廓遮罩使用亮度差启发式，入射/光色不同或袜口皮肤穿模时不得把结果解释为物理差异。Blender 回读实际相机数据；Studio 诊断回执核对请求的轨道与声明的渲染 FOV，并非测得的相机矩阵。

> 私人照片不入库；参考图仅作观察，所有报告与测试均基于合成冻结配方。

## 固定场景说明

- **人体**：`cc0_female_standard`（`crates/reachin-body/assets/mannequins/cc0_female_lower.obj`，按 `tools/test_blender_import_fit.py` 同款归一化转入 Blender Z-up：`x_center=(min_x+max_x)/2`，`floor_y=min_y`，`(x-x_center, -z, y-floor_y)`）。
- **姿态**：
  - 第 3 层三栏成片固定使用静态绑定姿态 `a_pose`（`knee_bend=0`, `hip_shift=0`, `heel_arch=0`, `animate_walk=false`），确保三栏零姿态漂移。
  - 另复用 [`DISPLAY_SCENE.md`](DISPLAY_SCENE.md) 流程，对非绑定姿态 `seated` 执行 `reachin-cli export --display-scene` 与 `tools/check_display_scene_blender.py` 回放校验。
- **镜头**：精确对齐 `DisplayCamera::default()` / `OrbitCamera::default()`：`target_m=[0.0, 0.50, 0.02]`、`yaw_rad=0.36`、`pitch_rad=0.14`、`distance_m=1.52`、垂直 FOV `40.0°`、`near=0.015 m`、`far=25.0 m`、分辨率 `384×512`。
- **灯光与背景**：以 `fashion_softbox` 方向向量为准（源自 `stocking.wgsl` 与 `ibl.rs`）；Cycles 侧配置同方向 `AREA` / 双竖条柔光箱（`key=22 W`、`fill=7 W`、`rim=16 W`、`strip_left=18 W`、`strip_right=14 W`、`world_strength=0.12`、`bg=[0.062, 0.068, 0.088]`）。

## 无法等价的灯光、着色器与色彩变换

| 类别 | Studio | Blender Cycles | 影响 |
| --- | --- | --- | --- |
| `tone_mapping_and_exposure` | Khronos PBR Neutral（`start_compression=0.76`, `desaturation=0.15`，代码内函数名为 `aces_filmic`），预设 `exposure=0.86` | `AgX` view transform，`exposure=0.0` | 第 3 层成片高光滚降、对比度与饱和度不可逐像素等价；第 2 层探针使用 Raw 线性 EXR 绕过色调映射。 |
| `lighting_and_environment` | 解析 key/fill/rim + 双竖条柔光箱增益 + 程序化 IBL（`ibl.rs`）+ 解析袜口阴影 | 路径追踪矩形/条形面光 + 均一暗色影棚环境 | 镜面能量、阴影软硬与环境反弹存在差异。 |
| `optical_shader_model` | 圆柱单丝 `filament_lobe` + `filament_budget` + `tension_luster` + Charlie 绒光 + Kubelka-Munk/SSS 互反射 | Principled BSDF（OpenPBR 1.0 各向异性 GGX + sheen + coat）+ `Reachin Optics V1` 线性透明节点组 | 绝对反射幅度不同，线性 `Optics V1` 透射率与高光单调趋势一致。 |

## 复现命令

```sh
# 1. CPU 单元测试（无需 Blender / GPU / PIL / jsonschema）
python3 -m unittest discover -s tools -p test_compare_blender_studio.py -v

# 2. 缺宿主模式验证（显式标记 unverified，仍运行确定性故障注入）
uv run tools/compare_blender_studio.py \
  --out target/comparison-v1-unverified \
  --skip-blender --skip-gpu --samples black_sheer_baseline

# 3. 完整三样本、三栏分层对照（要求 Blender 与 GPU 均可用）
uv run tools/compare_blender_studio.py \
  --out target/comparison-v1-full \
  --require-blender --require-gpu
```

每次指定未使用的输出目录；主控和 Blender 工作脚本均拒绝已有目录，不会清除已有结果。缺少任一宿主、仅软件 GPU、仅执行黑色基准、使用 `--skip-build` 复用未验证的二进制、Git 跟踪源码不洁净/运行中变化/不可确认，或跳过宿主回归/故障对照时，汇总标为 `partial`，未跑的栏保持 `unverified`；未测 Cycles 误差为 `null`，不是零。报告注明源码与构建来源。任何所选样本未通过其已运行的数值验证均返回非零。

输出目录（示例在 `target/` 下，不提交进 git）包含：
- `comparison_report.json`（`schema: "reachin.blender-studio-comparison.v1"`, `version: 1`）
- `comparison_report.md`（分层汇总报告）
- `<sample_id>/3col_comparison.png` 与 `<sample_id>/3col_comparison_rois.png`（三栏并排对照图及带 5 个腿部 ROI 框版本）
- `optical-parity/parity_report.json`（`#64` GPU/CPU 线性光学对照报告）

## 原作者历史实测（修复前）

以下是原作者报告值，不是本次修复后的新宿主证据。旧 Cycles 探针两栏共用重建的原生节点组，旧成片验证未实际回读镜头，因此不能据此关闭 #67。更新 PR 后须用新提交的完整运行（包括两条实际节点路径和 sRGB 数值故障）替换这些结果。

- **Git Commit**: `877581f`（堆叠于 PR `#75` `#64` 与 PR `#77` `#66`）
- **OS / Arch**: `macOS-27.0.1-arm64`
- **Rustc**: `rustc 1.100.1 (20ddd0171 2026-11-25)`
- **Blender**: `Blender 5.3.0`（Cycles CPU，`24` samples，隔离 `BLENDER_USER_RESOURCES`）
- **Studio GPU**: `Apple M4 (Metal)`
- **Core ABI**: `v1.0.0 (core 0.1.0)`
- **额外回归检查**：`tools/asset_contract.py --package`、`tools/test_blender_import_fit.py`、`tools/test_blender_micro_normal.py`、`tools/check_display_scene_blender.py`（`seated`）全部通过。
- **缺宿主检查**：`--skip-blender --skip-gpu` 输出 `blender=unverified gpu=unverified faults=4/4`。

### 样本 1：`black_sheer_baseline`（20D 黑色薄袜基准，`sheer_20d_black`）

- **第 1 层（`#60` 配方与几何数据）**：`verified`（`max_position_err_m = 5.215e-8`，`max_optics_rgb8_err = 0`）
- **第 2 层（`#62` 线性光学响应）**：`verified`（`max_cycles_transmittance_err = 9.231e-5 <= 0.015`，Studio GPU parity `verified`）
- **第 3 层（成片与腿部区域）**：`verified`

| 视角 | CPU `#62` | Legacy GLB Cycles | Native Plugin Cycles |
| --- | ---: | ---: | ---: |
| `0°` | `0.78431` | `0.78427` | `0.78427` |
| `60°` | `0.66076` | `0.66069` | `0.66069` |
| `75°` | `0.56422` | `0.56431` | `0.56431` |

| 栏位 | `calf` 表观透射率 | `calf` 轮廓边缘/中心比 | `calf` 高光 FWHM(px) | `calf` 峰值/中位比 |
| --- | ---: | ---: | ---: | ---: |
| `legacy_glb` | `0.5261` | `0.8055` | `12.6` | `1.58` |
| `native_plugin` | `0.5167` | `0.7802` | `12.6` | `1.56` |
| `studio_gpu` | `0.4522` | `0.4388` | `14.3` | `1.37` |

### 样本 2：`light_matte_sheer`（25D 浅色柔雾薄袜，派生自 `white_lace_bridal`）

- **第 1 层**：`verified`（`max_position_err_m = 5.215e-8`，`max_optics_rgb8_err = 0`）
- **第 2 层**：`verified`（`max_cycles_transmittance_err = 1.404e-4 <= 0.015`，`T0=0.73725 → T60=0.60509 → T75=0.51859`）
- **第 3 层**：`verified`（`calf` 表观透射率：`legacy_glb=1.1014`、`native_plugin=1.0904`、`studio_gpu=1.3779`）

### 样本 3：`narrow_gloss_sheer`（15D 窄高光油亮薄袜，派生自 `glossy_oil_15d`）

- **第 1 层**：`verified`（`max_position_err_m = 5.215e-8`，`max_optics_rgb8_err = 0`）
- **第 2 层**：`verified`（`max_cycles_transmittance_err = 7.680e-5 <= 0.015`，`T0=0.84706 → T60=0.74812 → T75=0.65661`）
- **第 3 层**：`verified`（`calf` 表观透射率：`legacy_glb=0.6334`、`native_plugin=0.6323`、`studio_gpu=0.5562`；高光 FWHM：`13.7 / 13.7 / 16.4 px`）

> 完整 5 个腿部区域（`ankle`、`calf`、`knee`、`thigh`、`welt`）明细由 `target/comparison-v1-full/comparison_report.md` 输出。

## 故意引入错误的失败用例

修复后的实机 sRGB 对照必须使数值误差超界，仅元数据变更不足以通过。下表为原作者历史报告。

| 用例 ID | 层级 | 注入故障 | 结果 |
| --- | --- | --- | --- |
| `fault_layer1_denier_and_crc_drift` | L1 | denier `+20D`、CRC32 损坏、`position_m +5mm` | PASS (已拦截) |
| `fault_layer2_optics_v1_srgb_misdecode` | L2 | `OpticsV1` 误按 sRGB EOTF 解码 | PASS (已拦截) |
| `fault_layer2_double_attenuation` | L2 | 重复乘透射（`T²`） | PASS (已拦截) |
| `fault_layer3_bare_swapped_and_fov_mismatch` | L3 | 素腿图替换成片（0 变化像素）且 FOV `40°→55°` | PASS (已拦截) |
| `fault_live_cycles_optics_v1_srgb` | L2 | Blender Cycles 实机将 `OpticsV1` 贴图设为 `sRGB` | PASS (已拦截) |

## 已知限制与未实测项

1. **Blender 素腿勒痕穿模**：Blender 侧加载的是未做静态勒痕缩进的原始 `cc0_female_lower.obj`，而袜子网格已含 `thigh_squish` 缩进，因此在 `welt` 袜口带处出现素腿穿模（Studio 渲染前会对素腿应用静态勒痕缩进）。
2. **已定位并修复的 `#67` 实测缺陷（`BaseColor` Alpha 预乘）**：首轮 `light_matte_sheer` 对照发现 `native_plugin`（`calf=0.4797`）明显暗于 `legacy_glb`（`1.1014`）；排查定位为 `plugins/blender/reachin_stockings/materials.py` `_upsert_packed_image()` 未设置 `img.alpha_mode = "CHANNEL_PACKED"`（默认 `STRAIGHT` 导致 Cycles 对 RGB 执行了 Alpha 预乘）。修复后三组样本 `native_plugin` 与 `legacy_glb` 已对齐（`black`: `0.5167 vs 0.5261`，`light_matte`: `1.0904 vs 1.1014`，`narrow_gloss`: `0.6323 vs 0.6334`）。
3. **未实测平台与后端**：Vulkan / DirectX 12 GPU 后端、Windows / Linux Blender 宿主未在本机实测（仅 Apple M4 Metal + macOS Blender 5.3.0）。
4. **未做真实织物标定**：三组样本均为合成配方，尚未接入真实丝袜的成对光学扫描与白雾/窄高光实拍标定。
