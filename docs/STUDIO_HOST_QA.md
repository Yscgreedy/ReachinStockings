# Mounted Studio host QA receipts (opt-in)

This is an observational aid for Issues #399 and #400. It does **not** replace a
real mounted Windows D3D12 acceptance, and does not alter the ordinary Release
launcher. The isolated development checkout should use pinned NSH 0.11.1.

From a fresh, owner-authorized Windows worktree, once the host is idle:

```powershell
git rev-parse HEAD
Get-Command nsh
nsh --version  # require the pinned 0.11.1 CLI before continuing
$env:REACHIN_STUDIO_HOST_QA = '1'
try {
    nsh -v run apps\reachin-studio --target windows --trace 2>&1 |
        Tee-Object -FilePath studio-host-qa.log
} finally {
    Remove-Item Env:REACHIN_STUDIO_HOST_QA
}
```

Only exact `1` enables the `STUDIO_HOST_QA` JSON-line stream. Normal use leaves
it unset. `Launch-Studio.cmd` normally packages and launches the Native TSX
app; `--build-only` packages and validates without launching. See [Studio
launch modes](STUDIO.md). For this acceptance use the verbose native-host command above, not
headless: NSH's quiet successful child path may suppress raw stderr receipts.
`--trace` logs commit timings; it is not adapter identity. Preserve the
isolated checkout SHA, pinned NSH version, host logs,
and private user-authorized visual captures; do not publish user screen data.

Receipts identify the process ID, mounted adapter ID and session ID; attach,
bind, prepare, sampled render, and drop events. Each mount logs its first frame,
every 30th render callback, resource or input-revision change, resize or device/queue mismatch until 256 events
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
- `prepare.adapter_identity` queries only the adapter borrowed from
  NSH's `GpuContext::adapter()` origin. Pinned NSH 0.11.1 builds that context
  with the selected device's adapter and instance. A present origin records
  backend, name, vendor/device IDs, device type and driver/driver info
  (text fields capped at 128 characters, with control characters replaced
  and truncation indicated); a missing origin explicitly reports
  `status=unavailable`. No new adapter is requested or retained. Combine
  the origin receipt with subsequent direct device/queue equality in the
  same mount and prepare sequence. For physical D3D12 acceptance require
  Dx12 and a real hardware adapter, not WARP; if unavailable, corroborate
  with authoritative host telemetry, never substitute a separately created
  adapter.
- Prepare, renderer construction, bind reuse and adapter drop counters are
  scoped to this viewport; they are not device-wide descriptor allocation,
  live bind-group count, peak NSH usage, or device-loss telemetry. Do not
  replace NSH's callbacks or invent a binding-peak estimate from these counts.
- With this same opt-in, `resources` is a per-renderer CPU call-return receipt,
  not new GPU work. `ibl_write_returns` counts returned calls to the existing
  IBL `queue.write_texture` loop; `ibl_bytes` sums actual input byte slices,
  `ibl_batches` counts a loop which returned all its calls. A normal six-mip
  256×128 Rgba16Float IBL is 349,440 bytes. The safe last key describes builtin
  lighting plus local selection revision/normalized transform bits, never a
  file path. Prepare resets that key and performs its bootstrap FashionSoftbox
  batch; repeated identical keys within that prepare do not write again.
  These counters do not prove GPU completion, validation, or physical transfer.
- `mesh_attempts` records the existing mesh build branch; `mesh_failures`
  records failed asset construction. A paired upload counts body and selected shell
  buffer creation returns after a successful asset build; accepted uploads
  are the subset accepted by the guarded mesh publication. Stale outcomes
  can still have done GPU work and are counted separately. Accessory batch
  creates count actual pushed nonempty draw batches; accessory rebuilds
  include completed empty clear with resource prerequisites present.
  Dynamic restoration counts the shell upload on leaving simulation, including
  restoration during a paired rebuild. Regular vertex updates and LOD-only
  switches do not count as paired rebuilds. During an HDR crossfade,
  `stocking_tris` counts the destination shell only. The viewport snapshot
  reports `shell_lod` and `shell_transition`. Current mesh counts reflect
  draw indices, excluding device-wide allocations. `input_recipe_revision` is the
  actual render-input revision from the locked recipe capture; the existing
  `encoded_recipe_revision` is the draw witness; `requested_recipe_revision`
  is sampled only after the callback and can race with an edit.
- Receipts carry renderer ordinal within the mount; an outgoing renderer is
  sampled before rebind, and the final drop records the last renderer's
  counters even when frame events are suppressed. Counts reset on renderer
  replacement, not on ordinary prepare. The existing 256-event cap applies
  to individual records including replacement; any suppression is explicit
  in final totals, so a truncated intermediate history is not complete proof.
  No extra resource retention, uploads, submission, device query or readback.
- A new mount can construct a new renderer while reusing a session. A stable
  mounted adapter receiving its same session ID must not rebuild. A real
  HMR experiment should verify host PID and session ID, revisions and retained
  state, attach and mount traces, real drawn frames, and no Rust recompilation.
  Record actual remounts rather than treating them as renderer reuse.

Suggested owner-idle acceptance: start one small mounted dev window, record
hardware adapter/device origin and limit; alternate accepted material, mesh,
texture and accessory controls with a settled visual/encoded frame witness
between batches, cycle window sizes and minimize/restore, then edit an actual
TSX-only visible label repeatedly while preserving the viewport key. NSH
0.11.1 defaults to explicit reload: wait for “Update ready · Reload” and
click it or press Ctrl+R (do not enable automatic reload for this check).
Record the actual visible label and receipt after each reload. Use the
existing public controls where available and an isolated QA panel forwarding
existing controller operations for unavailable controls (not a second render
device). Return to the same recipe and camera and compare the viewport crop
with a tolerance, while ensuring a nontrivial control changes it. Preserve
error/loss logs and actual adapter identity; stop on actual device loss or
user activity. Scope a device-wide peak as unavailable unless an authoritative
host backend measurement is available.

The pure tests establish opt-in selection, sampling and resource count behavior,
and bounded adapter-identity formatting (including the unavailable case). The
existing offscreen device fixtures also check IBL upload-cache and accessory
mesh counters without additional renders; they are not the actual NSH host;
real host/D3D12/HMR acceptance remains open.
