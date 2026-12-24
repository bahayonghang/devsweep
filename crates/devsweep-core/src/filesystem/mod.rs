//! Shared filesystem identity, containment, reparse safety, and bounded sizing.

mod containment;
mod identity;
mod local_path;
pub(crate) use local_path::hold_local_path;
pub mod occupancy;
mod reparse;
mod sizing;
#[cfg(windows)]
pub(crate) mod windows_version;

pub(crate) use containment::path_contains_path;
pub use identity::project_root_key;
pub(crate) use identity::{PathIdentity, capture_path_identity};
pub(crate) use identity::{
    normalize_absolute_path, normalize_path_for_compare, path_is_within, paths_equal,
};
#[cfg(test)]
pub(crate) use reparse::ReparseProbeResult;
#[cfg(all(test, windows))]
pub(crate) use reparse::is_unsafe_link;
pub(crate) use reparse::{
    InspectedEntry, PathReparseProbe, PathSafety, SystemPathReparseProbe, inspect_entry_no_follow,
    inspect_path_no_follow,
};
pub(crate) use sizing::estimate_tree_with_budget_and_cancel_and_probe;
pub(crate) use sizing::{
    DEFAULT_SIZE_ENTRY_BUDGET, SizeEstimate, estimate_tree_with_budget_and_cancel,
    estimate_trees_with_budget_and_cancel,
};
#[cfg(windows)]
pub(crate) use sizing::{StreamedSizeEstimates, estimate_streamed_trees};

/// A new file checked against both transaction destinations and move sources.
pub struct ProposedFile {
    resolved: ComparedPath,
    via: Vec<std::path::PathBuf>,
}

struct ComparedPath(std::path::PathBuf);

impl ProposedFile {
    pub fn new(path: &std::path::Path) -> std::io::Result<Self> {
        // Win32 collapses ".." before traversal; Unix needs the directory to exist.
        let absolute = std::path::absolute(path)?;
        let mut output = Self {
            resolved: ComparedPath(normalize_path_for_compare(&absolute)),
            via: Vec::new(),
        };
        if let Some(parent) = absolute.parent() {
            let mut links_left = 64;
            output.record_detours(parent, &mut links_left)?;
        }
        Ok(output)
    }

    // Final create_new uses the original spelling. Retain the directories it
    // leaves through ".." or a link, including links inside another link target.
    fn record_detours(
        &mut self,
        mut path: &std::path::Path,
        links_left: &mut usize,
    ) -> std::io::Result<()> {
        while !self.resolved.0.starts_with(path) {
            let Some(parent) = path.parent() else {
                break;
            };
            if path.file_name().is_none() {
                self.via.push(normalize_path_for_compare(parent));
            } else if path.symlink_metadata()?.is_symlink() {
                // Bound expansion even if a link changes after the parent check.
                *links_left = links_left.checked_sub(1).ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "too many output links")
                })?;
                let directory = normalize_path_for_compare(parent);
                let target = directory.join(path.read_link()?);
                self.via.push(directory);
                self.record_detours(&target, links_left)?;
            }
            path = parent;
        }
        Ok(())
    }

    /// Moving the source would take the result path or one of its parents.
    pub(crate) fn is_within(&self, source: &std::path::Path) -> bool {
        let Ok(absolute) = std::path::absolute(source) else {
            return true;
        };
        let source = ComparedPath(normalize_path_for_compare(&absolute));
        std::iter::once(&self.resolved.0)
            .chain(&self.via)
            .any(|path| source.conflicts_on(path, std::env::consts::OS))
    }

    /// A destination may need this name for itself or as a directory.
    pub fn conflicts_with(&self, destination: &std::path::Path) -> bool {
        // Match new()'s Win32 resolution before canonicalization strips verbatim
        // prefixes. Only paths with possible trailing-dot/space aliases need it.
        #[cfg(windows)]
        if destination
            .iter()
            .any(|name| matches!(name.as_encoded_bytes().last(), Some(b'.' | b' ')))
        {
            let Ok(absolute) = std::path::absolute(destination) else {
                return true;
            };
            return self
                .resolved
                .conflicts_on(&normalize_path_for_compare(&absolute), "windows");
        }
        let destination = normalize_path_for_compare(destination);
        self.resolved
            .conflicts_on(&destination, std::env::consts::OS)
    }
}

impl ComparedPath {
    fn conflicts_on(&self, destination: &std::path::Path, os: &str) -> bool {
        // Missing components retain their spelling after canonicalization. Assume
        // default NTFS and APFS case rules without writing a probe on the volume.
        if !matches!(os, "windows" | "macos") {
            return destination.starts_with(&self.0);
        }
        let mut names = destination.iter();
        self.0.iter().all(|proposed| {
            names.next().is_some_and(|name| {
                if os == "macos" {
                    return Self::macos_name_eq(proposed, name);
                }
                #[cfg(windows)]
                {
                    Self::windows_name_eq(proposed, name)
                }
                #[cfg(not(windows))]
                {
                    proposed.eq_ignore_ascii_case(name)
                }
            })
        })
    }

    #[cfg(windows)]
    fn windows_name_eq(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn RtlUpcaseUnicodeChar(source: u16) -> u16;
        }

        if left.eq_ignore_ascii_case(right) {
            return true;
        }
        if left.is_ascii() && right.is_ascii() {
            return false;
        }
        // NTFS upcases individual UTF-16 units, not whole strings (ß is not SS).
        let upcase = |unit| {
            // SAFETY: the routine accepts any single UTF-16 code unit by value.
            unsafe { RtlUpcaseUnicodeChar(unit) }
        };
        left.encode_wide()
            .map(upcase)
            .eq(right.encode_wide().map(upcase))
    }

    fn macos_name_eq(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
        use unicode_normalization::UnicodeNormalization;

        fn folded(name: &str) -> impl Iterator<Item = char> {
            // Canonically equivalent spellings must enter case mapping in the
            // same order. Normalize again if a case mapping introduces marks.
            name.nfd()
                .flat_map(char::to_lowercase)
                .flat_map(char::to_uppercase)
                .nfd()
        }

        if left.eq_ignore_ascii_case(right) {
            return true;
        }
        match (left.to_str(), right.to_str()) {
            (Some(a), Some(b)) => folded(a).eq(folded(b)),
            _ => false,
        }
    }
}

#[cfg(windows)]
pub(crate) fn local_disk_root(path: &std::path::Path) -> Option<[u16; 4]> {
    use std::path::{Component, Prefix};
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) if letter.is_ascii_alphabetic() => {
                Some([u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0])
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod proposed_file_tests {
    use super::ComparedPath;
    #[cfg(windows)]
    use super::ProposedFile;
    use std::path::Path;

    #[cfg(windows)]
    #[test]
    fn windows_detects_missing_backup_and_restore_aliases_without_reserving_them() {
        let dir = crate::test_support::tempdir().expect("isolated output directory");
        let root = dir.path();
        let report = ProposedFile::new(&root.join("RÉSUMÉ.JSON")).expect("result path");
        assert!(report.conflicts_with(&root.join("résumé.json")));
        assert!(!report.conflicts_with(&root.join("resume.json")));
        assert!(!report.conflicts_with(&root.join("résumé.json.bak")));

        let restore = ProposedFile::new(&root.join("regen-É")).expect("result path");
        assert!(restore.conflicts_with(&root.join("regen-é")));
        assert!(restore.conflicts_with(&root.join("regen-é/session.json")));
        assert!(!restore.conflicts_with(&root.join("regen-é-old/session.json")));
        assert!(root.read_dir().expect("list outputs").next().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_respects_win32_trailing_dot_aliases_but_not_verbatim_names() {
        let dir = crate::test_support::tempdir().expect("isolated output directory");
        let root = dir.path();
        let report = ProposedFile::new(&root.join("regen-É")).expect("result path");
        assert!(report.conflicts_with(&root.join("regen-é. ")));
        assert!(report.conflicts_with(&root.join("regen-é./session.json")));
        assert!(!report.conflicts_with(&root.join("regen-é.bak/session.json")));

        let alias = ProposedFile::new(&root.join("regen-É. ")).expect("Win32 result path");
        assert!(alias.conflicts_with(&root.join("regen-é")));
        let verbatim = root.canonicalize().expect("verbatim directory");
        assert!(!report.conflicts_with(&verbatim.join("regen-é.")));
        let distinct = ProposedFile::new(&root.join("STRASSE")).expect("result path");
        assert!(!distinct.conflicts_with(&root.join("straße")));
    }

    #[test]
    fn macos_compares_non_ascii_missing_names_without_confusing_siblings() {
        let report = ComparedPath("sessions/RÉSUMÉ.json".into());
        let reserved = Path::new("sessions/résumé.json");
        assert!(report.conflicts_on(reserved, "macos"));
        assert!(!report.conflicts_on(Path::new("sessions/resume.json"), "macos"));
        assert!(!report.conflicts_on(reserved, "linux"));
    }

    #[test]
    fn canonical_unicode_aliases_conflict_only_on_macos() {
        let output = ComparedPath("session/cafe\u{301}.json".into());
        let backup = Path::new("session/café.json");
        assert!(output.conflicts_on(backup, "macos"));
        assert!(output.conflicts_on(Path::new("session/CAFÉ.json/manifest"), "macos"));
        assert!(!output.conflicts_on(Path::new("session/cafe.json"), "macos"));
        assert!(!output.conflicts_on(Path::new("session/café.json.bak"), "macos"));
        assert!(!output.conflicts_on(backup, "windows"));
        assert!(!output.conflicts_on(backup, "linux"));
    }

    #[test]
    fn missing_protection_store_and_directories_respect_platform_case() {
        let store = Path::new("devsweep/protected-paths.json");
        let alias = ComparedPath("devsweep/PROTECTED-PATHS.JSON".into());
        let directory = ComparedPath("DevSweep".into());
        let sibling = ComparedPath("devsweep/protected-paths".into());
        for os in ["macos", "windows", "linux"] {
            assert!(ComparedPath(store.into()).conflicts_on(store, os));
            assert!(!sibling.conflicts_on(store, os));
            assert_eq!(alias.conflicts_on(store, os), os != "linux", "{os}");
            assert_eq!(directory.conflicts_on(store, os), os != "linux", "{os}");
        }
    }
}
