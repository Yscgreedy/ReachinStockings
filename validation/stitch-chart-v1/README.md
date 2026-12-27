# Relaxed stitch chart V1 · #192（独立地址与已供参考求值）

新增的[有界图表与蒙皮回查](../../docs/STITCH_TRACKING.md)单独支持左右足尖和共享裆片，
并使用实际生成的网格与保留面测试变形。下文的单腿限制适用于原始周期接口。

上级 #160，依赖 #158/#168/#170/#190。此项新增
`reachin_core::stitch_chart`，是**显式提供参考的单腿分区 chart** 与
共同地址求值，不生成曲面、纹理、实际缝线或针织组织。旧 Recipe、曲面
求解、GPU、baker、ABI、导出及 PatternLayer 算法均未改。

## 单位、身份与输入边界

- 每个材料点绑定现有 `leg_override::LegSide`（具体解剖 Left / Right）、
  `piece_id`、`chart_id`、现有 `sizing::Region`、`mapping_version`
  （非零的参考映射修订，另有 schema_version=1），以及 region-local
  needle/course 整数+独立分数。piece 身份语义与 #190 一致，**不**
  从世界 X、镜头、腿在当前姿态的位置或重叠 render UV 判断侧别。
- 构造需要调用方明确提供 #199 的 `RestRegion`（start/length/
  circumference 均为 mm，正整数 needles/courses）及其 rest pattern
  `AssetRef`（id+非零 revision）。输入值视为声明的松弛版型数据；
  本项不负责从人体、当前 UV、仿真拉伸或面面积反算松弛尺寸，不验证
  外部资源表/字节真伪，不做真实纺织实测标定。#207/#217/#218 后续须
  提供实际源对象、分区/侧别、版本与参考角点，保证同一引用不可变。
- 每个 ReferenceCorner 携带以上地址、其 needle_count/course_count、
  rest pattern 引用以及**显式 U winding**。与当前 checked chart
  的任何身份、source revision、region、schema 或计数不符即拒绝；
  不将另一侧或不同分区相同 UV 当成同一材料点。所有角点即使身份
  相同，也须由生产者声明 `SingleLegRegion`。SharedCrotch、
  ToeHardJoin、Unknown 无支持；脚区可以有合法光滑单腿 tube chart，
  但 toe cap/heel hard transition 不能假装属于连续单腿参考。
- 当前限制 ID 128 字节，计数 1…1,000,000，U winding 绝对值
  ≤1,000,000；有限、可表示的松弛 mm（轴向每列需在 f64 中可区分），
  不支持的极端数值拒绝。输入采用 Rust checked 构造/查询，输出
  `Serialize` 为诊断地址/状态；尚未定义跨宿主的整个 chart 文件
  加载、存储、角点资源散列或可写 Recipe JSON 扩展。

## U 周期、V 裁切、镜像及毫米转换

- U 周期 `N=needle_count`。canonical needle index ∈ [0,N)，
  fraction ∈ [0,1)；signed whole needle 使用 Euclidean div/rem
  拆成 winding 与 canonical index，分数保持独立，正负整数整周期
  重复数精确。源三角形提供每角的 lift
  `u_lift = winding*N + needle.index + needle.fraction`；
  canonical 地址不包含 winding，winding 是查询的参考相位 lift。
  不以最短弧猜跨缝方向，也不直接插 canonical UV（例如 7.5→8.5
  相位须在 lift 内穿过整数 8，而非走筒面反侧）。显式 lift 三角
  U span 大于一整周期拒绝，不自动缩短。错误但形式合法的生产者
  winding 不能凭位置盲查；该 provenance 属后续 producer 验收。
- V **非周期**，course index/fraction 对应本区长度。HalfOpen =
  `[0,C)`（分区间默认应由 producer 选择半开，终边归下一分区）；
  Closed = `[0,C]`（仅显式标注实际独立终止裁切边），精确末点
  是 (C,0)。不得 wrap、跨区插值或钳位非法输入。同一绝对轴向
  mm 的不同 region 边界仍是不同地址，必须由生产者选择归属；
  本项不判断哪一区是实际 terminal。
- Canonical normalized U/V = (index+fraction)/N、/C。输出
  declared_rest_mm = [U * declared circumference_mm,
  start_mm + V * declared length_mm]；U mm 回读规范在本周期内，
  超周期原始输入可用 winding 恢复。反向 `from_declared_rest_mm`
  接收带符号 U hoop mm 及**绝对**轴向 mm；#218 使用分区局部
  axial_mm = absolute_axial_mm − RestRegion.start_mm。计算用有限
  f64；需要精确整周期/整数计数请使用 `from_indices`，不从 mm
  浮点误差猜整针。恰好 V terminal 仅 Closed 接受；无法表示的
  内部位置/端点数值拒绝而不折叠材料区间。规范化 U/V 和声明 mm
  两步均检查**两端身份**：实际正分数不得被舍入为 U=0/V=0，
  正 U/V 不得在 mm 转换中变成 0/start_mm；真实末点仍仅 Closed。
  这不是保证任意两个非端点的微小分数均能在 f64 中彼此区分。
- `ReflectU` 是显式 U lift 反号（围绕 U=0 缝线）；重规范化后
  V、piece、side、region、rest source、mapping_version 均不变。
  二次 parity toggle 恢复原选项；二进制可精确表示的分数双镜像
  精确恢复，普通 f64 分数按浮点误差，不能表达的补分数拒绝。
  **不**更改 S/Z 纱线手向、交替方向、材料属性或实际腿侧。若以后
  用于 PatternLayer，需要明确采用反射后的设计 U；本项不自动调用。

## 已供参考角点、变形曲面与 LOD

`lookup(triangle, barycentric, parity)` 对**同一个**单腿单分区
reference 三角进行线性重建。先校验角点/计数，使用相对于首角的
U/V 精确整数差和分数差，避免把大绝对 winding 转成 f64 后丢分数；
非退化 reference 的归一二维有向面积绝对值须大于最大边长平方
×1e−12。barycentric 必须 finite、各 [0,1]、和偏差≤1e−12，
规范化其和；精确顶点/非零权重共同定值轴保持原整数及分数。
其余插值为 f64，禁止假设跨缝的 shortest arc，也不隐式重投影
图案。极近离散边界的非精确浮点输入可有数值误差，不承诺从实际
体表恢复真实整针/列；合成样例门禁 U/V ≤1e−6，指定整数重复精确。

`lookup_surface` 或独立 `surface_barycentric` 可由**调用方选择并
明确配对**的当前三角位置与查询点提取权重（不是找最近面/自动
定位所属腿）。采用边长尺度归一化，拒绝退化三维三角（面积相对
最大边长平方≤1e−10）、不在其面内（归一平面偏差>1e−9）或
超出三角的点；边界 1e−12 内浮点 roundoff 才接受并裁到边。
没有把任意世界点投影为合法材料点的路径。

如果同一材料点经过明确已供参考角点保持关系的仿射、伸缩、剪切、
全局反射、重新四分/LOD 后仍在选定的三角中，求值的相同 barycentric
关系得到相同地址。此项未追踪生产实时面对应、骨骼变形、任意
非仿射 remesh、折叠或真实 LOD 传递；#217/#218 和之后 CPU/Studio/
baker/Blender/UE 联合实验还需验证这些来源，校验不等于实际生成。

## 无效参考与 legacy UV

`resolve(None/Some(reference),...,legacy_uv)` 明确返回带
`status` 的 Mapped（含地址/版本/规范 UV/声明 mm）、LegacyUvOnly
（原因与原样 finite 旧 UV）或 Unmapped（原因）。缺失、退化、
错误侧别、跨区、count mismatch、未支持足尖和共享裆均无合法
新 stitch address；旧 UV 若可用只能保留旧链路，**不得**自动将其
变成新 PatternLayer 输入，也不得通过 fallback 宣称已建立坐标。
既有 Recipe/solver/GPU/导出行为与数据路径未改。

## 冻结合成验收

[fixture.json](fixture.json) 使用声明的 8 针/16 列、80×160 mm
局部筒段、40 mm 轴向起点；是合成工程数据而非真人或实测针织开样。
10 个固定案列包含跨缝、双腿相同 UV、±17/约百万整数重复、反射、
精确缝线/顶点及同一关系四分后的 child triangle。已供参考原始
U 7.5/8.5/7.75 与重心 (.125,.625,.25) 得 8.1875，
规范 needle (0,.1875)、winding=1、course (4,.5)；即
U=.0234375/V=.28125，声明 mm (1.875,85)。对应 child
参考 8/8.5/8.125，重心 (.25,.25,.5) 得同样地址。若直接平均
canonical U，独立负例偏差>0.25，确认错误方法能被识别。

Python 独立 Fraction 全局求和/Gram 反解实际 7/7（10 个固定
expectation、6 种仿射/伸缩/剪切/反射姿态及重分面关系、错法与
退化负例、正分数在浮点规范化或 mm 读数中折叠到端点的反例）；
它**不是**实际 Rust 测试。源中的 9 项 Rust 测试覆盖同一 fixture、
当前三角实际求权重、精确循环/镜像/mm 端点、身份与不支持拓扑、
reference/geometry 退化、坏数值及状态输出；另直接验收与参考合法
三角形精确顶点 lookup 的端点折叠拒绝，保留真实端点与有效内部。

```sh
python3 -m unittest discover -s tools -p test_stitch_chart_fixture.py -v
cargo test --locked -p reachin-core --lib stitch_chart::tests::
```

本地已执行 core 回归和独立 Python 样例。全衣生产映射、跨宿主、
真实松弛尺寸或图案绑定位移仍需独立验收。
