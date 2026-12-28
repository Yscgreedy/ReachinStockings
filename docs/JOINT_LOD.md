# Joint footprint LOD diagnostic (#216)

Run from the repository root with cached dependencies.

```sh
cargo run --frozen --release -p reachin-textile --example joint_lod
```

This opt-in CPU experiment covers a fixed synthetic planar coupon. It makes
no renderer changes. Required-device adapter readback, GPU bandwidth and
timing, garment charts, moving layers, visual validation and calibrated
materials remain open. A passing exit only applies to the numerical checks
below. In particular it cannot certify #216 or promote an unconverged #209
result.

## Fixed inputs

All lengths below are millimetres. The outer net opens on the first half of
each axis of a unit cell. The inner mask is either the same net or a stepped
knit motif that extends the opening to 0.75 in the first quarter of the row.
After the 0.1 mm gap shifts x by gap times ray slope, the inner coordinates are

```text
u = (15 x + y) / 16 + 0.13
v = (15 y - x) / 16 + 0.07
```

This is a rotation of atan(1/15) with period 16/sqrt(226). The x carriers
at 1 and 15/16 cycles/mm differ by 1/16. The rotated v axis also contributes
at 1/16. The reported beat is bin 1 of the sampled 64-point DFT. Higher
harmonics may alias into that bin. This measurement alone cannot establish
the amplitude of a continuous physical Fourier mode.

A and B use rays (0,0,1) and (4,0,1) respectively (normal and about 76°).
For frame f from 0 to 32 set t=f/32. The two footprint resolutions use
h=(1+2.5t)/r with r=1 or 2, w=h or 1.4h respectively for normal or oblique
incidence. The 64 fixed profile positions are spaced 0.25 apart starting at
(0.031+0.18t, 0.21−0.12t). They are overlapping footprint probes, not a
display resolution. Rebuild A after B and require identical bits at all
4,224 A queries per pattern.

## Integration and cost

The observable is linear direct background radiance in one of three identical
channels. Both yarn faces have transmission 0.08 and reflection 0.12, with
unit background, dark external illumination and two round trips for a pair.
These constant materials permit exact reuse of four binary common-ray
responses from `sample_two`. Each ray selects one state using both masks
before averaging. This specialization cannot handle varying yarn coefficients.

Build two f64 summed-area tables on the same physical domain
(−4,20) × (−4,4) at 128 and 64 cells/mm, sampling cell centres. Bilinear
prefix evaluation integrates fractional edge cells. Smoothstep on the
short edge from 1 to 1.75 mm assigns coarse weight s and fine weight 1−s.
Both levels preserve joint phase. Each scene occupies 31,506,448 payload
bytes under a 32 MiB cap. Two levels × four corners × four f64 loads
give a logical 256 bytes/query or 16 KiB per line. The timer includes pixel
setup and queries only. Cache traffic, allocator overhead and scheduling
make these unsuitable as device throughput estimates.

Reject a mismatched scene, unsupported slope or gap, out-of-domain or
invalid footprint and edges outside [0.5,5] × [0.5,4]. Single-piece and
zero-gap net checks use a 2 × 2 footprint centred at the origin.
These guards bound this experiment only. No extrapolation or fallback to
independent means is provided.

## Gates and interpretation

* Compare to a separate 509 × 509 midpoint grid per footprint using angle
  and period projection. The reference shares masks and optical states. It
  is numerical and has no analytic convergence guarantee.
* For each pattern, slope and resolution require nearest-rank P95 absolute
  linear error ≤0.02 over 2,112 probes. Require max absolute change of
  signed error ≤0.02 across all adjacent frames at each position.
* Compute twice the magnitude of DFT bin 1 divided by 64 in each frame.
  Require a reference peak above 0.01, peak amplitude error ≤10%, and
  per-frame amplitude error ≤10% (absolute ≤0.01 when reference ≤0.01).
  The printed worst budget fraction must be ≤1. A flat result fails.
* Separately run #209 `footprint::refine` at position 0 every frame with
  sides 96 and 192. Report each unconverged frame as bit f in the mask.
  Such frames have no accepted #209 estimate. Other errors fail immediately.
  Require at least one accepted probe per pattern and slope across the two
  resolutions and maximum accepted error ≤0.02 against the dense grid.
  A row with zero accepted probes has no #209 comparison. The dense-grid
  metrics still cover every frame and never use rejected values.

## Release CI

The path-filtered Joint footprint CPU LOD workflow runs the Release example
on relevant pull requests and pushes to main. Cargo diagnostics stay on
stderr. Bash pipefail propagates a failed example even if tee succeeds.
After a successful exit, `tools/check_joint_lod.py` verifies the complete
stdout in scene order, including table sizes, eight metric rows, refinement
counts and masks, two replays and the final guard marker. The executable
checks unrounded values and CI also checks the printed budgets. Timings are
observations only. A zero-acceptance row must report all 33 bits set and
`None` for the error.
