# Clean 工作台

Clean 使用冻结的授权链：

保存观察结果 → 精确选择 → 保存**新**计划 → 实时预览摘要 → `--confirm` → 执行 → Clean V1 审计。

观察 JSON 不是可运行计划。`clean preview` 和 `clean execute` 需要这份新计划文件。

```powershell
devsweep clean scan --root . --scope all --format json --output observation.json
devsweep clean plan --observation observation.json --select TARGET_ID --output plan.json
devsweep clean preview --plan plan.json
```

从观察信封中的 `data.plan.targets[].id` 读取 `TARGET_ID`。仅在取得实时摘要后再
执行。使用前用 `--help` 核对契约：

```powershell
devsweep clean execute --help
devsweep clean execute --plan plan.json --preview-digest sha256:DIGEST --confirm
```

没有 `--execute` 参数。

## 安全

- 扫描完成前结果不可选。
- 预览始终是演练，不会运行命令或移入回收站。
- 执行必须同时提供已保存计划、该次预览的 `sha256:` 摘要和 `--confirm`。
- 永久删除保持关闭。Docker 不在范围内。Cargo home 仅为检查。
- 命令清理保持 program 与 argv 分离。没有 `--audit-log` 参数。

## 容量

容量标签区分已验证、部分下限和未知证据。不完整合计不会显示为精确值。回收站成功表示目标已移入回收站；清空回收站后容量才会可用。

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

## 下载目录的安全边界（C5）

在桌面清理页选择“下载目录”并点“审阅安装包”，或运行 `devsweep clean scan --scope downloads`。仅将符合 14 天、MSI 内容与空闲检查的直接子文件列为候选，初始未选。移入回收站须显式选择、预览并确认。下载目录本身、子目录、其他个人文件和清空回收站都在此能力之外。
