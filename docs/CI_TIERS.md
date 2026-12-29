# CI 分层跳过与缓存策略

本文档说明 ReachinStockings GitHub Actions 的分层触发矩阵、依赖推导依据、缓存配置与回退原则。分类器实现位于 [`tools/ci_change_classifier.py`](../tools/ci_change_classifier.py)，单元测试位于 [`tools/test_ci_change_classifier.py`](../tools/test_ci_change_classifier.py)。

## 设计原则

1. **保守回退（Fail-closed）**：当 `workflow_dispatch` 手动触发、缺少 base SHA、base SHA 为全零、`git diff` 失败、命中 `Cargo.toml`/`Cargo.lock`/`tools/ci_change_classifier.py` 或出现未分类路径时，一律回退为 `full_run=true`（Tier 3）。
2. **门禁作业常驻绿灯**：`cpu-asset-checks.yml` 的 `asset-tests` 与 `windows-checks.yml` 的 `windows-studio-and-exports` 作为 fan-in 门禁作业，仅在所有被 `changes` 标记为必需的子作业均 `success`、且非必需子作业为 `skipped` 或 `success` 时通过。若未来在 `main` 上启用分支保护，这些作业名可直接作为必需检查上下文。
3. **依赖 DAG 严格校验**：所有跨 crate 跳过规则均基于当前工作区各 `Cargo.toml` 的直接与传递依赖关系推导，不凭猜测省略检查。

## 工作区依赖 DAG（摘要）

- `reachin-core`：无内部依赖
- `reachin-body`：`core`
- `reachin-textile`：`core`
- `reachin-geometry`：`core`, `body`（dev: `textile`）
- `reachin-export`：`core`, `body`, `geometry`, `textile`
- `reachin-cli`：`core`, `textile`, `export`（传递：`body`, `geometry`）
- `reachin-ffi`：`core`, `geometry`, `textile`, `export`（dev: `body`）
- `reachin-gpu`：`core`, `body`, `geometry`, `textile`
- `reachin-studio`：`core`, `export`, `gpu`（传递：`body`, `geometry`, `textile`）

## 分层矩阵

| 层级 | 典型变更路径 | `cpu-asset-checks.yml` | `windows-checks.yml` | `blender-native.yml` |
| --- | --- | --- | --- | --- |
| **Tier 0**（纯文档） | `docs/**`（不含 `docs/schemas/**`、`docs/reachin-stockings-material-v1.schema.json`、`docs/tension-v1.json`）、根目录 `*.md`、`AGENTS.md`、`validation/**/*.md`、`plugins/**/README.md`、`plugins/**/docs/**`、`ci/**/README.md`、`tools/README.md` | 仅运行 `docs-and-samples`（`check_hosiery_samples.py`、`check_openpbr_mapping_catalog.py`、分类器单测）；跳过 Python QA、Rust 与 GPU CPU 检查 | 跳过全部 3 台 Windows runner；`windows-studio-and-exports` 校验后直接通过 | 跳过 `addon` runner |
| **Tier 1**（非 Rust QA / 插件 / Schema / 验证数据） | `tools/**`、`plugins/unreal/**`、`plugins/blender/**`、`ci/blender/**`、`Launch-Studio.cmd`、`validation/**`、`docs/schemas/**`、`docs/tension-v1.json` | 始终运行 `docs-and-samples` + `python-qa`；仅在命中合同/样本工具、`validation/asset-v1\|hosiery-v1\|hosiery-runner-v1/` 或 schema 时运行 Rust | 仅在命中 `Launch-Studio.cmd`、`validation/**`、schema 时触发（`Launch-Studio.cmd` 仅跑 `core`） | 仅在命中 `plugins/blender/**`、`ci/blender/**`、Blender 相关 `tools/`、`validation/**` 或 schema 时运行 |
| **Tier 2**（单 crate Rust） | `crates/reachin-core\|body\|geometry\|textile\|export\|cli\|ffi/**` | 运行 `docs-and-samples` + `python-qa` + `rust-core-and-export`；`gpu-cpu-controls` 仅对 `core/body/geometry/textile/gpu` 运行 | 按 DAG 独立门控：`ffi` 仅跑 `core`；`export`/`cli` 跑 `core` + `wear`（跳过 `device`）；`core/body/geometry/textile` 跑全部 3 个 | 全部 7 个 CPU/FFI/CLI crate 均运行 |
| **Tier 3**（GPU / Studio / 全局触发 / 回退） | `crates/reachin-gpu/**`、`apps/reachin-studio/**`、`Cargo.toml`、`Cargo.lock`、工作流本身、`tools/ci_change_classifier.py`、`workflow_dispatch`、未知路径 | `gpu` 触发全部；`studio` 仅跑 `docs-and-samples` + `python-qa`；全局/回退跑全部 | `gpu` 跑全部 3 个；`studio` 跑 `core` + `wear`（跳过 `device`）；全局/回退跑全部 3 个 | `gpu` 与 `studio` 单独修改时跳过；全局/回退跑全部 |

## 缓存与并发优化

- `cpu-asset-checks.yml`：将原单一串行作业拆分为 `docs-and-samples`、`python-qa`、`rust-core-and-export`、`gpu-cpu-controls` 并行作业，并用 `actions/cache@v4` 缓存 pip wheels 与 `gltf-validator` npm 包；`reachin-textile` 的 `optics::bundle` / `optics::layers` 回执校验紧随 7-crate 测试在同一 runner 复用已编译二进制，避免重复编译。
- `craft-regions.yml` 与 `joint-lod.yml`：补齐 `concurrency`（非 `main` 分支取消旧运行）、`workflow_dispatch` 与 `Swatinem/rust-cache`。
- 路径过滤工作流（`guarded-dynamics.yml`、`calibration-design.yml`、`wrinkle-handoff.yml`、`decoupled-dynamics.yml`、`joint-lod.yml`）：移除未读取的文档触发项，并排除不会被该工作流执行的跨 crate 集成测试目录与 `*.md`。

## 预计 runner 分钟数收益

基于当前基线耗时（`cpu-asset-checks` ~6m18s、`windows-checks` ~22m runner-min / ~10m 墙钟、`blender-native` ~9m12s，合计 ~37m runner-min）：

- **Tier 0（纯文档 PR）**：从 ~37 runner-min 降至 ~1–2 runner-min（节省 ~95%）。
- **纯 `plugins/unreal/**` 或无关 `tools/**` PR**：跳过全部 Windows 与 Blender runner（节省 ~31+ runner-min）。
- **纯 `crates/reachin-ffi/**` PR**：跳过 `windows-static-wear-replay`、`windows-required-device-bundle` 与 `gpu-cpu-controls`。
- **纯 `crates/reachin-gpu/**` 或 `apps/reachin-studio/**` PR**：跳过 `blender-native`（节省 ~9m12s）；纯 `studio` 额外跳过 `windows-required-device-bundle` 与 CPU Rust/GPU 检查。

以上为基于基线作业时长的估算，实际收益以合入后 GitHub Actions 运行记录为准。

## 本地校验命令

```sh
python3 -m unittest discover -s tools -p test_ci_change_classifier.py -v
python3 tools/check_hosiery_samples.py
python3 tools/check_openpbr_mapping_catalog.py
```
