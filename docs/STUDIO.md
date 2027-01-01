# Studio 材质与预览

[启动 Studio](../README.md#预览) · [工业规格与单位](INDUSTRIAL.md) · [导出资产](EXPORT.md) · [UI 架构决策 (ADR-001)](adr/ADR-001-studio-ui-architecture.md)

> [!NOTE]
> Studio 为独立 `[lib]`-only Cargo 工作区（`apps/reachin-studio/Cargo.toml` + `Cargo.lock`），代码按无框架纯 Rust 控制器（`src/controller/`）、薄桥接层（`src/bridge/`）与 NSH 0.11.1 Native TSX 五标签界面（`App.tsx` + `ui/src/tabs/{StyleTab,MaterialTab,AccessoriesTab,BodyTab,ExportTab}.tsx`）分层；旧版 Rust UI（`src/main.rs`、`src/ui.rs`、`src/accessories_ui.rs`、`src/ui/`）已在 [#400](https://github.com/Yscgreedy/ReachinStockings/issues/400) 退役。
> Windows 启动脚本 `Launch-Studio.cmd` 统一使用 PowerShell 7 和 `nsh 0.11.1` CLI：默认无参运行 `nsh package` 在全新 `apps/reachin-studio/.nsh/out/package-…` 目录打包，检验精确 `ReachinStockings Studio/ReachinStockings Studio.exe` PE32+、app.json ID、bundle.nshc 和 ZIP 中对应文件 SHA256 后启动；`--build-only` 同样验证并输出 `studio-package-receipt.json` 而不启动（保留旧包，不递归搜索 EXE）；`--dev` 运行 `nsh run apps\reachin-studio` 提供 TSX 热重载；`--release-dev` 运行 `nsh run --release apps\reachin-studio` 跳过完整 LTO 打包以便本地快速测试，详参 [ADR-001](adr/ADR-001-studio-ui-architecture.md)。
> 开发壳层在同一个 Rust 宿主中复用控制器、视口状态和修订号；同一个视口适配器重复收到相同会话 ID 时不重建渲染器。卸载后重挂视口会创建新渲染器，重启 Rust 宿主则会丢失内存会话。无头 QuickJS 与 Rust 桥接测试覆盖全部五个标签页及状态隔离；真实 D3D12 视口及文件热更新保活需在本地 Windows 桌面另行验收。

Option A TSX 现提供「款式 / 材质 / 配饰 / 人台 / 导出」五个检查器入口，Windows 启动和打包方式见上。款式页保留 5–180D 光学旦数滑块和快速旦数，可直接输入有限范围内的非预设十进制值；不修改输入再确认不应产生配方修订。上下缘滑块松手提交，版型、露趾或原生覆盖范围发生变化时拒绝旧手势，而不是把旧归一化数值套到新范围。底部姿态控制保留八种原生预设；「内置场景」仍限六种显式静态姿态。壳层暂不绑定全局键盘快捷键，避免输入框编辑触发视口或款式命令；按钮、相机拖拽和滚轮仍可用。

在「人台 → 过渡与动画 / 关节微调」点击数值可输入精确参数：过渡时长为 0–1.2 秒，屈膝和高跟足弓为 0–1，重心偏移为 −1–1。关节输入是归一化比例而非角度或百分数文本（如 `0.237` 对应 23.7%）。直接输入不按滑块的 0.05 步距取整，仍使用原生配方浮点精度；非法输入与不修改的确认不写入配方。切换人台、已应用的外部坐标/单位、静态姿态或行走状态后，进行中的旧编辑不会直接套用到新目标。只改变既有姿态参数，不修改蒙皮或几何算法。

Option A TSX 的「人台」页可打开静态穿着回放。输入单腿包目录、分区请求及穿着快照后，按实际资产侧别载入独立回放；支持步进、目标高度/扭转调整、恢复、追加 JSON 命令及保存新的快照/诊断报告。此面板只使用同一 Rust WearController，不改变视口或材质。Windows Hosted 门禁使用同次运行的实际 400 mm CLI 左右腿包，在挂载的 TSX 中产生十份报告并逐字节与 CLI 比较；属于 headless 输入/会话/导出验证，不是实际 D3D12 窗口、热重载或渲染验收。

Option A TSX 的「款式」页还提供「内置场景」：三种内置 CC0 人台、五种版型（使用当前人台的原生袜口起始高度）、六种影棚灯光及四套内置配饰，支持清除配饰。按钮调用同一个 Rust StudioController；人台选择会清除外部人台路径、要求标记与坐标/单位设定，并按现有规则重置未应用的输入草稿及导出预算编辑状态。已提交配方的工业规格及织物参数、相机、静态穿着回放独立保留；配饰套装替换当前配饰而非追加。灯光使用既有原生内置 IBL 路径，外部 HDRI 如存在则仍优先；此面板不负责外部文件导入。Native Rust 回归验证全部内置选择及非法输入原子拒绝，挂载的 TSX 测试验证实际操作及同一会话状态。无头测试只证明配方/控制器/UI 调用，不证明人台网格生成、实际纹理上传或图像效果；后续真实宿主验收应覆盖人台、版型、灯光及配饰变化。 另有六种显式静态姿态（A-Pose、放松、重心侧移、坐姿、坐姿交叠、深蹲）、行走循环、屈膝/重心/足弓微调、归零及过渡时长（0–1.2秒）按钮。选择静态预设只结束行走循环并修改所选姿态，不重置微调；归零只恢复三项关节值，不改当前姿态、相机或过渡时长。微调按钮每次增加或减少0.1，原生控制器拒绝越界、非有限或未知命令。底部工具栏保留八种预设；若载入其他姿态，「内置场景」不自动更改它。无头验证只证明配方字段、选择状态与会话，不是当前 #433 膝关节视觉、蒙皮或碰撞修复验证，动态求解可按原有规则覆盖实际运动。 同一面板提供四种现有织法、七种图案及三种渲染风格。切换到不同织法复用原生工业默认规格与草稿重置逻辑；手动旦数保留，关联旦数按新规格重算；重复选择同一织法完全无操作（包括未提交草稿）。图案、渲染风格只通过既有窄配方更新。恢复织法不会恢复此前丢弃的自定义工业规格。无需导入纹理；这仅证明控制路径、配方与界面选择状态，不是 shader 图像、真实材质或纹理上传验收。

## 从薄袜预设开始

选择光学等效 20D 薄纱，在「材质 → 外观 → 光学外观」调节透肤对拉伸的敏感度和微纤维丝光；全部四种织法均按松弛态工业参考与双轴应变计算微观织纹。普通视距下，薄纱按整个线圈的平均覆盖率着色。点击「纱线」进入微距，查看针织孔隙、交叠和沿纱线走向变化的高光。网眼、天鹅绒和罗纹保留各自的工业包覆与结构特征。

在「材质 → 外观 → 织物组织与提花」设置花型、平铺密度和强度。旧配方中的显式装饰仍可预览和导出。需要素面款时，选择「款式 → 只移除装饰」。旧预设 ID 会生成基本款，复现旧装饰请用 `--recipe` 读取原配方。

## 材质面板

| 子标签 | 常用操作 |
| --- | --- |
| 外观 | 选择织法、纱线工艺和提花，调整颜色、肤色、透肤和丝光 |
| 纱线 | 检查截面与组分，设置包覆方式、松弛尺寸和密度 |
| 力学 | 对照双向张力曲线，设置静态接触和局部动态参数 |
| 渲染 | 选择渲染风格和调试视图，调整影棚光学、主高光与涂层，检查 OpenPBR 参数 |

开启「工程」可查看包覆常数和张力本构参数。成纱旦数联动、标称值与实测值的区别见[工业规格](INDUSTRIAL.md)。

## 高光与涂层

以下 CLI 参数接受 `0` 到 `1` 或 `auto`。省略参数会保留配方设置。

| 调整目标 | CLI 参数 | 配方字段 |
| --- | --- | --- |
| 基础涂层权重 | `--coat-weight` | `textile.coat_weight_override` |
| 主高光粗糙度 | `--specular-roughness` | `textile.specular_roughness_override` |
| 主镜面反射权重 | `--specular-weight` | `textile.specular_weight_override` |
| 基础涂层粗糙度 | `--coat-roughness` | `textile.coat_roughness_override` |
| 主各向异性 | `--anisotropy` | `textile.anisotropy_override` |
| 纤维轴旋转 | `--axis-rotation` | `textile.axis_rotation_override` |
| 微法线强度 | `--micro-normal` | `textile.micro_normal_override` |
| 粗糙度变化 | `--roughness-variation` | `textile.roughness_variation_override` |

### 基础涂层权重

Studio「材质 → 渲染 → 基础涂层覆写」允许单独减弱镜面涂层而保留油光所决定的基础粗糙度等参数；开启时从当前自动权重开始，关闭时重新随织法和油光计算。CLI 导出可用 `--coat-weight 0.0` 至 `--coat-weight 1.0` 或 `--coat-weight auto`（配方 `textile.coat_weight_override`；省略或 null 均为自动）。不传此参数会保留已保存的配方设置。它只改变 OpenPBR 基础涂层权重及 GLB、MaterialX 和 Blender 配套导入脚本读取的对应材质参数，不改变几何、透肤、贴图或基础镜面/涂层粗糙度参数；改变涂层混合强度自然会影响最终高光外观。不控制旧装饰中的局部硅胶效果或 Anime NPR 的高光条带，也不等于关闭全部镜面反射。

### 主高光粗糙度

Studio「材质 → 渲染 → 主高光粗糙度覆写」可独立设置共享基底粗糙度。也可在配方中设置 `textile.specular_roughness_override`，由 Blender「Load Recipe JSON」、UE 原生配方或 CLI 读取。CLI 的 `--specular-roughness 0.0` 至 `--specular-roughness 1.0` 覆写已保存值；`--specular-roughness auto` 恢复自动。省略或填 `null` 保留历史的织法、油光、材料和风格推导；显式 `0` 不是自动。独立值覆盖主镜面层标量，始终保留张力与织纹的局部调制；烘焙 ORM.G 及 Studio 的局部粗糙度仍限制在 0.12–0.92，不等于关闭镜面反射或做绝对无粗糙度的镜面。它不修改油光、涂层、绒光、法线、光学覆盖率或几何。旧核心虽可读取新配方但不执行此覆写，请使用包含本控制的核心重新生成。三端使用相同输入不代表渲染外观相同。

### 主镜面反射权重

独立主镜面反射权重：Studio 同名控件、配方 `textile.specular_weight_override` 和 CLI `--specular-weight <auto|0..1>` 均可控制，自动值为历史默认 1；显式 0 衰减主介质反射而不改变贴图、透肤、涂层、绒光或几何。Studio 对主 GGX/纤维高光、微闪、IBL 及软箱主反射贡献施加权重，不把被移除的主反射能量重新分配到透射；保留独立涂层、绒光、艺术化边缘和局部硅胶/线结高光。旧软箱采用主层和涂层共用的混合粗糙度，本控制仅调其中主层增益；Anime NPR 不使用该控制。原生 Blender Principled `Specular IOR Level = 0.5 × weight`，GLB 非默认值映射 `KHR_materials_specular.specularFactor`（读取器不支持扩展时保留旧反射，精确 IOR 仍在共享材质 IR）。UE 采用已有介质 F0 权重，兼容 Default Lit 路径映射可能夹限；不同宿主的掠射/多层反射及光学能量分配仍不等价。旧核心可能忽略新配方字段。

### 基础涂层粗糙度

独立基础涂层粗糙度：Studio「基础涂层覆写」、配方 `textile.coat_roughness_override` 或 CLI `--coat-roughness <auto|0..1>`，自动态恢复既有随油光及织法推导的数值，显式 0 与自动不同。它只改变共享涂层粗糙度；涂层权重、主粗糙度、主镜面权重和所有贴图保持不变。Studio 保留局部张力调制、GGX 采样下限和旧软箱混合粗糙度；Blender 与 GLB 使用 Coat Roughness / clearcoatRoughnessFactor；UE Substrate 映射为第二粗糙度而非真正独立表面涂层，兼容路径不支持涂层，不能期待相同视觉。0 即最低输入值，不表示宿主支持理想 δ 镜面。

### 主高光与微结构

Studio 的「材质 → 渲染 → 主高光与微结构」可分别覆写「各向异性」「纤维轴旋转」「微法线强度」「粗糙度变化」。关闭相应开关、配方字段缺省或为 `null`、CLI 使用 `auto`，均恢复原自动值；显式 `0` 不是自动。纤维轴旋转以半圈为单位，0 与 1 等价，0.5 对应 90°。Blender 的旋转需开启针织方向并提供有效切线，平针薄丝和微罗纹可使用方向图；无轴图回退 UV 切线，无切线禁用各向异性。UE Substrate 使用 Generate + Knit Direction 的 kind 7 纹理，Default Lit 使用标量与网格切线。各宿主回退、参数细节及验证范围见 [#95 主高光与微结构](HIGHLIGHTS.md)，本次 UE 路径仅核对源码，不代表完成视觉实测。

## 纤维束散射实验预览

在「材质 → 渲染 → 纤维束散射 · 实验预览」开启「分层反射与透射」，再按需开启「方向分布过滤」，即可对照同一配方下的视口。两项默认关闭；启动时的 `REACHIN_BUNDLE_SCATTERING=1` 和 `REACHIN_BUNDLE_FILTER=1` 仅设置初始开关值，不锁定界面。单独启用过滤无效。开关只影响当前视口，不修改配方、静态导出或宿主材质。有效针织参考域、正常写实 PBR 着色与适用包覆纱是必要条件；首个适用帧构建表可能稍慢，不支持时保持原着色路径。面板的「纤维束表已加载」只表示该绘制满足表的条件，具体片元仍需要有效应变和非零单丝权重。实验与对照方法见[分层单丝散射](BUNDLE_SCATTERING.md)及[方向分布过滤](BUNDLE_FOOTPRINT.md)。
