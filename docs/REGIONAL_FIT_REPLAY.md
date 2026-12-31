# 显式分区路径的真实生成网格回执（#218 / #193）

使用 #217 的单腿导出和 #193 的稀疏来源 chart。只处理有明确声明
的 LOD0 来源角点；不从渲染 UV、世界高度、位置最近点、裸腿轮廓
或未提供的 LOD 折叠关系推导实际针织/身体对应。

```sh
reachin-cli single-leg --wardrobe wardrobe.json --overrides leg_overrides.json \
  --chart-map chart_map.json --out selected-leg
reachin-cli regional-fit --package selected-leg --input regional-request.json \
  --out selected-leg/regional_fit.json
```

后一条命令是独立可选的只读资产核验；不重建、不修改原 GLB/OBJ、
材质、导出路径、贴图或旧全局参考。只有所有输入验证完成，才在
同目录独占临时文件写入完整回执、sync 后以 hard link 原子发布新名，
已有目标不会覆盖。文件系统不支持 hard link 则拒绝，不退回非原子
写入；写失败清理本次自有临时文件，不产生部分最终回执。假定调用方
提供可信目录，不将字节哈希或路径操作声称为恶意目录竞争防护。
读取固定的原
`chart_map.json`、`chart_samples.json`、`wardrobe.json`、
`leg_overrides.json`、`single_leg_manifest.json`、`body_preview.obj`、
`stocking_lod0.glb`，有文件大小、路径边数限制（每路 4096 边，
最多256段）；不读取输入指向的他处 mesh 文件或外部 glTF 资源。

## 输入与来源

请求 JSON v1：

- `binding`: `piece_id`, product/body_asset/rest_pattern（均含精确
  `id,revision`），`side`, `body_topology_sha256`, `glb_sha256`,
  `chart_samples_sha256`。SHA-256 是字节一致性绑定而非签名。
  校验实际 LOD0 GLB digest、已保存 map/wardrobe/override digest、
  来源 OBJ 的有序三角索引 digest、选中腿集合以及实际三角角顺序。
  GLB 专用读法拒绝重复 JSON key 与未支持的几何记录/扩展，仅接受
  生成器的原始未变换 bind mesh。按保存的实际 bundled body 骨架
  检查皮肤的 0..13 joint 顺序、名称、父子节点、局部平移、逆绑定
  矩阵，再按 JOINTS_0 的皮肤下标检查每个顶点的选侧权重。
  拒绝 Draco/meshopt/instancing、额外变形或外侧顶点。
- `size_chart`: 完整 #199 `SizeChart` v1。选定 body/size key 必须
  匹配绑定，已提供的唯一 chart 区域及 RestRegion 尺寸、针/横列数
  必须与其一致；六区顺序与 #199 一致。chart 中没有身体测量。
- `regions`: 六个区域记录 `{region, segments?, reference_area?,
  area_split?, limits?}`。未提供面积分割默认为 unknown；未提供
  segments 的区全参考量处于未分配状态，不等同于真实袜子穿不上。
- 每段 `{reference:{start_mm,end_mm}, axial, projection_axis,
  hoop?, shear_cos?}`；`reference` 为所在区域-local 松弛轴向 mm，
  `axial`/`hoop` 是有序数组，每边 `{output_triangle,from_corner,
  to_corner}` 指已映射 LOD0 三角 ordinal 的 0..2 实际角点。
  输出角点必须与 GLB 索引流匹配；跨三角仅同一实际输出顶点或
  完全相同的规范来源重心支撑及精确导出位置可连接，lift/chart 仍
  必须一致。重算实际保存 map 的 checked source sample，拒绝来源
  或地址矛盾；非整数坐标 JSON 往返允许 1e−10 数值容差，整数地址、
  identity 保持精确。轴路径 lift U 恒定、V 严格前进、端点吻合明确
  reference 区间。不是搜索/自动规划路径。
- 可选 `chart_triangles`：1–256 个不同的输出三角形，每项为
  `{output_triangle,source_triangle,source_vertices}`，最后一项是
  三个按来源面的顺序排列的顶点 ID。它们必须与选定的已映射 LOD0
  回执完全匹配；不是任意三个顶点、自动邻域或者重哈希后的任意外部网格。
  未提供该项时不计算且不追加字段。
- 可选 `material:{material_asset,ledger,allocation}`；asset 必须和已
  绑定且通过 SHA 验证的实际产品模板材质 key 相同。`ledger` 是
  显式 #202 `LedgerInput`，用真正模板 typed `Fabric` 重新校验计算，
  不从光学或质量估计获得材料。`allocation` 使用 #218 `Unknown`、
  `UniformReferenceArea` 或 `Assigned`。缺少该整项则质量和纱长未知。

## 量的意义

从实际 packed GLB 的 canonical bind-mesh POSITION accessor 读取
f32 米制坐标并提升为 f64；实际轴向弧长 = 各显式边 3D 长度和，
投影路径长 = 各边在调用者提供单位轴上的绝对投影长度和，不是端点
位移；实际输出采用通过单位校验后的归一化轴（回执保留原轴）。
投影差与参考未分配间隙不同。可选 hoop 仅在恒 V、lift U 恰一次
单调正或负绕、精确来源/几何端点闭合、无中间重复拓扑点的完整 chart
环时才给真实生成网格的路径长度；不完整环保留明确 unknown。这里的
“简单”是拓扑/来源路径，不证明三维无自交/接触。结构不合法的路径
（stale/foreign/unmapped/invalid corner/断开）拒绝整个回执。

`observations` 保存实际路径、每个节点的精确来源支撑/生成位置/
检查后的 chart 地址、真实弧长、投影、axis 和可选环状态；
`regional` 是 #218 生产无关的参考/面积/有效长度/存留质量账本。
F/shear 未提供独立输入时 unknown（真实轴/环长度不足以推导完整 F）。
设定的角度/剪切不是实测推断；生成网格的观察明确标记
`measured_on_generated_glb_bind_mesh_not_physical`，底层来源保持 nominal。
任何结果均不声称人体测量、压力、仿真、真实贴合、全区域物理覆合，
不钳位伸长，不根据实际或投影长度删除松弛材料域。

### 局部材料梯度（可选）

`chart_gradients` 对每个显式三角形重放三个已绑定角点，使用作者声明
的周长与区段长度将 lift U、V 的差值换算为米制松弛边；不读取渲染 UV。
两条边构成 `D_rest`，实际 GLB 米制边构成
`D_mesh`。报告 `F = D_mesh · inverse(D_rest)`
的两列（m/m；分别为环向/横列走向与轴向/纵行走向），以及列范数
（两个方向的伸长比）、列夹角的余弦（未剪切时为零）、列叉乘的范数
（无符号面积比）。`chart_winding` 是命名 chart 下有序 2D 三角形的
方向，不判断 3D 反转、穿透或力学稳定性。保留显式亚整圈 seam lift，
不自动取最短跨缝路径；整圈相位别名、缺失或不匹配的来源、重复角、
退化或无法表示的度量拒绝整个回执。

使用的是作者声明松弛 chart 和实际 packed **绑定姿态**袜体，
不是动画变形、真实织物标定或人体测量。局部结果不进入
`regional` 分区路径/F、余量、面积分割或质量/纱长账本；无独立
数据的旧区域量仍为 unknown。不推断全区域覆盖。

## 验收范围

`cargo test --locked -p reachin-cli --test single_leg_cli actual_generated_source_path_regional_fit_preserves_reference_and_material -- --nocapture`

同一实际托管网格测试也选取一个确切的来源三角形，独立从
GLB 角点与作者 map 重算梯度，核对两个伸长方向、剪切和面积比，
保持旧账本，拒绝错误来源/顶点顺序、未映射、重复和超过上限的请求。
单元控制覆盖旋转、双向缩放、剪切、反序、显式跨缝和退化拒绝。

真实 hosted 测试先生成选中开口左腿，给两片明确源三角形分配合成
300 mm 松弛区 chart，依赖实际输出对应源点 2690→3351→2743（预先
声明 0/110/220 mm 的 U-恒定参考路径，另80 mm待分配）。从实际
GLB独立重新读取指数和顶点，比较真实弧长、投影、伸长比及80 mm
余量，不把原始 CC0 BODY 位置当作生成结果。非完整 hoop 保持未知；
独立显式材料测试从真实模板执行 #202，检查未分配用纱/质量，
然后做 stale/foreign/断开/错误索引/修改回执及已存在输出的拒绝测试。
额外重哈希篡改后的真实 GLB 与 sidecar，验证交换皮肤下标、改关节名称/
树/平移/IBM、Draco/meshopt/instancing、未支持扩展及重复 JSON key
仍被拒绝，而非仅 SHA 不同。模拟写入失败及竞争目标的单元测试要求
不存在部分最终文件且不覆盖目标；验证原生成文件全部 SHA 不变。本节记录编写时作者本地没有 Rust 工具链，须由托管 CI（`single_leg_cli`）执行验证；不声称本次文档审计已在本地运行该路径。本阶段 #218 仍为**部分**，
没有自动产生完整区域对应、组织、接触、压力或物理求解。
