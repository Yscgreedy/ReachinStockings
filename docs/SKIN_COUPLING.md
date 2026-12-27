# 皮肤与袜体的直接光对照（#232）

[全腿观测脚本](../tools/render_skin_coupling.py) 使用 Blender 自带 Principled 皮肤、[冻结人台和配方](../validation/hosiery-v1/samples.json)与插件的 Optics V1 材质节点。仅在验证场景构造外壳。宿主场景、生产默认、ABI 和配方不变。

## 复跑

在仓库根目录使用 PowerShell 7.4+、Blender 5.3 和全新输出目录。

```powershell
python tools/check_hosiery_samples.py
python -m unittest discover -s tools -p test_skin_metrics.py
cargo run --release -p reachin-export --example skin_coupling > target/skin232.json
$env:BLENDER_USER_RESOURCES = "$PWD/target/skin232-profile"
& 'C:/Program Files/Blender Foundation/Blender 5.3/blender.exe' -b --factory-startup --python-exit-code 1 --python tools/render_skin_coupling.py -- --inputs target/skin232.json --out target/skin232-final --samples 32
python tools/skin_metrics.py target/skin232-final
```

汇总页可切换两种灯位、三种肤色、六种分量与 RGB 通道。若已按下文跑过 UE，可用同一次 Rust 输入和 UE 的 `material.log` 追加 12 项 GPU 对照。脚本校验输入哈希、角度和每项唯一性。Python 与 UE 门禁逐通道应用同一精度规则：不透明控制绝对误差 ≤0.002，其他对照误差 ≤min(0.015, 参考值的 25%)；四种材料必须比同角度的不透明实测至少高出各自参考值的 50%。因此 100D 原长的 3/255 透过量不能以全零或不透明控制冒充通过。

```powershell
python tools/skin_metrics.py target/skin232-final --inputs target/skin232.json --ue-log "$qaOut/material.log"
```

查看 `summary.html`、`report.json` 与同目录 217 张场景线性 float32 EXR。命名中的 l 为灯位、g 为名义间隙 mm、s 为肤色。r0、r1 为 20D 的原长和拉伸，r2、r3 对应 100D。每个灯位和肤色共享无袜帧，每个灯位、间隙和材料共享黑白底。72 组组合共用部分观测，不能将 1080 个分区条目当成独立重复试验。

## 材料、几何与照明

- [Rust 入口](../crates/reachin-export/examples/skin_coupling.rs) 读取 #175 黑色 20D 与 100D 补丁。按横向和轴向伸长比 (1,1)、(1.5,1.25) 零剪切烘焙，使用 #60 小腿纹素 (223,405) 的均匀场覆盖全腿。每区沿用对应组的伸长比。20D 动态覆盖为 159/255、116/255。100D 绒面以 B 通道 252/255、216/255 静态遮挡，动态 R 为零不能解释为裸肤。名义厚薄只经过配方烘焙一次，未测量局部厚度、形变或压痕。
- 在 CC0 标准人台顶点法线方向外移 0.05、1、4 mm。名义贴合使用 0.05 mm 防共面。几何覆盖整个下身供取样，非裁片或碰撞解。记录相机光线两次首交点的距离 `ray_depth_mm`，它随视角变化。外壳用面法线，便于与首交面 CPU 参考对照。主体皮肤保持平滑。缺失交点、背面、逆序、负 X 侧和暗皮肤信号均值不超过 0.002 的点排除。脚背额外要求前向深度大于 85 mm。
- 五个区域沿 Z 为 680、460、300、115、65 mm，半宽 15 mm，脚背半宽 22 mm。按视角余弦 ≥0.8、[0.55,0.8)、<0.55 分组。72 个灯位／间隙／材料伸长／肤色组合各须覆盖全部五区 × 三视角带，每区带至少 8 个实际有效像素。缺档、重复、标签不符或采样稀疏均失败，并报告缺口；不能将暗区掩掉后对仅存的观测报通过。轮廓的像素滤波与中心光线可能不一致。
- 锁定正交镜头、黑环境、曝光 0、线性 Rec.709 和种子 23101。三组线性肤色为 (0.12,0.052,0.031)、(0.38,0.183,0.108)、(0.72,0.46,0.33)。保持几何与应变换灯，保持灯位换应变。报告记录相机、两盏单独启用的方形灯位置及基础参数。

## 如何读取分量

`skin` 只含宿主，`yarn` 在黑色发射底上保留纤维响应，`combined` 为穿袜结果，`shadow` 仅关闭袜体的相机可见性，保留真实直接光投影。没有额外微阴影或接触 AO。孔隙和纤维内透过共用一次 Optics V1 Alpha。关闭漫反射和光泽间接反弹。白色单位发射底减黑底得到逐通道透过量，独立比较 Rust 的 0.001 余弦步长查表。报告另列穿袜减裸肤和投影减裸肤的有符号 RGB。显示图、皮肤总亮度比均不参与透射计算。

独立平面控制检查纯孔透过 1、完全遮挡透过 0、移除外壳后恢复裸肤、关闭再恢复阴影后恢复原组合。纯孔照明受采样影响，比较整帧均值，保留像素最大差。逐个关闭皮肤、纤维的 Specular IOR Level，记录组合减关闭后的带符号响应，允许能量重分配导致负差值。它们不能相加重建纯镜面通道。另以 32° 方形光源和半平面测量线性投影的 50% 位置与 10–90% 宽度，位置偏离几何投影超过 0.25 mm 或宽度未随间隙递增会失败。全腿最大通道误差 0.1 是此夹具的粗差报警线，不能代替跨端或实物标定。

## 宿主边界

[UE 原生门禁](../plugins/unreal/docs/NATIVE_MATERIAL_V1.md#reproducing-the-focused-native-test) 使用带 `--with-qa` 的包。UE 5.9 DX12 SM6 在真实材质函数中分别对纯孔、完全遮挡和四种冻结 RGB8 进行正视和 60° 线性 GPU 回读。保留原无效分区回退至烘焙 Alpha、缺图退化和资产重开检查。UE 全腿、皮肤分量和投影仍未验证。Cycles 缺失 Optics V1 时本实验失败，未用静态替代补齐。两端均无实物透肤标定，不能据此推断全局光照下的简化等式或声称照片复刻完成。
