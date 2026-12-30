# 黑色薄袜静态资产契约 V1

[任务 #60](https://github.com/Yscgreedy/ReachinStockings/issues/60) · [三端架构](../../docs/ARCHITECTURE.md) · [后续对照](../../docs/ROADMAP.md)

本基准取自 `7cc2fd1` 的 Rust CPU 导出结果，检查共享数据交接。它不依赖 Studio、GPU 或宿主安装。实物标定与渲染差异另行验证。

## 复跑

在仓库根目录运行，需 Cargo 和 uv。脚本声明 Python ≥3.11、Pillow 和 jsonschema 依赖。使用独立输出目录，避免混入旧包文件。

```sh
cargo run --locked --release -p reachin-cli -- export --recipe validation/asset-v1/black.rsk.json --out target/asset-v1
uv run tools/asset_contract.py --package target/asset-v1
uv run tools/test_asset_contract.py
```

- [black.rsk.json](black.rsk.json) 来自 `--preset sheer_20d_black --resolution 512 --optics-v1`。回归使用冻结配方，避免后续预设默认值漂移。人台取仓库内置 CC0 资产。
- [report.schema.json](report.schema.json) 定义 UTF-8 JSON 报告的字段和形状，采用 JSON Schema 2020-12。[expected.json](expected.json) 固定本样本的数值与顺序。无效版本、未知字段、缺失必需值或 null 皆失败。当前样本要求切线与 Optics V1 都有效，能力不足的宿主应记录未验证原因，不填零。
- [比较器](../../tools/asset_contract.py) 的 `--package` 只读本项目工程导出布局。加 `--write-report target/candidate.json` 可在比较前保存新候选，拒绝覆盖。宿主适配器可直接生成同结构报告，运行 `uv run tools/asset_contract.py --report target/candidate.json`。不匹配时退出码非零并报告字段路径。
- 更新基准时单独审阅配方、拓扑和数值差异，给出原因和生成版本。变更单位、语义或必需字段需新契约版本。不要提交整包 GLB、贴图或外部人体。

## 采样空间与字段

| 字段 | 含义及转换 |
| --- | --- |
| version、fixture、mannequin、body_source | 报告版本 1、黑色 20D 预设来源、标准人台及来源类型。配方 schema 单独版本化。包模式核对冻结配方的设计参数、工业规格、导出参数和风格类型。人台单独核对，展示姿势、灯光、镜头和调试选项不参与。 |
| fit、pose、lod、space | preview_shape，工程 stocking_lod0.glb 的绑定姿势，释放形态键权重为零。右手系、Y 向上、米。宿主先逆转对象变换、单位和轴转换，方向向量归一化，法线用逆转置。 |
| vertex_count、triangles、piece_triangles | 源 GLB 切线拆分后的渲染顶点数、三角形数、manifest 中按位置焊接后各片三角形数升序。两片各一个上口，要求 matches_style。 |
| index_crc32、corner | 正面逆时针。源索引序列按无符号 32 位小端连续编码，CRC32 写成 8 位小写十六进制，检测重排和绕序变化。corner 是零起始索引流偏移，三角形号为整除 3，角号为余数。 |
| region、side | 依次为踝、小腿、膝区、大腿、袜口，每区按 X 负侧、正侧取样。标签用于定位，不推断角色解剖左右。固定角点和像素见 expected.json。 |
| position_m、normal、tangent、uv | 取 POSITION、NORMAL、TANGENT 和 TEXCOORD_0。xyz 为切线方向，w 为副切线符号，B = w × cross(N,T)。保留 U 接缝及超出 1 的展开值。文件 UV 为 (u, 1−v)，本项目 Mikk 基底按[左下原点 UV](../../crates/reachin-export/src/tangent_domains.rs)计算。宿主恢复相同基底后再比对，反射变换应同步处理绕序与符号。 |
| resolution、pixel | 宏贴图 512²，像素左上为零，取 floor(fract(U) × 512) 与 clamp(floor(V × 512), 0, 511)。采样文件原始字节，不用 mip 或插值。 |
| optics_rgb8、alpha8 | [Optics V1](../../docs/OPTICS_V1.md) 线性 RGB8 分别为覆盖、覆盖加权的正视透射、静态遮挡。BaseColor 的 RGB 用 sRGB，alpha 线性。法线、ORM 和光学数据不做 sRGB 解码。 |
| material | glb_coat、glb_anisotropy、glb_sheen 取 GLB 中 clearcoatFactor、anisotropyStrength 和线性 sheenColorFactor。其余取 openpbr_material.json 的镜面 IOR、粗糙度以及 stocking_ext 的旦数、拉伸指数、角度指数和吸收系数。 |

宿主可能拆点、重新编号或改绕序。导入时保留源角点映射，回读时按源顺序恢复索引与角点属性。若映射丢失，不能用宿主的顶点编号直接代替。上述计数与校验值描述规范化源数据，宿主内部三角化或重建质量需另测。

## 容差与限制

逐分量使用绝对误差，边界包含在内。以下是工程回归预算，尚未用 Blender 或 UE 的实际回读误差标定。

| 字段 | 上限 | 依据 |
| --- | --- | --- |
| 位置 | 0.00001 m | 给米与厘米转换及单精度矩阵往返留余量，远低于毫米级贴合变化 |
| 法线、切线方向 | 0.0001 | 容纳单精度归一化误差。符号只允许 ±1 且必须相同 |
| UV、材料标量及颜色 | 0.000001 | 允许单精度序列化舍入，UV 误差远小于一个纹素 |
| RGB8、alpha8 | 1 个码值 | 允许一次 8 位量化舍入 |
| 其余 | 精确相等 | 版本、坐标约定、离散采样身份和拓扑变化必须显式处理 |

此基准检查指定样本的少量点与索引序列。它不能证明全部顶点、贴图或材质等价。通用查看器使用标准 PBR 与 KHR 扩展的子集。完整 OpenPBR 同时随包单列，并写入工程 GLB 的[材质 extras V1](../../docs/GLB_MATERIAL_V1.md)。

## #97: selected-body tangent precision regression

`crates/reachin-export/tests/all/tangent_precision.rs` reconstructs the neutral
selected meshes from the bundled CC0 mannequin OBJs and the frozen face
diagonal choices used by the input fixtures. It includes the f32 centimetre
round trip of an Unreal Engine 5.9 source mesh, but requires neither Unreal nor
Blender, a posed display mesh, user reference imagery or an external asset.

`cargo test --release -p reachin-export --test all tangent_precision::`

The MIST 55D fixture (position/index CRC32 `4ba76cbc`) reproduced the shared
C ABI 1.0 status 5 with `Stocking_LOD1: ... invalid tangent frame`. The zero
came from a valid sliver corner: geometric cross-product length
`2.688e-9 m²`, exported UV determinant `9.454e-7`, projected edge cosine
rounded to 1 in f32 although the projected angle was `4.553e-4 rad`.
Only such a zero tangent can be rebuilt from a nondegenerate face derivative
and its UV orientation; other invalid or missing tangent frames are not
masked. The test requires all three LODs, proper UV/tangent frames and
byte-identical LOD0 to the same selected body in LOD0-only mode. CHARCOAL
82D (CRC32 `57406fcb`) is the unchanged full-LOD control.
