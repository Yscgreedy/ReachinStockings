# 主高光与微结构（#95）

Studio 材质页的「主高光与微结构」提供四个独立开关。配方字段位于 `textile`。缺省、JSON `null` 或 CLI `auto` 使用旧行为，数值 0 为显式输入。所有输入限定在 [0, 1]。不改变 C ABI 布局。

| 配方字段 | CLI | 作用 |
|---|---|---|
| `anisotropy_override` | `--anisotropy` | 直接指定 OpenPBR 主各向异性，绕过自动材质倍率。Studio 显式值取消额外张力偏置，仍按方向集中度过滤，并按指定值混合方向散射与 GGX。零值保留主镜面，涂层和微闪仍可有方向性。 |
| `axis_rotation_override` | `--axis-rotation` | 以半圈为单位，0 与 1 等价。0.5 使主轴转 90°。烘焙时在 UV 空间旋转双角矩，保留覆盖与抵消。Studio 在局部反射坐标系旋转主 GGX 和单丝反射，保持透射、涂层与微闪原坐标系。 |
| `micro_normal_override` | `--micro-normal` | 对已有纤维起伏的微法线斜率乘以该值，0 展平微法线，1 保持原值。保留宏观法线、褶皱和位移。Studio 距离过滤后可能看不到细节。 |
| `roughness_variation_override` | `--roughness-variation` | 在均匀主粗糙度与局部调制结果间插值，0 使 ORM.G 均匀，1 保留旧调制。保留 0.12 至 0.92 的采样范围。Studio 写实与风格化的主镜面条形灯随该设置变化，保留的涂层条形灯仍用自动形状。Studio 使用过程纹理与未解析方差，和烘焙值可能有差异。 |

主高光宽度由 `--specular-roughness` 控制，强度由 `--specular-weight` 控制，涂层另用 `--coat-weight`、`--coat-roughness`。各向异性改变能量分布，同一视角的峰值也会随之改变。粗糙度和方向烘焙不会改写 Optics V1。微法线仍能影响最终着色法线和可见反射。

```shell
cargo run -p reachin-cli -- export --preset sheer_20d_black --out target/highlight-demo --optics-v1 --specular-roughness 0.32 --specular-weight 1 --anisotropy 0.85 --axis-rotation 0.5 --micro-normal 0.6 --roughness-variation 0.3
```

## 宿主边界

- Blender 原生插件加载配方，启用微法线和针织方向后重新生成。平针薄丝和微罗纹可使用方向图。无轴图回退 UV 切线，无切线禁用各向异性，低集中度降低强度。旋转已编码到纹理，Principled Rotation 保持 0。
- UE Substrate 使用 Generate + Knit Direction 的 kind 7 纹理。Default Lit 仅使用标量与网格切线，独立微法线要求相应生成路径。参见 [UE 材质说明](../plugins/unreal/docs/NATIVE_MATERIAL_V1.md)。此处仅核对代码路径，未在 UE 实测本次变更。
- 仅消费标量的 GLB、MaterialX 或历史插件无法表达整张针织方向场。Studio 的条形灯近似与 NPR 人工高光也不等同于 Cycles 反射。

## 验证

使用隔离的 Blender 用户目录，脚本会安装临时构建的插件。输出目录须为新目录。下面以 Windows 的共享库为例。

```shell
cargo build --release -p reachin-ffi
blender -b --factory-startup --python-exit-code 1 --python plugins/blender/render_highlight_sweep.py -- --lib target/release/reachin_ffi.dll --out target/highlight-sweep
```

固定同一中立人台、版型、皮肤和机位，分别取 #102 CHARCOAL82D 与 MIST55D 的 textile 和 industrial 参数，显式设定主粗糙度 0.32、权重 1、各向异性 0.85。输出两份 HTML、线性 EXR、AgX PNG、配方和逐行 JSON；另存无袜及远近景。每个变体（包括宽灯、展平微法线和均匀粗糙度）单独生成匹配的零权重帧。报告列出使用的对照帧和拍摄条件，减法前校验镜头、灯宽、采样数一致，且配方仅有主镜面权重不同。默认每帧 128 采样；`--samples` 可用于较低采样的流程验证。此实验不复现 #102 的冻结展示姿势，不能据此确定照片里的物性。

以左侧腿的线性亮度减去该变体的匹配零主镜面对照，取同时有效的掩码，逐行取垂直 9 行中位数，再用 [0.25, 0.5, 0.25] 横向平滑。以行内最低值为基线，插值求半高全宽。分母为有效掩码宽度。报告平坦、截断、多个半高区间及掩码不足的行，不将这些行算作有效单峰。差分仍包含采样噪声和 BSDF 能量分配变化，不是独立 BSDF 分量读回。过去共用基线零权重帧的变体差分不可作为主瓣宽度的证据。

Studio Windows CI 在生产视口的离屏渲染中验证写实和风格化：关闭主镜面、保留非零涂层时，切换局部粗糙度变化不应改变图像；打开主镜面或单独改变涂层则应有可观测响应。这是着色路径回归，不对实物反射或跨设备像素一致性设阈值。
