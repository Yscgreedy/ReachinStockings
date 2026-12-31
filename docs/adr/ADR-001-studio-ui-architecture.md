# ADR-001：ReachinStockings Studio UI 架构解耦与混合渲染方案

[文档索引](../README.md) · [架构与职责](../ARCHITECTURE.md) · [Studio 材质与预览](../STUDIO.md) · [CI 分级跳过](../CI_TIERS.md)

## 1. 状态与元数据

| 字段 | 内容 |
| --- | --- |
| 状态 | 已提议 / 部分落地（Option A）：`#406`（`nsh 0.11.1`）、`#408`（纯控制器）、`#409`（独立工作区与 CI 分流）、`#410`（NSH 0.11.1 混合 TSX 脚手架与 `studio-ui-typecheck`/`studio-ui-checks`）、`#411`（`ui.rs` 巨石拆分为 `src/ui/*.rs`）已合入 `main`；`#399`/`#400` 实机 D3D12 视口/HMR 验收及 Phase 3.1+ 标签页迁移仍开放 |
| 关联 Issue / PR | `#399`（开放中；真实 NSH 视口连续交互验收待补）、`#400`（开放中；Phase 3.1+ 迁移与退役旧视图待补） |
| 主线参考基线 | 历史源码审计基线 `main` @ `6704a17`（当时锁定 `nsh 0.11.0`）；依赖升级后 `main` @ `c9fcbeb9` 锁定 `nsh 0.11.1`；当前文档核对基线 `main` @ `d427521` |
| 本地实测环境 | 作者本地 Windows MSVC（`rustc 1.100.1`、`clippy 0.1.100`）、`nsh 0.11.1 (9b9260c)`、`NVIDIA GeForce RTX 4060 Laptop GPU (Dx12)` |
| 验收边界说明 | 本文档为纯文档决策边界修订（Tier-0 `docs-only`），不关闭 `#399` 或 `#400`。第 3 节的 D3D12 源码计数是静态估算，第 3、4 节的本地运行记录均为**作者本地 Windows MSVC + RTX 4060 Dx12 实测报告**，不等同于 GitHub Actions CI 复现夹具或跨主机长期压测验收；独立可复现性需由后续最小可运行夹具与 CI 回执补齐 |

> [!NOTE]
> Phase 1 的 Option A 验证原型（本地临时分支 `spike/studio-nsh-tsx-400`）不推送至远端仓库且在验证后清理。本文档保留作者本地实测报告、说明性结构示意与诚实权衡，供 Phase 2/3 规划评审，不依赖未推送分支链接。

## 2. 背景与痛点

1. **UI 单文件巨石阻塞迭代**：`apps/reachin-studio/src/ui.rs` 已达 `3,868` 行（`153.5 KiB`，按 `AGENTS.md` LF 字节口径统计），远超项目 `1,500` 行硬上限。每次调整面板排版、控件文案或交互状态都必须重新编译并链接 Rust 二进制，界面迭代反馈缓慢。
2. **Cargo Workspace 耦合污染核心依赖图**：`apps/reachin-studio` 当前耦合在根 `Cargo.toml` 九成员工作区中，迫使 `nsh-core`、`nsh-gpu`、`nsh-platform-macos`、`nsh-platform-windows` 及其传递依赖进入根 `Cargo.lock`。
3. **CI 变更面放大**：Studio UI 侧改动目前仍会触发 `windows-core-and-existing-gates`（8-crate 编译测试）与 `blender-native.yml`（6 个 Blender 原生任务），拖慢常规 UI 演进并消耗不必要的跨端算力。
4. **渲染核心已具备解耦前提**：`crates/reachin-gpu` 已实现零 NSH 依赖的纯 `wgpu 30` 渲染核心（`StockingRenderer`、`ViewportState`、`SharedViewportState`），桌面外壳只承担薄视口适配与交互控制职责。

## 3. 架构约束与不可妥协底线

### 3.1 核心 Crate 边界与前置依赖

- `crates/reachin-gpu` 保持零 NSH 依赖（纯 `wgpu 30`），不引入任何 UI 框架、JS 运行时或宿主 SDK 类型。
- `crates/reachin-export` 保持零 `wgpu` 依赖；`crates/reachin-ffi` 保持宿主对象与 GPU 设备类型隔离。
- **前置门禁**：历史基线 `main`（`6704a17`）锁定 `nsh 0.11.0`；依赖升级 PR `#406` 已合入 `main`（`c9fcbeb9`），使 Phase 2/3 的 `nsh 0.11.1` 依赖前置具备。`#399` 尚未关闭，真实 NSH D3D12 视口连续缩放、高频交互切换与 `device-loss` 稳定性仍为 Phase 2/3 的实机验收条件，不以合入升级或 CI 全绿替代。

### 3.2 Windows D3D12 绑定槽位硬上限（`#399` 静态源码估算与验收边界）

`nsh 0.11.1`（`nsh-engine-0.11.1/src/gpu.rs:170-177` 与 `nsh-gpu-0.11.1/src/lib.rs:46-50`）在 D3D12 后端将同一设备下共享的 `max_non_sampler_bindings` 上限收紧至 `65,536`。对 `crates/reachin-gpu/src/renderer.rs` 全部 5 处 `create_bind_group_layout` / 生产 `create_bind_group` 以及 `apps/reachin-studio/src/viewport.rs` 的**单个 `StockingRenderer` 静态稳态估算**如下：

| 分配点 | 触发时机与释放方式 | 绑定组数 | 非采样器槽位 |
| --- | --- | ---: | ---: |
| `renderer.rs` `prepare()`（`L503–634`） | 设备初始化一次；3 个常驻 `bgl` 组（`body_bg`、`stocking_bg`、`stocking_hdr_bg`）× 3 | `3` | `9` |
| `renderer.rs` `ensure_depth()`（`L1561–1868`） | 视口 `(w, h)` 变化时原地替换并释放旧组；3 `ext_bgl`(×4) + 5 `bloom_down_bgs`(×2) + 4 `bloom_up_bgs`(×2) + 3 `post_bgl`(×4) + 1 `sss_bg`(×3) | `16` | `45` |
| `renderer.rs` `upload_accessory_batches()`（`L1920–1990`） | 由 `mesh_key`（`renderer.rs:2092–2131`，覆盖轮廓 `silhouette`、接触 `contact`、人台来源/修订与配饰几何 `accessories_geo`）触发网格重建时，先调用 `self.accessory_batches.clear()` 释放旧组，再为每个非空索引批次重建 `N` 个 `bgl` 组 × 3 | `N` | `3N` |
| `apps/reachin-studio/src/viewport.rs`（`NshStockingAdapter`） | 薄适配层，无自定义绑定组 | `0` | `0` |
| **仅 Uniform / 材质类切换**（不触发 `mesh_key` 变更的 OpenPBR/外观参数、配饰材质、姿态动力学参数、纤维束散射与过滤开关、HDRI/光照/旋转/曝光） | 经 `queue.write_buffer` 或 `upload_ibl`（`L1030–1089`）原地 `queue.write_texture` 更新常驻资源，**仅此类纯 Uniform/材质切换不新增 BindGroup** | `0` | `0` |
| **单渲染器稳态估算合计** | 全部 `BindGroupLayoutEntry` 均为 `count: None`（零 bindless 数组） | **`19 + N`** | **`54 + 3N`** |

> [!IMPORTANT]
> **事实边界与持续验收条件**：
> 1. `54 + 3N` 仅是**单个 `StockingRenderer` 的静态稳态估算**，**不是**整个 D3D12 设备的全局峰值（未计入 NSH UI/HUD 渲染器自身分配、多视口并发或帧队列中尚未回收的在途 GPU 资源）。
> 2. 占 `65,536` 上限的占比随非空配饰批次数 `N` 线性增长：仅当 `N <= 3` 时低于 `0.1%`（`N = 3` 为 `63 / 65,536 ≈ 0.096%`），`N = 4` 时即达 `66 / 65,536 ≈ 0.101%`；当 `mesh_key` 覆盖的轮廓、接触或配饰几何变化触发重建时，会释放并重建全部非空配饰批次的 `BindGroup`。
> 3. 静态源码计数**不等同于**设备级峰值证明：持续窗口缩放（连续 resize）、高频交互切换（含几何/配饰重建）、设备级峰值分配观测以及 `device-loss` 稳定性，仍作为未结 `#399` 及后续 Studio 迭代的持续验收条件，而非已完成终验的静态结论。

作者本地 Windows MSVC + `NVIDIA GeForce RTX 4060 Laptop GPU (Dx12)` 实跑记录（`nsh-* 0.11.1` 分支）：
- `cargo test --locked -p reachin-studio`：`27 passed; 0 failed; 1 ignored`（`ui::wear::tests::studio_replays_both_cli_fixtures`，需 400 mm 夹具包）。
- `.\Launch-Studio.cmd --build-only`（Release 构建）：通过（`3m 16s`）。
- `cargo clippy --locked -p reachin-studio --no-deps --all-targets -- -D warnings`：`0` 警告。
- `WGPU_BACKEND=dx12 REACHIN_REQUIRE_TEST_GPU=1` 下 `reachin-gpu`：`renderer::filament_tests::filament_frame_times`（`1/1` 通过）与 `renderer::tests:: -- --test-threads=1`（`29/29` 通过；多线程并发建设备曾出现卡顿，`--test-threads=1` 稳定通过）。 两项测试各自申请独立 `wgpu` 设备（`renderer.rs:3121–3137`、`renderer/filament_tests.rs:264–287` 的 `DeviceDescriptor ..Default::default()`），不覆盖 `viewport.rs:192–223` 实际由 NSH `GpuContext` / `GpuFrame` 提供的 `65,536` 上限设备。`#399` 仍需在真实挂载 Studio 视口记录 Dx12 适配器、实际设备限制及反复材质参数、几何/配饰切换、窗口缩放后的正常出帧与无 device lost。

### 3.3 行为不变量、体积预算与 CI Fail-Closed 底线

1. **穿着回放与工业测试零回归**：保留 `windows-static-wear-replay`（精确测试名 `ui::wear::tests::studio_replays_both_cli_fixtures`）的 NSH `Runtime` / 真实 `Panel` 动作与信号路径：旧测试在 `Runtime` 内直接创建 `Panel`、写入输入 `Signal`、调用 `Panel::run` / `refresh` 并读取输出信号，验证双腿 400 mm 夹具及 CLI 报告字节一致性（不挂载 `Panel::view`，亦不运行实际 GUI 事件循环）；另增或组合无 NSH 的纯 Rust `WearController` 回放测试。仅在等价 TSX 绑定层回归已覆盖同样输入、动作、输出与 CLI 字节并真实进入门禁后，方可替换旧面板测试。保留 `apps/reachin-studio/src/ui/industrial_panel/tests.rs` 全部 4 项测试，并在退役 `ui.rs` 前将 `ui.rs:3842-3867` 的 2 项测试（`optics_export_hint_requires_explicit_resolution_choice`、`editor_preserves_all_srgb_channel_values`）迁入纯 Rust 模块。
2. **`StudioCtx` 22 个状态字段与副作用不变量**：控制器必须完整承接 `apply_preset`（保留当前人台、按 `keep_accessories_on_preset` 决定配饰选中状态、重置 `denier_linked = true`）、`set_loaded_recipe`（原子更新视口并复位 `active_preset` / `body_input_draft` / `industrial_draft` / `render_budget_target` / `render_budget_error`）、10 项 `deferred_slider`（`relaxed_circumference_mm`、`relaxed_length_mm` 与 8 项 `response[0..8]` 拖动暂存/松手提交）、`BundlePreview::from_env()`、`set_denier_linked(true)` 立即调用 `sync_denier_from_industrial()`、`toggle_static_contact()`、`last_top_color`（初值 `[0.22, 0.055, 0.085]`）/`last_pattern_color`（初值 `[0.12, 0.10, 0.11]`）开关恢复，以及配饰套装打开/应用后的选中与 `export_status` 回写。
3. **文件体积预算与 Split-on-Touch**：严格执行 `AGENTS.md`（新非生成源文件 `400–800` 行，硬上限 `1,500` 行 / `60 KiB`，测试文件上限 `1,800` 行；改动遗留巨石前先提取内聚子模块）。
4. **CI Fail-Closed**：`merge_group`、`push`（`main`）与 `workflow_dispatch` 始终 `FULL_RUN=true`；任何未显式列入白名单的路径必须保守回退全量运行。

## 4. 候选方案对比、Option A 本地实测报告与结构示意

### 4.1 候选方案对比

| 维度 | Option A：NSH `0.11.1` Native TSX + QuickJS Hybrid（采纳方向） | Option B：Tauri v2 + WebView2 / 前端栈 | Option C：纯 Rust NSH 模块化拆分 |
| --- | --- | --- | --- |
| **UI 热更新反馈** | 作者本地原型测得 **`53–69 ms`** 端到端热更新，0 Rust 重编 | 前端 Vite HMR 快，但 Rust 桥接与窗口事件仍需重编 | 每次 UI 改动均需 Rust 重编与重链（秒级至数十秒） |
| **3D `wgpu` 视口合成** | 同进程原生共享 `wgpu 30`（`GpuRegistry::gpu_renderer`），半透明 HUD 直接子节点合成，无透明穿透坑 | WebView2 与独立 `wgpu` 表面存在 Z-order、鼠标穿透、DPI 同步与共享纹理复杂度 | 原生支持，现状已验证 |
| **工具链与运行时依赖** | **零 Node.js / npm / `node_modules`**；`nsh-cli` 内置打包与 QuickJS-NG，`nsh check` 自动拉取 Go 原生 `tsc 7.0.2`（`9.3 MB`） | 引入 Node.js、npm/pnpm、WebView2 系统运行时及两套构建链 | 仅需 Rust/Cargo，但无法解决 UI 热更新与声明式开发瓶颈 |
| **类型安全与无头测试** | `#[native_module]` 自动生成 `.d.ts` + Go `tsc 7.0.2` + `nsh-testing` 无头 QuickJS UI 测试（作者本地测得 `34–46 ms`） | 需自行维护 IPC 类型与 WebDriver/Playwright 端到端测试 | 依赖 Rust 挂载测试，交互回归编写成本高 |
| **现有资产复用与迁移风险** | 直接复用现有 `nsh-* 0.11.1` 与 `StockingRenderer`，按 Tab 渐进迁移 | 需推翻 `nsh` 窗口/GPU 集成重写宿主壳层 | 短期风险最低，但长期保留 Rust 手写 UI 布局债务 |

### 4.2 Option A 作者本地 Windows MSVC 实测报告

以下指标为**作者本地 Windows MSVC + `NVIDIA GeForce RTX 4060 Laptop GPU (Dx12)` 实测报告**（采集自隔离的 12 文件垂直切片原型，独立 `[workspace]`、零改动根 `Cargo.toml` / `Cargo.lock` 与 `ui.rs`，工具链 `rustc 1.100.1`、`nsh 0.11.1 (9b9260c)`）。这些数据**尚未通过 GitHub Actions CI 夹具独立复现**；Phase 3 落地时需提交最小可运行夹具与 CI 回执以建立独立可复现基线：

| 验证维度 | 作者本地实测报告 | 观测细节 |
| --- | --- | --- |
| **NSH `0.11.1` 生态可用性** | **PASS（本地验证）** | `nsh-core`、`nsh-gpu`（原生 `wgpu 30`）、`nsh-js`、`nsh-cli`、`nsh-testing`、`nsh-macros`、`nsh-engine`、`nsh-platform-windows`、`nsh-windows-host`、`nsh-windows-app` 均已发布 crates.io `0.11.1`；预编译 `nsh-windows-x86_64.zip`（`143.7 MB`，SHA256 校验通过）可由官方 `install.ps1` 获取；**零 Node.js / npm** |
| **TSX 编辑 → HMR 热更新延迟** | **`53–69 ms` 端到端** | 3 次连续实时编辑（`nsh run --target windows --headless --trace`）：打包重建 `7–8 ms`、host turn `330 µs`、commit `300 µs`；首帧冷求值 `11.2 ms`（`eval 4.91 ms`）；0 次 Rust 重编、0 次宿主重启 |
| **真实 3D `StockingRenderer` 渲染** | **PASS（本地 D3D12）** | `GpuFrame::emit("stats")` 回传 `LOD0 5306 tris (0 quads) · LOD1 3184 · LOD2 2540`；TSX 触发 `20D -> 80D`（`recipe_rev 1 -> 2`）在输出 PNG 中呈现明显不透明度加深；拖拽轨道与滚轮缩放生效（`cam_rev 1 -> 9`） |
| **HiDPI 缩放与 HUD 合成** | **PASS（本地 D3D12）** | 窗口 `1200×760pt`（视口 `900×760pt`）精确映射 `1125×950px @ 1.25x DPI`；缩放至 `960×620pt`（视口 `660×620pt`）精确映射 `825×775px @ 1.25x DPI`；半透明 HUD（`rgba(15, 23, 42, 0.78)`）作为 `<ReachinViewport>` 子节点直接叠加，无闪烁或 Z-fighting |
| **类型生成与 `nsh check`** | **PASS（0 错误）** | 自动生成 `.nsh/types/<module>.d.ts`（含 JSDoc、getter、`dispose()`/`[Symbol.dispose]()`）与 `.nsh/tsconfig.json`；首次自动拉取 Go 原生 TypeScript `7.0.2`（`9.3 MB`、`4.4s`、SHA-512 校验）；热运行 `10.22s`（含 `cargo check` + `describe` + `< 1s` `tsc`） |
| **无头测试（`nsh test`）** | **PASS（`3/3`）** | 2 项 Rust 声明/桥接单测 + 1 项 QuickJS TSX 交互测试（覆盖 `80D` 按钮、滚轮、`Reset Camera`）；TSX 打包 `9.9–12.9 ms`（`9,016 B`），QuickJS 执行 `34–46 ms`；热运行 `4.2–6.8s`，冷构建 headless runner `5m 31s`（含 QuickJS + `nsh-base` + `reachin-gpu` 依赖 `-O3`，且与主机另一构建并发测得） |
| **冷构建与独立发布打包** | **PASS（本地构建）** | 冷构建：`describe`（`describe` profile）`1m 10s`、`describe`（`dev`）`2m 35s`、`windows-host`（dev 依赖 `-O3`）`4m 5s`、`nsh package --target windows`（内置 `lto = "fat"` + `codegen-units = 1` + `strip = true`）冷构建 **`9m 4s`**，TSX 变更热打包 **`5.82s`**（0 Rust 重编） |
| **Windows 打包产物形态** | 便携目录 + **`24.49 MB` `.zip`** | 含 `34.98 MB` `.exe` + `21.42 MB` `dxcompiler.dll` + `7.7 KB` `nsh/bundle.nshc` + `99 B` `nsh/app.json`（及 `.iss` Inno Setup 脚本），终端用户无需安装任何运行时 |

### 4.3 说明性配置与核心桥接伪码（结构示意）

> [!NOTE]
> 本节所有配置与代码片段均为**说明性伪码 / 结构示意**（省略了完整的 `SessionStore` / `ViewportSession` 实现、全部错误处理与 TSX `import` 声明），旨在说明架构边界与借用约束，不可直接当作完整可编译工程复制；真正的可独立复现夹具将在 PR 3.0 随 `studio-ui-checks` 一并入库。

**1. 最小应用配置示意**

`apps/reachin-studio/nsh.json`（有效 JSON）：

```json
{
  "name": "ReachinStockings Studio",
  "id": "com.reachinstockings.studio",
  "rust": "native"
}
```

`apps/reachin-studio/tsconfig.json`（有效 JSON）：

```json
{
  "extends": "./.nsh/tsconfig.json",
  "include": ["**/*.ts", "**/*.tsx"]
}
```

`apps/reachin-studio/native/Cargo.toml` 关键依赖示意（若 `nsh.json` 设 `"rust": "."` 指向 `apps/reachin-studio/Cargo.toml`，路径改为 `../../crates/*`）：

```toml
[workspace]
resolver = "2"
members = ["."]

[package]
name = "reachin-studio-native"
version = "0.1.0"
edition = "2024"
license = "MIT OR Apache-2.0"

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

**2. 原生模块注册与 `GpuRenderer::render()` 借用模式示意**

以下 `render()` 严格遵循现役 [`apps/reachin-studio/src/viewport.rs`](../../apps/reachin-studio/src/viewport.rs)（`L215–223`）已验证的借用顺序：先克隆 `device`/`queue`/`target` 并读取标量 `format`/`width`/`height`/`scale`，再获取可变借用 `frame.encoder()`，避免对 `frame` 同时存在不可变与可变借用：

```rust
// 说明性伪码：省略模块导入与内部结构体定义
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
        // 严格对齐 apps/reachin-studio/src/viewport.rs:215-223 的已验证借用顺序
        let device = frame.device().clone();
        let queue = frame.queue().clone();
        let target = frame.target().clone();
        let format = frame.format();
        let width = frame.width();
        let height = frame.height();
        let scale = frame.scale();
        let encoder = frame.encoder();
        self.inner
            .render(&device, &queue, &target, format, width, height, encoder);

        if let Some(payload) = self.take_changed_stats(width, height, scale) {
            frame.emit("stats", payload);
        }
    }
}
```

**3. 桥接类、TSX 视口与无头测试伪码示意**

```rust
// 说明性伪码：Rust 侧宿主 SessionStore 负责会话保活（具体键策略见第 4.4 节工程要求）
static STORE: OnceLock<Mutex<SessionStore>> = OnceLock::new();

#[class]
pub struct StudioBridge { session: ViewportSession }

#[class]
impl StudioBridge {
    pub fn attach_or_create(session_key: String) -> Self { /* 查表复用或初始化 */ }
    #[getter] pub fn session_id(&self) -> u32 { self.session.id }
    pub fn set_denier(&self, denier: f64) -> f64 {
        let applied = self.session.update_denier(denier as f32);
        self.session.waker.wake();
        applied as f64
    }
}
```

```tsx
// 说明性伪码（省略 import）：gpuView 绑定与半透明 HUD 子节点合成
const ReachinViewport = gpuView<{ sessionId: number }, { stats: ViewportStats }>(
  "reachin.viewport",
  { props: ["sessionId"], events: ["stats"] },
);
// 必须绑定稳定宿主 sessionKey，而不是依赖 JS 模块顶层副作用不被 HMR 重执行
const bridge = StudioBridge.attachOrCreate("studio-main");
```

```tsx
// 说明性伪码：无头 QuickJS UI 交互测试骨架（nsh/test）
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

# 3. 启动 Win32 + D3D12 宿主并开启 TSX 热更新（跳过 fat-LTO 可加 --release）
nsh run apps/reachin-studio

# 4. 打包便携版 Windows 发布目录与 .zip（务必显式传入 -o）
nsh package apps/reachin-studio --target windows -o apps/reachin-studio/.nsh/out
```

### 4.4 诚实的已知权衡、工程要求与缓解措施

1. **HMR 跨重载会话不变量（待 Phase 3 工程化实现的要求，而非已验证单例方案）**：
   - 在 TSX 模块顶层直接调用 `new StudioBridge()`（其内部每次 `create_session()`）在 HMR 模块重载时**可能被重新求值**，并不能仅靠“放到模块顶层”就保证单例保活或阻止新会话创建。
   - **Phase 3 工程要求**：必须在 Rust 宿主侧建立基于稳定 `sessionKey`（如 `"studio-main"`）的 `SessionStore` 复用与状态重放不变量——TSX 模块热重载后重新附着到已有 `Arc<Mutex<StudioController>>` 与 `SharedViewportState`，确保 `StockingRenderer` 不被销毁重建且 UI 快照与当前配方/相机修订号一致；该行为必须在 PR 3.0 的 HMR 测试中显式验证。
2. **`nsh check` / `nsh test` 始终调用 Cargo**：当 `nsh.json` 配置 `"rust"` 时，两条命令均会先对 `.nsh/rust/describe` 与 `.nsh/rust/test` 调用 Cargo。纯 TSX CI lane 若无缓存并非零 Rust 编译；**缓解**：CI 缓存 `.nsh/rust` + Studio `target/` + NSH 工具缓存（Go `tsc 7.0.2`），热缓存预计 `~15s`，冷未命中约 `5m 31s`。
3. **`nsh package` 强制 `lto = "fat"` 与默认 `-o` 路径**：`nsh package --target windows` 内置 `[profile.runner]` 强制 `lto = "fat"` 与 `codegen-units = 1`（作者本地冷构建 `9m 4s`，热打包 `5.82s`），且默认输出到当前工作目录 `.nsh/out`；**缓解**：所有脚本显式传入 `-o apps/reachin-studio/.nsh/out`，本地快速 Release 验证改用 `nsh run --release`。
4. **`nsh` CLI 与 Crate 版本强绑定及 `CARGO_TARGET_DIR`**：`nsh` CLI 必须与 `nsh-core` 同为 `0.11.1`（CI 固定 SHA256 校验的预编译包或 `cargo install nsh-cli --version 0.11.1 --locked`）；自定义 Cargo 包装器若忽略 `--target-dir`，NSH 会回落至 `.nsh/rust/target`（须纳入 `.nsh/` 忽略规则）。

## 5. 最终决策与四层解耦边界

### 5.1 采纳方案与四层解耦结构

依赖升级 PR `#406` 已合入主线（`c9fcbeb9`）；`#399` 实机视口验收仍须补齐。在此前提下，采纳 **Option A（NSH `0.11.1` Native TSX + QuickJS Hybrid）** 作为目标演进方向，将 Studio 拆分为四层单向依赖架构：

```mermaid
flowchart TD
    UI["apps/reachin-studio/ui/ (模块化 TSX 视图 + 2D Canvas 曲线)"] --> BR["apps/reachin-studio/src/bridge/mod.rs (薄 #[native_module] / 宿主 SessionStore / 7 项原生对话框)"]
    BR --> CTL["apps/reachin-studio/src/controller/* (纯 Rust 零 NSH StudioController + WearController + DTO)"]
    BR --> VP["apps/reachin-studio/src/viewport.rs (GpuRegistry::gpu_renderer 适配层)"]
    CTL --> CORE["crates/reachin-core, body, geometry, textile, export"]
    CTL --> GPU["crates/reachin-gpu (纯 wgpu 30 StockingRenderer, 零 NSH)"]
    VP --> GPU
```

| 层次 | 路径 | 职责与硬边界 |
| --- | --- | --- |
| **渲染核心层** | `crates/reachin-gpu` | 纯 `wgpu 30` 渲染与光学诊断；零 NSH 依赖；持续满足 D3D12 绑定上限与交互/缩放稳定性验收 |
| **纯 Rust 控制器层** | `apps/reachin-studio/src/controller/*` | 零 NSH 依赖；封装 `StudioCtx` 全部 22 个状态字段、`WearController`（纯 Rust 回放独立于 `Panel` 动作/信号层 `windows-static-wear-replay`）、10 项延迟滑块草稿、配方/人台/配饰/导出逻辑及截面与张力曲线 DTO |
| **薄原生桥接层** | `apps/reachin-studio/src/bridge/mod.rs` + `viewport.rs` | `#[native_module]`/`#[class]` 导出类型安全接口；基于稳定 `sessionKey` 的宿主 `SessionStore` 满足 HMR 不变量；桥接 7 项原生文件/目录对话框；主通道经 `GpuFrame::emit("stats")` 回推，辅以 TSX 侧幂等回退同步（挂载后 `250 ms` + 变更后 `80 ms` 防抖，仅差异变化时更新快照） |
| **TSX 表现层** | `apps/reachin-studio/ui/` + `App.tsx` | 模块化桌面面板、视口手势绑定、半透明 HUD 与 2D Canvas 截面/张力曲线；零 Node.js / npm 依赖 |

### 5.2 独立 Studio Cargo Workspace 与 `Launch-Studio.cmd`

1. **Workspace 剥离与根继承项完整迁移（PR 2.2）**：
   - 根 `Cargo.toml`：`members` 缩减为 8 个核心 crate，增设 `exclude = ["apps/reachin-studio"]`，移除 4 个 `nsh-*` 依赖；通过 Cargo 刷新根 `Cargo.lock` 剥离 NSH 依赖树。
   - `apps/reachin-studio/Cargo.toml` 脱离根 `[workspace]` 时，必须显式迁入当前全部由根工作区继承的包元数据与依赖声明（不再使用 `.workspace = true`）：
     - 包元数据：`edition = "2024"`、`version = "0.1.0"`、`license = "MIT OR Apache-2.0"`；
     - 通用依赖：`nsh-core = "0.11.1"`、`nsh-gpu = "0.11.1"`、`serde_json = "1"`、`serde = { version = "1", features = ["derive"] }`；
     - 平台依赖：`nsh-platform-macos = { version = "0.11.1", default-features = false, features = ["shader"] }`、`nsh-platform-windows = { version = "0.11.1", default-features = false, features = ["shader"] }`；
     - 生成并提交独立 `apps/reachin-studio/Cargo.lock`。
   - `.gitignore` 增加 `/apps/reachin-studio/target`（及 PR 3.0 增补 `/apps/reachin-studio/.nsh`）；更新 `AGENTS.md` 记录八成员根工作区、独立 Studio 验证命令及“核心 crate 依赖变动时同步刷新 `apps/reachin-studio/Cargo.lock`”规则。
2. **`Launch-Studio.cmd` 与既有 Windows 门禁衔接**：
   - **PR 2.2（纯 Rust 独立工作区）**：保留 `pushd "%~dp0"`（确保相对路径访问 `local_mannequins/`），构建/运行切换至 `cargo.exe build/run --locked --release --manifest-path apps\reachin-studio\Cargo.toml`。同步确保 CI 中的 `Launch-Studio.cmd --help`、独立 Studio 构建/测试与 `windows-static-wear-replay` 全部显式传入 `--manifest-path apps/reachin-studio/Cargo.toml`，且 `windows-core-and-existing-gates` 中面向共享核心的 FFI/CLI/导出门禁保持完整不受破坏。
   - **PR 3.0+（Option A 混合模式）**：`--build-only` 执行 `nsh package --target windows -o apps\reachin-studio\.nsh\out`；新增 `--dev` 运行 `nsh run` 提供 TSX 热更新（快速无 fat-LTO 验证可使用 `nsh run --release`）。

### 5.3 分阶段 CI 分级隔离与传递闭包约束

为避免在 TSX 脚手架入库前破坏 `FULL_RUN=true` 门禁，CI 改造严格分 **PR 2.2** 与 **PR 3.0** 两步实施，并遵守以下硬性约束：

1. **常驻信号与严格汇总门禁永不跳过**：无论哪一层路径变更，分类器始终保留 `cpu_docs_samples=True` 与由各 Windows lane 派生计算的 `win_any`；`classify`、`docs-and-samples` 以及全部严格汇总门禁（`asset-tests`、`windows-studio-and-exports`、`addon`）始终执行并校验各受控 lane 的实际状态与 `FULL_RUN` 契约。
2. **先证依赖闭包、再削减现有 Lane**：现行 `tools/ci_change_classifier.py` 中，`apps/reachin-studio/` 当前触发 `cpu_python_qa`，`crates/reachin-gpu/` 当前触发 `cpu_python_qa`、`cpu_rust` 与 `cpu_gpu_cpu_tests`。任何未来 PR 欲为 Studio 或 GPU 路径关闭 `python-qa`、`gpu-cpu-controls` 等既有 lane 前，必须在对应 PR 中**实证其依赖闭包**（确认被跳过 lane 内无脚本或源码检查消费该路径），否则保持开启。
3. **新增 Studio CI 门禁必须覆盖完整上游传递闭包**：`win_studio_rust`（PR 2.2）与 `studio_ui`（PR 3.0）绝不仅仅由 `apps/reachin-studio/` 与 `crates/reachin-gpu/` 触发，还必须覆盖：
   - 全部上游传递依赖 crate：`crates/reachin-core/`、`crates/reachin-body/`、`crates/reachin-geometry/`、`crates/reachin-textile/`、`crates/reachin-export/`、`crates/reachin-gpu/`；
   - 根 `Cargo.toml` / `Cargo.lock` 及 `GLOBAL_FULL_RUN_EXACT` 中的全部全局失效输入；
   - 全部 `FULL_RUN=true` 事件（`merge_group`、`push` (`main`)、`workflow_dispatch`）。

| 阶段 | `tools/ci_change_classifier.py` 增量规则（Fail-Closed） | 工作流、Manifest 与缓存改造 |
| --- | --- | --- |
| **PR 2.2**<br>（Workspace 拆离 + Rust/Blender CI 解耦） | 仅新增 `win_studio_rust`（**暂不引入 `studio_ui`**），更新 `win_any` 派生式纳入 `win_studio_rust`：<br>• `apps/reachin-studio/src/**`、`apps/reachin-studio/Cargo.toml`、`apps/reachin-studio/Cargo.lock` → `tier=2`，`win_studio_rust=True`、`win_wear=True`、`cpu_docs_samples=True`、`win_any=True`（`win_core=win_device=blender_native=False`；`cpu_python_qa` 仅在实证无消费后方可关闭）<br>• `Launch-Studio.cmd` → `tier=1`，`win_studio_rust=True`、`cpu_docs_samples=True`、`win_any=True`<br>• 上游传递闭包 `crates/reachin-{core,body,geometry,textile,export,gpu}/` 与 `GLOBAL_FULL_RUN_EXACT` → 均保持 `win_studio_rust=True`（其中 `reachin-gpu` 保留 `cpu_python_qa`/`cpu_rust`/`cpu_gpu_cpu_tests`/`win_wear`/`win_device` 直到另有闭包证明，仅将 Studio 构建从 `win_core` 迁至 `win_studio_rust`）<br>• `apps/reachin-studio/` 其余未分类路径 → 保守回退 `_full_run(...)` | • `windows-checks.yml` 新增 `windows-studio-rust` job（显式 `--manifest-path apps/reachin-studio/Cargo.toml` 执行构建/测试与 `Launch-Studio.cmd --help`）并纳入 `windows-studio-and-exports` 严格校验<br>• `windows-static-wear-replay` 显式改用 `--manifest-path apps/reachin-studio/Cargo.toml`；`windows-core-and-existing-gates` 保留完整 7-crate 核心（`reachin-core`、`body`、`geometry`、`textile`、`export`、`ffi`、`cli`；第 8 个根 crate `reachin-gpu` 继续由 `windows-required-device-bundle` 覆盖）、Windows FFI DLL Python ABI 与 CLI/Unicode 导出门禁<br>• 升级 `Swatinem/rust-cache` `shared-key`（`windows-checks-opt1-v2`、`windows-static-wear-replay-opt1-v2`、`windows-studio-rust-opt1-v1`）<br>• `blender-native.yml` 新增 `classify` job，全部 6 个下游 job 以 `needs: [classify, ...]` 受 `blender_native == 'true'` 门控；`addon` 强制校验 `BLENDER_ENABLED` 与 `FULL_RUN` |
| **PR 3.0**<br>（Option A TSX 脚手架与 UI Lane 原子落地） | 随 `ui/`、`App.tsx` 与 `nsh.json` 原子新增 `studio_ui`（零 `package.json`/Node.js 白名单），并纳入 `win_any`：<br>• 纯 UI 白名单：`apps/reachin-studio/ui/src/**/*.{tsx,ts,css,svg}`、`apps/reachin-studio/ui/tests/**/*.{tsx,ts}`、`apps/reachin-studio/App.tsx`、`apps/reachin-studio/App.test.tsx`、`apps/reachin-studio/tsconfig.json` → `tier=1`，`studio_ui=True`、`cpu_docs_samples=True`、`win_any=True`（跳过核心 Rust、`win_device` 与 Blender；仅在 TSX 绑定层等价回放门禁实际覆盖第 3.3 节契约后，方可对纯 UI 白名单跳过独立 `win_wear` lane；`cpu_python_qa` 仅在闭包实证后关闭）<br>• `apps/reachin-studio/nsh.json` → `tier=2`，`win_studio_rust=True`、`studio_ui=True`、`win_wear=True`<br>• Studio Rust/Cargo、全部 6 个上游传递 crate 及全局失效项 → 同步置 `studio_ui=True`<br>• `apps/reachin-studio/` 其余任意路径 → `_full_run(...)` | • `windows-checks.yml` 新增 `studio-ui-checks` job 并接入 `windows-studio-and-exports` 汇总门禁（同步扩展 `test_ci_change_classifier.py`）<br>• 锁定预编译 `nsh 0.11.1`（SHA256 校验，匹配 `nsh-core = "0.11.1"`）<br>• 缓存 `.nsh/rust` + Studio `target/` + NSH 工具缓存（Go `tsc 7.0.2`），运行 `nsh check` 与 `nsh test` 并产出独立 CI 回执 |

## 6. 分阶段迁移路线与验收门禁

| 阶段 | PR 切片 | 核心交付与必过验收门禁 |
| --- | --- | --- |
| **Phase 1** | **PR 1.1（`#399` / `#406`）** | `#406` 已升级 `nsh-*` 至 `0.11.1` 并合入 `main`（`c9fcbeb9`）；`#399` 仍开放，真实挂载 NSH D3D12 视口连续缩放/高频切换/峰值分配与 `device-loss` 验收待补（Phase 2/3 实机验收条件） |
| **Phase 1** | **PR 1.2（本 ADR，`#407`）** | 冻结 `ADR-001` 并更新 `docs/README.md` 与 `docs/STUDIO.md` 索引；`ci_change_classifier.py` 确认 `tier: 0`（`docs-only`）；样本与 OpenPBR 映射脚本通过（不关闭 `#399`/`#400`） |
| **Phase 2** | **PR 2.1（纯 Rust 控制器抽离）** | **已合入 `main`（`#408`）**。从 `ui.rs` 提取零 NSH 的 `StudioController` 与 `WearController`（覆盖 22 个状态字段、10 项延迟滑块、统计快照 DTO）；保留 `windows-static-wear-replay` 原精确路径的 `Runtime` / `Panel` 双腿 400 mm 输入、动作、输出信号与 CLI 字节验证，新增独立或组合纯控制器回放；4 项 `industrial_panel` 测试 + 新增纯 Rust 控制器单测全部通过 |
| **Phase 2** | **PR 2.2（Workspace 拆离 + CI 解耦）** | **已合入 `main`（`#409`）**。依赖升级 `#406` 已合入；保持未结 `#399` 的实机验收要求，剥离独立 `apps/reachin-studio` Cargo Workspace 与 `Cargo.lock`（完整迁入根继承元数据与依赖）；迁移 `Launch-Studio.cmd`、`AGENTS.md`、Windows CI `--manifest-path` 及 5 处文档命令（`README.md:19`、`docs/STATIC_WEAR_TARGETS.md:132`、`docs/INDUSTRIAL.md:8`、`docs/BUNDLE_SCATTERING.md:141`、`docs/BUNDLE_FOOTPRINT.md:71`）；落地覆盖上游传递闭包的 `win_studio_rust` 与 `blender-native.yml` `classify` 门禁 |
| **Phase 3** | **PR 3.0（Option A TSX 脚手架）** | **已合入 `main`（`#410`）**。落地 `nsh.json`、`tsconfig.json`、`App.tsx`、`App.test.tsx`、`bridge/mod.rs` 稳定 `sessionKey` 复用与 7 项原生对话框、`Launch-Studio.cmd --dev` 双模式及 `studio-ui-typecheck`/`studio-ui-checks` CI lane；无头测试已通过，真实 D3D12 视口与文件热更新保活仍待 `#399`/`#400` 验收 |
| **Phase 3** | **PR 3.1+（按 Tab 渐进迁移与退役）** | **进行中（`#411` 已将 `ui.rs` 拆分为 `apps/reachin-studio/src/ui/*.rs`，`ui.rs` 降至 545 行）**。按标签页分批迁移款式、材质、配饰、人台、导出面板及 2D Canvas 截面/张力曲线；将剩余单测迁入纯 Rust 模块；等价 TSX 控件绑定层回归覆盖双腿 400 mm 输入、动作、输出与 CLI 字节且全部功能对等验收后退役旧 Rust UI 模块 |


### Phase 3 退役与验收映射（#440）

旧的 Rust 壳和旧挂载测试是上文历史基线；以 Native TSX 五标签、原生桥接和纯 Rust 控制器取代它们时，以下断言不得消失。当前 Windows 门禁按精确测试名执行（不以文件中任意一个测试通过代替）：

| 旧测试 | 对应现行证据 |
| --- | --- |
| `ui::wear::tests::empty_slots_do_not_edit_or_save` | `controller::wear::tests::empty_slots_do_not_edit_or_save`（左右空槽、编辑/报告/快照拒绝且无文件）及 `App.test.tsx` 具名 mounted TSX 双侧空槽与 400mm 回放，空槽尝试如写入即造成 34 输入库存校验失败 |
| `ui::wear::tests::studio_replays_both_cli_fixtures` | 实际 `controller::wear::tests::controller_replays_both_cli_fixtures`（同次生成双侧资产、10/10 报告字节一致），以及真实 mounted TSX `mounted TSX wear replay matches both generated CLI packages`（同次 SHA、运行、尝试工件及 10/10 报告原始字节），不只是控制器回放 |
| `industrial_panel_accepts_numeric_input_units_and_preserves_provenance` | `controller::industrial::tests::industrial_numeric_units_denier_link_and_provenance_invariants` 及 `mounted TSX MaterialTab enforces all 4 industrial_panel invariants`（标称样例、单位精度、DPF、工艺/来源、非法拒绝、单丝数夹限、关联/独立旦数） |
| `industrial_panel_keeps_an_editor_after_sample_reset_and_craft_preset` | `controller::industrial::tests::sample_reset_and_craft_preset_keep_valid_draft_and_covering` 及同一 mounted MaterialTab（SCY/DCY 组分切换、复位/织法/工艺预设后的编辑器与精确规格/估算） |
| `industrial_panel_reports_the_selected_cover_process_without_conflicting_labels` | mounted MaterialTab（SCY、DCY 内/外圈数及单丝数、ACY 网络点精确数值与实际摘要、缺失工艺）及 `controller::industrial::tests::covering_reports_and_modeled_density_remain_distinct_from_optical_clamp` |
| `industrial_panel_keeps_modeled_density_distinct_from_optical_clamp` | 同一 controller + mounted MaterialTab（成纱估算 >240D、光学夹限 180D、KPI 和摘要） |
| `optics_export_hint_requires_explicit_resolution_choice`、`editor_preserves_all_srgb_channel_values` | 原断言迁移到 `controller::body_export::tests::optics_export_hint_requires_explicit_resolution_choice` 和 `controller::charts::tests::srgb_channel_roundtrip_preserves_all_bytes`，原材料八参数桥接与 mounted 逐项回归也保留 |

此替换必须同时满足真实 Windows 包生成与验证：固定 NSH 版本、每次全新输出目录、精确 app EXE（禁止选取安装器）、正确清单/字节码/归档 SHA256、真实可信 Windows 启动验证。Hosted 包内容验证不等同实机交互、HMR、GPU 或物理材料验证。
