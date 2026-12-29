# Blender 5.3 back seam phase gate (#193, partial)

Run in a clean checkout with the bundled mannequins and native Blender 5.3
with Cycles. Use a fresh output directory. No add-on installation or FFI
library is needed. The Python entry point registers the checkout's add-on
and launches the built example to produce fresh inputs.

```sh
set -euo pipefail
cargo build --locked --release -p reachin-geometry --example blender_seam
root=$(mktemp -d)
export BLENDER_USER_RESOURCES="$root/home"
mkdir "$BLENDER_USER_RESOURCES"
fixture="${CARGO_TARGET_DIR:-target}/release/examples/blender_seam"
blender --background --factory-startup -t 2 --python-exit-code 1 \
  --python tools/check_blender53_seam.py -- "$fixture" "$root/run" \
  2>&1 | tee "$root/host.log"
python3 tools/verify_blender53_seam.py "$fixture" "$root"
```

A successful host run writes `$root/run/report.json` and prints PASS.
The [independent verifier](../../tools/verify_blender53_seam.py) checks the
current fixture, raw samples, report and host log before printing
`BLENDER53_SEAM_PASS`. Retain
`input/source.json` (recipe, complete triangle streams, two skinned vertex
buffers per level, per-point XYZ, UV and certified addresses), the two
top-down RGBA8 files and `readback.json` alongside the report. The hashes
in [this local run](report.json) identify the files on Linux, Blender
5.3.0 build 02f0899d78e3, base af0dd659f89b7c286ebf873696d3140e847a776d.
They are evidence, not portable acceptance limits.

## What is measured

* The [Rust example](../../crates/reachin-geometry/examples/blender_seam.rs)
  generates the standard right calf on the default bilateral thigh-high
  with the back seam enabled. Frozen raw LOD0 face 341 has ordered vertices
  [244,258,271]. Exact retention led to faces 322 and 282 on LOD1 and LOD2.
  Each pose at t=0 uses the existing skeleton and evaluate_pose. Each queried
  corner must match PosedFace skinning exactly. The two buffers drive Blender
  shape keys at Relaxed and Squat endpoints.
* For x = 6,8,…,50, weights [8,x,56−x]/64 select 23 fixed points across
  U=0.5. Construct the local diagnostic chart directly from the generated
  UVs on that triangle, scaled by 128 per axis. Require exact forward and
  certified inverse agreement with those UVs on all 138 posed anchors.
  This measures preservation of the generated affine UV signal. The chosen
  scale has no calibrated sizing meaning.
* The [host gate](../../tools/check_blender53_seam.py) calls the native
  add-on mesh and managed material builders. It preserves UVMap and the
  managed BaseColor texture path feeding Principled Alpha. An auxiliary
  bake layout assigns area only to the retained triangle. A Cycles CPU
  emission probe taps the original UV and linear Alpha sockets, then reads
  shading position in a separate pass. The pixel centre (8+x,8+56−x) is
  tied to the same ordered weights in each pass. No nearest-face search.
* Compare with independent bilinear sampling of both 256² CPU BaseColor
  bakes (same recipe except back_seam). Require at most 0.1 diagnostic
  needle/course and 1 alpha LSB versus both the CPU and Relaxed LOD0.
  Require over 100 LSB centre contrast and at most 1 LSB change at both
  outside markers. Check posed positions against Rust within 0.5 µm,
  shading positions within 20 µm of evaluated mesh points and over 5 cm
  of pose motion. Reject one-needle shifts of the actual Blender UV layer
  at all 69 positive-control locations. A replay of neutral for squat and
  a replay of seam-off for seam-on must each fail their own check.

## Scope

The local run had zero inter-pose and inter-LOD phase change. Maximum
absolute CPU discrepancies were 0.000250 needle, 0.000085 course and
0.073 LSB (rounded up). Shading points moved at least 0.288 m.
This exercises static-alpha fallback with an instrumented output. It does
not validate final BSDF appearance, live armature binding, an installed
package, Optics V1, Studio, GPU, animated filtering, the periodic U join,
forefoot discontinuities or a general chart remap. No runtime path changes.
