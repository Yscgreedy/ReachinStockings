# 跨 LOD 骨架与形态目标传递（#220）

核对宿主骨架、权重与形态目标的来源。原生角色跟随需在宿主内另验。

- Schema: [host-rig.v1.schema.json](schemas/host-rig.v1.schema.json)
- Host rig contract: `reachin_body::host_rig::HostRigV1`
- Transfer & verification: `reachin_geometry::rig_transfer`

## 接口保证
- Leaves `SurfaceSample`, `GarmentVertex`, `MAX_JOINTS`, `Skeleton`, `StaticBody`, and ABI 1.0 structs unchanged.
- Supports arbitrary joint counts (>16), non-standard bone names, twist bones, >4 influences per vertex, and sparse shape targets.
- Strict JSON decoding rejects unknown fields, duplicate keys, non-finite numbers, cyclic hierarchies, invalid inverse-bind matrices, weight normalization drift > `1e-6`, and topology SHA-256 mismatches.
- Never treats the bundled 14-bone reference skeleton as an external character host rig.
- Preserves source-triangle barycentrics, seam ancestors, and explicit side checks across subdivision (`LinearSubdivisionPlan`), retained LOD1/2 faces (`FaceRetention`), and tangent-domain corner splits. Lost LOD faces and ambiguous bridge neighborhoods report `VertexRigStatus::Unavailable` rather than falling back to nearest-neighbor spatial projection.

A bridge anchor must name a primary source-triangle binding; nesting bridges cannot substitute for direct source evidence, even without verification poses. A retained face does not repair unavailable source weights. Strict transfer rejects such retained bindings, and diagnostic transfer retains their original failure reason.

The transfer receipt records the host rig identity, revision, source-topology digest and the digest of the complete validated host rig. Subdivision and pose readback reject a different rig before relabeling any data, even if it has the same vertex count or reuses the same joint IDs. Retained LOD and tangent-corner remaps carry the receipt forward unchanged.

Non-finite bind positions or bind-readback distances cannot produce a bound vertex. Pose readback rejects non-finite inputs, outputs, or tolerances and negative tolerances rather than accepting an undefined accuracy result.

Both LOD0 and subdivision transfer validate numerical policy limits before use: truncation loss is a finite fraction in [0, 1] and the maximum pose-prediction spread is a finite nonnegative distance in meters.

## Blender 5.3 原生源回读实验（#220 / #222）

独立脚本 [native_source.py](../plugins/blender/native_source.py) 只读取显式传入的当前视图层 Object Mode Mesh 和 Armature。先调用 `sample(context, mesh, arm, semantic, manifest)`，后续姿态传 `previous=neutral_probe["rig"]`。返回候选 probe 和 depsgraph 实际顶点。必须由 Rust 示例校验完整 probe，并逐点对比后才算回读通过。无插件注册、FFI、静态导入或人体写入。测试脚本会重置场景，只在全新的后台进程跑。

- semantic 是外部 BodySemantic V1，neutral_bind，米制世界原点，左 +X、上 +Z、前 −Y。Mesh 数据块用 `rs_mesh_id`、`rs_mesh_revision`、`rs_semantic_revision`，Mesh 和 Armature 数据块均需 `rs_neutral_pose_id`、`rs_neutral_pose_revision`。Armature 数据块另需 `rs_rig_id`、`rs_rig_revision`。
- manifest 提供 rig_id、rig_revision、原始三角顺序的 topology_sha256、逐顶点 vertex_sides（left/right）及 joint_sides（稳定 ID 到 left/right/center）。Bone 的 `rs_id`、`rs_side` 必须与之匹配。名称仅用于 Blender 原生组与骨对应。调用方负责声明来源和侧别，未做解剖识别。合成样例明确标注足部和标记为 unknown。
- 限定原生三角网格、固定刚体对象变换、单一顶点组线性 Armature、单段骨、无动画数据的相对 Basis 形态键（键名作 ID，无遮罩）。保留所有正权重。坐标按世界点 (x,z,−y) 转为规范米，形态差只乘线性部分，骨矩阵左乘相同坐标变换，列主序。Blender 原生精度读入后用 f64 计算，先叠加形态再 LBS。
- Rust 用 HostRigV1.evaluate_source_vertex 逐顶点回读，另以单位重心坐标复验源三角角点 transfer。depsgraph_m 为实测欧氏残差，f32_store_m 单独模拟 Rust 结果最终存为 f32 的误差，两者不相减。无权重裁剪。无袜体对应、跨 LOD 形变、真实人体、UE 或 MetaHuman 验收。

从仓库根目录运行，BLENDER 指向 Linux 5.3.0 02f0899d78e3，CARGO_HOME 需有锁定依赖。

```sh
export CARGO_TARGET_DIR=/tmp/rs-native220-release
cargo build --locked --offline --release -j2 -p reachin-geometry --example blender_native_source
cargo test --locked --offline --release -j2 -p reachin-body --test all host_rig::
cargo test --locked --offline --release -j2 -p reachin-geometry --test all rig_transfer::
"$BLENDER" -b --factory-startup -t 2 --python-exit-code 1 -P plugins/blender/test_native_source.py -- "$CARGO_TARGET_DIR/release/examples/blender_native_source"
```

样例包括两骨 0.75 × 0.08 m 平移，以及 17 骨双侧、每顶点 8 影响、旋转网格、半幅形态、膝/踝/反侧独立旋转、回中立和临时 blend 保存重开。验收逐点 ≤1e−5 m、权重和误差 ≤1e−6、重开完整绑定与摘要一致。缺骨、侧别、修订、拓扑、非刚体、活动形态冒充中立、权重异常及不支持的修改器应拒绝。

## Blender 5.3 安装版原生绑定（#222，部分）

安装带新 core 的插件 ZIP。在 Reachin 面板导入精确的中立开趾配方，然后在 Object Mode 同时选中原始 Mesh 与它已有的 Armature。点击 **Native Rig Attachment → Attach Left / Attach Right**，选择本地绑定 manifest。每次只新建一个 LOD0 袜体，不替代原人台、骨架或其他袜体；同一来源同侧已有输出时拒绝，错误时不自动降级或生成静态替代物。旧 **Generate / Rebuild Stocking** 和 **Import Verified Single-Leg Package** 不变。

此路径使用上节已有的 neutral sample 检查以及一个显式声明，不凭名称推测骨骼或左右。manifest JSON 格式（省略号表示已有完整数据，不是可用输入）：

```text
{
  "schema": "reachin-blender-bind.v1",
  "semantic": <完整 BodySemantic V1>,
  "rig": {
    "rig_id": "my-character",
    "rig_revision": 7,
    "topology_sha256": "<原始三角拓扑摘要>",
    "joint_sides": {"my-knee-stable-id": "left", ...},
    "vertex_sides": ["left", "right", ...]
  }
}
```

- 保持原始 Standard CC0 中立参考体的顶点顺序、三角面序和规范米坐标；给该体绑定自有骨架。必须匹配上节的对象/骨骼 ID、修订、拓扑和侧别声明，并以零形态、中立骨矩阵运行。此版本不做人体识别、非刚体/拓扑变化处理或自动权重映射。
- 配方要求 `target_neutral`、`open_toe`、`thigh_squish=0`、Standard CC0、Relaxed、单腿覆盖、无配饰及无渲染细分/展示场景。仅生成 LOD0，不消费静态导出的 LOD 与 thigh-release 开关。各侧应按同一真实人体声明选取。
- Core 按真实单腿切割三角重心转移所有权重和形态位移，然后按渲染 UV/切线拆角精确映射。C ABI 可选扩展返回与原有静态 ABI 同生命周期的袜体和借用 JSON 绑定回执。宿主保留 UV、法线和生产材质，在相对 Shape Keys 之后使用原 Armature 的线性蒙皮。档案重开不需要配方或 manifest 路径；没有从场景或声明启动任何桥接进程。
- 当前固定原人体与 Armature 的对象坐标系，仅验证骨姿态和从原相对形态键驱动的变化。变更绑定源、源拓扑和骨架校准后应重新生成；此版本不承诺任意用户角色、真实动画序列、双层物理、自动 LOD、UE 或 MetaHuman。下节仍是独立三 LOD 验证，不代表安装入口的兼容承诺。

安装版门禁使用真实共享库、打包 ZIP、双侧 17 骨/8 权重合成 CC0 参考体、14 次逐点原生姿态回读、实际纹理与相机/灯光固定 Cycles 对照，检查回中立、保留原数据及删除外部输入后的保存重开。真实贴合、材质拟真和跨宿主不是此门禁结论。

### 已平移或旋转的 Standard 角色（#174 / #222）

普通开趾 LOD0 绑定可选用 `reachin-blender-local-bind.v1`。在这个清单中，`semantic.frame` 描述身体对象的局部坐标系。身体的局部顶点和面序仍需精确匹配 Standard。人体和骨架可有不同的原点。只接受米制刚体变换，拒绝缩放、剪切、镜像、过期矩阵或改变过的局部参考体。普通和染色旧清单仍按世界坐标匹配。两种入口分别校验各自的清单版本。

先保存 .blend 场景。从已有完整的普通绑定清单字典 `document` 出发，将角色置于中立姿态，选中源 Mesh 和 Armature，在 Blender Python 中记录求值后的两个世界矩阵。每个矩阵按行展开为 16 个数，末行为 [0, 0, 0, 1]，与绑定时实测值逐分量绝对误差须 ≤1e−6。

```python
import bpy, json
from pathlib import Path

bpy.context.view_layer.update()
graph = bpy.context.evaluated_depsgraph_get()
arm, body = sorted(bpy.context.selected_objects, key=lambda o: o.type)
placement = {name: [x for row in obj.evaluated_get(graph).matrix_world for x in row]
             for name, obj in (("body_world", body), ("arm_world", arm))}
local = dict(document, schema="reachin-blender-local-bind.v1", placement=placement)
Path(bpy.path.abspath("//local-bind.json")).write_text(
    json.dumps(local, allow_nan=False), encoding="utf-8")
```

按上节操作选择新清单。插件在身体局部系中用 `inverse(body_world) @ arm_world` 表示骨架，复用原有三角重心和切线拆角绑定。新袜体以身体为对象父级，继续用原骨架蒙皮。改变角色整体位置时应一起移动身体和骨架。修改绑定源或两者的相对校准后需重新生成。

[安装版测试](../plugins/blender/test_local_bind_addon.py) 使用实际 ZIP 和共享库，参数顺序与 test_native_attachment_addon.py 相同，输出目录须为新路径。对照原点处的生成结果，核对左右两侧权重、几何、逐角 UV、中立、合成关节 112° / 96° 屈曲、形态、共同父级移动、重开及回中立。此测试不评价深屈膝的穿插、安全间隙、解剖合理性或其他角色适配。

### 已放置角色的保留染色（#222）

在[染色绑定](../plugins/blender/README.md)的完整 `reachin-blender-dyed-bind.v1` 清单上，将 `schema` 改为 `reachin-blender-local-dyed-bind.v1`，增加上节的 `placement`。保留原有 `semantic`、`rig`、`wardrobe`、`leg_overrides` 和 `dye`。把新清单放在原染色层 JSON 的同一目录，保持资源和摘要不变。变换声明只用于绑定采样，不修改纹理坐标。

选中原 Mesh 与 Armature，在 **Native Rig Attachment** 点击 **Dyed Left** 或 **Dyed Right**，选择对应侧的清单。每次只启用一个声明侧。选择针织轴时需使用 Cycles。袜体继承原身体的对象放置，先执行相对形态键，再由原骨架做线性蒙皮。重新生成仍需原始输入。此扩展仅覆盖安装版 Standard CC0 开趾 LOD0 染色绑定，不扩展染色编辑器、冻结产品入口、其他人体、物理安全或 UE。

[安装和冷重开测试](../plugins/blender/test_local_dyed_bind_addon.py) 复用同版本 release 目录的 reachin-cli、libreachin_ffi.so 和 examples/blender_native_stockings。从仓库根目录执行 `bash plugins/blender/local_dyed_bind.sh`，PATH 中需有固定版 Linux Blender 5.3.0。第二个进程使用全新配置，原染色输入目录已移走。

## Blender 5.3 原生袜体跟随实验（#222，部分）

[独立操作器](../plugins/blender/native_stockings.py) 使用上节的输入约束，另要求至少一个相对形态键。仅支持与示例完全相同的中立参考体（按原顺序核对全部三角和规范米坐标，分量容差 1e−12 m）。测试用参考体几何来自捆绑人体，17 骨、每点 8 权重和形态是合成数据。左右开趾过膝袜由真实单腿生成器分别生成，固定使用 black.rsk.json 的示例变体。没有把内置骨架当作外部骨架。

- 单腿生成时记录 LOD0 切面来源及两级简化的顶点去向。LOD0 使用原人体三角及重心坐标插值。对 LOD1/2 仅接受每个输出顶点唯一的 exact 根，接触求解前核对复制位置，保留面须与根一致。每级用各自求解后的坐标作 Basis。被替换或坍缩的面仍然不可用，此处不恢复面地址。此样例 LOD1 和 LOD2 的索引、位置和根均相同，未验证两个不同的简化结果。
- 在 Blender Python 中将 plugins/blender 加入模块路径，调用 `native_stockings.register_reference_operator(semantic, manifest, bridge)`。bridge 必须指向自行构建的可信示例绝对路径。只选中一个源 Mesh 和它的 Armature，在 Object Mode 调用 `bpy.ops.reachin.attach_reference()`，最后用 `bpy.utils.unregister_class(返回的类)` 注销。六个新对象共用原 Armature，默认隐藏低级别。相对形态由人体键值驱动，之后执行线性蒙皮。已存在实验对象时取消，不覆盖。此操作器未随安装包注册。
- 本实验只验证几何、形态和权重。未接入多件 ABI 或材质导入，未覆盖任意用户人体、真实角色动画、闭趾、自动 LOD 切换、运行中源变更检测、UE、性能或物理贴合。修改源绑定后需要重新验证和生成。

从仓库根目录运行。测试会重置场景，请仅用全新后台进程。输出目录须尚未创建。

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo build --locked --offline --release -j2 -p reachin-geometry --example blender_native_stockings
cargo test --locked --offline --release -j2 -p reachin-geometry --example blender_native_stockings
bridge="$CARGO_TARGET_DIR/release/examples/blender_native_stockings"
out="$CARGO_TARGET_DIR/review"
"$BLENDER" -b --factory-startup -t 2 --python-exit-code 1 -P plugins/blender/test_native_stockings.py -- "$bridge" "$out"
"$bridge" < "$out/probe.json" > "$out/replay.json"
```

核对最后的 `Blender native stockings PASS` 和 42 条 STOCKINGS。测试要求每个顶点误差 ≤1e−5 m、每点归一误差 ≤1e−6。组合姿态保存在 stockings.blend。probe.json 是输入，oracle.json 是 Rust 预测，world.json 是 Blender 实测世界坐标。逐项逐点比较时把预测 (x,y,z) 转成 (x,−z,y)，顺序为左、右各 LOD0/1/2。
