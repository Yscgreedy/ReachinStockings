# ADR-001：ReachinStockings Studio UI 架构解耦与混合渲染方案

[文档索引](../README.md) · [架构与职责](../ARCHITECTURE.md) · [Studio 材质与预览](../STUDIO.md) · [CI 分级跳过](../CI_TIERS.md)

## 1. 状态与元数据

| 字段 | 内容 |
| --- | --- |
| 状态 | 已提议 / 经本地实测验证（Option A） |
| 关联 Issue | `#399`（`nsh-* 0.11.0 -> 0.11.1` 与 D3D12 绑定组审计）、`#400`（Studio UI 架构解耦与重构） |
| 主线参考基线 | `main` @ `6704a17` |
| 本地实测环境 | Windows MSVC（`rustc 1.100.1`、`clippy 0.1.100`）、`nsh 0.11.1 (9b9260c)`、`NVIDIA GeForce RTX 4060 Laptop GPU (Dx12)` |
| 验收边界说明 | 本文第 3、4 节中的 `#399` D3D12 审计与 Option A Spike 实测数据均来自上述**本地 Windows MSVC 真机实测**，区别于 GitHub Actions CI 流水线验收；对应 CI 门禁将按第 5、6 节分阶段合入验证 |

> [!NOTE]
> Phase 1 的 Option A 验证原型（本地分支 `spike/studio-nsh-tsx-400`）仅用于本地可行性验证，不推送至远端仓库且后续将清理。本文档完整保存自包含的实测记分卡、最小复现配置、Rust/TSX 关键桥接模式与诚实权衡，供 Phase 2 与 Phase 3 直接落地，不依赖未推送的临时分支。

## 2. 背景与痛点

1. **UI 单文件巨石阻塞迭代**：`apps/reachin-studio/src/ui.rs` 已达 `3,868` 行（`153.5 KiB`，按 `AGENTS.md` LF 字节口径统计），远超项目 `1,500` 行硬上限。每次调整面板排版、控件文案或交互状态都必须重新编译并链接 Rust 二进制，界面迭代反馈缓慢。
2. **Cargo Workspace 耦合污染核心依赖图**：`apps/reachin-studio` 当前耦合在根 `Cargo.toml` 九成员工作区中，迫使 `nsh-core`、`nsh-gpu`、`nsh-platform-macos`、`nsh-platform-windows` 及其传递依赖进入根 `Cargo.lock`。
3. **CI 变更面放大**：Studio UI 侧改动目前仍会触发 `windows-core-and-existing-gates`（8-crate 编译测试）与 `blender-native.yml`（6 个 Blender 原生任务），拖慢常规 UI 演进并消耗不必要的跨端算力。
4. **渲染核心已具备解耦前提**：`crates/reachin-gpu` 已实现零 NSH 依赖的纯 `wgpu 30` 渲染核心（`StockingRenderer`、`ViewportState`、`SharedViewportState`），桌面外壳只承担薄视口适配与交互控制职责。

## 3. 架构约束与不可妥协底线

### 3.1 核心 Crate 边界

- `crates/reachin-gpu` 保持零 NSH 依赖（纯 `wgpu 30`），不引入任何 UI 框架、JS 运行时或宿主 SDK 类型。
- `crates/reachin-export` 保持零 `wgpu` 依赖；`crates/reachin-ffi` 保持宿主对象与 GPU 设备类型隔离。

### 3.2 Windows D3D12 绑定槽位硬上限（`#399` 实测审计）

`nsh 0.11.1`（`nsh-engine-0.11.1/src/gpu.rs:170-177` 与 `nsh-gpu-0.11.1/src/lib.rs:46-50`）在 D3D12 后端将所有存活 `BindGroup` 共享的 `max_non_sampler_bindings` 上限收紧至 `65,536`。逐点审计 `crates/reachin-gpu/src/renderer.rs` 全部 5 处 `create_bind_group_layout` / 生产 `create_bind_group` 以及 `apps/reachin-studio/src/viewport.rs` 结果如下：

| 分配点 | 触发时机与释放方式 | 绑定组数 | 非采样器槽位 |
| --- | --- | ---: | ---: |
| `renderer.rs` `prepare()`（`L503–634`） | 设备初始化一次；3 个常驻 `bgl` 组（`body_bg`、`stocking_bg`、`stocking_hdr_bg`）× 3 | `3` | `9` |
| `renderer.rs` `ensure_depth()`（`L1561–1868`） | 仅视口 `(w, h)` 变化时原地替换并释放旧组；3 `ext_bgl`(×4) + 5 `bloom_down_bgs`(×2) + 4 `bloom_up_bgs`(×2) + 3 `post_bgl`(×4) + 1 `sss_bg`(×3) | `16` | `45` |
| `renderer.rs` `upload_accessory_batches()`（`L1915–1995`） | 网格/配饰重建时先 `self.accessory_batches.clear()` 再创建 `N` 个 `bgl` 组 × 3 | `N` | `3N` |
| `apps/reachin-studio/src/viewport.rs`（`NshStockingAdapter`） | 薄适配层，无自定义绑定组 | `0` | `0` |
| 高频交互切换（配方/OpenPBR/配饰材质、姿态动力学、纤维束散射与过滤、HDRI/光照/旋转/曝光） | 全部经 `queue.write_buffer` 或 `upload_ibl`（`L1030–1089`）原地 `queue.write_texture` 更新常驻资源 | `0` | `0` |
| **稳态合计** | 全部 `BindGroupLayoutEntry` 均为 `count: None`（零 bindless 数组） | **`19 + N`** | **`54 + 3N`（`< 0.1%`）** |

本地 Windows MSVC + `NVIDIA GeForce RTX 4060 Laptop GPU (Dx12)` 实跑回归（`nsh-* 0.11.1`）：
- `cargo test --locked -p reachin-studio`：`27 passed; 0 failed; 1 ignored`（`ui::wear::tests::studio_replays_both_cli_fixtures`，需 400 mm 夹具包）。
- `.\Launch-Studio.cmd --build-only`（Release 构建）：通过（`3m 16s`）。
- `cargo clippy --locked -p reachin-studio --no-deps --all-targets -- -D warnings`：`0` 警告。
- `WGPU_BACKEND=dx12 REACHIN_REQUIRE_TEST_GPU=1` 下 `reachin-gpu`：`renderer::filament_tests::filament_frame_times`（`1/1` 通过）与 `renderer::tests:: -- --test-threads=1`（`29/29` 通过；注：多线程并发建设备曾导致卡顿，`--test-threads=1` 稳定通过）。

### 3.3 行为不变量、体积预算与 CI Fail-Closed 底线

1. **穿着回放与工业测试零回归**：`windows-static-wear-replay`（`studio_replays_both_cli_fixtures`）必须在无 NSH `Runtime` 的纯 Rust 控制器路径下保持通过；保留 `apps/reachin-studio/src/ui/industrial_panel/tests.rs` 全部 4 项测试，并在退役 `ui.rs` 前将 `ui.rs:3842-3867` 的 2 项测试（`optics_export_hint_requires_explicit_resolution_choice`、`editor_preserves_all_srgb_channel_values`）迁入纯 Rust 模块。
2. **`StudioCtx` 22 个状态字段与副作用不变量**：控制器必须完整承接 `apply_preset`（保留当前人台、按 `keep_accessories_on_preset` 决定配饰选中状态、重置 `denier_linked = true`）、`set_loaded_recipe`（原子更新视口并复位 `active_preset` / `body_input_draft` / `industrial_draft` / `render_budget_target` / `render_budget_error`）、10 项 `deferred_slider`（`relaxed_circumference_mm`、`relaxed_length_mm` 与 8 项 `response[0..8]` 拖动暂存/松手提交）、`BundlePreview::from_env()`、`set_denier_linked(true)` 立即调用 `sync_denier_from_industrial()`、`toggle_static_contact()`、`last_top_color`（初值 `[0.22, 0.055, 0.085]`）/`last_pattern_color`（初值 `[0.12, 0.10, 0.11]`）开关恢复，以及配饰套装打开/应用后的选中与 `export_status` 回写。
3. **文件体积预算与 Split-on-Touch**：严格执行 `AGENTS.md`（新非生成源文件 `400–800` 行，硬上限 `1,500` 行 / `60 KiB`，测试文件上限 `1,800` 行；改动遗留巨石前先提取内聚子模块）。
4. **CI Fail-Closed**：`merge_group`、`push`（`main`）与 `workflow_dispatch` 始终 `FULL_RUN=true`；任何未显式列入白名单的路径必须保守回退全量运行。

## 4. 候选方案对比、Option A 实测记分卡与复现参考

### 4.1 候选方案对比

| 维度 | Option A：NSH `0.11.1` Native TSX + QuickJS Hybrid（采纳） | Option B：Tauri v2 + WebView2 / 前端栈 | Option C：纯 Rust NSH 模块化拆分 |
| --- | --- | --- | --- |
| **UI 热更新反馈** | 实测 **`53–69 ms`** 端到端热更新，0 Rust 重编、0 D3D12 设备重建 | 前端 Vite HMR 快，但 Rust 桥接与窗口事件仍需重编 | 每次 UI 改动均需 Rust 重编与重链（秒级至数十秒） |
| **3D `wgpu` 视口合成** | 同进程原生共享 `wgpu 30`（`GpuRegistry::gpu_renderer`），半透明 HUD 直接子节点合成，无透明穿透坑 | WebView2 与独立 `wgpu` 表面存在 Z-order、鼠标穿透、DPI 同步与共享纹理复杂度 | 原生支持，现状已验证 |
| **工具链与运行时依赖** | **零 Node.js / npm / `node_modules`**；`nsh-cli` 内置打包与 QuickJS-NG，`nsh check` 自动拉取 Go 原生 `tsc 7.0.2`（`9.3 MB`） | 引入 Node.js、npm/pnpm、WebView2 系统运行时及两套构建链 | 仅需 Rust/Cargo，但无法解决 UI 热更新与声明式开发瓶颈 |
| **类型安全与无头测试** | `#[native_module]` 自动生成 `.d.ts` + Go `tsc 7.0.2` + `nsh-testing` 无头 QuickJS UI 测试（`34–46 ms`） | 需自行维护 IPC 类型与 WebDriver/Playwright 端到端测试 | 依赖 Rust 挂载测试，交互回归编写成本高 |
| **现有资产复用与迁移风险** | 直接复用现有 `nsh-* 0.11.1` 与 `StockingRenderer`，按 Tab 渐进迁移 | 需推翻 `nsh` 窗口/GPU 集成重写宿主壳层 | 短期风险最低，但长期保留 Rust 手写 UI 布局债务 |

### 4.2 Option A 本地 Windows MSVC 实测记分卡

以下数据采集自完全隔离的垂直切片原型（12 个文件、独立 `[workspace]`、零改动根 `Cargo.toml` / `Cargo.lock` 与 `ui.rs`），实测环境为本地 Windows MSVC、`rustc 1.100.1`、`nsh 0.11.1 (9b9260c)`、`NVIDIA GeForce RTX 4060 Laptop GPU (Dx12)`：

| 验证维度 | 本地实测结果 | 证据与测量细节 |
| --- | --- | --- |
| **NSH `0.11.1` 生态可用性** | **PASS** | `nsh-core`、`nsh-gpu`（原生 `wgpu 30`）、`nsh-js`、`nsh-cli`、`nsh-testing`、`nsh-macros`、`nsh-engine`、`nsh-platform-windows`、`nsh-windows-host`、`nsh-windows-app` 均已发布 crates.io `0.11.1`；预编译 `nsh-windows-x86_64.zip`（`143.7 MB`，SHA256 校验通过）可由官方 `install.ps1` 获取；**零 Node.js / npm** |
| **TSX 编辑 → HMR 热更新延迟** | **`53–69 ms` 端到端** | 3 次连续实时编辑（`nsh run --target windows --headless --trace`）：打包重建 `7–8 ms`、host turn `330 µs`、commit `300 µs`；首帧冷求值 `11.2 ms`（`eval 4.91 ms`）；**0 次 Rust 重编、0 次宿主重启、0 次 D3D12 设备重建** |
| **真实 3D `StockingRenderer` 渲染** | **PASS（D3D12 真机）** | `GpuFrame::emit("stats")` 回传 `LOD0 5306 tris (0 quads) · LOD1 3184 · LOD2 2540`；TSX 触发 `20D -> 80D`（`recipe_rev 1 -> 2`）在渲染 PNG 中可见明显不透明度加深；拖拽轨道与滚轮缩放生效（`cam_rev 1 -> 9`） |
| **HiDPI 缩放与 HUD 合成** | **PASS** | 窗口 `1200×760pt`（视口 `900×760pt`）精确映射 `1125×950px @ 1.25x DPI`；缩放至 `960×620pt`（视口 `660×620pt`）精确映射 `825×775px @ 1.25x DPI`；半透明 HUD（`rgba(15, 23, 42, 0.78)`）作为 `<ReachinViewport>` 子节点直接叠加，无闪烁或 Z-fighting |
| **类型生成与 `nsh check`** | **PASS（0 错误）** | 自动生成 `.nsh/types/<module>.d.ts`（含 JSDoc、getter、`dispose()`/`[Symbol.dispose]()`）与 `.nsh/tsconfig.json`；首次自动拉取 Go 原生 TypeScript `7.0.2`（`9.3 MB`、`4.4s`、SHA-512 校验）；热运行 `10.22s`（含 `cargo check` + `describe` + `< 1s` `tsc`） |
| **无头测试（`nsh test`）** | **PASS（`3/3`）** | 2 项 Rust 声明/桥接单测 + 1 项 QuickJS TSX 交互测试（覆盖 `80D` 按钮、滚轮、`Reset Camera`）；TSX 打包 `9.9–12.9 ms`（`9,016 B`），QuickJS 执行 `34–46 ms`；热运行 `4.2–6.8s`，冷构建 headless runner `5m 31s`（含 QuickJS + `nsh-base` + `reachin-gpu` 依赖 `-O3`，且与主机另一构建并发测得） |
| **冷构建与独立发布打包** | **PASS** | 冷构建：`describe`（`describe` profile）`1m 10s`、`describe`（`dev`）`2m 35s`、`windows-host`（dev 依赖 `-O3`）`4m 5s`、`nsh package --target windows`（内置 `lto = "fat"` + `codegen-units = 1` + `strip = true`）冷构建 **`9m 4s`**，TSX 变更热打包 **`5.82s`**（0 Rust 重编） |
| **Windows 打包产物形态** | 便携目录 + **`24.49 MB` `.zip`** | 含 `34.98 MB` `.exe` + `21.42 MB` `dxcompiler.dll` + `7.7 KB` `nsh/bundle.nshc` + `99 B` `nsh/app.json`（及 `.iss` Inno Setup 脚本），终端用户无需安装任何运行时 |

### 4.3 自包含最小复现配置与核心桥接模式

因本地原型分支不推送，以下最小骨架完整记录 Phase 3 落地所需配置与跨语言模式：

**1. 最小配置文件（`nsh.json`、`tsconfig.json`、`native/Cargo.toml`）**

```json
// apps/reachin-studio/nsh.json
{
  "name": "ReachinStockings Studio",
  "id": "com.reachinstockings.studio",
  "rust": "native"
}
```

```json
// apps/reachin-studio/tsconfig.json
{
  "extends": "./.nsh/tsconfig.json",
  "include": ["**/*.ts", "**/*.tsx"]
}
```

```toml
# apps/reachin-studio/native/Cargo.toml（若 nsh.json 设 "rust": "." 则路径改为 ../../crates/*）
[workspace]
resolver = "2"
members = ["."]

[package]
name = "reachin-studio-native"
version = "0.1.0"
edition = "2024"

[dependencies]
nsh-core = "0.11.1"
nsh-gpu = "0.11.1"
reachin-core = { path = "../../../crates/reachin-core" }
reachin-gpu = { path = "../../../crates/reachin-gpu" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[dev-dependencies]
nsh-core = { version = "0.11.1", features = ["declarations"] }
```

**2. 原生模块注册与 `StockingRenderer` 视口适配（`lib.rs` + `viewport.rs`）**

```rust
use nsh_core::prelude::*;
use nsh_gpu::{GpuContext, GpuFrame, GpuRegistry, GpuRenderer};

#[native_module("reachin/studio")]
fn studio_module(registry: &mut Registry) {
    registry
        .class::<StudioBridge>()
        .gpu_renderer("reachin.viewport", viewport::StudioViewportAdapter::new);
}

impl GpuRenderer for StudioViewportAdapter {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.session.waker.set(cx.waker());
        self.inner.prepare(cx.device(), cx.queue());
    }

    fn set_prop(&mut self, name: &str, value: Option<&nsh_core::JsonValue>) {
        if name == "sessionId" && let Some(id) = value.and_then(nsh_core::JsonValue::as_u64) {
            self.bind_session(id as u32);
        }
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        self.inner.render(
            frame.device(), frame.queue(), frame.target(),
            frame.format(), frame.width(), frame.height(), frame.encoder(),
        );
        if self.stats_changed() {
            frame.emit("stats", self.stats_payload(frame.width(), frame.height(), frame.scale()));
        }
    }
}
```

**3. `SessionStore` HMR 会话保活与 TSX 视口/测试骨架（`bridge.rs` + `App.tsx` + `App.test.tsx`）**

```rust
// Rust 侧全局 SessionStore：按 sessionId 托管 Arc<Mutex<StudioController>>、SharedViewportState 与 WakerHandle
static STORE: OnceLock<Mutex<SessionStore>> = OnceLock::new();

#[class]
pub struct StudioBridge { session: ViewportSession }

#[class]
impl StudioBridge {
    pub fn new() -> Self { Self { session: create_session() } }
    #[getter] pub fn session_id(&self) -> u32 { self.session.id }
    pub fn set_denier(&self, denier: f64) -> f64 {
        let applied = self.session.update_denier(denier as f32);
        self.session.waker.wake(); // 仅唤醒 wgpu 重绘，不重建设备
        applied as f64
    }
}
```

```tsx
// App.tsx：顶层单例 bridge + gpuView("reachin.viewport") + 半透明 HUD 子节点合成
const ReachinViewport = gpuView<{ sessionId: number }, { stats: ViewportStats }>(
  "reachin.viewport",
  { props: ["sessionId"], events: ["stats"] },
);
const bridge = new StudioBridge(); // 置于模块顶层（或按固定 sessionId 复用），避免 HMR 重建 D3D12
```

```tsx
// App.test.tsx：无头 QuickJS UI 交互回归（nsh/test，单次执行 34–46 ms）
import { expect, open, test } from "nsh/test";

test("updates denier and camera through StudioBridge", async () => {
  const app = await open("./App.tsx", { platform: "windows", width: 1200, height: 760 });
  await app.press("80D");
  await app.waitFor("Denier: 80D · recipe_rev=2 · cam_rev=1");
  await app.wheel("id:viewport", { y: -120 });
  await app.waitFor("Denier: 80D · recipe_rev=2 · cam_rev=2");
  expect(app.shows("Denier: 80D")).toBe(true);
});
```

**4. 标准本地验证与打包命令（前提：安装与 `nsh-core` 同版本的 `nsh` CLI `0.11.1`）**

```powershell
# 1. Rust 检查 + 生成 .nsh/types/*.d.ts + Go TypeScript 7 静态类型检查
nsh check apps/reachin-studio

# 2. Rust 单测 + 无头 QuickJS TSX UI 测试
nsh test apps/reachin-studio

# 3. 启动 Win32 + D3D12 宿主并开启 53–69 ms TSX 热更新（快速无 fat-LTO 发布测试可用 --release）
nsh run apps/reachin-studio

# 4. 打包便携版 Windows 发布目录与 .zip（务必显式传入 -o）
nsh package apps/reachin-studio --target windows -o apps/reachin-studio/.nsh/out
```

### 4.4 诚实的已知权衡与缓解措施

1. **`nsh check` / `nsh test` 始终调用 Cargo**：当 `nsh.json` 配置 `"rust"` 时，两条命令均会先执行 `.nsh/rust/describe` 与 `.nsh/rust/test` 的 Cargo 检查/编译。因此纯 TSX CI lane 若无缓存并非零 Rust 编译；**缓解**：CI 缓存 `.nsh/rust` + Studio `target/` + NSH 工具缓存（Go `tsc 7.0.2`），将热缓存耗时压至 `~15s`（`nsh check` `~10.2s` + `nsh test` `4.2–6.8s`），冷未命中约 `5m 31s` 但仍跳过 7-crate 核心与全部 6 个 Blender 任务。
2. **`nsh package` 强制 `lto = "fat"` 与默认 `-o` 路径**：`nsh package --target windows` 内置 `[profile.runner]` 强制 `lto = "fat"` 与 `codegen-units = 1`（冷构建 `9m 4s`，热打包 `5.82s`），且默认输出到当前工作目录的 `.nsh/out`；**缓解**：所有脚本显式传入 `-o apps/reachin-studio/.nsh/out`，本地快速 Release 验证改用 `nsh run --release`。
3. **`nsh` CLI 与 Crate 版本强绑定**：`nsh` CLI 必须与 `nsh-core` 同为 `0.11.1`；**缓解**：CI 与本地脚本锁定预编译 `nsh 0.11.1`（SHA256 校验，或回退 `cargo install nsh-cli --version 0.11.1 --locked`）。
4. **HMR 会话稳定性与 `CARGO_TARGET_DIR`**：组件体内重复 `new StudioBridge()` 会导致热更新重建渲染器；**缓解**：固定于模块顶层或由 Rust `SessionStore` 按稳定 `sessionId` 托管。另注：自定义 Cargo 包装器若忽略 `--target-dir`，NSH 会回落至 `.nsh/rust/target`（已涵盖在 `.nsh/` 忽略规则中）。

## 5. 最终决策与四层解耦边界

### 5.1 采纳方案与四层解耦结构

正式采纳 **Option A（NSH `0.11.1` Native TSX + QuickJS Hybrid）**，将 Studio 拆分为四层单向依赖架构：

```mermaid
flowchart TD
    UI["apps/reachin-studio/ui/ (模块化 TSX 视图 + 2D Canvas 曲线)"] --> BR["apps/reachin-studio/src/bridge/mod.rs (薄 #[native_module] / SessionStore / 7 项原生对话框)"]
    BR --> CTL["apps/reachin-studio/src/controller/* (纯 Rust 零 NSH StudioController + WearController + DTO)"]
    BR --> VP["apps/reachin-studio/src/viewport.rs (GpuRegistry::gpu_renderer 适配层)"]
    CTL --> CORE["crates/reachin-core, body, geometry, textile, export"]
    CTL --> GPU["crates/reachin-gpu (纯 wgpu 30 StockingRenderer, 零 NSH)"]
    VP --> GPU
```

| 层次 | 路径 | 职责与硬边界 |
| --- | --- | --- |
| **渲染核心层** | `crates/reachin-gpu` | 纯 `wgpu 30` 渲染与光学诊断；零 NSH 依赖；保持 D3D12 稳态 `19 + N` 绑定组与零高频分配 |
| **纯 Rust 控制器层** | `apps/reachin-studio/src/controller/*` | 零 NSH 依赖；封装 `StudioCtx` 全部 22 个状态字段、`WearController`（`windows-static-wear-replay`）、10 项延迟滑块草稿、配方/人台/配饰/导出逻辑及截面与张力曲线 DTO |
| **薄原生桥接层** | `apps/reachin-studio/src/bridge/mod.rs` + `viewport.rs` | `#[native_module]`/`#[class]` 导出类型安全接口；`SessionStore` 保活会话；桥接 7 项原生文件/目录对话框；主通道经 `GpuFrame::emit("stats")` 回推，辅以 TSX 侧幂等回退同步（挂载后 `250 ms` + 变更后 `80 ms` 防抖，仅差异变化时更新快照） |
| **TSX 表现层** | `apps/reachin-studio/ui/` + `App.tsx` | 模块化桌面面板、视口手势绑定、半透明 HUD 与 2D Canvas 截面/张力曲线；零 Node.js / npm 依赖 |

### 5.2 独立 Studio Cargo Workspace 与 `Launch-Studio.cmd`

1. **Workspace 剥离（PR 2.2）**：
   - 根 `Cargo.toml`：`members` 缩减为 8 个核心 crate，增设 `exclude = ["apps/reachin-studio"]`，移除 4 个 `nsh-*` 依赖；刷新根 `Cargo.lock` 彻底剥离 NSH 依赖树。
   - `apps/reachin-studio/Cargo.toml`：声明独立 `[workspace]`、维护独立 `apps/reachin-studio/Cargo.lock`，并增加 `serde = { version = "1", features = ["derive"] }`。
   - `.gitignore` 增加 `/apps/reachin-studio/target`（及 PR 3.0 增补 `/apps/reachin-studio/.nsh`）；更新 `AGENTS.md` 记录八成员根工作区、独立 Studio 验证命令及“核心 crate 依赖变动时同步刷新 `apps/reachin-studio/Cargo.lock`”规则。
2. **`Launch-Studio.cmd` 双阶段演进**：
   - **PR 2.2（纯 Rust 独立工作区）**：保留 `pushd "%~dp0"`（确保相对路径访问 `local_mannequins/`），构建/启动迁移至 `cargo.exe build/run --locked --release --manifest-path apps\reachin-studio\Cargo.toml`。
   - **PR 3.0+（Option A 混合模式）**：`--build-only` 执行 `nsh package --target windows -o apps\reachin-studio\.nsh\out`；新增 `--dev` 运行 `nsh run` 提供 `53–69 ms` TSX 热更新（快速无 fat-LTO 验证可使用 `nsh run --release`）。

### 5.3 分阶段 CI 分级隔离（保障 `FULL_RUN=true` 零中断）

为保证在 `apps/reachin-studio/ui/` 与 `nsh.json` 入库之前不破坏 `merge_group` / `push`（`main`）的 `FULL_RUN=true` 门禁，CI 改造严格分两步原子落地：

| 阶段 | `tools/ci_change_classifier.py` 规则（Fail-Closed） | 工作流与缓存改造 |
| --- | --- | --- |
| **PR 2.2**<br>（Workspace 拆离 + Rust/Blender CI 解耦） | 仅新增 `win_studio_rust`（**暂不添加 `studio_ui`**）：<br>• `apps/reachin-studio/src/**`、`apps/reachin-studio/Cargo.toml`、`apps/reachin-studio/Cargo.lock` → `tier=2`，`win_studio_rust=True`、`win_wear=True`；其余（含 `win_core`、`win_device`、`blender_native`、`cpu_rust`）全 `False`<br>• `Launch-Studio.cmd` → `tier=1`，`win_studio_rust=True`，其余全 `False`<br>• `crates/reachin-gpu/`（已核实 `crates/*` 无依赖它）→ `win_core=False`，`win_studio_rust=True`、`win_wear=True`、`win_device=True`（保留 CPU GPU 测试，`blender_native=False`）<br>• `apps/reachin-studio/` 其余任意路径 → 保守回退 `_full_run(...)` | • `windows-checks.yml` 新增 `windows-studio-rust` job 并纳入 `windows-studio-and-exports` 严格校验<br>• 升级 `Swatinem/rust-cache` `shared-key`（`windows-checks-opt1-v2`、`windows-static-wear-replay-opt1-v2`、`windows-studio-rust-opt1-v1`）<br>• `blender-native.yml` 新增 `classify` job，全部 6 个下游 job（`build-blender-artifacts`、`rust-release-controls` 与 4 个 shard）均 `needs: [classify, ...]` 并由 `blender_native == 'true'` 门控；`addon` 汇总门禁强制校验 `BLENDER_ENABLED` 与 `FULL_RUN` |
| **PR 3.0**<br>（Option A TSX 脚手架与 UI Lane 原子落地） | 随 `ui/` 与 `nsh.json` 同步新增 `studio_ui`（**零 `package.json` / Node.js 白名单**）：<br>• 纯 UI 白名单：`apps/reachin-studio/ui/src/**/*.{tsx,ts,css,svg}`、`apps/reachin-studio/ui/tests/**/*.{tsx,ts}`、`apps/reachin-studio/App.tsx`、`apps/reachin-studio/App.test.tsx`、`apps/reachin-studio/tsconfig.json` → `tier=1`，`studio_ui=True`、`cpu_docs_samples=True`，其余全 `False`（0 核心 Rust、0 `win_wear`、0 `win_device`、0 Blender）<br>• `apps/reachin-studio/nsh.json` → `tier=2`，`win_studio_rust=True`、`studio_ui=True`、`win_wear=True`<br>• Studio Rust/Cargo 与 `crates/reachin-gpu/` 变更同步追加 `studio_ui=True`<br>• `apps/reachin-studio/` 其余任意路径 → `_full_run(...)` | • `windows-checks.yml` 新增 `studio-ui-checks` job 并接入 `windows-studio-and-exports` 汇总门禁（同步扩展 `test_ci_change_classifier.py`）<br>• 锁定预编译 `nsh 0.11.1`（SHA256 校验，匹配 `nsh-core = "0.11.1"`）<br>• 缓存 `.nsh/rust` + Studio `target/` + NSH 工具缓存（Go `tsc 7.0.2`），执行 `nsh check` 与 `nsh test`（热缓存预计 `~15s`，冷未命中 `~5m 31s`） |

## 6. 分阶段迁移路线与验收门禁

| 阶段 | PR 切片 | 核心交付与必过验收门禁 |
| --- | --- | --- |
| **Phase 1** | **PR 1.1（`#399`）** | 升级 `nsh-*` 至 `0.11.1` 并完成 D3D12 `max_non_sampler_bindings = 65,536` 审计；本地与 CI Windows Studio 构建及 GPU 测试全绿 |
| **Phase 1** | **PR 1.2（本 ADR）** | 冻结 `ADR-001` 并更新 `docs/README.md` 与 `docs/STUDIO.md` 索引；`ci_change_classifier.py` 确认 `tier: 0`（`docs-only`）；样本与 OpenPBR 映射脚本通过 |
| **Phase 2** | **PR 2.1（纯 Rust 控制器抽离）** | 从 `ui.rs` 提取零 NSH 的 `StudioController` 与 `WearController`（覆盖 22 个状态字段、10 项延迟滑块、统计快照 DTO）；`windows-static-wear-replay`（`studio_replays_both_cli_fixtures`）零 `Runtime` 保持原路径通过；4 项 `industrial_panel` 测试 + 新增纯 Rust 控制器单测全部通过 |
| **Phase 2** | **PR 2.2（Workspace 拆离 + CI 解耦）** | 剥离独立 `apps/reachin-studio` Cargo Workspace 与 `Cargo.lock`；迁移 `Launch-Studio.cmd`、`AGENTS.md` 与 5 处文档命令（`README.md:19`、`docs/STATIC_WEAR_TARGETS.md:132`、`docs/INDUSTRIAL.md:8`、`docs/BUNDLE_SCATTERING.md:141`、`docs/BUNDLE_FOOTPRINT.md:71`）至 `--manifest-path apps/reachin-studio/Cargo.toml`；落地 `win_studio_rust` 与 `blender-native.yml` `classify` 门禁 |
| **Phase 3** | **PR 3.0（Option A TSX 脚手架）** | 原子落地 `nsh.json`、`tsconfig.json`、`App.tsx`、`App.test.tsx`、`bridge/mod.rs`（`SessionStore` + 7 项原生对话框）、`Launch-Studio.cmd --dev` 双模式及 `studio-ui-checks` CI lane；实测 `nsh check`、`nsh test`、D3D12 视口与 `windows-studio-and-exports` 全绿 |
| **Phase 3** | **PR 3.1+（按 Tab 渐进迁移与退役）** | 按标签页分批迁移款式、材质、配饰、人台、导出面板及 2D Canvas 截面/张力曲线；将 `ui.rs:3842-3867` 剩余 2 项单测迁入纯 Rust 模块；全部功能对等验收后退役 `ui.rs` 与旧 Rust UI 模块 |
