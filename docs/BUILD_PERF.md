# 本地构建与测试性能指南

本仓库将绝大部分集成测试合并到各 crate 的 `tests/all/main.rs`（子模块位于 `tests/all/*.rs`），以显著降低链接器调用次数与磁盘产物膨胀。以下配置面向本地开发机，**不会**强制写入受版本控制的 `.cargo/config.toml`，以免破坏缺少对应链接器的环境。

## 1. `dev` profile 说明

根 `Cargo.toml` 的 `[profile.dev]` 保持统一基线：`opt-level = 1`、`debug = "line-tables-only"`（CI 可通过 `CARGO_PROFILE_DEV_OPT_LEVEL=1`、`CARGO_PROFILE_DEV_DEBUG=0` 覆盖）。

> [!WARNING]
> **请勿在共享 CI 缓存键下直接启用 `[profile.dev.package."*"] opt-level = 2`（或按 crate 覆写 `opt-level = 2`）**。在 `#388` 的真实 CI 运行中，这类覆写导致 Windows MSVC Core 编译时间在共享缓存下从 `3m47s` 退化至 `18m10s`。若未来需要再次评估分层 profile，必须先拆分 CI 缓存键并基于第二次 warm build 实测验证。

## 2. 可选快速链接器（本地 `.cargo/config.toml`）

将以下片段按需写入**本地未跟踪**的 `.cargo/config.toml`（请勿提交到仓库）：

### Windows (MSVC) — `lld-link`

需先安装 LLVM（含 `lld-link.exe`）或确保其在 `PATH` 中，或使用 Visual Studio 的 LLVM 组件：

```toml
[target.x86_64-pc-windows-msvc]
linker = "lld-link.exe"
```

### Linux (x86_64) — `mold` 或 `lld`

推荐优先使用 `mold`（安装方式如 `sudo apt install mold`）：

```toml
[target.x86_64-unknown-linux-gnu]
linker = "clang"
rustflags = ["-C", "link-arg=-fuse-ld=mold"]
```

如果只有 `lld`（`sudo apt install lld clang`）：

```toml
[target.x86_64-unknown-linux-gnu]
linker = "clang"
rustflags = ["-C", "link-arg=-fuse-ld=lld"]
```

## 3. 使用 `cargo-nextest`

安装：

```sh
cargo install cargo-nextest --locked
```

运行 7 个 CPU crate 的测试：

```sh
cargo nextest run --locked \
  -p reachin-core -p reachin-body -p reachin-geometry -p reachin-textile \
  -p reachin-export -p reachin-ffi -p reachin-cli
```

合并后的集成测试通过模块名过滤运行，例如：

```sh
cargo test --locked -p reachin-geometry --test all reference_shell::
cargo test --locked -p reachin-textile --test all optics:: -- --skip ordered_wear_optics:: --skip wetness_optics::
cargo test --locked -p reachin-cli --test all pattern_layers::
```

以下独立测试入口保持原状，便于特定 CI 流程按需构建：

- `crates/reachin-cli/tests/single_leg_cli.rs`（`windows-checks.yml`）
- `crates/reachin-textile/tests/craft_response.rs`（`blender-native.yml`）
- `crates/reachin-gpu/tests/wgsl_binding_parity.rs`（GPU 绑定一致性）
