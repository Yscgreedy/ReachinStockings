# 内置人台单腿生成（#217）

仅支持符合约束的中立人台和单个活动侧，生成前先检查版型与输入限制。

`reachin-cli single-leg --wardrobe wardrobe.json --overrides leg_overrides.json --out NEW_DIRECTORY`

The inputs use the checked Wardrobe and LegOverrides V1 contracts (#194/#214). There must be exactly one visible piece in its own body context and one resolved Active leg; the other must resolve Inactive. Unsupported is never converted into Inactive. The active length, toe reinforcement, native motif, base/top appearance and relaxed-length value are projected into the corresponding legacy Recipe fields only when their donor is the selected product and coverage is represented exactly. `TargetNeutral`, `Relaxed` without additive pose, bundled standard/athletic body, independent non-pantyhose cut, `export_lods=true`, and no accessories/display scene/render budget are required. A closed toe starts at zero. Open-toe coverage uses the legacy 0.065 floor; it has one lower boundary and no constructed cap. No shared waistband, crotch, cross-product donor, arbitrary/external/generic body, mirrored pattern bake, layered overlap or physical contact claim is implemented by this slice.

The neutral body loader supplies the existing bundled reference rig. Each vertex must have a positive influence from only one leg's bind-joint chain to be assigned to that leg; shared/unresolved source triangles intersecting coverage are rejected, not discarded. On the supported canonical bodies, these bind weights have historical positional inference; this is **not** an authored semantic claim from #210 or a pose-time sign test. Original complete source triangle ordinals are selected before offsetting, wrapping, and clipping. The compact active domain explicitly selects its leg's forefoot construction and longitudinal/circumferential coordinates; LOD decimation never crosses its boundary into the absent leg. A closed toe requires an actual single source ridge and cap, plus one upper and zero lower loops on every raw LOD. Direct geometry and export reject ambiguous/non-finite geometry or wrong-side positive skin influences. Full body geometry is retained as `body_preview.obj`, separate from the garment.

Outputs: `stocking_lod{0,1,2}.glb` contain one garment mesh and the usual full reference skin, with embedded PBR material and `meshes[0].extras.reachin_single_leg_v1` carrying piece, product/body keys and revisions, stable side, builtin body and LOD. `single_leg_manifest.json` records the original body vertex/triangle IDs for the **pre-cut** source domain, not one-to-one generated corner identities; raw and tangent-split export counts, topology, actual captured cap/ridge counts, source body preview counts, effective authored cut/rest length/toe/motif fields and optional contact envelope. A contact gap is normal lift above the mesher envelope, not actual body clearance, penetration measurement or pressure. The two saved input documents provide explicit replay; no misleading bilateral `recipe.rsk.json` is written. Existing ordinary Recipe export, FFI/ABI and appearance defaults are unchanged. The output directory must be new and its parent must exist. Existing directories, files and symlinks (including dangling symlinks) are rejected before compilation.

## 验收条件

`cargo test --locked -p reachin-cli --test single_leg_cli` tests the actual CLI executable and parses binary GLB position, normal, tangent, UV, JOINTS/WEIGHTS and index streams. Four standard/athletic × left/right closed-toe over-knee cases use coverage [0,.62] at all three LODs. Test one upper/zero lower opening, every positive leg influence on the selected side, separate full preview counts, disjoint original source triangle IDs, actual cap receipt, contact enabled/disabled semantics and one exact save/reopen replay. A fifth standard left-leg case explicitly edits the base length to KneeHigh [0,.48], relaxed length to 420 mm, toe to open, and native green PolkaDot motif. All LODs must show actual GLB UV coverage [.065,.48], one lower/upper loop, no cap/ridge, the 420 mm material payload, and the embedded base-color PNG must contain opaque/nonzero-alpha green pattern and non-green background pixels inside coverage. This uses the already locked PNG decoder as a test-only dependency. Two active legs, shared waist, external/accessory/generic/posed body, unsupported high coverage, wrong fit basis, mirrored pattern, cross-product donor, and existing directory/file/symlink fail without writes; existing content and dangling target remain unchanged. Geometry unit tests independently preserve the bilateral neutral full body preview, reject shared bind weights, verify the classifier does not depend on the transformed position/UV, and confirm repeated original bilateral calls remain byte-identical after the new path. Existing CPU/Windows suites already include these tests. The pose/UV classifier control is not a posed or arbitrary-mesh generation acceptance, which is explicitly refused.

Independent source sanity (not Rust or GLB execution): raw CC0 OBJ standard 3900V/7796T and athletic 4026V/8048T, canonical height 1.090384m/1.088042m. Conservative near-crotch feather candidates use the existing reference normalization and landmark bins. Earliest potentially shared triangle s=.631759/.628586; neither intersects [0,.62]. Each side has 3051/3060 candidate source triangles intersecting [0,.62], respectively, and 1083/1077 foot vertices in s<.10. This does not prove finalized ownership, cap, topology, tangent, contact or generated output tests pass. Generic conservative candidates reach s=.618336 and generic is outside this first scope. Independent raw standard left-body slice checks at the open-toe and upper cut planes yielded exactly one degree-2 edge cycle each (43 and 46 original crossing-edge IDs). The nominal 256² PolkaDot mask has 1780 full-mask and 17912 zero-mask pixels within .08<s<.40. These are source/analytic controls only, not a rendered or compiled acceptance receipt.

#217 remains partial pending fresh hosted native tests, arbitrary/asymmetric or multiple active legs, authored corner/region semantic contracts, independent left/right material generation, wardrobe overlap, host consumers, and full visual/physical fitting validation. No local Rust execution receipt is claimed.

## 可选：把已留存的 PNG / 静态 SVG 染色带到实际袜面（#191/#159）

先使用 `pattern-layers` 保存一个已验证包，使 `layers.json` 和摘要命名的
`png-mask-v1-<sha256>.png` 或 `svg-mask-v1-<sha256>.svg` 同目录。再执行：

```sh
reachin-cli single-leg --wardrobe wardrobe.json --overrides leg_overrides.json \
  --dye-layers retained/layers.json --out NEW_DIRECTORY
```

`piece_id` 和范围必须适用于当前选中腿；至多 8 层/资源，宏图上限 1024。启用层仅
支持 PNG 或[受限 SVG](../pattern-layer-v1/README.md) 遮罩、显式线性 Rec.709 染色和零工艺强度。Gray、Alpha、sRGB/线性
RGB 亮度沿用原资源解码，不按图像类型猜测遮罩。源图按精确摘要验证，输入失配不建
输出目录。不读取旧 64×64 预览 PNG。SVG 由同一 Rust 光栅器从原文生成固定 64×64 覆盖率，
回执记录原始 SHA 和覆盖字节 SHA，供 [Blender 原生绑定](../../plugins/blender/README.md) 对照。

图案设计 UV 使用 **实际生成 GLB 的 TEXCOORD_0**：U 为原袜面 U，设计 V 从 PNG 顶行
向下，即 `1 - 原网格 V`。在实际宏图的像素中心采样，共用 PatternLayer 的变换、
边界、叠层及所选侧规则。裁口不重归一化。按 premultiplied 线性 RGB 与覆盖混合原
纱线色后一次编码为 sRGB，仅更新三个 LOD 的嵌入 BaseColor RGB；Alpha、微法线、
ORM、Optics V1、几何和基础材料参数不改。此坐标是已经交付的纹理 UV，不是假称
#193 精确织针/线圈图被用进了最终渲染；未承诺高频抗混叠或物理纤维/颜料效果。

`single_leg_manifest.json` 的 `dye_layers` 记录实际侧、宏图、输入和交付 BaseColor 摘要及非零染色
像素数。输出包含原输入的 `dye_layers.json` 与指定 PNG / SVG；直接用输出内 wardrobe、
overrides 和染色文件可无原始路径重放。Blender 5.3 可用标准 glTF 直接导入，不需手工
改节点。可与 LOD0 `--chart-map` 观察并用，拒绝 `--chart-retained-lods`，不改安装版稀疏 Chart 导入操作器、
双腿共用纹理、Studio 或 UE。保留 #191/#159 其他宿主、图案类型和工艺待办。

验证：`cargo test --locked -p reachin-cli --test single_leg_cli dye_layers` 对实际
双侧和三个 LOD 逐像素检查线性色彩、方向及不变通道，验证无源重开和拒绝输入。Native
Blender CI 另执行真实 CLI → GLB → Cycles 固定环境 A/B/打包重开，不作照片相似度评分。

### 可选：把叠层印染按有效纹理像素面积烘焙

在同一命令加 `--dye-filter area`。不带该参数时仍用原来的像素中心采样，
交付包不变。面积模式只接受当前侧启用的整幅遮罩图层：单位缩放、零偏移、
零旋转，可独立镜像 U/V。固定在相同 UV 原点的源图和生产图网格可取各轴最小
公倍数；每个共网格轴最多 2048 格，格数乘声明的图层数最多 4,194,304。
不支持的变换/区域或超预算网格在生成文件前明确拒绝，不回退中心采样。

对每个共网格小格先按原图层顺序计算同一点的预乘线性染色与覆盖，再对每个
生产纹理像素取面积平均。不能分别平均多张遮罩再叠加，例如两层各覆盖半个像素
但反相互补，与两层遮住相同半个像素，得到不同的覆盖和颜色。裁口仍按原宏图
裁行规则选取，袜体 Alpha、透射、几何和非颜色贴图不变。`dye_layers.dye_filter`
记录共网格、每纹素的小格数及冷重放所需选项；重放使用包内相同的留存输入，须明确
再传 `--dye-filter area`。

真机门禁用现有 CLI 导出、标准 glTF 导入和 Blender 5.3 Cycles 两档分辨率，对比
同场景中心采样、面积模式和独立的解析预合成输入。它只验证生产纹理内的印染
过滤；不是镜头像素足迹、叠穿光学、织物物性或照片拟真验收。
