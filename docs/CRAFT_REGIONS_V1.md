# 袜尖与足跟工艺权重 V1

可选静态诊断导出烘焙器使用的区域权重，不改变织物几何。

This opt-in static diagnostic exports the toe and heel weights already used by the textile baker. It does not add a texture to normal exports or change an existing recipe or GLB. It reports authored process weights, not a measured thickness, seam geometry, wrinkle displacement or pressure. Gusset/waist mapping and bent-pose wrinkles are outside V1.

```sh
cargo run --locked -p reachin-export --example craft_region_map -- \
  validation/asset-v1/black.rsk.json ./craft-regions-output
```

Use a new output directory, a bundled mannequin and a recipe macro resolution from 256 to 1024. Open `craft-regions-rgba16.png` as **Non-Color** (linear RGBA16 UNORM). Red is the toe weight, green the heel weight, blue is valid LOD0 UV coverage, and alpha is constant one. A valid no-reinforcement pixel has blue one and red/green zero. A clipped or uncovered pixel has RGB zero regardless of recipe flags. This validity means nondegenerate triangle UV coverage intersected with the effective cut; it does not mean opaque fabric. For example, an optical hole can still have valid chart coverage.

The image follows the native garment's lower-left UV: row zero is near V=1; U wraps around each leg across the front join, while V rises along the leg and does not wrap. LOD0 uses the recipe's fit basis with the embedded body. The two legs can overlap in UV; the image has shared process weights, not averaged spatial axes. Use the generated garment mesh and the same recipe. A glTF coordinate uses the exporter's V flip; do not apply that flip twice.

`craft-regions-v1.json` records the image channel semantics, cut, flags, counts and per-triangle directions in prepared LOD0 triangle order. The signed unit vectors are the increasing chart U and V surface derivatives in the canonical right-handed Y-up frame. They need not be orthogonal. Invalid directions are `null`, not substitute axes. These are not world-space normals or measured fiber angles.

Tests compare the previous authored formulas and shared evaluator bit-for-bit at all 512² texel centers across five fixed cases (open/closed toe and independent flags), then compare all bytes of the baked maps, including Optics V1 and 16-bit displacement, with identical remaining baker inputs. The example tests check periodic raster coverage, actual generated #60 geometry, 16-bit PNG round-trip, and per-triangle derivatives. This is a data handoff only: no Blender scene, host-specific import, or geometric wrinkle acceptance is claimed.
