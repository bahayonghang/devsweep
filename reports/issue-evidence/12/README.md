# Generated project artifacts

[Issue #12](https://github.com/bahayonghang/devsweep/issues/12) adds eight project rules. Implementation `3c7c2a5cad2393972c4684781266fc523e989342` and path diagnostics `044b2aab9521cc05b1d7c01c127898c24ece582f` were tested on Windows. A Linux CLI also exercised SwiftPM's native output and filenames that cannot be represented in JSON. All project roots, tool caches and selection plans used for acceptance were disposable fixtures.

## Tool-generated fixtures

Start each row in a separate empty directory. Initialize a Git repository and add the listed output directory to its root `.gitignore`. Keep the output untracked. The marker, command and observed artifact below describe the positive fixture for each rule. Production scanning reads the files and checks Git ownership. Only the acceptance setup runs the project tools.

| Rule | Fixture and generation | Observed result |
| --- | --- | --- |
| `dart.tool` | Dart 3.14.0 on Windows. Set `name: issue_twelve` and `environment: {sdk: ^3.5.0}` in `pubspec.yaml`. Run `dart pub get --offline`. | Pub wrote config version 2. The self entry in `.dart_tool/package_config.json` names `issue_twelve` and contains `../`, `lib/` and language version `3.5`. Changing the package name breaks the proof. [Pub get](https://dart.dev/tools/pub/cmd/pub-get) |
| `zig.cache` | Zig 0.14.1 on Windows, with an isolated global cache. Run `zig init` and `zig build -j2`. | A version-0 text manifest under `.zig-cache/h` contains the sizes and SipHash128 digests of the actual `build.zig` and generated `o/<32 hex digits>/dependencies.zig`. Changing the latter breaks the proof. A second genuine build using Zig 0.17.1 produced a different manifest format and remained inspect-only. [Zig 0.14.1 cache implementation](https://github.com/ziglang/zig/blob/0.14.1/lib/std/Build/Cache.zig) |
| `zig.out` | The same two Zig builds installed their executable under `zig-out/bin`. | Neither install tree exposed a complete project-bound output manifest. Both remained inspect-only, including after explicit selection. |
| `terragrunt.cache` | Terragrunt 0.77.22, Terraform 1.11.4 on Windows. Set `terraform { source = "./module" }` in `terragrunt.hcl` and add `module/main.tf` containing `output "message" { value = "fixture" }`. Run `terragrunt init`. | Terragrunt generated a two-key download slot. The source-version hash bound the original file's native path and modification time. Its three Go gob manifest records, both copies of `main.tf` and the copied config matched the local source. Mixed slots, remote sources and changed inputs cannot qualify. [Terragrunt source tracking](https://github.com/gruntwork-io/terragrunt/blob/v0.77.22/tf/source.go) |
| `node.expo` | Declare `{"dependencies":{"expo":"~54.0.0"}}` in `package.json`. Install `@expo/cli@54.0.20` outside the fixture. Call the installed `build/src/start/project/devices.js` export `saveDevicesAsync(projectRoot, "ad8f7120-b794-4b87-b9c9-641a95c53970")` with Node. | Expo wrote a `devices` array with its installation ID and millisecond `lastUsed`. A malformed ID fails proof. This exercises the CLI writer without connecting a device. [Expo device writer](https://github.com/expo/expo/blob/sdk-54/packages/%40expo/cli/src/start/project/devices.ts) |
| `android.cxx` | CMake 4.5.1, Ninja and Android NDK r27d on Windows. Apply `com.android.library` in `build.gradle.kts` and declare `android { externalNativeBuild { cmake { path = file("CMakeLists.txt") } } }`. The CMake project builds `add_library(example SHARED fixture.c)`. Configure and build using the commands below. | The cache binds the source directory, binary directory and ABI. CMake's system record independently identifies Android and `aarch64`. A host CMake cache with only `ANDROID_ABI` set failed proof. This fixture ran NDK CMake directly. A full Android Gradle Plugin build was outside the run. [Android external native builds](https://developer.android.com/studio/projects/gradle-external-native-builds) |
| `swift.build` | Official `swift:6.1.3-jammy` image, x86-64 Linux. Run `swift package init --type executable` and `swift build --disable-sandbox` in `/tmp/fixture`. | `workspace-state.json` version 7 and the debug build manifest's `PackageStructure` inputs identify this package's `Package.swift`. The untouched `.build/debug` symlink kept the full tree inspect-only. Removing only that alias in the disposable fixture allowed the original files to qualify. A Windows replay rebased the manifest path and retained its tool-produced contents. [Swift Docker distribution](https://hub.docker.com/_/swift) |
| `composer.vendor` | Composer 2.10.3 and PHP 8.5.13 on Alpine Linux. Set `{"name":"example/fixture","autoload":{"psr-4":{"Example\\Fixture\\":"src/"}}}` in `composer.json`. Run `composer dump-autoload --no-plugins --no-scripts` and copy its generated vendor directory into the Windows project. | The entry point requires `composer/autoload_real.php` and calls the exact generated loader class defined by that file. A changed suffix, handwritten loader or missing entry point fails proof. English and Chinese review copy explain that reinstalling dependencies can require network access. [Composer autoloading](https://getcomposer.org/doc/01-basic-usage.md#autoloading) |

The Android compiler setup used a source file implementing `int example(void) { return 12; }`. From the project root, with `NDK` pointing at r27d, the generating commands were:

```sh
cmake --fresh -S . -B .cxx/Debug/b7k3b1/arm64-v8a -G Ninja \
  -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
  -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-24
cmake --build .cxx/Debug/b7k3b1/arm64-v8a
```

The full Android tree exceeded the Windows occupancy time budget on this host and returned partial coverage with inspect-only intent. The positive replay retained the original `CMakeCache.txt`, `CMakeFiles/4.5.1/CMakeSystem.cmake` and compiled `libexample.so` at their original paths. It then passed scan, plan and preview. The full Zig 0.14.1 cache also downgraded during a concurrent build. Once the build finished, a repeat scan and preview qualified that unchanged Zig cache.

## CLI and regression checks

- Each generated fixture went through a separate CLI process with `clean scan --root ROOT --scope projects --format json`. All eight rows were unchecked by default. Seven rules produced a selectable artifact and a saved plan with a live SHA-256 preview digest. Selecting the genuine Zig install observation failed.
- For each of the eight rules, isolated fixtures exercised a missing project marker, a handwritten lookalike and a nested `.git`. Missing markers produced zero matching rows. Recognized roots with insufficient content produced inspect-only rows. All 24 forced selections exited 6 and produced no plan. In the 16 cases with observations, replacing the saved intent with a trash intent also failed to produce a plan.
- Each artifact root was replaced by a Windows directory junction pointing at a separate sentinel. All eight real CLI scans exited 5 with skipped coverage and zero targets. The sentinel survived. A Linux CLI regression covered both an explicitly selected project root and a child directory with an invalid UTF-8 byte. Before the fix the child scan panicked with exit 101. Both scans now return valid JSON, skipped coverage and zero targets.
- Core regressions insert a nested checkout into otherwise valid layouts, alter a single project or tool binding in every executable rule, check tracked files and secret sentinels, and exercise stale plan validation using the fixture executor. Test data and negative cases are in [project layout tests](../../../crates/devsweep-core/src/rules/project_layouts/tests.rs) and [generated rule tests](../../../crates/devsweep-core/src/rules/generated.rs).
- `clean rules list` and `clean rules show --id ID` were checked for each rule in English and Simplified Chinese, making 32 catalogue invocations. Human scans also ran in both languages. Machine output was identical under English and Chinese process locales for the catalogue list, Composer detail and Composer project scan. Both [English](../../../docs/reference/rules.md) and [Chinese](../../../docs/zh/reference/rules.md) rule references include the accepted layout and recovery cost.

## Native Clean review

A non-input Win32 desktop displayed the production GPUI Clean review at 1482 × 1071. Its temporary Git project contained the genuine Composer output and an inspect-only Zig install tree. The Session checked that both rows initially remained unchecked. Clicking the Zig checkbox left the selected total unchanged. Clicking Composer selected one of two targets, displayed 20.4 KiB, and enabled preview. The Session separately previewed the selection and recorded only the Composer ID through a fake execution callback. The native window closed before any destructive confirmation.

| Language | Light | Dark |
| --- | --- | --- |
| English | [Clean review](./en-light.png) | [Clean review](./en-dark.png) |
| 简体中文 | [清理审阅](./zh-light.png) | [清理审阅](./zh-dark.png) |



## Verification

| Check | Result |
| --- | --- |
| Windows `just ci` at `044b2aa` | Formatting, locked check, tests and Clippy passed. Test binaries reported 990 passed and 3 ignored. |
| Windows `just gpui` at `044b2aa` | Formatting, Clippy, 271 tests and the release build passed. Five interactive tests were ignored by the gate. The #12 native review test was launched separately for all four captures above. |
| Linux `cargo test --locked --offline -p devsweep-cli --test generated_projects` | Both catalogue and unrepresentable-path regressions passed. |
| `npm ci` and `npm run docs:build` | Node 22.23.5 and npm 10.9.11 built both VitePress languages. |
| `cargo deny --locked check licenses` | Passed with existing unmatched-license-allowance warnings. |
