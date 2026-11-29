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

### Generated project directories

All project artifacts start unchecked. The following medium-risk rules require the owning project marker, generated metadata, an ignored, untracked directory and a complete safety check. Scanning never runs the project's build scripts. Missing evidence keeps a safely representable directory available for inspection. A link at the target path produces only scan coverage. Nested repositories, secrets and tracked output prevent a move.

| Rule and directory | Evidence used for review | Cost |
| --- | --- | --- |
| `dart.tool` · `.dart_tool/` | Pub's v2 package config points back to the package named in `pubspec.yaml`. | Run `dart pub get` again. |
| `zig.cache` · `.zig-cache/` | A Zig 0.14.1 cache manifest has matching content hashes for this `build.zig` and its recorded `o/<hash>/dependencies.zig`. | Recompile on the next build. |
| `zig.out` · `zig-out/` | The standard Zig install tree has no complete manifest tying installed files to this project. | Inspect only, including for a genuine install. |
| `terragrunt.cache` · `.terragrunt-cache/` | Single local source declared in `terragrunt.hcl` with one `main.tf`. Download records, source version and copied files must match. Remote modules, mixed state and other layouts stay inspect-only. | Copy the module on the next run. |
| `node.expo` · `.expo/` | The project declares Expo and contains Expo CLI device records with installation IDs and timestamps. | Reset local development sessions. |
| `android.cxx` · `.cxx/` | Android module script declares external native CMake builds. The generated cache binds the variant/ABI directory and module source. | Reconfigure and rebuild native code. |
| `swift.build` · `.build/` | SwiftPM workspace state and the build manifest name this package's `Package.swift`. Linked checkouts or output aliases keep the directory inspect-only. | Build again. |
| `composer.vendor` · `vendor/` | `composer.json` and Composer's generated `autoload.php` reference a matching loader class in `composer/autoload_real.php`. | Reinstalling dependencies can require network access. |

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
