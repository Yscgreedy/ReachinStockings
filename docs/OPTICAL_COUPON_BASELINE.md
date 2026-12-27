# 标准光学样片 v1（#100A）

[掠射角扩展](GRAZING.md) 在独立扫描中对照 Cycles、Studio 离屏着色和 UE 原生遮挡函数，保留本页冻结的 v1 清单。

这是 [#100](https://github.com/Yscgreedy/ReachinStockings/issues/100) 的**合成场景与度量基线**，不更改着色器、配方默认或公开 ABI。用途是比较宿主中的遮挡和高光响应；不是实物标定（[#19](https://github.com/Yscgreedy/ReachinStockings/issues/19)）。关于纹素级 Optics V1 通路、无效输入、纯孔与静态区的既有测试，见 [#67 的分层验收](BLENDER_STUDIO_ACCEPTANCE.md)、[CPU 光学参考](OPTICAL_REFERENCE.md) 与 [Optics V1 约定](OPTICS_V1.md)。本阶段的整场样片不替代这些测试。

## 统一夹具

[`scene.json`](../validation/optical-coupon-v1/scene.json) 固定坐标、尺寸、镜头、面光尺寸、参考灰卡、线性 Optics RGB8 及散射标量。仅有程序化平面、无盖圆柱和球体，无用户图像或外部资产。默认用冻结的常量纹素和生产 Blender 材质节点，不经过 ABI；可另用 `--lib`，由原生插件加载固定黑丝袜配方并将完整生成材质装到相同夹具上。两种模式不是同一材料输入，不能彼此误作宿主差分。

- **平面**：固定光源扫视角，固定视角分别沿纹理 U/V 方位扫光；保留两条独立角分布，不从两条曲线反解真实纤维轴。
- **叠层**：两片平行同材质，间距 45 mm。报告实测增益减单层增益平方；平方只是假定被测层相互独立、单程衰减时的对照，不是实际多重散射或实时排序保证。
- **圆柱/球体**：中心光线可穿过前后表面。曲面只比较同形状、同入射设置，绝不拿中心样本当单层平面、同一局部角或同一室内曝光。
- **摄像及照明**：正交镜头，角度以 +Z 为基准，0° 方位沿 +X。天光黑色，背景发射仅相机可见，不参与照明。Blender 的面积灯功率以 W 配置；迁移到其他宿主需用灰卡核对现场线性信号、预曝光、灯角及采样，并据实报告无法匹配的设置，不能直接复制数字声称物理光通量相同。

## 观测和判定

每个角度写出 32-bit scene-linear EXR。每行包含同机位、同灯光中心固定 ROI 的 `bare_black`、`bare_white`、`black`、`white`、`gray`，以及可选的 `glossy_direct_black`。灰卡在平面中心，用 0.18 线性漫反射。将直接镜面通道按 Cycles 的 `Glossy Direct × Glossy Color` **逐像素**重建后再取 ROI，避免把去色权重的原始光照通道误当作材质反射。读取黑板场景的实际线性组合颜色，不将其叫作纯高光：仍含漫反射、微结构及各着色实现差异。

- **底层增益**：每色通道 `(white - black) / (bare_white - bare_black)`。背景只改变直达相机光，分母过小判无效。不夹限结果，不把代理结果叫做实物透射率。
- **反射**：优先用直接镜面通道，除以同条件灰卡亮度。若宿主无可靠通道，严格标为 `black_response_over_gray`，不能与纯镜面数值等价；控制量是灰卡与调过曝光的线性场景，不是单个 PNG。
- **角分布**：记录离散峰值、取样位置及峰值两侧线性插值的半峰宽；两端没有夹住半峰时为 `null`，不外插。相同观测种子或不同构建/材质设置不能混在一次重复测量中；两个以上种子报告重复范围，未重复则为 `null`。
- **CPU 验证**：默认常量纹素的平面以 Optics V1 独立公式估算配对增益，含独立双层的期望值。0.018 的公差只用于这些合成平面和当前样本统计，超界标记为 `mismatch_requires_triage`。此判断不用于原生完整配方、曲面、跨端外观或实测物性。
- **状态**：输入缺帧、角度重复、非线性显示图、场景哈希漂移、非有限值、空白灰卡等属于输入/观测错误，分析非零退出。有数据但未完成跨宿主等效验收为 `observed_not_parity_certified`；未跑的宿主固定 `unverified`。结果未设三端互相逼近的阈值，也不把引擎近似直接判为着色实现错误。

## 复跑

```sh
python3 -m unittest discover -s tools -p test_measure_optical_coupon.py -v
BLENDER_USER_RESOURCES=/tmp/rs-coupon-factory blender -b -t 1 \
  --factory-startup --python-exit-code 1 \
  --python tools/render_optical_coupon_blender.py -- \
  --out target/coupon-seed1 --samples 32 --seed 1
BLENDER_USER_RESOURCES=/tmp/rs-coupon-factory blender -b -t 1 \
  --factory-startup --python-exit-code 1 \
  --python tools/render_optical_coupon_blender.py -- \
  --out target/coupon-seed2 --samples 32 --seed 2
python3 tools/measure_optical_coupon.py \
  target/coupon-seed1/observations.json target/coupon-seed2/observations.json \
  --out target/coupon-summary.json
```

完整配方运行另加 `--lib /absolute/path/to/libreachin_ffi.so`（或平台 DLL/dylib），用该库所属源码构建，不与合成常量模式混合比较。每个输出目录和汇总文件必须是新的。回执含 commit、tree、适配脚本哈希、源码是否有跟踪改动、宿主、设备、采样配置、线性编码、材质来源及可选库/配方哈希。原始 EXR 和回执存于隔离输出路径，不提交生成结果。Studio/UE 后续适配器应使用同一清单与回执格式，并保持宿主各自的线性/预曝光和不可测通道记录。

## #100B 适配器与原生门禁（阶段性）

现在仅维护 Blender 5.3：使用 compositor node group、File Output item 和 RGBA Multiply（Factor=1、不夹限结果），逐像素乘 `Glossy Direct` 与 `Glossy Color`，File Output 单项覆写为未色调映射的 32-bit float RGB EXR。实际工作色域读回必须为 Linear Rec.709（lin_rec709_scene），逐 EXR 检查真实 RGB 通道与 32-bit float 像素类型。额外的临时乘积控制使用已知非单位 RGB（含大于 1 的结果）验证无夹限；固定镜面角的真实加权 pass 必须非零。每个独立 case 必须输出唯一的加权镜面 pass；37 个 case 完整保留 222 个 EXR，临时控制不计入冻结样片。旧 4.x 的观测属于历史记录，不再是受支持宿主。只有实际 5.3 原生门禁复跑成功才证明迁移有效。

现有 Native Blender CI 在构建本次 checkout 的 C ABI 后调用本工具 `--lib target/release/libreachin_ffi.so`，从原生生成实际网格和受管材质；读取有效配方、实际加载库、网格数量和 Optics 模式的回执。汇总使用 `--require-native-blender`，禁止以纯合成测试冒充原生路径。该检查是实际 CI 门禁设计，不表示尚未执行的运行已经通过，也不表示三端或真实光学已校准。
