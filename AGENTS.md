<!-- TRELLIS:START -->
# mini-trellis

This project uses mini-trellis as a memory layer. Working knowledge lives under `.trellis/`:

- `.trellis/spec/` — durable contracts (short markdown; read `index.md` first)
- `.trellis/research/` — topic inbox (`<topic>.md`; `README.md` is not a topic)
- `.trellis/workspace/` — per-developer journals

Record a session with `/mini-trellis:remember` (Claude/OpenCode), `/mini-trellis-remember` (Pi/OMP/Kiro/Antigravity/Droid), `$mini-trellis-remember` (Codex/ZCode), or the `mini-trellis-remember` skill (Cursor and DeepSeek Harness). When earlier decisions or relevant project rules are needed, use `mini-trellis mem recall "<topic or path>"`; expand evidence with `mini-trellis mem read "<ref>"`. No search is required for unrelated work. Promote lasting boundaries into spec with `mini-trellis-update-spec`.

When the user confirms or corrects a project rule, save it through remember even without an explicit “remember” request, unless they ask not to save. An agreed future policy is recorded as agreed, not implemented. Also record reusable findings or a useful session/compact handoff. Questions, reviews, ordinary edits and unconfirmed proposals need no new record. New installs write notes without an automatic git commit; use `mini-trellis doctor` to check host wiring and `mini-trellis refresh --dry-run` before refreshing assets.

Keep one current rule in the document that already owns it. Preserve conditions with their rules: “when X, do not Y” must not become “never Y.” Unconfirmed scope, exceptions, and implementation choices stay open or are labeled as inference, not added to the contract.

For a confirmed update, use remember to edit the existing topic, verify the saved section once, record the journal link, and check the new entry/index row. Complete these authorized steps in the same turn without asking again between writes. Reuse returned file contents while unchanged instead of repeating reads. Journal-only success is not topic success; report partial writes accurately. New notes follow the requested or discussion language; updates preserve the document language.

For a memory-only update, reply with one short sentence using actual topic and journal Markdown links; expand for conflicts or partial writes. In a development task, include the links briefly with the requested result. Update affected README/docs/spec/research descriptions, including stale implementation status, in the same turn as the code. This maintenance needs no separate remember request or new journal entry.

When recall excerpts already answer the question with source and qualifiers, cite them and stop. Expand only missing context; do not repeat a lookup or fall back to dialogue-only `search` merely to reconfirm sufficient evidence.

Use project knowledge or supply Markdown/text exports when working with earlier ZCode, Kiro, OMP, or Antigravity conversations. To organize selected past sessions or supplied exports into project knowledge, use `mini-trellis-session-insight`, update existing documents, and preserve sources.

mini-trellis does not create or drive tasks.

Managed by mini-trellis. Edits outside this block are preserved.
<!-- TRELLIS:END -->

# Repository Guidance

This root `AGENTS.md` governs the entire repository. Deeper `AGENTS.md` files
may add or override guidance for their subtrees. Read `./code_map.md` before
broad grep or repo-wide search so navigation starts from the maintained map.

## Commands

- `just ci` is the canonical local gate; it runs format, check, tests, and
  clippy.
- `just dev` runs the CLI binary with
  `cargo run --locked -p devsweep-cli --bin devsweep` (no extra argv).
- Interactive TUI is bare `devsweep` with stdin and stdout TTYs.
- `just gpui-dev` starts the GPUI desktop window; `just gpui` is its gate
  (format, Clippy, tests, release build). `desktop-gpui/` is a standalone
  workspace outside `just ci`.
- `just build` runs
  `cargo build --locked -p devsweep-cli --bin devsweep`.
- `just release-archive` builds a locked release binary for the rustc host
  triple and writes `dist/devsweep-<triple>.zip`.

## Safety Contracts

- Cleanup dry-run is `clean preview`. Execute only from an explicit saved
  plan plus a live `sha256:` preview digest and `--confirm`. There is no
  `--execute` flag.
- Permanent delete remains disabled in this build and is not a CLI option.
  There is no `--allow-permanent-delete` flag.
- Scanner and model code must only create cleanup plans; do not delete files,
  move paths to trash, or execute external cleanup commands from those layers.
- Command-backed cleanup must keep program and argv separate. Do not compose
  shell command strings for cleanup actions.
- Cargo home is inspect-only. Do not create cleanup actions for Cargo
  credentials, installed binaries, registry internals, or git cache internals.
- Docker cleanup is not part of the current MVP behavior.
- `target/`, `dist/`, and `__pycache__/` are generated outputs and must not be committed.

## Agent skills

### Issue tracker

Issues are tracked in GitHub Issues for `bahayonghang/devsweep`; external PRs
are not a triage surface. See `docs/agents/issue-tracker.md`.

### Triage labels

Use the default canonical labels: `needs-triage`, `needs-info`,
`ready-for-agent`, `ready-for-human`, and `wontfix`. See
`docs/agents/triage-labels.md`.

### Domain docs

This repo uses a single-context domain-doc layout. See
`docs/agents/domain.md`.

### Harnesses

Claude Code, Codex, Grok Build, Kimi Code, and OMP (Oh My Pi) share this
file as the project contract. See `docs/agents/harnesses.md` for the
five-harness matrix, adapter kinds, and evidence levels.

### Inspect and advise

When the user asks to inspect this machine, recommend cleanup, or give
optimization advice, read `skills/devsweep-inspect/SKILL.md` and follow it.
Call the globally installed `devsweep` binary; do not `cargo run` this
repository as the cleaner. Inspect stays recommend-only until the user
confirms a displayed cleanup list. After that confirmation, the skill may
run `clean execute` with a live preview digest and `--confirm`. Do not run
`optimize run` or `software uninstall` from that workflow.

## Trellis And Codex

- For backend changes, read `.trellis/spec/backend/index.md` before editing.
- For TUI changes, read `.trellis/spec/frontend/index.md` before editing.
- For GPUI desktop changes, read the GPUI sections of
  `.trellis/spec/backend/desktop-runtime.md` and `desktop-gpui/DESIGN.md`
  before editing.
- Project Codex hooks and agents are optional local scaffolding. Do not assume
  `.codex/hooks.json` hooks are active unless the user-level Codex config
  enables hooks and the hook has been approved.
- Preserve the managed Trellis block below exactly; add project guidance outside
  the marker block.
