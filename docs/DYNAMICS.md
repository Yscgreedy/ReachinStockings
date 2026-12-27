# 局部动态褶皱、摩擦滑移与弹性回复（#24）

本模块实现一个**默认关闭、按需启用**的局部 VBD 动态布料实验（膝部或脚踝），用于在同一终点姿态下比较动作历史、摩擦、材料迟滞与数值阻尼对织物位置、压缩区褶皱与复位残余变形的影响。

> 参数目前均为标称演示值，尚未用目标丝袜的动态实测数据标定（见 [CALIBRATION.md](CALIBRATION.md)）。关闭动态仿真时，现有静态预览与导出路径完全不受影响。

**#24 阶段结论**：在固定 LOD0 上可以比较不同动作和材料开关。标称模型中，摩擦主要改变峰值滑移，卸载迟滞主导复位残余。网格细化仍会改变局部褶皱和复位位置，当前仅保留局部实验用途，暂缓整件求解。详见[摩擦、回复与网格验证](#摩擦回复与网格验证)。

## 模型与假设

- **区域与固定边界**：在 `lod0` 焊缝后的网格上，膝部自由带 `s ∈ [0.37, 0.65]`（碰撞带 `[0.34, 0.68]`），脚踝自由带 `s ∈ [0.09, 0.33]`（碰撞带 `[0.06, 0.36]`）。开口边界与自由带外顶点运动学绑定到 LBS 蒙皮。
- **隐式积分与顶点块下降（VBD）**。每个子步用上一步的位置和速度预测顶点位置。每轮按固定顺序更新自由顶点，解一个 3×3 局部系统，同时考虑惯性、方向性拉伸和弯曲。惯性项为 `m/h²`，其中 `h` 是实际积分步长。单次局部修正限制为 1 mm，再乘以 0.8 松弛因子。默认每个子步迭代 8 轮。
- **预张力与迟滞**。按松弛参考图的物理方向分量平方，将边应变投影到环向和轴向。试样弹簧力、耦合和面内弹性共同决定边张力 `F`。初始平衡力沿当前蒙皮边方向 `t₀` 传递，边的梯度为 `F t − F₀ t₀`。两条方向不同时保留横向刚度 `F/L`。轴向刚度采用 0.01 mm 单侧差分。只在子步结束时提交弹簧历史，关闭迟滞时沿加载包络取值。
- **测量方式**。滑移取相对初始皮肤锚点的切平面位移，扣除初始偏移。褶皱用压缩区顶点抬升与相邻自由顶点平均抬升之差估计，均匀抬升不计入褶皱。穿透取所有子步、所有自由顶点重新查询最近皮肤表面后的最大残留深度。运动学基线采用同一测量方式，跳过约束投影。
- **弯曲**。对相邻三角形的对角顶点施加距离弹簧，使用 Gauss–Newton 曲率，避免压缩时局部系统出现负曲率。
- **接触与摩擦**。每个子步更新皮肤位置、法线和 2 cm 空间哈希。在局部系统中比较自由步和 1.4 mm 单侧接触边界。粘着反力超出静摩擦锥时，在无摩擦与粘着解之间插值到动摩擦锥（`μ_d = 0.85 μ_s`）。局部迭代后检测自由面和过渡面与当前皮肤三角面的交叉。以实际相交面的最深见证点为约束，按衣物重心权重和逆质量分配修正，保持固定顶点不动，不增加接触厚度；若见证点没有可移动权重，则不投影该点。之后重新查询最近点并修正顶点穿透。面接触仅应用于经过闭合、连通、朝外绕序验证的内置人台。外部人台与未通过验证的网格保留原逐顶点接触。
- **运动边界**。全程使用绑定姿势下的脚部最低关节高度作为地面基准。避免回到直立时切换地面高度产生速度脉冲。动态预览中的人体和碰撞体共用骨骼矩阵，静态预览仍使用原有的地面逻辑。
- **子步**。`substeps` 表示每个 60 Hz 基准帧的目标子步数。实际细分为 `ceil(dt × 60 × substeps)`，限制在 1 至 32 次。CLI 接受 1/960 至 1/15 秒的输出步长。
- **时间步无关指数阻尼**：子步末尾按 `(1 - damping)^(sub_dt / (1/120))` 衰减速度并限幅至 `2.5 m/s`，与摩擦及材料迟滞独立开关。
- **确定性序列**：固定 2.0 s `extend (0–0.25s) → flex (0.25–0.85s) → hold (0.85–1.15s) → return (1.15–2.00s)`，`extend` 与 `return` 终点为完全相同的直立 `APose`。所有约束按确定性索引顺序构建，`reset()` 后重放结果逐位一致。

## CLI 复现

```sh
cargo run --locked --release -p reachin-cli -- dynamic-experiment \
  --spec docs/tension-v1.json \
  --preset sheer_20d_black \
  --region knee \
  --dt 0.0166667 \
  --ablation \
  --out exports/dynamics-knee
```

复验某个已保存的项目配方时，将 `--spec … --preset …` 替换为 `--recipe <path.rsk.json>`。这条路径使用配方原有的人台、裁剪和工业参数；不传 `--region` 时沿用配方内区域（未设置时为膝部）。若选区不包含自由顶点，命令明确拒绝，不输出一份全零报告。

输出目录包含：
- `report.json`：运动学基线、主实验（primary）、消融实验、时间步扫描、相邻积分频率对比（refinement）及硬件和网格信息。每个报告关键帧的 `surface_contact` 分别统计活动带（3 个自由顶点）、过渡面（部分自由顶点）和固定区（无自由顶点）的总三角形数与接触人体表面的三角形数。运动学基线也用相同分组，方便与动态解对照。
- `markers.csv`：左腿解剖标记点（膝部 6 个、脚踝 4 个）逐帧相对皮肤滑移与法向抬升。
- `keyframes/`：`extend`、`flex_peak`、`hold_end`、`return_end` 的织物 OBJ，以及 `flex_peak` 时刻的人体与纯运动学对比 OBJ。

`peak_max_slip_mm` 指命名标记点的峰值滑移；`worst_penetration_mm` 指自由顶点进入 1.4 mm 接触包络的最大深度，不是面穿插深度。关键帧表面检测直接比较该时刻衣物与人体的三角形，触碰也计入；不检测完全埋在人体内但未与表面相交的面、帧间穿透或自碰撞。零接触数不等于任意姿态无穿插。动态实验的报告计时包含关键帧检测开销。

## 同姿态的动作历史对照

加上 `--ablation` 后，实验在原有的 480 和 960 Hz 扫描中各增加两次独立求解。每次从同一初始状态开始，沿用主实验的摩擦、材料迟滞、阻尼、接触和迭代设置。默认预览和未带此选项的 CLI 仍走原序列。

| 路径 | 动作 | 可比较的关键帧 |
| --- | --- | --- |
| 直接屈曲 | 0.25–0.85 s 从 0 屈到 100% | 作为两组对照的共同参照 |
| `reload` | 0.50 s 到 60%，0.60 s 回到 40%，0.85 s 到 100%。各段均按 smoothstep 插值，此后动作与直接屈曲完全相同 | 伸直、峰值保持、保持结束、复位 |
| `stationary` | 全程直立，持续进行动态求解，允许初始贴合自行调整 | 伸直、复位 |

`report.json` 的 `history_runs` 保存四次追加求解的指标。直立组的阶段名和关键帧名仅标识采样时刻。`markers.csv` 和 OBJ 仍仅输出主实验。`history_comparison` 记录以下配对量，单位均为 mm。

- `position_rms_mm` 在 960 Hz 下按焊缝后的自由节点逐个计算两条路径的三维位置差，再取均方根。原有的 `return_residual_mean_mm` 衡量相对蒙皮的平均偏移，包含初始贴合影响，不能直接当作动作造成的位移。
- `wrinkle_rms_mm` 对压缩区计算同样的差值。每个节点取自身抬升减相邻自由节点平均抬升，保留正负号，避免相邻波峰和波谷互换时抵消。没有可用压缩节点时返回 `null`。
- 两个 `*_refinement_rms_mm` 字段先求各频率的逐节点路径差 Δ，再求 RMS(Δ₉₆₀ − Δ₄₈₀)。当这个变化与路径差相当或更大时，当前步长不足以支持稳定的历史效应判断。它只衡量步长敏感性，不能给出真实误差上界。

### 复位时的对照结果

用上面的命令分别运行膝部和脚踝。Windows x64、Ryzen 9 7945HX、Release、内置 CC0 人台、启用面接触、每子步 8 轮。两区均有 2790 个 LOD0 顶点。膝部有 558 个自由节点，其中 210 个参与褶皱比较，脚踝分别为 308 和 116 个。下表取 2.0 s，单位为 mm。

| 区域 | 与直接屈曲比较 | 位置差 RMS | 位置差随步长减半的变化 | 褶皱差 RMS | 褶皱差随步长减半的变化 |
| --- | --- | ---: | ---: | ---: | ---: |
| 膝部 | 全程直立 | 1.36888 | 0.02420 | 0.06064 | 0.00172 |
| 脚踝 | 全程直立 | 0.59237 | 0.00276 | 0.19472 | 0.00078 |
| 膝部 | 局部回弯后再加载 | 0.01154 | 0.02362 | 0.00070 | 0.00210 |
| 脚踝 | 局部回弯后再加载 | 0.00450 | 0.00477 | 0.00052 | 0.00056 |

在 0.20 s，两组对照的位置差和褶皱差均为零。960 Hz 下，全程直立组最终相对蒙皮的平均偏移仅为膝部 0.00474 mm、脚踝 0.00287 mm，直接屈曲组分别为 1.02405 和 0.52812 mm。初始贴合不足以解释完整屈伸后的偏移。两种屈曲路径之间的复位差却与步长影响相当或更小，当前实验无法可靠区分这次局部回弯留下的痕迹。

以上结论限于这组标称参数和复位后 0.25 s 的观察窗口。加载速度也随路径改变，不能将差异单独归因于材料迟滞，或推断永久变形。目标实物仍需按 #19 做配对测量。

## 摩擦、回复与网格验证

以下离线验证复用上述标称配方和人台，每子步 8 轮，使用面接触。第一条测试随常规单测运行，后两条按需显式运行，避免给每次构建增加数分钟开销。仅修改离线测试或其工作流时，单独的 Linux CI 运行这两项长耗时实验，汇总与已记录 Windows CSV 按相同键比较的数据差异；不在每次普通构建中运行，也不要求跨平台逐位一致。并发实验按行输出，行序随调度变化。可用 [cycles.csv](../validation/dynamics/cycles.csv) 和 [mesh.csv](../validation/dynamics/mesh.csv) 的首行识别各列，按区域、频率、工况或网格及采样时刻对齐。

```sh
cargo test --locked --release -p reachin-geometry --lib coulomb_threshold
cargo test --locked --release -p reachin-geometry --lib recovery_audit -- --ignored --nocapture
cargo test --locked --release -p reachin-geometry --lib mesh_audit -- --ignored --nocapture
```

### 摩擦和回复

在各向同性局部系统中固定法向载荷，分别把切向载荷设为静摩擦上限的 99.9% 与 100.1%。对 μ = 0.05、0.35、0.65 和 120、240、480、960 Hz 对应的惯性对角项，前者均粘着，后者均滑动并满足动摩擦系数 0.85μ。这个测试只验证单次接触更新。整段动作另用标记点峰值滑移检查趋势。

| 区域 | 频率 Hz | 峰值滑移 mm，μ = 0 / 0.35 / 0.65 | 默认复位残余 mm | 无摩擦 | 无迟滞 | 无数值阻尼 | 无迟滞且无摩擦 |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 膝部 | 240 | 18.723 / 18.294 / 17.863 | 1.0281 | 1.0702 | 0.0048 | 1.0297 | 0.0047 |
| 膝部 | 480 | 18.637 / 18.213 / 17.818 | 1.0228 | 1.0496 | 0.0050 | 1.0227 | 0.0048 |
| 脚踝 | 240 | 4.998 / 4.724 / 4.535 | 0.5258 | 0.5173 | 0.0029 | 0.5266 | 0.0028 |
| 脚踝 | 480 | 4.994 / 4.701 / 4.527 | 0.5278 | 0.5208 | 0.0028 | 0.5277 | 0.0028 |

表中最后五列均为首周期末自由节点相对蒙皮的平均距离。各开关以 μ = 0.35、迟滞开启、阻尼 0.02 为参照。CSV 中依次对应 `nominal`、`frictionless`、`elastic`、`undamped`、`elastic_free`，另有 `high` 表示 μ = 0.65。去掉摩擦后残余依然存在，单独关闭迟滞后两处残余都降至初始贴合量级。关闭显式速度阻尼仍保留隐式积分和接触投影带来的数值耗散。

### 连续五周期

每轮只把动作时钟退回 0 s，保留位置、速度、皮肤锚点和材料历史。相邻周期按相同节点比较复位位置。首轮没有前一轮，日志的周期差列填 0。动能按所有自由节点的求解质量和更新后速度求和，单位为 μJ。

| 区域 | 频率 Hz | 第 2 与第 1 周期位置差 RMS mm | 第 5 与第 4 周期位置差 RMS mm | 首轮 → 第五轮峰值动能 μJ |
| --- | ---: | ---: | ---: | --- |
| 膝部 | 240 | 0.03016 | 0.00058 | 1056.04 → 1062.36 |
| 膝部 | 480 | 0.03321 | 0.00094 | 1065.32 → 1063.24 |
| 脚踝 | 240 | 0.00605 | 0.00015 | 65.72 → 64.35 |
| 脚踝 | 480 | 0.00633 | 0.00093 | 66.24 → 64.96 |

末两轮的位置差均小于 0.001 mm，但中间过程并非逐轮单调下降。测试要求末轮差小于首个周期间差且低于 0.01 mm，各轮峰值动能低于首轮的 110%。这些是固定场景的回归界限。动作有外部做功，速度也有限幅，这项检查无法证明总机械能守恒或长期稳定。

### 网格细化

在同一 LOD0 上连续两次将三角形沿边中点一分为四，插值皮肤权重，保留原始节点和人体碰撞体。膝部自由节点为 558 → 2234 → 8979，脚踝为 308 → 1254 → 5060。两次对比都把解采样回最初的节点，沿用最初的压缩区邻域和有符号抬升，比较整片起伏的空间差异。该方法看不到只出现在新增节点上的短波褶皱。

下表单位为 mm。每格左值比较原网格与第一次细分，右值比较第一次与第二次细分。CSV 的 `tick` 除以 `hz` 得到采样秒数，穿透列为截至该时刻较细网格的自由顶点最大包络穿透。

| 区域 | 频率 Hz | 时刻 s | 位置差 RMS | 褶皱差 RMS |
| --- | ---: | ---: | ---: | ---: |
| 膝部 | 240 | 0.90 | 0.568 → 1.796 | 0.095 → 0.301 |
| 膝部 | 480 | 0.90 | 0.540 → 0.373 | 0.084 → 0.048 |
| 脚踝 | 240 | 0.90 | 0.418 → 0.236 | 0.044 → 0.024 |
| 脚踝 | 480 | 0.90 | 0.407 → 0.152 | 0.044 → 0.024 |
| 膝部 | 240 | 2.00 | 0.365 → 2.015 | 0.028 → 0.100 |
| 膝部 | 480 | 2.00 | 0.205 → 0.385 | 0.018 → 0.032 |
| 脚踝 | 240 | 2.00 | 0.101 → 0.282 | 0.022 → 0.037 |
| 脚踝 | 480 | 2.00 | 0.080 → 0.073 | 0.024 → 0.013 |

240 Hz 时，第二次细分反而放大了两区的复位差。提高到 480 Hz 后，两区在峰值保持时的相邻网格差均下降，但膝部复位时的位置差和褶皱差仍随细分增大。网格测试检查共同节点对应、全部自由节点逐步有限性、两级步长计数及顶点接触界限，测试通过不代表跨网格收敛。细分同时改变节点质量、弯曲边、接触采样和固定迭代预算下的求解误差，当前数据无法单独归因。需要跨网格预测前，应先在各级网格分别检查步长、迭代数和质量下限的敏感性。

### 实测边界

#19 需要同一目标样本的环向和轴向加载、卸载及重载曲线，记录拉伸速率和保持时间。另需测定对应接触面的静摩擦阈值、动摩擦和弯曲响应。保留未参与拟合的重复屈伸序列，比较相同标记点的峰值滑移及复位后不同等待时间的残余。当前数值不能作为实物公差、永久变形或长期疲劳的依据。

## Studio 实时预览

在「材质 → 力学」的「静态接触与动态仿真 (VBD)」卡片中开启「局部动态仿真 (VBD)」，选择「膝部」或「脚踝」，可调节摩擦系数 `μ`、弯曲刚度、数值阻尼与材料迟滞开关。可点击「播放序列」「暂停 / 继续」「重置」。切换配方、人台、裁剪或关闭动态开关时会自动可靠重置并回退原静态预览。

Studio 每次绘制最多推进 1/60 秒仿真时间。渲染较慢时播放也会变慢。CLI 在末帧缩短步长，使所有序列在 2.0 秒结束。

## 原逐顶点接触的实测基线（Windows x64 / AMD Ryzen 9 7945HX，Release）

下列消融、计时和步长减半数值均来自引入面接触前的 VBD 求解，不能用来推断新版面接触的运行成本或贴合效果。

网格规模：`558` 自由顶点 / `3345` 总顶点，`1796` 拉伸边，`1822` 弯曲边，`2310` 碰撞三角形；默认 `substeps = 2`（目标 `sub_dt = 1/120 s`）、`iterations = 8`。

| 工况 | `dt` (s) | `μ` | 迟滞 | 阻尼 | 耗时 (ms/帧) | 峰值滑移 (mm) | 峰值压缩褶皱 (mm) | 最大穿透 (mm) | 复位残余均值 (mm) |
| --- | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `kinematic_baseline` | 0.01667 | 0.35 | ✓ | 0.02 | 2.96 | 0.10 | 0.19 | 0.54812 | 0.00 |
| `default_dynamic` | 0.01667 | 0.35 | ✓ | 0.02 | 13.34 | 18.39 | 1.72 | 0.00010 | 1.11 |
| `low_friction` | 0.01667 | 0.05 | ✓ | 0.02 | 14.08 | 18.74 | 1.78 | 0.00010 | 1.15 |
| `high_friction` | 0.01667 | 0.65 | ✓ | 0.02 | 16.23 | 17.83 | 1.61 | 0.00010 | 1.06 |
| `elastic_no_hysteresis` | 0.01667 | 0.05 | ✗ | 0.02 | 16.16 | 19.09 | 1.43 | 0.00010 | 0.02 |
| `undamped_low_friction` | 0.01667 | 0.05 | ✓ | 0.00 | 17.14 | 18.76 | 1.79 | 0.00035 | 1.17 |
| `dt_1_60s` | 0.01667 | 0.35 | ✓ | 0.02 | 17.95 | 18.39 | 1.72 | 0.00010 | 1.11 |
| `dt_1_120s` | 0.00833 | 0.35 | ✓ | 0.02 | 8.23 | 18.39 | 1.72 | 0.00010 | 1.11 |
| `dt_1_240s` | 0.00417 | 0.35 | ✓ | 0.02 | 8.32 | 17.94 | 1.59 | 0.00010 | 0.99 |
| `dt_1_480s` | 0.00208 | 0.35 | ✓ | 0.02 | 8.14 | 17.84 | 1.57 | 0.00010 | 0.99 |
| `dt_1_960s` | 0.00104 | 0.35 | ✓ | 0.02 | 7.89 | 17.83 | 1.56 | 0.00010 | 0.99 |

上表为内置 CC0 人台的膝部结果。运动学基线跳过约束，表中摩擦、迟滞和阻尼仅表示输入配置。默认 60 Hz 与 120 Hz 两行都执行 240 个子步。每帧耗时还需乘以输出帧数，才能比较同一段动作的总成本。

## 步长减半验证

将上面的 `--region knee` 改为 `--region ankle` 可复现脚踝结果。`report.json` 中的 `refinement` 只比较实际积分次数翻倍的相邻档位。每秒取 120 个相同时刻，按名称匹配左腿标记点，对三维位置差的模计算均方根。膝部共 1440 个样本，脚踝共 960 个。其余列是各档完整输出的指标绝对差，单位均为 mm。

| 区域 | 积分频率 Hz | 轨迹 RMS | 峰值滑移差 | 褶皱峰值差 | 复位均值差 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 膝部 | 120 → 240 | 0.6341 | 0.4492 | 0.1325 | 0.1135 |
| 膝部 | 240 → 480 | 0.1376 | 0.0961 | 0.0261 | 0.0020 |
| 膝部 | 480 → 960 | 0.0299 | 0.0063 | 0.0087 | 0.0005 |
| 脚踝 | 120 → 240 | 0.0961 | 0.0193 | 0.0000 | 0.0077 |
| 脚踝 | 240 → 480 | 0.0220 | 0.0079 | 0.0000 | 0.0015 |
| 脚踝 | 480 → 960 | 0.0053 | 0.0025 | 0.0000 | 0.0006 |

对照实验只修正地面基准并保留原 XPBD 求解器，在 480 → 960 Hz 时膝部和脚踝的轨迹 RMS 分别为 3.916 和 1.702 mm。改用 VBD 后，两处误差均随步长减半而下降。将迭代次数从 8 提高到 16，最后一档的误差分别降至 0.0197 和 0.0025 mm。由于预张力和摩擦的处理也有变化，默认膝部复位残差从约 0.19 mm 变为 1.11 mm，不能据此推断实物回复更准确。

运行 `cargo test --locked --release -p reachin-geometry --lib trajectory_converges_under_step_halving` 可在内置人台上复验两个区域。测试要求轨迹 RMS 逐档下降，最后一档的轨迹 RMS 与峰值滑移差低于 0.1 mm，褶皱峰值差和复位均值差低于 0.05 mm。以上为默认场景的数值回归容差，未涵盖任意材料、动作和网格。

## 局限

- 首版仅求解膝部或脚踝局部带，未覆盖整件连裤袜的跨区域耦合与织物自碰撞。
- 当前为单线程 CPU 求解。启用面接触后，本轮膝部主实验约 22 ms/帧，脚踝约 12 ms/帧（60 Hz 输出，两区并行运行）。如需评估整件实时求解，应在固定硬件上单独测量。
- 摩擦系数、弯曲刚度与阻尼为标称值，需在 `#19` 补充目标丝袜的动态弯折与摩擦实测数据后重新标定。

## Offline nominal inner-shoe panel feasibility

The separate `shoe_contact_inputs` example and
`tools/shoe_contact_diagnostic.py` require Blender's Python BVH. They
experiment with a **local positioned inner shoe panel** over an actual
bundled CC0 mannequin and the actual stocking mesh, not a whole shoe, body
deformation, or pressure simulation. Neither tool runs in Studio, modifies
any garment file, or changes the runtime solver/export path. The experimental
output is in the selected fresh diagnostic directory only, in posed foot-local
XYZ metres. The OBJ vt records store anatomical side and source longitudinal
coordinates, **not texture UVs**. Never substitute these diagnostic OBJs for
the engineering asset or export rig.

The generator uses the selected recipe's bundled CC0 mannequin, static pose,
cut and side. It also honors the selected `export.fit_basis`: `preview_shape`
keeps the sanitized analytical thigh-squish control, while `target_neutral`
sets that control to zero before generating both body and stocking meshes,
matching the static export fit-basis policy. The schema-2 `case.json` records
`body_source`, `mannequin`, `pose`, `cut_type`, `side`, `fit_basis`,
`authored_thigh_squish` and `effective_thigh_squish` (the latter is the bounded
input to geometry, not a measured displacement). Both meshes and this metadata
are bound by the input hashes. Schema-1 diagnostic inputs lack fit provenance
and must be regenerated. The generator rejects externally supplied mannequins
and dynamic poses; it does not claim to reproduce a host mesh or rig.

The completely specified reference experiment uses 12 real posed feet
(three bundled CC0 mannequins, HighHeel and SeatedCrossed, both sides):

```sh
mkdir -p qa
cargo run --locked --release -p reachin-geometry --example shoe_contact_inputs -- \
  --reference-suite qa/foot-inputs
cargo run --locked --release -p reachin-geometry --example shoe_contact_inputs -- \
  --fit-basis-suite qa/foot-fit-basis
blender --background --factory-startup --python-exit-code 1 \
  --python tools/shoe_contact_diagnostic.py -- \
  --reference-root qa/foot-inputs \
  --fixtures tools/fixtures/shoe_contact_reference_v1.json \
  --fit-basis-root qa/foot-fit-basis \
  --out qa/foot-reference-results
```

The 12 named feet retain the Pantyhose/PreviewShape fixture with zero thigh
squish. The separate three-case ThighHigh probe retains a welt to exercise the
geometry control: PreviewShape with 0 vs 0.65 and TargetNeutral with authored
0.65. The actual complete posed body and stocking OBJ hashes must match
between zero-preview and neutral, while both authored-preview meshes must
differ. Five inconsistent provenance controls must reject. This hash comparison
is a basis-selection guard, not a measurement of shoe contact or tissue
compression; it does not apply the shoe projection to the fit-basis probe.
The results are recorded in the isolated `fit_basis_report.json`. The native
reference replay writes `reference_summary.json` with observed bounded travel,
minimum signed vertical clearances, changed-vertex distances, and the explicitly checked control counts.
All 12 source hashes must remain unchanged, rejected geometry attempts must
not create candidates, and a mismatched input hash must fail before creating
its output directory. Both reports describe geometry only.

This is a replay of named authored nominal custom-last rectangles and
interference values; it does not search for a successful solution at run time.
The replay also verifies a separately provided liner mesh and rejects loose,
invalid, interfering, unsupported or mismatched-input-hash controls. Canonical
reference labels require matching declared mannequin, pose and side; coincident
seam copies cannot move outside the selected foot region. The reference parameters were selected in a development experiment and are not
independent retail shoe measurements.

For another input, explicitly select a static HighHeel/SeatedCrossed bundled
CC0 recipe and side. Author its desired `export.fit_basis` before generating
the diagnostic input (the legacy default is `preview_shape`):

```sh
cargo run --locked --release -p reachin-geometry --example shoe_contact_inputs -- \
  --recipe design.rsk.json --side left --out qa/input
blender --background --factory-startup --python-exit-code 1 \
  --python tools/shoe_contact_diagnostic.py -- --hash-input qa/input
```

Supply a separate JSON specification with `schema: 1`, `mode:
"nominal_custom_last"`, the exact `input_sha256` object returned above,
`panel_bounds_m: [xmin, xmax, zmin, zmax]` in foot-local metres, and
`authored_interference_m` (0.0001–0.0015). Bounds must be authored for the
selected foot and pose; the reference fixture is not a universal cavity.
Run Blender with `--input qa/input --spec panel.json --out qa/fit`.

For an explicitly authored independent inner panel, choose `mode:
"provided_liner"`, omit `authored_interference_m`, and provide
`liner_sha256` plus the command argument `--liner inner_panel.obj`.
The panel must be a nondegenerate, downward-facing local surface in the
same coordinate system. This path consumes the named file, and does not
derive it from a decorative upper or synthesize a lining thickness.

The coarse geometric projection uses the actual triangulated body/stocking
and liner, preserves coincident seam positions, and rejects unsupported
regions. Maximum inward travel is 3 mm; the local skin/liner vertical
clearances are 0.2/0.25 mm, checked again after seam propagation and face
projection (1 µm numerical tolerance), and the actual nearest
changed-vertex-to-triangle distance must be at least 0.2 mm for both. The
reference replay separately rejects insufficient positive and buried negative
skin-gap control values; these controls test the signed gate, not a physical fit. Residual liner intersections, any
new body contact or body intersection in affected triangles, face reversal,
and affected-edge length ratios outside 0.8–1.2 are rejected. Face projection
is bounded to 20 steps of 0.12 mm; a rejected attempt emits a report without
candidate geometry. The panel bounds describe the initial selection footprint;
neighboring cloth triangles and coincident seam copies can move beyond it, but
all moved vertices must remain on the selected foot with longitudinal s ≤ 0.14.
These are fixed-pose static checks. Cloth self-collision is not tested.
Vertex-distance minima are samples, not continuous triangle-to-triangle
clearance guarantees; unrelated pre-existing intersections outside the affected
area are not claimed resolved.

An accepted directory contains `report.json` (including input hashes,
exact vertex displacements, before/after geometric metrics and limitations),
`inner_last.obj`, and `candidate_stocking.obj`. The nominal interference is
an authored geometric design target, not a measured pressure, stiffness or
fabric response. No stress, force, friction, hysteresis, dynamic collision,
rest material strain, mass or calibrated physical pressure is inferred.
Production integration requires a separately authored physical shoe
cavity/last, cloth rest correspondence and a validated force/constraint
model. Do not apply these diagnostic positions in an export by default.
