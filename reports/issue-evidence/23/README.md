# #23 卸载残留保护验收

实施提交 `b41bff77f07af1be81137921eddd9f6c0b4b6e8f`，分支 `codex/issue-23`，基线 `4eecbb227e0b2d63b08dba10d5ff5088c301c99e`。

## Windows 原生窗口

在独立 Windows 桌面启动 GPUI 的 `native_host_review_receipt`。夹具通过 Session 和假执行器建立当前用户 MSI 成功卸载结果，再打开生产残留审阅栏。窗口中有三条只读观察和一条可审阅的普通缓存目录。测试未调用真实卸载器或回收站。

以下均为 1075 × 425 像素的原生客户区截图。在每个窗口中点击“游戏存档”行，复查截图，客户区逐像素相同；再点击“关闭/取消剩余项目”，审阅栏消失。目检核对了目录路径、原因文案、稳定原因码和普通候选按钮。

| 语言 | 主题 | 查看原生窗口 |
| --- | --- | --- |
| English | 浅色 | [en-light.png](en-light.png) |
| English | 深色 | [en-dark.png](en-dark.png) |
| 中文 | 浅色 | [zh-light.png](zh-light.png) |
| 中文 | 深色 | [zh-dark.png](zh-dark.png) |

## 授权与回归

| 验收项 | 操作与结果 |
| --- | --- |
| 存档、虚拟磁盘、深度 | `content_rules_cover_exact_names_types_and_one_wrapper` 对照文件和目录、大小写、近似名称及三种深度。候选根和一层包装内的存档、四种磁盘扩展及 WSL 磁盘均显示只读；更深条目不触发这项规则。 |
| Steam 库登记与布局 | 两个 Steam 专项用例验证当前客户端、清单登记的自定义库、独立盘符与卷根、直接 steamapps 子目录、steamapps/common 后代、近似目录名及损坏清单。测试盘符为纯路径夹具。 |
| 无法完成检查 | `unreadable_wrapper_is_read_only` 使用 Windows 独占目录句柄使读取失败，`exceeded_budget_makes_candidate_read_only` 使两条目超过测试预算一。两项均返回只读行及具体原因码。 |
| 强制选择、旧计划和预览后新增磁盘 | `protected_content_added_after_preview_refuses_every_move` 先保存合法计划和摘要，再写入零字节 ext4.vhdx。新计划、严格预览、严格执行和旧版执行均拒绝相同 ID，回收站替身收零次调用，磁盘与原有文件都在。 |
| 逐项派发前重查 | `content_is_rechecked_before_each_individual_dispatch` 在第一项假派发时向第二项写入磁盘。只有第一项被派发，第二项被跳过，整批记录 virtual_disk。 |
| CLI | `protected_leftover_scan_explains_read_only_rows_in_both_languages` 启动真实 CLI 子进程。中英文人类输出显示路径、只读状态、存档原因及 saved_games；JSON 的候选为空，read_only 行携带 saved_games。三次退出码均为 0。 |
| GPUI 选择 | `read_only_rows_cannot_be_chosen_or_confirmed` 通过 Session 强行选择三个超出可选列表的索引均失败，确认不能派发。选择普通候选可以进入单目录预览。 |

## 验证环境

Windows，本票独立工作树。未卸载用户应用。GPUI 测试使用三个线程。GPUI 门禁通过了格式检查、Clippy、267 项测试及 release 构建。默认忽略的两个原生演示中，本次另行运行了 host review；托盘演示不属于本票。使用 Node 22.23.5 执行 `npm ci` 和 `npm run docs:build` 成功。

实施提交的完整 `just ci` 重跑通过，951 项测试通过、3 项默认忽略，格式检查、类型检查和 Clippy 通过。第一次在设置模块原有并发事务测试中遇到 Windows 文件替换被拒绝。该用例单独重跑通过，随后用两个测试线程重跑完整门禁通过。
