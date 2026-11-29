# Compare saved Analyze snapshots

Tested commit `6ef34e882b5ebb1ccf17c159ec60d924141cfd5a`. The real CLI saved a baseline for a temporary NTFS folder named Archive. A second scan of the same folder found Documentation.txt had grown from 640 to 1,632 bytes, Export summary.csv had appeared and Retired index.dat had disappeared.

| Windows interaction at 1550 × 1025 | English | 简体中文 |
| --- | --- | --- |
| Returned to the folder, clicked Compare snapshot, entered the saved baseline in the Windows file picker and opened it. All four windows showed both scans complete and the same three differences, including +992 B. | [Light](en-light.png) · [Dark](en-dark.png) | [浅色](zh-light.png) · [深色](zh-dark.png) |

| Acceptance | Evidence |
| --- | --- |
| Identity and completeness | Core tests `compare_snapshots_requires_verified_roots_and_complete_sizes` and `compare_missing_paths_needs_the_opposite_parent_even_in_a_partial_scan` exercised normalized roots and paths, different local IDs, unknown or different volumes, truncated parents, bounded sizes, deterministic ordering and a capped result. A one-sided path required a complete opposite parent. |
| CLI output | `compare_saved_snapshots_reports_exact_changes_and_refuses_unknown_identity` ran real scans and comparisons. English and Chinese both reported +4 B. JSON contained the exact signed delta as a decimal string. Unknown volume, different volume and different normalized root each exited 2 with a distinct error code. |
| Desktop state | The native Session fixture rejected a stale result before showing the current comparison. The four interactions above reopened the baseline through the running application's picker. |
| Gates | `just ci` passed 1,007 tests. `just gpui` passed 270 binary tests and four example tests, then built the release binary. The bilingual CLI reference matched the clap manifest. Node 22 built the VitePress site. |
