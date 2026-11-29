//! Allowlisted Add/Remove Programs registry inventory.

use super::{SourceInventory, model::*, reported_size};

#[cfg(windows)]
pub(super) const UNINSTALL_ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

pub(super) fn inventory(observed_at_unix_ms: u64) -> SourceInventory {
    #[cfg(windows)]
    {
        windows_inventory(observed_at_unix_ms)
    }
    #[cfg(not(windows))]
    {
        let _ = observed_at_unix_ms;
        let mut evidence = Vec::new();
        for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
            for view in [RegistryView::Registry32, RegistryView::Registry64] {
                evidence.push(SoftwareSourceEvidence::unavailable(
                    SoftwareSourceId::Arp { hive, view },
                    SoftwareSourceState::Unsupported,
                    "windows_only_source",
                ));
            }
        }
        SourceInventory {
            evidence,
            observations: Vec::new(),
        }
    }
}

#[cfg(windows)]
fn windows_inventory(observed_at_unix_ms: u64) -> SourceInventory {
    let mut evidence = Vec::new();
    let mut observations = Vec::new();
    for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
        for view in [RegistryView::Registry32, RegistryView::Registry64] {
            let source = SoftwareSourceId::Arp { hive, view };
            let result = enumerate_source(hive, view);
            let complete = result.state == SoftwareSourceState::Available;
            evidence.push(if complete {
                SoftwareSourceEvidence::available(source.clone())
            } else {
                SoftwareSourceEvidence::unavailable(
                    source.clone(),
                    result.state,
                    result.reason_code,
                )
            });
            observations.extend(result.records.into_iter().map(|record| {
                observation_from_record(
                    hive,
                    view,
                    source.clone(),
                    record,
                    complete,
                    observed_at_unix_ms,
                )
            }));
        }
    }
    SourceInventory {
        evidence,
        observations,
    }
}

/// Reads the allowlisted `InstallLocation` value of one exact ARP identity.
/// The value is display and leftover-review evidence only.
#[cfg(windows)]
pub(super) fn install_location(
    hive: RegistryHive,
    view: RegistryView,
    subkey: &str,
) -> Option<std::path::PathBuf> {
    use native_registry::*;

    let root = RegKey::open(predefined_hive(hive), UNINSTALL_ROOT, view).ok()??;
    let key = RegKey::open(root.raw(), subkey, view).ok()??;
    let value = key.string("InstallLocation").ok()??;
    let trimmed = value.trim().trim_matches('"');
    (!trimmed.is_empty()).then(|| std::path::PathBuf::from(trimmed))
}

#[cfg(not(windows))]
pub(super) fn install_location(
    _hive: RegistryHive,
    _view: RegistryView,
    _subkey: &str,
) -> Option<std::path::PathBuf> {
    None
}

/// Exact MSI registration restrictions only; never reads a vendor command.
#[cfg(windows)]
pub(super) fn msi_restrictions(product_code: &str) -> Result<String, ()> {
    use native_registry::*;
    let mut records = Vec::new();
    let mut policies = Vec::new();
    for view in [RegistryView::Registry32, RegistryView::Registry64] {
        for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
            let policy = RegKey::open(
                predefined_hive(hive),
                r"Software\Policies\Microsoft\Windows\Installer",
                view,
            )
            .map_err(|_| ())?;
            let value = policy
                .as_ref()
                .map(|key| key.dword("AlwaysInstallElevated"))
                .transpose()?
                .flatten();
            if value.is_some_and(|value| value != 0) {
                return Err(());
            }
            policies.push((view, hive, value));
        }
        let key = RegKey::open(
            predefined_hive(RegistryHive::CurrentUser),
            &format!(r"{UNINSTALL_ROOT}\{product_code}"),
            view,
        )
        .map_err(|_| ())?;
        let Some(key) = key else {
            continue;
        };
        let installer = key.dword("WindowsInstaller")?;
        let no_remove = key.dword("NoRemove")?;
        let system_component = key.dword("SystemComponent")?;
        let parent = key.string("ParentKeyName")?;
        let release = key.string("ReleaseType")?;
        if installer != Some(1)
            || no_remove.is_some_and(|value| value != 0)
            || system_component.is_some_and(|value| value != 0)
            || parent.is_some()
            || release.is_some()
        {
            return Err(());
        }
        records.push((
            view,
            installer,
            no_remove,
            system_component,
            parent,
            release,
        ));
    }
    if records.is_empty() {
        return Err(());
    }
    super::msi_authority::digest(&(records, policies))
}

#[cfg(windows)]
struct EnumeratedArp {
    state: SoftwareSourceState,
    reason_code: &'static str,
    records: Vec<ArpRecord>,
}

/// An exact, single registered installation. Callers separately validate its default
/// location, the installed executable and the data profile before trusting a cache.
#[cfg(windows)]
pub(crate) fn registered_cache_install(
    names: &[&str],
    publishers: &[&str],
) -> Option<(std::path::PathBuf, String)> {
    let mut found = std::collections::BTreeSet::new();
    for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
        for view in [RegistryView::Registry32, RegistryView::Registry64] {
            let source = enumerate_source(hive, view);
            if source.state != SoftwareSourceState::Available {
                return None;
            }
            for record in source.records {
                if !record
                    .display_name
                    .as_deref()
                    .is_some_and(|n| names.iter().any(|v| v.eq_ignore_ascii_case(n)))
                    || !record
                        .publisher
                        .as_deref()
                        .is_some_and(|p| publishers.iter().any(|v| v.eq_ignore_ascii_case(p)))
                {
                    continue;
                }
                let version = record.display_version?;
                if !version.split('.').all(|v| {
                    !v.is_empty() && v.len() <= 10 && v.bytes().all(|b| b.is_ascii_digit())
                }) {
                    return None;
                }
                let install = install_location(hive, view, &record.subkey)?;
                found.insert((install, version));
            }
        }
    }
    if found.len() == 1 {
        found.into_iter().next()
    } else {
        None
    }
}

#[cfg(windows)]
#[derive(Default)]
struct ArpRecord {
    subkey: String,
    display_name: Option<String>,
    display_version: Option<String>,
    publisher: Option<String>,
    display_icon: Option<String>,
    install_date: Option<String>,
    estimated_size_kib: Option<u64>,
    no_remove: bool,
    system_component: bool,
    release_type: Option<String>,
    parent_key_name: Option<String>,
}

#[cfg(windows)]
pub(super) fn system_or_update(release_type: Option<&str>, parent: Option<&str>) -> bool {
    parent.is_some()
        || matches!(
            release_type
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "update" | "hotfix" | "security update" | "service pack"
        )
}

#[cfg(windows)]
fn observation_from_record(
    hive: RegistryHive,
    view: RegistryView,
    source: SoftwareSourceId,
    record: ArpRecord,
    source_complete: bool,
    observed_at_unix_ms: u64,
) -> SoftwareObservation {
    let protected =
        super::is_protected_product(record.display_name.as_deref(), record.publisher.as_deref());
    let system_or_update = system_or_update(
        record.release_type.as_deref(),
        record.parent_key_name.as_deref(),
    );
    SoftwareObservation {
        msi_registration: None,
        identity: SoftwareIdentity::Arp {
            hive,
            view,
            subkey: record.subkey,
        },
        scope: if hive == RegistryHive::CurrentUser {
            SoftwareScope::CurrentUser
        } else {
            SoftwareScope::Machine
        },
        display_name: record.display_name.clone(),
        publisher: record.publisher,
        version: record.display_version,
        icon: super::evidence::parse_display_icon(record.display_icon.as_deref()),
        installed_on: super::evidence::parse_install_date(record.install_date.as_deref()),
        provenance: vec![source],
        size: reported_size(
            record.estimated_size_kib,
            SoftwareSizeSourceCode::ArpEstimatedSizeKib,
            observed_at_unix_ms,
        ),
        flags: EligibilityFlags {
            protected,
            source_incomplete: !source_complete,
            no_remove: record.no_remove,
            hidden: record.system_component || record.display_name.is_none(),
            system_or_update,
            ..EligibilityFlags::default()
        },
    }
}

#[cfg(windows)]
fn enumerate_source(hive: RegistryHive, view: RegistryView) -> EnumeratedArp {
    use native_registry::*;

    let root = match RegKey::open(predefined_hive(hive), UNINSTALL_ROOT, view) {
        Ok(Some(root)) => root,
        Ok(None) => {
            return EnumeratedArp {
                state: SoftwareSourceState::Available,
                reason_code: "empty_source",
                records: Vec::new(),
            };
        }
        Err(ERROR_ACCESS_DENIED) => {
            return EnumeratedArp {
                state: SoftwareSourceState::Permission,
                reason_code: "registry_access_denied",
                records: Vec::new(),
            };
        }
        Err(_) => {
            return EnumeratedArp {
                state: SoftwareSourceState::Partial,
                reason_code: "registry_open_failed",
                records: Vec::new(),
            };
        }
    };

    let mut records = Vec::new();
    let mut partial = false;
    let mut index = 0;
    loop {
        let subkey = match root.enum_subkey(index) {
            Ok(Some(name)) => name,
            Ok(None) => break,
            Err(_) => {
                partial = true;
                index += 1;
                continue;
            }
        };
        index += 1;
        let key = match RegKey::open(root.raw(), &subkey, view) {
            Ok(Some(key)) => key,
            Ok(None) => {
                partial = true;
                continue;
            }
            Err(_) => {
                partial = true;
                continue;
            }
        };
        let mut corrupt = false;
        let mut read_string = |name| match key.string(name) {
            Ok(value) => value,
            Err(()) => {
                corrupt = true;
                None
            }
        };
        let display_name = read_string("DisplayName");
        let display_version = read_string("DisplayVersion");
        let publisher = read_string("Publisher");
        let release_type = read_string("ReleaseType");
        let parent_key_name = read_string("ParentKeyName");
        // Optional display decorations cannot invalidate source/identity evidence.
        let (display_icon, install_date) = optional_display_metadata(&key);
        let estimated_size_kib = match key.dword("EstimatedSize") {
            Ok(value) => value.map(u64::from),
            Err(()) => {
                corrupt = true;
                None
            }
        };
        let no_remove = match key.dword("NoRemove") {
            Ok(value) => value.unwrap_or_default() != 0,
            Err(()) => {
                corrupt = true;
                false
            }
        };
        let system_component = match key.dword("SystemComponent") {
            Ok(value) => value.unwrap_or_default() != 0,
            Err(()) => {
                corrupt = true;
                false
            }
        };
        partial |= corrupt;
        records.push(ArpRecord {
            subkey,
            display_name,
            display_version,
            publisher,
            display_icon,
            install_date,
            estimated_size_kib,
            no_remove,
            system_component,
            release_type,
            parent_key_name,
        });
    }

    EnumeratedArp {
        state: if partial {
            SoftwareSourceState::Partial
        } else {
            SoftwareSourceState::Available
        },
        reason_code: if partial {
            "registry_entry_incomplete"
        } else {
            "complete"
        },
        records,
    }
}

#[cfg(windows)]
fn optional_display_metadata(key: &native_registry::RegKey) -> (Option<String>, Option<String>) {
    (
        key.string("DisplayIcon").ok().flatten(),
        key.string("InstallDate").ok().flatten(),
    )
}

#[cfg(windows)]
pub(super) mod native_registry {
    use std::{ffi::c_void, ptr};

    use super::{RegistryHive, RegistryView};

    pub(in crate::software) type Hkey = *mut c_void;
    const HKEY_CURRENT_USER: Hkey = -2_147_483_647_i32 as isize as Hkey;
    const HKEY_LOCAL_MACHINE: Hkey = -2_147_483_646_i32 as isize as Hkey;
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_SET_VALUE: u32 = 0x0002;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const KEY_WOW64_32KEY: u32 = 0x0200;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_FILE_NOT_FOUND: i32 = 2;
    pub(in crate::software) const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_MORE_DATA: i32 = 234;
    const ERROR_NO_MORE_ITEMS: i32 = 259;
    const REG_SZ: u32 = 1;
    const REG_EXPAND_SZ: u32 = 2;
    pub(in crate::software) const REG_BINARY: u32 = 3;
    const REG_DWORD: u32 = 4;
    const MAX_VALUE_BYTES: u32 = 64 * 1024;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            key: Hkey,
            subkey: *const u16,
            options: u32,
            access: u32,
            result: *mut Hkey,
        ) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
        fn RegEnumKeyExW(
            key: Hkey,
            index: u32,
            name: *mut u16,
            name_len: *mut u32,
            reserved: *mut u32,
            class: *mut u16,
            class_len: *mut u32,
            last_write_time: *mut c_void,
        ) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            value_name: *const u16,
            reserved: *mut u32,
            value_type: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> i32;
        fn RegEnumValueW(
            key: Hkey,
            index: u32,
            value_name: *mut u16,
            value_name_len: *mut u32,
            reserved: *mut u32,
            value_type: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> i32;
        fn RegCreateKeyExW(
            key: Hkey,
            subkey: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            access: u32,
            security_attributes: *const c_void,
            result: *mut Hkey,
            disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: Hkey,
            value_name: *const u16,
            reserved: u32,
            value_type: u32,
            data: *const u8,
            data_len: u32,
        ) -> i32;
        #[cfg(test)]
        fn RegDeleteTreeW(key: Hkey, subkey: *const u16) -> i32;
    }

    pub(in crate::software) fn predefined_hive(hive: RegistryHive) -> Hkey {
        match hive {
            RegistryHive::CurrentUser => HKEY_CURRENT_USER,
            RegistryHive::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }

    pub(in crate::software) struct RegKey(Hkey);

    fn view_flag(view: RegistryView) -> u32 {
        match view {
            RegistryView::Registry32 => KEY_WOW64_32KEY,
            RegistryView::Registry64 => KEY_WOW64_64KEY,
        }
    }

    impl RegKey {
        pub(in crate::software) fn open(
            parent: Hkey,
            subkey: &str,
            view: RegistryView,
        ) -> Result<Option<Self>, i32> {
            let subkey = wide(subkey);
            let access = KEY_READ | view_flag(view);
            let mut result = ptr::null_mut();
            // SAFETY: all pointers refer to live buffers and `result` is writable.
            let status = unsafe { RegOpenKeyExW(parent, subkey.as_ptr(), 0, access, &mut result) };
            match status {
                ERROR_SUCCESS => Ok(Some(Self(result))),
                ERROR_FILE_NOT_FOUND => Ok(None),
                other => Err(other),
            }
        }

        /// Opens or creates one key with read and set-value access only.
        pub(in crate::software) fn create_writable(
            parent: Hkey,
            subkey: &str,
            view: RegistryView,
        ) -> Result<Self, i32> {
            let subkey = wide(subkey);
            let mut result = ptr::null_mut();
            let mut disposition = 0;
            // SAFETY: all pointers refer to live buffers and `result` is writable.
            let status = unsafe {
                RegCreateKeyExW(
                    parent,
                    subkey.as_ptr(),
                    0,
                    ptr::null(),
                    0,
                    KEY_READ | KEY_SET_VALUE | view_flag(view),
                    ptr::null(),
                    &mut result,
                    &mut disposition,
                )
            };
            if status == ERROR_SUCCESS {
                Ok(Self(result))
            } else {
                Err(status)
            }
        }

        pub(in crate::software) fn raw(&self) -> Hkey {
            self.0
        }

        /// Enumerates value names. Value data is never read here.
        pub(in crate::software) fn value_names(&self) -> Result<Vec<String>, ()> {
            let mut names = Vec::new();
            let mut index = 0;
            loop {
                let mut buffer = vec![0_u16; 16_384];
                let mut len = u32::try_from(buffer.len()).map_err(|_| ())?;
                // SAFETY: the name buffer is writable for `len` UTF-16 code units
                // and no data buffer is requested.
                let status = unsafe {
                    RegEnumValueW(
                        self.0,
                        index,
                        buffer.as_mut_ptr(),
                        &mut len,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                    )
                };
                match status {
                    ERROR_SUCCESS => {
                        let len = usize::try_from(len).map_err(|_| ())?;
                        let name =
                            String::from_utf16(buffer.get(..len).ok_or(())?).map_err(|_| ())?;
                        names.push(name);
                        index += 1;
                    }
                    ERROR_NO_MORE_ITEMS => return Ok(names),
                    _ => return Err(()),
                }
            }
        }

        /// Reads one `REG_BINARY` value. A different value type is an error.
        pub(in crate::software) fn binary(&self, name: &str) -> Result<Option<Vec<u8>>, ()> {
            let Some((value_type, bytes)) = self.value(name)? else {
                return Ok(None);
            };
            if value_type != REG_BINARY {
                return Err(());
            }
            Ok(Some(bytes))
        }

        /// Reads one value without collapsing its type or trailing bytes.
        pub(in crate::software) fn value_raw(
            &self,
            name: &str,
        ) -> Result<Option<(u32, Vec<u8>)>, ()> {
            self.value(name)
        }

        /// Writes one typed value. Tests use it to replace a Run value in place.
        #[cfg(test)]
        pub(in crate::software) fn set_typed(
            &self,
            name: &str,
            value_type: u32,
            bytes: &[u8],
        ) -> Result<(), i32> {
            let name = wide(name);
            let len = u32::try_from(bytes.len()).map_err(|_| ERROR_MORE_DATA)?;
            // SAFETY: `name` is NUL-terminated and `bytes` is readable for `len`.
            let status = unsafe {
                RegSetValueExW(self.0, name.as_ptr(), 0, value_type, bytes.as_ptr(), len)
            };
            if status == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(status)
            }
        }

        /// Writes one `REG_BINARY` value on a key opened by `create_writable`.
        pub(in crate::software) fn set_binary(&self, name: &str, bytes: &[u8]) -> Result<(), i32> {
            let name = wide(name);
            let len = u32::try_from(bytes.len()).map_err(|_| ERROR_MORE_DATA)?;
            // SAFETY: `name` is NUL-terminated and `bytes` is readable for `len`.
            let status = unsafe {
                RegSetValueExW(self.0, name.as_ptr(), 0, REG_BINARY, bytes.as_ptr(), len)
            };
            if status == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(status)
            }
        }

        pub(in crate::software) fn enum_subkey(&self, index: u32) -> Result<Option<String>, ()> {
            let mut buffer = [0_u16; 256];
            let mut len = u32::try_from(buffer.len()).expect("registry name bound fits u32");
            // SAFETY: the name buffer is writable for `len` UTF-16 code units.
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    buffer.as_mut_ptr(),
                    &mut len,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            match status {
                ERROR_SUCCESS => {
                    let len = usize::try_from(len).map_err(|_| ())?;
                    String::from_utf16(buffer.get(..len).ok_or(())?)
                        .map(Some)
                        .map_err(|_| ())
                }
                ERROR_NO_MORE_ITEMS => Ok(None),
                ERROR_MORE_DATA => Err(()),
                _ => Err(()),
            }
        }

        pub(in crate::software) fn string(&self, name: &str) -> Result<Option<String>, ()> {
            let Some((value_type, bytes)) = self.value(name)? else {
                return Ok(None);
            };
            if !matches!(value_type, REG_SZ | REG_EXPAND_SZ) || bytes.len() % 2 != 0 {
                return Err(());
            }
            let mut utf16 = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>();
            while utf16.last() == Some(&0) {
                utf16.pop();
            }
            String::from_utf16(&utf16).map(Some).map_err(|_| ())
        }

        pub(in crate::software) fn dword(&self, name: &str) -> Result<Option<u32>, ()> {
            let Some((value_type, bytes)) = self.value(name)? else {
                return Ok(None);
            };
            if value_type != REG_DWORD || bytes.len() != 4 {
                return Err(());
            }
            Ok(Some(u32::from_le_bytes(bytes.try_into().map_err(|_| ())?)))
        }

        fn value(&self, name: &str) -> Result<Option<(u32, Vec<u8>)>, ()> {
            let name = wide(name);
            let mut value_type = 0;
            let mut len = 0;
            // SAFETY: this first call requests only the required byte count.
            let status = unsafe {
                RegQueryValueExW(
                    self.0,
                    name.as_ptr(),
                    ptr::null_mut(),
                    &mut value_type,
                    ptr::null_mut(),
                    &mut len,
                )
            };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if !matches!(status, ERROR_SUCCESS | ERROR_MORE_DATA) || len > MAX_VALUE_BYTES {
                return Err(());
            }
            let mut data = vec![0_u8; usize::try_from(len).map_err(|_| ())?];
            // SAFETY: `data` is writable for exactly the advertised length.
            let status = unsafe {
                RegQueryValueExW(
                    self.0,
                    name.as_ptr(),
                    ptr::null_mut(),
                    &mut value_type,
                    data.as_mut_ptr(),
                    &mut len,
                )
            };
            if status != ERROR_SUCCESS {
                return Err(());
            }
            data.truncate(usize::try_from(len).map_err(|_| ())?);
            Ok(Some((value_type, data)))
        }
    }

    impl Drop for RegKey {
        fn drop(&mut self) {
            // SAFETY: this wrapper uniquely owns the key returned by RegOpenKeyExW.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    /// Test-only removal of a temporary test key tree.
    #[cfg(test)]
    pub(in crate::software) fn delete_tree(parent: Hkey, subkey: &str) -> i32 {
        let subkey = wide(subkey);
        // SAFETY: `subkey` is NUL-terminated and `parent` is a predefined hive.
        unsafe { RegDeleteTreeW(parent, subkey.as_ptr()) }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn non_string_optional_registry_values_are_unknown() {
        use super::{native_registry::*, *};
        let unique = tempfile::tempdir().unwrap();
        let root = format!(
            r"Software\DevSweepTests\SoftwareEvidence-{}",
            unique.path().file_name().unwrap().to_string_lossy()
        );
        struct KeyCleanup(String);
        impl Drop for KeyCleanup {
            fn drop(&mut self) {
                let _ = delete_tree(predefined_hive(RegistryHive::CurrentUser), &self.0);
            }
        }
        let _cleanup = KeyCleanup(root.clone());
        let key = RegKey::create_writable(
            predefined_hive(RegistryHive::CurrentUser),
            &root,
            RegistryView::Registry64,
        )
        .unwrap();
        key.set_typed("DisplayIcon", 4, &1_u32.to_le_bytes())
            .unwrap();
        key.set_typed("InstallDate", 3, b"invalid typed date")
            .unwrap();
        assert_eq!(optional_display_metadata(&key), (None, None));
    }

    #[cfg(windows)]
    #[test]
    fn optional_metadata_is_parsed_without_changing_identity_or_source_eligibility() {
        use super::*;
        for (icon, date, expected_icon, expected_date) in [
            (
                Some(r#""C:\Apps\fixture.exe",-7"#),
                Some("20240229"),
                true,
                Some("2024-02-29"),
            ),
            (None, None, false, None),
            (Some(r"\\server\fixture.ico"), Some("20260230"), false, None),
        ] {
            let observation = observation_from_record(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                SoftwareSourceId::Arp {
                    hive: RegistryHive::CurrentUser,
                    view: RegistryView::Registry64,
                },
                ArpRecord {
                    subkey: "fixture".to_string(),
                    display_name: Some("Fixture".to_string()),
                    display_icon: icon.map(str::to_string),
                    install_date: date.map(str::to_string),
                    ..ArpRecord::default()
                },
                true,
                1,
            );
            assert_eq!(observation.icon.is_some(), expected_icon);
            assert_eq!(observation.installed_on.as_deref(), expected_date);
            assert!(!observation.flags.source_incomplete);
            assert!(!observation.flags.conflicting_identity);
        }
    }

    #[test]
    fn adapter_allowlist_contains_no_command_fields() {
        let source = include_str!("arp.rs");
        for forbidden in [
            ["Quiet", "Uninstall", "String"].concat(),
            ["Uninstall", "String"].concat(),
        ] {
            assert!(!source.contains(&forbidden));
        }
    }
}
