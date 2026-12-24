# Protection

Protection is a persistent exact-path allowlist. Matching cleanup targets are
refused. It cannot expand cleanup scope.

## Storage

The store is `%APPDATA%\devsweep\protected-paths.json` (Windows). A sidecar
lock covers load → version/byte validation → canonical exact-path compare →
mutate → same-directory temp write/flush → atomic replace. Each writer reloads
after acquiring the lock, so two CLI/TUI/Desktop processes cannot lose an
update.

Invalid UTF-8/JSON and unknown or newer versions preserve the original bytes
and return `protection_store_unavailable`. DevSweep never treats those files as
an empty list, auto-clears them, or deletes them.

## Mutations

`clean protect add|remove --path <PATH> --confirm` (CLI) and the matching
TUI/Desktop confirmations are required. Each mutation emits `requested`,
`committed`, or `failed` through the Clean V1 audit writer. The payload has
action, operation id, stable result code, and SHA-256 of the canonical
identity. It never stores the raw path.

Pre-mutation audit failure blocks the store change. Post-replace audit failure
returns fail-closed/unknown without rolling the store back or repeating the
mutation.

In desktop Clean review, the protection control authorizes only the displayed
path. A pending addition excludes the path immediately. A pending removal
keeps it protected until the write succeeds. Either change invalidates the
preview. Retry a known failure against the original path only. If the outcome
is unknown, inspect the store and audit before reopening DevSweep.
When only an ancestor is protected, the row names that folder and disables
**Remove protection**. Removing an exact entry never removes a parent entry.

## 保护（简体中文）

保护列表是精确路径白名单，匹配的清理目标会被拒绝，且不能扩大清理范围。损坏或未知版本的存储会原样保留字节并返回 `protection_store_unavailable`。变更必须确认，审计只记录规范身份的 SHA-256，不记录原始路径。

桌面清理审阅中的保护按钮只授权当前显示的路径。添加保护时立即排除该路径；移除时须等到写入成功才解除保护。
两种更改都会使旧预览失效。已知失败时只对原路径重试；结果未知时，请核对保护列表和审计后再重新打开 DevSweep。
若保护仅来自上级目录，详情会显示该目录的路径，并禁用“移除保护”。移除当前路径的保护不会移除上级目录的保护。
