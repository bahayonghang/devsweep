# devsweep

`devsweep` is a safety-first developer cleanup planner and executor. It scans project build artifacts and global developer caches, writes an observation, lets you save an explicit plan, and executes only after a live preview digest and `--confirm`.

## Safety Model

- Cleanup is observational until you save a **new** plan. `clean scan` JSON is an observation, not executable authority.
- Dry-run is `clean preview`. It prints a live `sha256:` digest and performs no cleanup.
- Execution requires a saved plan, that live digest, and `--confirm`. There is no `--execute` flag and no `--audit-log` path.
- Saved plans are declarative v2 documents. They carry observed facts and a typed cleanup intent; DevSweep validates them and reconstructs trusted actions from its built-in rule registry.
- Every cleanup target carries evidence and a risk level. Evidence explains why the target was considered cleanable.
- Global package-manager cleanup is command-backed. Supported npm, pip, pnpm, Yarn, Go, uv, and Bun actions use registry-owned argv templates, not shell strings from a plan file. Preview binds the observed footprint, tool and relevant configuration; changed bindings require a fresh review.
- Project cleanup is trash-backed by default for directories such as `node_modules`, `.venv`, and tool caches.
- Rust project `target` cleanup prefers `cargo clean --manifest-path <Cargo.toml>`.
- Cargo home is inspect-only in the MVP. `devsweep` does not delete `%USERPROFILE%\.cargo`, `~/.cargo`, credentials, installed binaries, registry internals, or git cache internals.
- Permanent delete is disabled in this build and is not exposed as a CLI flag.
- Docker cleanup is deferred and is not part of the MVP.
- Mutating commands append only to the fixed stores under `%LOCALAPPDATA%\DevSweep\audit\v1\<domain>.jsonl`. Legacy `%APPDATA%\devsweep\audit.jsonl` is not used, imported, or searched.

The scanner does not follow symlinked cleanup directories. On Windows, reparse-point directories are skipped by the same guard; junction-specific behavior depends on the OS exposing the reparse-point metadata.

## Usage

Shipped roots are `clean`, `software`, `optimize`, `analyze`, `status`, `history`, and `completion`. Old `tui`, `scan`, `inventory`, `protect`, and `rules` roots are unknown commands, not aliases.

Open the TUI from an interactive stdin/stdout TTY (no `tui` subcommand):

```powershell
devsweep
```

From this repository, the equivalent is `cargo run --locked --bin devsweep` with both streams attached to a TTY. `devsweep tui` is rejected (exit 2). `just dev` still passes `tui` today; that recipe belongs to a later release-contract fix and is not the current tutorial.

Save an observation, create a new plan from exact target IDs, then dry-run with a live preview digest:

```powershell
devsweep clean scan --root . --scope all --format json --output observation.json
devsweep clean review --observation observation.json
devsweep clean plan --observation observation.json --select TARGET_ID --output plan.json
devsweep clean preview --plan plan.json
```

Copy a target ID from `clean review` or `data.plan.targets[].id` in the scan JSON. For a large report, [review one project at a time](docs/guide/scan.md#review-a-saved-report-offline). Pass the original scan to `clean plan`, not a review page. `clean preview` and `clean execute` require the **new** plan file.

Execute only after the live digest and explicit confirmation. Confirm the grammar with `--help`; do not treat this as a first-run command:

```powershell
devsweep clean execute --help
devsweep clean execute --plan plan.json --preview-digest sha256:DIGEST --confirm
```

Related inspect commands:

```powershell
devsweep analyze scan --root . --format json
devsweep software inventory --source all
devsweep optimize list
devsweep status snapshot
devsweep history list
devsweep clean protect list
devsweep clean rules list
```

`--language <en|zh-CN>` localizes human output only. It is invalid with JSON or NDJSON.

Use a new `--output` path in an existing directory. DevSweep checks the path
before making changes, but a later write can still fail. Check the action's
state and available history before retrying. See [saving action results](docs/reference/cli.md#saving-action-results)
for pipe closures and exit codes.

See [`docs/guide/cli-migration.md`](docs/guide/cli-migration.md) for labeled old→new mappings.

## Desktop Development

The native Windows desktop app is built with GPUI in `desktop-gpui/`, a
standalone Cargo workspace outside the root workspace. Start its development
window from the repository root:

```powershell
just gpui-dev
```

Run its gate (format, Clippy, tests, and a release build):

```powershell
just gpui
```

The desktop app uses the same core validation, confirmation digest, and
trash-backed execution path as the CLI. Cleanup remains review-first; moving a
path to the trash does not make its capacity available until the trash is
emptied.

**Settings** previews changes before you save. A failed save lists the
remaining edits. Use **Diagnostics** to copy the same report as `devsweep
doctor`. Press **F10** to search **Protection**, **Rules** and **History**.
[Saving preferences and checking results](docs/guide/getting-started.md#save-preferences-and-check-results)
explains retries and incomplete audit evidence.

Clean displays explicitly selected project folders before scanning and remembers
validated selections. Add folders from any accessible drive, or choose global
caches only. Per-root/provider coverage distinguishes empty results from failed,
unsupported or incomplete checks. See the [scan guide](docs/guide/scan.md) for
scope, supported Windows cache boundaries and reviewed size rechecks.

## Install the inspect skill · 安装检查技能

From the repository root, run `just install` to install the DevSweep binary on
PATH. To use the skill in this checkout, run `just install-skill` and verify
with `just check-skills`. Claude Code and Codex can also install
`devsweep-inspect@devsweep-local` from this checkout. See the
[local plugin installation commands](llms.txt).

在仓库根运行 `just install` 安装 CLI，并将 Cargo 的 bin 目录加入 PATH。
运行 `just install-skill` 可在当前仓库使用检查技能，`just check-skills`
可核对副本。Claude Code 和 Codex 的[本地插件安装命令](llms.txt)分别列出。
技能会先展示候选项，等你确认清单后再创建计划、预览并执行。

## Documentation

The complete English and Simplified Chinese documentation site lives in
[`docs/`](docs/index.md). Install its locked dependencies with `npm ci`, then run
`just docs` to start the local site.

## Five-mode product

The accepted Windows product exposes five primary modes together: Clean,
Software, Optimize, Analyze, and Status, plus read-only History, Protection,
and Rules. Bare `devsweep` from an interactive TTY opens the TUI.

Machine JSON, NDJSON, plan identities, digests, and audit records stay
locale-neutral. Human CLI/TUI/desktop copy is English or Simplified Chinese.
Mutating commands require a saved domain plan, a live `sha256:` preview digest,
and `--confirm`. Software uninstall supports eligible current-user MSIX packages and unmanaged current-user MSI products. Optimize
executes DNS cache flush and can launch frozen Settings URIs; a Settings launch
is not maintenance completion. Analyze and Status never create cleanup
authority.

See [`docs/safety-capability-matrix.md`](docs/safety-capability-matrix.md).
Local packaging remains unsigned. This repository does not push, sign, publish,
or release from documentation tasks.

## Validation

The canonical local gate is:

```powershell
just ci
```

Equivalent commands:

```powershell
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

## Release Archive

Build a Windows single-binary archive:

```powershell
just release-archive
```

The archive is written to `dist/devsweep-x86_64-pc-windows-msvc.zip`.

## License

`devsweep` is distributed under the MIT License. See [`LICENSE`](LICENSE) for
the full text.

Design provenance relative to other public cleanup tools is recorded in
[`docs/provenance.md`](docs/provenance.md).
