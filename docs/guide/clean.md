# Clean workbench

Clean follows a frozen authority chain:

save observation → exact select → save **new** plan → live preview digest → `--confirm` → execution → Clean V1 audit.

Observation JSON is not a runnable plan. `clean preview` and `clean execute`
require the new plan file.

```powershell
devsweep clean scan --root . --scope all --format json --output observation.json
devsweep clean review --observation observation.json
devsweep clean plan --observation observation.json --select TARGET_ID --output plan.json
devsweep clean preview --plan plan.json
```

Copy `TARGET_ID` from the [offline review](/guide/scan#review-a-saved-report-offline)
or `data.plan.targets[].id` in the scan envelope. `clean plan` needs the
original scan file, not a review page. Execute only after the live digest. Confirm the grammar with
`--help` before using it:

```powershell
devsweep clean execute --help
devsweep clean execute --plan plan.json --preview-digest sha256:DIGEST --confirm
```

There is no `--execute` flag.

## Safety

- Scan results are not selectable until a completed report exists.
- Preview checks the selected targets without running cleanup commands or moving anything to the Recycle Bin. Check each ID, full path, rule, risk and action before confirming.
- Execute requires the saved plan, the live `sha256:` digest from that preview, and `--confirm`.
- Permanent delete is disabled. Docker is out of scope. Cargo home is inspect-only.
- Command cleanup keeps program and argv separate. There is no `--audit-log` flag.

## Capacity

Within one project and cleanup action, the scan merges evidence for repeated
paths and counts a parent folder and its contents only once. Caches with the
same name in different folders stay separate. If the scan finds multiple
Cargo workspaces sharing a target directory, each workspace shows it as
Inspect Only.

Preview shows three estimates for the selection together. For example,
`Verified: 100 B | Partial lower bound: 50 B | Unknown targets: 1` means
DevSweep measured 100 B in full, counted at least 50 B elsewhere and could not
size one target. These are not bytes freed. Moving a target to the Recycle Bin
does not free its space until the bin is emptied.

## Protect and rules

Protection and rules are nested under Clean:

```powershell
devsweep clean protect list
devsweep clean protect add --path PATH --confirm
devsweep clean protect remove --path PATH --confirm
devsweep clean rules list
```

## Audit

Execution appends redacted Clean V1 records only to `%LOCALAPPDATA%\DevSweep\audit\v1\clean.jsonl`. Records are `execution_transition` or `protection_mutation`. They do not contain argv, command strings, raw paths, plan payloads, or localized text. Unknown versions and corrupt bytes are preserved and fail closed. The removed `--audit-log` path and `%APPDATA%\devsweep\audit.jsonl` are never discovered or rewritten.

## Choose a desktop scan scope

Open **Clean** and choose a scope. With **Project artifacts** or **All**, use
**Choose folder** if no folder is listed. Check the paths, then choose **Scan**.
Picking, changing, removing or canceling a folder never starts a scan. The
desktop does not substitute its working directory. Removing a root changes the
scan list, not the files; a listed parent still covers its descendants.

The desktop shares saved folders with `devsweep clean roots list`. If a folder
is unavailable, reconnect it, change it or remove it. If an edit cannot be
saved, the session-only notice means the next launch will use the saved list.

**All** scans projects only unless you choose **Include global caches** and
confirm the combined scan. **Global caches** also needs confirmation. Consent
is for one scan: rescanning **All** returns to projects only. Neither option
includes **Downloads**. AI tools are a separate view, not part of any scope.

During a scan, Clean shows the current phase and the number of targets found so far. When a combined scan switches to global caches, that number still includes the project targets. You can select targets only after the report arrives.

### AI tools on desktop

The desktop app never substitutes a personal profile. To use this view, set
`DEVSWEEP_AI_REVIEW_HOME` before launch to an existing absolute folder under the
system temporary directory. One directory name beneath that root must begin with
`devsweep-gpui-c11-`. Use synthetic data, not links or a copy of your profile.
If the setting is missing or refused, the page explains why Scan is disabled.

Select a provider and scan. **Select matches** and **Clear matches** affect
eligible rows across every page of the filtered category. **All selected** also
shows items hidden by the search or in other categories. **Preview category**
checks every selected path in the current category, including hidden matches.
Review the paths and digest before you confirm. Changing the selection cancels
the old preview. If you request another preview while the previous read stops,
only the latest request runs next. A timeout never enables confirmation.
If a recovery read times out, the app stops reading without publishing a
partial bundle list or a new restore plan. Planning does not restore files.

## Browse desktop review and results

Each page shows up to 48 matches. For example, the last page of 100 items shows **97–100 / 100**. Use **Previous** and **Next**, or press `Page Up` and `Page Down`. `Alt+↑` and `Alt+↓` move one row, including across page boundaries. `Alt+Home` and `Alt+End` jump to the first and last match.

Use **By project** to compare project roots, or **By category** to check a group. Focus a row to read the full path, rule, risk and rebuild cost. You can inspect a blocked target without selecting it. The map covers matches. Project and category totals cover the full report.

Projects are ranked by the size of their own files. Shared storage and storage with no clear owner appear separately, once for the report. Nested folders count once. If a parent measurement is incomplete or conflicts with its children, the estimate uses the larger of the parent's size and the combined size of non-overlapping children as a lower bound.

Changing pages or sorting with `F7` keeps your checks. **Select matches** and **Clear matches** affect eligible matches on every page, leaving other checks alone. The bottom bar counts all checked targets and shows how many are outside the filter. **All selected** includes those targets. **Back to list** restores the filter.

Preview checks the paths in the background, then shows all selected targets and the live digest. Changing a check, protection or ignore rule invalidates the preview. Only **Confirm move to Recycle Bin** requests a move. Results list each outcome. Moved sizes are estimates, not free space. After cancellation or an audit error, History can show fewer items than the session report.

A stop request cannot interrupt a move already in progress. If no target was skipped because of the request, the result and session history note the request but keep the actual outcome. A completed move still counts.

## Downloads review (C5)

In desktop Clean, select Downloads and choose Review installers, or run `devsweep clean scan --scope downloads`. Only qualifying direct Windows Installer files appear. Select individual rows, preview the saved plan and confirm to move them to the Recycle Bin. The folder, nested directories and other personal files stay in place.
