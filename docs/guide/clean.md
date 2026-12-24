# Clean workbench

Clean follows a frozen authority chain:

save observation → exact select → save **new** plan → live preview digest → `--confirm` → execution → Clean V1 audit.

Observation JSON is not a runnable plan. `clean preview` and `clean execute`
require the new plan file.

```powershell
devsweep clean scan --root . --scope all --format json --output observation.json
devsweep clean plan --observation observation.json --select TARGET_ID --output plan.json
devsweep clean preview --plan plan.json
```

Read `TARGET_ID` values from `data.plan.targets[].id` in the observation
envelope. Execute only after the live digest. Confirm the grammar with
`--help` before using it:

```powershell
devsweep clean execute --help
devsweep clean execute --plan plan.json --preview-digest sha256:DIGEST --confirm
```

There is no `--execute` flag.

## Safety

- Scan results are not selectable until a completed report exists.
- Preview is always a dry run. It never runs a command or moves trash.
- Execute requires the saved plan, the live `sha256:` digest from that preview, and `--confirm`.
- Permanent delete is disabled. Docker is out of scope. Cargo home is inspect-only.
- Command cleanup keeps program and argv separate. There is no `--audit-log` flag.

## Capacity

Size labels show verified, partial lower-bound, or unknown evidence. Incomplete totals are never shown as exact. A trash success says the target was moved to trash; capacity becomes available after trash is emptied.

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

## Downloads review (C5)

In desktop Clean, select Downloads and choose Review installers, or run `devsweep clean scan --scope downloads`. Only qualifying direct Windows Installer files appear. Select individual rows, preview the saved plan and confirm to move them to the Recycle Bin. The folder, nested directories and other personal files stay in place.
