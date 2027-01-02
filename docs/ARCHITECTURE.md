# ReachinStockings 架构

[路线图](ROADMAP.md) · [当前使用说明](../README.md) · [三端总任务](https://github.com/Yscgreedy/ReachinStockings/issues/59)

ReachinStockings 以现有薄丝袜的 Rust 版型、织物和材料响应为基础，长期目标是支持更多常见针织袜类。Studio 用于工程验证，Blender 和 Unreal Engine 插件面向生产工作流，目前已具备静态原生生成的初版能力。共同的判断标准是同一输入能否得到一致的资产数据和可解释的材料响应。成片由各宿主独立评审。

## 针织袜类的设计边界

[产品路线图](ROADMAP.md#针织袜类产品范围)规定了扩展目标。共享核心的目标数据职责如下，不代表各品类或接口已经实现；具体接口由 [#168](https://github.com/Yscgreedy/ReachinStockings/issues/168) 与 [#157](https://github.com/Yscgreedy/ReachinStockings/issues/157) 跟踪。

- **产品** 保存纤维与用纱、针织组织、工艺分区、松弛版型、尺码及材料用量。目标是让棉氨罗纹袜和透明包覆纱丝袜共用产品模型，各自选择合适的力学与光学参数。
- **穿着实例** 引用产品并保存人体、侧别、高度、扭转、锚点、层序及外部载荷。下拉时保留松弛长度，求解材料在伸缩、滑移与折叠之间的分配。
- **求解结果** 记录应变、接触、厚度、轮廓与可见性。单件自接触和不同穿戴件的层间接触独立验证。诊断结果不回写产品定义。
- **宿主集成** 接收骨架、人体表面与鞋履等外部边界，交付袜体资产和响应数据。通用人体生成、鞋履建模、场景布光与最终渲染由宿主或外部工具负责。

## 当前代码边界

已有 Studio、[CLI](CLI_REFERENCE.md)、[Rust 静态资产内存接口](STATIC_ASSETS.md)、[版本化 C ABI](C_ABI.md)、导出包内的 Blender 导入脚本和引擎材质模板。两个插件均可通过共享核心在宿主内生成静态资产，但能力并不对称：[Blender 5.3](../plugins/blender/README.md) 另有显式的 LOD0 原生绑定、会话重开、保留染色与单侧姿态光学快照；[UE 5.9](../plugins/unreal/README.md) 交付 Win64 编辑器静态网格及可选原生材质，不进入运行时。支持的资产与宿主变换以各入口的拒绝条件和已执行门禁为准，不从静态/合成测试推断通用动态、视觉或实物标定完成。旧版设计中的技术选型、扩品类设想和阶段目标见[历史版本](https://github.com/Yscgreedy/ReachinStockings/blob/7cc2fd17c3f6e933d9024992ee9c4f006c6126fd/docs/ARCHITECTURE.md)。

| 现有模块 | 真实职责与复用点 |
| --- | --- |
| [reachin-core](../crates/reachin-core/src) | 配方与预设、工业规格、针织与包覆、张力和应变、OpenPBR 参数。共享算法还分布在下面几个库中。 |
| [reachin-body](../crates/reachin-body/src) | 人台来源、坐标对齐、参考骨架和姿态。外部角色的原骨架和权重仍归宿主管理。 |
| [reachin-geometry](../crates/reachin-geometry/src) | 贴合、裁切、拓扑、参考应变、自适应细分（`adaptive_subdivision/`）、连续/审计接触（`continuous_contact/`）与动态实验。静态入口为 `generate_stocking_assets_for_body`。 |
| [reachin-textile](../crates/reachin-textile/src/baker.rs) | CPU 织物贴图烘焙，含 `bake_with_field` 和可选 Optics V1。 |
| [reachin-export](../crates/reachin-export/src/lib.rs) | `generate_static_assets` 与文件导出共享 CPU 编译流程。`export_package_with_camera` 另负责人体文件加载、展示场景和文件交付。依赖上述四库，无 wgpu 依赖。 |
| [reachin-ffi](../crates/reachin-ffi/src) | 版本化 C ABI 共享库（`lib.rs`、`types.rs`、`handle.rs`、`multi_item.rs`、`native_attachment.rs`、`charted_pair.rs`），无 wgpu / NSH / 宿主 SDK 依赖。 |
| [reachin-gpu](../crates/reachin-gpu/src) | 零 NSH 依赖的 wgpu 实时渲染（`renderer.rs` 及 `renderer/{passes,pipelines,prepare,resources,types}.rs`）与光学诊断；WGSL 内仍混有材料计算和影棚补偿。 |
| [Studio](../apps/reachin-studio) 与 [CLI](../crates/reachin-cli) | Studio 为独立 `[lib]`-only Cargo 工作区（隔离 `nsh-*` 依赖），包含纯 Rust 控制器（`src/controller/`）、薄桥接（`src/bridge/`），以及 NSH 0.11.1 混合 TSX 五标签界面（工作区根目录的 `App.tsx`、`App.test.tsx`，界面与测试位于 `ui/src/`）；CLI 直接使用 core、geometry 与 export。两者继续支持现有工程流。 |

## 共享静态资产数据流

```mermaid
flowchart TD
    R["配方 + 人体网格 + 明确的坐标变换"] --> G["Rust 生成与材料采样"]
    G --> A["版本化资产数据 + 诊断"]
    A --> S["Studio · Rust / wgpu 参考预览"]
    A --> E["CLI / 导出 · GLB、OBJ、MaterialX、贴图"]
    A --> F["薄 C ABI"]
    F --> B["Blender · Python / bpy / 原生节点"]
    F --> U["UE · C++ / 原生网格与材质"]
```

图中箭头指数据流。Studio 和 CLI 保持直接调用 Rust。两个插件在宿主进程内调用同一核心，用户无需启动 Studio 或往返临时 GLB。文件接口继续用于交换、归档和回归。

### 实现进度

1. 已分离文件读取和写出。静态入口校验配方，接收人体几何与空间描述，复用现有生成器，保留 `TargetNeutral`、配对压痕、空网格拒绝和严格拓扑检查。按请求生成 LOD、纹理与诊断。
2. 对照 [OpenPBR](../crates/reachin-core/src/openpbr.rs)、CPU 烘焙和 [WGSL](../crates/reachin-gpu/src/shaders/stocking.wgsl)，为覆盖、光学衰减、纤维方向和粗糙度定义可独立测试的参考值。条灯增益、阴影、曝光和后期留在预览侧。
3. 通过版本化 C ABI 暴露结果。Rust 持有输出，宿主在释放前读取或复制。接口明确长度、线程、错误、版本与释放时机。宿主对象、渲染设备和 SDK 类型不进入共享库。先建立可测试入口，后续按实际依赖决定是否拆分光学与力学 crate。

### 边界上的数据规则

| 数据 | 约定 |
| --- | --- |
| 输入身份 | 记录配方版本、规范化参数、人体标识、绑定或已摆姿状态、拟合基准、LOD 和采样设置。相同配方配不同人体不可直接比较。 |
| 空间 | 核心以米、右手 Y 向上表达。适配层一次性转换宿主单位、轴、绕序和切线符号。保留 UV 接缝，不以合并渲染顶点替代拓扑检查。 |
| 几何与力学 | 分开松弛参考、穿着应变、数值防穿透偏移、实际间隙和压力估计。无参考面时返回有效性或降级原因。不得把缺测等同于零。 |
| 光学 | 区分孔隙直通、纱线透射和反射，声明颜色空间、方向基底、采样尺度与数据来源。已烘焙的拉伸只作用一次。 |
| 版本 | 配方 schema、资产字段和 ABI 分别版本化。必需字段不兼容时在修改场景前失败，可选字段缺失时记录回退。宿主记录核心版本、近似项与局限。 |

## 宿主负责什么

| 任务 | 核心 | 宿主 |
| --- | --- | --- |
| 人体与动画 | 拟合、参考坐标、对应关系及误差 | 选取角色、原骨架、权重转移、姿态与变形 |
| 布料与接触 | 织物本构、参考求解、测试夹具与接触数据 | 原生碰撞和求解、角色软组织、位移与自遮挡 |
| 材质 | 织造结构、物理尺度、反射与透射参考曲线 | 原生节点、采样过滤、透明合成、光路和灯光 |
| 成片 | 可重复的材料样本与诊断 | 皮肤、鞋服、布景、阴影、摄影与色彩管理 |

原生能力优先。只有标准样本证明宿主缺少某个丝袜特有效果时，才增加局部节点或求解扩展，并记录原生回退、误差和运行成本。宿主动态求解与参考求解比较量测结果，允许实现不同。

Studio 保留现有写实预览。新增功能优先支持复现、隔离变量或发现回归。完整人体、鞋履系统、路径追踪与通用摄影后期不列入独立版验收。

<a id="单文件资产交付规划"></a>

## 单文件资产交付

[GLB 材质 V1](GLB_MATERIAL_V1.md) 已随 [#70](https://github.com/Yscgreedy/ReachinStockings/issues/70) 落地。导出器保留标准 PBR 和 KHR 扩展，并在每个项目材质的 `extras.reachin_stockings` 中写入版本、角色、完整 OpenPBR 参数和纹理索引。袜身另有工业参数摘要和光学模式。启用 Optics V1 时，光学贴图嵌入同一 GLB；关闭时使用 BaseColor 的 alpha。原生插件直接调用共享核心。

通用查看器继续读取标准材质。专用读取器检查版本与纹理引用，区分未启用的通道和损坏的数据。第三方重导出可能丢失自定义字段，因此保留现有配套文件与标准材质回退。单文件回读和宿主成片分别验收。

## 兼容性与验证

- [GLB 下游交接](METAHUMAN_IMPORT.md)使用 14 骨参考骨架、每顶点最多 4 个权重，不继承外部角色的原骨架。Blender 的[显式原生绑定/同侧姿态光学](../plugins/blender/docs/RIG_DYE_AND_OPTICS.md)是另一条有界宿主路径；任意重绑定、Chaos、真实服装动力学和运行时交付各自需要宿主证据。
- [Optics V1](OPTICS_V1.md) 是可选角度遮挡近似。[展示场景](DISPLAY_SCENE.md)携带静态姿态和镜头，人体和棚灯需另行对齐。两个协议继续保留。
- [工业规格](INDUSTRIAL.md)、[参考面](REFERENCE_SURFACE.md)、[动态实验](DYNAMICS.md)与[标定](CALIBRATION.md)记录模型前提。跨端一致性只能证明实现吻合，材料真实性仍依赖独立测量。
