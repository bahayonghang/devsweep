# 优化目录与维护

优化页列出一组固定的 Windows 维护任务。请先以标准用户运行。桌面端会标明哪些任务需要管理员权限，并说明任务无法执行的原因。

目录共 20 项，每项都有固定标识：

- **在此运行**：7 项任务可以勾选。例如，`dns.flush` 会运行 System32 下的 `ipconfig.exe /flushdns`，最长 10 秒。
- **打开 Windows 设置**：`settings.storage_recommendations`、`settings.search` 与 `settings.energy_recommendations` 需要单独审阅。确认后只打开对应的设置页，是否更改由你决定。
- **仅指引**：8 项只提供操作说明，不能执行。展开“指引与系统设置”即可查看说明或审阅设置入口。
- **只读**：磁盘健康和本机 Windows 更新状态都不能加入批次。

存储与搜索设置行需要 Windows 内部版本 22000 或更高；能源建议需要 22624 或更高。DevSweep 使用核心的类型化内部版本查询（`RtlGetVersion`）。若查询失败，设置行不可用；DevSweep 不会猜测版本。

Optimize 与 Clean 使用同一条授权链：列出目录、为一项精确操作保存计划、预览取得实时摘要，然后 `--confirm`。指引项不能进入计划。目录列表文档不是可运行计划。

```powershell
devsweep optimize list --format json --output optimize-list.json
devsweep optimize plan --operation dns.flush --output dns-plan.json
devsweep optimize preview --plan dns-plan.json
```

运行必须同时提供已保存计划、该次预览的实时 `sha256:` 摘要和 `--confirm`。用 `--help` 核对契约；不要把 `optimize run` 当作文档检查命令：

```powershell
devsweep optimize run --help
devsweep optimize run --plan dns-plan.json --preview-digest sha256:DIGEST --confirm
```

派发前取消、失败、超时以及派发后未知是不同的终态。恢复只读取优化审计日志，不会再次派发。日志只写入 `%LOCALAPPDATA%\DevSweep\audit\v1\optimize.jsonl`。不会使用或导入遗留的 `%APPDATA%\devsweep\audit.jsonl`。

桌面端默认不勾选任务。按希望执行的顺序勾选后，点击“审阅计划”。确认前请核对每项的影响、前置条件和实时摘要。用上下方向键或 Page Up、Page Down 翻阅证据。点击“返回列表”会保留勾选，改选后需要重新审阅。

“失效的启动项”显示“就绪”时，确认按钮会用警示色提示移除风险，批量执行时也一样。DevSweep 会先备份再移除，不会自动恢复。如果该项已跳过，就不会触发这条警示。

“当前项结束后停止”可以阻止后续任务启动，不会撤销已开始的任务。回执按原顺序显示每项结果和已有的审计标识。只有执行成功的维护任务才计入成功数。若派发后结果未知，请先核对审计记录再重试。

## 本机 Windows 更新状态

运行 `devsweep optimize updates` 或在桌面 Optimize 中点击“查看本机 Windows 更新状态”。数量包括本机缓存中尚未安装且可见的更新。DevSweep 先确认本地目录和 Windows Update Agent 的上次成功搜索记录；随后关闭联网搜索及代理自动升级。只有完整成功且无警告的搜索才报告数量，包括零。缺少本机数据、访问被拒绝、平台不支持和结果不完整各有原因码。目录项 `maintenance.windows_updates` 为只读。

待重启状态分别读取组件维护、Windows Update 和延迟文件重命名指示。JSON 保留每项读取结果。一项肯定证据即可确认待重启，三项均完整且为否才能报告无需重启。

[Offline search](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-uamg/86ef745a-c8bd-4285-9859-9467b9677bb0) · [Last successful search](https://learn.microsoft.com/en-us/windows/win32/wua_sdk/iautomaticupdatesresults-properties) · [Pending restart checks](https://learn.microsoft.com/mem/configmgr/core/servers/deploy/install/list-of-prerequisite-checks) · [Pending file operations](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexa)
