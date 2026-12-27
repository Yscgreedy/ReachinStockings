# Cross-LOD Host Rig & Shape-Target Transfer (`#220`)

- Schema: [host-rig.v1.schema.json](schemas/host-rig.v1.schema.json)
- Host rig contract: `reachin_body::host_rig::HostRigV1`
- Transfer & verification: `reachin_geometry::rig_transfer`

## Guarantees
- Leaves `SurfaceSample`, `GarmentVertex`, `MAX_JOINTS`, `Skeleton`, `StaticBody`, and ABI 1.0 structs unchanged.
- Supports arbitrary joint counts (>16), non-standard bone names, twist bones, >4 influences per vertex, and sparse shape targets.
- Strict JSON decoding rejects unknown fields, duplicate keys, non-finite numbers, cyclic hierarchies, invalid inverse-bind matrices, weight normalization drift > `1e-6`, and topology SHA-256 mismatches.
- Never treats the bundled 14-bone reference skeleton as an external character host rig.
- Preserves source-triangle barycentrics, seam ancestors, and explicit side checks across subdivision (`LinearSubdivisionPlan`), retained LOD1/2 faces (`FaceRetention`), and tangent-domain corner splits. Lost LOD faces and ambiguous bridge neighborhoods report `VertexRigStatus::Unavailable` rather than falling back to nearest-neighbor spatial projection.
