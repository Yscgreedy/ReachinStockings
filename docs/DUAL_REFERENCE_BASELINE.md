# 双参考视觉回归（#102A）第一阶段

[冻结参数清单](../validation/dual-reference-v1/scene.json) 来自 12/26 合成 CC0 测试报告中可公开的小型数值参数；不包含参考照片、渲染照片、私有项目或原始摆姿网格。**它是参数级重建说明，不是原场景的精确回放。** 现有原生生成路径以中立人为输入后做冻结展示变形，不能称为真实动态/摆姿人体贴合。真实商品材料标定仍归 #19。

- MIST55D（通用 CC0）原全 LOD 失败与 LOD0 workaround 分开生成请求，前者不可因后者成功而标绿；若观察 export_lods=false，provenance 必须另含 original_full_lod_attempt.status（failed / not_run）和 reason。
- CHARCOAL82D（标准 CC0）站姿。两种材料参数由库内默认配方加覆盖值重建；原有效配方的全部字段和哈希尚未冻结。
- 具体摄像轴向、光源位置/尺寸、历史 ROI 和摆姿数值见清单。原灯具朝向、裙鞋凳的全部几何仍需要由宿主适配器生成可分发场景并固定哈希，不能根据图像“猜”精确像素。
- ROI 的历史像素中心只用于同姿态同机位的旧 UE 图像；新适配器必须基于命名解剖锚点、投影和主体遮罩，不能照抄坐标或基于颜色检测皮肤。按顶部为原点记录 rect，mask 必须来自主体几何或显式审核。每个观察记录都包含 thigh/knee/calf/ankle/skirt_shadow。
- 48 个组合 = 3 宿主 × 2 样本 × 8 lane（原样、无袜、仅低油去 Coat、仅关裙摆投影、独立粗糙度、微法线开关、近景、远景）。两项 P0 lane 在支持之前必须明确标 unsupported。远近景不与原机位直接做同位置差分。#101 的时域/透明叠层验证及 #100 的标准样片各自独立。

```sh
python -m unittest discover -s tools -p test_measure_dual_reference.py -v
python tools/measure_dual_reference.py make-recipes --out target/dual-reference-recipes
python tools/measure_dual_reference.py summarize target/observations.json --out target/report.json
python tools/measure_dual_reference.py compare target/report.json target/candidate.json --out target/delta.json
```

## 观察协议（宿主适配器后续接入）

输入 JSON `schema=reachin.dual-reference-observations.v1`、`scene_sha256` （清单原始文件哈希）、`lanes` 数组。每项包含 `host`、`sample`、`lane` 和 `status`。没有观测的 lane 自动记 not_run；显式状态可为 not_run / unsupported / failed（需原因，failed 还含 data/mapping/render/scene 类别）。observed 项必须提供实际 capture 的分辨率、provenance（源/构建/设备/曝光/显示变换/重跑入口、有效配方与各场景 SHA256、实际 pose path 与 LOD、每种已测编码的原始产物 SHA256），以及 rois。stage_sha256/capture_settings_sha256 固定布景几何与共用渲染配置，不把刻意改变的 lane 开关混入共同哈希；应保存实际配方哈希与完整重跑入口。具体字段可见 `test_measure_dual_reference.py` 的合成输入生成样例；它仅为测试，不是实测或基准报告。

每个 ROI 提供名称、anchor_id、rect_xywh、anatomy_mask 及按行从 top-left 排列的 RGB 三元组 `linear_rgb` 和/或 `encoded_rgb8`。raw 没有经量化/色调处理的 scene-linear Rec.709 数据时该域写 null/缺省，**不能由 AgX 或 UE filmic PNG 转换回去冒充线性测量**。相同场景/设备/设置/姿态与同 mask 的单宿主配对才计算 p50 差、高光对比 p95-p50 差；线性响应和归一化 Y′ 分开。横向中位剖面半峰宽只在峰值两侧夹住时插值，未夹住给 null；不宣称纯镜面峰值或真实透射率。

基准更新使用同 SHA 场景、宿主版本、采样条件、配方/几何、显示变换与同 ROI 报告。compare 的预算是暂定调查提示（encoded 0.02、linear 0.02、宽度 2px），不是校准容差或全局 GO；预期变更需人工描述并保留旧报告，不覆盖。条件不符明确写 mismatch，缺失域和 lane 保持 unverified。禁止把不同宿主的显示编码差当透射率。此阶段无真实渲染、未验证原生有效配方或场景重建、未达三端视觉回归，#102 保持开放。
