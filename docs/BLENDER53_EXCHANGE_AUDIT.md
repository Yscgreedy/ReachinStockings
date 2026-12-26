# Blender 5.3 宿主材质与资产交换审计（#95 / #99 / #100）

基准：主分支 `3d7e48d71a783b18730f029fc3d93fbe54c88ba1`，Blender
5.3.0。先明确不同交付路径，不能将某个字段写进文件视作宿主已经消费，
也不能因为升级 Blender 而自动声称支持完整 OpenPBR。

## 三种 Blender 入口与文件交付

| 路径 | 已观察或实际编码的能力 | 缺项与边界 |
| --- | --- | --- |
| 原生插件 | 共享 C ABI 生成静态 LOD0；真实 UV/法线、颜色与数据贴图、Principled Diffuse Roughness、IOR、镜面权重/色调、Coat、Sheen、切线/法线微细节；可选 Optics V1 替代 Alpha、kind7 线方向图、缺图/无切线回退、Thin Wall 布尔；16 位来源只作 bump | 不接管骨架或物理布料；Principled 与共享模型近似等价，不是纤维专用 BSDF；物理 Transmission 权重 0，不是完整薄壁透射 |
| 标准直接导入 GLB | glTF BaseColor + 静态 alpha、ORM、+Y macro normal、参考骨架、独立 LOD；标准 KHR sheen、clearcoat、anisotropy；非默认镜面权重的 KHR specularFactor | 不是完整材质 IR；默认 glTF IOR 不等于配方 IOR；KHR 方向/高光模型有近似；标准导入器不因私有 V1 数据存在而创建完整材质 |
| GLB 配套 `import_blender.py` | 标准导入后读取 OpenPBR JSON 及 manifest，连接可用 Optics V1、补充 micro normal、已验证 Thin Wall/Transmission=0、保持原网格和蒙皮；保留原始 GLB 标准属性及若干原生覆盖 | 依赖配套文件；没有实际自动从 V1 extras 重建所有能力；文件角度与原生 UV fallback 可能不同，详见下文 |
| 自包含 GLB 私有 V1 | 每个适用材质的 `extras.reachin_stockings` 带同一份完整 OpenPBR Surface、线性/颜色贴图绑定、optics 模式与方向约定；核心 #70 reader/Validator 单独验证 | 私有载荷不属于 Khronos KHR 材质；Blender 原生插件不消费这个文件；第三方重导出可能删除 extras 或重排索引 |
| MaterialX 1.39 | 文档明示 `lin_rec709`，`open_pbr_surface`，独立粗糙度/镜面权重/IOR、Coat/SubD 材质节点、Fuzz、Thin Wall、纹理路径 | DSA.A 是静态透明度；没有角度 Optics V1/微法线/方向图/完整 stocking_ext；主袜的 specular_color、coat_color、coat_ior、coat_roughness_anisotropy、base_metalness 未连入；out_ao/out_metalness 虽有输出但未消费。Normal.png 若为 DirectX -Y 则图内没有显式 Y 翻转；尚未验真 MaterialX 渲染器、位移及法线响应，不能称作完整宿主导入或一致效果 |
| USD / USDZ | 当前工程导出没有提供这个格式 | “MaterialX 可供 USD/Hydra 管线使用”不等于本项目已提供 USD 舞台、材质绑定或可验证往返；不凭 Blender 5.3 新 USD 导入能力扩大声明 |

这里的“未编码”只描述当前输出；例如 glTF 标准存在更多 KHR 扩展，
不代表规范本身不能表达。已编码字段也不保证各引擎实际渲染等价。
此前的 [V1 单 GLB 交付](GLB_MATERIAL_V1.md) 与 #60 冻结样本继续保留。

## Specular Tint：实际原生证据

[Blender 5.3 Principled 源码](https://github.com/blender/blender/blob/v5.3.0/source/blender/nodes/shader/nodes/node_shader_bsdf_principled.cc)
将 Specular Tint 用于介质正视反射的艺术色调控制（以及金属的掠射色调）。
[Khronos 导入转换](https://github.com/blender/blender/blob/v5.3.0/scripts/addons_core/io_scene_gltf2/blender/imp/pbrMetallicRoughness.py)
把 specularColorFactor 接到此输入，镜面权重单独是 `0.5 × weight`。
本项目共享 IR 当前对袜身输出中性白色，缺省/白色不改变既有节点。
非白色只改变原生 Specular Tint，不再静默忽略。它是宿主近似，不能将
有色反射误当成独立的透明度或实际纤维吸收。

实际合成样片：Blender 5.3.0、Cycles CPU、Linear Rec.709、48²、64
samples、固定几何和灯光；无 DLL、用户图像或手工调参。主镜面料黑色
底面、Coat/Fuzz/Transmission 关闭，正视附近回读线性中心 RGB：

| 控制 | R | G | B |
| --- | ---: | ---: | ---: |
| 省略 / 白（两组相同） | .757279 | .757279 | .757279 |
| (.8,.25,.05) | .605909 | .189757 | .038470 |
| (.05,.25,.8) | .038470 | .189757 | .605909 |
| 黑色 tint | .000652 | .000652 | .000652 |
| 白色 tint、镜面权重 0 | 0 | 0 | 0 |

交换暖色样片的观察/光源方向，最大通道绝对差 4.38×10⁻⁸。
黑 tint 不是一般角度下可保证的物理零反射。已有全字段图测试保留
32 次输入扫描及 Thin Wall 对照。C 使用统一 Rec.709→scene-linear
色彩边界；合成安装包在默认 Rec.709、ACEScg、Rec.2020 的实际节点
读回通过，最大色彩误差分别 0、1.19×10⁻⁶、1.25×10⁻⁶（含全部
探测颜色），未知工作空间在修改既有材质前被拒绝。新增渲染仍限定
此 Rec.709 合成场景。**以上原生 OCIO 证据仍只覆盖原生插件。** 配套导入器的独立
OCIO 边界另见下节。

## 配套 GLB 导入器的色彩边界（非通用 glTF）

独立导入脚本无需安装插件。仅当实际项目 GLB 标识、单一袜身材质、
有效 sidecar 薄壁/stocking_ext 与清晰的内嵌 BaseColor/Normal/ORM
绑定成立时，才把 sidecar 的 `fuzz_color` 当作规范线性 Rec.709；
有 V1 私有数据时还必须核对版本、袜身角色、fuzz 及三张图的 transfer
一致。当前导出器的标准纹理仅支持 UV0、无变换的已知三张贴图，
KHR 材质仅允许当前已交付标量和 sheen RGB 因子；禁止额外纹理角色
（即使它们复用同一个 PNG）、发光贴图、其他 UV 或未知变换进入管理
路径。早期无 V1 的同一导出器包依然可识别。仅支持 Linear Rec.709、
ACEScg、Linear Rec.2020：默认 Rec.709 数值恒等，另外两种通过
Blender 5.3 的 `mathutils.Color` 一次转换为当前 scene-linear。
使用独立临时图像验证 sRGB 与 data interop ID；工作空间或所需
interop 不可用时在导入前报错，不修改场景或现有图像/全局配置。
管理路径在实际新导入图像的内嵌 PNG SHA 与角色全部核对后才按
interop ID 标记 RGB8-sRGB/线性 alpha 或数据；Optics V1、
MicroDetail Normal、Displacement16 按 data 标记，不重采样像素。
旧/非项目/未知/矛盾包保留旧脚本行为，不声称完成色彩适配；
原生 `bpy.ops.import_scene.gltf` 本身没有被修改。

这不是额外材质映射：当前标准袜身 GLB 只交付标量
`KHR_materials_specular.specularFactor`、无有色 specular/coat
输入，BaseColor 已烘焙，并无额外非中性乘数。因此只转换配套脚本
实际重写的 fuzz，保持既有标量、白色 Specular Tint、纹理链接、
透明度策略与各种近似边界。未添加一般 glTF 彩色因子和带附件材质
的映射，也不推导原生插件与标准 GLB 渲染等价。

`tools/check_blender53_legacy_color.py` 用真实 Blender 5.3 执行
实际导入模板：合成非中性 fuzz (.8,.1,.2) 的三个工作空间、
六份编码文件/像素哈希、标量镜面权重与链接、既有图像与配置不变、
未知/矛盾 sidecar 原行为、自定义 ACEScg 数据空间改名与不支持
配置拒绝。宿主 CI 再对真实 CLI 交付的 `import_blender.py` 和
纹理重复三个空间的探测，独立于既有 UV、材质和拟合门禁。这是
色彩空间/节点数据验证，不是光学实测或合成/真实成片一致性。

## 标准 GLB 的轴差别：同一 UV 平面上的实际对照

[Khronos KHR_materials_anisotropy](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_anisotropy)
规定 anisotropyRotation 是围绕 mesh tangent/bitangent 局部坐标的弧度。
当前工程标准 GLB 发出 π/2，官方 Blender 5.3 导入器换算为 0.25 圈，
且无 anisotropyTexture 时不连接 Tangent。原生插件的 UV fallback
使用显式 UV Tangent、rotation=0；不同的输入不是同一轴的保证。
实际 0°/45°/90° 光方位对照，法线夹角 18°：

| 控制 | 0° | 45° | 90° |
| --- | ---: | ---: | ---: |
| 原生 UV，rotation=0 | .225075 | .017875 | .005859 |
| 原生 test-only rotation=.25 | .005859 | .017872 | .225136 |
| 原生 isotropic | .049765 | .049766 | .049767 |
| 实际标准 GLB 直接导入 | .047822 | .061542 | .048039 |
| 复制 GLB 材质，仅 test-only 接入显式 UV Tangent，保留 .25 | .005861 | .017880 | .225174 |

实际读取所有面角 UV、世界切线相同。**同为 rotation=.25** 时，
标准导入 profile 与原生旋转对照归一化最大差 .92062，与测试专用
显式 Tangent 对照最大差 .92059；显式 Tangent 对照与原生旋转对照
最大差 2.43×10⁻⁵。raw 与默认未旋转原生 fallback 的 .92058 是不同
角度背景，不是同角度误差。这个证据表明隐式 Tangent 是差异来源，
并支持有限的管理路径修复。

只在新导出包的配套导入脚本内，要求真实 GLB header/当前 Reachin
stocking V1 / 显式 core Mikk 基础 / 标准 NORMAL、TANGENT、UV0
声明、受限内嵌二进制的实际有限单位正交法线/切线和 ±1 手性，以及
单一有效的本机 UV 域，同时核对 Khronos 强度、π/2 角度及
外部/内嵌 IR 的各向异性强度一致。校验读取真实原始导入器插槽，
发生在旧 sidecar 标量覆盖之前。已有切线连线、非项目生成的 GLB、旧/未知载荷、
不一致值、明确省略/实际退化 UV、零强度或不在验证资源上限内的网格
仍保留原有路径并给出原因。此守卫不是完整 GLB 校验器，也没有重算
原始二进制全部 Mikk 帧。通过者才连接显式 UV Tangent，**保留**
导入器的 0.25 圈 KHR rotation 和强度，不改网格、标准 GLB 导入器、
导出角度、原生 fallback 或 kind7。这会改变此前使用隐式 Tangent
的有效管理路径的高光方向，并不保证与原生未旋转默认成片一致。
验收含合成源脚本正负控制、实际 CLI 包的导入/重开，及同角度固定
样片的真实成片；仍不声称真实袜面所有曲面、接缝、姿态、反射模型
和方向场等价。该管理路径为实际可见变化，尚未得到真实导出袜身的
A/B 成片收益或参考图一致性评价。后续使用既有两组黑/浅灰配方进行
独立实际 CLI 导出包 Cycles 固定机位/灯光/几何测试，比较同一配方、
同一 0.25 旋转的旧隐式切线与新显式切线，仅改变 Tangent 链接；
记录有限线性读回及差异，不能把变化本身解释成拟真提升。

## 真正导出袜身的 A/B/A 诊断门禁

使用仓库已有 `charcoal-tangent97.rsk.json` / `mist-tangent97.rsk.json`
及标准 CC0 人台，两次真实 CLI 导出，不改配方、贴图、标准 GLB 文件
或场景其他材质。旧的无连接状态由同一个已完整载入的配套导入材质
**只断开**新增 Tangent 链接得到；新态恢复此连线，最后再次断开以作
A/A′ 重复控制。单独运行 Blender 标准 GLB 导入只核对原始 KHR 属性及
实机求值后的世界空间顶点、三角形、角 UV 与角法线逐字节摘要，不将原始标准
导入与完整配套导入的其它不同项混入视觉 A/B。A/B/A′ 保持解析出的
实际网格、贴图包摘要、主节点其它链接与插槽、相机和灯光相同。
保留材质的导入时记录（不是连接实时状态），实际 A/B 用链接读回确认。

固定正交机位、双长条灯、标准 CC0 中性底面（非物理肤色标定）、
192×256 / 24 samples / Cycles CPU 2 线程 / seed 37、宽度 1 的
BOX 像素滤波、原始线性 Rec.709 float EXR。每个配方三帧只暂存于
隔离临时目录，不上传或提交图像。BVH 依据真实袜身及底面投影得到
3×3 侵蚀后的几何内部 mask 和无物体背景控制；0.2 mm 前后次序容差
只用于 mask，不是碰撞或透明度验证。报告全画面、内部 mask、3 个
归一化世界高度分区及 6 段高度 profile 的线性亮度分位、均值 RGB、
A/B 绝对/带符号差、A/A′ 重复误差、RGB 各通道最大绝对差、
背景负控制与源包/实际网格哈希。重复/空背景同时要求亮度和
各 RGB 通道最大绝对差 ≤ 2×10⁻⁴，避免通道相反误差被亮度抵消。
门禁只要求实际非空、有限且非平坦的袜面图像、固定布局/其它图
不变、可重复和空背景负控制；A/B 是否超过
`max(1e-6, 5 × A/A′ mean abs)` 仅为描述性的分辨标志，不要求提高
真实感或人为规定 A/B 应变强。即使不能分辨变化，也应如实报告，
不能修改光照或阈值寻找有利结果。

CI 沿用既有 Native Blender 步骤已构建的 CLI，追加两次正常导出和
6 张小图，对外只有 `BLENDER53_MANAGED_VISUAL_PRODUCT_PASS` 数值
JSON 日志。无参考照片、配饰、原生 FFI 或 UE 路径视觉等价声明。
独立 `--synthetic` 仅用于内部测试渲染/测量 harness，不能替代实际
双配方门禁。Blender 5.3.0 本地合成双柱对照的 3 帧通过，内部
10,164 像素的 A/B 平均绝对亮度差 .003096，A/A′ 和空背景
36,296 像素差均为零。该合成结果不代表真实袜身；真实导出双配方
模式仍待原生托管门禁。

## 可复跑验收

```sh
blender -b --factory-startup -t 2 --python-exit-code 1 \
  -P tools/check_openpbr_mapping_blender.py
blender -b --factory-startup -t 2 --python-exit-code 1 \
  -P tools/check_blender53_material_response.py
blender -b --factory-startup -t 2 --python-exit-code 1 \
  -P tools/check_blender53_managed_axis.py
blender -b --factory-startup -t 1 --python-exit-code 1 \
  -P tools/check_blender53_legacy_color.py

python3 -m unittest discover -s tools -p test_check_blender53_exchange.py -v
cargo run --locked --release -p reachin-cli -- export \
  --recipe validation/asset-v1/black.rsk.json --out target/blender53-exchange-review
python3 tools/check_blender53_exchange.py target/blender53-exchange-review
blender -b --factory-startup -t 2 --python-exit-code 1 \
  -P tools/check_blender53_managed_axis.py -- target/blender53-exchange-review
blender -b --factory-startup -t 1 --python-exit-code 1 \
  -P tools/check_blender53_legacy_color.py -- target/blender53-exchange-review
```

现有 Native Blender acceptance 将在实际 frozen CLI 资产上检查 GLB
标准字段/私有 V1/MaterialX 连接及 USD 缺项。六个便携合成正负单元覆盖
错误字段、缺图、索引/通道及格式结构、XML 连接和无 USD 伪声明。
结构检查不是完整 GLB reader/PNG decoder、Khronos Validator、MaterialX
runtime 或 USD 资产往返，也不证明真实材质物性。当前本地验证只有
真实 Blender 合成渲染及便携结构单元；有完整工具链的托管 CI 才能验收
真实 CLI 导出包。不放宽既有真实 C ABI、光学、UV、姿态、撤销和重开
门禁。物理/标定归 #19/#100，bundle-optics 跨宿主消费仍归 #149。
