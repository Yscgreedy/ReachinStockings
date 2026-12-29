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

## 保留已有配方的高光编辑

不必重新导出网格才能试材质。新命令生成一个普通的 .rsk.json 文件，只编辑 textile 中的 specular_roughness_override 和 specular_weight_override，未触及成员的 JSON 原始值（包括高精度数字、自定义元数据及不透明的嵌套内容）不经数值重编码；根对象和 textile 对象的键会重新排版、排序，不保证原始文件字节一致。这两层不接受重复成员名，避免对歧义字段执行编辑；其他嵌套内容仍由原配方解析器验证。输入须是当前配方 schema 的有效配方，输出必须是不存在的新文件。不会覆盖输入、既有配方/文件、目录或链接，也不会创建材质节点。

| 名义外观起点 | 主粗糙度 | 主镜面权重 |
|---|---:|---:|
| soft-highlight-v1 | 0.50 | 0.65 |
| muted-highlight-v1 | 0.53 | 0.36 |

这两种只是可编辑的工程外观起点，并非真实纺织物的测量标定、生产工艺或普适的丝质定律。配方不会修改底色、透肤、Denier、针织结构、人体、姿态、涂层、Sheen、各向异性或纹理分辨率。

```sh
cargo run --locked --release -p reachin-cli -- material-look list
cargo run --locked --release -p reachin-cli -- material-look apply --recipe original.rsk.json --profile soft-highlight-v1 --out soft.rsk.json
cargo run --locked --release -p reachin-cli -- material-look apply --recipe soft.rsk.json --specular-weight 0.45 --out custom.rsk.json
cargo run --locked --release -p reachin-cli -- material-look apply --recipe custom.rsk.json --specular-roughness auto --specular-weight auto --out auto.rsk.json
```

也可选定 profile 并在同一命令内提供某个显式控制，显式值优先。不选 profile 时，未指定的控制保持原配方（包括缺省、null 或显式零）。auto 删除对应可选覆盖字段，恢复自动模型；0 是明确的零值，不是 auto。要恢复原先自定义的控制，请保留并重新载入原配方，不要将 auto 误认为恢复旧的手工数值。

Blender 5.3 中选定原来的人台，在 Reachin 侧栏使用 **Load Recipe JSON** 载入新文件，启用 **Rebuild Material** 并重新生成即可。**Follow Knit Direction** 仍是独立的 Cycles 方向图选项，不会被 profile 隐式打开。其他消费普通配方及这些独立参数的宿主可继续使用其原有导入路径；这里不新增引擎或 ABI 能力。

生产回归使用原有公开 CC0 中立样本，实际 CLI → 安装版原生生成 → 固定灯光的 Cycles 线性 EXR。比较原配方、仅粗糙度、两档 profile、Auto 回退，核对真实 ORM.G、Principled 主镜面权重、其他五张贴图、网格/UV 与用户人台不变；删除测试配方并禁用插件后重开打包 .blend 再渲染。工程上验证可以独立调节高光并保留非目标数据，并不代表真实照片匹配、任意灯光、任意人台或其他宿主的视觉效果已经验收。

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

### Studio 条形灯的主镜面与涂层

在写实和风格化 PBR 下，主粗糙度和局部变化只调整主镜面条形灯。涂层条形灯沿用未编辑配方的自动基础粗糙度、局部调制和涂层参数。这样在主镜面权重为零时，扫描主粗糙度不会改变剩余亮带。已有显式主粗糙度且带涂层的配方可能看到亮带变化，主粗糙度和局部变化都用 Auto 时仍使用原合并路径。此修正不涉及其他宿主或光学透射。

Windows CI 沿用生产着色器离屏测试。固定 384×384 机位、20D 黑色预设、涂层权重 0.6 和涂层粗糙度 0.3，在全腿对比 Auto、0.18 和 0.65，在近景对比局部变化开关。主镜面关闭时检查保留涂层，开启时要求主镜面有响应。RGBA16Float 任一 RGB 通道差值超过 `0.00003 + 0.002 × max(|a|, |b|)` 计一个变化像素，保留涂层最多允许 24 个。此测试只约束编辑时的高光稳定性，未测量参考照片的峰位或带宽。

```sh
REACHIN_REQUIRE_TEST_GPU=1 cargo test --locked -p reachin-gpu --lib roughness_variation_does_not_reshape_retained_coat_in_beauty -- --nocapture
```
