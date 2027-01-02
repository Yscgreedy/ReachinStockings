# 静态资产导出

[首次导出](../README.md#导出) · [产品文档](#产品文档) · [外部人台](#外部人台) · [网格与面数](#网格与面数) · [GLB 与材质](#glb-与材质) · [版型拓扑校验](#版型拓扑校验)

导出使用同一人台的静止绑定姿态及服装网格各高度的平均拉伸，不烘入 Studio 当前的动画姿态。Studio 根据姿态和观察距离动态着色，静态贴图只记录烘焙时的材质。第三方渲染器需自行处理动态拉伸与纹理过滤。

只想调整现有袜子的主高光时，可先用[可编辑主高光配方](HIGHLIGHTS.md#保留已有配方的高光编辑)生成新配方，无需导出网格；再由 CLI、Blender 等已有配方导入路径使用。

## 产品文档

先按[首次导出](../README.md#导出)生成配方，再迁移到 ProductDocument V1 并导出静态包。旧袜类资源支持内置 CC0 人台。若产品文档声明了外部人体，用 `--external-body` 绑定 OBJ 或 GLB。其他产品即使通过格式校验，也可能收到未支持诊断。

```sh
cargo run --locked --release -p reachin-cli -- migrate-product --recipe exports/sheer/recipe.rsk.json --namespace catalog/sheer > sheer.product.json
cargo run --locked --release -p reachin-cli -- export-product --document sheer.product.json --out exports/from-product > sheer.export-report.json
```

导出目录必须是不存在的新目录，且父目录已存在；文档和 JSON 回执保存在资产包之外。详见 [ProductDocument CLI 能力、覆盖范围及回归验证](../validation/product-compiler-v1/README.md#直接-cli-生产入口)。

## 外部人台

Studio 和 CLI 使用相同的人台选择：显式指定的 OBJ/GLB 优先，其次按配方选择内置 CC0 1.0 女性素体（默认 `cc0_female_standard`，另有 `cc0_female_generic` 与 `cc0_female_athletic` 衍生自 MakeHuman / MPFB2）。旧版程序化人台已移除，历史配方中的 `pose.use_cc0_mannequin` 仍可向后兼容反序列化并自动回落到内置 CC0 素体。将本地 UE 5.9（Quinn/MetaHuman）或 Blender 导出的 `.glb`/`.obj` 放入 `local_mannequins/`（已 `.gitignore`）可在 Studio 人台面板一键切换。`manifest.json` 记录实际人台类型，不包含本地路径。

外部网格的轴向和单位默认沿用原来的自动推断；轴向已知时可显式指定两者，例如：
```sh
cargo run --locked --release -p reachin-cli -- export --preset sheer_20d_black --body body.obj --body-axes z_up_positive_y --body-units mm --out exports/body
```
支持四种右手轴向 `y_up_positive_z`、`y_up_negative_z`、`z_up_positive_y`、`z_up_negative_y` 及 `m/dm/cm/mm`。二者须同时指定；`--body-axes auto`（不带单位）重置外部配方为 Auto。显式设置保存在配方的 `body_input` 中，回烘和 Studio 加载配方时会复用。Studio 导入外部网格后，可在人台面板先选择朝向和单位，再点击「应用并重新载入」；仅修改草稿不会改变预览或导出。`manifest.json` 记录实际变换及逆矩阵。GLB 的设置只解释原始 POSITION，显式模式拒绝无可靠静态实例放置的 GLB。详见[坐标和单位选择](METAHUMAN_IMPORT.md#三reachinstockings-自动坐标系与尺度校准)。

导出包不包含外部人台或其本地路径。回烘这类配方时，CLI 须重新传入 `--body <mesh.obj|mesh.glb>`，Studio 须重新导入对应人台。Studio 会缓存已加载的外部网格供预览；若原文件在其他程序中被修改，请在导出前重新选择该文件。

## 网格与面数

导出的 `stocking_subd.obj` 保留生成网格的四边面和其余三角面（例如闭合袜尖）。从内置 CC0 或外部人台生成的贴合网格裁自人物三角表面，不转成四边面；低阶 LOD 会尝试减少三角面，同时保留裁切边缘、UV 接缝及与未勒紧人台表面的间隙。无法安全折叠时保留更多面，不强求目标面数。实际面数见 `manifest.json` 的 `lod_budgets`（GLB）和 `obj_topology`（OBJ）。这个静态减面检查不消除原始贴合网格的穿插，也不保证勒紧、蒙皮或动画后的间隙。

贴合网格按人台归一化高度裁切，低端（露趾时至少为 `0.065`）和高端都落实到实际网格边缘，并与预览和贴图覆盖范围一致。裁切不补建外部网格中缺失的面，不保证任意姿态下无穿插；外部人台没有面落入选定范围时，导出会报错。

**实验性 LOD0 渲染面数。** 配方可设置 `export.render_triangle_budget`：`{"mode":"original"}`、`{"mode":"4x"}`、`{"mode":"16x"}` 或 `{"mode":"custom","triangles":40000}`。不设置或设为 `null` 时沿用原行为。只统计双腿袜体的 LOD0 三角面，不计人台和配饰。自定义面数不超过目标，在 1×、4×、16× 中选最高一档；目标低于原面数、超过 131072 面或细分无法通过几何、拓扑、UV、切线与资源校验时，拒绝导出而不是静默回退。`manifest.json` 的 `render_triangle_budget` 记录目标、实出面数、细分级数及未达目标的原因；C ABI 调用方可先检测再使用可选的 `reachin_assets_get_render_budget_json_v1`，旧库可能忽略新字段。

启用细分时，静态 LOD0 的 GLB 与 OBJ 交付同一套三角面，重建 GLB 切线，并仅对加密 OBJ 保留浮点往返精度；LOD0 拓扑检查沿用原网格焊接身份及精确重心细分映射、验证实际边连通和接缝位置，避免把新生成的微小面误合并（lod0_weld_basis: "inherited_original_dyadic"），原固定距离重焊结果仍单列为 lod0_proximity_diagnostic；`static_contact_lod0` 仍以原始贴合网格为基准。其余 LOD、贴图、面料参数、求解和实时预览不变。线性细分是测试采样密度的对照，不会找回曲率，不声称改善贴合、物理或视觉拟真。Studio 的工程资产导出面板可选择关闭、原始、4×、16× 或提交自定义整数上限；输入无效不改已选设置。最终显示真实导出回执中的原始、目标及实出面数与未达原因，而非使用实时预览面数估计。配方加载与保存保留该设置，实时预览与动态求解不因预算编辑重新构建。其他宿主需独立接入并验证可选回执和实际面数；旧库可能静默忽略配方字段，不能视为宿主已实现此功能。

## GLB 与材质

GLB 的默认几何保留配方设置的勒紧形状。启用 `export.export_body_squish_morph`、采用非外部人台（当前为内置 CC0 人台）、进行非单腿导出，且至少一个交付 LOD 具有非零勒紧位移时，会生成零力度端点。仅实际端点位置不同的 LOD 导出 `BS_Stocking_ThighRelease`，从权重 `0` 的导出基准形状过渡到权重 `1` 的零力度形状（位置、法线、切线）。外部人台、单腿导出及无实际位移的 LOD 不生成该形态键。静态贴图不会随形态键权重重新烘焙。`manifest.json` 的 `thigh_release` 记录实际导出的形态键和 LOD 文件。勒紧是解析形变，不是布料求解或防穿透保证；目标人台没有同步压痕时，选择导出「匹配原人台」，或在 CLI 加 `--fit-basis target-neutral`（配方 `export.fit_basis: "target_neutral"`）。导出网格和贴图均使用零压痕力度，保留设计力度与预览，只改变导出基准；`manifest.json` 的 `garment_fit` 记录两个力度。不选此项时沿用旧预览形状。该选项只消除人为压痕与原人台之间的差异，尖锐曲面或动态姿态仍可能穿插，必须检查实际贴合。GLB 提供的是参考/估算骨架，本工具不会保留外部角色的原始蒙皮或替代 Blender/UE 的重新绑定。

GLB 导出在最终三角面上使用 MikkTSpace（纯 Rust 的 `bevy_mikktspace`，MIT/Apache-2.0 及 Zlib 许可）。不同角切线域共享一个源顶点时，按域复制 GLB 顶点及其蒙皮权重、UV 和变形目标数据，而不改变三角面顺序、预览网格或 OBJ 拓扑。GLB 的法线贴图采用 +Y 约定。无法生成有效角切线时，完整资产包通常在写入前报错。仅对不含真实变形目标的外部贴合网格，若缺失的 MikkTSpace 切线仅发生在 UV 面积恰为 0、几何面积非 0 的三角面上，且其他非退化 UV 面的切线均有效，则该 LOD 省略 GLB TANGENT，保留原有顶点、UV、面和蒙皮属性，允许导入器自行重建切线。CLI/Studio 提示与 `manifest.json` 的 `glb_tangent_space` 记录各 LOD 状态、受影响三角面和角数；坍缩的 UV 本身仍无法提供可靠方向性法线贴图，不保证这部分材质的渲染效果，可调整源网格或裁切（例如合理的开趾范围）。其他几何、非退化 UV 切线和变形端点错误仍会拒绝。Rust 低层 `try_build_glb` 同样返回错误；保留的 `build_glb` 兼容接口不得不回退时省略 TANGENT，交由导入器重建。

需要让直接导入 GLB 的支持 `KHR_materials_sheen` 的工具响应配方丝光权重时，可在 Studio「工程资产导出」启用「GLB 绒光按权重」，或传入 CLI `--gltf-sheen weighted`（配方 `export.gltf_weighted_sheen = true`）。它近似以线性绒光颜色乘独立绒光权重来表示 glTF 的单一颜色强度；此扩展仍是可选的。只改变 GLB 绒光颜色因子和配方/清单的显式映射记录；几何、贴图、Optics V1、MaterialX、OpenPBR JSON 和 Blender 配套导入脚本的独立权重/颜色设置不变。未开启时沿用旧版 GLB；`--gltf-sheen legacy` 可明确恢复旧映射。不保证 UE 或其他导入器支持该扩展，也不声称两种材质模型的渲染完全等价。

当前 GLB 输出为 14 骨下半身参考骨架、每顶点最多 4 个权重，可独立导入 Blender/UE5；不会继承外部角色的原骨架或权重。各 LOD 是独立文件，需在下游配置。Unity/Godot/UE 的 HLSL 或模板是材质构建参考，尚未验收直接 Wardrobe、Chaos Cloth 或 UE 实时透肤效果。详见[下游导入与重绑定](METAHUMAN_IMPORT.md)。

### 可选袜尖接触导出

闭趾中立连裤袜可用 `export --recipe ... --fit-basis target-neutral --toe-contact --out NEW_DIR` 输出带有界静态袜尖贴合的普通 GLB/OBJ/PBR 包；仅支持明确的内置人台和配方范围。可在配方中为这条入口选原始、4× 或 16× 渲染预算，仅对已贴合的 LOD0 做线性分割，不重新拟合。它不是默认流程、不承诺任意足部/姿态防穿透，也不能与 `--blender-knit-axis` 组合。查看[复现入口、拒绝条件和清单字段](toe-contact-export.md)。

### 曲面重建对照

`export --recipe INPUT.rsk.json --contact-render-surface --out NEW_DIR` 只支持内置 Standard、中立 `relaxed`、双腿闭趾连裤袜。配方必须设置 `export.fit_basis: "target_neutral"`、`export.render_triangle_budget: {"mode":"4x"}`、`export.export_body_squish_morph: false`。不支持姿态偏移、外部人台、配饰或展示包，不可与 `--toe-contact`、`--blender-knit-axis` 合用。去掉新参数就是同面数的线性对照，不改默认调用。

曲面路径只移动小腿/膝部的合格新顶点，原顶点及足踝、足尖、腰袜口和交界处保持线性对照位置。它先校验线性细分的来源拓扑，再单独校验移动后的属性、朝向、表面扫掠与终点自交；未获得有效位移或目标误差未下降时拒绝输出，不悄悄退回线性包。GLB 和 OBJ 均使用实际重建 LOD0；LOD1/2 与粗网格烘焙的纹理不变。清单 `contact_render_surface` 报告位移、目标间隙 RMS、同源三角形中心到人体的单向距离和冻结人体锚点的反向距离；这些采样统计不等于整面最小间隙、物理压力、动态防穿透或肉眼改善。


### 角度透射与 Blender 导入

需要在 Blender 或 UE 中试验随视角变化的织物遮挡时，可在 CLI 导出时加 `--optics-v1`（贴图边长不超过 1024）。标准材质保留静态透明度，光学贴图同时写入[单文件 GLB](GLB_MATERIAL_V1.md)；导出包自带的 Blender 导入脚本会在清单和贴图有效时自动接入该遮挡计算，否则保留原来的静态透明度。详见[Optics V1 材质接线](OPTICS_V1.md)。

Blender 的 `import_blender.py` 只重建材质，保留 GLB 的贴合网格及蒙皮，不自动给袜面加细分。若离线渲染需要细分或真实位移，请在 Blender 中手动设置，并检查人台与袜面在目标姿态下仍然贴合。已导入旧版资产可先关闭袜面 `SubD_Stocking` 的视口和渲染开关，再检查露肤是否消失；无需重烘贴图。

对具有有效 `strain` 清单、其有效工业图表区域的宏贴图已平均单针组织的平纹薄袜，Blender 导入脚本按 `strain.stitches_per_uv` 布置补充细节法线，不再在整腿 UV 上固定重复六次。细节贴图本身含 5 个纵行、12 个横列。圆周取最接近的整块贴图次数以保持 UV 接缝周期性，轴向精确按横列数除以 12；若圆周近似误差超过 1%，则沿用原设置。其他组织、尚未平均到单针尺度的宏贴图及缺少有效清单的包也沿用原设置。本项只改变新包的 Blender 导入脚本；旧包、GLB、贴图、透明度、骨架和贴合网格不变。缺少有效参考应变的局部烘焙回退也不改变；此法不代表实测织物尺寸。

需要把静态预览姿势和镜头带入 Blender 时，可选择[展示场景 V1](DISPLAY_SCENE.md)。该选项另存展示用 GLB 与数据说明，不改动工程 GLB。

## 版型拓扑校验

导出会检查 UV 接缝位置合并后的实际面连通片与裁切边界环：独立袜类应为两件、每件一个上口，露趾或非零起点时每件还需一个下口；连裤袜应为一件、一个腰口，露趾或非零起点时需两个下口。普通模式保留所选几何并给出提示；CLI 使用 `--strict-topology`（或配方 `export.require_style_topology = true`，Studio 工程导出面板也可选择严格）时，不符合或焊接存在歧义的资产包在写出前被拒绝；`export-all` 按资产包分别校验，不是整批事务。每份已导出 LOD 的实际连通片、边界环与退化 / 非流形等异常见 `manifest.json` 的 `style_topology`。

使用内置 CC0 人台时，新建高筒袜默认上界为 `0.66`（两件、各一个上口），连裤袜为 `0.90`（一件、一个腰口）；原过膝袜预设的 `0.62` / `0.64` 保留。此处高度以该人台为基准：旧高筒袜的 `0.76`–`0.78` 会进入连胯区域，旧连裤袜的 `1.0` 会闭合腰部。已保存配方、手动长度及切换人台时已有的裁切不会自动修改；CLI 以 `--body` 新建基本款及 Studio 在外部人台上主动选版型时，仍使用原通用版型默认值，需按实际人台校验。校验不自动缩短、拆分、缝合或补洞，不保证任意姿态下的身体贴合或碰撞。

### Opt-in neutral closed-pair material domains

The ordinary full-pair export intentionally retains its historical shared
cylindrical UV texture. To isolate the contributors of opposite legs on a
**single connected closed pantyhose**, use:

```sh
reachin-cli export-charted-pair --recipe neutral-lod0.rsk.json --out new-directory
reachin-cli export-charted-pair --recipe neutral-lod0.rsk.json --out left-look \
    --left-specular-roughness 0.53
```

The new command requires an explicit bundled CC0 relaxed neutral plain-sheer
pantyhose recipe. Require `export.fit_basis = "target_neutral"`,
`export.export_lods = false`, `export.export_body_squish_morph = false`,
`export.optics_v1 = true`, closed toes and `s_start = 0`, macro resolution
256–1024 and micro resolution 64–512. No external/posed input, shared garment
layers, accessories/decorations, render subdivision or display scene is
accepted. The actual generated garment must pass the closed one-piece style
topology gate; an unsupported recipe or geometry fails before the destination
is reserved. This command does not silently modify the input recipe's output
settings. An ordinary disk/permission error after the destination reservation
can leave a partial newly-created directory; the command never overwrites an
existing file.

Each original triangle has a single explicit material-domain owner. A face
belongs to Left or Right only when **all three** raw LOD0 corners have positive
skin weights exclusively on that leg's known lower-body joints. Any mixed
side, root or pelvis support is assigned to **SharedTransition**, a third
material, not guessed as a leg. This is the neutral bundled joint-support
contract, not a recovered anatomical or manufacturing panel seam. The three
GLB primitives share the same tangent-split vertex accessors and retain the
legacy periodic U / (1-V) file UV coordinates, normals, skin weights and every
original triangle winding. No geometric cut, UV rescale or independent
per-primitive tangent reconstruction takes place. A receiving importer may
duplicate vertex instances at primitive boundaries (stock Blender 5.3 does);
the actual physical triangle corner positions and UVs are preserved, but
editable index connectivity or welding in an arbitrary host is **not**
certified. No post-import proximity weld is performed.

Each material has an independently baked BaseColor (including the existing
static alpha), Normal, ORM, MicroDetail_Normal and OpticsV1 payload; both
rasterized fit metrics and fallback stretch use only that domain's actual
source triangles and referenced vertices (neighboring material domains can
share common boundary vertices). Left/Right no longer contribute triangles to
each other's textures. Optional explicit `--left-specular-roughness` and
`--right-specular-roughness` are local overrides of the existing nominal
primary reflection control. Their scope ends at the material boundary;
SharedTransition uses the original recipe. These controls do not change
geometry, the other domains, or opacity. There is no interpolated cross-domain
material transition yet.

The package is standalone `stocking_lod0.glb`, the resolved original Recipe IR
`recipe.rsk.json`, and `chart_delivery.json`. The GLB carries the same chart
identity in `meshes[0].extras.reachin_charted_pair_v1`; the sidecar additionally
hashes the complete GLB. Each domain records original **generated garment**
LOD0 face ordinals and raw corner vertex IDs in primitive index-stream order,
the index and embedded PNG digests, reference chart scale/frequencies,
explicit roughness flags for replay, and sampled field coverage. These IDs do
not identify source body faces or author an arbitrary-posed binding. The
provided per-material OpenPBR/OpticsV1 payloads use the usual portable material
contract. A plain Blender 5.3 glTF import uses its standard
BaseColor Alpha/Normal/ORM, rather than automatically binding the private
OpticsV1 or micro normal metadata. The single-material managed importer and
native attachment/pose refresh are deliberately unchanged.

**Limit:** The legacy cylindrical chart can still alias multiple triangles
within a material domain, especially the closed toe, foot and shared pelvis.
`sampled_metric.multi_contributor_texels`, skipped degenerate faces and
uncovered texels explicitly report the production rasterizer's residual
ambiguity and fallback; counts at texel centres are not a continuous-space
injectivity test. The legacy averaging/fallback is retained *within* each
domain, never across the three contributor sets. This delivery neither
certifies a globally unique inverse UV chart, nor supports paired posed-metric
refresh, arbitrary rigs, full-pair nonlinear material filtering, or physical
contact/pressure calibration. No ordinary export, recipe default or existing
native ABI is changed.
