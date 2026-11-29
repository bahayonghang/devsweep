# TUI action review

Implementation `3807e7f0688f7726b3099d662945f8e26759ecb0` and batch-catalogue fix `85950aabde07c9bd4802e69d373c599dbd45641e` on `codex/issue-35`. [Issue #35](https://github.com/bahayonghang/devsweep/issues/35) adds controls for five existing services to the interactive terminal.

## Acceptance

| Area | Operation and observation |
| --- | --- |
| Largest files | The worker ranked files with the shared snapshot-only query. The retained snapshot fixture matched the core's largest row and produced no digest. In the real TUI a 12,345-byte file ranked ahead of a 3-byte file. |
| Analyze selection | Space marked two different nodes. The real TUI showed both filenames and a SHA-256 digest. The worker regression combined the analysis root and an eligible file, displayed the root refusal, changed the file after preview and rejected execution. The sentinel retained its replacement contents. In a separate run, two files protected by the profile boundary produced two `profile_root` refusals and no confirmation. |
| Reveal | The adapter sends the saved snapshot and focused node ID to the controlled Explorer service. The injected launcher verified the requested node. The worker returned a handoff result with no plan or digest. Acceptance did not open a foreground Explorer window. |
| Process termination | The protected-process reducer case suppressed preparation and confirmation. An injected process probe and recording killer exposed PID 12345 at FILETIME 100, then changed it to 200 under the same executable name. Confirmation of the old preview failed with zero killer calls. A new preview and explicit confirmation dispatched only (12345, 200). |
| Keep awake | The worker used the shared in-memory lease. Preview and wrong-digest confirmation produced zero power-backend calls. Confirmed start then explicit stop, leaving Status, and dropping the runtime owner each paired one recorded acquire with one release. The live Windows TUI displayed the one-hour lease preview without changing host power settings. |
| Optimize | Only executable catalogue actions can be marked. The isolated core batch adapter previewed `dns.flush` and `maintenance.clock_probe`. A stale digest produced zero Started records. A new confirmation returned independent outcomes, including the simulated adapter failure, and wrote the isolated audit. |
| History | The worker displayed all three cumulative values, preserving the lower-bound flag per measure. Its fixture yielded ≥19 B moved, two software uninstalls and ≥3 successful Optimize actions. Both native console runs reported zero bytes moved, zero uninstalls and zero successful operations in their empty fixture stores. |
| Keys and layout | F2 opens the current page's actions. Enter cannot confirm a host preview. Uppercase Y requires a current preview, and closing the panel clears it. English and Chinese 48 × 19 TestBackend cases exercised each page, History and the Status exit effect. F2 left the existing single-operation Optimize confirmation modal in control. |

## Native Windows runs

A hidden, process-owned 120 × 30 console launched the compiled `devsweep.exe` with no arguments and real stdin/stdout console handles. Each language used its own project, home, configuration, temporary directory and audit paths. The driver sent keys only to that console and read its active screen buffer.

Both runs opened Analyze, scanned the two files, queried largest files, marked both rows and reached the Recycle Bin preview. They opened the Status lease preview, then selected `dns.flush` and `maintenance.retrim` through the batch keyboard controls. Each batch preview showed DNS ready and retrim skipped because administrator privileges were required. The driver opened cumulative History and quit. Both processes exited with code 0, both files retained their original lengths, and the isolated audit paths contained zero journal records. Neither run pressed Y. The worker tests cover confirmed actions with isolated adapters.

The original native batch check stopped at one mark because the F2 panel navigated the eight-row V1 list. The regression `batch_keyboard_reaches_new_catalogue_rows_without_changing_the_v1_workbench` reproduced the failure. The batch panel now navigates the full published catalogue with its own cursor. The test also verifies that marking Settings rows has no effect and that returning to the V1 workbench preserves its cursor.

## Verification

| Check | Result |
| --- | --- |
| `just ci` | Passed on `85950aa` with 1,013 tests passed and five ignored. Four existing skips covered native Windows probes or benchmarks. The joint Analyze case was also ignored on this standalone commit. |
| `cargo test --locked -p devsweep-cli --lib tui::` | 128 passed on the standalone branch. The subsequent integration run is recorded below. |
| `cargo build --locked -p devsweep-cli --bin devsweep` | Passed. The native console runs used this binary on `85950aa`. |
| `npm ci` and `npm run docs:build` | Both passed with Node 22.23.5 and npm 10.9.11. VitePress rendered both guides. |

## Combined Analyze gate

The Windows test `analyze_review_mixed_clean_managed_selection_uses_the_shared_plan` drives the TUI reducer with three marks. It expects both a marked project's `node_modules` and its selected ancestor to show `clean_managed`, rule `node.node_modules` and the Clean review guidance. The same-name unowned directory must be the sole accepted item. On integration commit `6b683cab7dbe816e1837014319a1fe8a674d18a2` this case ran as a normal test. The preview contained the independent directory and refused the two overlapping selections with their Clean rule and the review guidance.

```sh
cargo test --locked -p devsweep-cli --lib analyze_review_mixed_clean_managed_selection_uses_the_shared_plan
```

The coordinator also exercised English and Simplified Chinese in separate native Windows 120 × 30 consoles at that commit. Space marked a regular entry and a project-owned `node_modules`, and P opened the preview. The regular item was accepted and the managed one was refused. Both sessions exited normally with no execution. Integrated Analyze CLI tests, 15 GPUI Analyze tests, all four native #28 navigation cases and the #30 native file-dialog retest passed.

The linked [English](../../../docs/guide/tui.md) and [Chinese](../../../docs/zh/guide/tui.md) guides describe the mode-specific keys, consent and results.

Two private Windows console sessions (120×30, English and Simplified Chinese) selected a managed `node_modules` and an ordinary file in the Analyze F2 review. After the mixed preview showed the refusal and digest, pressing `c` opened Clean and rescanned the fixture, showing its 64 KiB of dependencies. Both sessions exited with both fixture files intact. The reducer regressions check that the old selection and preview are cleared, review resources are released, and active work joins before the fresh scan starts.
