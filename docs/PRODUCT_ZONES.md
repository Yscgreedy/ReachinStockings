# 产品分区与材料计量 V1（#203）

[编译接口](../crates/reachin-core/src/product_compiler/zones.rs) ·
[三尺码与共享裁片测试](../crates/reachin-core/tests/all/product_zones.rs) ·
[针织样片](KNIT_STRUCTURE.md) · [工艺覆盖与方向](CRAFT_REGIONS_V1.md)

## 使用方式

调用 `reachin_core::product_compiler::zones::compile`，传入一件产品的
`AssetRef`、同一尺码的裁片列表、带版本号的组织程序表和工艺采样函数。
可传 `&document.product.key` 作为产品标识。程序表由调用者提供，工艺引用
保留来源，实际作用由规则和可选采样函数定义。没有旧式工艺遮罩时可传
`|_, _| None`。输出 `Report` 可直接用 serde_json 序列化。
接口独立于 ProductDocument V1 的读写及默认 Recipe 编译路径。

- 腿片使用 #192 的 StitchChart，继承裁片、左右侧、图表、区域、映射版本、
  松弛版型、毫米尺寸、针数和横列数。调用 `at_address` 时检查来源；
  分数地址落在所在针格，闭区间末端没有额外针格。基础分区必须匹配来源
  图表的解剖区域：足部可指定全足、跟、底或尖；踝、小腿、膝、筒身和袜口
  不可互换。显式 Band 和 Reinforcement 可以把工艺用到同域其他区域，
  但不重标来源图表或基础分区。
- 腰头、裤身、裆片使用独立 Shared 域，按裁片与图表标识归属。
  两侧传入相同共享裁片只计一次。同一标识不同定义、重复腿片、跨域归属
  和非法裁切会返回错误。裁片、图表及松弛版型标识沿用 StitchChart 规则
  （最多 128 UTF-8 字节）。调用者负责提供互不重叠的裁片域与正确尺码。
- `Binding` 引用区域、工艺和组织程序。程序结合 Fabric、基础组织、
  每横列的固定附加纱方案和纱径。基础程序不可用时编译失败。
  可选规则缺少对应版本或样片不支持时，记录 `unsupported` 并跳过，
  剩余替换规则继续生效，不创建没有来源的纱。产品、程序及工艺标识沿用
  ProductDocument 规则：非空、不含空白或控制字符、版本非零。程序表中
  不允许重复键。

## 过渡、添层和裁切

每片最多 1600 万针格。Band 输入起点与跨度，单位依次为针和横列。
U 允许跨缝，全周无横向衰减。V 不回绕。按针格中心到内边界的距离
除以过渡宽度并截到 [0,1]，两轴相乘。零宽为硬边。

规则列表从低到高排列，求值时从最高优先级开始。Replace 占用
当前剩余权重乘以遮罩值，基础组织接收余量，三者或更多替换区的
合计始终为 1。Add 为独立完整组织层，直接使用自身遮罩，不占用替换权重。
若只需要一根添纱，使用带 Extra::Plate 的替换程序，避免重复添加底纱。

`keep_courses` 为保留的半开横列范围。每个分区分别记录 kept、cut，
产品合计按程序版本和 Replace/Add 分开。每项包含加权针格数、面积 mm²、
各路角色、tex、纱长 mm 与质量 g。合并两侧后仍保留单片明细。
质量按留存纱长 mm × tex × 10⁻⁶ 计算。这里的 cut 是设计域中排除的材料，
不推断工厂废料、回收或加工损耗。

按松弛周长/针数和长度/横列数生成 4×4 周期参考片，逐针积分 #200
中心线折线，按针列相位查表后乘以区域权重。非整周期边界只取对应片段。
过渡量属于名义材料核算，不能证明换纱处已形成连续几何。#206
继续负责区域衔接，#120 负责封口几何。

## 旧工艺与无效数据

`reachin_textile::craft_regions::legacy_zone_sample` 接收旧 Recipe、
已映射到整袜的 UV、覆盖有效性和原三角形的两条有符号单位方向。
局部针织坐标与整袜 UV 的映射由调用者提供，不能直接混用。
袜头与足跟复用 #50 的权重，裆片复用旧烘焙函数和阈值。未覆盖、裁切外、
方向缺失或退化时返回 None，相关规则权重为零，并计入
`missing_craft_cells`。有效但开关关闭仍是有效采样。材料裁切须显式声明，
无效覆盖本身不删除材料。查询时传入同一工艺采样即可复现当次权重和方向。

## 合成回归

使用 [S/M/L 松弛版型](../validation/sizing-v1/chart.json) 的左右足部。
右侧为 8 tex 平针对照，左侧在四分之一周长处开始半周独立足底，
两端各过渡 2 针。半毛圈为 15 tex 底纱与 30 tex 背面毛圈纱，圈高 3 mm，
统一纱径 0.15 mm。开趾样例从足尖排除 12 横列。下表仅含左足底替换区。

| 尺码 | 针 × 横列 | 保留 g | 排除 g |
|---|---:|---:|---:|
| S | 220 × 516 | 8.826756077 | 0.210160859 |
| M | 238 × 552 | 10.245592639 | 0.227679836 |
| L | 257 × 588 | 11.771187148 | 0.245233066 |

独立的 8 × 4 mm 共享片以 8 tex 平针和 16 tex 罗纹作为透明、加密裤身的
材料对照，验证跨缝、优先级、腰头替换和裆片添层。替换合计 32 mm²，
添层 12 mm²。未测量光学透射。导出样例另对固定 LOD0 网格逐面检查
方向与 16 位工艺图的权重。以上测试不涉及整袜生成或实物标定。

```sh
cargo test -p reachin-core --test all product_zones:: -- --nocapture
cargo test -p reachin-textile craft_regions
cargo test -p reachin-export --example craft_region_map
```

## 膝踝保留面与材料账收据（#177，局部验证）

```sh
cargo test --locked --offline --release -p reachin-export --example zone_samples
cargo run --locked --offline --release -p reachin-export --example zone_samples -- --retained > retained.json
```

不传参数沿用原样片输出。`reachin.zone-retained.v1` 使用同一个 CC0 Standard
连裤袜网格，分别绑定 S/M/L 名义松弛图表。每个尺码只编一次启用账，
`probes[].panel` 指向 `ledger.panels` 下标。每次命中按 `rows` 顺序记录权重：
平针底、罗纹带、回到平针的高优先级带。两个带全周、各四横列、错开一横列，
边缘过渡各两横列。按独立权重对 4×4 周期样片重新积分，检查各行的地纱、
添纱线长与名义质量以及程序汇总。关闭两条规则后同一地址只剩底层。

左右膝踝各固定一个有序源面，局部针织坐标由样例指定。Relaxed、Squat、
SeatedCrossed 经实际骨骼蒙皮后，在 LOD0/1/2 的精确保留面上各反查七个
横列中心，包含过渡区两端外侧。缺面或失去来源即失败。756 次命中只验证
这些点的地址和工艺归属。未覆盖三套独立放码网格、整圈边界漂移、简化丢失面、
宿主材质槽或实测用纱。此 JSON 不增加几何，也不改写贴图或 GLB。

## 单腿面级粗糙度输出（#177）

```
reachin-cli single-leg --wardrobe wardrobe.json --overrides leg_overrides.json --chart-map chart_map.json --chart-retained-lods --zone-bands bands.json --out NEW
```

仅支持 Standard 中立开趾独立腿，不能同时染色。先用省略 `--zone-bands bands.json` 的命令在另一新目录生成[保留回执](../validation/chart-retained-lods-v1/README.md)。按 LOD0 面序号关联两级记录，选原始重心坐标为有序单位阵且两级均为 retained 的完整源面，缩减图表后重新计算原始文件字节的小写 SHA256。程序重新生成并验证对应关系，不读取外部回执或投影到邻面。

```json
{"version":1,"chart_map_sha256":"替换为最终图表文件的 SHA256","nominal_cotton_tex":20.0,"diameter_mm":0.15,"bands":[{"craft":{"id":"finish","revision":1},"start_course":9,"courses":4,"feather_courses":2.0,"roughness_factor":0.5}]}
```

图表须为 knee 或 ankle，映射版本 1，half_open，至多一百万针格、256 个面，无绕回，各面图表包围盒不得相交或相触。输入上限 64 KiB，1 至 8 条全幅横带，横列从零起算，不能超出图表。工艺引用唯一，保留 ground@1。后列 Replace 规则优先，按面心所在针格计算羽化权重，基础系数 1，各带系数范围 [0,1)。无有效覆盖拒绝输出。

直接通过标准 glTF 导入器打开 zone_lod0.glb、zone_lod1.glb、zone_lod2.glb 查看粗糙度效果。现有 Blender 托管单腿包导入器会拒绝此 opt-in 目录的扩展字段；如需托管导入，请省略 `--zone-bands` 并导出至另一新目录。按原序切分索引，共用原 BIN，省略原单材料 extras。原 stocking 文件与图表诊断仍在，清单另链 zone_bands.json 和 zone_receipt.json。回执中的棉平针样片只用于名义编译计量，不改变实际纱线、纹理或物理参数，不代表解剖定位、实测标定或真实针织结构。

既有 CPU CI 的 reachin-cli 测试包含此用例。独立复核可执行
`cargo test --locked -p reachin-cli --test all zone_bands:: -- --nocapture`。

### V2 单面染色

沿用上面的命令。将图表缩减至一个未裁剪、三档均保留的完整源面，在
`bands.json` 中填入该面的零基源序号及最终图表文件的 SHA-256。示例中的
序号仅演示格式，不能假定任意配方都保留该面。

```json
{"version":2,"chart_map_sha256":"替换为最终图表文件的 SHA256","prints":[{"source_triangle":5774,"enabled":true,"dye_coverage":0.5,"linear_rgb":[1,0.5,0]}]}
```

V2 与 V1 粗糙度带互斥，不能和 `--dye-layers` 叠用。沿用 Standard
开趾单腿、半开 knee 或 ankle 图表及无绕回限制。区域由作者声明。
一次最多一项染色，整面使用相同颜色。面心针位只作追踪，不代表针格
遮罩、实物毫米定位、实际纱线或材料用量。各通道和染色权重均在 [0,1]。
线性 RGB 乘数为 `1 - dye_coverage × (1 - linear_rgb)`，例中得到
`[1, 0.75, 0.5]`，透明度乘数固定为 1。着色不修改底图 alpha、静态透射
或动态覆盖。仅按标准 glTF 查看伴随文件，原 Optics V1 数据保留在原包，
伴随文件沿用 V1 的单材料扩展移除规则，不保证宿主应用该光学模型。

有效输入中空列表、禁用、零权重和纯白均与省略 `--zone-bands` 的同一
保留图表导出一致，不生成伴随文件。启用后 `zone_receipt.json` 记录源面
有序顶点、面心地址、三档面号、RGBA 乘数、输入与输出哈希、原 GLB
和图表附档哈希，以及 BaseColor 和可选 Optics PNG 哈希。无 Optics 时
对应值为 null。独立运行 `cargo test --locked -p reachin-cli --test all zone_bands::retained_face_print_cli -- --exact --nocapture`。
