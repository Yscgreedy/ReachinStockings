# 四类袜样分层执行 V1 · #233（CPU 静态第一阶段）

冻结输入仍为 [#231 样品合同](../hosiery-v1/README.md)，无需更改配方、资产、原有回归阈值或其他宿主门禁。此阶段只实际执行 CLI 静态导出和读回；不宣称已实现罗纹下拉、毛圈加载、宿主材质一致性或实测物性。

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

绑定骨架不是零压缩贴合的同义词；不得把 #60 预览压缩资产误当 #231 中立目标。CPU 阶段不运行已摆姿、相机/灯光组、采样种子或动态轨迹。保持完整留出组定义，报告每宿主计划帧数与实际零帧。后续 Studio required-device、Blender **5.3.0** 与 UE 5.9 独立执行器另行接入；本阶段一律 not_run，无 PNG 显示图或线性 EXR。未取得实物参考前为 uncalibrated。

## 报告

[report.schema.json](report.schema.json) 定义字段与版本。expected_status 原样复制冻结的能力矩阵；actual_status 只反映本次执行，pass 仅限已有 #60 数值门禁；新静态诊断为 observed（未冻结阈值），而不是回归通过。生产 CLI 失败、超时、包数据错误或 #60 差异返回非零并保留失败类别。本地合成单测只验证执行器，不代表实际 CLI/图像验收。--check-report 检查结构、冻结矩阵及状态一致性，不会重放 CLI 或保证报告来源。

每个实际用例记录执行参数、CLI 二进制摘要、输入配方摘要、导出包的六类证据摘要、墙钟耗时及输出字节数。几何为实际 GLB 的顶点/三角面/索引校验值、Y-up 米包围盒及三角表面积；表面积不等于材料消耗。若有静态接触报告，则间隙仅表示相对 **mesher offset envelope** 的诊断，非袜面实测贴合距离。逐个原始纹素检查 [Optics V1](../../docs/OPTICS_V1.md) 的整数约束：G≤R、R+B≤255、动态 R 与静态 B 互斥、且 |B+R−G−alpha8|≤1；不将原始纹素互斥要求施加到宿主过滤后的值上。Optics V1 RGB 与 BaseColor alpha 的均值按纹理域所有像素直接取样，不是表面积加权、显示图、角度透射或实测高光。工业规格中已有的计算旦数、面密度、覆盖系数与编译后的 OpenPBR 参数作为标称模型数据单列，不属于实测消耗或高光。本阶段不输出未测质量、厚度、回弹、实际 BRDF 等指标。

#60 报告按原容差字段列最大绝对误差、非零参考分量的最大相对误差及零参考数；相对误差不构成新增门禁。新样品的重复与整组留出验证、资源占用和阈值需要对应求解器/宿主的实际回归能力，再独立冻结并启用。旧 CI 步骤与 MIST/CHARCOAL 基准保持不变。
