# Clean 工作台

Clean 使用冻结的授权链：

保存观察结果 → 精确选择 → 保存**新**计划 → 实时预览摘要 → `--confirm` → 执行 → Clean V1 审计。

观察 JSON 不是可运行计划。`clean preview` 和 `clean execute` 需要这份新计划文件。

```powershell
devsweep clean scan --root . --scope all --format json --output observation.json
devsweep clean review --observation observation.json
devsweep clean plan --observation observation.json --select TARGET_ID --output plan.json
devsweep clean preview --plan plan.json
```

从[离线审阅页](/zh/guide/scan#离线审阅已保存的报告)或扫描信封的 `data.plan.targets[].id` 复制 `TARGET_ID`。`clean plan` 读取原扫描文件，不接受审阅页。仅在取得实时摘要后再
执行。使用前用 `--help` 核对契约：

```powershell
devsweep clean execute --help
devsweep clean execute --plan plan.json --preview-digest sha256:DIGEST --confirm
```

没有 `--execute` 参数。

## 安全

- 扫描完成前结果不可选。
- 预览只核对已选目标，不会执行清理命令或将目标移入回收站。确认前，逐项检查 ID、完整路径、规则、风险和操作。
- 执行必须同时提供已保存计划、该次预览的 `sha256:` 摘要和 `--confirm`。
- 永久删除保持关闭。Docker 不在范围内。Cargo home 仅为检查。
- 命令清理保持 program 与 argv 分离。没有 `--audit-log` 参数。

## 容量

同一项目中，清理动作相同的重复路径会合并证据。父目录已计入容量时，不再重复计算其中的子目录。不同目录下的同名缓存仍分别列出。如果扫描发现多个 Cargo 工作区共用目标目录，每个工作区都会列出该目录，但只能查看，不能选中清理。

预览同时列出已选目标的三类估算。例如，`已核实：100 B | 部分测量下界：50 B | 未知：1 项` 表示完整测量的目标占用 100 B，部分测量的目标至少占用 50 B，另有 1 项大小未知。这些数字不代表已释放的空间。移入回收站后，仍需清空回收站才能释放空间。

## 保护与规则

保护列表和规则嵌套在 Clean 下：

```powershell
devsweep clean protect list
devsweep clean protect add --path PATH --confirm
devsweep clean protect remove --path PATH --confirm
devsweep clean rules list
```

## 审计

执行只向 `%LOCALAPPDATA%\DevSweep\audit\v1\clean.jsonl` 追加经过脱敏的 Clean V1 记录。`record_kind` 只有 `execution_transition` 和 `protection_mutation`。记录不含 argv、命令字符串、原始路径、计划载荷或本地化文本。未知版本和损坏字节会被保留并失败关闭。已移除的 `--audit-log` 路径和 `%APPDATA%\devsweep\audit.jsonl` 不会被发现或改写。

## 选择桌面扫描范围

打开**清理**，选择**项目产物**或**全部**。如果列表为空，先点**选择文件夹**。
核对路径后再点**扫描**。选择、更换、移除文件夹或取消选择都不会开始扫描，
桌面也不会默认扫描当前目录。移除只会改变扫描列表，不会删除文件。
如果列表里还有上级目录，它仍会覆盖这个子目录。

桌面与 `devsweep clean roots list` 共用已保存的文件夹。目录不可用时，可以重新连接、
更换或移除。若修改无法保存，页面会提示仅在本次会话生效，下次启动仍使用已保存的列表。

**全部**默认只扫描项目。要同时扫描全局缓存，请点**包含全局缓存**并确认。
单选**全局缓存**也需要确认。授权仅对本次扫描有效，重新扫描**全部**时仍只扫描项目。
两者都不含**下载目录**。AI 工具单独打开，不属于这四个扫描范围。

### 桌面端 AI 工具

桌面端不会改用个人配置目录。启动前，将 `DEVSWEEP_AI_REVIEW_HOME` 设为系统临时目录下
一个已存在的绝对目录，临时目录以下至少有一级目录名以 `devsweep-gpui-c11-` 开头。
请使用合成数据，不要用链接或个人配置副本。未设置或目录不符合条件时，页面会说明禁用扫描的原因。

选择提供者后扫描。“选择匹配项”和“取消匹配项”只影响当前分类中所有页面上符合条件的匹配项。
“查看全部已选”也会列出搜索隐藏的项目和其他分类的选择。“预览当前分类”会核对该分类下的
全部已选路径，包括筛选外的项目。确认前请核对路径和摘要。修改选择后必须重新预览。
生成恢复计划不会还原文件。

## 在桌面端翻阅清理清单和结果

每页最多显示 48 个匹配项。共 100 项时，末页显示 **97–100 / 100**。点“上一页”“下一页”或按 `Page Up`、`Page Down` 翻页。按 `Alt+↑`、`Alt+↓` 逐行移动，遇到页边界会自动翻页。按 `Alt+Home`、`Alt+End` 跳到首项或末项。

点“按项目”可对照项目根目录，点“按类别”可整组勾选。把焦点移到任一行，就能查看完整路径、规则、风险和重建代价。不能勾选的目标也能查看。地图只统计匹配项，项目和类别小计按完整报告统计。

项目按独占容量排序。共享容量和归属不明的容量在整份报告中各列一次。嵌套目录不重复计量。父目录测量不完整或与子目录冲突时，取父目录测量值与互不重叠的子目录合计值中较大的一项作为下界。

翻页或按 `F7` 排序不会改变勾选。“全选匹配项”和“取消匹配项”会跨页修改匹配的可选项，保留筛选外的勾选。底栏显示已选总数和筛选外的已选数。点“全部已选”可逐项核对，点“返回列表”恢复原来的筛选条件。

预览时，应用会在后台检查路径，随后显示全部已选目标和实时摘要。改选、修改保护或忽略设置后，需要重新预览。只有点“确认移入回收站”才会请求移动。结果逐项列出，移动大小是估算值，不代表已释放空间。取消操作或审计写入出错时，历史记录可能少于本次报告。

## 下载目录的安全边界（C5）

在桌面清理页选择“下载目录”并点“审阅安装包”，或运行 `devsweep clean scan --scope downloads`。仅将符合 14 天、MSI 内容与空闲检查的直接子文件列为候选，初始未选。移入回收站须显式选择、预览并确认。下载目录本身、子目录、其他个人文件和清空回收站都在此能力之外。
