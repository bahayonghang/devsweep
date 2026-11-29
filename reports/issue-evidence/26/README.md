# Windows 软件批量更新验收

实测提交 `7fceffc33e965b04dda552bca253021d531c3305`。核心批次与历史实现来自 `74b46293547234723d1387a3f1e5c74ca3b20307`。

## 原生桌面交互

在四个独立的 Windows 非输入桌面打开 GPUI 测试窗口，客户区为 1225 × 1038 像素，缩放 125%。窗口挂载生产 Software / Updates 页面、勾选控件、审阅栏和 Session。测试专用执行器提供五个虚构应用的更新行和结果。每次从五个空复选框开始，依次点击五行，点击“审阅所选更新”，检查五个完整包 ID、版本和顺序，再点击“确认更新”。四个进程均正常退出，分别记录一次确认的夹具批次。生产软件未参与更新。

| 语言和主题 | 截图 | 窗口内观察 |
| --- | --- | --- |
| 英文浅色 | [en-light-review.png](en-light-review.png) | 已选 5 项。审阅列出了各包来源和版本，确认按钮可见。 |
| 中文浅色 | [zh-light-review.png](zh-light-review.png) | “审阅所选更新 (5)”和“确认更新”对应同一份有序计划。 |
| 英文深色 | [en-dark-result.png](en-dark-result.png) | 各行分别显示成功、WinGet 退出码 27、版本漂移跳过、需重启和派发后未知。 |
| 中文深色 | [zh-dark-result.png](zh-dark-result.png) | 动作结果逐项给出中文状态，保留失败原因和重启要求。 |

在 Windows 的 `desktop-gpui` 工作区设置 `DEVSWEEP_NATIVE_HOST_RECEIPT=batch-updates:interactive:zh:dark`，运行 `cargo test --locked native_host_review_receipt -- --ignored --nocapture` 可重复打开交互夹具。语言可取 `en` 或 `zh`，主题可取 `light` 或 `dark`。按上述步骤操作后关闭窗口。Session 回归 `selected_update_rows_invalidate_review_and_execute_as_one_ordered_batch` 另验证改选后旧确认失效、单次确认和顺序对应关系。

## 核心与 CLI

- `cargo test --locked -p devsweep-core software::updates::batch_contract` 使用原生格式工具夹具和可控进程边界。入口版本变化时零派发。入口通过后的三包场景得到成功、普通失败和跳过，三份操作记录共享一个批次 ID。
- 同一组测试覆盖用户在安装器运行期间取消、派发后超时、起始审计失败、终态审计故障和重开日志后拒绝重派结果未知的包。已派发安装器的重启结果保留，后续包留下跳过记录。
- `cargo test --locked -p devsweep-cli --test c05_software_maintenance` 以真实 CLI 子进程读取、预览和执行隔离计划。调整顺序会改变摘要；旧摘要拒绝整批。两个既有 V1 单包测试保持原断言。批次及逐项操作 ID 可通过 History 查询，更新未增加卸载累计数。
- Mole for Windows v0.25.0 的发布记录描述了多应用更新批次。DevSweep 的执行顺序、确认、失败和恢复语义按 #26 实现。[Mole for Windows 发布记录](https://mole.fit/windows/releases)
