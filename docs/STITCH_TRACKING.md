# 针织材料点的有界图表与变形回查（#192）

[局部图表](../crates/reachin-core/src/stitch_chart/patch.rs) ·
[蒙皮与保留面](../crates/reachin-geometry/src/stitch_tracking.rs) ·
[实际网格回归](../crates/reachin-geometry/tests/all/stitch_tracking.rs)

## 材料归属

单腿筒面继续用 [StitchChart](../validation/stitch-chart-v1/README.md)。
U 以针数为周期，V 按分区边界裁切。单腿接口仍拒绝跨硬接缝和共享裆的三角形。
在接缝处分片，给每个片内三角形单独提供有序角点。

足尖和共享裆片用独立的 `PatchChart`。足尖是 `Toe(Left)` 或
`Toe(Right)`，共享裆是 `SharedCrotch`，不分配虚构的腿侧。
两个轴均有界，首末端点不同，U 镜像为 N−u。每个地址携带所属图表、
裁片、版型引用与修订、映射版本、针列计数、整数和分数、局部归一坐标
与声明的松弛毫米。尺寸和地址由调用方提供。不得从当前网格尺寸推测松弛量。
角点跨图表、跨侧、重复退化或任何地址派生值不一致都会拒绝。

## 调用顺序

1. 用 `generate_stocking_assets_with_provenance` 一次性取得网格和来源记录。
   针对切线拆点前的 LOD0 建立 `Binding`，包含源面序号、三个有序顶点编号
   及同一图表下的角点。调用方负责配对正确的资产版本、姿态骨架和参考片。
2. 用 `evaluate_pose` 求骨骼矩阵。调用 `PosedFace::bind` 选择 LOD，
   验证源面、目标面的反向记录、三个角点的原根与顺序以及蒙皮和 UV 属性。
   足尖要求构造器标记与同侧骨骼支持。共享裆要求显式指定，并检查骨盆和
   左右大腿共同影响以排除单侧腿面。骨骼检查本身无法确定解剖边界。
3. 已有材料点重心权重时使用 `track`，直接保留输入权重求地址，同时求当前
   三维位置，避免整数缝线因逆算舍入偏移一个周期。已有当前面上的点时用
   `PosedFace::lookup` 反算重心。面外、无效姿态及退化曲面返回错误。
4. `track` 的可序列化结果区分 mapped、legacy_uv_only 和 unmapped。
   缺失参考可传入 `Err(Failure::MissingReference)`；面被替换或塌陷时只保留
   调用者给出的有限旧 UV 与原因。不会沿最近面、塌陷后的替代顶点或另一条腿回填。

## 固定回归

在内置标准人台闭趾连裤袜上冻结四个原始网格面。测试显式提供局部参考，
使用实际蒙皮与简化记录。面号仅对该测试配方和拓扑有效。

| 归属 | LOD0 面 | 有序源顶点 |
|---|---:|---|
| 左足尖 | 4608 | 2208, 2487, 2488 |
| 右足尖 | 6063 | 3122, 3123, 3193 |
| 共享裆 | 339 | 232, 242, 233 |
| 右腿跨缝 | 724 | 501, 502, 503 |

Relaxed、Squat、SeatedCrossed × LOD0/1/2 × 四个材料点共 36 次回查。
本地最大归一坐标绝对误差约 1.11×10⁻¹⁶，门限为 10⁻⁶。
另测整数周期、错侧、失效来源、缺失 LOD、非有限骨骼变换、丢失面及旧 UV 回退。
这组稀疏样例不覆盖任意重拓扑、自动生成全衣图表或跨宿主图案相位。
现有 CLI 图表文件、默认导出和渲染路径保持不变。

```sh
cargo test -p reachin-geometry --test all stitch_tracking:: -- --nocapture
cargo test -p reachin-core
python -m unittest discover -s tools -p test_stitch_chart_fixture.py
```
