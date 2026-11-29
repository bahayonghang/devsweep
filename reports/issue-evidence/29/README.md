# Analyze last-access evidence on Windows

Tested code `86d05e2b999ff4abf698ab65385159a235d1e573`. A private native Windows desktop ran the Analyze view against a newly scanned NTFS directory. Windows reported system-managed access updates enabled. The two fixture files had last-access timestamps set 21 and 6 days before the scan. The directory also contained an empty folder.

| Native interaction | English | 简体中文 |
| --- | --- | --- |
| Opened Largest files, then returned to Folder. The rows show 21 days, 6 days and unknown for the empty folder. | [Light](en-light.png) | [浅色](zh-light.png) |
| Opened Largest files. Both retained files (111 MiB and 104 MiB) show their respective ages. | [Dark](en-dark.png) | [深色](zh-dark.png) |

| Acceptance | Observation |
| --- | --- |
| Volume and subtree evidence | The policy and filesystem tests cover enabled, disabled and unavailable evidence. The walker uses the newest file time only for a fully observed subtree. Missing times, permission errors and truncated walks yield unknown. All 52 Analyze core tests passed. |
| Old V1 data | An older executable wrote a V1 snapshot without access fields and a saved plan for a disposable file. Both executables returned the same live preview digest. The new executable reported unknown for the old snapshot in English and Chinese. The saved-plan regression also exercises the embedded snapshot and strict identity validation. |
| CLI projection | `analyze_access_time_in_list_largest_and_explain_includes_legacy_unknown` invoked the real CLI against saved input for all three commands. Human rendering and the V1 JSON were checked. |
| Project gates | `just ci` passed (996 tests). `just gpui` passed its tests and release build. The four screenshots were captured using the opt-in native fixture on the tested commit. Node 22 `npm ci` and `npm run docs:build` passed. |
