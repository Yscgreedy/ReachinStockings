# ReachinStockings

ReachinStockings 用 Rust 生成针织袜类网格、织物与材质。Studio 和 CLI 用于预览、导出与验证，Blender 和 Unreal Engine 插件在宿主内调用同一核心。

[文档索引](docs/README.md) · [预览](#预览) · [导出](#导出) · [验证](#验证) · [架构](docs/ARCHITECTURE.md) · [路线图](docs/ROADMAP.md)

## 支持范围

| 入口 | 当前能力 |
| --- | --- |
| [Studio](docs/STUDIO.md) | macOS / Windows x64 的 NSH 原生 TSX 预览与工程导出；视口交互和真机设备证据单独验收 |
| [CLI](docs/CLI_REFERENCE.md) | 无需 GPU，按配方导出 GLB、OBJ、MaterialX 和 PBR 贴图；也提供产品库、单腿交付和窄范围几何诊断入口 |
| [Blender 5.3](plugins/blender/README.md) | 导入已有资产包，或原生生成可撤销的静态 LOD0 网格和可编辑材质；[冻结产品、已验证单腿包](plugins/blender/docs/IMPORT_AND_PACKAGING.md)及[显式原生绑定和染色](plugins/blender/docs/RIG_DYE_AND_OPTICS.md)各有输入限制。CI 固定 Blender 5.3.0 |
| [UE 5.9 编辑器](plugins/unreal/README.md) | 在 Win64 生成静态网格，可选[原生材质](plugins/unreal/docs/NATIVE_MATERIAL_V1.md)；不是 UE 运行时或骨骼布料生成器 |

[四类袜样](validation/hosiery-v1/README.md)已冻结输入。[分层回归](validation/hosiery-runner-v1/README.md)支持薄丝和厚丝静态导出，白罗纹与毛圈运动袜尚未接入。更多品类、角色绑定和动态能力见[路线图](docs/ROADMAP.md#针织袜类产品范围)。

## 预览

- **macOS**：安装 Rust 和 `nsh 0.11.1` CLI 后，在项目根目录运行 `nsh run --release apps/reachin-studio`（热重载开发可用 `nsh run apps/reachin-studio`，打包 `.app` 可用 `nsh package apps/reachin-studio --target macos -o apps/reachin-studio/.nsh/out`）。
- **Windows x64**：安装 Rust 的 MSVC 工具链、Visual Studio C++ Build Tools（含 Windows SDK）、PowerShell 7 和 `nsh 0.11.1` CLI，并使用支持 Direct3D 12 的显卡和驱动。在仓库目录双击 `Launch-Studio.cmd`，或在 PowerShell 运行 `.\Launch-Studio.cmd`。默认调用 `nsh package` 打到全新 `apps/reachin-studio/.nsh/out/package-…` 目录，验证精确应用 EXE、清单、字节码及 ZIP 内文件一致后启动；仅打包并验证运行 `.\Launch-Studio.cmd --build-only`，TSX 热重载开发运行 `.\Launch-Studio.cmd --dev`，本地快速 Release 运行 `.\Launch-Studio.cmd --release-dev`。首次构建可能需要下载 Cargo 依赖。若预览不可用，仍可通过下方 CLI 导出，无需 GPU。

选择 20D 薄袜，在「材质 → 外观」调整透肤和丝光。查看[材质面板与高光参数](docs/STUDIO.md)或[工业规格与预设](docs/INDUSTRIAL.md)。

## 导出

在仓库根目录列出预设、导出黑色薄袜，再用包内配方重新生成。CLI 导出无需 GPU。

```sh
cargo run --locked --release -p reachin-cli -- list-presets
cargo run --locked --release -p reachin-cli -- export --preset sheer_20d_black --out exports/sheer --resolution 512
cargo run --locked --release -p reachin-cli -- export --recipe exports/sheer/recipe.rsk.json --out exports/rebake
```

- 使用自有模型时，先核对[外部人台的坐标与单位](docs/EXPORT.md#外部人台)。
- 需要角度透射时，导出命令加 `--optics-v1`，分辨率不超过 1024。详见[光学贴图](docs/OPTICS_V1.md)与[单文件 GLB](docs/GLB_MATERIAL_V1.md)。
- 迁移旧配方、设置面数或排查贴合问题，见[静态资产导出](docs/EXPORT.md)。闭趾中立连裤袜的[可选袜尖接触导出](docs/toe-contact-export.md)另有严格的配方范围，并不改变默认资产。

### 版型拓扑校验

加 `--strict-topology` 可在写出前拒绝不符合版型的网格。查看 `manifest.json` 的 `style_topology`，按[连通片和边界环规则](docs/EXPORT.md#版型拓扑校验)检查各 LOD。

## 验证
在仓库根目录分别验证核心工作区与独立 Studio 工作区：

```sh
python tools/check_hosiery_samples.py
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
```

上面的 `--workspace` 命令只覆盖根工作区八个核心 crate，不包含 Studio；在支持 Studio 的 macOS 或 Windows 环境中另行运行：

```sh
cargo test --locked --manifest-path apps/reachin-studio/Cargo.toml
cargo clippy --locked --manifest-path apps/reachin-studio/Cargo.toml --no-deps --all-targets -- -D warnings
nsh check apps/reachin-studio
nsh test apps/reachin-studio
```

样品校验命令只校验四类样品输入和哈希。运行 `cargo test --locked -p reachin-gpu sheer_detail_is_reserved_for_macro_views` 可生成三档视距对照图 `exports/sheer_distance.png`。没有可用的 wgpu 适配器时会跳过离屏渲染。

Windows CI 检查 Studio 能否完成原生构建，以及 CLI 在含中文和空格的路径下能否导出并复现 GLB；窗口交互与 GPU 预览需要在 Windows 桌面上另行验收。

[实物标定与致谢](docs/CALIBRATION.md) · [导入自定义人台](docs/METAHUMAN_IMPORT.md) · [内置人台授权](crates/reachin-body/assets/mannequins/LICENSE_CC0.txt)
