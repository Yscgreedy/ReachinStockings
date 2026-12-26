# 四类袜样输入 V1 · #231

[清单](samples.json)冻结 [#175](https://github.com/Yscgreedy/ReachinStockings/issues/175) 的输入。仓库根目录运行以下命令，仅需 Python 标准库。

```sh
python3 tools/check_hosiery_samples.py
python3 -m unittest discover -s tools -p 'test_check_hosiery_samples.py'
```

校验器检查产品、状态轨迹和留出组，随后核对整个清单的 SHA-256（Python JSON 按键排序、无空白、UTF-8）和各资产的原始字节。使用 LF 检出冻结资产。输入、来源或能力发生变化时另建版本，保留旧版本及校验值。运行结果和门禁归 #233，实物标定归 #19。

## 数据字典与来源

所有出现的字段在相应样品中必填，禁止补默认值、null 或增加观测字段。以下来源对该行所有子字段生效。未带单位的枚举、标识、方向向量、归一化强度与计数均无量纲。

| 字段 | 来源、单位及缺失规则 |
| --- | --- |
| schema、asset_revision、assets | V1 版本和共同 Git 快照。键是资产 ID，path 相对仓库根，sha256 为文件字节摘要。内置人体按 [CC0 声明](../../crates/reachin-body/assets/mannequins/LICENSE_CC0.txt)，项目 JSON 沿用工作区许可。仅引用仓库已分发资产。 |
| inputs.bodies、poses | 合成控制组。按人体 ID 加载对应 OBJ，使用原体型和比例，核心右手 Y 向上、米。bind 取中立绑定姿势，posed 在绑定后独立应用 [dual](../dual-reference-v1/scene.json) 中 CHARCOAL82D 的 pose_reconstruction_parameters 一次。两组单独报告，已摆姿输入不得再变形。 |
| inputs.frame、camera、lighting | 合成布景。按 dual 的 (x,−z,y) 转成 Blender 右手 Z 向上坐标，位置、目标、正交宽度及灯边长用米，方灯指向 target，功率为 Blender W，画幅为宽×高像素，像素长宽比 1。 |
| inputs.repeat_seeds、lighting.groups | 合成采样。对每个样品、状态、体型和姿态运行每个灯光组内全部种子。整组 raking 留出，禁止用其任一重复或视图调参。每个种子从初态重放完整轨迹。 |
| inputs.swatches_rgb、所有 *_rgb、capture | 线性 Rec.709 D65，色板为独立中性校验块，18% 灰沿用 [coupon](../optical-coupon-v1/scene.json)。原始图保存浮点 EXR，显示图按曝光 EV、截断至 [0,1]、sRGB 编码、四舍五入到 8 位。LOD、环数、每环分段及方形宏/微贴图边长（像素）沿用 [#60](../asset-v1/README.md)。 |
| capture.roi | 沿用 dual 的 11×11 像素窗口和投影原则。取核心 +X 一侧踝、小腿、袜口、足底各区域的可见袜面掩码，投影到当前帧，以离掩码质心最近的掩码像素为中心（并列取左上原点行优先），只统计窗口内该区域有效像素。遮挡、越界或缺区域标为不可用，禁止复用历史像素。 |
| samples.*.recipe、patch、rest_mm | 标称薄丝直接用 black；厚丝在独立副本按对象递归覆盖，数组整体替换。denier 用 D，油光和 sheen 无量纲。两款沿用 black 的全局松弛长度、周长（毫米）。换体型只替换实例人台。 |
| samples.*.fabric、rest_mm | 标称罗纹和毛圈独立定义，禁止 recipe 或 patch。length 为踝到袜口上缘、circumference 为筒身周长、foot 为足长、cuff 为袜口带宽，均为松弛态毫米。pile_height_mm 为标称圈高。 |
| components、ground、plating、pile | 标称各用纱。linear_density 以 unit 标记，D 为克/9000 米，tex 为克/1000 米，dtex 为克/10000 米。连续长丝有 filaments 根数，短纤不填。厚丝 100D 为独立名义规格，PU 芯 18D 按原 3 倍牵伸，加 PA 外包 94D 得理想 100D；未计螺旋增程，不宣称成纱实测值。 |
| states、shoe | 标称驱动目标，t_s 为秒，关键帧间线性插值。薄厚丝仅静态 fitted。罗纹 cuff_height_mm 相对核心地面沿 +Y。毛圈用刚性鞋垫平面近似，在每个体型初始未加载足底外表面最低点下方 1 mm 开始，固定参考点，沿核心 +Y 抬升 insole_lift_mm 后卸载。峰值越过初始间隙 2 mm。驱动恢复不代表袜体已恢复。 |

## 能力边界

expected_status 表示各产品在当前核心中的预期能力。product 指配方表达，state 指指定穿法，geometry 和 optics 指现有静态生成与光学贴图，host 指新布景交付，physical 指实物标定。supported 仅指有对应能力（黑薄丝依据 #60），unsupported 表示尚无对应实现，not_run 表示未运行，uncalibrated 表示无实物标定。没有 actual_status 或实测值，未知量保持缺失。MIST、CHARCOAL 和光学样片继续独立回归，未被这四款样品替代。
