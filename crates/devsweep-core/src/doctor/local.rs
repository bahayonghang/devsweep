//! Check the kernel's mount table before inspecting paths. Remote and automounted
//! filesystems can contact a server even for a metadata query.
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

pub(super) struct LocalFiles {
    #[cfg(unix)]
    mounts: Vec<(PathBuf, bool)>,
}

impl LocalFiles {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(unix)]
            mounts: mount_table().unwrap_or_default(),
        }
    }

    pub(super) fn allows(&self, path: &Path) -> bool {
        #[cfg(windows)]
        {
            super::windows::local_disk(path)
        }
        #[cfg(unix)]
        {
            self.mounts
                .iter()
                .filter(|(root, _)| path.starts_with(root))
                .max_by_key(|(root, _)| root.as_os_str().len())
                .is_some_and(|(_, local)| *local)
        }
        #[cfg(not(any(windows, unix)))]
        {
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn mount_table() -> Option<Vec<(PathBuf, bool)>> {
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    mounts
        .lines()
        .map(|line| {
            let (mount, info) = line.split_once(" - ")?;
            let escaped = mount.split_ascii_whitespace().nth(4)?;
            let point = escaped
                .replace(r"\040", " ")
                .replace(r"\011", "\t")
                .replace(r"\012", "\n")
                .replace(r"\134", r"\");
            let fs = info.split_ascii_whitespace().next()?;
            let local = matches!(
                fs,
                "ext2"
                    | "ext3"
                    | "ext4"
                    | "xfs"
                    | "btrfs"
                    | "tmpfs"
                    | "ramfs"
                    | "overlay"
                    | "zfs"
                    | "f2fs"
                    | "vfat"
                    | "exfat"
                    | "ntfs"
                    | "ntfs3"
                    | "squashfs"
                    | "erofs"
            );
            Some((point.into(), local))
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn mount_table() -> Option<Vec<(PathBuf, bool)>> {
    use std::{
        ffi::{CStr, OsStr},
        mem::MaybeUninit,
        os::unix::ffi::OsStrExt,
        ptr,
    };
    // SAFETY: MNT_NOWAIT requests cached mount information. getfsstat initializes
    // at most the advertised number of entries. Reject a truncated or changing table.
    unsafe {
        let count = libc::getfsstat(ptr::null_mut(), 0, libc::MNT_NOWAIT);
        if !(1..=16384).contains(&count) {
            return None;
        }
        let mut rows = vec![MaybeUninit::<libc::statfs>::uninit(); count as usize + 1];
        let read = libc::getfsstat(
            rows.as_mut_ptr().cast(),
            size_of_val(rows.as_slice()).try_into().ok()?,
            libc::MNT_NOWAIT,
        );
        if read <= 0 || read > count {
            return None;
        }
        Some(
            rows[..read as usize]
                .iter()
                .map(|row| {
                    let row = row.assume_init_ref();
                    let path =
                        OsStr::from_bytes(CStr::from_ptr(row.f_mntonname.as_ptr()).to_bytes());
                    (
                        PathBuf::from(path),
                        row.f_flags & libc::MNT_LOCAL as u32 != 0,
                    )
                })
                .collect(),
        )
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn mount_table() -> Option<Vec<(PathBuf, bool)>> {
    None
}
