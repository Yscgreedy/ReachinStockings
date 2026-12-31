# Mounted Studio host QA receipts (opt-in)

This is an observational aid for Issues #399 and #400. It does **not** replace a
real mounted Windows D3D12 acceptance, and does not alter the ordinary Release
launcher. The isolated development checkout should use pinned NSH 0.11.1.

From a fresh, owner-authorized Windows worktree, once the host is idle:

```powershell
$env:REACHIN_STUDIO_HOST_QA = '1'
.\Launch-Studio.cmd --dev 2>&1 | Tee-Object -FilePath studio-host-qa.log
Remove-Item Env:REACHIN_STUDIO_HOST_QA
```

Only exact `1` enables the `STUDIO_HOST_QA` JSON-line stream. Normal use leaves
it unset. Existing `--build-only` and ordinary Release Rust launch are
unchanged. Preserve the isolated checkout SHA, pinned NSH version, host logs,
and private user-authorized visual captures; do not publish user screen data.

Receipts identify the process ID, mounted adapter ID and session ID; attach,
bind, prepare, sampled render, and drop events. Each mount logs its first frame,
every 30th render callback, resize or device/queue mismatch until 256 events
have been emitted; the final drop summary still records totals and suppressed
events. Attach events log the first 30 per session and every 30th thereafter.

- `max_non_sampler_bindings` is the **actual NSH borrowed device** limit at
  prepare; equality compares wgpu handles from the existing prepare context
  directly with the frame handles, not a separately requested adapter/device.
  Device/queue tokens and target texture-view tokens are process-local hashes,
  not native pointers or collision-free identities. The target may change
  normally when resized or presented. No extra resource reference is retained.
- `encoded_recipe_revision` is the renderer's own witness after a callback;
  camera revision and mesh stats are sampled state, not presentation proof.
  The recorded counts distinguish render callbacks and encoded witnesses;
  neither independently establishes OS presentation. A visual capture and
  return-to-baseline comparison remain necessary.
- Adapter identity/backend/vendor is not available from the current
  `GpuContext` path. Record authoritative NSH adapter selection/driver logs
  or equivalent host telemetry separately; WARP or a newly created wgpu
  adapter cannot prove the mounted physical device.
- Prepare, renderer construction, bind reuse and adapter drop counters are
  scoped to this viewport; they are not device-wide descriptor allocation,
  live bind-group count, peak NSH usage, or device-loss telemetry. Do not
  replace NSH's callbacks or invent a binding-peak estimate from these counts.
- A new mount can construct a new renderer while reusing a session. A stable
  mounted adapter receiving its same session ID must not rebuild. A real
  HMR experiment should verify host PID and session ID, revisions and retained
  state, attach and mount traces, real drawn frames, and no Rust recompilation.
  Record actual remounts rather than treating them as renderer reuse.

Suggested owner-idle acceptance: start one small mounted dev window, record
hardware adapter/device origin and limit; alternate accepted material, mesh,
texture and accessory controls with a settled visual/encoded frame witness
between batches, cycle window sizes and minimize/restore, then edit an actual
TSX-only visible label repeatedly while preserving the viewport key. Use the
existing public controls where available and an isolated QA panel forwarding
existing controller operations for unavailable controls (not a second render
device). Return to the same recipe and camera and compare the viewport crop
with a tolerance, while ensuring a nontrivial control changes it. Preserve
error/loss logs and actual adapter identity; stop on actual device loss or
user activity. Scope a device-wide peak as unavailable unless an authoritative
host backend measurement is available.

The pure counter tests establish only opt-in selection, sampling and count
behavior; real host/D3D12/HMR acceptance remains open.
