# Windows Downloads installer review

The source under test was `65626d93f5ad6503744a7f2348755bfbfbf6ad38` on Windows. The first implementation was `45aaf05df35fa6369a93bfda871964cb5c8a1240`. The explicit `downloads` scope applies only to the current user's Windows Downloads known folder.

## Fixture and CLI

The Windows Installer API created and committed a real MSI database named `Build Tools Installer.dat` (20 KiB). Each test process mapped HKCU and HKU to its own disposable registry subtree. Its test profile was on C: and its Downloads known folder was a Unicode directory on D:. Normal Windows known-folder resolution, file identity, timestamps, compound storage, MSI validation and shared occupancy probes all ran against these fixtures.

- `clean scan --scope downloads --format json` returned exactly the direct, idle MSI with `selected_by_default=false`. A 13-day-old database, a database in a subdirectory, one with an open handle, renamed text, a genuine compound-storage file without the MSI root class, and non-installer files named `.exe`, `.zip` and `.iso` were omitted. The busy file produced partial coverage. Human scans in English and Simplified Chinese displayed that partial result. The JSON target matched in both locales.
- Default `clean scan` omitted the review. The explicit scope rejected `--root`, `--saved-roots` and `--rescan-target` with exit 2. Planning without `--select` also returned exit 2. An exact selection produced one saved target, and preview returned a live `sha256:` digest.
- After preview, an open handle, a share-denied handle, a changed known-folder registration, a replacement with the same bytes, or new timestamps each made CLI preview refuse with exit 6. The files remained in place. The per-process fixture launcher linked the same `devsweep::run()` entry used by the shipping binary and installed only the registry override before invoking it.
- `direct_installer_is_unchecked_and_both_dates_must_reach_fourteen_days` accepts an age of exactly 14 days and rejects either timestamp being one millisecond newer. `downloads_saved_plan_revalidates_at_dispatch` uses a recording trash runner. It covers a user-protected parent, content overwritten in place at the original size and times, stale timestamps and file or folder identity, busy and inaccessible files, and a handle obtained during the durable Started write. All refusals left the source in place. A final eligible selection produced one move into the fixture's private destination.
- The first CLI test failed on the original parser because it rejected `--scope downloads`. The first native review also exposed a cache-regeneration message on the installer row. A focused bilingual desktop assertion reproduced it before the correction. The row now explains how to restore the installer from the Recycle Bin.

## Native desktop

The ignored `shell::tests::native_downloads_review` test opened the real GPUI Clean view. It checked the row identity against the fixture, the empty selection, refusal to preview an empty selection, and one explicitly selected target reaching a recording dispatch callback after preview. Each scene used a separate non-input Windows desktop. Mouse input went only to that test process's HWND. The screenshots show 1482 × 1071 client pixels.

| Window | Actual interaction and captured state |
| --- | --- |
| [English, light](en-light.png) | Switched to Project artifacts, then back to [Downloads](entry-en-light.png). Clicked Review installers, Review results, the installer checkbox, then the same checkbox again. The final selection returned to 0 B. |
| [English, dark](en-dark.png) | Clicked the installer checkbox, then Preview digest. One 20.0 KiB target was selected and Confirm move became available. |
| [简体中文，浅色](zh-light.png) | 连点两次安装包行的勾选框。选中时容量增加，取消后回到 0 B，列表保留该行。 |
| [简体中文，深色](zh-dark.png) | 先勾选安装包，再点“预览摘要”。界面显示已选 1 项和实时摘要，并等待确认。 |

The two dark windows displayed the same digest as the CLI for this fixture, `sha256:260ab1b1126b53e5fe8d8348d173215bdd85ba54bb6c116f533edc7205b90c68`. The driver closed all four windows before confirming a move.

## Gates and boundaries

- `just ci` passed with 1,036 tests passed and five ignored. The exact English and Chinese clap manifest comparison passed.
- `just gpui` ran after root CI. Formatting, Clippy with warnings denied, 276 tests and the release build passed. The standard test gate ignored 11 opt-in tests. The Downloads native case was exercised in four windows using the test executable from that gate; each child exited with one test passed.
- Node 22.23.5 with npm 10 completed `npm ci` and `npm run docs:build` for the English and Chinese site.

Only disposable data and a recording move backend were used. No installer was installed and no personal files were moved. Emptying the Recycle Bin remains outside C5. The cross-ticket compatibility fix for zero padding returned by `RegGetValueW` for expanded Windows folder paths is `443456573ebeba148e8fb073629f0d56f1b5ad96`; this branch's native captures use a literal redirected registration. On that shared fix, three Downloads tests passed, including terminal-padding and embedded-text cases, the 14-day boundary, and a native probe that resolved the default Downloads path without listing its contents. A separate fixture verified Analyze ownership for redirected Downloads and selected ancestors.
