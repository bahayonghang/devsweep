# Issue 32 · Offline environment diagnostics

Tested Windows implementation commit `3b282605191667bbb78287b4167bf91c03a9ef27` on `codex/issue-32`, including `4e9a2b4a753a68ed758338415ae1eb7285eec289`. The native release binary and CLI reported that implementation revision. The evidence-only commit follows the tested build.

## Acceptance

| Check | Entry point and observed result |
| --- | --- |
| English and Chinese command reference | `cargo test --locked -p devsweep-cli english_and_chinese_references_exactly_match_the_clap_manifest` passed against both manifests. Both references also document the stdout-only report and per-check status. |
| First run, denial, uncertain access, allowed access | `doctor_contract` ran the actual CLI against temporary stores. Missing directories stayed absent. A directory ACL denying file creation yielded `failed / permission_denied`. A readable log whose owner could not read the security descriptor yielded `unsupported / permission_unknown` with `exists=true`. A normal ACL yielded `permission_allowed / append_unverified`. |
| Bilingual human and stable V1 JSON | Both human reports included the resolved language, evidence and reason codes. Machine output contained the V1 envelope, a distinct check per fixed audit file, protection/scan settings, tools, winget, Restart Manager exports, package version and source revision. Report completion exited 0 even with failed checks. Explicit human language with JSON exited 2. |
| Missing tools and offline versions | An isolated PATH with no Cargo yielded `failed / tool_missing`. A local Go distribution fixture reported 1.25.3. The pnpm launcher sentinel stayed untouched and its version remained unknown. The Windows inspection reads local fixed version resources and checks already loaded Restart Manager exports. Doctor has no provider launch or network client. |
| Unchanged storage | The first-run fixture had zero new entries. The populated CLI fixture retained the exact files and bytes after both languages and JSON. No lock or audit entry appeared. Native runs also compared all DevSweep fixture files before and after opening and copying. |
| Desktop Settings, copy, stale observations | `doctor_session_copies_only_the_current_completed_core_report` injected a completed report and a stale worker result through an unbacked Session, exercised Back and reopen, and verified only the current report could be copied. The native checks below exercised the production worker and system clipboard. |
| Project gates | `just ci` and `just gpui` passed. The desktop gate included 263 binary tests, four gallery tests and the release build. Two opt-in desktop tests were ignored by the regular suite. Node 22.23.5 `npm ci` and `npm run docs:build` passed. |

## Native Windows captures

Each launch used a non-input Windows desktop, temporary application-data and profile directories, an empty tool directory on PATH and saved language/theme preferences. The audit directory allowed file creation, the software-support log was absent, and the Optimize log had its read-only attribute set.

The harness clicked the Settings gear, Diagnostics, and Copy report. It read the Unicode system clipboard, normalized line endings and compared the entire report to a fresh CLI invocation using the same fixture and language. All four comparisons matched. The harness restored the previous clipboard and closed its window. Captures show the completed state at 1550 × 1025 physical pixels.

| Language | Theme | State | Screenshot |
| --- | --- | --- | --- |
| English | Light | Copied, 3,106 characters | [en-light.png](en-light.png) |
| English | Dark | Copied, 3,106 characters | [en-dark.png](en-dark.png) |
| 简体中文 | Light | 已复制，1,794 个字符 | [zh-CN-light.png](zh-CN-light.png) |
| 简体中文 | Dark | 已复制，1,794 个字符 | [zh-CN-dark.png](zh-CN-dark.png) |

All native and permission evidence above was gathered on Windows. Linux and macOS were not run. The offline assessment uses the implemented I/O boundary and launcher sentinel. It did not use a host-wide packet capture.

The vendor's 0.25.0 Windows release describes diagnostic observations for Windows services and TRIM. The check list and implementation here follow DevSweep issue 32. [Official Mole for Windows release notes](https://mole.fit/windows/releases)
