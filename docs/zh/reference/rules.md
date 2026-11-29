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
