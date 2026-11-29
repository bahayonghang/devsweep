# Rules

Rules is a read-only projection of the shipped cleanup registry. This surface
cannot edit, import, or execute rule code.

Run the inspect-only catalogue:

```powershell
devsweep clean rules list
devsweep clean rules show --id rust.target
```

## Projection

Each row exposes stable identity, source (`shipped_registry`), safety class,
platform applicability, risk, and inspect-only rationale. The projection matches
the authoritative registry used by scanners and plan validation.

Inspect-only and deferred rules remain ineligible for cleanup execution. Always
inspect `clean rules` after upgrading DevSweep, because the catalog is part of
the program version's behavior.

## Project and global coverage

Project-level IDs cover Rust `target/`, Node `node_modules` and common build
caches, Python virtual environments, tool caches, and `__pycache__`. Global
providers include npm, pip, pnpm, Yarn, Go, Gradle, Maven, Ivy, NuGet,
JetBrains, and Hugging Face. Cargo home and several caches stay inspect-only.
Docker remains deferred.

### Owner commands and their footprints

All entries below start unselected. `clean plan` saves a selection, `clean preview` checks the live installation and cache configuration, and `clean execute` requires that digest and explicit confirmation. An unverified version, layout or effective root produces coverage with a reason.

| Rule and verified release | Read-only discovery | Fixed command and retained data |
| --- | --- | --- |
| `conda.tarballs` · conda 26.10.0 | `info --json` must report one package root at `~/.conda/pkgs`. The tarball-only JSON dry-run must enumerate direct archive files and agree with their sizes. | `conda clean --tarballs --yes` removes those archives. Environments and unpacked packages stay in place. [conda clean](https://docs.conda.io/projects/conda/en/stable/commands/clean.html) |
| `poetry.pypi` · Poetry 2.5.2 | `config cache-dir`, `config virtualenvs.path` and `cache list` identify the distinct `cache/repositories/PyPI` leaf. | `poetry cache clear PyPI --all --no-interaction` keeps other repositories, artifacts, virtual environments and configuration. [Poetry cache](https://python-poetry.org/docs/cli/#cache) |
| `nuget.http` and `nuget.temp` · .NET SDK 8.0.428 | Each named `dotnet nuget locals … --list` result must identify a distinct location. On Windows the reviewed leaves are the user's local `NuGet/v3-cache` and `Temp/NuGetScratch`. | Separate `dotnet nuget locals http-cache --clear` and `dotnet nuget locals temp --clear` actions. Global packages and plugin caches are retained. [NuGet locals](https://learn.microsoft.com/en-us/dotnet/core/tools/dotnet-nuget-locals) |
| `deno.cache.inspect` · Deno 2.9.8, Windows x64 | `info --json` identifies the effective Deno directory, cache subdirectories and origin storage. | Coverage only. Deno's whole-directory command also removes origin storage and runtime payloads. [Deno clean](https://docs.deno.com/runtime/reference/cli/clean/) |
| `mise.cache.clear` · mise 2026.11.14, Windows x64 | `cache path` and `settings get task.cache_dir` must agree with a dedicated cache. The task cache is nested there. The existing `env-cache` and `task-artifacts` leaves of `~/.local/state/mise` appear separately in the target evidence and share its protection checks. | `mise cache clear` keeps installed tools, history, data and config. Requires explicit cache, state, data and configuration roots, completed startup migrations and a checked task cache setting. Probes and cleanup disable automatic pruning, hooks, network and file configuration. Missing proof produces coverage only. [mise cache clear](https://github.com/jdx/mise/blob/v2026.11.14/src/cli/cache/clear.rs) |
| `corepack.cache.clean` · Corepack 0.36.0 | Verify the stock Windows launcher when present, the fixed package entry, its bundle, native Node and the effective `node/corepack/v1` footprint. The supported layout contains single-file Yarn downloads with matching Corepack markers and SHA-512 payloads. | `corepack cache clean` preserves `lastKnownGood.json`, configuration and the tool installation. Extra files, unverified downloads and package-manager proxy shims have no action. [Corepack cache command](https://github.com/nodejs/corepack/blob/v0.36.0/sources/commands/Cache.ts) |

### Windows developer caches

Global scans check the following default directories under `%LOCALAPPDATA%`.
A matching direct child appears in scan coverage with `ownership_unknown` and
zero targets. The filename of a shared runtime cannot identify every process
using these caches. DevSweep keeps the whole directory, including the examples
in the last column. A junction in the root or the matching child produces
`protected` coverage. Custom roots are outside these rules.

| Rule and tool version checked | Entry point and possible user of the cache | Observed directory / direct child | Rebuild cost and examples kept |
| --- | --- | --- | --- |
| `windows.node_gyp.headers` · node-gyp 11.5.0 | Node runs `bin/node-gyp.js`. The generated build configuration passes the header path to other build tools. | `node-gyp/Cache` / numeric `major.minor.patch`, for example `22.14.0` | Native addon builds would download headers again. Headers, `binding.gyp` and `.npmrc` are kept. [Entry point](https://github.com/nodejs/node-gyp/blob/v11.5.0/bin/node-gyp.js) · [Build configuration](https://github.com/nodejs/node-gyp/blob/v11.5.0/lib/configure.js) |
| `windows.electron.downloads` · @electron/get 3.1.0 | A Node-compatible installer calls `downloadArtifact`. It can run without `electron.exe`. | `electron/Cache` / 64 lowercase hexadecimal characters derived from the download URL directory | The installer would download archives again. Archives, settings and user data are kept. [Download API](https://github.com/electron/get/blob/v3.1.0/src/index.ts) · [Cache layout](https://github.com/electron/get/blob/v3.1.0/src/Cache.ts) |
| `windows.tsserver.typings` · TypeScript 5.9.3 | `tsserver.js` forks `typingsInstaller.js` using its Node or editor host. | `Microsoft/TypeScript` / numeric `major.minor`, for example `5.9` | The editor would fetch type declarations again. Declarations, `tsconfig.json` and source directories are kept. [Host and layout](https://github.com/microsoft/TypeScript/blob/v5.9.3/src/tsserver/nodeServer.ts) |
| `windows.pyinstaller.bincache` · PyInstaller 6.16.0 | A Python interpreter or embedding application invokes `PyInstaller.__main__.run`. | `pyinstaller` / `bincache<strip><upx>py<major><minor><bits>bit`, for example `bincache01py31264bit`. The two flags are each 0 or 1 and the width is 32 or 64. | The next build would process binaries again. The index, spec files and hooks are kept. [Entry point](https://github.com/pyinstaller/pyinstaller/blob/v6.16.0/PyInstaller/__main__.py) · [Cache root](https://github.com/pyinstaller/pyinstaller/blob/v6.16.0/PyInstaller/configure.py) · [Leaf format](https://github.com/pyinstaller/pyinstaller/blob/v6.16.0/PyInstaller/building/utils.py) |

## 规则（简体中文）

规则是内置注册表的只读投影，不能在此编辑、导入或执行。升级后请重新查看 `clean rules`，因为目录属于该程序版本的行为。
