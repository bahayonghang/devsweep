# 规则

在桌面端按 **F10** 打开**规则**，按规则 ID、范围或操作搜索，按 **Tab** 浏览说明。
列出命令或回收站操作不等于允许执行，仍须重新进行清理审阅。此处不能编辑、导入或执行规则。

在本机运行以下命令可查看当前目录：

```powershell
devsweep clean rules list
```

命令会输出规则 ID、风险、操作类型和简要说明。它是当前安装二进制的权威规则列表。

## 项目规则

当前项目级规则覆盖 Rust `target/`、Node `node_modules` 与常见构建缓存、Python 虚拟
环境和工具缓存，以及 Python `__pycache__` 目录。部分项目产物通过回收站清理；Rust
`target/` 会在验证相关 Cargo metadata 和项目 marker 后使用 `cargo clean`。

当前 ID 示例：

```text
rust.target
node.node_modules
node.next_cache
node.turbo
python.venv_dot
python.pytest_cache
python.__pycache__
```

### 工具生成的项目目录

项目产物默认均不勾选。下列规则均为中风险，须核实项目标记、生成内容、Git 已忽略且未跟踪，并通过完整的安全检查。扫描只读，不运行项目构建脚本。内容证据不足时，路径安全的目录只供查看。目标路径是链接时仅记录扫描覆盖。含嵌套仓库、密钥或已跟踪文件的目录不能移动。

| 规则及目录 | 核验证据 | 清理代价 |
| --- | --- | --- |
| `dart.tool` · `.dart_tool/` | Pub v2 包配置指回 `pubspec.yaml` 声明的当前包。 | 需要再运行 `dart pub get`。 |
| `zig.cache` · `.zig-cache/` | Zig 0.14.1 清单记录的内容散列同时匹配本项目的 `build.zig` 和 `o/<hash>/dependencies.zig`。 | 下次构建需要重新编译。 |
| `zig.out` · `zig-out/` | 标准 Zig 安装目录缺少关联本项目与全部安装文件的完整清单。 | 实际构建生成的安装目录也只供查看。 |
| `terragrunt.cache` · `.terragrunt-cache/` | 仅识别 `terragrunt.hcl` 指定的单一本地来源，且模块只含一个 `main.tf`。下载记录、来源版本和副本均须匹配。远程模块、混合状态及其他布局只读。 | 下次运行会重新复制模块。 |
| `node.expo` · `.expo/` | 项目声明 Expo，设备记录含有效的安装标识与使用时间。 | 重置本地开发会话。 |
| `android.cxx` · `.cxx/` | Android 模块脚本声明外部 CMake 构建，缓存关联本模块源码、变体目录与 ABI。 | 原生代码需要重新配置和编译。 |
| `swift.build` · `.build/` | SwiftPM 工作区状态和构建清单指向本包的 `Package.swift`。含链接的检出目录或输出别名只读。 | 需要重新构建。 |
| `composer.vendor` · `vendor/` | 存在 `composer.json`，且 Composer 生成的 `autoload.php` 和 `composer/autoload_real.php` 引用同一加载器类。 | 重新安装依赖可能产生网络开销。 |

## 全局提供方与缓存

受支持的全局提供方规则包括 npm、pip、pnpm 和 Yarn 缓存命令，以及部分 Go、Gradle、
Maven、Ivy、NuGet、JetBrains 和 Hugging Face 缓存。基于命令的提供方使用注册表拥有的
固定参数模板，而不是保存计划中的字符串。

部分条目有意设置为仅检查，包括 Cargo home、Maven 本地仓库、直接检查 Go module cache
的条目、JetBrains 缓存根和 Hugging Face hub 模型。单独的 `go.mod_cache.clean` 提供方
规则会使用 `go clean -modcache`。Docker 列为延后处理，而不是当前清理目标。

### Windows JetBrains IDE 缓存

所有受支持平台都继续通过 `jetbrains.caches` 只读报告厂商根目录。在 Windows 上，`windows.jetbrains.ide_cache` 分别列出 `%LOCALAPPDATA%/JetBrains/<产品><版本>` 的直接子目录 `caches` 和 `index`。每个目录都是独立的回收站目标，初始均不勾选。再次打开项目会重建缓存和索引。本地历史、配置、插件、日志、漫游数据及其他同级内容保留，缓存内部发现受保护名称时也会拒绝该项。[JetBrains 系统和配置目录](https://www.jetbrains.com/help/idea/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html) · [本地历史的存储位置](https://www.jetbrains.com/help/idea/local-history.html) · [IntelliJ 索引路径](https://github.com/JetBrains/intellij-community/blob/master/platform/util/src/com/intellij/openapi/application/PathManager.java)

此布局从 2020.1 起适用。识别的产品前缀为 IntelliJIdea、IdeaIC、PyCharm、PyCharmCE、WebStorm、PhpStorm、RubyMine、CLion、Rider、DataGrip、GoLand、RustRover、DataSpell、Aqua、MPS、Writerside、JetBrainsGateway 和 JetBrainsClient。版本使用四位年份、1 至 3 的发布序号，可带一至两位补丁号。自定义前缀、备份后缀、重定向的 IDE 系统路径和联接点不会产生清理目标。可在 IDE 的「帮助 → 诊断工具 → 特殊文件和文件夹」核对该安装的实际路径。[JetBrains 产品目录说明](https://support.jetbrains.com/hc/en-us/articles/40501921617938-Directories-used-by-the-IDE-to-store-settings-caches-plugins-and-logs)

扫描、预览、执行时均重新检查整组 IDE。标准安装和 Toolbox 启动的 IDE 共用可执行文件名。识别范围包括产品启动器、历史无位数后缀的名称、Gateway、JetBrains Client、Android Studio 和 Fleet。仅运行 Toolbox 管理器不影响审阅。普通 `java.exe` 或 `javaw.exe` 也可能承载通过批处理启动的 IDE，无法确定归属时整组不可选。[JetBrains Windows 进程清单](https://support.jetbrains.com/hc/en-us/articles/40502080668946-Slow-startup-on-Windows-splash-screen-appears-in-more-than-20-seconds) · [Toolbox、Gateway 和 Client 启动器](https://support.jetbrains.com/hc/en-us/articles/40071294622610-License-server-response-Validation-failed) · [历史 32 位启动器](https://intellij-support.jetbrains.com/hc/en-us/community/posts/206164799-idea-exe-vs-idea64-exe)

### Windows 游戏启动器和着色器缓存

除单独标明的 LocalLow 路径外，以下目录位于当前用户的 `%LOCALAPPDATA%`。CLI 与桌面首次审阅时均不勾选这些目录。

| 规则 | 审阅目录 | 保留范围 |
| --- | --- | --- |
| `windows.steam.webcache` | `Steam/htmlcache` | 仅识别该目录及其 `Default` 下的 `Cache` 和 `Code Cache`。保留 Steam 安装目录、游戏库、登录状态和浏览器着色器缓存。 |
| `windows.epic.webcache` | `EpicGamesLauncher/Saved` 下的 `webcache`、`webcache_4147`、`webcache_4430` | 同样仅识别上述两个缓存叶。保留其他版本目录、设置、Cookie 和离线站点数据。[Epic 启动器支持](https://www.epicgames.com/help/c-32735058/a20673770?lang=zh-CN) |
| `windows.nvidia.dxcache`、`windows.nvidia.glcache` | `NVIDIA/DXCache`、`NVIDIA/GLCache` | 两处分别审阅，保留驱动安装包和其他目录。[NVIDIA 支持](https://nvidia.custhelp.com/app/answers/detail/a_id/5735) |
| `windows.amd.dxcache` | `AMD/DxCache` | 保留其他 AMD 数据。[AMD 冷缓存测试，第 31 页](https://gpuopen.com/gdc-presentations/2022/GDC_AMD_Ryzen_Processor_Software_Optimization.pdf) |
| `windows.intel.shadercache` | `Intel/ShaderCache` | 仅识别 Windows 游戏文档确认的 Local AppData 布局。[Unity Windows 文档](https://docs.unity.com/en-us/engine/6000.0/manual/platform-specific/windows/develop/troubleshoot-gpu-crash) |
| `windows.intel.low_shadercache` | `%USERPROFILE%/AppData/LocalLow/Intel/ShaderCache` | Intel 在 Arc A750 上复现了此布局。保留目录以外的散落文件。[Intel 游戏开发者支持，驱动 5382](https://community.intel.com/t/shadercache-shadercachefilebackedemptycachefileexception-after-driver-update/122613) |
| `windows.d3d.shadercache` | `D3DSCache` | 仅识别当前用户的 Direct3D 缓存。[Microsoft Direct3D 规格](https://microsoft.github.io/DirectX-Specs/d3d/ShaderCache.html) · [AMD 路径验证，第 31 页](https://gpuopen.com/gdc-presentations/2022/GDC_AMD_Ryzen_Processor_Software_Optimization.pdf) |

关闭对应启动器及其网页辅助进程后，才可以选择 HTTP 和代码缓存。下次打开页面时会重新下载内容。扫描、预览和移动着色器缓存前均检查整个缓存叶。一处深层文件被占用就跳过整叶。查询不完整或超出预算时，整叶标为占用未知。其他独立空闲叶仍可单独选择。游戏下次启动时需要重新编译着色器，可能要几分钟。

### Windows 通讯应用网页缓存

五项规则默认均不勾选。扫描器核对已安装产品的登记、应用空闲状态、默认配置目录中的 Preferences 及缓存叶。候选仅限 `Cache`、`Code Cache` 和 `GPUCache`。进程运行、登记未知或目录为联接点时均禁止移动。预览和执行会重新验证选中产品的登记。

| 规则 | 默认配置目录与进程 |
| --- | --- |
| `windows.discord.webcache` | `%APPDATA%/discord`，`Discord.exe`。[Discord 的 Windows 目录](https://support.discord.com/hc/en-us/articles/115004307527--Windows-Corrupt-Installation) |
| `windows.slack.webcache` | `%APPDATA%/Slack`，`slack.exe`。[Slack Windows 部署](https://slack.com/help/articles/212475728-Deploy-Slack-for-Windows) |
| `windows.teams.webcache` | 当前用户已登记的 `MSTeams_8wekyb3d8bbwe` 包，配置在 `LocalCache/Microsoft/MSTeams/EBWebView/WV2Profile_tfw`。检查 `ms-teams.exe` 及 `ms-teamsupdate.exe`。[微软 Teams 配置目录](https://learn.microsoft.com/en-us/microsoftteams/new-teams-vdi-requirements-deploy) |
| `windows.zoom.webcache` | `%APPDATA%/Zoom/data/WebviewCacheX64/EBWebView/Default`。受测的 64 位布局检查 `Zoom.exe`、`CptHost.exe` 和 `zWebview2Agent.exe`。[Zoom 客户端目录](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0084064) |
| `windows.vesktop.webcache` | `%APPDATA%/vesktop/sessionData`，`Vesktop.exe`。要求安装版布局及卸载程序，自定义用户数据目录只记录覆盖。[Vesktop 配置路径](https://github.com/Vencord/Vesktop/blob/main/src/main/constants.ts) |

聊天记录、凭据、Cookie、设置、IndexedDB 和 Local Storage 均保留。Spotify 的离线下载和存储也保留。

### Windows 稳定版浏览器缓存

以下规则默认不勾选。DevSweep 从登记根目录读取 `Local State`，要求 `profile.info_cache` 中有对应的对象条目，且 `Default` 或编号的 `Profile N` 目录中的 `Preferences` 为 JSON 对象。每个配置文件仅检查下表列出的两个直接子目录。浏览器正在运行或无法确认所有者状态时，只记录覆盖，候选数为零。预览和执行都会重新核验。

| 规则 | 登记根目录 | 缓存位置及进程 |
| --- | --- | --- |
| `windows.brave.cache` | `%LOCALAPPDATA%/BraveSoftware/Brave-Browser/User Data` | `Cache` 和 `Code Cache` 均位于已登记配置文件中。需关闭 `brave.exe`。[Brave 的 Windows 路径](https://github.com/brave/brave-browser/issues/46202) |
| `windows.vivaldi.cache` | `%LOCALAPPDATA%/Vivaldi/User Data` | 两个缓存目录均位于已登记配置文件中。需关闭 `vivaldi.exe`。[Windows 路径](https://help.vivaldi.com/desktop/troubleshoot/reporting-crashes-on-windows/) · [程序名](https://help.vivaldi.com/desktop/privacy/private-windows/) |
| `windows.opera.cache` | `%APPDATA%/Opera Software/Opera Stable` | `Code Cache` 随已登记配置文件保存在 Roaming，`Cache` 位于 `%LOCALAPPDATA%` 下相应目录中。需关闭 `opera.exe`。[Opera 配置文件迁移](https://blogs.opera.com/desktop/2023/08/resolving-profile-loss-issues-in-opera-version-102-0-4880-16/) |
| `windows.opera_gx.cache` | `%APPDATA%/Opera Software/Opera GX Stable` | 布局与 Opera 相同。任一版本的 `opera.exe` 正在运行都会阻止两项规则。[GX 登记位置与程序名](https://forums.opera.com/topic/73687/compilation-discussions-on-the-new-opera-gx-ui-layout/92) |

Opera 官方说明可在 `opera://about` 查到各安装实例的实际路径，并记录了 102 版引入的配置文件迁移。上表采用有登记证据的实测布局。在 Windows 11 ARM64 上对 GX 136.0.6008.76 的测试分别在 Local 和 Roaming 观察到 HTTP 和代码缓存。旧式平铺布局不适用。[Opera 102 的 Windows 观察记录](https://forums.opera.com/topic/66572/is-102-0-4880-70-safe-to-install-in-terms-of-losing-user-data/3) · [GX 136 的 Windows 实测](https://mole.fit/windows/tested-apps/opera-gx)

所有规则均保留登录信息、扩展、书签、历史、会话和网站数据（Local Storage、IndexedDB 和 Service Worker）。Brave 保留钱包、Rewards 和 AI 设置。Vivaldi 保留笔记、邮件、联系人和面板。Opera 保留快速拨号及侧边栏，GX 另保留 GX 设置。便携安装、自定义数据目录和 Opera 旧式平铺目录都不在覆盖范围内。可以按 Opera 官方指引在 `opera://about` 查看实际路径。[Opera 帮助](https://help.opera.com/en/faq/) · [Vivaldi 独立安装](https://help.vivaldi.com/desktop/install-update/standalone-version-of-vivaldi/)

### 命令提供方的作用范围

下表的目标默认均不勾选。用 `clean plan` 保存选择，运行 `clean preview` 核对当前安装和缓存配置，再使用所得摘要和显式确认执行。版本、布局或实际目录未经核实时，扫描会记录原因。

| 规则与实测版本 | 只读检查 | 固定命令及保留内容 |
| --- | --- | --- |
| `conda.tarballs` · conda 26.10.0 | `info --json` 只能给出一个包缓存根 `~/.conda/pkgs`，仅归档的 JSON 预演须列出直接子文件且大小与磁盘一致。 | `conda clean --tarballs --yes` 清理包归档，保留环境和解包目录。[conda clean](https://docs.conda.io/projects/conda/en/stable/commands/clean.html) |
| `poetry.pypi` · Poetry 2.5.2 | 通过 `config cache-dir`、`config virtualenvs.path` 和 `cache list` 确认独立的 `cache/repositories/PyPI`。 | `poetry cache clear PyPI --all --no-interaction` 保留其他仓库、构建产物、虚拟环境和配置。[Poetry cache](https://python-poetry.org/docs/cli/#cache) |
| `nuget.http`、`nuget.temp` · .NET SDK 8.0.428 | 分别查询命名缓存的 `dotnet nuget locals … --list`，验证各目录互不重叠。Windows 核对用户本地的 `NuGet/v3-cache` 和 `Temp/NuGetScratch`。 | 两个独立目标分别执行 `dotnet nuget locals http-cache --clear` 和 `dotnet nuget locals temp --clear`，保留全局包及插件缓存。[NuGet locals](https://learn.microsoft.com/en-us/dotnet/core/tools/dotnet-nuget-locals) |
| `deno.cache.inspect` · Deno 2.9.8，Windows x64 | `info --json` 核对实际 Deno 根、缓存子目录及源站存储。 | 仅记录覆盖。Deno 整根清理也会移除源站存储和运行时文件。[Deno clean](https://docs.deno.com/runtime/reference/cli/clean/) |
| `mise.cache.clear` · mise 2026.11.14，Windows x64 | `cache path` 和 `settings get task.cache_dir` 须指向独立缓存及其任务子目录。`~/.local/state/mise` 中已有的 `env-cache` 和 `task-artifacts` 分别写入目标证据，执行保护同时覆盖这两处。 | `mise cache clear` 保留已安装工具、历史、数据和配置。须显式设置缓存、状态、数据和配置根，已完成启动迁移，并核实任务缓存设置。查询和清理均关闭自动修剪、钩子、联网和文件配置加载。证据不足时仅记录覆盖。[mise cache clear](https://github.com/jdx/mise/blob/v2026.11.14/src/cli/cache/clear.rs) |
| `corepack.cache.clean` · Corepack 0.36.0 | 使用 Windows 启动包装时须核实其原版内容，同时核对固定包入口、实现文件、原生 Node 和实际的 `node/corepack/v1`。已支持的布局只含单文件 Yarn 下载，其 Corepack 标记和文件 SHA-512 必须吻合。 | `corepack cache clean` 保留 `lastKnownGood.json`、配置和工具安装。遇到额外文件、未核实的下载布局或包管理器代理包装时仅记录覆盖。[Corepack cache 命令](https://github.com/nodejs/corepack/blob/v0.36.0/sources/commands/Cache.ts) |

首次查询前，DevSweep 校验 Windows .NET 主机的 Microsoft Authenticode 签名，以及签名覆盖的产品名和原始文件名。Deno 和 mise 按已审阅的 Windows x64 发行文件核对可执行程序内容。未识别的 Deno、mise 构建和身份无法确认的主机只生成覆盖记录，连版本查询也不会运行。通过身份校验的 .NET 主机还须报告已审阅的 SDK 版本。这三种原生入口目前仅有 Windows 验证依据。[Deno 2.9.8 发行记录](https://github.com/denoland/deno/releases/tag/v2.9.8) · [mise 2026.11.14 发行记录](https://github.com/jdx/mise/releases/tag/v2026.11.14) · [.NET 8 发行元数据](https://builds.dotnet.microsoft.com/dotnet/release-metadata/8.0/releases.json)

### Windows 开发工具缓存

全局扫描会检查下表中 `%LOCALAPPDATA%` 下的默认目录。直接子目录名称符合布局时，覆盖记录显示
`ownership_unknown`，目标数为零。仅凭共享运行时的进程名无法确认所有使用者都已退出。
DevSweep 保留整个目录。根或匹配的子目录为联接点时显示 `protected`。自定义根不在检查范围内。

| 规则与核对版本 | 入口及可能使用缓存的进程 | 默认目录 / 直接子目录名 | 重建代价与保留内容示例 |
| --- | --- | --- | --- |
| `windows.node_gyp.headers` · node-gyp 11.5.0 | Node 运行 `bin/node-gyp.js`，生成的构建配置会把头文件路径传给其他构建工具。 | `node-gyp/Cache` / 三段数字版本号，如 `22.14.0` | 原生扩展再次构建时需要重新下载头文件。保留头文件、`binding.gyp` 和 `.npmrc`。[程序入口](https://github.com/nodejs/node-gyp/blob/v11.5.0/bin/node-gyp.js) · [构建配置](https://github.com/nodejs/node-gyp/blob/v11.5.0/lib/configure.js) |
| `windows.electron.downloads` · @electron/get 3.1.0 | 兼容 Node 的安装程序可以调用 `downloadArtifact`，此时可以没有 `electron.exe` 进程。 | `electron/Cache` / 根据下载 URL 目录生成的 64 位小写十六进制字符串 | 再次安装 Electron 时需要重新下载安装包。保留安装包、设置及用户数据。[下载接口](https://github.com/electron/get/blob/v3.1.0/src/index.ts) · [缓存布局](https://github.com/electron/get/blob/v3.1.0/src/Cache.ts) |
| `windows.tsserver.typings` · TypeScript 5.9.3 | `tsserver.js` 使用所在的 Node 或编辑器运行时派生 `typingsInstaller.js`。 | `Microsoft/TypeScript` / 两段数字版本号，如 `5.9` | 编辑器需要重新获取类型声明。保留声明文件、`tsconfig.json` 和源码目录。[宿主及布局](https://github.com/microsoft/TypeScript/blob/v5.9.3/src/tsserver/nodeServer.ts) |
| `windows.pyinstaller.bincache` · PyInstaller 6.16.0 | Python 解释器或嵌入 Python 的应用可调用 `PyInstaller.__main__.run`。 | `pyinstaller` / `bincache<strip><upx>py<主版本><次版本><位数>bit`，如 `bincache01py31264bit`。前两个开关各为 0 或 1，位数为 32 或 64。 | 下次构建需要重新处理二进制文件。保留索引、spec 文件和钩子。[程序入口](https://github.com/pyinstaller/pyinstaller/blob/v6.16.0/PyInstaller/__main__.py) · [缓存根](https://github.com/pyinstaller/pyinstaller/blob/v6.16.0/PyInstaller/configure.py) · [子目录格式](https://github.com/pyinstaller/pyinstaller/blob/v6.16.0/PyInstaller/building/utils.py) |

## 风险与操作标签

风险级别有助于安排复核优先级，但不能替代明确的执行决定。`inspect only` 或 `deferred`
规则不具备清理执行资格。升级 DevSweep 后应再次检查 `rules`，因为规则目录属于该版本
程序行为的一部分。

## 显式审阅下载目录

Windows 解析当前用户的下载已知文件夹，包括重定向到其他盘的目录。`windows.downloads.old_msi` 仅审阅目录的直接子文件。创建和最后写入时间中较新的一个须已满 14 天。文件须具有 MSI 复合存储根类标识，并能作为 Windows Installer 数据库只读打开，扩展名不限。占用或无法确证空闲的文件跳过，结果初始全部未选。预览和确认移动前复核目录、文件身份、两个时间戳、内容和占用，沿用用户的保护路径。
