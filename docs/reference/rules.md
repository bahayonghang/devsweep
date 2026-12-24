# Rules

Rules is a read-only projection of the shipped cleanup registry. This surface
cannot edit, import, or execute rule code.

On the desktop, press **F10** and open **Rules**. Search by rule ID, scope
or action. **Tab** moves through the explanations. A listed command or
Recycle Bin action still needs a fresh Clean review; inspect-only and
deferred rules cannot run here.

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

### Windows JetBrains IDE caches

`jetbrains.caches` continues to report the entire vendor directory as inspect-only on every supported platform. On Windows, `windows.jetbrains.ide_cache` offers the direct `caches` and `index` directories under `%LOCALAPPDATA%/JetBrains/<product><version>` as separate, initially unchecked Recycle Bin targets. Reopening projects rebuilds their caches and indexes. Local History, settings, plugins, logs, roaming data and every sibling stay in place. A protected name found inside a cache prevents moving that leaf. [JetBrains system and configuration directories](https://www.jetbrains.com/help/idea/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html) · [Local History storage](https://www.jetbrains.com/help/idea/local-history.html) · [IntelliJ index path](https://github.com/JetBrains/intellij-community/blob/master/platform/util/src/com/intellij/openapi/application/PathManager.java)

The default Windows layout applies from 2020.1. Recognized selectors are IntelliJIdea, IdeaIC, PyCharm, PyCharmCE, WebStorm, PhpStorm, RubyMine, CLion, Rider, DataGrip, GoLand, RustRover, DataSpell, Aqua, MPS, Writerside, JetBrainsGateway and JetBrainsClient. The version is a four-digit year followed by release 1, 2 or 3 and an optional one- or two-digit patch. Custom selectors, backup suffixes, redirected IDE system paths and junctions receive no leaf targets. The IDE's **Help → Diagnostic Tools → Special Files and Folders** shows the directories actually used by an installation. [JetBrains product selector guide](https://support.jetbrains.com/hc/en-us/articles/40501921617938-Directories-used-by-the-IDE-to-store-settings-caches-plugins-and-logs)

All registered IDEs share one activity check at scan, preview and execution. Standard and Toolbox-installed IDEs use the same executable basenames. Matching includes the product launchers, their unsuffixed legacy spellings, Gateway, JetBrains Client, Android Studio and Fleet. The Toolbox manager can remain open by itself. An unattributed `java.exe` or `javaw.exe` can host a batch-launched IDE, so the group remains unavailable until ownership can be established. [JetBrains Windows process names](https://support.jetbrains.com/hc/en-us/articles/40502080668946-Slow-startup-on-Windows-splash-screen-appears-in-more-than-20-seconds) · [Toolbox, Gateway and Client executables](https://support.jetbrains.com/hc/en-us/articles/40071294622610-License-server-response-Validation-failed) · [Historical 32-bit launcher](https://intellij-support.jetbrains.com/hc/en-us/community/posts/206164799-idea-exe-vs-idea64-exe)

### Windows launcher and shader caches

Unless the table gives a different base, these paths are under the current user's `%LOCALAPPDATA%`. The CLI and desktop start with every row unchecked.

| Rule | Reviewed path | What stays |
| --- | --- | --- |
| `windows.steam.webcache` | `Steam/htmlcache` | Only the direct `Cache` and `Code Cache` folders there or under `Default` qualify. The installation, libraries, logins and browser GPU caches stay in place. |
| `windows.epic.webcache` | `EpicGamesLauncher/Saved/webcache`, `webcache_4147` and `webcache_4430` | The same two cache folders qualify. Other generations, settings, cookies and offline site storage stay in place. [Epic launcher support](https://www.epicgames.com/help/c-32735058/a20673770?lang=en-US) |
| `windows.nvidia.dxcache`, `windows.nvidia.glcache` | `NVIDIA/DXCache`, `NVIDIA/GLCache` | Each directory is reviewed separately. Driver installers and other locations stay in place. [NVIDIA Support](https://nvidia.custhelp.com/app/answers/detail/a_id/5735) |
| `windows.amd.dxcache` | `AMD/DxCache` | Other AMD data stays in place. [AMD cold shader cache test, slide 31](https://gpuopen.com/gdc-presentations/2022/GDC_AMD_Ryzen_Processor_Software_Optimization.pdf) |
| `windows.intel.shadercache` | `Intel/ShaderCache` | This rule covers the Local AppData layout listed for Windows players. [Unity Windows player documentation](https://docs.unity.com/en-us/engine/6000.0/manual/platform-specific/windows/develop/troubleshoot-gpu-crash) |
| `windows.intel.low_shadercache` | `%USERPROFILE%/AppData/LocalLow/Intel/ShaderCache` | Intel reproduced the LocalLow layout on an Arc A750. Loose files outside the named directory stay in place. [Intel game developer support, driver 5382](https://community.intel.com/t/shadercache-shadercachefilebackedemptycachefileexception-after-driver-update/122613) |
| `windows.d3d.shadercache` | `D3DSCache` | Only the current-user Direct3D cache qualifies. [Microsoft Direct3D specification](https://microsoft.github.io/DirectX-Specs/d3d/ShaderCache.html) · [AMD path confirmation, slide 31](https://gpuopen.com/gdc-presentations/2022/GDC_AMD_Ryzen_Processor_Software_Optimization.pdf) |

Close the corresponding launcher and its web helper before selecting an HTTP or code cache. Its pages download content again. Each shader leaf requires a complete idle-file observation at scan, preview and immediately before moving. A deep holder marks the leaf busy. An incomplete query or exhausted budget marks the entire leaf unknown. A separate idle leaf can still be selected. Games recompile shaders on their next launch, which may take several minutes.

### Windows communication app web caches

Each rule starts unchecked. The scanner requires a matching installed product, an idle application, a readable default profile with valid Preferences, and a regular cache directory. Its only eligible children are `Cache`, `Code Cache` and `GPUCache`. A running owner, unknown registration or a junction prevents authorization. Preview and execution recheck the selected installation.

| Rule | Default profile and owner processes |
| --- | --- |
| `windows.discord.webcache` | `%APPDATA%/discord`, `Discord.exe`. [Discord Windows directories](https://support.discord.com/hc/en-us/articles/115004307527--Windows-Corrupt-Installation) |
| `windows.slack.webcache` | `%APPDATA%/Slack`, `slack.exe`. [Slack for Windows](https://slack.com/help/articles/212475728-Deploy-Slack-for-Windows) |
| `windows.teams.webcache` | Current user's registered Microsoft Teams package `MSTeams_8wekyb3d8bbwe`, under `LocalCache/Microsoft/MSTeams/EBWebView/WV2Profile_tfw`. Owners are `ms-teams.exe` and `ms-teamsupdate.exe`. [Microsoft's Teams profile paths](https://learn.microsoft.com/en-us/microsoftteams/new-teams-vdi-requirements-deploy) |
| `windows.zoom.webcache` | `%APPDATA%/Zoom/data/WebviewCacheX64/EBWebView/Default`. The tested 64-bit layout uses `Zoom.exe`, `CptHost.exe` and `zWebview2Agent.exe`. [Zoom client directories](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0084064) |
| `windows.vesktop.webcache` | `%APPDATA%/vesktop/sessionData`, `Vesktop.exe`. The installed desktop layout requires its uninstaller and excludes a custom user-data directory. [Vesktop profile constants](https://github.com/Vencord/Vesktop/blob/main/src/main/constants.ts) |

Chat records, credentials, cookies, settings, IndexedDB and Local Storage stay in place. Spotify's offline downloads and storage stay outside all five rules.

### Stable Windows browser caches

The following rules start unchecked. DevSweep reads `Local State` at the registration root and requires an object in `profile.info_cache` and object-valued `Preferences` in the matching `Default` or numbered `Profile N` directory. Only the two named, direct children qualify. A running browser or an unknown owner produces coverage with zero targets. Preview and execution repeat the checks.

| Rule | Registration root | Cache leaves and process |
| --- | --- | --- |
| `windows.brave.cache` | `%LOCALAPPDATA%/BraveSoftware/Brave-Browser/User Data` | `Cache` and `Code Cache` in the registered profile. Close `brave.exe`. [Brave Windows paths](https://github.com/brave/brave-browser/issues/46202) |
| `windows.vivaldi.cache` | `%LOCALAPPDATA%/Vivaldi/User Data` | Both leaves in the registered profile. Close `vivaldi.exe`. [Windows layout](https://help.vivaldi.com/desktop/troubleshoot/reporting-crashes-on-windows/) · [Executable](https://help.vivaldi.com/desktop/privacy/private-windows/) |
| `windows.opera.cache` | `%APPDATA%/Opera Software/Opera Stable` | `Code Cache` in the registered profile, `Cache` in its `%LOCALAPPDATA%` counterpart. Close `opera.exe`. [Opera profile migration](https://blogs.opera.com/desktop/2023/08/resolving-profile-loss-issues-in-opera-version-102-0-4880-16/) |
| `windows.opera_gx.cache` | `%APPDATA%/Opera Software/Opera GX Stable` | Same split as Opera. Either edition running `opera.exe` blocks both rules. [GX registration and executable](https://forums.opera.com/topic/73687/compilation-discussions-on-the-new-opera-gx-ui-layout/92) |

Opera documents the per-install paths in `opera://about` and the profile migration introduced in 102. The split above is the measured registered layout. A Windows 11 ARM64 test of GX 136.0.6008.76 recorded Local HTTP cache and Roaming Code Cache. Legacy flat layouts are excluded. [Opera 102 Windows observations](https://forums.opera.com/topic/66572/is-102-0-4880-70-safe-to-install-in-terms-of-losing-user-data/3) · [GX 136 Windows measurement](https://mole.fit/windows/tested-apps/opera-gx)

Every rule keeps logins, extensions, bookmarks, history, sessions and website storage (Local Storage, IndexedDB and Service Worker). Brave keeps Wallet, Rewards and AI preferences. Vivaldi keeps Notes, Mail, contacts and panels. Opera keeps Speed Dial and sidebar data, including GX settings. Portable installs, custom data roots and legacy flat Opera profiles are outside these rules. Opera documents how to look up the live paths in `opera://about`. [Opera Help](https://help.opera.com/en/faq/) · [Vivaldi standalone installs](https://help.vivaldi.com/desktop/install-update/standalone-version-of-vivaldi/)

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

Before its first query, DevSweep verifies the Windows .NET host’s Microsoft Authenticode signature and the signed product and original-filename fields. The Deno and mise checks match the executable bytes from the reviewed Windows x64 releases. Unrecognized Deno or mise builds and unverified hosts produce coverage without running a version query. A verified .NET host must still report the reviewed SDK version. These three native identities currently have Windows evidence only. [Deno 2.9.8 release](https://github.com/denoland/deno/releases/tag/v2.9.8) · [mise 2026.11.14 release](https://github.com/jdx/mise/releases/tag/v2026.11.14) · [.NET 8 release metadata](https://builds.dotnet.microsoft.com/dotnet/release-metadata/8.0/releases.json)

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

## Explicit Downloads review

Windows resolves the Downloads known folder for the current user, including redirected locations. The `windows.downloads.old_msi` rule inspects its direct files only. The newer of creation and last-write time must be at least 14 days old. The file must open as a Windows Installer database with the MSI compound-storage root class, under any filename. Busy files and files with incomplete occupancy evidence are skipped. Every row starts unchecked. Preview and confirmed move recheck the folder, file identity, both times, content and occupancy. User-protected paths stay protected.
