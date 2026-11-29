# Terminal UI

Start the interactive terminal UI with bare `devsweep` from an interactive
stdin and stdout TTY:

```powershell
devsweep
```

From this repository:

```powershell
cargo run --locked --bin devsweep
```

`just dev` starts the same interactive entry point. `devsweep tui` exits 2.

The UI is an interactive view over the same scanning, planning, rule, and
execution contracts used by the CLI. It does not create a separate cleanup
policy. Bare invocation requires both stdin and stdout to be TTYs; redirected
streams exit 2 with `tty_required`.

## Use it for review

Use the UI to inspect scan results, size completeness, safety diagnostics, rule
information, and selected cleanup targets before deciding whether a saved plan
should be executed. Follow the key hints shown in the running UI; they are the
authoritative controls for the current build.

## Keep the safety boundary

The UI does not make cleanup implicit. Scanning remains observational. Any
execution path still depends on a validated plan, selected targets, a live
preview digest, and `--confirm` (or the matching in-UI confirmation).

For a scriptable or auditable workflow, use [scan](/guide/scan) to save an
observation, then follow the [saved-plan cleanup](/guide/clean) flow: exact
select, new plan, live preview digest, then confirm.

## Analyze, Status and Optimize actions

Press **F2** on one of these pages to open its actions. Use **↑/↓** to focus a row, **PgUp/PgDn** to scroll the results and **Esc** to return. The page shows which operations are available for the focused row.

| Page | Controls and results |
| --- | --- |
| Analyze | Run **s** on the main page first. **l** ranks up to 100 retained files by logical size and reports scan completeness. **r** asks Explorer to reveal the focused node. **Space** marks or unmarks a node. You can leave the panel to navigate other directories and mark more nodes in the same scan. **p** previews the saved Recycle Bin plan, listing accepted, refused and collapsed nodes. **c** opens Clean for a fresh review. |
| Status | Stop live sampling before starting a host action. **p** reviews the focused process, showing its PID, executable name, creation time and data-loss warning. Protected processes cannot be selected. **w** previews a one-hour keep-awake lease or offers to stop the active lease. Switching away from Status or exiting releases the lease. |
| Optimize | Use the arrow keys to browse the full maintenance catalogue. **Space** marks or unmarks executable operations in selection order. **p** previews the batch and displays each item's readiness. After confirmation the results list records the outcome of every item. |
| History | From the supporting menu (**?**, **o**, **h**), press **t** for cumulative Clean bytes moved, successful software uninstalls and successful Optimize operations. **≥** identifies a lower bound. |

The uppercase **Y** key confirms only the displayed live preview. Changing the selection or leaving the review clears confirmation. The service rechecks the digest and current identity before dispatch. Largest files and History are read-only. Reveal passes the selected node to the controlled Explorer handoff.
