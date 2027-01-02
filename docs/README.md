# ReachinStockings 文档索引

[项目首页](../README.md) · [架构](ARCHITECTURE.md) · [路线图](ROADMAP.md) · [Studio](STUDIO.md) · [CLI](CLI_REFERENCE.md) · [C ABI](C_ABI.md) · [CI 与性能](CI_TIERS.md) · [标定](CALIBRATION.md)

## 文档分层说明

- **现行规范与指南**：描述当前已实现的能力、命令、接口契约与排障入口。
- **架构与决策记录（ADR）**：定义模块边界、数据流与已冻结的设计取舍（历史决策正文保留，进度另注）。
- **冻结验证契约（`validation/`）**：锁定样品输入、哈希、容差与验收边界，不得随意弱化或覆盖。
- **有界实验与 QA 记录**：仅覆盖文中声明的输入、提交、宿主版本与开关；通过合成或源级诊断不代表实物标定。
- **项目进度**：[路线图](ROADMAP.md)说明当前工作主线与验收边界，关联 Issue 正文列剩余缺口；下表是使用入口，不用历史 QA 或某条绿色 CI 替代功能状态。

## 按任务与问题路由

| 问题 / 任务 | 建议查阅顺序 |
| --- | --- |
| 第一次生成袜子与调整材质 | [启动 Studio](../README.md#预览) → [调整材质](STUDIO.md) → [导出并回烘](../README.md#导出) |
| Studio 开发与原生 TSX 界面 | [Studio 材质与预览](STUDIO.md) → [ADR-001：UI 架构决策](adr/ADR-001-studio-ui-architecture.md) → [实际窗口 QA](STUDIO_HOST_QA.md) / [构建与测试性能](BUILD_PERF.md) |
| CLI 导出、配方与产品库 | [CLI 命令索引](CLI_REFERENCE.md) → [静态资产导出](EXPORT.md) → [本地 ProductLibrary](PRODUCT_LIBRARY.md) → [单文件 GLB](GLB_MATERIAL_V1.md) |
| Blender / UE 原生插件接入 | [Blender 插件总览](../plugins/blender/README.md) → [导入与打包](../plugins/blender/docs/IMPORT_AND_PACKAGING.md) / [绑定、染色与光学](../plugins/blender/docs/RIG_DYE_AND_OPTICS.md) · [UE 5.9 插件](../plugins/unreal/README.md) |
| 人台错位、袜口闭合或趾尖接触 | [轴向与单位](METAHUMAN_IMPORT.md) → [边界环](EXPORT.md#版型拓扑校验) → [袜口接触](CUFF_HANDOFF.md) → [闭趾袜尖三维接触](TOE_CONTACT_3D.md) |
| 宿主里的透肤或高光不一致 | [贴图通道](OPTICS_V1.md) → [参数映射](OPENPBR_MAPPING.md) → [标准样片](OPTICAL_COUPON_BASELINE.md) → [掠射角](GRAZING.md) → [主高光与微结构](HIGHLIGHTS.md) |
| 产品、花型、单腿与叠穿工作流 | [单件产品与配方](../validation/product-v1/README.md) → [花型图层](../validation/pattern-layer-v1/README.md) → [穿戴组合](../validation/wardrobe-v1/README.md) → [多件跨宿主契约](MULTI_ITEM_CONTRACT.md) |
| 外部碰撞物点查询、静态求解和离线重放 | [输入与点查询](EXTERNAL_CONTACT_INPUT.md) → [静态/重放 CLI 与认证限制](EXTERNAL_CONTACT.md) |
| 动力学、连续接触与褶皱诊断 | [局部动力学](DYNAMICS.md) → [连续接触概览](CONTINUOUS_CONTACT.md) → [`#292` 实验索引](CONTINUOUS_CONTACT_EXPERIMENTS.md) → [膝后褶皱驱动](WRINKLE_DRIVE_V1.md) |
| 判断某种袜子能否交付 | [样品输入](../validation/hosiery-v1/README.md) → [实际执行范围](../validation/hosiery-runner-v1/README.md#实际执行范围) → [开放任务](ROADMAP.md#开放任务与验收边界) |
| 接入共享核心（Rust / C ABI） | [Rust 资产接口](STATIC_ASSETS.md) → [C ABI](C_ABI.md) → [冻结样本](../validation/asset-v1/README.md) |
| CI 分级、本地 Runner 与构建耗时 | [CI 分级与 Merge Queue](CI_TIERS.md) → [本地构建与测试性能](BUILD_PERF.md) → [按需 LocalCI 与 Runner 工具包](../ci/local-runner/README.md) → [工具与脚本索引](../tools/README.md) |

## 专题目录

[使用与交付](#使用与交付) · [插件与宿主验证](#插件与宿主验证) · [产品与穿着](#产品与穿着) · [针织与工艺](#针织与工艺) · [人体与几何](#人体与几何) · [足部与袜尖](#足部与袜尖) · [力学与接触](#力学与接触) · [光学与渲染](#光学与渲染) · [接口与验证](#接口与验证)

样片与实验记录只覆盖文中声明的输入和环境。阅读历史报告时先核对提交、宿主版本和开关。样品输入通过校验、宿主实际运行、实物标定分别记录。

### 使用与交付

- [项目首页](../README.md) · [Studio 材质与预览](STUDIO.md) · [CLI 命令索引](CLI_REFERENCE.md) · [静态资产导出](EXPORT.md) · [工业规格与单位](INDUSTRIAL.md)
- [外部人台与角色适配](METAHUMAN_IMPORT.md) · [单文件 GLB 材质](GLB_MATERIAL_V1.md) · [展示姿势与镜头](DISPLAY_SCENE.md) · [覆盖率与角度透射](OPTICS_V1.md)

### 插件与宿主验证

- [Blender 插件总览](../plugins/blender/README.md) · [Blender 导入、冻结产品与双腿交付](../plugins/blender/docs/IMPORT_AND_PACKAGING.md) · [Blender 原生绑定、染色与光学](../plugins/blender/docs/RIG_DYE_AND_OPTICS.md)
- [Blender 5.3 引擎能力记录](BLENDER53_ENGINE_CAPABILITIES.md) · [Blender 5.3 材质交换审计](BLENDER53_EXCHANGE_AUDIT.md) · [Blender 5.3 全腿应变诊断](BLENDER_FULL_LEG_STRAIN.md)
- [Blender 5.3 微观织向着色](BLENDER_KNIT_AXIS.md) · [Blender 5.3 冻结袜体影棚](BLENDER_REFERENCE_STUDIO.md) · [Blender 与 Studio 分层验收](BLENDER_STUDIO_ACCEPTANCE.md)
- [Blender 后缝相位门禁](../validation/blender-seam-v1/README.md) · [Blender 验证环境与来源校验](../ci/blender/README.md)
- [UE 5.9 编辑器插件](../plugins/unreal/README.md) · [UE 原生材质与纹理](../plugins/unreal/docs/NATIVE_MATERIAL_V1.md) · [UE 阴影与透明排序诊断](../plugins/unreal/qa/shadow_sort/README.md)

### 产品与穿着

- [单件产品与配方迁移](../validation/product-v1/README.md) · [编译诊断与 CLI 导出](../validation/product-compiler-v1/README.md) · [穿戴组合](../validation/wardrobe-v1/README.md)
- [左右腿独立覆写](../validation/leg-override-v1/README.md) · [内置人台单腿生成](../validation/single-leg-v1/README.md) · [多件跨宿主契约](MULTI_ITEM_CONTRACT.md)
- [分区尺码表](../validation/sizing-v1/README.md) · [分区应变与材料余量](REGIONAL_STRAIN_LEDGER.md) · [生成网格的分区路径回放](REGIONAL_FIT_REPLAY.md)
- [穿着目标与回放](STATIC_WEAR_TARGETS.md) · [本地 ProductLibrary](PRODUCT_LIBRARY.md) · [静态破损与受控脱圈样片](DAMAGE.md) · [单一来源面局部破损](LOCAL_DAMAGE.md)

### 针织与工艺

- [针织组织与样片](KNIT_STRUCTURE.md) · [产品分区与材料计量](PRODUCT_ZONES.md) · [袜口、足跟与毛圈底样片](ZONE_SAMPLES.md)
- [分用纱质量账本](YARN_MASS_LEDGER.md) · [有限短纤直纱样片](../validation/staple-v1/README.md) · [花型图层与遮罩](../validation/pattern-layer-v1/README.md) · [局部织花与装饰纱](LOCAL_STITCH_PROGRAM.md)
- [袜尖与足跟工艺权重](CRAFT_REGIONS_V1.md) · [松弛态针织坐标](../validation/stitch-chart-v1/README.md) · [材料点变形回查](STITCH_TRACKING.md) · [稀疏材料点摆姿跟踪](../validation/material-points-v1/README.md)
- [指定腿的针织坐标参考](../validation/chart-reference-v1/README.md) · [LOD1 与 LOD2 材料点对应](../validation/chart-retained-lods-v1/README.md) · [Blender 单腿针织点交接](../validation/single-leg-v1/BLENDER_HANDOFF.md)

### 人体与几何

- [中立人体语义](../validation/body-semantic-v1/README.md) · [跨 LOD 骨架与形态目标传递](RIG_TRANSFER.md) · [参考坐标诊断](REFERENCE_CHART.md)
- [显式松弛参考面](REFERENCE_SURFACE.md) · [静态接触约束下的渲染面重建](CONTACT_SURFACE.md) · [自适应渲染细分与固定预算对比](ADAPTIVE_REFINEMENT.md) · [接头足印 LOD 诊断](JOINT_LOD.md)
- [版本化外部碰撞物输入与诊断 API](EXTERNAL_CONTACT_INPUT.md) · [四边形控制面与稀疏材料探针诊断](QUAD_CONTROL_DIAGNOSTIC.md)
- [渲染网格与物理网格绑定实验](RENDER_BINDING_EXPERIMENT.md) · [解析曲面重建实验](ANALYTIC_CURVATURE_EXPERIMENT.md) · [局部曲率拟合的失败案例](LOCAL_CURVATURE_FEASIBILITY.md)

### 足部与袜尖

- [足部局部坐标诊断](FOOT_FRAME_DIAGNOSTIC.md) · [足部局部分区与包覆起点切环](FOOT_SUBREGIONS.md) · [前足间隙基线](TOE_GAP_QA.md) · [多姿态多 LOD 足尖分区基准](TOE_GAP_BENCHMARK.md) · [真实人台趾前投影重叠检查](TOE_FRONT_OVERLAP_QA.md)
- [袜尖闭合线来源追踪](TOE_CLOSURE_LINEAGE.md) · [袜尖接触与跨趾桥接实验](TOE_CONTACT_BRIDGE_EXPERIMENT.md) · [闭趾袜尖三维接触](TOE_CONTACT_3D.md) · [闭趾袜尖多姿势审计与目标面契约](TOE_CONTACT_AUDIT.md) · [可选袜尖接触导出](toe-contact-export.md)

### 力学与接触

- [厚度压缩与包络](THICKNESS.md) · [连续接触与子步检查](CONTINUOUS_CONTACT.md) · [连续接触实验索引（#292）](CONTINUOUS_CONTACT_EXPERIMENTS.md)
  - [物理边缘重采样与目标交接](continuous-contact/rim-and-handoff.md) · [惯性薄壳实验（C2 / C2.2）](continuous-contact/inertial-shell-c2.md) · [接触屏障与隐式实验（C3a / C3b）](continuous-contact/contact-barrier-c3.md)
- [静态叠穿与偏移对照](STATIC_LAYERS.md) · [外部接触双边静态求解与动态重放](EXTERNAL_CONTACT.md) · [袜口接触区域交接](CUFF_HANDOFF.md) · [局部动力学与摩擦回复](DYNAMICS.md) · [局部动力学历史实验与内鞋可行性](DYNAMICS_EXPERIMENTS.md)
- [膝后褶皱驱动诊断](WRINKLE_DRIVE_V1.md) · [膝后单折截面试算与踝前张力对照](KNEE_SECTION.md) · [固定参考坐标的薄壳样片](REFERENCE_SHELL.md)
- [周期条带起皱稳定性](PERIODIC_WRINKLE.md) · [局部单折压缩求解样片](COMPRESSION_COUPON.md) · [纱线压缩样片](YARN_COMPRESSION.md)

### 光学与渲染

- [CPU 光学参考](OPTICAL_REFERENCE.md) · [Studio GPU 与 CPU 对照](STUDIO_OPTICAL_PARITY.md) · [OpenPBR 跨宿主映射](OPENPBR_MAPPING.md)
- [标准光学样片](OPTICAL_COUPON_BASELINE.md) · [合成逆向样片检查](inverse-coupon.md) · [局部织花光学覆盖预算](OPTICAL_CRAFT_RESPONSE.md)
- [掠射角透射样片](GRAZING.md) · [Blender 曲面掠射验证](CURVED_GRAZING.md) · [双参考视觉回归](DUAL_REFERENCE_BASELINE.md)
- [皮肤与袜体的直接光对照](SKIN_COUPLING.md) · [双件有序叠穿光学](ORDERED_WEAR_OPTICS.md) · [单丝微闪合成样片](FILAMENT_GLINT.md)
- [包覆纱单丝方向](YARN_DIRECTIONS.md) · [单丝离线可见性](YARN_VISIBILITY.md) · [纱线组分光学](LAYER_OPTICS.md)
- [分层单丝散射实验](BUNDLE_SCATTERING.md) · [分层散射的像素过滤](BUNDLE_FOOTPRINT.md) · [主高光与微结构](HIGHLIGHTS.md) · [湿态数据契约、光学与力学参考](WETNESS.md)

### 接口与验证

- [架构与职责](ARCHITECTURE.md) · [ADR-001：Studio UI 架构决策](adr/ADR-001-studio-ui-architecture.md) · [路线图与验收边界](ROADMAP.md) · [Rust 静态资产接口](STATIC_ASSETS.md)
- [C ABI 与跨语言调用](C_ABI.md) · [工具与脚本索引](../tools/README.md) · [黑薄丝静态资产基线](../validation/asset-v1/README.md) · [四类袜样输入](../validation/hosiery-v1/README.md)
- [四类袜样分层回归](../validation/hosiery-runner-v1/README.md) · [图像观测与留出清单](../validation/image-observation-v1/README.md) · [实物标定与公开数据](CALIBRATION.md)
- [CI 并行、缓存与变更观察](CI_TIERS.md) · [按需 LocalCI 与 Runner 工具包](../ci/local-runner/README.md) · [本地构建与测试性能](BUILD_PERF.md)
