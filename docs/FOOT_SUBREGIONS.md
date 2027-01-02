# 足部局部分区与包覆起点切环来源（#117B）

基于 `#117A` 的足部局部坐标系（[`foot_frame.rs`](../crates/reachin-geometry/src/foot_frame.rs)），在 [`foot_subregions.rs`](../crates/reachin-geometry/src/foot_subregions.rs) 中建立确定性的足部局部分区与包覆起点切环校验，为下游 `#118`（多区域间隙/轮廓基准）与 `#121`（袜尖局部细分与接触目标面）提供不依赖全局世界轴或固定顶点编号的结构化诊断输入。

本模块仅用于只读诊断，不修改输入网格、不改变既有闭趾或露趾默认生成输出、不单独授权服装裁剪，也不代表解剖关节标注或实物压力标定。所有分区阈值与几何边界均为未标定工程诊断代理（`calibration_status: "uncalibrated_diagnostic_only"`）。

## 公开接口与数据契约

- **`FootSubregion`**：按面片分配的 9 类足部局部分区枚举：
  - `Forefoot`：位于包覆起点切环近端的前足区（`s_forefoot_start_m <= s_c < s_cut_m`）。
  - `CutRing`：跨越人台参考切面 `s_cut_m` 的面片带；袜体上的此标签不表示这些面片构成闭环。
  - `ToePeak`：围绕 `#117` 远端突出见证点（`DistalPeak`）的趾端突出区。
  - `InterToeSpan`：位于相邻两个远端见证点横向区间 `[u_min_m, u_max_m]` 内且处于过渡分裂面 `s_interval_m[1]` 远端的跨趾悬空带。
  - `ToeDorsal` / `ToePlantar`：远端趾区的背侧（`+up`）与跖侧（`-up`）表面。
  - `ToeMedialMargin` / `ToeLateralMargin`：远端趾区的内侧（大趾侧，`-lateral`）与外侧（小趾侧，`+lateral`）边缘，受单足侧向位置约束，避免趾缝内壁被误标为对侧外缘。
  - `Unclassified`：足前区外（足跟/踝/小腿/大腿/对侧腿）、退化零面积面或触发显式回退（fail-closed）时的所有面片。
- **`WrapStartSpec`**：人台参考切环的局部与世界坐标来源，`source` 区分 `neutral_body_mesh`（独立复核人台截面连接关系）和 `body_observation`（只校验传入的人台观测截环），包含 `s_cut_m`、相对足长比例 `s_fraction`、过渡区间 `s_interval_m`、`TransitionEvidence`、非重复闭合环点列 `ring_world_m` / `ring_local_m`、`width_m`、`height_m`、`perimeter_m`、`area_m2`、`closure_error_m`（轴向平面残差；仅 `neutral_body_mesh` 包含人台闭环共享边插值错配）、`max_edge_length_m` 及 `is_simple_closed_ring`。
- **`FootSubregionReport` / `FeetSubregionDiagnostic`**：支持 `serde::Serialize`（`schema_version: 1`），记录每侧回退原因、置信度、局部坐标系摘要、包覆起点切环、按内侧→外侧排序的远端见证点、跨趾带与弦段、分区域面数/面积/局部包围盒/面积质心，以及与输入三角形同序的 `face_labels`。
- **`classify_neutral_foot_subregions(positions_m, triangles, frame)`**：在中立人台网格上调用 `diagnose_neutral_feet`，独立复核切面单环闭合度并在 `LocalFootFrame` 局部坐标内完成分区。
- **`classify_garment_foot_subregions(garment_mesh, open_toe, body_observation)`**：在不改变拓扑的前提下对已配准袜体网格（任意 LOD）进行局部坐标分区：
  - `open_toe == true` 时保留露趾语义，不构造闭合 `WrapStartSpec`、`peaks`、`inter_toe_bands`，也不产生任何 `ToePeak` 或 `InterToeSpan` 面片。
  - 闭趾的 `wrap_start.source == "body_observation"` 只描述传入的人台参考环，即使袜体切面有开口也不声称袜体闭合；`is_simple_closed_ring` 与 `closure_error_m` 均不是袜体拓扑或接缝测量。
  - 任一侧已有回退、左右侧标记不匹配、置信度不在 `(0, 1]`、局部坐标系不合法、截面/过渡括号不一致或参考环不简单时，该侧 fail-closed：显式 `fallback`、`confidence == 0.0`、`wrap_start == None`、全部面片标为 `Unclassified`，不影响另一侧。过渡括号下端必须是候选切面，上端须严格位于足尖之前；最宽截面不得落在切面远端。每环最多 1024 点、每侧至多 5 个远端见证点；有限局部坐标的数值上限为 1000 m，不是物理阈值。

## 运行与复现命令

```sh
CARGO_BUILD_JOBS=2 cargo test --locked -p reachin-geometry --test all foot_subregions:: -- --nocapture

# 兼容原有双参数 SVG 诊断
cargo run --locked -p reachin-geometry --example foot_frame_diagnostic -- standard /tmp/standard.svg

# 可选输出分区 JSON 与彩色分区标记 SVG（要求使用新文件路径，不会覆盖已有文件）
cargo run --locked -p reachin-geometry --example foot_frame_diagnostic -- standard /tmp/standard-sub.svg --subregions-json /tmp/standard-sub.json
cargo run --locked -p reachin-geometry --example foot_frame_diagnostic -- generic  /tmp/generic-sub.svg  --subregions-json /tmp/generic-sub.json
cargo run --locked -p reachin-geometry --example foot_frame_diagnostic -- athletic /tmp/athletic-sub.svg --subregions-json /tmp/athletic-sub.json
```

## 内置 CC0 人台与袜体实测统计

以下数据均在当前提交上通过 `foot_frame_diagnostic --subregions-json` 与 `foot_subregions` 集成测试实际运行测得（使用 `ImportedBodyMesh::from_obj` 对内置 CC0 网格规范化，袜体采用闭趾/露趾连裤袜 `s_end = 0.90`、`thigh_squish = 0.0`）。

### 中立人台包覆起点切环与分区（左右对称，单侧统计）

| 人台 | 侧别 | 状态 / 置信度 | `s_cut_m`（比例） | 环点数 / 周长 / 截面积 | `closure_error_m` | 远端见证点 / 跨趾带 | `Forefoot` | `CutRing` | `ToePeak` | `InterToeSpan` | `ToeDorsal` | `ToePlantar` | `ToeMedialMargin` | `ToeLateralMargin` |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `standard`（7796 面） | Left / Right | 有效 / `0.7778` | `0.10682 m`（`0.7000`） | `89` / `215.95 mm` / `20.66 cm²` | `2.78e-17 m` | `2` / `1`（弦长 `15.45 mm`） | `194`（`100.27 cm²`） | `89`（`25.25 cm²`） | `165`（`5.47 cm²`） | `86`（`8.17 cm²`） | `500`（`32.00 cm²`） | `380`（`36.77 cm²`） | `111`（`15.33 cm²`） | `289`（`15.02 cm²`） |
| `athletic`（8048 面） | Left / Right | 有效 / `0.7835` | `0.10661 m`（`0.7000`） | `86` / `212.57 mm` / `20.71 cm²` | `2.78e-17 m` | `2` / `1`（弦长 `15.44 mm`） | `191`（`101.24 cm²`） | `86`（`25.19 cm²`） | `168`（`5.53 cm²`） | `82`（`7.94 cm²`） | `503`（`32.22 cm²`） | `385`（`36.92 cm²`） | `111`（`15.33 cm²`） | `286`（`14.90 cm²`） |
| `generic`（8184 面） | Left / Right | `unsupported_distal_transition` / `0.0000` | `None` | `None` | — | `0` / `0` | `0` | `0` | `0` | `0` | `0` | `0` | `0` | `0` |

### 闭趾袜体跨 LOD 局部分区面数（同套 `body_observation`）

| 人台 | LOD（总面数） | 侧别 | `Forefoot` | `CutRing` | `ToePeak` | `InterToeSpan` | `ToeDorsal` | `ToePlantar` | `ToeMedialMargin` | `ToeLateralMargin` |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `standard` | LOD0（`6390`） | L / R | `436` / `436` | `142` / `142` | `179` / `176` | `70` / `74` | `165` / `174` | `165` / `162` | `69` / `71` | `89` / `82` |
| `standard` | LOD1（`3834`） | L / R | `89` / `89` | `69` / `65` | `124` / `128` | `38` / `35` | `46` / `47` | `61` / `55` | `14` / `12` | `17` / `22` |
| `standard` | LOD2（`3356`） | L / R | `78` / `76` | `69` / `65` | `124` / `128` | `38` / `35` | `45` / `47` | `61` / `55` | `9` / `12` | `17` / `22` |
| `athletic` | LOD0（`6562`） | L / R | `429` / `427` | `142` / `142` | `182` / `181` | `67` / `70` | `164` / `174` | `166` / `162` | `69` / `71` | `91` / `85` |
| `athletic` | LOD1（`3936`） | L / R | `92` / `88` | `65` / `69` | `125` / `130` | `32` / `31` | `50` / `48` | `63` / `58` | `16` / `12` | `22` / `21` |
| `athletic` | LOD2（`3572`） | L / R | `80` / `78` | `65` / `69` | `125` / `130` | `32` / `31` | `49` / `48` | `63` / `58` | `11` / `12` | `22` / `21` |
| `generic` | LOD0 / 1 / 2 | L / R | 全部 fail-closed（`unsupported_distal_transition`，`classified = 0`，`wrap_start = None`） | | | | | | | |

露趾连裤袜（`open_toe = true`，默认 `s_start = 0.065`）在 `standard`（LOD0–2：`3330` / `2324` / `2324` 面）与 `athletic`（`3512` / `2546` / `2546` 面）上均保留 `fallback = None`、`wrap_start = None`、`ToePeak = 0`、`InterToeSpan = 0`（因裁剪下界高于前足带，全部归类为 `Unclassified`）；在非空远端露趾负对照（将含远端趾面片的袜体以 `open_toe = true` 传入）下，仍保留 `Forefoot` / `ToeDorsal` 等表面分类并严格抑制 `ToePeak`、`InterToeSpan` 与闭合 `WrapStartSpec`。

## 变换不变性与负对照覆盖

`crates/reachin-geometry/tests/all/foot_subregions.rs` 覆盖以下验证项：

1. **刚体 SE(3) 旋转与平移不变性**：对中立人台与闭趾 LOD0 袜体施加任意三维旋转与平移后，局部切环坐标、`s_cut_m`、周长、面积、见证点及跨趾带误差 `< 1e-12`，全部三角形标签逐面一致。
2. **单侧偏航与非对称水平缩放**：对左足施加 30° 单侧偏航或 `0.88×` 水平缩放后，未修改的右足 `FootSubregionReport` 逐字段完全一致，变换后的左足所有面片分区标签完全保持不变。
3. **负对照与 fail-closed**：双圆柱（`AmbiguousAxis`）、缺失单侧（`MissingSide`）、稀疏低区支持（`InsufficientSupport`）、人为开口前足（`NoClosedForefootSection`）、光滑融合单趾球（`UnresolvedDistalPeaks`）、非法坐标系与越界/非三角索引（`InvalidFrame` / `InvalidMesh`）、以及人台观测左右错置、轴向括号或截面篡改、超限环/峰和面积一致的自交蝴蝶结切环，均在对应侧 fail-closed 或返回错误。移除袜体某侧所有切面交叉面后只保留人台参考环，添加零面积交叉面不会被计为有效分区。
4. **重复调用确定性**：相同输入多次调用返回完全一致的结构体与逐字节一致的 JSON 序列化输出。

## 限制与未验证边界

- 本分区依赖 `#117A` 的中立姿态足部局部坐标系、前足过渡截面与远端轮廓显著峰见证点；远端峰为表面突出见证，不与五根生物脚趾一一对应，也不能替代摆姿识别或解剖骨骼绑定。
- 仅中立人台入口对实际人台网格的 `s_cut_m` 交线复核单环连接；袜体入口没有人台网格，只验证传入的人台参考环，更不验证袜体切面闭合；是否可安全用于闭趾缝合或局部细分仍须结合 `#118` 双向间隙/穿透基准与 `#119` 连续碰撞约束共同验收。
- 本次验证在 Linux CPU-only 环境执行，未在本地运行 GPU、Windows MSVC 或 Blender 5.3 宿主验收；Issue `#117` 保持开放直至下游验收闭环。
