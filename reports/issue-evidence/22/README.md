# #22 Windows Installer 等待与取消

实施提交 `cca7312d49263e6ce6e7e5e4e58784b49b37d069`，分支 `codex/issue-22`，基线 `11df0f9fe716cdd291a5461323015484de849768`。

## Windows 原生审阅

在独立的非输入 Windows 桌面上，通过 `native_host_review_receipt` 启动生产 GPUI 审阅栏。每个窗口使用独立 Session，选中当前用户 MSI 测试产品，预览并确认。后台假执行器发送已等待 12 秒的事件，保持等待直到收到该 Session 的取消标志。未安装或卸载主机软件。

下列图片为 1075 × 425 像素的实际客户区。四次均目检了等待时间、十分钟上限、产品标识和取消按钮。截图后点击“关闭/取消剩余项目”，审阅栏退出等待状态，假执行器收到取消；原生测试核对派发前取消结果后正常退出。

| 语言 | 主题 | 原生截图 |
| --- | --- | --- |
| English | 浅色 | [en-light.png](en-light.png) |
| English | 深色 | [en-dark.png](en-dark.png) |
| 中文 | 浅色 | [zh-light.png](zh-light.png) |
| 中文 | 深色 | [zh-dark.png](zh-dark.png) |

## 派发与审计

| 验收项 | 操作和实际结果 |
| --- | --- |
| 空闲直接执行 | `msi_full_funnel_exact_argv_and_exit_state_matrix` 使用空闲替身，核对只向绑定工具派发一次，参数为 `/x {GUID} /qn /norestart`。 |
| 忙转闲、一次派发、1618 | `msi_busy_then_idle_revalidates_and_dispatches_once_even_for_exit_1618` 使用单调时钟和互斥体替身。先忙三秒，随后空闲，进度包含开始等待及结束事件。进程返回 0 且产品已消失时记录移除；进程返回 1618 时仍记录一次 `dispatch_started`、退出码 1618 和失败终态。 |
| 十分钟、取消、状态未知 | `msi_wait_refusals_and_cancellation_have_no_dispatch_record` 验证忙满 600 秒、进度回调中取消及无法观察互斥体，三种情况均零派发且无 `dispatch_started`。`an_idle_observation_returning_at_the_wait_deadline_cannot_dispatch` 验证观察开始时尚未超时，即使返回空闲，截止时间已到也拒绝启动。 |
| 身份与资格复验 | 变更包代码、清除登记证明、移除精确条目、仅将行资格改为只读；最后一种保持工具和登记证明不变。上述等待回归与 `msi_wait_requires_the_selected_inventory_row_to_still_be_eligible` 全部验证零派发。旧的“派发后未知”回归先跑红；改为审计边界前绑定登记和工具后通过。 |
| GPUI Session | `msi_wait_in_review_is_localized_and_cancel_stops_the_worker_before_dispatch` 经正常行激活、预览和确认进入等待。中英文文案均出现，取消送达后台，假派发计数为 0。 |

Windows 观察器每次只打开现有的全局互斥体，随即释放取得的句柄。仅收到文件不存在的结果才判为空闲，访问失败按未知处理。[Microsoft OpenMutexW 文档](https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-openmutexw)

## CLI 子进程

在仓库外的源码副本构建 `devsweep.exe`，保留生产 main、clap、输出路由、控制台取消处理和 core 执行流程。仅在临时副本的执行器入口接入 core 单元测试使用的登记、工具、互斥体、计时与进程替身，测试准备程序写入已审阅计划。程序绑定同一个隔离工具文件，每次运行使用独立审计。这个测试入口没有进入产品构建。

每一行均运行英文人类模式、中文人类模式、英文环境 JSON 和中文环境 JSON。人类模式在 stderr 显示本地化进度；互斥体首次读取即不可用时直接报告错误。JSON stdout 均可一次解析为单一结果文档，stderr 为空。排除各次运行独立生成的操作 ID 后，两种语言环境的 JSON 相同。

| 场景 | CLI 退出码 | 实际假派发次数 |
| --- | ---: | ---: |
| 忙后空闲、返回 0 且产品消失 | 0 | 1 |
| 忙后空闲、实际进程返回 1618 | 6 | 1 |
| 等待中请求取消 | 130 | 0 |
| 忙满十分钟 | 4 | 0 |
| 无法确定 Installer 状态 | 4 | 0 |
| 等待期间失去当前用户卸载资格 | 6 | 0 |

另在隐藏的独立 Windows 控制台启动测试 CLI。读到英文等待进度后，用 Windows 控制台事件发送 Ctrl+C。进程退出 130，零派发，日志无 `dispatch_started`。未替换执行器的常规 CLI 对缺失计划在人类和 JSON 模式均退出 6，JSON 错误码为 `software_plan_read_failed`。

## 文档和门禁

能力矩阵、provider-authority、软件主机动作约定与中英文软件指南和 CLI 参考已同步当前用户非托管 MSI、普通 ARP、等待期和派发后 1618 的行为。Node 22.23.5 执行 `npm ci`、`npm run docs:build` 通过。

在上述实施提交验证 `just ci` 通过，合计 969 项通过、3 项默认忽略，双语 clap 参考清单匹配。`just gpui` 通过格式检查、Clippy、268 项测试和 release 构建，2 项原生演示默认忽略；另行实际运行了本票的演示和四次取消。两个门禁均限制为 2 个构建任务、2 个测试线程。
