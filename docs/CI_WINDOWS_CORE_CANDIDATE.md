# Windows 核心重复执行候选（#397，默认关闭）

## 实测基线与范围

#469 的同一实际 PR test-merge `60cdf150f926bff8885ff044b251297d475fb8bd`、tree `67c50c91ba7826387afaf07b8ec0b7ab722a9f31`，后来 squash 成 `ed1ba30e9bcbcf7eca3ebcbfd030e900e4061727`（当前审计锚点）。

- [Windows core job 164854910753](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53234396050/job/164854910753)：七 crate 命名测试 876 passed、21 历史 ignored（另 2 doctests），实际 test profile 编译 3m44，随后测试执行约 3m04（含 doctests）。
- [Linux core job 164854974886](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53234395986/job/164854974886)：同一 tree、相同七 crate 命名测试及 ignore 计数。Windows upstream 五 crate 执行时间累计约 118.32s（geometry 76.93s、export 35.43s、core 2.23s、textile 3.31s、body 0.42s）；其中 geometry lib harness 211 passed / 21 ignored，65.55s，其 integration harness 79 passed、11.38s。
- 不能将 118s 当作可节省量，亦不能宣称所有 CPU 数值/文件操作跨平台完全等价。相对昂贵的 Windows 编译仍必须实际执行。只选当前锚点下经过双平台验收的 50 个 geometry lib 精确命名测试作为首批候选：mesher 的合成／内置 mesh、quad_probe、style topology、toe cap/contact、source ancestry 与 shell 绑定数值控制。保留 geometry lib 其他 161 个测试及 21 个历史 ignore、完整 integration harness、所有其余 crate 测试和 doctests，不删测试、不改变断言、不扩大生产能力。已有 geometry integration 包含文件／进程测试，body/export/FFI/CLI 平台检查绝不能按整个 crate 跳过。

## 准入及回退

默认原七 crate Windows 命令完全不变，没有启用仓库变量。候选只在另行明确验证并选择 `REACHIN_WINDOWS_CORE_DEDUPE=1` 后对自有同仓、首次尝试、正常 pull_request 开放；push、merge_group、workflow_dispatch、外部 PR、重试、资料不足均走原完整套件。无 public self-hosted、无写权限、无 main 跳测、无缓存策略变化。

候选必须同时满足：

1. 本地 checkout 是该 PR 的精确两父 test-merge，Git 树干净；真实净 diff 仅限 CLI/FFI `src/**.rs` 中新增或修改的普通文件。**不**包含 tests/fixtures：core 已有跨 crate `include_str!` 读取 CLI fixture。删除／重命名、任何上游、文档 fixture、manifest/lock/toolchain/workflow 混改均回退。
2. 审计锚点仍是 base 祖先；从锚点到 base 除叶源文件和本候选的四个明确文件外，无其他变更（包括共享依赖、fixture、构建/测试工具）。当前 MSVC rustc 与原审计版本一致。该窄策略会在真实上游演进时主动退回复审；不得盲目移动锚点。
3. 执行七 crate 原命令 `--no-run`，保留完整 Windows MSVC 编译且任何编译错误仍失败。
4. 通过 GitHub read-only API 确认唯一当前 Linux workflow（固定 ID、CPU workflow blob、首次尝试、同仓同 head、实际完整 core step + `asset-tests` 聚合均成功）、Hosted runner 与 Actions CheckRun 来源；从固定 checkout 步骤的日志取得精确 merge SHA；验证有序父提交、签名有效和同一 tree；从实际 Linux test step 日志确认 50 个精确名字在 geometry lib harness 中实际通过且总数真实。仅 head 相同、总状态绿、PR 自报日志/工件、失败、跳过、重试、日志不可读或 Linux 尚未完成均不能作为证据。不会等待或主动重跑 Linux。
5. 在已经编译的 Windows 目标上用真实 `cargo test --lib --tests -- --list` 和 `--list --exact --skip ...` 比对完整命名库存：被排除的 50 个名字必须各出现一次，实际过滤集合精确等于原集合减去这 50 个。之后用原七 crate Cargo 命令及相同 feature 选择实际运行其余测试与 doctests；校验实际命名库存匹配。Windows CLI/FFI 构建、两个 DLL Python 客户端、Unicode 和空格路径重放及全部 Studio/Device 门禁保留。
6. 任何缺少、歧义、API/日志、过滤不符合或未知目标，均回到原七 crate 完整命令；真实测试失败直接失败，不用其它路线掩盖。日志只输出固定决策和已核验运行号/树，读凭证不传给 cargo 子进程。

## 验收与限制

- `python3 -m unittest discover -s tools -p test_ci_windows_core_candidate.py -v`：验证窄路径、同树 Linux 证据、负控、准确库存、默认关闭与非 PR 回退。当前实测 #469 Linux 日志解析确认 geometry lib 211 个实际成功名字（包含所选 50 个）。
- 本 PR 自身改工作流/工具，属于全量范围，不能用它假称实际候选提速；默认路径的 Hosted CI 仍应实际通过。
- 另行审计后，仅在真实自有叶源 PR 且锚点仍有效时作一次受控、有真实 Linux 证据的 opt-in 验收，记录 prebuild/list/API/实际 Windows 执行、完整 Windows 工作流墙钟、关键路径及总 runner-active 与匹配基线；缺少 Linux 收据时明确记录 full fallback。没有候选实际验收前不可声称消除 50 个 Windows 测试或实现任何节省。
- 由于 Linux 汇总可能晚于 Windows 编译，候选可能回退；即使候选执行，也未必改善整轮关键路径。后续如证实无实际收益，保留原门禁，不强制延长 CI 等待或重复制造测试 PR。
