//! Closed current-user cache catalogue. Each layout supplies the only candidate entries.
use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub(crate) enum AppData {
    Local,
    LocalLow,
    Roaming,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CacheLayout {
    Communication {
        product: CommunicationProduct,
        leaves: &'static [&'static str],
    },
    Chromium {
        stable_product: Option<&'static str>,
        require_object: bool,
        leaves: &'static [&'static str],
    },
    Firefox {
        leaves: &'static [&'static str],
    },
    Editor {
        installation: &'static str,
        executable: &'static str,
        product: &'static str,
        leaves: &'static [&'static str],
    },
    Launcher {
        profiles: &'static [&'static str],
        leaves: &'static [&'static str],
    },
    /// The fixed current-user driver or Direct3D directory is itself the reviewed leaf.
    ShaderLeaf,
    JetBrainsVersions {
        leaves: &'static [&'static str],
    },
    TempEntries,
    /// Recognizable leaf names with no closed set of owning processes.
    CoverageOnly(DevelopmentLeaf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommunicationProduct {
    Discord,
    Slack,
    Teams,
    Zoom,
    Vesktop,
}

impl CommunicationProduct {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Discord => "Discord",
            Self::Slack => "Slack",
            Self::Teams => "Microsoft Teams",
            Self::Zoom => "Zoom Workplace",
            Self::Vesktop => "Vesktop",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum DevelopmentLeaf {
    NodeHeaders,
    ElectronDownload,
    TypeScriptTypings,
    PyInstallerBinaries,
}

impl DevelopmentLeaf {
    pub(crate) fn matches(self, name: &str) -> bool {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        match self {
            Self::NodeHeaders | Self::TypeScriptTypings => {
                let count = if matches!(self, Self::NodeHeaders) {
                    3
                } else {
                    2
                };
                name.split('.').count() == count && name.split('.').all(digits)
            }
            Self::ElectronDownload => {
                name.len() == 64
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            }
            Self::PyInstallerBinaries => {
                let Some((flags, version_arch)) = name
                    .strip_prefix("bincache")
                    .and_then(|s| s.split_once("py"))
                else {
                    return false;
                };
                matches!(flags, "00" | "01" | "10" | "11")
                    && ["32bit", "64bit"].iter().any(|arch| {
                        version_arch
                            .strip_suffix(arch)
                            .is_some_and(|version| version.len() >= 2 && digits(version))
                    })
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum OwnerProof {
    Processes {
        names: &'static [&'static str],
        ambiguous: &'static [&'static str],
        coverage_only_when_unavailable: bool,
    },
    /// Current-token SID for the root and each entry, minimum age and exclusive access.
    TempEntry { minimum_age: Duration },
    /// The tool can be invoked by other runtimes. A process-name snapshot cannot prove idle.
    Unattributed { reason: BilingualText },
    /// A complete, bounded observation of every file in the leaf.
    FileOccupancy,
}

#[derive(Clone, Copy)]
pub(crate) struct Retention {
    /// These siblings of cache leaves stay outside the candidate set.
    pub siblings: &'static [&'static str],
    /// A matching basename anywhere in a candidate protects the entire tree.
    pub names: &'static [&'static str],
    /// Protect these product-specific names and their state siblings even inside a cache.
    pub product_data: Option<&'static [&'static str]>,
    pub prefixes: &'static [&'static str],
    pub suffixes: &'static [&'static str],
}

const fn retain(siblings: &'static [&'static str]) -> Retention {
    Retention {
        siblings,
        names: &[
            ".git",
            ".hg",
            ".svn",
            "cookies",
            "login data",
            "history",
            "bookmarks",
            "indexeddb",
            "local storage",
            "service worker",
            "user",
            "backups",
            "extensions",
            "workspacestorage",
            "globalstorage",
            "state.vscdb",
            "id_rsa",
            "id_ed25519",
            "credentials.toml",
            ".npmrc",
            ".pypirc",
            ".netrc",
        ],
        prefixes: &[".env"],
        product_data: None,
        suffixes: &[".pem", ".key", ".pfx", ".p12"],
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BilingualText {
    pub en: &'static str,
    pub zh_cn: &'static str,
}

impl BilingualText {
    pub(crate) fn get(
        self,
        language: crate::presentation_settings::PresentationLanguageTag,
    ) -> &'static str {
        use crate::presentation_settings::PresentationLanguageTag::{En, ZhCn};
        match language {
            En => self.en,
            ZhCn => self.zh_cn,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct WindowsCacheProfile {
    pub id: &'static str,
    pub base: AppData,
    pub relative: &'static str,
    pub layout: CacheLayout,
    pub owner: OwnerProof,
    pub retained: Retention,
    pub selected_by_default: bool,
    pub rebuild_cost: BilingualText,
    pub rule_summary: &'static str,
}

impl WindowsCacheProfile {
    pub(crate) fn has_registered_profile_cache(&self) -> bool {
        matches!(
            self.layout,
            CacheLayout::Chromium { .. }
                | CacheLayout::Firefox { .. }
                | CacheLayout::Communication { .. }
        )
    }

    pub(crate) fn uses_file_occupancy(&self) -> bool {
        matches!(self.owner, OwnerProof::FileOccupancy)
    }
}

const SUMMARY: &str = "Exact Windows current-user cache child; owner must be idle and contents verified; stale Temp requires seven-day age and exclusive access";
const CHANNEL_SUMMARY: &str = "HTTP Cache and Code Cache in registered profiles. Close all channels of this browser and rescan.";

const fn chromium(
    id: &'static str,
    relative: &'static str,
    owners: &'static [&'static str],
    preview_channel: bool,
    en: &'static str,
    zh_cn: &'static str,
) -> WindowsCacheProfile {
    WindowsCacheProfile {
        id,
        base: AppData::Local,
        relative,
        layout: CacheLayout::Chromium {
            stable_product: None,
            require_object: preview_channel,
            leaves: if preview_channel {
                &["Cache", "Code Cache"]
            } else {
                &["Cache", "Code Cache", "GPUCache"]
            },
        },
        owner: OwnerProof::Processes {
            names: owners,
            ambiguous: &[],
            coverage_only_when_unavailable: preview_channel,
        },
        retained: retain(if preview_channel {
            &[
                "Preferences",
                "Sessions",
                "Bookmarks",
                "Cookies",
                "Login Data",
                "Extensions",
                "Service Worker",
                "GPUCache",
                "ShaderCache",
            ]
        } else {
            &[
                "Preferences",
                "Sessions",
                "Bookmarks",
                "Cookies",
                "Login Data",
                "Extensions",
                "Service Worker",
            ]
        }),
        selected_by_default: false,
        rebuild_cost: BilingualText { en, zh_cn },
        rule_summary: if preview_channel {
            CHANNEL_SUMMARY
        } else {
            SUMMARY
        },
    }
}

const fn stable_browser(
    id: &'static str,
    product: &'static str,
    relative: &'static str,
    owner: &'static [&'static str],
    registration: AppData,
    product_data: &'static [&'static str],
) -> WindowsCacheProfile {
    let profile = chromium(
        id,
        relative,
        owner,
        true,
        "The browser downloads page resources and recompiles scripts as you browse.",
        "浏览器会在访问网页时重新下载资源并编译脚本。",
    );
    WindowsCacheProfile {
        base: registration,
        layout: CacheLayout::Chromium {
            stable_product: Some(product),
            require_object: true,
            leaves: match registration {
                AppData::Local => &["Cache", "Code Cache"],
                // Opera's HTTP cache is in Local; its code cache accompanies Preferences.
                AppData::Roaming => &["Code Cache"],
                AppData::LocalLow => panic!("stable browsers have no registered LocalLow layout"),
            },
        },
        retained: Retention {
            product_data: Some(product_data),
            siblings: &[
                "Preferences",
                "Secure Preferences",
                "Sessions",
                "Session Storage",
                "Current Session",
                "Last Session",
                "Current Tabs",
                "Last Tabs",
                "GPUCache",
                "ShaderCache",
            ],
            ..profile.retained
        },
        ..profile
    }
}

const fn editor(
    id: &'static str,
    relative: &'static str,
    installation: &'static str,
    product: &'static str,
    owners: &'static [&'static str; 1],
    cost: BilingualText,
) -> WindowsCacheProfile {
    WindowsCacheProfile {
        id,
        base: AppData::Roaming,
        relative,
        layout: CacheLayout::Editor {
            installation,
            executable: owners[0],
            product,
            leaves: &["Cache", "Code Cache", "GPUCache", "CachedData"],
        },
        owner: OwnerProof::Processes {
            names: owners,
            ambiguous: &[],
            coverage_only_when_unavailable: false,
        },
        retained: retain(&["User", "Backups", "extensions"]),
        selected_by_default: false,
        rebuild_cost: cost,
        rule_summary: SUMMARY,
    }
}

const fn development(
    id: &'static str,
    relative: &'static str,
    leaf: DevelopmentLeaf,
    keep: &'static [&'static str],
    reason: BilingualText,
    rebuild_cost: BilingualText,
) -> WindowsCacheProfile {
    WindowsCacheProfile {
        id,
        base: AppData::Local,
        relative,
        layout: CacheLayout::CoverageOnly(leaf),
        owner: OwnerProof::Unattributed { reason },
        retained: retain(keep),
        selected_by_default: false,
        rebuild_cost,
        rule_summary: reason.en,
    }
}

const fn communication(
    id: &'static str,
    product: CommunicationProduct,
    base: AppData,
    relative: &'static str,
    owners: &'static [&'static str],
) -> WindowsCacheProfile {
    WindowsCacheProfile {
        id,
        base,
        relative,
        layout: CacheLayout::Communication {
            product,
            leaves: &["Cache", "Code Cache", "GPUCache"],
        },
        owner: OwnerProof::Processes {
            names: owners,
            ambiguous: &[],
            coverage_only_when_unavailable: true,
        },
        retained: Retention {
            product_data: Some(&[
                "Chat",
                "Settings",
                "settings.json",
                "state.json",
                "Session Storage",
                "Network",
                "webstorage",
                "storage",
                "offline",
                "Local State",
                "Preferences",
            ]),
            ..retain(&[
                "Cookies",
                "Login Data",
                "IndexedDB",
                "Local Storage",
                "Service Worker",
            ])
        },
        selected_by_default: false,
        rebuild_cost: BilingualText {
            en: "The app downloads web resources and recompiles cached code when reopened.",
            zh_cn: "重新打开应用后会下载网页资源并重新编译缓存代码。",
        },
        rule_summary: "Web caches in a registered communication app's default profile. Close the app before reviewing.",
    }
}

const fn launcher(
    id: &'static str,
    relative: &'static str,
    profiles: &'static [&'static str],
    names: &'static [&'static str],
) -> WindowsCacheProfile {
    WindowsCacheProfile {
        id,
        base: AppData::Local,
        relative,
        layout: CacheLayout::Launcher {
            profiles,
            leaves: &["Cache", "Code Cache"],
        },
        owner: OwnerProof::Processes {
            names,
            ambiguous: &[],
            coverage_only_when_unavailable: false,
        },
        retained: retain(&[
            "Cookies",
            "Local Storage",
            "Preferences",
            "GPUCache",
            "ShaderCache",
        ]),
        selected_by_default: false,
        rebuild_cost: BilingualText {
            en: "The launcher downloads web content again when you open its pages.",
            zh_cn: "下次打开启动器页面时，需要重新下载网页内容。",
        },
        rule_summary: "HTTP and code cache in a current-user launcher web profile. Close the launcher to review its cache.",
    }
}

const fn shader(id: &'static str, relative: &'static str) -> WindowsCacheProfile {
    WindowsCacheProfile {
        id,
        base: AppData::Local,
        relative,
        layout: CacheLayout::ShaderLeaf,
        owner: OwnerProof::FileOccupancy,
        retained: retain(&[]),
        selected_by_default: false,
        rebuild_cost: BilingualText {
            en: "Games recompile shaders on their next launch. This may take several minutes.",
            zh_cn: "游戏下次启动时需要重新编译着色器，可能要几分钟。",
        },
        rule_summary: "Current-user shader cache. All files in this leaf must be idle before it can be moved.",
    }
}

pub(crate) const WINDOWS_CACHE_RULES: &[WindowsCacheProfile] = &[
    communication(
        "windows.discord.webcache",
        CommunicationProduct::Discord,
        AppData::Roaming,
        "discord",
        &["Discord.exe"],
    ),
    communication(
        "windows.slack.webcache",
        CommunicationProduct::Slack,
        AppData::Roaming,
        "Slack",
        &["slack.exe"],
    ),
    communication(
        "windows.teams.webcache",
        CommunicationProduct::Teams,
        AppData::Local,
        "Packages/MSTeams_8wekyb3d8bbwe/LocalCache/Microsoft/MSTeams/EBWebView/WV2Profile_tfw",
        &["ms-teams.exe", "ms-teamsupdate.exe"],
    ),
    communication(
        "windows.zoom.webcache",
        CommunicationProduct::Zoom,
        AppData::Roaming,
        "Zoom/data/WebviewCacheX64/EBWebView/Default",
        &["Zoom.exe", "CptHost.exe", "zWebview2Agent.exe"],
    ),
    communication(
        "windows.vesktop.webcache",
        CommunicationProduct::Vesktop,
        AppData::Roaming,
        "vesktop/sessionData",
        &["Vesktop.exe"],
    ),
    WindowsCacheProfile {
        id: "windows.jetbrains.ide_cache",
        base: AppData::Local,
        relative: "JetBrains",
        layout: CacheLayout::JetBrainsVersions {
            leaves: &["caches", "index"],
        },
        owner: OwnerProof::Processes {
            names: &[
                "idea64.exe",
                "idea.exe",
                "pycharm64.exe",
                "pycharm.exe",
                "webstorm64.exe",
                "webstorm.exe",
                "phpstorm64.exe",
                "phpstorm.exe",
                "rubymine64.exe",
                "rubymine.exe",
                "clion64.exe",
                "clion.exe",
                "rider64.exe",
                "rider.exe",
                "datagrip64.exe",
                "datagrip.exe",
                "goland64.exe",
                "goland.exe",
                "rustrover64.exe",
                "rustrover.exe",
                "dataspell64.exe",
                "dataspell.exe",
                "aqua64.exe",
                "aqua.exe",
                "mps64.exe",
                "mps.exe",
                "writerside64.exe",
                "writerside.exe",
                "gateway64.exe",
                "gateway.exe",
                "jetbrains_client64.exe",
                "jetbrains_client.exe",
                "studio64.exe",
                "studio.exe",
                "fleet.exe",
            ],
            // A generic JVM can host the IDE when its batch launcher is used.
            ambiguous: &["java.exe", "javaw.exe"],
            coverage_only_when_unavailable: true,
        },
        retained: Retention {
            product_data: Some(&["workspace.xml", "recentProjects.xml"]),
            ..retain(&["LocalHistory", "options", "plugins", "log"])
        },
        selected_by_default: false,
        rebuild_cost: BilingualText {
            en: "Close all JetBrains IDEs. Reopening a project rebuilds its caches and indexes. Local History, settings and plugins stay in place.",
            zh_cn: "请先关闭所有 JetBrains IDE。再次打开项目会重建缓存和索引；本地历史、设置和插件均保留。",
        },
        rule_summary: "Only caches and index directly under a recognized Windows IDE product/version in Local AppData. Close all IDEs before reviewing.",
    },
    launcher(
        "windows.steam.webcache",
        "Steam",
        &["htmlcache"],
        &["steam.exe", "steamwebhelper.exe"],
    ),
    launcher(
        "windows.epic.webcache",
        "EpicGamesLauncher/Saved",
        &["webcache", "webcache_4147", "webcache_4430"],
        &["EpicGamesLauncher.exe", "EpicWebHelper.exe"],
    ),
    shader("windows.nvidia.dxcache", "NVIDIA/DXCache"),
    shader("windows.nvidia.glcache", "NVIDIA/GLCache"),
    shader("windows.amd.dxcache", "AMD/DxCache"),
    shader("windows.intel.shadercache", "Intel/ShaderCache"),
    WindowsCacheProfile {
        base: AppData::LocalLow,
        ..shader("windows.intel.low_shadercache", "Intel/ShaderCache")
    },
    shader("windows.d3d.shadercache", "D3DSCache"),
    stable_browser(
        "windows.brave.cache",
        "Brave",
        "BraveSoftware/Brave-Browser/User Data",
        &["brave.exe"],
        AppData::Local,
        &[
            "BraveWallet",
            "Brave Wallet",
            "Rewards",
            "ledger_state",
            "rewards_service",
            "publisher_info_db",
            "ai_chat",
        ],
    ),
    stable_browser(
        "windows.vivaldi.cache",
        "Vivaldi",
        "Vivaldi/User Data",
        &["vivaldi.exe"],
        AppData::Local,
        &["Notes", "Mail", "MailDB", "Contacts", "Panels"],
    ),
    stable_browser(
        "windows.opera.cache",
        "Opera",
        "Opera Software/Opera Stable",
        &["opera.exe"],
        AppData::Roaming,
        &["Speed Dial", "Sidebar", "BookmarksExtras"],
    ),
    stable_browser(
        "windows.opera_gx.cache",
        "Opera GX",
        "Opera Software/Opera GX Stable",
        &["opera.exe"],
        AppData::Roaming,
        &[
            "Speed Dial",
            "Sidebar",
            "BookmarksExtras",
            "GX Settings",
            "GX Mods",
        ],
    ),
    chromium(
        "windows.chrome.cache",
        "Google/Chrome/User Data",
        &["chrome.exe"],
        false,
        "Chrome rebuilds this cache while you browse.",
        "Chrome 会在浏览过程中重建该缓存。",
    ),
    chromium(
        "windows.edge.cache",
        "Microsoft/Edge/User Data",
        &["msedge.exe"],
        false,
        "Edge rebuilds this cache while you browse.",
        "Edge 会在浏览过程中重建该缓存。",
    ),
    WindowsCacheProfile {
        id: "windows.firefox.cache",
        base: AppData::Local,
        relative: "Mozilla/Firefox",
        layout: CacheLayout::Firefox {
            leaves: &["cache2"],
        },
        owner: OwnerProof::Processes {
            names: &["firefox.exe"],
            ambiguous: &[],
            coverage_only_when_unavailable: false,
        },
        retained: retain(&["places.sqlite", "cookies.sqlite", "logins.json", "key4.db"]),
        selected_by_default: false,
        rebuild_cost: BilingualText {
            en: "Firefox rebuilds this cache while you browse.",
            zh_cn: "Firefox 会在浏览过程中重建该缓存。",
        },
        rule_summary: SUMMARY,
    },
    editor(
        "windows.vscode.cache",
        "Code",
        "Microsoft VS Code",
        "code",
        &["Code.exe"],
        BilingualText {
            en: "VS Code rebuilds this cache as you edit.",
            zh_cn: "VS Code 会在编辑过程中重建该缓存。",
        },
    ),
    editor(
        "windows.cursor.cache",
        "Cursor",
        "cursor",
        "cursor",
        &["Cursor.exe"],
        BilingualText {
            en: "Cursor rebuilds this cache as you edit.",
            zh_cn: "Cursor 会在编辑过程中重建该缓存。",
        },
    ),
    WindowsCacheProfile {
        id: "windows.user_temp.stale",
        base: AppData::Local,
        relative: "Temp",
        layout: CacheLayout::TempEntries,
        owner: OwnerProof::TempEntry {
            minimum_age: Duration::from_secs(7 * 86_400),
        },
        retained: retain(&[]),
        selected_by_default: false,
        rebuild_cost: BilingualText {
            en: "Applications recreate temp files as they run.",
            zh_cn: "应用程序会在运行时重新创建临时文件。",
        },
        rule_summary: SUMMARY,
    },
    chromium(
        "windows.chrome_beta.cache",
        "Google/Chrome Beta/User Data",
        &["chrome.exe"],
        true,
        "Chrome Beta rebuilds this cache while you browse.",
        "Chrome Beta 会在浏览过程中重建该缓存。",
    ),
    chromium(
        "windows.chrome_canary.cache",
        "Google/Chrome SxS/User Data",
        &["chrome.exe"],
        true,
        "Chrome Canary rebuilds this cache while you browse.",
        "Chrome Canary 会在浏览过程中重建该缓存。",
    ),
    chromium(
        "windows.edge_beta.cache",
        "Microsoft/Edge Beta/User Data",
        &["msedge.exe"],
        true,
        "Edge Beta rebuilds this cache while you browse.",
        "Edge Beta 会在浏览过程中重建该缓存。",
    ),
    chromium(
        "windows.edge_dev.cache",
        "Microsoft/Edge Dev/User Data",
        &["msedge.exe"],
        true,
        "Edge Dev rebuilds this cache while you browse.",
        "Edge Dev 会在浏览过程中重建该缓存。",
    ),
    development(
        "windows.node_gyp.headers",
        "node-gyp/Cache",
        DevelopmentLeaf::NodeHeaders,
        &[".npmrc", "binding.gyp"],
        BilingualText {
            en: "Coverage only. node-gyp runs under Node and downstream compilers can still use the headers.",
            zh_cn: "仅记录覆盖。node-gyp 由 Node 运行，后续编译器也可能仍在读取头文件。",
        },
        BilingualText {
            en: "Native addon builds would need to download the headers again.",
            zh_cn: "再次构建原生扩展时需要重新下载头文件。",
        },
    ),
    development(
        "windows.electron.downloads",
        "electron/Cache",
        DevelopmentLeaf::ElectronDownload,
        &["settings.json", "User Data"],
        BilingualText {
            en: "Coverage only. Any Node-compatible installer can call @electron/get.",
            zh_cn: "仅记录覆盖。任何兼容 Node 的安装程序都可以调用 @electron/get。",
        },
        BilingualText {
            en: "Electron installation would download its archives again.",
            zh_cn: "下次安装 Electron 时需要重新下载安装包。",
        },
    ),
    development(
        "windows.tsserver.typings",
        "Microsoft/TypeScript",
        DevelopmentLeaf::TypeScriptTypings,
        &["tsconfig.json", "src"],
        BilingualText {
            en: "Coverage only. Node and editor runtimes can host the tsserver typings installer.",
            zh_cn: "仅记录覆盖。Node 和编辑器自带的运行时都可以运行 tsserver 类型安装程序。",
        },
        BilingualText {
            en: "The editor would fetch type declarations again.",
            zh_cn: "编辑器需要重新获取类型声明。",
        },
    ),
    development(
        "windows.pyinstaller.bincache",
        "pyinstaller",
        DevelopmentLeaf::PyInstallerBinaries,
        &["app.spec", "hooks"],
        BilingualText {
            en: "Coverage only. PyInstaller can run inside any Python application.",
            zh_cn: "仅记录覆盖。任何 Python 应用程序都可以在进程内运行 PyInstaller。",
        },
        BilingualText {
            en: "PyInstaller would have to process the binaries again on its next build.",
            zh_cn: "PyInstaller 在下次构建时需要重新处理二进制文件。",
        },
    ),
];

#[cfg(test)]
mod tests {
    #[test]
    fn windows_cache_profiles_declare_closed_authority_and_bilingual_cost() {
        use super::*;
        use crate::presentation_settings::PresentationLanguageTag::{En, ZhCn};
        use crate::rules::windows_cache_rebuild_cost;

        for profile in WINDOWS_CACHE_RULES {
            let root = std::path::Path::new(profile.relative);
            assert!(
                !profile.relative.is_empty()
                    && root
                        .components()
                        .all(|component| matches!(component, std::path::Component::Normal(_)))
            );
            let leaves = match profile.layout {
                CacheLayout::Chromium { leaves, .. }
                | CacheLayout::Communication { leaves, .. }
                | CacheLayout::Firefox { leaves }
                | CacheLayout::JetBrainsVersions { leaves }
                | CacheLayout::Launcher { leaves, .. } => leaves,
                CacheLayout::ShaderLeaf => {
                    assert!(matches!(profile.owner, OwnerProof::FileOccupancy));
                    assert!(!profile.selected_by_default);
                    &[][..]
                }
                CacheLayout::Editor {
                    installation,
                    executable,
                    product,
                    leaves,
                } => {
                    assert!(!installation.trim().is_empty());
                    assert!(!product.trim().is_empty());
                    assert!(
                        matches!(profile.owner, OwnerProof::Processes { names, .. } if names.contains(&executable))
                    );
                    leaves
                }
                CacheLayout::TempEntries => {
                    assert!(
                        matches!(profile.owner, OwnerProof::TempEntry { minimum_age } if minimum_age == std::time::Duration::from_secs(7 * 86_400))
                    );
                    &[][..]
                }
                CacheLayout::CoverageOnly(leaf) => {
                    assert!(matches!(profile.owner, OwnerProof::Unattributed { .. }));
                    assert!(!profile.selected_by_default);
                    assert!(!profile.retained.siblings.is_empty());
                    assert!(
                        profile
                            .retained
                            .siblings
                            .iter()
                            .all(|name| !leaf.matches(name))
                    );
                    &[][..]
                }
            };
            if !matches!(
                profile.layout,
                CacheLayout::ShaderLeaf | CacheLayout::TempEntries | CacheLayout::CoverageOnly(_)
            ) {
                assert!(!leaves.is_empty());
                assert!(!profile.retained.siblings.is_empty());
                assert!(leaves.iter().all(|leaf| {
                    !profile
                        .retained
                        .siblings
                        .iter()
                        .any(|keep| keep.eq_ignore_ascii_case(leaf))
                }));
                assert!(leaves.iter().all(|name| !name.is_empty()
                    && !name.contains(['/', '\\', ':'])
                    && *name != "."
                    && *name != ".."));
            }
            match profile.owner {
                OwnerProof::Processes { names, .. } => {
                    assert!(!names.is_empty());
                    assert!(
                        names
                            .iter()
                            .all(|name| name.to_ascii_lowercase().ends_with(".exe")
                                && !name.contains(['/', '\\']))
                    );
                }
                OwnerProof::TempEntry { .. } => {
                    assert!(matches!(profile.layout, CacheLayout::TempEntries))
                }
                OwnerProof::FileOccupancy => {}
                OwnerProof::Unattributed { reason } => {
                    assert!(matches!(profile.layout, CacheLayout::CoverageOnly(_)));
                    assert!(!reason.en.is_empty() && !reason.zh_cn.is_empty());
                }
            }
            assert!(!profile.retained.names.is_empty());
            assert!(
                !windows_cache_rebuild_cost(profile.id, En)
                    .unwrap()
                    .trim()
                    .is_empty()
            );
            assert!(
                windows_cache_rebuild_cost(profile.id, ZhCn)
                    .unwrap()
                    .chars()
                    .any(|ch| ('一'..='龥').contains(&ch))
            );
        }
    }
}
