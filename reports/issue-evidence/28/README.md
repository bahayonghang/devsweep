# Analyze storage overview and Clean ownership

Windows native acceptance for implementation `fca31f7c313da24c7cb07de87d7ba5326c3b1837` on `codex/issue-28`.

## Native interactions

The production GPUI view ran on a private Win32 desktop with a 1482 × 1071 client area. The ignored Rust fixture supplied a real core overview and a single explicit project root to the normal Session. Each image is a full client capture after mouse input.

| Locale and theme | Input and observed state | Capture |
| --- | --- | --- |
| English, light | Opened Status through the Recycle Bin card and returned to Analyze. Clicked the Maven cache to open a fresh Clean landing, then returned to the overview. | [English light](./en-light.png) |
| 简体中文，浅色 | 从回收站卡片打开「状态」并返回，再从 Maven 缓存进入清理首页，点击「分析」返回概览。 | [中文浅色](./zh-light.png) |
| English, dark | Opened the project from the location card, then focused the managed directory in the treemap. The focused directory showed its rule ID and zero recycle selections. Clicking its rule link then reached a fresh Clean landing. | [English dark](./en-dark.png) |
| 简体中文，深色 | 点击位置卡打开项目，再点击树图中的依赖目录。界面显示 `node.node_modules`，回收站选中数为零。随后点击规则链接进入空的清理首页。 | [中文深色](./zh-dark.png) |

The light scenes show 28.2 KB for Home excluding AppData, 100 KB for AppData after the Status visit and a lower bound of 11.5 KB for old downloads. The smaller locations display their containing category. The Windows shell supplied the live Recycle Bin size across volumes. The UI led to its read-only Status destination. No bin was emptied. In the dark scenes the managed tree contained 132 KB, while an ordinary tree contained 40.0 KB.

## Reproduce the native fixture

Build the test executable from `desktop-gpui` with `cargo test --locked --no-run --target-dir dist/goal-gpui-test`. Start the `devsweep_gpui_spike-*.exe` test binary with arguments `native_analyze_storage_overview --ignored --nocapture`. Give each invocation its own temporary directory whose last component begins with `devsweep-overview-`. The table gives environment values relative to that directory.

| Variable | Value |
| --- | --- |
| `DEVSWEEP_OVERVIEW_FIXTURE` | Absolute temporary directory |
| `DEVSWEEP_OVERVIEW_SCENE` | `en:light`, `en:dark`, `zh:light` or `zh:dark` |
| `USERPROFILE`, `HOME` | `Home` |
| `LOCALAPPDATA`, `APPDATA` | `Home/AppData/Local`, `Home/AppData/Roaming` respectively |
| `TEMP`, `TMP` | `Home/AppData/Local/Temp` |
| `PROGRAMDATA`, `CARGO_HOME`, `PATH` | `ProgramData`, absent `no-cargo`, empty `no-tools` respectively |

The child environment inherited Windows system and architecture variables. It used these fixture paths for user and provider data. Create the parent directories and the following files. The MSI timestamp was 91 days before capture.

| Fixture file | Bytes |
| --- | ---: |
| `Home/.codex/config` | 4,100 |
| `Home/.m2/repository/item` | 13,000 |
| `Home/Downloads/archive.msi` | 11,776 |
| `Home/AppData/Local/Temp/data` | 17,920 |
| `Home/AppData/Local/wsl/distro/ext4.vhdx` | 19,000 |
| `project/package.json` containing `{}` | 2 |
| `project/node_modules/pkg/data` | 135,168 |
| `project/ordinary/item` | 40,960 |

## Acceptance

- The real CLI subprocess fixture `analyze_overview_reports_disjoint_totals_old_downloads_and_review_destinations` checks exit codes, English and Chinese human output and a common JSON contract. Home contained 91 bytes excluding 36 bytes of AppData. The 90-day lower bound was 11 bytes. It also measured a 19-byte WSL disk, a 23-byte Hyper-V disk, a 7-byte AI home and a Maven cache. The absent Cargo home was omitted. Files remained present.
- The same fixture scanned a marked and an unmarked `node_modules`, checked the list and explanation in both languages, then passed three selections to the actual CLI. Only the ordinary directory entered the accepted preview. The marked directory and its selected ancestor both had the `clean_managed` refusal and `node.node_modules` rule. `missing_is_omitted_and_invalid_measurement_is_unknown` separately covers unsuccessful measurement.
- `clean_owned_node_and_selected_parent_stay_out_of_analyze_trash` originally accepted all three nodes. The regression now records only the ordinary node with a fake trash adapter. `clean_marker_added_below_selected_parent_invalidates_the_preview` adds a marker underneath an already previewed selected ancestor. Fresh preview refuses it, the old digest fails at confirmation and the fake adapter receives zero moves.
- `clean_managed_analyze_node_is_visible_and_cannot_be_checked` uses the desktop Session with the same marked/unmarked directory pattern, a live preview and a recording execution callback. `clean_handoff_is_visible_in_both_narrow_layouts_and_requests_a_fresh_scan` drives both 58 × 18 TUI locales with fake worker events, follows the Clean shortcut, and checks the fresh job and empty selection. Existing cancellation tests check terminal worker joins and teardown.
- At test commit `6d9c2b311ceca058f452fefa63ae682f0bb3af9b`, `cargo test --locked -p devsweep-cli english_and_chinese_references_exactly_match_the_clap_manifest`, `just ci` and `just gpui` passed in sequence. The core suite passed 699 tests with three ignored. The desktop binary passed 271 with six ignored, plus four material-gallery tests. The native fixture was separately run four times. The bilingual VitePress build passed on Node 22.23.5. The test-only commit uses the locale environment to verify JSON under each language, preserving the CLI contract for human language overrides.

The Windows implementation calls the read-only [SHQueryRecycleBinW API](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shqueryrecyclebinw). The Windows Mole release notes describe its Analyze disk map and explicit project-folder cleanup option. The detailed categories and authorization boundaries above follow the DevSweep ticket. [Mole for Windows releases](https://mole.fit/windows/releases)


## Cross-ticket verification

At `6b683cab7dbe816e1837014319a1fe8a674d18a2`, the coordinator ran the mixed-selection TUI test with #35 enabled. Only the ordinary sibling reached preview. The marked directory and selected ancestor carried `clean_managed`, their rule ID and the fresh-review guidance. English and Simplified Chinese 120 × 30 native consoles accepted the regular item, refused the project-owned `node_modules` after Space/P, and exited without executing. The integrated Analyze CLI tests, 15 GPUI Analyze tests, all four #28 native navigation cases and the #30 native file-dialog retest passed. [TUI run and command](../35/README.md#combined-analyze-gate)

| Case | Observation on Windows |
| --- | --- |
| #12, #21 and #28 at `443456573ebeba148e8fb073629f0d56f1b5ad96` | Before the change, a real MSI renamed to `.data` was accepted and a copied Node project inside Composer’s claimed `vendor` was reported as `node.node_modules`. The 14 saved-plan tests passed after the change. The real Clean scanner confirmed the generated and handwritten Composer cases. The outer rule stayed `composer.vendor` on its inspect-only tree. Removing the Composer marker exposed the nested Node rule. |
| Redirected Downloads | The fixture redirected Downloads outside the profile. A genuine old MSI and its selected ancestor carried `windows.downloads.old_msi`. The renamed text file, recent MSI, nested MSI and independent file were accepted by the fixture trash adapter. Redirecting Downloads between preview and confirmation invalidated the old digest and retained the newly covered file. The 90-day storage row produced no MSI selection or plan. |
| Current account Downloads | The location-only native probe resolved `C:\Users\lyh\Downloads` without listing entries. On this machine `RegGetValueW` returned 48 bytes for 22 path characters followed by two NULs when expanding the default registration. Both one and two terminal NULs decode correctly. Missing termination and nonzero text after a NUL are rejected. All three Downloads-native tests passed, including the direct-child and 14-day timestamp boundary fixture. |
| #14 and #28 at `f8d58d497fa2581e14f25971b36fc3956bfbbaba` | The real CLI initially labeled all of Conda’s `pkgs` as `conda.tarballs` and missed mise’s state caches. Both provider fixture tests passed after the change. Conda reported seven archive bytes, kept the extracted package and unlisted archive independent, then refused the new archive when the dry-run changed after preview. Mise covered `env-cache` and `task-artifacts` plus their selected ancestor, and kept `history/keep` independent. |

Reproduce the read-only path check and the isolated behavioral fixtures from the repository root:

```sh
cargo test --locked -p devsweep-core --lib scan::downloads::native::tests:: -- --include-ignored --nocapture
cargo test --locked -p devsweep-core --lib analysis::saved::tests::
cargo test --locked -p devsweep-cli --test provider_authority owner_cache::analyze_
```

The Downloads check queries the current Windows account’s folder location. The installer observations and all recorded trash moves use temporary fixture files. The native probe is opt-in because an account can have a missing or inconsistent Downloads registration.


The 90-day overview fixture `old_downloads_measure_the_redirected_folder_only_by_mtime` put five old bytes under the conventional home path and three in the redirected Downloads folder. The original projection selected the conventional path. The updated row reported three bytes as a lower bound and excluded a recently modified file. It kept the Analyze destination, with neither a Clean rule nor a selection. A missing redirected folder omitted the row; an invalid registration produced unknown size with no path. Explicitly substituted profile directories stay isolated from the signed-in account's folders during the CLI and desktop fixtures.

```sh
cargo test --locked -p devsweep-core --lib analysis::overview::tests::
```

## Canceling Cargo discovery

Analyze carries the scan cancellation flag into the frozen Cargo metadata query for each manifest. A Windows run with two nested manifests and a process recorder observed zero launches when cancellation preceded the scan. Canceling while the first query was running returned a canceled scan after one launch and skipped the parent manifest. The regression `canceled_analysis_leaves_cargo_ancestors_unqueried` checks the pre-canceled case.

## Registered Windows profile caches

At `6d17664a83cc8c6e83171a9fc0eda073999f69f3`, the Windows CLI scanned an isolated Opera profile with separate Local and Roaming directories. A private `opera.exe` fixture process ran while the selected profile's cache stayed unchanged. After the snapshot, and on the first scan while the process was already running, the mixed preview refused the registered cache, its payload and its parent with `clean_managed` and `windows.opera.cache`. Both an ordinary nested `Cache` and a hand-created unregistered `Profile 1/Cache` remained selectable. English and Simplified Chinese previews sent all three refused nodes to Clean.

Removing the registration before plan creation preserved the same three refusals. Removing it after the original preview also preserved its digest for the wholly refused selection. Confirming that plan moved zero nodes and left every fixture payload in place. The core regression also covered Chrome Beta, Discord, an unknown owner, sparse snapshot annotations and ownership first observed at plan time. The unknown owner and Discord installation registration used deterministic test inputs.

```sh
cargo test --locked -p devsweep-core --lib analyze_retains_registered_cache_ownership
```

The full core library suite passed 738 tests with four ignored. Clippy passed for all core targets, and VitePress built the bilingual reference with Node 22.23.5.
