# 通用混合 Self-Hosted Runner（开机走本机、关机自动回退云端）

本目录提供一套**100% 通用、零硬编码**的混合 CI Runner 方案，可直接复制到任意 GitHub 仓库或组织使用；`ReachinStockings` 专属的工具链与 Blender 5.3 缓存配置已拆分为独立叠加层 [`overlays/reachin/`](overlays/reachin/)。

> [!NOTE]
> 当前分支仅提供脚本、配置与 `workflow_dispatch` 试运行探测工作流（[`local-runner-probe.yml`](../../.github/workflows/local-runner-probe.yml)），**尚未改动** `cpu-asset-checks.yml`、`windows-checks.yml`、`blender-native.yml`，也**尚未**向 GitHub 注册或启动任何实时 Runner。

---

## 第一部分：通用即插即用套路（任意 GitHub 仓库可复用）

### 架构与回退流程

```mermaid
flowchart TD
    A["GitHub 事件触发 (PR / push / merge_group / dispatch)"] --> B["pick-runner 前置轻量 Job (ubuntu-latest, ~5s)"]
    B --> C{"安全门禁通过?"}
    C -- "否 (外部 Fork PR / 非允许 push ref / 未受信 actor / 缺可选 label)" --> F["回退云端: windows-latest / ubuntu-24.04"]
    C -- "是" --> D{"RUNNER_PROBE_TOKEN 可用且 API 正常?"}
    D -- "否 (未配置 / 超时 / HTTP 错误 / JSON 异常)" --> F
    D -- "是" --> E{"存在 online 且满足 busy 策略的匹配 Runner?"}
    E -- "是" --> L["路由本机: self-hosted + local-ci"]
    E -- "否 (关机 / 离线 / 忙碌)" --> F
```

核心文件（**零硬编码**用户名、仓库名或硬件型号，可直接复用或后续抽离为独立 Reusable Action 仓库）：

- [`pick_runner.py`](pick_runner.py)：纯 Python 3 标准库 fail-closed 路由器。
- [`test_pick_runner.py`](test_pick_runner.py)：通用单元测试（使用 `acme/demo-repo`、`alice`、`bob` fixtures）。
- [`windows/setup-runner.ps1`](windows/setup-runner.ps1) & [`windows/start-runner.ps1`](windows/start-runner.ps1)：自动从 `git remote get-url origin` 推导仓库地址、按 CPU 核心数自适应 `CARGO_BUILD_JOBS`（约 65%）、默认 `CARGO_INCREMENTAL=1`、`BelowNormal` 优先级、默认登录自启计划任务（`-SkipStartupTask` 可关）。
- [`linux-docker/Dockerfile`](linux-docker/Dockerfile) + [`linux-docker/docker-compose.yml`](linux-docker/docker-compose.yml) + [`linux-docker/.env.example`](linux-docker/.env.example)：无特权 Ubuntu 24.04 通用 Runner 基础镜像与 Compose 模板。
- [`.github/workflows/local-runner-probe.yml`](../../.github/workflows/local-runner-probe.yml)：可原样复制到任意仓库的 `workflow_dispatch` 干跑探测工作流。

### 公开仓库安全红线与 3 种信任模式

路由器强制执行 fail-closed：外部 Fork PR（`head_repo != repository` 或缺失 `head_repo`）、不支持的事件（如 `pull_request_target`）、API 错误/超时、缺失 Token、Runner 离线/忙碌（`idle_only`）**一律回退云端**。

通过 `--trust-mode`（环境变量 `LOCAL_RUNNER_TRUST_MODE`）选择触发者信任策略：

| `--trust-mode` | 行为 | 需要额外权限 | 适用场景 |
| :--- | :--- | :--- | :--- |
| **`owner_or_allowlist`（默认）** | 若设置了 `LOCAL_RUNNER_ALLOWLIST` 则按白名单；否则自动仅信任仓库 owner（`repository.split('/')[0]`） | 仅 `Administration: Read` | 个人仓库，零硬编码即开即用 |
| **`allowlist`** | 强制要求非空 `LOCAL_RUNNER_ALLOWLIST`，为空则 fail-closed 回退云端 | 仅 `Administration: Read` | 多人团队精确控制白名单 |
| **`write_collaborator`** | 动态查询 `GET /repos/{owner}/{repo}/collaborators/{actor}/permission`，仅放行 `admin` / `maintain` / `write` | `Metadata: Read` + `Administration: Read` | 组织/开源项目按协作者权限动态放行 |

此外支持：
- `--scope repo|org`（默认 `repo`；设为 `org` 时探测 `GET /orgs/{org}/actions/runners` 或指定 `--org-runner-group-id` 探测 `/orgs/{org}/actions/runner-groups/{id}/runners`）。
  - **Org 模式注意**：组织级探测需要 `Self-hosted runners: Read-only` 权限，且不带 `--org-runner-group-id` / 唯一组标签时，`GET /orgs/{org}/actions/runners` **不会**按仓库 runner group ACL 自动过滤。
- `--allowed-push-refs`（逗号分隔，默认 `refs/heads/main`）。
- `--require-label`（可选 PR 标签门控，留空表示自动路由）。
- `--busy-policy idle_only|allow_busy`（默认 `idle_only`，忙碌即回退云端不排队）。

### 快照路由与标签失效边界（重要）

- `pick_runner.py` 命中本机时，会在输出的 `runs-on` 中**强制保留**非空的 `--idle-label`（默认 `host-idle`），避免同池中“已暂停机器”接走任务。
- **快照不是原子预留**：从 `pick-runner` 查 API 到目标 Job 实际被拾取之间，若本机突然摘除 `host-idle` 或离线，GitHub Actions **不会**自动把已排队的 Job 改派回云端。
- **标签不是安全边界**：PR 标签与 Runner 标签仅作为调度选择器。真正的安全与信任边界必须依赖 **GitHub 平台级保护机制**——例如将 `RUNNER_PROBE_TOKEN` 绑定到仅限默认分支部署的受保护 Environment，以及通过组织 Runner Group 的仓库 ACL 限制谁能接入本机 runner；工作流脚本本身仅作纵深防御。

### Fine-Grained PAT 配置（`RUNNER_PROBE_TOKEN`）

1. GitHub → **Settings → Developer settings → Fine-grained tokens → Generate new token**。
2. 仅授权目标仓库，开启最小只读权限：**`Administration: Read-only`**（如使用 `write_collaborator` 模式再加 `Metadata: Read-only`）。
3. 写入仓库（或组织）Secret：`RUNNER_PROBE_TOKEN`。
4. （可选）仓库 Variables：`LOCAL_RUNNER_TRUST_MODE`、`LOCAL_RUNNER_ALLOWLIST`、`LOCAL_WIN_LABELS`、`LOCAL_LINUX_LABELS`、`LOCAL_RUNNER_SCOPE`、`LOCAL_RUNNER_ORG`。

### Host Load Governor（动态 `host-idle` 标签，本机繁忙自动让路云端）

[`host_governor.py`](host_governor.py)（纯标准库，跨 Windows/Linux）在宿主机后台采集 CPU 功耗/占用/温度、GPU 温度/功耗/显存、可用内存、AC 供电状态与手动暂停文件，通过**滞回（hysteresis）+ 连续采样防抖（debounce）**动态管理匹配 Runner 的 `host-idle` 标签：

- 本机空闲（连续 `idle_samples=4` 次达标）→ 仅给**显式绑定本机**的 Runner（`--runner-names` / `--runner-ids` / 唯一 `--host-label`）**加上** `host-idle` 标签。脚本会拒绝空作用域或 `local-ci` / `self-hosted` / `windows` / `linux` 等共享池标签，防止误改其他机器。
- 本机繁忙（连续 `busy_samples=2` 次触发；或手动暂停 / 电池供电 / 显存超阈值 / 缺少核心容量或电源遥测立即触发）→ **移除** `host-idle` 标签，`pick_runner.py` 返回 `host_busy` 并回退云端。
- 核心遥测（`cpu_util_pct`、`free_ram_gb`，以及启用 `require_ac_power` 时的 `ac_online`）缺失时一律 fail-closed 判为不可用；可选传感器（CPU/GPU 温度、功耗、VRAM）仍允许为空。
- **故障边界说明**：Governor 优雅退出（`SIGINT`/`SIGTERM`）时的删标签清理是 **best-effort**；若遇 `SIGKILL`、断电或 `DELETE` API 失败，旧 `host-idle` 标签可能短暂残留，直到进程重启对账（`reconcile_seconds=120`）或 GitHub 判定机器离线。

**凭据与执行身份隔离（重要）：**
- GitHub Actions 里的 `RUNNER_PROBE_TOKEN` **保持只读**（Repo：`Administration: Read-only`；Org：`Self-hosted runners: Read-only`）。
- 本机 Governor 使用独立的管理凭据（**仅保存在本机，切勿上传到 Actions Secrets**）：
  - Repo 级：Fine-grained PAT → `Administration: Read and write`
  - Org 级：Fine-grained PAT → `Self-hosted runners: Read and write`
- **不要让 CI Job 进程与 Governor 共享同一个高权限 Windows 用户凭据**：仅在 `start-runner.ps1` 中清空当前进程环境变量**不足以**隔离同用户下的凭据或文件。生产用法应将 CI Runner 放在独立的非管理员账号下，并将 Governor 及其 PAT（通过 ACL 受保护的 `--token-file` 或独立账号凭据存储）放在单独身份中运行。

```powershell
# 1. 实时探测本机传感器与判定（不调用 GitHub API）
python ci\local-runner\host_governor.py probe

# 2. 手动暂停 2 小时（打游戏/渲染时立即让 CI 走云端，到期自动恢复）
python ci\local-runner\host_governor.py pause --duration 2h --reason "gaming"

# 3. 提前恢复 / 查看状态
python ci\local-runner\host_governor.py resume
python ci\local-runner\host_governor.py status

# 4. 前台干跑观察（不调 API，显式绑定本机 runner 名称或唯一 host-label）
python ci\local-runner\host_governor.py watch --runner-names "win-myhost-myrepo,linux-myhost-myrepo" --dry-run

# 5. 正式运行（推荐使用 ACL 受保护的 --token-file）
python ci\local-runner\host_governor.py watch --repository "<owner>/<repo>" --runner-names "win-myhost-myrepo,linux-myhost-myrepo" --token-file "C:\path\to\governor.token"
```

**高 TDP 笔记本阈值调优建议：**
- 复制 `governor.config.example.json` 按机型微调（Windows 无原生 ACPI/CPU 温度传感器时，`cpu_temp_c` 自动优雅降级为 `null` 并跳过；安装 LibreHardwareMonitor 可启用温度监控）。
- 若待机后台常驻显存较高，可适当放宽 `vram_used_mib.busy` / `recover`；若希望插电即满速跑 CI，可按实际待机功耗上调 `cpu_power_w`（例如 `50W -> 65W`）。

### 通用部署步骤

**Windows 本机：**

```powershell
# 1. 自动识别 git remote origin，准备目录/缓存/官方 runner，并默认注册登录自启计划任务
.\ci\local-runner\windows\setup-runner.ps1

# 2. 传入临时注册 Token 完成注册（建议同时传 -RunnerSha256 校验）
.\ci\local-runner\windows\setup-runner.ps1 -Token "<SHORT_LIVED_TOKEN>" -RunnerSha256 "<SHA256>"

# 不想安装登录自启计划任务时加 -SkipStartupTask
# 手动启动：
.\ci\local-runner\windows\start-runner.ps1
```

**Docker Linux（任意宿主机）：**

```powershell
cd ci\local-runner\linux-docker
Copy-Item .env.example .env
# 编辑 .env 填入 RUNNER_URL、RUNNER_TOKEN、RUNNER_CPUS、RUNNER_MEM、CARGO_BUILD_JOBS
docker compose up -d --build
```

### 后续抽离为独立 Reusable Action 仓库

`pick_runner.py`、`windows/*.ps1`、`linux-docker/*` 和 `local-runner-probe.yml` 均已与任何特定仓库解耦。后续可整体迁入独立仓库（例如 `hybrid-local-runner`），通过 `uses: <owner>/hybrid-local-runner@v1` 在多个项目间共享。

---

## 第二部分：ReachinStockings 专属叠加配置（`overlays/reachin/`）

为保持通用底座干净，所有项目专属依赖都放在 [`overlays/reachin/`](overlays/reachin/)：

- [`Dockerfile.reachin`](overlays/reachin/Dockerfile.reachin)：基于通用镜像叠加 Python QA venv（`numpy==2.3.5`、`OpenEXR==3.5.5`、`jsonschema>=4.20,<5`、`Pillow>=10,<13`）、`gltf-validator@2.0.0-dev.3.10` 和无头 Blender 运行库。
- [`docker-compose.reachin.yml`](overlays/reachin/docker-compose.reachin.yml)：叠加只读挂载 `reachin-blender-carrier-cache:/cache/blender-carrier:ro` 与 `REACHIN_BLENDER_CARRIER_CACHE_DIR=/cache/blender-carrier`。
- [`seed-blender-cache.ps1`](overlays/reachin/seed-blender-cache.ps1)：在宿主机一次性拉取 `ci/blender/carrier.lock.json` 锁定的 Blender 5.3 carrier 并写入命名卷（Runner 容器全程无需挂载 Docker socket）。
- [`test_pull_carrier_cache.py`](overlays/reachin/test_pull_carrier_cache.py)：验证 `ci/blender/pull-carrier.sh` 的缓存命中、摘要不匹配 fail-closed、不完整缓存 fail-closed、无 Docker 报错提示及未设置环境变量透传。

```powershell
# 1. 在宿主机一次性填充 Blender 5.3 carrier 本地只读缓存卷
.\ci\local-runner\overlays\reachin\seed-blender-cache.ps1

# 2. 两阶段构建并启动（兼容所有 Docker Compose v2+ 版本）
docker compose -f ci/local-runner/linux-docker/docker-compose.yml build
docker compose `
  -f ci/local-runner/linux-docker/docker-compose.yml `
  -f ci/local-runner/overlays/reachin/docker-compose.reachin.yml `
  up -d --build
```

### 接入三大主工作流的模板（待 PR #401 与 #402 合入后）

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
      # Always check out the trusted default branch for routing decisions —
      # NEVER execute pick_runner.py from an untrusted candidate PR checkout.
      - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683
        with:
          ref: ${{ github.event.repository.default_branch }}
          persist-credentials: false
      - id: pick
        env:
          RUNNER_PROBE_TOKEN: ${{ secrets.RUNNER_PROBE_TOKEN }}
          LOCAL_RUNNER_ALLOWLIST: ${{ vars.LOCAL_RUNNER_ALLOWLIST }}
          LOCAL_RUNNER_TRUST_MODE: ${{ vars.LOCAL_RUNNER_TRUST_MODE || 'owner_or_allowlist' }}
          LOCAL_RUNNER_ORG_GROUP_ID: ${{ vars.LOCAL_RUNNER_ORG_GROUP_ID }}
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

将目标 Job 的 `runs-on` 与 `CARGO_INCREMENTAL` 替换为动态表达式：
- Linux Job（`cpu-asset-checks.yml`、`blender-native.yml`）：`runs-on: ${{ fromJSON(needs.pick-runner.outputs.linux_runs_on) }}`，`CARGO_INCREMENTAL: ${{ needs.pick-runner.outputs.use_local_linux == 'true' && '1' || '0' }}`。
- Windows Job（`windows-checks.yml`）：`runs-on: ${{ fromJSON(needs.pick-runner.outputs.win_runs_on) }}`，`CARGO_INCREMENTAL: ${{ needs.pick-runner.outputs.use_local_win == 'true' && '1' || '0' }}`。
- 聚合门禁 Job（`asset-tests`、`windows-studio-and-exports`）保持 `ubuntu-latest`。

## 已确认的设计决策

| # | 决策项 | 已确认方案 |
| :--- | :--- | :--- |
| 1 | 触发模式 | 自动路由受信 actor（默认 `owner_or_allowlist`，零硬编码）的同仓 PR / `main` push / `merge_group` / `workflow_dispatch`，无需 `local-ci` 标签 |
| 2 | 忙碌策略 | `idle_only`：本机离线或忙碌时立即回退云端，不排队 |
| 3 | 增量编译 | 本机 Runner 默认开启 `CARGO_INCREMENTAL=1`；云端保持 `"0"`（通过工作流动态表达式切换） |
| 4 | Windows 自启 | `setup-runner.ps1` 默认注册低优先级登录自启计划任务（可传 `-SkipStartupTask` 关闭）；Docker 保持 `restart: unless-stopped` |
| 5 | Blender 5.3 缓存 | 拆入 `overlays/reachin/`；`ci/blender/pull-carrier.sh` 支持 opt-in `REACHIN_BLENDER_CARRIER_CACHE_DIR`（未设置时云端行为零变化），容器以 `:ro` 挂载宿主机填充的命名卷 |
