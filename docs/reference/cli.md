# CLI Reference

This reference follows the canonical Clap definition in
`crates/devsweep-cli/src/application/cli.rs`. Contract tests fail when a frozen
command path disappears from either the parser or this reference.

Run the binary from this repository with:

```powershell
cargo run --locked -p devsweep-cli --bin devsweep -- <COMMAND>
```

Bare `devsweep` opens the TUI only when both stdin and stdout are interactive
terminals. With redirected input or output, choose an explicit command.

Run `devsweep doctor` for an offline environment report, or `devsweep doctor --format json` for stable per-check status, reason and next-step codes. The command writes only to stdout. A completed report exits 0 even if a tool or store is missing. Audit permission evidence never confirms an actual append. Settings → Diagnostics displays and copies the same report.

In desktop Diagnostics, **Tab** reaches each check. **Copy report** preserves the displayed language and reason codes, including `path_missing`, `permission_denied` and `permission_unknown`.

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

## Global behavior

- `--language <en|zh-CN>` selects human output. An explicit flag wins over the
  supported Windows user locale; unknown locales fall back to English.
- `--language` is rejected for JSON, NDJSON, and plan-producing commands.
- Human output never changes to JSON merely because stdout is redirected.
- Optional `--output <FILE>` uses exclusive create-new behavior. Existing files
  are not truncated, and `-` is not a stdout sentinel.
- Input JSON paths are regular files; stdin and `-` are rejected. Relative paths
  resolve against the process working directory. Input and output must differ.
- `--help` prints help and `--version` prints the DevSweep version.

### Saving action results

Choose a new filename in an existing directory. Before changing the host or
saved settings, DevSweep checks `--output` without creating the file. An
existing destination (`output_exists`) or an invalid or inaccessible parent
(`output_open_failed`) stops the action with exit 6. With `--output`, a closed
stdout pipe does not block the action.

Keep results separate from files the action needs, including audit logs,
locks, backups and AI restore destinations. Even if the path does not exist
yet, a conflict with a known file or required directory stops the action at
preflight (`output_open_failed` on stderr, exit 6). Argument errors still
take precedence. For example, passing the same new path to `--backup` and
`--output` is a usage error (exit 2).
On macOS, a new backup and result name that differ only in Unicode
composition (such as `é` versus `e` plus a combining accent) also conflict.

For `clean execute`, save results outside the selected cleanup paths. For
example, when moving `.pytest_cache`, choose a file beside it, not
`.pytest_cache/result.json`. A directory alias does not bypass this check.
The path must not depend on a link inside the
directory being moved. On Unix, `.pytest_cache/../result.json` also needs
that directory, so use `result.json` instead.
Unselected targets do not block output. Keep results outside directories
selected for AI cleanup, Analyze recycling or Software leftover removal too.

`software leftovers execute` reads both the plan and `--inventory` first.
A missing or malformed inventory still exits 6 if the stdout reader has closed.
If the named output also exists, the command reports `output_exists` (exit 6).

Without `--output`, Windows checks whether the stdout reader has already
closed the pipe. If detected, DevSweep reports `broken_pipe` on stderr and
exits 0 without starting the action. Other platforms detect a closed pipe
only when writing. If the reader disconnects after dispatch, both human and
JSON output preserve the action's exit code: 0 for success, 5 for partial
completion, 6 for failure or an unknown result, 130 for cancellation before
dispatch. **Exit 0 alone does not prove whether the action ran.**

The check cannot reserve a filename or guarantee that storage stays writable.
If another writer takes the name, DevSweep leaves that file intact. A late
file conflict, write error or sync failure exits 6. DevSweep does not undo or
repeat the action. Check the resulting state and any available `history`
records before deciding whether to run it again.

## Shell completion

`devsweep completion <powershell|bash|zsh|fish>` writes the selected shell's script to stdout. Redirect it to a file your shell loads. The [installation guide](../guide/getting-started.md#shell-completion) gives the commands and profile locations for all four shells.

## Clean

| Command | Options and defaults |
| --- | --- |
| `clean scan` | Repeat `--root <PATH>` (default `.`); `--scope <projects\|global\|all\|downloads>` (default `all`); optional `--rescan-target <TARGET_ID>`; `--format <human\|json>`; optional `--output`. With one root and `projects` or `all`, a rescan first scans that scope, then gives only the matching live ID a larger sizing budget. Both formats rank targets by the updated estimates. |
| `clean review` | Required `--observation <FILE>`. Optional `--project <PATH>` (absolute project root), `--offset <N>` (default `0`), `--limit <N>` (`1..1000`, default `100`), `--format <human\|json>` (default `human`) and create-new `--output <FILE>` distinct from the input. |
| `clean plan` | Required `--observation <FILE>`, one or more `--select <TARGET_ID>`, and create-new `--output <FILE>`. Emits only a versioned plan. |
| `clean preview` | Required `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `clean execute` | Required `--plan <FILE>`, `--preview-digest sha256:<64-lowercase-hex>`, and `--confirm`; `--format <human|json>`; optional `--output`. |
| `clean protect list` | `--format <human|json>`; optional `--output`. |
| `clean protect add` / `clean protect remove` | Required `--path <PATH>` and `--confirm`; `--format <human|json>`; optional `--output`. |
| `clean rules list` | `--format <human|json>`; optional `--output`. |
| `clean rules show` | Required `--id <RULE_ID>`; `--format <human|json>`; optional `--output`. |

### Choosing targets from a scan

`clean review` and `clean plan` accept the same `--observation`: a saved
`clean.scan` V1 JSON envelope or its bare Scan Report V1, both with a V2
Cleanup Plan. Partial reports and older reports without coverage are supported.
A Scan Preview is not a report.

`clean review` reads the file offline. `--project` matches the entire recorded
project root using platform path rules, without resolving links. Relative
paths and paths that climb above the filesystem root are invalid. The filter
excludes global targets, similarly named projects and nested projects. It
runs before paging in report order. An offset past the end returns an empty
page. Even then, a partial report exits 5 and a complete report exits 0.
Use `--language` only with human output. See the
[page format](/reference/plan-and-report#offline-review-page).

```powershell
devsweep clean review --observation scan.json --project C:\code\app --offset 100 --limit 50
devsweep clean review --observation scan.json --format json --output page.json
```

Use `scan.json`, not `page.json`, as the observation for `clean plan`.

Repeat `--select` in the order you want the targets saved. Only those IDs go
into the new V2 plan. Unknown IDs, repeated selections and Inspect Only targets
are refused. If the report contains two rows with the same ID, rescan rather
than choosing between them. DevSweep validates the selected actions and paths
before creating the file and never replaces an existing plan.

`clean preview` lists only selected targets in plan order. Each row is marked
`Skipped (dry run)`: no cleanup command ran, no path moved and no execution
audit was written. A valid plan with nothing selected still returns a live
digest and exits 0. Compare the human output with `data.report.outcomes`,
`data.report.estimated_recoverable` and `data.digest` in JSON:

```powershell
devsweep --language en clean preview --plan plan.json
devsweep clean preview --plan plan.json --format json
```

## AI tool versions

Use `clean ai scan --provider github-copilot-cli` for the Windows Copilot CLI package cache, or `--provider cursor-agent` for the standalone Cursor Agent installation. An absolute `--home` overrides the default. Both providers offer the `superseded_version` class. Scan saves observations with `--output`. Use `clean ai plan --scan FILE --class superseded_version --output PLAN`, preview the saved plan, then supply its live digest and confirmation to `clean ai execute`. Use `clean ai recovery-list` and `clean ai restore-plan` to review a recovery bundle and preview its separate restore plan.

Copilot's default cache is `%LOCALAPPDATA%\copilot`. DevSweep checks the architecture of the physical Copilot launcher and its embedded product version, or an explicit `COPILOT_CLI_DIST_DIR` inside the selected cache. It retains the selected version, newer cached builds, and other architectures. Cursor Agent's Windows installer uses `%LOCALAPPDATA%\cursor-agent\versions`. The reviewed launcher selects by calendar date, so an ambiguous latest date prevents cleanup. A direct version pin must match in both launcher aliases. A missing, unknown, linked, locked or staged installation produces no candidates. A busy, inaccessible or incompletely checked version stays in place. DevSweep checks up to 512 paths in one version and shares a three-minute observation window across the provider. Scan again and preview a new plan to clean eligible siblings.

## Software

| Command | Options and defaults |
| --- | --- |
| `software inventory` | `--source <all|arp|msi|msix>` (default `all`); `--format <human|json>`; optional `--output`.  Optional `--search <TEXT>` matches all terms literally in any order. |
| `software plan` | Required `--inventory <FILE>`, one or more `--select <SOFTWARE_ID>`, and create-new `--output <FILE>`. |
| `software preview` | Required `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `software uninstall` | Required `--plan <FILE>`, preview digest, and `--confirm`; `--format <human|json>`; optional `--output`. Eligible current-user MSIX and unmanaged current-user MSI can dispatch. While Windows Installer is busy, the human CLI reports the wait on stderr and Ctrl+C cancels it. |
| `software updates check` | Optional `--inventory <FILE>`; `--format <human|json>`; optional `--output`. Read-only. This command does not install updates. |
| `software updates plan` | Required `--package-id <PACKAGE_ID>`, `--source <SOURCE>`, `--available-version <VERSION>`, and create-new `--output <FILE>`. Optional `--provider <PROGRAM>` (default `winget`). Supply one ID, source and exact version per package, repeating all three options in installation order. One package writes V1. Two to 128 distinct packages write V2. |
| `software updates preview` | Required `--plan <FILE>`. Optional `--provider <PROGRAM>`. `--format <human|json>`; optional `--output`. |
| `software updates execute` | Required `--plan <FILE>`, preview digest, and `--confirm`. Optional `--provider <PROGRAM>`. V2 rechecks the entire ordered selection before any dispatch. Late per-item changes skip that package. Ordinary failures allow later packages to run. Audit failure stops further dispatch. History shows each operation ID and the shared batch ID. An interrupted or unknown update blocks the same package, source and exact target version in both single and batch reviews. Older single-package journals can match only the original full plan. Cancellation before any dispatch exits with 130. A completed or restart-required update followed by cancellation exits with 5. The result retains every package. |
| `software startup list` | `--format <human|json>`; optional `--output`. |
| `software startup plan` | Required `--entry <ENTRY_ID>`, `--enabled <true\|false>`, and create-new `--output <FILE>`. |
| `software startup preview` | Required `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `software startup execute` | Required `--plan <FILE>`, preview digest, and `--confirm`; `--format <human|json>`; optional `--output`. |
| `software startup hive-plan` | Required `--hive <FILE>`, `--entry <ENTRY_ID>`, `--enabled <true\|false>`, and create-new `--output <FILE>`. The hive is an offline fixture, not host HKCU or HKLM. |
| `software startup hive-preview` | Required `--hive <FILE>` and `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `software startup hive-execute` | Required `--hive <FILE>`, `--plan <FILE>`, preview digest, and `--confirm`. `already_in_state` does not write. |
| `software startup restore-plan` | Required `--report <FILE>` and create-new `--output <FILE>`. |
| `software startup restore-preview` | Required `--hive <FILE>` and `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `software startup restore-execute` | Required `--hive <FILE>`, `--plan <FILE>`, preview digest, and `--confirm`. An external change is refused. |
| `software leftovers scan` | Required `--inventory <FILE>` and one or more `--select <SOFTWARE_ID>`; `--format <human|json>`; optional `--output`. |
| `software leftovers plan` | Required `--inventory <FILE>`, `--software-id <SOFTWARE_ID>`, `--uninstall-operation <OPERATION_ID>`, one or more `--select <CANDIDATE_ID>`, and create-new `--output <FILE>`. |
| `software leftovers preview` | Required `--inventory <FILE>` and `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `software leftovers execute` | Required `--inventory <FILE>`, `--plan <FILE>`, preview digest, and `--confirm`; `--format <human|json>`; optional `--output`. Name matches stay untrusted hints. |
| `software leftovers registry-plan` | Required `--key <FILE>` and create-new `--output <FILE>`. The file name must be `DevSweepResidue`. |
| `software leftovers registry-preview` | Required `--key <FILE>` and `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `software leftovers registry-execute` | Required `--key <FILE>`, `--backup <FILE>`, `--plan <FILE>`, preview digest, and `--confirm`. |
| `software leftovers registry-restore-plan` | Required `--report <FILE>` and create-new `--output <FILE>`. |
| `software leftovers registry-restore-preview` | Required `--key <FILE>`, `--backup <FILE>`, and `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `software leftovers registry-restore-execute` | Required `--key <FILE>`, `--backup <FILE>`, `--plan <FILE>`, preview digest, and `--confirm`. A byte change is refused. |

## Optimize

| Command | Options and defaults |
| --- | --- |
| `optimize list` | `--format <human|json>`; optional `--output`. |
| `optimize plan` | Repeat `--operation <OPERATION_ID>` to preserve execution order in a batch. A single flag retains the V1 format. Requires create-new `--output <FILE>`. |
| `optimize preview` | Required `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `optimize run` | Required `--plan <FILE>`, preview digest, and `--confirm`; `--format <human|json>`; optional `--output`. |
| `optimize health` | `--format <human|json>`; optional `--output`. Read-only. No repair. |
| `optimize updates` | Cached pending update count and local reboot indicators. Supports `--format <human\|json>` and `--output`. |

## Analyze, Status, and History

Analyze list, largest and explain report days since the last recorded access.
On a local NTFS volume, DevSweep checks the Windows access-time policy and
the file's volume identity. A directory shows the newest access among its
children only when their evidence is complete. Missing timestamps, unreadable
children and older V1 snapshots show unknown. JSON reports Unix milliseconds
in `last_accessed_ms`. Windows may defer timestamp updates by up to one hour.
[Windows access-time policy](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fsa/4e3695bd-7574-4f24-a223-b4679c065b63)

| Command | Options and defaults |
| --- | --- |
| `analyze scan` | Required `--root <PATH>`; `--format <human|json>`; optional `--output`. This command cannot create an executable plan. |
| `analyze overview` | Read-only storage overview. Home excludes AppData. Nested observations identify their parent and cannot be added again. On Windows the 90-day Downloads row follows the current account’s Known Folder, including redirection. It measures last-modified times and reports a lower bound. A missing folder is omitted and an unresolved location is unknown. An unavailable size is unknown. The Recycle Bin is observed only. Clean links open a fresh review. |
| `analyze roots` | Optional repeated `--root <PATH>`; `--format <human|json>`; optional `--output`. Lists volumes and the total and available bytes visible to the current user. Capacity read failures report unknown. A missing root is an error for that root. No profile fallback. Read-only. |
| `analyze list` | Required `--snapshot <FILE>` and `--node <NODE_ID>`; `--offset` default `0`; `--limit <1..1000>` default `100`; `--format <human|json>`; optional `--output`. Bounded children of one node. Read-only. |
| `analyze compare --before FILE --after FILE [--limit N]` | Compare saved snapshots of the same normalized root and known volume. Returns differences in path order, 100 by default and at most 1,000. Root or volume mismatch exits 2. JSON reports the signed decimal string `delta_bytes` only for complete sizes on both sides. A missing entry under an incomplete opposite parent is incomparable. |
| `analyze largest --snapshot FILE [--min-bytes N] [--limit N]` | Rank retained snapshot files. Defaults to 100 MiB and 100 rows, with a 1,000-row cap. |
| `analyze explain` | Required `--snapshot <FILE>` and `--node <NODE_ID>`; `--format <human|json>`; optional `--output`. One storage class. Size does not select a class or mark it disposable. Not a cleanup plan. |
| `analyze reveal` | Required `--snapshot <FILE>` and `--node <NODE_ID>`; `--format <human|json>`; optional `--output`. |
| `analyze trash-plan` | Required `--snapshot <FILE>`, one or more `--select <NODE_ID>`, and create-new `--output <FILE>`. |
| `analyze trash-preview` | Required `--plan <FILE>`; `--format <human|json>`; optional `--output`. |
| `analyze trash-execute` | Required `--plan <FILE>`, preview digest, and `--confirm`; `--format <human|json>`; optional `--output`. Moves nodes to the Recycle Bin. |
| `status snapshot` | `--process-limit <1..100>` (default `15`); `--format <human|json>`; optional `--output`. |
| `status live` | Single-core CPU above `--high-cpu-percent` (default 80) for `--high-cpu-seconds` (default 12) marks a live process.  `--interval <1..60>` (default `2`), `--process-limit <1..100>` (default `15`), `--format <human|ndjson>`; optional `--output` only with NDJSON. Human streaming requires interactive stdout. |
| `status health` | `--process-limit <1..100>` (default `15`); `--format <human|json>`; optional `--output`. Names evidence from one snapshot. CPU load is not a system fault. No score. |
| `status process plan` | Required `--pid <PID>`, `--creation-time <FILETIME>`, `--name <NAME>`, and create-new `--output <FILE>`. Binds identity. Does not terminate a process. |
| `status process preview` | Required `--plan <FILE>`; `--format <human|json>`; optional `--output`. Includes data-loss text. |
| `status process terminate` | Required `--plan <FILE>`, preview digest, and `--confirm`; `--format <human|json>`; optional `--output`. Rechecks the bound identity, saves durable Started before dispatch and a terminal in Status history. Initial history failure refuses; terminal failure reports unknown. No elevation or automatic retry. |
| `status keep-awake run` | Required `--duration-ms <1..43200000>`, `--owner <OWNER>`, and `--confirm`; `--format <human|json>`; optional `--output`. Prints one lease document with a loopback endpoint, then holds that token until stop, expiry, cancel, or owner exit. Does not change a persistent power plan. |
| `status keep-awake status` | Required `--endpoint <ENDPOINT>`, `--token <TOKEN>`, and `--owner <OWNER>`. |
| `status keep-awake stop` | Required `--endpoint <ENDPOINT>`, `--token <TOKEN>`, and `--owner <OWNER>`. Releases only that token. |
| `history list` | Optional `--domain <clean|software|optimize|status>`; `--limit <1..1000>` (default `100`); `--format <human|json>`; optional `--output`. |
| `history show` | Required `--operation-id <ID>`; `--format <human|json>`; optional `--output`. |
| `history totals` | Known Recycle Bin bytes, unknown move sizes, removed apps and completed maintenance. A partial total reports its lower bound and exits 5. Supports `--format human/json` and `--output`. |

Analyze checks current Clean ownership when building, previewing and confirming a Recycle Bin plan. A registered Windows browser or communication cache stays view-only even when the application is running or its activity is unknown. If the registration disappears, a saved observation or plan still blocks the previously identified cache and any selected ancestor. An ordinary sibling remains independently selectable.

A redirected Downloads folder can contain a verified old MSI outside the user profile. Selecting that file or its ancestor requires a fresh Clean review. An independent file remains separately selectable. Conda owns only archives listed by its verified dry-run. Mise also owns its verified `env-cache` and `task-artifacts` state directories. A tool-owned generated tree retains its outer rule ID when a copied project has its own markers.

## Machine output and exit classes

`analyze overview` omits missing locations. A reported location with an unknown size gives the report outcome `partial` and exit code 5 in both human and JSON formats. If every reported size is measured or a stated lower bound, the command exits 0.

JSON uses `{schema_version, command, outcome, data, warnings, error}`. NDJSON
contains one complete versioned event per line with an operation id and
monotonic sequence. Machine keys, enum values, codes, plans, digests, and audit
records are locale-neutral. Results use stdout or the selected output file;
progress and diagnostics use stderr.

| Exit | Meaning |
| ---: | --- |
| 0 | Success or graceful stdout pipe closure (see [Saving action results](#saving-action-results)). |
| 2 | Usage, TTY, or option conflict. |
| 3 | Stale or invalid authority. |
| 4 | Unavailable, unsupported, or permission denied. |
| 5 | Truthful partial result. |
| 6 | Failure or unknown after dispatch, including non-broken-pipe I/O. |
| 130 | Canceled before dispatch. |

See [CLI migration](/guide/cli-migration) for the breaking transition from the
0.2 command surface.

## Generated parser manifest

This block is generated from the canonical Clap tree and exact-tested in both
language references. Do not edit it independently.

<!-- cli-contract-manifest:start -->
```text
devsweep|subcommands=analyze,clean,completion,doctor,history,optimize,software,status|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--version[action=version;names=-;required=false;default=-;values=-;range=-]|constraints=bare_stdin_stdout_tty,language_session_only
devsweep clean|subcommands=ai,execute,plan,preview,protect,review,roots,rules,scan|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep clean scan|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--rescan-target[action=set;names=TARGET_ID;required=false;default=-;values=-;range=-];--root[action=append;names=PATH;required=false;default=.;values=-;range=-];--saved-roots[action=set_true;names=-;required=false;default=-;values=-;range=-];--scope[action=set;names=SCOPE;required=false;default=all;values=projects,global,all,downloads;range=-]|constraints=language_human,create_new,rescan_single_project_root,root_saved_roots_conflict,downloads_known_folder
devsweep clean review|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--limit[action=set;names=N;required=false;default=100;values=-;range=1..1000];--observation[action=set;names=FILE;required=true;default=-;values=-;range=-];--offset[action=set;names=N;required=false;default=0;values=-;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--project[action=set;names=PATH;required=false;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,exact_absolute_project,filter_before_paging
devsweep clean plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--observation[action=set;names=FILE;required=true;default=-;values=-;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--select[action=append;names=TARGET_ID;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep clean preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep clean execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep clean roots|subcommands=add,list,remove|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep clean roots list|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep clean roots add|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--path[action=set;names=PATH;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,confirm
devsweep clean roots remove|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--path[action=set;names=PATH;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,confirm
devsweep clean protect|subcommands=add,list,remove|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep clean protect list|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep clean protect add|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--path[action=set;names=PATH;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,confirm
devsweep clean protect remove|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--path[action=set;names=PATH;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,confirm
devsweep clean rules|subcommands=list,show|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep clean rules list|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep clean rules show|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--id[action=set;names=RULE_ID;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep clean ai|subcommands=execute,plan,preview,recovery-list,restore-plan,scan|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep clean ai scan|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--home[action=set;names=PATH;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--provider[action=set;names=PROVIDER;required=false;default=-;values=claude-code,codex,cursor,github-copilot-cli,cursor-agent;range=-]|constraints=language_human,create_new
devsweep clean ai plan|subcommands=-|options=--class[action=set;names=CLASS;required=true;default=-;values=regenerable_cache,superseded_version,session_archive,worktree,installed_tool;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--scan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep clean ai preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep clean ai execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep clean ai recovery-list|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--home[action=set;names=PATH;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep clean ai restore-plan|subcommands=-|options=--bundle[action=set;names=ID;required=true;default=-;values=-;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--home[action=set;names=PATH;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software|subcommands=inventory,leftovers,plan,preview,startup,uninstall,updates|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep software inventory|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--search[action=set;names=TEXT;required=false;default=-;values=-;range=-];--source[action=set;names=SOURCE;required=false;default=all;values=all,arp,msi,msix;range=-]|constraints=language_human,create_new
devsweep software plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--inventory[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--select[action=append;names=SOFTWARE_ID;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software uninstall|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep software updates|subcommands=check,execute,plan,preview|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep software updates check|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--inventory[action=set;names=FILE;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep software updates plan|subcommands=-|options=--available-version[action=append;names=VERSION;required=true;default=-;values=-;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--package-id[action=append;names=PACKAGE_ID;required=true;default=-;values=-;range=-];--provider[action=set;names=PROGRAM;required=false;default=winget;values=-;range=-];--source[action=append;names=SOURCE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software updates preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--provider[action=set;names=PROGRAM;required=false;default=winget;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software updates execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-];--provider[action=set;names=PROGRAM;required=false;default=winget;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep software startup|subcommands=execute,hive-execute,hive-plan,hive-preview,list,plan,preview,restore-execute,restore-plan,restore-preview|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep software startup list|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep software startup plan|subcommands=-|options=--enabled[action=set;names=ENABLED;required=true;default=-;values=-;range=-];--entry[action=set;names=ENTRY_ID;required=true;default=-;values=-;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software startup preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software startup execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep software startup hive-plan|subcommands=-|options=--enabled[action=set;names=ENABLED;required=true;default=-;values=-;range=-];--entry[action=set;names=ENTRY_ID;required=true;default=-;values=-;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--hive[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software startup hive-preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--hive[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software startup hive-execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--hive[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep software startup restore-plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--report[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software startup restore-preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--hive[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software startup restore-execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--hive[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep software leftovers|subcommands=execute,plan,preview,registry-execute,registry-plan,registry-preview,registry-restore-execute,registry-restore-plan,registry-restore-preview,scan|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep software leftovers scan|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--inventory[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--select[action=append;names=SOFTWARE_ID;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep software leftovers plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--inventory[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--select[action=append;names=CANDIDATE_ID;required=true;default=-;values=-;range=-];--software-id[action=set;names=SOFTWARE_ID;required=true;default=-;values=-;range=-];--uninstall-operation[action=set;names=OPERATION_ID;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software leftovers preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--inventory[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software leftovers execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--inventory[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep software leftovers registry-plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--key[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software leftovers registry-preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--key[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software leftovers registry-execute|subcommands=-|options=--backup[action=set;names=FILE;required=true;default=-;values=-;range=-];--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--key[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep software leftovers registry-restore-plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--report[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep software leftovers registry-restore-preview|subcommands=-|options=--backup[action=set;names=FILE;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--key[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep software leftovers registry-restore-execute|subcommands=-|options=--backup[action=set;names=FILE;required=true;default=-;values=-;range=-];--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--key[action=set;names=FILE;required=true;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep optimize|subcommands=health,list,plan,preview,run,updates|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep optimize list|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep optimize plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--operation[action=append;names=OPERATION_ID;required=true;default=-;values=-;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep optimize preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep optimize run|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep optimize health|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep optimize updates|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze|subcommands=compare,explain,largest,list,overview,reveal,roots,scan,trash-execute,trash-plan,trash-preview|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep analyze scan|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--root[action=set;names=PATH;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze overview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze roots|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--root[action=append;names=PATH;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze list|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--limit[action=set;names=LIMIT;required=false;default=100;values=-;range=1..1000];--node[action=set;names=NODE_ID;required=true;default=-;values=-;range=-];--offset[action=set;names=OFFSET;required=false;default=0;values=-;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--snapshot[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze compare|subcommands=-|options=--after[action=set;names=FILE;required=true;default=-;values=-;range=-];--before[action=set;names=FILE;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--limit[action=set;names=LIMIT;required=false;default=100;values=-;range=1..1000];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze largest|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--limit[action=set;names=LIMIT;required=false;default=100;values=-;range=1..1000];--min-bytes[action=set;names=BYTES;required=false;default=104857600;values=-;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--snapshot[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze explain|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--node[action=set;names=NODE_ID;required=true;default=-;values=-;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--snapshot[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze reveal|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--node[action=set;names=NODE_ID;required=true;default=-;values=-;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--snapshot[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep analyze trash-plan|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--select[action=append;names=NODE_ID;required=true;default=-;values=-;range=-];--snapshot[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new,input_output_distinct
devsweep analyze trash-preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep analyze trash-execute|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep status|subcommands=health,keep-awake,live,process,snapshot|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep status snapshot|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--process-limit[action=set;names=PROCESS_LIMIT;required=false;default=15;values=-;range=1..100]|constraints=language_human,create_new
devsweep status live|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,ndjson;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--high-cpu-percent[action=set;names=HIGH_CPU_PERCENT;required=false;default=80;values=-;range=1..6400];--high-cpu-seconds[action=set;names=HIGH_CPU_SECONDS;required=false;default=12;values=-;range=1..3600];--interval[action=set;names=INTERVAL;required=false;default=2;values=-;range=1..60];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--process-limit[action=set;names=PROCESS_LIMIT;required=false;default=15;values=-;range=1..100]|constraints=language_human,create_new,human_tty_output_conflict
devsweep status health|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--process-limit[action=set;names=PROCESS_LIMIT;required=false;default=15;values=-;range=1..100]|constraints=language_human,create_new
devsweep status process|subcommands=plan,preview,terminate|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep status process plan|subcommands=-|options=--creation-time[action=set;names=FILETIME;required=true;default=-;values=-;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--name[action=set;names=NAME;required=true;default=-;values=-;range=-];--output[action=set;names=FILE;required=true;default=-;values=-;range=-];--pid[action=set;names=PID;required=true;default=-;values=-;range=-]|constraints=plan_only,no_language,no_format,create_new
devsweep status process preview|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct
devsweep status process terminate|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--plan[action=set;names=FILE;required=true;default=-;values=-;range=-];--preview-digest[action=set;names=DIGEST;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,input_output_distinct,digest_confirm,no_prompt
devsweep status keep-awake|subcommands=run,status,stop|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep status keep-awake run|subcommands=-|options=--confirm[action=set_true;names=-;required=true;default=-;values=-;range=-];--duration-ms[action=set;names=DURATION_MS;required=true;default=-;values=-;range=1..43200000];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--owner[action=set;names=OWNER;required=true;default=-;values=-;range=-]|constraints=language_human,create_new,confirm
devsweep status keep-awake status|subcommands=-|options=--endpoint[action=set;names=ENDPOINT;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--owner[action=set;names=OWNER;required=true;default=-;values=-;range=-];--token[action=set;names=TOKEN;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep status keep-awake stop|subcommands=-|options=--endpoint[action=set;names=ENDPOINT;required=true;default=-;values=-;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-];--owner[action=set;names=OWNER;required=true;default=-;values=-;range=-];--token[action=set;names=TOKEN;required=true;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep history|subcommands=list,show,totals|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,create_new
devsweep history list|subcommands=-|options=--domain[action=set;names=DOMAIN;required=false;default=-;values=clean,software,optimize,status;range=-];--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--limit[action=set;names=LIMIT;required=false;default=100;values=-;range=1..1000];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep history show|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--operation-id[action=set;names=ID;required=true;default=-;values=-;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep history totals|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];--output[action=set;names=FILE;required=false;default=-;values=-;range=-]|constraints=language_human,create_new
devsweep completion|subcommands=-|options=--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-];<shell>[action=set;names=SHELL;required=true;default=-;values=powershell,bash,zsh,fish;range=-]|constraints=script_stdout,no_language
devsweep doctor|subcommands=-|options=--format[action=set;names=FORMAT;required=false;default=human;values=human,json;range=-];--help[action=help;names=-;required=false;default=-;values=-;range=-];--language[action=set;names=LANGUAGE;required=false;default=-;values=en,zh-CN;range=-]|constraints=language_human,read_only_stdout
```
<!-- cli-contract-manifest:end -->

## Review Windows Installer files in Downloads

Run `devsweep clean scan --scope downloads` to inspect eligible direct files in the current Downloads known folder. This scope accepts no project roots or rescan target. Neither the default nor `--scope all` includes it. Use `--format json` and select an individual target with `clean plan` to preview its move.
