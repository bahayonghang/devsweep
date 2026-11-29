//! Verify the registered native executable while its physical path is guarded.
use super::*;
use crate::software::{
    RegistryView, SoftwareInstalledState as State, arp::native_registry::*,
    file_authority::BoundFile,
};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Security::{Cryptography::*, WinTrust::*},
    Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
};

pub(in crate::software) fn bound_client() -> Result<BoundFile, Reason> {
    let mut registered = None;
    for view in [RegistryView::Registry32, RegistryView::Registry64] {
        let Some(key) = RegKey::open(
            predefined_hive(RegistryHive::CurrentUser),
            r"Software\Valve\Steam",
            view,
        )
        .map_err(|_| Reason::SteamClientUnverified)?
        else {
            continue;
        };
        let Some(value) = key
            .string("SteamExe")
            .map_err(|_| Reason::SteamClientUnverified)?
        else {
            continue;
        };
        let path = PathBuf::from(value);
        if registered.as_ref().is_some_and(|old| old != &path) {
            return Err(Reason::SteamClientUnverified);
        }
        registered = Some(path);
    }
    let path = registered.ok_or(Reason::SteamClientUnregistered)?;
    let file = BoundFile::open(&path).map_err(|_| Reason::SteamClientUnverified)?;
    if !is_steam_client(&file.path) {
        return Err(Reason::SteamClientUnverified);
    }
    Ok(file)
}

fn is_steam_client(path: &Path) -> bool {
    if !path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("steam.exe"))
    {
        return false;
    }
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    trusted_valve_signature(&wide)
        && original_filename(&wide).is_some_and(|n| n.eq_ignore_ascii_case("steam.exe"))
}

fn trusted_valve_signature(path: &[u16]) -> bool {
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL
            | WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT
            | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: file path and both structures remain live through verify and close.
    let status = unsafe { WinVerifyTrustEx(ptr::null_mut(), &mut policy, &mut trust) };
    let valid = status == 0 && valve_signer(trust.hWVTStateData);
    trust.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrustEx(ptr::null_mut(), &mut policy, &mut trust) };
    valid
}

fn valve_signer(state: windows_sys::Win32::Foundation::HANDLE) -> bool {
    // SAFETY: the Authenticode state is retained by our caller until return;
    // select the verified primary signer, never the timestamp countersigner.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return false;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() {
            return false;
        }
        let Some(cert) = WTHelperGetProvCertFromChain(signer, 0).as_ref() else {
            return false;
        };
        if cert.pCert.is_null() {
            return false;
        }
        let mut name = [0u16; 128];
        let n = CertGetNameStringW(
            cert.pCert,
            CERT_NAME_ATTR_TYPE,
            0,
            szOID_ORGANIZATION_NAME.cast(),
            name.as_mut_ptr(),
            name.len() as u32,
        );
        (2..name.len() as u32).contains(&n)
            && String::from_utf16_lossy(&name[..n as usize - 1]) == "Valve Corp."
    }
}

fn original_filename(path: &[u16]) -> Option<String> {
    // SAFETY: the Windows version API owns offsets into this bounded buffer;
    // translations are pairs of WORDs, and value lengths are in WCHARs.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        if size == 0 || size > 1024 * 1024 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let query = |key: &str| {
            let key: Vec<_> = key.encode_utf16().chain([0]).collect();
            let mut value = ptr::null_mut();
            let mut len = 0;
            (VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut value, &mut len) != 0
                && !value.is_null())
            .then_some((value, len as usize))
        };
        let (translations, len) = query(r"\VarFileInfo\Translation")?;
        if len < 4 {
            return None;
        }
        let lang = ptr::read_unaligned(translations.cast::<u16>());
        let page = ptr::read_unaligned(translations.cast::<u16>().add(1));
        let (value, len) = query(&format!(
            r"\StringFileInfo\{lang:04x}{page:04x}\OriginalFilename"
        ))?;
        if !(2..128).contains(&len) {
            return None;
        }
        let chars = std::slice::from_raw_parts(value.cast::<u16>(), len);
        String::from_utf16(chars.strip_suffix(&[0])?).ok()
    }
}

pub(in crate::software) fn query(identity: &SoftwareIdentity, expected_game: &str) -> State {
    query_in_root(
        identity,
        expected_game,
        crate::software::arp::UNINSTALL_ROOT,
    )
}

fn query_in_root(identity: &SoftwareIdentity, expected_game: &str, root: &str) -> State {
    let SoftwareIdentity::Arp { hive, view, subkey } = identity else {
        return State::Unavailable;
    };
    if app_id(identity).is_none() {
        return State::Unavailable;
    }
    let key = match RegKey::open(predefined_hive(*hive), &format!(r"{root}\{subkey}"), *view) {
        Ok(Some(key)) => key,
        Ok(None) => return State::Absent,
        Err(_) => return State::Unavailable,
    };
    let read = || {
        let name = key.string("DisplayName")?;
        let publisher = key.string("Publisher")?;
        let version = key.string("DisplayVersion")?;
        let hidden = key.dword("SystemComponent")?.unwrap_or_default() != 0;
        let no_remove = key.dword("NoRemove")?.unwrap_or_default() != 0;
        let restricted = crate::software::arp::system_or_update(
            key.string("ReleaseType")?.as_deref(),
            key.string("ParentKeyName")?.as_deref(),
        );
        let game = game_registration_digest(
            identity,
            name.as_deref(),
            publisher.as_deref(),
            version.as_deref(),
        )?;
        Ok::<_, ()>(
            if game != expected_game
                || name.is_none()
                || hidden
                || no_remove
                || restricted
                || crate::software::is_protected_product(name.as_deref(), publisher.as_deref())
            {
                State::Conflicting
            } else {
                State::Present
            },
        )
    };
    read().unwrap_or(State::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steam_signature_rejects_unsigned_and_another_publisher_under_the_same_filename() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("steam.exe");
        std::fs::write(&file, b"unsigned").unwrap();
        assert!(!is_steam_client(&file));
        std::fs::copy(std::env::current_exe().unwrap(), &file).unwrap();
        assert!(!is_steam_client(&file));
        let mut system = [0u16; 512];
        let n = unsafe {
            windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
                system.as_mut_ptr(),
                system.len() as u32,
            )
        } as usize;
        assert!((1..system.len()).contains(&n));
        std::fs::copy(
            Path::new(&String::from_utf16(&system[..n]).unwrap()).join("notepad.exe"),
            &file,
        )
        .unwrap();
        assert!(!is_steam_client(&file));
    }

    #[test]
    fn steam_exact_arp_lookup_rejects_replacement_and_never_consults_handler_or_vendor_command() {
        let temp = tempfile::tempdir().unwrap();
        let root = format!(
            r"Software\DevSweepTests\Steam-{}",
            temp.path().file_name().unwrap().to_string_lossy()
        );
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                delete_tree(predefined_hive(RegistryHive::CurrentUser), &self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let hive = RegistryHive::CurrentUser;
        let view = RegistryView::Registry64;
        let identity = SoftwareIdentity::Arp {
            hive,
            view,
            subkey: "Steam App 42".into(),
        };
        let create = |name: &str| {
            RegKey::create_writable(predefined_hive(hive), &format!(r"{root}\{name}"), view)
                .unwrap()
        };
        let set = |key: &RegKey, name: &str, value: &str| {
            key.set_typed(
                name,
                1,
                &value
                    .encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        };
        let sibling = create("Steam App 420");
        set(&sibling, "DisplayName", "Orbit");
        let handler = create(r"Software\Classes\steam\shell\open\command");
        set(&handler, "", "untrusted-protocol-handler.exe");
        let game = game_registration_digest(&identity, Some("Orbit"), None, None).unwrap();
        assert_eq!(query_in_root(&identity, &game, &root), State::Absent);
        let exact = create("Steam App 42");
        set(&exact, "DisplayName", "Orbit");
        // Deliberately invalid typed vendor data. Reading it would invalidate this proof.
        exact
            .set_typed(&["Uninstall", "String"].concat(), 3, &[0xff])
            .unwrap();
        assert_eq!(query_in_root(&identity, &game, &root), State::Present);
        set(&exact, "DisplayVersion", "changed");
        assert_eq!(query_in_root(&identity, &game, &root), State::Conflicting);
        exact.set_typed("DisplayName", 3, b"bad").unwrap();
        assert_eq!(query_in_root(&identity, &game, &root), State::Unavailable);
    }
}
