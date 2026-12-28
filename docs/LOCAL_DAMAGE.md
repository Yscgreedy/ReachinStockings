# 单一显式来源面局部破损（#183）

这是已有 CPU DamageLayer 的窄生产交付切片，非几何撕裂、纺织疲劳/压力或完整解剖图表。仅支持既有开口袜、Standard/Athletic 已支持的中立单腿生成、无 legacy runs/图案/配饰、Optics V1 原宏观纹理网格（256–1024）的 LOD0。普通导出、FFI、图表观察与托管导入保持原约定。输出目录不是普通三 LOD single-leg package；用通用 glTF 导入其中的 `stocking_lod0.glb`。

## 输入绑定

先从现有 `single-leg --chart-map` 得到普通原始包，使用包中的确切 `wardrobe.json`、`leg_overrides.json`、`chart_map.json` 和 LOD0 GLB SHA-256。图表必须**显式创作**并仅有一个实际保留的来源三角，三个来源角未裁切或重排，图表无缠绕/跨缝。不要从 render UV 猜解剖位置；本功能仅使用已有显式来源面/图表的重心对应。在既有 DamageLayer（version 1、chart/rest pattern/rest dimensions/course endpoint/marks）外添加绑定：

    {
      "version": 1,
      "wardrobe_sha256": "<ordinary package canonical wardrobe.json>",
      "leg_overrides_sha256": "<ordinary package canonical leg_overrides.json>",
      "chart_map_sha256": "<exact authored chart_map.json>",
      "baseline_lod0_glb_sha256": "<ordinary package stocking_lod0.glb>",
      "layer": { <existing DamageLayer document> }
    }

    reachin-cli single-leg-damage --wardrobe <wardrobe.json> --overrides <leg_overrides.json> --chart-map <chart_map.json> --damage-binding <damage_binding.json> --out <new-dir>

只允许 hole/thinning 两类编辑，仍遵循既有 DamageLayer 的实际计数、版本、宽/长、严重度、周期和 endpoint 检查。此生产切片最多接受一个 severity > 0 的 mark（空编辑或合法 zero-severity 控制仍有效）。多个活跃 mark 一律在生成前拒绝，即使其中某个太小、重叠或不可见；既有 CPU DamageLayer 的组合语义不变。单个活跃 mark 的保守支撑范围须落在该显式图表三角内部；转到实际生产 UV 后扩张两网格像素，亦必须完全位于实际目标三角内，与所有其他 LOD0 周期 UV 三角有分离证明。跨缝、跨面、图表或基线不符、未知/未裁切来源、无有效 texel 或无量化 Alpha 效果均拒绝；不会换用其他 chart 或默默裁掉一部分损伤。新目录仅在全部验证和烘焙完成后创建，拒绝覆盖。

## 输出

由实际选中腿的生产应变采样和既有 #346 局部 damage 公式同时烘焙，改变 Alpha／Optics V1／Normal／ORM 等原有材料通道，在标记中心和 relief 导数的实际 UV 坐标中使用已有 StitchChart lookup。原网格、UV、权重、索引和切边、切线不改变。无编辑对照的 LOD0 GLB 字节必须完全等于普通导出；有效 texel 支撑之外检查所有现有原始追踪纹理不变。

`damage_manifest.json` 记录活跃标记计数（0/1）、绑定源面、输出三角、作者 needle/course、实际 UV、保守支撑、SHA 与每通道改动 texel 计数；OpticsV1 / BodyOcclusionMask PNG 作为诊断数据明确附出。通用 GLB 实际消费 Alpha、Normal、ORM；其他宿主是否使用 Optics V1 与独立 BodyOcclusionMask 不在此承诺。低不透明度素材的 skin-culling mask 改动可以为零，不从孔洞凭空推断其必然改变。仅保证本 LOD0 的原纹理 texel 和局部双线性采样保护，不声称验证了更粗 mip、其他 LOD、任意接触、材质实测或真实纤维断裂。

## 公开产物回归

`tools/check_blender53_single_leg_damage.py` 使用固定公开 Standard 实际原始来源三角 5033 的显式合成作者坐标（并非推断出的解剖缝线）。实际生产导出三组：空编辑、hole、thinning。另检查零严重度控制与空编辑/单 mark 的字节一致性，以及可见+无样本微小 mark、双活跃 mark 的原子拒绝。检查 GLB 几何/切线/UV/骨骼原始流字节、独立 PNG 解码、旧版普通包可选精确重放、严格哈希及反例、stock Blender 5.3 同一固定近景 Cycles 原线性 A/B 和统一曝光 -2.5 档 Standard 显示下的不裁白可见差异、保存来源不可访问后的 packed reopen。不进行参考照片对比。
