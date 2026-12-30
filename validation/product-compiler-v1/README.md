# 产品编译诊断 V1 · #205（旧求解器输入适配）

`reachin_core::product_compiler` 是可选 Rust 入口。它先调用已冻结的 [ProductDocument V1](../product-v1/README.md) 校验，再交付原样的旧 Recipe 或明确的未支持原因；独立的旧 Recipe、CLI、Studio 或 FFI/宿主路径不变。Rust adapter 不读取外部人体、不生成网格或渲染、不声称已经实现缓存。新增独立 CLI 入口将可支持的 ProductDocument 交付原有静态资产导出器。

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
- `legacy_input_available` 表示可取得旧求解输入，不保证任意数值、任意输入网格、生成结果或实际宿主验收。包含外部路径、需要外部人体或外部坐标解释时为 `requires_external_body`，返回明确路径诊断，不退回内置人台；CLI 可显式补充外部网格，见下文。其他衣类、名义棉平针、毛圈或类型化 Fabric 保持原始模型，在此 adapter 返回 `unsupported`，无 Recipe。非法文档优先报错。
- `hosts` 仅描述 **直接消费 ProductDocument 的入口**，CLI 的 `cli_product_document` 与 `solver_input` 一致：可取旧求解输入、未支持或需外部人体。Studio、Blender、UE 仍为 `not_integrated`，不是说旧 Recipe 入口失效；Rust compiler 报告本身不会执行任何宿主或声称已拟合/烘焙。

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
cargo test --locked -p reachin-core --test all product_compiler::
cargo test --locked -p reachin-core --lib product_compiler
```

覆盖所有旧预设/冻结配方、内置人台替换、结构复用与独立域变动、非法/未支持输入。真正的旧 LOD、资产和渲染门禁保持不变。

## 直接 CLI 生产入口

在已有父目录的前提下，先由调用方指定稳定命名空间，将旧配方迁移到新文档，或直接使用合法的现有 V1 文档。迁移命令只向 stdout 写 JSON，不修改源配方或打开输出文件；重定向时请选用新文件。

```sh
cargo build --locked --release -p reachin-cli
target/release/reachin-cli migrate-product --recipe validation/asset-v1/black.rsk.json --namespace catalog/black > product.v1.json
target/release/reachin-cli export-product --document product.v1.json --out product-package > product-export-report.v1.json
```

- 支持的输入是已校验的旧 Stocking 资源组合，人体可以是三种内置 CC0 人台之一，也可按下文显式绑定外部网格。类型化 Fabric、标称棉袜/毛圈袜和其他衣类仍会被拒绝。不存在隐式预设。
- 与既有 `export` 复用同一公共参数解析、覆盖、`Recipe::sanitize()`、显示镜头和导出器；除 `--body`、`--body-axes`、`--body-units` 外可使用原有公共导出选项。不可指定 `--preset`、`--recipe` 或 `--industrial` 替换已校验文档，不能重复选项或同时指定两种配饰来源。正常化和命令行覆盖只作用于本次旧 Recipe，不写回产品、尺寸、人体身份或引用。旧导出命令不变。
- `--out` 必须是不存在的新目录，父目录须已存在；不会复用现有目录（即使为空）、文件或符号链接。输入检查和不支持的分支在预留输出目录之前完成；预留后若求解或文件写出失败，退出非零并保留可能不完整的新目录供诊断，而不会删除或覆盖已有目录。
- 成功时 stdout 是 `report_version: 1, status: "exported"` 的 JSON，`compiler_input` 记录**原始文档**的能力、诊断和依赖摘要，`effective_recipe_changed` 记录旧 CLI 正常化/覆盖是否改变输入 Recipe，`effective_recipe` 指向包内实际的 `recipe.rsk.json`。记录启用展示场景时的实际镜头、实际文件数、LOD 统计及警告；错误文字和拓扑/切线警告走 stderr。报告和文档放在资产包外，不会改变普通资产包的文件列表或内容。有效但未支持的文档返回非零并输出 `status: "unsupported"` 的能力报告，没有有效 Recipe 或资产回执；非法输入直接报错。
- `compiler_input` 摘要不是输出指纹：覆盖、镜头以及正常化后的实际 Recipe 不在原文档摘要内。没有实际资产缓存、真实物理标定、ProductDocument 原生插件或新面料求解器的承诺。Blender 接收的仍是原有工程 GLB/材质包。

### 为穿着实例绑定外部人体（#168）

已有外部人体资产包的 `recipe.rsk.json` 会保留 `body_mesh_required: true`。可迁移该文件并重新指定人体，产品定义和穿着实例引用保持原样。

```sh
target/release/reachin-cli migrate-product --recipe external-package/recipe.rsk.json --namespace catalog/external > external.product.json
target/release/reachin-cli export-product --document external.product.json --external-body body.obj --out rebound-package > rebound-report.json
```

- 仅当原文档的 `solver_input` 为 `requires_external_body` 时允许绑定。此时 `body.data` 声明了 `mesh_required`、`mesh_path` 或 `input`。省略参数维持原有未支持回执，文档中的路径不会自动打开。内置人台不能通过该参数替换。
- 接受 OBJ 或 GLB 文件，按当前工作目录解释相对路径。若文档已有非空值的 `mesh_path`，命令行路径字符串须完全一致。坐标轴和单位沿用文档的 `input`，缺省时使用原自动识别。文件检查和网格解析在预留目录前完成。
- 成功时 `route` 为 `legacy_recipe_external_body`。原始 `compiler_input` 仍报告需要外部人体。`external_body_sha256` 是本次实际解析的文件字节摘要，不含坐标解释和求解参数，不能单独作为缓存键。`effective_recipe_changed` 比较绑定及覆盖后的求解输入与原配方。包内快照沿用旧导出器的隐私处理，清除本机路径并设置 `body_mesh_required`。再次导出须重新提供网格。

```sh
cargo test --locked -p reachin-cli --test all product_commands::
python3 -m unittest discover -s tools -p test_check_product_export.py
```

托管 CPU/Windows 全量 CLI 测试执行冻结 #60 旧配方与迁移文档的真实导出，比较完整 20 个文件的字节；另实际导出其余两种内置人台，检查 manifest 绑定，并对公共覆盖/正常化/镜头执行真实旧 CLI 对照。负例覆盖非法/未支持文档、引用错误、绕过、现有目录/文件/符号链接、只读迁移及错误输入。Native Blender 5.3 门禁对独立释放版 CLI 的两个包执行严格文件名集合和逐文件字节比较，然后在 ProductDocument 生成的旧格式包上**保留并执行**原有 native GLB 贴合、微法线、方向和颜色等检查。这些是共享静态资产的工程交付验收，不是新面料仿真或跨宿主视觉标定。
