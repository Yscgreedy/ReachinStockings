# Windows 核心重复执行候选（#397，默认关闭）

## 实测基线与范围

#469 的同一实际 PR test-merge `60cdf150f926bff8885ff044b251297d475fb8bd`、tree `67c50c91ba7826387afaf07b8ec0b7ab722a9f31`，后来 squash 成 `ed1ba30e9bcbcf7eca3ebcbfd030e900e4061727`（双平台历史验收基线；并非运行时默认锚点）。

- [Windows core job 164854910753](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53234396050/job/164854910753)：七 crate 命名测试 876 passed、21 历史 ignored（另 2 doctests），实际 test profile 编译 3m44，随后测试执行约 3m04（含 doctests）。
- [Linux core job 164854974886](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53234395986/job/164854974886)：同一 tree、相同七 crate 命名测试及 ignore 计数。Windows upstream 五 crate 执行时间累计约 118.32s（geometry 76.93s、export 35.43s、core 2.23s、textile 3.31s、body 0.42s）；其中 geometry lib harness 211 passed / 21 ignored，65.55s，其 integration harness 79 passed、11.38s。
- 不能将 118s 当作可节省量，亦不能宣称所有 CPU 数值/文件操作跨平台完全等价。相对昂贵的 Windows 编译仍必须实际执行。只选当前锚点下经过双平台验收的 50 个 geometry lib 精确命名测试作为首批候选：mesher 的合成／内置 mesh、quad_probe、style topology、toe cap/contact、source ancestry 与 shell 绑定数值控制。保留 geometry lib 其他 161 个测试及 21 个历史 ignore、完整 integration harness、所有其余 crate 测试和 doctests，不删测试、不改变断言、不扩大生产能力。已有 geometry integration 包含文件／进程测试，body/export/FFI/CLI 平台检查绝不能按整个 crate 跳过。

## 准入及回退（晚绑定）

默认原七 crate Windows 命令完全不变，没有启用仓库变量。候选只在另行审计、明确选择 `REACHIN_WINDOWS_CORE_DEDUPE=1` **并**设置 `REACHIN_WINDOWS_CORE_DEDUPE_ANCHOR` 为独立审查通过、已合并的精确完整 commit SHA 后开放自有同仓、首次尝试、正常 pull_request。没有内置默认锚点，不自动设置或推进变量。push、merge_group、workflow_dispatch、外部 PR、重试、资料不足均走原完整套件。无 public self-hosted、无写权限、无 main 跳测、无缓存策略变化。

1. 本地 checkout 是该 PR 的精确两父 test-merge，Git 树干净；真实净 diff 仅限 CLI/FFI `src/**.rs` 中新增或修改的普通文件。**不**包含 tests/fixtures：core 已有跨 crate `include_str!` 读取 CLI fixture。删除／重命名、上游、文档 fixture、manifest/lock/toolchain/workflow 混改均回退。
2. 获批准的外部锚点必须是 base 的祖先，且从该锚点到 base 也只能包含相同窄范围叶源文件。不存在“本功能文件”例外；任何后续工作流、分类器、共享依赖、测试工具、本脚本自身或其它路径变化均退回全量，直至独立审查并重新批准新锚点。当前 MSVC rustc 与原审计版本一致。
3. **Start**：实际执行原七 crate test `--no-run`，保留完整 MSVC 编译且真实编译错误直接失败。用三次实际 cargo `--lib --tests -- --list`（全量、`--exact --skip <50 名>`、`--exact <50 名>`）证明两个过滤集合不重不漏；候选每个名字在全量中恰好一次。然后保持原七 crate Cargo package/feature 选择执行其余测试，实际命名库存必须精确符合分区；六个真实 doctest harness 都必须存在、成功且零过滤，冻结上游 doctest 数量不变。真实测试失败直接失败，无法证明分区或实际库存时回到原全量。
4. **正常 Windows ABI/路径门禁**：原 CLI/FFI 构建、两个 DLL Python 客户端、Unicode 和空格路径重放全部照常执行。Start 只为完整或已核验剩余部分写出绑定当前 merge SHA 与批准锚点的同一 job step 输出；凭证不传给测试子进程。此时未完成的 50 个名字绝不能被当成已通过。
5. **Finish（在 ABI/路径门禁之后）**：先再次核对 Start 的绑定、source、MSVC 和锚点，再只读查询唯一已完成的 Linux runtime workflow；固定 ID、CPU workflow blob、首次尝试、同仓同 head、实际完整 core step 和 `asset-tests` aggregate 均成功，Hosted runner 与 Actions CheckRun 来源正确。固定 checkout 步骤日志必须绑定同一精确候选，Git 服务验证有序父提交、签名及同树；实际 Linux test step 中的 geometry lib harness 必须有全部 50 个真实成功名字（含实际总数）。Head 相同、总状态绿、自报 artifact、日志不完整、尚在运行或重试均不足。
6. **Linux 收据缺失或晚到**：不等待、不轮询、不重跑已完成的 Windows 测试。使用相同七 crate Cargo 选择重新检查精确 complement 名单，只执行 50 个延后测试（不重跑 doctests）；实际精确 50/50 必须为成功而非 ignored。如果 complement 库存有歧义，恢复原全量；真实测试失败直接失败。若 Start 已经完成全量，Finish 不重复执行。
7. 独立 job 步骤断言默认完整路径成功且候选两步跳过，或候选 Start 与 Finish 都成功且默认步骤跳过；否则整个 Windows job 失败，既有聚合不可能先于覆盖完成放行。
8. 仅 Finish 获得只读 GitHub token，删除该环境变量后再启动测试子进程；不传 PR 工件/可执行文件，不打印原始 API 错误或 credentials。整套候选保持 Hosted-only。

## 验收与时序收益边界

- 24 项合成控制已通过：路径窄范围、同树真实证据构造的正负控、锚点无隐含默认、exact partition、不等价回退、Start 不提前等 Linux、late receipt 成功/缺失、仅精确 complement、真实失败不隐藏、doctests 不过滤。实际 #469 Linux 日志解析确认 geometry lib 211 个真实成功名字包含候选 50 项；Windows 原始 doctest 日志确认六套原 harness 和 2 项真实 doctest。
- #469 旧时序：Windows 完整 prebuild 于 02:19:04 完成，Linux aggregate 比它约晚 75s；Windows core 相对全轮关键路径还有约 101s 余量。即使移除该完整 geometry lib 65.55s 也不能声称改善整轮墙钟。
- 窄 CLI #458：[Windows core job](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53067687751/job/164327735545) prebuild 01:18:58.663；[CPU aggregate](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53067687711/job/164329775060) 约 01:20:51.399 完成，晚约 112.74s；[Windows aggregate](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53067687751/job/164330167746) 01:21:39.959，[Blender aggregate](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53067687797/job/164329955857) 01:21:05.359，当前整轮约 34.60s 的其他 lane 上限。早绑定在两个历史样本均会回退，因此改为所有正常 Windows 工作后 late binding。以上仅为历史控制，不是候选实际加速。
- 候选理论收益上界仅为实际省略 50 个测试在关键路径上的真实执行时间（绝不超过原 geometry lib 65.55s）；代价包含完整原 prebuild、新增三次短列表调用及 late API。无 receipt 时新增一次短名单和一次精确 complement，仅补 50 个，不重跑已证明其余测试；无法断言这种分割执行比原全量更快。必须测量候选真实运行、原模式、critical-path、总 runner-active 与任何 fallback 成本。
- 此 PR 改工作流和工具，本身全量；没有候选专门验收前，保持变量关闭。不为制造 gate/夸大提速重复 PR。另行审计后，仅当自然、真实且符合条件的叶源 PR 出现时，在获批准精确锚点下做一次受控验收。如收益小于新增开销或无自然符合范围，保留默认全量。

## 与主线 Shadow 的分离

#478 合入后的当前 live receipt validator 由候选复用其实际 Linux core/aggregate API 证明契约。Windows workflow 本次只更新一条受信 blob；Shadow 当前 live profile 只接受真实默认原七 crate 步骤成功、两个候选步骤明确跳过、独占路线断言和原 ABI/path 步骤成功的 Windows 收据。即使活动候选内部实际上回退到完整 Windows，仍明确 keep-full，不算可复用的 legacy 收据；历史 #411 保持原 policy/step 合同。两套候选均未激活。
