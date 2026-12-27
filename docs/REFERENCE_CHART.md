# 参考坐标诊断

用导出的配方检查投影坐标。松弛态几何需要独立的参考面。

Run the opt-in diagnostic on an exported recipe (or another supported local stocking recipe):

```sh
cargo run --release -p reachin-export --example reference_chart -- path/to/recipe.rsk.json
```

The command writes JSON to standard output only. It uses the selected body, industrial reference and fit basis, and regenerates the same **static LOD0 bind shape** as the engineering export; it does not apply the preview pose or run dynamic simulation. For a recipe requiring an external body, provide its body path in the local recipe, using the same current working directory as the exporter for relative paths.

(J) is the ratio of deformed triangle area to projected relaxed UV triangle area. The report separates raw face samples from the seam-aware smoothed vertex metric. Fractions and quantiles count only valid samples; empty denominators return null. Face fractions weighted by worn area help distinguish a highly tessellated patch from one affecting a large part of the garment. The bands are approximate ranges in the normalized longitudinal chart coordinate (s); faces use their centroid, vertices their own (s). They are not anatomy masks, and the uppermost band includes (s=1). Quantiles use the sample at `floor(q × (n−1))`.

The reported optical proxy limits (0.75 to 2.8) are the range used to clamp area stretch in the current optical code. The report counts samples strictly outside that range before clamping. This is not the fraction of pixels clipped in a particular render: the camera, shading branches, interpolated metrics, weave and simulation state may differ. Invalid reference UV triangles and invalid deformed triangles are counted separately rather than assigned zero stretch.

A projected cylinder chart is not a measured relaxed garment pattern. Extreme values around a toe cap, floor, crotch or pelvis can reflect projection distortion or tube sizing as well as stretch. Projected triangle areas can overlap and do not measure cloth area or mass. Use the numbers to find regions worth inspecting, not to increase the clamp or retune yarn parameters.
