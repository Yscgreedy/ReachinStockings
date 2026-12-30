# ReachinStockings Blender 原生插件（v0.1.0）

对应路线图 [#65](https://github.com/Yscgreedy/ReachinStockings/issues/65)。本插件直接通过 Python `ctypes` 调用共享 Rust C ABI（`libreachin_ffi`，[docs/C_ABI.md](../../docs/C_ABI.md)），在 Blender 进程内生成可撤销的静态丝袜网格（LOD0），全程无需启动 Studio 或中转 GLB。


## 从冻结产品生成静态袜款（#186）

1. 按 [ProductLibrary 示例](../../docs/PRODUCT_LIBRARY.md) 用 `product-library index`
   核对实例、产品与材料修订，用 `freeze` 输出单实例 JSON。对可信原件运行
   `sha256sum trial.json`（PowerShell 可用 `Get-FileHash trial.json`），独立保存摘要。
2. 在插件偏好 **Trusted Product Library CLI** 指定同版本可信 `reachin-cli`
   或 `reachin-cli.exe` 的绝对路径。CLI 需单独安装，插件 ZIP 只附带原生库。
3. 选择 **Bundled #60 Mannequin**，打开 **Rebuild Material**，点击
   **Generate Frozen Product**，在文件选择器的选项中填入原件的 **Trusted SHA-256**，
   选择快照并确认。此操作会更新当前内置人台的受管袜款及材质。
   面板配方保持原样，之后点击普通 **Generate / Rebuild** 会再次使用面板配方。
   **Follow Knit Direction** 是宿主显示选项，不属于冻结配方；与普通生成入口一样，
   此开关控制可选的针织方向贴图，不改变冻结配方、材料修订或其摘要。

插件把已核对的原始字节通过标准输入交给 CLI。Rust 复查类型、引用和修订，
只接受 1 MiB 以内、与 `freeze` 输出逐字节相同、可无损转换为旧版配方的单实例库。
不接受重排 JSON、多实例目录、外部人体、名义棉袜或毛圈样品，也不自动修正超范围参数。
CLI 返回配方后，由原有 C ABI 在 Blender 内生成。对象的
`reachin_stockings.recipe_json` 保存实际配方，`reachin_stockings_meta`
的 `frozen_product` 保存身份、来源声明、依赖指纹和摘要。保存的静态结果可离线重开，
再次从快照生成仍需原件和 CLI。摘要不验证签名或授权，勿从待鉴别文件本身提取可信摘要。
本入口不承诺其他宿主或实物外观一致。

Linux 安装版验证（从仓库根目录执行）：

```sh
cargo build --locked -p reachin-cli -p reachin-ffi
python3 plugins/blender/test_frozen_snapshot_addon.py --blender /absolute/path/to/blender --cli target/debug/reachin-cli --lib target/debug/libreachin_ffi.so --out /absolute/path/to/new-qa-dir
```

## 独立区域静态光学导入（Charted Pair V1）

Blender 5.3 的 Cycles 中，使用 **Reachin → Verified Charted Pair → Import
Verified Charted Pair (Static Optics)**，选择显式中立导出目录中的
`chart_delivery.json`。目录应保留同一输出的三个原始文件：

```sh
reachin-cli export-charted-pair --recipe neutral-pantyhose.rsk.json --out neutral-charted
# 可选对照，只改变左侧独占区域的主粗糙度：
reachin-cli export-charted-pair --recipe neutral-pantyhose.rsk.json \
  --left-specular-roughness 0.82 --out left-roughness
```

此入口调用新可选 ABI，在内存中用保留的已解析 neutral 配方及两个独立粗糙度参数
**重新生成并逐字节核对三份文件**。编辑后的文件、仅重新计算哈希的 GLB、旧
/ 不同平台或不同构建的非同源结果均拒绝导入；不会自动重新绑定或降级到标准
glTF 材质。需要时在匹配当前插件核心的导出器重新生成整个目录。验证有
1 MiB 配方、12 MiB 回执、96 MiB GLB 等输入上限，沿用 charted-pair
的三区域与贴图范围限制。

成功时新建一个本地静态中立网格（不更新既有资产或材质），保持原始 GLB
render vertex 顺序、原始面序、三个材质域的索引归属、文件 UV、原始法线/切线
属性和四路骨骼影响；Blender UVMap 作 `(u, 1-file_v)` 转换，正权重进入
命名 vertex groups。源 inverse-bind matrices 原样保留在资产回执中。
**没有生成 Armature 或 live pose 绑定**，不承诺可编辑焊接、动画、碰撞、动态
物理仿真，亦不把导入对象认作人体。

三个各自独立的原生材质与十五张打包纹理直接使用验证通过的 material-local
OpenPBR 数据及 OpticsV1：BaseColor RGB/sRGB、Alpha/linear、其他纹理/Non-Color。
OpticsV1 的角度不透明度替代 baked Alpha（静态 Alpha 是回退输入），不额外乘
透射或重复应用拉伸。宏法线已经是 GLB 的 +Y；微法线按自己的声明转换。沿用
现有 native Cycles 切线、颜色管理、宏/微法线层叠，并不假称新的纤维 BSDF。
原始 pattern UV 及域内重叠没有改写；源码地址图的唯一性证明不是这个材质路径的一部分。
保留 .blend 后不依赖源目录，且不会覆盖用户已有节点或资产；再次导入创建新对象与
独立材质。普通 glTF 导入、原生生成、已有 ABI 默认行为不变。

## 可选线圈方向（#95）

勾选 **Rebuild Material → Follow Knit Direction** 并重新生成。平纹尼龙与微罗纹将微法线的平铺坐标用于方向图，以过滤后的双角向量长度缩放 Principled 各向异性，将半角恢复为 UV 中的无向轴，并经 Blender 自身的 Mikk 切线空间转换连接 Principled Tangent。经 Cycles 的本征切线基恢复镜像 UV 的副切线符号，再在世界空间重建正交基；非均匀对象缩放不会改变同一世界网格上的方向角。不以法线轴上的同向旋转代替。当前方向响应仅验证 Cycles，不承诺 Eevee 的各向异性高光支持。材质摘要显示 `micro_knit_axis`。此选项默认关闭，仅影响 Blender 材质；共享烘焙对所支持的织法仍生成该纹理（4 × 微纹理分辨率² 字节），关闭时 Blender 不读取或打包该纹理。旧库或不支持的织法沿用 UV 切线，缺少切线时沿用各向同性。

该方向取自单位拉伸的重复线圈和包覆角，未跟随姿势逐点更新。它近似纱线反射方向，不包含单丝散射或闪光。方向图的覆盖率不额外乘入透明度。

## Blender 5.3 色彩管理

核心配方与 ABI 的 RGB 仍为 **线性 Rec.709**，取值 0–1；Blender 文件的工作色域不写入
配方。Base Color 面板提供工作色域中的临时取色器，读取不会改动配方，编辑时只转换
一次回核心色域；已有 ID 属性 `base_color` 始终保留原线性 Rec.709 数值。原生材质生成
时将有物理色彩含义的 RGB 输入转换到当前文件工作色域，默认 Linear Rec.709 走精确
恒等路径。支持 Blender 内置 Linear Rec.709、ACEScg 和 Linear Rec.2020；相同 interop
身份的自定义 OCIO 配置须提供标准纹理色彩空间。未知、缺失或失效配置明确拒绝材质重建，
不替用户修改全局 OCIO 或色域。宽色域取色器选到超出核心可表示的颜色会保留原配方并
显示错误；仅容许浮点矩阵转换造成的极小边界误差，不进行隐式色域压缩。

BaseColor 贴图仍保持原 sRGB 编码 RGB 字节和线性 Alpha；ORM、Optics V1、法线、
线圈方向及 16 位凹凸数据保持原编码，通过 5.3 的 interop ID 标记，不做色彩转换。
本约定仅针对生成/重建原生材质，不改变导出的核心数据，也不重新解释用户手工修改的旧材质；
主动变更工作色域后如有需要请重建托管材质。实际验收区分颜色/数据边界、配方往返和
不同渲染器的最终外观，不将此修复宣称为物理材料标定。

## 模块结构

| 文件 | 职责 |
| --- | --- |
| [`reachin_stockings/__init__.py`](reachin_stockings/__init__.py) | `bl_info` 与注册/注销入口 |
| [`reachin_stockings/abi.py`](reachin_stockings/abi.py) | `reachin_ffi` 动态库发现、版本兼容检查、句柄生命周期与只读访问 |
| [`reachin_stockings/color_space.py`](reachin_stockings/color_space.py) | 5.3 工作色域、核心 RGB 往返和纹理 interop 约定 |
| [`reachin_stockings/recipe.py`](reachin_stockings/recipe.py) | `#60 sheer_20d_black` 默认配方与面板参数双向同步 |
| [`reachin_stockings/geometry.py`](reachin_stockings/geometry.py) | 静态人体网格提取、对象变换与坐标系往返、原生 Mesh 与自定义法线/UV 构建、原位重建 |
| [`reachin_stockings/materials.py`](reachin_stockings/materials.py) | 原生 Principled BSDF、Optics V1、分层法线、打包贴图和缺失通道降级 |
| [`reachin_stockings/properties.py`](reachin_stockings/properties.py) | 插件偏好（库路径）、对象关联（`source_object` / `generated_object`）与场景配方属性 |
| [`reachin_stockings/operators.py`](reachin_stockings/operators.py) | 检查核心库、加载 `.rsk.json`、可撤销生成/重建、独立已验证单腿包导入算子 |
| [`reachin_stockings/ui.py`](reachin_stockings/ui.py) | 3D 视口侧栏面板 `Reachin` |
| [`build_zip.py`](build_zip.py) | 打包可安装 `.zip`，可选将 `libreachin_ffi` 打入 `lib/<platform>/`；直接收录两个独立单腿包校验/导入共源模块 |
| [`test_blender_addon.py`](test_blender_addon.py) | 后台无界面完整回归脚本 |
| [`test_single_leg_addon.py`](test_single_leg_addon.py) | 已安装 ZIP 单腿包独立导入入口与回滚、重开验收 |
| [`render_cycles_optics.py`](render_cycles_optics.py) | 后台 Cycles 出图与 #62 线性响应验证（#66） |

## 打包与安装

最低宿主 Blender 5.3.0；原生插件与新导出包导入脚本不再维护 Blender 4.x。
CI 固定 Blender 5.3.0，其他宿主版本与设备不因最低版本设置而自动获得验收。
新导出脚本在 Reachin 材质元数据包含合法布尔 Thin Wall 与完整有限织物光学扩展时，按该布尔值接线并将 Principled Transmission Weight 置零，与原生 Alpha 织物遮挡路径一致。缺失或非法元数据保留 GLB 导入器原有透射设置；不宣称真实薄壁透射或宿主间物理等价。

```sh
cargo build --locked --release -p reachin-ffi
python3 plugins/blender/build_zip.py \
  --lib target/release/libreachin_ffi.dylib \
  --out target/reachin_stockings_blender.zip
```

在 Blender 中：`Edit > Preferences > Add-ons > Install from Disk...` 选择生成的 ZIP 并启用 `ReachinStockings`。如需覆盖核心库位置，可在插件偏好设置中指定 `Core Library Path` 或设置环境变量 `REACHIN_FFI_LIB`。

## 独立双腿交付（#225/#165）

安装包含新共享核心的 ZIP，在 Blender 5.3 Object Mode 下打开
`Reachin > Independent Bilateral · LOD0 > Generate Independent Left + Right Stockings`，
选择 [MultiItemRequestV1](../../docs/schemas/multi-item-request.v1.schema.json) 本地 JSON。
两件必须都可见，分别声明 `left`、`right`、各自 `item_id` 和 `design_id`；
`inner_to_outer` 必须是两件 ID 的排列，并仅用于核对记录，不代表光学顺序。
使用局部场景中 1 米/Blender unit，Blender 与 ABI 的约定固定为：

```json
{
  "source_units": "m", "source_up": "y_up", "source_handedness": "right_handed",
  "canonical_from_source": [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1],
  "host_units": "m", "host_up": "z_up", "host_handedness": "right_handed",
  "host_from_canonical": [1,0,0,0, 0,0,1,0, 0,-1,0,0, 0,0,0,1]
}
```

把上表作为请求的 `space_transform`，另设 `contract_version: 1`，
`layering_mode: "disjoint_or_single"` 和两个 `items`，其中每项 `recipe` 是完整的
共享配方对象。采用内置 `cc0_female_standard`、放松中立姿态、`target_neutral`，
使用无配件的独立袜口；宏纹理范围 256–1024，微纹理 64–1024。
[安装版验收](test_independent_bilateral_addon.py) 含两种配方及完整请求示例。
可由脚本直接调用 `bpy.ops.reachin.generate_independent_bilateral(filepath="/absolute/request.json")`。

每次生成独立的 collection，两个可单独选取、隐藏和编辑的袜体、两套原生材质和
打包纹理，及一个双方 ABI 原生预览一致的中立人台。衣件保存原始侧别、设计和实例 ID，
不会改写已存在的人台、对象或配方。新路径缺少 ABI、收到重叠、无效配方或材质错误时
明确拒绝，不落入旧静态生成；第二件出错也不保留第一件。此入口不消费编辑 ABI、
未绑定动画或额外 LOD，也不是同腿叠穿、物理碰撞、联合覆盖、UE 等价或拟真验收。
旧静态和单腿入口保持原状。

## 导入已验证单腿包（#165/#217，独立于原生生成）

Blender 5.3 的 Object 模式下，侧栏 `Reachin > Verified Single-Leg Package · LOD0`
点击 **Import Verified Single-Leg Package**，选择实际 `single-leg --chart-map`
生成目录中的 `single_leg_manifest.json`。也可明确选择该包目录。
输入为本地绝对路径（或者已有保存位置的 .blend 的 `//` 相对路径），
不猜测工作目录、不读取任意 JSON 文件或网络路径。可提供已知可信的
LOD0 Package SHA256 固定所读七文件快照；校验哈希并非签名认证。

此入口不需要加载共享核心 DLL/so/dylib；可使用不带 `--lib` 的同一个
`build_zip.py` 安装包（原生 Generate / Rebuild 仍需要本地核心库）。
打包时将独立 CLI 伴随脚本使用的
[`reachin_single_leg_package.py`](../../tools/reachin_single_leg_package.py)
与 [`import_single_leg_blender.py`](../../tools/import_single_leg_blender.py)
原源文件直接放入插件命名空间，插件走相对模块导入，不向 Blender 全局
搜索路径注入仓库路径，也不维护第二套导入器。源码目录直接安装的旧
ABI 生成方式不变；此新入口应使用构建的 ZIP。

每次导入都是独立的新 owner collection（一个袜网和一个中性参考骨架）。
沿用 Blender 标准 glTF 网格、UV、蒙皮、材质和已打包纹理；稀疏松弛针织
chart 只作为独立 CORNER 诊断与 Text 精确地址归档，**不会**改写活动 render
UV、材质节点或自动调用新织花。旧配方、生成对象关联、核心库状态与 FFI
设置不被此入口改动。没有新增 undo/redo 承诺；失败仅回滚本次新数据块。
这是 LOD0 交付的标准 glTF fallback，不是原生 Optics V1/物理接触/动画
或跨宿主视觉等价。完整支持边界与源数据合同见
[单腿包 Blender Handoff](../../validation/single-leg-v1/BLENDER_HANDOFF.md)。

命令式安装插件后，也可在 Object mode 使用
`bpy.ops.reachin.import_single_leg_package(filepath="/absolute/package/single_leg_manifest.json")`
或指定 `directory="/absolute/package"`；非 Object 模式不可执行。

## 后台回归命令

```sh
TMP_BLENDER=$(mktemp -d)
BLENDER_USER_RESOURCES="$TMP_BLENDER" /Applications/Blender.app/Contents/MacOS/Blender \
  --background --factory-startup --python-exit-code 1 \
  --python plugins/blender/test_blender_addon.py -- \
  --lib target/release/libreachin_ffi.dylib \
  --write-report target/blender-addon-v1-report.json
rm -rf "$TMP_BLENDER"
uv run tools/asset_contract.py --report target/blender-addon-v1-report.json
```

## 原生网格与场景边界

- 首次生成不必载入配方：直接使用 #60 冻结样本。复制人台再生成会得到独立袜网；只更新与来源双向关联的结果。
- 输入使用原始静态网格，不烘焙修改器或角色动画。支持平移、旋转、正比例或非等比缩放、场景长度单位（人台局部 +Z 向上、−Y 朝前）。选择人台后，已载入配方的磁盘人体路径及轴/单位设置不参与生成，生成对象保存有效 Z-up 米制配方；选择内置人台则忽略外部人体设置。镜像/剪切请先在副本中应用，非 Object 模式、跨场景共享或库链接对象会明确拒绝。
- 原生 UV 保持核心的左下原点；#60 报告换算为文件的 (u, 1−v)。有切线时原生网格同时保留本地坐标的 `reachin_tangent` 和 `reachin_tangent_sign` 点属性，不以 Blender 自动生成的切线代替原始数据。
- 设置好新几何及材质后才替换旧网格。回归用主动注入的构建错误验证原对象、数据块和关联仍在。完整复跑见 `.github/workflows/blender-native.yml`，使用已打包的共享库（无偏好和环境变量覆盖）、Blender 5.3.0 及十处冻结样本。另以独立 Y-up 米制 ABI 调用比对非等比缩放、厘米场景中的全部顶点及绕序。

## 实验性静态 LOD0 渲染密度（#109）

侧栏 Static Render Density 提供 Legacy / Off（默认）、Original、4×、16× 与 Custom。三角面数统计整个袜体，不包含人台或配饰。Custom 可输入 1–131072；核心按 1×/4×/16× 的完整细分档位生成，反馈目标、实际面数与未达目标原因。Original 请求原始面数的可验证回执，Legacy / Off 则完全沿用旧行为。配方中对应 export.render_triangle_budget 字段，未设置或 null 都视为关闭。

显式预算要求核心库提供可选 reachin_assets_get_render_budget_json_v1 符号，并且回执必须匹配实际 LOD0 网格和请求。旧核心缺少符号、忽略请求、回执不一致或目标超出范围时，生成会明确失败且保留旧对象/材质；升级核心，或自行切回 Legacy / Off 继续使用旧网格。不会静默降级。对象元数据与关联配方保存验证后的回执和请求，显示实际生成面数；关闭时不新增预算字段。旧 ABI 1.0 固定结构保持兼容。

该功能仅控制导入 Blender 的静态袜体 LOD0 采样密度，不恢复曲率，不提升物理求解精度，也不保证视觉质量。现有安装 ZIP 的后台测试覆盖原档、4×/16×、自定义档位、真实原生网格面数、回执不符和旧库缺失时的回滚、材质保留及撤销，不代表高密度场景已完成视觉测试。

## 袜口与已塑形人体（#49）

选择静态人体时，默认按提供的网格拟合，不叠加配方的 `thigh_squish`。因此已建模的袜口压痕不会再被同一个参数压一次。已载入/保存的设计配方不改；生成物保存实际的 `target_neutral` 拟合配方，并保留设计参数数值。侧栏在该模式显示“Fit: supplied body”，暂不开放不生效的压痕和拟合选项。

旧场景或显式 `preview_shape` 配方，如需原来的额外袜口变形，**仅对明确未压痕的来源**开启该人体单独的 **Allow Preview Indentation**，再选择 Preview Shape。开关不是自动压痕检测；复制已启用此选项的对象后，若副本已塑形，应关闭。活体形态键或修改器的可见形状请先烘焙到静态副本，生成器读取的是原始网格，不会修改或回写源人体。Target Neutral、内置人台、CLI 与 C ABI 的既有语义保持不变。该保护仅控制 `thigh_squish`，不是通用接触或配饰求解开关。

原生 CI 先安装 ZIP，再执行 `test_cuff_fit.py`（同一隔离 Blender 配置）：

```sh
cargo build --locked --release -p reachin-export --example cuff_handoff
blender --background --factory-startup --threads 2 --python-exit-code 1 \
  --python plugins/blender/test_cuff_fit.py -- \
  --cuff-handoff target/release/examples/cuff_handoff
```

脚本使用 CC0 人台与其局部合成凹陷副本，实际点击等价的生成算子，核对 [#80 袜口数据](../../docs/CUFF_HANDOFF.md) 的拓扑、坐标、原生 UV 和裁切。比较真实 Blender 几何的采样间距、近点法线内外侧估计、三角面 BVH 重叠和袜口轮廓跨度。故意在已凹陷副本上打开旧模式作负向对照，并回切确认可无累积重建、源网格未改。报告仅为静态几何配对；不代表实物压力、真实厚度、全表面无穿透或动态软组织结果。

## 选择已摆姿人体时的静态贴合检查

**Generate / Rebuild Stocking** 保留原静态生成路径；找到明显内穿顶点或无法判定时，仅报告提示。**Generate with Static Fit Check**（Python: `bpy.ops.reachin.generate_stocking(strict_pose_fit=True)`）要求对所选人体完成 LOD0 顶点筛查。若筛查发现内穿、遇到歧义或输入不可检，则在创建网格、替换旧对象及向 Blender 拷贝贴图前取消，不改源人体或已有结果。

筛查使用传给核心的同一组静态人体三角面，以及实际输出网格转换后的顶点，计算时包含物体正向缩放及工程单位。支持单连通、封闭且绕序一致的网格；活跃形态键或修改器应先烘焙至静态副本，并关闭 Preview Indentation。超过人体/袜体顶点或 BVH 精度预算时会给出未检原因。由无符号最近距离与一致、非擦边的射线奇偶判断报告超过 **0.15 mm + 数值余量** 的内侧顶点。0.15 mm 是名义筛查阈值，未经过人体、织物或压力标定。

通过严格筛查只表示在受检 **单帧 LOD0 顶点采样**中未发现这类内穿；不证明三角面内部、源自交、完整姿态序列或动态接触无碰撞，也不表示外部鞋/座椅压力或贴合已经被求解。结果对象的 `reachin_stockings_meta.selected_pose_fit` 记录此次检测和是否要求严格通过。仅保存本次生成时的收据：此后移动、人为编辑或驱动人体不会自动复查。

CI 使用安装 ZIP + 真实核心运行 `test_selected_pose_fit_addon.py`，覆盖 CC0 中立 Standard/Generic、正向非均匀缩放与单位变换、合成深屈膝 Generic、开放体表/活跃形态键/修改器拒绝、近阈值控制、资源与选择的原子保持。该检查不改内置人台、独立原生骨架附着、CLI 或 UE 的合约。

## 范围边界与未测项

- **首版边界**：不接管角色骨架。完整原生生成与光学门禁固定 Linux Blender 5.3.0；其它宿主和设备以各自验证报告为准。

## Cycles 光学验证（#66）

先构建 `reachin-ffi`，给每次验证指定一个新输出目录。CI 的 Native Blender acceptance 和以上几何回归使用同一固定宿主。

```sh
blender --background --factory-startup --python-exit-code 1 \
  --python plugins/blender/render_cycles_optics.py -- \
  --lib target/release/libreachin_ffi.so --out target/blender-cycles-optics
```

脚本在低/高油度下渲染黑色薄袜并测试正视、斜视与无效光学分区。JSON 记录与 CPU 线性透射的误差以及独立的光泽趋势；GGX/各向异性不等同于单丝模型，也不构成实物标定。

生成贴图打包入场景；Optics V1 使用 ABI 线性 RGB8，并**替代**而非叠乘静态 alpha。无效描述或贴图回退至静态 alpha；无切线时停用切线空间法线贴图与各向异性。16 位源仅用于凹凸着色，不移动几何。启用 Rebuild Material 会重建托管材质；关闭则保留原材质及节点编辑。新材质先在未发布的网格上准备，不改用户灯光、皮肤或共用的旧材质。

验证范围以实际报告中的宿主、版本和渲染设备为准，不推断 Cycles GPU、Windows/macOS 或动态姿态已验收。跨端分层对照见 [#67](https://github.com/Yscgreedy/ReachinStockings/issues/67)。

## 可选原生骨架绑定（Blender 5.3）

安装包的 **Native Rig Attachment** 入口从特定 Standard CC0 中立体上的原始 Armature、Shape Keys 和显式左右声明，生成带生产材质的独立 LOD0 袜体。需要相匹配的 core、精确中立开趾配方和本地绑定 manifest。旧静态生成与 GLB 导入不受影响。输入格式、支持范围及回归说明见 [骨架传递文档](../../docs/RIG_TRANSFER.md#blender-53-安装版原生绑定222部分)。

### 用已保存的人体标记附着（#210）

在 **Native Rig Attachment** 中选择 **Session Left** 或 **Session Right**，分别指定
**Saved Body Session** 和 **Session Binding Manifest**。此入口只支持原位置、无染色、
精确 Standard 中立体和普通开趾 LOD0。继续使用原有 Mesh + Armature 选择、精确配方和
绑定校验。标记用于核对作者声明的部位、侧别与绑定来源；不会根据标记自动改版、移动骨骼或推断解剖。

1. 安装带匹配核心库的插件 ZIP。用 `cargo build --locked --release -p reachin-body --bin reachin-body-session`
   构建可信程序，在插件偏好设置 **Trusted Body Session CLI** 中填写该程序的本机绝对路径。
   会话与 .blend 都不能指定可执行文件。
2. 按[会话说明](../../validation/body-semantic-v1/README.md)用原始
   `crates/reachin-body/assets/mannequins/cc0_female_lower.obj` 和独立的 `host.json`
   保存校正。要求原始文件字节、米、Y 向上、+Z 朝前、零原点，左右各八个显式作者顶点。
   `host.json` 中的网格和中立姿态身份须来自选定源体，Mesh 数据块的
   `rs_semantic_revision` 须与重放后的修订一致。不要用示例的虚构身份替代实际记录。
3. 用已有普通绑定清单的 `rig` 生成新的会话绑定清单。示例假设四个输入文件在同一目录。
   只从可信本地目录读取普通文件，源 OBJ、宿主 JSON 和绑定清单各限 1 MiB，会话限 8 MiB。
   `body` 和 `host` 只接受绑定清单同目录的文件名，禁止符号链接。会话变更后须重新核对其摘要。

```python
import hashlib, json
from pathlib import Path

rig = json.loads(Path("binding.json").read_bytes())["rig"]
manifest = dict(schema="reachin-blender-session-bind.v1", rig=rig,
                body="cc0_female_lower.obj", host="host.json",
                session_sha256=hashlib.sha256(Path("session.json").read_bytes()).hexdigest())
Path("session-bind.json").write_text(json.dumps(manifest), encoding="utf-8")
```

对应的脚本操作为 `bpy.ops.reachin.attach_session_stocking(side="LEFT", filepath="/absolute/session.json", binding_path="/absolute/session-bind.json")`。
重放失败或源体不匹配时不生成袜体。成功后选中新袜体可查看源坐标、修订和逐侧校正 ID。
`reachin_body_session` 自定义属性保存重放后的文档、校正历史、导入坐标与摘要。
分享 .blend 前请检查这些作者信息。保存后离线重开读取的是保存时的快照，不启动 CLI 或自动更新。
重新绑定需要再次提供输入。**Follow Knit Direction** 沿用原有 **Attach** 的可选材质设置，
默认关闭；开启时可用的针织方向纹理随 .blend 打包。原有 **Attach**、**Dyed** 和刚体放置清单继续走原入口。

安装版复验使用仓库的合成 Armature，左膝和右足尖各一次显式修订。下例在仓库根目录运行，
需要 Blender 5.3、Linux 共享库与同版本的会话程序。原生接受门禁复用已有 Release 共享库与桥接程序，
验证左侧默认关闭、右侧开启时的实际针织方向纹理与材质连线；第二个进程在原会话移走后冷重开，
核对已打包纹理与标记快照。

```sh
set -eu
cargo build --locked -j 3 -p reachin-body --bin reachin-body-session
cargo build --locked -j 3 -p reachin-ffi
cargo build --locked -j 3 -p reachin-geometry --example blender_native_stockings
bin="$PWD/target/debug"
work="$(mktemp -d)"
export BLENDER_USER_RESOURCES="$work/home" BLENDER_USER_SCRIPTS="$work/home/scripts" BLENDER_USER_CONFIG="$work/home/config"
mkdir -p "$BLENDER_USER_SCRIPTS" "$BLENDER_USER_CONFIG"
for phase in create cold; do
  blender --background --factory-startup --threads 2 --python-exit-code 1 \
    --python plugins/blender/test_body_session_addon.py -- \
    "$bin/examples/blender_native_stockings" "$work/check" "$bin/libreachin_ffi.so" \
    "$bin/reachin-body-session" "$phase"
done
```

## 原生骨骼 + 保留染色 + 可选针织方向（#191/#159/#222 的局部连接）

在 Blender 5.3 中选择原生 Standard 中立参考 Mesh 与其 Armature，使用
`Native Rig Attachment · LOD0 > Dyed Left / Dyed Right`，显式打开以下新版本绑定文档：

```json
{
  "schema": "reachin-blender-dyed-bind.v1",
  "semantic": { "...": "与原生绑定文档相同的完整语义记录" },
  "rig": { "...": "与原生绑定文档相同的完整骨骼记录" },
  "wardrobe": { "...": "完整 Wardrobe V1，由产品与 piece 独立声明" },
  "leg_overrides": { "...": "完整 LegOverrides V1，仅所选侧活动" },
  "dye": {
    "document": "layers.json",
    "document_sha256": "<该文件的64位十六进制SHA-256>",
    "filter": "area"
  }
}
```

以上只是字段结构，实际完整示例由
[安装版验收](test_dyed_native_attachment_addon.py) 构建。染色文档是同目录的已保留
PatternLayers 文件，PNG 和受限 SVG 资源按内容寻址并核对 SHA。
可在同一文档混用，两者共享 CLI 与原生绑定的 Rust 采样器。
`center` 和 `area` 分别使用已交付的中心及受限面积采样契约，不回退。
此入口只使用 Wardrobe 与 LegOverrides 解析出的完整配方，不读取或改写场景中
普通生成界面的配方。所选侧、独立 piece、产品和中立人台必须与实际输入相符。
脚本入口为 `bpy.ops.reachin.attach_native_stocking(filepath="/absolute/binding.json", side="LEFT", dyed=True)`；
若需要真正针织方向，先显式开启普通面板的 `micro_knit_axis`，限 PlainSheerNylon
与 MicroRib，且当前渲染器必须为 Cycles（Blender 5.3 EEVEE 忽略方向输入）。必须可用当前原生 ABI；缺少功能、错误资源、无法实现方向或光学路径时拒绝，
不会静默降级为无染色/普通切向材质。

在同一个新袜体中生成染色 BaseColor、UV/切向、原生形态键和 Armature，
而不是后处理节点、重导入或修改人台。染色只改变 RGB，保持 Alpha、Optics V1、
其他纹理与几何；对象保存 `reachin_native_dyed_attachment`，含产品/侧别对应的染色源、
资源与真实输出纹理哈希，以及已解析配方。回执中的 `document` 是实际验证的
原始文件名（不保存绝对路径），`source_document_embedded` 和
`source_resources_embedded` 均为 false；原始染色文档及 PNG/SVG mask 仅是输入溯源，
实际打包的是已烘焙材质纹理。源路径无需在动画、保存、重开或渲染时存在。

CLI `single-leg --chart-map ... --dye-layers ... [--dye-filter area]` 可同时保留
LOD0 稀疏 chart 观察及实际 GLB 染色。chart 是观察数据，并不重参数化染色 UV；
`--chart-retained-lods` 与染色的组合仍不支持。旧版严格 chart-only package reader
不消费这种组合；本次原生绑定使用上述显式文档，不依赖该 reader。
不是任意身体/骨骼、多衣物叠穿、动态材料物理、全解剖 chart 或 UE 交付。

### 从已有绑定引入受限 SVG

1. 在绑定的 PatternLayers 中，将一个资源的 `kind` 设为 `svg_mask`，
   `encoding` 设为 `linear_coverage`，`content_sha256` 填原始 SVG 的小写 SHA-256。
   更新资源 revision 时同步修改引用。沿用原有侧别、piece、染色和零工艺强度。
2. 用 [pattern-layers](../../validation/pattern-layer-v1/README.md) 的
   `--svg SHA 路径` 保存到新目录，其他遮罩也须映射或按摘要放在输入旁。
   在新目录另存原绑定的副本，令 `dye.document` 指向 `layers.json`，
   `dye.document_sha256` 为这份保存后 JSON 的实际字节摘要。
3. 打开这个新绑定。原生生成器按 `svg-mask-v1-<SHA>.svg` 读取同目录原文，
   检查摘要，按固定规则重新得到 64×64 线性覆盖，不读取预览图。
   路径填色不决定纱线色，只有覆盖率参与原有染色。
   `resources` 中的 SVG 项同时记录原文摘要、栅格版本、编码、网格和
   `coverage_u8_sha256`（从顶行起逐行每像素一个字节）。
   `area` 对这个离散网格做面积合成，不能恢复网格外的细节。

[SVG 安装验收](test_svg_dye_addon.py) 使用下方编辑器测试的参数和新的输出目录，
把脚本名改为 `test_svg_dye_addon.py`。首次成功后用另一套全新 Blender 用户目录
和同一输出目录，加环境变量 `REACHIN_SVG_COLD=1` 再运行一次。第二次不安装插件，
校验源路径移走后的原生材质、打包图像及 Cycles 输出。

### Blender 编辑局部染色（#190 / #159）

1. 在 Blender 5.3 的物体模式中选择上述中立 Mesh 和 Armature。打开侧栏
   **Reachin → Native Dye Layers**，按活动侧选择 **Open Left** 或 **Open Right**，
   选择 `reachin-blender-dyed-bind.v1` 绑定文件。这个入口从已有绑定开始，
   仅接受 1–8 层带显式染色、零工艺强度的 PNG 或受限 SVG 图层。
2. 列表从后到前合成。可启停、调整线性 RGB 与染色权重、镜像 U/V、复制、
   上移或下移。移动保留 ID，副本生成独立 ID，继续引用同一遮罩。
   遮罩增益、区域、其余变换、采样方式和工艺字段沿用源数据。
3. 在 **New folder** 输入尚不存在的本地目录，选择 **Validate & Save New Binding**。
   打开和保存都调用原生生成器，需保留源对象选择。新目录包含 `binding.json`、
   `layers.json` 及内容寻址的 PNG 和 SVG。旧文件保持不变。重新打开新绑定可继续编辑。
   .blend 也会保留草稿及绝对路径，继续编辑需要保留对应源文件。
4. **Attach Saved Binding** 使用当前已保存版本生成新袜体。未保存改动不会生效。
   同一来源同侧已有绑定时须先按原生流程处理已有对象。编辑不会实时刷新、
   替换已有材质或改写普通配方。染色只作用于 BaseColor RGB，不生成针织结构。

[安装版测试](test_dye_editor_addon.py) 使用与原生绑定相同的参考人台，
核对新旧包、独立 CLI 导出的 BaseColor、错误回退和 .blend 重开。
在 Linux 仓库根目录使用 Blender 5.3 及全新用户目录复跑：

```sh
cargo build --locked --release -p reachin-ffi -p reachin-cli
cargo build --locked --release -p reachin-geometry --example blender_native_stockings
out=$(mktemp -d)
bin="$PWD/target/release"
BLENDER_USER_RESOURCES="$out/home" BLENDER_USER_SCRIPTS="$out/home/scripts" \
BLENDER_USER_CONFIG="$out/home/config" blender --background --factory-startup \
  --python-exit-code 1 --python plugins/blender/test_dye_editor_addon.py -- \
  "$bin/examples/blender_native_stockings" "$out/check" "$bin/libreachin_ffi.so"
```

### 单腿已绑定姿态光学快照（明确选择；#20/#180）

仅支持本插件新生成且保留绑定/配方/材质来源凭证的 **未分层染色 Standard
开趾 LOD0 单侧 native attachment**，工业松弛坐标与 Optics V1 已启用，Cycles
渲染，单位为米。先在原来源人台/骨骼上改变姿态，再选择唯一的袜对象，在
Reachin 面板的 Native pose optics snapshot 中点击 Generate pose material copy
(keep prior)。这是明确选择：创建新的生成材质并绑定到当前袜对象的 DATA 槽，
以前的材质自动保留为已保存的独立 datablock（fake user），其节点、贴图、设置
仍存在，可手动重新选择。相同姿态快照反复执行不增加材质。生成的是当前姿态的
一张材质快照；姿态再变化时须显式重烘焙，
不随动画实时更新。不得用于闭合全双腿/共享 UV 材质、Generic 已弯曲静态人台、
空间叠穿或保留 PNG 染色；这些路径不能平均不同衣片的局部应变。

算子重新生成精确的同侧 neutral LOD0 并逐角点校验顶点、三角和 UV。将同一
对象实际依赖图中的对应姿态坐标回到原材质坐标，拒绝不匹配的拓扑、缝合复制点
分离、无效梯度、超出相对环向/轴向/面积 [0.5, 2] 或绝对剪切变化 0.5、以及
宏图纹理中心有多个来源的 UV。有效覆盖中的变形局部量对原松弛工业图表计算，
直接用原生产纹理 baker（不重复施加 Alpha）；未覆盖的回退纹素必须与 neutral
烘焙完全相同。只对未被手改的 Reachin-managed 材质创建新的生成材质副本，不替换几何、权重、
形态键、绑定或姿态。支持原有 UV tangent/knit-axis 选择。拒绝对象级材质槽覆盖、
已编辑的共享节点/贴图/材质设置、材质动画及已改变的原始绑定/生成 driver；
人台原有形态键值与骨骼姿态可正常随用户操作或动画变化。任何验证或构图失败
保留原材质。保存的 .blend 均可查看打包纹理而不依赖原绑定/配方文件。

凭证包含 neutral chart / pose SHA、每三角相对拉伸和面积范围、宏图覆盖/变更
计数及纹理散列。它是已穿着 neutral→posed 的工程名义静态几何衍生指标，
并非实物测量、压力、自碰撞、连续运动或连续 UV 无交叠证明，也不支持
Generic 深弯坐姿场景直接应用：其两腿共享的 UV 需要独立材质图表。
