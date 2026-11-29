//! Closed current-user cache catalogue. Each layout supplies the only candidate entries.
use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub(crate) enum AppData {
    Local,
    Roaming,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CacheLayout {
    Chromium {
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
    TempEntries,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum OwnerProof {
    Processes {
        names: &'static [&'static str],
        coverage_only_when_unavailable: bool,
    },
    /// Current-token SID for the root and each entry, minimum age and exclusive access.
    TempEntry { minimum_age: Duration },
    /// The occupancy verifier is introduced with shader profiles. Until then this refuses.
    #[cfg_attr(not(test), allow(dead_code))]
    FileOccupancy,
}

#[derive(Clone, Copy)]
pub(crate) struct Retention {
    /// These siblings of cache leaves stay outside the candidate set.
    pub siblings: &'static [&'static str],
    /// A matching basename anywhere in a candidate protects the entire tree.
    pub names: &'static [&'static str],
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
        suffixes: &[".pem", ".key", ".pfx", ".p12"],
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RebuildCost {
    pub en: &'static str,
    pub zh_cn: &'static str,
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
    pub rebuild_cost: RebuildCost,
    pub rule_summary: &'static str,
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
            require_object: preview_channel,
            leaves: if preview_channel {
                &["Cache", "Code Cache"]
            } else {
                &["Cache", "Code Cache", "GPUCache"]
            },
        },
        owner: OwnerProof::Processes {
            names: owners,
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
        rebuild_cost: RebuildCost { en, zh_cn },
        rule_summary: if preview_channel {
            CHANNEL_SUMMARY
        } else {
            SUMMARY
        },
    }
}

const fn editor(
    id: &'static str,
    relative: &'static str,
    installation: &'static str,
    product: &'static str,
    owners: &'static [&'static str; 1],
    cost: RebuildCost,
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
            coverage_only_when_unavailable: false,
        },
        retained: retain(&["User", "Backups", "extensions"]),
        selected_by_default: false,
        rebuild_cost: cost,
        rule_summary: SUMMARY,
    }
}

pub(crate) const WINDOWS_CACHE_RULES: &[WindowsCacheProfile] = &[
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
            coverage_only_when_unavailable: false,
        },
        retained: retain(&["places.sqlite", "cookies.sqlite", "logins.json", "key4.db"]),
        selected_by_default: false,
        rebuild_cost: RebuildCost {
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
        RebuildCost {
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
        RebuildCost {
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
        rebuild_cost: RebuildCost {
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
                CacheLayout::Chromium { leaves, .. } | CacheLayout::Firefox { leaves } => leaves,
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
            };
            if !matches!(profile.layout, CacheLayout::TempEntries) {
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
