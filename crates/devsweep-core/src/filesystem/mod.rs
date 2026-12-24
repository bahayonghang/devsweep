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
        #[cfg(windows)]
        {
            let proposed = self.0.as_os_str();
            destination
                .ancestors()
                .any(|path| path.as_os_str().eq_ignore_ascii_case(proposed))
        }
        #[cfg(not(windows))]
        {
            destination.starts_with(&self.0)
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
