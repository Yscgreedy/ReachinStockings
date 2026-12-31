# 外部人台导入与 UE5 资产适配指南

> 本文适用于现有文件交换流程。现有的 [Blender](../plugins/blender/README.md) 与 [UE](../plugins/unreal/README.md) 原生插件已直接调用共享核心（参见[路线图](ROADMAP.md)）。首轮静态网格验证不涵盖角色重绑定或运行时布料。

本指南说明如何在 **ReachinStockings Studio** 中使用合法取得的本地人台网格进行丝袜设计、姿态预览，并将独立 GLB 与 PBR 贴图导入 Unreal Engine，随后适配目标角色。

这里的外部人台导入仅取网格几何：GLB 节点变换、角色原骨架与原蒙皮权重不会继承。导出的 GLB 使用 14 骨下半身参考骨架，每顶点最多 4 个权重，不能按同名骨骼自动视为原角色的原生 Wardrobe 资产。对于未做配对压痕的原人台，先关闭 `silhouette.thigh_squish`，确认静态贴合，再在 Blender/UE 中对齐坐标、重绑/转移权重并验收姿态。勒紧与拉伸预览不是布料求解或防穿透保证。

---

## 一、版权说明：为什么不内置 MetaHuman？

- **Epic MetaHuman EULA 限制**：根据 Epic Games 的 MetaHuman 许可协议（EULA），MetaHuman 网格与纹理仅允许在合规的 Unreal Engine 项目/流程中使用，**不得随第三方开源或独立工具仓库重新分发**。因此，若要针对某个 MetaHuman 角色制作丝袜，需要从你自己的 UE5 工程中在本地导出其 Body 网格。
- **开箱即用的内置素体**：为了让用户无需配置 UE5 即可立即设计、预览与调优，ReachinStockings 内置了 3 款基于 **CC0 1.0（MakeHuman / MPFB2）** 的雕刻女性下半生素体：
  - `cc0_female_lower.obj`（标准女性，3,900 顶点）
  - `cc0_female_generic_lower.obj`（精修关节，4,094 顶点，强化膝部/腹部/腰部环线）
  - `cc0_female_athletic_lower.obj`（运动体态，4,026 顶点，肌肉线条更明显）
  均开箱支持 14 骨骼姿态驱动与动态膝部拉伸预览。旧版程序化人台已移除，历史配方中的 `use_cc0_mannequin` 字段仍可向后兼容读取。
- 你随时可以在右侧 **人台 → 人台模型 (CC0 1.0)** 中切换 3 款内置素体，或将本地 UE 5.9 / Blender 导出的 `.obj` / `.glb` 放入 `local_mannequins/`（已 gitignore）并在面板中点击刷新一键切换，或通过 **导入外部人台 (OBJ / GLB)…** 任意选择文件。

---

## 二、从 UE5 导出 MetaHuman Body（3 步）

### 方式 A：通过 FBX 导出（推荐，可配合 Blender 检查或裁剪）

1. **在 UE5 中导出 Body SkeletalMesh**：在 Content Browser 中找到目标 MetaHuman 的 Body 网格（例如 `f_med_nrw_body` / `f_med_unw_body` 等），右键选择 **Asset Actions → Export…**，导出为 `.fbx` 文件。
2. **（可选）用 Blender 转为 `.glb` 或 `.obj`**：将 `.fbx` 导入 Blender，仅保留下半身/身体网格（可选裁剪头部与手臂以加快采样），确认朝向后导出为 `.glb`（支持多图元）或 `.obj`。
3. **在 ReachinStockings Studio 中加载**：点击顶部工具栏的 **Import Body OBJ/GLB…**，选择导出的文件；如需恢复默认内置素体，点击 **Reset Body**。

### 方式 B：使用 UE5 glTF Exporter 直接导出

1. 在 UE5 中启用官方 **glTF Exporter** 插件。
2. 右键 Body 资产选择 **Asset Actions → Export…**（格式选 `.glb`），或在关卡中选中 MetaHuman 角色后通过 **File → Export Selected…** 导出 `.glb`。
3. 在 ReachinStockings Studio 中点击 **Import Body OBJ/GLB…** 直接载入该 `.glb`（导入器会遍历所有 Mesh 与 Primitive，无需手动合并材质槽）。

---

## 三、ReachinStockings 自动坐标系与尺度校准

导入外部 `.obj` / `.glb` 时，若配方未指定 `body_input`，`ImportedBodyMesh` 沿用以下 Auto 校准规则：

- **轴向自动转换（Z-up → Y-up）**：若检测到 `Z` 跨度大于 `1.3 × Y` 跨度，会自动绕 X 轴旋转 `-90°`，转换为 ReachinStockings 内部使用的 **Y-up、+Z 朝前** 坐标系。
- **单位自动缩放（cm → m / dm → m）**：
  - 若模型高度 `> 10.0`（常见于 UE5 厘米单位），自动乘以 `0.01` 转为米。
  - 若模型高度位于 `3.0..10.0`（分米单位），自动乘以 `0.1` 转为米。
- **落地与居中**：自动平移使脚底最低点对齐 `y = 0.0`，并在 X 轴居中。
- **骨骼对齐与足部贴合**：自动计算脚踝、膝盖、髋部高度以对齐 14 骨骼 FK 求解器，据此生成参考骨架和近似蒙皮；贴合网格从原三角表面裁切而来，不保证外部身体的准确解剖、零穿插或原角色动画一致。

自动推断不能判别真实前朝向，也不识别所有单位（例如毫米）。若已知坐标约定，以 CLI 同时传入 `--body-axes` 和 `--body-units`，或在 `.rsk.json` 中加入完整的显式选择：

```json
"body_input": {"orientation": "z_up_positive_y", "units": "mm"}
```

| orientation | 原坐标 (x,y,z) → 内部轴向（右手，+Y 向上、+Z 朝前） |
|---|---|
| `y_up_positive_z` | (x, y, z) |
| `y_up_negative_z` | (−x, y, −z) |
| `z_up_positive_y` | (−x, z, y) |
| `z_up_negative_y` | (x, z, −y) |

单位可选 `m`、`dm`、`cm`、`mm`（每个原始单位依次为 1、0.1、0.01、0.001 米）。四种轴变换均为正行列式的旋转，不是镜像；之后仍沿用 X 居中和 Y 落地，不更改 Z 位置。Auto 模式不写出新增配方字段。显式设置要求外部人台，且配方导出时保存这两个选项（不保存本机路径）；回烘时再次提供文件。CLI 可用 `--body-axes auto`（不同时传单位）明确重置为 Auto。Studio 导入外部文件后，在「人台 → 外部人台坐标与单位」中选择轴向和单位，然后点击「应用并重新载入」提交完整的显式设置；切换为「自动推断」后同样需要应用。草稿未应用时，已载入人台、导出与配方保存均使用当前配方设置。设置与载入状态分别显示；载入失败后可修改草稿或重新应用以重试。重新选择外部文件和 CLI 的 `--body` 都保留配方已应用的设置；确认新文件使用相同约定，否则按新约定改选或重置为 Auto。Studio 选择 内置 CC0 人台（或恢复默认）时清除外部设置并隐藏该操作卡片。GLB 的选择针对原始局部 POSITION（不是场景变换后的坐标），仅允许有可靠放置的单个静态实例；不支持可靠放置的 GLB 应导出为静态三角网格或 OBJ 后重试，Auto 模式原有导入行为不变。

---

### 外部人台的可逆放置（manifest v1）

外部人台导出在 `manifest.json` 中附带 `body_alignment`。它不写入源文件名、路径或网格，不改变 GLB/OBJ 的默认 Y-up、米制顶点或 14 骨参考骨架。矩阵为 **16 个数、列主序、左乘列向量**，作用于齐次点 `[x,y,z,1]`。

- `canonical_from_source_positions` / `source_positions_from_canonical` 记录并反向映射实际用于贴合的坐标。OBJ 的源空间是文件中的 `v` 数值，不包括 Blender/UE 场景中未写入 OBJ 的对象变换；GLB 的源位置是 mesh primitive 的局部 POSITION。轴与单位由旧高度规则推断或由完整 `body_input` 显式指定，不是自动检测到的 DCC 设置；`normalization` 记录实际规则结果。显式选择时额外记录 `source_orientation` 和 `source_units`，并标记 `axis_and_unit_selection=explicit`。
- `scene_placement.status=available` 才可使用 `scene_from_canonical` / `canonical_from_scene` 返回 glTF 场景（Y-up 米）。它记录单个静态网格实例实际的父子 TRS/矩阵链和源 glTF 的零基 `scene_index`、`mesh_node_index`。某些导入器会同时显示其他场景的实例；请选与记录一致的实例，不要按重名物件猜。多实例/多网格定义、未选定场景、已有蒙皮/形态目标、动画、镜像或非均匀变换、压缩或未确认的嵌入缓冲等在 Auto 模式保持原几何导入行为，但不提供场景放置；显式模式拒绝这些不支持的放置。此时导出作者参考位姿的静态、单实例网格并烘入场景变换后再试；不要把局部逆矩阵当作场景矩阵。
- 设 `M` 是对应的 `scene_from_canonical`（GLB）或 `source_positions_from_canonical`（OBJ 文件），`C_source` 与 `C_garment` 是两次实际导入到宿主的轴、手性与单位转换。宿主放置矩阵是 `C_source · M · inverse(C_garment)`；对于两个 GLB 使用相同设置，化为 `C · M · inverse(C)`。将它左乘到**新导入服饰的所有顶层根**（包含骨架；已经是根的子物件不要再次乘），或在 UE 应用到独立 Skeletal Mesh 的 actor/component。不要把源文件坐标直接粘到宿主，也不要只移动网格而留下骨架。默认米制 Blender 5.3 GLB 实测 C 为 (x, y, z) → (x, −z, y)；不同设置或 UE 需用已知位置/尺度的标志点校验 C。若原角色在宿主里后来另行移动，还需应用其额外变换。
- 这只恢复坐标和尺度，不复用源骨架/权重；历史骨架名 UE5_MetaHuman_LowerBody 不代表来源。它也不消除服饰与源身体之间的干涉。建模时对未压缩目标先选零勒紧并验收贴合。

## 四、将 GLB / 贴图导入 UE5 并适配目标角色

1. 从 Studio 的 **ENGINEERING EXPORT** 导出，或直接用 CLI。独立 Normal.png 可选 DirectX（Y-）或 OpenGL（Y+）；GLB 内嵌法线遵循 glTF 切线约定（Y+），不随独立贴图选项翻转。
2. 将 GLB 导入 UE Content Browser，检查 Skeletal Mesh、Skeleton、比例和参考姿态。各 LOD 为独立文件，在 UE 配置 LOD 前确认拓扑与权重；贴合 CC0/外部人台的各 LOD 目前不减少三角面数。
3. 检查法线贴图类型及绿通道，避免对导入器已经转换的 GLB 嵌入法线重复翻转。BaseColor 使用 sRGB；法线、ORM 和数据遮罩使用线性采样。HLSL/材质模板是构建参考；按引擎实际渲染配置透射、透明度和织物微细节，而非把静态贴图视为 Studio 动态透肤的完整移植。
4. 若要用于 MetaHuman/自定义角色，先对齐坐标和参考姿态，再做目标骨架与权重的重新绑定/转移，验收动画、穿插与材质后，按项目的 Wardrobe/Outfit 或其他服饰流程组装。尚未验证直接 Wardrobe、Resizable Outfit、Chaos Cloth 或实时透肤渲染，解析勒紧形态也不是布料模拟。

### 实机验证范围（2026-12-24）

在 UE 5.9.0 独立测试工程中，默认 CC0 基线样本（14 骨、4 权重槽）和程序化 thigh-release 候选样本实际导入、保存并在第二进程重开成功；移除 skin 的几何对照按静态网格导入。程序化样本的 `BS_Stocking_ThighRelease` 形态键仍存在。该测试为无渲染的独立资产导入诊断，不表示后续裁切等修改后的所有新拓扑均已在 UE 重验，也不证明动画、原角色权重或材质视觉效果。
