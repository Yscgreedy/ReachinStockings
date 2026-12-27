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

A bridge anchor must name a primary source-triangle binding; nesting bridges cannot substitute for direct source evidence, even without verification poses. A retained face does not repair unavailable source weights. Strict transfer rejects such retained bindings, and diagnostic transfer retains their original failure reason.

The transfer receipt records the host rig identity, revision, source-topology digest and the digest of the complete validated host rig. Subdivision and pose readback reject a different rig before relabeling any data, even if it has the same vertex count or reuses the same joint IDs. Retained LOD and tangent-corner remaps carry the receipt forward unchanged.

Non-finite bind positions or bind-readback distances cannot produce a bound vertex. Pose readback rejects non-finite inputs, outputs, or tolerances and negative tolerances rather than accepting an undefined accuracy result.

Both LOD0 and subdivision transfer validate numerical policy limits before use: truncation loss is a finite fraction in [0, 1] and the maximum pose-prediction spread is a finite nonnegative distance in meters.
