# Studio 材质与预览

[启动 Studio](../README.md#预览) · [工业规格与单位](INDUSTRIAL.md) · [导出资产](EXPORT.md)

## 从薄袜预设开始

选择光学等效 20D 薄纱，在「材质 → 外观 → 光学外观」调节透肤对拉伸的敏感度和微纤维丝光；全部四种织法均按松弛态工业参考与双轴应变计算微观织纹。普通视距下，薄纱按整个线圈的平均覆盖率着色。点击「纱线」进入微距，查看针织孔隙、交叠和沿纱线走向变化的高光。网眼、天鹅绒和罗纹保留各自的工业包覆与结构特征。

在「材质 → 外观 → 织物组织与提花」设置花型、平铺密度和强度。旧配方中的显式装饰仍可预览和导出。需要素面款时，选择「款式 → 只移除装饰」。旧预设 ID 会生成基本款，复现旧装饰请用 `--recipe` 读取原配方。

## 材质面板

| 子标签 | 常用操作 |
| --- | --- |
| 外观 | 选择织法、纱线工艺和提花，调整颜色、肤色、透肤和丝光 |
| 纱线 | 检查截面与组分，设置包覆方式、松弛尺寸和密度 |
| 力学 | 对照双向张力曲线，设置静态接触和局部动态参数 |
| 渲染 | 选择渲染风格和调试视图，调整影棚光学、主高光与涂层，检查 OpenPBR 参数 |

开启「工程」可查看包覆常数和张力本构参数。成纱旦数联动、标称值与实测值的区别见[工业规格](INDUSTRIAL.md)。

## 高光与涂层

以下 CLI 参数接受 `0` 到 `1` 或 `auto`。省略参数会保留配方设置。

| 调整目标 | CLI 参数 | 配方字段 |
| --- | --- | --- |
| 基础涂层权重 | `--coat-weight` | `textile.coat_weight_override` |
| 主高光粗糙度 | `--specular-roughness` | `textile.specular_roughness_override` |
| 主镜面反射权重 | `--specular-weight` | `textile.specular_weight_override` |
| 基础涂层粗糙度 | `--coat-roughness` | `textile.coat_roughness_override` |

### 基础涂层权重

Studio「材质 → 渲染 → 基础涂层覆写」允许单独减弱镜面涂层而保留油光所决定的基础粗糙度等参数；开启时从当前自动权重开始，关闭时重新随织法和油光计算。CLI 导出可用 `--coat-weight 0.0` 至 `--coat-weight 1.0` 或 `--coat-weight auto`（配方 `textile.coat_weight_override`；省略或 null 均为自动）。不传此参数会保留已保存的配方设置。它只改变 OpenPBR 基础涂层权重及 GLB、MaterialX 和 Blender 配套导入脚本读取的对应材质参数，不改变几何、透肤、贴图或基础镜面/涂层粗糙度参数；改变涂层混合强度自然会影响最终高光外观。不控制旧装饰中的局部硅胶效果或 Anime NPR 的高光条带，也不等于关闭全部镜面反射。

### 主高光粗糙度

Studio「材质 → 渲染 → 主高光粗糙度覆写」可独立设置共享基底粗糙度。也可在配方中设置 `textile.specular_roughness_override`，由 Blender「Load Recipe JSON」、UE 原生配方或 CLI 读取。CLI 的 `--specular-roughness 0.0` 至 `--specular-roughness 1.0` 覆写已保存值；`--specular-roughness auto` 恢复自动。省略或填 `null` 保留历史的织法、油光、材料和风格推导；显式 `0` 不是自动。独立值覆盖主镜面层标量，始终保留张力与织纹的局部调制；烘焙 ORM.G 及 Studio 的局部粗糙度仍限制在 0.12–0.92，不等于关闭镜面反射或做绝对无粗糙度的镜面。它不修改油光、涂层、绒光、法线、光学覆盖率或几何。旧核心虽可读取新配方但不执行此覆写，请使用包含本控制的核心重新生成。三端使用相同输入不代表渲染外观相同。

### 主镜面反射权重

独立主镜面反射权重：Studio 同名控件、配方 `textile.specular_weight_override` 和 CLI `--specular-weight <auto|0..1>` 均可控制，自动值为历史默认 1；显式 0 衰减主介质反射而不改变贴图、透肤、涂层、绒光或几何。Studio 对主 GGX/纤维高光、微闪、IBL 及软箱主反射贡献施加权重，不把被移除的主反射能量重新分配到透射；保留独立涂层、绒光、艺术化边缘和局部硅胶/线结高光。旧软箱采用主层和涂层共用的混合粗糙度，本控制仅调其中主层增益；Anime NPR 不使用该控制。原生 Blender Principled `Specular IOR Level = 0.5 × weight`，GLB 非默认值映射 `KHR_materials_specular.specularFactor`（读取器不支持扩展时保留旧反射，精确 IOR 仍在共享材质 IR）。UE 采用已有介质 F0 权重，兼容 Default Lit 路径映射可能夹限；不同宿主的掠射/多层反射及光学能量分配仍不等价。旧核心可能忽略新配方字段。

### 基础涂层粗糙度

独立基础涂层粗糙度：Studio「基础涂层覆写」、配方 `textile.coat_roughness_override` 或 CLI `--coat-roughness <auto|0..1>`，自动态恢复既有随油光及织法推导的数值，显式 0 与自动不同。它只改变共享涂层粗糙度；涂层权重、主粗糙度、主镜面权重和所有贴图保持不变。Studio 保留局部张力调制、GGX 采样下限和旧软箱混合粗糙度；Blender 与 GLB 使用 Coat Roughness / clearcoatRoughnessFactor；UE Substrate 映射为第二粗糙度而非真正独立表面涂层，兼容路径不支持涂层，不能期待相同视觉。0 即最低输入值，不表示宿主支持理想 δ 镜面。
