# Scan

`clean scan` shows the requested scope, actual coverage, target counts by
action, size estimates and any gaps before listing every target and its ID.
An empty partial scan calls for checking the gaps and scanning again.
A complete empty scan needs no plan. If all targets are Inspect Only, none
can be selected. Use `--format json` to save a structured observation.

```powershell
devsweep clean scan --root PATH --scope <projects|global|all>
```

`--root` may be repeated. The default root is `.` and the default scope is
`all`.

## Saved project roots

Run `devsweep clean roots list` to check whether each saved folder exists, can be
read, or is a reparse point. The list also shows existing conventional project
folders outside your saved roots. Add a folder with
`devsweep clean roots add --path PATH --confirm`, or remove it with
`devsweep clean roots remove --path PATH --confirm`. Use an absolute path.

`devsweep clean scan --saved-roots --scope projects` reads the same list as the
desktop. An empty list returns exit 2 for project scans. A missing or replaced
folder has its own failed coverage row. An explicit `--root` conflicts with
`--saved-roots` (exit 2). Omitting both keeps the current-directory default.

## Choose the scope

```powershell
# Scan project artifacts below a repository root.
devsweep clean scan --root C:\code\my-project --scope projects

# Scan supported global providers and caches.
devsweep clean scan --root . --scope global

# Scan both.
devsweep clean scan --root C:\code\my-project --scope all
```

`--scope projects` considers project-level artifacts such as `target/`,
`node_modules`, virtual environments, and supported tool caches.
`--scope global` considers supported package-manager providers and inspect-only
locations. The [rules reference](/reference/rules) shows the current catalog.

On Windows, Clean checks project directories before offering them for the Recycle
Bin. If a file is in use, the row shows the process name and PID. If a file or
directory cannot be checked, the entire artifact is read-only. This check covers
up to 256 entries and five seconds per artifact. Reparse points stop an idle
verdict. Other artifacts under the same root remain available for review. Clean
checks the selection again when previewing and immediately before each move.
Linux and macOS retain explicit project cleanup without this Windows probe.

On Windows, global scanning also checks supported default Chrome, Edge, Firefox, Brave, Vivaldi, Opera, Opera GX,
VS Code and Cursor cache locations, plus individual stale current-user temporary
entries. These new candidates start unselected. Busy applications or uncertain
ownership leave a visible refusal; profile data, editor state and entire temporary
roots are not cleanup targets. Unsupported custom application layouts are not
implied to be covered.

## Select desktop folders

In **Clean**, Tab to **Scan scope**. The underline marks the selected scope.
Left and Right move the focus ring, wrapping at either end. Press Enter or
Space to select the focused scope. Neither moving focus nor choosing a scope
starts a scan. Alt+Left and Alt+Right still switch modes.

**Project artifacts** and **All** need at least one folder. Select existing
folders, including folders on different drives, or choose a suggested folder.
The desktop remembers validated selections and shows them before scanning.
It never silently uses the launch directory. **All** starts with projects only.
Including global caches, whether in **All** or **Global caches**, requires
confirmation for each scan.

Duplicate selections are removed. Removing a nested selection does not exclude
it while a selected parent still covers it. Use [Protection](/guide/protection)
to protect cleanup paths separately. If settings cannot be saved, the interface
explains that validated selections apply only to this session. Desktop selections
do not change the CLI's `--root` default.

## Save JSON for review

Use `--format json` and a create-new `--output` file. Do not overwrite an
existing path; `-` is not a file sentinel.

```powershell
devsweep clean scan --root . --scope all --format json --output observation.json
```

The machine document is a V1 envelope `{schema_version,command,outcome,data,warnings,error}`.
`data` is the scan report: a versioned observation with an embedded untrusted
plan, health completeness, diagnostics, and separate verified, partial-lower-bound,
and unknown-size totals.

That file is suitable as `--observation` for [`clean plan`](/guide/clean). It is
**not** a runnable plan. Do not pass it to `clean preview` or `clean execute`.

## Review a saved report offline

Read the first 100 rows, then narrow the list to a project and page through
its targets. Use the **project root** printed in the report, not the cache
path or just the folder name.

```powershell
devsweep clean review --observation observation.json
devsweep clean review --observation observation.json --project C:\code\app --limit 25
devsweep clean review --observation observation.json --project C:\code\app --offset 25 --limit 25
```

The project can be offline or moved. Review does not check paths, run
providers or change the report. Compare the whole report with the matched
totals before looking at the page. `--offset` skips matching rows, not
unfiltered rows. A partial report still exits 5 when no rows match.
Use `--format json` for a [machine-readable page](/reference/plan-and-report#offline-review-page).

## Re-estimate one target

If a target has an incomplete estimate, copy its exact ID from the report.
Use one root and choose `projects` or `all`. DevSweep scans the selected
scope again, including global providers if you choose `all`. Only the target
with that ID gets a second measurement with a larger budget:

```powershell
devsweep clean scan --root C:\code --scope projects --rescan-target "python.__pycache__:C:/code/app/__pycache__"
```

The current scan must find the ID and a measurable path. A saved path alone
is not enough. Both human and JSON reports use the new estimate for ranking
and totals. Remeasurement does not select an item or make an Inspect Only
target eligible for cleanup. Other incomplete observations remain visible.

## Read the result conservatively

A partial lower bound is not an exact size. Diagnostics explain skipped,
canceled, or incomplete work. Resolve uncertainty before selecting a target
into a new plan.

Coverage records identify each evaluated root or provider and distinguish an
empty result from an absent tool, unsupported configuration, busy owner, failure,
timeout or bounded incomplete scan. A failed root does not erase healthy results
from other roots. Partial CLI reports use the partial outcome and exit status;
zero targets with failed coverage does not mean the selected locations are clean.
Older saved observations without coverage need a fresh scan for these details.

In desktop review, **Recheck size** requests a larger sizing budget for an
existing target and invalidates the old preview. It does not make an Inspect Only
target executable. **Analyze folder** opens the separate read-only Analyze flow.
Result tables are paged; search and selection still operate on the complete report.

On Windows, global coverage includes the [reviewed launcher and shader cache directories](/reference/rules#windows-launcher-and-shader-caches). Unlisted driver layouts, game libraries and browser shader directories stay outside those rules.

## Desktop live preview

The desktop workbench shows an indeterminate phase progress bar and cumulative
targets while a scan is running. These rows are incomplete, read-only
observations grouped by project and global scope. They cannot be selected or
sent to preview. Only the completed scan report enables selection and cleanup
review. If a scan is canceled or fails, the latest preview remains visible as
partial evidence without becoming cleanup authority.
After a stopped rescan, use **Return to previous report** to leave the read-only
preview and restore the last completed report's default review selection.
