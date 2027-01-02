# #115：公开中立几何预算对照

先跑相邻的 **1×→4×**；只有仍值得追查时才生成 **16×**，再跑 **4×→16×**。面数使用实际回执，不把旧冻结场景的 6390 / 7096 当成本次结果。当前生产导出上限 131072 面，且只提供原始、4×、16×线性细分；本工具不跑 64×。这些都是**共面线性负控**，用于检查更密的采样、切线重建、栅格/路径采样等是否就能改变成片，不能证明曲率恢复或空间收敛。报告没有拟真通过阈值。

本对照使用仓内两份 Standard CC0 中立视觉配方、工程 `stocking_lod0.glb`、Blender 5.3 普通 glTF 导入及公开固定摄影棚；**不是** MIST 坐姿/CHARCOAL 站姿的私有冻结工程，不声称相同构图、pose fit 或实物标定，也不启用宿主专用织向、光学节点或动态求解。对真实曲面重建，现有 `adaptive-refinement` 只导出数值报告，不导出可在这里渲染的网格；不能把它的数值或 16×线性模型当作高精度曲面真值。

从同一版本构建一次 CLI，再按预算准备实际包。脚本可以把 `SAMPLE` 改为 `mist` 重跑。开始时只给 `original 4x`，需要额外一级时才生成 `16x`。不要复用旧包目录。

```sh
export SAMPLE=charcoal
export CUR="$PWD/target/geometry-budget-$SAMPLE"
mkdir "$CUR"
cargo build --locked --release -p reachin-cli

make_tier() {
  mode="$1"
  python - "$mode" > "$CUR/$mode.rsk.json" <<'PY'
import json, os, sys
from pathlib import Path
recipe = json.loads(Path(f"validation/asset-v1/{os.environ['SAMPLE']}-tangent97.rsk.json").read_text())
recipe["export"].update(
    fit_basis="target_neutral", export_lods=False, export_body_squish_morph=False,
    render_triangle_budget={"mode": sys.argv[1]},
)
print(json.dumps(recipe))
PY
  target/release/reachin-cli export --recipe "$CUR/$mode.rsk.json" --out "$CUR/$mode"
}
make_tier original
make_tier 4x

T=tools/reference_studio/geometry_budget.py
python "$T" "$CUR/original" "$CUR/4x" --inspect-only
"$BLENDER53" --background -t 2 --disable-autoexec --python-exit-code 1 \
  --python "$T" -- "$CUR/original" "$CUR/4x" --samples 20 \
  --source "$(git rev-parse HEAD)" --out "$CUR/pair-1x-4x"
```

程序核对每档配方仅预算改变、真实 GLB 索引与导出回执计数、每个有向子三角实际 POSITION/索引与原始 1× 的直接 dyadic 细分一致、嵌入/外置贴图与材质一致、Blender 实际导入面数、绑定网格未变形；用同一个材质实例、同一人体、灯光、相机、曝光和采样设置比较。每档生成一份报告和场景线性 EXR：同 seed 的 A→B→A 复演及独立 seed 的 A 噪声参考。用固定机位几何首交点比较屏幕占据区域和共同可见范围的分区亮度／高光对比。遮挡与不足覆盖保持显式，不当作零差异。首交点不是 AA 覆盖、Alpha 或物理穿透，亮度不是 RGB 透射率。

如果 A→B 变化不超过重放或独立 seed 的波动，先在更合理的采样数或镜头复验，不直接上更高档。几何负控预期保形；任何明显的负控差异都要先定位导入、UV/切线或渲染噪声。若有显著且可信的差异才用相邻 4×/16×重测，并为预检和渲染都追加 `--origin "$CUR/original"`，禁止将两次 f32 舍入后的 4×当作 16×参考。报告中的 `--source` 是调用方提供的编译提交声明，不是可独立认证的构建签名；工具实际读回各 GLB、配方及回执的 SHA 和有向几何身份。中途失败可能留下部分捕获，只能用新的输出目录重跑。曲面重建比较需要另有同预算的真实曲面资产、轮廓/法线/间隙/应变证据，不能通过这组负控就关闭 #115。
