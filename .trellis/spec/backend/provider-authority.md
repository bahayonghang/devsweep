# Global owner-command authority

## 1. Scope and trigger

Read this contract when changing global command discovery, tool resolution,
configured cache roots, plan reconstruction, preview digests or dispatch.
`rules/definitions.rs` remains the sole catalogue; this guide is not a second
source of rule IDs or supported-version ranges.

Software MSI/update execution follows the same live-binding principle; see
[Software Host Actions](./software-host-actions.md) for its exact identity,
restriction, tool and result contracts. Display metadata and fixture execution
strategies do not become Software host authority.
Status termination uses a different live identity: PID plus creation FILETIME,
checked again on the actual process handle. See [Process Actions](./process-actions.md);
sampling rows and historical actions do not grant termination authority.

## 2. Boundaries

- `rules/configuration.rs` resolves the closed configured-root policy and
  validates reviewed provider versions.
- `process/executable.rs` and `process/provider_dispatch.rs` resolve the same
  executable path for discovery and execution.
- `execution/provider.rs` creates a private, live `ProviderBinding` and extends
  the core confirmation digest. Bindings are not serialized plan authority.
- `Executor` obtains fresh bindings before comparing the preview digest and
  rechecks the matching binding immediately before dispatch.

## 3. Required contracts

Windows Deno, mise and .NET must establish native entrypoint identity before any provider query. Pin the Deno and mise executable hashes to reviewed upstream artifacts. Verify the Microsoft Authenticode signer and signed host metadata for .NET. Retain the executable and its physical path components while querying and during confirmed dispatch. Unsupported platforms or unknown binaries report coverage without invoking the candidate. The isolated test dispatcher is available only to the provider-authority integration harness.

The Windows file binding shared with Software opens from the fixed drive root toward the file. Each directory handle must deny rename and replacement before the next name is inspected. Check the type and reparse attributes on the retained handle at every step. The final handle supplies the file bytes.

The v2 observation/plan continues to carry typed intent, never caller-supplied
program, argv or cwd. The trusted registry reconstructs the owner command.
Discovery runs bounded read-only queries only and reports an explicit coverage
outcome for failed, missing, unsupported, ambiguous or truncated probes.

For each selected global command, preview must bind all of:

- The normalized, live provider cache footprint matching the observation.
- The resolved executable and its content hash.
- A launcher/interpreter or fixed support script and its content hash when the
  command requires one.
- A fully validated version/capability response within a reviewed range.
- Relevant allowlisted nonsecret cache configuration, including its contents
  when changing a same-path configuration file could alter the command.

Do not retain full environment dumps, credentials or entire config contents in
evidence, logs or reports. Hash relevant configuration privately. A failed
binding is a refusal with rescan/review guidance, never a fallback to stale
authority. A legacy pathless provider observation cannot acquire a new live
footprint merely by being loaded as a saved plan.

Windows package-manager shims require a closed supported layout. A recognized
Node package entry executes native `node.exe` with the fixed CLI script as a
separate argv element; bind the shim, script and native binary. Never execute
untrusted `.cmd` text or compose a shell string. Unsupported layouts, including
unrecognized wrappers, remain explicitly unavailable.

On Windows, canonical paths remain the identity and hashing inputs for the shim,
script and native interpreter. Node's main-module loader requires a normal
absolute script argument instead of the Windows verbatim `\\?\` spelling.
Translate only the Node script argument's disk or UNC prefix; recanonicalize
that runtime path and require exact equality with the bound canonical script.
Reject other device namespaces, non-Unicode runtime arguments and conversions
that cannot resolve to the same canonical file. Do not normalize executable
identity, skip hashing, introduce a shell or widen the supported-version range.

On Unix, a supported Node entry must also use the closed package path and exact
`#!/usr/bin/env node` declaration. Resolve a native interpreter explicitly and
bind both its identity and the entry script; do not let an implicit shebang
interpreter escape the preview digest. Corepack proxies for Yarn and pnpm and arbitrary wrappers remain
unsupported. The Corepack cache rule below owns a separate fixed entry. Cross-platform source/tests do not substitute for native platform
execution evidence.

Yarn discovery and execution share `rules::yarn_configuration()`. Include the
selected supported rc file, including case-insensitive `YARN_RC_FILENAME`
selection, in the relevant configuration fingerprint. `yarnPath`/`yarn-path`
and environment delegation are explicitly refused rather than followed. Closed
parsing must reject ambiguous YAML forms and detect indented or quoted root keys
even around directives/document markers. An unchanged rc filename is not proof
that its relevant contents are unchanged.

The Yarn Classic 1.22.22 search policy also includes `YARN_CONFIG`,
`~/.config/yarn/config`, `~/.config/yarn`, `~/.yarn/config`, the platform
`CONFIG_DIRECTORY` (Windows `%LOCALAPPDATA%/Yarn/Config`, Unix
`$XDG_CONFIG_HOME/yarn` or the upstream home/root fallback), and Unix
`/etc/yarn/config` and `/etc/yarnrc`. Inspect these before any provider query.
Relative configuration selectors, unreadable/nonregular files and rc `--...`
arguments are unsupported. Such arguments can change cwd or load another rc;
never silently ignore them or expand them into command authority. Ordinary
directories and absent rc files remain valid missing-file cases. Fingerprint
only relevant nonsecret values and the selected source paths.

Gradle, NuGet and inspect-only Go-directory overrides use the same trusted
resolver in discovery, registry reconstruction and live safety. Relative,
protected, reparse or otherwise unsafe paths do not become valid merely because
an environment variable names them. Cargo home remains inspect-only.

Live safety, explicit selection, confirmation and durable execution audit still
apply. An owner command is irreversible and not selected by default. Observed
store occupancy is not a promise of its eventual pruning yield.

## 4. Errors and drift

| Condition | Required outcome |
| --- | --- |
| Missing tool | Explicit absent coverage; no cleanup authority |
| Unsupported version or wrapper | Explicit unsupported/refusal reason |
| Yarn delegated entry or unsupported rc syntax | Refuse before provider dispatch; do not ignore the setting |
| Ambiguous/truncated/failed path probe | Incomplete coverage; no inferred path |
| Tool, interpreter or same-path script content changes after preview | Reject stale confirmation before cleanup |
| Relevant config content or footprint changes after preview | Reject or require rescan before cleanup |
| Identity changes between initial binding and dispatch | Refuse that dispatch through the executor outcome/audit path |
| Empty but successfully inspected cache | Empty coverage, distinct from failure |

## 5. Examples

A pip launcher binds both its resolved launcher and reported interpreter.
A standard npm Node shim binds the `.cmd`, `npm-cli.js` and `node.exe` contents
while executing no command-shell text. An unknown shim receives a supported
layout explanation instead of silently acquiring equivalent authority.

## 6. Required verification

Use separate-process fixtures with private PATH/home/config to avoid mutating
global test environment. Exercise real scan, saved report, v2 plan validation,
live preview and simulated owner-command execution. Include spaces, Unicode,
Python fallback, supported/unsupported version boundaries and same-path binary,
script and relevant config replacement. Sentinel files must remain intact.
Do not replace this chain with a test-only validated-plan constructor.
Cover custom Yarn rc selection, indented/quoted delegation, document markers,
environment case variants and an unchanged entry script with a replaced native
Node interpreter. Unrelated credential content must not affect the binding.
Windows dispatch tests must distinguish the runtime argv spelling from canonical
support identities, cover disk/UNC paths with spaces and Unicode, refuse changed
identity after normalizing verbatim-only names, and retain script replacement
checks. Native acceptance uses real Node with read-only isolated cache discovery
and preview; the simulated `process_fixture` interpreter does not test Node's
main-module path handling.
Classic fixtures also cover the extra user/platform/explicit config sources,
same-path content changes, relative selectors and rc argument refusal. Record
all simulated provider calls so discovery and preview tests prove refusal
before even a version/cache query, not merely before simulated cleanup.

### Reviewed multi-root and interpreter-backed caches

Conda and Poetry rebuild a fixed isolated Python module invocation with plugins and bytecode writes disabled. Bind the discovered entry, interpreter, module entry and cleanup implementation. A Poetry virtual environment also binds its base interpreter and configuration. A tarball-only conda dry-run must agree with its single configured package directory and the live files. Poetry permits only the exact PyPI repository and checks virtual environment separation. NuGet binds the named SDK assemblies, four distinct named cache results and the selected HTTP or temp leaf.

Mise's global clear also affects its environment and task-artifact state. Require explicit roots, completed migrations, a contained effective task cache and both reviewed state leaves. Store the secondary paths in observation evidence, recompute them from live configuration at preview and before dispatch, and apply user protections to each. Run mise offline with automatic pruning, hooks and file configuration disabled. Deno's mixed storage yields coverage only.

Corepack's package entry invokes a second implementation file. Bind the native Node interpreter, fixed entry, implementation bundle and the recognized Windows launcher bytes. A custom launcher beside a valid package is refused before version discovery. Verify each supported single-file Yarn release against its local Corepack marker and SHA-512 hash before allowing the versioned cache directory. Unrecognized entries or overlapping retained data prevent dispatch. See the [bilingual rule reference](../../../docs/reference/rules.md) for the reviewed versions and arguments.

## Desktop software authority

The GPUI Software worker passes one exact current-user MSIX, unmanaged MSI
or eligible Steam selector to core live inventory, preview and execution. A file-loaded
inventory cannot supply a production uninstall intent. MSI review binds the
observed user registration and tool evidence. Execution reacquires authority
through the same core executor as the CLI. Current-user unmanaged MSI waits up to ten minutes for Installer idle. Cancellation, timeout, unknown mutex state or changed registration prevents dispatch. A process exit of 1618 after dispatch is audited as failure. Ordinary ARP uses only the fixed
`ms-settings:appsfeatures` URI. Neither ARP metadata nor display strings enter
an executable or clipboard plan command.

Steam is the only vendor adapter. A current-user ARP subkey must contain
exactly `Steam App ` followed by ASCII decimal digits in 1–4294967295.
Bind the current user's registered SteamExe, fixed local canonical file,
physical identity and content, valid Valve Authenticode signer and signed
original filename. Check again under retained no-write/no-rename handles
at handoff. Pass only `steam://uninstall/<numeric-id>` directly to that
executable and release the child handle. A default protocol handler and
registry command fields have no authority. Keep NoRemove/protection checks.
After durable dispatch-start, poll the exact hive/view/subkey every two
seconds for up to ten minutes. Authoritative absence means removed, continued
presence means still installed, and conflicting or unreadable evidence means
unknown. Restart reconciles a pending dispatch by observation alone.
Game entries skip leftover directory discovery, including application-data name matches outside a library. Steam removal receipts never grant leftover authority.

Post-uninstall folder moves retain the original inventory, software identity
and durable uninstall operation ID. A selected candidate goes through strict
live plan, digest validation, audit and Recycle Bin execution. MSI needs
exit 0, uninterrupted monitoring and verified absence for the exact SID and
identity. Registry residue in the existing CLI is a closed file fixture named
`DevSweepResidue` with verified backup and conditional restore. It grants no
Windows registry subtree authority.

## 7. Wrong and correct

Wrong: execute a saved `program` string, trust an old cache path, infer shell
arguments from wrapper text, or treat an unchanged file path as unchanged tool
identity.

Correct: reconstruct a closed command, query and hash current authority, compare
the current confirmation digest, then perform the same live checks at dispatch.

## Ordered Optimize batches

A single CLI `optimize plan --operation ID` retains the V1 plan, digest, run output and Settings-handoff contract. Repeating the flag produces a V2 plan containing distinct Execute catalogue IDs in selection order. Validate the saved plan before resolving any row. The V2 live digest binds the catalogue version, order, executable identities and skip reasons. Dead-startup review additionally binds the original backup content, deletion kinds and target/link paths. Raw facts do not leave the digest.

`MaintenanceExecutor::execute_batch` requires explicit confirmation, acquires the one-operation permit and journal lock, recovers pending operations, and recomputes the entire live preview. A mismatch aborts before dispatch. Before each remaining ready item, preflight and compare its identity again. Keep previously skipped rows skipped. The cancellation token is checked between items and is not passed into an already running adapter.

The Optimize V1 journal accepts an optional `batch_id`. Each item owns its own operation ID. A never-dispatched row records a single closed `Skipped { reason }` transition. An executed row keeps the V1 validated, dispatch, completion and terminal transitions. `history show --operation-id` accepts an item ID or the batch ID. Only confirmed durable successes contribute to history totals. Audit errors stop further dispatch and preserve recovery evidence.

New batches also record their selected item count in `batch_size`. A batch detail uses the requested batch ID and summarizes every member's lifecycle. A missing count, missing member, or incomplete lifecycle leaves the aggregate partial and unknown. Earlier audit rows remain readable. Their individual operation details retain the recorded outcomes.


## Windows JetBrains IDE caches

The shared Windows profile resolves only `caches` and `index` below a named, versioned product in the default Local AppData vendor root. Current process enumeration and nested retention checks repeat through preview and dispatch. Registered launchers block the whole group, as does inconclusive ownership from a generic JVM. The independently reported `jetbrains.caches` root keeps its inspect-only intent.
