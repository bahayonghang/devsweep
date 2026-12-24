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

/// A new file checked against the paths a transaction may create. Resolving the
/// existing parent handles aliases without having to reserve the file first.
pub struct ProposedFile(std::path::PathBuf);

impl ProposedFile {
    pub fn new(path: &std::path::Path) -> std::io::Result<Self> {
        let absolute = std::path::absolute(path)?;
        Ok(Self(normalize_path_for_compare(&absolute)))
    }

    /// A destination may need this name for itself or as a directory.
    pub fn conflicts_with(&self, destination: &std::path::Path) -> bool {
        let destination = normalize_path_for_compare(destination);
        self.conflicts_on(&destination, std::env::consts::OS)
    }

    fn conflicts_on(&self, destination: &std::path::Path, os: &str) -> bool {
        // Missing components retain their spelling after canonicalization. Assume
        // default case-insensitive APFS rather than writing a probe on the volume.
        match os {
            "windows" => destination
                .ancestors()
                .any(|path| path.as_os_str().eq_ignore_ascii_case(self.0.as_os_str())),
            "macos" => {
                let mut names = destination.iter();
                self.0.iter().all(|proposed| {
                    names
                        .next()
                        .is_some_and(|name| Self::macos_name_eq(proposed, name))
                })
            }
            _ => destination.starts_with(&self.0),
        }
    }

    fn macos_name_eq(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
        fn folded(name: &str) -> impl Iterator<Item = char> {
            name.chars()
                .flat_map(char::to_lowercase)
                .flat_map(char::to_uppercase)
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
    use super::ProposedFile;
    use std::path::Path;

    #[test]
    fn macos_compares_non_ascii_missing_names_without_confusing_siblings() {
        let report = ProposedFile("sessions/RÉSUMÉ.json".into());
        let reserved = Path::new("sessions/résumé.json");
        assert!(report.conflicts_on(reserved, "macos"));
        assert!(!report.conflicts_on(Path::new("sessions/resume.json"), "macos"));
        assert!(!report.conflicts_on(reserved, "linux"));
    }

    #[test]
    fn missing_protection_store_and_directories_respect_platform_case() {
        let store = Path::new("devsweep/protected-paths.json");
        let alias = ProposedFile("devsweep/PROTECTED-PATHS.JSON".into());
        let directory = ProposedFile("DevSweep".into());
        let sibling = ProposedFile("devsweep/protected-paths".into());
        for os in ["macos", "windows", "linux"] {
            assert!(ProposedFile(store.into()).conflicts_on(store, os));
            assert!(!sibling.conflicts_on(store, os));
            assert_eq!(alias.conflicts_on(store, os), os != "linux", "{os}");
            assert_eq!(directory.conflicts_on(store, os), os != "linux", "{os}");
        }
    }
}
