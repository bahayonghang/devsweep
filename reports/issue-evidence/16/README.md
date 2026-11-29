# Stable browser cache review on Windows

Tested source commit `75a9353cc0539f989d1796400441aa294818a545` on `codex/issue-16`, Windows 11 Pro build 26300. The isolated fixture and the native test are in [stable_browsers.rs](../../../crates/devsweep-core/tests/support/stable_browsers.rs) and [shell.rs](../../../desktop-gpui/src/shell.rs).

## Native Clean review

The Windows test `native_stable_browser_review` ran in four separate GPUI windows on private desktops. Each run started the real CLI and the desktop Session's confirmed global scan on the same fixture. Their eight rule/path pairs matched. Each registered product contributed two initially unchecked leaves of 5 B. An invalid registration for a second profile produced partial coverage and CLI exit 5. Paths for application data, home, temporary files and tool lookup pointed into the fixture.

The Session refused confirmation before selection. Selecting Brave, previewing, and confirming through a recording dispatcher delivered exactly two target IDs. A fresh scan opened the window with zero selected. A Win32 mouse click on each named group then selected both rows. The scroll wheel brought the Opera groups into view in the dark scenes. Each 1482 × 1071 image shows 10 B and 2 of 8 selected, with preview available and move confirmation disabled.

| Native window | Mouse interaction | Image |
| --- | --- | --- |
| English, light | Selected the Brave group | [English light](en-light.png) |
| 简体中文，浅色 | 点击 Vivaldi 分组 | [中文浅色](zh-light.png) |
| English, dark | Scrolled down and selected Opera | [English dark](en-dark.png) |
| 简体中文，深色 | 下滚并点击 Opera GX 分组 | [中文深色](zh-dark.png) |

## Rule and execution checks

| Acceptance item | Test and observed result |
| --- | --- |
| Four registered products and exact leaves | `stable_browser_profiles_require_the_product_registration_and_exact_cache_leaves` checked owner names, default selection and each candidate path. Unregistered profiles, non-object entries and preferences, traversal, protected directory names, alternate roots, GPU caches and product data remained ineligible. Busy and unknown owners yielded zero candidates per product. |
| Real process started after preview | Each real CLI saved a fixture plan and returned a `sha256:` preview with exit 0. Starting the inert `process_fixture.exe` under the owner basename made a fresh preview exit 6 with `preview_failed`. The next scan exited 5 and reported busy coverage with zero rows for the affected rule. A single `opera.exe` blocked both Opera editions. All four previews returned to exit 0 after the test processes exited. |
| Registration and execution drift | `stable_browser_preview_and_dispatch_recheck_registration_and_owner` reloaded a saved plan, tested busy and unknown owners, removed the selected registration, and replaced it with a different valid object under the same name. Each previously approved selection refused dispatch. A replacement between the first and second action admitted exactly one call to the recording runner. |
| Retained data | On restored evidence all eight selected cache directories moved into the isolated rename runner's destinations. The original leaf paths disappeared. The original file hashes matched for all retained sentinels, including product data, preferences, logins, extensions, bookmarks, history, sessions, site storage, unregistered and malformed profiles, custom installs, and opposite-root Opera lookalikes. The command runner received no requests. |
| Bilingual catalogue and regression | `registered_chromium_rules_are_listed_and_explained_in_both_languages` used real CLI list/show processes, checked Chinese and English names and descriptions, and compared the catalogue JSON bytes with a saved Chinese presentation preference. The frozen #10 CLI fixture matched its previous exit status, all 30 legacy target values and 10 legacy coverage records, plus all 30 English, Chinese and JSON legacy rule-show hashes. |
| Project gates | `just ci` passed, including 679 core library tests with three ignored. `just gpui` passed format, Clippy, the native workspace tests (265 binary tests passed with four ignored) and release build. The four explicit native runs above each passed the otherwise ignored browser scene. `npm ci` and `npm run docs:build` passed with Node 22.23.5. |

## Layout evidence

Brave's Windows path tests specify `brave.exe` and the stable `BraveSoftware/Brave-Browser/User Data` product directory. Vivaldi documents the user-data location, Windows executable, and separate standalone installations. [Brave Windows user-data tests](https://github.com/brave/brave-core/blob/3ecf839c301581fcef052a2d600175d3c30df4fe/chromium_src/chrome/install_static/brave_user_data_dir_win_unittest.cc) · [Vivaldi Windows profile](https://help.vivaldi.com/desktop/troubleshoot/reporting-crashes-on-windows/) · [Vivaldi executable](https://help.vivaldi.com/desktop/privacy/private-windows/) · [Vivaldi standalone](https://help.vivaldi.com/desktop/install-update/standalone-version-of-vivaldi/)

Opera directs users to the paths reported by `opera://about` for their installation. Its 102 migration notes describe the `Default` profile. Windows observations identify the Local disk cache and Roaming profile, with GX 136.0.6008.76 independently measured on Windows 11 ARM64 using a Roaming code cache. These rules cover the registered split layout and omit legacy flat and portable layouts. The DevSweep tests used fixtures and inert process doubles. [Opera Help](https://help.opera.com/en/faq/) · [Opera migration](https://blogs.opera.com/desktop/2023/08/resolving-profile-loss-issues-in-opera-version-102-0-4880-16/) · [Windows Stable path observations](https://forums.opera.com/topic/66572/is-102-0-4880-70-safe-to-install-in-terms-of-losing-user-data/3) · [GX executable and Local State](https://forums.opera.com/topic/73687/compilation-discussions-on-the-new-opera-gx-ui-layout/92) · [GX 136 measured layout](https://mole.fit/windows/tested-apps/opera-gx)
