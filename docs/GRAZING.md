# 掠射角平面样片（#100）

本实验扩展[冻结样片](OPTICAL_COUPON_BASELINE.md)，沿用 2 m 平面、正交镜头、黑白背板、0.18 灰卡和 2 m 外的 16 cm 方灯。覆盖双层、正视至 85°、经纬两个方位。原有 v1 清单、37 组基线和生产着色器不变。这里只比较平面中心。原有 Cycles 柱球体仍是单宿主观测。

## 读数边界

- **Cycles 5.3** 使用插件实际 Optics V1 节点和冻结 OpenPBR 标量。48² 浮点 EXR，中心 6×6，场景线性 Rec.709，曝光 0，无预曝光。两次不同种子各 32 spp。每组保存黑底、白底和 Glossy Direct × Glossy Color。裸背板与灰卡仅在同次同灯、同视角复用。85° 时背板扩至 32 m 以免中心射线漏出。视角变化保留 30° 入射，扫光固定 −30° 视角。
- **Studio 离屏** 用同一 wgpu 后端的物理 GPU、生产 WGSL 的 filament_budget 和 eval_ggx_aniso。额外光学适配器将 G/R 换算成单程光学厚度，设界面 IOR=1 避免重复界面衰减。每组用中心射线和 4×4 方灯方向采样，按层在 RGBA16Float 线性目标上用硬件 Alpha 混合。仅镜面，黑板不包含漫反射。正交中心射线近似忽略层间位移，不经过正式视口的皮肤、色调映射、染色、纤维束或多灯链。结果只验证这条诊断路径。灰卡按单位入射归一化，未与 Cycles 匹配绝对照度。
- **UE 5.9 DX12 SM6** 在原生材质函数上做 9 种 RGB8 × 5 个余弦的线性浮点回读。使用无光照测试材质，不经过场景预曝光。该输入没有方位信息，因此每个角度只报告一次。没有测 Slab 合成、高光、灰卡或透明排序。两次 UE 进程与两次 wgpu 执行均为确定性重复。
- **输入** 取 [#232](SKIN_COUPLING.md) 两种均匀伸长比下的 20D 和 100D 纹素，加 v1 基准、纯孔、全覆盖不透明、全覆盖半透、G>R 回退。只改变遮挡输入，保持基准高光参数和 Beta=1.05；100D 为静态 B。回退 Alpha 55/255。输入表与扫描定义见 [grazing_fixture.py](../tools/grazing_fixture.py)。
- **分量** 每色通道的总增益是白黑差除以裸板差。单层动态孔隙按 1−R、纤维项按总增益减孔隙估计，保留负的采样残差。独立公式与 Rust opacity_v1 交叉验证。参考的 hole 和 fiber 始终表示每层，gain 按层数乘方。静态 B 仅代表遮挡，不能推断孔隙几何。镜面是直接光辐亮度与灰卡亮度比，不能直接和透过量相加当能量守恒。

## 复跑

在仓库根目录使用 PowerShell 7.4+。请给每次采集和汇总使用全新路径。先按 [UE 原生测试](../plugins/unreal/docs/NATIVE_MATERIAL_V1.md#reproducing-the-focused-native-test) 构建当前分支的包，stage 时带 `--with-qa`，设置 `$UE`、`$package`、`$blender` 为引擎目录、插件打包目录、Blender 可执行文件。

```powershell
python -m unittest discover -s tools -p test_grazing.py
cargo build --locked --release -p reachin-gpu --example grazing
foreach ($n in 1,2) {
    python tools/grazing_fixture.py | target/release/examples/grazing.exe > "target/studio-$n.json"
    $env:BLENDER_USER_RESOURCES = "$PWD/target/grazing-profile"
    & $blender -b --factory-startup --python-exit-code 1 --python tools/render_grazing_blender.py -- --seed $n --samples 32 --out "target/cycles-$n"
    ./plugins/unreal/qa/run_material_qa.ps1 -Engine $UE -Plugin $package -Out "$PWD/target/ue-$n"
}
python tools/measure_grazing.py --cycles target/cycles-1/cycles.json target/cycles-2/cycles.json --studio target/studio-1.json target/studio-2.json --ue target/ue-1/material.log target/ue-2/material.log --out target/grazing
```

## 如何判断差异

`summary.html` 展示角分布、表格和两次测量的宽度差。查看 `summary.json` 中的原始增益、分通道有效遮挡、镜面和灰卡统计。常规增益误差为逐通道、逐运行最大绝对差，Cycles 的上限为 0.018，UE 为 0.015，wgpu 为 0.003。不透明样片的每个通道须在 0.002 以内。对于可分辨的静态 B 样片 100D 和 100D 拉伸，误差上限还不能超过参考增益的 25%，每个通道须比同次、同角度、同方位（UE 无方位）的实测不透明样片至少高出参考增益的 50%。缺失/非有限的对照、信号归零或 JSON 重复键均不能通过。`full` 在 85° 的参考残差约为 0.00018，低于此 32 spp Cycles 样片的分辨能力；该行只受常规绝对误差约束，不代表检测到正透射。超过阈值、无效角度、缺失测量、峰位偏离镜面方向超过 5°、半高未包围或 U/V 宽度方向反转会报错。峰位按离散样点取值，半高宽用相邻点线性插值。跨实现半高宽差 5°、归一化峰值相对差 15% 仅为诊断提示，不作为物理一致性门禁。

本地合成观测中，两端扫视峰位均为 −30°，扫光峰位均为 30°。Cycles 首次扫视 U/V 半高宽 31.38° / 14.05°，Studio 31.82° / 13.83°。Studio 灰卡归一化峰值低约 7.6%。这些差异还包含光源积分、着色模型及采样方式，不能直接归因为纤维材料。完整视口与 UE 场景曲面联测、#98 前后差异及 #19 实测标定仍未覆盖。
