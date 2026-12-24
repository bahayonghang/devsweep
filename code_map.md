# Code Map

Start here before broad grep or repo-wide search. This repository is a Cargo
workspace with reusable core and CLI/TUI crates plus Trellis/Codex scaffolding.

## Root

- `Cargo.toml` - virtual workspace membership and shared package metadata.
- `justfile` - local command registry. `just ci` is the canonical gate.
  `just gpui-dev` starts the GPUI desktop window; `just gpui` is its gate.
- `.github/workflows/ci.yml` - CI parity for format, check, test, and clippy on
  Windows, Ubuntu, and macOS, plus Windows/Ubuntu MSRV jobs. Hosted runs start
  from pull requests and manual `workflow_dispatch`, not from every push to
  `dev`.
- `README.md` - current user-facing safety model, usage, validation, and release
  archive notes.
- `design.md` - historical product and architecture design context. Treat
  current code, README, tests, and Trellis specs as stronger evidence when they
  differ.

## Rust Source

### Core

- `crates/devsweep-core/src/lib.rs` - public reusable core module boundary.
- `crates/devsweep-core/src/doctor/` - offline environment checks and shared bilingual diagnostic report for CLI and desktop Settings.
- `crates/devsweep-core/src/cargo_metadata.rs` - neutral Cargo scope probes, result classification,
  JSON parsing, and diagnostics shared by scanning and live authorization.
- `crates/devsweep-core/src/digest_encoding.rs` - private lowercase hex encoding;
  domain modules retain ownership of digest preimages and wire prefixes.
- `crates/devsweep-core/src/services.rs` - frontend-neutral scan, inventory,
  and cleanup service traits plus production adapters.
- `crates/devsweep-core/src/model/mod.rs` - public domain-model interface.
- `crates/devsweep-core/src/model/plan.rs` - v2 persisted plan DTOs and internal cleanup domain
  values.
- `crates/devsweep-core/src/model/scan.rs` - scan report, root/provider coverage, health, diagnostics, totals, and sizing
  warning contracts.
- `crates/devsweep-core/src/plan/mod.rs` - `UntrustedPlan` to opaque `ValidatedPlan` trust boundary.
- `crates/devsweep-core/src/plan/digest.rs` - private canonical manifest and SHA-256 digest.
- `crates/devsweep-core/src/rules/mod.rs` - rule catalogue, display formatting, and trusted
  intent-resolution interface.
- `crates/devsweep-core/src/rules/definitions.rs` - built-in rule facts and IDs, including the Windows profile submodule.
- `crates/devsweep-core/src/rules/registry.rs` - private typed intent-to-action reconstruction.
- `crates/devsweep-core/src/rules/configuration.rs` - shared trusted configured global-cache roots.
- `crates/devsweep-core/src/rules/generated.rs` - marker, generated-content, repository and live-owner proof for new project outputs.
- `crates/devsweep-core/src/rules/definitions/owner_commands.rs` and `rules/owner_cache/` - fixed owner commands, bilingual catalogue and shared live footprint proofs.
- `crates/devsweep-core/src/rules/definitions/cache_profiles.rs` - Windows cache layouts, ownership, retained data and bilingual rebuild costs.
- `crates/devsweep-core/src/rules/windows_caches.rs` - closed current-user browser, editor and versioned JetBrains IDE cache discovery and temporary-entry eligibility.
- `crates/devsweep-core/src/scan_preferences.rs` - explicit desktop scan-root validation and atomic persistence.
- `crates/devsweep-core/src/test_support.rs` - test-only fixture helpers, including a temp dir without symlinked ancestors.
- `crates/devsweep-core/src/project_footprints.rs` - shared lexical footprint index, per-owner attribution and subset lower bounds for advisories and desktop Clean.
- `crates/devsweep-core/src/clean_advisories/` - pure project capacity advice, confidence-aware subtotals and the separate whole-GiB threshold store.
- `crates/devsweep-core/src/filesystem/mod.rs` - shared filesystem safety and sizing interface.
  `ProposedFile` checks result names against transaction destinations and selected move sources.
- `crates/devsweep-core/src/filesystem/identity.rs` - lexical normalization and live file identity.
- `crates/devsweep-core/src/filesystem/local_path.rs` - retained physical path components for verified Software and native provider commands.
- `crates/devsweep-core/src/filesystem/containment.rs` - containment and current-executable checks.
- `crates/devsweep-core/src/filesystem/occupancy.rs` - bounded per-file occupancy facts.
  Windows cross-checks Restart Manager owners against the exact file handle's PID list to
  detect mapped views. Windows reserves this PID information class, so unsupported or
  incomplete replies yield unknown. Analyze retains its V1 owner fields.
- `crates/devsweep-core/src/filesystem/reparse.rs` - no-follow symlink/reparse-point inspection.
- `crates/devsweep-core/src/filesystem/sizing.rs` - bounded, cancelable, no-follow tree sizing.
- `crates/devsweep-core/src/process/mod.rs` - bounded process runner and typed request/result policy.
- `crates/devsweep-core/src/process/cancel.rs` - cooperative cancellation observers.
- `crates/devsweep-core/src/process/capture.rs` - bounded stream capture and output sanitization.
- `crates/devsweep-core/src/process/tree.rs` - Windows Job Object and Unix process-group lifecycle.
- `crates/devsweep-core/src/process/executable.rs` - shared executable lookup for provider discovery and binding.
- `crates/devsweep-core/src/process/provider_dispatch.rs` - native provider dispatch and closed Windows Node-shim identities without shell execution.
- `crates/devsweep-core/src/scan/mod.rs` - `Sweeper` merge/progress/report interface and sole
  production ranking call site.
- `crates/devsweep-core/src/scan/downloads.rs` - opt-in Windows Downloads review and live MSI, age, identity and occupancy checks.
- `crates/devsweep-core/src/scan/ranking.rs` - capacity ordering, conservative
  default selection and order-only repositioning after a reviewed measurement.
- `crates/devsweep-core/src/scan/tests/reviewed.rs` - live scope, sizing,
  cancellation, ordering and sibling-preservation scenarios.
- `crates/devsweep-core/src/scan/project/mod.rs` - marker-first traversal, diagnostics, and reviewed
  target rescan.
- `crates/devsweep-core/src/scan/project/cargo.rs` - scan-lifetime Cargo workspace cache.
- `crates/devsweep-core/src/scan/project/dedupe.rs` - owner/action grouping,
  component-ordered footprint reduction and shared Cargo restrictions.
- `crates/devsweep-core/src/scan/global/mod.rs` - global provider target construction.
- `crates/devsweep-core/src/scan/global/probe.rs` - bounded read-only provider command probes.
- `crates/devsweep-core/src/scan/global/mbx.rs` - public mbx version/shared-location coverage without storage traversal or cleanup authority.
- `crates/devsweep-core/src/inventory/mod.rs` - read-only capacity inventory orchestration.
- `crates/devsweep-core/src/inventory/pnpm.rs` - bounded pnpm project-reference and orphan evidence
  inspection.
- `crates/devsweep-core/src/execution/mod.rs` - explicit-selection execution orchestration and the
  authorize/audit/dispatch state machine.
- `crates/devsweep-core/src/execution/audit.rs` - durable JSONL action journal and replay logic.
- `crates/devsweep-core/src/execution/command.rs` - bounded command and trash runner adapters.
- `crates/devsweep-core/src/execution/provider.rs` - live provider footprint/tool/configuration binding for preview and execute.
- `crates/devsweep-core/src/execution/safety/mod.rs` - sole live authorization funnel.
- `crates/devsweep-core/src/execution/safety/protections.rs` - versioned atomic user-protection
  persistence.

### Five-mode core

- `crates/devsweep-core/src/ai/tool_versions.rs` resolves the Windows Copilot CLI and Cursor Agent distributions and checks live occupancy. `ai/plan.rs` and `ai/scan.rs` provide the cancelable live preview and content/index hashing. `ai/execute.rs` compares digests and owns recoverable moves, cancelable recovery listings and restore planning.

- `crates/devsweep-core/src/analysis/largest.rs` - bounded size ranking of retained snapshot files.
- `crates/devsweep-core/src/analysis/mod.rs` - bounded read-only Analyze walker and snapshots.
  The walker never creates cleanup authority.
- `crates/devsweep-core/src/analysis/overview.rs` and `coverage.rs` - read-only storage observations and live Clean footprint checks.
- `crates/devsweep-core/src/analysis/model.rs` - Analyze V1 snapshot, node, warning, and budget
  types.
- `crates/devsweep-core/src/analysis/walker.rs` - two-worker traversal with accounted caps.
- `crates/devsweep-core/src/analysis/actions.rs` - node path rebuild, Explorer reveal, and the
  confirmed `analyze.trash` Recycle Bin plan run by the Clean executor.
- `crates/devsweep-core/src/software/updates/batch.rs` - ordered package-update selection, shared preview digest and per-item execution gate.
- `crates/devsweep-core/src/software/mod.rs` - installed-software inventory and preview planning.
  Never reads vendor uninstall command fields as authority.
- `crates/devsweep-core/src/software/evidence.rs` - pure optional icon/date parsing and shared
  validated date projection; display metadata never grants host-action authority.
- `crates/devsweep-core/src/software/plan.rs` - Software selection plan validation.
- `crates/devsweep-core/src/software/execution/mod.rs` - private live MSIX/MSI
  authorization, durable dispatch and exact-identity requery/recovery.
- `crates/devsweep-core/src/software/execution/msi.rs`,
  `crates/devsweep-core/src/software/msi_authority.rs` -
  current-user unmanaged MSI qualification, fixed system Installer dispatch,
  typed SID/context proof and MSI-specific outcome evidence.
- `crates/devsweep-core/src/software/file_authority.rs` - bounded read-only
  physical-file/content binding and retained no-reparse path guards.
- `crates/devsweep-core/src/software/updates.rs` - read-only upgrade observations
  plus reviewed one-package execution with tool/capability/source binding and audit.
- `crates/devsweep-core/src/software/startup.rs` - startup items; current-user `StartupApproved` write only.
- `crates/devsweep-core/src/software/leftovers.rs` - leftover discovery, plan digest, and Recycle Bin move.
- `crates/devsweep-core/src/optimize/mod.rs` - closed eight-id Windows maintenance catalogue.
- `crates/devsweep-core/src/optimize/catalogue.rs` - exhaustive operation ids and badges.
- `crates/devsweep-core/src/optimize/updates.rs` - local Windows Update cache and independent reboot-marker observations.
- `crates/devsweep-core/src/optimize/plan.rs` - one-operation plan and live preview digest.
- `crates/devsweep-core/src/optimize/execution.rs` - DNS flush and frozen Settings URI launch.
- `crates/devsweep-core/src/status/mod.rs` - bounded read-only Status snapshots and live sampling.
- `crates/devsweep-core/src/status/sampler.rs` - snapshot/live producer and lifecycle events.
- `crates/devsweep-core/src/status/channel.rs` - bounded lossless Status delivery with cancellation and terminal reserves.
- `crates/devsweep-core/src/status/pdh.rs` - read-only PDH probe for GPU engine and thermal-zone counters.
- `crates/devsweep-core/src/status/keep_awake.rs`, `keep_awake_session.rs` -
  core finite request plans/digests and same-thread ownership with the shared
  explicit loopback session protocol; no daemon or liveness receipt.
- `crates/devsweep-core/src/status/keep_awake_audit.rs` - redacted bounded Status
  action journal, distinct from session-control credentials.
- `crates/devsweep-core/src/status/process_action.rs`,
  `crates/devsweep-core/src/status/process_action_audit.rs` -
  PID/creation-time-bound process review, protected classes and audited termination;
  process-specific events share the Status journal without becoming liveness proof.
- `crates/devsweep-core/src/optimize/batch.rs` - ordered maintenance plans, live batch previews, item boundaries and recorded audit outcomes.
- `crates/devsweep-core/src/history/totals.rs` - aggregate terminal results by domain and track incomplete evidence.
- `crates/devsweep-core/src/history/mod.rs` - inspect-only reader for the fixed
  Clean/Software/Optimize/Status V1 domains, including Software support lifecycle.

### CLI And TUI

- `crates/devsweep-cli/src/main.rs` - minimal binary entrypoint delegating to `devsweep::run()`.
- `crates/devsweep-cli/src/lib.rs` - CLI library boundary exporting only `run`.
- `crates/devsweep-cli/src/application/mod.rs` - tracing initialization, `Cli::parse`, bare-TUI
  routing, and typed dispatch. Shipped roots: `clean`, `software`, `optimize`, `analyze`,
  `status`, `history`, `completion`, `doctor`.
- `crates/devsweep-cli/src/application/cli.rs` - private Clap definitions and command-surface tests.
- `crates/devsweep-cli/src/application/output.rs` - pre-dispatch action output checks, V1 JSON/NDJSON
  envelopes, exclusive creation, stdout pipe handling and error delivery.
- `crates/devsweep-cli/tests/action_output.rs` - isolated action output matrix and real pipe,
  late file conflict and audit checks with a recording Status session.
- `crates/devsweep-cli/src/application/commands/mod.rs` - compiler-registered dispatch tree.
- `crates/devsweep-cli/src/application/commands/clean.rs` - `clean {scan,review,plan,preview,execute}`. `load_scan_report` is the shared read-only decoder for review and plan.
- `crates/devsweep-cli/src/application/commands/clean_review.rs` - human scan summaries and offline `clean.review` project matching, pagination and evidence projection.
- `crates/devsweep-cli/src/application/commands/software/mod.rs` - `software {inventory,plan,preview,uninstall}`.
- `crates/devsweep-cli/src/application/commands/optimize.rs` - `optimize {list,plan,preview,run}`.
- `crates/devsweep-cli/src/application/commands/analyze.rs` - Analyze scan, saved-snapshot queries, and reviewed recycle plans.
- `crates/devsweep-cli/src/application/commands/status.rs` - Status snapshot/live
  and the thin shared-core keep-awake session adapter.
- `crates/devsweep-cli/src/application/commands/history.rs` - `history {list,show}`.
- `crates/devsweep-cli/src/application/commands/protect.rs` - `clean protect {list,add,remove}`.
- `crates/devsweep-cli/src/application/commands/rules.rs` - `clean rules {list,show}`.
- `crates/devsweep-cli/src/application/presentation/mod.rs` - bilingual human renderers over typed
  outcomes.
- `crates/devsweep-cli/src/application/presentation/clean.rs` - Clean dry-run count, capacity estimates and live digest. The Clean command joins ordered outcomes to plan details.
- `crates/devsweep-cli/tests/project_occupancy.rs` - isolated selection, bilingual preview parity, stale confirmation and Windows occupancy refusals.
- `crates/devsweep-cli/tests/cli_contract.rs` - exhaustive parser/help contract.
- `crates/devsweep-cli/tests/five_mode_contract.rs` - shipped-mode reachability and fail-closed roots.
- `crates/devsweep-cli/tests/clean_plan.rs` - saved Scan Report compatibility,
  ordered selection and rejection through CLI processes and large in-process argv.
- `crates/devsweep-cli/tests/clean_review.rs` - bilingual scan decisions, moved
  projects, report rejection, shell completions and 10,000-row offline paging.
- `crates/devsweep-cli/src/bin/process_fixture.rs` - child/grandchild process-tree test fixture.
- `crates/devsweep-cli/src/tui/mod.rs` - crate-private TUI composition entrypoint (bare `devsweep`).
- `crates/devsweep-cli/src/tui/shell/mod.rs` - five-mode shell navigation and presentation settings.
- `crates/devsweep-cli/src/tui/modes/` - Clean, Software, Optimize, Analyze, and Status adapters.
- `crates/devsweep-cli/src/tui/terminal.rs` - raw-mode and alternate-screen lifecycle.
- `crates/devsweep-cli/src/tui/display.rs` - pure presentation shared by state and rendering.
- `crates/devsweep-cli/src/tui/app/` - app state, reducer transitions, selection, jobs, and tests.
- `tui/app/review/domains.rs` and `tui/runtime/review/domains.rs` - Clean AI and Software query rows, saved plans and domain-specific confirmation.
- `tui/app/review.rs`, `tui/runtime/review.rs` and `tui/render/review.rs` - keyboard review, core action dispatch and result display for all five pages and cumulative History under `crates/devsweep-cli/src/`.
- `crates/devsweep-cli/src/tui/runtime/mod.rs` - event loop, effects, channels, cancellation, and
  cleanup single-flight.
- `crates/devsweep-cli/src/tui/runtime/workers.rs` - worker execution and event translation.
- `crates/devsweep-cli/src/tui/runtime/mailbox.rs` - latest scan observation and bounded ordered worker lifecycle delivery.
- `crates/devsweep-cli/src/tui/runtime/tests.rs` - fake-service and runtime behavior tests.
- `crates/devsweep-cli/src/tui/render/` - pure layouts, views, overlays, themes, and render tests.
- `crates/devsweep-cli/src/tui/support/` - History, Protection, and Rules surfaces.
- `crates/devsweep-cli/src/tui/test_support.rs` - test-only keys, plans, and render helpers.

### GPUI desktop (`desktop-gpui/`, standalone workspace)

- `desktop-gpui/src/main.rs` - native entry; loads preferences, then `view::run`;
  explicit Clean review fixtures use an isolated unbacked session and fail closed.
- `desktop-gpui/DESIGN.md` and `src/ui.rs` - native mint contract, themes, material and shared controls; `src/input.rs` shapes search text at the inherited app scale.
- `desktop-gpui/src/view.rs` - `ShellView`: actions, key bindings, responsive five-tab title bar, fallback focus and background-job dispatch; `panel_entries` is a test-only text projection.
- `desktop-gpui/src/view/page_clean.rs` - single-step scope setup, folder edits, one-scan consent, progress and review. `Session` owns the saved-root observations and edit transaction.
- `desktop-gpui/src/fonts.rs` - cached local font catalogue, bounded searchable choices and missing-family detection; Settings owns enumeration and selection.
- `desktop-gpui/src/view/page_support.rs` - grouped Settings, Doctor and searchable evidence with separate scroll positions. `SupportFocus` routes keyboard focus between the menu, supporting pages and font chooser. `desktop-gpui/src/shell/settings.rs`, `history.rs` and `protection.rs` own explicit save snapshots, audit observations and exact-path changes respectively.
- `desktop-gpui/src/view/page_*.rs` - Clean, Software/Optimize, Analyze, Status, and Settings/support pages.
- `desktop-gpui/src/analyze_window/recycle.rs`, `shell/analyze_recycle.rs` - Analyze live review, explicit single-use dispatch and terminal receipts; `shell/analyze_recycle/native.rs` gates a Windows test window without system moves.
- `desktop-gpui/src/view/paging.rs` - shared page range, accessible controls, native row focus and scroll reveal for the shell's ID windows.
- `desktop-gpui/src/shell.rs` - `Session` state machine, shared close decision and generation-guarded `BackgroundJob` queue.
- `desktop-gpui/src/shell/confirmation.rs`, `desktop-gpui/src/view/confirmation.rs` - current review identity, explicit keyboard, pointer and UIA activation, and blocked-close feedback.
- `desktop-gpui/src/host_action_tests/native_receipt.rs`, `desktop-gpui/src/view/host_receipt_window.rs` - Windows debug receipts, including the paused `Atlas.Editor` counting executor.
- `desktop-gpui/src/shell/workers.rs` - owned worker terminals, cancellation and deadline handling for queued jobs and Clean/AI; `shell/workers/tests.rs` drives controlled failures, retries and late delivery.
- `desktop-gpui/src/clean_workbench.rs` - Clean scope, project/category review,
  scoped selection, background validation and per-target results. Its
  `projection.rs` tracks overlapping paths and estimate confidence.
- `desktop-gpui/src/view/page_clean/review.rs` - focused evidence, cached
  overview and fixed preview/confirmation controls. `shell/clean_receipt.rs`
  exercises the native window against isolated projects and a counting executor.
- `desktop-gpui/src/clean.rs`, `clean_ai.rs` - isolated AI home gate, category
  selection snapshots, worker preview and separate execution/recovery evidence.
  `shell/workers/tests.rs` hosts the synthetic native AI receipt.
- `desktop-gpui/src/clean_map.rs` - confidence-qualified disk-map projection;
  no execution authority.
- `desktop-gpui/src/software_review.rs`, `optimize_board.rs`, `workbench_review.rs` - Software/Optimize review models; host reads only in `load_host`.
- `desktop-gpui/src/host_review.rs`, `view/host_review.rs` - target-bound host previews,
  full evidence, keyboard scrolling, fixed confirmation and return controls for
  Software and Status. Optimize reuses the evidence reader.
- `desktop-gpui/src/host_action_tests.rs` - fake-executor Session regressions for
  stale authority, inverse startup review, finite leases and lifecycle cleanup.
- `desktop-gpui/src/view/page_workbench.rs` - Software task tabs, indexed rows,
  responsive details and read-only directory inspection.
- `desktop-gpui/src/shell/software_tests.rs` - isolated full-window Software
  scenarios and 10,000-entry projection measurement.
- `desktop-gpui/src/software_icons.rs` - bounded positive/negative icon cache and
  local fixed-drive, no-reparse resource reads for background Software jobs.
- `desktop-gpui/src/host_review/` - reviewed uninstall identity and receipt-bound leftover moves.
- `desktop-gpui/src/shell/optimize_batch.rs`, `shell/optimize_batch/evidence.rs`, `view/page_optimize.rs` - single and ordered plans, Settings handoffs, progress, cancellation and per-item receipts.
  `desktop-gpui/src/copy.rs` pairs each Optimize title with its impact or guidance and confirmation details.
- `desktop-gpui/src/tray/windows.rs`, `desktop-gpui/src/view/tray_panel.rs` - Windows notification callbacks, panel visibility and shared Status samples.
- `desktop-gpui/src/analyze.rs`, `analyze_window.rs` - Analyze selection and cached folder/ranked projections shared by `view/page_analyze.rs`. `shell/analyze_navigation.rs` covers paging, focus and the Windows display fixture.
- `desktop-gpui/src/view/page_status.rs`, `src/status_panel.rs` - sample age, trend peaks, process counts and the main/tray readings.
- `desktop-gpui/src/view/tray_panel/receipt.rs`, `src/shell/status_replay.rs` - isolated Windows receipt, synthetic samples, failure, subscription and refresh counts.
- `desktop-gpui/assets/` - beaver master PNG/ICO, licensed Earth still (see `desktop-gpui/THIRD_PARTY_NOTICES.txt`), original `icons/*.svg`.
- `desktop-gpui/vendor/gpui_windows/` - patched GPUI Windows backend.
- Linux review build: `cargo build --features linux-preview` (X11 backend, not a delivery target).

### Performance evidence tools

- `tools/measure-readonly.py` - isolated read-only CLI workloads and task-owned process-tree sampling.
- `tools/status-sink-smoke.py` - release CLI slow-reader/broken-pipe and create-new JSON output checks with natural-exit evidence.
- `tools/provider-golden-parity.py` - isolated repaired-provider B3/C2 release CLI envelope parity, fixture preservation and offline semantic reassessment.
- `tools/owned-console-smoke.py` - hidden owned-console Status signal/file and TUI input checks; keeps unsupported resize and failed attempts explicit.

The dependency direction starts at `main -> devsweep::run -> application ->
devsweep-core`. Core modules never import CLI or TUI code. TUI render code
remains read-only and backend discovery layers remain non-mutating.

## Agent skill packages

- `skills/devsweep-inspect/` - Production agent skill that inspects with the
  globally installed DevSweep CLI, recommends cleanup, and may execute a
  confirmed Cleanup Plan. Recommend-only until the user confirms a displayed list.

## Specs And Workflow

- `.trellis/spec/backend/index.md` - backend pre-development checklist and
  links for scanner, executor, CLI, logging, and data-contract work.
- `.trellis/spec/frontend/index.md` - ratatui/TUI pre-development checklist and
  links for render, state, event, and type-safety work.
- `.trellis/workflow.md` and `.trellis/scripts/` - Trellis task lifecycle and
  context helpers.
- `.agents/skills/`, `.codex/agents/`, `.codex/hooks.json`, and `.claude/` -
  local platform scaffolding. These paths are ignored by git in this checkout
  unless policy changes.

## Generated Or Ignored Paths

- `target/` - Cargo build output.
- `dist/` - release archive output from `just release-archive`.
- `node_modules/` - documentation-site dependencies from root `npm ci`.
- `docs/.vitepress/dist/` and `docs/.vitepress/.temp/` - VitePress build output.
- `__pycache__/` and `*.pyc` - Python tool and test bytecode.
- Do not add nested guidance for generated, vendored, dependency, cache, or
  build-output directories.
