# GPUI Clean review and completion

## 1. Scope / Trigger

Apply to `desktop-gpui` Clean scope dispatch, grouped review, preview authority,
and completion/history presentation. The desktop calls core in process. It does
not launch the CLI, add cleanup rules, change persisted plans/audit formats, or
turn scan observations into execution authority.

The recycle-only UI boundary and source-specific completion semantics were
explicitly approved on 2026-11-15. Core/CLI command execution remains available
under its own contracts; this desktop flow does not confirm commands.

## 2. Signatures

`clean_workbench.rs` owns these desktop projections:

```rust
pub enum CleanScope { Project, Global, All, Downloads }
pub fn clean_scan_options(
    scope: CleanScope,
    confirmed_global: bool,
    roots: Vec<PathBuf>,
) -> Option<ScanOptions>;
```

`CleanRow` retains typed ecosystem/kind and recycle eligibility from the accepted
target intent. A display group, rule name, path or scanner recommendation must
never grant eligibility. `CleanWorkbench` owns the accepted plan, selection and
preview snapshot; view code only projects that state.

## 3. Contracts

- Keep requested scope distinct from effective coverage. Project and All need
  explicit roots; never supply an implicit current directory. Global requires
  fresh confirmation. Unconfirmed All scans projects only and explains the
  omitted global scope; confirmed All enables both flags for one scan. A rescan
  cannot silently reuse global consent.
- The setup sheet has one primary control. Without a project folder, offer
  Choose folder, not Scan or global consent for All. Once a folder is chosen,
  show full paths, allow changing or removing a single root, and require an
  explicit scan. Cancellation does not alter the list. Observe saved roots
  off the UI thread; an unavailable path is a warning, not permission to
  drop it or replace it with the working directory. Never use an observation
  as a substitute for the scanner's live checks.
- The global prompt names what will actually be scanned. Only activating
  its scan control consumes consent; shell Enter is not consent. Escape,
  folder edits (including a stale edit reload), and scope changes dismiss it.
- Downloads requires its own scan request in CLI or desktop. Global and All
  omit Downloads. Use the current user's Windows known folder, accept only idle
  direct MSI files at least 14 days old by both creation and last write, and
  start every row unchecked. Preview and confirmed dispatch recheck the
  folder and file identities, both times, MSI content and occupancy. Apply
  ordinary root and user protections to the move.
- Publish the current scan phase even without a partial snapshot. Keep the
  highest cumulative discovery count for that scan. Project cumulative partial
  plans only through `devsweep_core::scan::scan_preview_from_plan` (ADR-0001
  observation DTO without intent, action, or default selection); an invalid
  preview identity fails the scan rather than hiding malformed input. Inside
  the generation-scoped overwriting progress slot, merge `phase` and the latest
  valid `ScanPreviewSnapshot` separately so a `partial: None` phase transition
  never clears accumulated observations. Coalesce high-frequency preview
  snapshots in the UI (~200 ms with trailing flush), flushing phase changes,
  first target arrival, cancellation waiting and terminals immediately.
  Rebuild `FootprintIndex` exclusive project attribution, shared/unattributed
  totals and soft-capped display groups only on coalesced preview updates;
  keep the scanning pane strictly read-only with no checkboxes, selection,
  preview digest or action footer. Drive the stage checklist from the
  effective scan scope (unconfirmed All lists projects only with the global
  omission notice). Starting a new scan clears stale `Review::StaleScanRoots` /
  `StaleProtection` flags immediately; requesting cancel marks a distinct
  canceling-waiting state and disables duplicate cancel clicks. Downloads
  incremental preview (`devsweep_core::scan::downloads::scan_with_progress`)
  projects verified MSI observations directly into read-only
  `ScanPreviewSnapshot` DTOs (reusing shared ID validation and
  `ScanPreviewTotals` without constructing a `CleanupPlan` or exposing
  `intent`, `action`, `selected_by_default`, or `reversible`), checks
  cooperative cancellation at traversal start, before each publication, right
  after the progress callback returns, and after loop exit before constructing
  the completed report, and tightens the post-loop cancel check in the
  backward-compatible `downloads::scan` entry. The desktop binds Downloads to
  an explicit `CleanScanStage::Downloads` slot field rather than inferring
  stage from `target.scope == Scope::Global`, sharing the same coalesced
  overwriting slot and read-only live preview workbench as Project, Global,
  and All. Active scan progress motion (`ui::scan_phase_dot` and
  `ui::scan_progress_bar`) is gated by `shell::active_scan_motion_allowed` and
  synced with `SPI_GETCLIENTAREAANIMATION` (see
  [Desktop Runtime](./desktop-runtime.md)). While scanning has preview items,
  wide viewports show a read-only stage and ecosystem distribution summary
  beside the list and narrow viewports stack them in one column (replacing the
  duplicate stage strip while items are visible, keeping inner gaps strictly
  smaller than padding, and placing each group's rows in its own `Role::List`
  with unbroken project root `aria_label`s). `merge_from` ignores stale stage
  regressions, project preview groups normalize keys through
  `devsweep_core::filesystem::project_root_key` while keeping the first
  spelling, and `clean-cancel-scanning` exposes the canceling label while
  disabled. Manual scroll offsets are preserved across incoming snapshots via
  `ScanScrollAnchor` with a fixed `Back to top` action above the scroll area,
  and entering or leaving scanning resets scroll (restoring focus when leaving
  unfocused). Redraw on applied changes, not on duplicate observations. A new
  scan owns a new progress slot.
- Command and InspectOnly targets remain visible as review-only. Exclude them
  from recommended recycle capacity and every selection path, including row,
  group, recommended selection, saved preview and execution. Preserve their
  actual intent; do not rewrite a command as a trash action.
- Group by full project root or category. Never merge projects by their last
  directory name. Subtotals cover the accepted set. The map covers the current
  filter. Checkbox state and bulk changes cover eligible matches across all
  pages. Keep off-filter checks; the action bar counts them and exposes a
  reversible all-selected list. Show verified bytes, partial lower bounds and
  unknown counts separately. Count nested or duplicate paths once per scope.
  Follow [Project Occupancy](./project-occupancy.md) for overlap, confidence
  and attribution. Rank projects by exclusive occupancy. Show shared and
  unresolved capacity once per report, not as any project's exclusive bytes.
- Cache map geometry only for a visible overview. Focus and paging do not
  rebuild it. Never cache live validation. Prepare the selected plan in one
  report-order pass off the UI thread. A matching worker generation, accepted
  plan and unchanged selection are required before exposing a digest. Permit
  confirmation only in the full selected list. The executor validates again.
- A target covered only by an ancestor names the covering path in its evidence
  and disables removal. Only a direct entry permits removal from the row;
  the existing exact-identity check still applies at dispatch.
- Every selection edit invalidates the old preview immediately. Execution also
  checks the exact current selection, accepted plan epoch and live `sha256:`
  preview. Neither a group subtotal nor a scan progress snapshot is authority.
- Retain per-target `ExecutionReport` outcomes and join metadata from the same
  accepted plan by target ID. Only succeeded `ActionKind::MoveToTrash` contributes
  to moved count/capacity. The report's aggregate recoverable estimate includes
  all selected targets and is not moved capacity. Observed bytes never promise
  physical disk-space recovery; incomplete/unknown values remain qualified.
- Completion and the session history entry derive from the same report.
  A stop request is not a cancellation outcome. Only targets actually skipped
  because of cancellation make the result canceled. If none were skipped for
  that reason, keep the returned status and counts, mention the request, and
  do not mark History incomplete on that basis.
  Persisted History contains recorded evidence, not a complete manifest of all
  selected targets. Cancellation can produce skipped outcomes without any audit
  record; a terminal write/sync failure can disagree with readable journal bytes.
  Explain incomplete evidence rather than reconstructing missing rows or claiming
  full equality after restart. Compare normal persisted results only using the
  same run and evidence scope, never the cumulative store total as one run.
- Group checkboxes need a real Checkbox role, focus, stable accessible label/ID
  and `aria_toggled(Toggled::{False, True, Mixed})`. Do not attach selected-item
  semantics to these Toggle controls or make the focused node its own active
  descendant. Verify Mixed as native UIA Indeterminate, not only a painted dash.
- `DEVSWEEP_CLEAN_REVIEW_FIXTURE` is an optional explicit native review hook.
  Its closed value is `<en|zh>:<empty|landing|session|missing|long|scanning|scanning-empty|scanning-global|scanning-canceling|scanned|review|occupancy|inherited|pages|previewed|complete|late-stop|mixed|canceled|audit-failed|results-pages>`,
  optionally followed by `:100`, `:110` or `:125` for text scale. `landing`
  has one saved path, `empty` none, `session` a temporary path, `missing`
  an unavailable path, and `long` two paths including a long Unicode name.
  These scenes never probe their synthetic paths or offer home suggestions.
  `scanning-empty` enters active project discovery with zero targets (showing
  the effective-scope checklist and `—` placeholders, never `0 B`). `scanning`
  populates three synthetic read-only preview observations including one long
  unspaced Unicode path. `scanning-global` enters global discovery without a
  new snapshot after observing those three project targets. `scanning-canceling`
  marks cancellation requested on the same read-only preview scene and disables
  duplicate cancel clicks.
  `occupancy` shows 400 MiB shared by two projects. Project `b` has a 10 MiB
  incomplete parent with a 100 MiB child, so it ranks above project `a`
  (50 MiB). Only the two test caches are selectable, totaling 150 MiB.
  `inherited` shows the first Windows target covered by a protected parent.
  `late-stop` returns all successful moves despite a stop request; `canceled`
  returns only pre-dispatch cancellation skips.
  `pages` and `results-pages` provide 100 synthetic review and result rows,
  respectively, for checking page ranges, real focus and disabled endpoints.
  An absent variable launches normally; invalid/non-Unicode values fail closed
  rather than falling back to host startup. A fixture has no accepted cleanup
  plan, never creates a usable digest, and disables scans, execution and navigation
  into host-reading modes, History or AI surfaces. Synthetic results are labeled
  and never persisted as audit. The previewed fixture is not a valid live preview.
- On the 2026-12-25 Windows dual-monitor native review run (`125%` DPI `120`
  and `150%` DPI `144`), native UIA verified populated AccessKit subtrees
  (`22`–`29` nodes), `checkboxes=0`, zero `\u{200b}` leaks in accessible names,
  and zero horizontal overflow across all four scanning scenes (`scanning`,
  `scanning-empty`, `scanning-global`, and `scanning-canceling`) in both `en`
  and `zh` on both monitors (including disabled `clean-cancel-scanning`
  labelled `Canceling…` / `正在取消…`). Screenshots verified before-vs-after
  improvements against baseline `7be01bdd` (`en`/`zh` `scanning` and
  `scanning-global`; `scanning-empty` and `scanning-canceling` have no
  standalone state in `7be01bdd` and were compared against its `scanning`
  flow), covering light and dark themes, `1240x820` and `720x560` windows,
  `100%/110%/125%` text scales, all four scanning scenes on both monitors, and
  mid-scroll narrow `720x560` at `125%` text scale 3-line wrapping of the long
  unspaced Unicode path at both DPIs. Real in-window `Tab`/`Shift+Tab`/`Enter`/
  `Space` traversal at `125%` DPI verified `zh:scanning` (`1240x820` and
  `720x560` at `125%` text scale), `en:scanning` (`720x560` at `125%` text
  scale), and `zh:scanning-canceling` (`1240x820`, confirming `Tab` skips
  disabled `clean-cancel-scanning` and reaches `clean-preview-back-to-top`);
  UIA Invoke (`125%` and `150%` DPI) and focused `Enter`/`Space` reset scroll
  to top, and unfocused shell `Space`/`Enter` produced zero selection or
  execution. See [Desktop Runtime](./desktop-runtime.md) for the matching
  Release OS material, `SPI_GETCLIENTAREAANIMATION` motion and Settings
  copy/toggle, active-animation stop-frame, and true-foreground DXGI ETW idle
  records.
- The separate ignored Windows test `native_project_clean_receipt` accepts
  `DEVSWEEP_CLEAN_RECEIPT=en:light:100:review:0` (language `en|zh`, theme
  `light|dark`, scale `100|110|125`, state `overview|review|hold`, expected
  count `0|1`). Set `DEVSWEEP_CONFIRM_WINDOW=720x560` for the minimum size.
  It scans two fresh temporary projects and uses the normal live preview.
  Confirmation records ordered IDs, checks the digest and reports skips only.
  In `hold`, request cancellation or wait 15 seconds for the synthetic result.
  Close the window to check the count and remove the temporary projects.

Windows project trash rows require a complete per-artifact occupancy check at
scan, preview, and immediately before the move. A verified holder produces
`busy` evidence with a name and PID. Incomplete enumeration or file queries
produce `ownership_unknown`. Both are inspect-only at discovery. Keep a single
coverage record per requested root and retain the refusal on each affected
row. A newly blocked selection cannot obtain a preview digest. With an earlier
valid preview, the executor skips the blocked row and continues its siblings.
Linux and macOS retain their existing project trash selection and preview.

## 4. Validation & Error Matrix

| Input/state | Required result |
| --- | --- |
| Project/All without explicit roots | Refuse dispatch; request roots |
| Global without current confirmation | Refuse dispatch |
| All without global confirmation | Project-only options and visible omission |
| Command or InspectOnly selected by any route | Not admitted to recycle preview/execution |
| Selection changes after preview | Drop digest; disable confirmation; re-preview required |
| Old plan epoch or mismatched selected set | Refuse execution even if a button is invoked |
| Partial positive size / unknown size | Lower-bound / unknown wording; never exact zero |
| Cancellation or audit failure | Full live outcomes plus incomplete-history qualification |
| Started-only or parseable terminal journal line | Not proof of complete acknowledged run results |
| Invalid/non-Unicode fixture value | No normal host session fallback |
| Fixture mode/menu/AI navigation | Stay inside read-only Clean scene; no host job or History load |

## 5. Good / Base / Bad Cases

- Good: a two-row recycle group is partially selected; the header exposes Mixed,
  retains its full accepted subtotal, and toggling it invalidates the digest.
- Base: unscanned Clean shows scope and roots without a numeric zero. Scanned
  results separate found capacity from recommended recycle capacity.
- Bad: a successful `cargo clean` is labeled as a Recycle Bin move, a filtered
  map total is presented as the whole accepted plan, or two pre-dispatch skips
  are said to exist in durable History when no operation record was written.

## 6. Tests Required

Assert disjoint group totals, no empty groups, zero/incomplete estimates,
eligible-only tri-state and recommendation, and all review-only refusal routes.
Test All with/without confirmation and roots, fresh rescan consent, immediate
preview invalidation, stale/missing digest refusal, stable row/paging behavior,
and success/failure/skip projections. Use an isolated audit store to compare
normal persisted evidence with the corresponding live result; separately cover
cancellation and terminal audit failure without pretending durable parity.
Assert that map summaries retain incomplete/unknown confidence and label their
filtered scope separately from full review-group totals. Cover fixture navigation
and invalid environment input in addition to scan/preview/execution refusal.

Native acceptance covers six states in English and Chinese, fixed actions,
keyboard traversal, native Mixed and authorization controls. Use task-owned
fixtures/test runners. Redirecting APPDATA/LOCALAPPDATA alone does not isolate
every global provider. Read-only injected scenes must be identified separately
from real scans and real Recycle Bin execution, and must not create executable
authority. Run `just gpui` and `just ci`; preserve existing safety contracts.

## 7. Wrong vs Correct

```text
Wrong: moved_bytes = report.estimated_recoverable; success means recycled.
Correct: sum succeeded MoveToTrash outcomes, retaining capacity confidence.

Wrong: readable audit lines or cumulative clean_moved_totals prove this run.
Correct: show the complete live report and identify durable recorded evidence;
         qualify cancellation/audit gaps and compare only matching scopes.

Wrong: group header is a decorative square with aria_selected(partial).
Correct: focusable Checkbox + aria_toggled(Mixed), verified in native UIA.
```
