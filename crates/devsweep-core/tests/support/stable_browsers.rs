// Independent Windows fixture shared by scanner/dispatch and desktop review tests.
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn plant(root: &Path) -> (Vec<(String, PathBuf)>, Vec<PathBuf>) {
    fn write(path: &Path, data: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    let mut expected = Vec::new();
    let mut retained = Vec::new();
    let browsers: &[(&str, &str, bool, &[&str])] = &[
        (
            "windows.brave.cache",
            "BraveSoftware/Brave-Browser/User Data",
            false,
            &["BraveWallet", "ledger_state", "Rewards", "ai_chat"],
        ),
        (
            "windows.vivaldi.cache",
            "Vivaldi/User Data",
            false,
            &[
                "Notes",
                "Mail/messages",
                "Contacts",
                "Panels",
                "Sessions/Tabs_42",
            ],
        ),
        (
            "windows.opera.cache",
            "Opera Software/Opera Stable",
            true,
            &["BookmarksExtras", "Speed Dial", "Sidebar"],
        ),
        (
            "windows.opera_gx.cache",
            "Opera Software/Opera GX Stable",
            true,
            &[
                "BookmarksExtras",
                "Speed Dial",
                "Sidebar",
                "GX Settings",
                "GX Mods",
            ],
        ),
    ];
    for &(id, relative, split, product_files) in browsers {
        let local = root.join("Local").join(relative);
        let data = root
            .join(if split { "Roaming" } else { "Local" })
            .join(relative);
        let registration = r#"{"profile":{"info_cache":{"Default":{},"Profile 2":false}}}"#;
        write(&data.join("Local State"), registration);
        let prefs = r#"{"brave":{"wallet":{"enabled":true},"rewards":{},"ai_chat":{}},"vivaldi":{"panels":{}},"opera":{"sidebar":{},"gx":{}}}"#;
        write(&data.join("Default/Preferences"), prefs);
        for leaf in [local.join("Default/Cache"), data.join("Default/Code Cache")] {
            write(&leaf.join("payload"), "cache");
            expected.push((id.to_string(), leaf));
        }
        let mut sentinels: Vec<PathBuf> = [
            "Login Data",
            "Network/Cookies",
            "Extensions/ext/manifest.json",
            "Bookmarks",
            "History",
            "Sessions/Session_1",
            "Local Storage/leveldb/0001",
            "IndexedDB/db/0001",
            "Service Worker/CacheStorage/offline",
            "GPUCache/metadata",
        ]
        .iter()
        .chain(product_files)
        .map(|name| data.join("Default").join(name))
        .collect();
        if split {
            sentinels.extend([
                local.join("Default/Code Cache/payload"),
                data.join("Default/Cache/payload"),
            ]);
        }
        for name in ["Profile 1", "Profile 2"] {
            write(&data.join(name).join("Preferences"), "{}");
            sentinels.extend([
                local.join(name).join("Cache/payload"),
                data.join(name).join("Code Cache/payload"),
            ]);
        }
        let portable = root.join("Standalone").join(relative);
        write(&portable.join("Local State"), registration);
        write(&portable.join("Default/Preferences"), prefs);
        sentinels.push(portable.join("Default/Cache/payload"));
        for path in sentinels {
            write(&path, "retained");
            retained.push(path);
        }
        retained.push(data.join("Default/Preferences"));
    }
    expected.sort();
    (expected, retained)
}
