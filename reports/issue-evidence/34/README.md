# Clean AI and Software actions in the TUI

[Issue #34](https://github.com/bahayonghang/devsweep/issues/34) was implemented in `4245dc6f3d2cee84eb7d7a1b8e680dd0e27629aa` on `codex/issue-34`.

## Acceptance

| Interaction | Evidence |
| --- | --- |
| Open or navigate | The 48 × 19 English and Chinese TestBackend cases opened both F2 panels and changed the AI provider and class. Opening, moving focus, pressing Enter, or pressing Y without a live preview produced no execution. The ordinary uninstall confirmation retained its keys. Pressing q while a query was pending opened the existing quit-and-join prompt. |
| Scan AI data | An isolated inactive session produced a class row. Scanning and listing the empty recovery store created no files. A missing explicit home returned a query error. In the native TUI an absent provider default was shown as absent. |
| Confirm AI cleanup | The worker saved the class plan. Replacing the observed session after preview rejected the previous digest and left the original location and recovery store untouched by the executor. With fresh consent the real core published a recovery manifest and payload, then sent the exact selected file to the private trash adapter. |
| Recover | Listing the bundle returned its ID. Selecting it generated a restore plan with the expected destination and no confirmation digest. The original path remained absent when the user pressed Y. The core's AI execution evidence is the bundle, moved targets and outcome. |
| Update one package | From the normal F2 reducer in both languages, u listed the fake provider’s row and p displayed the version transition. The recording adapter saw exactly one selected package after Y. A changed live identity refused the older digest. The existing CLI suite exercised the real selection, digest, durable audit and result path against an isolated executable double. |
| Change startup state | The query displayed the ordinary current-user entry and a read-only administrator entry. The worker saved a disable plan for the ordinary entry in an offline hive. A changed Run value caused refusal with zero writes. A fresh preview and confirmation changed only the fixture hive and returned the verification result. Unavailable startup evidence retained its reason. |
| Review uninstall leftovers | A different software ID, a reboot-required uninstall, and a Removed result with Present state produced no discovery effect. The focused Removed/Absent result passed the software ID and exact uninstall operation to discovery. The worker kept the selected candidate, inventory and operation bound through preview. A wrong receipt or stale candidate produced zero fixture dispatches. A confirmed fixture result displayed the operation and lower-bound byte count. The shared core tests `strict_execute_refuses_a_replaced_directory_and_keeps_v1_digest` and `strict_execute_moves_once_and_records_support_lifecycle` cover the actual identity check, recorded trash call and audit transitions. |
| Exit | Releasing the review host removed its saved update file. Replaying its confirmation after release failed and the adapter’s recorded dispatch count stayed unchanged. Both owned native consoles exited normally. |

## Native Windows and CLI checks

The [native console transcript](native-console.txt) records both launches and the matched screen text. Two hidden, process-owned Windows consoles launched the compiled `devsweep.exe` without arguments. Each used an isolated account directory, temporary project, regenerated cache fixture and valid recovery manifest with a known payload. The driver sent keys only to the owned 120 × 30 console.

English and Chinese runs scanned the selected provider, previewed one regenerable cache, listed the seeded bundle, displayed the restore plan, pressed Y and checked that its destination remained absent. Both switched provider and class, observed the missing default, opened Software and attempted a leftover review without an uninstall receipt. Both exited 0. The fixture cache and bundle retained their bytes and the isolated stores contained zero action records. The native path never launched an update or touched host startup approvals. Positive Software execution used the fake worker, offline hive or executable double.

The standalone CLI obtained the same `sha256:` digest and one target in both human languages. With each language saved in settings, the JSON previews were identical. Missing confirmation exited 2. A changed cache file exited 3, preserved its contents and created no recovery store.

## Checks

| Command | Result |
| --- | --- |
| `just ci` | Passed on `4245dc6`. Format, checks, 1,039 tests and Clippy passed. Five existing tests were ignored, consisting of the #28/#35 joint case and four native probes or benchmarks. |
| `cargo test --locked -p devsweep-cli --lib tui::` | 134 passed and one pre-existing joint test ignored on this branch. |
| `cargo test --locked -p devsweep-cli --test c05_software_maintenance --test c15_ai_cleanup` | 14 CLI process tests passed. |
| `cargo build --locked -p devsweep-cli --bin devsweep` | Passed at the implementation commit. Both native consoles and the independent CLI checks used this binary. |
| `npm ci` and `npm run docs:build` | Passed with Node 22.23.5 and npm 10.9.11. |

The [English guide](../../../docs/guide/tui.md) and [Chinese guide](../../../docs/zh/guide/tui.md) document the query, review and confirmation keys.

## Standalone AI version review

On the integrated provider catalogue, the English and Chinese 120 × 30 native terminals opened Clean with F2, cycled to GitHub Copilot CLI and Cursor Agent, and kept the class at `superseded_version` when D was pressed. Each scan found its isolated home. Listing recovery bundles returned zero from the overridden Copilot cache and the Cursor Agent Local AppData directory. Both terminals exited normally without writing an audit journal. The 48 × 19 reducer test `terminal_review_cycles_standalone_providers_into_versions_only` also checks the scan request for each provider in both locales.
