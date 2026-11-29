# 规则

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

## 全局提供方与缓存

受支持的全局提供方规则包括 npm、pip、pnpm 和 Yarn 缓存命令，以及部分 Go、Gradle、
Maven、Ivy、NuGet、JetBrains 和 Hugging Face 缓存。基于命令的提供方使用注册表拥有的
固定参数模板，而不是保存计划中的字符串。

部分条目有意设置为仅检查，包括 Cargo home、Maven 本地仓库、直接检查 Go module cache
的条目、JetBrains 缓存根和 Hugging Face hub 模型。单独的 `go.mod_cache.clean` 提供方
规则会使用 `go clean -modcache`。Docker 列为延后处理，而不是当前清理目标。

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
