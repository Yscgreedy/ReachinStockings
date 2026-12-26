# 三端交付路线图

[#59](https://github.com/Yscgreedy/ReachinStockings/issues/59) 跟踪进度与关闭证据。[架构](ARCHITECTURE.md)定义边界，此处维护交付顺序与验收规则。Studio 与 CLI 目前可用，[Blender 原生插件](../plugins/blender/README.md)和 [UE 编辑器插件](../plugins/unreal/README.md)均已具备可本地构建安装的静态生成初版，原生材质、宿主交付与三端视觉对照仍需持续验收。下列阶段既记录既有基础，也约定未完成工作；不代表规划品类、动态及运行时能力已交付。

## 针织袜类产品范围

[#167](https://github.com/Yscgreedy/ReachinStockings/issues/167) 跟踪新增品类及分阶段验收。以下是规划目标，当前可用能力以各专项的验证结果为准。三端交付仍沿用 [#59](https://github.com/Yscgreedy/ReachinStockings/issues/59)，保留既有薄袜配方与静态资产回归。

首批以四类样品 [#175](https://github.com/Yscgreedy/ReachinStockings/issues/175) 组织验证。先冻结尺寸、人体、穿着轨迹、材料输入与比较方法，分别记录合成测试、宿主表现和 [#19](https://github.com/Yscgreedy/ReachinStockings/issues/19) 实物标定。

| 样品 | 关键验证 |
| --- | --- |
| 20D 黑色薄丝袜 | 透肤、方向高光、贴合和应变 |
| 100D 厚丝袜 | 遮蔽、厚度和压缩褶皱 |
| 白色罗纹棉袜 | 毛羽、罗纹、袜口和踝部堆积 |
| 厚毛圈运动袜 | 足底压缩、卸载回弹和鞋内接触 |

首条端到端路径采用同一双白色罗纹长袜。固定产品尺寸 [#170](https://github.com/Yscgreedy/ReachinStockings/issues/170)，逐步降低穿着高度 [#171](https://github.com/Yscgreedy/ReachinStockings/issues/171)，用厚度 [#172](https://github.com/Yscgreedy/ReachinStockings/issues/172)、弯曲 [#173](https://github.com/Yscgreedy/ReachinStockings/issues/173) 与自接触 [#179](https://github.com/Yscgreedy/ReachinStockings/issues/179) 检查材料守恒和轮廓，再恢复原状态。第二条路径用毛圈运动袜验证鞋内接触 [#182](https://github.com/Yscgreedy/ReachinStockings/issues/182)。

普通平针棉袜与上述样品共用基础能力。后续覆盖羊毛及混纺袜、堆堆袜、无足腿套、分趾袜和五趾袜。特殊开口和趾腔拓扑由 [#187](https://github.com/Yscgreedy/ReachinStockings/issues/187) 跟踪。织花和叠穿继续沿用 [#157](https://github.com/Yscgreedy/ReachinStockings/issues/157) 至 [#166](https://github.com/Yscgreedy/ReachinStockings/issues/166) 的分工。

## 下一步从哪里开始

[#60 静态资产契约与复跑命令](../validation/asset-v1/README.md)提供冻结配方、报告 Schema、期望值和 CPU 比较器。后续接口及宿主回归使用冻结配方。下方命令用于观察当前预设。

首例使用 `sheer_20d_black`、`cc0_female_standard`、绑定姿势、LOD0 和 512 贴图。黑色薄袜同时暴露透肤、轮廓和高光差异。后续扩展至浅色柔雾和窄高光。

```sh
cargo run --locked --release -p reachin-cli -- export --preset sheer_20d_black --resolution 512 --optics-v1 --display-scene --out exports/baseline-black
```

该命令生成现有格式的包。绑定姿势检查使用工程 LOD0，展示副本只用于镜头和姿态对齐。请将此对照组与冻结配方的输出分目录保存。

## 工作顺序

| 阶段 | 任务 | 前置 | 可检查的交付物 |
| --- | --- | --- | --- |
| A 核心 | [#60](https://github.com/Yscgreedy/ReachinStockings/issues/60) 固定跨宿主样本与资产数据契约 V1 | 现在 | 小型期望值、容差与失败样例 |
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

**阶段 A** 在 60 后并行开展 61 和 62。64 可在 62 后独立进行，不阻塞 65。保留现有 [CPU CI](../.github/workflows/cpu-asset-checks.yml) 与 [Windows 检查](../.github/workflows/windows-checks.yml)。有 GPU 或宿主依赖的测试单独报告。

**单文件交付** 与 63 并行。70 复用 61 的内存资产和 62 的光学定义。将一个 GLB 复制到空目录后，读取器应能恢复材质参数和已启用的光学贴图。用 60 的冻结样本与原配套文件对照。插件直接调用核心，不依赖 70 完成。

**阶段 B** 在干净 Blender 环境选择人体，生成、调参、撤销、保存重开和 Cycles 出图。全过程不启动 Studio，不要求用户中转文件。复用[贴合检查](../tools/test_blender_import_fit.py)、[微法线检查](../tools/test_blender_micro_normal.py)和[展示场景检查](../tools/check_display_scene_blender.py)保护旧路径。

**阶段 C** 在指定 UE 编辑器版本用同一输入生成静态网格和原生材质实例，回读数据并比较响应。角色重绑定、动画时应变、Chaos 和运行时性能预算待静态基线完成后单独立项。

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
