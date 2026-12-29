# 局部织花光学覆盖预算（#195，CPU 基础）

[实现](../crates/reachin-textile/src/optics/craft_response.rs) ·
[实际样片回归](../crates/reachin-textile/tests/craft_response.rs) ·
[局部针位与组织模型](LOCAL_STITCH_PROGRAM.md)

`OpticalCraftResponse::compile` 是可选 CPU 入口，输入已经编译的
`LocalSwatch`、以实际 YarnSlot 的 AssetRef（ID **和** revision）寻址的
`MaterialOptics` 及可选的静态覆盖图。它不修改源样片，也不读写项目、配方、
贴图或默认烘焙。每个真实槽位恰好对应一项光学参数，即使该槽位只有背面浮线、
没有可见投影或没有供纱；这些参数仍随槽位保留在响应中。拒绝缺参、重复、未知 ID/修订和无效数值。

## 守恒边界

保留局部样片 128² 基层的实际几何覆盖 `G`（0/1）、最靠前的可见纱路、
线性染色、方向、尺寸和独立材料账本。沿用 `footprints()` 的有效支持度
`C`，因此等效镂空 `E=G-C` 已计算一次，不能再次乘图案 alpha。
几何覆盖并不等于实际纱路质量。背面纱、添纱以及没有最前方可见投影的
纱线仍在原账本中。

可选 `F` 是调用方在每个 texel 的有效空白域内声明的静态不透明覆盖，其长度
须与源基层一致，且满足 `0<=F<=1-C`。`H=1-C-F`，
故动态支持、静态支持、真正剩余空孔是互斥的面积份额。
这只校验标量分配，不验证外部装饰件的实际子像素位置、形状、压缩或交叠。
几何孔、等效镂空单独保留，不因为静态覆盖而更改物理材料账。
区域均值以实际 texel 为权重，空孔和等效开孔均独立累积，避免相近的均值相减
抹去真实细小开孔。所有非负覆盖类别（包括各纱槽可见份额）在除以 texel 数前
校验：正均值低于最小可表示 f64 时明确拒绝，不能舍入为 0 或最小正值。
方向为动态覆盖加权的轴向矩 `(cos 2θ, sin 2θ)`；
全开时方向和染色均值均未知，空孔不产生纱线光泽。

## 两种可选光学模型，不叠乘

- V1：显式标量条件正视透射 `T0`，线性通道
  `(C, C*T0, F)`。源不透明度为
  `F+C*(1-T0^p)`，其中 `p=max(0.09,clamp(abs(N·V),0,1))^-β`。
  它用于工程覆盖诊断，不等于某种纤维的 Fresnel 分配。
- Filament：独立的条件 Beer **界面前**透射因子、IOR、粗糙度和纵向分散度；
  从真实纱路取方向。与既有 `Filament::sample` 相同，返回空孔透射、
  纱线透射、反射、剩余项及单灯方向响应。其中单灯响应不能加到能量账上。
  不将 V1 的 T0 当作 Beer 系数，更不把两个模型的透射相乘。
  当 F>0 时缺少静态覆盖的物理反射/透射分配，整个 Filament 探针明确拒绝。
  源支持的 f64→f32 转换及 Filament 内部的 f32 空孔减法若将正动态纱线或
  正开孔舍入为完全开/闭，也拒绝该探针而不是伪造完全透明/封闭结果。
  正常部分支持仍有 f32 量化误差。

线性 RGB 是来自源样片的独立染色/色调信息，不自动推导透射、
织物密度或粗糙度。纯印花图层在不改变已解析组织意图的前提下只修改色调；
不同工艺图层相互覆盖时仍服从上游 PatternLayers 的优先级及等阈值拒绝，
不由光学层再解释针位。此 CPU 诊断没有光谱吸收模型，不能宣称染料与透射
物理无关，也不能把这项名义测试当作实测材料标定。

RGB8 联合量化避免独立舍入出现动态和静态覆盖合计 256：
先量化总占用 `round(255*(C+F))`、正视 alpha
`round(255*(F+C*(1-T0)))`、静态 F，再由守恒差值恢复 R/G。
满足 `G<=R`、`R+B<=255`、`alpha=R-G+B`，
正视 alpha 与 B 的误差至多半个 LSB；R/G 至多一个 LSB。
非线性掠射可能放大量化误差，所以 `checked_packed_opacity` 调用真正的
`opacity_v1` 并与原始源模型比较；超过一个 LSB 明确拒绝。
例如 T0=0.999 的完全覆盖 texel 正视可量化为 [255,255,0]，
但其掠射不能达到一 LSB，不得宣称通过。此入口不改变既有 V1 烘焙或 GPU 路径。

## 固定样片与验收

```sh
cargo test --locked --release -p reachin-textile --test craft_response -- --nocapture
cargo test --locked --release -p reachin-textile
```

沿用 #196 的 8×8 真实合成针路，底纱 20 tex、装饰纱 12 tex、统一纱径
0.18 mm。两项名义光学输入的 V1 T0 分别为 0.4/0.75，Filament Beer 分别为
0.63/0.29，独立于染色。下列数值不是照片拟合结果或实物测量。

| 样片 | 底纱有效可见份额 | 装饰纱有效可见份额 | 几何覆盖 | 有效空孔 | 厚度 mm | 名义 GSM | 正视 V1 opacity |
|---|---:|---:|---:|---:|---:|---:|---:|
| 平针 | .492188 | 0 | .492188 | .507813 | .548334 | 66.392746 | .295312 |
| 同色提花 | .342041 | .232178 | .574219 | .425781 | .857655 | 71.987452 | .263269 |
| 异色添纱 | .301025 | .232178 | .533203 | .466797 | .857655 | 87.332455 | .238660 |
| 等效镂空 | .307617 | 0 | .492188 | .692383 | .548334 | 66.392746 | .184570 |

逐 texel、五个入射角对照独立源方程与现有 V1 求值器，最大差 0.001658786
（1/255≈0.003922）。七个观察角的 Filament 能量预算误差限 2×10⁻⁶，
另查单灯方向响应。双层半掩模纯印花交换顺序，均值色调
(0.26,0.01,0.51) 与 (0.51,0.01,0.26)，V1、Filament、厚度、几何、
纱线角色、方向与名义质量保持不变。工艺掩模互换顺序时实际选针先变化，
光学层只读取最终几何和纱路。明确拒绝重叠超预算、未知静态能量、错误槽位
和掠射量化失真。单个 128² texel 的次正规静态支持在正均值小于 f64 最小值时
拒绝，在精确达到最小值时保留。真实 2⁻³⁰ 等效开孔拒绝虚假的闭合 Filament
响应，真实 2⁻⁵³ 动态纱线也拒绝虚假的全开结果；稀疏 2⁻⁵³ 源开孔即便
几何/动态均值相等也保留单独开孔均值。
半镂空只减半一次，全开无反射；既有 legacy 烘焙回归仍测试
六张 512² 图、位移与线性 V1 通道的逐字节相等。

**未交付：** 产品配方/生产材质、Studio、GLB/Blender/UE 或 GPU 接入，
真实开孔、纤维多次散射、标定、任意微像素空间联合覆盖或实物外观。
#195 的跨端一致性和后续原生测量仍需继续推进。

## Blender 5.3 显式局部样片交付（诊断，不是产品导入）

使用冻结的同一局部组织编译器和实际原生 Optics V1 节点组，可将九组
认证的 128² 样片转换为各自独立、可保存重开的 Blender **平面投影视图**。
这里没有生成整件、挤出纱线、实际几何开孔、厚度位移或材料物理标定。
同色提花和异色添纱的局部源模型有独立的真实合成针路与材料账本；
它们在 Blender 中仍是该源采样的面积等效材质。等效镂空只改变有效覆盖，
不得把它宣传为已改写真实针路。方向场和名义尺寸保留于源收据，
此样片不虚构各向异性、微法线或额外散射瓣。

```sh
# 只运行此冻结样片导出测试即可；文件必须不存在。
work="$(mktemp -d)"
REACHIN_NATIVE_CRAFT_FIXTURE="$work/swatches.tsv" \
  cargo test --locked -p reachin-textile --test craft_response \
  native_craft_fixture_export -- --exact --nocapture
fixture_sha="$(sha256sum "$work/swatches.tsv" | cut -d' ' -f1)"
# addon 为当前 checkout 已打包的原生安装 ZIP（含实际 Blender 插件）。
# 必须是在独立、全新的 Blender 后台进程中调用，不能在用户工程中运行。
addon=/absolute/path/to/addon.zip
addon_sha="$(sha256sum "$addon" | cut -d' ' -f1)"
BLENDER_USER_RESOURCES="$work/home" \
  blender --background --factory-startup --disable-autoexec --threads 2 \
  --python-exit-code 1 --python tools/check_blender53_craft_response.py -- \
  --fixture "$work/swatches.tsv" --fixture-sha256 "$fixture_sha" \
  --addon "$addon" --addon-sha256 "$addon_sha" --out "$work/host"
receipt_sha="$(sha256sum "$work/host/receipt.json" | cut -d' ' -f1)"
# 用 NumPy 2.3.5、OpenEXR 3.5.5 独立解码原始 Float32 图像。
python3 tools/verify_native_craft_capture.py \
  --fixture "$work/swatches.tsv" --fixture-sha256 "$fixture_sha" \
  --captures "$work/host" --receipt-sha256 "$receipt_sha"
```

导出的 TSV 为固定 ASCII、有界、逐 texel 的几何/覆盖/角色/颜色/方向/
条件透射数据与联合 RGB8 量化响应。Row 0 定义为投影 UV 顶部；
调用者必须明确传入 SHA-256。读取时校验完整案例与 texel 序列、每项覆盖
面积分配、角色和 T0 对应关系、量化值及全部源角度。禁用工艺恢复原值，
印花只修改线性颜色；等效全开或半开不删除纱线材料账，静态遮挡只在
显式有效空白份额中填充。拒绝未声明工艺与不一致的覆盖。宿主读取每件
独立的无色彩转换的 RGB8 光学图、线性 tint 以及名义粗糙度图；
后两者也以显式量化的线性数据存储，并非生产 sRGB BaseColor
或最终颜色校准方案。Principled Alpha 仅连接一个 Optics V1 Opacity
输出，未再乘独立的染色/掩膜 alpha；没有改写表面法线。

最终的 `certified-local-craft.blend` 包含九块平面及其独立的打包材质。
不需要插件和磁盘贴图即可重开；随后在独立验证场景中按冻结 UV
中心采样观测 texel。以三种角度（0/45/75°）获得固定角度 Alpha
读回、白色 Transparent 与纯黑 Emission 混合的精简直接相机透过；
独立记录 0/75° 的完整 Principled 黑/白环境图像响应。后者会包含
环境光引起的反射和漫射等项，**不是透射率**，也不用于逆推纱线光学参数。
均采用真实 Cycles CPU、固定相机、固定投影布局，不与 Studio 或 UE
宣称等价。直接路径复验用不同实际种子记录重复性，即使结果在数值舍入
误差内一致也不强行要求出现噪声。完整响应记录两次独立采样及原始 EXR。

验收：九个案例 147,456 个源 texel 的预算与量化通过；实际原生
节点在冻结观察点 Alpha 对照和精简直接路径工程容差 2×10⁻⁵，
纯开孔均值相对黑/白背景绝对容差 3×10⁻⁶（Float32 积累）。
大角度的探针像素与相邻 texel 保持物理投影间距，禁止混入别的样片。
原始 EXR 检查相机角色、实际种子/采样、独立解析的投影中心、数值与
收据。9 种畸形输入/角色/ROI 控制拒绝。当前仅局部样片材料桥梁；
生产选腿的 PNG dye-only 方案仍拒绝非零 craft intensity，不能以这个
诊断绕开限制。
