# Blender 骨架绑定、染色编辑与光学验证

[Blender 插件总览](../README.md) · [文档索引](../../../docs/README.md)

## 实验性静态 LOD0 渲染密度（#109）

侧栏 Static Render Density 提供 Legacy / Off（默认）、Original、4×、16× 与 Custom。三角面数统计整个袜体，不包含人台或配饰。Custom 可输入 1–131072；核心按 1×/4×/16× 的完整细分档位生成，反馈目标、实际面数与未达目标原因。Original 请求原始面数的可验证回执，Legacy / Off 则完全沿用旧行为。配方中对应 export.render_triangle_budget 字段，未设置或 null 都视为关闭。

显式预算要求核心库提供可选 reachin_assets_get_render_budget_json_v1 符号，并且回执必须匹配实际 LOD0 网格和请求。旧核心缺少符号、忽略请求、回执不一致或目标超出范围时，生成会明确失败且保留旧对象/材质；升级核心，或自行切回 Legacy / Off 继续使用旧网格。不会静默降级。对象元数据与关联配方保存验证后的回执和请求，显示实际生成面数；关闭时不新增预算字段。旧 ABI 1.0 固定结构保持兼容。

该功能仅控制导入 Blender 的静态袜体 LOD0 采样密度，不恢复曲率，不提升物理求解精度，也不保证视觉质量。现有安装 ZIP 的后台测试覆盖原档、4×/16×、自定义档位、真实原生网格面数、回执不符和旧库缺失时的回滚、材质保留及撤销，不代表高密度场景已完成视觉测试。

## 袜口与已塑形人体（#49）

选择静态人体时，默认按提供的网格拟合，不叠加配方的 `thigh_squish`。因此已建模的袜口压痕不会再被同一个参数压一次。已载入/保存的设计配方不改；生成物保存实际的 `target_neutral` 拟合配方，并保留设计参数数值。侧栏在该模式显示“Fit: supplied body”，暂不开放不生效的压痕和拟合选项。

旧场景或显式 `preview_shape` 配方，如需原来的额外袜口变形，**仅对明确未压痕的来源**开启该人体单独的 **Allow Preview Indentation**，再选择 Preview Shape。开关不是自动压痕检测；复制已启用此选项的对象后，若副本已塑形，应关闭。活体形态键或修改器的可见形状请先烘焙到静态副本，生成器读取的是原始网格，不会修改或回写源人体。Target Neutral、内置人台、CLI 与 C ABI 的既有语义保持不变。该保护仅控制 `thigh_squish`，不是通用接触或配饰求解开关。

原生 CI 先安装 ZIP，再执行 `test_cuff_fit.py`（同一隔离 Blender 配置）：

```sh
cargo build --locked --release -p reachin-export --example cuff_handoff
blender --background --factory-startup --threads 2 --python-exit-code 1 \
  --python plugins/blender/test_cuff_fit.py -- \
  --cuff-handoff target/release/examples/cuff_handoff
```

脚本使用 CC0 人台与其局部合成凹陷副本，实际点击等价的生成算子，核对 [#80 袜口数据](../../../docs/CUFF_HANDOFF.md) 的拓扑、坐标、原生 UV 和裁切。比较真实 Blender 几何的采样间距、近点法线内外侧估计、三角面 BVH 重叠和袜口轮廓跨度。故意在已凹陷副本上打开旧模式作负向对照，并回切确认可无累积重建、源网格未改。报告仅为静态几何配对；不代表实物压力、真实厚度、全表面无穿透或动态软组织结果。

## 选择已摆姿人体时的静态贴合检查

**Generate / Rebuild Stocking** 保留原静态生成路径；找到明显内穿顶点或无法判定时，仅报告提示。**Generate with Static Fit Check**（Python: `bpy.ops.reachin.generate_stocking(strict_pose_fit=True)`）要求对所选人体完成 LOD0 顶点筛查。若筛查发现内穿、遇到歧义或输入不可检，则在创建网格、替换旧对象及向 Blender 拷贝贴图前取消，不改源人体或已有结果。

筛查使用传给核心的同一组静态人体三角面，以及实际输出网格转换后的顶点，计算时包含物体正向缩放及工程单位。支持单连通、封闭且绕序一致的网格；活跃形态键或修改器应先烘焙至静态副本，并关闭 Preview Indentation。超过人体/袜体顶点或 BVH 精度预算时会给出未检原因。由无符号最近距离与一致、非擦边的射线奇偶判断报告超过 **0.15 mm + 数值余量** 的内侧顶点。0.15 mm 是名义筛查阈值，未经过人体、织物或压力标定。

通过严格筛查只表示在受检 **单帧 LOD0 顶点采样**中未发现这类内穿；不证明三角面内部、源自交、完整姿态序列或动态接触无碰撞，也不表示外部鞋/座椅压力或贴合已经被求解。结果对象的 `reachin_stockings_meta.selected_pose_fit` 记录此次检测和是否要求严格通过。仅保存本次生成时的收据：此后移动、人为编辑或驱动人体不会自动复查。

CI 使用安装 ZIP + 真实核心运行 `test_selected_pose_fit_addon.py`，覆盖 CC0 中立 Standard/Generic、正向非均匀缩放与单位变换、合成深屈膝 Generic、开放体表/活跃形态键/修改器拒绝、近阈值控制、资源与选择的原子保持。该检查不改内置人台、独立原生骨架附着、CLI 或 UE 的合约。

## Cycles 光学验证（#66）

先构建 `reachin-ffi`，给每次验证指定一个新输出目录。CI 的 Native Blender acceptance 和以上几何回归使用同一固定宿主。

```sh
blender --background --factory-startup --python-exit-code 1 \
  --python plugins/blender/render_cycles_optics.py -- \
  --lib target/release/libreachin_ffi.so --out target/blender-cycles-optics
```

脚本在低/高油度下渲染黑色薄袜并测试正视、斜视与无效光学分区。JSON 记录与 CPU 线性透射的误差以及独立的光泽趋势；GGX/各向异性不等同于单丝模型，也不构成实物标定。

生成贴图打包入场景；Optics V1 使用 ABI 线性 RGB8，并**替代**而非叠乘静态 alpha。无效描述或贴图回退至静态 alpha；无切线时停用切线空间法线贴图与各向异性。16 位源仅用于凹凸着色，不移动几何。启用 Rebuild Material 会重建托管材质；关闭则保留原材质及节点编辑。新材质先在未发布的网格上准备，不改用户灯光、皮肤或共用的旧材质。

验证范围以实际报告中的宿主、版本和渲染设备为准，不推断 Cycles GPU、Windows/macOS 或动态姿态已验收。跨端分层对照见 [#67](https://github.com/Yscgreedy/ReachinStockings/issues/67)。

## 可选原生骨架绑定（Blender 5.3）

安装包的 **Native Rig Attachment** 入口从特定 Standard CC0 中立体上的原始 Armature、Shape Keys 和显式左右声明，生成带生产材质的独立 LOD0 袜体。需要相匹配的 core、精确中立开趾配方和本地绑定 manifest。旧静态生成与 GLB 导入不受影响。输入格式、支持范围及回归说明见 [骨架传递文档](../../../docs/RIG_TRANSFER.md#blender-53-安装版原生绑定222部分)。

### 用已保存的人体标记附着（#210）

在 **Native Rig Attachment** 中选择 **Session Left** 或 **Session Right**，分别指定
**Saved Body Session** 和 **Session Binding Manifest**。此入口只支持原位置、精确
Standard 中立体和开趾 LOD0，默认无染色；可显式勾选 **Retained dyed product** 使用
下文的组合绑定。继续使用原有 Mesh + Armature 选择及绑定校验。标记用于核对作者声明的部位、侧别与绑定来源；不会根据标记自动改版、移动骨骼或推断解剖。

1. 安装带匹配核心库的插件 ZIP。用 `cargo build --locked --release -p reachin-body --bin reachin-body-session`
   构建可信程序，在插件偏好设置 **Trusted Body Session CLI** 中填写该程序的本机绝对路径。
   会话与 .blend 都不能指定可执行文件。
2. 按[会话说明](../../../validation/body-semantic-v1/README.md)用原始
   `crates/reachin-body/assets/mannequins/cc0_female_lower.obj` 和独立的 `host.json`
   保存校正。要求原始文件字节、米、Y 向上、+Z 朝前、零原点，左右各八个显式作者顶点。
   `host.json` 中的网格和中立姿态身份须来自选定源体，Mesh 数据块的
   `rs_semantic_revision` 须与重放后的修订一致。不要用示例的虚构身份替代实际记录。
3. 用已有普通绑定清单的 `rig` 生成新的会话绑定清单。示例假设四个输入文件在同一目录。
   只从可信本地目录读取普通文件，源 OBJ、宿主 JSON 和绑定清单各限 1 MiB，会话限 8 MiB。
   `body` 和 `host` 只接受绑定清单同目录的文件名，禁止符号链接。会话变更后须重新核对其摘要。

```python
import hashlib, json
from pathlib import Path

rig = json.loads(Path("binding.json").read_bytes())["rig"]
manifest = dict(schema="reachin-blender-session-bind.v1", rig=rig,
                body="cc0_female_lower.obj", host="host.json",
                session_sha256=hashlib.sha256(Path("session.json").read_bytes()).hexdigest())
Path("session-bind.json").write_text(json.dumps(manifest), encoding="utf-8")
```

对应的脚本操作为 `bpy.ops.reachin.attach_session_stocking(side="LEFT", filepath="/absolute/session.json", binding_path="/absolute/session-bind.json")`。
重放失败或源体不匹配时不生成袜体。成功后选中新袜体可查看源坐标、修订和逐侧校正 ID。
`reachin_body_session` 自定义属性保存重放后的文档、校正历史、导入坐标与摘要。
分享 .blend 前请检查这些作者信息。保存后离线重开读取的是保存时的快照，不启动 CLI 或自动更新。
重新绑定需要再次提供输入。**Follow Knit Direction** 沿用原有 **Attach** 的可选材质设置，
默认关闭；开启时可用的针织方向纹理随 .blend 打包。原有 **Attach**、**Dyed** 和刚体放置清单继续走原入口。

### 已保存标记 + 保留染色（#210/#222/#186/#191 局部）

组合使用新清单 schema `reachin-blender-session-dyed-bind.v1`，由上文会话清单增加
同一个显式袜类产品的 `wardrobe`、`leg_overrides`、`dye` 三项（见下一节的染色清单）。
不包含 `semantic` 或 `placement`：语义只能来自重放且需匹配实际原位置中立源体。
选择 **Retained dyed product** 后，产品声明是唯一配方来源，不使用或改写当前编辑器配方。
示例假设已有普通会话清单和染色清单，源 OBJ、host JSON、染色层 JSON 及其保留资源都在新组合清单同目录。

```python
session = json.loads(Path("session-bind.json").read_bytes())
dyed = json.loads(Path("dyed-bind.json").read_bytes())
assert session["rig"] == dyed["rig"]
combined = dict(session, schema="reachin-blender-session-dyed-bind.v1",
                **{key: dyed[key] for key in ("wardrobe", "leg_overrides", "dye")})
Path("session-dyed-bind.json").write_text(json.dumps(combined), encoding="utf-8")
```

`bpy.ops.reachin.attach_session_stocking(side="LEFT", dyed=True, filepath="/absolute/session.json", binding_path="/absolute/session-dyed-bind.json")`。
仍要求生产核心的精确中立 Standard 体、单侧、开趾 LOD0 和现有保留染色规则；选错会话、
作者顶点、绑定或染色资源会原子拒绝，不猜测未知部位。成功时会话属性额外保存所选侧和
同一次生成的 native / dyed 绑定凭证散列；界面不将不匹配的染色凭证显示为可信标记来源。
打包图像与已重放标记随 .blend 保存，冷重开无需原会话、OBJ、host JSON、染色清单或蒙版。
不支持放置变换、任意人台推断或组合后的染色姿态光学刷新。

安装版复验使用仓库的合成 Armature，左膝和右足尖各一次显式修订。下例在仓库根目录运行，
需要 Blender 5.3、Linux 共享库与同版本的会话及染色 CLI。原生接受门禁复用已有 Release 共享库与桥接程序，
验证左侧默认关闭、右侧开启时的实际针织方向纹理与材质连线；组合路径还核对同一作者校正、
单件真实染色、普通会话与独立染色的原生绑定/姿态/UV/贴图一致性。第二个进程在原会话及
染色输入移走后冷重开，核对已打包纹理与标记快照。这是工程交接复验，不是物理或照片标定。

```sh
set -eu
cargo build --locked -j 3 -p reachin-body --bin reachin-body-session
cargo build --locked -j 3 -p reachin-cli --bin reachin-cli
cargo build --locked -j 3 -p reachin-ffi
cargo build --locked -j 3 -p reachin-geometry --example blender_native_stockings
bin="$PWD/target/debug"
work="$(mktemp -d)"
export BLENDER_USER_RESOURCES="$work/home" BLENDER_USER_SCRIPTS="$work/home/scripts" BLENDER_USER_CONFIG="$work/home/config"
mkdir -p "$BLENDER_USER_SCRIPTS" "$BLENDER_USER_CONFIG"
for phase in create cold; do
  blender --background --factory-startup --threads 2 --python-exit-code 1 \
    --python plugins/blender/test_body_session_addon.py -- \
    "$bin/examples/blender_native_stockings" "$work/check" "$bin/libreachin_ffi.so" \
    "$bin/reachin-body-session" "$phase"
done
```

## 原生骨骼 + 保留染色 + 可选针织方向（#191/#159/#222 的局部连接）

在 Blender 5.3 中选择原生 Standard 中立参考 Mesh 与其 Armature，使用
`Native Rig Attachment · LOD0 > Dyed Left / Dyed Right`，显式打开以下新版本绑定文档：

```json
{
  "schema": "reachin-blender-dyed-bind.v1",
  "semantic": { "...": "与原生绑定文档相同的完整语义记录" },
  "rig": { "...": "与原生绑定文档相同的完整骨骼记录" },
  "wardrobe": { "...": "完整 Wardrobe V1，由产品与 piece 独立声明" },
  "leg_overrides": { "...": "完整 LegOverrides V1，仅所选侧活动" },
  "dye": {
    "document": "layers.json",
    "document_sha256": "<该文件的64位十六进制SHA-256>",
    "filter": "area"
  }
}
```

以上只是字段结构，实际完整示例由
[安装版验收](../test_dyed_native_attachment_addon.py) 构建。染色文档是同目录的已保留
PatternLayers 文件，PNG 和受限 SVG 资源按内容寻址并核对 SHA。
可在同一文档混用，两者共享 CLI 与原生绑定的 Rust 采样器。
`center` 和 `area` 分别使用已交付的中心及受限面积采样契约，不回退。
此入口只使用 Wardrobe 与 LegOverrides 解析出的完整配方，不读取或改写场景中
普通生成界面的配方。所选侧、独立 piece、产品和中立人台必须与实际输入相符。
脚本入口为 `bpy.ops.reachin.attach_native_stocking(filepath="/absolute/binding.json", side="LEFT", dyed=True)`；
若需要真正针织方向，先显式开启普通面板的 `micro_knit_axis`，限 PlainSheerNylon
与 MicroRib，且当前渲染器必须为 Cycles（Blender 5.3 EEVEE 忽略方向输入）。必须可用当前原生 ABI；缺少功能、错误资源、无法实现方向或光学路径时拒绝，
不会静默降级为无染色/普通切向材质。

在同一个新袜体中生成染色 BaseColor、UV/切向、原生形态键和 Armature，
而不是后处理节点、重导入或修改人台。染色只改变 RGB，保持 Alpha、Optics V1、
其他纹理与几何；对象保存 `reachin_native_dyed_attachment`，含产品/侧别对应的染色源、
资源与真实输出纹理哈希，以及已解析配方。回执中的 `document` 是实际验证的
原始文件名（不保存绝对路径），`source_document_embedded` 和
`source_resources_embedded` 均为 false；原始染色文档及 PNG/SVG mask 仅是输入溯源，
实际打包的是已烘焙材质纹理。源路径无需在动画、保存、重开或渲染时存在。

CLI `single-leg --chart-map ... --dye-layers ... [--dye-filter area]` 可同时保留
LOD0 稀疏 chart 观察及实际 GLB 染色。chart 是观察数据，并不重参数化染色 UV；
`--chart-retained-lods` 与染色的组合仍不支持。旧版严格 chart-only package reader
不消费这种组合；本次原生绑定使用上述显式文档，不依赖该 reader。
不是任意身体/骨骼、多衣物叠穿、动态材料物理、全解剖 chart 或 UE 交付。

### 从已有绑定引入受限 SVG

1. 在绑定的 PatternLayers 中，将一个资源的 `kind` 设为 `svg_mask`，
   `encoding` 设为 `linear_coverage`，`content_sha256` 填原始 SVG 的小写 SHA-256。
   更新资源 revision 时同步修改引用。沿用原有侧别、piece、染色和零工艺强度。
2. 用 [pattern-layers](../../../validation/pattern-layer-v1/README.md) 的
   `--svg SHA 路径` 保存到新目录，其他遮罩也须映射或按摘要放在输入旁。
   在新目录另存原绑定的副本，令 `dye.document` 指向 `layers.json`，
   `dye.document_sha256` 为这份保存后 JSON 的实际字节摘要。
3. 打开这个新绑定。原生生成器按 `svg-mask-v1-<SHA>.svg` 读取同目录原文，
   检查摘要，按固定规则重新得到 64×64 线性覆盖，不读取预览图。
   路径填色不决定纱线色，只有覆盖率参与原有染色。
   `resources` 中的 SVG 项同时记录原文摘要、栅格版本、编码、网格和
   `coverage_u8_sha256`（从顶行起逐行每像素一个字节）。
   `area` 对这个离散网格做面积合成，不能恢复网格外的细节。

要在已平移和旋转的 Standard 中立体上使用同一份染色，先保存编辑结果，
在该目录另建一份绑定，保留原有字段，将 `schema` 改为
`reachin-blender-local-dyed-bind.v1`，添加 `placement`，其中 `body_world` 和
`arm_world` 分别为 Mesh 和 Armature 当前的刚体世界矩阵（按行展开为 16 个数）。
选中这两个物体，在 **Dyed Left** 选择这份左侧绑定。此路径不使用 BodySession。
保存的 .blend 打包了材质贴图，后续重新编辑仍需保留原始资源和图层文档。

[SVG 安装验收](../test_svg_dye_addon.py) 使用下方编辑器测试的参数和新的输出目录，
把脚本名改为 `test_svg_dye_addon.py`。首次成功后用另一套全新 Blender 用户目录
和同一输出目录，加环境变量 `REACHIN_SVG_COLD=1` 再运行一次。第二次不安装插件，
校验源路径移走后的原生材质、打包图像及原位置 Cycles 输出。
另存的 `placed-svg.blend` 通过左腿 PNG 与 SVG 混合图层对照全 PNG 绑定，
检查贴图、骨权重、UV 和实际姿态坐标。输入归档位置见日志 `SVG_INPUT_ARCHIVE`。

### Blender 编辑局部染色（#190 / #159）

1. 在 Blender 5.3 的物体模式中选择上述中立 Mesh 和 Armature。打开侧栏
   **Reachin → Native Dye Layers**，按活动侧选择 **Open Left** 或 **Open Right**，
   选择 `reachin-blender-dyed-bind.v1` 绑定文件。这个入口从已有绑定开始，
   仅接受 1–8 层带显式染色、零工艺强度的 PNG 或受限 SVG 图层。
2. 列表从后到前合成。可启停、调整线性 RGB 与染色权重、镜像 U/V、复制、
   上移或下移。移动保留 ID，副本生成独立 ID，继续引用同一遮罩。
   遮罩增益、区域、其余变换、采样方式和工艺字段沿用源数据。
3. 在 **New folder** 输入尚不存在的本地目录，选择 **Validate & Save New Binding**。
   打开和保存都调用原生生成器，需保留源对象选择。新目录包含 `binding.json`、
   `layers.json` 及内容寻址的 PNG 和 SVG。旧文件保持不变。重新打开新绑定可继续编辑。
   .blend 也会保留草稿及绝对路径，继续编辑需要保留对应源文件。
4. **Attach Saved Binding** 使用当前已保存版本生成新袜体。未保存改动不会生效。
   同一来源同侧已有绑定时须先按原生流程处理已有对象。编辑不会实时刷新、
   替换已有材质或改写普通配方。染色只作用于 BaseColor RGB，不生成针织结构。

[安装版测试](../test_dye_editor_addon.py) 使用与原生绑定相同的参考人台，
核对新旧包、独立 CLI 导出的 BaseColor、错误回退和 .blend 重开。
在 Linux 仓库根目录使用 Blender 5.3 及全新用户目录复跑：

```sh
cargo build --locked --release -p reachin-ffi -p reachin-cli
cargo build --locked --release -p reachin-geometry --example blender_native_stockings
out=$(mktemp -d)
bin="$PWD/target/release"
BLENDER_USER_RESOURCES="$out/home" BLENDER_USER_SCRIPTS="$out/home/scripts" \
BLENDER_USER_CONFIG="$out/home/config" blender --background --factory-startup \
  --python-exit-code 1 --python plugins/blender/test_dye_editor_addon.py -- \
  "$bin/examples/blender_native_stockings" "$out/check" "$bin/libreachin_ffi.so"
```

### 单腿已绑定姿态光学快照（明确选择；#20/#180/#218/#232）

仅支持保留绑定、配方及材质凭证的 Standard 开趾 LOD0 单侧 native attachment：
原有未染色路径，或由当前版本新建的 placed 单侧 RGB-only 染色路径。工业松弛坐标
与 Optics V1 已启用，Cycles 渲染，单位为米。先在原来源人台/骨骼上改变姿态，
再选择唯一的袜对象，在
Reachin 面板的 Native pose optics snapshot 中点击 Generate pose material copy
(keep prior)。这是明确选择：创建新的生成材质并绑定到当前袜对象的 DATA 槽，
以前的材质自动保留为已保存的独立 datablock（fake user），其节点、贴图、设置
仍存在，可手动重新选择。相同姿态快照反复执行不增加材质。生成的是当前姿态的
一张材质快照；姿态再变化时须显式重烘焙，
不随动画实时更新。不得用于闭合全双腿/共享 UV 材质、Generic 已弯曲静态人台、
空间叠穿、未捕获凭证的旧染色对象或未放置的染色对象；这些路径不能推断不同衣片的局部应变。

染色路径保留原来打包且链接到 Base Color 的整张 RGBA 染色图、染色凭证及未变形时的
法线、粗糙度、位移和针织方向图。新材质只替换 Optics V1 线性足迹和独立的 Baked Alpha
回退图，不将未染色的 pose baker RGB 写入场景，也不重新打开已归档的染色文档或蒙版。
对染色输入、已管理材质或原放置关系的编辑会拒绝本次生成。host realization 记录实际
保留的染色纹理与实际采用的两个光学贴图，core texture receipts 仍是 baker 的原始响应，
不表示其它输出已绑定。

对已认证的 placed 染色单侧对象，可明确选择 **Refresh optics + roughness**（或
`bpy.ops.reachin.refresh_pose_optics(refresh_roughness=True)`）。另将同一已校验 pose
baker 的 ORM.G 作为独立 Non-Color 图接到 Principled Roughness，不改变原来的 ORM
打包图或 Metallic.B 链路，也不额外应用 AO、不重烘焙法线。普通刷新（参数 False）
恢复原中立 ORM.G；同姿态不同模式会新建材质且保留原 Alpha/Optics 图像和节点组，须通过相同 core 凭证校验；
重复同一模式不增加材质。
染色凭证的可选 posed_roughness 子项记录原始 ORM 散列、实际应用的 G 通道散列和
保留原图的散列。与已有 Alpha/Optics 快照是独立控制；这是名义主镜面粗糙度响应，
不是实物标定、任意姿态或接触阴影模型。原有普通染色与非染色快照默认行为不变。

算子重新生成精确的同侧 neutral LOD0 并逐角点校验顶点、三角和 UV。将同一
对象实际依赖图中的对应姿态坐标回到原材质坐标，拒绝不匹配的拓扑、缝合复制点
分离、无效梯度、超出相对环向/轴向/面积 [0.5, 2] 或绝对剪切变化 0.5、以及
宏图纹理中心有多个来源的 UV。有效覆盖中的变形局部量对原松弛工业图表计算，
直接用原生产纹理 baker（不重复施加 Alpha）；未覆盖的回退纹素必须与 neutral
烘焙完全相同。只对未被手改的 Reachin-managed 材质创建新的生成材质副本，不替换几何、权重、
形态键、绑定或姿态。支持原有 UV tangent/knit-axis 选择。拒绝对象级材质槽覆盖、
已编辑的共享节点/贴图/材质设置、材质动画及已改变的原始绑定/生成 driver；
人台原有形态键值与骨骼姿态可正常随用户操作或动画变化。任何验证或构图失败
保留原材质。保存的 .blend 均可查看打包纹理而不依赖原绑定/配方文件。

凭证包含 neutral chart / pose SHA、每三角相对拉伸和面积范围、宏图覆盖/变更
计数及纹理散列。它是已穿着 neutral→posed 的工程名义静态几何衍生指标，
并非实物测量、压力、自碰撞、连续运动或连续 UV 无交叠证明，也不支持
Generic 深弯坐姿场景直接应用：其两腿共享的 UV 需要独立材质图表。
