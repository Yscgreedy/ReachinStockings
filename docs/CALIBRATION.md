# 本地标定与验证

工具只读取用户在仓库外准备的实验文件，不下载或分发数据集。输出目录也必须位于仓库外。工具不会更新配方、预设或渲染参数。下列命令在项目根目录运行，需安装 uv 和 Rust 工具链。首次运行可能需要联网安装代码依赖。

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

## #22 实测反射对照

从 [UBOFAB19 mat0216](https://cg.cs.uni-bonn.de/btf/UBOFAB19/val/html/mat0216.html) 获取 `mat0216_pan.exr`、`mat0216_xyz_rot000.exr` 和 `mat0216_calibration.mat`，保持文件名和内容不变。按[发布者说明](https://cg.cs.uni-bonn.de/data/bonn-svbrdf-database)用于研究。原始数据、方向及观测报告均保留在仓库外。此步骤需 GPU。

```sh
uv run --python 3.14 tools/filament_reference.py ../measurements/mat0216 --out ../reports/filament
```

按发布者的零度坐标约定，将中心 33×33 区域的平均三维位置与每组相机、LED 位置相减并归一化。使用原始坐标，排除经过材质拟合优化的坐标。以平面 +Z 法线和 +X 纤维为假设，在同一 GPU 上评估两种模型的方向响应。目标是该区域全色通道的平均线性亮度。

分别只用 rot000 的 116 组拟合亮度比例与常数偏移。其余 272 组作为留出组。`reflection.csv` 包含原始与缩放后的预测，`reflection.json` 包含留出误差、版本指纹与峰值方向。此对照只衡量指定几何假设下的相对反射趋势。离散采集角度不等于连续扫角，不能直接从它推导完整高光半高宽。

本地对照中 GGX/Fuzz 与单丝模型的留出 MAE 分别为 0.02628、0.02569，RMSE 分别为 0.04388、0.03881。两个模型都未命中最亮的实测方向。该样本没有配对透射通道，报告中保留 null。日本专利的比较例 4 是另一种 SCY 织物的照度比，测量方式见第 9 页，结果见第 10 页。不能把它和波恩样本拼成一个反射与透射样本。

## 致谢与引用

感谢以下作者与机构公开研究成果。第一项用于单轴力学验证，第四项用于反射验证，其他文献提供方法与对照参考。

1. Samuel Poincloux，[Zenodo 第二版实验数据](https://doi.org/10.5281/zenodo.17075127)（[初版](https://zenodo.org/records/17044072)），[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。本地报告对原始记录做分段、重采样、三角化与统计。相关论文见 Poincloux、Adda-Bedia 和 Lechenault，[Geometry and Elasticity of a Knitted Fabric](https://doi.org/10.1103/PhysRevX.8.021075)，2018。
2. Miloš Lozo、Ivo Lovričević、Željka Pavlović、Zlatko Vrljičak，[Designing compression of preventive compression stockings](https://journals.sagepub.com/doi/full/10.1177/15589250211060406)，2021。供袜筒压力与工业规格研究参考。
3. [日本专利 JP2008231606A，第 9–10 页](https://patentimages.storage.googleapis.com/90/d3/b6/2979ec104e1ab7/JP2008231606A.pdf#page=10)，2008。参考包覆纱比较例与照度透射测试方法。
4. 波恩大学 [UBOFAB19 验证样本 mat0216](https://cg.cs.uni-bonn.de/btf/UBOFAB19/val/html/mat0216.html)。Sebastian Merzbach、Max Hermann、Martin Rump、Reinhard Klein，Learned Fitting of Spatially Varying BRDFs，Computer Graphics Forum 38(4)，2019。
5. Georg Sperl、Rosa M. Sánchez-Banderas、Manwen Li、Chris Wojtan、Miguel A. Otaduy，[Estimation of Yarn-Level Simulation Models for Production Fabrics](https://mslab.es/projects/YarnLevelFabrics/)，2022。供纱线级模型反演与验证设计参考。

## 运行合成测试

```sh
uv run --python 3.14 --with numpy==2.5.5 --with h5py==3.16.0 --with scipy==1.18.1 python -B -m unittest discover -s tools -p test_calibrate.py
```
