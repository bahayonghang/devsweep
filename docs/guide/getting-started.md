# Getting Started

DevSweep is a Rust CLI for planning and executing developer-workspace cleanup.
It is designed around reviewable plans rather than implicit deletion.

## Shell completion

Generate a script with the installed CLI. Regenerate it after changing DevSweep versions.

| Shell | Install for your user |
| --- | --- |
| PowerShell | Run `devsweep completion powershell > "$HOME/devsweep-completion.ps1"` and add `. "$HOME/devsweep-completion.ps1"` to your PowerShell profile (`$PROFILE`). |
| Bash | Run `devsweep completion bash > ~/.devsweep-completion.bash` and add `source ~/.devsweep-completion.bash` to `~/.bashrc`. |
| Zsh | Create `~/.zfunc` and run `devsweep completion zsh > ~/.zfunc/_devsweep`. Put `fpath=(~/.zfunc $fpath)` before `autoload -Uz compinit && compinit` in `~/.zshrc`. |
| Fish | Run `mkdir -p ~/.config/fish/completions`, then `devsweep completion fish > ~/.config/fish/completions/devsweep.fish`. With a custom configuration directory, use its `completions/` folder. |

Open a new shell and type `devsweep ` followed by Tab.

## Prerequisites

- Rust 1.88.0 or later to build from this repository.
- Node.js only when serving or building this documentation site.

This repository contains a small `process_fixture` test binary as well as the
main program. Select `devsweep` explicitly when using `cargo run`.

## Build and inspect the CLI

```powershell
just build
cargo run --locked --bin devsweep -- --help
```

The shipped roots are `clean`, `software`, `optimize`, `analyze`, `status`, `completion`, and
`history`. There is no root `tui`, `scan`, `inventory`, `protect`, or `rules`
command. The [CLI reference](/reference/cli) lists arguments. If you still have
old invocations, use the labeled [CLI migration](/guide/cli-migration) table; it
is not a current tutorial.

## Create a first plan

Scan, save the observation, then write a **new** plan from exact target IDs:

```powershell
cargo run --locked --bin devsweep -- clean scan --root . --scope all --format json --output observation.json
cargo run --locked --bin devsweep -- clean review --observation observation.json
```

Copy a selectable target's full ID from the review or `data.plan.targets[].id`
in the saved scan. Replace `TARGET_ID` below, keeping the original observation:

```powershell
cargo run --locked --bin devsweep -- clean plan --observation observation.json --select TARGET_ID --output plan.json
```

The observation file is a scan report (often wrapped in the machine envelope).
It is **not** an executable plan. `clean preview` and `clean execute` require
the new plan file. Read [plans and reports](/reference/plan-and-report) before
editing or reusing either document.

## Preview before execution

Preview is the dry-run. It calculates a live `sha256:` digest and performs no
cleanup:

```powershell
cargo run --locked --bin devsweep -- clean preview --plan plan.json
```

Execute only after that live digest and `--confirm`. Inspect the contract with
`--help`; do not run execute as a first-run command:

```powershell
cargo run --locked --bin devsweep -- clean execute --help
```

```powershell
cargo run --locked --bin devsweep -- clean execute --plan plan.json --preview-digest sha256:DIGEST --confirm
```

There is no `--execute` flag and no `--audit-log` path. Permanent deletion,
Docker cleanup, and Cargo-home cleanup stay disabled.

## Open the interactive interfaces

The TUI is bare `devsweep` from an interactive stdin/stdout TTY:

```powershell
cargo run --locked --bin devsweep
```

`devsweep tui` is rejected (exit 2). `just dev` currently still passes `tui`;
that recipe is a later release-contract fix, not the current tutorial.

```powershell
just docs
```

`just docs` starts this VitePress site; run `npm ci` first when the
documentation dependencies are not installed.

```powershell
just gpui-dev
```

`just gpui-dev` starts the GPUI desktop window from the repository root.

The five mode tabs keep their labels at the minimum window size. Switch with
Alt+Left or Alt+Right, open the menu with F10, and use Tab or Shift+Tab to
move focus. Enter or Space activates the focused control. In [Clean](./clean.md),
choose a folder before scanning projects.

After previewing a change, check the target and click the button that names
the action, such as **Confirm move to Recycle Bin**. You can also Tab to that
button and press Enter or Space, or invoke it with a screen reader. Enter in a
search field or on a list row does not confirm a change. If you change the
selection, preview it again.

While a change is running, wait for its result before closing the window or
choosing **Exit** in the tray. Canceling does not undo work already started.
When no change is running, closing the window exits by default. If you chose
to stay in the tray, the window hides instead, provided the tray is available.

**Status** and the tray panel share one sampler. **Pause** freezes the main
readings and trends, even if you minimize and restore the window. The open
tray panel still gets new readings. The tray icon alone does not keep sampling
active. If sampling stops unexpectedly, open **Status** and choose **Resume**.

Check the sample time and window before comparing readings. Trend peaks cover
up to 60 observations. Missing or stale values leave gaps. System CPU covers
all logical cores, but a process using two full cores reads 200%. A high CPU
label means consecutive samples exceeded 80% of one core for at least 12 seconds.
The system count, sampled processes and search matches can differ. For processes
with the same name, check the PID and creation time in the separate review.
**Keep awake** also opens a review, even from the tray.

If a read cannot start or stops unexpectedly, retry on the same page. In Software,
use **Refresh**. Missing icons do not prevent you from reading the list. After
30 minutes the desktop requests cancellation of a read and waits for it to stop.

For a change, “still waiting” does not mean cancellation. DevSweep keeps the
action locked until the worker finishes and never retries it automatically. If
the result is unknown after dispatch, check History and the affected files or
application before deciding whether to start a new review.

If you switch pages during a software update, check **History** for the result
of each package. **This session** keeps the last 20 receipts. A batch counts
as one receipt, regardless of how many packages it contains. These entries
are not persisted audit records.

## Save preferences and check results

Open **Settings** to change appearance, text, motion or what happens when you
close the main window. Windows high contrast takes priority. If a saved font
is missing, the app uses its default without erasing the saved name. A motion
preference does not change a static screen. **Choose font** moves focus to
the search box. **Esc** closes the list and returns to **Choose font**.

Choose **Save** to keep your edits. You can continue typing or switch pages
while DevSweep writes. Choose **Save** again to include later changes. If a
write fails, check the unsaved fields and the storage error, then choose
**Retry save**. Completed fields do not need to be written again.

Use **Settings → Diagnostics** for the same local report as `devsweep doctor`.
Focus starts on **Back**. Press **Tab** to reach **Copy report** and the
individual checks. The copy includes missing, denied and unverified permissions.
**Esc** returns focus to **Diagnostics** in Settings.

Press **F10** to open **Protection**, **Rules** or **History**. Each page
keeps its own search and scroll position. **Tab** and **Shift+Tab** reach full
paths and explanations. In **History**, use **Refresh** after a read error.
Partial results and lower bounds describe available evidence only. Missing
final records never confirm success. History cannot authorize a new change.
