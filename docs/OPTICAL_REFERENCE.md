# CPU 光学参考与扫角向量

[任务 #62](https://github.com/Yscgreedy/ReachinStockings/issues/62) · [采样接口](../crates/reachin-textile/src/optics.rs) · [扫角程序](../crates/reachin-textile/examples/optical_reference.rs) · [独立数值测试](../crates/reachin-textile/tests/all/optics.rs)

## 复现

在仓库根目录运行，无需 GPU。默认输出 16 组 CSV 汇总，传入 `--vectors` 输出 5712 个线性采样点。

```sh
cargo test --locked --release -p reachin-textile --all-targets
cargo run --locked --release -p reachin-textile --example optical_reference
cargo run --locked --release -p reachin-textile --example optical_reference -- --vectors
```

使用 [#60 黑色 20D 配方](../validation/asset-v1/black.rsk.json) 与小腿角点 1660 的宏贴图像素 (223, 405)，将参考面的局部应变替换为均匀拉伸，故结果与原人台的局部值可不同。横向 hoop 与轴向 axial 分别取 (1,1)、(1.5,1)、(1,1.5)、(1.5,1.25)，剪切为零。面积比只在 [bake_with_field](../crates/reachin-textile/src/baker.rs) 中应用一次。

方向使用局部正交基 T、B、N，B = tangent.w × cross(N,T)。纤维方位从 T 向 B 以弧度计，扫描分别固定在 0 与 π/2。光源与视线均指向表面外部。沿 (sin θ, 0, cos θ) 扫 θ ∈ [−89°, 89°]，步长 0.5°，另一方向固定在 30°。`view` 扫观察角，`light` 扫入射角。峰位取单丝方向响应的采样最大值，半高全宽取该峰左右最近半高交点的角距，线性插值。无信号或峰截断时峰指标留空。

## 两条参考路径

1. **导出遮挡**。`opacity_v1` 读取线性 [Optics V1](OPTICS_V1.md) RGB，计算双面几何法线角度遮挡。条件透射分母与 HLSL 一致，下限 1e−6。输出向量的 `v1_t` 等于 1 减遮挡。正视与原 alpha 的容差为一个 8 位码值。加固区沿用 B，空孔全透。缺图、异常数值、G > R 或 R + B 超过 1（允许四个 f32 epsilon 的线性过滤舍入误差）时使用原静态 alpha，若静态 alpha 也非有限则回退为不透明。贴图已包含旦数与拉伸。
2. **单丝探针**。`Filament::sample` 复现 [lighting_brdf.wgsl](../crates/reachin-gpu/src/shaders/stocking/lighting_brdf.wgsl) 的 filament_budget 与 filament_lobe，采用 [filament_probe.wgsl](../crates/reachin-gpu/src/shaders/filament_probe.wgsl) 的单位照明。视向能量按孔隙直通 hole、纱线透射 yarn、界面反射 reflected、未返回能量 residual 分解。总透过率为 hole + yarn。directional 使用入射方向的反射预算乘圆柱纤维瓣，含入射余弦，属于方向响应，不计入四项能量和。

两条路径独立对照，禁止叠乘。单丝预算单独计入界面 Fresnel，故其正视透射也可与 V1 不同。默认示例用 `Filament::from_v1` 从普通未过滤纹素的 R 推断覆盖率，从 G/R 估计法向 Beer 因子。G 为零时直接表示不透射，无需取对数。静态 B 非零时无从分解，返回 None。调用者有真实覆盖率与消光数据时可直接构造 Filament。无方向时仍返回能量预算，directional 为 None。

## 参数与宿主映射

| 输入或效果 | 来源与边界 | Blender / UE 原生适配建议 |
| --- | --- | --- |
| 颜色、粗糙度、IOR | [OpenPBR](../crates/reachin-core/src/openpbr.rs) 由配方与工业规格估计。示例取 specular_ior 和已受拉伸调制的 ORM.G | 原生 BSDF / 材质输入，按宿主 IOR 语义换算。ORM 用线性采样 |
| 方向与瓣宽 | T/B 是可控测试轴，spread = 0.048 沿用 GPU 探针。未从贴图测得真实纤维分布 | 有方向时用原生各向异性近似。缺切线或方向时关掉各向异性并记录降级 |
| 吸收与遮挡 | 烘焙用 absorption_k、旦数、线圈质量与拉伸。G/R 仅估算法向衰减 | 原生数学节点接 V1 遮挡，无 V1 时使用静态 alpha。避免再施加消光、拉伸 |
| 孔隙和单丝反射 | 圆柱模型的标量响应，不含多重散射校正 | 原生透明、镜面与绒光可近似。逐角度测量差异后再决定是否需要专用节点 |
| 影棚、涂层与微闪 | 未加入 Studio 的条灯增益、tension_luster、IBL、后期、涂层、Charlie 绒光及微闪 | 摄影照明归宿主。与 GPU 探针对照单丝项时需剔除探针另加的绒光 |

## 可核对值

下表为 T 轴扫视角的一组回归参考，峰位均为 −30°。角度指标容许一个扫描步长，纹素容许一个码值。用于识别实现偏差，未做目标丝袜实测标定。

| 横向 × 轴向 | RGB8 | V1 正视透过率 | 峰高 | 半高全宽 |
| --- | --- | --- | --- | --- |
| 1 × 1 | 159,60,0 | 0.611765 | 0.054442 | 18.910° |
| 1.5 × 1 | 131,66,0 | 0.745098 | 0.061561 | 14.932° |
| 1 × 1.5 | 131,66,0 | 0.745098 | 0.062977 | 14.591° |
| 1.5 × 1.25 | 116,66,0 | 0.803922 | 0.059307 | 14.424° |

另用独立合成束 C = 0.6、法向光学厚度 0.45、IOR = 1.53、粗糙度 0.32 验证数值。T 轴、视角 −30°、入射 30° 时单丝方向响应 0.08644887，绝对误差上限 1e−6。参见[标定限制](CALIBRATION.md)。
