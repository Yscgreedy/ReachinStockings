# 穿戴组合 V1

[#207](https://github.com/Yscgreedy/ReachinStockings/issues/207) 的 [Wardrobe](../../crates/reachin-core/src/wardrobe.rs) 描述同一人体上的多件袜类。组合文件使用独立的 `wardrobe_version: 1`。已有 CLI 和宿主仍读取单件 Recipe，不能直接消费组合文件。应用遇到不支持的版本或组合时应报告不支持，禁止截取首件导出。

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

仓库根目录运行 `cargo test --locked -p reachin-core --test wardrobe`。固定样例覆盖黑白换序、左右异款、同款多件、肉丝内搭渔网、四套附件和旧配方。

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
`cargo test --locked -p reachin-core --test wardrobe_replay --test wardrobe --test leg_override`。
