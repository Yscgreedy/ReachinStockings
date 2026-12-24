# ReachinStockings

用 Rust 和 wgpu 实现的程序化丝袜材质工作室。Studio 在 macOS 上提供实时预览，命令行可从预设或 JSON 配方生成 GLB、OBJ、MaterialX 和 PBR 贴图。

## 预览

安装 Rust 工具链后，在项目根目录运行 `cargo run --release -p reachin-studio`。

选择 20D 薄纱，在「材质」面板调节穿着拉伸倍率、透肤对拉伸的敏感度和微纤维丝光。普通视距下，薄纱按整个线圈的平均覆盖率着色。点击「纱线」进入微距，查看针织孔隙、交叠和沿纱线走向变化的高光。网眼和罗纹保留各自的外观。

## 导出

```sh
cargo run --release -p reachin-cli -- list-presets
cargo run --release -p reachin-cli -- export --preset sheer_20d_black --out exports/sheer --resolution 2048
cargo run --release -p reachin-cli -- export --recipe exports/sheer/recipe.rsk.json --out exports/rebake
```

导出使用服装网格各高度的平均拉伸。Studio 根据姿态和观察距离动态着色，静态贴图只记录烘焙时的材质。第三方渲染器需自行处理动态拉伸与纹理过滤。

导出的 `stocking_subd.obj` 保留生成网格的四边面和其余三角面（例如闭合袜尖）。从导入人台生成的贴合网格沿用原三角拓扑，不转成四边面；实际面数见 `manifest.json` 的 `obj_topology`。

## 验证

运行 `cargo test --workspace` 和 `cargo clippy --workspace --all-targets -- -D warnings`。有可用 Metal 设备时，运行 `cargo test -p reachin-gpu sheer_detail_is_reserved_for_macro_views` 可生成三档视距的对照图 `exports/sheer_distance.png`。无可用设备时会跳过离屏渲染验证。

[架构设计](docs/ARCHITECTURE.md) · [导入自定义人台](docs/METAHUMAN_IMPORT.md) · [内置人台授权](assets/mannequins/LICENSE_CC0.txt)
