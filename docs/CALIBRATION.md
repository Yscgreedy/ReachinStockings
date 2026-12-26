# 本地标定与验证

工具只读取用户在仓库外准备的实验文件，不下载或分发数据集。输出目录也必须位于仓库外。工具不会更新配方、预设或渲染参数。下列命令在项目根目录运行，需安装 uv 和 Rust 工具链。首次运行可能需要联网安装代码依赖。

## #19 采集设计与可辨识性

目标丝袜尚未标定。以下实验判断哪些观测有助于分开参数。合成输入只用于检验反演流程，公开针织样本用于独立检查加载历史模型。程序不会生成实测配方。

```sh
uv run --python 3.14 tools/identifiability.py --out ../reports/design
uv run --python 3.14 tools/identifiability.py --optics ../measurements/optics --sigma-t 0.002 --out ../reports/design-sample
```

第二条命令可选。输入沿用下文光学观测目录，要求同一拉伸状态下的配对背光观测。这里的 `angle_deg` 是相对法线的标称采集条件标签（绝对值小于 90°），同组重复采用同一标签；实际角度误差另记入元数据。传入透过率的绝对标准差，示例 0.002 仅为设计假设。所有 ±60° 观测和重复值整组留出，其余至少三个互异绝对角度用于拟合。亮度比受照明与背景影响，使用前须确认测量几何与模型匹配。报告保留原始元数据和观测，始终标为 `uncalibrated`；`train_mae_T`/`train_rmse_T` 记录模型与训练数据的偏差，`observations_above_one` 单列超过物理单位区间的亮度比（可能来自噪声或几何，不静默裁剪或删除）。已有 `identifiability.json` 不覆盖，复跑请选择新的输出目录。

### 如何读 identifiability.json

- 力学合成试条使用三根松弛长度均为 100 mm 的滑移弹簧，固定增益 1、0.5、0.1，只估计三个刚度（N/mm）。只加载到 120 mm 时响应矩阵秩为 1，刚度可以相互补偿。加入卸载至 100 mm 后秩为 3。非负最小二乘恢复 0.1、0.25、0.4，整段用 Rust 重放核对。第二周期只拉到 115 mm，用于留出评分，纯弹性基线 MAE 约 0.392 N，历史模型低于 1e-9 N。这个结果不保证同时估计松弛长度、增益或全部弹簧时仍可辨识。
- 光学使用 Rust `optical_reference --vectors` 的松弛态小腿样点，取孔隙与纱线透射之和。参数依次为覆盖率、纱线法向 Beer 透射因子、折射率。用 0、15、30、45、70、80° 恢复约 0.62353、0.37736、1.54。60° 留出绝对误差约 1.5e-8，训练均值基线约 0.010。此处未拟合高光宽度、纱线方向、粗糙度或成像曝光。
- 在同一个参数点比较六次观测。重复法向观测秩为 1。只测 0–30° 的六个等距角度虽满秩，条件数约 3580，宽角组约 61。假定各点独立且透过率标准差均为 0.002，两组传到 60° 模型均值的局部标准差分别约 0.1765 和 0.00181。窄角组参数标准差超出物理范围，表示局部估计不可靠。宽角组最弱方向仍以折射率为主，有独立纱线信息时应优先约束它。
- 对响应雅可比做 SVD，按最大奇异值的 1e-9 判秩。`column_norms` 为原始单位下的灵敏度，`weakest_direction` 的整体符号无意义。用 V diag(σ/s) 对独立同方差误差做一阶传播，力学示例取 σ = 0.01 N。`prediction_sd` 不含新观测噪声、模型偏差和配准误差。秩不足或拟合触及边界时省略标准差。满秩只说明局部可分辨。

### 首批实测记录

同一试样保留松弛态、两个主方向的单轴加载与卸载、双轴伸长，记录每次装夹、标距、有效宽度、方向、力、时间和伸长历史。每个条件独立重复，保留单次数据。对应拍摄空白与覆布线性图，按上述角度留出整组条件。另做固定光源的高光扫描，避免从透射反推反射参数。真实重复测量、仪器误差和独立验证仍是 #19 的开放项。

### 公开样本复验

按下节命令复跑已校验的 Poincloux 数据。第五周期中间区间的加载 / 卸载 MAE（N），固定夹具的纯弹性模型为 0.1919 / 0.2196，历史模型为 0.0247 / 0.0035。滑动夹具分别为 0.2350 / 0.3441 和 0.0996 / 0.0113。两套夹具均有改善，滑动夹具的加载误差仍明显。两种试样不能当同一样本的重复测量。

## 循环拉伸

从下方 Zenodo 第二版记录取得 `Read me.txt`、`clamped_force_data.txt`、`sliding_force_data.txt`、`clamped_picture_info.txt`、`clamped_stitch_posx.h5` 和 `clamped_stitch_posy.h5`，原样放进同一个目录。脚本按 SHA-256 核对版本。

```sh
uv run --python 3.14 tools/calibrate.py zenodo ../measurements/zenodo --out ../reports/mechanics
```

固定夹具和滑动夹具对应不同试样，分别分析。每组按高度转折点划分五个循环。取前四次共有高度范围，将其中 40% 至 60% 的开区间从原始训练点中剔除，再对加载和卸载分别重采样。只用第五次落在该区间的原始点评分。比较两种线性插值方法，一种合并方向取均值，另一种分别使用加载和卸载均值。该实验检验同一试样的循环内插能力，不能推断其他纱线、袜型或夹具的受力。

- `zenodo.json` 记录来源、校验值、循环有向功 ∫F dL（mJ）、重复性和留出误差（N）。未知字段保留 null。重复性只反映循环间离散程度。
- `clamped.csv`、`sliding.csv` 记录高度、相对训练下限的高度比、分方向均值和样本标准差。留出节点标为 `fit_node=0`，统计值为 NaN。训练下限不代表松弛长度。
- `strain.csv` 记录固定夹具逐帧统计。按作者参考线圈间距归一化平面边向量，每格两片三角形。Rust 示例调用项目的应变函数，逐片与 NumPy 双精度结果比较环向与轴向伸长比、剪切和面积比，最大绝对差须小于 1e-5。这里用水平和垂直方向对应两个材质轴，只验证给定位移的二维运动学计算。离面变形、压力和材料本构仍待验证。

## 单轴张力与加载历史

`reachin_core::tension::Tension` 表示一块试样的独立加载历史。每个并联弹簧有松弛阈值 s（mm）、增益 g（0 < g ≤ 1）与非负刚度 k（N/mm）。首次观测高度为 L 时，弹性伸长量 e 取上限 g × max(L − s, 0)。之后每一步执行

```text
e = clamp(e + ΔL, 0, g × max(L − s, 0))
F = Σ k e
```

达到上限后继续拉伸会产生滑移。回缩时伸长量先随高度差减少，最低为零。停留时状态不变。该近似未包含速率、松弛时间、循环软化或双轴耦合。

脚本按训练高度范围布置固定阈值与增益，用非负最小二乘拟合刚度。`elastic` 仅用 g = 1，`history` 允许滑移。两者使用同一组训练观测。保留所有高度输入以连续更新状态，留出区间和第五次循环的力均不参与拟合。与 `directional` 插值不同，回放无需预先知道加载方向或转折点。

`zenodo.json` 内每个试样的 `tension_model` 保存参数、初始高度、训练公共范围、第五次全循环误差和有向功。`*_cycle5.csv` 保存逐点观测和预测，`holdout=1` 对应中间区间评分。Rust 从第一帧连续回放所有高度，逐点与 Python 核对到 1e-9 N。复用时必须保留转折历史，仅从第五次起点初始化可能改变结果。

[Studio 双向张力与示例](INDUSTRIAL.md#双向张力)可使用分别提供的两向参数。这里的实验输出为整块试样的力（N）。缺少有效宽度与目标袜料标定时，不将其换算为单位宽度张力或皮肤压力，也不写入 Studio 默认参数。

## 光学观测

```sh
uv run --python 3.14 tools/calibrate.py optics ../measurements/optics --out ../reports/optics
```

每个目录对应一种试样、拉伸状态和照明条件。准备以下文件。

- `sample.json` 包含 `sample_id`、`source`、`license`、`orientation`、`device`、`conditioning`、`instrument_uncertainty`、`yarn_spec` 和 `kind`。未知信息填 null。`kind` 必须为 `measured` 或 `synthetic`。在 orientation 中说明角度零点、扫描方向及固定光源或相机的位置，在 conditioning 中注明拉伸状态。
- `angles.csv` 使用表头 `angle_deg,fabric,blank,reflection`。每行依次填写角度（度）、背光覆布图、同条件空白图、可选的单独反射图。路径相对于试样目录，重复测量分行保留。
- 图像为浮点 `.npy`，使用线性亮度 H×W 或线性 sRGB H×W×3。预先扣除暗场、配准并裁剪同一区域，保持曝光和增益一致，排除饱和像素。请勿直接使用经过伽马编码的图像。

`optics.json` 按角度输出覆布与空白平均亮度之比、逐像素亮度差的均值、标准差及分位数。反射图另给出均值与第 99 百分位，供观察高光随角度的变化。亮度比受测量几何影响，不能直接写入材质 alpha。配对背光流程目前只用合成输入验证。实际反射对照使用下述独立样本。

## YarnLevelFabrics（多向拉伸、泊松收缩与梨形环弯曲）

从 [YarnLevelFabrics](https://mslab.es/projects/YarnLevelFabrics/)（MIT 许可）获取 `dataset.zip` 并解压到仓库外（如 `../measurements/yarn-level-fabrics/dataset`）。脚本按论文第 4.3 节固定试样尺寸（标距 `100 mm`、宽度 `60 mm`）对含氨纶/莱卡单面平针面料（默认 `SJ1`–`SJ10`、`SJ12`，共 11 款；支持 `--fabrics` 或 `--all-fabrics`）执行：

- 纬向（`weft` → `hoop`）与经向（`warp` → `axial`）单循环加载/卸载迟滞拟合：剔除中间 `[40%, 60%]` 开区间作为留出集，不进入 `nnls`；连续推进完整位移序列并用 Rust `tension_probe` 逐点核对到 `1e-9 N` 以内。
- 泊松收缩（`poisson-{weft,warp}.csv`）：零截距线性拟合原始收缩斜率 `raw_poisson`，同时给出限幅至 `[0, 0.95]` 的兼容值。
- 45° 斜向剪切估算（`stretch-bias.csv`）：在舒适拉伸区间 `5%–30%` 估算等效面内剪切刚度 `shear_n_m`（N/m）。
- 梨形环弯曲统计（`pearloop-{weft,warp,bias}.csv`）：汇总参考夹距（最近 `0.06 m`）下的高宽比 `h/p` 与面密度，供 `#24` 弯曲刚度参考。
- `yarn-level.json` 按试样、方向保留拟合弹簧和测试尺寸。试条宽度和标距不能代替整件袜子的松弛周长和长度；组织重复尺寸也不等同于单针线圈长度。本流程不再生成可直接导入的 `.industrial.json`，`candidate_profile` 固定为 null。报告格式版本为 2；沿用旧目录时，报告的 `retained_legacy_profiles` 和命令行警告会指出历史文件仍在。这些文件不会被删除，但不能当成实测袜料配方。

```sh
uv run --python 3.14 tools/calibrate.py yarn-level ../measurements/yarn-level-fabrics/dataset --out ../reports/yarn-level
```

本机实测汇总（macOS ARM64 / Apple M4；`history` 相比纯弹性 `elastic` 在全部 11 款面料、双轴向与加/卸载留出区间均大幅降误差，Rust 回放最大绝对误差均 ≤ `1.81e-13 N`）：

| 面料 | 密度 (g/m²) | 纬向加载 MAE: 弹性 / 迟滞 (N) | 纬向卸载 MAE: 弹性 / 迟滞 (N) | 经向加载 MAE: 弹性 / 迟滞 (N) | 经向卸载 MAE: 弹性 / 迟滞 (N) | 泊松比 raw (纬 / 经) | 斜向剪切 (N/m) | 梨形环 h/p (纬 / 经) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `SJ1` | 159 | 1.202 / 0.088 | 1.302 / 0.042 | 1.218 / 0.119 | 1.361 / 0.033 | 0.216 / 0.254 | 13.81 | 1.80 / 1.69 |
| `SJ2` | 176 | 1.305 / 0.029 | 1.340 / 0.040 | 0.861 / 0.074 | 0.940 / 0.036 | 0.249 / 0.186 | 11.89 | 1.75 / 1.71 |
| `SJ3` | 238 | 2.191 / 0.035 | 2.237 / 0.026 | 1.452 / 0.036 | 1.506 / 0.051 | 0.238 / 0.279 | 23.89 | 1.58 / 1.60 |
| `SJ4` | 240 | 2.567 / 0.026 | 2.619 / 0.056 | 1.624 / 0.023 | 1.627 / 0.039 | 0.213 / 0.270 | 27.95 | 1.59 / 1.59 |
| `SJ5` | 250 | 2.521 / 0.021 | 2.556 / 0.049 | 1.755 / 0.043 | 1.810 / 0.043 | 0.168 / 0.390 | 11.06 | 1.73 / 1.70 |
| `SJ6` | 168 | 1.510 / 0.045 | 1.577 / 0.023 | 1.402 / 0.105 | 1.542 / 0.026 | 0.216 / 0.248 | 13.38 | 1.64 / 1.72 |
| `SJ7` | 166 | 2.032 / 0.042 | 2.079 / 0.028 | 1.510 / 0.052 | 1.587 / 0.019 | 0.302 / 0.204 | 12.21 | 1.76 / 1.74 |
| `SJ8` | 140 | 1.535 / 0.049 | 1.609 / 0.028 | 1.195 / 0.118 | 1.331 / 0.038 | 0.232 / 0.248 | 12.82 | 1.73 / 1.66 |
| `SJ9` | 158 | 1.591 / 0.031 | 1.635 / 0.032 | 1.422 / 0.083 | 1.524 / 0.037 | 0.264 / 0.283 | 11.34 | 1.66 / 1.56 |
| `SJ10` | 144 | 2.239 / 0.024 | 2.230 / 0.067 | 1.240 / 0.087 | 1.340 / 0.030 | **0.613 / 0.799** | 31.19 | 1.67 / 1.56 |
| `SJ12` | 182 | 1.542 / 0.039 | 1.589 / 0.039 | 1.566 / 0.062 | 1.645 / 0.039 | 0.297 / 0.352 | 14.80 | 1.69 / 1.70 |

局限：`YarnLevelFabrics` 属于运动服/成衣单面平针（140–250 g/m²），不含超薄丝袜透光与光学测量；结合 `SJ10` 实测结果，`Profile::validate()` 的二维针织泊松比上限已放宽至 `0..=0.95`，可以分别用 `0.613` 或 `0.799` 做方向对照；一个泊松比参数不能同时表达这两个实测值。

## Studio 光学外观对照（合成）

用同一个实际人台、静态姿势、机位和灯光，分别输出穿袜和裸人台画面。诊断使用 Studio 的原生渲染器和固定色调映射，不自动曝光。暂时关闭走路、动态求解、配饰、景深、泛光和飞丝，不改写输入配方。袜体自身的材质与静态贴合仍按配方渲染。裸对照只移除袜体绘制和袜口接触阴影，保留与着袜一致的已塑形人台（包括静态袜口凹陷）；不是完全脱袜后的人体恢复形状。

从仓库根目录执行，输出目录必须尚不存在，父目录必须已存在。需要可用的 wgpu 适配器；没有适配器时命令报错，不会生成占位图。

```sh
cargo run --locked -p reachin-gpu --example optical_diagnostic -- \
  ../recipe.rsk.json ../capture.json ../optical-pairs
```

示例 `capture.json`（机位与 ROI 随人台和姿势调整）：

```json
{
  "width": 768, "height": 768,
  "camera": {"target_m": [0, 0.48, 0.01], "yaw_rad": -0.2, "pitch_rad": 0.03, "distance_m": 1.4},
  "lighting": ["fashion_softbox", "high_key"],
  "regions": [{"label": "shin", "x": 237, "y": 487, "width": 11, "height": 11}]
}
```

每组灯光输出一对 PNG。原生灯光名称可用 `fashion_softbox`、`warm_rim`、`high_key`、`dramatic_dark`、`anime_key`、`studio_cobalt`。不同预设会同时改变光源、固定曝光、环境和背景；每对图的曝光相同，但跨预设并不锁定曝光，也不是单独扫某个光源角度。各对照采用同一机位；相机按项目 Y-up、米、弧度约定。

`optical-diagnostic.json` 记录适配器、控制参数和各 ROI 的裸人台 / 着袜 RGB 均值、差值、变化像素数。ROI 左上角为坐标原点，统计包括区内全部像素，不识别背景或袜口；建议先检查两图，把 ROI 选在人台表面内部，避开轮廓与遮挡边界。配方比较时保留原始配方与捕获设置，复用同一适配器和渲染版本。这里比较的是色调映射后 0–255 sRGB 码值，不是线性辐射亮度或透光率，不能作为实物标定或替代上方的测量流程。

## #22 实测反射对照（UBOFAB19 多样本弹性尼龙）

从 [UBOFAB19](https://cg.cs.uni-bonn.de/data/bonn-svbrdf-database) 获取验证集中的 4 组弹性尼龙（`stretch nylon`）样本 `mat0216`、`mat0217`、`mat0226`、`mat0227`，每个子目录放置 `<id>.txt`、`<id>_pan.exr`、`<id>_xyz_rot000.exr` 和 `<id>_calibration.mat`（均保留在仓库外）。按[发布者说明](https://cg.cs.uni-bonn.de/data/bonn-svbrdf-database)用于研究。此步骤需 GPU。

```sh
uv run --python 3.14 tools/filament_reference.py ../measurements/ubofab19 --out ../reports/ubofab19-stretch-nylon
```

按发布者的零度坐标约定，动态取各样本中心 33×33 区域的平均三维位置与每组相机、LED 位置相减并归一化。使用原始坐标，排除经过材质拟合优化的坐标。脚本同时报告两组评估（均仅用 `rot000` 116 组拟合，其余 272 组留出）：

1. **固定标称基线**：平面 +Z 法线、+X 纤维、`rough = 0.32`（与此前单样本 `mat0216` 协议完全一致）。
2. **`rot000` 无泄漏方位与粗糙度扫描**：在 GPU 单批扫描 `phi ∈ {0°, 15°, ..., 165°}` 与 `rough ∈ {0.16, 0.24, 0.32, 0.45, 0.60}`，仅按 `rot000` 训练 RMSE 独立选择最优 `(phi*, rough*)`，再在留出方位上评分。

本机 Apple M4 Metal 留出集结果：

| 样本 | 光泽 / F₀ | 标称 GGX MAE / RMSE | 标称 Filament MAE / RMSE | 标定 GGX (`φ`, `r`) MAE / RMSE | 标定 Filament (`φ`, `r`) MAE / RMSE |
| --- | --- | ---: | ---: | ---: | ---: |
| `mat0216` | high / 0.2081 | 0.02628 / 0.04388 | **0.02569 / 0.03881** | 0.02202 / 0.04419 (0°, 0.60) | 0.02278 / **0.03633** (0°, 0.60) |
| `mat0217` | medium / 0.1262 | 0.01307 / 0.01647 | 0.01313 / 0.01662 | 0.01193 / 0.01601 (0°, 0.60) | 0.01260 / 0.01626 (0°, 0.60) |
| `mat0226` | high / 0.2191 | 0.02137 / 0.05835 | 0.02609 / 0.06944 | 0.03645 / **0.25811** (0°, 0.16) | 0.02568 / 0.06885 (0°, 0.24) |
| `mat0227` | high / 0.0479 | 0.01678 / 0.05096 | 0.01701 / **0.04188** | 0.01473 / 0.05658 (90°, 0.16) | 0.02334 / 0.05712 (90°, 0.16) |

观察：
- 在 `mat0216` 上与此前结果逐位一致，Filament 的 RMSE 在 `mat0216` 与 `mat0227` 均明显优于 GGX/Fuzz。
- 在 `mat0226` 上，单一方位 `rot000` 标定尖锐 GGX（`rough=0.16`）导致留出 RMSE 严重过拟合发散（`0.05835 → 0.25811`），而 Filament 模型保持稳定（`0.06944 → 0.06885`）。
- 4 个样本均没有配对透射通道（`transmission: null`）；单一方位 `rot000` 不足以唯一约束高光各向异性峰值方向。

## 反射/透射配对代理对照（FabricBTDF-Recovery）

从 [lxtyin/FabricBTDF-Recovery](https://github.com/lxtyin/FabricBTDF-Recovery) 获取真实配对的 `*_R.png` 与 `*_T.png`（仓库外存放），运行：

```sh
uv run --python 3.14 --with pillow tools/calibrate.py rt-pair ../measurements/fabric-btdf --out ../reports/fabric-btdf
```

脚本执行逆 sRGB 线性化并输出相对均值、空间对比度（`std/mean`）与 `T/R` 比值。该样本集为未做空白背光辐射标定的 8 位 sRGB 梭织布图像（`kind: proxy_uncalibrated_srgb_rt_pair`），**不能**作为丝袜绝对透过率或 BTDF 标定真值，仅用于验证 R/T 配对统计流程与织纹空间对比趋势（本机 9 组中，缎面 `satin1–3` 的 `T/R` 为 `0.92–1.17`、对比度 `0.57–0.94`，高于斜纹 `twill1–6` 的 `0.09–0.73`）。

## 皮肤-织物摩擦文献先验区间（#24 参考）

公开仓库目前缺少可直接逐点回放的“尼龙/氨纶丝袜-皮肤”摩擦原始数据表。根据袜类/织物-皮肤摩擦学研究（如 dry/moist skin–nylon 与 Lorica soft® 仿皮对照文献），`reachin_core::dynamics::DynamicConfig` 中的库仑静摩擦默认标称值 `μ = 0.35`（消融范围 `0.05–0.65`）属于合理文献先验区间，但尚未针对目标丝袜与具体肤质/湿度条件实测标定，因此在 `#24` 中仍标记为未标定先验。

## 致谢与引用

感谢以下作者与机构公开研究成果。

1. Samuel Poincloux，[Zenodo 第二版实验数据](https://doi.org/10.5281/zenodo.17075127)（[初版](https://zenodo.org/records/17044072)），[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。本地报告对原始记录做分段、重采样、三角化与统计。相关论文见 Poincloux、Adda-Bedia 和 Lechenault，[Geometry and Elasticity of a Knitted Fabric](https://doi.org/10.1103/PhysRevX.8.021075)，2018。
2. Miloš Lozo、Ivo Lovričević、Željka Pavlović、Zlatko Vrljičak，[Designing compression of preventive compression stockings](https://journals.sagepub.com/doi/full/10.1177/15589250211060406)，2021。供袜筒压力与工业规格研究参考。
3. [日本专利 JP2008231606A，第 9–10 页](https://patentimages.storage.googleapis.com/90/d3/b6/2979ec104e1ab7/JP2008231606A.pdf#page=10)，2008。参考包覆纱比较例与照度透射测试方法。
4. 波恩大学 [UBOFAB19 验证样本](https://cg.cs.uni-bonn.de/data/bonn-svbrdf-database)。Sebastian Merzbach、Max Hermann、Martin Rump、Reinhard Klein，Learned Fitting of Spatially Varying BRDFs，Computer Graphics Forum 38(4)，2019。
5. Georg Sperl、Rosa M. Sánchez-Banderas、Manwen Li、Chris Wojtan、Miguel A. Otaduy，[Estimation of Yarn-Level Simulation Models for Production Fabrics](https://mslab.es/projects/YarnLevelFabrics/)（MIT License），ACM TOG / SIGGRAPH 2022。
6. Yingjie Tang、Zixuan Li、Miloš Hašan、Jian Yang、Beibei Wang，[Woven Fabric Capture with a Reflection-Transmission Photo Pair](https://github.com/lxtyin/FabricBTDF-Recovery)，SIGGRAPH 2024。

## 运行合成测试

```sh
uv run --python 3.14 --with numpy==2.5.5 --with h5py==3.16.0 --with scipy==1.18.1 --with pillow python -B -m unittest discover -s tools -p test_calibrate.py -v
uv run --python 3.14 --with numpy==2.5.5 --with h5py==3.16.0 --with scipy==1.18.1 python -B -m unittest discover -s tools -p test_calibrate.py
```
