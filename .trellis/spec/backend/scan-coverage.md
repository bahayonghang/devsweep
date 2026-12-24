# Scan coverage contract

## 1. Scope / Trigger

Use this contract when changing project/global discovery, scan health, CLI
Clean output, or desktop/TUI report presentation. Coverage explains what
was examined; it never grants cleanup authority. Core models in
`crates/devsweep-core/src/model/scan.rs` own the wire shape.

## 2. Signatures

```rust
pub struct ScanHealth {
    pub completeness: ScanCompleteness,
    pub diagnostics: Vec<ScanDiagnostic>,
    pub totals: ScanTotals,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coverage: Vec<ScanCoverage>,
}

pub struct ScanCoverage {
    pub id: String,
    pub scope: ScanCoverageScope,
    pub path: Option<PathBuf>,
    pub status: ScanCoverageStatus,
    pub target_count: usize,
    pub detail: String,
}
```

The scope wire tags are `project` and `provider`. Structs deny unknown fields;
enum variants serialize as `snake_case`. ScanReport remains version 1 and its
embedded untrusted cleanup plan remains version 2.

## 3. Contracts

- Global-only requests use `include_global=true`, `include_projects=false` and
  may have no roots. They never call project discovery. Project-only requests
  use the inverse flags and explicit roots; they never query global providers.
  Desktop requires absolute roots. CLI retains its `projects|global|all` grammar
  and default `all` scope with `.` root; do not transfer that implicit root to
  desktop requests.
- Emit one aggregate entry per `(scope, id)`. Provider fallback attempts belong
  to that provider's final outcome, not duplicate coverage rows. Repeated root
  selections must not duplicate the same effective project entry.
- Project coverage records the effective normalized root; provider coverage
  records its resolved path when one is available. An unresolved optional
  provider can have `path: null` and a precise typed outcome.
- `target_count` describes that coverage unit's observations. Do not sum these
  counts or multiply them by estimates to reconstruct report totals. The
  completed deduplicated plan owns capacity totals and selection eligibility.
- `detail` is sanitized explanatory text. Never parse it into a rule, path,
  action, command or permission decision; typed fields own classification.
- Missing legacy `coverage` decodes as an empty vector and reserializes without
  that field. It means coverage was not recorded, not that all folders were
  checked. Preserve legacy completeness/diagnostics without inventing scope.
- CLI `load_scan_report` reads a bare V1 Scan Report or the `data` in a
  `clean.scan` V1 envelope. Both must be JSON objects. Require all six
  envelope fields: `schema_version` 1, `command` `clean.scan`, `data`,
  `outcome` matching report health (`succeeded` or `partial`), `warnings`
  as an array of strings and `error` set to `null`. Never retry an invalid
  envelope as a bare report. Check the nested V2 plan independently and
  reject duplicate target IDs, including conflicts outside a selection.
  Decoding never probes target paths or calls the executor.
- Human `clean scan` precedes the full target list with requested scope,
  effective coverage, action counts, confidence totals, gaps and next steps.
  Distinguish complete empty, partial empty, Inspect Only and selectable results.
- `clean review` uses that decoder, not `validate_plan`. Match the recorded
  `Scope::Project` root by absolute lexical identity, never a target path,
  basename, prefix or live lookup. Exclude globals when filtering. Preserve
  report order and compute both summaries before slicing. Offsets never wrap.
  Missing coverage is `null` in the [review page](../../../docs/reference/plan-and-report.md#offline-review-page).
  Keep report completeness even on empty pages (partial exits 5). Never expose
  intents, program arguments, command text or digests, or accept a review page
  as a Scan Report.
- `clean plan` preserves explicit ID order. Check unknown and Inspect Only
  IDs in argument order before rejecting repeated selections. Keep the
  selected plan's `validate_plan` and create-new output boundary separate
  from read-only report decoding.
- An independently failed root/provider does not erase healthy observations.
  Invalid external plans still fail whole-plan validation. Discovery diagnostics
  are not an exception to the execution trust boundary.
- Coverage stays visible in empty and partial results. CLI human/JSON and
  the GPUI desktop must expose equivalent core facts for equal effective input options.
- Progress observations remain read-only and cannot become a completed plan.
  Scope, selection, protection and reviewed-rescan changes invalidate stale
  preview/confirmation state through the existing workflow.
- An unsafe Windows cache root that cannot be represented by the trusted rule
  registry belongs in typed coverage, not in an invalid Inspect Only target
  that would make healthy siblings fail whole-plan validation.
- Built-in Windows cache profiles live in `rules/definitions/cache_profiles.rs`.
  Discovery, saved-plan reconstruction and live checks consume the same profile.
  Each profile declares its application-data root, registration and leaf/entry
  scope, owner proof, retained data, default selection and bilingual rebuild cost.
  User Temp proves the current token's SID, seven-day age and exclusive access
  per entry. Reviewed shader leaves use bounded whole-tree file occupancy at
  scan, preview and dispatch. A deep holder makes the leaf busy and incomplete
  observation makes it unknown. Each leaf is independent.
- Steam and Epic's fixed current-user web profiles expose only direct HTTP and
  code cache folders at the profile root or under Default. Their own launcher
  and web helper must be idle. Shader and launcher targets are opt-in. See the
  [rules reference](../../../docs/reference/rules.md#windows-launcher-and-shader-caches)
  for the supported layouts and rebuild costs.
- The Windows cache catalogue covers Chrome and Edge stable, Firefox, VS Code,
  Cursor, stale user Temp and four Chromium preview channels. Chrome Beta,
  Chrome Canary (Chrome SxS), Edge Beta and Edge Dev cover only the direct
  `Cache` and `Code Cache` children of profiles with an object entry in
  Local State's `profile.info_cache` and valid Preferences in their default
  current-user layout. A malformed entry excludes only that profile. Preserve GPU/shader caches,
  unregistered profiles, sessions, extensions, logins and offline site data.
  Each preview channel shares its stable product's executable name. For a
  present channel with busy or unknown ownership, emit coverage with zero
  targets, ask the user to close the browser and rescan, and skip profile reads.
  Recheck registration, contents and the live owner at preview and dispatch.
- Stable Brave, Vivaldi, Opera and Opera GX check the current user's default
  layout and register only `Default` or numbered `Profile N` directories. Keep
  product-specific data, site storage and custom/portable roots. Opera and GX
  bind roaming registration and code cache to the same named local HTTP cache
  profile. The live digest binds each selected registration object. Recheck it
  immediately before moving its leaf. Both Opera editions share the `opera.exe` refusal. The CLI and desktop use the
  same profile catalogue and review only direct `Cache` and `Code Cache` leaves.
- node-gyp headers, Electron downloads, tsserver typings and PyInstaller
  binary caches have shared or embeddable runtime owners. Inspect only direct
  child names in their fixed Local AppData layouts. A matching directory yields
  `ownership_unknown` coverage and zero plan targets in every process state.
  Reject reparse roots and children before enumeration or descent. See the
  [rules reference](../../../docs/reference/rules.md#windows-developer-caches)
  for verified tool versions, entry points and leaf names.
- Bounded project-marker enumeration must distinguish exhausted/unreadable
  discovery from verified absence. A .NET marker beyond the cap yields an
  incomplete budget outcome; it must not silently disappear into empty coverage.
- Reviewed sizing replaces size observations, then rechecks a closed generated
  or Windows rule's current eligibility to retain a useful refusal reason.
  Successful sizing or newly idle ownership never promotes an existing Inspect
  Only intent; eligibility changes require a fresh scan and preview.
- Reviewed scans run the requested discovery phases first. A canceled scan
  cannot start a review, even if it already found the ID. Cancellation during
  review stops at a safe boundary and returns a cancellation error, not a
  completed report. Updating a size changes the row's position and totals,
  never the other rows' observations, evidence or selection.

## 4. Validation & Error Matrix

| Coverage status | Completeness effect | Presentation |
| --- | --- | --- |
| `complete`, `empty` | No partial effect by itself | Successfully examined, with targets or no targets |
| `absent`, `unsupported` | Optional absence/platform support is not a probe failure | Explain absent tool/path or unsupported provider |
| `skipped`, `protected`, `busy`, `ownership_unknown` | Partial | Explain why requested observation could not complete safely |
| `failed`, `timeout`, `output_truncated` | Partial | Show provider/root failure; never claim zero cleanable data |
| `canceled`, `budget_limited` | Partial | Keep partial/unknown size semantics and recovery guidance |
| Missing legacy coverage | Preserve recorded legacy health | Coverage not recorded; no whole-machine claim |
| Unknown enum/authority-bearing field | Reject at the closed wire boundary | Structured decoding error, no permissive fallback |
| Duplicate `(scope, id)` coverage entry | Reject malformed external payload | Do not silently select one conflicting observation |

Sizing and other diagnostics may independently make an otherwise successful
coverage unit's overall report partial. Optional absence never suppresses an
actual failed selected-root observation.

## 5. Good / Base / Bad Cases

- Good: one unreadable project root and one healthy root produce a partial
  report with both coverage entries and the healthy targets intact.
- Base: a genuinely empty valid root yields an `empty` entry and zero targets.
- Good: an older report lacking coverage remains readable with an explicit
  unavailable-coverage explanation.
- Bad: a failed provider returns an empty target list and the UI claims the
  system is clean; or the adapter drops an invalid action to bypass validation.

## 6. Tests Required

- Real scan-to-report-to-v2-validation fixtures for mixed healthy/failed roots
  and provider failures; assert retained healthy targets and typed partial state.
- Legacy missing-field roundtrip, duplicate-unit rejection and closed unknown-field/enum rejection.
- Provider absence, fallback, timeout, truncated output, cancellation and
  budget fixtures; assert status/completeness mapping rather than text alone.
- CLI human/JSON and desktop empty/partial display parity, including no
  invented freed-space claim and no selection derived from coverage entries.
- Malformed/reparse cache roots beside healthy targets, marker discovery past
  the enumeration cap, and busy/unknown-owner reviewed rescans retaining the
  refusal and Inspect Only intent. Python discovery and live validation share
  the same marker catalogue; a nearer marker added after preview refuses
  execution before any runner call.
- Regenerated TypeScript sample parity with Rust Serde; skipped empty fields
  are absent in fixtures, and nonempty samples exercise every shipped tag.

## 7. Wrong vs Correct

Wrong: `targets.is_empty()` implies complete coverage or successful cleanup.

Correct: show completed-plan targets together with the recorded health and
coverage; execution outcomes come from the executor's separate result. A scope
entry never substitutes for a validated intent and live preview digest.


## Tool-generated project output

The eight project layouts documented in [Rules](../../../docs/reference/rules.md#generated-project-directories) use opt-in selection. A missing project marker yields no matching row. An unsafe target path contributes only to coverage. A recognized root with insufficient generated evidence has inspection intent. Descending into refused output must never promote a nested copy to a cleanup target. Reuse the same generated-content validator at preview and immediately before moving. Ordinary Zig install trees remain inspection-only even when a saved document claims a trash intent.
