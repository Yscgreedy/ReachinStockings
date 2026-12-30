# 中立人体语义 V1（#210）

核对人体身份、输入来源和显式校正的适用范围。

The optional Rust/JSON contract lives in `reachin_body::semantic`.
It records **supplied witnesses**, not anatomy recognition, a skin binding,
or a garment fit. Product/instance integration and actual body annotation are
separate roadmap tasks (#168, #174); no existing Recipe, FFI, or host entry
point is changed. The opt-in Rust import below covers surface vertex annotations only.

## 输入与身份

Read through `BodySemanticV1::from_json` or the checked serde entry point;
for Rust inputs use `BodySemanticV1::try_from(BodySemanticInput)`.
The wire is named JSON fields, with duplicate and unknown fields rejected.
`source` fixes the caller-owned mesh identity/revision and declared neutral
reference pose identity/revision. The independent semantic revision starts
at a positive integer. It changes upon an accepted annotation correction,
not upon a body fit or rendering. The stable marker key is
`(side, region)` scoped by that source identity. Marker ordering is canonical
and not tied to vertex indices. Every left/right waist, crotch, hip, knee,
ankle, heel, forefoot, and toe-region slot is explicitly provided, even if
unknown.

The supplied frame has a source-space sagittal origin, three orthonormal
directions (towards anatomical left, up, and forward), and explicit units
(m, dm, cm, or mm). It must be a proper right-handed frame; reflection, shear,
anisotropic scaling, and silently guessed axis conventions are rejected.
The canonical frame is right-handed +X left, +Y up, +Z forward, metres.
Conversions use the existing explicit body's scale representation and
validate representability (1e−5 m roundtrip budget; this is a numerical
tolerance, **not** a physical fit tolerance). `NeutralFrame::from_explicit_alignment`
accepts the existing importer's explicit position normalization, not Auto
or GLB scene placement. Its origin is the actual normalization origin; it
does not infer that the author chose a true sagittal plane.

`LegacyLandmarkEvidence::try_from(BodyLandmarks)` exposes the existing finite
scalar calibration observations without converting them into full bilateral
points or using them to establish readiness. Those old scalar heuristics
can exist even for a cylinder. They do not constitute recognition.

## 来源与未支持情形

Each point is either an explicit authored point, a caller-reported
geometry inference with a stable evidence ID, or unknown with a reason.
A #117 observation may supply an ankle band center, heel band center,
forefoot section witness, or distal surface prominence in the source
position space. It must reference the *same side's* declared diagnostic
receipt and corresponding region. This preserves a shape observation
without inventing a toe joint or binding. #117 still runs in reachin-geometry;
this module neither duplicates it nor creates a dependency cycle.

A caller reports each foot's support from a host-authored record, a #117
diagnostic status (supported, partial, unsupported), or an unknown reason.
A partial diagnostic may retain a measured point but is not reported
supported. An unsupported receipt cannot supply a #117-inferred point,
even when its ID matches. Such a slot remains unknown or has separately
declared authored/external evidence; it is not claimed as an observation
from the unsupported diagnostic. Known points that cross the declared side or reverse the broad
neutral vertical/forward ordering are rejected. There is deliberately no
general posed-body recognizer, mesh segmentation, or automatic foot
classification: a cylinder, missing foot, merged foot, unannotated body,
or ambiguous observation must retain unknown/unsupported evidence unless
a host actually supplies a separate authored assessment. A falsely labelled
author record cannot be independently proved correct by this numerical
contract. `readiness.supplied_witnesses_complete` means only that consistent
supplied annotation, neutral declaration, and declared foot support are
present. It does not certify true anatomy or fit. Legacy static import
remains independent.

`Correction` serializes one side-scoped authored replacement (or explicit
unknown) with the exact source, previous semantic revision/expected value,
next revision, and correction record ID. Witness preconditions require exact
provenance/IDs and a 1e−9 m numerical coordinate tolerance (for JSON floating
roundoff); source and revisions must match exactly. `apply_correction` stages and validates
a complete new document or fails without changing the old one. Repeating a
stale command fails. When replacing a foot diagnostic receipt, first replace
its dependent markers explicitly so no stale evidence is relabelled. The host
owns the command log and can replay the serialized commands against its
original document; the model does not overwrite the source mesh.

## 可选的 Rust 表面顶点导入

Load a host-owned base document and ordered JSON array of corrections.
Keep both files to retain the full audit history, including correction IDs.
Use the expected mesh and neutral pose identity from the host asset registry.

```rust
use reachin_body::{BodySource, semantic::{BodySemanticV1, Correction}};

let source = BodySource::ExternalConfigured(path, axes_and_units);
let base = BodySemanticV1::from_json(&base_json)?;
let edits: Vec<Correction> = serde_json::from_str(&edits_json)?;
let checked = source.load_with_semantics(&expected_asset, &base, &edits)?;
let body = checked.body();
let revised_json = checked.document().to_json_pretty()?;
let imported_metres = checked.position_m(marker_id);
```

OBJ file coordinates and GLB POSITION accessor coordinates use the explicit
import axes and units. Scene placement stays separate. The authored origin
can differ from the importer’s bounding-box centre and ground. The document
retains the authored frame. The returned points include the same translation
as the imported mesh. For arbitrary proper rigid frames use
`reachin_body::metahuman::SemanticBody::from_positions` with source f64 points
and triangle indices. Its inner body alignment refers to the intermediate
Y-up metre mesh after the authored transform.

The import fails atomically for stale corrections, incomplete or unsupported
evidence, a side lost to recentring, or a point farther than 1e−5 m from
every vertex of a nondegenerate triangle. There is no nearest-point snapping.
Interior joint centres and off-vertex #117 observations remain valid document
evidence but cannot bind through this surface-only entry point. The host
owns mesh revision correctness. Matching sixteen points cannot certify the
entire topology, anatomy, foot classification or any rig. The legacy loader
remains available separately, with no automatic downgrade on semantic failure.

## 在命令行保存并重开校正

在仓库根目录运行 `cargo build --locked -p reachin-body --bin reachin-body-session`。
以下示例用标准 CC0 的合成标注模拟一次左膝补录和一次右足尖作者确认。
在空的示例目录中创建输入文件。实际项目应从独立的宿主资产记录取得
`host.json` 的 `source`（网格、中立姿态及版本）和 `input`（显式方向及单位）。

```sh
python3 - <<'PYTHON'
import json
from pathlib import Path

folder = Path("session-demo")
folder.mkdir()
def write(name, data):
    (folder / name).write_text(json.dumps(data, indent=2), encoding="utf-8")

base = json.loads(Path("validation/body-semantic-v1/cc0_witnesses.json").read_text())[0]["semantic"]
write("host.json", {"source": base["source"],
                    "input": {"orientation": "y_up_positive_z", "units": "m"}})
for revision, (side, region) in enumerate([("left", "knee"), ("right", "toe_region")], 1):
    key = {"side": side, "region": region}
    marker = next(m for m in base["markers"] if m["id"] == key)
    authored = dict(marker["witness"], record_id="demo-author-" + side)
    if side == "left":
        marker["witness"] = {"kind": "unknown", "reason": "not_annotated"}
    write(side + ".json", [{
        "version": 1, "source": base["source"], "record_id": "demo-edit-" + side,
        "from_revision": revision, "to_revision": revision + 1,
        "change": {"target": "marker", "id": key, "expected": marker["witness"],
                   "replacement": authored}
    }])
write("base.json", base)
PYTHON
cli=target/debug/reachin-body-session
mesh=crates/reachin-body/assets/mannequins/cc0_female_lower.obj
d=session-demo
"$cli" save "$mesh" "$d/host.json" "$d/base.json" "$d/left.json" "$d/v2.json"
"$cli" append "$mesh" "$d/host.json" "$d/v2.json" "$d/right.json" "$d/v3.json"
"$cli" reopen "$mesh" "$d/host.json" "$d/v3.json"
```

- `save` 接受 V1 基础文档和有序的 Correction JSON 数组。完整基础文档可使用空数组。
  `append` 先验证已有会话，再追加非空数组。每条命令使用会话内唯一的记录 ID。
  只保存最终可绑定的完整状态。临时缺失的点必须在本批次补全。
- 会话 V1 包含 `version`、`mesh_sha256`、`input`、`base`、`corrections` 和
  `final_revision`。无路径依赖。重开时仍须提供网格与独立的宿主记录。
  网格可以搬移。改动文件字节（包括注释、重编号或重新导出）需核对版本并重新保存。
  摘要用于防止误配，无法鉴定作者或防止人为重写会话。
- 每次成功输出 JSON。示例最后一次的 `document.semantic_revision` 为 3，
  `correction_ids` 保留两侧记录。`document` 保留源坐标和证据，
  `imported_markers` 是导入后的米制坐标，不应用 GLB 场景变换。
- 仅处理可信本地文件与目录。网格、标注及校正历史会整份读入内存，使用前请确认文件大小与可用内存。
- 输出目录需支持同目录硬链接。程序先验证可重开的序列化内容，再发布新文件。
  临时名被占用时会换名独占创建，其他创建错误直接返回。已有目标不会被覆盖。
  仅尝试清理本次创建的临时文件，中断或清理失败可能留下临时文件。
  操作失败时错误信息写入 stderr，退出码非零。识别与绑定范围沿用上述表面顶点限制。

## 测试方法

```sh
cargo test --locked -p reachin-body -- --test-threads=1
cargo test --locked -p reachin-export --test all static_assets::
cargo test --locked -p reachin-ffi --test all ffi_lifecycle::asset_v1_fixture_matches_through_c_abi
```

`cc0_witnesses.json` fixes actual source surface vertices from the repository's
three bundled CC0 frames as **synthetic authored coordinate test probes**.
The specific file blob IDs are recorded with each fixture. The declared
mesh/pose revisions and support record IDs are local test identities, not
a claim of measured anatomy, actual skeletal landmarks, or clinical data.
Tests verify that the coordinates are on source vertices, that source vertex
reordering with remapped triangles preserves IDs/positions, and that
Y-up/Z-up, metres/centimetres, arbitrary proper rigid rotation and translation
recover the same witness coordinates. An asymmetric synthetic fixture
exercises independent sides and correction, and negative cases include
invalid frame/unit placement, mirror, wrong-side/reversed points, duplicate
IDs, missing/merged/unsupported foot and cylinder, stale correction,
non-finite values, and positional JSON arrays. Existing host/ABI/asset checks
must still pass unchanged. Physical deformation, arbitrary poses, source
rig/weights, and true geometry-derived labels remain out of scope.
