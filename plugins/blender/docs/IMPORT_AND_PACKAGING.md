# Blender 插件导入与打包交付

[Blender 插件总览](../README.md) · [文档索引](../../../docs/README.md)

## 从冻结产品生成静态袜款（#186）

1. 按 [ProductLibrary 示例](../../../docs/PRODUCT_LIBRARY.md) 用 `product-library index`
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

## 独立双腿交付（#225/#165）

安装包含新共享核心的 ZIP，在 Blender 5.3 Object Mode 下打开
`Reachin > Independent Bilateral · LOD0 > Generate Independent Left + Right Stockings`，
选择 [MultiItemRequestV1](../../../docs/schemas/multi-item-request.v1.schema.json) 本地 JSON。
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
[安装版验收](../test_independent_bilateral_addon.py) 含两种配方及完整请求示例。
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
[`reachin_single_leg_package.py`](../../../tools/reachin_single_leg_package.py)
与 [`import_single_leg_blender.py`](../../../tools/import_single_leg_blender.py)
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
[单腿包 Blender Handoff](../../../validation/single-leg-v1/BLENDER_HANDOFF.md)。

命令式安装插件后，也可在 Object mode 使用
`bpy.ops.reachin.import_single_leg_package(filepath="/absolute/package/single_leg_manifest.json")`
或指定 `directory="/absolute/package"`；非 Object 模式不可执行。
