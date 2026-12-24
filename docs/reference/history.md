# History

History is inspect-only. It never retries or replays an action.

## Stores

The reader opens only the fixed V1 journals from the shared
application-data resolver:

- `%LOCALAPPDATA%\DevSweep\audit\v1\clean.jsonl`
- `%LOCALAPPDATA%\DevSweep\audit\v1\software.jsonl`
- `%LOCALAPPDATA%\DevSweep\audit\v1\software-support.jsonl`
- `%LOCALAPPDATA%\DevSweep\audit\v1\optimize.jsonl`
- `%LOCALAPPDATA%\DevSweep\audit\v1\status.jsonl`

It does not walk directories, probe legacy paths, open `--audit-log` files, or
read the legacy default `%APPDATA%\devsweep\audit.jsonl`. Those files stay
untouched.

## Desktop History

The most recent 20 session receipts are separate from up to 20 recent audit
summaries. Recorded codes are evidence, not a complete inventory of a batch.
A start without a terminal result leaves the outcome unknown. Use **Refresh**
to reread the stores. A failed read is different from an empty store. If only
some records are readable, check the affected domain and reason code.

Analyze node IDs apply to one scan. After switching scan roots or rescanning,
look under **This session** for the original scan root, operation ID and
Recycle Bin result, even if the result arrived after the switch.

Cumulative figures cover estimated bytes moved by Clean, verified software
removals and completed maintenance actions. Unknown sizes are counted
separately. **At least** marks a lower bound. Moving an item to the Recycle
Bin does not release disk space. Status events have no cumulative count here.

## Redaction

Command, argv, program, and path fields are rejected at the DTO boundary.
Protection-mutation records contain a SHA-256 identity, never a raw path.
Unknown schema versions are shown as unsupported and are not executed.

CLI: `history list` and `history show --operation-id <ID>`.

## 历史（简体中文）

历史仅供查看，不能重试或重放。只读取上面列出的固定 V1 审计文件，不扫描遗留文件。
输出会遮盖命令、参数和路径；保护变更记录不含原始路径。

桌面端将最近 20 次会话回执和最多 20 条近期审计摘要分开显示。摘要中的状态码不代表完整逐项清单。
只有开始记录、没有终态时，结果未知。读取失败不等于没有记录；部分可读时请核对相应域和原因码，排除问题后选择**刷新**。

分析页的节点编号只在当次扫描中有效。切换扫描目录或重新扫描后，即使结果稍后才返回，也可在**本次会话**中查看原扫描根目录、操作编号和回收站操作结果。

累计值包括清理移入回收站的估算字节数、已核实的软件卸载数和已完成的维护操作数。
大小未知的记录单独计数，“至少”表示下限。移入回收站不等于释放磁盘空间。状态事件不在此累计。
