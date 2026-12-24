# Plans and Reports

DevSweep uses versioned JSON documents so a scan can be reviewed, then turned
into a **new** saved plan. Observation JSON is not executable authority.

## Scan observation

`clean scan --format json` emits a V1 machine envelope:

- `schema_version`, `command` (`clean.scan`), `outcome`, `warnings`, `error`;
- `data`, the scan report.

The scan report has:

- `version`, the scan-report version;
- `plan`, an embedded untrusted cleanup-plan document;
- `health`, including completeness, diagnostics, and totals.

Health totals distinguish verified bytes, partial lower bounds, and unknown
target count. Incomplete sizing is evidence of uncertainty, not a reason to
assume an exact size.

`clean plan` and `clean review` accept the envelope or the report object
alone as `--observation`. The envelope must contain all six fields.
`outcome` must match the report: `succeeded` for a complete scan or
`partial` for a partial scan. `warnings` is an array of strings and
`error` must be `null`. A failed scan is not valid input even if `data`
contains a report. Do not pass either object to `clean preview` or
`clean execute`.

## Offline review page

`clean review --observation FILE --format json` emits a V1 `clean.review`
envelope. `outcome` is `succeeded` or `partial` for the whole report, not
just the visible rows. Its `data` contains:

- `report` and `matched`: counts (`count`, `recycle`, `command`, `inspect_only`)
  and `totals` (`verified_bytes`, `partial_lower_bound_bytes`, `unknown_target_count`)
  for all targets and all matches, respectively. Neither changes when you turn
  the page. `report` also carries `completeness`, `diagnostics` and `coverage`.
  A `null` coverage value means the report contains no coverage evidence.
- `offset`, `limit`, `returned` and `rows`: the requested window and the
  actual number of rows returned. Each row gives the full `id`, `scope`
  (including `root` for projects), `path` if available, `rule_id`, `risk`,
  `action`, `evidence` and `sizing_warnings`. The action category is
  `recycle`, `command` or `inspect_only`.
- Each row's `size_confidence` qualifies `estimated_bytes`: `verified` includes
  measured zero, `lower_bound` is a positive minimum, and `unknown` has
  `null` bytes.

For `known_cache_dir` evidence, both human and JSON output show only the
evidence type and path. The scan report's `source` field can contain a command
line, so `clean review` omits it even when reading older reports.

The page omits cleanup intents, command lines, default selections and preview
digests. It cannot replace the scan file in `clean plan`.

## Cleanup plan

`clean plan --observation FILE --select TARGET_ID --output FILE` writes a new
plan file (not an envelope). The plan has version `2` and a list of selected
targets. A target records an ID, scope, ecosystem, kind, path, estimated size,
size completeness, last modified time, risk, reversibility, default selection,
evidence, and cleanup intent.

Evidence can identify a marker file, known cache directory, rule match, or
other observation that explains why DevSweep considered the target. The intent
states the rule-defined category of work the document claims, such as a
trash-backed project artifact or a registry-owned provider command. Validation
checks that claim against the built-in rule registry.

## Validation before execution

The JSON document is not a shell script. `clean preview` and `clean execute`
decode the saved plan as untrusted input, enforce the supported version and
strict fields, then validate each target and reconstruct the executable action
from its registered rule. Execution additionally requires the matching live
preview digest and `--confirm`. The program performs live authorization checks
again before side effects.

This design prevents a modified plan file from changing DevSweep into an
arbitrary command runner.

## Analyze reports are different

`analyze scan --format json` emits a read-only disk snapshot. Because that
document has no cleanup plan, `clean` rejects it as an observation or plan.
Use Analyze to understand capacity; use `clean scan` to create a reviewable
cleanup observation.

On the desktop, **Folder** pages through every retained child, 48 at a time.
**Largest files** ranks up to 100 retained files of at least 100 MiB across
the snapshot, not just the open folder. The treemap draws up to 60 positive
sizes from the active view. Area is relative to the sum of those sizes, not
free space or a whole-drive total. “At least” marks a lower bound. Use the
list for zero, unknown and omitted items. A partial snapshot may omit paths
entirely. Moving focus, turning pages and opening folders leave checks alone.
A Clean-managed item starts a new Clean review without carrying over a
selection, plan or approval.

`software inventory --format json` is likewise not a Clean plan. Software
selection uses `software plan --inventory FILE --select SOFTWARE_ID --output FILE`.

## Keep documents current

Do not treat an old JSON file as a permanent approval. Re-scan when the target
set, project identity, diagnostic health, or size estimate has changed. A v1
plan or a leftover observation-as-plan file must be replaced by a fresh
`clean scan` observation and a new `clean plan` output.
