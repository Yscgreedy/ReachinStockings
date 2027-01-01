# Blender 5.3：实际袜体局部应变到透肤的全腿诊断

关联 [#232](https://github.com/Yscgreedy/ReachinStockings/issues/232)
和 [#218](https://github.com/Yscgreedy/ReachinStockings/issues/218)。
本流程是对生产原生绑定、局部姿态光学快照及 Cycles 真实渲染的可重跑验收，
不替换 [区域材料账本](REGIONAL_STRAIN_LEDGER.md)，不改变默认配方、材质或宿主能力。

## 验收范围

- 使用随仓库分发的 CC0 Standard 人台、实际生成的左腿 LOD0，以及生产
  `attach_native_stocking` 和 `refresh_pose_optics` 操作。受支持
  `s_end=.62`、露趾、无大腿压痕、无细分；实际覆盖从脚背到大腿下部。
  不把未覆盖的趾尖/大腿上段当作零误差。更长的切线遭遇共享或未解析源面时
  应拒绝，不可改写身份、裁源绕过或代用闭趾双腿中立图集。
- 在标准人台的原生相对形态键上施加已知的非均匀轴向位移，传递给实际
  生成袜体。「Legacy」和「Refreshed」共用完全相同的已评估位置、面
  顺序、UV、绑定和相机；仅光学快照输入从中立几何切换到实际评估几何。
  它不是扫描动作或由压力求解出来的物理形变。
- 用同一源 UV 的双边 Jacobian 独立计算环向倍率、轴向倍率、面积倍率、
  切向余弦，区分配方名义松弛参考、已穿着中立面和当前表面；相对量
  对中立面求比（剪切求差）。不把名义来源、实际几何应变和实物
  纺织标定混为一谈；不推断松弛纱长分配、未消化余量或质量守恒。
- 五段 ROI 由标准裸体在中立姿态的局部位置定义，并由相同人体三角形的
  重心坐标回读；每段分别要求正面、中角与轮廓三档有足够有效像素。
  全腿固定相机负责大腿、膝、小腿和踝；同一姿态和灯光下固定脚背特写
  提供全腿画面无法分辨的脚背中角、轮廓采样。分别登记，不拼接图像或
  混用像素坐标。拒绝反面、错误侧、无皮肤背板、深度顺序不符、过大间隙、
  二次袜体交点、亚像素皮肤覆盖不足或亮度不足；极掠射区不外推。相机射线间隙不等于实测法向接触，
  BVH/近点筛查也不等于连续碰撞证书。

## 测量方式

1. 关闭场景光源并设 Cycles `max_bounces=0`，切换同一人台为线性单位白/黑自发光。
   原地相减，量出已注册像素上的完整材质相机增益。这个设置不等于只接受相机射线；无袜
   对照必须是 1，黑对照必须接近 0。使用两组 Cycles seed；两组中
   任一出现部分覆盖的白背板像素记为排除，不做亮度比归一化。
   对照由真实 packed OpticsV1 RGB、原 Alpha 与每射线法线估算的
   独立首交点结果。这不是把屏幕亮度或肤色比当成透射率，也不等于
   物理积分透射。
2. 保持形态与相机，固定两档灯位分别捕获无袜、组合、袜体仅投影、
   无皮肤的纤维场景控制。记录线性 RGB、相对无袜差、粗糙度等快照
   改变后的合成差，保存展示 PNG。组合、纤维和投影控制不是可直接
   相加的物理分解，不叠加烘焙接触 AO。
3. 保存原始 float32 场景线性 Rec.709 EXR、报告、逐像素源面采样和
   图像哈希。恢复中立材质在同姿态下重渲必须零 RGB 差；真实打包
   场景关闭插件后重开渲染也必须零 RGB 差。

## 复跑

以下为 Linux 示例，使用干净的 Blender 5.3 独立配置目录和本提交编译的
桥接工具及 FFI：

```sh
cargo build --locked --release -p reachin-ffi
cargo build --locked --release -p reachin-geometry --example blender_native_stockings
python3 -m unittest discover -s tools -p test_strain_gradient_metrics.py
work=$(mktemp -d)
target=$(realpath "${CARGO_TARGET_DIR:-target}/release")
export BLENDER_USER_RESOURCES="$work/home"
export BLENDER_USER_SCRIPTS="$BLENDER_USER_RESOURCES/scripts"
mkdir -p "$BLENDER_USER_SCRIPTS"
blender --background --factory-startup --python-exit-code 1 \
  --python plugins/blender/test_full_leg_strain_optics_addon.py -- \
  "$target/examples/blender_native_stockings" "$work/evidence" "$target/libreachin_ffi.so"
```

成功标志是 `BLENDER53_FULL_LEG_STRAIN_PASS`。验收 JSON 包含每个 ROI
和视角的环向、轴向、面积与剪切、方向、相机间隙、覆盖 R、静态 B、Alpha、
实际白黑差分、重复误差、独立估算误差及每种灯光的 RGB 控制。
`ray_address_whole_leg.npz` / `ray_address_instep.npz` 是顶左行序：原袜体面号（缺失为 -1）、左侧为 1、
ROI 编号为 1 至 5（大腿、膝、小腿、踝、脚背）、重心坐标、
皮肤配对与有效信号遮罩、UV 和 `abs_ndotv`。三角形行序与
`source_chart.npz` 一致；`measurement_samples_<view>.npz` 的行对应
`measurement_mask` 中为真的像素，按行优先，与排除了低信号的
`usable_signal_mask` 不同。滤波后的计算是纹理采样估计、
线性渲染是独立的实际观察。

这不是普通人在穿着时的软组织压迫、同腿多层、任意人台全腿、真实色彩
标定或 UE 对等的测试。报告不得把没有测量的部分标为通过。

### 从原始产物复算

独立记录成功运行日志中的 `receipt_sha256`（不要从待审文件夹重新生成
锚点），用另一个 Blender 进程读取原始 EXR、打包几何与 UV、像素
配准遮罩和两次实际 seed 响应：

```sh
blender --background --factory-startup --python-exit-code 1 \
  --python tools/replay_blender53_full_leg_strain.py -- \
  --evidence "$work/evidence" --receipt-sha256 "$trusted_capture_sha256"
```

`BLENDER53_FULL_LEG_STRAIN_REPLAY_PASS` 表示摘要中的 ROI 和两个 seed
均由原始文件复算，源位置、面顺序和角点 UV 对得上。核对的还有打包材料
的绝对可见度估算、全部应变/剪切/合成/投影/纤维 RGB 统计，以及 A/B/A
和关闭插件重开后保留 EXR 的逐像素一致性。只允许 Blender 5.3，且回读须
与原渲染版本一致。绝对首交点估算偏差
大于 0.03 的探针单独标记 `unresolved`，不能当成光学模型绝对准确；
实际材料切换的测量差与独立估算差另有更紧的 0.004 工程门限。重复
seed 证明来自像素值的非平凡区别；没有可靠小变化的格子明示
`unresolved_small_difference`，不当作拟真提升。

### 可选 v2：分离直接 Alpha 孔隙控制与完整相机响应

完整 Principled 材质在无灯且 `max_bounces=0` 的黑/白自发光背板控制中，仍可能
得到不等于 `1 − Opacity` 的相机增益。该差值不能强行解释为 OpticsV1
直透估算误差、某个独立 BSDF 叶瓣的贡献，或实物积分透射率。v1 的
完整相机估算偏差和工程差分仍保留原有定义。

设置 `REACHIN_FULL_LEG_CLOSURE_ISOLATION=1` 后运行同一验收命令，输出
`reachin-blender-full-leg-strain.v2`。在同一实际袜体、姿态、登记像素、
相机和两个 seed 下，对 Legacy/Refreshed 分别复制材质，将原有、仍由
同一 packed 数据与法线控制的 `Opacity` 接到白色 Transparent/黑色
Diffuse 的 Mix，替换复制材质的 Surface。没有修改原生产材质，也没有
把这份复制图变成产品默认选项。原材质、复制图均保留在测试专用 packed
场景可供复验；原 Alpha 路径及输入、纹理、全部原图节点与链接（除
唯一 Surface 输出）须保持一致。

v2 另外捕获无灯/黑背景/反弹上限为零、背板自发光采样关闭的
`isolated_alpha` 两组黑白 EXR。无袜背板须与原 `direct` 实际图像逐像素
一致，且换回原 Refreshed 材质的首组 seed 黑白图也须完全恢复。无袜、
Legacy/Refreshed、`direct`/`isolated_alpha`/`restored`、黑白背板、相机与
seed 都带原生 EXR `Note` 元数据（不把文字绘制到像素中）；该标识还绑定
源图表、配方、绑定、原生姿态回执、相机参数和测量遮罩的确定性 SHA256。
保留同样 15 个有效区域/视角队列、同样几何排除和低亮度/覆盖排除门限；
两种材质和两组独立 seed 均须有非平凡原始像素差异。

每个队列单独报告：

- 独立解析首交点透肤估算、原生隔离 Alpha 黑白差、完整 Principled 黑白差；
- 两组 seed 的隔离 Alpha − 解析估算均值偏差（绝对工程限 0.03）；
- 两组 seed 的真实姿态快照切换隔离 Alpha 差（独立估算差限 0.004）；
- `full_minus_isolated_rgb`：完整相机增益减隔离控制的逐像素 RGB 分布。
  只报告，不将它强行压到零，不归因于特定物理机理或作为材质设计默认值。

v2 中完整相机响应与首交点估算的绝对/差分比较只保留作为历史可比诊断，
不以它作 OpticsV1 直透绝对或差分门禁。独立 Alpha 控制须通过上述两项
工程门禁。可靠透肤梯度要求至少两个不同解剖区域的隔离材质切换响应
在两组 seed 中均达到 0.003、与独立首交点差同向且两组均值差小于 0.002，
且两组 seed 各至少一个队列的首 RGB 通道均值绝对差大于 0.009。完整相机
黑白差与灯光合成另只检查真实同几何 A/B 变化的敏感性，不规定相对于
首交点模型的方向或幅值。该隔离是用于衡量生产 Alpha 的诊断干预，不是材料的真实总
透射实验，不提供物理标定或参考照片复刻分数。

仍使用上面的独立复算命令；v1 产物继续可复算。v2 会额外验证两个真实
packed 复制图、原生 EXR 角色与 hash 完整集合、同一源/相机/遮罩 ID、所有
黑白控制与恢复、seed 独立性和全部 15 队列的隔离增益、残差及应变驱动
差值；改写角色、错误互换帧、重复 seed、改写摘要或缺少任一队列应拒绝。

### 可选：完整材质的背板光路分类（#232 / #100）

完整相机增益高于隔离 Alpha 时，先定位额外信号，再决定是否改材质。
从可信 v2 回执独立复验并重开同一个 packed 场景，只改变**自发光背板**
在哪一类 Cycles 到达射线上发光。真实的 Legacy / Refreshed 袜材质、几何、
UV 和姿态不变。使用两台登记相机、原两组 seed 和相同的 128 SPP。

分别按 Light Path 的 Camera → Diffuse → Glossy 优先级形成互斥类别；
不属于任何一类的信号归入 Other，不假定其为零。每次输出黑、单位白、
四类背板、独立权重编码背板、恢复单位白共八张 RGB float32 EXR。
分类之和须重建单位背板实际像素，按 1/16、1/4、5/8、7/8 加权后须
重建另一张实际编码背板图；两项逐像素舍入容差均为 1e−5。仅检查总和
无法检出类别互换。单位黑白差须逐像素等于原 v2 的对应 seed/state，
恢复图也要与单位图完全一致。每张 EXR 的非叠加 Note 绑定源 v2 pin、
相机、材质、seed 和类别。完整重放校验全部 64 帧、两种材质各自的
15 个 ROI、两组种子的逐类 RGB 以及相机类与原隔离 Alpha 的差。
不把没有可分辨信号的类别当成错误，也不把相机类强行拟合到解析值。

已有 v2 文件时，以下两个操作分别使用**新的**输出目录和独立保留的可信哈希：
```sh
blender -b --factory-startup --python-exit-code 1 --python tools/blender_backing_path_probe.py -- \
  capture --source "$work/evidence" --source-sha256 "$trusted_v2_sha" --output "$work/backing"
blender -b --factory-startup --python-exit-code 1 --python tools/blender_backing_path_probe.py -- \
  replay --source "$work/evidence" --source-sha256 "$trusted_v2_sha" --output "$work/backing" \
  --receipt-sha256 "$trusted_backing_sha"
```

在当前 Standard 左腿露趾场景中，大腿下段轮廓 Refreshed 红通道的完整
单位白增益约 0.131。背板仅对相机类发光时约 0.056，与原隔离
Alpha 控制约 0.056 一致到该区域均值的几万分之一；Diffuse 类约
0.015、Glossy 类约 0.060。两 seed 重现。这里分的是**到达这个发光背板
时的渲染器路径类型**，不是分离袜体的主镜面、Coat、Sheen 等单一叶瓣，
也不表示默认灯光下的最终画面有 0.060 来自某一物理机制。不能把工程
背板试验当作真实织物 BRDF、积分透射、实物接触或跨宿主一致性验证。
本流程不修改生产材质，不以消除完整增益−隔离 Alpha 的差作为调参目标。

### v2 可选逐面配对复算（#232 / #218）

在 Blender 5.3 Hosted 环境按上文生成 v2 捕获后，以原始日志的可信散列复算。
新文件须在证据目录外，不允许覆盖。省略该选项时仍执行原流程。

```sh
python3 -m unittest discover -s tools -p 'test_strain*.py'
blender --background --factory-startup --python-exit-code 1 \
  --python tools/replay_blender53_full_leg_strain.py -- \
  --evidence "$work/evidence" --receipt-sha256 "$trusted_capture_sha256" \
  --face-report "$work/face-response.json"
```

捕获时，按配对人体三角形交点的重心坐标还原中立人体上的位置，由该位置划分区域。
逐面复算沿用可信 v2 捕获的配对身份和区域标签，不重新投射射线，也不从袜面独立推断
解剖分区。须从可信捕获日志另取 SHA-256；输出的 `receipt_sha256` 仅供追溯，
不能充当签名或独立的真实性证明。展示图像值和完整材质相机增益都不能当作物理透射率。

仅在全部原有验收通过后写出。核对五区三档各组的面内像素数之和加上
`fallback_excluded` 等于 `usable_pixels`。任一状态回退到 baked Alpha 的射线
均排除，整组回退标为不可观测；趾尖和大腿上段不在采集范围。原有缺组拒绝仍生效。
按相机、部位、视角档与 `source_chart.npz` 零起始面号读取，每面给出相对中立的
环向、轴向、面积倍率与剪切余弦差，及同组同面射线的平均角度和两态 coverage R。
各差值先逐射线用 Refreshed 减 Legacy，再按像素等权平均。首交点估算为标量，
两组线性 RGB 按 seeds 顺序分别列出隔离 Alpha 和完整材质的白减黑背板增益变化。
同面可跨组，单像素面也保留；报告供定位对应关系，不能据此认定单面显著性、
覆盖率独立因果效应或实物透射率。

### 在 Native Blender 中按需验收

同仓 PR 在创建时将 `<!-- reachin-full-leg-v2 -->` 放入正文，或在下次提交前
加入标记。单独修改正文不会触发工作流。仅在 Native 已选中运行时，
`shard-native-rig` 在已有检查之后复用同一 Blender 5.3、桥和 FFI，
用两个独立配置目录完成一次 v2 捕获及一次复算。新增捕获和复算步骤限时
15 分钟，仍受整个作业的时限约束。普通 PR、外部 fork 和 main 推送不跑此渲染。
相同入口也可在已备好上述构建产物的干净检出中执行：

```sh
python3 ci/blender/full_leg_v2.py "${CARGO_TARGET_DIR:-target}/release" "$work/full-leg-v2"
```

输出目录必须尚不存在。入口读取捕获进程唯一成功标记的散列，核对当前提交、
脚本和构建产物，再交给独立复算的 `--face-report`。它核对 15 组像素账目，
要求至少两个部位有未回退的源面。`FULL_LEG_V2_FACE_REPORT` 后依次是收据
和逐面报告的 SHA-256。Hosted 保留 `full-leg-v2-<run_attempt>` 三天，
含两次日志、证据目录和逐面报告。失败时只保留已产生的文件，不能据此认定通过。
