# Optics V1：覆盖与透过量

> 本文定义导出包的角度遮挡近似。[CPU 光学参考与扫角向量](OPTICAL_REFERENCE.md) 分别验证此格式和单丝方向响应。原生插件的验证范围见[路线图](ROADMAP.md)。

```sh
cargo run --locked --release -p reachin-cli -- export --preset sheer_20d_black --out exports/optics --resolution 512 --optics-v1
```

`--optics-v1` 可用于 CLI 的 `export` 或 `export-all`，且宏贴图边长须在 256–1024。启用后，导出配方记录 `export.optics_v1: true`，因此使用 `--recipe` 回烘不必重复传标志。更大的导出须关闭此选项（对已启用的配方，将该字段设为 `false`）。以 `manifest.json` 的 `optics.version == 1` 为准；没有此字段时，不读取目录中可能遗留的同名文件。

Studio 在「导出 → 透明度方案」可选择 Optics V1（默认静态）；贴图分辨率可选 256、512、1024。若开启后选 2048 或 4096，会提示并拒绝导出，不会自动降低分辨率或关闭选项。保存、再次打开的配方沿用已选择的设置。

## 数据与过滤

`textures/OpticsV1.png` 是 **线性 RGB8 数据图**，与 `BaseColor.png` 同尺寸、UV 和行方向。U 重复、V Clamp；不要套用颜色管理或对通道分别进行非线性处理。BaseColor 与 DenierStretchAlpha 保持不变。[GLB 材质 V1](GLB_MATERIAL_V1.md) 嵌入光学贴图，并保留通用查看器可读取的静态 alpha。使用导出包自带的 `import_blender.py` 时，导入器只在清单和贴图有效时替换导入材质的 Alpha 接线；缺失或不受支持时保留 GLB 的静态透明度。

| 通道 | 含义 |
| --- | --- |
| R | 参与动态遮挡的纱线投影覆盖率 C |
| G | 该覆盖范围内垂直入射时，透过纱线的面积加权比例 C·T₀ |
| B | 只支持静态遮挡的贡献，不随角度变 |

在普通薄纱、罗纹和网眼未受修饰的区域，R 取同一烘焙采样的织孔覆盖率，G 由同一已烘焙 alpha 推得，不是实测透射或以米计的厚度。网眼空孔的 RGB 为 0，纱线沿用旧静态烘焙的遮挡模型（网线内不透过）。加固、背缝、袜口（含蕾丝）、装饰、抽丝影响的像素，以及不透明绒面，只把旧 alpha 写入 B；不从艺术性透明度改写估计纱线覆盖率。界限以实际烘焙逻辑为准。

原始纹素的动态覆盖 R 与静态贡献 B 互斥，因此有效线性过滤结果满足 R + B ≤ 1、G ≤ R。CPU 参考在 R + B 超过 1（容许四个 f32 epsilon 的舍入误差）或其他无效数据时回退至旧静态 alpha；下方宿主接线示例假设输入数据已验证。

正视时，`saturate(B + R - G)` 复现旧贴图 alpha（量化误差至多 1/255，不含宿主压缩）。G 已按覆盖率加权，双线性或 mip 的线性混合不会用纯孔把邻近纱线的条件透过率冲淡。斜视时在混合后的 footprint 上近似计算，不能精确还原空间变化的非线性光路。

## Blender / UE 手动接线参考

令 `n` 为**未接纹理法线**的表面法线与视线的点积。保守保持双面且采用 `abs(n)`；`Beta` 取本包清单的 `fresnel_beta`。将下面的结果接到表面材质 opacity/alpha，**替换**旧 alpha，不要与它相乘。贴图已经计入配方 denier 与静止穿着拉伸，请勿再次套用 DSA 的伸缩或厚度衰减，也不自动随动画改变。

UE 自定义节点参考（输入：线性 `float3 Optics`、`float NdotV`、`float Beta`）：

```hlsl
float coverage = Optics.r;
float baseTransmission = saturate(Optics.g / max(coverage, 1e-6));
float path = pow(clamp(abs(NdotV), 0.09, 1.0), -Beta);
return saturate(Optics.b + coverage * (1.0 - pow(baseTransmission, path)));
```

UE 将贴图设为非 sRGB 数据、保留三个通道，选择可混合透明的材质而非单纯二值 Masked。

在 Blender 将图像设为 Non-Color，经 Separate Color 分出三路。将表面法线与 Geometry 的 Incoming 点积后接 Absolute、Clamp、Power 等节点，结果接 Principled Alpha。GLB 导入仍以自带的静态 alpha 为后备。

在 Blender 5.3 Cycles 中，材质输出的 Displacement 即使仅作凹凸，也会影响 Geometry 的 Normal。原生插件和配套导入器在有凹凸贴图及可用 UV 切线时，使用对应 UV 的切线空间 Normal Map，颜色固定为线性 `(0.5, 0.5, 1)`，单独取回扰动前的平滑法线。True Normal 逐面取值，会在光滑曲面产生分面。原有高光、宏微法线和凹凸接线不变。无切线或无凹凸贴图时仍用 Geometry Normal，缺少切线时无法保证凹凸与透肤隔离。已有 .blend 需重新生成材质或重新导入才会采用新接线。

这是用于跨宿主观察、调参的**遮挡近似**，不是布料仿真、真实纤维测量、染色后的折射/散射或 Studio BRDF 的等价实现。UE 仍需手动接线。Blender 自动接线及上述参考不保证透明排序或实时渲染一致。


## 袜口设计平面一致性（#470）

蕾丝袜口与 Studio 共用同义的 14 周期扇贝边、56 周期饰边、34 周期斜向网纱、花瓣和实心罗纹设计，CPU 输出不再使用简化正弦花纹。CPU 烘焙以宏图纹素宽度作为抗锯齿采样足迹，Studio 使用片元足迹。两者使用相同覆盖控制、局部旦数下限及轴向法线增量；实心袜口采用已冻结导出合约的 0.95 静态不透明度 / 光学覆盖输入下限（242/255），旦数统一为 `clamp(denier * 2.3, 120, 180)`，包含上下缘弹性凸凹。导出已有覆层仍为静态法向不透明度，不是实测或角度相关材质定标；Studio 最终可见光覆盖、轮廓合成和硅胶镜面高光仍属实时着色路径（当前导出没有独立的硅胶镜面遮罩）。已生成的旧贴图需重新烘焙。

Windows required-device 的 `renderer::static_chart_tests::welt_design_plane_matches_cpu_bake_inputs` 直接执行生产 WGSL，比较相同采样足迹下的花纹遮罩、材料输入、两端边界，并与 CPU 烘焙单测的开孔及实心旦数范围互补。该测试不宣称不同宿主最终光照或物理反射相同。
