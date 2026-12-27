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
cargo test --locked --offline --release -j2 -p reachin-body --test host_rig -p reachin-geometry --test rig_transfer
"$BLENDER" -b --factory-startup -t 2 --python-exit-code 1 -P plugins/blender/test_native_source.py -- "$CARGO_TARGET_DIR/release/examples/blender_native_source"
```

样例包括两骨 0.75 × 0.08 m 平移，以及 17 骨双侧、每顶点 8 影响、旋转网格、半幅形态、膝/踝/反侧独立旋转、回中立和临时 blend 保存重开。验收逐点 ≤1e−5 m、权重和误差 ≤1e−6、重开完整绑定与摘要一致。缺骨、侧别、修订、拓扑、非刚体、活动形态冒充中立、权重异常及不支持的修改器应拒绝。
