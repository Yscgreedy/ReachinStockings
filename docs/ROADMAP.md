# 三端交付路线图

以[三端联合验收](https://github.com/Yscgreedy/ReachinStockings/issues/59)为交付目标：共享 Rust 核心，Studio/CLI 用来生成和验证；Blender、UE 在宿主内直接生成、编辑与渲染。[架构](ARCHITECTURE.md)说明各端职责。**能生成、在特定宿主验收过、达到实物精度，是三种不同结论。**

**主线快照：2027-01-02，[检出 `def87841`](https://github.com/Yscgreedy/ReachinStockings/commit/def878413ac7a33470c208ae9b2989fb79e10b0b)。** 此表是新贡献者的起点，不是发布承诺。下一次更新应在功能进入默认入口、增加一类实际验收或原有结论被推翻时，替换对应行并链接证据；只开 PR 不算交付。

| 交付端 | 现在可用 | 不应据此推断 |
| --- | --- | --- |
| 独立版：Studio / CLI | [Windows Studio](STUDIO.md) 默认验证正式包并启动；`--dev` 是 NSH TSX 热重载。CLI 可独立导出静态资产；支持范围内可显式选择[闭趾贴合](TOE_CONTACT_3D.md)或导出[短纤直纱样片](../validation/staple-v1/README.md)。 | 实验选项未改变默认生成；短纤 OBJ 不是整袜逐纱建模。[#400](https://github.com/Yscgreedy/ReachinStockings/issues/400) 的 UI 迁移与[剩余状态/接口差异](https://github.com/Yscgreedy/ReachinStockings/issues/470)分别跟踪。 |
| [Blender 5.3 原生插件](../plugins/blender/README.md) | 选人体生成、重建、保存重开和 Cycles 材质；有界的[原生绑定/染色](../plugins/blender/docs/RIG_DYE_AND_OPTICS.md)与[姿态应变到成片的回放](BLENDER_FULL_LEG_STRAIN.md)已有独立验证。 | 单个内置人体、指定侧/LOD 或固定姿态通过，不代表任意人体、叠穿、实时动画或真实透射率通过。 |
| [UE 5.9 编辑器插件](../plugins/unreal/README.md) | 静态网格与原生材质实例可生成、保存、重开；[阴影/透明排序对照](../plugins/unreal/qa/shadow_sort/README.md)用于区分场景与材质误差。 | 不等于运行时求解，也不等于三端在相同曝光、背景及角度下视觉一致；[#59](https://github.com/Yscgreedy/ReachinStockings/issues/59) 和 [#101](https://github.com/Yscgreedy/ReachinStockings/issues/101) 保持独立验收。 |

## 针织袜类产品范围

[#167](https://github.com/Yscgreedy/ReachinStockings/issues/167) 跟踪新增品类及分阶段验收。以下是规划目标，当前可用能力以各专项的验证结果为准。三端交付仍沿用 [#59](https://github.com/Yscgreedy/ReachinStockings/issues/59)，保留既有薄袜配方与静态资产回归。

[#175](https://github.com/Yscgreedy/ReachinStockings/issues/175) 的四类样品已由 [#231 样品合同](../validation/hosiery-v1/README.md) 冻结输入。下表列出验证目标。实际执行范围见[分层回归说明](../validation/hosiery-runner-v1/README.md)（[#233](https://github.com/Yscgreedy/ReachinStockings/issues/233)），实物标定由 [#19](https://github.com/Yscgreedy/ReachinStockings/issues/19) 跟踪。

| 样品 | 关键验证 |
| --- | --- |
| 20D 黑色薄丝袜 | 透肤、方向高光、贴合和应变 |
| 100D 厚丝袜 | 遮蔽、厚度和压缩褶皱 |
| 白色罗纹棉袜 | 毛羽、罗纹、袜口和踝部堆积 |
| 厚毛圈运动袜 | 足底压缩、卸载回弹和鞋内接触 |

**当前执行范围**　CLI 已覆盖黑薄丝和厚丝在标准、运动两种体态上的中立贴合 LOD0 导出与诊断，尚无新的回归阈值。Blender 5.3 中立姿态采集另行执行，输出线性 EXR 和显示 PNG，结果为观测而非图像精度门禁；这个执行器不覆盖 Studio 或 UE。白罗纹和毛圈运动袜在该流程中均为 `unsupported`。旧 Asset V1 黑薄丝保留预览压缩，单独按原阈值比较。

**规划中的穿着验证**　首条端到端路径采用同一双白色罗纹长袜。固定产品尺寸 [#170](https://github.com/Yscgreedy/ReachinStockings/issues/170)，逐步降低穿着高度 [#171](https://github.com/Yscgreedy/ReachinStockings/issues/171)，用厚度 [#172](https://github.com/Yscgreedy/ReachinStockings/issues/172)、弯曲 [#173](https://github.com/Yscgreedy/ReachinStockings/issues/173) 与自接触 [#179](https://github.com/Yscgreedy/ReachinStockings/issues/179) 检查材料守恒和轮廓，再恢复原状态。第二条路径用毛圈运动袜验证鞋内接触 [#182](https://github.com/Yscgreedy/ReachinStockings/issues/182)。

普通平针棉袜与上述样品共用基础能力。后续覆盖羊毛及混纺袜、堆堆袜、无足腿套、分趾袜和五趾袜。特殊开口和趾腔拓扑由 [#187](https://github.com/Yscgreedy/ReachinStockings/issues/187) 跟踪。织花和叠穿继续沿用 [#157](https://github.com/Yscgreedy/ReachinStockings/issues/157) 至 [#166](https://github.com/Yscgreedy/ReachinStockings/issues/166) 的分工。

## 开放任务与验收边界

**建议顺序：先把现有能力传到真实入口和成片，再扩大输入范围，最后做实物标定。** 下表按“读者能用什么”和“接下来怎么验收”排列，不按 Issue 开关状态代替证据。

| 工作线 | 当前交付与证据 | 下一段缺口 |
| --- | --- | --- |
| 产品、纱线与针织工艺 | [Product V1](../validation/product-v1/README.md)、[本地产品库](PRODUCT_LIBRARY.md)、[分区材料账目](YARN_MASS_LEDGER.md)和[组织样片](KNIT_STRUCTURE.md)已可复用；`yarn-sample --staple` 交付有来源和质量报告的独立 OBJ。 | [#205](https://github.com/Yscgreedy/ReachinStockings/issues/205) 编译诊断及旧求解器适配、[#202](https://github.com/Yscgreedy/ReachinStockings/issues/202) 分用纱质量与高克重、[#208](https://github.com/Yscgreedy/ReachinStockings/issues/208) / [#211](https://github.com/Yscgreedy/ReachinStockings/issues/211) 从短纤几何样片到有证据的光学。不能用直纱样片证明棉袜或毛圈整袜已交付。 |
| 尺码、穿着与材料点 | [静态穿着目标及回放](STATIC_WEAR_TARGETS.md)、[分区应变账本](REGIONAL_STRAIN_LEDGER.md)和[真实 LOD0 指定路径读回](REGIONAL_FIT_REPLAY.md)可区分参考材料、当前表面与人体投影；目标回放本身不移动网格。 | [#218](https://github.com/Yscgreedy/ReachinStockings/issues/218) 跨体型与尺码的未消化材料、[#193](https://github.com/Yscgreedy/ReachinStockings/issues/193) 跨端材料点相位；只在有来源的区域下结论，不从近点推断织物身份。 |
| 厚度、自接触与褶皱 | [压缩样片](THICKNESS.md)、[连续接触核](CONTINUOUS_CONTACT.md)、[固定参考薄壳](REFERENCE_SHELL.md)与[单折截面](KNEE_SECTION.md)有独立回归；[双件静态分层](STATIC_LAYERS.md)与单件折层是两种问题。 | [#250](https://github.com/Yscgreedy/ReachinStockings/issues/250) / [#292](https://github.com/Yscgreedy/ReachinStockings/issues/292) 真实袜体安全厚度与子步回滚；[#254](https://github.com/Yscgreedy/ReachinStockings/issues/254) / [#255](https://github.com/Yscgreedy/ReachinStockings/issues/255) 弯曲与单折轮廓、[#258](https://github.com/Yscgreedy/ReachinStockings/issues/258) / [#259](https://github.com/Yscgreedy/ReachinStockings/issues/259) 多折与摩擦回复；[#253](https://github.com/Yscgreedy/ReachinStockings/issues/253)、[#256](https://github.com/Yscgreedy/ReachinStockings/issues/256) / [#257](https://github.com/Yscgreedy/ReachinStockings/issues/257) 多件接触与动态滑移。不能把样片收敛当成完整袜筒堆积或实测压力。 |
| 外部几何与足部 | [闭趾贴合导出](https://github.com/Yscgreedy/ReachinStockings/pull/471)已走实际 CLI 资产路径；[外部几何输入与查询](EXTERNAL_CONTACT_INPUT.md)及[双边静态求解与离线轨迹回放](EXTERNAL_CONTACT.md)已合入。显式 `external-contact-static` / `external-contact-replay` 入口已通过 Linux、Windows CPU 回归，在有界场景提供几何证书、拒绝和回退。 | [#182](https://github.com/Yscgreedy/ReachinStockings/issues/182) 的 [#244](https://github.com/Yscgreedy/ReachinStockings/issues/244) / [#245](https://github.com/Yscgreedy/ReachinStockings/issues/245) 工程交付见[验收记录](https://github.com/Yscgreedy/ReachinStockings/pull/480)。外部开放单面、闭合实体网格及带 SDF 的碰撞物仍只供诊断，离线回放仅覆盖端点线性轨迹；原[草稿 #393](https://github.com/Yscgreedy/ReachinStockings/pull/393)的剩余范围另行核对。尚无任意鞋履/座椅和实时宿主通用 CCD 验收，默认生成、ABI 不变；不把几何距离当成实物压力。 |
| 人体、拓扑与动态预览 | [#422](https://github.com/Yscgreedy/ReachinStockings/issues/422) 的可选材料地址、CPU 渲染壳绑定、三档针织预览与显式四角插值已分批合入；[原草稿](https://github.com/Yscgreedy/ReachinStockings/pull/425)已关闭而非整包合入。见[四边控制探针](QUAD_CONTROL_DIAGNOSTIC.md)、[动态壳验收](DYNAMICS.md)与[Studio 实验开关](STUDIO.md)。 | C5 共享区域的材料漂移、D3 重建面穿透/面积差、过渡成本与最终宿主成片仍待验，不能宣称默认四边化。[#433](https://github.com/Yscgreedy/ReachinStockings/issues/433) 人台屈膝轮廓单验，不能用袜体避让代替人体修正。 |
| 宿主外观与视觉复刻 | [固定摄影棚](BLENDER_REFERENCE_STUDIO.md)、[高光剖面](HIGHLIGHTS.md)、[Blender 全腿应变诊断](BLENDER_FULL_LEG_STRAIN.md)与[透明胶片 Alpha 角度测试](https://github.com/Yscgreedy/ReachinStockings/pull/452)可分项复跑。[CPU/GPU 袜口图案对齐](https://github.com/Yscgreedy/ReachinStockings/pull/475)校验设计平面，不校验完整着色结果。 | [#95](https://github.com/Yscgreedy/ReachinStockings/issues/95) 高光连续性、[#99](https://github.com/Yscgreedy/ReachinStockings/issues/99) / [#100](https://github.com/Yscgreedy/ReachinStockings/issues/100) 实际宿主反射/透射、[#232](https://github.com/Yscgreedy/ReachinStockings/issues/232) [皮肤与纤维分量](SKIN_COUPLING.md)，以及 [#102](https://github.com/Yscgreedy/ReachinStockings/issues/102) MIST/CHARCOAL 双参考三端联合验收。Alpha 或显示图亮度比不能代表 RGB 透射率；实物对照归 [#19](https://github.com/Yscgreedy/ReachinStockings/issues/19)。 |

**眼下从哪件事开始？**

1. 做视觉：在[双参考基线](DUAL_REFERENCE_BASELINE.md)固定同一人体、配方和灯光，只切换一个材质控制，比较亮带宽度、连续性和全腿各部位，而不是换场景看主观前后图。
2. 做物理：先在白罗纹下拉、毛圈鞋内这两条路径中选一条，给出从材料来源到实际生成/回放的输入、失败对照和未支持项。人体、袜体、外部物体分开报告；不能证明时显式拒绝。
3. 做生产接线：沿 [#470](https://github.com/Yscgreedy/ReachinStockings/issues/470) 逐项将已验证的 CPU/GPU/宿主功能接入真实入口，再消除重复公式、状态与 ABI 差异。[#397](https://github.com/Yscgreedy/ReachinStockings/issues/397) 单独追踪 CI：按路径分级已经生效；Windows 具名去重默认关闭，main Shadow 只报告、不跳测。CI 全绿不替代宿主或实物验收。

<a id="下一步从哪里开始"></a>

## 复跑静态薄袜基线

[#60 静态资产契约与复跑命令](../validation/asset-v1/README.md)提供冻结配方、报告 Schema、期望值和 CPU 比较器。后续接口及宿主回归使用冻结配方。下方命令用于观察当前预设。

首例使用 `sheer_20d_black`、`cc0_female_standard`、绑定姿势、LOD0 和 512 贴图。黑色薄袜同时暴露透肤、轮廓和高光差异。浅色柔雾与窄高光另用 MIST/CHARCOAL 固定摄影棚验证，不把它们混入冻结静态基线。

```sh
cargo run --locked --release -p reachin-cli -- export --preset sheer_20d_black --resolution 512 --optics-v1 --display-scene --out exports/baseline-black
```

该命令生成现有格式的包。绑定姿势检查使用工程 LOD0，展示副本只用于镜头和姿态对齐。请将此对照组与冻结配方的输出分目录保存。

<a id="工作顺序"></a>

## 三端静态基线（已关闭）

#60 至 #70 均已关闭。下表保留依赖关系和回归入口。宿主升级或更换样品后仍需复验。

| 阶段 | 任务 | 前置 | 可检查的交付物 |
| --- | --- | --- | --- |
| A 核心 | [#60](https://github.com/Yscgreedy/ReachinStockings/issues/60) 固定跨宿主样本与资产数据契约 V1 | — | 小型期望值、容差与失败样例 |
| A 核心 | [#61](https://github.com/Yscgreedy/ReachinStockings/issues/61) 提取无文件依赖的静态资产生成入口 | 60 | 同一内存输入与文件导出对照 |
| A 核心 | [#62](https://github.com/Yscgreedy/ReachinStockings/issues/62) 统一材料采样与角度响应参考，标明宿主近似 | 60 | 角度扫描、缺失值和近似项 |
| A 接口 | [#63](https://github.com/Yscgreedy/ReachinStockings/issues/63) 发布版本化 C ABI 与跨语言生命周期测试 | 61、62 | C/C++、Python 调用与释放测试 |
| A 验证 | [#64](https://github.com/Yscgreedy/ReachinStockings/issues/64) 用同一材料样本核对 GPU 预览与 CPU 参考 | 62 | 线性响应表与 GPU 运行记录 |
| A 资产交付 | [#70](https://github.com/Yscgreedy/ReachinStockings/issues/70) 将完整 OpenPBR 参数与丝袜光学数据内嵌 GLB | 61、62 | 单文件回读、光学贴图比对、标准材质回退 |
| B Blender | [#65](https://github.com/Yscgreedy/ReachinStockings/issues/65) 安装插件，选取人体并原生生成可撤销的静态袜网 | 63 | 安装、生成、撤销、保存重开 |
| B Blender | [#66](https://github.com/Yscgreedy/ReachinStockings/issues/66) 用原生节点重建薄袜光学并验证 Cycles 出图 | 65、62 | 可编辑节点组与后台渲染 |
| B 验收 | [#67](https://github.com/Yscgreedy/ReachinStockings/issues/67) 建立 Blender 与 Studio 可复跑的分层对照 | 64、66 | Studio、旧包、插件对照报告 |
| C UE | [#68](https://github.com/Yscgreedy/ReachinStockings/issues/68) 编辑器插件调用共享 ABI 并生成静态网格资产 | 63，排在 67 后 | 可重载静态资产和空间回读 |
| C 验收 | [#69](https://github.com/Yscgreedy/ReachinStockings/issues/69) 原生材质实例与三端响应对照 | 68、62、67 | 三端误差、降级项与性能记录 |

常规回归见 [CPU CI](../.github/workflows/cpu-asset-checks.yml) 与 [Windows 检查](../.github/workflows/windows-checks.yml)。[单文件 GLB](GLB_MATERIAL_V1.md) 在空目录回读材质和纹理。Blender 与 UE 通过 [C ABI](C_ABI.md) 直接生成资产，分别检查撤销或重载、材质响应和成片。GPU 与宿主结果单独报告。

## 如何判断偏差来自哪里

| 层次 | 比较方法 | 偏差优先排查 |
| --- | --- | --- |
| 配方 | 对齐版本、规范化参数、人体和拟合基准 | 默认值、迁移和单位 |
| 资产 | 转回核心空间，按 60 约定比较采样点、三角形、UV、切线和区域 | 对象变换、轴向、重建接缝 |
| 响应 | 固定几何与灯光，扫视角及光源，对比线性透过率和高光峰位、峰宽 | 数据色彩空间、方向、重复衰减和宿主近似 |
| 成片 | 先用同一人体和镜头，再分别更换皮肤与场景，记录照明及色彩管理 | 宿主资产、阴影和后期，不要求逐像素一致 |

每次报告给出提交、核心及宿主版本、输入、复跑步骤、误差及已知限制。无法运行的后端标为未验证。合成样本、代理测量和目标丝袜实测分别记录。

## 既有工作如何承接

- [#19](https://github.com/Yscgreedy/ReachinStockings/issues/19) 集中跟踪目标实物的采集、重复测量、参数标定和留出精度验收，涵盖纱线与应变、光学、张力、静态间隙、动态回复、袜口压力和软组织形变。采集协议和工具见[标定文档](CALIBRATION.md)。
- [#25](https://github.com/Yscgreedy/ReachinStockings/issues/25) 统筹工业研究。各模块可用明确标注的标称参数独立验收算法、回退和跨端一致性。工程验收通过后仍保留未标定标识。[#22](https://github.com/Yscgreedy/ReachinStockings/issues/22) 跟踪单丝散射模型与工程验证，#62 负责参考接口和对照向量。
- [#52](https://github.com/Yscgreedy/ReachinStockings/issues/52) 收口预览。[#51](https://github.com/Yscgreedy/ReachinStockings/issues/51) 记录环境回退、道具隔离以及 PR #57、#58 的实际处置。预览道具与鞋内衬诊断不阻塞插件。
- [#49](https://github.com/Yscgreedy/ReachinStockings/issues/49) 和 [#50](https://github.com/Yscgreedy/ReachinStockings/issues/50) 在静态基线后验证袜口作用区、工艺与褶皱数据。复用 [#23](https://github.com/Yscgreedy/ReachinStockings/issues/23) 接触和 [#24](https://github.com/Yscgreedy/ReachinStockings/issues/24) 动态实验，人体变形和位移由宿主执行。
