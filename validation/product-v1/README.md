# 单件产品交换 V1

[#194](https://github.com/Yscgreedy/ReachinStockings/issues/194) 的 Rust 入口为 [reachin_core::product](../../crates/reachin-core/src/product.rs)。每份 JSON 封装一个产品、一次穿着和全部引用的资源。既有 CLI 命令和宿主继续读取 Recipe；另有 [显式 CLI 迁移和产品文档导出入口](../product-compiler-v1/README.md#直接-cli-生产入口)。

- 文档 `version` 固定为 1。每个资源用 `key.id` 标识，不能含空白或控制字符，文档内唯一。`revision` 从 1 开始。引用必须命中对应角色的 ID 和具体修订号。相同产品或材料可按原 ID 和修订号复用于另一份文档。修改资源时递增其修订号并更新引用。
- 产品引用材料、组织、工艺和松弛版型。实例引用产品、人体、姿态和穿着状态。场景保存风格和人台表面效果，导出选项独立。人体路径、姿态、穿着高度、扭转与场景变化均不改写松弛尺寸。
- [平针棉袜](plain-cotton.json) 与 [厚毛圈袜](thick-terry.json) 只提供标称输入。纱线单位为 tex，长度、周长、穿着高度与毛圈高度为毫米，扭转为度，姿态过渡时间为秒。两例仅验证字段和引用，不作为实测、标定、求解或宿主支持证据。
- `validate()` 返回从内容推导的能力清单。仅 `legacy_recipe_roundtrip` 允许还原 Recipe。标称样例分别报告 `nominal_plain_cotton` 或 `nominal_terry`，转换为旧求解器输入会返回 unsupported。V1 拒绝混用标称资源和旧资源。

## 迁移

```rust
use reachin_core::product::ProductDocument;

let document = ProductDocument::migrate_json("catalog/black", &recipe_json)?;
let json = document.to_json_pretty()?;
let restored = ProductDocument::from_json(&json)?;
let snapshot = restored.to_recipe_json()?;
let solver_input = restored.into_recipe()?;
```

迁移时由调用方指定稳定命名空间，各资源以角色名为后缀，初始修订号为 1。已解析的 Rust Recipe 可使用 `from_recipe`。从文件迁移应直接使用 `migrate_json`，以便检查原始键和保留旧 QA 快照的 `name`。V1 沿用 Recipe 0.1.0 对缺失工业参数和旧调试视图名称的兼容规则，旧松弛尺寸保存在原工业参数中。未知版本、重复键、失效引用、用位置数组代替对象、未识别的嵌套字段和有损序列化会返回错误。

`to_recipe_json` 生成规范化旧快照，保留名称、旧人台开关和已退役的 `filament_optics` 标记。默认值省略、旧别名、字段顺序和空白可以变化。`into_recipe` 仅还原求解输入，名称与已退役的光学开关不属于 Rust Recipe。旧配方的求解默认值和资产门禁未更改。

```sh
cargo test --locked -p reachin-core --test all product::
```

测试覆盖全部内置预设的两种初始裁剪、六份旧配方、标称样例和错误输入。直接构造或编辑 Rust 文档也必须通过同一数据契约：拒绝非有限数、超出既有字段定义的覆盖值，以及保存后会改变的值。不改变旧 Recipe 独立读写行为或额外钳制可无损往返的有限值。静态资产复验见 [Asset V1](../asset-v1/README.md)。

## 类型化用纱（#201）

[棉纱与氨纶分纱示例](cotton-plating.json) 是单个 `material.data` 值，可替换平针示例中的同名字段。编辑已有资产时同步更新材料修订号与产品引用。新材料在能力清单中设置 `typed_fabric`，不能转换成旧求解器配方。旧 `legacy` 和 `spun_cotton` 的输入格式保持不变。

- `fabric` 按顺序列出各路用纱，至少有一路 `ground` 底纱。独立的 `plating` 添纱、`pile` 毛圈纱、`reinforcement` 加固纱分别保留自己的纱支。类型化毛圈样例需要毛圈纱，平针不接受毛圈纱。
- 每路 `yarn.covering` 沿用工业规格。Plain 只有一股，SCY 和 ACY 各有芯纱和外层，DCY 按芯、内包、外包排列。每股 `count` 使用[显式纱支制式](../../docs/INDUSTRIAL.md)，`construction` 为 filament、textured 或 spun。前两类要求正整数单丝数，短纤纺纱仅可填正的纤维长度（毫米）或留空。
- 同股混纺写在该股的 `fibers` 数组中。例如羊毛与尼龙的质量分数可分别为 0.7 和 0.3。每项须大于 0 且不超过 1，每股之和为 1，绝对容差 1e−9。跨股和跨用纱的质量比例需要实际用量，不能从这些分数推算。
- 每股 `source` 标记纱支、构造和组分的共同来源，密度 `density` 单独记录 kg/m³ 和来源。可用 nominal、measured、legacy 或 unknown。未给密度或短纤长度时省略或写 null，`Fabric::unknown_properties()` 返回缺值路径。材料名称只用于标识，不触发默认密度。
- `Material::fabric_uses()` 可按同一结构读取三种材料。旧配方的每个工业组分按原单丝数和标签投影，密度仅取显式工艺值。完整工艺、层光学和退役字段仍由原文档保存。往返时使用 `ProductDocument::to_recipe_json()`，单独的用纱列表不含完整工艺。

在仓库根目录运行 `cargo test --locked -p reachin-core --test all -- fabric:: fabric_legacy::` 复验。
