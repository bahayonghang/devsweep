# Windows project artifact occupancy

Implementation `29a5c2ef1df68e3e7b9c3ce7c04a92a5d5c85400`. Human CLI rendering `c07d6ad88953efdfbcb0eaaf2b4a7197affc76d3`. TUI digest regression fixture `1bca6dab6d2028f9feabc06b7ec4bf78e71af54b`. All are local to `codex/issue-11` at acceptance.

## Native Clean review

On Windows, a separate Python process (PID 37260) kept the 6 B file `node_modules/example/lib/library.js` open. The same temporary project contained `package.json` and an idle 9 B `.next/cache/generated.js`. For each capture, `shell::tests::native_project_occupancy_review` scanned that explicit root through the Session worker, entered the production review page, and opened its own non-input Win32 desktop. The Session used in-memory preferences.

Each 1482 × 1071 client capture shows the state after two clicks. Clicking the occupied row focused it and left the selected total at 0 B. Clicking the idle cache selected 9 B, showed one of two targets selected, and enabled preview. The occupied checkbox stayed empty and its row named Python and PID 37260. The window closed before confirmation. The driver released the file and removed its project after the fourth capture.

| Language | Theme | Native capture |
| --- | --- | --- |
| English | Light | [Clean review](./en-light.png) |
| English | Dark | [Clean review](./en-dark.png) |
| 简体中文 | 浅色 | [清理审阅](./zh-light.png) |
| 简体中文 | 深色 | [清理审阅](./zh-dark.png) |

## Acceptance checks

| Criterion | Operation and observed result |
| --- | --- |
| Whole artifact and independent sibling | `cargo test --locked -p devsweep-cli --test project_occupancy` uses an independent real CLI process. The held deep file produced one root coverage record with status `busy`, inspect-only intent and the correct holder name and PID. Forced selection failed and created no plan. The sibling alone produced a plan. English and Chinese human scans exited 5 and displayed the holder. |
| Occupancy changed after scanning | Created a plan and obtained an idle preview digest, then opened a deep file. A new preview exited 4 with `project_artifact_busy`. Confirmed execution of the previously previewed plan exited 5 with the same per-target skip reason and retained the bytes. The core recording trash test `busy_after_preview_does_not_block_an_idle_sibling_move` checked a two-target plan with this change. Only the still-idle sibling reached the runner. |
| Incomplete enumeration | An exclusive Windows handle denied listing a nested directory. Scan produced `ownership_unknown`, preview exited 4 with `project_occupancy_unknown`, and execution with the earlier digest skipped the directory. A separate native directory-junction check retained the outside sentinel and left the idle sibling reviewable. |
| Incomplete file occupancy query | A native read-only mapped view remained live after closing both its file and mapping handles. The shared probe returned `owner_identity_unverified`. The scan exited 5, preview exited 4 and confirmed execution exited 5 with `project_occupancy_unknown`. The mapped file retained its original bytes. |
| Work limits | A held file below 258 nested directories yielded `path_limit`. The entire artifact stayed inspect-only and the sibling could be selected. The zero-duration budget test on an empty real directory yielded `time_limit`. |
| TUI and GPUI | A fake worker delivered the busy observation to the TUI reducer. Space selected nothing, the scan job completed and a 75 × 35 TestBackend rendered the reason and PID in both languages. The GPUI Session scanned a real occupied virtual environment. Click, Space, preview and confirmation could not dispatch it. After selecting the idle sibling, only that ID reached the fake dispatch. |
| Unix explicit selection | Alpine Linux on WSL2, UID 65534, with an open file in the deep project artifact. `unix_open_project_artifact_still_supports_explicit_selection_and_preview` passed. The shared unsupported-platform regression also passed under the same UID. Native macOS was not exercised. |

## Gates

The Windows directory guard was rechecked after the shared file-binding review. A metadata-only handle allowed a second open requesting DELETE access. Adding directory-list access made the second open fail with sharing violation 32 until the guard was dropped. Opening for rename and renaming the disposable directory then succeeded. The four `project_occupancy` CLI tests passed, covering deep file use, independent idle selection, a late holder, denied enumeration and the path budget. The core time-limit and mixed-sibling execution tests also passed. The shader and AI version consumers repeated their late-occupancy and budget checks. Directory guards belong to the #11 tree walk. The #9 single-file query supplies the individual holder records.

- `just ci` at `1bca6dab6d2028f9feabc06b7ec4bf78e71af54b` completed format, check, 969 passing tests with 3 ignored, and Clippy with warnings denied.
- `just gpui` completed format, Clippy, 268 passing tests with 3 ignored, and the Windows release build. The desktop and core sources were those of `29a5c2ef1df68e3e7b9c3ce7c04a92a5d5c85400`. The ignored #11 native entry point was separately executed in all four configurations above.
- Node 22 `npm ci` and `npm run docs:build` passed for the bilingual scan guides.

The published Mole for Windows 0.25 notes describe project artifact review and Recycle Bin behavior. This ticket follows the DevSweep specification and its shared file occupancy API. [Mole for Windows 0.25 release notes](https://mole.fit/windows/releases)
