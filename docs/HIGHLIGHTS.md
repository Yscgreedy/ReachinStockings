# 主高光与微结构（#95）

Studio 材质页的「主高光与微结构」提供四个独立开关。配方字段位于 `textile`。缺省、JSON `null` 或 CLI `auto` 使用旧行为，数值 0 为显式输入。所有输入限定在 [0, 1]。不改变 C ABI 布局。

| 配方字段 | CLI | 作用 |
|---|---|---|
| `anisotropy_override` | `--anisotropy` | 直接指定 OpenPBR 主各向异性，绕过自动材质倍率。Studio 显式值取消额外张力偏置，仍按方向集中度过滤，并按指定值混合方向散射与 GGX。零值保留主镜面，涂层和微闪仍可有方向性。 |
| `axis_rotation_override` | `--axis-rotation` | 以半圈为单位，0 与 1 等价。0.5 使主轴转 90°。烘焙时在 UV 空间旋转双角矩，保留覆盖与抵消。Studio 在局部反射坐标系旋转主 GGX 和单丝反射，保持透射、涂层与微闪原坐标系。 |
| `micro_normal_override` | `--micro-normal` | 对已有纤维起伏的微法线斜率乘以该值，0 展平微法线，1 保持原值。保留宏观法线、褶皱和位移。Studio 距离过滤后可能看不到细节。 |
| `roughness_variation_override` | `--roughness-variation` | 在均匀主粗糙度与局部调制结果间插值，0 使 ORM.G 均匀，1 保留旧调制。保留 0.12 至 0.92 的采样范围。Studio 写实与风格化的主镜面条形灯随该设置变化，保留的涂层条形灯仍用自动形状。Studio 使用过程纹理与未解析方差，和烘焙值可能有差异。 |

主高光宽度由 `--specular-roughness` 控制，强度由 `--specular-weight` 控制，涂层另用 `--coat-weight`、`--coat-roughness`。各向异性改变能量分布，同一视角的峰值也会随之改变。粗糙度和方向烘焙不会改写 Optics V1。微法线仍能影响最终着色法线和可见反射。

```shell
cargo run --locked -p reachin-cli -- export --preset sheer_20d_black --out target/highlight-demo --optics-v1 --specular-roughness 0.32 --specular-weight 1 --anisotropy 0.85 --axis-rotation 0.5 --micro-normal 0.6 --roughness-variation 0.3
```

## 保留已有配方的高光编辑

不必重新导出网格才能试材质。新命令生成一个普通的 .rsk.json 文件，只编辑 textile 中的 specular_roughness_override 和 specular_weight_override，未触及成员的 JSON 原始值（包括高精度数字、自定义元数据及不透明的嵌套内容）不经数值重编码；根对象和 textile 对象的键会重新排版、排序，不保证原始文件字节一致。这两层不接受重复成员名，避免对歧义字段执行编辑；其他嵌套内容仍由原配方解析器验证。输入须是当前配方 schema 的有效配方，输出必须是不存在的新文件。不会覆盖输入、既有配方/文件、目录或链接，也不会创建材质节点。

| 名义外观起点 | 主粗糙度 | 主镜面权重 |
|---|---:|---:|
| soft-highlight-v1 | 0.50 | 0.65 |
| muted-highlight-v1 | 0.53 | 0.36 |

这两种只是可编辑的工程外观起点，并非真实纺织物的测量标定、生产工艺或普适的丝质定律。配方不会修改底色、透肤、Denier、针织结构、人体、姿态、涂层、Sheen、各向异性或纹理分辨率。

```sh
cargo run --locked --release -p reachin-cli -- material-look list
cargo run --locked --release -p reachin-cli -- material-look apply --recipe original.rsk.json --profile soft-highlight-v1 --out soft.rsk.json
cargo run --locked --release -p reachin-cli -- material-look apply --recipe soft.rsk.json --specular-weight 0.45 --out custom.rsk.json
cargo run --locked --release -p reachin-cli -- material-look apply --recipe custom.rsk.json --specular-roughness auto --specular-weight auto --out auto.rsk.json
```

也可选定 profile 并在同一命令内提供某个显式控制，显式值优先。不选 profile 时，未指定的控制保持原配方（包括缺省、null 或显式零）。auto 删除对应可选覆盖字段，恢复自动模型；0 是明确的零值，不是 auto。要恢复原先自定义的控制，请保留并重新载入原配方，不要将 auto 误认为恢复旧的手工数值。

Blender 5.3 中选定原来的人台，在 Reachin 侧栏使用 **Load Recipe JSON** 载入新文件，启用 **Rebuild Material** 并重新生成即可。**Follow Knit Direction** 仍是独立的 Cycles 方向图选项，不会被 profile 隐式打开。其他消费普通配方及这些独立参数的宿主可继续使用其原有导入路径；这里不新增引擎或 ABI 能力。

生产回归使用原有公开 CC0 中立样本，实际 CLI → 安装版原生生成 → 固定灯光的 Cycles 线性 EXR。比较原配方、仅粗糙度、两档 profile、Auto 回退，核对真实 ORM.G、Principled 主镜面权重、其他五张贴图、网格/UV 与用户人台不变；删除测试配方并禁用插件后重开打包 .blend 再渲染。工程上验证可以独立调节高光并保留非目标数据，并不代表真实照片匹配、任意灯光、任意人台或其他宿主的视觉效果已经验收。

## 在 Blender 直接编辑高光

Reachin 侧栏启用 **Rebuild Material** 后打开 **Edit Highlight Controls**。
可分别调整主粗糙度、主镜面权重、Coat 粗糙度、各向异性、针织轴转角、微法线强度和
局部粗糙度变化。每一项都独立选择 **Keep**（保留）、**Auto**（删除覆盖）或
**Set**（写入 0 到 1 的明确值）。例如 **Set 0** 可展平微法线或使局部粗糙度均匀，
不等于恢复 **Auto**。开关和建议的起始数值不会自动写入配方。

应用只更新场景中的配方；不覆盖载入的 JSON 文件、不动当前袜体或材质，也不修改其他
配方字段的原值。重新 **Generate** 才会烘焙并替换生成材质。针织轴旋转需要开启
**Follow Knit Direction**，使用受支持的针织结构并在 Cycles 中观察；它不会偷偷
改变渲染器或开启 Coat、Sheen。旧场景与旧配方的默认表现不变。

已在安装版 Blender 5.3 上核对 UI 与 CLI 给定同样主粗糙度/权重时，网格、
烘焙贴图及线性渲染一致；打包后禁用插件重开，画面保持一致。轴向与微结构控制实测
只改对应数据，**Auto** 恢复原材质。此入口不预设新的丝质参数，也不作为照片匹配结论。

## 宿主边界

- Blender 原生插件加载配方，启用微法线和针织方向后重新生成。平针薄丝和微罗纹可使用方向图。无轴图回退 UV 切线，无切线禁用各向异性，低集中度降低强度。旋转已编码到纹理，Principled Rotation 保持 0。
- UE Substrate 使用 Generate + Knit Direction 的 kind 7 纹理。Default Lit 仅使用标量与网格切线，独立微法线要求相应生成路径。参见 [UE 材质说明](../plugins/unreal/docs/NATIVE_MATERIAL_V1.md)。此处仅核对代码路径，未在 UE 实测本次变更。
- 仅消费标量的 GLB、MaterialX 或历史插件无法表达整张针织方向场。Studio 的条形灯近似与 NPR 人工高光也不等同于 Cycles 反射。

## 验证

使用隔离的 Blender 用户目录，脚本会安装临时构建的插件。输出目录须为新目录。下面以 Windows 的共享库为例。

```shell
cargo build --locked --release -p reachin-ffi
blender -b --factory-startup --python-exit-code 1 --python plugins/blender/render_highlight_sweep.py -- --lib target/release/reachin_ffi.dll --out target/highlight-sweep
```

固定同一中立人台、版型、皮肤和机位，分别取 #102 CHARCOAL82D 与 MIST55D 的 textile 和 industrial 参数，显式设定主粗糙度 0.32、权重 1、各向异性 0.85。输出两份 HTML、线性 EXR、AgX PNG、配方和逐行 JSON；另存无袜及远近景。每个变体（包括宽灯、展平微法线和均匀粗糙度）单独生成匹配的零权重帧。报告列出使用的对照帧和拍摄条件，减法前校验镜头、灯宽、采样数一致，且配方仅有主镜面权重不同。默认每帧 128 采样；`--samples` 可用于较低采样的流程验证。此实验不复现 #102 的冻结展示姿势，不能据此确定照片里的物性。

以左侧腿的线性亮度减去该变体的匹配零主镜面对照，取同时有效的掩码，逐行取垂直 9 行中位数，再用 [0.25, 0.5, 0.25] 横向平滑。以行内最低值为基线，插值求半高全宽。分母为有效掩码宽度。报告平坦、截断、多个半高区间及掩码不足的行，不将这些行算作有效单峰。差分仍包含采样噪声和 BSDF 能量分配变化，不是独立 BSDF 分量读回。过去共用基线零权重帧的变体差分不可作为主瓣宽度的证据。

### Studio 条形灯的主镜面与涂层

在写实和风格化 PBR 下，主粗糙度和局部变化只调整主镜面条形灯。涂层条形灯沿用未编辑配方的自动基础粗糙度、局部调制和涂层参数。这样在主镜面权重为零时，扫描主粗糙度不会改变剩余亮带。已有显式主粗糙度且带涂层的配方可能看到亮带变化，主粗糙度和局部变化都用 Auto 时仍使用原合并路径。此修正不涉及其他宿主或光学透射。

Windows CI 沿用生产着色器离屏测试。固定 384×384 机位、20D 黑色预设、涂层权重 0.6 和涂层粗糙度 0.3，在全腿对比 Auto、0.18 和 0.65，在近景对比局部变化开关。主镜面关闭时检查保留涂层，开启时要求主镜面有响应。RGBA16Float 任一 RGB 通道差值超过 `0.00003 + 0.002 × max(|a|, |b|)` 计一个变化像素，保留涂层最多允许 24 个。此测试只约束编辑时的高光稳定性，未测量参考照片的峰位或带宽。

```sh
REACHIN_REQUIRE_TEST_GPU=1 cargo test --locked -p reachin-gpu --lib roughness_variation_does_not_reshape_retained_coat_in_beauty -- --nocapture
```

## 冻结姿态下的双腿高光连续性

与上面的中立扫参互补，`tools/blender_highlight_profiles.py` 接受**已有的打包工程**。
保留人体、袜体、相机、道具和灯光，先录制无袜对照；每个材质条件用相同 seed 渲染
主镜面开启与 `Specular IOR Level = 0`，再用独立 seed 重复整对。输出场景线性
Rec.709 EXR、同帧显示 PNG、独立左右腿射线掩码和每条横截面的 JSON。
只在内存里动实验材质，原 .blend、配方和运行时默认值不变。

```sh
blender --background --disable-autoexec local_frozen_scene.blend --python-exit-code 1 \
  --python tools/blender_highlight_profiles.py -- --garment "Stocking" --backing "Mannequin" \
  --out target/posed-highlight --samples 128 --percentage 60 --roughness-mix 0.35 0.50
PYTHONPATH=tools python -m unittest tools/test_highlight_profiles.py
```

- 掩码是实际几何的首交点，不是 Alpha，也不是透射率。按中立网格 X 的符号分配
  左右腿（+X 为左），混合跨侧三角形不参与。检查每侧单独投影，比对近腿、人台、
  鞋或裙摆遮挡；遮挡后看不见的部分**不重新定义为整条腿宽**。
- 默认按指定人台中立 Z 切片推导五个显示姿态锚点。若输入不是此约定，可用
  `--tracks` 提供每侧 `{"mask_id": 1, "anchors_px": [[x,y], ...]}`，
  以左下角像素中心为原点，顺序大腿、膝、小腿、脚踝、脚背；脚背不可见可省略末点。
  这些是已登记的几何/像素采样位置，不是自动人体语义识别。
- 沿中心线的局部垂直方向采样，只取双线性邻居均为该腿的区域。扣除两肩线性
  基线，以半高交点插值获取宽度（像素和可见/完整腿宽比例）。报告断带、位置跳跃、
  多个半高区、边界截断、无峰、低信噪和遮挡。只有可分辨单峰参与有效连续长度，
  被遮挡/未观测的脚背不会被标成通过。独立重复仅估计数值噪声，不代表真实物性误差。
- `--roughness-mix FRACTION CONSTANT` 只为实验将同一个 ORM.G 与给定常量混合，
  对照该条件自己的零镜面帧。差分包含着色能量重新分配和蒙特卡洛噪声，不能当作
  独立纤维 BSDF。任何候选的连续性若未在相同掩码、光照及噪声条件下提高，不更新默认值。

### #102 固定摄影棚的间接交叉检查

`tools/measure_reference_studio_highlights.py` 从 #102 同一灯位的
bare、native 和独立 seed repeat 三组捕获读取哈希绑定的 float32 EXR 与首交点掩码。
须提供捕获方另行保留的 manifest SHA；不能从未知或已编辑的文件现场计算以代替来源验证。
默认核对 EXR 中的角色 Note、样本数、灯位和 seed，与曝光无关；完整但没有标记的历史
捕获需显式 `--allow-legacy-unstamped` 并单独标注，不与带角色标记的数据混合。
按 [Blender 渲染通道文档](https://docs.blender.org/manual/en/5.3/render/layers/passes.html)，
这里分析 Glossy Direct × Glossy Color 的描述性形态；不可与主镜面开关差分混算，
也不声称它只含纤维（皮肤、涂层等也可能参与）。没有独立 seed 的材质候选只作观察。

```sh
# NumPy 和 OpenEXR Python 用于离线读回，无需安装到插件。
python tools/measure_reference_studio_highlights.py --studio /path/to/private_capture \
  --manifest-sha256 <capture-producer-retained-sha256> \
  --rigs strip broad rim --out target/studio-highlight.json
```

有第二组采样时，保留原首帧 `continuity`，另报 `repeat_agreement`。例如 101 像素宽的
截面里，窄峰移动 20 像素可能只改变两个采样点，差值 P90 仍为零。两帧在同一截面
各自去基线、判峰并以同一 P90 检查信噪。可测截面的 `repeat_band` 保存第二帧结果，
双方均为单峰时给出第二帧减首帧的峰位和半高宽差（`seed_peak_delta_px`、
`seed_fwhm_delta_px`，沿截面正方向计峰位）。共同连续长度要求两帧同站峰位差、
各帧相邻站峰位变化均不超过既有 `max_center_step_fraction`（默认 0.12，按各站
首末采样点间距归一化）。`breaks` 列出每个不合格站及跳变落点，遮挡不跨接。
宽度变化仅作记录。无重复帧不输出共同指标。此检查不替代更多种子或实物验证。

### 真实材料参照：Bonn AppBench 0412

[University of Bonn AppBench 0412](https://cg.cs.uni-bonn.de/btf/APPBENCH/html/mat0412.html)
是实际低光泽 stretch nylon 平片。[数据文档](https://cg.cs.uni-bonn.de/data/bonn-svbrdf-database)
说明 TAC7 辐射校正、线光源矩形几何与遮挡编码。按其研究许可在本地准备
`mat0412.txt`、`mat0412_calibration.mat`、`mat0412_lls.exr` 和
`mat0412_xyz_rot000.exr`，不把原始数据随仓库分发。提取器固定文件 SHA、
中心 9,800 像素共同区域、cv02、两个转台方位及 14 个标称光源角。

```sh
# 研究用读取器需要 NumPy、SciPy、OpenEXR。
python tools/measure_bonn_nylon_lobe.py --research-input /path/to/private_bonn_0412 \
  --out target/nylon-angles.json
blender --background --disable-autoexec local_frozen_scene.blend --python-exit-code 1 \
  --python tools/blender_bonn_nylon_coupons.py -- --garment "Stocking" \
  --scanner target/nylon-angles.json --out target/virtual-nylon-coupon
```

虚拟平片以实测灯角、灯四角和相机位置复现，仍使用现有插件材质，
用同几何单白 Lambertian 归一化再比较去基线的峰位、半高宽及形状。
这是受控角度**对照而非标定**：平片不是两款连裤袜、panchromatic 与 Rec.709
响应不同、没有独立纤维透射/工艺/姿态证据，也不能将角度半高宽与腿部图像像素宽直接换算。

独立带戳材质复跑（Blender 5.3、两个冻结配方/姿态、45% 摄影棚尺寸，20 spp，
seed 31/32；不是照片配准）：条形灯下 MIST 光学候选左腿可判定单峰 59/64→64/64，
最长不间断 95.60→170.28 px；右腿 53/55 与 107.60 px 不变，两个脚背未观测。
CHARCOAL 的 soft 档左腿 81/108→78/108、最长 107.27 px 不变，右腿不变；
不能因高光变软就宣称连续性改善。单独混合 65% 常量粗糙度在冻结旧灯下也未通过
全腿改善（CHARCOAL 左腿 33→31 个可判定截面，MIST 主镜面差分低信噪）。
因此保留原有可选档，不推广为默认，不把局部差异解释为实测材质匹配。

### 条形灯材质候选复跑（独立补充）

正式 #102 摄影棚的材质候选只有原 seed；不修改其捕获目录、42 帧或配方。
若须判断候选变化是否超过数值噪声，另用原始样本配置、制作方独立提供的完整摄影棚
manifest SHA 以及生成该摄影棚的可信 A 工具版本执行：

```sh
blender --background --disable-autoexec --factory-startup --python-exit-code 1 \
  --python tools/capture_material_repeat.py -- \
  --fixture /path/to/private_sample_config.json \
  --studio /path/to/verified_studio --studio-manifest-sha256 "$STUDIO_SHA" \
  --studio-runner tools/reference_studio --out target/strip-repeat
python tools/material_repeat_proof.py \
  --studio /path/to/verified_studio --studio-manifest-sha256 "$STUDIO_SHA" \
  --supplement target/strip-repeat --supplement-manifest-sha256 "$REPEAT_SHA" \
  --out target/strip-repeat-proof.json
```

`STUDIO_SHA` 与 `REPEAT_SHA` 分别来自各自产生方独立保存的 manifest，不可从编辑后的
捕获文件重新计算以冒充原值。补充捕获复验原始 A 工具两文件哈希、原始工程及配方、
场景/材质图、灯位和整个几何首交点数组；仅重跑当前候选的原 seed 和独立 seed+1，
直接复用带原始角色标记的 bare/native/repeat。两张新 EXR 有单独的补充角色标记，
包含原摄影棚及材质帧哈希。读回不仅校验原始哈希和角色，还分别核对原 seed 的
Combined、Glossy Direct 与 Glossy Color 原始 float32 RGB 数值完全一致，
拒绝仅乘积相同的伪回放及无实际差异的重复帧。再按相同掩码计算前述连续性。
这次 MIST 结果才具有候选自身重复噪声对照；仍是固定条形灯条件，非三灯普适结论。
