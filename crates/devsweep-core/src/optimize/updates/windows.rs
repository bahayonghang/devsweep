use super::UpdateEvidenceGap as Gap;
use std::{path::PathBuf, ptr};
use windows::{
    Win32::{
        Foundation::VARIANT_FALSE,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            UpdateAgent::{
                AutomaticUpdates, IAutomaticUpdates2, IUpdateSession, UpdateSession, orcSucceeded,
            },
            Variant::{VT_DATE, VariantClear},
        },
    },
    core::{BSTR, Error},
};
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WOW64_64KEY, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW,
};

impl From<Error> for Gap {
    fn from(error: Error) -> Self {
        if error.code().0 as u32 == 0x80070005 {
            Self::AccessDenied
        } else {
            Self::ReadFailed
        }
    }
}

pub(super) fn cached_count() -> Result<u32, Gap> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
    let mut buf = [0u16; 1024];
    // SAFETY: the OS writes at most buf.len() UTF-16 units.
    let n = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(Gap::ReadFailed);
    }
    let root = PathBuf::from(OsString::from_wide(&buf[..n]));
    verify_cache_file(&root.join("SoftwareDistribution/DataStore/DataStore.edb"))?;
    // SAFETY: apartment initialization and release occur on the same thread.
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // RPC_E_CHANGED_MODE means the caller already has a different COM apartment.
    if initialized.is_err() && initialized.0 as u32 != 0x80010106 {
        return Err(Error::from_hresult(initialized).into());
    }
    let count = query_cache();
    if initialized.is_ok() {
        // SAFETY: balance a successful CoInitializeEx, including S_FALSE.
        unsafe { CoUninitialize() };
    }
    count
}

fn verify_cache_file(path: &std::path::Path) -> Result<(), Gap> {
    use crate::filesystem::{PathSafety, SystemPathReparseProbe, inspect_entry_no_follow};
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_FIXED: u32 = 3;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(Gap::NoLocalData);
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return Err(Gap::NoLocalData);
    };
    let volume = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: use a NUL-terminated local drive root; reject mapped drives.
    if unsafe { GetDriveTypeW(volume.as_ptr()) } != DRIVE_FIXED {
        return Err(Gap::NoLocalData);
    }
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let entry =
            inspect_entry_no_follow(part, &SystemPathReparseProbe).map_err(|error| match error
                .kind()
            {
                std::io::ErrorKind::PermissionDenied => Gap::AccessDenied,
                std::io::ErrorKind::NotFound => Gap::NoLocalData,
                _ => Gap::ReadFailed,
            })?;
        if entry.safety != PathSafety::Safe {
            return Err(Gap::Incomplete);
        }
        if part == path && (!entry.is_file || entry.len == 0) {
            return Err(Gap::NoLocalData);
        }
    }
    Ok(())
}

fn query_cache() -> Result<u32, Gap> {
    // SAFETY: COM is initialized. Only documented local automation getters,
    // searcher options and an offline metadata search are used. Each interface
    // owns its reference until the end of this call.
    unsafe {
        let automatic: IAutomaticUpdates2 =
            CoCreateInstance(&AutomaticUpdates, None, CLSCTX_INPROC_SERVER)?;
        let mut last = automatic.Results()?.LastSearchSuccessDate()?;
        let known =
            last.Anonymous.Anonymous.vt == VT_DATE && last.Anonymous.Anonymous.Anonymous.date > 0.0;
        VariantClear(&mut last)?;
        if !known {
            return Err(Gap::NoLocalData);
        }
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
        let searcher = session.CreateUpdateSearcher()?;
        searcher.SetOnline(VARIANT_FALSE)?;
        searcher.SetCanAutomaticallyUpgradeService(VARIANT_FALSE)?;
        let result = searcher.Search(&BSTR::from("IsInstalled=0 and IsHidden=0"))?;
        complete_count(
            result.ResultCode()? == orcSucceeded,
            result.Warnings()?.Count()?,
            result.Updates()?.Count()?,
        )
    }
}

pub(super) fn reboot_indicators() -> [Result<bool, Gap>; 3] {
    [
        registry_marker(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
            None,
        ),
        registry_marker(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
            None,
        ),
        registry_marker(
            r"SYSTEM\CurrentControlSet\Control\Session Manager",
            Some("PendingFileRenameOperations"),
        ),
    ]
}

fn registry_marker(path: &str, value: Option<&str>) -> Result<bool, Gap> {
    let encode = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let mut key = ptr::null_mut();
    // SAFETY: local hive, read-only flags, live NUL-terminated key and out pointer.
    let open = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            encode(path).as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if open != 0 {
        return marker_status(open);
    }
    let result = if let Some(value) = value {
        pending_renames(key, &encode(value))
    } else {
        Ok(true)
    };
    // SAFETY: this function owns the successful open above.
    unsafe { RegCloseKey(key) };
    result
}

fn pending_renames(
    key: windows_sys::Win32::System::Registry::HKEY,
    name: &[u16],
) -> Result<bool, Gap> {
    use windows_sys::Win32::System::Registry::REG_MULTI_SZ;
    let mut size = 0;
    let mut ty = 0;
    // SAFETY: the caller holds an open read-only key. Query size and type first.
    let code = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            ptr::null(),
            &mut ty,
            ptr::null_mut(),
            &mut size,
        )
    };
    if code != 0 {
        return marker_status(code);
    }
    if ty != REG_MULTI_SZ || !(2..=1024 * 1024).contains(&size) || !size.is_multiple_of(2) {
        return Err(Gap::Incomplete);
    }
    let mut words = vec![0u16; size as usize / 2];
    // SAFETY: the buffer is aligned for UTF-16 and has the advertised byte capacity.
    let code = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            ptr::null(),
            &mut ty,
            words.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if code != 0 || ty != REG_MULTI_SZ || !size.is_multiple_of(2) {
        return Err(if code == 5 {
            Gap::AccessDenied
        } else {
            Gap::Incomplete
        });
    }
    words.truncate(size as usize / 2);
    if words.last() != Some(&0) {
        return Err(Gap::Incomplete);
    }
    if words.iter().all(|word| *word == 0) {
        return Ok(false);
    }
    // A pending move/delete must name a source and a NUL-terminated destination.
    // An empty destination is a valid deletion at restart.
    let source_end = words.iter().position(|w| *w == 0).ok_or(Gap::Incomplete)?;
    if source_end == 0 || !words[source_end + 1..].contains(&0) {
        return Err(Gap::Incomplete);
    }
    Ok(true)
}

fn marker_status(status: u32) -> Result<bool, Gap> {
    match status {
        0 => Ok(true),
        2 | 3 => Ok(false),
        5 => Err(Gap::AccessDenied),
        _ => Err(Gap::ReadFailed),
    }
}

fn complete_count(success: bool, warnings: i32, count: i32) -> Result<u32, Gap> {
    if !success || warnings != 0 {
        return Err(Gap::Incomplete);
    }
    u32::try_from(count).map_err(|_| Gap::Incomplete)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_count_needs_complete_evidence_even_for_zero() {
        assert_eq!(complete_count(true, 0, 0), Ok(0));
        assert_eq!(complete_count(true, 0, 7), Ok(7));
        assert_eq!(complete_count(false, 0, 0), Err(Gap::Incomplete));
        assert_eq!(complete_count(true, 1, 0), Err(Gap::Incomplete));
        assert_eq!(complete_count(true, 0, -1), Err(Gap::Incomplete));
        let tmp = crate::test_support::tempdir().unwrap();
        let db = tmp.path().join("cache.edb");
        assert_eq!(verify_cache_file(&db), Err(Gap::NoLocalData));
        std::fs::write(&db, []).unwrap();
        assert_eq!(verify_cache_file(&db), Err(Gap::NoLocalData));
        std::fs::write(&db, b"cached metadata fixture").unwrap();
        assert_eq!(verify_cache_file(&db), Ok(()));
        assert_eq!(marker_status(2), Ok(false));
        assert_eq!(marker_status(5), Err(Gap::AccessDenied));
        assert_eq!(marker_status(32), Err(Gap::ReadFailed));
    }
}
