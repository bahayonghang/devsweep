# Windows 上的 AI 工具旧版本

实机截图对应 `28b7b0aa080337929388b8273f0b95e7756e1e72`，核心实现始于 `abb6f5000b31abb44f2e4d11df3ba96c77aa3b6a`。测试系统为 Windows x64，原生 GPUI 客户区为 1225 × 1000 像素，显示缩放 125%。

## 安装布局与活动版本

- GitHub 文档将 Windows 包缓存放在 `%LOCALAPPDATA%\copilot`，并区分配置目录与包缓存覆盖路径。将 GitHub 官方 npm 发行包 `@github/copilot-win32-x64@1.0.117` 解到临时目录，校验 registry 包摘要，验证 Authenticode 签名后，仅在重定向的用户目录和缓存中执行 `copilot.exe --version`。得到版本 1.0.117 和 `pkg/win32-x64/1.0.117`。发行版自带的 `sea-loader.js` 先处理显式 `COPILOT_CLI_DIST_DIR`，也可选择与架构匹配的较新缓存。扫描保留活动与较新版本；另一架构的目录留在原处。独立夹具复核了 GitHub 签名、PE 机器类型、产品版本、包清单、`.extraction-complete` 和入口文件。[GitHub 配置目录](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-config-dir-reference) · [发布包元数据](https://registry.npmjs.org/@github%2fcopilot-win32-x64/1.0.117)
- Cursor 官方 Windows 安装器把发行包放在 `%LOCALAPPDATA%\cursor-agent\versions`。已核对本机 2026.11.22-e9042b2 的 `cursor-agent`、`agent` 两组 CMD/PowerShell 启动器，以及安装器的暂存提升脚本。PowerShell 启动器按年月日排序；最新日期有多个匹配目录时，扫描保留所有版本。已识别的直接版本固定脚本要求两个别名一致。发现 `.new`、`.previous`、待提升启动器或锁时，整个提供方不产生候选。[Cursor CLI 安装文档](https://cursor.com/docs/cli/installation) · [官方 Windows 安装脚本](https://cursor.com/install?win32=true)
- 完整 Copilot 发行目录有 287 个条目，本机 Cursor 发行目录只读计数为 418。每个版本最多检查 512 条路径；同一提供方观察共享三分钟。以完整 Copilot 发行内容作为旧版本、合成的新包作为活动版本，实机约 72 秒取得完整空闲证据。15 秒与 60 秒试验均因证据不完整而保留。Mole for Windows v0.25 的发布记录用于核对 AI 工具清理体验；DevSweep 的识别和授权独立实现。[Mole for Windows 发布记录](https://mole.fit/windows/releases)

## 原生交互

每组均打开独立非输入 Windows 桌面，挂载生产 Clean 页面与 AI 子视图。点击「AI 工具」、切换提供方、扫描独立临时主目录、勾选一个旧版本并点击「预览摘要」。两条旧版本可选，当前版本仅可检查。截图中的确认按钮对应一个目标，桌面验收到预览为止。

| 界面 | 提供方和状态 |
| --- | --- |
| [英文浅色](en-light-copilot.png) | GitHub Copilot CLI，选择 1.0.105，保留活动 1.0.117，显示一个目标的实时摘要。 |
| [英文深色](en-dark-cursor.png) | Cursor Agent，选择 2026.10.12-abcd，保留 2026.11.22-e9042b2。 |
| [中文浅色](zh-light-copilot.png) | GitHub Copilot CLI，同一活动版本与选择，中文显示当前摘要。 |
| [中文深色](zh-dark-cursor.png) | Cursor Agent，旧版本已勾选，当前版本显示「仅检查」，摘要对应一个目标。 |

## 复核命令与边界

- `cargo test --locked -p devsweep-cli --test ai_tool_versions` 启动真正的 CLI，通过每个提供方扫描缺失的活动版本、有效版本、暂存和根目录联接。用保存计划重新预览，检查 Windows 规范化路径仍指向原包。补充提交 `04f8450a808ab82088cf95a668940f8f8b7e0568` 验证 x64 与 ARM64 夹具互不选中；带有 Copilot 使用中标记的旧版本受到保护。ARM64 使用目录夹具，实机处理器为 x64。
- `cargo test --locked -p devsweep-core --lib ai::tests::version_tests` 在 Win32 中关闭原文件和 section 句柄、单独保留映射视图，整包依旧受到保护。另验证扫描后占用、520 个子目录使窗口不完整、主目录独占、预览后启动器改指原候选，及健康兄弟通过恢复包和单独预览还原。第一项移动后才切换活动启动器时，第二项保留，部分结果仍列出第一项的移动和恢复包。
- 真实 CLI 分别运行中英文人类输出、两种语言环境下的 JSON、两种启动器切换，以及只有内存映射的旧版本。一次真实的 `clean ai execute` 将唯一命名的临时旧版本移入 Windows 回收站。恢复列表、恢复计划、单独预览和执行均通过；恢复字节与原夹具相同，并核实该夹具在回收站中已无遗留。
- 原生窗口可由桌面测试 `native_host_review_receipt` 打开，使用 `DEVSWEEP_NATIVE_HOST_RECEIPT=clean-versions:interactive:zh:dark`，语言可取 `en` 或 `zh`，主题可取 `light` 或 `dark`。将 `DEVSWEEP_AI_REVIEW_HOME` 指向临时目录中的独立 `devsweep-gpui-c11-*` 发行夹具。Copilot 场景另设 `COPILOT_CLI_DIST_DIR` 指向所选包，Cursor 场景使用复制到夹具中的官方启动器。
