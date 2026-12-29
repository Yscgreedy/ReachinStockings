# CLI 命令参考（`reachin-cli`）

[返回文档索引](README.md) · [CLI 入口源码](../crates/reachin-cli/src/main.rs)

`reachin-cli` 在本分支共提供 **15 个子命令**（直接核对自 `crates/reachin-cli/src/main.rs` 中 `match args[0].as_str()` 分支，第 834-1097 行）。

| 子命令 | 用法概要 | 作用 |
| --- | --- | --- |
| `pattern-layers` | `--input <layers.json> [--png <sha256> <path>]... [--edit ... \| --copy <id> <new-id> \| --order <json-array>]... --out <new-dir>` | 编辑或重排花型图层包 |
| `single-leg` | `--wardrobe <wardrobe.json> --overrides <leg_overrides.json> --out <new-dir> [--chart-map <chart_map.json> [--chart-retained-lods]] [--dye-layers <retained-layers.json> [--dye-filter area]]` | 导出内置人台单腿资产包 |
| `regional-fit` | `--package <single-leg-dir> --input <request.json> --out <new-regional_fit.json>` | 计算单腿资产包的分区贴合回放 |
| `wear-targets` | `--package <single-leg-dir> --fit-input <regional-request.json> --input <wear-targets.json> --out <new-report.json>` | 校验穿着目标与回放报告 |
| `list-presets` | 无参数 | 列出所有内置袜样预设 |
| `material-look` | `list` / `apply --recipe <path.rsk.json> --out <new.rsk.json> [--profile <id>] [--specular-roughness <auto\|0..1>] [--specular-weight <auto\|0..1>]` | 查看或应用材质外观预设 |
| `list-accessory-kits` | 无参数 | 列出所有内置配件套件 |
| `migrate-product` | `--recipe <path.rsk.json> --namespace <id>` | 将配方迁移为 Product V1 文档 |
| `export-product` | `--document <product.json> --out <new-dir> [--external-body <path.obj\|path.glb>] [export 选项，禁用 --body/--body-axes/--body-units/--preset/--recipe/--industrial]` | 导出 Product V1 文档资产包 |
| `yarn-sample` | `--spec <spec.json> --out <dir> [--stretch <0.75..2.75>]` | 导出单纱样片检查结果 |
| `validate-industrial` | `(--spec <spec.json> \| --recipe <path.rsk.json>) [--coupon-json]` | 校验工业规格或配方参数 |
| `dynamic-experiment` | `(--spec <spec.json> [--preset <id>] \| --recipe <path.rsk.json>) --out <dir> [--region <knee\|ankle>] [--dt <sec>] [--ablation]` | 运行局部动力学实验输出 |
| `decoupled-dynamics` | `(--spec <spec.json> [--preset <id>] \| --recipe <path.rsk.json>) --out <dir> [--dt <sec>] [--max-level <0\|1\|2>]` | 运行解耦动力学多层级对比 |
| `export` | `[--industrial <spec.json>] [--preset <id> \| --recipe <path.rsk.json>] --out <dir> [--blender-knit-axis] [通用导出选项]` | 导出单个预设、配方或工业规格资产包 |
| `export-all` | `--out <dir> [通用导出选项]` | 批量导出全部内置预设资产包 |

## 通用导出选项（`export` / `export-all` / 部分适用于 `export-product`）

- `--resolution <256..=4096>`、`--normal <dx|gl>`、`--fit-basis <preview|target-neutral>`、`--style <photoreal|stylized|anime>`
- `--body <path.obj|path.glb>`、`--body-axes <y_up_positive_z|y_up_negative_z|z_up_positive_y|z_up_negative_y|auto>`、`--body-units <m|dm|cm|mm>`
- `--runs <0.0..1.0>`、`--optics-v1`、`--gltf-sheen <legacy|weighted>`、`--strict-topology`、`--display-scene [--display-camera <ex,ey,ez,tx,ty,tz>]`
- 材质覆盖：`--coat-weight`、`--specular-roughness`、`--specular-weight`、`--anisotropy`、`--axis-rotation`、`--micro-normal`、`--roughness-variation`、`--coat-roughness`（均为 `<auto|0..1>`）
- 仅 `export`：`--accessory-kit <id>` 或 `--accessories <path.rsk-acc.json>`、`--blender-knit-axis`（输出须为新目录）
