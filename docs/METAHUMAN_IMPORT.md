# MetaHuman 素体导入与 UE5 Wardrobe 回导指南

本指南说明如何在 **ReachinStockings Studio** 中使用本地导出的 Epic MetaHuman 素体进行丝袜设计与实时试穿，并将导出的 OpenPBR GLB 与 PBR 贴图重新导入 Unreal Engine 5 MetaHuman Wardrobe。

这里的外部人台导入仅取网格几何：GLB 节点变换、角色原骨架与原蒙皮权重不会继承。导出的 GLB 是可独立使用的 Reachin 参考骨架，不能按同名骨骼自动视为原角色的原生 Wardrobe 资产。对于未做配对压痕的原人台，先关闭 `silhouette.thigh_squish`，确认静态贴合，再在 Blender/UE 中对齐坐标、重绑/转移权重并验收姿态。勒紧与拉伸预览不是布料求解或防穿透保证。

---

## 一、版权说明：为什么不内置 MetaHuman？

- **Epic MetaHuman EULA 限制**：根据 Epic Games 的 MetaHuman 许可协议（EULA），MetaHuman 网格与纹理仅允许在合规的 Unreal Engine 项目/流程中使用，**不得随第三方开源或独立工具仓库重新分发**。因此，若要针对某个 MetaHuman 角色制作丝袜，需要从你自己的 UE5 工程中在本地导出其 Body 网格。
- **开箱即用的内置素体**：为了让用户无需配置 UE5 即可立即设计、预览与调优，ReachinStockings 默认内置了基于 **CC0 1.0（MakeHuman）** 的雕刻女性下半生素体（`crates/reachin-body/assets/mannequins/cc0_female_lower.obj`，3,900 顶点 / 7,796 个三角形），开箱即支持 14 骨骼姿态驱动、大腿勒肉（Thigh Squish）与动态膝部拉伸物理预览。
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
- **骨骼对齐与足部贴合**：自动计算脚踝、膝盖、髋部高度以对齐 14 骨骼 FK 求解器，并使用 Y-bucket 空间加速与足部/脚趾水平中轴射线采样，使丝袜贴合真实雕刻脚型与脚趾轮廓。

---

## 四、将导出的 OpenPBR GLB / 贴图导入 UE5 MetaHuman Wardrobe

1. **在 ReachinStockings Studio 中导出**：
   - 在右侧 **ENGINEERING EXPORT** 卡片中将法线约定设为 **DirectX (UE5)**（Y- 翻转绿通道）。
   - 选择贴图分辨率（`512` / `1024` / `2048`）。
   - 点击 **Export GLB + PBR Pack…**，选择输出目录。导出的资源包包含 OpenPBR 参数对应的 `.glb` 网格（含 LOD）以及配套的 PBR 贴图（BaseColor、Normal、Roughness/Metallic 等）。
2. **导入 UE5 Content Browser**：
   - 将导出的 `.glb` 与贴图文件拖入 UE5 项目目录。
   - 确认法线贴图压缩格式设为 `Normalmap`（DirectX Y- 已预先匹配，无需勾选 *Flip Green Channel*）；遮罩/粗糙度贴图关闭 `sRGB`。
3. **绑定到 MetaHuman Wardrobe / Outfit**：
   - 将丝袜网格挂载为 MetaHuman 的服装部件，绑定至与 Body 一致的骨骼（确保蒙皮权重与比例对齐）。
   - 在材质中连接 BaseColor、Normal、Roughness，并配合 Thin-Walled / 透射或 Masked 通道还原 Denier 透肉效果与拉丝/油亮高光，随后将其加入 MetaHuman Wardrobe 或 Outfit 资产即可在 UE5 中实时复用。
