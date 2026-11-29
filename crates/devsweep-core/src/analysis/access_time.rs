//! A timestamp alone cannot establish that Windows records file access.
use std::path::Path;

/// Whole days since the last recorded access. A missing or future timestamp is unknown.
pub fn unused_days(last_accessed_ms: Option<u64>, now: std::time::SystemTime) -> Option<u64> {
    let elapsed = now.duration_since(std::time::UNIX_EPOCH).ok()?;
    let current = u64::try_from(elapsed.as_millis()).ok()?;
    Some(current.checked_sub(last_accessed_ms?)? / 86_400_000)
}

#[cfg(windows)]
pub(super) fn recording_volume(path: &Path) -> Option<String> {
    use std::{
        os::windows::ffi::OsStrExt,
        path::{Component, Prefix},
        ptr,
    };
    use windows_sys::Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW},
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW},
    };

    let path = std::path::absolute(path).ok()?;
    if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return None;
    }
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut mount = vec![0u16; 32_768];
    if unsafe { GetVolumePathNameW(path.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) } == 0
        || unsafe { GetDriveTypeW(mount.as_ptr()) } != 3
    {
        return None;
    }
    let mut name = [0u16; 32];
    let mut serial = 0u32;
    if unsafe {
        GetVolumeInformationW(
            mount.as_ptr(),
            ptr::null_mut(),
            0,
            &mut serial,
            ptr::null_mut(),
            ptr::null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    } == 0
    {
        return None;
    }
    let end = name.iter().position(|unit| *unit == 0)?;
    let filesystem = String::from_utf16(&name[..end]).ok()?;
    let key: Vec<u16> = r"SYSTEM\CurrentControlSet\Control\FileSystem"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let field: Vec<u16> = "NtfsDisableLastAccessUpdate"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut flags = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            field.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&mut flags as *mut u32).cast(),
            &mut bytes,
        )
    };
    let policy = (result == 0 && bytes == 4).then_some(flags);
    records_access(&filesystem, policy).then(|| format!("{serial:x}"))
}

#[cfg(not(windows))]
pub(super) fn recording_volume(_: &Path) -> Option<String> {
    None
}

#[cfg(any(windows, test))]
fn records_access(filesystem: &str, policy: Option<u32>) -> bool {
    // MS-FSA §2.1.1.3: after system-managed policy evaluation NTFS sets the
    // disabled bit in the initialized flags. An uninitialized policy is ambiguous.
    filesystem.eq_ignore_ascii_case("NTFS") && matches!(policy, Some(0 | 0x8000_0000 | 0x8000_0002))
}

#[cfg(test)]
mod tests {
    use super::records_access;

    #[test]
    fn volume_and_policy_must_both_prove_that_access_is_recorded() {
        for policy in [0, 0x8000_0000, 0x8000_0002] {
            assert!(records_access("NTFS", Some(policy)));
            assert!(!records_access("ReFS", Some(policy)));
        }
        for policy in [None, Some(1), Some(2), Some(0x8000_0003), Some(4)] {
            assert!(!records_access("NTFS", policy));
        }
    }
}
