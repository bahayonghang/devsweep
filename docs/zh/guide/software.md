# 软件清单与卸载

`devsweep software inventory --search "studio microsoft"` 会在名称、发布者、版本、
条目 ID 和来源中逐词查找，所有词都命中才显示，顺序不限。桌面搜索使用同一组字段，
`*`、`?`、`[` 等字符按字面匹配。已确认声明外部内容的 Windows 包从卸载列表隐藏，
来源诊断用 `sparse_msix_external_content` 记录数量。清单无法核实时，条目仅可审阅。
[Microsoft 软件包清单属性](https://learn.microsoft.com/en-us/uwp/schemas/appxpackage/uapmanifestschema/element-uap10-allowexternalcontent)

软件模式在不把显示名称、发布者文本、注册表卸载字符串或安装路径提升为清理权限的前提下，收集已安装软件证据。请以标准用户运行；此流程不会请求管理员权限。

CLI 和桌面可审阅状态正常的当前用户 MSIX、已核验的非托管当前用户 MSI，以及符合条件的 Steam 游戏。普通 ARP 条目交给 Windows 设置处理。计算机范围或受管理的 MSI 需要手动管理。每一行都会明确标注“报告估计”“实测安装位置”“部分下限”或“未知”大小。由于 V1 没有受支持的精确来源，最近使用时间始终显示为未知。

Software 与 Clean 使用同一条授权链：

保存清单 → 精确选择 → 保存**新**计划 → 实时预览摘要 → `--confirm`。

清单 JSON 不是可运行计划。`software preview` 和 `software uninstall` 需要这份新计划文件。

```powershell
devsweep software inventory --source all --format json --output inventory.json
devsweep software plan --inventory inventory.json --select SOFTWARE_ID --output software-plan.json
devsweep software preview --plan software-plan.json
```

从 V1 清单信封中的 `data.entries[].id` 读取 `SOFTWARE_ID`。选择符合条件的当前用户条目。每份 MSI 计划可选择一个符合条件的产品。Steam 游戏在审阅中显示“交给 Steam”，请在 Steam 中确认卸载。DevSweep 每 2 秒检查同一 Windows 登记，最长 10 分钟。在 Steam 中取消后，结果为仍已安装；登记无法读取或发生冲突时，结果为未知。Steam 卸载结果不会授予移动游戏目录的权限。

卸载不可逆。DevSweep 无法还原或重新安装已移除的软件。清单中的大小是证据，不代表卸载后必然释放同等容量。用 `--help` 核对契约；不要把 uninstall 当作首次运行或文档检查命令：

```powershell
devsweep software uninstall --help
devsweep software uninstall --plan software-plan.json --preview-digest sha256:DIGEST --confirm
```

每个精确标识只会得到一个封闭终态：已移除、需要重启、仍存在、失败或分派后未知；分派前取消单独记录。应用重启后会根据软件审计日志重新查询中断的分派，不会再次执行移除。日志只写入 `%LOCALAPPDATA%\DevSweep\audit\v1\software.jsonl`。不会使用或导入遗留的 `%APPDATA%\devsweep\audit.jsonl`。

Windows Installer 正忙时，MSI 卸载最多等待十分钟。命令行人类模式在标准错误流显示已等待时间，可按 Ctrl+C 或在桌面审阅中取消。JSON 标准输出只有一份结果文档。等待结束后会重新校验实时预览、登记和系统工具。超时、取消、无法判断状态或授权变化都会阻止派发。若实际派发后收到退出码 1618，记录为卸载失败，不重试。

在原生构建中验证卸载前，必须使用由用户确认的可丢弃 MSIX 目标。清单与预览是只读操作；不得随意选择已安装软件作为卸载测试目标。

## 在桌面端翻阅软件列表

**卸载**、**更新**和**启动项**分别保留搜索、排序、页码、焦点和选择。切换分区不会保留确认权限。刷新后找不到原条目时会说明原因。若原焦点行消失，焦点会移到附近的匹配项，但不会自动选中它。只有软件包、来源、已安装版本和目标版本都没变，更新才会保留勾选。多个软件包匹配同一标识时，只能查看，不能勾选。

来源或图标仍在加载时，可以先看文字行。切换分区再返回**卸载**时，已列出的应用仍在，其他来源会继续加载。图标缺失或无法读取时会显示首字母。来源不完整不代表应用不存在。屏幕阅读器可读取来源警告、失败详情、空列表和无匹配项提示。

遇到同名项，在**条目详情**里核对发布者、来源和软件包标识。宽窗在列表旁显示详情，窄窗在列表下方显示。卸载前的**相关目录**只能查看。更新时选择**审阅所选更新**，再通过单独标明操作名称的确认按钮提交。

用 `Page Up`、`Page Down` 翻页，每页最多 48 个匹配项。翻页不会取消已勾选的更新。筛选条件隐藏了哪些已选项，可先查看页码旁的数量，再清除筛选逐项核对。

## 审阅卸载残留目录

使用 `software leftovers scan --inventory FILE --select SOFTWARE_ID` 查看相关目录。只读行会说明保留原因，包括游戏存档、虚拟磁盘、Steam 游戏库以及目录检查不完整。只有 `candidates` 中的行可以进入移除计划。移入回收站还需要成功卸载凭据、实时预览及显式确认。
