# 单文件 GLB 材质交付 V1

工程导出的各 LOD、可选展示副本及附件 GLB 保留 glTF PBR 和原有 KHR sheen、clearcoat、anisotropy。ReachinStockings 创建的每个材质有自己的 `materials[i].extras.reachin_stockings`，不改已有几何、蒙皮、形态键、标准材质或配套文件的定义。只有原有文件交付读取器考虑这个字段；宿主原生插件仍直接调用共享核心。

[JSON Schema](reachin-stockings-material-v1.schema.json) 描述本项目字段。通用查看器不需要识别它，也没有必需自定义扩展。

| 字段 | V1 含义 |
| --- | --- |
| `schema_version`, `role` | 独立整数版本 1。按 glTF primitive 的材质索引取字段，无全局默认。袜身为 `stocking`，配饰为 `accessory`。 |
| `openpbr_surface` | 同一个已编译 `OpenPbrSurface` 的完整序列化：基础、镜面、涂层、绒光、几何和 `stocking_ext`，与配套 OpenPBR JSON 的标量/颜色一致。光学角度指数直接使用 `stocking_ext.fresnel_beta`，不另写一份。不是对 glTF 近似参数的逆推。 |
| `stocking_optics` | `v1`：RGB8 线性，R=动态覆盖、G=覆盖加权正视透射量、B=静态遮挡；最小 `abs(N·V)=0.09`，按 [#62 参考](OPTICAL_REFERENCE.md) 计算。拉伸已烘入。 `static_alpha_only`：没有 Optics V1，读取原 BaseColor alpha。配饰为 `not_applicable`，不引用袜身贴图。 |
| `industrial` | 袜身的工业来源（nominal 或 measured）、包覆类别、松弛周长/长度和线圈长度（mm）、横列与纵行密度（每 cm）及与 manifest 共用的衍生指标。未知衍生值为 null。这不是完整配方或力学标定。 |
| `texture_bindings` | `texture` 是同一 GLB 的 glTF texture 索引。数据来自同一 BIN 的 PNG bufferView，`tex_coord=0`。BaseColor 的 RGB 按 sRGB、alpha 线性；Normal、ORM、微法线和 Optics 全是数据纹理。标准三张图复用已有资源；微法线与 Optics 直接嵌入配套 PNG，不再烘焙。 |
| `normals` | 标准法线 +Y；微法线保留导出配方约定。微法线 UV 伸缩沿用旧 Blender 导入脚本的平针物理尺度与 `6×6` 旧模式回退；该尺度只用于微法线。 |
| `direction_basis` | `explicit_mikktspace_core_uv` 表示保留核心 Mikk 切线和符号，副切线为 `w × cross(N,T)`；文件 V 为 `1−Vcore`。附件保留原来生成的切线，标记为 `explicit_procedural_core_uv`，不是 MikkTSpace。外部退化 UV 省略切线时标记 `unavailable`。不记录真实单丝方向、散布或方向纹理，不能把现有 KHR 各向异性角当作单丝模型。 |

Optics 纹理采样为线性、U 循环、V 钳位；原纹素左上为零。运行时用几何法线求夹角而非扰动后的微法线。Optics V1 替换 baked alpha，不与之相乘；不得再计算一次拉伸或再乘单丝透射。微法线双向循环，与光学图独立。配套 JSON、MaterialX 和旧 Blender 导入仍可按原流程使用，不从 extras 静默覆盖。

## 读取优先级

1. 若支持此版本并通过同材质的标准纹理参照、UV、内部 PNG 和光学纹素检查，用该项目材质数据。
2. 字段被剥离、版本不支持、参照无效、通道约定错误或 PNG 无效时，该材质报告 `standard_gltf` 和原因，普通 glTF 路径仍负责标准材质与静态 alpha。读取器不会打开 URI、使用另一材质的 payload 或猜测缺图。
3. glTF 重导出工具可以省略未知 extras，或重排在 extras 中引用的索引。应重新检查输出，不能假设经过第三方之后仍是项目级无损交付。JSON Schema 不验证 BIN 纹素、跨字段索引或最终成片。

## 单文件复跑

```sh
cargo run --locked -p reachin-cli -- export --recipe validation/asset-v1/black.rsk.json --out target/asset-v1-material
mkdir -p target/glb-single-file
cp target/asset-v1-material/stocking_lod0.glb target/glb-single-file/
cargo run --locked -p reachin-export --example glb_materials -- target/glb-single-file/stocking_lod0.glb
cargo test --locked -p reachin-export glb_material::tests
```

CI 对冻结样本复跑 #60，检查各 LOD 的 [Khronos glTF Validator](https://github.com/KhronosGroup/glTF-Validator) 输出和实际字节数，同时验证剥离 extras 前后标准 glTF 可读。额外体积为微法线 PNG、启用时的 Optics PNG、JSON 和对齐字节；没有第二份 BaseColor/Normal/ORM。Validator 不理解项目 extras，可能将仅供本字段引用的标准 glTF 对象计为 unused；项目读取器和回归负责验证其绑定。CPU 回归单独覆盖展示副本、不同涂层与多材质、无 Optics、旧文件和损坏引用。不证明实拍拟真、整个配方可恢复或宿主节点已经重建。

### 冻结样本实测

Khronos glTF Validator 2.0.0-dev.3.10：三个 LOD 的内嵌版和仅标准 glTF 对照均 **0 errors**，仅标准对照从同一二进制剥离私有项后重新封装。内嵌文件依次 1,039,044 / 893,372 / 850,432 B，比标准对照各大 211,024 B；其中微法线和 Optics 为补充资源。两版仍有相同的已有蒙皮警告（零权重槽引用关节，数量 4,011 / 3,203 / 2,394），内嵌版另有两个私有纹理的 `UNUSED_OBJECT` 信息，不是标准 glTF 错误。
