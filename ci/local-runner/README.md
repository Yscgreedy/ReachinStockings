# 混合 Self-Hosted Runner（开机走本机、关机自动回退云端）

本目录实现了 Issue #398 的“本机优先、云端兜底”混合 CI Runner 方案，面向 `Yscgreedy/ReachinStockings`（**公开仓库**）设计，默认 fail-closed（任何异常、未授权事件或离线状态均安全回退到 GitHub 托管云端 Runner）。

> [!NOTE]
> 当前分支仅提供脚本、配置与 `workflow_dispatch` 试运行探测工作流（`local-runner-probe.yml`），**尚未改动** `cpu-asset-checks.yml`、`windows-checks.yml`、`blender-native.yml`，也**尚未**向 GitHub 注册或启动任何实时 Runner。待你本地审阅并确认方案后，再按文末步骤接线。

## 架构与回退流程

```mermaid
flowchart TD
    A["GitHub 事件触发 (PR / main push / merge_group / dispatch)"] --> B["pick-runner 前置轻量 Job (ubuntu-latest, ~5s)"]
    B --> C{"安全门禁通过?"}
    C -- "否 (外部 Fork PR / 非 main push / 未受信 actor / 缺少可选 label)" --> F["回退云端: windows-latest / ubuntu-24.04"]
    C -- "是" --> D{"RUNNER_PROBE_TOKEN 可用且 API 正常?"}
    D -- "否 (未配置 / 超时 / HTTP 错误 / JSON 异常)" --> F
    D -- "是" --> E{"存在 online 且满足 busy 策略的匹配 Runner?"}
    E -- "是" --> L["路由本机: self-hosted + local-7945hx"]
    E -- "否 (关机 / 离线 / 忙碌)" --> F
```

- 路由器：[pick_runner.py](pick_runner.py)（纯 Python 3 标准库，无第三方依赖）。
- 单元测试：[test_pick_runner.py](test_pick_runner.py)。
- 探测工作流：[local-runner-probe.yml](../../.github/workflows/local-runner-probe.yml)（仅 `workflow_dispatch`）。

## 公开仓库安全红线

由于 `Yscgreedy/ReachinStockings` 是 **public** 仓库，任何外部 Fork PR 都可能包含恶意代码；将它们放到本机 Runner 上执行存在窃取凭据、破坏本地环境和逃逸风险。`pick_runner.py` 强制执行以下门禁（**全部满足**才允许探测并路由到本机）：

1. **受信任事件**：仅允许
   - `push` 且 `ref == refs/heads/main`
   - `merge_group`
   - `workflow_dispatch`
   - 同仓库 `pull_request` 且 `head_repo == repository`（**严禁**外部 Fork PR；`head_repo` 缺失同样回退云端）
   - `pull_request_target` 等其他事件一律回退云端。
2. **显式 Actor 白名单**：触发者必须在 `--allow-actors` / `LOCAL_RUNNER_ALLOWLIST` 中（默认仅 `Yscgreedy`；白名单为空或未识别 actor 一律回退云端）。
3. **可选标签门控（`--require-label`）**：支持 `local-ci` 等显式 opt-in 模式。
4. **只读最小权限探测**：路由器仅调用 `GET /repos/{owner}/{repo}/actions/runners`，出错或超时均以退出码 `0` 安全回退云端，不会阻塞 CI。
5. **无特权 Linux 容器**：Docker Runner 使用非 root 用户 `runner`（`1001:1001`）、`no-new-privileges:true`、`cap_drop: [ALL]`，且**不挂载** `/var/run/docker.sock`。

> [!WARNING]
> 在 GitHub 仓库的 **Settings → Actions → General** 中，保持 “Fork pull request workflows” 为默认审批策略，且**切勿**将 `self-hosted` runner 开放给公开仓库的外部 PR。

## Fine-Grained PAT 配置（`RUNNER_PROBE_TOKEN`）

`GITHUB_TOKEN` 在默认最小权限下通常无法读取仓库级 `/actions/runners` 列表。请创建一个权限最小的 Fine-Grained PAT：

1. 打开 GitHub → **Settings → Developer settings → Personal access tokens → Fine-grained tokens → Generate new token**。
2. **Repository access**：仅选中 `Yscgreedy/ReachinStockings`。
3. **Repository permissions**：仅开启 **`Administration: Read-only`**（其余全部保持 `No access`）。
4. 将生成的 Token 写入仓库 Secret：`RUNNER_PROBE_TOKEN`。
5. （可选）在仓库 Variables 中设置 `LOCAL_RUNNER_ALLOWLIST`（逗号分隔，例如 `Yscgreedy`）。

未配置 `RUNNER_PROBE_TOKEN` 时，`pick_runner.py` 会直接输出 `reason=missing_probe_token` 并安全回退到云端。

## 两种触发模式对比

| 模式 | 配置方式 | 行为 | 适用场景 |
| :--- | :--- | :--- | :--- |
| **自动受信模式（默认）** | `require_label` 留空 | `Yscgreedy` 的同仓 PR、`main` push、`merge_group` 在本机在线空闲时自动走本机 | 个人主力开发，零额外操作 |
| **`local-ci` 标签模式** | `--require-label local-ci` | 同仓 `pull_request` 需显式打上 `local-ci` 标签才走本机，未打标签一律走云端 | 希望按需节省云端额度、或避免打扰本机前台任务 |

## Windows 本机 Runner 部署（Ryzen 9 7945HX / 32 GB / RTX 4060）

脚本位于 [windows/setup-runner.ps1](windows/setup-runner.ps1) 与 [windows/start-runner.ps1](windows/start-runner.ps1)，默认工作目录为 `D:\reachin-ci-runner`（持久化 `cargo-home` 与 `target-win` 热缓存，`CARGO_BUILD_JOBS=20`，`CARGO_INCREMENTAL=1`，进程优先级 `BelowNormal`，自动检测 `lld-link.exe`）。

标签：`self-hosted,windows,x64,local-7945hx,rtx4060`

```powershell
# 1. 准备目录、下载官方 runner，并默认注册低优先级登录自启计划任务（不注册 GitHub Runner）
.\ci\local-runner\windows\setup-runner.ps1 -WorkDir D:\reachin-ci-runner

# 2. 获取 GitHub 临时注册 Token 后注册（建议同时传 -RunnerSha256 校验哈希）
.\ci\local-runner\windows\setup-runner.ps1 `
  -WorkDir D:\reachin-ci-runner `
  -Token "<SHORT_LIVED_REGISTRATION_TOKEN>" `
  -RunnerSha256 "<OFFICIAL_ARCHIVE_SHA256>"

# 如不想自动安装登录自启计划任务，可显式传 -SkipStartupTask：
# .\ci\local-runner\windows\setup-runner.ps1 -WorkDir D:\reachin-ci-runner -Token "<TOKEN>" -SkipStartupTask

# 3. 手动启动 Runner（热缓存 + CARGO_BUILD_JOBS=20 + CARGO_INCREMENTAL=1 + BelowNormal）
.\ci\local-runner\windows\start-runner.ps1 -WorkDir D:\reachin-ci-runner
```

## Docker Desktop Linux Runner 部署（Ubuntu 24.04）

配置位于 [linux-docker/Dockerfile](linux-docker/Dockerfile) 与 [linux-docker/docker-compose.yml](linux-docker/docker-compose.yml)。

- 预装工具链：Rust `stable`（minimal）、`mold` 链接器、`CARGO_INCREMENTAL=1`、Python QA venv（`numpy==2.3.5`、`OpenEXR==3.5.5`、`jsonschema>=4.20,<5`、`Pillow>=10,<13`）、Node.js + `gltf-validator@2.0.0-dev.3.10`、`git`/`curl`/`zstd`/`build-essential` 与无头 Blender 依赖库。
- 资源上限：`cpus: "20"`、`mem_limit: 16g`（适配 WSL2 24C / 20 GB 分配，为桌面和宿主留出余量）。
- 持久化命名卷：`reachin-cargo-home`、`reachin-target-linux`、`reachin-blender-carrier-cache`（容器内以 **`:ro` 只读**挂载）、`reachin-runner-work`。
- **Blender 5.3 合规与零重复拉取缓存**：镜像内**不预烤** Blender 二进制，且 Runner 容器不挂载 Docker socket；宿主机只需执行一次 [linux-docker/seed-blender-cache.ps1](linux-docker/seed-blender-cache.ps1) 将锁定摘要的 carrier 写入命名卷。容器内 `ci/blender/pull-carrier.sh` 在 `REACHIN_BLENDER_CARRIER_CACHE_DIR=/cache/blender-carrier` 命中时直接复用缓存（未命中或校验不符均 fail-closed），下游 `ci/blender/consume.py install` 仍执行 100% SHA-256、体积、OCI 标签、receipt 与许可证校验。
- 标签：`self-hosted,linux,x64,local-7945hx`

```powershell
# 1. 在宿主机一次性填充 Blender 5.3 carrier 本地只读缓存卷（使用 gh auth token + 宿主机 Docker）
.\ci\local-runner\linux-docker\seed-blender-cache.ps1

cd ci\local-runner\linux-docker

# 2. 验证 compose 配置并构建镜像
docker compose config
docker compose build

# 3. 使用临时注册 Token 启动（不要把 token 提交进仓库）
$env:RUNNER_TOKEN = "<SHORT_LIVED_REGISTRATION_TOKEN>"
docker compose up -d
docker compose logs -f
```

## 本地与试运行验证

```powershell
# 运行路由器单元测试
python3 -m unittest discover -s ci/local-runner -p 'test_*.py' -v

# 试运行探测（不启动 Runner，仅查看 JSON 路由输出）
python3 ci/local-runner/pick_runner.py `
  --event-name pull_request `
  --repository Yscgreedy/ReachinStockings `
  --head-repo attacker/ReachinStockings `
  --actor Yscgreedy `
  --ref refs/pull/1/merge
```

推送并配置好 `RUNNER_PROBE_TOKEN` 后，可在 GitHub Actions 页面手动触发 **`Local runner probe (dry-run)`** 验证：
1. 本机关机/未注册时：`win_runs_on=["windows-latest"]`、`linux_runs_on=["ubuntu-24.04"]`。
2. 本机在线空闲时：`use_local_win=true` / `use_local_linux=true`。
3. `simulated_event=pull_request` + `simulated_head_repo=other/ReachinStockings`：`reason=external_fork_pr` 并强制回退云端。

## 后续接入三大主工作流的 Diff 方案（待 PR #401 与 #402 合入后）

为避免与 PR #401（build/test 合并）和 #402（分级跳过与 merge queue）产生合并冲突，本次不直接修改主工作流。合入后可在三个工作流中按统一模式添加 `pick-runner` Job：

```yaml
jobs:
  pick-runner:
    runs-on: ubuntu-latest
    timeout-minutes: 5
    permissions:
      contents: read
    outputs:
      win_runs_on: ${{ steps.pick.outputs.win_runs_on }}
      linux_runs_on: ${{ steps.pick.outputs.linux_runs_on }}
      use_local_win: ${{ steps.pick.outputs.use_local_win }}
      use_local_linux: ${{ steps.pick.outputs.use_local_linux }}
    steps:
      - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683
        with:
          persist-credentials: false
      - id: pick
        env:
          RUNNER_PROBE_TOKEN: ${{ secrets.RUNNER_PROBE_TOKEN }}
          LOCAL_RUNNER_ALLOWLIST: ${{ vars.LOCAL_RUNNER_ALLOWLIST || 'Yscgreedy' }}
          PR_HEAD_REPO: ${{ github.event.pull_request.head.repo.full_name }}
          PR_LABELS_JSON: ${{ toJSON(github.event.pull_request.labels.*.name) }}
        run: |
          python3 ci/local-runner/pick_runner.py \
            --event-name "$GITHUB_EVENT_NAME" \
            --repository "$GITHUB_REPOSITORY" \
            --head-repo "$PR_HEAD_REPO" \
            --actor "$GITHUB_ACTOR" \
            --ref "$GITHUB_REF" \
            --labels-json "$PR_LABELS_JSON" \
            --github-output "$GITHUB_OUTPUT"
```

然后将目标 Job 的 `runs-on` 与 `CARGO_INCREMENTAL` 改为：

- **`cpu-asset-checks.yml`**：`docs-and-samples`、`python-qa`、`rust-core-and-export`、`gpu-cpu-controls` 增加 `needs: [pick-runner]`、`runs-on: ${{ fromJSON(needs.pick-runner.outputs.linux_runs_on) }}`，并在 Job `env:` 中设置 `CARGO_INCREMENTAL: ${{ needs.pick-runner.outputs.use_local_linux == 'true' && '1' || '0' }}`（最终聚合门禁 `asset-tests` 保持 `ubuntu-latest`）。
- **`windows-checks.yml`**：`windows-core-and-existing-gates`、`windows-static-wear-replay`、`windows-required-device-bundle` 增加 `needs: [pick-runner]`、`runs-on: ${{ fromJSON(needs.pick-runner.outputs.win_runs_on) }}`，并在 Job `env:` 中设置 `CARGO_INCREMENTAL: ${{ needs.pick-runner.outputs.use_local_win == 'true' && '1' || '0' }}`（最终聚合门禁 `windows-studio-and-exports` 保持 `ubuntu-latest`）。
- **`blender-native.yml`**：`addon`（以及 PR #401/#402 拆分后的分片 Job）增加 `needs: [pick-runner]`、`runs-on: ${{ fromJSON(needs.pick-runner.outputs.linux_runs_on) }}`，并在 Job `env:` 中设置 `CARGO_INCREMENTAL: ${{ needs.pick-runner.outputs.use_local_linux == 'true' && '1' || '0' }}`。

> [!TIP]
> 在本机 Runner 跑 `windows-required-device-bundle` 时，建议先确认 RTX 4060 的 Vulkan/DX12 驱动正常；如需隔离，也可把 `local-7945hx` 拆分为 `local-7945hx-cpu` 与 `rtx4060` 两套标签。

## 已确认的设计决策

| # | 决策项 | 已确认方案 |
| :--- | :--- | :--- |
| 1 | 触发模式 | 自动路由受信白名单 actor（`Yscgreedy`）的同仓 PR / `main` push / `merge_group` / `workflow_dispatch`，无需 `local-ci` 标签 |
| 2 | 忙碌策略 | `idle_only`：本机离线或忙碌时立即回退云端，不排队 |
| 3 | 增量编译 | 本机 Runner 默认开启 `CARGO_INCREMENTAL=1`；云端保持 `"0"`（主工作流接线模板使用动态表达式切换） |
| 4 | Windows 自启 | `setup-runner.ps1` 默认注册低优先级登录自启计划任务（可传 `-SkipStartupTask` 关闭）；Docker 保持 `restart: unless-stopped` |
| 5 | Blender 5.3 缓存 | `ci/blender/pull-carrier.sh` 支持 opt-in `REACHIN_BLENDER_CARRIER_CACHE_DIR`（未设置时云端行为零变化）；容器以 `:ro` 挂载由宿主机 `seed-blender-cache.ps1` 一次性填充的命名卷，下游 `consume.py install` 校验保持完整 |
