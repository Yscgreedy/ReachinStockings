# CI 分级跳过、并行拆分、缓存与 Merge Queue

## 实际门禁与变更分级

`tools/ci_change_classifier.py` 在传入 `--github-output "$GITHUB_OUTPUT"` 时进入 `active` 模式，为 `cpu-asset-checks.yml` 与 `windows-checks.yml` 提供路径分级输出；未传 `--github-output` 时保持 `report-only` 模式，仅向 stdout 输出 JSON。

| 事件 | 分级行为 |
| --- | --- |
| `pull_request` | 按变更路径真实跳过不相关 job；未知路径、`.github/` 配置、非 Markdown `validation/` 数据、契约/schema 文件（`docs/schemas/*`、`docs/reachin-stockings-material-v1.schema.json`、`docs/tension-v1.json`）、非 Markdown `plugins/blender/` 插件源码（因 Rust crate 通过 `include_str!` 嵌入 `knit_axis.py` 等文件）、全局失效文件（`Cargo.toml`、`Cargo.lock` 等）或缺失/非法 SHA 保守回退为全量 |
| `merge_group` | 始终 `full_run=true`，确保合入 `main` 前跑通完整回归 |
| `push`（`main`） | 始终 `full_run=true`，保持主线全量覆盖并刷新缓存 |
| `workflow_dispatch` | 始终 `full_run=true` |

> 说明：`blender-native.yml` 的分类器接入将在 `#396` 合入后单独跟进。

### `cpu-asset-checks.yml`（五个实际 job + 汇总门禁 `asset-tests`）

| Job | 门控输出 | 实际执行 |
| --- | --- | --- |
| `docs-and-samples` | 始终运行 | 四类冻结样本完整性、分类器单测与 `active` 分级输出 |
| `python-qa` | `cpu_python_qa` | OpenPBR 映射、Blender/Studio 对照和既有可移植光学与几何验收 |
| `rust-core-and-export` | `cpu_rust` | 七个 CPU crate Debug 测试、C/C++/Python ABI、GLB/Khronos 检查、四类袜样实跑 |
| `rust-release-receipts` | `cpu_rust` | 并行运行两项 Release 回执（`material_points`、`zone_samples`），独立缓存键 `cpu-release-receipts-v1` |
| `gpu-cpu-controls` | `cpu_gpu_cpu_tests` | GPU crate 的 CPU 对照、WGSL 源与编译布局验证、光学参考和覆盖/分层回执 |

汇总门禁 `asset-tests`（`if: ${{ always() }}`）严格校验：`docs-and-samples` 必须 `success`；每个受控 job 在对应输出为 `'true'` 时必须 `success`，仅在输出显式为 `'false'` 时允许 `skipped`；缺失输出、意外跳过、失败或取消均失败。

### `windows-checks.yml`（分类 job + 三个 Windows job + 汇总门禁 `windows-studio-and-exports`）

| Job | 门控输出 | PR 快检 vs 全量 |
| --- | --- | --- |
| `classify` | 始终运行（`ubuntu-latest`） | 运行 `tools/ci_change_classifier.py --github-output "$GITHUB_OUTPUT"` |
| `windows-core-and-existing-gates` | `win_core` | 在 GitHub Ruleset + Merge Queue 正式启用并验证不可绕过前，所有触发事件（含 `pull_request`、`merge_group`、`push`、`workflow_dispatch`）均保留完整 8 crate Windows 测试、构建、Windows DLL Python ABI、`Launch-Studio.cmd --help` 与 Unicode/空格路径导出重放；待 Merge Queue 强制生效后再将 `pull_request` 缩减为仅跑 `reachin-studio` 单测 |
| `windows-static-wear-replay` | `win_wear` | 400 mm 静态穿着 CLI 与 Studio 控制器重放 |
| `windows-required-device-bundle` | `win_device` | 必需 GPU 设备的 bundle、静态图、微闪光、独立高光与接触诊断 |

汇总门禁 `windows-studio-and-exports`（`if: ${{ always() }}`）要求 `classify` 必须 `success`，三个 Windows job 仅在对应输出显式为 `'false'` 时允许 `skipped`，否则必须 `success`。

## 缓存与计时

CPU 的 pip/npm 缓存仅复用下载，仍重新创建虚拟环境并执行所有安装、版本检查和回执。Rust Debug lane（`cpu-asset-checks`）、Rust Release lane（`cpu-release-receipts-v1`）与 GPU CPU lane（`cpu-gpu-controls-v1`）各自独立缓存键；Release 与 GPU CPU 缓存仅在 `main` 分支 `push` 时保存，缓存未命中时全部门禁仍执行。

## 启用 `main` Branch Protection 与 Merge Queue

仓库管理员可在 GitHub 设置中按以下步骤启用合并队列保护：

1. 打开 **Settings → Branches → Branch protection rules**，编辑或新建匹配 `main` 的规则。
2. 勾选 **Require a pull request before merging**。
3. 勾选 **Require status checks to pass before merging**，并添加汇总状态检查：
   - `asset-tests`
   - `windows-studio-and-exports`
   - `addon`（如已配置 Blender 原生必选检查）
4. 勾选 **Require merge queue**（GitHub 自动以 `merge_group` 事件触发完整回归；合并前将运行全量 8 crate Windows 测试、Debug/Release CPU 检查与全部必需设备检查）。
5. 保存规则。

> [!IMPORTANT]
> 在对 `main` 正式强制启用 Merge Queue 前，还需为 6 个专用工作流（`calibration-design.yml`、`guarded-dynamics.yml`、`decoupled-dynamics.yml`、`wrinkle-handoff.yml`、`joint-lod.yml`、`craft-regions.yml`）补齐 `merge_group` 覆盖（尤其是 `craft-regions.yml`，当前仅在 `pull_request` 触发、不在 `push` 触发）。

## 本地复查

```sh
python3 -m unittest discover -s tools -p test_ci_change_classifier.py -v
python3 tools/check_hosiery_samples.py
python3 tools/check_openpbr_mapping_catalog.py
```
