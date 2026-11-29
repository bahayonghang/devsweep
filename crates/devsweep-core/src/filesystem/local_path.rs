//! Retain each physical path component before verifying or dispatching a host executable.
#[cfg(windows)]
use super::local_disk_root;
use super::{PathReparseProbe, PathSafety, inspect_entry_no_follow};
#[cfg(windows)]
use std::fs::OpenOptions;
use std::{
    fs::File,
    path::{Path, PathBuf},
};

/// Windows handles are returned in order from the drive root to the file.
pub(crate) fn hold_local_path(
    path: &Path,
    probe: &dyn PathReparseProbe,
) -> Result<(PathBuf, Vec<File>), ()> {
    if !path.is_absolute() {
        return Err(());
    }
    #[cfg(windows)]
    {
        let root = local_disk_root(path).ok_or(())?;
        // Reject UNC, device namespaces and mapped network drives before any
        // path/file probe. Only fixed local disks are command authority.
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) } != 3 {
            return Err(());
        }
    }
    #[cfg(windows)]
    let mut held = Vec::new();
    #[cfg(not(windows))]
    let held = Vec::new();
    let components: Vec<_> = path.ancestors().collect();
    for &ancestor in components.iter().rev() {
        let entry = inspect_entry_no_follow(ancestor, probe).map_err(|_| ())?;
        if entry.safety != PathSafety::Safe || (ancestor != path && !entry.is_dir) {
            return Err(());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            use windows_sys::Win32::{
                Foundation::GENERIC_READ,
                Storage::FileSystem::{
                    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
                    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
                    FILE_SHARE_READ,
                },
            };
            // A metadata-only directory open does not exclude a subsequent
            // DELETE open. Request directory data access to enforce sharing.
            let file = OpenOptions::new()
                .access_mode(if ancestor == path {
                    GENERIC_READ
                } else {
                    FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES
                })
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                .open(ancestor)
                .map_err(|_| ())?;
            let opened = file.metadata().map_err(|_| ())?;
            let expected_type = if ancestor == path {
                opened.is_file()
            } else {
                opened.is_dir()
            };
            if !expected_type || opened.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(());
            }
            held.push(file);
        }
    }
    // Keep every handle while confirming the complete path remains eligible.
    for ancestor in components.into_iter().rev() {
        let entry = inspect_entry_no_follow(ancestor, probe).map_err(|_| ())?;
        if entry.safety != PathSafety::Safe || (ancestor != path && !entry.is_dir) {
            return Err(());
        }
    }
    let path = path.canonicalize().map_err(|_| ())?;
    Ok((path, held))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::filesystem::ReparseProbeResult;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::{
        Foundation::ERROR_SHARING_VIOLATION,
        Storage::FileSystem::{DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT},
    };

    fn open_for_rename(path: &Path) -> std::io::Result<File> {
        OpenOptions::new()
            .access_mode(DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    }

    #[test]
    fn every_parent_is_already_pinned_when_its_child_is_inspected() {
        struct CheckParent(PathBuf);
        impl PathReparseProbe for CheckParent {
            fn probe(&self, child: &Path) -> ReparseProbeResult {
                if child != self.0 && child.starts_with(&self.0) {
                    let parent = child.parent().unwrap();
                    assert_eq!(
                        open_for_rename(parent).unwrap_err().raw_os_error(),
                        Some(ERROR_SHARING_VIOLATION as i32),
                        "parent was still replaceable while inspecting {child:?}"
                    );
                }
                ReparseProbeResult::NotReparsePoint
            }
        }
        let temp = crate::test_support::tempdir().unwrap();
        let dir = temp.path().join("package/bin");
        let leaf = dir.join("tool");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&leaf, b"verified fixture").unwrap();
        drop(open_for_rename(&dir).unwrap());
        let (_, held) = hold_local_path(&leaf, &CheckParent(temp.path().to_owned())).unwrap();
        assert_eq!(
            std::io::read_to_string(held.last().unwrap()).unwrap(),
            "verified fixture"
        );
        drop(held);
        drop(open_for_rename(&dir).unwrap());
    }

    #[test]
    fn a_file_observation_cannot_authorize_a_physical_directory_handle() {
        use crate::filesystem::InspectedEntry;
        struct ObservedFile(PathBuf);
        impl PathReparseProbe for ObservedFile {
            fn probe(&self, _: &Path) -> ReparseProbeResult {
                ReparseProbeResult::NotReparsePoint
            }
            fn inspect_entry(&self, path: &Path) -> Option<InspectedEntry> {
                (path == self.0).then_some(InspectedEntry {
                    is_file: true,
                    is_dir: false,
                    len: 16,
                    modified: None,
                    safety: PathSafety::Safe,
                })
            }
        }
        let dir = crate::test_support::tempdir().unwrap();
        assert!(hold_local_path(dir.path(), &ObservedFile(dir.path().to_owned())).is_err());
    }
}
