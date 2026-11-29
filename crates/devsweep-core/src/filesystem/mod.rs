//! Shared filesystem identity, containment, reparse safety, and bounded sizing.

mod containment;
mod identity;
pub mod occupancy;
mod reparse;
mod sizing;

pub(crate) use containment::path_contains_path;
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
