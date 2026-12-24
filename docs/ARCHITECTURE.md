# ReachinStockings 架构设计文档

> 版本：v0.1.0（设计基线）  
> 目标：**低面数 + 超高精度 + 可选风格化 + 可工程化交付**的程序化贴身服饰生成引擎与独立工作室  
> 首发垂直切片：**丝袜（Stockings）**｜目标基准素体：**MetaHuman / UE5 标准骨骼**｜下游管线：**实时游戏引擎（UE5 优先、Unity、Godot）+ 离线 CG/DCC（Blender、Maya、C4D、Houdini）**

---

本文是架构设计与演进路线，并非当前功能清单。当前 GLB 输出为 14 骨参考骨架、最多 4 影响槽，不继承目标 MetaHuman 蒙皮；贴合 LOD 暂不减面。8 影响、MetaHuman 原生 Outfit/Wardrobe、Chaos Cloth、USD/EXR 等后文目标仍属规划或待验收，当前支持范围以 README 和下游导入指南为准。

## 1. 项目定位与演进愿景（Product Vision & Generalization Path）

### 1.1 为什么从“丝袜”切入
丝袜是验证通用程序化贴身服饰引擎最理想的首发垂直切片（Vertical Slice #1）。它在可控的几何范围内，同时浓缩了以下核心工程难题：

- **贴体四边面重拓扑与关节变形**：极低面数下仍需保证脚踝、膝盖、大腿根、臀胯处的干净动画变形。
- **物理拉伸与微形变**：局部周长变化会引起织物拉伸变薄（透肤度变化）、花纹变形以及袜口处的勒肉微形变（Thigh Squish）。
- **微尺度织物细节（0.1 mm 级）**：无法靠堆砌高模或单张 8K 贴图解决，必须设计 **Macro（宏观版型/图案）+ Micro（高频微织物平铺）** 双层管线。
- **复杂光学与多风格输出**：丹尼数（Denier）视角透肤、各向异性尼龙高光、皮肤微透、光泽/油亮感，同时需支持写实 PBR 与二次元/风格化 NPR 的统一编译。
- **严格的工程交付标准**：蒙皮权重传递、LOD 体系、遮挡剔除 Mask、Corrective Morph Target、法线约定与通道打包。

### 1.2 从丝袜走向通用贴身服饰/穿戴资产引擎
本系统从第一天起**不把“丝袜”写死在底层引擎中**，而是将其建模为**人体表面贴合服饰（Body-Conforming Garment）**的一个模板实例。同一套几何流形、织物栈、光学编译与导出底座，后续可平滑扩展至：

- **肢体筒状穿戴**：长短袜、丝袜、过膝袜、连裤袜、手套、袖套、腿套、护膝/护腕
- **躯干包裹穿戴**：紧身衣（Bodysuit）、瑜伽裤/打底裤、泳装、运动压缩衣、内衣
- **测地线带状/饰边穿戴**：吊袜带、绑带、绷带、蕾丝饰边、肩带/腰带

### 1.3 核心工程不变量（Engineering Invariants）
1. **低面数变形干净**：几何只负责轮廓、关节弯曲和勒肉微形变；游戏端保持极低面数预算，离线端输出全四边面 SubD-ready 拓扑。
2. **双层细节解耦**：宏观版型/缝线/图案/磨损与高频微织物法线分离，兼顾 3A 游戏显存预算与离线渲染特写精度。
3. **配方即真理（Recipe-as-Code）**：所有参数收敛为确定性、可版本化的 `.rsk.json` Recipe IR，同一份配方在 Studio、CLI、批量管线中产生一致输出。
4. **语义与风格分离**：创作者调整统一设计语义（D 数、透肤曲线、织法、油亮度、磨损），渲染与导出阶段通过 Style Compiler 编译为 `Photoreal PBR`、`Stylized PBR` 或 `Anime NPR`。

---

## 2. NSH（Native Shell）开发架构深度评估与技术选型结论

### 2.1 NSH 架构概览
[NSH (Native Shell)](https://github.com/longbridge/nsh)（`nsh.dev`）是由长桥（Longbridge）开源的 **Rust 优先跨平台原生 UI 框架**（当前处于 `v0.9–v0.10.x` 演进阶段），其核心特征为：

- **双语言开发模型**：支持 TSX（经 Oxc + Rolldown 编译，运行于轻量 QuickJS VM）与纯 Rust 模块混编，底层核心逻辑完全脱离 Node.js。
- **高性能核心**：细粒度 Signal 响应式图 + **Taffy** 离主线程 Flexbox/Grid 布局引擎。
- **真原生多端渲染后端**：不依赖 Electron/Chromium，直接映射到各平台原生视图——macOS（AppKit）、Windows（Win32/Direct2D）、Linux（GTK4）、iOS（UIKit）、Android（Native Views）、Web（WASM + DOM）及 GPUI 后端。
- **原生 GPU 渲染能力**：
  - `nsh_gpu`：支持用 Rust + **`wgpu`** 编写自定义 `GpuRenderer`，运行在**独立渲染线程**（不阻塞主线程 UI 与 JS），并通过 `gpuView` 暴露给 TSX。
  - `nsh-webgpu`：提供 `<Canvas>` 组件与 WebGPU 风格 API（macOS/iOS 映射 `CAMetalLayer`，Windows 映射子 `HWND`，Web 映射标准 WebGPU `<canvas>`）。

### 2.2 针对 ReachinStockings 的核心优势
1. **Rust + `wgpu` 零序列化直连**：几何生成、蒙皮权重计算、纹理烘焙与 3D 视口渲染可全部写在 Rust 核心中，直接与 `nsh_gpu` 共享内存。拖动参数滑块时无需跨 WebView/IPC 拷贝巨量网格顶点或贴图字节，轻松维持 60–120fps 交互流畅度。
2. **同一套 WGSL 着色器双用**：实时 3D 视口预览与离屏/Compute 2K–8K 贴图烘焙可复用同一套 WGSL 织物与光学着色器，确保“所见即所烘（WYSIWYG）”。
3. **轻量化与跨端统一**：相比 Electron 动辄数百 MB 内存开销，NSH 原生桌面包体小、启动快，同时保留未来输出 Windows/macOS/Linux 桌面端与 Web（WASM+WebGPU）演示版的路径。

### 2.3 主要风险与工程权衡
1. **需自研 3D 视口基础设施**：`nsh_gpu` 提供的是底层 `wgpu` 画布，而非 Three.js 级成熟 3D 场景框架。轨道相机、IBL/HDRI 环境光、PBR+NPR 多通道着色、蒙皮姿态预览、线框/UV/拉伸热力图叠加层都需要在 Rust/`wgpu` 中自行搭建。对专注服饰的编辑器而言完全可控，但前期投入高于 Web/Three.js。
2. **DCC 专属 UI 控件缺口**：参数编辑器中高频使用的贝塞尔曲线编辑器（控制丹尼透肤/勒肉衰减）、色阶渐变条（NPR Ramp）、2D UV 花纹查看/绘制画布、支持拖拽微调的数值框等，在 NSH 生态中尚无开箱即用成熟库，需要基于基础原语或 `<Canvas>` 自研。
3. **Pre-1.0 生态与平台一致性风险**：大体积 FBX/GLB 拖拽导入、原生文件对话框、多面板自由停靠（Docking），以及 Web 端 `wasm32-unknown-unknown` + WebGPU 工具链配置，在 NSH 1.0 之前仍可能遇到平台差异或 API 变动。

### 2.4 技术选型结论：核心解耦混合架构（Core-Decoupled Hybrid）
**结论：适合作为主桌面壳层，但必须强制执行“零 UI 依赖的核心边界”，并先通过 Phase 0 Spike 验证。**

- **主选方案**：**Rust 核心引擎（`reachin-core` + `reachin-gpu` 基于 `wgpu`） + NSH（`apps/reachin-studio`）作为薄 UI 壳层**。
- **可替换保险丝（Fallback Seam）**：所有领域状态、命令与渲染管线只通过 `EngineSession`、`Recipe`、`ExportJob` 接口对外暴露，**核心 crate 禁止依赖任何 `nsh_*` 类型**。若 NSH 在某一平台或关键交互上遇到阻塞，同一套 Rust + `wgpu` 核心可无缝挂载到 Tauri+Web、`egui/winit` 或无头 CLI/UE5/Blender 插件上，**零重写核心资产逻辑**。
- **准入门禁（Phase 0 Spike）**：在全面开发 UI 之前，先用 2–3 天验证 macOS 下 NSH `nsh_gpu` 3D `<GpuView>` 的指针交互、窗口缩放、滑块低延迟更新与本地文件导出。

---

## 3. 系统整体架构与数据流（System Architecture）

```mermaid
flowchart TB
    subgraph L1["1. 交互壳层 (UI / CLI Shell)"]
        UI["apps/reachin-studio (NSH TSX + GpuView)"]
        CLI["reachin-cli (无头批处理 / CI / DCC 调用)"]
    end

    subgraph L2["2. 声明式配方与预设层 (Recipe & Preset IR)"]
        IR["Recipe IR (.rsk.json)"]
        Preset["预设库 (版型 / 织物 / 风格 / 导出配置)"]
    end

    subgraph L3["3. 几何与素体适配核心 (Body & Geometry Core)"]
        Body["reachin-body (MetaHuman / UE5 Manifold 适配器)"]
        Geo["reachin-geometry (贴体四边面 / 拉伸场 / 勒肉 Morph / 蒙皮 / LOD)"]
    end

    subgraph L4["4. 织物、风格编译与 GPU 引擎 (Textile, Style & wgpu)"]
        Tex["reachin-textile (Macro 图层栈 + Micro 微织物参数)"]
        Style["reachin-style (Photoreal PBR / Stylized PBR / Anime NPR 编译器)"]
        GPU["reachin-gpu (wgpu 实时视口 + Compute 离屏烘焙器)"]
    end

    subgraph L5["5. 资产导出与引擎桥接层 (Export & Engine Bridges)"]
        Exp["reachin-export (GLB / USD / OBJ / 8-16bit PNG-EXR / MaterialX)"]
        UE5["engines/ue5 (Material Function / Wardrobe 接入辅助)"]
        DCC["engines/blender (自动导入与材质重建脚本)"]
    end

    UI --> IR
    CLI --> IR
    Preset --> IR
    IR --> Body
    IR --> Geo
    IR --> Tex
    IR --> Style
    Body --> Geo
    Geo --> GPU
    Tex --> Style
    Style --> GPU
    GPU --> UI
    Geo --> Exp
    GPU --> Exp
    Exp --> UE5
    Exp --> DCC
```

---

## 4. 核心技术模块详细设计（Detailed Technical Design）

### 4.1 声明式服饰配方 IR（Recipe Schema `.rsk.json`）
配方文件是编辑器、CLI、批量自动化与未来品类的统一数据契约：

```json
{
  "schemaVersion": "0.1.0",
  "garmentClass": "stocking",
  "bodyProfile": {
    "standard": "ue5_metahuman",
    "variant": "tall_normal_weight",
    "customMeshPath": null
  },
  "silhouette": {
    "cutType": "thigh_high",
    "pairMode": "both",
    "sStart": 0.0,
    "sEnd": 0.78,
    "openToe": false,
    "stirrup": false,
    "weltHeightCm": 6.5,
    "weltEdgeMode": "alpha_lace",
    "thighSquishStrength": 0.35,
    "lodTargets": {
      "lod0TrisPerPair": 2400,
      "lod1TrisPerPair": 960,
      "lod2TrisPerPair": 420
    }
  },
  "textile": {
    "denier": 20.0,
    "baseColor": [0.06, 0.055, 0.065],
    "weaveType": "plain_sheer_nylon",
    "microScale": 72.0,
    "sheen": 0.45,
    "oiliness": 0.25,
    "stretchTransmittancePower": 1.35,
    "reinforced": {
      "toe": true,
      "heel": true,
      "gusset": true,
      "backSeam": { "enabled": true, "widthMm": 2.2 }
    },
    "patternLayers": [
      { "type": "lace_welt", "preset": "floral_scallop_01", "opacity": 1.0 }
    ],
    "damage": {
      "snags": 0,
      "ladders": []
    }
  },
  "style": {
    "profile": "photoreal_pbr",
    "nprRampStops": [
      { "pos": 0.0, "val": 0.05 },
      { "pos": 0.55, "val": 0.45 },
      { "pos": 1.0, "val": 1.0 }
    ],
    "stylizedHighlightWidth": 0.22,
    "rimStrength": 0.3
  },
  "exportProfile": {
    "target": "ue5_game",
    "normalConvention": "directx",
    "macroResolution": 2048,
    "microResolution": 512,
    "bitDepth": 8,
    "generateBodyOcclusionMask": true,
    "generateBodySquishMorph": true
  }
}
```

> 扩展机制：`garmentClass` 为可扩展枚举（后续新增 `"sleeve"`、`"glove"`、`"bodysuit"`、`"strap"`），`silhouette` 与 `textile.patternLayers` 按域名trait解析，保持向后兼容。

### 4.2 MetaHuman / UE5 标准素体适配层（`reachin-body`）
- **骨骼标准支持**：
  - 兼容 UE5 Mannequin（`Manny` / `Quinn`）与 **MetaHuman 扩展骨骼**（5 节脊椎骨骼，以及腿部关键辅助/扭转骨：`thigh_l/r`、`thigh_twist_01/02_l/r`、`calf_l/r`、`calf_twist_01/02_l/r`、`foot_l/r`、`ball_l/r`）。
- **资产与版权合规策略**：
  - **仓库内严禁打包任何 Epic 受版权保护的 MetaHuman 网格/贴图资产**。
  - **内置参考素体**：提供一套开源/程序化生成的 **UE5 骨骼兼容参考素体**，用于开箱即用预览、自动化测试与无外部资产时的快速设计。
  - **本地 MetaHuman 导入器**：支持用户导入从 UE5 导出的本地 MetaHuman Body `FBX`/`GLB`，自动识别解剖学地标点（脚尖、脚跟、脚踝、小腿肚最粗处、膝褶、大腿根、会阴、髋部、腰线），建立标准 `(s, θ)` 参数化流形并记录重心坐标（Barycentric Binding）。
- **对齐 UE5.5 / 5.6 服装管线**：
  - 导出的 Skeletal Mesh 直接匹配目标 MetaHuman 骨骼层级与 Rest Pose，可直接进入 UE5 创建 **Chaos Cloth Asset**（若局部需要布料解算）及 **MetaHuman Resizable Outfit / Wardrobe Item（`WI_*_Outfit`）**。

### 4.3 低面数贴体几何与物理形变（`reachin-geometry`）
1. **解剖学 `(s, θ)` 参数化与全四边面网格生成**
   - `s ∈ [0, 1]`：沿脚尖 → 脚跟 → 脚踝 → 小腿 → 膝盖 → 大腿 → 腰部的归一化解剖学弧长。
   - `θ ∈ [-π, π]`：环向角度，锁定 `θ = π` 为正后方缝线（Back Seam）参考线。
   - **自适应环向密度（Adaptive Loops）**：在脚踝、膝盖、臀胯等高弯曲变形区加密 Edge Loops；在小腿中段、大腿中段稀疏布线。
   - **多级 LOD 预算**（每双）：
     - `LOD0`：约 `1,800 – 2,800` 三角面（游戏近景/主角级）
     - `LOD1`：约 `900` 三角面（中景）
     - `LOD2`：约 `400` 三角面（远景）
     - **离线 CG 模式**：输出干净的全四边面（All-Quad）SubD-ready 基础网格。
   - **UV 规范**：`UV0` 为低畸变标准柱面展开（保证后缝线、竖条纹、蕾丝边笔直对齐）；可选 `UV1` 为无重叠打包通道（适配烘焙或光照贴图）。

2. **物理拉伸场（Physical Stretch Field）**
   - 通过对比身体局部周长 $C_{\text{body}}(s)$ 与丝袜自然未拉伸周长 $C_{\text{rest}}(s)$，计算局部环向与纵向综合拉伸比：
     $$\lambda(s, \theta) = \frac{C_{\text{body}}(s)}{C_{\text{rest}}(s)} \cdot \kappa_{\text{local}}(s, \theta)$$
     其中 $\kappa_{\text{local}}$ 为膝盖/小腿凸起处的局部曲率修正因子。
   - 拉伸场同时写入顶点属性并烘焙进贴图通道，直接驱动**绷紧透肤、脚踝堆积变深、渔网孔随大腿拉宽**。

3. **勒肉微形变与防穿模（Thigh Squish & Anti-Clipping）**
   - 在袜口边带 `s_top` 下方施加平滑高斯/Hermite 径向内凹曲线，并在边带正上方产生轻微外溢隆起。
   - 同步输出两类资产：
     - 贴合勒肉轮廓的丝袜袜口网格；
     - 可选 **身体修正形态键 / Blendshape（`BS_Stocking_ThighSquish`）** + **身体遮挡剔除 Mask（Body Occlusion Mask）**，供游戏引擎隐藏被丝袜覆盖的皮肤三角面或避免穿插。

4. **蒙皮权重传递（Skin Weight Transfer）**
   - 基于源 MetaHuman 身体网格三角形的重心坐标（Barycentric Interpolation）向丝袜顶点精确传递蒙皮权重。
   - 支持配置最大骨骼影响数：严格游戏预算 `4 bones/vertex`，UE5 MetaHuman 高精/影视预算最高 `8 bones/vertex`，并在导出前执行严格归一化。

### 4.4 “低面数 + 超高精度”双层织物与光学模型（`reachin-textile` & `reachin-gpu`）

#### 双层纹理架构（Macro + Micro）
| 层级 | 分辨率策略 | 内容职责 | 工程收益 |
| :--- | :--- | :--- | :--- |
| **Macro Layer** | 游戏：1K–4K (8-bit)<br>离线：4K–8K (16-bit) | 脚尖/脚跟/裆部加固区、后缝线、防滑蕾丝边、提花/刺青图案、渐变染色、沿 `(s, θ)` 织纹方向生成的勾丝/抽丝/破洞、有效 D 数与拉伸场 | 掌控整体款式与非重复设计，避免高分辨率浪费在单调织纹上 |
| **Micro Layer** | 256×256 / 512×512 无缝平铺 | WGSL 程序化微织物法线、粗糙度与各向异性切线：平织尼龙、微坑条、菱形/六角渔网、麻花针织、天鹅绒、金银丝闪烁 | 游戏端以 40×–120× 高频 UV 平铺并受拉伸图调制，极小显存实现 0.1 mm 级质感 |

**标准烘焙贴图通道**：
- `BaseColor`（RGB 染色纱线反射 + 可选 A 透明度）
- `Normal`（支持 OpenGL Y+ / DirectX Y- 一键翻转）
- `ORM`（`R = AO`、`G = Roughness`、`B = Metallic / Anisotropy Mask`）
- `DenierStretchAlpha`（`R = EffectiveDenier`、`G = Stretch λ`、`B = Sheen/Fuzz`、`A = Opacity/Cutout`）
- 离线 CG 额外输出：合并后的 16-bit `Displacement` 与 `MicroNormal`（PNG16 / EXR）。

#### 丹尼数视角透肤光学模型（Denier Transmittance Model）
丝袜视觉真实感的核心在于**掠射角变不透明（Fresnel 厚感）**与**拉伸区变透明（物理变薄）**。有效透射率 $T$ 建模为：

$$T(\theta_v, \lambda, D) = \exp\left(-\frac{k \cdot D}{\lambda^{\alpha} \cdot \max(\mathbf{N}\cdot\mathbf{V},\ \epsilon)^{\beta}}\right)$$

- $D$：丹尼数（Denier，如 `5D–120D`），越大越厚实不透明。
- $\lambda$：局部物理拉伸比，越大则纱线间隙被拉大，透肤度提高。
- $\mathbf{N}\cdot\mathbf{V}$：视线与法线夹角余弦，边缘掠射角趋近 `0` 时厚度感骤增。
- $k, \alpha, \beta$：材质族经验系数（平织尼龙、天鹅绒、包芯丝各自预设）。

最终着色合成：
1. 基础透肤混合：$C_{\text{base}} = C_{\text{skin}} \cdot T + C_{\text{yarn}} \cdot (1 - T)$（在离线/通用材质中支持皮肤底色采样或参数化肤色输入）。
2. **双瓣各向异性高光**：沿腿部纵轴收紧的尼龙主高光 + 柔和边缘纤维 Sheen。
3. **可选油亮/高光涂层（Glossy Clearcoat）**：支持从极哑光天鹅绒到油亮光面丝袜的平滑过渡。

### 4.5 统一风格化编译后端（`reachin-style`）
同一份语义参数在 `reachin-style` 中按目标 Style Profile 编译为不同着色路径：

| 维度 | 写实 PBR（`photoreal_pbr`） | 风格化 PBR（`stylized_pbr`） | 二次元 NPR（`anime_npr`） |
| :--- | :--- | :--- | :--- |
| **透肤过渡** | 连续物理指数透射曲线 | 强化可读性的平滑 S 曲线 | 可编辑 1D Ramp / LUT 色阶跳变 |
| **高光形态** | 双瓣各向异性微高光 | 塑形受控的丝滑长高光带 | 锐利风格化腿部高光条带（可控宽/位置） |
| **高频织纹** | 完整 Micro Normal + 各向异性 | 适度降噪，突出宏观图案与剪影 | 极弱化或转成手绘感纹路，避免摩尔纹 |
| **边缘与蕾丝** | 精细 Alpha 柔边 + 微绒毛 | 清晰硬朗的蕾丝轮廓 | 适合描边与 Cutout 的干净 Alpha 边缘 |
| **阴影倾向** | 物理皮肤微透与环境光遮蔽 | 轻微冷暖偏移增强立体感 | 可自定义阴影偏色与手绘感暗部过渡 |

### 4.6 双管线工程导出体系（`reachin-export` & `engines/`）

| 导出包类型 | 模型文件 | 贴图格式与精度 | 材质与引擎桥接 |
| :--- | :--- | :--- | :--- |
| **游戏引擎包**（UE5 / Unity / Godot） | `GLB`（glTF 2.0，含 `LOD0–2`、MikkTSpace 切线、4/8 骨骼归一化蒙皮、`BS_Stocking_ThighSquish`） | 8-bit PNG（可选 DirectX/OpenGL 法线；UE `ORM` 打包预设）+ 256/512 无缝 Micro Tile | `engines/ue5`（Material Function + Wardrobe 接入指引）<br>`engines/unity`（URP/HDRP ShaderGraph）<br>`engines/godot`（`.gdshader`） |
| **离线 CG 包**（Blender / Maya / C4D / Houdini） | `USD` / `OBJ` / `GLB`（全四边面 SubD-ready） | 16-bit PNG / OpenEXR（Macro + 可选合并 4K/8K Displacement & Normal） | `MaterialX (.mtlx)` + `engines/blender` 自动导入与节点重建 Python 脚本 |

---

## 5. 从丝袜泛化到通用程序化服饰引擎的抽象层（Generalization Blueprint）

为避免架构在后续拓展品类时推倒重来，`reachin-core` 强制抽象以下 4 个核心接口/Trait：

1. **`BodySurfaceDomain`（身体表面域）**
   - `LimbTube`（腿部/手臂柱面流形，当前丝袜/长筒袜/袖套）
   - `TorsoShell`（躯干包裹流形，后续紧身衣/打底/泳装）
   - `GeodesicStrip`（表面测地线带状域，后续吊袜带/绷带/绑带/蕾丝饰边）
2. **`GarmentCutTemplate`（服饰版型模板）**
   - 负责把高层版型参数编译为 `(s, θ)` 参数域上的裁剪边界曲线、开孔区域、边带厚度与卷边轮廓。
3. **`TextileStack`（织物图层栈）**
   - 通用的“基础织法 + 结构加固区 + 图案/蕾丝/提花叠加 + 程序化磨损/勾丝/破洞”管线，与具体穿戴品类解耦。
4. **`StyleAndExportCompiler`（风格与导出编译器）**
   - 输入统一语义材质 IR + 几何 + 烘焙贴图，输出任意风格着色器与目标引擎资产包。

### 品类扩展演进路线
- **阶段一**：丝袜、过膝袜、短袜、连裤袜（`LimbTube` + 腿臀融合）
- **阶段二**：手套、袖套、吊袜带、绷带/绑带（验证 `LimbTube` 跨部位与 `GeodesicStrip`）
- **阶段三**：紧身衣、打底裤、运动压缩衣（验证 `TorsoShell` 与多域缝合）
- **阶段四**：微宽松/垂坠混合服饰（在贴体流形底座上接入 XPBD / UE5 Chaos Cloth 松弛解算）

---

## 6. 仓库目录与模块拆分（Workspace & Crate Breakdown）

```text
ReachinStockings/
├── Cargo.toml                  # Rust workspace 根配置
├── docs/
│   └── ARCHITECTURE.md         # 本文档
├── crates/
│   ├── reachin-core/           # 零 UI 依赖核心：Recipe IR、数学类型、Domain traits、校验与序列化
│   ├── reachin-body/           # BodyProfile trait、内置 UE5 兼容参考素体、MetaHuman FBX/GLB 导入与 (s,θ) 流形绑定
│   ├── reachin-geometry/       # 贴体四边面网格化、自适应布线、UV0/UV1、拉伸场、勒肉 Morph、遮挡 Mask、蒙皮传递、LOD
│   ├── reachin-textile/        # Macro 图层栈（缝线/加固/蕾丝/图案/抽丝）+ Micro 微织物参数库
│   ├── reachin-gpu/            # wgpu 实时渲染器（PBR/Stylized/NPR WGSL、IBL、轨道相机、调试视图）+ GPU Compute 烘焙器
│   ├── reachin-export/         # glTF 2.0/GLB、OBJ、USD、8/16-bit PNG/EXR、MaterialX 与引擎模板输出
│   └── reachin-cli/            # 无头 CLI：确定性批量生成、回归测试与外部管线调用
├── apps/
│   └── reachin-studio/         # NSH (nsh + nsh_gpu) 桌面/Web 编辑器：TSX 参数面板、预设浏览器、3D 视口宿主、导出面板
└── engines/
    ├── ue5/                    # UE5 Material Function / 示例材质与 MetaHuman Wardrobe 接入脚本/文档
    ├── unity/                  # Unity URP/HDRP ShaderGraph 模板
    ├── godot/                  # Godot 4 .gdshader 模板
    └── blender/                # Blender Python 一键导入与 PBR/SubD 材质重建脚本
```

### 依赖单向约束
- `reachin-core` 不依赖任何其他项目 crate。
- `reachin-body`、`reachin-textile` 仅依赖 `reachin-core`。
- `reachin-geometry` 依赖 `reachin-core`、`reachin-body`。
- `reachin-gpu` 依赖 `reachin-core`、`reachin-geometry`、`reachin-textile`。
- `reachin-export` 依赖 `reachin-core`、`reachin-geometry`、`reachin-gpu`（离屏烘焙输出）。
- `apps/reachin-studio` 与 `reachin-cli` 是唯二的顶层应用入口，**严禁核心 crate 反向依赖 NSH**。

---

## 7. 分阶段 MVP 路线图与验收标准（Phased Roadmap & Verification）

### Phase 0：NSH + `wgpu` 技术风险验证 Spike（2–3 天）
- **目标**：验证 NSH 作为 3D 参数化编辑器壳层的可行性。
- **交付物**：最小 Cargo workspace + `apps/reachin-studio` 挂载 `nsh_gpu` `<GpuView>`，在 macOS 上渲染带光照的参数化腿部示例网格。
- **验收门禁**：
  - 鼠标拖拽旋转/滚轮缩放流畅无卡顿（≥60fps）；
  - 窗口任意缩放时视口与 UI 不闪烁、不崩溃；
  - TSX 滑块修改参数实时同步到 Rust `wgpu` uniform 并即时反映在画面上；
  - 原生文件导出对话框可成功写出本地文件。
  - *若任一关键能力受阻，立即评估切换 `Fallback Seam`（Tauri+Web 或 egui/winit）*。

### Phase 1：丝袜核心闭环 MVP
- **目标**：跑通“参数编辑 → 实时预览 → 一键导出工程资产”完整链路。
- **交付物**：
  - 内置 UE5 骨骼兼容参考腿部/下半身素体；
  - 丝袜基础版型生成（短袜 / 过膝袜 / 大腿袜 / 连裤袜）+ `LOD0–2` + UV0；
  - 实时丹尼数透肤、拉伸场可视化、Micro-knit 平铺（平织尼龙 / 微坑条 / 渔网）与 3 套风格一键切换（`Photoreal PBR` / `Stylized PBR` / `Anime NPR`）；
  - 一键导出带蒙皮 `GLB`（含 LOD）+ 打包贴图 + `engines/ue5` & `engines/blender` 基础材质模板。
- **验收标准**：导出资产可在 Blender 与 UE5 中零报错导入，骨骼蒙皮弯曲无明显穿模或撕裂。

### Phase 2：MetaHuman 真实管线深度接入
- **目标**：打通真实 3A 写实角色资产管线。
- **交付物**：
  - 本地 MetaHuman Body `FBX`/`GLB` 导入与解剖学地标自动注册；
  - 完整 twist/corrective 骨骼权重传递（最高 8 骨/顶点可选）；
  - 袜口勒肉 `BS_Stocking_ThighSquish` Morph Target 与 Body Occlusion Mask 同步导出；
  - 验证 UE5.5 / 5.6 中 MetaHuman Skeletal Mesh 与 Wardrobe / Resizable Outfit 工作流兼容性。

### Phase 3：超高精度定制与品类泛化验证
- **目标**：补全商业级细节与多品类架构证明。
- **交付物**：
  - 完整 Macro 图层栈（防滑蕾丝、提花/刺青自定义贴图叠加、程序化勾丝/抽丝/破洞）；
  - 离线 CG 导出包：16-bit PNG/EXR + `USD` / `OBJ` 全四边面 + `MaterialX (.mtlx)`；
  - 实现第二个服饰品类原型（`sleeve` 袖套或 `strap` 吊袜带），验证 `BodySurfaceDomain` 与 `TextileStack` 的通用复用性。
