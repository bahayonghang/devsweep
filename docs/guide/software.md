# Software inventory and uninstall

Use `devsweep software inventory --search "studio microsoft"` to match every word
across the application's name, publisher, version, ID or source. The desktop
search uses the same fields. Characters such as `*`, `?` and `[` are literal.
Windows packages that declare external content are omitted from the uninstall
list. The source diagnostics count them under `sparse_msix_external_content`.
If the manifest cannot be verified, the application stays visible for review.
[Microsoft package manifest property](https://learn.microsoft.com/en-us/uwp/schemas/appxpackage/uapmanifestschema/element-uap10-allowexternalcontent)

Software mode inventories installed-software evidence without turning display names, publisher text, registry uninstall strings, or installed paths into cleanup authority. Run it as a standard user. DevSweep does not request elevation for this flow.

The CLI and desktop can review a healthy current-user MSIX, a positively verified unmanaged current-user MSI, or an eligible Steam game. Other ARP entries open Windows Settings. Machine and managed MSI require manual management. Each row labels reported estimates, measured installed-location evidence, partial lower bounds, or unknown size. Last-used information is always shown as unknown because V1 has no supported exact source.

Software follows the same authority chain as Clean:

save inventory → exact select → save **new** plan → live preview digest → `--confirm`.

Inventory JSON is not a runnable plan. `software preview` and `software uninstall` require the new plan file.

```powershell
devsweep software inventory --source all --format json --output inventory.json
devsweep software plan --inventory inventory.json --select SOFTWARE_ID --output software-plan.json
devsweep software preview --plan software-plan.json
```

Read `SOFTWARE_ID` values from `data.entries[].id` in the V1 inventory envelope. Choose a selectable current-user entry. Select one eligible MSI product per plan. For Steam, the review identifies the client handoff. Confirm the uninstall in Steam. DevSweep checks the same Windows registration every two seconds for up to ten minutes. Canceling in Steam leaves the result still installed. An unreadable or changed entry yields an unknown result. A Steam result never authorizes moving game directories.

Uninstall is irreversible. DevSweep cannot restore or reinstall removed software. A size value is inventory evidence, not a promise that the same amount of disk space will be freed. Confirm the grammar with `--help`; do not run uninstall as a first-run or documentation check:

```powershell
devsweep software uninstall --help
devsweep software uninstall --plan software-plan.json --preview-digest sha256:DIGEST --confirm
```

Execution records one closed outcome per exact identity: removed, reboot required, still present, failed, or unknown after dispatch. Cancellation before dispatch is recorded separately. On restart, DevSweep re-queries an interrupted dispatch from the Software audit journal and does not dispatch the removal again. The journal is stored only at `%LOCALAPPDATA%\DevSweep\audit\v1\software.jsonl`. Legacy `%APPDATA%\devsweep\audit.jsonl` is not used or imported.

For MSI, DevSweep waits up to ten minutes for Windows Installer to become idle. The human CLI reports elapsed time on stderr. Press Ctrl+C or cancel in the desktop review to stop waiting. JSON stdout contains one result document. After waiting, DevSweep checks the live preview, registration and system tool again. Timeout, cancellation, unknown Installer state and changed authority prevent dispatch. An Installer exit code of 1618 after dispatch is a failed uninstall and is never retried.

Before exercising uninstall in a native build, use a disposable, user-confirmed MSIX target. Inventory and preview are read-only; never substitute an arbitrary installed package as an uninstall test target.

## Browse desktop lists

**Uninstall**, **Updates** and **Startup** each remember their search, order,
page, focused row and selection. Switching tabs does not keep a confirmation.
Refresh drops missing identities and explains the change. If the focused
item disappears, focus moves to a nearby match without selecting it. An update stays
checked only when its package, source, installed version and target version
still match. An ambiguous package can be inspected but not checked.

Start with the text rows even while more sources or icons are loading.
Switching tabs keeps the apps already listed in **Uninstall** while the
remaining sources finish. A letter stands in for a missing or unreadable icon.
An incomplete source is not evidence that an app is absent. Screen readers
can read the warning, source details and empty or no-match messages. Compare publishers,
sources and package identities in **Details**, beside the list or below it
in narrow windows.
**Related directories** before uninstall is read-only. Use **Review selected**
for updates; only a separate, named confirmation can start a change.

Use `Page Up` and `Page Down` to browse up to 48 matches at a time. Your checked updates stay selected across pages. If a filter hides any of them, the count appears next to the range. Clear the filter to review them before proceeding.

## Review directories after uninstall

Run `software leftovers scan --inventory FILE --select SOFTWARE_ID` to review related directories. Read-only rows explain why a path must be kept, including saved games, virtual disks, Steam libraries and incomplete directory checks. Only rows under `candidates` can enter a removal plan. Removing a directory requires a successful uninstall receipt, a current preview and explicit confirmation.
