# 外部接触输入 V1（#243）

本阶段从 #393 @ c56a115955799e4817f2f7265fdb955eb2032f55 拆出独立的 `reachin_core::external_contact` Rust API。旧草稿、默认生成、导出、宿主、ABI 和配方均不改动。

- `ExternalColliderSet`：版本、ID、时间、单位、刚体变换、作者指定的开放板/薄面/闭合体/解析平面与盒、摩擦及厚度来源；不从鞋外壳猜测内衬。
- `validate_collider_set`：输入格式、有限性、正交右手变换、厚度/摩擦范围、闭合边朝向与有符号体积；`validate_snapshot_timestamps` 单独检查快照顺序。
- `query_point` / `query_points`：已验证作者曲面的几何点距离与来源，开放域外明确 Unknown。盒内外符号纯几何，不等于已执行内衬约束。
- `query_sdf_estimate`：显式查询作者给出的局部米制 SDF 网格（nearest/trilinear），域外无结果；不替换 authored surface 距离，不当作物理压力。
- 输入 capability 不构成连续接触或完整面安全证书。闭合三角网仅检查边界拓扑与体积；开放单侧网检查重复重合面及共享边朝向，冲突最近面/零或不一致伪法线返回 Unknown。两者无完整几何证书，均降级 DiagnosticOnly；SDF 误差界尚未独立认证，无论是否提供也仅诊断。各类仍提供明确标注的几何估计。非有限中间结果不得伪装 OnSurface，CLI 对非有限距离拒绝且无 stdout。

现有 12 块名义鞋板、解析正控、负控和新增诊断分级验收命令为 `cargo test --locked -p reachin-core --test all external_contact_contract`（本次新基线 CI 结果另见 PR）。没有生产调用默认路径，不声称真实鞋内压力、实时 CCD、人体/袜体安全或真实材料标定。

## 实际 CLI 入口

`cargo run --locked -p reachin-cli -- external-contact-query --input request.json`

JSON 请求为 `{"schema_version":1,"collider_set":{...},"queries":[{"collider_id":"shoe_liner","point_m":[0,0.02,0]}]}`，`collider_set` 使用上述 Rust V1 的 serde 表示。省略 queries 可仅验证。stdout 只输出一个完整版本化 JSON，含原输入字节 SHA256、collider 元数据及逐点 authored_surface / 单独 SDF estimate；未知或无效输入拒绝且无 stdout。8 MiB 输入、64 碰撞物、4096 查询、15 万顶点/10 万三角面、500 万点面预算限制。未写任何文件或修改原输入。

下一步由宿主向同一版本化契约传递作者指定边界。#244/#245 的几何求解和动态重放独立审计，不以输入契约作为安全证明。
