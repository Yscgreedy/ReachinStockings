# #223 静态穿着目标解析和同一生成资产回执（部分）

在 #218 已验证选侧实际 LOD0 bind mesh 的基础上，比较**用户声明的
穿着状态目标**与同一不可变生成资产。该命令并不施加位移、进行
仿真、改动设计、改写 `ProductDocument::WearState` 或根据碰撞预测
压力；#212 的组合命令缓存、#173/#179 的实际褶皱/自接触和 #181 的
实际固定件仍待开发。此处是 #223 的可执行目标诊断/纯回放阶段。

```sh
reachin-cli wear-targets --package selected-leg --fit-input regional-request.json \
  --input wear-state-request.json --out wear-targets.json
```

内部重新执行严格 #218 的 `regional-request.json` 及实际 package
校验，不从可被修改的旧 report 直接取数据。验证精确 chart/source/
GLB/wardrobe/overrides SHA-256、产品/人台/side/参考版型 revision。
保存的目标回执不改动原资产、原 #218 回执或原项目；复用完整报告
同目录独占临时文件 + 原子 no-clobber 发布，文件系统不支持时拒绝。
假定可信输出目录，哈希是字节一致性绑定而非签名。

## 输入契约（V1）

- `binding`：和已验证 #218 完全相同的 binding 对象；另有
  `fit_request_sha256`（原始请求字节）及 `expected_reference_length_mm`，
  必须与已选 #199 全参考长度一致。回执另保留实际 legacy 解析的
  relaxed length 和 cut（只对照，不重定义新 chart）。
- `frame:{origin_m,axis,source}`：明确有限原点和单位轴，用于声明
  目标轴向坐标系。实际高度只有选定 top 参考端点被明确观测时，才
  通过该坐标系求得；不会从世界 Y 或投影长猜穿着滑移。
- `anchors`：不可变的声明式参考锚点（`id,role,region,reference_mm,source`）。
  `local` 为调用者定义的局部点，`top` 必须在袜口参考末端，`heel`
  必须对应 #199 足区的名义跟位，`toe` 为足区名义起点。各特殊角色
  至多一个，不声称人体语义测量。仅精确匹配已验证 #218 端点且不歧义
  时报告实际生成角点、frame 中的坐标，以及和**同一 bind baseline**
  相比的实际坐标位移 0；没有实际对应/歧义时 unknown。实际相对滑移
  无第二对应映射而未知，不因固定资产而声称 0 滑移。
- `baseline` 和每次 `set` 都是完整静态 `Targets`：`source`（声明
  的来源）、可选 `wear_height_mm`、`axial`（`{"displacement":{"mm":…}}`
  或 `{"relative_slip":{"mm":…}}`，互斥，不相加）、`twist_deg`、
  `heel_offset_mm`、`toe_allowance_mm`、`cuff_roll_mm`。参考趾余量
  可跟名义版型对照但实际余量未知；翻卷、扭转、实际拉力未知。
  非法/非有限量、负长度或超出已选参考袜口/跟位范围的量拒绝，
  不钳位或裁掉材料。目标位移并非力输入。
- `fixed:[anchor_id,…]`、`overrides:[{anchor,control},…]`。
  优先级：固定零目标 > 局部 override > 角色目标（跟部 offset；
  top 高度只在精确实际端点和明确坐标系已知时能转为位移） > 全局
  axial。列明被高级目标压制者，不累加不相容的 slip 与 displacement；
  重复/不存在的锚点控制拒绝。固定点是目标，不是已实现的约束。
- `surface:[{region,reference:{start_mm,end_mm},surface_mm,projection_mm?}]`
  和 `accumulation:[{source_region,reference:{start_mm,end_mm},destination_region}]`。
  参考区间为该区 local relaxed mm。`surface_mm` 正、可选投影不大于
  目标表面路径。只与完全相同 region/reference 的实际 #218 路径
  弧长/投影/伸长对照；目标/实际差为实际减目标。目标投影明确
  按 `frame.axis` 的绝对边投影长度定义，回执同时提供该归一化轴和
  #218 实际 `projection_axis_used`。仅同向或反向（绝对投影使符号
  无关，单位轴差容差1e−12）才报告投影差。轴不同时保留原有实际投影
  和目标值及各自轴、标记 `axis_mismatch`，投影差为 unknown；表面弧长
  的对照仍有效。没有精确实际区间不会插值或把旧路径重命名，实际值 unknown。若 #218 有调用者明确
  声明的几何伸长窗口，目标额外列出 above/below/within（只判定
  该用户窗口，不声称物理可行性）。`accumulation` 明确
  保留参考材料给待实现的褶皱/堆积求解（目的区只是目标标签），
  不直接施加折叠。两类区间在每个原始区不得重复/重叠/越界；总参考
  长度 = 声明已铺展参考 + 预留堆积参考 + 未分配补集，闭合≤1e−9。
  原 #218 的实际区域/整体面积、纱长、存留质量和完整来源回执不可变。
  这些假设目标不产生新的面积、有效纱长或质量分配。
- `commands`: `[{"op":"set","id":"downshift","targets":{...}},
  {"op":"reset","id":"restore"}]` 最多64条，ID 唯一，非增量；
  `reset` 恢复经过验证的完整 baseline。baseline 失败拒绝整个回执，
  语义不合法的候选 set 被记为 rejected，保留上一个有效静态目标
  及原因，后续照常回放。结构/外部绑定失败不产生回执。这只是纯
  目标状态的回放/失败处理，不声称已恢复实体网格、物理状态或缓存。

## 验收

`cargo test --locked -p reachin-cli --test single_leg_cli actual_400mm_static_wear_targets_replay_preserves_one_bind_asset -- --nocapture`

真实 hosted CLI 测试创建独立的名义 KneeHigh 400 mm 设计（legacy
relaxed length 明确为400，另有6区新合成 #199 chart 总长度400），
真实生成并保存一个开口左腿。稀疏 #193 source map 在合成 calf 区
150 mm 中声明 local 0/55/110 mm 的 U-恒定路径，实际输出须独立
从 packed GLB 索引/POSITION 重新测量；这是来源可复算的实际生成
路径，不是实际小腿解剖测量，也不是把前一轮300 mm材料区重新命名。
#218 已观测参考110 mm，另290 mm未有分配证据。显式 #202 用真正
选中模板的 typed Fabric 与已给账本计算名义量，跨状态保留原量。

平整目标、下滑目标、一个重叠候选拒绝、踝部堆积目标、恢复目标
共用一份 verified bind 资产。踝堆积示例明确划分目标铺展325 mm、
堆积预留40 mm、未分配35 mm（合计400 mm；实际仍是原生成资产），
固定>局部>全局相对滑移的优先级、实际已观测 anchor 位移与目标差、
未知顶端高度/物理控制、拒绝后有效状态和恢复完全相同。相同请求
字节重开报告字节一致，#218 原回执重新生成亦一致，原 package
所有文件 SHA 不变。另以同一实际 GLB 的 Y 路径对照正交 X 轴目标，
投影差必须 unknown；反向 Y 轴允许比较（绝对投影）。外部绑定不符
和已存在输出拒绝。

```sh
python3 tools/check_wear_targets_223.py
```

独立 Decimal/CC0 源夹具预检可验证名义区间补集、目标优先级和来源
拓扑 SHA，原 BODY 路径与实际生成 GLB 路径不可混用。本地无 Rust
工具链，实际 CLI 和旧门禁由正常 hosted CI 执行；当前不能宣称真实
GLB 测量已通过，更不宣称四个物理穿法已生成、实际地拟真或恢复。
