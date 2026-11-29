//! Explicit review of direct children of the Windows Downloads known folder.
use std::path::Path;

use anyhow::{Result, bail};

use super::ScanReportRunOutcome;
use crate::{
    model::{
        CLEANUP_PLAN_VERSION, ScanCoverage, ScanCoverageScope, ScanCoverageStatus, ScanHealth,
        ScanReport, TargetId, UntrustedPlan, UntrustedTarget,
    },
    process::CancelObserver,
};

pub(crate) const RULE: &str = "windows.downloads.old_msi";

/// Resolve the scope once without enumerating it. Analyze probes only a regular
/// file already encountered by its own walk or selected for live reassessment.
#[derive(Debug, Default)]
pub(crate) struct AnalyzeFiles {
    #[cfg(windows)]
    location: Option<native::FolderLocation>,
}

impl AnalyzeFiles {
    pub(crate) fn for_scope(scope: &Path) -> Self {
        #[cfg(windows)]
        {
            Self {
                location: native::folder_location().overlapping(scope),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = scope;
            Self::default()
        }
    }

    pub(crate) fn rule_for_file(&self, path: &Path) -> Result<Option<&'static str>> {
        #[cfg(windows)]
        if let Some(location) = &self.location {
            return location.file_rule(path);
        }
        let _ = path;
        Ok(None)
    }
}

/// Supplies only a location to the mtime-based storage overview.
pub(crate) fn overview_folder(home: Option<&Path>) -> Result<Option<std::path::PathBuf>> {
    #[cfg(windows)]
    {
        native::overview_folder(home).map(Some)
    }
    #[cfg(not(windows))]
    {
        Ok(home.map(|home| home.join("Downloads")))
    }
}

/// Reads Downloads only when a caller explicitly selects this scope.
pub fn scan(cancel: Option<&dyn CancelObserver>) -> Result<ScanReportRunOutcome> {
    if cancel.is_some_and(CancelObserver::is_cancel_requested) {
        return Ok(ScanReportRunOutcome::Canceled);
    }
    #[cfg(windows)]
    {
        let root = match native::known_folder() {
            Ok(root) => root,
            Err(_) => return Ok(report(None, Vec::new(), ScanCoverageStatus::Failed)),
        };
        native::scan_root(&root, cancel)
    }
    #[cfg(not(windows))]
    Ok(report(None, Vec::new(), ScanCoverageStatus::Unsupported))
}

fn report(
    root: Option<&Path>,
    targets: Vec<UntrustedTarget>,
    status: ScanCoverageStatus,
) -> ScanReportRunOutcome {
    let mut health = ScanHealth::complete();
    health.record_coverage(ScanCoverage {
        id: RULE.into(),
        scope: ScanCoverageScope::Provider,
        path: root.map(Path::to_owned),
        status,
        target_count: targets.len(),
        detail: String::new(),
    });
    ScanReportRunOutcome::Completed(ScanReport::new(
        UntrustedPlan {
            version: CLEANUP_PLAN_VERSION,
            targets,
        },
        health,
    ))
}

pub(crate) fn validate(path: &Path, expected: &TargetId) -> Result<()> {
    #[cfg(windows)]
    if let Some(target) =
        native::candidate(&native::known_folder()?, path, std::time::SystemTime::now())?
        && &target.id == expected
    {
        return Ok(());
    }
    #[cfg(not(windows))]
    let _ = (path, expected);
    bail!("Downloads installer evidence changed or is unavailable; rescan required")
}

#[cfg(all(test, windows))]
pub(crate) use native::{set_fixture_folder, tests as fixture};
#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        digest_encoding::hex_digest,
        filesystem::{
            PathIdentity, PathSafety, SystemPathReparseProbe, capture_path_identity,
            inspect_entry_no_follow, normalize_absolute_path,
            occupancy::{FileOccupancy, OccupancyBudget, query_file_occupancy},
            paths_equal,
        },
        model::{CleanupIntent, Ecosystem, Evidence, RiskLevel, Scope, TargetKind},
    };
    use anyhow::{Context, ensure};
    use sha2::{Digest, Sha256};
    use std::{
        ffi::OsString,
        fs,
        io::Read,
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::PathBuf,
        ptr,
        time::{Duration, Instant, SystemTime},
    };
    use windows::{
        Win32::System::Com::{
            CoTaskMemFree, STGM_READ, STGM_SHARE_DENY_WRITE,
            StructuredStorage::{ReadClassStg, StgOpenStorage},
        },
        core::{GUID, PCWSTR},
    };
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_Downloads, FOLDERID_Profile, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
    };

    const AGE: Duration = Duration::from_secs(14 * 24 * 3600);
    const MSI_CLASS: GUID = GUID::from_u128(0x000c1084_0000_0000_c000_000000000046);

    #[cfg(test)]
    thread_local! {static FOLDER: std::cell::RefCell<Option<PathBuf>>=const {std::cell::RefCell::new(None)};}
    #[cfg(test)]
    pub(crate) fn set_fixture_folder(root: Option<PathBuf>) {
        FOLDER.with(|v| *v.borrow_mut() = root);
    }
    #[derive(Debug)]
    pub(super) enum FolderLocation {
        Verified(PathBuf),
        Uncertain(Vec<PathBuf>),
    }

    pub(super) fn folder_location() -> FolderLocation {
        #[cfg(test)]
        if let Some(root) = FOLDER.with(|v| v.borrow().clone()) {
            return FolderLocation::Verified(root);
        }
        match (shell_folder(&FOLDERID_Downloads), registered_folder()) {
            (Ok(root), Ok(None)) => FolderLocation::Verified(root),
            (Ok(root), Ok(Some(registered))) if paths_equal(&root, &registered) => {
                FolderLocation::Verified(root)
            }
            (shell, registry) => FolderLocation::Uncertain(
                shell.into_iter().chain(registry.ok().flatten()).collect(),
            ),
        }
    }

    impl FolderLocation {
        pub(super) fn overlapping(self, scope: &Path) -> Option<Self> {
            let scope = std::path::absolute(scope)
                .ok()
                .and_then(|p| normalize_absolute_path(&p).ok())
                .map(PathBuf::from)?;
            let overlaps = |root: &Path| {
                normalize_absolute_path(root).is_ok_and(|root| {
                    let root = Path::new(&root);
                    root.starts_with(&scope) || scope.parent() == Some(root)
                })
            };
            match self {
                Self::Verified(root) => overlaps(&root).then_some(Self::Verified(root)),
                Self::Uncertain(mut roots) => {
                    if roots.is_empty() {
                        return Some(Self::Uncertain(roots));
                    }
                    roots.retain(|root| overlaps(root));
                    (!roots.is_empty()).then_some(Self::Uncertain(roots))
                }
            }
        }

        pub(super) fn file_rule(&self, path: &Path) -> Result<Option<&'static str>> {
            let parent = std::path::absolute(path.parent().context("file has no parent")?)?;
            let direct = |root: &Path| {
                parent
                    .file_name()
                    .zip(root.file_name())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                    && paths_equal(&parent, root)
            };
            match self {
                Self::Verified(root) if direct(root) => {
                    Ok(
                        eligible_facts(root, &std::path::absolute(path)?, SystemTime::now())?
                            .map(|_| RULE),
                    )
                }
                Self::Uncertain(roots)
                    if roots.is_empty() || roots.iter().any(|root| direct(root)) =>
                {
                    bail!("Downloads location changed or could not be verified")
                }
                _ => Ok(None),
            }
        }
    }

    pub(super) fn known_folder() -> Result<PathBuf> {
        match folder_location() {
            FolderLocation::Verified(root) if root.is_absolute() && root.parent().is_some() => {
                Ok(root)
            }
            _ => bail!("Downloads location unavailable or changed"),
        }
    }

    pub(super) fn overview_folder(home: Option<&Path>) -> Result<PathBuf> {
        #[cfg(test)]
        if FOLDER.with(|v| v.borrow().is_some()) {
            return known_folder();
        }

        // A process can explicitly use a different profile directory (for example,
        // a portable environment). Keep observations inside that supplied home.
        if let Some(home) = home
            && !paths_equal(home, &shell_folder(&FOLDERID_Profile)?)
        {
            return Ok(home.join("Downloads"));
        }
        known_folder()
    }

    fn shell_folder(id: &windows_sys::core::GUID) -> Result<PathBuf> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{
            Security::{TOKEN_DUPLICATE, TOKEN_QUERY},
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        let mut token = ptr::null_mut();
        // SAFETY: query our own process token and adopt its handle on success.
        ensure!(
            unsafe {
                OpenProcessToken(
                    GetCurrentProcess(),
                    TOKEN_QUERY | TOKEN_DUPLICATE,
                    &mut token,
                )
            } != 0,
            "current user token unavailable"
        );
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut out = ptr::null_mut();
        // SAFETY: the shell allocates the terminated string for the current user.
        let result = unsafe {
            SHGetKnownFolderPath(
                id,
                KF_FLAG_DONT_VERIFY as u32,
                token.as_raw_handle(),
                &mut out,
            )
        };
        if result < 0 || out.is_null() {
            unsafe { CoTaskMemFree(Some(out.cast())) };
            bail!("Downloads known folder unavailable");
        }
        // SAFETY: copy the returned string before freeing the shell allocation.
        let value = unsafe { OsString::from_wide(PCWSTR(out).as_wide()) };
        unsafe { CoTaskMemFree(Some(out.cast())) };
        Ok(PathBuf::from(value))
    }

    // The shell can retain a resolved path after redirection changes. A live
    // registry value can veto that cached answer; it never supplies the path.
    fn registered_folder() -> Result<Option<PathBuf>> {
        use windows_sys::Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::Registry::{
                HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
            },
        };
        let key = windows::core::w!(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders"
        );
        let name = windows::core::w!("{374DE290-123F-4565-9164-39C4925E467B}");
        let mut buffer = vec![0u16; 32768];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: RegGetValueW expands a string into this bounded UTF-16 buffer.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        ensure!(
            result == 0 && bytes >= 2 && bytes.is_multiple_of(2),
            "Downloads registration unavailable"
        );
        decode_registered_folder(&buffer[..(bytes / 2) as usize]).map(Some)
    }

    fn decode_registered_folder(units: &[u16]) -> Result<PathBuf> {
        // RegGetValueW can return multiple terminal NULs when expanding REG_EXPAND_SZ.
        let end = units
            .iter()
            .position(|&c| c == 0)
            .context("unterminated Downloads registration")?;
        ensure!(
            end > 0 && units[end..].iter().all(|&c| c == 0),
            "invalid Downloads registration"
        );
        Ok(PathBuf::from(OsString::from_wide(&units[..end])))
    }

    fn root_identity(root: &Path) -> Result<PathIdentity> {
        ensure!(
            root.is_absolute() && root.parent().is_some(),
            "invalid Downloads root"
        );
        for ancestor in root.ancestors() {
            let entry = inspect_entry_no_follow(ancestor, &SystemPathReparseProbe)?;
            ensure!(
                entry.safety == PathSafety::Safe && entry.is_dir,
                "unsafe Downloads ancestor"
            );
        }
        Ok(capture_path_identity(root)?)
    }

    fn is_installer(path: &Path) -> Result<bool> {
        let mut magic = [0; 8];
        let mut file = fs::File::open(path)?;
        match file.read_exact(&mut magic) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            result => result?,
        }
        drop(file);
        if magic != [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1] {
            return Ok(false);
        }
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        ensure!(
            !path[..path.len() - 1].contains(&0),
            "invalid installer path"
        );
        // SAFETY: the path is terminated. Both interfaces read existing storage only.
        let storage = unsafe {
            StgOpenStorage(
                PCWSTR(path.as_ptr()),
                None,
                STGM_READ | STGM_SHARE_DENY_WRITE,
                None,
                0,
            )
        }?;
        if unsafe { ReadClassStg(&storage) }? != MSI_CLASS {
            return Ok(false);
        }
        drop(storage);
        let mut db = 0;
        // SAFETY: null persist selects MSIDBOPEN_READONLY. No package actions run.
        let result = unsafe { MsiOpenDatabaseW(path.as_ptr(), ptr::null(), &mut db) };
        if result != 0 {
            return Ok(false);
        }
        unsafe { MsiCloseHandle(db) };
        Ok(true)
    }

    #[link(name = "msi")]
    unsafe extern "system" {
        fn MsiOpenDatabaseW(path: *const u16, persist: *const u16, database: *mut u32) -> u32;
        fn MsiCloseHandle(handle: u32) -> u32;
    }

    pub(super) type FileFacts = (PathIdentity, PathIdentity, SystemTime, SystemTime, u64);

    fn facts(root: &Path, path: &Path) -> Result<FileFacts> {
        let folder = root_identity(root)?;
        ensure!(
            path.parent()
                .is_some_and(|parent| paths_equal(parent, root)),
            "installer is not a direct child"
        );
        let file = inspect_entry_no_follow(path, &SystemPathReparseProbe)?;
        ensure!(
            file.is_file && file.safety == PathSafety::Safe,
            "installer is not a regular file"
        );
        let info = fs::symlink_metadata(path)?;
        Ok((
            folder,
            capture_path_identity(path)?,
            info.created()?,
            info.modified()?,
            info.len(),
        ))
    }

    pub(super) fn eligible_facts(
        root: &Path,
        path: &Path,
        now: SystemTime,
    ) -> Result<Option<FileFacts>> {
        let before = facts(root, path)?;
        let latest = before.2.max(before.3);
        if !now.duration_since(latest).is_ok_and(|age| age >= AGE) || !is_installer(path)? {
            return Ok(None);
        }
        ensure!(
            matches!(
                query_file_occupancy([path], OccupancyBudget::default()).next(),
                Some((_, FileOccupancy::Idle))
            ),
            "installer occupancy is busy or unknown"
        );
        ensure!(
            before == facts(root, path)?,
            "installer changed during observation"
        );
        Ok(Some(before))
    }

    pub(super) fn candidate(
        root: &Path,
        path: &Path,
        now: SystemTime,
    ) -> Result<Option<UntrustedTarget>> {
        let Some(before) = eligible_facts(root, path, now)? else {
            return Ok(None);
        };
        let fingerprint = serde_json::to_vec(&(RULE, normalize_absolute_path(path)?, &before))?;
        Ok(Some(UntrustedTarget {
            id: TargetId::new(format!(
                "{RULE}:{}",
                hex_digest(Sha256::digest(fingerprint))
            )),
            rule_id: RULE.into(),
            scope: Scope::Global,
            ecosystem: Ecosystem::Generic,
            kind: TargetKind::InstallerPackage,
            path: Some(path.to_owned()),
            estimated_bytes: before.4,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: Some(before.3),
            risk: RiskLevel::High,
            reversible: true,
            selected_by_default: false,
            evidence: vec![Evidence::RuleMatched {
                rule_id: RULE.into(),
            }],
            intent: CleanupIntent::TrashProjectArtifact {
                rule_id: RULE.into(),
            },
        }))
    }

    pub(super) fn scan_root(
        root: &Path,
        cancel: Option<&dyn CancelObserver>,
    ) -> Result<ScanReportRunOutcome> {
        let mut targets = Vec::new();
        let mut status = ScanCoverageStatus::Complete;
        let Ok(entries) = root_identity(root).and_then(|_| Ok(fs::read_dir(root)?)) else {
            return Ok(report(Some(root), targets, ScanCoverageStatus::Failed));
        };
        let start = Instant::now();
        for (index, entry) in entries.enumerate() {
            if cancel.is_some_and(CancelObserver::is_cancel_requested) {
                return Ok(ScanReportRunOutcome::Canceled);
            }
            if index >= 4096 || start.elapsed() >= Duration::from_secs(15) {
                status = ScanCoverageStatus::BudgetLimited;
                break;
            }
            let entry = match entry.and_then(|e| Ok((e.file_type()?, e.path()))) {
                Ok((kind, path)) if kind.is_file() => path,
                Ok(_) => continue,
                Err(_) => {
                    status = ScanCoverageStatus::Failed;
                    continue;
                }
            };
            match candidate(root, &entry, SystemTime::now()) {
                Ok(Some(target)) => targets.push(target),
                Ok(None) => (),
                Err(_) => status = ScanCoverageStatus::Skipped,
            }
        }
        targets.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(report(Some(root), targets, status))
    }

    #[cfg(test)]
    pub(crate) mod tests {
        use super::*;
        use std::{fs::FileTimes, os::windows::fs::FileTimesExt};

        pub(crate) fn database(path: &Path) {
            #[link(name = "msi")]
            unsafe extern "system" {
                fn MsiDatabaseCommit(handle: u32) -> u32;
            }
            let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let mut handle = 0;
            // SAFETY: mode 3 creates a new temporary fixture, without installing it.
            unsafe {
                assert_eq!(
                    MsiOpenDatabaseW(name.as_ptr(), ptr::without_provenance(3), &mut handle),
                    0
                );
                assert_eq!(MsiDatabaseCommit(handle), 0);
                assert_eq!(MsiCloseHandle(handle), 0);
            }
        }

        pub(crate) fn date(path: &Path, created: SystemTime, modified: SystemTime) {
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(FileTimes::new().set_created(created).set_modified(modified))
                .unwrap();
        }

        #[test]
        #[ignore = "native Windows acceptance for an account with a configured Downloads folder"]
        fn resolve_current_downloads_without_listing_entries() {
            let root = known_folder().expect("current user's verified Downloads known folder");
            assert!(root.is_absolute() && root.parent().is_some());
            let profile = shell_folder(&FOLDERID_Profile).expect("current Windows profile");
            assert_eq!(overview_folder(Some(&profile)).unwrap(), root);
            println!("Verified Downloads location: {}", root.display());
        }

        #[test]
        fn downloads_registration_accepts_terminal_padding_and_rejects_embedded_text() {
            let root = Path::new(r"C:\fixtures\redirected");
            let mut units: Vec<_> = root.as_os_str().encode_wide().collect();
            assert!(decode_registered_folder(&units).is_err());
            units.push(0);
            assert_eq!(decode_registered_folder(&units).unwrap(), root);
            units.push(0);
            assert_eq!(decode_registered_folder(&units).unwrap(), root);
            units.extend([b'x' as u16, 0]);
            assert!(decode_registered_folder(&units).is_err());
        }

        #[test]
        fn direct_installer_is_unchecked_and_both_dates_must_reach_fourteen_days() {
            let tmp = crate::test_support::tempdir().unwrap();
            let root = tmp.path().join("redirected à 下载");
            fs::create_dir(&root).unwrap();
            let path = root.join("package.dat");
            database(&path);
            let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
            let boundary = now - AGE;
            date(&path, boundary, boundary);
            let approved = candidate(&root, &path, now).unwrap().unwrap();
            assert!(!approved.selected_by_default);
            for (created, modified) in [
                (boundary, boundary + Duration::from_millis(1)),
                (boundary + Duration::from_millis(1), boundary),
            ] {
                date(&path, created, modified);
                assert!(candidate(&root, &path, now).unwrap().is_none());
            }
            date(&path, boundary, boundary);
            assert_eq!(
                candidate(&root, &path, now).unwrap().unwrap().id,
                approved.id
            );
            let discarded = tmp.path().join("original");
            fs::rename(&path, &discarded).unwrap();
            fs::copy(&discarded, &path).unwrap();
            date(&path, boundary, boundary);
            assert_ne!(
                candidate(&root, &path, now).unwrap().unwrap().id,
                approved.id
            );
            let false_msi = root.join("renamed.msi");
            fs::write(&false_msi, b"not a Windows Installer file").unwrap();
            date(&false_msi, boundary, boundary);
            assert!(candidate(&root, &false_msi, now).unwrap().is_none());
            let sub = root.join("nested");
            fs::create_dir(&sub).unwrap();
            let nested = sub.join("also.msi");
            fs::copy(&path, &nested).unwrap();
            date(&nested, boundary, boundary);
            assert!(candidate(&root, &nested, now).is_err());
            assert!(candidate(&root, &root, now).is_err());
        }
    }
}
