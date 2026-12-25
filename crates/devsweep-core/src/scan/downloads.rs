//! Explicit review of direct children of the Windows Downloads known folder.
use std::path::Path;

use anyhow::{Result, bail};

use super::ScanReportRunOutcome;
use crate::{
    model::{
        CLEANUP_PLAN_VERSION, ScanCoverage, ScanCoverageScope, ScanCoverageStatus, ScanHealth,
        ScanPreviewSnapshot, ScanReport, TargetId, UntrustedPlan, UntrustedTarget,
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
    scan_internal(cancel, None)
}

/// Reads Downloads incrementally when a caller explicitly selects this scope.
///
/// Publishes cumulative display-only `ScanPreviewSnapshot` observations at
/// throttled intervals without constructing a `CleanupPlan` or exposing
/// cleanup intent, action, reversibility, or default selection fields.
pub fn scan_with_progress(
    cancel: Option<&dyn CancelObserver>,
    on_progress: &mut dyn FnMut(ScanPreviewSnapshot),
) -> Result<ScanReportRunOutcome> {
    scan_internal(cancel, Some(on_progress))
}

fn scan_internal(
    cancel: Option<&dyn CancelObserver>,
    on_progress: Option<&mut dyn FnMut(ScanPreviewSnapshot)>,
) -> Result<ScanReportRunOutcome> {
    if cancel.is_some_and(CancelObserver::is_cancel_requested) {
        return Ok(ScanReportRunOutcome::Canceled);
    }
    #[cfg(windows)]
    {
        let root = match native::known_folder() {
            Ok(root) => root,
            Err(_) => return Ok(report(None, Vec::new(), ScanCoverageStatus::Failed)),
        };
        native::scan_root_with_progress(&root, cancel, on_progress)
    }
    #[cfg(not(windows))]
    {
        let _ = on_progress;
        Ok(report(None, Vec::new(), ScanCoverageStatus::Unsupported))
    }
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
        model::{
            CleanupIntent, Ecosystem, Evidence, RiskLevel, ScanPreviewDisposition,
            ScanPreviewTarget, Scope, TargetKind,
        },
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

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum PublishOutcome {
        Published,
        Canceled,
    }

    fn preview_target_from_verified(target: &UntrustedTarget) -> ScanPreviewTarget {
        ScanPreviewTarget {
            id: target.id.clone(),
            scope: target.scope.clone(),
            ecosystem: target.ecosystem.clone(),
            kind: target.kind.clone(),
            path: target.path.clone(),
            estimated_bytes: target.estimated_bytes,
            size_complete: target.size_complete,
            sizing_warnings: target.sizing_warnings.clone(),
            last_modified: target.last_modified,
            risk: target.risk.clone(),
            disposition: ScanPreviewDisposition::Candidate,
            evidence: target.evidence.clone(),
        }
    }

    fn preview_snapshot(targets: &[UntrustedTarget]) -> Result<ScanPreviewSnapshot> {
        crate::scan::validate_preview_target_ids(targets.iter().map(|target| &target.id))?;
        let mut ordered: Vec<&UntrustedTarget> = targets.iter().collect();
        ordered.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(ScanPreviewSnapshot::from_targets(
            ordered
                .into_iter()
                .map(preview_target_from_verified)
                .collect(),
        ))
    }

    fn publish_preview(
        targets: &[UntrustedTarget],
        cancel: Option<&dyn CancelObserver>,
        callback: &mut dyn FnMut(ScanPreviewSnapshot),
    ) -> Result<PublishOutcome> {
        if cancel.is_some_and(CancelObserver::is_cancel_requested) {
            return Ok(PublishOutcome::Canceled);
        }
        let snapshot = preview_snapshot(targets)?;
        callback(snapshot);
        if cancel.is_some_and(CancelObserver::is_cancel_requested) {
            return Ok(PublishOutcome::Canceled);
        }
        Ok(PublishOutcome::Published)
    }

    pub(super) fn scan_root_with_progress(
        root: &Path,
        cancel: Option<&dyn CancelObserver>,
        mut on_progress: Option<&mut dyn FnMut(ScanPreviewSnapshot)>,
    ) -> Result<ScanReportRunOutcome> {
        let mut targets = Vec::new();
        let mut status = ScanCoverageStatus::Complete;
        if cancel.is_some_and(CancelObserver::is_cancel_requested) {
            return Ok(ScanReportRunOutcome::Canceled);
        }
        let Ok(entries) = root_identity(root).and_then(|_| Ok(fs::read_dir(root)?)) else {
            return Ok(report(Some(root), targets, ScanCoverageStatus::Failed));
        };
        let start = Instant::now();
        let mut last_discovery: Option<Instant> = None;
        let mut published_count = 0usize;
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
                Ok(Some(target)) => {
                    targets.push(target);
                    if let Some(callback) = on_progress.as_mut() {
                        let due = last_discovery.is_none_or(|last| {
                            Instant::now().saturating_duration_since(last)
                                >= crate::scan::SCAN_PUBLICATION_INTERVAL
                        });
                        if due {
                            if publish_preview(&targets, cancel, *callback)?
                                == PublishOutcome::Canceled
                            {
                                return Ok(ScanReportRunOutcome::Canceled);
                            }
                            published_count = targets.len();
                            last_discovery = Some(Instant::now());
                        }
                    }
                }
                Ok(None) => (),
                Err(_) => status = ScanCoverageStatus::Skipped,
            }
        }
        if cancel.is_some_and(CancelObserver::is_cancel_requested) {
            return Ok(ScanReportRunOutcome::Canceled);
        }
        if let Some(callback) = on_progress.as_mut()
            && targets.len() > published_count
            && publish_preview(&targets, cancel, *callback)? == PublishOutcome::Canceled
        {
            return Ok(ScanReportRunOutcome::Canceled);
        }
        if cancel.is_some_and(CancelObserver::is_cancel_requested) {
            return Ok(ScanReportRunOutcome::Canceled);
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

        struct FixtureFolderReset;
        impl Drop for FixtureFolderReset {
            fn drop(&mut self) {
                set_fixture_folder(None);
            }
        }

        struct CountingCancelObserver(std::sync::atomic::AtomicUsize);
        impl CancelObserver for CountingCancelObserver {
            fn is_cancel_requested(&self) -> bool {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                false
            }
        }

        struct CancelAfter(std::sync::atomic::AtomicUsize);
        impl CancelObserver for CancelAfter {
            fn is_cancel_requested(&self) -> bool {
                loop {
                    let current = self.0.load(std::sync::atomic::Ordering::SeqCst);
                    let Some(next) = current.checked_sub(1) else {
                        return true;
                    };
                    if self
                        .0
                        .compare_exchange(
                            current,
                            next,
                            std::sync::atomic::Ordering::SeqCst,
                            std::sync::atomic::Ordering::SeqCst,
                        )
                        .is_ok()
                    {
                        return false;
                    }
                }
            }
        }

        fn assert_no_cleanup_authority_keys(value: &serde_json::Value) {
            const FORBIDDEN: &[&str] = &[
                "intent",
                "action",
                "selected_by_default",
                "reversible",
                "version",
            ];
            match value {
                serde_json::Value::Object(map) => {
                    for (key, nested) in map {
                        assert!(
                            !FORBIDDEN.contains(&key.as_str()),
                            "unexpected cleanup authority key {key} in preview snapshot"
                        );
                        assert_no_cleanup_authority_keys(nested);
                    }
                }
                serde_json::Value::Array(items) => {
                    for nested in items {
                        assert_no_cleanup_authority_keys(nested);
                    }
                }
                _ => (),
            }
        }

        fn old_installer_fixture(root: &Path, name: &str) -> PathBuf {
            let path = root.join(name);
            database(&path);
            let old = SystemTime::now() - Duration::from_secs(16 * 86400);
            date(&path, old, old);
            path
        }

        #[test]
        fn downloads_scan_with_progress_accumulates_and_omits_cleanup_authority() {
            let tmp = crate::test_support::tempdir().unwrap();
            let root = tmp.path().join("downloads-progress");
            fs::create_dir(&root).unwrap();
            let alpha = old_installer_fixture(&root, "alpha.msi");
            let zeta = old_installer_fixture(&root, "zeta.msi");
            let ignored = root.join("ignored.msi");
            fs::write(&ignored, b"not an installer").unwrap();
            let old = SystemTime::now() - Duration::from_secs(16 * 86400);
            date(&ignored, old, old);

            set_fixture_folder(Some(root.clone()));
            let _reset = FixtureFolderReset;

            let cancel = crate::process::FlagCancelObserver::new();
            let mut snapshots = Vec::new();
            let ScanReportRunOutcome::Completed(report) =
                scan_with_progress(Some(&cancel), &mut |snapshot| snapshots.push(snapshot))
                    .unwrap()
            else {
                panic!("expected completed Downloads scan");
            };

            assert!(snapshots.len() >= 2);
            assert_eq!(snapshots[0].targets.len(), 1);
            assert_eq!(snapshots.last().unwrap().targets.len(), 2);
            for window in snapshots.windows(2) {
                assert!(window[0].targets.len() < window[1].targets.len());
            }
            for snapshot in &snapshots {
                let paths: Vec<_> = snapshot.targets.iter().map(|t| &t.path).collect();
                let mut sorted = paths.clone();
                sorted.sort();
                assert_eq!(paths, sorted);
                assert_eq!(snapshot.totals.target_count, snapshot.targets.len() as u64);
                assert_eq!(
                    snapshot.totals.verified_bytes,
                    snapshot
                        .targets
                        .iter()
                        .map(|target| target.estimated_bytes)
                        .sum::<u64>()
                );
                assert_eq!(snapshot.totals.partial_lower_bound_bytes, 0);
                assert_eq!(snapshot.totals.unknown_target_count, 0);
                assert!(
                    snapshot
                        .targets
                        .iter()
                        .all(|target| target.disposition == ScanPreviewDisposition::Candidate)
                );
                assert_no_cleanup_authority_keys(&serde_json::to_value(snapshot).unwrap());
            }

            let final_snapshot = snapshots.last().unwrap();
            assert_eq!(report.plan.targets.len(), 2);
            assert_eq!(report.health.coverage.len(), 1);
            assert_eq!(
                report.health.coverage[0].status,
                ScanCoverageStatus::Complete
            );
            assert_eq!(report.health.coverage[0].target_count, 2);
            let expected_paths = vec![Some(alpha), Some(zeta)];
            assert_eq!(
                report
                    .plan
                    .targets
                    .iter()
                    .map(|target| target.path.clone())
                    .collect::<Vec<_>>(),
                expected_paths
            );
            assert_eq!(
                final_snapshot
                    .targets
                    .iter()
                    .map(|target| target.id.clone())
                    .collect::<Vec<_>>(),
                report
                    .plan
                    .targets
                    .iter()
                    .map(|target| target.id.clone())
                    .collect::<Vec<_>>()
            );

            // Backward-compatible no-callback entry matches coverage, ordering, and IDs.
            let ScanReportRunOutcome::Completed(legacy) = scan(None).unwrap() else {
                panic!("expected completed legacy Downloads scan");
            };
            assert_eq!(legacy.health.coverage, report.health.coverage);
            assert_eq!(
                legacy
                    .plan
                    .targets
                    .iter()
                    .map(|target| (&target.id, &target.path))
                    .collect::<Vec<_>>(),
                report
                    .plan
                    .targets
                    .iter()
                    .map(|target| (&target.id, &target.path))
                    .collect::<Vec<_>>()
            );
        }

        #[test]
        fn downloads_scan_with_progress_cancels_when_callback_cancels_single_installer() {
            let tmp = crate::test_support::tempdir().unwrap();
            let root = tmp.path().join("downloads-cancel-callback");
            fs::create_dir(&root).unwrap();
            old_installer_fixture(&root, "single.msi");

            set_fixture_folder(Some(root));
            let _reset = FixtureFolderReset;

            let cancel = crate::process::FlagCancelObserver::new();
            let mut snapshots = Vec::new();
            let outcome = scan_with_progress(Some(&cancel), &mut |snapshot| {
                snapshots.push(snapshot);
                cancel.request_cancel();
            })
            .unwrap();

            assert_eq!(snapshots.len(), 1);
            assert_eq!(snapshots[0].targets.len(), 1);
            assert_eq!(outcome, ScanReportRunOutcome::Canceled);
        }

        #[test]
        fn downloads_scan_checks_cancel_boundaries_and_rejects_invalid_preview_ids() {
            let tmp = crate::test_support::tempdir().unwrap();
            let root = tmp.path().join("downloads-cancel-boundaries");
            fs::create_dir(&root).unwrap();
            let path = old_installer_fixture(&root, "boundary.msi");

            set_fixture_folder(Some(root.clone()));
            let _reset = FixtureFolderReset;

            let pre_canceled = crate::process::FlagCancelObserver::new();
            pre_canceled.request_cancel();
            assert_eq!(
                scan(Some(&pre_canceled)).unwrap(),
                ScanReportRunOutcome::Canceled
            );
            let mut invoked = false;
            assert_eq!(
                scan_with_progress(Some(&pre_canceled), &mut |_| invoked = true).unwrap(),
                ScanReportRunOutcome::Canceled
            );
            assert!(!invoked);

            // Measure checks in an uncanceled no-callback run, then cancel on the final post-loop check.
            let counter = CountingCancelObserver(std::sync::atomic::AtomicUsize::new(0));
            let ScanReportRunOutcome::Completed(completed) =
                scan_root_with_progress(&root, Some(&counter), None).unwrap()
            else {
                panic!("expected uncanceled scan_root_with_progress to complete");
            };
            assert_eq!(completed.plan.targets.len(), 1);
            let total_checks = counter.0.load(std::sync::atomic::Ordering::SeqCst);
            assert!(total_checks >= 2);
            let cancel_last = CancelAfter(std::sync::atomic::AtomicUsize::new(total_checks - 1));
            assert_eq!(
                scan_root_with_progress(&root, Some(&cancel_last), None).unwrap(),
                ScanReportRunOutcome::Canceled
            );

            let valid = candidate(&root, &path, SystemTime::now())
                .unwrap()
                .expect("fixture installer candidate");
            assert!(preview_snapshot(&[valid.clone(), valid.clone()]).is_err());
            let mut blank = valid;
            blank.id = TargetId::new("   ");
            assert!(preview_snapshot(&[blank]).is_err());
        }
    }
}
