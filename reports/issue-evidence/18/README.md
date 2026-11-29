# Windows launcher and shader cache review

Tested implementation `c5746d32765feb0e9db7a7319cfc7dc9cadb8779` on local branch `codex/issue-18`. The fixtures use disposable application-data roots. Core execution tests record authorized trash paths in memory.

## Native Clean review

The production GPUI Session ran the global scan on a private Win32 desktop with in-memory preferences. Eight real directories each contained one 6-byte file. They represented Steam HTTP cache, Epic HTTP cache, NVIDIA DX and GL caches, AMD DX cache, Intel Local and LocalLow caches, and Windows D3D cache.

Each window initially displayed eight unchecked targets (48 B), zero selected and a disabled confirmation control. A native mouse click on the NVIDIA DXCache checkbox selected 6 B. A second click cleared it. The driver compared the header before and after each click and captured the resulting zero-selection state with the focused NVIDIA row. The launcher download cost and shader recompilation warning appear in the row text. Each image is a 1482 × 1071 Windows client capture.

| Language | Theme | Native capture |
| --- | --- | --- |
| English | Light | [Review](./en-light.png) |
| English | Dark | [Review](./en-dark.png) |
| 简体中文 | 浅色 | [清理审阅](./zh-light.png) |
| 简体中文 | 深色 | [清理审阅](./zh-dark.png) |

## Acceptance

| Criterion | Operation and result |
| --- | --- |
| Exact web-cache footprints | `launcher_profiles_preserve_state_and_skip_running_or_unknown_owners` checked Steam htmlcache and all three documented Epic webcache generations. It exercised direct HTTP and Default code caches alongside Cookies, Network/Cookies, Local Storage, Preferences and GPUCache. The saved list excluded those sentinels, the lookalike generation and Program Files. `epic_reparse_generation_keeps_sentinels_and_healthy_sibling` skipped a junction, preserved the separate normal cache, and refused a junction substituted after preview. The external payload and login file retained their bytes. |
| Running launcher and unknown owner | In separate real CLI scans, a disposable process named `steamwebhelper.exe` (PID 75268) and then one named `EpicGamesLauncher.exe` (PID 74428) waited on stdin. Both scans exited 5. Exactly the active product had `busy` coverage and `inspect_only` intent. The other retained its executable cache row. Each fixture process exited. Core tests also exercised unavailable process observations for both products. |
| Whole shader leaf and independent sibling | `shader_occupancy_rechecked_after_preview_and_durable_start` exercised a file held three directories down, an unlistable nested directory, 260 additional directories, target replacement and a handle introduced during the journal's durable started write. A held file produced `busy`. Incomplete observations produced `ownership_unknown`. In every case the reviewed DX leaf and its second file survived, the recorder received only GLCache, and the report had one success and one skip. |
| Real command and plan | `global_scan_game_and_shader_leaves_require_selection_and_explain_cost` asserted `selected_by_default=false` on every one of the eight real CLI JSON rows, identical target rows across locale settings, the bilingual human scan and rule detail, and an explicitly selected one-target D3D plan that previewed successfully. A separate CLI scenario obtained idle preview digests before a Python process held a deep D3D file. A fresh D3D preview exited 6 (`preview_failed`), the independent AMD preview exited 0, and rescanning exited 5 with D3D inspect-only. Both fixture files retained their contents. |
| Desktop selection and cost | `game_caches_require_explicit_desktop_selection` scanned all eight leaves in an isolated Session and checked their initial selections. Empty selection could not advance to preview. Selecting the D3D row produced exactly its ID at the fake execution boundary. The four native captures above show both rebuild explanations in the configured language. |

## Sources and verification

The [English rule reference](../../../docs/reference/rules.md#windows-launcher-and-shader-caches) and [Chinese rule reference](../../../docs/zh/reference/rules.md#windows-游戏启动器和着色器缓存) link the exact reviewed paths to Epic support, NVIDIA support, AMD's GDC cold-cache test, Unity's Windows player documentation, Intel game developer support and Microsoft's Direct3D specification. For Intel, Unity documents the Local AppData layout. Intel support reproduced the LocalLow case. The [Mole for Windows release notes](https://mole.fit/windows/releases) were consulted for behavioral comparison.

| Gate | Result on the implementation commit |
| --- | --- |
| `just ci` | Format, all-target check, 982 passed tests, 3 ignored, Clippy with warnings denied. |
| `just gpui` | Format, Clippy, 271 passed tests, 4 ignored, Windows release build. The successful run followed the root suite and used one test thread. An earlier overlapping attempt encountered Windows file-sharing errors in seven CLI parity tests while Cargo was replacing their running CLI binary. All seven passed in the serial run. |
| Documentation | Node 22 dependency installation and `npm run docs:build` completed, including the English and Chinese rule references and scan guides. |
