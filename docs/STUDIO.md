# Studio 材质与预览

[启动 Studio](../README.md#预览) · [工业规格与单位](INDUSTRIAL.md) · [导出资产](EXPORT.md) · [UI 架构决策 (ADR-001)](adr/ADR-001-studio-ui-architecture.md)

> [!NOTE]
> Studio 为独立 Cargo 工作区（`apps/reachin-studio/Cargo.toml` + `Cargo.lock`），代码已按无框架控制器（`src/controller/`）、薄桥接层（`src/bridge/`）和拆分后的视图子模块（`src/ui/`）分层；`src/ui.rs` 已降至 545 行（`#408`–`#411`）。
> Windows 常规预览与 `--build-only` 继续运行锁定依赖的 Release Rust Studio（`.\Launch-Studio.cmd`）；已安装 `nsh 0.11.1` CLI 的开发者可运行 `.\Launch-Studio.cmd --dev`（调用 `nsh run apps\reachin-studio`）体验 Option A Hybrid TSX 热重载壳层，详参 [ADR-001](adr/ADR-001-studio-ui-architecture.md)。
> 开发壳层在同一个 Rust 宿主中复用控制器、视口状态和修订号；同一个视口适配器重复收到相同会话 ID 时不重建渲染器。卸载后重挂视口会创建新渲染器，重启 Rust 宿主则会丢失内存会话。无头测试只验证桥接与绑定行为；真实 D3D12 视口及文件热更新保活仍待 [#400](https://github.com/Yscgreedy/ReachinStockings/issues/400) 验证。

Option A TSX 的右侧滚动检查器可打开「静态穿着回放」。输入单腿包目录、分区请求及穿着快照后，按实际资产侧别载入独立回放；支持步进、目标高度/扭转调整、恢复、追加 JSON 命令及保存新的快照/诊断报告。此面板只使用同一 Rust WearController，不改变视口或材质。Windows Hosted 门禁使用同次运行的实际 400 mm CLI 左右腿包，在挂载的 TSX 中产生十份报告并逐字节与 CLI 比较；属于 headless 输入/会话/导出验证，不是实际 D3D12 窗口、热重载或渲染验收。

Option A TSX 右侧还提供「内置场景」：三种内置 CC0 人台、五种版型（使用当前人台的原生袜口起始高度）、六种影棚灯光及四套内置配饰，支持清除配饰。按钮调用同一个 Rust StudioController；人台选择会清除外部人台路径、要求标记与坐标/单位设定，并按现有规则重置未应用的输入草稿及导出预算编辑状态。已提交配方的工业规格及织物参数、相机、静态穿着回放独立保留；配饰套装替换当前配饰而非追加。灯光使用既有原生内置 IBL 路径，外部 HDRI 如存在则仍优先；此面板不负责外部文件导入。Native Rust 回归验证全部内置选择及非法输入原子拒绝，挂载的 TSX 测试验证实际操作及同一会话状态。无头测试只证明配方/控制器/UI 调用，不证明人台网格生成、实际纹理上传或图像效果；后续真实宿主验收应覆盖人台、版型、灯光及配饰变化。

## 从薄袜预设开始

选择光学等效 20D 薄纱，在「材质 → 外观 → 光学外观」调节透肤对拉伸的敏感度和微纤维丝光；全部四种织法均按松弛态工业参考与双轴应变计算微观织纹。普通视距下，薄纱按整个线圈的平均覆盖率着色。点击「纱线」进入微距，查看针织孔隙、交叠和沿纱线走向变化的高光。网眼、天鹅绒和罗纹保留各自的工业包覆与结构特征。

在「材质 → 外观 → 织物组织与提花」设置花型、平铺密度和强度。旧配方中的显式装饰仍可预览和导出。需要素面款时，选择「款式 → 只移除装饰」。旧预设 ID 会生成基本款，复现旧装饰请用 `--recipe` 读取原配方。

### 实验开关 · 材料坐标与袜体 LOD 对照（#422 E1–E4）

在 PowerShell 设置 `$env:REACHIN_MATERIAL_KNIT = "1"` 后运行 `.\Launch-Studio.cmd`。进入薄纱或微罗纹预设的「纱线」微距视图。关闭 Studio，运行 `Remove-Item Env:REACHIN_MATERIAL_KNIT` 并重新启动即可对照默认画面。开关仅在创建视口时读取，不写入配方或导出文件。

可独立设置 `$env:REACHIN_SHELL_LOD = "1"` 或 `"2"` 固定袜体细节级别。默认值为 `"0"`。人台和配件保持不变。启用局部动态求解、已有静态接触间隙或目标网格为空时，渲染器使用 LOD0，避免误用顶点索引。程序可通过 `StockingRenderer::set_shell_level()` 切换，并用 `drawn_shell_level()` 查询实际级别。

三个级别分别缓存针织坐标。腿部按面角传递展开的针位和材料纵向参数，着色器按片元查询六段横列尺度，可跨多条分区线。袜尖和裆部独立图直接提供横列。形变后的针织方向驱动线圈采样、微扰、纤维高光和过滤。应变、花纹、破损和饰边继续使用原 UV。缺失及孤立局部图回退到原 UV，可用 `knit_coverage()` 查看计数。网眼和天鹅绒保留原 UV 路径。

GPU 顶点布局增加 16 字节。仅当原顶点索引与材料属性逐位相同时才共享绘制顶点。切换级别会重新上传袜体缓冲区。

E4 可设置 `$env:REACHIN_SHELL_LOD = "auto"` 或调用 `set_auto_shell_level()`。相机拉远到距旋转中心 1.1 m、2.2 m 时依次切到 LOD1、LOD2，推近到低于 1.8 m、0.9 m 时依次恢复 LOD1、LOD0。回差区间保留上一帧的实际级别，避免临界距离反复切换。大幅缩放可以直接跨两级。阈值是预览用经验值，未按屏幕分辨率校准。实际换级仍是硬切。调用 `set_shell_level()` 退出自动模式。

开启材料坐标后，E3 默认启用。设置 `$env:REACHIN_KNIT_STABILIZE = "0"` 并重启可对照 E2。程序可调用 `set_knit_stabilization(false)`。E3 根据针织单元在屏幕上的两个方向估计像素覆盖范围，在纤维闪点边界混合相邻反射亮度。微距下部分细节会变柔和。未开启材料坐标时，开关无效。

未启用接触的贴合预览中，低级别网格复用保留顶点的 LOD0 法线。闭趾款根据构造记录保护封口脊线、末圈和相邻三角形。为了避免将降面量转移到膝部，LOD1 额外计算原降面方案的边代价上限。标准人台测试中，LOD1 从 3,184 面增至 3,438 面，LOD2 从 2,540 面增至 2,784 面。该方案仅用于实验预览，导出网格不变。

运行 `cargo test --locked -p reachin-geometry --lib preview_toe_replay -- --nocapture` 可对照三个内置人台从站姿到坐姿的 17 帧蒙皮。每个袜尖面取一个固定材料点，记录实际表面位移，关闭静态接触。GPU 测试 `stable_highlight_replay` 对比 E2 与 E3，在小腿、膝部、袜尖各拍摄九帧轻微屈膝，读取色调映射前的线性亮度和高光分量。只统计各帧共同覆盖的袜体像素。帧间二阶差分同时受运动与细节过滤影响，跨 LOD 高光差还受面数影响。

运行 `cargo test --locked -p reachin-gpu --lib renderer::knit -- --test-threads=1 --nocapture` 可复测。设置 `$env:REACHIN_KNIT_CAPTURE = "$PWD\target"` 后，有 GPU 的设备会生成 `target/regions.png`。从上到下为袜尖、踝、膝、袜口，左三列为原 UV 的 LOD0/1/2，右三列为材料坐标的 LOD0/1/2。CPU 测试按跨级别映射点检查上传数据的相位。GPU 测试按固定机位比较 RGB 绝对差，并对照九帧屈膝中固定和切换级别的结果。像素差包含轮廓、照明和遮挡变化，不能单独证明消除了闪烁。

E4 在同一套 E3 网格与法线上仅关闭针织过滤，再复测上述三个区域。各区域等权，末帧按 LOD0 与目标级别的共同袜体像素统计高光和标量透射率平均绝对差。可见袜体掩码的对称差除以并集，单独统计边界和遮挡变化。设置 `$env:REACHIN_REQUIRE_TEST_GPU = "1"` 可在缺少 GPU 时让测试失败。

在 RTX 4060 Laptop Vulkan 的 384 × 384 离屏测试中，开启过滤后，LOD1、LOD2 的高光差分别降低约 0.8%、4.0%，透射率差由 0.00940、0.02119 降至 0.00803、0.01721。掩码差异保持在 0.664%、1.330%。LOD0 高光和画面亮度的时间二阶差分分别下降约 28%、33%，主要来自小腿。该结果仅覆盖指定镜头和预设，未做运动补偿或主观验收。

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
