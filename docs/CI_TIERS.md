# CI 分级跳过、并行拆分、缓存与 Merge Queue

## 实际门禁与变更分级

`tools/ci_change_classifier.py` 在传入 `--github-output "$GITHUB_OUTPUT"` 时进入 `active` 模式，为 `cpu-asset-checks.yml`、`windows-checks.yml` 与 `blender-native.yml` 提供路径分级输出；未传 `--github-output` 时保持 `report-only` 模式，仅向 stdout 输出 JSON。

| 事件 | 分级行为 |
| --- | --- |
| `pull_request` | 按变更路径真实跳过不相关 job；未知路径、`.github/` 配置、非 Markdown `validation/` 数据、契约/schema 文件（`docs/schemas/*`、`docs/reachin-stockings-material-v1.schema.json`、`docs/tension-v1.json`）、非 Markdown `plugins/blender/` 插件源码（因 Rust crate 通过 `include_str!` 嵌入 `knit_axis.py` 等文件）、未分类 `apps/reachin-studio/` 路径、全局失效文件（`Cargo.toml`、`Cargo.lock` 等）或缺失/非法 SHA 保守回退为全量 |
| `merge_group` | 始终 `full_run=true`，确保合入 `main` 前跑通完整回归 |
| `push`（`main`） | 始终 `full_run=true`，保持主线全量覆盖并刷新缓存 |
| `workflow_dispatch` | 始终 `full_run=true` |

### `cpu-asset-checks.yml`（五个实际 job + 汇总门禁 `asset-tests`）

| Job | 门控输出 | 实际执行 |
| --- | --- | --- |
| `docs-and-samples` | 始终运行 | 四类冻结样本完整性、分类器单测与 `active` 分级输出 |
| `python-qa` | `cpu_python_qa` | OpenPBR 映射、Blender/Studio 对照和既有可移植光学与几何验收 |
| `rust-core-and-export` | `cpu_rust` | 七个 CPU crate Debug 测试、C/C++/Python ABI、GLB/Khronos 检查、四类袜样实跑 |
| `rust-release-receipts` | `cpu_rust` | 并行运行两项 Release 回执（`material_points`、`zone_samples`），独立缓存键 `cpu-release-receipts-v1` |
| `gpu-cpu-controls` | `cpu_gpu_cpu_tests` | GPU crate 的 CPU 对照、WGSL 源与编译布局验证、光学参考和覆盖/分层回执 |

汇总门禁 `asset-tests`（`if: ${{ always() }}`）严格校验：`docs-and-samples` 必须 `success`；每个受控 job 在对应输出为 `'true'` 时必须 `success`，仅在输出显式为 `'false'` 时允许 `skipped`；缺失输出、意外跳过、失败或取消均失败。

### `windows-checks.yml`（分类 job + 四个 Windows job + 汇总门禁 `windows-studio-and-exports`）

| Job | 门控输出 | 实际执行 |
| --- | --- | --- |
| `classify` | 始终运行（`ubuntu-latest`） | 运行 `tools/ci_change_classifier.py --github-output "$GITHUB_OUTPUT"`，导出 `win_core`、`win_studio_rust`、`win_wear`、`win_device`、`full_run`、`tier`、`reason` |
| `windows-core-and-existing-gates` | `win_core` | 7 个核心 CPU crate（`reachin-core`、`body`、`geometry`、`textile`、`export`、`ffi`、`cli`）Windows 测试、CLI/FFI 构建、Windows DLL Python ABI 与 Unicode/空格路径导出重放；独立缓存键 `windows-checks-opt1-v2` |
| `windows-studio-rust` | `win_studio_rust` | 独立 Studio Cargo 工作区（`--manifest-path apps/reachin-studio/Cargo.toml`）Rust 单测、构建与 `.\Launch-Studio.cmd --help`；由 `apps/reachin-studio/{src/**,Cargo.toml,Cargo.lock}`、`Launch-Studio.cmd` 及全部 6 个上游传递 crate（`reachin-core`、`body`、`geometry`、`textile`、`export`、`gpu`）触发；独立缓存键 `windows-studio-rust-opt1-v1` |
| `windows-static-wear-replay` | `win_wear` | 400 mm 静态穿着 CLI 与独立工作区 Studio 控制器重放（`--manifest-path apps/reachin-studio/Cargo.toml`）；缓存根工作区与 Studio 工作区（`windows-static-wear-replay-opt1-v2`） |
| `windows-required-device-bundle` | `win_device` | 必需 GPU 设备的 bundle、静态图、微闪光、独立高光与接触诊断 |

汇总门禁 `windows-studio-and-exports`（`if: ${{ always() }}`）要求 `classify` 必须 `success`，四个 Windows job 仅在对应输出显式为 `'false'` 且非 `FULL_RUN=true` 时允许 `skipped`，否则必须 `success`。

### `blender-native.yml`（分类 job + 六个 Blender/Release job + 汇总门禁 `addon`）

| Job | 门控输出 | 实际执行 |
| --- | --- | --- |
| `classify` | 始终运行（`ubuntu-latest`） | 运行 `tools/ci_change_classifier.py --github-output "$GITHUB_OUTPUT"`，导出 `blender_native`、`full_run`、`tier`、`reason` |
| `build-blender-artifacts`、`rust-release-controls`、`shard-native-rig`、`shard-optics-legacy`、`shard-single-leg-seams`、`shard-certified-stack-craft` | `blender_native` | Release 二进制构建、Rust Release 回归与 4 路 Blender 5.3 原生分片验收；Studio 或 `reachin-gpu` 独占 PR 可跳过 |

汇总门禁 `addon`（`if: ${{ always() }}`）要求 `classify` 必须 `success`，`merge_group`/`push`/`workflow_dispatch` 强制 `FULL_RUN=true`，全部 6 个下游 job 仅在 `blender_native == 'false'` 且非 `FULL_RUN=true` 时允许 `skipped`，否则必须 `success`。

## 缓存与计时

CPU 的 pip/npm 缓存仅复用下载，仍重新创建虚拟环境并执行所有安装、版本检查和回执。Rust Debug lane（`cpu-asset-checks`）、Rust Release lane（`cpu-release-receipts-v1`）与 GPU CPU lane（`cpu-gpu-controls-v1`）各自独立缓存键；Windows 核心（`windows-checks-opt1-v2`）、独立 Studio（`windows-studio-rust-opt1-v1`）、静态穿着双工作区（`windows-static-wear-replay-opt1-v2`）与设备包（`windows-required-device-bundle-opt1-v1`）同样分键隔离；Release、GPU CPU 与新增 Windows 缓存仅在 `main` 分支 `push` 时保存，缓存未命中时全部门禁仍执行。

## 启用 `main` Branch Protection 与 Merge Queue

仓库管理员可在 GitHub 设置中按以下步骤启用合并队列保护：

1. 打开 **Settings → Branches → Branch protection rules**，编辑或新建匹配 `main` 的规则。
2. 勾选 **Require a pull request before merging**。
3. 勾选 **Require status checks to pass before merging**，并添加汇总状态检查：
   - `asset-tests`
   - `windows-studio-and-exports`
   - `addon`（如已配置 Blender 原生必选检查）
4. 勾选 **Require merge queue**（GitHub 自动以 `merge_group` 事件触发完整回归；合并前将运行全量 7 核心 crate 与独立 Studio Windows 测试、Debug/Release CPU 检查、全部必需设备检查与 Blender 验收）。
5. 保存规则。

> [!IMPORTANT]
> 在对 `main` 正式强制启用 Merge Queue 前，还需为 6 个专用工作流（`calibration-design.yml`、`guarded-dynamics.yml`、`decoupled-dynamics.yml`、`wrinkle-handoff.yml`、`joint-lod.yml`、`craft-regions.yml`）补齐 `merge_group` 覆盖（尤其是 `craft-regions.yml`，当前仅在 `pull_request` 触发、不在 `push` 触发）。

## 本地复查

```sh
python3 -m unittest discover -s tools -p test_ci_change_classifier.py -v
python3 tools/check_hosiery_samples.py
python3 tools/check_openpbr_mapping_catalog.py
```
