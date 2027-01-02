# CI 分级跳过、并行拆分、缓存与 Merge Queue

## 实际门禁与变更分级

`tools/ci_change_classifier.py` 在传入 `--github-output "$GITHUB_OUTPUT"` 时进入 `active` 模式，为 `cpu-asset-checks.yml`、`windows-checks.yml` 与 `blender-native.yml` 提供路径分级输出；未传 `--github-output` 时保持 `report-only` 模式，仅向 stdout 输出 JSON。

| 事件 | 分级行为 |
| --- | --- |
| `pull_request` | 按变更路径真实跳过不相关 job；未知路径、`.github/` 配置、非 Markdown `validation/` 数据、契约/schema 文件（`docs/schemas/*`、`docs/reachin-stockings-material-v1.schema.json`、`docs/tension-v1.json`）、非 Markdown `plugins/blender/` 插件源码（因 Rust crate 通过 `include_str!` 嵌入 `knit_axis.py` 等文件）、未分类 `apps/reachin-studio/` 路径、全局失效文件（`Cargo.toml`、`Cargo.lock` 等）或缺失/非法 SHA 保守回退为全量 |
| `merge_group` | 如实际触发，始终 `full_run=true`；具备可强制的合并队列时用于合并前全量回归 |
| `push`（`main`） | 始终 `full_run=true`，保持主线全量覆盖并刷新缓存 |
| `workflow_dispatch` | 仅适用于声明该手动触发器的工作流；触发时始终 `full_run=true`（Native Blender 当前未声明手动触发器） |

[ADR-001 Phase 2.2](adr/ADR-001-studio-ui-architecture.md#53-分阶段-ci-分级隔离与传递闭包约束) 允许按已证明的依赖闭包实施有限路径分流：Studio 源码/独立 manifest/lock 变更保留 Python QA、Studio Rust 与实际穿着回放；GPU 独占变更仍保留 CPU/Python、GPU 对照、Studio Rust、穿着回放与设备验收。共同上游变更保留全部受影响门禁；全局失效、契约及未知路径仍全量，`merge_group`/主线 `push` 也全量。此项是对不相关 lane 的路径级裁剪，不是将所有 PR 缩减为 Studio-only 快检、把相关重型门禁延后到主线的策略；后者仍暂缓，需先证明具有等价的强制合并前覆盖。

历史 #409 修改根 lockfile 和工作流，实际全量运行。自然 docs-only PR [#407](https://github.com/Yscgreedy/ReachinStockings/pull/407)、[#444](https://github.com/Yscgreedy/ReachinStockings/pull/444) 已验证分级路径；被显式禁用的 lane 不计为已通过的测试，各 job 耗时相加也不是整轮墙钟。其他窄范围路径按实际运行的 gate 和耗时记录，见 [#397 当前状态](https://github.com/Yscgreedy/ReachinStockings/issues/397)。

### `cpu-asset-checks.yml`（五个实际 job + 汇总门禁 `asset-tests`）

| Job | 门控输出 | 实际执行 |
| --- | --- | --- |
| `docs-and-samples` | 始终运行 | 四类冻结样本完整性、分类器单测与 `active` 分级输出 |
| `python-qa` | `cpu_python_qa` | OpenPBR 映射、Blender/Studio 对照和既有可移植光学与几何验收 |
| `rust-core-and-export` | `cpu_rust` | 七个 CPU crate Debug 测试、C/C++/Python ABI、GLB/Khronos 检查、四类袜样实跑 |
| `rust-release-receipts` | `cpu_rust` | 并行运行两项 Release 回执（`material_points`、`zone_samples`），独立缓存键 `cpu-release-receipts-v1` |
| `gpu-cpu-controls` | `cpu_gpu_cpu_tests` | GPU crate 的 CPU 对照（含资源回执计数纯测试）、WGSL 源与编译布局验证、光学参考和覆盖/分层回执 |

汇总门禁 `asset-tests`（`if: ${{ always() }}`）严格校验：`docs-and-samples` 必须 `success`；每个受控 job 在对应输出为 `'true'` 时必须 `success`，仅在输出显式为 `'false'` 时允许 `skipped`；缺失输出、意外跳过、失败或取消均失败。

### `windows-checks.yml`（分类 job + 六个 Windows job + 汇总门禁 `windows-studio-and-exports`）

| Job | 门控输出 | 实际执行 |
| --- | --- | --- |
| `classify` | 始终运行（`ubuntu-latest`） | 运行 `tools/ci_change_classifier.py --github-output "$GITHUB_OUTPUT"`，导出 `win_core`、`win_studio_rust`、`studio_ui`、`win_wear`、`win_device`、`full_run`、`tier`、`reason` |
| `windows-core-and-existing-gates` | `win_core` | 7 个核心 CPU crate（`reachin-core`、`body`、`geometry`、`textile`、`export`、`ffi`、`cli`）Windows 测试、CLI/FFI 构建、Windows DLL Python ABI 与 Unicode/空格路径导出重放；独立缓存键 `windows-checks-opt1-v2` |
| `windows-studio-rust` | `win_studio_rust` | 独立 Studio Cargo 工作区完整 Rust 测试，要求 bridge 声明、会话、内置场景、款式命令及旧版装饰派生五项原具名回执、三项 Material bridge（含守卫草稿）及三项 Accessories/Body bridge、OpenPBR 覆写、两项 Export/Frozen bridge 与六项迁移后的 controller 具名回执各通过一次；构建独立 [lib]-only 原生库并验证 `.\Launch-Studio.cmd --help`。由 Studio Rust/Cargo/`nsh.json`/`tests/**`、纯 TSX UI、`Launch-Studio.cmd` 及 6 个上游 crate（`reachin-core`、`body`、`geometry`、`textile`、`export`、`gpu`）触发；沿用 `windows-studio-rust-opt1-v2` |
| `studio-ui-typecheck` | `studio_ui` | Windows Hosted 独立运行 SHA256 固定的 NSH 0.11.1 `nsh -v check`，核验生成的 `StudioBridge` TS 声明；原 13 分钟类型检查 step 上限不变；之后运行包选择/拒绝轻量测试及实际 Windows NSH `runner`（fat LTO）打包与 EXE/app.json/bytecode/ZIP SHA256 验证，45 分钟包 step / 65 分钟 job 上限，真实主线 SHA/树及干净源码回执必须一致；成功 main push 保存独立 `typecheck-v3` 和 `windows-studio-package-runner-fat-lto-v1` 缓存；不假称 Hosted 交互窗口启动证明，退役原生二进制前另有可信 Windows 实机包启动验收 |
| `studio-ui-checks` | `studio_ui` | 与类型检查并行，等待真实穿着回放 job 的同次运行、同次尝试、同一 SHA 的完整单腿包及 CLI 报告工件（若仅重试失败 job，旧 attempt 工件不会被复用；须重跑全部 job）。只向 NSH 传入全部 Git 跟踪的 `*.test.ts` / `*.test.tsx` 文件，仍构建实际 app-linked QuickJS runner、不重复运行已在 Rust lane 执行的 Cargo 套件；不存在、格式不符、回执缺失或十二项具名 TSX（原 App/ScenePanel 五项、两项 StyleTab、两项 MaterialTab、AccessoriesTab、BodyTab 与 ExportTab 各一项）未通过均失败。`nsh -v` 将 Cargo 进度写到 stderr、版本化 JSON 留在 stdout；本 job 使用临时 Cargo 配置覆盖 NSH 生成的 Dev 第三方依赖 O3/行表调试信息，轻量离线探针确认通配依赖 O0/无调试信息且 QuickJS 等显式优化设置保持。40 分钟 job 上限不变，成功 main push 才保存 `headless-deps-o0-v3` dev 编译缓存。Studio UI 分流路径与原门禁一致；从 checkout 根目录运行 mounted TSX，校验两侧 0–4 步报告的 10 份字节完全相同、源工件哈希不变；Rust controller 的实际双侧重放与旧 mounted empty-slot 拒绝已显式迁移；两侧无载入时禁止重置、报告和快照输出，原 34 输入/10 报告工件库存验收仍保留；八项材质覆写也经挂载控件验证原生种子、调整和恢复、拒绝无效输入、未修改其他配方/穿着/相机状态；内置场景通过独立具名 mounted TSX 回执验证原生配方、会话及非法输入拒绝，包含六种静态姿态、停止/启动行走、关节微调与归零的原生状态变更，以及四种织法（手动/关联旦数、同类空操作与工业规格/草稿重置）、七种图案及三种渲染风格；Rust lane 也要求同一具名原生场景命令回归；配饰验证选择不改配方、等值跨目标/材质槽的陈旧编辑与拖拽拒绝、Native 几何键不变（非 GPU 重建实测）；BodyTab 使用已跟踪 CC0 OBJ 的 SHA256 校验副本 `local_mannequins/reachin-qa-cc0-female-lower.obj`（只在原目录不存在时建好、测试后仅删除本次副本），验证本地列表、坐标/单位草稿及应用/归零回执，不声称外部人台实际加载；ExportTab 具名测试覆盖导出配置/Optics V1 约束/预算和冻结产品 UI 控件，不声称实际弹窗写出。单机重跑该具名 mounted 测试需先在独立干净工作区同样暂存此副本 |
| `windows-static-wear-replay` | `win_wear` | 400 mm 静态穿着 CLI 与独立 [lib]-only 工作区 Studio 控制器重放（`--manifest-path apps/reachin-studio/Cargo.toml --lib controller::wear::tests::controller_replays_both_cli_fixtures`）；纯 TSX 白名单及 launcher 都保留该门禁，并为 mounted TSX 生产同次运行工件（无工件时失败）；缓存根工作区与 Studio 工作区（`windows-static-wear-replay-opt1-v3`） |
| `windows-required-device-bundle` | `win_device` | 必需 GPU 设备的 bundle、静态图、微闪光、独立高光与接触诊断；同一已编译 GPU lib 测试目标的两个具名 IBL/配饰资源回执测试（缺少设备即失败，5 分钟 step 限制），以及纯计数测试 |

汇总门禁 `windows-studio-and-exports`（`if: ${{ always() }}`）要求 `classify` 必须 `success`，六个 Windows job 仅在对应输出显式为 `'false'` 且非 `FULL_RUN=true` 时允许 `skipped`，否则必须 `success`。

**Windows 核心去重候选当前关闭。** [#479](https://github.com/Yscgreedy/ReachinStockings/pull/479) 只交付[同树 Linux 收据／Windows 精确补跑](CI_WINDOWS_CORE_CANDIDATE.md)的可选路径，默认仍按上表执行七 crate 完整套件、ABI、路径和设备等相关门禁。候选未完成自然 PR 实测，不能作为已实现的收益。

### `blender-native.yml`（分类 job + 六个 Blender/Release job + 汇总门禁 `addon`）

| Job | 门控输出 | 实际执行 |
| --- | --- | --- |
| `classify` | 始终运行（`ubuntu-latest`） | 运行 `tools/ci_change_classifier.py --github-output "$GITHUB_OUTPUT"`，导出 `blender_native`、`full_run`、`tier`、`reason` |
| `build-blender-artifacts`、`rust-release-controls`、`shard-native-rig`、`shard-optics-legacy`、`shard-single-leg-seams`、`shard-certified-stack-craft` | `blender_native` | Release 二进制构建、Rust Release 回归与 4 路 Blender 5.3 原生分片验收；纯文档 PR 或依赖闭包确认的 Studio / `reachin-gpu` 独占 PR 可跳过 |

汇总门禁 `addon`（`if: ${{ always() }}`）要求 `classify` 必须 `success`，`merge_group`/`push`（以及若将来添加 `workflow_dispatch`）强制 `FULL_RUN=true`，全部 6 个下游 job 仅在 `blender_native == 'false'` 且非 `FULL_RUN=true` 时允许 `skipped`，否则必须 `success`。

## 缓存与计时

CPU 的 pip/npm 缓存仅复用下载，仍重新创建虚拟环境并执行所有安装、版本检查和回执。Rust Debug lane（`cpu-asset-checks`）、Rust Release lane（`cpu-release-receipts-v1`）与 GPU CPU lane（`cpu-gpu-controls-v1`）各自独立缓存键；Windows 核心（`windows-checks-opt1-v2`）、独立 Studio Rust（`windows-studio-rust-opt1-v2`）、Studio UI 类型检查与 QuickJS（`windows-studio-ui-typecheck-v3` / `windows-studio-ui-headless-deps-o0-v3`，独立 runner/cache，按 NSH CLI、Rust 编译器、构建配置和 Cargo 输入分键；只在各自主线 job 成功后保存）、静态穿着双工作区（`windows-static-wear-replay-opt1-v3`）与设备包（`windows-required-device-bundle-opt1-v1`）同样分键隔离；Release、GPU CPU 与新增 Windows Cargo 缓存仅在 `main` 分支 `push` 时保存，缓存未命中时全部门禁仍执行。

独立 Studio lockfile 是单独的 Cargo 解析结果：本次分离相较旧根 lockfile 中对应的 Studio 依赖，包含 17 项 registry 版本更新及 2 项新增传递依赖；不能宣称所有依赖版本不变。原始实现提交 `6992131` 的源代码与完整 CI 已核对；两套锁文件分别通过 Cargo 维护并使用 `--locked` 验证，不要求版本逐项对齐。

## `main` Branch Protection 与 Merge Queue（平台限制与后续方案）

当前 `main` 已启用 PR、最新 base、仅 squash 和三个必需 Actions 聚合门禁（`asset-tests`、`windows-studio-and-exports`、`addon`）；不使用 bypass。当前公开仓库由个人账号 `Yscgreedy` 所有，按 [GitHub Merge Queue 官方资格](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue#who-can-use-this-feature) 不支持原生 Merge Queue。现阶段保留基于最新合并树的独立审查及全部实际启用的相关门禁，不把主线 push 全绿当作合并前完整覆盖；广泛的 PR 快检与重型门禁后移仍不启用。以下为将来具备平台资格时的配置方案（不是已启用状态）：

1. 打开 **Settings → Branches → Branch protection rules**，编辑或新建匹配 `main` 的规则。
2. 勾选 **Require a pull request before merging**。
3. 勾选 **Require status checks to pass before merging**，并添加汇总状态检查：
   - `asset-tests`
   - `windows-studio-and-exports`
   - `addon`（如已配置 Blender 原生必选检查）
4. 若仓库具备资格，勾选 **Require merge queue**（GitHub 自动以 `merge_group` 事件触发完整回归；合并前将运行全量 7 核心 crate 与独立 Studio Windows 测试、Debug/Release CPU 检查、全部必需设备检查与 Blender 验收）。当前个人仓库不得把此步骤视为可用。
5. 保存规则。

> [!IMPORTANT]
> 在对 `main` 正式强制启用 Merge Queue 前，还需为 6 个专用工作流（`calibration-design.yml`、`guarded-dynamics.yml`、`decoupled-dynamics.yml`、`wrinkle-handoff.yml`、`joint-lod.yml`、`craft-regions.yml`）补齐 `merge_group` 覆盖（尤其是 `craft-regions.yml`，当前仅在 `pull_request` 触发、不在 `push` 触发）。

## 主线轻量化影子验证（只报告，不跳过）

`main-ci-shadow.yml` 独立于既有门禁。正常 `main` push 在 Actions job summary 显示候选；只为观察器改动增加 Python fixture 检查。[已审 live profile](MAIN_CI_SHADOW_REBASELINE.md) 与默认关闭的 Windows 候选不是启用主线跳测。没有 `GITHUB_OUTPUT` 作业路由、写权限、私有 Runner、缓存写入、PR artifact 转移或执行。主线 PR/合并/发布门禁和缓存策略保持不变。

- 仅接纳当前规则集保护下、单父提交、签名有效的同仓 owner squash；必须有唯一对应已合并 PR。旧基线、批量 push、重试/多次运行、接口缺失、重命名/删除、CI/依赖/工具链变更保留全量。
- 从 GitHub API 核对已审工作流 blob、工作流 ID、分级后的应跑 job、适用专项运行和 Actions CheckRun 来源。将实际固定版本 checkout **步骤日志**（不是 PR 自报 artifact、分支名、Actions 的 PR head SHA 或合并后 PR 字段）中的候选 SHA 与 PR ref 核对，再在 Git 服务验证有序父提交及树完全匹配。任何不一致都只报告 `keep-full`；不影响原 CI。
- 候选限已证实实际执行的重复 CPU/Windows 测试工作。分级未执行的作业不等于验收，也不计收益。保留主线 smoke、GPU 设备、专项、Blender 同运行产物链、发布及必要可信缓存构建。数字是 PR 候选 job 秒数总和，含 PR 缓存恢复等开销，不能当作主线墙钟、可节省或可计费时长。默认分支保护的 bypass actors 若只读 API 不可见，会明确标注，不作为后续切换的合规证明。
- PR详情单独固定 REST `2022-11-28`：实测 `2026-03-10` 的 PR 详情不含 `merge_commit_sha`，已合并 PR 的精确 squash SHA 仍须核对，不能用 PR head 或默认值代替。单步日志继续使用新版 API。读取失败只记录固定阶段、故障类别及适用的 HTTP 状态，不记录响应正文、凭证、URL 或原始日志。
- 手动重放无输入且仅能从 `main` 运行，读取固定历史 #411 的实际回执，不检出或执行历史代码。报告带 `sample: historical-pr-411`，不能代替未来自然合并的现场证据，也不代表主线节省。
- 固定策略快照在 `tools/ci_main_shadow_policy.json`。工作流、共享 action 或分类器变化会自动保留全量，修改策略需另行复审。先观察自然 PR 的主线影子报告并对照实际作业和缓存，再单独评审任何真正跳过的改动；届时还需保持定期全量和发布回归。

API 依据：[合并提交关联 PR](https://docs.github.com/en/rest/commits/commits#list-pull-requests-associated-with-a-commit)、[尝试的作业与单步日志](https://docs.github.com/en/rest/actions/workflow-jobs#download-step-logs-for-a-workflow-run-job)、[规则可见性与配置](https://docs.github.com/en/rest/repos/rules#get-a-repository-ruleset)。

## 本地复查

```sh
python3 -m unittest discover -s tools -p test_ci_change_classifier.py -v
python3 -m unittest discover -s tools -p test_ci_main_shadow.py -v
python3 tools/check_hosiery_samples.py
python3 tools/check_openpbr_mapping_catalog.py
```
