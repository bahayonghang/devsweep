# 盘点

磁盘容量观察使用 `analyze scan`。旧的根命令 `inventory` 会被拒绝（退出码 2）。
该命令不会创建清理目标，输出也不能作为计划传给 `clean`。

```powershell
devsweep analyze scan --root PATH
```

需要供其他工具读取的报告时，使用 `--format json` 和可选的只创建新文件的
`--output`：

```powershell
devsweep analyze scan --root C:\code --format json --output analyze.json
```

`analyze largest` 和 `analyze compare` 都能读取保存的 JSON 报告，也能直接读取
报告中 `data` 对应的快照。如果快照字段或报告的 `command`、`schema_version`、
`data` 重复出现，程序会返回 `invalid_snapshot`，不会自行选择其中一个值。
请重新导出报告，不要手动修改。

已安装软件清单是另一个模式：[`software inventory`](/zh/guide/software)。

## 报告含义

Analyze 会遍历一个根目录，并输出带节点、已计入大小和警告的版本化快照。大小可能是
已验证值、部分下界或未知值；不能把下界当作精确容量数字。该文档没有清理意图，也
没有可执行操作。

需要按照 DevSweep 清理规则发现候选项时使用[扫描](/zh/guide/scan)
（`clean scan`）。目标仅是观察容量时使用 Analyze。

## 桌面端：预览移到回收站

在分析页勾选项目，点**预览移到回收站**，也可以在文件行按 Enter。
未勾选时，在文件行按 Enter 会选中该文件；在目录行按 Enter 会打开目录。
单纯移动焦点不改变勾选。

后台复核期间可以继续浏览。请先核对允许移动的编号和逐项拒绝原因，再用单独的确认按钮提交。
全部拒绝时无法提交。在行上按 Enter 不会确认。改选、更换快照、离开复核或等待 30 分钟后，需重新预览。

确认时会再次检查路径和清理规则归属，只有通过复核的项目才会移到回收站。
取消不能撤销已发出的移动请求。请等结果返回后再退出。若结果未知，请先检查回收站并重新扫描，再决定是否重试。
