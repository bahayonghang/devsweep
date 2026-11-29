use std::{fs, path::{Path, PathBuf}};

pub(super) const RULE: &str = "windows.jetbrains.ide_cache";

/// Shared inputs for the real CLI, native Session, and recording executor.
pub(super) fn plant(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut caches = Vec::new();
    let mut kept = Vec::new();
    let write = |path: &Path, data: &str| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    for product in ["IntelliJIdea2025.2", "PyCharmCE2024.3"] {
        let system = root.join("Local/JetBrains").join(product);
        for leaf in ["caches", "index"] {
            let path = system.join(leaf);
            write(&path.join("data.bin"), "cache");
            caches.push(path);
        }
        for leaf in ["LocalHistory/changes", "options/settings.xml", "plugins/user.jar", "log/idea.log", "other/user.txt"] {
            let path = system.join(leaf);
            write(&path, leaf);
            kept.push(path);
        }
        for leaf in ["options/editor.xml", "plugins/installed.jar"] {
            let path = root.join("Roaming/JetBrains").join(product).join(leaf);
            write(&path, leaf);
            kept.push(path);
        }
    }
    for relative in ["Other2025.2/caches/data", "IntelliJIdea2025.2.old/index/data", "Toolbox/apps/Rider2025.2/caches/data", "PyCharmCE2024.3/nested/index/data"] {
        let path = root.join("Local/JetBrains").join(relative);
        write(&path, relative);
        kept.push(path);
    }
    (caches, kept)
}
