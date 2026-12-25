# ReachinStockings Blender 原生插件（v0.1.0）

对应路线图 [#65](https://github.com/Yscgreedy/ReachinStockings/issues/65)。本插件直接通过 Python `ctypes` 调用共享 Rust C ABI（`libreachin_ffi`，[docs/C_ABI.md](../../docs/C_ABI.md)），在 Blender 进程内生成可撤销的静态丝袜网格（LOD0），全程无需启动 Studio 或中转 GLB。

## 模块结构

| 文件 | 职责 |
| --- | --- |
| [`reachin_stockings/__init__.py`](reachin_stockings/__init__.py) | `bl_info` 与注册/注销入口 |
| [`reachin_stockings/abi.py`](reachin_stockings/abi.py) | `reachin_ffi` 动态库发现、版本兼容检查、句柄生命周期与只读访问 |
| [`reachin_stockings/recipe.py`](reachin_stockings/recipe.py) | `#60 sheer_20d_black` 默认配方与面板参数双向同步 |
| [`reachin_stockings/geometry.py`](reachin_stockings/geometry.py) | 静态人体网格提取、对象变换与坐标系往返、原生 Mesh 与自定义法线/UV 构建、原位重建 |
| [`reachin_stockings/materials.py`](reachin_stockings/materials.py) | `#66` 原生节点 / Cycles 材质扩展接缝（`#65` 阶段为空操作，不改动用户材质与灯光） |
| [`reachin_stockings/properties.py`](reachin_stockings/properties.py) | 插件偏好（库路径）、对象关联（`source_object` / `generated_object`）与场景配方属性 |
| [`reachin_stockings/operators.py`](reachin_stockings/operators.py) | 检查核心库、加载 `.rsk.json`、可撤销生成/重建算子 |
| [`reachin_stockings/ui.py`](reachin_stockings/ui.py) | 3D 视口侧栏面板 `Reachin` |
| [`build_zip.py`](build_zip.py) | 打包可安装 `.zip`，可选将 `libreachin_ffi` 打入 `lib/<platform>/` |
| [`test_blender_addon.py`](test_blender_addon.py) | 后台无界面完整回归脚本 |

## 打包与安装

```sh
cargo build --locked --release -p reachin-ffi
python3 plugins/blender/build_zip.py \
  --lib target/release/libreachin_ffi.dylib \
  --out target/reachin_stockings_blender.zip
```

在 Blender 中：`Edit > Preferences > Add-ons > Install from Disk...` 选择生成的 ZIP 并启用 `ReachinStockings`。如需覆盖核心库位置，可在插件偏好设置中指定 `Core Library Path` 或设置环境变量 `REACHIN_FFI_LIB`。

## 后台回归命令

```sh
TMP_BLENDER=$(mktemp -d)
BLENDER_USER_RESOURCES="$TMP_BLENDER" /Applications/Blender.app/Contents/MacOS/Blender \
  --background --factory-startup --python-exit-code 1 \
  --python plugins/blender/test_blender_addon.py -- \
  --lib target/release/libreachin_ffi.dylib \
  --write-report target/blender-addon-v1-report.json
rm -rf "$TMP_BLENDER"
uv run tools/asset_contract.py --report target/blender-addon-v1-report.json
```

## 范围边界与未测项

- **已本地实测**：macOS arm64 + Blender 5.3.0。
- **未本地实测**：Windows x64 / Linux x64 上的 Blender 安装与运行。
- **后续任务**：Cycles 原生节点重建与光学出图在 [#66](https://github.com/Yscgreedy/ReachinStockings/issues/66) 中完成；首版不接管角色骨架。
