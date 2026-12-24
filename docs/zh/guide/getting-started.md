# 快速开始

DevSweep 是一个用于规划和执行开发工作区清理的 Rust 命令行程序。它以可复核的
计划为中心，而不是隐式删除文件。

## Shell 补全

用已安装的 CLI 生成补全脚本。切换 DevSweep 版本后重新生成一次。

| Shell | 安装到当前用户 |
| --- | --- |
| PowerShell | 运行 `devsweep completion powershell > "$HOME/devsweep-completion.ps1"`，将 `. "$HOME/devsweep-completion.ps1"` 加入 PowerShell 配置文件（`$PROFILE`）。 |
| Bash | 运行 `devsweep completion bash > ~/.devsweep-completion.bash`，将 `source ~/.devsweep-completion.bash` 加入 `~/.bashrc`。 |
| Zsh | 创建 `~/.zfunc`，运行 `devsweep completion zsh > ~/.zfunc/_devsweep`。在 `~/.zshrc` 的 `autoload -Uz compinit && compinit` 前加入 `fpath=(~/.zfunc $fpath)`。 |
| Fish | 运行 `mkdir -p ~/.config/fish/completions`，再运行 `devsweep completion fish > ~/.config/fish/completions/devsweep.fish`。使用自定义配置目录时，写入该目录下的 `completions/`。 |

打开新终端，输入 `devsweep ` 并按 Tab 检查补全项。

## 前置条件

- 从本仓库构建需要 Rust 1.88.0 或更高版本。
- 仅在启动或构建本文档站点时需要 Node.js。

本仓库同时包含主程序和一个名为 `process_fixture` 的测试二进制目标。因此使用
`cargo run` 时必须显式选择 `devsweep`。

## 构建并查看命令

```powershell
just build
cargo run --locked --bin devsweep -- --help
```

已交付的根命令是 `clean`、`software`、`optimize`、`analyze`、`status`、`completion` 和
`history`。没有根级 `tui`、`scan`、`inventory`、`protect` 或 `rules` 命令。
参数详情见[命令行参考](/zh/reference/cli)。若仍记得旧调用，请看带标注的
[CLI 迁移表](/guide/cli-migration)；那不是现行教程。

## 创建第一个计划

先扫描并保存观察结果，再按精确目标 ID 写出一份**新**计划：

```powershell
cargo run --locked --bin devsweep -- clean scan --root . --scope all --format json --output observation.json
cargo run --locked --bin devsweep -- clean review --observation observation.json
```

从审阅结果或扫描信封的 `data.plan.targets[].id` 复制可选目标的完整 ID，替换下方的 `TARGET_ID`，仍使用原扫描文件：

```powershell
cargo run --locked --bin devsweep -- clean plan --observation observation.json --select TARGET_ID --output plan.json
```

观察文件是扫描报告（通常包在机器信封里）。它**不是**可执行计划。
`clean preview` 和 `clean execute` 需要这份新计划文件。在编辑或复用前，请阅读
[计划与报告](/zh/reference/plan-and-report)。

## 先预览再执行

预览就是演练。它会计算实时 `sha256:` 摘要，且不会执行清理：

```powershell
cargo run --locked --bin devsweep -- clean preview --plan plan.json
```

仅在该实时摘要与 `--confirm` 同时具备时才执行。用 `--help` 核对契约；不要把
execute 当作首次运行命令：

```powershell
cargo run --locked --bin devsweep -- clean execute --help
```

```powershell
cargo run --locked --bin devsweep -- clean execute --plan plan.json --preview-digest sha256:DIGEST --confirm
```

没有 `--execute` 参数，也没有 `--audit-log` 路径。永久删除、Docker 清理和
Cargo home 清理保持关闭。

## 打开交互界面

终端界面是在交互式 stdin/stdout TTY 上直接运行 `devsweep`：

```powershell
cargo run --locked --bin devsweep
```

`devsweep tui` 会被拒绝（退出码 2）。`just dev` 目前仍会传入 `tui`；该配方属于
后续 release-contract 修复，不是现行教程。

```powershell
just docs
```

`just docs` 启动本文档站点；若尚未安装文档依赖，请先运行 `npm ci`。

```powershell
just gpui-dev
```

`just gpui-dev` 从仓库根目录启动 GPUI 桌面窗口。

最小窗口也会显示五个模式的名称。用 Alt+左方向键或 Alt+右方向键切换模式，
F10 打开菜单，Tab 或 Shift+Tab 移动焦点。Enter 或空格激活当前控件。
在[清理](./clean.md)中，先选择文件夹，再扫描项目。

预览后，先核对目标，再点击写明操作的确认按钮，例如「确认移入回收站」。
也可以按 Tab 将焦点移到该按钮，再按 Enter 或空格，或用读屏软件激活按钮。
在搜索框或列表行按 Enter 不会提交更改。更改选择后，请重新预览。

操作执行期间，请等结果显示后再关闭窗口或从托盘退出。取消不会撤销已开始的操作。
没有正在执行的更改时，关闭窗口默认退出应用。如果已选择保留在托盘，且托盘可用，
关闭窗口只会隐藏主窗。

**状态**页与托盘面板共用一次采样。点**暂停**后，主窗的读数和趋势保持不变，
最小化再还原也不会自动继续。托盘面板打开时仍会更新，只保留托盘图标不会继续采样。
如果采样意外中断，请打开**状态**页，点**继续**。

比较读数前，先看采样时间和采样窗口。趋势峰值取自最近最多 60 个样本，缺失或过时的读数会留空。
系统 CPU 按全部逻辑核心计算，单个进程占满两个逻辑核心则显示 200%。
连续采样超过单核的 80% 且持续至少 12 秒，才会标记高占用。
系统进程数、本次采样数和搜索结果数可能不同。遇到同名进程，请在单独的复核栏核对 PID 和创建时间。
从托盘点**保持唤醒**也要先复核。

如果读取任务未能启动或意外中断，可以在当前页面重试。在“软件”页点**刷新**即可。
图标加载失败不影响查看列表。读取超过 30 分钟后，桌面端会请求取消，并等待任务停止。

对更改操作来说，“仍在等待”不代表已取消。任务结束前不能重复执行，DevSweep 也不会自动重试。
如果显示“派发后结果未知”，请先核对历史记录和相关文件或应用的实际状态，再决定是否重新复核。

如果在更新软件时切换了页面，可以到**历史记录**查看每个软件包的结果。
“本次会话”保留最近 20 次操作的回执，整批更新算一次。这些回执不是持久化审计记录。

## 保存偏好并核对结果

在**设置**中调整外观、文字、动效和关闭窗口后的驻留行为。Windows 高对比度优先。
已保存的字体缺失时，应用会使用默认字体，保留原字体名称。动效偏好不会改变静态页面。
打开**选择字体**后，焦点移到搜索框。按 **Esc** 收起列表，焦点回到**选择字体**。

选择**保存**后仍可继续编辑或切换页面。要保存之后的修改，请再次选择**保存**。
如果写入失败，请查看未保存的字段和存储错误，排除问题后选择**重试保存**。
已写入的字段不需要重新提交。

**设置 → 环境诊断**与 `devsweep doctor` 使用同一份本机报告。
**复制报告**保留屏幕上的检查结果，区分路径缺失、权限被拒和权限无法核实。
进入诊断页时，焦点在**返回**按钮上。按 **Tab** 可依次访问**复制报告**和各项检查。
按 **Esc** 后，焦点回到设置中的**环境诊断**按钮。

按 **F10** 打开菜单，选择**保护**、**规则**或**历史**。各页分别记住搜索词和滚动位置。
用 **Tab** 或 **Shift+Tab** 可查看完整路径和说明。历史读取失败后可选择**刷新**。
部分记录和累计下限只代表已读到的证据。缺少终态不能认定操作成功，历史记录也不能授权新操作。
