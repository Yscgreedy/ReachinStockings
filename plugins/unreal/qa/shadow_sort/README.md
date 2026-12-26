# #101 staged UE shadow / translucency diagnostic

This is QA-only and does not change production materials, renderer defaults, ABI,
or garment recipes. It needs the redistributable, frozen **synthetic** Charcoal
and Mist QA maps created by the earlier UE lookdev harness. Do not stage private
reference images or publish captured scenes. Do not use a user or production
project; run under an isolated copy with separate editor processes.

## Run in an authorized Windows GPU slot

1. In a disposable clone of the earlier `ReachinQA.uproject` QA harness, ensure
   `/Game/RSLookdev/final/{charcoal,mist}/Lookdev` and both corresponding
   `Native_baseline` assets exist and are unmodified, with baseline/mat actors
   and skirt/hem casting shadow in the maps. Keep the original outputs intact.
   Copy `ReachinShadowSortQA.cpp` from this directory into that **isolated**
   plugin's `Source/ReachinStockingsEditor/Private` and compile that test
   module only. Do not ship this file as part of the production plugin. Existing
   stage provenance and exact fixture/build hashes belong in the run report.
2. Run `pwsh -File run.ps1 -Engine <UE5.9-root> -Project <isolated-ReachinQA.uproject> -Fixtures <frozen-fixture-directory> -Output <new-output-directory>`
   with the already-compiled disposable project and the same synthetic fixture
   JSON and recipes. It snapshots SHA-256s for the staged worker source,
   project/plugin/core binaries, engine executable, project config, fixtures,
   maps and their material/mesh asset packages (plus the engine coupon plane
   and default material, including WorldGridMaterial used by the actual engine template), then verifies the input set after every process.
   The resulting `run-inputs.json` identity is carried by every profile. This
   records the built binary and frozen input provenance, not a claim that the
   engine binary includes all source changes; compile the staged worker first.
   It launches three fresh hidden editor processes serially and checks each
   automation report and adapter. Baseline is DX12/SM6 with VSM+TAA requested,
   then VSM off only, then AA off only. CVar readback must match before capture.
   The worker reports the actual chosen RHI adapter name and PCI vendor;
   recognized NVIDIA/AMD/Intel PCI vendor classification is required for
   `hardware_adapter=true` (not a direct DXGI software flag measurement;
   unknown adapters and Microsoft WARP fail closed). The combiner checks
   the separate native automation report adapter and renderer mode.
   Do not apply these test profiles to a user's real project.
3. In the result directory, run `python combine_runs.py <capture-dir>`, then:
   `python analyze.py --ledger <capture-dir>/ledger.json --regions regions.json --kind native --out <new-report.json>`.
   If only a bounded baseline device slot is available, supply `-BaseOnly` to
   the runner and `--base-only` to the combiner, then use `--kind native-base`
   with the analyzer. That result explicitly reports
   `observed_baseline_not_full_profile` and still requires all 18 cases,
   exactly four frames each, matching native receipt and complete provenance.
   The default native mode still rejects a baseline-only matrix. UE worker
   receipts may use UTF-16LE with BOM; both tools decode the original JSON
   bytes without transcoding or altering the receipt identity.
   NumPy is the only extra Python dependency. The parser accepts single-part
   scanline half/float RGB EXR with uncompressed, ZIPS, or ZIP blocks, and
   rejects truncated, unsupported, invalid-size, or nonfinite input. The native
   analyzer requires the combined ledger and re-reads the original worker and
   successful automation receipts (including matching actual adapter and input
   identity) to verify the exact combined data. A raw worker receipt alone
   cannot certify native results. It fails closed on missing cells, a sample
   count other than exactly four per case,
   repeated frame counters, input-manifest mismatch, missing scene asset hashes,
   or mismatched camera/actor transforms, projections, layer controls and flags.
   The actor and camera data are collected from actual captured frames, not
   reconstructed from filenames. The sweep requires all four ordered positions
   (not merely enough samples to compute a variance).
   Inspect projected ROI overlays using the prior display PNGs; boxes with
   `candidate` suffix need manual registration verification before interpreting
   the associated region as contact or overlap.

## Design and interpretation

- Four factorial cells per look/profile: garment visible vs hidden, **only**
  the skirt/hem shadow toggle changed. Same frozen map camera, props, lights,
  and manual exposure. Each cell loads a fresh disposable template/shot camera
  and warms up over eight distinct engine frames, then reads four frames in
  that shot. The result is linear `SCS_SceneColorHDR` before display processing.
  The profile's AA CVar and actual SceneCapture TAA show flag are recorded
  separately. Actual TAA pass execution is explicitly `not_instrumented`:
  even if TAA is requested and the show flag is enabled, this SceneColorHDR
  path need not execute the TAA pass. No TAA causal verdict without pass
  instrumentation or a separately validated final-color capture.
- The report separates median linear luma, per-channel color, local spatial
  high-pass residual statistics, and frame-wise variation. Spatial high-pass
  includes real seams/texture, not just noise; compare paired boxes and the
  factorial difference rather than overinterpreting its absolute value.
  Wall time is capture plus flush/readback, not GPU frame time. A missing
  timestamp query gives a null GPU cost, never a CPU estimate presented as GPU.
- The sort coupon uses the two existing, different native garment materials on
  parallel registered sheets, a bare board, and each single-sheet control.
  Pair AB/BA changes registration order **without** interchanging materials,
  depth, or sort priority. Identical materials could commute and conceal an
  error, so the recipe pair is intentionally distinct. A front view is fixed;
  a deterministic sweep repeats the same camera path in each case. Inspect
  per-frame RGB differences and aligned per-pixel RGB absolute differences
  (p95/p99/max and fraction above the floor), not only scalar luminance or
  spatial medians. The small diagnostic
  floor and visible-singles requirement classify observations, not determine
  pass/fail for game rendering. No order signal does not establish correctness
  for arbitrary meshes, view modes, self-sorting, co-planar layers, or engines.
- A moving camera changes the scene response; its temporal variation is not
  noise. The four-dimensional ledger preserves that case separately. The
  fixed front control provides the repeat-variation floor for the sweep; the
  sweep itself is not used as a noise floor.
- Existing historical observations have only socks-on / bare-on / socks-off and
  one frame each. `--kind historical` reports gaps, never supplies the missing
  bare-off, temporal, sorting, or cost measurements. Production results still
  showed NO-GO visually in UE. None of these tests determines appearance parity,
  material calibration, body contact, or the cause of every dark edge.

Local portable checks: `python -B -m unittest -v test_analyze` (run in this
directory). True renderer/device tests require separately compiling and running
the isolated UE worker. No generated assets or EXRs are committed here.

## Historical readback sanity check

Author readback: six existing UE 5.9 full-resolution linear EXRs decoded with
this parser (no new RHI launch; not an independent native/cloud rerun): the 11×11 skirt-under region with stockings
climbed from 0.03757 to 0.47573 in Charcoal and 0.08850 to 0.43803 in Mist
when the skirt shadow was disabled. In the unobstructed Charcoal thigh region
it barely changed (0.37676→0.37618). The same skirt-under region already has
high-pass structure when the stockings actor is hidden: p95 absolute
residual 0.09320 / 0.11782 (Charcoal / Mist), versus 0.07668 / 0.05989 with
stockings. This establishes localization and an independent contribution not
requiring the stocking actor; residuals can include real high-contrast geometry
edges. It cannot identify a renderer subsystem, attribute temporal noise,
or prove transparent sorting.

**Status**: portable diagnostics are exercised by synthetic controls.
A bounded isolated Unreal Engine 5.9 build exposed a real C2672 capture
actor construction incompatibility (the initial worker used an unsupported
single-argument FTransform template overload). The corrected worker explicitly
copies source actor location, rotation and scale; incremental UBT completed
4/4 actions, Result Succeeded (8.62 s local executor). Worker blob:
`a717f90dda0222ffb4dd1b898c0d369d826dfc74`. Initial build log SHA-256:
`86ab7a1f6d21172b08a7189054d2ed8735f7e3cc6e135d836c4f9e2dc809f9a0`;
corrected build log SHA-256:
`fa01733412cba4a91ecf12ea2d7b849993d8acd95396fef20ec4251bbb3dd35d`.
This is C++ compilation only, using the existing frozen lookdev project,
not a fresh production rebuild. A later bounded real-device baseline launch
produced a successful UE automation test and 72 linear EXRs (18 cases × four
frames), on an RTX 4060 Laptop GPU, DX12 SM6, actual VSM=1 and AA=2. The
historical native receipt is **not certified**: the stock analyzer could not
decode its UTF-16LE BOM; a separate partial verification then found the
original manifest omitted `WorldGridMaterial.uasset`, and two independent
profiles were not run. The original receipt and manifest were preserved.
This follow-up accepts the original JSON encoding but does not retroactively
validate or amend any existing manifest; the engine asset hash must be
collected **before** future captures. The baseline-only renderer evidence is
not a complete #101 acceptance. Future runs still require the other two
profiles and validated region registration, TAA-pass uncertainty remains,
and #101 remains open.
