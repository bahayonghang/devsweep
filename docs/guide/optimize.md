# Optimize catalogue and maintenance

Optimize lists a fixed set of Windows maintenance tasks. Start as a standard user. The desktop shows which tasks require administrator privileges and explains why a task cannot run.

The catalogue has 20 entries with stable IDs:

- **Runs here**: Seven tasks have checkboxes. For example, `dns.flush` runs System32 `ipconfig.exe /flushdns` with a ten-second timeout.
- **Opens Windows Settings**: `settings.storage_recommendations`, `settings.search`, and `settings.energy_recommendations` each open a specific page after a separate review. You decide what to change there.
- **Guidance only**: Eight entries provide instructions without a run action. Expand **Guidance and system settings** to read them or review a Settings shortcut.
- **Read-only**: Disk health and local Windows Update status cannot be added to a batch.

Storage and Search Settings rows require Windows build 22000 or later. Energy recommendations require build 22624 or later. DevSweep consumes the core typed build query (`RtlGetVersion`). If that query fails, the Settings rows are unavailable; DevSweep does not guess a version.

Optimize follows the same authority chain as Clean: list the catalogue, plan one exact operation, preview for a live digest, then `--confirm`. Guidance cannot be planned. The list/catalogue document is not a runnable plan.

```powershell
devsweep optimize list --format json --output optimize-list.json
devsweep optimize plan --operation dns.flush --output dns-plan.json
devsweep optimize preview --plan dns-plan.json
```

Run requires the saved plan, the live `sha256:` digest from that preview, and `--confirm`. Confirm the grammar with `--help`; do not run `optimize run` as a documentation check:

```powershell
devsweep optimize run --help
devsweep optimize run --plan dns-plan.json --preview-digest sha256:DIGEST --confirm
```

Cancellation before dispatch, failure, timeout, and unknown after dispatch are distinct terminals. Recovery reads the Optimize audit journal and does not redispatch. The journal is stored only at `%LOCALAPPDATA%\DevSweep\audit\v1\optimize.jsonl`. Legacy `%APPDATA%\devsweep\audit.jsonl` is not used or imported.

On the desktop, nothing is checked initially. Select tasks in the order you want them to run and choose **Review plan**. Read the impact, prerequisites and live digest before confirming. Use the arrow keys or Page Up and Page Down to scroll through the evidence. **Back to list** keeps the selection. Changing it requires a fresh review.

If **Broken startup entries** is ready to run, the confirmation button shows a warning color even in a batch. DevSweep backs up the entries before removing them. It does not restore them automatically. A skipped removal does not trigger the warning.

**Stop after current item** prevents later tasks from starting. It does not undo a task already in progress. The receipt lists each outcome in order, with its audit ID when available. Only successful maintenance tasks count. If the result is unknown after dispatch, check the audit before trying again.

## Local Windows update status

Run `devsweep optimize updates` or choose **Check local Windows update status** in desktop Optimize.
The count includes locally cached, uninstalled, visible updates. DevSweep checks that the
local catalogue exists and that Windows Update Agent reports a previous successful search.
It sets the searcher offline and disables service upgrades before querying. Only a
successful search without warnings can produce a count, including zero. An empty
catalogue, denied access, unsupported platform, and incomplete results have distinct
reasons. The catalogue entry `maintenance.windows_updates` is read-only.

Reboot indicators come from Component Based Servicing, Windows Update and pending
file rename operations. JSON retains each read result. A positive marker proves a
pending reboot. Reporting no reboot requires a complete negative result for all three.

[Offline search](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-uamg/86ef745a-c8bd-4285-9859-9467b9677bb0) · [Last successful search](https://learn.microsoft.com/en-us/windows/win32/wua_sdk/iautomaticupdatesresults-properties) · [Pending restart checks](https://learn.microsoft.com/mem/configmgr/core/servers/deploy/install/list-of-prerequisite-checks) · [Pending file operations](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexa)
