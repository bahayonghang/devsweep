# JetBrains IDE cache review on Windows

Tested implementation `4eb3f8039543e936ea5d44da85de50f7637a47ca` on `codex/issue-19`. The shared [fixture](../../../crates/devsweep-core/tests/support/jetbrains.rs) plants IntelliJIdea2025.2 and PyCharmCE2024.3, each with a 5 B `caches` payload and a separate 5 B `index` payload. The 309 B vendor-root observation stays inspect-only. Both products have independent local history, settings, plugins, logs and user data, plus roaming settings and plugin sentinels. The fixture also includes an unknown product, a backup suffix, a Toolbox installation path and a nested `index`.

## Native Clean review

Each 1482 × 1071 client capture came from a separate production GPUI window on a private Windows desktop. The [native Session test](../../../desktop-gpui/src/shell.rs) first ran the real CLI on the same input and compared all four rule/path pairs with the desktop scan. All four started unchecked. The recording dispatcher received the four explicitly reviewed IDs after a live preview. A fresh Session then opened the interactive window with zero selected.

| Window | Mouse input and resulting state | Capture |
| --- | --- | --- |
| English, light | Selected the IntelliJ IDEA cache row. The total was 5 B and the group showed 1/4 selected. | [English light](en-light.png) |
| 简体中文，浅色 | 点击 JetBrains 缓存分组，四个叶目录共 20 B 被勾选，厂商根目录保持只读。 | [中文浅色](zh-light.png) |
| English, dark | Selected the group and clicked Preview digest. The native footer showed the live digest for four targets and 20 B. | [English dark](en-dark.png) |
| 简体中文，深色 | 点击 IntelliJ IDEA 的缓存行并预览。确认栏显示一个目标、5 B 和本次摘要。 | [中文深色](zh-dark.png) |

The desktop clicks stopped at preview. The native test `native_jetbrains_cache_review` can be run with `--ignored --nocapture` after `cargo test --locked --no-run` in `desktop-gpui`. Set `DEVSWEEP_JETBRAINS_FIXTURE` to a new directory named `devsweep-jetbrains-*`, and `DEVSWEEP_JETBRAINS_CLI` to the compiled CLI. Point `LOCALAPPDATA`, `APPDATA`, `USERPROFILE`, and `TEMP` at its `Local`, `Roaming`, `Home`, and `Temp` subdirectories. The capture process also set `HOME`, `TMP`, `PROGRAMDATA`, `CARGO_HOME` and an empty tool search path under that private directory. Choose `en:light`, `zh:light`, `en:dark` or `zh:dark` using `DEVSWEEP_JETBRAINS_SCENE`.

## Coverage and execution

- `jetbrains_review_exposes_only_the_cache_and_index_of_each_recognized_version` first failed because the new Windows family was missing. The passing case emits exactly four leaves across two registered products, leaves the initial selection empty, and gives group-wide coverage for busy and unknown ownership.
- `jetbrains_cli_keeps_the_vendor_root_read_only_and_reviews_separate_ide_leaves` runs the actual executable in an isolated profile. It verifies bilingual human output, locale-independent JSON rows, a read-only `jetbrains.caches` root, an explicit single-leaf plan, and successful preview. The CLI emitted the rebuild note and preserved every sentinel.
- `jetbrains_rechecks_the_entire_ide_family_before_dispatch_and_keeps_history` starts a temporary copy of the Windows sort utility named `gateway64.exe` after an idle preview. The native process snapshot sees it, rescanning reports the group busy, and confirmed execution refuses before the recording adapter receives any path. The process exits on EOF. An unknown owner also refuses. A `LocalHistory` directory introduced inside the selected cache after preview independently prevents execution.
- A separate real CLI run saved and previewed a one-leaf plan before starting three private Windows sort processes, one at a time. `idea.exe` and `gateway64.exe` both produced `busy`. `javaw.exe` produced `ownership_unknown`. Each rescan exited 5 with zero JetBrains leaf targets. Each preview of the previously saved plan exited 6. All ten file hashes matched, and each process exited after stdin closed.
- The same executor test places a real directory junction at a recognized WebStorm version. Its external target, the vendor root and a retained directory cannot be converted to a valid leaf plan. A clean idle run renames exactly four fixture cache directories using the isolated fake trash adapter. The saved hashes of every retained file match before and after, and the external junction target keeps its original bytes.

## Verification

`just ci` passed on the tested commit, including 710 core tests with three ignored. `just gpui` then passed format, Clippy, 271 desktop tests with eleven ignored, four gallery tests, and the optimized build. The ignored native JetBrains scene ran separately four times. The English and Chinese VitePress site built with Node 22.23.5.

## Sources

JetBrains documents the default per-product Local AppData system directory, the independent Roaming configuration and plugin directories, and the retained LocalHistory subdirectory. The platform source resolves its default VFS and index directories under that system path. [Windows directory guide](https://www.jetbrains.com/help/idea/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html) · [Local History](https://www.jetbrains.com/help/idea/local-history.html) · [Default VFS cache path](https://github.com/JetBrains/intellij-community/blob/40b1e130f7f1ebf769962d831a8de59c61ac23d0/platform/vfs-impl/src/com/intellij/openapi/vfs/newvfs/persistent/FSRecords.java) · [Default index path](https://github.com/JetBrains/intellij-community/blob/40b1e130f7f1ebf769962d831a8de59c61ac23d0/platform/util/src/com/intellij/openapi/application/PathManager.java)

The process registry covers the native IDE launcher names, including Toolbox-launched IDEs, Gateway, remote Client, unsuffixed legacy launchers and additional conservative aliases. Generic Java hosts make ownership unknown when an IDE cannot be ruled out. The Toolbox manager alone has no cache ownership. [Windows IDE process names](https://support.jetbrains.com/hc/en-us/articles/40502080668946-Slow-startup-on-Windows-splash-screen-appears-in-more-than-20-seconds) · [Gateway and Client](https://support.jetbrains.com/hc/en-us/articles/40071294622610-License-server-response-Validation-failed) · [Historical Windows launchers](https://intellij-support.jetbrains.com/hc/en-us/community/posts/206164799-idea-exe-vs-idea64-exe) · [DataSpell](https://www.jetbrains.com/help/dataspell/working-with-the-ide-features-from-command-line.html)

Mole CLI for Windows records the shared comparison with the Windows app as CLI-SYNC-25. Its Windows implementation checks the two same leaf names, skips reparse product directories and enumerates the native product, Gateway, remote Client and legacy IDEA launchers. DevSweep further identifies versioned product names before offering a leaf. [Mole Windows implementation at 834c9336](https://github.com/tw93/Mole/blob/834c9336/lib/clean/dev.ps1) · [Windows sync record](https://github.com/tw93/Mole/blob/834c9336/SYNC.md)

The scope targets the Windows default layout. The existing macOS and Linux vendor-root rules retain their original inspect-only behavior. This acceptance ran on Windows.
