# 产品编译诊断 V1 · #205（旧求解器输入适配）

`reachin_core::product_compiler` 是可选 Rust 入口。它先调用已冻结的 [ProductDocument V1](../product-v1/README.md) 校验，再交付原样的旧 Recipe 或明确的未支持原因；独立的旧 Recipe、CLI、Studio 或 FFI/宿主路径不变。本阶段不读取外部人体、不生成网格、不计算实际渲染、不接入产品文档到各宿主，不声称已经实现缓存。

```rust
use reachin_core::{product::ProductDocument, product_compiler::{compile_product, Compilation}};
let document = ProductDocument::migrate_json("catalog/stocking", &source)?;
match compile_product(&document)? {
    Compilation::Legacy { recipe, report } => {
        println!("{}", serde_json::to_string_pretty(&report)?);
        // 调用方可选择把 *recipe 交给旧接口。
    }
    Compilation::Unsupported(report) => {
        println!("{}", serde_json::to_string_pretty(&report)?);
        // 保留产品文档，不降级成旧薄丝袜配方。
    }
}
```

## 能力与依赖范围

- 只交付 legacy Stocking 的 Recipe 输入，三种已有内置 CC0 人台按原 mannequin 标识选取。保持原姿势参数、材质、造型风格和导出设置，不自动钳位；旧求解器仍保留原人台开关；已退役的 filament_optics 只保存在原产品文档和完整产品摘要中，不重新引入旧求解器。
- `legacy_input_available` 表示可取得旧求解输入，不保证任意数值、任意输入网格、生成结果或实际宿主验收。包含外部路径、需要外部人体或外部坐标解释时为 `requires_external_body`，返回明确路径诊断，不退回内置人台；相应的真实人体与调度适配仍属后续工作。其他衣类、名义棉平针、毛圈或类型化 Fabric 保持原始模型，在此 adapter 返回 `unsupported`，无 Recipe。非法文档优先报错。
- `hosts` 仅描述 **直接消费 ProductDocument 的入口**，当前 CLI、Studio、Blender、UE 均为 `not_integrated`，不是说旧 Recipe 入口失效。报告不会执行任何宿主或声称已拟合/烘焙。

依赖摘要采用 `reachin.product-compiler.dependency.v1/sha256`，先对 JSON 对象键递归排序（数组保持顺序），用锁定的 serde_json 编码紧凑 JSON，再 SHA-256 计算：scheme UTF-8、NUL、domain UTF-8、NUL、JSON bytes。输入版本、编码或依赖分组变化时升版。这不是通用 RFC 8785 跨语言承诺。

| 摘要域 | 内容／用途边界 |
| --- | --- |
| product_definition | 完整产品资产及材料、组织、工艺、松弛版型资产 ID/修订号/数据；不含穿着或场景。 |
| material_structure | 未拟合面料结构内容，不含材料/组织资产 ID、修订号；旧 IndustrialSpec 中显式的两项全局松弛长度/周长及已退役导入标记单列在完整产品中，不进入此结构摘要；其余材料及组织参数保守保留。可识别跨短袜/长袜的相同未拟合结构。 |
| wear_binding | 实例、人体、姿势、穿着状态的全部数据与标识；不读取或散列人体网格内容。 |
| scene | 场景风格、照明、人台表面效果等设置；不做材质编译。 |
| export_options | 导出设置，含贴图分辨率、LOD、拟合基准；不做输出。 |
| complete_document | 全部已校验的产品文档，包括所有上项及元数据。 |

结构摘要不同意味着相应输入域发生变化；摘要相同不是输出等价证明。尤其旧编织物烘焙受松弛尺码和实际拟合拉伸影响，OpenPBR 和附件着色受 style profile 影响，人体资产可能在相同路径被替换，导出设置也参与生成。不得把单个结构或绑定摘要用于实际资产缓存，不宣称已减少重建。真实缓存、完整输出身份、跨宿主和几何能力待后续任务。

```sh
cargo test --locked -p reachin-core --test product_compiler
cargo test --locked -p reachin-core --lib product_compiler
```

覆盖所有旧预设/冻结配方、内置人台替换、结构复用与独立域变动、非法/未支持输入。真正的旧 LOD、资产和渲染门禁保持不变。
