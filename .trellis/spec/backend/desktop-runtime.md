# GPUI desktop runtime

Apply when changing the GPUI desktop app in `desktop-gpui/` (a standalone Cargo
workspace outside `just ci`; its gate is `just gpui`): native control focus, the
Status live lifecycle, or window material. Operation cancellation and cleanup
authority remain owned by `devsweep-core` and the GPUI `Session` job queue.

For Software inventory icons, date/source presentation and the pre-uninstall
read-only directory preview, also read [Software Evidence](./software-evidence.md).
Those background reads share the Session job queue and never grant host-action
authority.

For Clean scope dispatch, grouped selection, preview invalidation and completion
evidence, also read [Clean Review](./clean-review.md). Native tri-state controls
must expose Toggle/Mixed semantics; scan observations and display totals never
grant execution authority.

For Software host review/dispatch read [Software Host Actions](./software-host-actions.md).
For the finite Status power request read [Keep-awake Session](./keep-awake-session.md).
For Status process review and action history read [Process Actions](./process-actions.md).
The GUI retains core plans and live digests, uses explicit second confirmation,
and holds same-domain execution locks through real worker terminals. Approved
actions include startup, updates, keep-awake, reviewed process termination and
single-app current-user MSIX or eligible unmanaged MSI removal. Uninstall and
post-uninstall directory moves require their labelled confirmation control.
Confirmation advances the worker generation so a late preview cannot release
the execution slot. A successful uninstall result can open a directory picker.
Choosing one path starts a fresh strict core preview. The pre-uninstall
related-directory view remains observational. ARP rows open the fixed Windows
Installed apps URI. Administrator guidance copies a plan command using the
exact core row ID and preserves the CLI eligibility checks.

## Workbench scope

[Spec #37](https://github.com/bahayonghang/devsweep/issues/37) records the
approved CLI and desktop work for the developer cleanup workflow. Keep the
five labelled modes, self-painted mint airy glass, and existing host authority.
Clean setup groups the scope, constraints, paths and one primary next step.
See [Clean Review](./clean-review.md) for root and consent handling.
Clean bulk selection affects eligible matches across pages and preserves
hidden selections. Confirmation requires the complete selected list.
Keep the AI entry visible but explain and
disable scanning outside the isolated environment.

Desktop AI requires an explicit `DEVSWEEP_AI_REVIEW_HOME`: an existing absolute
folder beneath the temporary root with a `devsweep-gpui-c11-` directory component.
Reject traversal and links. Never discover a provider home when this check fails.
Only the current category is confirmed; disclose other selections and list every
planned path. An edited selection, new observation or superseded worker cannot
reuse confirmation. A recovery listing or restore plan never changes the recorded
move outcome or asserts a restore.

An AI preview edit retires its generation and requests cancellation immediately.
Keep one running preview reader and at most the latest pending request. Join the
retired reader before starting its replacement. Pass the worker observer through
provider rechecks, occupancy walks, directory enumeration and each 64 KiB read
of selected content and the class index. Apply the same checks when listing
recovery bundles and reading their manifests and payloads for restore planning.
Cancellation is cooperative: it cannot interrupt a filesystem call already in
progress. Never publish a canceled listing, plan or digest, even for an index
that normally falls back to an unreadable marker.

For the isolated Windows full-window receipt, run the ignored `ai_native_window`
test alone with `DEVSWEEP_NATIVE_CONFIRM_RECEIPT=ai` (fake tray),
`DEVSWEEP_AI_SCENE=<en|zh>:<light|dark|system>:<100|110|125>:<unset|refused|ready>`
and `DEVSWEEP_CONFIRM_WINDOW=720x560`, `720x820`, `1240x560` or `1240x820`.
The test creates its own home and uses a recording adapter, not the system trash.

The linked spec owns the offline report interface, acceptance matrix and
performance gates. These are delivery requirements, not measured results.

## Confirmation and exit

Clean, AI, Analyze recycling, Software (startup, updates, uninstall, Steam and
leftover moves), maintenance (one or more items), process termination and
keep-awake changes share the confirmation gate. Only a visible action-labelled
control may consume the current review: click, Enter/Space on that focused
control, or its UIA Invoke. Never promote a search, row or shell Enter to a
confirmation. Changing the selection, eligibility or preview retires the old
authority. Preserve live core checks even when the reviewed digest matches.

For native activation evidence, use the ignored `native_explicit_confirmation_receipt`
test with `DEVSWEEP_NATIVE_CONFIRM_RECEIPT=en:dark:100:1` (language `en`/`zh`,
theme `light`/`dark`, scale `100`/`110`/`125`, expected calls `0`/`1`). Use a
fresh process for each gesture. Its injected executor reports `Atlas.Editor`
and pauses until **Release fixture**. Display-only fixtures are not evidence
of successful dispatch. They must never acquire execution authority.

## Background worker terminals

- `Session` owns one join handle per launched job, including Clean/AI. Its return
  slot carries one terminal independently of progress. Consume it once and only
  release a matching task kind and generation. Reap superseded reads without
  replacing newer rows, selection, preview or waiting state.
- A start failure means nothing was dispatched. A read interruption is retryable
  on the same page; icon failure leaves text usable. After 30 minutes request
  cancellation of reads, show the wait and join before accepting a terminal.
  Never use a deadline, missing progress or an empty response as a receipt.
- A dispatched change keeps its execution lock past the deadline. Preserve
  returned per-item outcomes, mark an interrupted dispatch unknown, and do not
  submit remaining items or retry. Preserve late session receipts separately
  from the fixed audit stores. Neither grants authority to execute again.
  Retain the latest 20 session receipts by operation, keeping each batch's
  rows in dispatch order. A cancellation request must not replace a returned
  AI result, including partial progress or an unknown move after dispatch.
- Give the page status a stable accessibility ID and an explicit name matching
  its visible status and figure. An inventory start failure must be distinct
  from an empty list, and Refresh must replace the failure on the same page.
- Run one poll only while workers remain. Notify on progress, a wait-state
  transition or an applied terminal. On teardown request read cancellation and
  join all owned handles. Cover start refusal, panic, deadline and reordered
  delivery with controlled jobs, not sleeps or host changes.

## GPUI native control focus

Keep all five text labels at the 720 by 560 logical minimum, including 125%
text. Reserve the native caption targets, menu, theme, settings and a drag
area before laying out the modes. Move the group to its own row rather than
squeezing labels. Let a segment wrap as a unit. The title bar and the page
must use the same rem size, which also scales search text and placeholders.

In `desktop-gpui`, mode tabs use real per-control keyboard focus through
`KeyboardFocus::keyboard_focus` (`tab_index(0)`). Keep `Role::Tab`, stable
accessibility IDs, labels, and `aria_selected(active)` on those controls.
Do not also apply `aria_active_descendant()` to a directly focusable tab:
the pinned GPUI prepaint registers real focus first, then rejects an active
descendant that is the focused node itself. Debug builds panic with
`set_active_descendant called on the focused node` once accessibility is active.

The active-descendant pattern is for a child of a focused container, not an
alias for selected state. Preserve real focus rather than disabling accessibility
or suppressing the assertion. Verify changes with accessibility enabled, mouse
clicks (including the already-selected tab), Tab/Shift+Tab, and keyboard
activation in the native debug build. Source guards and state tests do not
replace that runtime check.

### Paged row focus

Clean review, execution results, AI review, Software, Analyze and Optimize use
aligned pages of at most 48 matching IDs. A target index reveals its containing
page; the last page never borrows from the previous one. Derive the accessible
range and both button states from that same slice. No off-page row may be
appended as a way to preserve focus or expose another action.

A page turn moves focus to its first row, not back to the previous selection.
Keep checked IDs independent of focus. After filtering, sorting or refreshing,
reveal the same ID when present, otherwise a valid neighbour without checking it.
Report selected items outside the filter separately from other pages. Native
row focus must scroll both the inner list and outer page when necessary, without
stealing the caret from a user typing a query. Verify the accessible range,
disabled endpoints, actual focused row and unchanged checks with UIA.

## GPUI Status live lifecycle

Status samples while its selected page is visible and unpaused, or while the
tray panel is open. The shell checks HWND visibility and minimization at render
and on native visibility changes. Both views observe one Session, use its
published snapshot and share its poll generation. Closing the last visible
surface cancels and joins the producer. Pause holds the main readings and
trends across minimization and restore. Leaving the mode ends that pause.
A visible popup keeps receiving new observations without repainting the
hidden or paused page. It can reopen Status or start the keep-awake review.
Process CPU is measured as a fraction of one logical core. The live producer
pairs PID and creation FILETIME before ranking and tracks consecutive observed
samples above the configured threshold. Both views receive the same
`sustained_cpu_since_unix_ms` value. Closing the final subscription clears its
markers and joins the worker. A one-shot snapshot has no live window.
Reopening the popup reads cumulative History once in
the background.

The notification icon uses a hidden top-level receiver, version-4 callbacks
and native Open/Exit menu commands. Re-register both the icon and its version
on TaskbarCreated. Closing the main window exits by default. A saved
`stay_in_tray` choice hides it only if the icon is available and hiding succeeds.
Caption close, native close (including Alt+F4) and tray Exit share the same
decision. A live mutation blocks both hiding and exiting and surfaces a reason,
even after cancellation or navigation. Release only after delivery of the real
terminal. Hiding preserves readers; actual exit requests cancellation and lets
the owners finish shutdown. Tray Exit never redirects to hiding.
The tray Keep awake action opens the existing Status review and confirmation.

- Only a session with background jobs (the window) calls `spawn_live`; tests
  and `Session::unbacked` keep the subscription as bookkeeping and never take
  the process-wide live permit.
- Each open bumps `status_poll_generation` and leaves one poll request. The
  view takes it and runs one 250 ms poll loop that ends as soon as
  `status_poll_current(generation)` is false (last reader gone, terminal, or a
  newer subscription). Close joins the producer and drops the receiver, so no
  sample arrives after leaving.
- Replaying an identical observation neither advances trends nor notifies
  windows. Equal values at a later sample time are new observations. Keep
  the peak over at most 60 points. A group at or beyond `STALE_SAMPLE_AGE_MS`
  is a gap, not a zero or a current process identity. Use a lower bound for
  the system count at the enumeration ceiling. Draw trends on demand only.
- A failed `spawn_live` or a producer terminal sets `StatusLiveFault`; render
  does not retry, and Resume closes the old control before starting again.
- Network totals and link type use the hardware Ethernet/Wi-Fi interfaces when
  any is listed; Windows repeats each adapter's bytes on its filter-driver
  layers, so summing every interface overcounts.

### Isolated Status receipt

Run the ignored `view::tray_panel::receipt::native_tray_receipt` test with
`--nocapture` and `DEVSWEEP_NATIVE_TRAY_RECEIPT=en:dark:125:live`. Use
`en`/`zh`, `dark`/`light`, `100`/`110`/`125`, `live`/`fixed`. The two-field
form defaults to `100:fixed`. `DEVSWEEP_TRAY_WINDOW` accepts `720x560`,
`720x820`, `1240x560` or the default `1240x820`. `DEVSWEEP_TRAY_RESIDENT=1`
saves the close preference in the test directory. Set `DEVSWEEP_TRAY_FAIL_REBUILD`
to refuse the second icon version registration after `TaskbarCreated`.

Only the test receiver accepts `WM_APP + 54` with `wParam` 1 restore, 2 hide,
3 minimize, 4 pause, 5 resume, 6 freeze, 7 tick, 8 advance, 9 print counts,
10 end the producer, 11 exit. Send the normal notification callback to toggle
the popup. Live input changes once per four polls; frozen input repeats the
same observation. `tray-stats` reports polls, deliveries, changes, main and
tray-only notifications, trend length, peak and latest readings. A main
notification also reaches the open tray. These are not Present events. Use
per-window presentation traces separately. Process dispatch is disabled;
power operations use the recording backend.

## GPUI window material

The window is opaque and requests no system backdrop. The application paints
every layer itself (`desktop-gpui/DESIGN.md`, "GPUI Native Adaptation"):
`ui::field` (opaque gradient plus three radial-gradient blobs), `ui::paper`
(translucent fill, 1px edge, top highlight, ground shadow), wells (flat fill,
no outline) and `ui::overlay` (the opaque paper colour, heavier shadow).

- `WindowBackgroundAppearance::Opaque` only. Do not call or reintroduce a
  window blur, acrylic or Mica request: devsweep#5 measured that the acrylic
  request does not give a reliable backdrop on Windows 10.0.26300, and
  `vendor/gpui_windows` no longer has `try_enable_window_blur`.
  `view::tests::the_window_requests_no_system_backdrop` guards this.
- `LIGHT` and `DARK` in `ui.rs` equal `palette style:airy-glass --palette mint
  --format json` of design-atlas. Change the colourway with `apply`, then copy
  the values; do not tune a token in place.
- Use the **RGB** of `sheet_solid` at full opacity for menus, tooltips,
  overlays and reduced-transparency paper. The catalogue's fallback
  tint by itself would still transmit four percent of the backing field.
- Paper is not nested, and it has no `overflow_hidden`: the ground shadow is a
  child painted outside the paper's bounds.
- Wells and labelled buttons are bounded by fill. Only inputs and checkboxes
  draw the 1px `control_edge`.
- Secondary (`muted`) text sits on paper or a well, not on the field.

| System state | Tokens |
| --- | --- |
| Normal | The saved colour group, translucent paper. |
| Windows "Transparency effects" off (`UISettings::AdvancedEffectsEnabled` false) | The same group with `Theme::with_solid_paper()`. A failed query keeps the translucent paper. |
| Windows contrast theme | `ui::HIGH_CONTRAST`: opaque surfaces, 1px borders. It wins over the saved theme and independently vetoes active scan progress motion. |
| Windows client-area animations off (`SPI_GETCLIENTAREAANIMATION` false), query failure, or non-Windows host | `WindowMaterial.client_area_animation` stays `false` (conservative static fallback). Active Clean scan progress renders static primitives with no animation frame requests while live preview keeps updating. |

Debug builds read `DEVSWEEP_PREVIEW_MATERIAL=solid|high-contrast` to show the
contrast/opacity rows without changing a Windows setting. Release builds do not.

`DesktopTheme::System` follows the Windows app mode. `ShellView` reads
`Window::appearance()` on render into `WindowMaterial.system_dark` and passes
it to `Theme::for_preferences(theme, system_dark, high_contrast)`;
`observe_window_appearance` re-renders on a change, so no restart is needed.
High contrast overrides every saved theme. The title-bar toggle resolves its
direction from the palette on screen, and writes an explicit light or dark
draft. First launch stays dark. Switching the Windows app mode with the app
open is a manual check: tests cover the resolution for both modes, not the
OS notification.

Refresh system preferences (`SPI_GETHIGHCONTRAST`, `SPI_GETCLIENTAREAANIMATION`,
and `AdvancedEffectsEnabled`) on appearance notifications, including
`WM_SETTINGCHANGE` with an unchanged light/dark palette. Do not poll Windows
settings on every frame.

Decorative frames remain permanently disabled (`ShellState::decorative_deadline`
always returns `None`). Active Clean scan progress motion (`ui::scan_phase_dot`
and `ui::scan_progress_bar`) is gated separately by
`shell::active_scan_motion_allowed(ScanMotionInput)`: frames are requested only
when Clean is in `CleanPhase::Scanning`, the Clean page (outside AI tools) is
visible, the main window is foreground-visible and not minimized (`main_visible`
and `is_window_active`), high contrast is off, `DesktopMotion::System` is
selected, and `client_area_animation` is `true`. Any single false condition
immediately mounts the static element variant under a distinct `ElementId` with
zero animation frame requests and without blocking live preview updates.
`observe_window_activation` calls `cx.notify()` only while Clean is actively
scanning on its visible page, leaving idle and other pages untouched.
All four Clean scopes (including Downloads incremental preview) share the
coalesced read-only preview pipeline, and headless unit tests cover all eight
`active_scan_motion_allowed` veto branches.

On transparent interactive surfaces draw keyboard focus with an inset ring.
A zero-blur outer shadow paints through an unfilled tab and can obscure its
icon. Verify with one tab selected and another focused in the native window.

On the 2026-12-25 Windows Release native verification (`125%` DPI `120` on the
primary monitor, using synthetic fixtures and isolated local appdata with every
temporarily toggled OS setting restored to host baseline after each run):

- **Real OS materials**: `EnableTransparency=0` on `zh:scanning:100` rendered
  opaque dark and light surfaces (`29` UIA nodes, `checkboxes=0`). Windows High
  Contrast (`SPI_SETHIGHCONTRAST`, `zh:scanning:100` and
  `zh:scanning-canceling:100`, `29` UIA nodes, `checkboxes=0`) overrode the
  saved theme and independently vetoed active scan animation under
  `SPI_GETCLIENTAREAANIMATION=1` (`0` DXGI `Present` events over `8s`, static
  6-segment bar; separate target-PID hit probe confirmed `2` pre-window
  `Present` events).
- **Live scan motion and Settings toggle**: Under `SPI_GETCLIENTAREAANIMATION=1`,
  active foreground scanning (`DEVSWEEP_CLEAN_REVIEW_FIXTURE=zh:scanning:100`)
  rendered the sweeping capsule progress bar and breathing phase-dot halo
  (`1026` `Present` events over `3s`, pixel diffs confined to the progress/dot
  band, zero layout shift). Toggling `SPI_SETCLIENTAREAANIMATION` (`1 -> 0 -> 1`)
  dropped frames immediately upon `WM_SETTINGCHANGE` delivery to the window
  (`867` over `2.5s` -> `0` over `6s` -> `867` over `2.5s`; OS-wide
  `SPIF_SENDCHANGE` broadcast showed ~`5–6s` desktop broadcast lag before
  dropping to `0/s` across consecutive seconds and rendering the static
  6-segment bar). Isolated Release Settings screenshots verified the bilingual
  `Motion` (`System` / `Reduced`) copy, and live interactive Settings clicks
  (`settings-motion-reduced` -> `settings-save` -> `settings-motion-system` ->
  `settings-save`, verifying persisted `"motion"` `"reduced"` / `"system"`)
  under `SPI_GETCLIENTAREAANIMATION=1` dropped active-scan `Present` events
  `2175` (`2s`) -> `0` (`3s`, scan still active) -> `2058` (`2s`).
- **True-foreground Release DXGI ETW idle budget (`5s` warm-up + `60s`
  unobstructed foreground window under host baseline
  `SPI_GETCLIENTAREAANIMATION=0`, after confirming pre-window `Present` events
  on the target PID, `start_foreground_match=true`, `end_foreground_match=true`,
  `visible=true`, `minimized=false`)**: recorded `0` `Present` events (`<= 1`
  budget) across scan finished (`DEVSWEEP_CLEAN_REVIEW_FIXTURE=zh:scanned:100`,
  `pre=2`, `warmup=1`), scan canceled (`CleanPhase::Failed` via an isolated
  synthetic project scan canceled mid-flight, settled canceled screen confirmed
  by screenshot, `pre=4`, `warmup=1`), top-level tab switch (`Clean -> Optimize`
  in an isolated session, `pre=3`, `warmup=1`), and minimize-to-restore
  (`DEVSWEEP_CLEAN_REVIEW_FIXTURE=zh:scanned:100`, `pre=4`, `warmup=1`, `0`
  focus drops and `0` pointer moves).
- **Active-animation stop-frame ETW under `SPI_GETCLIENTAREAANIMATION=1`
  (Release build, separated from foreground idle)**: verified immediate
  frame-request cessation across minimize (`998` over `3s` -> `0` over `12s`,
  `IsIconic=true`), hide to tray (`CloseBehavior::StayInTray` during an active
  isolated scan, `1751` over `2.5s` -> `0` over `10s`, `IsWindowVisible=false`,
  process alive), top-level tab switch (`Clean -> Optimize` during an active
  isolated scan, `2682` over `2.5s` -> `0` over `10s`, foreground), and unfocus
  (`Shell_TrayWnd` focused with pointer parked outside the window, `867` over
  `2.5s` -> `0` over `10s`, resuming `870` over `2.5s` on refocus).

## Optimize batch review

The native catalogue starts with no selection. Guidance and read-only entries cannot run. Opening Settings has its own single plan and does not change the selected batch or count as maintenance. Single tasks use V1 except dead-startup removal, which needs V2 to bind the backup contents. Ordered batches use V2. The session binds confirmation to the reviewed plan, live digest and generation. A changed selection invalidates the review. A late preview cannot replace an execution.

Software, Status and Optimize keep actions outside the scrollable evidence reader. Arrow and page keys scroll the evidence without targeting the underlying list. Returning restores list focus. Running batches retain recorded audit IDs and outcomes while the next item runs. Cancellation only stops subsequent items. A dispatched task with no verified terminal is not a success.

Windows test binaries expose two ignored full-window tests. Set `DEVSWEEP_REVIEW_RECEIPT=scene:en:dark:125:expected_dispatches` and `DEVSWEEP_CONFIRM_WINDOW=720x560` (or `720x820`, `1240x560`, `1240x820`). Use `en` or `zh`, `light` or `dark`, and `100`, `110` or `125`. Run one test per process with `--ignored --nocapture --test-threads=1`. Close the window to check the dispatch count.

- `native_maintenance_review_receipt`: `catalogue`, `single`, `refused`, `mixed`, `cancel`, `settings`. Confirming `mixed` dispatches three synthetic operations. In `cancel`, confirm then stop during the first task within 120 seconds. Only the first task dispatches.
  In `catalogue`, check **Broken startup entries** alone or after **Flush DNS cache**, then choose **Review plan**. Expect `Danger` for either preview, compared with `Primary` in `single` and `settings`. Close without confirming for zero dispatches, or confirm for one or two synthetic calls respectively. A skipped removal must not mark the batch destructive.
- `native_long_host_review_receipt`: `picker` or `host`. Selecting a directory only prepares a review. A confirmed move dispatches once to the counting adapter.

These sessions use no preference files, tray or startup probes. They keep the native material and use isolated adapters, not host maintenance or software executors.

## Support surfaces

Protection, Rules and History retain independent searches and scroll offsets. A query never changes a workbench selection. Reveal the complete focused evidence row and return focus to the opener when closing the menu, font picker or Diagnostics. Use the same localized Doctor text for the clipboard and visible checks.

Move native focus to the highlighted item when opening or stepping through the menu. On entry to a support page focus Back, including while Doctor is loading. Keyboard navigation and UIA activation use the same transitions. Opening the font list focuses its search field; Tab reveals each option in both the list and Settings. A redraw on its own must not reset focus.

History reads each domain in a generation-bound background task. Reject replaced results. Preserve usable summaries with explicit read faults, unknown outcomes and cumulative lower bounds; never infer a complete batch from recorded codes. Session receipts and persisted audit summaries remain distinct. Protection writes belong to the explicitly reviewed path, use the core audited edit and invalidate prior previews. Keep additions effective immediately and removals protected until acknowledged. Unknown writes cannot be replayed.

## Settings diagnostics

Settings opens Doctor as a background read. CLI human output and desktop clipboard text use the same core report and bilingual catalogue. Missing storage, an ACL denial and unavailable permission evidence have distinct reason codes. A permitted access check does not prove an append. Both frontends inspect local files and version metadata without starting providers, creating audit files or taking settings locks.

After Back, a matching Doctor completion still clears the shell's busy indicator and notifies the window once. Discard the off-screen report or fault. A superseded generation cannot end a newer request.

## Analyze snapshot navigation

Map, list and details share snapshot-local IDs. The current directory and
snapshot-wide largest-file ranking have distinct ordered projections. Keep
the list unbounded within the folder's retained children; page it through
the shared shell. Only the first 60 positive measurements, including labelled
lower bounds, supply map area. Report the drawn total and the remaining,
zero and unknown counts separately from the snapshot and ranking limits.
Never use the current page, parent size or drive capacity as the denominator.

Only switching folders or snapshots can require rebuilding the folder order.
Theme, focus and page changes reuse it. Changing views or visiting a directory
moves the cursor, not the recycle selection. A real check change retires the
old review; a new snapshot cannot inherit the previous snapshot's numeric IDs.

## Analyze storage ownership

Analyze opens with the core storage overview. Home excludes the AppData roots. Nested categories report their containing row and additivity, and unknown sizes have no byte value. Opening a Clean-owned row starts a fresh Clean review and carries no selection, plan or digest. Analyze list, tree and explanation show the verified Clean rule. The shared Analyze plan checks the live selected paths and their overlap with Clean footprints again at preview and confirmation, including a selected directory whose descendant acquired a project marker after the scan.

Analyze identifies registered Windows browser and communication cache leaves independently of the owner's activity. A snapshot or saved plan that already identified a cache may still refuse it and its selected ancestors after registration changes. Clean requires its own fresh activity and eligibility checks before moving any selected leaf.

## Analyze Recycle Bin review

The preview button and file-row Enter enqueue the same read. A folder opens on Enter. Focus alone cannot change the checked IDs or consume a confirmation. Bind the read to the retained snapshot, checked IDs and generation. Show accepted IDs, individual refusals and covered descendants separately. All refused means no confirmation. Retire a review on a selection change, navigation away, replacement, cancellation or expiry (30 minutes). A late read cannot restore it.

The explicit confirmation control consumes one review. Run the strict core plan with its live digest on a worker. Never infer move authority from the map or from a previous observation. A dispatched write owns the exit guard across cancellation, deadlines and navigation until its own terminal result. Report unknown outcomes as unknown, not as cancellation or success. Windows test windows use unbacked sessions and a counting executor without a system move path.

Keep the operation ID, original scan root and result together in session History. Only the originating snapshot displays the receipt in its action bar, even when another scan of the same folder reuses the node IDs.
