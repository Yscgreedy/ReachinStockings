# 外部人台导入与 UE5 资产适配指南

本指南说明如何在 **ReachinStockings Studio** 中使用合法取得的本地人台网格进行丝袜设计、姿态预览，并将独立 GLB 与 PBR 贴图导入 Unreal Engine，随后适配目标角色。

这里的外部人台导入仅取网格几何：GLB 节点变换、角色原骨架与原蒙皮权重不会继承。导出的 GLB 使用 14 骨下半身参考骨架，每顶点最多 4 个权重，不能按同名骨骼自动视为原角色的原生 Wardrobe 资产。对于未做配对压痕的原人台，先关闭 `silhouette.thigh_squish`，确认静态贴合，再在 Blender/UE 中对齐坐标、重绑/转移权重并验收姿态。勒紧与拉伸预览不是布料求解或防穿透保证。

---

## 一、版权说明：为什么不内置 MetaHuman？

- **Epic MetaHuman EULA 限制**：根据 Epic Games 的 MetaHuman 许可协议（EULA），MetaHuman 网格与纹理仅允许在合规的 Unreal Engine 项目/流程中使用，**不得随第三方开源或独立工具仓库重新分发**。因此，若要针对某个 MetaHuman 角色制作丝袜，需要从你自己的 UE5 工程中在本地导出其 Body 网格。
- **开箱即用的内置素体**：为了让用户无需配置 UE5 即可立即设计、预览与调优，ReachinStockings 默认内置了基于 **CC0 1.0（MakeHuman）** 的雕刻女性下半生素体（`crates/reachin-body/assets/mannequins/cc0_female_lower.obj`，3,900 顶点 / 7,796 个三角形），开箱即支持 14 骨骼姿态驱动与动态膝部拉伸预览。
- 你随时可以在右侧面板 **POSE & MANNEQUIN → MANNEQUIN MODEL** 中切换 `CC0 Sculpted` 与 `Procedural`，或在顶部工具栏通过 **Import Body OBJ/GLB…** 加载本地导出的 MetaHuman 素体。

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

导入外部 `.obj` / `.glb` 时，`ImportedBodyMesh` 会自动完成以下校准，通常无需手动缩放或旋转：

- **轴向自动转换（Z-up → Y-up）**：若检测到 `Z` 跨度大于 `1.3 × Y` 跨度，会自动绕 X 轴旋转 `-90°`，转换为 ReachinStockings 内部使用的 **Y-up、+Z 朝前** 坐标系。
- **单位自动缩放（cm → m / dm → m）**：
  - 若模型高度 `> 10.0`（常见于 UE5 厘米单位），自动乘以 `0.01` 转为米。
  - 若模型高度位于 `3.0..10.0`（分米单位），自动乘以 `0.1` 转为米。
- **落地与居中**：自动平移使脚底最低点对齐 `y = 0.0`，并在 X 轴居中。
- **骨骼对齐与足部贴合**：自动计算脚踝、膝盖、髋部高度以对齐 14 骨骼 FK 求解器，据此生成参考骨架和近似蒙皮；贴合网格从原三角表面裁切而来，不保证外部身体的准确解剖、零穿插或原角色动画一致。

---

## 四、将 GLB / 贴图导入 UE5 并适配目标角色

1. 从 Studio 的 **ENGINEERING EXPORT** 导出，或直接用 CLI。独立 Normal.png 可选 DirectX（Y-）或 OpenGL（Y+）；GLB 内嵌法线遵循 glTF 切线约定（Y+），不随独立贴图选项翻转。
2. 将 GLB 导入 UE Content Browser，检查 Skeletal Mesh、Skeleton、比例和参考姿态。各 LOD 为独立文件，在 UE 配置 LOD 前确认拓扑与权重；贴合 CC0/外部人台的各 LOD 目前不减少三角面数。
3. 检查法线贴图类型及绿通道，避免对导入器已经转换的 GLB 嵌入法线重复翻转。BaseColor 使用 sRGB；法线、ORM 和数据遮罩使用线性采样。HLSL/材质模板是构建参考；按引擎实际渲染配置透射、透明度和织物微细节，而非把静态贴图视为 Studio 动态透肤的完整移植。
4. 若要用于 MetaHuman/自定义角色，先对齐坐标和参考姿态，再做目标骨架与权重的重新绑定/转移，验收动画、穿插与材质后，按项目的 Wardrobe/Outfit 或其他服饰流程组装。尚未验证直接 Wardrobe、Resizable Outfit、Chaos Cloth 或实时透肤渲染，解析勒紧形态也不是布料模拟。

### 实机验证范围（2026-12-24）

在 UE 5.9.0 独立测试工程中，默认 CC0 基线样本（14 骨、4 权重槽）和程序化 thigh-release 候选样本实际导入、保存并在第二进程重开成功；移除 skin 的几何对照按静态网格导入。程序化样本的 `BS_Stocking_ThighRelease` 形态键仍存在。该测试为无渲染的独立资产导入诊断，不表示后续裁切等修改后的所有新拓扑均已在 UE 重验，也不证明动画、原角色权重或材质视觉效果。
