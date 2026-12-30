# 穿戴组合 V1

[#207](https://github.com/Yscgreedy/ReachinStockings/issues/207) 的 [Wardrobe](../../crates/reachin-core/src/wardrobe.rs) 描述同一人体上的多件袜类。组合文件使用独立的 `wardrobe_version: 1`。旧单件 Recipe 入口不能直接消费组合文件。应用遇到不支持的版本或组合时应报告不支持，禁止截取首件导出。

## 命令行回放（#212）

在仓库根目录构建独立的 CPU 工具。以下示例使用新文件名，避免重定向覆盖输入。

```sh
cargo build --release --locked -p reachin-geometry --bin reachin-wardrobe
target/release/reachin-wardrobe from-recipe validation/asset-v1/black.rsk.json > black.wardrobe-replay.json
target/release/reachin-wardrobe replay black.wardrobe-replay.json
target/release/reachin-wardrobe single-recipe black.wardrobe-replay.json > restored.rsk.json
```

`from-recipe` 使用固定命名空间 `design` 创建单件历史。将上述历史的 `commands`
替换为下列数组，再运行 `replay`，即可查看复制、隐藏和重新显示时的复用情况。

```json
[
  {"op":"copy","source":"design/piece","id":"second"},
  {"op":"visibility","id":"second","visible":false},
  {"op":"visibility","id":"second","visible":true}
]
```

报告的 `initial` 是初始帧，`commands[i]` 是第 i 条命令后的帧（从 0 开始）。
`reopened` 在同一进程中重新读取原文件、核对输入字节、重新解析历史并复用末帧。
每帧给出可见 ID 顺序、命中和新生成 ID、生成次数、组合命中及完整 LOD0 摘要。
只要有一步无法预览或两次读取内容不同，命令就以非零状态退出，错误写入 stderr。
新进程从空缓存开始，不保存网格到磁盘。每件独立生成，顺序只用于组织预览，
不计算件间接触，也不输出叠穿资产。

工具最多读取 2 MiB UTF-8 JSON，历史最多 128 条命令，预览每步最多 16 件（含隐藏件）。
`single-recipe` 只导出能由旧配方表示的末态设计，无法保留历史；复制后即使隐藏副本也会拒绝。
导出沿用主线配方序列化规则，可能调整字段顺序并补写默认的 `pose.use_cc0_mannequin`，不保留原始 JSON 排版。
运行 `cargo test --release --locked -p reachin-geometry --test all wardrobe_cli:: -- --nocapture`
可查看真实子进程回放证据。

## 数据与身份

- `products` 保存完整的 [ProductDocument V1](../product-v1/README.md) 模板。产品 ID 在目录中唯一，每个引用同时固定 ID 和修订号。同一模板可以实例化多次。产品内部的原始实例和资源 ID 只在各自模板中解析，即使同名也不与组合中的穿戴件相互引用。
- `context_product` 固定共享人体、姿态、场景与导出设置的来源。创建时选定首个模板，重排、隐藏或删除其实例均不改变来源。其他模板的这些字段作为原始数据保留。各件的材料、组织、工艺、松弛版型和穿着状态取自该件引用的模板。
- `pieces` 中每件有独立的 `id`、`product`、`scope` 与 `visible`。穿戴件 ID 不可与产品 ID 重复。范围取解剖侧 left、right 或 both。左右异款使用两个不同范围的穿戴件。单侧字段覆盖归 #214。
- `inner_to_outer` 是唯一的由内到外顺序，必须恰好包含每个穿戴件 ID 一次。隐藏件保留原位置。目录和穿戴件数组的排列均不参与层次判断。
- 附件身份为穿戴件 ID 与局部附件 ID 的二元组。父节点在同件中查找，禁止重名、缺失、循环依附和矛盾范围。双侧镜像附件跟随穿戴件范围，腰部全局附件仅允许双侧穿戴件。腿侧附件可使用同侧父接口，也可回退到全局父接口；腰部全局附件不能依附仅有腿侧接口的镜像或单侧父附件。附件不占用穿戴层次。目录模板先按双侧覆盖校验附件，再校验实际穿戴件范围，因此单侧穿戴件不能修复模板中原有的范围冲突。例如左侧父附件与镜像子附件的组合即使选择左腿也不合法；两者均明确为左侧则合法。更灵活的单侧覆盖归 #214。

## 编辑与验证

`Wardrobe::migrate_json("design", recipe_json)` 通过原配方迁移入口生成双侧可见的 `design/piece`。新增、复制时调用方提供新 ID，默认追加到最外层。复制保留原件范围和显隐。删除最后一个引用时清理对应模板，共享设置的来源模板保留。所有编辑先校验候选状态再整体提交。组合顶层、穿戴件及组合中的产品引用只接受对象形式，不接受位置数组；重复字段同样拒绝。

以下示例将肉丝放在渔网内侧，重开后仍能以 ID 定位每件。

```rust
use reachin_core::{find_preset, product::ProductDocument, wardrobe::{Scope, Wardrobe}};

let nude = ProductDocument::from_recipe("nude", find_preset("sheer_nude_10d").unwrap())?;
let net = ProductDocument::from_recipe("net", find_preset("fishnet_thigh_high").unwrap())?;
let mut outfit = Wardrobe::new(nude, "inner", Scope::Both)?;
outfit.add(net, "outer", Scope::Both)?;
let restored = Wardrobe::from_json(&outfit.to_json_pretty()?)?;
assert_eq!(restored, outfit);
```

仓库根目录运行 `cargo test --locked -p reachin-core --test all wardrobe::`。固定样例覆盖黑白换序、左右异款、同款多件、肉丝内搭渔网、四套附件和旧配方。

## 组合命令与缓存键（#212）

使用 `reachin_core::wardrobe_replay::Session`。以 `Session::new(wardrobe)` 开始，
`apply(Command)` 逐条应用。保存 `to_json_pretty()` 返回的独立 JSON，推荐
`.wardrobe-replay.json`。V1 存储 `wardrobe_replay_version: 1`、完整
`initial` 和顺序 `commands`。`Session::from_json` 从头执行并校验所有引用。
命令使用 `op` 区分 add、copy、remove、visibility、reorder、leg、import_legs。
复制时复制单侧覆盖，删除后该历史不复用 ID。失效引用或破坏其他单件的供体引用
会回滚并报告命令索引。未修改单侧配置的单件可见双侧原设计可通过
`single_recipe_json()` 导出旧配方，保留历史名称及导入字段。该导出只包含设计，
不保存编辑历史。多件即使只显示一件也拒绝降级。

`cache_keys()` 复用 #205 的 SHA-256 及排序 JSON 编码，按 V1 域区分
共享人体与姿态、产品、穿着、左右侧和组合顺序。单侧键依赖共享人体、产品、
穿着、覆盖与供体内容。同一设计重复使用时可复用计算，结果仍按穿戴件 ID 绑定。
`composition` 仅记录顺序及显隐，使用合成结果时还需结合可见件的侧别键和场景。
静态目标另见 [穿着回放](../../docs/STATIC_WEAR_TARGETS.md) 的 `wear_key`。
这里提供失效判断，不存储 GPU 或求解网格。运行
`cargo test --locked -p reachin-core --test all -- wardrobe_replay:: wardrobe:: leg_override::`。

### 可选 CPU 预览缓存（#212）

在同一次编辑中保留一个 `reachin_geometry::wardrobe_cache::PreviewCache::default()`，
每步调用 `cache.render(&session)?`。返回的 `generated`、`hits` 按实际查找记录可见实例 ID，
`composition_hit` 表示复用了上一帧。查询前先通过产品编译器校验所需的共享上下文及**每个可见件的实际生成输入**，
只能消费内置人体的 legacy `Stocking`，不能把非袜类或 typed 资源降级为默认袜。共享上下文即使被隐藏仍须校验；
若没有可见件则无需消费上下文。非上下文模板保存的人体、姿态、场景和导出设置不参与实际生成，
由共享上下文替换其对应数据后编译。禁止读取该模板保存的外部人体来替代共享人体。

CPU 缓存以排序 JSON 的完整结构字节作为相等条件，而不是 `cache_keys()` 的 SHA-256 摘要，
包含产品及材料、组织、工艺、松弛版型、穿着状态的内容与身份/修订、共享人体/姿态/场景/导出，
范围及左右侧启停、完整实际生成 Recipe 投影和生效侧。投影明确保留旧 Recipe 序列化有意省略的
`pose.use_cc0_mannequin` 导入标志与五项 style 默认值（含 f32 有符号零），必须通过无损编码回读；
不改变旧 Recipe 文件格式或默认值。不将穿戴件 ID 纳入网格键，
同一设计的多个复制实例可共享只读网格。组合精确比较全部有序实例 ID/显隐及有序可见件 ID/完整网格键，
并核对实际网格 Arc 身份。命令历史的 V1 依赖键仍仅用于其原有失效诊断，不作为 CPU 网格命中的证据。
所有可见件先准备完毕，再查找或生成；本帧的新网格可在本帧内复用，但直到每件生成成功才提交网格缓存和帧。
若后续单腿拓扑等生成失败，前面刚生成的网格不会留存，先前帧也不改变。缓存保留本次回放中的各版网格，结束后丢弃，不写盘。

输出仅为内到外的独立 LOD0 网格。帧 SHA-256 在域 `wardrobe.preview.lod0.v1\0` 后，
逐件写入 ID、网格名、完整顶点、四边形、索引和变形位移。各字段带小端 u64 字节长度，
数组使用本机字节，仅作同机对照凭据，不用于判定缓存结构相等。仅支持无附件设计及侧别启停，
单腿另受现有生成器的姿态、覆盖、来源拓扑等限制；具体生成失败仍需拒绝。无可用侧或其他覆盖会报错。
测试明确覆盖合法但不受支持的 legacy 手套、隐藏 typed 上下文（旧可见件及组合摘要完全相同），
冷、热均拒绝且不污染缓存；实际后续单腿生成拒绝时，也不提交先前新网格。
此外校验被共享人体覆盖的非上下文模板外部人体标记不改变实际生成语义，合法旧导入标志为 false 仍可使用
共享内置人体并与直接生成器逐字节一致，有符号零 style 不混用结构键。未做件间拟合、纹理或跨宿主导出。

以下命令打印每个状态的首次、重开热缓存和重开冷缓存证据。

```sh
cargo test --release --offline --locked -p reachin-geometry --test all wardrobe_cache:: -- --nocapture --test-threads=1
```
