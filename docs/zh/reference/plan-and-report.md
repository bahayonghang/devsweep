# 计划与报告

DevSweep 使用版本化 JSON 文档，使扫描结果可以先被复核，再写成一份**新**的保存
计划。观察 JSON 不是可执行权限。

## 扫描观察

`clean scan --format json` 输出 V1 机器信封：

- `schema_version`、`command`（`clean.scan`）、`outcome`、`warnings`、`error`；
- `data`：扫描报告。

扫描报告包含：

- `version`：扫描报告版本；
- `plan`：嵌入的不可信清理计划文档；
- `health`：完整性、诊断和汇总。

健康汇总区分已验证字节数、部分下界和未知目标数量。不完整的大小估算代表不确定性，
不能据此假设精确大小。

`clean plan` 和 `clean review` 的 `--observation` 可以读取完整信封，也可以单独读取报告对象。
信封必须包含上述六个字段。`outcome` 须与报告一致：扫描完整时为 `succeeded`，
部分完成时为 `partial`。`warnings` 是字符串数组，`error` 必须为 `null`。
扫描失败时，即使 `data` 中有报告，这两个命令也会拒绝该信封。
不要把信封或报告直接交给 `clean preview` 或 `clean execute`。

## 离线审阅页

`clean review --observation FILE --format json` 输出 V1 `clean.review` 信封。
`outcome` 为 `succeeded` 或 `partial`，表示整份报告的状态，不只看当前页。`data` 包含：

- `report` 和 `matched` 分别汇总所有目标和所有匹配项，翻页时不变。两者都给出总数 `count`、动作分类计数 `recycle`、`command`、`inspect_only` 和容量汇总 `totals`（`verified_bytes`、`partial_lower_bound_bytes`、`unknown_target_count`）。`report` 另含 `completeness`、`diagnostics` 和 `coverage`。覆盖记录为 `null` 表示缺少覆盖证据。
- `offset` 和 `limit` 表示请求的分页范围，`returned` 是 `rows` 的实际行数。每行列出完整 `id`、`scope`（项目项含 `root`）、已知的 `path`、`rule_id`、`risk`、`action`、`evidence` 和 `sizing_warnings`。动作类别为 `recycle`、`command` 或 `inspect_only`。
- 每行的 `size_confidence` 说明 `estimated_bytes` 的含义。`verified` 含实测零字节，`lower_bound` 是正数下界，`unknown` 的字节数为 `null`。

对于已知缓存目录（`known_cache_dir`），人读和 JSON 输出都只保留证据类型和路径。扫描报告中的 `source` 字段可能含有命令行，因此 `clean review` 会省略该字段，读取旧报告时也一样。

审阅页不含清理意图、命令行、默认选择或预览摘要，不能替代 `clean plan` 需要的扫描文件。

## 清理计划

`clean plan --observation FILE --select TARGET_ID --output FILE` 会写出一份新的
计划文件（不是信封）。计划使用版本 `2`，包含已选目标列表。每个目标记录 ID、范围、
生态、类别、路径、估算大小、大小完整性、最后修改时间、风险、可逆性、默认选择、
证据和清理意图。

证据可以标识 marker file、已知缓存目录、规则匹配或其他观察结果，从而说明
DevSweep 为何将该路径列为候选项。清理意图说明文档声称的、由规则定义的工作类别，
例如移入回收站的项目产物，或由注册表所有的提供方命令。验证会将该声明与内置规则
目录进行核对。

## 执行前验证

JSON 文档不是 shell 脚本。`clean preview` 和 `clean execute` 将保存的计划解码为
不可信输入，强制检查受支持版本和严格字段，随后逐一验证目标，并按注册规则重建
可执行操作。执行还需要匹配的实时预览摘要和 `--confirm`。程序在副作用发生前还会
再次进行实时授权检查。

该设计避免被修改的计划文件把 DevSweep 变成任意命令执行器。

## Analyze 报告不同

`analyze scan --format json` 输出只读磁盘快照。由于该文档没有清理计划，`clean`
不会把它当作观察结果或计划。使用 Analyze 了解容量，使用 `clean scan` 创建可复核
的清理观察。

桌面端的**文件夹**列表每页最多 48 项，可以翻阅当前目录下所有保留项。
**最大文件**从整个快照中筛选至少 100 MiB 的文件，最多列出前 100 项。
矩形树图从当前视图中选取最多 60 个有正数容量证据的节点，面积按这些节点的容量
合计计算，不代表可用空间或整盘容量。“至少”表示下界。零值、未知和未画项可在
列表中查看；不完整的快照可能根本没有保留某些路径。移动焦点、翻页或进入目录都
不会改动勾选。清理管辖的项目需要在清理中重新复核，不沿用勾选、计划或确认摘要。

`software inventory --format json` 同样不是 Clean 计划。软件选择使用
`software plan --inventory FILE --select SOFTWARE_ID --output FILE`。

## 保持文档最新

不要把旧 JSON 文件视为永久批准。目标集合、项目身份、诊断健康状态或大小估算改变
后，应重新扫描。v1 计划或把观察结果误当作计划的旧文件，必须由新的 `clean scan`
观察结果和新的 `clean plan` 输出替换。
