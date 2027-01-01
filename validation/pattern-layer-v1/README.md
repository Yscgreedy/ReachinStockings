# PatternLayer V1 · #190，独立输入与显式遮罩求值

章节导航：[身份、来源、坐标与工艺](#身份来源坐标与工艺) · [双阶段共享求值](#双阶段共享求值) · [旧图案与缓存依赖诊断](#旧图案与缓存依赖诊断) · [冻结样例与验收](#冻结样例与验收) · [CLI 内置图案样片](#cli-内置图案样片与连续编辑) · [CLI PNG 蒙版 #191](#cli-的-png-数据与亮度蒙版191仍开放) · [CLI 静态 SVG 覆盖蒙版 #392](#cli-静态-svg-覆盖蒙版191-局部支持)

本阶段新增 `reachin_core::pattern_layer::PatternLayers`，一个可独立保存、
严格校验的**单件织花数据**及共享合成样片求值。不向 `Recipe`、Product、
Wardrobe、现有 GPU/WGSL、baker、ABI 或资产导出增加字段/自动行为；
旧七类图案原路径保持不变。#157/#158/#168 的最终穿戴件、左右覆盖和
产品引用集成尚待验证，#190/#159 不宣称完成整个产品链路。

## 身份、来源、坐标与工艺

- `version=1`，一个明确的 piece_id（现阶段只验证 ID 和查询一致性，
  不验证外部 Wardrobe 图）。layer_id 在这一单件的两侧范围内唯一；
  数组从后到前就是确定的合成顺序。piece_scope 和 layer.scope 采用
  Wardrobe 的 Both/Left/Right；单侧服装的层不能声明对侧或 Both。查询
  必须绑定本件和具体解剖 Left/Right，无所属侧时返回空图案结果，
  不意味着几何生成或换侧操作。ID 不依赖摄像机方向。
- 来源是已有 builtin 程序图案 ID，或精确引用声明的 mask asset：
  id+非零 revision+内容 SHA-256，Raster PNG（线性灰度、线性 alpha、
  指定传递函数的 RGB 亮度），SVG/重复单元/合成遮罩（标准化线性 coverage）。这些都是来源
  元数据，`reachin_core::pattern_layer` 本身不执行 PNG/SVG 解码、矢量光栅化或资产存储管理。
  后续 `reachin_export::pattern_masks` 与 `reachin-cli`（见下文 [PNG 蒙版](#cli-的-png-数据与亮度蒙版191仍开放) 与 [静态 SVG 覆盖蒙版](#cli-静态-svg-覆盖蒙版191-局部支持)，`#191`/`#392`）已实现有界静态 PNG 解码与受限静态 SVG 栅格化。
  丢失、错误版本、重复 ID、未支持来源编码拒绝，内容 SHA 为调用方
  声明的不可变身份，下文 CLI 的 PNG 加载器负责验真内容。
- 仅目前合成的单位局部设计面 `(u,v)∈[0,1]²`：Full 或闭合 Rect，区域
  在源变换之前判断。输入相对中心 .5 减平移，再按作者逆旋转、除正
  缩放、按镜像反号、加 .5；每轴 OutsideZero 或 Repeat。Repeat 将源
  局部相位折回 [0,1)，OutsideZero 区外无需采样。正交 90° 倍数明确使用
  精确变换；任意旋转仍是 f64 合成坐标，未承诺物理针数、松弛至穿着
  变形、跨缝连续、SVG 方向、毫米/针织坐标、UV 跨姿态漂移（#160）。
- `PatternLayer` 是供编辑的 draft，只有 `PatternLayers::try_new` 或其
  严格对象形状 Serde 入口/事务式编辑 API 是有效文档入口；未验证的 draft
  不得作计算。source / region 严格为命名对象，kind 与所有枚举使用
  字符串标签；拒绝数组、外部标签、数字枚举/位置 ID、unknown 字段及
  错误变体字段。原始 JSON 文本保留重复字段检查（若调用方提前转为
  Value，则重复键已被该步骤消除，无法还原；仍检查其余形状/字段）。
  最多 256 层和 256 资产，ID 128 字节以内，平移绝对值≤1024、
  尺度 1/1024…1024、旋转绝对值≤360°，所有单位区间数必须有限；
  颜色三通道为工程统一的规范线性 Rec.709，不是物理纤维色谱。
  `mask_gain`、染色 weight、craft_intensity 各自独立，均 [0,1]。

## 双阶段共享求值

`mask_requests(&SamplePoint)` 给出活跃层的精确 piece/side/layer/source
身份（资产时含 revision/声明 SHA/编码）和变换后的源局部坐标。显式
禁用、None、mask_gain=0、对侧、区外的层无需采样。调用方按请求提供
`MaskValue { request, coverage }`；`evaluate` 重算需求，拒绝遗漏、
重复、额外、旧引用/版本/坐标、错误身份或非有限越界值。输入值顺序
无关；唯一合成顺序是文档层数组。调用方可返回真实空遮罩为零，不得
把缺采样当零或白图。相同重复源坐标可合法重用相同源遮罩值。本地
样例只有显式合成覆盖数，内置真实算法仍由原 legacy baker/GPU 执行。

`PatternSample` 各通道保持分离：

| 通道 | 含义 |
| --- | --- |
| mask_coverage | 图案遮罩支持，不是材料光学 opacity 或实际孔隙率。新 mask = sampled coverage × mask_gain。 |
| dye_coverage / dye_premul_linear_rgb | 染色请求支持及预乘规范线性 RGB，alpha = mask × dye.weight；无 dye 或 weight=0 不动下层染色。 |
| craft_intent[Print, Jacquard, Plating, Eyelet] | 请求工艺的独立支持向量，alpha = mask × craft_intensity；无强度不动下层。印花、提花、添纱、镂空只是枚举/请求，**没有**实际密度、纱向、厚度、粗糙度、孔洞、力学/材料参数更新。 |

V1 显式提供两种重叠规则。Over：对每个通道按其自身支持做 source-over，
色调通道使用其自身预乘权重，工艺向量向所选枚举注入请求权重；零支持
不改变旧通道。ReplaceSupported：只替换**新非零支持的那个通道**，不隐式
清除其它通道。因各通道独立，替换遮罩后留下上一层较高的染色支持是定义
行为，不是光学能量约束。零遮罩所有通道 no-op，纯色/空层明确输出。
新工艺和材质实际耦合属于 #161/#176，而非本项。

`copy_layer` 要求新 ID，在来源后复制所有层字段并共享来源引用。
`reorder` 必须是现有 ID 的完整唯一排列；`replace_content` 事务校验
资产和层再替换，失败不部分修改。Serde 保存重开保留层 ID 和顺序。

## 旧图案与缓存依赖诊断

`read_legacy_pattern(&TextileParams)` 原样读取内置类型、数字 ID、
pattern_scale、pattern_opacity、可选 pattern_color；None 仍是自动色调
选择时的原始 optional 字段，不把它变成新层颜色/强度。稳定 ID 严格
为 None 0、TopStripes 1、PolkaDot 2、Argyle 3、HeartMotif 4、
DiamondJacquard 5、EyeletLace 6。历史图案算法、阈值及材质近似不一致
不能凭一份 layer 数据自动宣称等价；未启用扩展时仍运行原 Recipe，
V1 不自动迁移、写回或重复实现旧七类算法。

`dependencies()` 是保守诊断而非真实缓存：按 ID 排序的采样依赖包括
本件/侧别、启停与零 mask_gain 路由、区域/变换/来源及实际声明的资产
revision/SHA/编码；有序合成依赖包括 mask_gain、dye、craft_intensity、
工艺类别与重叠规则。仅改非零 mask_gain/染色/工艺/重排通常只重合成；
区/变换/启停/来源变更标识影响的层；未引用资源变化不污染别的层。
`impact_from` 报告新增、移除或变化的采样 ID 及是否需要合成；真正
缓存还需要查询侧、源坐标、外部采样算法版本和验真的源资产字节，
本模块不会缓存或改任何旧材质。

## 冻结样例与验收

[fixture.json](fixture.json) 给出 10 个明确输入与手工预期，包括纯色、
空/全关、局部重叠、另一侧、二种重叠语义、独立染色/工艺、重排。
Python 独立有理数计算已经实际 **6/6** 通过；它不是 Rust 实测。
核心模块内的 Rust 测试覆盖此同一份 fixture、显式来源拒绝、无影响侧、
旋转/镜像/重复、事务复制/重排、缓存分域、Serde 对象/重复/范围、
直接非法数据、旧七 ID 和配方 JSON 往返。source / region 各变体另
有原始 JSON 及 Value 的正向往返、位置数组/数字标签/错误字段的直接与
嵌入反例，以及原始 JSON 的重复 kind / 变体字段反例。

```sh
python3 -m unittest discover -s tools -p test_pattern_layer_fixture.py -v
cargo test --locked -p reachin-core --lib pattern_layer::tests::
```

`#190` 初始提交说明：该核心提交编写时的本地环境没有 Rust 工具链，未在当地编译或运行 Rust 测试；托管 CI 须通过核心测试、CLI `pattern_layers::` 和原有 CPU/资产门禁。合成数值精度容差不代表
实物标定，也不证明 Blender/UE/Studio 消费、真实材质、实际旧导出
位级结果（生产代码路径未改）。#190 实际配方/穿戴/跨宿主接入仍开放。

## CLI 内置图案样片与连续编辑

从仓库根目录运行。示例直接读 [V1 配置](../../crates/reachin-cli/tests/fixtures/pattern-layers.json)，
无需旧配方或外部资源。

```sh
cargo run --locked -p reachin-cli -- pattern-layers \
  --input crates/reachin-cli/tests/fixtures/pattern-layers.json \
  --copy accent dup --order '["dup","accent","dots"]' --out swatch
cargo run --locked -p reachin-cli -- pattern-layers \
  --input swatch/layers.json --out replay
cargo test --locked -p reachin-cli --test all pattern_layers::
```

- 按参数顺序执行操作。`--copy 原ID 新ID` 在原层后插入副本，
  `--order` 接受全部 ID 的 JSON 排列，`--edit next.json` 载入相同
  piece_id、piece_scope 的完整下一版。可连续执行，最后只保存末版。
  单份输入上限 2 MiB。只接受新输出目录，已有目录保持原样。
  配置无效、不能精确重开或有效层所需外部遮罩不可用时，在创建目录前报错。
  写入失败会尝试移除本次创建的文件，进程中断不保证目录完整。
- 保存 layers.json 和 left/right 各三张 64×64 UNORM8 数据 PNG。
  从第一行开始，像素中心为 ((x+0.5)/64, (y+0.5)/64)。复用 CPU
  baker 的内置 coverage，固定 s_end=1、scale=1，变换由图层控制。
  mask 灰度为遮罩覆盖，dye RGB 为预乘线性染色、A 为染色覆盖，
  craft RGBA 依次为印花、提花、添纱、镂空意图。按原始字节读，
  避免查看器透明合成或颜色转换。空层或全关产生零数据。
- stdout JSON 的 steps 依次报告初次输入与每次编辑左右侧的 rebuilt、
  reused、sampler_calls 和 recomposed。每个 Preview 固定侧别、网格与采样函数，
  仅缓存本次运行的有效层原始遮罩。采样依赖变化仅重建相应层，
  移除或关闭即淘汰。有效层顺序或强度变化只重合成受影响侧。
  保存重开会冷启动，测试逐字节比较七个文件。
- 这是独立设计面样片。未接入 Studio、穿着 chart、
  实际织物响应或跨宿主材质。工艺通道不会改写旧配方、几何或光学参数。

## 局部位置、重复、旋转和镜像编辑

已有图层配置不必另写整份 JSON。用 `--layout 图层ID JSON对象` 只修改该层的
`offset`、`scale`、`rotation_deg`、`mirror_u`、`mirror_v` 或 `address`，
可在 `--copy` / `--order` / `--edit` 之间多次执行，顺序生效。例如：

```sh
cargo run --locked -p reachin-cli -- pattern-layers \
  --input swatch/layers.json \
  --layout accent '{"offset":[0.125,-0.125],"rotation_deg":90,"mirror_u":true,"address":["repeat","outside_zero"]}' \
  --out swatch-adjusted
```

未指定字段保留原值；双轴字段（`offset`、`scale`、`address`）请同时给出 U/V。
空对象、未知/重复字段、null、非法值和不存在的 ID 都会在创建输出前拒绝。
原图层作用范围、颜色、工艺和已验真的资源不变；只对布局实际变化所影响的
图层/侧别重新采样。保存后的 `layers.json` 可冷重开；满足既有生产染色
限制的配置，也可直接交给 `single-leg --dye-layers`（center）。
这是 CLI 编辑，不是 Studio 图层编辑器，也不扩大 area 模式允许的变换。

## CLI 的 PNG 数据与亮度蒙版（#191，仍开放）

在上述 V1 文档的 `assets` 中声明例如
`{"key":{"id":"ink","revision":1},"kind":"png_mask","encoding":"linear_gray","content_sha256":"<原始文件的64位小写十六进制SHA-256>"}`，
层的 `source` 写作 `{"kind":"asset","key":{"id":"ink","revision":1}}`。
同一 ID 在一版文档中只能声明一次，revision 必须精确匹配。
已知 SHA 后，以下命令在两个全新目录保存、冷重开。

```sh
sha=$(sha256sum ink.png | cut -d' ' -f1)
cargo run --locked --release -p reachin-cli -- pattern-layers \
  --input layers.json --png "$sha" ink.png --out swatch
cargo run --locked --release -p reachin-cli -- pattern-layers \
  --input swatch/layers.json --out replay
diff -r swatch replay
```

- 每个 `--input` 或 `--edit` 文件后紧跟零至多个 `--png SHA 路径`，
  仅对该文档生效。路径相对当前工作目录。拒绝未声明或重复映射。
  无显式映射时仅查 JSON 同目录的 `png-mask-v1-<SHA>.png`。
  文件名由版本和摘要构造，ID 不参与路径。要求常规文件，拒绝末端符号链接。
  所有声明（包括停用层和未引用资源）均需验真，失败不回退其他路径。
  保存时在原七个文件之外，按摘要各写一份末版验真的原始字节。
  相同摘要可跨 ID 和通道共享。包中不存外部路径。
- `png-mask-v1` 仅接受 8 位非交错静态 PNG，仅允许 IHDR、IDAT、IEND。
  含附加块（包括色彩配置、文本、tRNS）、调色板、动画均拒绝。
  `linear_gray` 读 Gray 或 GrayAlpha 的灰度；`linear_alpha` 读
  GrayAlpha 或 RGBA 的显式 alpha。每个值直接除以 255，两者不相乘。
- RGB 或 RGBA 须显式声明亮度编码才会读取 RGB。两种编码都用 sRGB
  原色和 D65 白点，忽略 alpha（即使为零），不预乘、不反预乘。
  令 x 为每个颜色分量除以 255。`linear_rgb_luminance_v1` 直接使用 x；
  `srgb_luminance_v1` 逐分量转为线性光，x ≤ 0.04045 时取 x/12.92，
  否则取 ((x+0.055)/1.055)^2.4。查表值四舍五入到十亿分之一。
  线性分量按 0.2126 R + 0.7152 G + 0.0722 B 求亮度，再转成 f32 覆盖。
  同一 RGBA 文件可按不同资产 ID 同时读取亮度和 alpha。不会从文件猜测
  编码或在缺少通道时回退。即使声明了 sRGB 也拒绝内嵌 sRGB、gAMA、
  cHRM、iCCP 等块。版本由编码名固定，原始文件命名和灰度、alpha 语义不变。
- 每文件 ≤4 MiB、≤4096 块，
  每轴 ≤2048、总像素 ≤1048576，png 解码器限制 8 MiB。
  连续 IDAT 的载荷按顺序拼接。首个 zlib 流必须完整结束并通过 Adler-32，
  解压长度须严格等于 `高度 × (1 + 宽度 × 通道数)`（每行含一个过滤字节）。
  预检缓冲仅多留一个字节用于识别超额解压。允许完整流结束后 IDAT 中
  未使用的原始尾随字节，仍计入文件上限、CRC 和 SHA-256。
  每版按摘要去重的原文件和解码像素合计 ≤32 MiB，编辑切换时新旧版可共存。
- 先按上文求源坐标，左上为原点，向右和向下递增。每轴取
  `min(floor(q*N), N-1)`，无插值；Repeat 在整数处取首格，
  OutsideZero 在 1 处取末格，闭区间外不采样。侧别独立，原层缓存键含
  ID、revision、摘要、编码和变换等，外部层另外比较解码及采样版本。
  每次加载复验摘要，上一版相同摘要复用解码结果，改色和重排无需重采样。
  旧内置文档无需 PNG。仅验证合成设计面，不表示实物标定或跨宿主一致性。

复跑下列测试。最后一项的第一个参数为从基线
`cc903fac9c19fbc26548c21f15b4742f2e840738` 单独构建并留存的 release CLI，
第二个为当前构建；如设置 CARGO_TARGET_DIR，请相应调整路径。

```sh
cargo test --locked --release -p reachin-core --lib pattern_layer
cargo test --locked --release -p reachin-cli --test all pattern_layers::
cargo build --locked --release -p reachin-cli
python3 tools/compare_pattern_exports.py /path/to/base-cli target/release/reachin-cli
```

## CLI 静态 SVG 覆盖蒙版（#191 局部支持）

在仓库根目录运行下例。把左侧 accent 改为菱形，保留另一层。
输入文件随意命名，输出目录必须尚不存在。

```sh
python3 - <<'PY'
import hashlib, json
from pathlib import Path
doc = json.loads(Path('crates/reachin-cli/tests/fixtures/pattern-layers.json').read_text())
svg = b'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <path d="M32 0 L64 32 L32 64 L0 32 Z" fill="#000000" fill-opacity="0.75"/>
</svg>'''
Path('diamond.svg').write_bytes(svg)
key = {'id': 'diamond', 'revision': 1}
doc['assets'] = [dict(key=key, kind='svg_mask', encoding='linear_coverage',
                      content_sha256=hashlib.sha256(svg).hexdigest())]
doc['layers'][1]['source'] = dict(kind='asset', key=key)
Path('diamond.json').write_text(json.dumps(doc))
PY
sha=$(sha256sum diamond.svg | cut -d' ' -f1)
cargo run --locked --release -p reachin-cli -- pattern-layers \
  --input diamond.json --svg "$sha" diamond.svg --out diamond-swatch
cargo run --locked --release -p reachin-cli -- pattern-layers \
  --input diamond-swatch/layers.json --out diamond-reopen
diff -r diamond-swatch diamond-reopen
```

- `--input` 或 `--edit` 后可混用 `--svg SHA 路径` 与 `--png SHA 路径`。
  SVG 按原字节计算 SHA-256，以 `svg-mask-v1-<SHA>.svg` 存一份原文。
  未指定映射时只读 JSON 同目录对应文件。拒绝末端符号链接、类型冲突、
  重复映射、缺失和摘要不符。每版校验所有声明，旧缓存不能掩盖损坏。
  同摘要复用本次编辑的栅格，冷重开按 v1 重算。预览另按层的来源、
  revision、内容、采样版本、变换等判定重建。保存仍只允许新目录。
- 每版最多 8 个不同 SVG，每个最多 64 KiB、32 条路径、合计 256 个顶点。
  只接受可打印 ASCII 以及制表、回车和换行。根节点须有示例中的
  `xmlns` 和固定 `viewBox="0 0 64 64"`，可同时加 `width="64" height="64"`。
  子节点只接受自闭合 `path`，每条含单个至少三个顶点的闭合多边形。
  `d` 用大写绝对指令 M 起点、L/H/V 线段、Z 结束，每段显式写指令。
  数字之间用空白分隔，最多四位整数和三位小数，可带负号，禁止指数和逗号。
  每条可选一个 `translate(x y)` 或非零整数 `scale(x y)`，倍率绝对值 ≤16，
  变换前后坐标及平移量绝对值 ≤4096。画布外裁掉。
- 必填 `fill="#RRGGBB"`，只读覆盖率，黑白等效。可选 `fill-opacity` 为
  [0,1]，默认 1。可选 `fill-rule` 为 nonzero（默认）或 evenodd。
  透明底，64×64 左上原点，每格在 x、y 各 1/4、3/4 的四个点采样。
  向右射线仅计严格在右、纵向含小端不含大端的边交点。每点按文档顺序
  source-over 叠加 alpha，每步四舍五入至千分位，四点平均后四舍五入为
  UNORM8。再按上文 PNG 的近邻和寻址规则采样。此固定网格不随缩放重绘。
- XML 声明、实体、注释、脚本、外链、样式、组、描边、曲线、渐变、
  引用、动画和其他未列出的属性或节点均拒绝。可用于 `pattern-layers`、
  [单腿染色](../single-leg-v1/README.md) 和 [Blender 原生染色绑定](../../plugins/blender/README.md)。
  单腿染色要求显式染色和零工艺强度。Studio 未接入。
