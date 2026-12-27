# ReachinStockings

ReachinStockings 用 Rust 生成程序化丝袜网格、织物和材质。项目采用共享算法、宿主原生实现的架构，独立版用于工程验证，Blender 和 Unreal Engine 插件面向生产。

**产品范围** 保留薄丝袜作为核心品类，并将普通棉袜、罗纹袜、运动袜、毛圈袜、羊毛及混纺袜、堆堆袜、腿套和分趾袜类纳入长期开发。各品类的支持进度见[针织袜类路线图](docs/ROADMAP.md#针织袜类产品范围)与 [#167](https://github.com/Yscgreedy/ReachinStockings/issues/167)。以下入口表说明现有交付能力。

| 入口 | 当前状态 |
| --- | --- |
| Studio 与 CLI | 已有。macOS 和 Windows 上使用 NSH 与 wgpu 实时预览，CLI 可从配方生成 GLB、OBJ、MaterialX 和 PBR 贴图。 |
| Blender 5.3 | 已有导出包导入脚本，以及可本地构建安装的[原生插件初版](plugins/blender/README.md)：调用共享 C ABI，选取人体、生成可撤销的静态 LOD0 网格和可编辑材质；Cycles 及保存重开固定 Blender 5.3.0 回归。4.x 不再维护或验收。 |
| Unreal Engine | 已有材质参考和手动适配指南，以及可构建安装的 [Win64 UE 5.9 编辑器插件初版](plugins/unreal/README.md)，调用共享 C ABI 生成静态网格资产，并有显式启用的[原生材质候选路径](plugins/unreal/docs/NATIVE_MATERIAL_V1.md)。 |

两款原生插件的现有路径以静态生成、原生材质及指定环境的阶段验证为主；宿主交付与完整视觉对照仍在推进。不代表所有规划品类、动态求解、角色重绑定、Chaos 或运行时已交付。

[架构与职责](docs/ARCHITECTURE.md) · [里程碑与验收](docs/ROADMAP.md) · [GitHub 总路线图 #59](https://github.com/Yscgreedy/ReachinStockings/issues/59)

Studio 启动、选择预设及 CLI 新建均统一使用工业规格模型（覆盖平纹、微罗纹、渔网 `SCY`/`DCY` 与天鹅绒 `ACY` 全部 9 个预设），默认启用双轴应变、双向张力本构、静态接触求解（`contact: true`）以及写实 PBR 单丝方向散射光学。已移除旧版 `PresetGeneration` / `--preset-generation`、`filament_optics` 开关、`micro_scale`、`stretch_ratio` 及 `StretchHeatmap`。参见[工业规格 V1 与 CLI 示例](docs/INDUSTRIAL.md)。

[本地标定、参考资料与致谢](docs/CALIBRATION.md)介绍如何复核拉伸实验并分析线性光学图像。数据集与实验报告留在仓库外。

Studio「材质」面板重构为 6 张卡片：`织法与色彩`、`纱线与织物结构`、`光学外观`、`力学接触与动态`、`渲染风格与调试` 以及默认折叠的 `高级与工程参数`（张力本构参数、针织机元数据、基础涂层覆写与 OpenPBR 1.39 只读 IR）。所有工业参数已改为分段选择器/滑条并实时生效（无需点击「应用」），松弛周长/长度与张力本构参数在松手后自动重算接触网格；「光学外观」默认开启 `旦数随纱线联动`，远距离视角下 `Plain` / `SCY` / `DCY` / `ACY` 及渔网均响应线密度、单丝数与织物密度变化。

## 预览

- **macOS**：安装 Rust 后，在项目根目录运行 `cargo run --release -p reachin-studio`。
- **Windows x64**：安装 Rust 的 MSVC 工具链和 Visual Studio C++ Build Tools（含 Windows SDK），并使用支持 Direct3D 12 的显卡和驱动。在仓库目录双击 `Launch-Studio.cmd`，或在 PowerShell 运行 `.\Launch-Studio.cmd`。它使用锁定依赖构建并启动 Release 版；若只想构建，运行 `.\Launch-Studio.cmd --build-only`。首次构建可能需要下载 Cargo 依赖。若预览不可用，仍可通过下方 CLI 导出，无需 GPU。

选择光学等效 20D 薄纱，在「材质 → 光学外观」调节透肤对拉伸的敏感度和微纤维丝光；全部四种织法均按松弛态工业参考与双轴应变计算微观织纹。普通视距下，薄纱按整个线圈的平均覆盖率着色。点击「纱线」进入微距，查看针织孔隙、交叠和沿纱线走向变化的高光。网眼、天鹅绒和罗纹保留各自的工业包覆与结构特征。

在 Studio 的「材质 → 渲染 → 纤维束散射 · 实验预览」中可以切换包覆纱分层反射与透射，观察同一配方下的变化。默认关闭，只影响视口。支持条件和对照方法见[纤维束散射](docs/BUNDLE_SCATTERING.md)。

Studio 新建时及内置预设都从无装饰的基本款开始，保留素面袜口、加固区、染色与织纹。Studio 暂不提供蕾丝、后缝线、花纹及仿旧抽丝的编辑控件；已保存的 `.rsk.json` 中显式设置的装饰仍会预览和导出。 若想把旧配方改回基本款，可在「款式」中选择「只移除装饰」。旧预设 ID 可继续使用，但会生成新版基本款；要复现之前的装饰款，请通过 `--recipe` 传入原来导出的配方。

Studio「材质」的「独立基础 PBR 涂层」允许单独减弱镜面涂层而保留油光所决定的基础粗糙度等参数；开启时从当前自动权重开始，关闭时重新随织法和油光计算。CLI 导出可用 `--coat-weight 0.0` 至 `--coat-weight 1.0` 或 `--coat-weight auto`（配方 `textile.coat_weight_override`；省略或 null 均为自动）。不传此参数会保留已保存的配方设置。它只改变 OpenPBR 基础涂层权重及 GLB、MaterialX 和 Blender 配套导入脚本读取的对应材质参数，不改变几何、透肤、贴图或基础镜面/涂层粗糙度参数；改变涂层混合强度自然会影响最终高光外观。不控制旧装饰中的局部硅胶效果或 Anime NPR 的高光条带，也不等于关闭全部镜面反射。

Studio「材质 → 主高光粗糙度覆写」可独立设置共享基底粗糙度。也可在配方中设置 `textile.specular_roughness_override`，由 Blender「Load Recipe JSON」、UE 原生配方或 CLI 读取。CLI 的 `--specular-roughness 0.0` 至 `--specular-roughness 1.0` 覆写已保存值；`--specular-roughness auto` 恢复自动。省略或填 `null` 保留历史的织法、油光、材料和风格推导；显式 `0` 不是自动。独立值覆盖主镜面层标量，始终保留张力与织纹的局部调制；烘焙 ORM.G 及 Studio 的局部粗糙度仍限制在 0.12–0.92，不等于关闭镜面反射或做绝对无粗糙度的镜面。它不修改油光、涂层、绒光、法线、光学覆盖率或几何。旧核心虽可读取新配方但不执行此覆写，请使用包含本控制的核心重新生成。三端使用相同输入不代表渲染外观相同。

独立主镜面反射权重：Studio 同名控件、配方 `textile.specular_weight_override` 和 CLI `--specular-weight <auto|0..1>` 均可控制，自动值为历史默认 1；显式 0 衰减主介质反射而不改变贴图、透肤、涂层、绒光或几何。Studio 对主 GGX/纤维高光、微闪、IBL 及软箱主反射贡献施加权重，不把被移除的主反射能量重新分配到透射；保留独立涂层、绒光、艺术化边缘和局部硅胶/线结高光。旧软箱采用主层和涂层共用的混合粗糙度，本控制仅调其中主层增益；Anime NPR 不使用该控制。原生 Blender Principled `Specular IOR Level = 0.5 × weight`，GLB 非默认值映射 `KHR_materials_specular.specularFactor`（读取器不支持扩展时保留旧反射，精确 IOR 仍在共享材质 IR）。UE 采用已有介质 F0 权重，兼容 Default Lit 路径映射可能夹限；不同宿主的掠射/多层反射及光学能量分配仍不等价。旧核心可能忽略新配方字段。

Studio 的「主高光与微结构」可分别覆写各向异性、纤维轴旋转、微法线强度与粗糙度变化。CLI 使用 `--anisotropy`、`--axis-rotation`、`--micro-normal`、`--roughness-variation`，每项接受 `auto` 或 0 至 1。旋转 0.5 对应 90°。Blender 与 UE 的旋转需要启用针织方向并使用支持的织法。参见 [#95 参数、验证与回退](docs/HIGHLIGHTS.md)。

独立基础涂层粗糙度：Studio「基础涂层覆写」、配方 `textile.coat_roughness_override` 或 CLI `--coat-roughness <auto|0..1>`，自动态恢复既有随油光及织法推导的数值，显式 0 与自动不同。它只改变共享涂层粗糙度；涂层权重、主粗糙度、主镜面权重和所有贴图保持不变。Studio 保留局部张力调制、GGX 采样下限和旧软箱混合粗糙度；Blender 与 GLB 使用 Coat Roughness / clearcoatRoughnessFactor；UE Substrate 映射为第二粗糙度而非真正独立表面涂层，兼容路径不支持涂层，不能期待相同视觉。0 即最低输入值，不表示宿主支持理想 δ 镜面。

## 导出

```sh
cargo run --release -p reachin-cli -- list-presets
cargo run --release -p reachin-cli -- export --preset sheer_20d_black --out exports/sheer --resolution 2048
cargo run --release -p reachin-cli -- export --recipe exports/sheer/recipe.rsk.json --out exports/rebake
```

单件产品交换 V1 的旧 Recipe 可以迁移并通过明确的 ProductDocument CLI 入口交付现有静态资产包（旧袜类资源支持内置 CC0 人台，也可以用 `--external-body` 为声明外部人体的文档绑定 OBJ 或 GLB。其他有效产品会给出未支持诊断）：

```sh
cargo run --release -p reachin-cli -- migrate-product --recipe exports/sheer/recipe.rsk.json --namespace catalog/sheer > sheer.product.json
cargo run --release -p reachin-cli -- export-product --document sheer.product.json --out exports/from-product > sheer.export-report.json
```

导出目录必须是不存在的新目录，且父目录已存在；文档和 JSON 回执保存在资产包之外。详见 [ProductDocument CLI 能力、覆盖范围及回归验证](validation/product-compiler-v1/README.md#直接-cli-生产入口)。

Studio 和 CLI 使用相同的人台选择：显式指定的 OBJ/GLB 优先，其次按配方选择内置 CC0 1.0 女性素体（默认 `cc0_female_standard`，另有 `cc0_female_generic` 与 `cc0_female_athletic` 衍生自 MakeHuman / MPFB2）。旧版程序化人台已移除，历史配方中的 `pose.use_cc0_mannequin` 仍可向后兼容反序列化并自动回落到内置 CC0 素体。将本地 UE 5.9（Quinn/MetaHuman）或 Blender 导出的 `.glb`/`.obj` 放入 `local_mannequins/`（已 `.gitignore`）可在 Studio 人台面板一键切换。`manifest.json` 记录实际人台类型，不包含本地路径。

外部网格的轴向和单位默认沿用原来的自动推断；轴向已知时可显式指定两者，例如：
```sh
cargo run --release -p reachin-cli -- export --preset sheer_20d_black --body body.obj --body-axes z_up_positive_y --body-units mm --out exports/body
```
支持四种右手轴向 `y_up_positive_z`、`y_up_negative_z`、`z_up_positive_y`、`z_up_negative_y` 及 `m/dm/cm/mm`。二者须同时指定；`--body-axes auto`（不带单位）重置外部配方为 Auto。显式设置保存在配方的 `body_input` 中，回烘和 Studio 加载配方时会复用。Studio 导入外部网格后，可在人台面板先选择朝向和单位，再点击「应用并重新载入」；仅修改草稿不会改变预览或导出。`manifest.json` 记录实际变换及逆矩阵。GLB 的设置只解释原始 POSITION，显式模式拒绝无可靠静态实例放置的 GLB。详见[坐标和单位选择](docs/METAHUMAN_IMPORT.md#三reachinstockings-自动坐标系与尺度校准)。

导出使用同一人台的静止绑定姿态及服装网格各高度的平均拉伸，不烘入 Studio 当前的动画姿态。Studio 根据姿态和观察距离动态着色，静态贴图只记录烘焙时的材质。第三方渲染器需自行处理动态拉伸与纹理过滤。

导出包不包含外部人台或其本地路径。回烘这类配方时，CLI 须重新传入 `--body <mesh.obj|mesh.glb>`，Studio 须重新导入对应人台。Studio 会缓存已加载的外部网格供预览；若原文件在其他程序中被修改，请在导出前重新选择该文件。

导出的 `stocking_subd.obj` 保留生成网格的四边面和其余三角面（例如闭合袜尖）。从内置 CC0 或外部人台生成的贴合网格裁自人物三角表面，不转成四边面；低阶 LOD 会尝试减少三角面，同时保留裁切边缘、UV 接缝及与未勒紧人台表面的间隙。无法安全折叠时保留更多面，不强求目标面数。实际面数见 `manifest.json` 的 `lod_budgets`（GLB）和 `obj_topology`（OBJ）。这个静态减面检查不消除原始贴合网格的穿插，也不保证勒紧、蒙皮或动画后的间隙。

贴合网格按人台归一化高度裁切，低端（露趾时至少为 `0.065`）和高端都落实到实际网格边缘，并与预览和贴图覆盖范围一致。裁切不补建外部网格中缺失的面，不保证任意姿态下无穿插；外部人台没有面落入选定范围时，导出会报错。

**实验性 LOD0 渲染面数。** 配方可设置 `export.render_triangle_budget`：`{"mode":"original"}`、`{"mode":"4x"}`、`{"mode":"16x"}` 或 `{"mode":"custom","triangles":40000}`。不设置或设为 `null` 时沿用原行为。只统计双腿袜体的 LOD0 三角面，不计人台和配饰。自定义面数不超过目标，在 1×、4×、16× 中选最高一档；目标低于原面数、超过 131072 面或细分无法通过几何、拓扑、UV、切线与资源校验时，拒绝导出而不是静默回退。`manifest.json` 的 `render_triangle_budget` 记录目标、实出面数、细分级数及未达目标的原因；C ABI 调用方可先检测再使用可选的 `reachin_assets_get_render_budget_json_v1`，旧库可能忽略新字段。

启用细分时，静态 LOD0 的 GLB 与 OBJ 交付同一套三角面，重建 GLB 切线，并仅对加密 OBJ 保留浮点往返精度；LOD0 拓扑检查沿用原网格焊接身份及精确重心细分映射、验证实际边连通和接缝位置，避免把新生成的微小面误合并（lod0_weld_basis: "inherited_original_dyadic"），原固定距离重焊结果仍单列为 lod0_proximity_diagnostic；`static_contact_lod0` 仍以原始贴合网格为基准。其余 LOD、贴图、面料参数、求解和实时预览不变。线性细分是测试采样密度的对照，不会找回曲率，不声称改善贴合、物理或视觉拟真。Studio 的工程资产导出面板可选择关闭、原始、4×、16× 或提交自定义整数上限；输入无效不改已选设置。最终显示真实导出回执中的原始、目标及实出面数与未达原因，而非使用实时预览面数估计。配方加载与保存保留该设置，实时预览与动态求解不因预算编辑重新构建。其他宿主需独立接入并验证可选回执和实际面数；旧库可能静默忽略配方字段，不能视为宿主已实现此功能。

GLB 的默认几何保留配方设置的勒紧形状。启用 `export.export_body_squish_morph` 且程序化人台确有勒紧形变时，`BS_Stocking_ThighRelease` 从权重 `0` 的配方形状过渡到权重 `1` 的零力度形状（位置、法线、切线）；内置 CC0 和外部人台不导出无效的形态键。 静态贴图不会随形态键权重重新烘焙。`manifest.json` 的 `thigh_release` 记录实际导出的形态键和 LOD 文件。勒紧是解析形变，不是布料求解或防穿透保证；目标人台没有同步压痕时，选择导出「匹配原人台」，或在 CLI 加 `--fit-basis target-neutral`（配方 `export.fit_basis: "target_neutral"`）。导出网格和贴图均使用零压痕力度，保留设计力度与预览，只改变导出基准；`manifest.json` 的 `garment_fit` 记录两个力度。不选此项时沿用旧预览形状。该选项只消除人为压痕与原人台之间的差异，尖锐曲面或动态姿态仍可能穿插，必须检查实际贴合。GLB 提供的是参考/估算骨架，本工具不会保留外部角色的原始蒙皮或替代 Blender/UE 的重新绑定。

GLB 导出在最终三角面上使用 MikkTSpace（纯 Rust 的 `bevy_mikktspace`，MIT/Apache-2.0 及 Zlib 许可）。不同角切线域共享一个源顶点时，按域复制 GLB 顶点及其蒙皮权重、UV 和变形目标数据，而不改变三角面顺序、预览网格或 OBJ 拓扑。GLB 的法线贴图采用 +Y 约定。无法生成有效角切线时，完整资产包通常在写入前报错。仅对不含真实变形目标的外部贴合网格，若缺失的 MikkTSpace 切线仅发生在 UV 面积恰为 0、几何面积非 0 的三角面上，且其他非退化 UV 面的切线均有效，则该 LOD 省略 GLB TANGENT，保留原有顶点、UV、面和蒙皮属性，允许导入器自行重建切线。CLI/Studio 提示与 `manifest.json` 的 `glb_tangent_space` 记录各 LOD 状态、受影响三角面和角数；坍缩的 UV 本身仍无法提供可靠方向性法线贴图，不保证这部分材质的渲染效果，可调整源网格或裁切（例如合理的开趾范围）。其他几何、非退化 UV 切线和变形端点错误仍会拒绝。Rust 低层 `try_build_glb` 同样返回错误；保留的 `build_glb` 兼容接口不得不回退时省略 TANGENT，交由导入器重建。

需要让直接导入 GLB 的支持 `KHR_materials_sheen` 的工具响应配方丝光权重时，可在 Studio「工程资产导出」启用「GLB 绒光按权重」，或传入 CLI `--gltf-sheen weighted`（配方 `export.gltf_weighted_sheen = true`）。它近似以线性绒光颜色乘独立绒光权重来表示 glTF 的单一颜色强度；此扩展仍是可选的。只改变 GLB 绒光颜色因子和配方/清单的显式映射记录；几何、贴图、Optics V1、MaterialX、OpenPBR JSON 和 Blender 配套导入脚本的独立权重/颜色设置不变。未开启时沿用旧版 GLB；`--gltf-sheen legacy` 可明确恢复旧映射。不保证 UE 或其他导入器支持该扩展，也不声称两种材质模型的渲染完全等价。

当前 GLB 输出为 14 骨下半身参考骨架、每顶点最多 4 个权重，可独立导入 Blender/UE5；不会继承外部角色的原骨架或权重。各 LOD 是独立文件，需在下游配置。Unity/Godot/UE 的 HLSL 或模板是材质构建参考，尚未验收直接 Wardrobe、Chaos Cloth 或 UE 实时透肤效果。详见[下游导入与重绑定](docs/METAHUMAN_IMPORT.md)。

需要在 Blender 或 UE 中试验随视角变化的织物遮挡时，可在 CLI 导出时加 `--optics-v1`（贴图边长不超过 1024）。常规 GLB 和贴图不变；导出包自带的 Blender 导入脚本会在清单和贴图有效时自动接入该遮挡计算，否则保留原来的静态透明度。详见[Optics V1 材质接线](docs/OPTICS_V1.md)。

Blender 的 `import_blender.py` 只重建材质，保留 GLB 的贴合网格及蒙皮，不自动给袜面加细分。若离线渲染需要细分或真实位移，请在 Blender 中手动设置，并检查人台与袜面在目标姿态下仍然贴合。已导入旧版资产可先关闭袜面 `SubD_Stocking` 的视口和渲染开关，再检查露肤是否消失；无需重烘贴图。

对具有有效 `strain` 清单、其有效工业图表区域的宏贴图已平均单针组织的平纹薄袜，Blender 导入脚本按 `strain.stitches_per_uv` 布置补充细节法线，不再在整腿 UV 上固定重复六次。细节贴图本身含 5 个纵行、12 个横列。圆周取最接近的整块贴图次数以保持 UV 接缝周期性，轴向精确按横列数除以 12；若圆周近似误差超过 1%，则沿用原设置。其他组织、尚未平均到单针尺度的宏贴图及缺少有效清单的包也沿用原设置。本项只改变新包的 Blender 导入脚本；旧包、GLB、贴图、透明度、骨架和贴合网格不变。缺少有效参考应变的局部烘焙回退也不改变；此法不代表实测织物尺寸。

需要把静态预览姿势和镜头带入 Blender 时，可选择[展示场景 V1](docs/DISPLAY_SCENE.md)。该选项另存展示用 GLB 与数据说明，不改动工程 GLB。

### 版型拓扑校验

导出会检查 UV 接缝位置合并后的实际面连通片与裁切边界环：独立袜类应为两件、每件一个上口，露趾或非零起点时每件还需一个下口；连裤袜应为一件、一个腰口，露趾或非零起点时需两个下口。普通模式保留所选几何并给出提示；CLI 使用 `--strict-topology`（或配方 `export.require_style_topology = true`，Studio 工程导出面板也可选择严格）时，不符合或焊接存在歧义的资产包在写出前被拒绝；`export-all` 按资产包分别校验，不是整批事务。每份已导出 LOD 的实际连通片、边界环与退化 / 非流形等异常见 `manifest.json` 的 `style_topology`。

使用内置 CC0 人台时，新建高筒袜默认上界为 `0.66`（两件、各一个上口），连裤袜为 `0.90`（一件、一个腰口）；原过膝袜预设的 `0.62` / `0.64` 保留。此处高度以该人台为基准：旧高筒袜的 `0.76`–`0.78` 会进入连胯区域，旧连裤袜的 `1.0` 会闭合腰部。已保存配方、手动长度及切换人台时已有的裁切不会自动修改；CLI 以 `--body` 新建基本款及 Studio 在外部/程序化人台上主动选版型时，仍使用原通用版型默认值，需按实际人台校验。校验不自动缩短、拆分、缝合或补洞，不保证任意姿态下的身体贴合或碰撞。

## 验证

运行 `cargo test --workspace` 和 `cargo clippy --workspace --all-targets -- -D warnings`。有可用的 wgpu 适配器时，运行 `cargo test -p reachin-gpu sheer_detail_is_reserved_for_macro_views` 可生成三档视距的对照图 `exports/sheer_distance.png`。无可用设备时会跳过离屏渲染验证。

Windows CI 检查 Studio 能否完成原生构建，以及 CLI 在含中文和空格的路径下能否导出并复现 GLB；窗口交互与 GPU 预览需要在 Windows 桌面上另行验收。

[架构设计](docs/ARCHITECTURE.md) · [导入自定义人台](docs/METAHUMAN_IMPORT.md) · [内置人台授权](crates/reachin-body/assets/mannequins/LICENSE_CC0.txt)
