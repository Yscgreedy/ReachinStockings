# Blender 5.3：将微观织向传到最终着色

`reachin-cli export` 默认包不变。要让 **Blender 5.3 Cycles** 的最终渲染消费已经烘焙的微观织向，使用新的输出目录：

```sh
reachin-cli export --recipe validation/asset-v1/charcoal-tangent97.rsk.json \
  --blender-knit-axis --out out/charcoal-knit
blender --background --python-exit-code 1 --python out/charcoal-knit/import_blender.py
```

该选项限于无配件、LOD0 有显式 MikkTSpace 切线的 PlainSheerNylon 和 MicroRib 正常导出。它不修改配方，也不修改 GLB 或其标准 KHR 方向：其他宿主仍使用原有的常量轴等降级路径。导入后的 Cycles 材质可编辑，所用织向图随 `.blend` 打包。各向异性强度为零时保持各向同性，不附加织向图节点。没有验证 EEVEE 或 UE 的等效渲染。

## 生产者与消费者

- `textures/MicroKnitAxis.png` 为与微法线平铺网格同尺寸的线性 RGBA8。RG 是烘焙好的覆盖加权双角方向矩，B 为覆盖率诊断，A 固定 255。插值先发生在方向矩而不是角度上，保留交叉方向的抵消。
- `manifest.json.blender_knit_axis` 声明版本、编码、尺寸和织向图文件。SHA-256 把图与实际 LOD0 GLB、微法线、OpenPBR 材质和配方绑定。它是包内一致性检查，不是来源签名。缺失、覆盖或错配文件拒绝导入；法线约定、Optics V1 模式/参数必须与 SHA 绑定的 GLB 和配方一致，实际微法线与光学 PNG 须匹配 GLB 内嵌的字节。
- 受管导入使用和原生插件同一套着色图，采样复用微法线的 UV 平铺映射。常量 KHR 旋转由世界织向替代，不再叠加；透明度、粗糙度、微法线、衣物网格和姿势不在本功能的修改范围内。

## 可复现验收

Blender Native CI 以两套真实 CLI 产品配方（Charcoal、Mist）固定人台、相机、灯光和随机种子渲染常量轴、织向轴和裸人台对照。它验证其他 Principled 参数与连接不变、包里只有说明和织向相关产物变化、背景不变、外部织向图路径不可用时重开 `.blend` 仍可复现，以及零强度、MicroRib、OpenGL 法线和启用/禁用 Optics V1 的路径。横向轮廓以裸人台和图内局部基线作对照；无法分辨唯一峰值就不报告半高全宽。主张仅限于渲染实际消费了底层数据；不代表照片复刻评分或实物标定。
