# Cached Windows Update status

The production observation was tested at `9d814f35e78f6a5321f75e71ef9a3d1dddf1124b`. The native receipt used `90218a72181298ff68a38a7aee7aa1fe877d8fec`, which mounts the Optimize page with its selected theme.

| Acceptance | Operation and result |
| --- | --- |
| Independent evidence | The offline core test `offline_evidence_distinguishes_zero_positive_missing_and_denied` covered complete zero, positive count with restart access denied, a missing cache with a known reboot marker, wholly unavailable reads, and permission failures. Per-source restart evidence survives aggregation. |
| Local catalogue only | The Windows source checks the fixed local cache and last successful search, disables online search and automatic service upgrades, and accepts a successful search with zero warnings. The operation has no downloader, installer, or execution plan. A Windows test exercises the requirements for a count of zero. The underlying protocols and restart markers are documented in the [Optimize guide](../../../docs/guide/optimize.md). |
| Real CLI | `cached_windows_updates_are_observation_only` checked the catalogue JSON action class, English and Chinese list output, and exit 6 without a saved file for a plan selecting either Windows Update or disk health. The separately enabled `real_update_observation_returns_both_fields_in_json_and_both_languages` ran both human languages and JSON against the local Windows Update Agent and passed. Both fields were present. |
| Desktop | The Session test `update_observation_has_no_batch_or_dispatch_authority` exercised the observation separately from maintenance selection and dispatch. The native fixture supplied three cached updates and a registry read denied. In four independent 1075 × 775 Win32 windows the operator driver clicked the observation, captured the expanded results, and clicked again to dismiss. The page showed zero selected and the review button stayed disabled. |
| Gates | `just ci`, the explicit bilingual clap-manifest test, `just gpui` including the release build, and the Node 22 documentation build passed. |

| Language | Light | Dark |
| --- | --- | --- |
| English | [Expanded observation](en-light.png) | [Expanded observation](en-dark.png) |
| 简体中文 | [展开观察结果](zh-light.png) | [展开观察结果](zh-dark.png) |
