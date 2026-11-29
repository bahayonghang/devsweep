use std::{
    fs, io,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::ERROR_NO_TOKEN,
    Security::{
        AccessCheck, DACL_SECURITY_INFORMATION, DuplicateToken, GENERIC_MAPPING,
        GROUP_SECURITY_INFORMATION, GetFileSecurityW, OWNER_SECURITY_INFORMATION,
        SecurityImpersonation, TOKEN_DUPLICATE, TOKEN_QUERY,
    },
    Storage::FileSystem::*,
    System::{
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        Threading::{GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken},
    },
};

pub(super) fn local_disk(path: &Path) -> bool {
    let Some(root) = crate::filesystem::local_disk_root(path) else {
        return false;
    };
    // SAFETY: root is an absolute, NUL-terminated drive root.
    unsafe { GetDriveTypeW(root.as_ptr()) == 3 }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn effective_token() -> Option<OwnedHandle> {
    let mut handle = ptr::null_mut();
    // SAFETY: the current thread and process pseudo-handles need no close. Successful
    // open/duplicate calls return owned handles. No impersonation is installed.
    unsafe {
        if OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut handle) != 0 {
            return Some(OwnedHandle::from_raw_handle(handle));
        }
        if io::Error::last_os_error().raw_os_error() != Some(ERROR_NO_TOKEN as i32)
            || OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut handle,
            ) == 0
        {
            return None;
        }
        let process_token = OwnedHandle::from_raw_handle(handle);
        if DuplicateToken(
            process_token.as_raw_handle(),
            SecurityImpersonation,
            &mut handle,
        ) == 0
        {
            return None;
        }
        Some(OwnedHandle::from_raw_handle(handle))
    }
}

pub(super) fn audit_permission(path: &Path, directory: bool) -> Option<bool> {
    if !directory && fs::metadata(path).ok()?.permissions().readonly() {
        return Some(false);
    }
    let name = wide(path);
    let info = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut bytes = 0;
    // SAFETY: query the required size first and then read the self-relative descriptor into
    // aligned owned storage. AccessCheck tests the token against the descriptor in memory.
    unsafe {
        GetFileSecurityW(name.as_ptr(), info, ptr::null_mut(), 0, &mut bytes);
        if !(1..=1024 * 1024).contains(&bytes) {
            return None;
        }
        let mut descriptor = vec![0u32; (bytes as usize).div_ceil(4)];
        let descriptor_ptr = descriptor.as_mut_ptr().cast();
        if GetFileSecurityW(name.as_ptr(), info, descriptor_ptr, bytes, &mut bytes) == 0 {
            return None;
        }
        let token = effective_token()?;
        let mapping = GENERIC_MAPPING {
            GenericRead: FILE_GENERIC_READ,
            GenericWrite: FILE_GENERIC_WRITE,
            GenericExecute: FILE_GENERIC_EXECUTE,
            GenericAll: FILE_ALL_ACCESS,
        };
        let mut privileges = [0u32; 256];
        let mut length = size_of_val(&privileges) as u32;
        let mut granted = 0;
        let mut allowed = 0;
        let right = if directory {
            FILE_ADD_FILE
        } else {
            FILE_APPEND_DATA
        };
        (AccessCheck(
            descriptor_ptr,
            token.as_raw_handle(),
            right,
            &mapping,
            privileges.as_mut_ptr().cast(),
            &mut length,
            &mut granted,
            &mut allowed,
        ) != 0)
            .then_some(allowed != 0)
    }
}

/// Read the neutral fixed file-version resource as data. No PATH executable is loaded or run.
pub(super) fn file_version(path: &Path) -> Option<String> {
    if !path.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    let name = wide(path);
    let mut handle = 0;
    // SAFETY: the Windows version APIs use the owned path and bounded buffer below.
    // VerQueryValue returns a pointer into that buffer, valid until the vector drops.
    unsafe {
        let len = GetFileVersionInfoSizeExW(FILE_VER_GET_NEUTRAL, name.as_ptr(), &mut handle);
        if !(1..=1024 * 1024).contains(&len) {
            return None;
        }
        let mut data = vec![0u32; (len as usize).div_ceil(4)];
        if GetFileVersionInfoExW(
            FILE_VER_GET_NEUTRAL,
            name.as_ptr(),
            0,
            len,
            data.as_mut_ptr().cast(),
        ) == 0
        {
            return None;
        }
        let mut block = ptr::null_mut();
        let mut size = 0;
        if VerQueryValueW(
            data.as_ptr().cast(),
            [92u16, 0].as_ptr(),
            &mut block,
            &mut size,
        ) == 0
            || block.is_null()
            || size < size_of::<VS_FIXEDFILEINFO>() as u32
        {
            return None;
        }
        let version = ptr::read_unaligned(block.cast::<VS_FIXEDFILEINFO>());
        if version.dwSignature != VS_FFI_SIGNATURE as u32 {
            return None;
        }
        let (ms, ls) = (version.dwFileVersionMS, version.dwFileVersionLS);
        Some(format!(
            "{}.{}.{}.{}",
            ms >> 16,
            ms & 0xffff,
            ls >> 16,
            ls & 0xffff
        ))
    }
}

pub(super) fn restart_manager_available() -> bool {
    let dll = wide(Path::new("rstrtmgr.dll"));
    // SAFETY: DevSweep already imports this system DLL. Inspect its exports without
    // creating a session, registering resources or changing Restart Manager state.
    unsafe {
        let module = GetModuleHandleW(dll.as_ptr());
        !module.is_null()
            && [
                c"RmStartSession",
                c"RmRegisterResources",
                c"RmGetList",
                c"RmEndSession",
            ]
            .iter()
            .all(|name| GetProcAddress(module, name.as_ptr().cast()).is_some())
    }
}
