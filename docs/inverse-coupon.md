# Synthetic inverse coupon (#185)

Run from the workspace root with a new output directory. Existing directories are refused.

```sh
cargo run --locked --release -p reachin-textile --example inverse_coupon -- ../inverse-output
cargo test --locked --release -p reachin-textile --example inverse_coupon --test optics
```

This checks whether a finite search can recover two known inputs to the same CPU forward model. It uses no photos, scene renderer or camera calibration. The independent observations are synthetic scalar channels. They do not represent image pixels or measured material properties.

## Locked conditions

* Start each search from its own MIST or CHARCOAL tangent97 fixture in `validation/asset-v1`. Set macro resolution to 512 for both the reference and candidates. All fields except textile denier and specular roughness override stay fixed, including dye, weave, skin color and industrial settings.
* Follow `optical_reference` at the plain calf texel (223, 405), zero-based in the 512×512 map. Use `bake_with_field` with unit stretch callback and uniform hoop 1.5, axial 1.25, shear 0, area 1.875. Reject static or nonabsorbing samples. Check normal transmission against baked alpha within one byte plus rounding tolerance.
* Use local unit rays (sin θ, 0, cos θ) in the tangent, bitangent, normal frame. The camera is a single view direction. The light is a unit directional source. Linear scalar response, unity gain, no color transform, background, skin compositing or occluders.
* Transmission uses `opacity_v1` on linear RGB8 with recipe beta. Directional response uses `Filament::from_v1` and `sample` with baked ORM roughness, recipe IOR, tangent axis and spread 0.048. These are separate CPU references. Never multiply their transmissions or interpret their joint score as a radiance.

| Observation | View | Light | Role |
| --- | ---: | ---: | --- |
| Normal transmission | 0° | independent | both fits |
| Directional mirror sample (peak) | −30° | 30° | joint only |
| Directional shoulder | −20° | 30° | joint only |
| Grazing transmission | 75° | independent | held out |
| Relit directional response | −55° | 50° | held out |

## Reading the results

Each fixture has a saved reference and nine editable `.rsk.json` candidates crossing denier {35, 55, 82} with roughness override {0.2, auto, 0.75}. Auto leaves the override absent. File IDs follow grid order. `observations.csv` records the forward samples. `ranking.csv` gives every candidate's signed residuals (candidate minus reference), loss and exact match count per fit. Transmission loss is absolute normal transmission error. Joint loss adds the mean absolute error of the two directional fit samples. These weights are diagnostic choices. Neither held-out value participates in ranking. Ties keep grid order and have equal standing.

| Fixture | Exact joint candidate | Normal T | Held-out T | Held-out relit | Relit residuals of tied transmission alternatives (0.2, 0.75) |
| --- | --- | ---: | ---: | ---: | ---: |
| MIST | mist-4, 55 auto | 0.517647 | 0.300203 | 0.058741 | +0.018519, −0.029771 |
| CHARCOAL | charcoal-7, 82 auto | 0.372549 | 0.190004 | 0.067169 | +0.018630, −0.035195 |

Both joint winners have zero residual on all five probes. With transmission alone, all three roughness choices match exactly and even grazing transmission cannot separate them. Collect directional samples near the mirror direction and repeat under a second known light. The test also checks that a 65-denier input outside the grid has positive minimum joint loss.

Exact matches describe only this noiseless grid. No statistical confidence interval follows. The probe cannot establish unique real denier, composition, stiffness, skin versus opacity, or roughness versus unknown light size. Real photographs would require separate validation with authorized inputs, known exposure and light geometry, a bare-skin reference, registered regions and held-out views. Silhouette, wear height, pattern, full highlight width and continuity are outside this coupon.
