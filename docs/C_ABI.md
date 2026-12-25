# 版本化 C ABI（v1.0.0）

[头文件](../crates/reachin-ffi/include/reachin_ffi.h) · [实现](../crates/reachin-ffi/src/lib.rs) · [生命周期测试](../crates/reachin-ffi/tests/ffi_lifecycle.rs) · [C++17 客户端](../crates/reachin-ffi/clients/cpp_client.cpp) · [Python 客户端](../crates/reachin-ffi/clients/python_client.py)

`reachin-ffi` 在 [Rust 静态资产接口](STATIC_ASSETS.md) 与 [CPU 光学参考](OPTICAL_REFERENCE.md) 之上提供薄 C ABI 共享库（`cdylib` + `rlib`），供 Blender（Python `ctypes`）与 Unreal Engine（C++）在同一进程内调用。该库不包含 `wgpu`、`nsh-*` 或任何宿主 SDK 依赖。

## 版本与兼容性

- `REACHIN_ABI_MAJOR`：破坏二进制布局或语义时递增。
- `REACHIN_ABI_MINOR`：仅做向后兼容的增量扩展时递增。
- 兼容性规则：`request.abi_major == REACHIN_ABI_MAJOR && request.abi_minor <= REACHIN_ABI_MINOR`，且 `request.struct_size == sizeof(ReachinGenerateRequest)`。
- `reachin_abi_version()` 返回主/次/修订号、能力位掩码（`REACHIN_CAP_*`）、核心版本与配方 schema 版本。

## 所有权、线程与错误语义

| 主题 | 约定 |
| --- | --- |
| 所有权 | `ReachinStaticAssets*` 由 Rust 分配并拥有，调用方必须通过 `reachin_static_assets_free()` 释放。传入 `NULL` 安全无副作用。 |
| 借用指针 | `reachin_assets_get_lod_mesh`、`reachin_assets_get_texture_u8`、`reachin_assets_get_displacement_u16` 与告警字符串返回的指针在句柄释放前保持有效。 |
| 线程安全 | 错误信息存储在 thread-local 缓冲区，可通过 `reachin_last_error_message()` / `reachin_last_error_len()` 读取。句柄创建后不可变，支持多线程并发只读访问；释放不得与读取竞态。 |
| Panic 隔离 | 所有可能失败的导出入口通过 `catch_unwind` 捕获 Rust panic，转为 `REACHIN_STATUS_INTERNAL_PANIC` 并写入 thread-local 错误信息，避免跨 ABI 展开。 |
| 重试清理 | 每次调用可失败入口都会先清空当前线程的上次错误信息。 |
| 句柄计数 | `reachin_live_handle_count()` 返回当前进程内尚未释放的句柄数，供生命周期测试校验成对分配释放。 |

## 坐标、UV 与光学约定

- 几何位置、法线与切线均为核心规范空间（右手系、Y 向上、米）。显式人体可通过 `reachin_assets_get_alignment()` 获取 `canonical_from_positions` 及其逆矩阵。
- 顶点 `uv` 保持核心左下原点，对照 glTF 与 [#60 契约](../validation/asset-v1/README.md) 时使用 `(uv[0], 1.0 - uv[1])`。
- 副切线方向 `B = tangent[3] * cross(N, T)`。
- 法线贴图约定通过 `REACHIN_RESULT_NORMAL_DX` 标记；`base_color` 的 RGB 为 sRGB、A 为线性；其余贴图与 Optics V1 均为线性字节。
- `reachin_eval_opacity_v1`、`reachin_filament_from_v1_rgb8` 与 `reachin_sample_filament` 直接复用 `reachin_textile::optics`，静态加固像素（`B != 0` 或 `G > R`）返回 `REACHIN_STATUS_NOT_AVAILABLE`。

## 库打包位置建议

| 平台 | 动态库文件名 | Blender 插件目录 | UE 插件目录 |
| --- | --- | --- | --- |
| macOS arm64 | `libreachin_ffi.dylib` | `plugins/blender/.../lib/macos-arm64/` | `plugins/unreal/.../Binaries/ThirdParty/ReachinFfi/Mac/` |
| Linux x64 | `libreachin_ffi.so` | `plugins/blender/.../lib/linux-x64/` | `plugins/unreal/.../Binaries/ThirdParty/ReachinFfi/Linux/` |
| Windows x64 | `reachin_ffi.dll` | `plugins/blender/.../lib/windows-x64/` | `plugins/unreal/.../Binaries/ThirdParty/ReachinFfi/Win64/` |

## 构建、加载与复现

以下命令在 **macOS arm64（Apple M4）** 实测通过：

```sh
cargo tree --locked -p reachin-ffi --edges normal
cargo test --locked --release -p reachin-ffi
cargo build --locked --release -p reachin-ffi

# C11 头文件严格语法检查
cc -std=c11 -Wall -Wextra -Werror -x c -fsyntax-only \
  -I crates/reachin-ffi/include crates/reachin-ffi/include/reachin_ffi.h

# C++17 客户端
c++ -std=c++17 -Wall -Wextra -Werror \
  -I crates/reachin-ffi/include crates/reachin-ffi/clients/cpp_client.cpp \
  -L target/release -lreachin_ffi -Wl,-rpath,"$(pwd)/target/release" \
  -o target/release/reachin_cpp_client
./target/release/reachin_cpp_client --write-report target/ffi-cpp-report.json

# Python 3 ctypes 客户端（纯标准库）
python3 crates/reachin-ffi/clients/python_client.py \
  --lib target/release/libreachin_ffi.dylib --write-report target/ffi-py-report.json

# 校验 #60 契约报告
uv run tools/asset_contract.py --report target/ffi-cpp-report.json
uv run tools/asset_contract.py --report target/ffi-py-report.json
```

## 验证范围与未测项

- **已本地实测**：macOS arm64（`libreachin_ffi.dylib`），包含 Rust 单元测试、集成测试、C11 头文件检查、C++17 客户端、Python 3 `ctypes` 客户端与 `#60` JSON Schema 校验。
- **CI 覆盖 / 本地未测**：Linux x64（`libreachin_ffi.so`）与 Windows x64（`reachin_ffi.dll`）由 GitHub Actions 触发验证；本地未做真实 Windows/Linux 实机测试。
- **后续宿主验收**：Blender 插件（[#65](https://github.com/Yscgreedy/ReachinStockings/issues/65)）与 Unreal 编辑器插件（[#68](https://github.com/Yscgreedy/ReachinStockings/issues/68)）的进程内加载、撤销与渲染将在各自任务中单独验收。
