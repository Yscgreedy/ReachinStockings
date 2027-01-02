# 版本化 C ABI（v1.0.0）

[头文件](../crates/reachin-ffi/include/reachin_ffi.h) · [实现](../crates/reachin-ffi/src/lib.rs) · [生命周期测试](../crates/reachin-ffi/tests/all/ffi_lifecycle.rs) · [C++17 客户端](../crates/reachin-ffi/clients/cpp_client.cpp) · [Python 客户端](../crates/reachin-ffi/clients/python_client.py)

`reachin-ffi` 在 [Rust 静态资产接口](STATIC_ASSETS.md) 与 [CPU 光学参考](OPTICAL_REFERENCE.md) 之上提供薄 C ABI 共享库（`cdylib` + `rlib`），供 Blender（Python `ctypes`）与 Unreal Engine（C++）在同一进程内调用。该库不包含 `wgpu`、`nsh-*` 或任何宿主 SDK 依赖。

## 版本与兼容性

- `REACHIN_ABI_MAJOR`：破坏二进制布局或语义时递增。
- `REACHIN_ABI_MINOR`：仅做向后兼容的增量扩展时递增。
- 生成入口先读固定的 12 字节前缀（`abi_major`、`abi_minor`、`struct_size`，均为 `uint32_t`）。仅当主版本等于库版本、次版本受支持且结构大小等于 `sizeof(ReachinGenerateRequest)` 时，才读取完整请求。非空请求至少须提供可读、对齐、已初始化的前缀；匹配时须提供完整有效结构。
- `reachin_abi_version()` 返回主/次/修订号、能力位掩码（`REACHIN_CAP_*`）、核心版本与配方 schema 版本。

## 所有权、线程与错误语义

| 主题 | 约定 |
| --- | --- |
| 所有权 | `ReachinStaticAssets*` 由 Rust 分配并拥有，调用方必须通过 `reachin_static_assets_free()` 释放。传入 `NULL` 安全无副作用。 |
| 输入与输出 | 非空输入缓冲区须是有效、对齐、已初始化的连续内存，并在调用期间保持不变。输出参数须指向独立、可写、对齐、初始为 `NULL` 的句柄槽；失败后仍为 `NULL`，库不会释放原有句柄。 |
| 借用指针 | `reachin_assets_get_lod_mesh`、`reachin_assets_get_texture_u8`、`reachin_assets_get_displacement_u16` 与告警字符串返回的指针在句柄释放前保持有效。 |
| 线程安全 | 错误信息存储在 thread-local 缓冲区，可通过 `reachin_last_error_message()` / `reachin_last_error_len()` 读取。在同一线程下一次可失败调用、显式清空或线程退出前复制借用的错误字符串。句柄创建后不可变，支持多线程并发只读访问；释放不得与读取竞态。 |
| Panic 隔离 | 所有可能失败的导出入口通过 `catch_unwind` 捕获可展开的 Rust panic，转为 `REACHIN_STATUS_INTERNAL_PANIC` 并写入 thread-local 错误信息，避免跨 ABI 展开。 |
| 重试清理 | 每次调用可失败入口都会先清空当前线程的上次错误信息。 |
| 句柄计数 | `reachin_live_handle_count()` 返回当前进程内尚未释放的句柄数，供生命周期测试校验成对分配释放。 |
| 结果标记 | `HAS_REFERENCE` / `HAS_CONTACT` 仅表示 Rust 生成结果含对应数据；ABI 1.0 不提供这些数据的读取接口。 |

## 坐标、UV 与光学约定

- 几何位置、法线与切线均为核心规范空间（右手系、Y 向上、米）。显式人体可通过 `reachin_assets_get_alignment()` 获取 `canonical_from_positions` 及其逆矩阵。
- 顶点 `uv` 保持核心左下原点，对照 glTF 与 [#60 契约](../validation/asset-v1/README.md) 时使用 `(uv[0], 1.0 - uv[1])`。
- 副切线方向 `B = tangent[3] * cross(N, T)`。
- `reachin_assets_get_texture_u8` 的可选类型 7（`REACHIN_TEXTURE_MICRO_KNIT_AXIS`）与微法线同尺寸、同平铺。线性 RGBA8 中 `m = (RG - 128) / 127` 是覆盖加权的双角向量，B 为线圈图集覆盖率，A 恒为 255。先过滤再用 `atan2(m.y, m.x) / 2` 求 UV 平面方向，零向量无方向。DX 法线标记不影响该图。非平纹尼龙和微罗纹返回 `NOT_AVAILABLE`，旧库可能返回 `OUT_OF_RANGE`。
- 法线贴图约定通过 `REACHIN_RESULT_NORMAL_DX` 标记；`base_color` 的 RGB 为 sRGB、A 为线性；其余贴图与 Optics V1 均为线性字节。
- `reachin_eval_opacity_v1`、`reachin_filament_from_v1_rgb8` 与 `reachin_sample_filament` 直接复用 `reachin_textile::optics`，其中单丝分解入口 `reachin_filament_from_v1_rgb8` 对静态加固或无效通道组合（如 `B != 0` 或 `G > R`）返回 `REACHIN_STATUS_NOT_AVAILABLE`，不影响遮挡率入口的静态回退。

## 库打包位置

| 平台 | 动态库文件名 | Blender ZIP 中的目录 | UE 插件内的目录 |
| --- | --- | --- | --- |
| macOS arm64 / x64 | `libreachin_ffi.dylib` | `reachin_stockings/lib/macos-arm64/` 或 `reachin_stockings/lib/macos-x64/` | 无项目插件交付 |
| Linux x64 | `libreachin_ffi.so` | `reachin_stockings/lib/linux-x64/` | 无项目插件交付 |
| Windows x64 | `reachin_ffi.dll` | `reachin_stockings/lib/windows-x64/` | `Binaries/ThirdParty/Reachin/Win64/` |

Blender ZIP 路径由 [build_zip.py](../plugins/blender/build_zip.py) 按打包宿主选择；库须与宿主平台和架构匹配。UE 路径由 [Win64 暂存脚本](../plugins/unreal/stage_plugin.py) 写入，构建/加载按 [UE 编辑器安装指南](../plugins/unreal/README.md)。列出库路径不代表相应宿主组合已完成真实验收。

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
- **CI 覆盖**：Linux x64（`libreachin_ffi.so`）运行 C11 头文件检查、C++17 和 Python ctypes 客户端，并逐份核对两者的 #60 契约报告。Windows x64（`reachin_ffi.dll`）运行 Rust 测试与 Python ctypes 客户端，不包含 Windows C++ 客户端。
- **后续宿主验收**：Blender 插件（[#65](https://github.com/Yscgreedy/ReachinStockings/issues/65)）与 Unreal 编辑器插件（[#68](https://github.com/Yscgreedy/ReachinStockings/issues/68)）的进程内加载、撤销与渲染将在各自任务中单独验收。

上述宿主验收项是早期 ABI 基线的历史范围。当前插件的实际支持、已执行宿主门禁与仍未覆盖的场景分别见 [Blender 5.3 插件](../plugins/blender/README.md) 和 [UE 5.9 编辑器插件](../plugins/unreal/README.md)；不应从 ABI 符号数量推断任意宿主功能或材质物理标定已验收。

### Optional exact neutral charted-pair material verifier (V1)

`reachin_verify_charted_pair_v1` accepts the explicit byte buffers of the
three-file neutral `export-charted-pair` result (resolved Recipe JSON,
chart delivery receipt JSON and complete GLB). It validates their lengths
(1 MiB, 12 MiB, 96 MiB respectively), recipe scope, then regenerates
the canonical package and compares **all retained bytes**. A stale, edited,
different exporter/platform, or merely rehashed modified package is rejected.
No filesystem reads or host scene edits are performed. A successful opaque
`ReachinVerifiedChartedPair*` owns decoded file-order pixels; free it with
`reachin_charted_pair_free_v1` once.

`reachin_charted_pair_get_texture_v1` takes domain 0 left, 1 right, or 2
shared transition and only the BaseColor, Normal, ORM, MicroDetailNormal or
OpticsV1 texture kind. It returns a borrowed `ReachinImageView` until the
handle is freed. RGBA8 BaseColor has encoded sRGB RGB and linear Alpha;
macro Normal is already GLB +Y; MicroDetailNormal retains its material
descriptor's independent convention; RGB8 OpticsV1 is linear. Unsupported
domains/kinds fail. The verified GLB/receipt still carry drawing indices,
material metadata, and all neutral mesh/skin source streams. This new symbol
is opt-in; absence on old binaries is unsupported, not a fallback. No live
skeleton/deformation, unique intra-domain inverse, optics calibration or
arbitrary GLB verification is implied.

## All Exported Functions Index (`reachin_ffi.h`)

The [public header](../crates/reachin-ffi/include/reachin_ffi.h) is canonical. This index matches all 37 `REACHIN_FFI_API` declarations to their Rust exports; navigate by symbol name rather than a historical line number.

| Group | Function | Rust module |
| --- | --- | --- |
| Version & Error | `reachin_abi_version` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Version & Error | `reachin_abi_is_compatible` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Version & Error | `reachin_last_error_message` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Version & Error | `reachin_last_error_len` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Version & Error | `reachin_clear_last_error` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Version & Error | `reachin_live_handle_count` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_generate_static_assets` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_static_assets_free` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_info` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_lod_mesh` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_alignment` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_material` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_texture_u8` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_displacement_u16` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_topology_warning` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_tangent_warning` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Static Assets | `reachin_assets_get_render_budget_json_v1` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Native Attachment | `reachin_generate_native_attachment_v1` | [native_attachment.rs](../crates/reachin-ffi/src/native_attachment.rs) |
| Native Attachment | `reachin_generate_dyed_native_attachment_v1` | [native_attachment.rs](../crates/reachin-ffi/src/native_attachment.rs) |
| Native Attachment | `reachin_generate_native_pose_optics_v1` | [native_attachment.rs](../crates/reachin-ffi/src/native_attachment.rs) |
| Native Attachment | `reachin_assets_get_native_attachment_json_v1` | [native_attachment.rs](../crates/reachin-ffi/src/native_attachment.rs) |
| Charted Pair V1 | `reachin_verify_charted_pair_v1` | [charted_pair.rs](../crates/reachin-ffi/src/charted_pair.rs) |
| Charted Pair V1 | `reachin_charted_pair_get_texture_v1` | [charted_pair.rs](../crates/reachin-ffi/src/charted_pair.rs) |
| Charted Pair V1 | `reachin_charted_pair_free_v1` | [charted_pair.rs](../crates/reachin-ffi/src/charted_pair.rs) |
| Optics V1 | `reachin_eval_opacity_v1` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Optics V1 | `reachin_filament_from_v1_rgb8` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Optics V1 | `reachin_sample_filament` | [lib.rs](../crates/reachin-ffi/src/lib.rs) |
| Multi-Item V1 | `reachin_multi_item_capabilities_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_live_multi_item_handle_count` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_generate_multi_item_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_multi_item_apply_edit_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_multi_item_bundle_free` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_multi_item_get_manifest_json_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_multi_item_get_item_count_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_multi_item_get_item_id_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_multi_item_borrow_bilateral_body_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
| Multi-Item V1 | `reachin_multi_item_borrow_item_assets_v1` | [multi_item.rs](../crates/reachin-ffi/src/multi_item.rs) |
