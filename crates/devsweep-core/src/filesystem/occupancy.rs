//! Read-only file occupancy. Each result belongs to the exact path supplied.
//! Windows checks a regular file identity before and after its owner queries.
//! A PID seen only by the file-handle query has no verified creation time or
//! display name and yields `OwnerIdentityUnverified`. Other platforms report
//! `UnsupportedPlatform` for every path.

use std::{
    path::Path,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileOwner {
    pub pid: u32,
    /// Windows FILETIME, in 100 ns ticks since 1601-01-01 UTC.
    pub creation_time_filetime: u64,
    /// Restart Manager's application display name.
    pub name: String,
}

/// Stable reasons why a path has no complete observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownReason {
    UnsupportedPlatform,
    QueryFailed,
    FinalListFailed,
    IncompleteList,
    IncompletePidList,
    OwnerIdentityUnverified,
    PathLimit,
    TimeLimit,
    IdentityChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOccupancy {
    Idle,
    Occupied(Vec<FileOwner>),
    Unknown {
        reason: UnknownReason,
        /// Complete individual owner identities reported before the list became uncertain.
        observed_owners: Vec<FileOwner>,
    },
}

impl FileOccupancy {
    fn unknown(reason: UnknownReason) -> Self {
        Self::Unknown {
            reason,
            observed_owners: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OccupancyBudget {
    pub max_paths: usize,
    pub max_duration: Duration,
}

impl Default for OccupancyBudget {
    fn default() -> Self {
        Self {
            max_paths: 256,
            max_duration: Duration::from_secs(5),
        }
    }
}

/// Observes each input in order, including duplicates and unexamined paths.
/// The wall-clock budget starts here. A synchronous OS query may return late.
/// Its result is then unknown and remaining paths receive no more OS queries.
pub fn query_file_occupancy<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    budget: OccupancyBudget,
) -> impl Iterator<Item = (&'a Path, FileOccupancy)> {
    let start = Instant::now();
    paths
        .into_iter()
        .enumerate()
        .map(move |(index, path)| (path, query_one(path, index, start, budget)))
}

#[cfg(not(windows))]
fn query_one(_: &Path, _: usize, _: Instant, _: OccupancyBudget) -> FileOccupancy {
    FileOccupancy::unknown(UnknownReason::UnsupportedPlatform)
}

#[cfg(windows)]
fn query_one(path: &Path, index: usize, start: Instant, budget: OccupancyBudget) -> FileOccupancy {
    if index >= budget.max_paths {
        return FileOccupancy::unknown(UnknownReason::PathLimit);
    }
    if start.elapsed() >= budget.max_duration {
        return FileOccupancy::unknown(UnknownReason::TimeLimit);
    }
    let result = std::path::absolute(path)
        .map_err(|_| UnknownReason::QueryFailed)
        .and_then(|absolute| query_bound_path(&absolute, native::owners));
    if start.elapsed() >= budget.max_duration {
        return FileOccupancy::unknown(UnknownReason::TimeLimit);
    }
    result.unwrap_or_else(FileOccupancy::unknown)
}

#[cfg(windows)]
fn query_bound_path(
    path: &Path,
    owners: impl FnOnce(&Path, &super::PathIdentity) -> Result<FileOccupancy, UnknownReason>,
) -> Result<FileOccupancy, UnknownReason> {
    use super::{
        PathSafety, SystemPathReparseProbe, capture_path_identity, inspect_entry_no_follow,
    };
    let identity = || {
        let entry = inspect_entry_no_follow(path, &SystemPathReparseProbe).ok()?;
        if !entry.is_file || entry.safety != PathSafety::Safe {
            return None;
        }
        capture_path_identity(path).ok()
    };
    let before = identity().ok_or(UnknownReason::QueryFailed)?;
    let list = owners(path, &before)?;
    if identity().as_ref() != Some(&before) {
        return Err(UnknownReason::IdentityChanged);
    }
    Ok(list)
}

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub(crate) mod tree;

/// A non-executable project observation. One verified holder proves the target busy.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectOccupancyRefusal {
    Busy { owner: FileOwner },
    OwnershipUnknown { reason: UnknownReason },
}

impl ProjectOccupancyRefusal {
    pub fn status(&self) -> crate::model::ScanCoverageStatus {
        match self {
            Self::Busy { .. } => crate::model::ScanCoverageStatus::Busy,
            Self::OwnershipUnknown { .. } => crate::model::ScanCoverageStatus::OwnershipUnknown,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Busy { .. } => "project_artifact_busy",
            Self::OwnershipUnknown { .. } => "project_occupancy_unknown",
        }
    }
}
