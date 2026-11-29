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
    for ancestor in path.ancestors().filter(|path| !path.as_os_str().is_empty()) {
        let entry = inspect_entry_no_follow(ancestor, probe).map_err(|_| ())?;
        if entry.safety != PathSafety::Safe || (ancestor != path && !entry.is_dir) {
            return Err(());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Retain every name: deny deletion/rename; the leaf also denies writes.
            let file = OpenOptions::new()
                .read(true)
                .access_mode(if ancestor == path { 0x8000_0000 } else { 0 })
                .share_mode(1)
                .custom_flags(0x0020_0000 | 0x0200_0000)
                .open(ancestor)
                .map_err(|_| ())?;
            held.push(file);
        }
    }
    // Recheck after retaining every Windows name. A reparse introduced
    // between an earlier probe and its open must not become authority.
    for ancestor in path.ancestors().filter(|path| !path.as_os_str().is_empty()) {
        let entry = inspect_entry_no_follow(ancestor, probe).map_err(|_| ())?;
        if entry.safety != PathSafety::Safe || (ancestor != path && !entry.is_dir) {
            return Err(());
        }
    }
    let path = path.canonicalize().map_err(|_| ())?;
    Ok((path, held))
}
