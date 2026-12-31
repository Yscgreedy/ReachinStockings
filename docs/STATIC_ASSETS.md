# Rust 静态资产接口

[实现](../crates/reachin-export/src/static_assets.rs) · [无文件测试](../crates/reachin-export/tests/all/static_assets.rs) · [资产契约 V1](../validation/asset-v1/README.md)

`reachin_export::generate_static_assets` 在当前进程内完成绑定姿势的生成和烘焙。只需 Rust CPU 依赖，不启动 Studio，不读取人体文件，也不编码 GLB 或 PNG。此接口返回 Rust 所有权类型，跨语言生命周期由 [reachin-ffi](C_ABI.md)（[#63](https://github.com/Yscgreedy/ReachinStockings/issues/63)）处理。

## 输入

```rust
use reachin_core::{BodyInputOrientation, BodyInputUnits, ExternalBodyInput, Recipe};
use reachin_export::{StaticAssets, StaticBody, generate_static_assets};

fn build(mut recipe: Recipe, positions: &[[f32; 3]], indices: &[u32])
    -> Result<StaticAssets, String>
{
    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: BodyInputUnits::M,
    });
    generate_static_assets(&recipe, StaticBody::Mesh { positions, indices })
}
```

- `StaticBody::Mesh` 接收同一空间的右手系顶点和从零开始的三角形索引。此输入优先于配方路径，能满足 `body_mesh_required`。已知源轴向和单位时一起指定 `body_input`，省略时沿用人体导入器的自动推断。宿主处理对象变换、手性及绕序。空网格、非有限坐标、不完整三角形或越界索引返回错误。
- `StaticBody::Bundled` 使用 `recipe.pose.mannequin` 选中的内嵌 CC0 人台。含外部路径、要求外部人台或指定外部坐标设置时拒绝回退。
- 两条路径沿用原有版型和拟合约定。对未配对压痕的人体可设 `recipe.export.fit_basis = ExportFitBasis::TargetNeutral`。这会在临时配方上取消大腿压痕，保留设计配方。人体识别仍假设适合当前算法的下半身网格，原角色的骨架、权重和姿态由宿主保留。

## 读取结果

| 字段 | 使用约定 |
| --- | --- |
| `lods[i].mesh()` | 请求的渲染网格，按 LOD0、1、2 排序。关闭 `export_lods` 时只有 LOD0。切线域拆点后的索引与工程 GLB 对应。核心为米、Y 向上，UV 保留左下原点。对照 GLB 时 V 取 1−V。 |
| `lods[i].topology`、`topology_warnings` | 查看焊接诊断。启用 `require_style_topology` 后不匹配即失败。 |
| `lods[i].has_tangents()`、`tangent_warnings` | 外部网格遇到允许降级的退化 UV 时返回 false。此时不要把顶点内的占位切线当作有效 MikkTSpace 基底。 |
| `assets`、`reference` | 原始几何、附件、人台、可选接触和松弛态参考。接触数组对应拆点前的 LOD0，不直接索引拆点后的顶点。 |
| `skeleton`、`alignment` | 参考骨架与对齐信息。使用 `normalization.canonical_from_positions()` 得到从输入位置到核心空间的矩阵，逆变换可将成品放回源空间。 |
| `pbr`、`accessory_materials` | 丝袜 OpenPBR 和按各级附件顺序排列的材质。 |
| `textures`、`optical_footprint` | 未编码贴图，法线遵循配方的独立贴图约定。开启 [Optics V1](OPTICS_V1.md) 时另有线性 RGB8 数据。拉伸已参与烘焙。 |

## 路径与复跑

[文件导出](../crates/reachin-export/src/lib.rs)加载人体并检查展示相机后，调用同一 CPU 编译流程，再负责编码、展示姿态和写盘。[Studio 导出](../apps/reachin-studio/src/ui/ctx.rs)（以及 `controller/body_export.rs`、`bridge/dialogs.rs`）也走该路径。[实时预览](../crates/reachin-gpu/src/renderer/resources.rs)仍直接调用 `generate_stocking_assets_for_body`，随后使用 GPU 着色，避免每次交互都烘焙整套纹理。静态接口不包含灯光、相机或动画缓存。

```sh
cargo test --locked -p reachin-export --test all static_assets::
cargo tree --locked -p reachin-export -e normal
```

测试在编译时嵌入 #60 的配方和期望值，在内存中比较 LOD0 的索引校验、拓扑、十个角点、OpenPBR 参数和光学纹素。另测显式厘米输入、外部路径隔离、严格拓扑及非法输入。实际文件包对照沿用[冻结样本复跑命令](../validation/asset-v1/README.md)。

关联扩展契约：[跨 LOD 宿主骨骼与形变传递（#220）](RIG_TRANSFER.md) · [多件跨宿主清单与事务合同（#221）](MULTI_ITEM_CONTRACT.md)。
