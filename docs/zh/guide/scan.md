# 扫描

`clean scan` 先显示请求范围、实际覆盖、各类动作的目标数、容量估算和未覆盖的原因，再列出全部目标及其 ID。部分扫描没有发现目标时，请先核对缺口再扫描。完整扫描没有发现目标时，无需创建计划。若只有“仅检查”项，则没有可选目标。用 `--format json` 保存结构化观察结果。

```powershell
devsweep clean scan --root PATH --scope <projects|global|all>
```

`--root` 可重复。默认根目录是 `.`，默认范围是 `all`。

## 保存项目根目录

运行 `devsweep clean roots list` 可查看每个目录是否存在、是否可读、是否为重解析点，以及已保存根目录尚未覆盖的常见项目目录。用
`devsweep clean roots add --path PATH --confirm` 添加绝对路径，用
`devsweep clean roots remove --path PATH --confirm` 移除。失效的路径也可逐个移除。

`devsweep clean scan --saved-roots --scope projects` 使用与桌面共享的列表。列表为空时，项目扫描退出 2。目录消失或被替换成联接点时，扫描会为该根记录失败覆盖。同时传入显式 `--root` 和 `--saved-roots` 会退出 2。省略两者时仍扫描当前目录。

## 选择范围

```powershell
# 扫描仓库根目录下的项目产物。
devsweep clean scan --root C:\code\my-project --scope projects

# 扫描受支持的全局提供方和缓存。
devsweep clean scan --root . --scope global

# 同时扫描两者。
devsweep clean scan --root C:\code\my-project --scope all
```

`--scope projects` 会考虑 `target/`、`node_modules`、虚拟环境和受支持工具缓存等
项目级产物。`--scope global` 会考虑受支持的包管理器提供方和仅检查位置。当前目录见
[规则参考](/zh/reference/rules)。

在 Windows 上，清理会检查拟移入回收站的每个项目目录。任一文件被占用时，该行显示进程名称和 PID。
遇到重解析点、无法检查的文件或目录，或者超过每个产物 256 个条目、5 秒的上限，整个产物仅供查看。
同一根目录下的其他产物仍可单独审阅。预览时和每项移动前都会重新检查。Linux 和 macOS 仍支持显式选择项目产物，沿用各自原有的清理行为。

Windows 全局扫描还会检查受支持默认位置中的 Chrome、Edge、Firefox、Brave、Vivaldi、Opera、Opera GX、VS Code、Cursor
缓存，以及当前用户临时目录内符合条件的独立旧条目。新增候选项默认不勾选。应用正在
使用缓存或无法确认归属时，会显示不可清理的原因；浏览器档案数据、编辑器状态和整个
临时目录不属于清理目标。此范围不代表支持任意自定义应用数据目录。

## 选择桌面端文件夹

在“清理”页按 Tab 进入“扫描范围”。下划线表示当前选择，描边表示键盘焦点。
按左右方向键移动焦点，到两端后可绕回；按 Enter 或空格选中。移动焦点和选中范围
都不会自动扫描。按 Alt+左方向键或 Alt+右方向键仍可切换模式。

“项目产物”和“全部”至少需要一个文件夹。可跨磁盘选择已有文件夹，也可使用建议的
文件夹。桌面端会记住经过验证的选择，并在扫描前显示，不会默认使用应用启动目录。
“全部”默认只扫描项目。无论在“全部”中加入全局缓存，还是单独选“全局缓存”，
每次扫描前都需要确认。

重复选择会去重。如果上级目录仍被选中，移除某个子目录的选择并不会把它排除在扫描
范围外。清理路径的保护需通过[保护](/zh/guide/protection)单独设置。设置无法保存时，
界面会说明经过验证的选择仅在本次会话有效。桌面端选择不会改变 CLI 的 `--root` 默认值。

## 保存 JSON 以供复核

使用 `--format json` 和只创建新文件的 `--output`。不会覆盖已有路径；`-` 不是文件哨兵。

```powershell
devsweep clean scan --root . --scope all --format json --output observation.json
```

机器文档是 V1 信封 `{schema_version,command,outcome,data,warnings,error}`。
`data` 是扫描报告：带嵌入不可信计划、健康完整性、诊断，以及已验证、部分下界和
未知大小目标独立汇总的版本化观察结果。

该文件适合作为 [`clean plan`](/zh/guide/clean) 的 `--observation`。它**不是**
可运行计划。不要把它传给 `clean preview` 或 `clean execute`。

## 离线审阅已保存的报告

先看前 100 行，再按项目筛选并翻页。请使用报告中显示的**项目根目录**，不要填缓存目录或只填末级目录名。

```powershell
devsweep clean review --observation observation.json
devsweep clean review --observation observation.json --project C:\code\app --limit 25
devsweep clean review --observation observation.json --project C:\code\app --offset 25 --limit 25
```

即使项目已移走或离线也能审阅。命令不检查现场路径，不调用提供方，也不修改报告。先比较整份报告与匹配结果的汇总，再看当前页。`--offset` 跳过的是匹配行。即使没有匹配项，部分报告仍退出 5。脚本可用 `--format json` 读取[审阅页](/zh/reference/plan-and-report#离线审阅页)。

## 重新估算单个目标

如果某个目标的大小估算不完整，请从报告中复制它的完整 ID。指定一个根目录，范围选
`projects` 或 `all`。DevSweep 会重新扫描所选范围，选 `all` 时也会检查全局缓存提供方。
只有与该 ID 匹配的目标会加大预算再测一次：

```powershell
devsweep clean scan --root C:\code --scope projects --rescan-target "python.__pycache__:C:/code/app/__pycache__"
```

本次扫描必须找到该 ID 及可测量的路径，不能只传入旧路径。人读和 JSON 报告都会按新估算值
更新排名和总计。复测不会自动勾选目标，也不会让“仅检查”目标变为可清理。其他未完成的
观察仍会保留在报告中。

## 保守地解读结果

部分下界不是精确大小。诊断会说明跳过、取消或不完整的工作。在把目标选入新计划前，
应先解决这些不确定性。

覆盖记录会列出已检查的根目录或提供方，并区分结果为空、工具缺失、配置不受支持、
应用占用、失败、超时和受预算限制的未完成扫描。某个根目录失败不会抹去其他目录的
有效结果。CLI 对部分结果使用部分完成状态及对应退出码；覆盖检查失败时，零目标
不代表所选位置无需清理。旧观察文件若没有覆盖记录，需要重新扫描才能获得这些信息。

桌面复核中的“重新检查大小”会以更高的计量预算检查已有目标，并使旧预览失效。
它不会将“仅检查”目标升级为可执行目标。“分析文件夹”会打开独立的只读分析流程。
结果表格采用分页显示，搜索和选择仍覆盖完整报告。

Windows 全局扫描覆盖[已核验的启动器与着色器缓存目录](/zh/reference/rules#windows-游戏启动器和着色器缓存)。这些规则仅覆盖列出的驱动布局，并保留游戏库和浏览器着色器目录。

## 桌面端实时预览

桌面工作台会在扫描期间显示不确定进度的阶段进度条，并持续展示已发现的目标。此时的
条目按项目与全局范围分类，只是不完整、只读的观察结果，不能被选择或送入预览。
只有完整扫描报告生成后，选择与清理复核才会启用。扫描被取消或失败时，最新预览会
作为部分证据保留，但不会获得清理权限。
重新扫描停止后，可选择“Return to previous report”返回上一份完整报告，并恢复其默认
复核选择；该操作不会把预览条目提升为清理目标。
