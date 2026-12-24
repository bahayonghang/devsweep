//! Complete, bounded observation of one Windows directory offered as a trash target.

use super::{
    FileOccupancy, OccupancyBudget, ProjectOccupancyRefusal, UnknownReason, query_file_occupancy,
};
use crate::{
    filesystem::{PathSafety, SystemPathReparseProbe, inspect_entry_no_follow},
    process::{CancelObserver, NoopCancelObserver},
};
use std::{
    fs, io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Instant,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

// Directory data access makes Windows enforce the omitted delete share while
// descendants are inspected. A metadata-only open does not exclude renames.
fn open_directory(path: &Path) -> io::Result<fs::File> {
    let handle = fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = handle.metadata()?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(handle)
}

pub(crate) fn require_idle(path: &Path) -> Result<(), ProjectOccupancyRefusal> {
    inspect_tree(path, OccupancyBudget::default(), &NoopCancelObserver)
}

pub(crate) fn inspect_tree(
    path: &Path,
    budget: OccupancyBudget,
    cancel: &dyn CancelObserver,
) -> Result<(), ProjectOccupancyRefusal> {
    let start = Instant::now();
    let unknown = |reason| ProjectOccupancyRefusal::OwnershipUnknown { reason };
    let check_budget = || {
        if cancel.is_cancel_requested() {
            return Err(unknown(UnknownReason::IncompleteList));
        }
        if start.elapsed() >= budget.max_duration {
            return Err(unknown(UnknownReason::TimeLimit));
        }
        Ok(())
    };
    // A rule such as .next/cache has an intermediate component outside the
    // reviewed tree. Pin ancestors in root-to-leaf order before using the path.
    let ancestors: Vec<_> = path
        .ancestors()
        .skip(1)
        .take(budget.max_paths.saturating_add(1))
        .collect();
    if ancestors.len() > budget.max_paths {
        return Err(unknown(UnknownReason::PathLimit));
    }
    let mut ancestor_handles = Vec::with_capacity(ancestors.len());
    for dir in ancestors.into_iter().rev() {
        check_budget()?;
        ancestor_handles
            .push(open_directory(dir).map_err(|_| unknown(UnknownReason::QueryFailed))?);
    }
    let mut visited = 0;
    let mut incomplete = None;
    let mut directories = Vec::new();
    let mut pending = Vec::new();
    let mut next = Some(path.to_owned());
    loop {
        check_budget()?;
        let path = match next.take() {
            Some(path) => path,
            None => match pending.last_mut().map(Iterator::next) {
                Some(Some(Ok(entry))) => fs::DirEntry::path(&entry),
                Some(Some(Err(_))) => {
                    // The iterator may keep failing without advancing.
                    incomplete = Some(UnknownReason::QueryFailed);
                    pending.pop();
                    continue;
                }
                Some(None) => {
                    pending.pop();
                    continue;
                }
                None => break,
            },
        };
        visited += 1;
        if visited > budget.max_paths {
            return Err(unknown(UnknownReason::PathLimit));
        }
        let Ok(entry) = inspect_entry_no_follow(&path, &SystemPathReparseProbe) else {
            incomplete = Some(UnknownReason::QueryFailed);
            continue;
        };
        if entry.safety != PathSafety::Safe {
            incomplete = Some(UnknownReason::QueryFailed);
        } else if entry.is_dir {
            let listing = open_directory(&path).and_then(|handle| {
                let modified = handle.metadata()?.modified()?;
                directories.push((handle, modified));
                fs::read_dir(&path)
            });
            match listing {
                Ok(entries) => pending.push(entries),
                Err(_) => incomplete = Some(UnknownReason::QueryFailed),
            }
        } else if entry.is_file && visited != 1 {
            let remaining = OccupancyBudget {
                max_paths: 1,
                max_duration: budget.max_duration.saturating_sub(start.elapsed()),
            };
            let (_, fact) = query_file_occupancy([path.as_path()], remaining)
                .next()
                .expect("one file");
            let owners = match fact {
                FileOccupancy::Idle => continue,
                FileOccupancy::Occupied(owners) => {
                    incomplete = Some(UnknownReason::IncompleteList);
                    owners
                }
                FileOccupancy::Unknown {
                    reason,
                    observed_owners,
                } => {
                    incomplete = Some(reason);
                    observed_owners
                }
            };
            if let Some(owner) = owners.into_iter().next() {
                return Err(ProjectOccupancyRefusal::Busy { owner });
            }
        } else {
            incomplete = Some(UnknownReason::QueryFailed);
        }
    }
    for (dir, modified) in directories {
        check_budget()?;
        if dir.metadata().and_then(|m| m.modified()).ok() != Some(modified) {
            incomplete = Some(UnknownReason::IdentityChanged);
        }
    }
    check_budget()?;
    incomplete.map_or(Ok(()), |reason| Err(unknown(reason)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_directory_denies_rename_access_until_the_walk_releases_it() {
        use windows_sys::Win32::{
            Foundation::ERROR_SHARING_VIOLATION, Storage::FileSystem::DELETE,
        };
        let fixture = crate::test_support::tempdir().unwrap();
        let dir = fixture.path().join("artifact");
        fs::create_dir(&dir).unwrap();
        let open_for_rename = || {
            fs::OpenOptions::new()
                .access_mode(DELETE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&dir)
        };
        drop(open_for_rename().unwrap());
        let guard = open_directory(&dir).unwrap();
        assert_eq!(
            open_for_rename().unwrap_err().raw_os_error(),
            Some(ERROR_SHARING_VIOLATION as i32)
        );
        drop(guard);
        drop(open_for_rename().unwrap());
        fs::rename(&dir, fixture.path().join("released")).unwrap();
    }

    #[test]
    fn elapsed_directory_budget_never_proves_an_empty_directory_idle() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            inspect_tree(
                root.path(),
                OccupancyBudget {
                    max_paths: 256,
                    max_duration: std::time::Duration::ZERO
                },
                &NoopCancelObserver,
            ),
            Err(ProjectOccupancyRefusal::OwnershipUnknown {
                reason: UnknownReason::TimeLimit
            })
        );
    }
}
