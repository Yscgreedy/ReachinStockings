# ReachinStockings Blender 原生插件（v0.1.0）

[文档索引](../../docs/README.md) · [导入与打包指南](docs/IMPORT_AND_PACKAGING.md) · [骨架、染色与光学验证](docs/RIG_DYE_AND_OPTICS.md)

对应路线图 [#65](https://github.com/Yscgreedy/ReachinStockings/issues/65)。本插件直接通过 Python `ctypes` 调用共享 Rust C ABI（`libreachin_ffi`，[docs/C_ABI.md](../../docs/C_ABI.md)），在 Blender 进程内生成可撤销的静态丝袜网格（LOD0），全程无需启动 Studio 或中转 GLB。

## 文档导航

| 文档 | 内容 |
| --- | --- |
| [`docs/IMPORT_AND_PACKAGING.md`](docs/IMPORT_AND_PACKAGING.md) | 冻结产品生成（`#186`）、独立区域静态光学导入（Charted Pair V1）、独立双腿交付（`#225/#165`）、已验证单腿包导入（`#165/#217`） |
| [`docs/RIG_DYE_AND_OPTICS.md`](docs/RIG_DYE_AND_OPTICS.md) | 实验性静态 LOD0 渲染密度（`#109`）、袜口与已塑形人体（`#49`）、已摆姿人体静态贴合检查、Cycles 光学验证（`#66`）、可选原生骨架绑定与会话标记（`#210`）、保留染色/SVG/局部染色编辑（`#191/#159/#222`）、单腿已绑定姿态光学快照（`#20/#180`） |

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

## 模块结构

| 文件 | 职责 |
| --- | --- |
| [`reachin_stockings/__init__.py`](reachin_stockings/__init__.py) | `bl_info` 与注册/注销入口 |
| [`reachin_stockings/abi.py`](reachin_stockings/abi.py) | `reachin_ffi` 动态库发现、版本兼容检查、句柄生命周期与只读访问 |
| [`reachin_stockings/bilateral.py`](reachin_stockings/bilateral.py) | 独立双腿静态交付（`#225/#165`），不将重叠解释为叠穿 |
| [`reachin_stockings/body_session.py`](reachin_stockings/body_session.py) | 已保存人体标记会话输入（`#210`），用于原位置 Standard 普通或显式保留染色绑定 |
| [`reachin_stockings/charted_pair.py`](reachin_stockings/charted_pair.py) | Charted Pair V1 独立区域静态光学包校验与导入 |
| [`reachin_stockings/color_space.py`](reachin_stockings/color_space.py) | 5.3 工作色域、核心 RGB 往返和纹理 interop 约定 |
| [`reachin_stockings/dye_editor.py`](reachin_stockings/dye_editor.py) | 保留 PNG/SVG 染色层编辑与新绑定包保存（`#190/#159`） |
| [`reachin_stockings/engine_capabilities.py`](reachin_stockings/engine_capabilities.py) | Blender 5.3 Cycles / EEVEE 材质输入回读与能力快照 |
| [`reachin_stockings/frozen_snapshot.py`](reachin_stockings/frozen_snapshot.py) | 摘要锁定的 ProductLibrary 快照导入（`#186`，调用可信本地 CLI） |
| [`reachin_stockings/geometry.py`](reachin_stockings/geometry.py) | 静态人体网格提取、对象变换与坐标系往返、原生 Mesh 与自定义法线/UV 构建、原位重建 |
| [`reachin_stockings/highlight_controls.py`](reachin_stockings/highlight_controls.py) | 场景配方主高光显式覆写编辑 |
| [`reachin_stockings/knit_axis.py`](reachin_stockings/knit_axis.py) | 原生与受管导入共用的滤波 UV 针织方向着色节点 |
| [`reachin_stockings/materials.py`](reachin_stockings/materials.py) | 原生 Principled BSDF、Optics V1、分层法线、打包贴图和缺失通道降级 |
| [`reachin_stockings/multi_item_abi.py`](reachin_stockings/multi_item_abi.py) | 可选多件 C ABI 封装，仅复制缓冲在 bundle 作用域外存活 |
| [`reachin_stockings/native_attachment.py`](reachin_stockings/native_attachment.py) | 版本化显式原生 LOD0 骨架绑定与染色绑定 |
| [`reachin_stockings/operators.py`](reachin_stockings/operators.py) | 检查核心库、加载 `.rsk.json`、可撤销生成/重建、独立已验证单腿包导入算子 |
| [`reachin_stockings/pose_fit.py`](reachin_stockings/pose_fit.py) | 所选静态人体的有界 LOD0 顶点内穿筛查 |
| [`reachin_stockings/pose_optics.py`](reachin_stockings/pose_optics.py) | 同侧原生姿态光学快照材质副本生成（`#20/#180`） |
| [`reachin_stockings/properties.py`](reachin_stockings/properties.py) | 插件偏好（库路径）、对象关联（`source_object` / `generated_object`）与场景配方属性 |
| [`reachin_stockings/recipe.py`](reachin_stockings/recipe.py) | `#60 sheer_20d_black` 默认配方与面板参数双向同步 |
| [`reachin_stockings/render_budget.py`](reachin_stockings/render_budget.py) | 可选静态 LOD0 三角面数预算配方与回执契约（`#109`） |
| [`reachin_stockings/ui.py`](reachin_stockings/ui.py) | 3D 视口侧栏面板 `Reachin` |
| [`build_zip.py`](build_zip.py) | 打包可安装 `.zip`，可选将 `libreachin_ffi` 打入 `lib/<platform>/`；直接收录两个独立单腿包校验/导入共源模块 |
| [`test_blender_addon.py`](test_blender_addon.py) | 后台无界面完整回归脚本 |
| [`test_single_leg_addon.py`](test_single_leg_addon.py) | 已安装 ZIP 单腿包独立导入入口与回滚、重开验收 |
| [`render_cycles_optics.py`](render_cycles_optics.py) | 后台 Cycles 出图与 #62 线性响应验证（#66） |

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

## 原生网格与场景边界

- 首次生成不必载入配方：直接使用 #60 冻结样本。复制人台再生成会得到独立袜网；只更新与来源双向关联的结果。
- 输入使用原始静态网格，不烘焙修改器或角色动画。支持平移、旋转、正比例或非等比缩放、场景长度单位（人台局部 +Z 向上、−Y 朝前）。选择人台后，已载入配方的磁盘人体路径及轴/单位设置不参与生成，生成对象保存有效 Z-up 米制配方；选择内置人台则忽略外部人体设置。镜像/剪切请先在副本中应用，非 Object 模式、跨场景共享或库链接对象会明确拒绝。
- 原生 UV 保持核心的左下原点；#60 报告换算为文件的 (u, 1−v)。有切线时原生网格同时保留本地坐标的 `reachin_tangent` 和 `reachin_tangent_sign` 点属性，不以 Blender 自动生成的切线代替原始数据。
- 设置好新几何及材质后才替换旧网格。回归用主动注入的构建错误验证原对象、数据块和关联仍在。完整复跑见 `.github/workflows/blender-native.yml`，使用已打包的共享库（无偏好和环境变量覆盖）、Blender 5.3.0 及十处冻结样本。另以独立 Y-up 米制 ABI 调用比对非等比缩放、厘米场景中的全部顶点及绕序。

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

## 范围边界与未测项

- **首版边界**：不接管角色骨架。完整原生生成与光学门禁固定 Linux Blender 5.3.0；其它宿主和设备以各自验证报告为准。
