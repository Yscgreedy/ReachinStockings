# CI 并行、缓存与变更观察

## 实际门禁

`cpu-asset-checks.yml` 将既有检查分配给四个独立 job：

| Job | 实际执行 |
| --- | --- |
| `docs-and-samples` | 四类冻结样本完整性、分类脚本单测与只读变更报告 |
| `python-qa` | OpenPBR 映射、Blender/Studio 对照和既有可移植光学与几何验收 |
| `rust-core-and-export` | 七个 CPU crate 测试、Release 回执、C/C++/Python ABI、GLB/Khronos 检查、四类袜样实跑 |
| `gpu-cpu-controls` | GPU crate 的 CPU 对照、WGSL 源与编译布局验证、光学参考和覆盖/分层回执 |

原有 `asset-tests` 状态只在四项均为 `success` 时通过；缺失、跳过、失败或取消均不能通过。Windows 三项实际作业（核心、静态回放、必需设备）与 `windows-studio-and-exports` 条件不变。CPU 与 Windows 可手动触发，仍执行全部作业。Blender 不新增手动触发，不改变受信安装路由或任何可安装插件验收。专用工作流的路径条件与触发事件保持原样，Markdown 也不在本轮例外跳过。

## 缓存与计时

CPU 的 pip/npm 缓存仅复用下载，仍重新创建虚拟环境并执行所有安装、版本检查和回执。Rust CPU lane 沿用原键，GPU CPU lane 使用独立键；Craft 优先复用 CPU 键但不自行写入缓存，Joint LOD 使用独立 Release 键、仅从主线 push 保存。缓存未命中时全部门禁仍执行。并行提高墙钟提速机会，也可能增加 runner 分钟数、冷编译或排队。用 Actions 上相同范围的冷/热实际运行分别记录墙钟、各 lane 耗时、缓存命中与展开门禁，不用作业拆分数量推算收益。

## 分类仅供观察

[`tools/ci_change_classifier.py`](../tools/ci_change_classifier.py) 输出 JSON，记录文本、工具、crate 与跨域输入的候选层级，**没有 workflow 输出供条件引用，不决定任何作业是否执行**。PR 对照实际测试合并的主线父提交与合并结果，验证两个有序父提交；push 对照事件的前后提交。Git 以 NUL 分隔原始路径并关闭重命名折叠，移动会同时记录源、目标。缺失或异常 SHA、不可证实的合并、空差异、Git 异常或未识别输入报告保守全量；部分已知跨语言输入也直接报告全量。Cargo 的依赖关系不证明工具、冻结数据、文档契约与宿主之间的完整依赖闭包。

本地复查：

```sh
python3 -m unittest discover -s tools -p test_ci_change_classifier.py -v
python3 tools/check_hosiery_samples.py
python3 tools/check_openpbr_mapping_catalog.py
```
