# ReachinStockings UE 5.9 编辑器插件

[文档索引](../../docs/README.md) · [原生材质](docs/NATIVE_MATERIAL_V1.md) · [阴影与透明排序](qa/shadow_sort/README.md)

Win64 编辑器插件读取所选人体静态网格的 LOD0 源几何，直接调用 Rust CPU ABI，生成独立的单 LOD 静态网格资产。无需启动 Studio 或中转 GLB。生成器不进入 UE 运行时。此流程不生成骨骼网格、重定向、布料或碰撞，也不负责打包游戏。

## 构建与安装

准备匹配的 UE 编辑器、Windows C++ 构建环境和稳定版 MSVC Rust 工具链。将 `$UE` 设为引擎安装根目录，在仓库根目录执行。暂存目录和打包目录都要使用新路径。

```powershell
cargo +stable-x86_64-pc-windows-msvc build --locked --release -p reachin-ffi
python plugins/unreal/stage_plugin.py --dll target/release/reachin_ffi.dll --out D:\qa\stage\ReachinStockings
& "$UE\Engine\Build\BatchFiles\RunUAT.bat" BuildPlugin "-Plugin=D:\qa\stage\ReachinStockings\ReachinStockings.uplugin" "-Package=D:\qa\package" -TargetPlatforms=Win64 -Rocket -NoP4
```

打开项目前，将打包目录安装到 `<Project>/Plugins/ReachinStockings`，启用插件并重启编辑器。检查以下文件是否来自同一次构建。

- `Binaries/ThirdParty/Reachin/Win64/reachin_ffi.dll`
- `ThirdParty/Reachin/include` 下的 ABI 头文件
- `Resources` 下的冻结配方

DLL 缺失或 ABI 不兼容时，编辑器仍可加载，生成命令会报告错误。插件不会从 PATH 搜索替代库。UE 补丁版本导致模块二进制不兼容时需重新构建。

## 生成与保存

1. 打开 **Tools → ReachinStockings**，选择 **Generate Bundled Stockings** 生成 [#60 基线](../../validation/asset-v1/README.md)。
2. 用自有人体时，在内容浏览器选择一个 Static Mesh 资产，或在关卡中选择一个 Static Mesh Actor。执行对应命令并选择 `.rsk.json`，可从 `Resources/black.rsk.json` 开始。
3. 默认几何命令使用占位材质，重新生成时保留材质槽编辑。需要纹理和材质实例时，选择带 **+ Native Material** 的命令，详见[原生材质说明](docs/NATIVE_MATERIAL_V1.md)。
4. 在 `/Game/ReachinStockings/Generated` 检查并手动保存结果。插件不自动放置 Actor。基于 Actor 生成时，手动放置的资产应使用所选人体组件的世界变换。

重复生成会原位更新插件拥有的网格，支持撤销与重做。新建和保存资产独立于重新生成事务。失败时保留上一次有效资产，不覆盖其他资产，也不修改源 Actor、网格或材质。缺失 LOD0 源多边形、缩放非正或不受支持、切线基无效，以及目标构建设置会重算或改变网格时，生成会被拒绝。

配方路径仅在用户选择时读取，不写入资产。所选人体覆盖配方中的外部路径、轴向和单位。插件先验证配方的贴合基准，再以 `target_neutral` 贴合所选人体，保留配方中的袜口参数，避免重复压痕。内置样品沿用冻结配方。

## 几何契约

核心使用右手系、Y 向上、米制，+Z 向前、+X 向左。UE 使用左手系、Z 向上、厘米制。转换为 `(x,y,z)_core → (z,-x,y)_UE × 100`。输入采用逆变换并计入源构建缩放和正组件缩放。返回的列主序人体对齐矩阵撤销核心居中，局部输出只移除组件缩放。旋转和平移不参与解剖贴合。法线采用逆转置，切线使用正向线性变换。

UE 源三角面法线的叉乘顺序与右手系相反，坐标反射后保持原索引顺序。空间反射与 `(u, 1-v)` 翻转各反转一次副切线基，存储符号保持不变。U 不截断，不重算法线、切线或光照贴图 UV。回读时使用 MeshDescription 属性中的源顶点与角点 ID，渲染缓冲区的 ID 可能不同。

## 原生自动化验证

暂存时增加 `--with-qa`，重新打包后指定全新的测试目录。

```powershell
./plugins/unreal/qa/run_qa.ps1 -Engine "$UE" -Plugin D:\qa\package -Out D:\qa\ue68-check
```

脚本以独立的隐藏 UnrealEditor-Cmd 进程运行 NullRHI。先检查内置样品、缩放后的 CC0 人台对齐、非对称绕序、失败保护、无关资产保护和撤销重做，再保存并在新进程中回读 #60 LOD0 的 10 个锚点和索引 CRC。最后分别测试 DLL 缺失和不兼容。错误主版本的测试 DLL 由 rustc 单独构建，不进入正式包。

每例都要有指定标记和 UE Automation 成功结果。上述几何验证与 GPU 渲染分开报告。专有项目、截图和 UE 库留在仓库外。
