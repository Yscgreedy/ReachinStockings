# 四类袜样分层执行 V1 · #233

冻结输入仍为 [#231 样品合同](../hosiery-v1/README.md)。先执行 CLI 静态导出和读回，另可运行 [Blender 中立姿态诊断](#blender-中立姿态诊断)。两个阶段分别出具报告。Windows 新检出通过 .gitattributes 保留八个字节锁定输入的 LF 换行。

```sh
cargo build --locked -p reachin-cli
uv run tools/run_hosiery_samples.py --cli-bin target/debug/reachin-cli --out target/hosiery-runner-v1
# 无 CLI 时，明确只生成计划；不产生实际通过结论
uv run tools/run_hosiery_samples.py --plan-only --out target/hosiery-plan-v1
uv run tools/run_hosiery_samples.py --check-report target/hosiery-runner-v1/report.json
uv run tools/test_run_hosiery_samples.py
```

Python ≥3.11，依赖沿用 Asset V1 的 Pillow 和 jsonschema（无 uv 时可用已安装依赖的 Python 环境）。输出目录必须不存在；每个用例保存独立的 requested.rsk.json、实际 CLI 日志、包和新报告。输出为本地/CI 临时工程证据，不提交整包或原始参考图。

## 实际执行范围

| 用例 | 中立绑定骨架 | 贴合基准 | 门禁 |
| --- | --- | --- | --- |
| 黑薄丝 Asset V1，标准人台 | bind | **preview_shape**，设计/生成 thigh_squish 0.38 | 原 [#60](../asset-v1/README.md) 逐字段比较，所用配方字节保持原样 |
| 黑薄丝／厚丝 × 标准／运动体态 | bind | **target_neutral**，保留设计 .38，生成 0.0，显式只导出 LOD0 | 实际静态导出及可用诊断，尚无新回归阈值 |
| 白罗纹、毛圈运动袜 | 未执行 | 未执行 | unsupported；不使用旧薄丝替代 |

绑定骨架不是零压缩贴合的同义词；不得把 #60 预览压缩资产误当 #231 中立目标。CPU 阶段不运行已摆姿、相机/灯光组、采样种子或动态轨迹。保持完整留出组定义，报告每宿主计划帧数与实际零帧。CPU 报告中各宿主一律 not_run，无 PNG 显示图或线性 EXR。未取得实物参考前为 uncalibrated。

## 报告

[report.schema.json](report.schema.json) 定义字段与版本。expected_status 原样复制冻结的能力矩阵；actual_status 只反映本次执行，pass 仅限已有 #60 数值门禁；新静态诊断为 observed（未冻结阈值），而不是回归通过。生产 CLI 失败、超时、包数据错误或 #60 差异返回非零并保留失败类别。本地合成单测只验证执行器，不代表实际 CLI/图像验收。--check-report 检查结构、冻结矩阵及状态一致性，不会重放 CLI 或保证报告来源。

每个实际用例记录执行参数、CLI 二进制摘要、输入配方摘要、导出包的六类证据摘要、墙钟耗时及输出字节数。几何为实际 GLB 的顶点/三角面/索引校验值、Y-up 米包围盒及三角表面积；表面积不等于材料消耗。若有静态接触报告，则间隙仅表示相对 **mesher offset envelope** 的诊断，非袜面实测贴合距离。逐个原始纹素检查 [Optics V1](../../docs/OPTICS_V1.md) 的整数约束：G≤R、R+B≤255、动态 R 与静态 B 互斥、且 |B+R−G−alpha8|≤1；不将原始纹素互斥要求施加到宿主过滤后的值上。Optics V1 RGB 与 BaseColor alpha 的均值按纹理域所有像素直接取样，不是表面积加权、显示图、角度透射或实测高光。工业规格中已有的计算旦数、面密度、覆盖系数与编译后的 OpenPBR 参数作为标称模型数据单列，不属于实测消耗或高光。本阶段不输出未测质量、厚度、回弹、实际 BRDF 等指标。

#60 报告按原容差字段列最大绝对误差、非零参考分量的最大相对误差及零参考数；相对误差不构成新增门禁。新样品的重复与整组留出验证、资源占用和阈值需要对应求解器/宿主的实际回归能力，再独立冻结并启用。旧 CI 步骤与 MIST/CHARCOAL 基准保持不变。

## Blender 中立姿态诊断

先执行上文完整 CPU 导出，再传入本地可信的报告目录和 Blender 5.3.0 可执行文件绝对路径。保留 CPU 目录中的原始导出包。输出必须使用新目录。

```sh
uv run tools/run_hosiery_blender.py --cpu-report target/hosiery-runner-v1/report.json --blender /path/to/blender --out target/hosiery-blender-bind --spp 16
uv run tools/test_run_hosiery_blender.py
```

仅接受通过 #60 的完整 CPU 运行。逐件重建请求，复查四个中立包和 CPU 报告的六项文件摘要。按仓库中的导入模板检查版本并运行仓库版本，要求实际连接 Optics V1。每件启动独立的 Cycles CPU 进程，使用标准或运动型 CC0 人台、配方肤色、固定正交相机和方灯。每组执行全部三个种子，关闭自适应采样和降噪。每件默认超时 600 秒。仅 CPU 便携测试接入 CI，实际宿主渲染单独执行。

每件输出六张 1200×1200 线性 Rec.709 RGB FLOAT32 EXR 和六张由读回数据按 0 EV、截断、sRGB 编码和四舍五入生成的 RGB8 PNG。记录运行命令、输入文件摘要、逐帧耗时、字节数和输出摘要。report.json 的 planned_frames 包含摆姿计划，observed_frames 只计完整验收的中立组。包不符、进程错误、超时、缺帧或 EXR 读回失败时该件为 failed，退出非零，保留日志。无图像精度门禁，成功采集标为 observed。

全幅亮度 Y = 0.2126 R + 0.7152 G + 0.0722 B，包含人台和背景。报告均值和第 99 百分位。每个体型、产品和灯组内以首个种子为参考，mae_y 为逐像素绝对差均值，relative_l1_y 为该均值除以参考均值。留出掠射光不与开发正面光混算。一次本地 16 spp 复验得到 24 对图像，两组最大相对差分别为 2.27%（正面光）和 3.44%（掠射光）。这些数值只描述采样波动，不设为阈值。

可见袜面分区 ROI、色板、摆姿、角度透射与高光分离尚未采集。罗纹、毛圈的产品和轨迹仍未支持。Studio required-device 与 UE 5.9 不在本执行器中运行。原始图保留在本地，合成诊断不用于实物标定。
