# 图像观测输入合同 V1 · #240（#185 子项）

这是**反向设计的输入/可用性检查**，不是四类样品的实际宿主 runner
（#233），不是 #19 实物标定，也不进行 #185 反求。原始授权照片和
数据留本地或已有授权 Drive，不加入公开仓库。本版本没有收集、生成
或上传真实照片，只有可复现的数值合成小图和公开资产/参数引用。

## 运行

默认合同验证需要 Python 3.12+ 和现有 CPU 门禁已经使用的 jsonschema（Draft 2020-12）。
运行完整测试集（包括可选 EXR 核验）还需 NumPy/OpenEXR，见下文。

```sh
python3 tools/check_image_observations.py --make-synthetic /tmp/reachin-observation-v1
python3 tools/check_image_observations.py --manifest /tmp/reachin-observation-v1/manifest.json --out /tmp/reachin-observation-v1-report.json
python3 -m unittest discover -s tools -p test_check_image_observations.py
```

生成目录和报告必须不存在，不能覆盖。生成器以 **analytic** 数值
梯度建立 36 个观察、两个整灯光组、每组两次重复、72 个 ROI 和
4 组完整黑/白裸背板与有袜背板配对。覆盖六个输入 ID：
`black_20d`、`opaque_100d`、`white_rib`、`terry_sport`、
`MIST55D`、`CHARCOAL82D`。它只是在 #231、#102、#100 已有冻结
引用上的**合成合同回放**，不是真实配方成片、历史原始像素、
完整四类样品实测或真实物性的预测。罗纹/毛圈的生产能力仍为
unsupported；报告保留 #231 的 expected_status，实际 renderer
为 not_run。实际测量/求解/宿主回归另行执行。

## 文件及数据字典

主文件符合 [schema.json](schema.json)，另外对 SHA、单位、互相矛盾的
字段、实际文件、ROI 数组和切分做 Python 交叉校验。所有成员均显式
提供，禁止隐藏默认值；不能可靠得到的值写为 unknown/null，而非
补入看似合理的数。原始观测与 ROI 派生样本各自独立，使用相对主文件
目录的路径和 SHA-256。拒绝绝对/跨目录/符号链接/重复 JSON 字段、
非有限值、单位错误、超限文件与已存在输出。V1 只读取文件，不下载
外部图片。授权本地数据及报告必须位于仓库外，数据根目录必须与公开 checkout
完全分离（不能是其祖先目录或子目录），每个解析后的授权文件也不得进入
checkout；不能声明可再分发。报告写入限制依据已通过同一次验证的
来源分类，不单独预读另一份 manifest。
`permission_ref` 只填写当地保存的授权记录的不透明 ID，不保存姓名、
账户、私有链接或原照片。本地声明授权不是软件能独立证明的许可。

| 字段 | 合同 |
| --- | --- |
| origin、references | synthetic/authorized_local，声明来源授权与再分发属性；#231 样品、双参考、光学样片三个版本字节 SHA 固定。 |
| field | kind=measured（授权实际读数）、derived（由已有输入计算）、nominal（明确标称/合成设定）、unknown（无可靠值）。已知含 source_id 和 confidence=high/medium/low；未知 value/source_id=null、confidence=unknown、missing_reason 必填。合成不可填写 measured；授权照片的标称或低置信摄影元数据不视为可用线性条件。 |
| body、pose | 已知模型以核心右手 Y 朝上米制、资产哈希和人体 ID；姿态阶段 bind 或 already_posed 及规范变换 SHA。**中立绑定姿态不等于 TargetNeutral 拟合模式。** #60 黑及其厚丝副本保持默认 preview_shape 和 thigh_squish=.38；#97 MIST/CHARCOAL 两个中立配方保留 target_neutral/0。未实现袜型写 unavailable，不伪称已求解；真实照片无生成拟合参数时可写 not_applicable_observation。该 SHA 是姿态来源声明，不重新摆姿或验证其真实外观。 |
| camera、scale | Blender 右手 Z 朝上米制；位置、正交单位宽度 m 或透视横向角度 deg、正交单位方向和 up、实际像素尺寸；比例必须有 ROI 尺度参照长度 m 与对应 px。正交宽度自动核对，不用未知尺度推长度。 |
| lighting | 同一坐标系方向单位向量、功率 renderer_W（仅渲染输入）或实测照度 lux_at_subject、光源角尺寸 deg、线性 Rec.709 色彩及世界色，不在两种强度单位之间自动换算。 |
| photometry | 曝光 EV、白平衡三个正值增益、色调映射 none 或有明确 ID 和设置/配置 SHA 的声明变换。照片条件未知则整项未知，不从编码 RGB8 逆推线性。 |
| skin、background、occlusion | 声明线性 Rec.709 D65 肤色或背面与主体 ID、当前拍摄背板种类与线性 RGB；声明可见解剖区及遮挡 ID。黑白配对要求实际声明黑/白为全零/全一，裸和有袜条件除背板角色外一致。 |
| group_id、split、burst_id、repeat_id、source_event_id、pair_id | train/holdout 整组；选 camera、lighting 或 pose 作为完整留出轴，可选 none（只有 train、没有留出证明）。组按已知条件签名而非 ID 切分，光源顺序、数值 1/1.0、相同姿态 SHA 的标签别名不视为新组。禁止相同原图字节、重复 burst、配对或来源事件跨组混入，包括同一 split 的两个不同组。报告显式列 train/holdout capture IDs，留出指标只用于最终评估，不能调参。低置信或照片仅标称的留出轴只能称 declared_groups_unqualified_conditions；qualified_declared_input_groups 也只是对已声明的合格输入验证分组，不证明实际摄影条件。近似重复或错误申报的姿态指纹仍需可信采集者审查。 |
| domains | linear 是声明的 scene-linear Rec.709 float32，encoded 是 sRGB RGB8 或未知 transfer 的编码 RGB8。原始文件和派生 ROI sidecar 各带 SHA；单独报告 sensor_clipped true/false/null。默认授权本地模式对 32 位 EXR 和 PNG/JPEG 只核对容器签名与文件哈希，并不解码验证位深、色彩空间或实际裁剪像素。显式启用下文的本地 EXR 模式后，对 linear 域核验实际 Float32 通道及裁剪像素；encoded 域仍不解码。色彩空间声明和实际摄影条件仍需可信采集者证据。解析合成 numerical JSON 则实际逐数核对 ROI 来自该完整数组。 |
| roi | 命名 anchor_id、区域、核心正负 X 侧、可用性及原因，来源与置信度、注册参考 ID/方式/残差；可用须有真实 mask 和像素。声明 identity_pixel_frame、残差 ≤0.5 px 才进入候选配对（只是固定工程输入门槛）。遮挡/越界/不足不能补数据，标为 unavailable，其他区域仍独立。 |

**ROI sidecar 格式**：mask JSON 必须恰含
`schema: reachin.image-roi-mask.v1`、`frame_px:[W,H]`、
`anchor_id`、`registration_id`、`coordinates:[[x,y],...]`。
坐标为整数、左上原点、行优先排序且唯一。由全部实际可见的区域
mask 算整数质心距离，最近的掩码像素充当中心，等距选行再列较小者。
固定 11×11 窗口；出界或有效 mask 样本少于 9 应声明不可用。只统计
窗口内在掩码中的样本，不能自动补洞、复用 #102 历史像素或从图像
估计伪解剖区。裸背板的同名 mask 是注册的待展示区，而非声称存在袜体。

每个 domain 可有独立 ROI JSON，恰含
`schema: reachin.image-roi-pixels.v1`、`image_sha256`、
`frame_px`、`rect_xywh`、`encoding`、`pixels`。rect 必须与
重算中心完全吻合；121 个行优先 RGB triplet，编码图每分量为整数
0..255；声明线性图为有限非负数，允许 HDR >1。synthetic 的
`reachin.analytic-image.v1` 原图是 17×17 的数值 JSON（encoding、
frame_px、pixels），不是实际 EXR/PNG 渲染。每个裁剪值与原始数组
独立核对。默认本地文件模式只验证对应源文件哈希和声明 sidecar
结构。显式启用 EXR 核验时还独立检查 linear 裁剪值；两种模式均不
执行配准求解或重建真实曝光，也不解码 encoded 域。

## 报告/不可辨识边界

每观察分别给出期望能力、元数据 kind/confidence、姿态和 fit_basis、
两种图域来源、ROI 中心/样本数/掩码 SHA 与描述性 RGB/luma 均值。
未知 transfer RGB8 的数字加权仅是显示域描述。未知、低置信、实际
照片仅标称的条件、缺标尺、注册不明、线性图缺失或传感器饱和的
线性数据不用于线性度量，可靠编码域样本可作 display_only；没有
有效编码样本标为 unqualified。编码 255/0 的样本数另外报告，
显示压白不等于原始传感器饱和。

完整 bare_black/bare_white/sample_black/sample_white 必须同配方
样品、体型/姿态、相机、曝光/白平衡、照明、底面 RGB、重复组与
可用 ROI；黑白是唯一声明的不同条件。裸黑白线性 RGB 参考差
每通道至少 >1e-4 才标 paired_input_candidate。任一条件不一致、
缺图、错皮肤/曝光、线性不合格或同名 mask 不一致，配对即 blocked。
bare_body/garment 也可记录，但 V1 不以两张普通照片求透过率。

报告只称 linear_input_candidate / paired_input_candidate **输入候选**；
不是物理透过率或标定通过，transmittance 始终 null，inverse_design、
physical_calibration 均 not_performed。不计算光学反求或唯一旦数。
缺失/不可靠条件以字段类别和补拍建议报告；原始 missing_reason
仍保存在本地 manifest，不把私人文字放入控制台日志。

后续可信适配器可把已知线性浮点配对输入交给
[measure_optical_coupon.py](../../tools/measure_optical_coupon.py)
的黑白背板测量方法，把解剖区 ROI 接到
[measure_dual_reference.py](../../tools/measure_dual_reference.py)；
本合同复用其描述性 Rec.709 权重，复用
[calibrate.py](../../tools/calibrate.py) 的来源字节哈希思路、以及
[identifiability.py](../../tools/identifiability.py) 的不可辨识边界，
不调用或重写其标定求解。通用真实图像提取与可信注册、高光/轮廓
误差与候选配方拟合、物性识别及跨宿主实测仍是下游任务。没有真实
授权素材或测量数据，不声称关闭完整 #185 或 #240 的实际采集部分。

当前测试集的 29 个标准库+jsonschema 合同测试覆盖完整合成输入、肤色/
曝光不一致、饱和/未知尺度、单图、配对不足、整组泄漏/源字节重复、
mask 质心等距规则与区域消融、单位/NaN/不安全路径/哈希、声明授权
本地模式的**合成 PNG**控制和真正 CLI 输出拒绝覆盖，无真实照片。
另有 7 个本地 EXR 核验测试（合计 36 个），覆盖真实 EXR 容器、旧模式兼容、
重算哈希后被改动或翻转的裁剪、角色/收据/Note 不一致、半精度、错通道、
ROI 外非有限值与分辨率不符。默认使用合成 EXR 夹具；可由调用方明确
通过 `REACHIN_PUBLIC_EXR_TEST_SOURCE` 指定已有公开 EXR 夹具用于正向回放，
不代表实际照片或物性标定。

## 可选本地 EXR 原始像素核验（不改变默认 V1）

默认验证器仍只读容器签名和 SHA，不解码私人图像。对可信、已获授权本地
采集（也可用公开自产 Blender 夹具本地回放），调用方可显式启用严格 EXR
解码。使用独立生成/留存的捕获收据及其预先固定的 SHA；不要从待验证
sidecar 反推出“可信”收据。收据格式：

```json
{
  "schema": "reachin.local-exr-receipt.v1",
  "captures": [{
    "capture_id": "capture-1",
    "source_event_id": "event-1",
    "role": "garment",
    "sha256": "<raw EXR SHA-256>",
    "frame_px": [120, 152],
    "note": null
  }]
}
```

每个 linear capture 恰有一条；角色、事件、原图 SHA、分辨率必须一致。
若采集器写入 EXR `Note`，收据可固定其确切字符串；否则为 null，
不得声称 EXR 自证了角色。SHA 只证明字节/声明一致，不证明收据真实来源、
许可、机位、光照、色彩空间或配准。

```sh
python3 tools/check_image_observations.py --manifest /local/dataset/manifest.json \
  --verify-local-exr /local/capture-receipt.json \
  --exr-receipt-sha256 '<预先固定的 SHA-256>' \
  --out /local/report-verified.json
```

需要 NumPy/OpenEXR（现有 CI 版本 2.3.5/3.5.5）。也可指定
`--exr-python /path/to/python` 使用已有 Blender Python 解码环境，主进程
仍执行原 V1 jsonschema 校验。解码器只处理 SHA 固定的单部件 scanline EXR，
RGB 或 RGBA、各通道 Float32、完整有限数组、非负有界 RGB、零起点等大的
data/displayWindow，最多 4,194,304 像素和 128 MiB 文件。V1 左上原点
无需 Blender 自身的底部原点转换；每个 linear ROI 的 11×11 RGB 与
sidecar 逐数完全一致才认可，不读回编码图。拒绝错分辨率、半精度、缺/错
通道、非有限值（含 ROI 外）、翻转、重算哈希后仍不一致的 sidecar、错角色/
收据/Note。报告 `native_image_decoder_verified=true` 仅对已核验 linear
域；ROI `verified_local_exr_exact_crop` 仅证明该裁剪与原图一致。
可信注册、未裁剪传感器、实际场景线性 Rec.709 等仍需采集者证据；原有
线性可用性条件不放宽。报告不进行反求、渲染或物性标定。所有文件及报告
保持本地、禁止覆盖，不提供网络下载或公开上传。读取 EXR 须由调用方
确定来源可信；这不是针对恶意或并发修改文件的沙箱。
