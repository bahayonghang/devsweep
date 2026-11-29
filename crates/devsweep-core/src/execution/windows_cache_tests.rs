// Included inside execution::tests to reuse recording runners, never system trash.
#[cfg(windows)]
mod windows_cache_pipeline {
    use super::*;
    use crate::{
        model::{CleanupIntent, ScanReport},
        plan::validate_plan,
        rules::windows_caches::{OwnerState, with_owner_state_for_test},
        scan::{ScanOptions, Sweeper},
    };
    use std::{
        collections::BTreeMap,
        os::windows::fs::{MetadataExt, OpenOptionsExt},
        process::Command,
        time::{Duration, SystemTime},
    };
    use sha2::{Digest, Sha256};

    const CHILD: &str = "DEVSWEEP_WINDOWS_CACHE_PIPELINE_FIXTURE";
    const TEST: &str = "execution::tests::windows_cache_pipeline::real_scan_saved_plan_preview_and_recorded_execution";

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn old(path: &Path) {
        fs::OpenOptions::new()
            .write(true)
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_modified(SystemTime::now() - Duration::from_secs(9 * 24 * 60 * 60)),
            )
            .unwrap();
    }

    // Fix every timestamp observed by the ten-family parity fixture. Future-dated
    // recent files also stay ineligible in a separate, real CLI process.
    fn freeze_cache_fixture(root: &Path) {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_100_000_000);
        let stale = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        crate::rules::windows_caches::set_fixture_cache_clock(now);
        let mut pending = vec![root.join("Local"), root.join("Roaming")];
        while let Some(path) = pending.pop() {
            if path.is_dir() {
                pending.extend(fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
            }
            let recent = path.ends_with("recent.tmp") || path.ends_with("recent-child.tmp");
            fs::OpenOptions::new()
                .write(true)
                .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS)
                .open(&path)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(if recent { now } else { stale }))
                .unwrap();
        }
    }

    fn make_fixture(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let local = root.join("Local");
        let roaming = root.join("Roaming");
        let mut approved = Vec::new();
        let mut retained = Vec::new();
        for vendor in ["Google/Chrome", "Microsoft/Edge"] {
            let data = local.join(vendor).join("User Data");
            write(
                &data.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":{},"Profile 1":{}}}}"#,
            );
            for profile in ["Default", "Profile 1"] {
                let profile = data.join(profile);
                write(&profile.join("Preferences"), "{}");
                for cache in ["Cache", "Code Cache", "GPUCache"] {
                    let path = profile.join(cache);
                    write(&path.join("payload"), "cache fixture");
                    approved.push(path);
                }
                for name in [
                    "Cookies",
                    "Login Data",
                    "History",
                    "IndexedDB/data",
                    "Local Storage/data",
                    "Service Worker/data",
                ] {
                    let path = profile.join(name);
                    write(&path, "retained sentinel");
                    retained.push(path);
                }
            }
            let unregistered = data.join("Unregistered/Cache/payload");
            write(&unregistered, "retained sentinel");
            retained.push(unregistered);
        }
        write(
            &roaming.join("Mozilla/Firefox/profiles.ini"),
            "[Profile0]\nIsRelative=1\nPath=Profiles/a.default\n",
        );
        let history = roaming.join("Mozilla/Firefox/Profiles/a.default/places.sqlite");
        write(&history, "retained sentinel");
        retained.push(history);
        let firefox = local.join("Mozilla/Firefox/Profiles/a.default/cache2");
        write(&firefox.join("entries/payload"), "cache fixture");
        approved.push(firefox);
        for (name, install, exe, application) in [
            ("Code", "Microsoft VS Code", "Code.exe", "code"),
            ("Cursor", "cursor", "Cursor.exe", "cursor"),
        ] {
            let data = roaming.join(name);
            for cache in ["Cache", "Code Cache", "GPUCache", "CachedData"] {
                let path = data.join(cache);
                write(&path.join("payload"), "cache fixture");
                approved.push(path);
            }
            for name in [
                "User/globalStorage/state.vscdb",
                "User/workspaceStorage/agent-session",
                "Backups/document",
                "extensions/manifest",
            ] {
                let path = data.join(name);
                write(&path, "retained sentinel");
                retained.push(path);
            }
            let installation = local.join("Programs").join(install);
            write(
                &installation.join(exe),
                "installation marker; never executed",
            );
            write(
                &installation.join("resources/app/product.json"),
                &format!("{{\"applicationName\":\"{application}\"}}"),
            );
        }
        let temp = local.join("Temp");
        let stale = temp.join("stale.tmp");
        write(&stale, "cache fixture");
        old(&stale);
        approved.push(stale);
        for name in ["recent.tmp", "old-parent/recent-child.tmp"] {
            let path = temp.join(name);
            write(&path, "retained sentinel");
            retained.push(path);
        }
        old(&temp.join("old-parent"));
        let secret = temp.join("credentials/.NPMRC");
        write(&secret, "retained sentinel");
        old(&secret);
        old(&temp.join("credentials"));
        retained.push(secret);
        (approved, retained)
    }

    fn scan() -> ScanReport {
        let project =
            PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap())
                .join("project");
        let report = Sweeper::default()
            .full_scan_report(
                &ScanOptions {
                    include_projects: project.is_dir(),
                    include_global: true,
                    roots: project.is_dir().then_some(project).into_iter().collect(),
                },
                &mut |_| {},
            )
            .expect("real production global scan");
        serde_json::from_slice(&serde_json::to_vec(&report).unwrap())
            .expect("saved report roundtrip")
    }

    fn request(
        selected: Vec<TargetId>,
        execute: bool,
        digest: Option<ConfirmationDigest>,
        root: &Path,
    ) -> ExecutionRequest {
        ExecutionRequest {
            selected,
            execute,
            expected_digest: digest,
            audit_log: Some(root.join("audit.jsonl")),
            cancel: None,
        }
    }

    #[test]
    fn downloads_saved_plan_revalidates_at_dispatch() {
        use crate::scan::downloads::{
            self,
            fixture::{database, date},
            set_fixture_folder,
        };
        let tmp = crate::test_support::tempdir().unwrap();
        let folder = tmp.path().join("redirected downloads");
        fs::create_dir(&folder).unwrap();
        set_fixture_folder(Some(folder.clone()));
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                set_fixture_folder(None);
            }
        }
        let _reset = Reset;
        let target = folder.join("bundle.data");
        database(&target);
        let old = SystemTime::now() - Duration::from_secs(16 * 86400);
        date(&target, old, old);
        let crate::scan::ScanReportRunOutcome::Completed(report) = downloads::scan(None).unwrap()
        else {
            panic!("canceled")
        };
        assert_eq!(report.plan.targets.len(), 1);
        let saved = tmp.path().join("saved.json");
        fs::write(&saved, serde_json::to_vec(&report.plan).unwrap()).unwrap();
        let plan =
            validate_plan(&serde_json::from_slice(&fs::read(saved).unwrap()).unwrap()).unwrap();
        let selected = vec![report.plan.targets[0].id.clone()];
        let trash = IsolatedRenameTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash.clone());
        let preview =
            || executor.run_plan(&plan, request(selected.clone(), false, None, tmp.path()));
        let digest = preview().unwrap().confirmation_digest;
        let confirmed = || request(selected.clone(), true, Some(digest.clone()), tmp.path());
        let mut protections = UserProtectionList::empty_in_memory_for_tests_only();
        protections.add(&folder).unwrap();
        let protected = test_executor(RecordingCommandRunner::default(), trash.clone())
            .with_safety_policy(SafetyPolicy::from_user_list(protections));
        let refusal = protected.run_plan(&plan, confirmed()).unwrap();
        assert_eq!(refusal.failed, 1);
        assert!(matches!(&refusal.outcomes[0].status, OutcomeStatus::Failed { message }
            if message.contains("user-protected")));
        assert!(trash.destinations().is_empty() && target.is_file());

        let bytes = fs::read(&target).unwrap();
        fs::write(&target, vec![0; bytes.len()]).unwrap();
        date(&target, old, old);
        assert!(executor.run_plan(&plan, confirmed()).is_err());
        fs::write(&target, bytes).unwrap();
        date(&target, old, old);
        let held = fs::File::open(&target).unwrap();
        assert!(executor.run_plan(&plan, confirmed()).is_err());
        drop(held);
        let uninspectable = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&target)
            .unwrap();
        assert!(executor.run_plan(&plan, confirmed()).is_err());
        drop(uninspectable);
        date(&target, old, SystemTime::now());
        assert!(preview().is_err());
        assert!(executor.run_plan(&plan, confirmed()).is_err());
        assert!(trash.destinations().is_empty() && target.is_file());
        date(&target, old, old);
        let backup = tmp.path().join("original");
        fs::rename(&target, &backup).unwrap();
        fs::copy(&backup, &target).unwrap();
        date(&target, old, old);
        assert!(executor.run_plan(&plan, confirmed()).is_err());
        fs::remove_file(&target).unwrap();
        fs::rename(backup, &target).unwrap();
        set_fixture_folder(Some(tmp.path().to_owned()));
        assert!(executor.run_plan(&plan, confirmed()).is_err());
        set_fixture_folder(Some(folder));
        struct HoldOnStart {
            path: PathBuf,
            handle: Option<fs::File>,
        }
        impl JournalIo for HoldOnStart {
            fn write_line(&mut self, _: &str) -> Result<()> {
                Ok(())
            }
            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
            fn sync_data(&mut self) -> Result<()> {
                self.handle = Some(fs::File::open(&self.path)?);
                Ok(())
            }
        }
        let late = test_executor(RecordingCommandRunner::default(), trash.clone()).with_journal_io(
            Box::new(HoldOnStart {
                path: target.clone(),
                handle: None,
            }),
        );
        assert_eq!(late.run_plan(&plan, confirmed()).unwrap().skipped, 1);
        drop(late);
        assert!(trash.destinations().is_empty() && target.is_file());
        assert_eq!(executor.run_plan(&plan, confirmed()).unwrap().succeeded, 1);
        assert_eq!(trash.destinations().len(), 1);
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn is_reparse(metadata: &fs::Metadata) -> bool {
        metadata.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
    }

    fn file_hashes(roots: &[PathBuf]) -> BTreeMap<PathBuf, String> {
        let mut hashes = BTreeMap::new();
        let mut pending = roots.to_vec();
        while let Some(path) = pending.pop() {
            let metadata = fs::symlink_metadata(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            if is_reparse(&metadata) {
                hashes.insert(path, "reparse".to_string());
                continue;
            }
            if metadata.is_dir() {
                for entry in fs::read_dir(&path).unwrap() {
                    pending.push(entry.unwrap().path());
                }
                continue;
            }
            if metadata.is_file() {
                hashes.insert(path.clone(), sha256_hex(&fs::read(&path).unwrap()));
            }
        }
        hashes
    }

    fn assert_same_hashes(before: &BTreeMap<PathBuf, String>, roots: &[PathBuf]) {
        let after = file_hashes(roots);
        for (path, hash) in before {
            assert_eq!(
                after.get(path),
                Some(hash),
                "fixture bytes changed: {}",
                path.display()
            );
        }
    }

    fn create_junction(link: &Path, target: &Path) -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE},
            Storage::FileSystem::{
                CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
                FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
            },
            System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_REPARSE_POINT},
        };
        const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
        fs::create_dir(link)?;
        let substitute = format!(r"\??\{}", target.display());
        let print_name = target.display().to_string();
        let mut substitute: Vec<u16> = std::ffi::OsStr::new(&substitute).encode_wide().collect();
        let mut print: Vec<u16> = std::ffi::OsStr::new(&print_name).encode_wide().collect();
        substitute.push(0);
        print.push(0);
        let substitute_bytes = u16::try_from((substitute.len() - 1) * 2).unwrap();
        let print_bytes = u16::try_from((print.len() - 1) * 2).unwrap();
        let path_units = substitute.len() + print.len();
        let reparse_data_length = u16::try_from(8 + path_units * 2).unwrap();
        let mut buffer = Vec::with_capacity(8 + usize::from(reparse_data_length));
        buffer.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        buffer.extend_from_slice(&reparse_data_length.to_le_bytes());
        buffer.extend_from_slice(&0u16.to_le_bytes());
        buffer.extend_from_slice(&0u16.to_le_bytes());
        buffer.extend_from_slice(&substitute_bytes.to_le_bytes());
        buffer.extend_from_slice(&u16::try_from(substitute.len() * 2).unwrap().to_le_bytes());
        buffer.extend_from_slice(&print_bytes.to_le_bytes());
        for unit in substitute.into_iter().chain(print) {
            buffer.extend_from_slice(&unit.to_le_bytes());
        }
        let wide: Vec<u16> = link
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: wide is null-terminated for this call. The directory was created above.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let mut returned = 0u32;
        // SAFETY: handle is open, buffer lives for the call, and no output buffer is requested.
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_SET_REPARSE_POINT,
                buffer.as_ptr().cast(),
                u32::try_from(buffer.len()).unwrap(),
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        let error = if ok == 0 {
            Some(std::io::Error::last_os_error())
        } else {
            None
        };
        // SAFETY: handle was returned by CreateFileW above and is closed once.
        unsafe {
            CloseHandle(handle);
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(())
    }

    fn point_junction(link: &Path, target: &Path) {
        if link.symlink_metadata().is_ok() {
            fs::remove_dir_all(link).unwrap();
        }
        fs::create_dir_all(target).unwrap();
        let secret = target.join("secret");
        if !secret.exists() {
            write(&secret, "personal reparse sentinel");
        }
        create_junction(link, target).unwrap_or_else(|error| {
            panic!("junction {} -> {}: {error}", link.display(), target.display())
        });
        assert!(
            is_reparse(&fs::symlink_metadata(link).unwrap()),
            "junction was not a reparse point: {}",
            link.display()
        );
    }

    fn global_scan() -> ScanReport {
        let report = Sweeper::default()
            .full_scan_report(
                &ScanOptions {
                    include_projects: false,
                    include_global: true,
                    roots: Vec::new(),
                },
                &mut |_| {},
            )
            .expect("real production global scan");
        serde_json::from_slice(&serde_json::to_vec(&report).unwrap()).expect("saved report roundtrip")
    }

    fn trash_targets<'a>(
        report: &'a ScanReport,
        rule_id: &str,
    ) -> Vec<&'a crate::model::UntrustedTarget> {
        report
            .plan
            .targets
            .iter()
            .filter(|target| {
                target.rule_id == rule_id
                    && matches!(
                        target.intent,
                        crate::model::CleanupIntent::TrashProjectArtifact { .. }
                    )
            })
            .collect()
    }

    fn refuse_preview(report: &ScanReport, selected: Vec<TargetId>, root: &Path) {
        let validated = validate_plan(&report.plan).expect("production trust boundary");
        let command = RecordingCommandRunner::default();
        let trash = RecordingTrashRunner::default();
        let executor = test_executor(command.clone(), trash.clone());
        let preview = executor
            .run_plan(
                &validated,
                request(selected.clone(), false, None, root),
            )
            .expect("live preview");
        assert!(trash.paths().is_empty());
        let stale = executor
            .run_plan(
                &validated,
                request(
                    selected,
                    true,
                    Some(ConfirmationDigest::new("stale-preview-digest")),
                    root,
                ),
            )
            .expect_err("stale preview digest refuses before action");
        assert!(
            stale.to_string().contains("stale"),
            "refused preview error: {stale}"
        );
        assert!(trash.paths().is_empty());
        assert!(command.requests().is_empty());
        let _ = preview;
    }

    #[test]
    fn real_scan_saved_plan_preview_and_recorded_execution() {
        // Child processes create fixture files too; own them as the user.
        crate::test_support::own_new_objects_as_current_user();
        let Some(scenario) = std::env::var_os(CHILD) else {
            // Environment belongs only to each child. Parallel tests never see it.
            for scenario in [
                "positive",
                "busy",
                "unknown",
                "owner-drift",
                "profile-drift",
                "secret-drift",
                "tampered",
                "unsafe-root",
            ] {
                let fixture = crate::test_support::tempdir().unwrap();
                let root = fixture.path();
                fs::create_dir_all(root.join("Local/Temp")).unwrap();
                fs::create_dir_all(root.join("home")).unwrap();
                let mut child = Command::new(std::env::current_exe().unwrap());
                child
                    .args(["--exact", TEST, "--nocapture"])
                    .env_clear()
                    .env(CHILD, scenario)
                    .env("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT", root)
                    .env("USERPROFILE", root.join("home"))
                    .env("HOME", root.join("home"))
                    .env("LOCALAPPDATA", root.join("Local"))
                    .env("APPDATA", root.join("Roaming"))
                    .env("TEMP", root.join("Local/Temp"))
                    .env("TMP", root.join("Local/Temp"))
                    .env("PATH", root.join("no-tools"))
                    .current_dir(root);
                for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
                    if let Some(value) = std::env::var_os(key) {
                        child.env(key, value);
                    }
                }
                let output = child.output().expect("isolated native test child");
                assert!(
                    output.status.success(),
                    "{scenario}: {}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return;
        };
        let scenario = scenario.to_str().unwrap();
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        let (mut approved, mut retained) = make_fixture(&root);
        let preview_channels = [
            ("Google/Chrome Beta", "windows.chrome_beta.cache"),
            ("Google/Chrome SxS", "windows.chrome_canary.cache"),
            ("Microsoft/Edge Beta", "windows.edge_beta.cache"),
            ("Microsoft/Edge Dev", "windows.edge_dev.cache"),
        ];
        for (vendor, _) in preview_channels {
            let data = root.join("Local").join(vendor).join("User Data");
            write(
                &data.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":{}}}}"#,
            );
            write(&data.join("Default/Preferences"), "{}");
            for leaf in ["Cache", "Code Cache"] {
                let path = data.join("Default").join(leaf);
                write(&path.join("payload"), "cache fixture");
                approved.push(path);
            }

            for name in ["GPUCache/payload", "ShaderCache/payload", "Sessions/session", "Cookies"] {
                let sentinel = data.join("Default").join(name);
                write(&sentinel, "retained sentinel");
                retained.push(sentinel);
            }
        }
        if scenario == "unsafe-root" {
            let malformed = root.join("Local/Google/Chrome/User Data/Default/Cache");
            fs::remove_dir_all(&malformed).unwrap(); // Disposable fixture only.
            fs::write(&malformed, "retained malformed cache").unwrap();
            approved.retain(|path| path != &malformed);
            write(&root.join("project/tox.ini"), "[tox]");
            let healthy_project = root.join("project/.pytest_cache");
            write(&healthy_project.join("payload"), "cache fixture");
            approved.push(healthy_project);
        }
        freeze_cache_fixture(&root);
        let owner = match scenario {
            "busy" => OwnerState::Busy,
            "unknown" => OwnerState::Unknown,
            _ => OwnerState::Idle,
        };
        with_owner_state_for_test(owner, || {
            let tracked = approved
                .iter()
                .chain(retained.iter())
                .cloned()
                .collect::<Vec<_>>();
            let before = file_hashes(&tracked);
            let report = scan();
            let all = validate_plan(&report.plan)
                .expect("every observed row survives real registry validation");
            assert_eq!(all.targets().len(), report.plan.targets.len());
            assert!(
                scenario == "unsafe-root"
                    || report
                        .plan
                        .targets
                        .iter()
                        .all(|target| !target.selected_by_default)
            );
            if scenario == "unsafe-root" {
                assert!(
                    !report.health.is_complete(),
                    "unreadable cache must not become an empty complete scan"
                );
                assert!(
                    !report.plan.targets.is_empty(),
                    "partial provider failure must keep the healthy sibling target"
                );
                let malformed = root.join("Local/Google/Chrome/User Data/Default/Cache");
                assert!(
                    !report
                        .plan
                        .targets
                        .iter()
                        .any(|target| target.path.as_ref() == Some(&malformed))
                );
                let coverage = report
                    .health
                    .coverage
                    .iter()
                    .find(|unit| unit.id == "windows.chrome.cache")
                    .unwrap();
                assert_eq!(
                    coverage.status,
                    crate::model::ScanCoverageStatus::OwnershipUnknown
                );
                assert!(coverage.detail.contains("not a directory"));
                assert!(
                    report
                        .health
                        .diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.path == malformed
                            && diagnostic.detail.contains("not a directory"))
                );
                assert!(report.plan.targets.iter().any(|target| target.path.as_ref()
                    == Some(&root.join("Local/Google/Chrome/User Data/Profile 1/Cache"))));
                assert_eq!(
                    fs::read_to_string(&malformed).unwrap(),
                    "retained malformed cache"
                );
            }
            if matches!(scenario, "busy" | "unknown") {
                let app_targets = report
                    .plan
                    .targets
                    .iter()
                    .filter(|target| {
                        target.rule_id.starts_with("windows.")
                            && target.rule_id != "windows.user_temp.stale"
                    })
                    .collect::<Vec<_>>();
                assert_eq!(app_targets.len(), 21);
                assert!(
                    app_targets
                        .iter()
                        .all(|target| matches!(target.intent, CleanupIntent::InspectOnly { .. }))
                );
                let expected = if scenario == "busy" {
                    crate::model::ScanCoverageStatus::Busy
                } else {
                    crate::model::ScanCoverageStatus::OwnershipUnknown
                };
                for (_, rule) in preview_channels {
                    assert!(!app_targets.iter().any(|target| target.rule_id == rule));
                    let unit = report.health.coverage.iter()
                        .find(|unit| unit.id == rule)
                        .unwrap();
                    assert_eq!(unit.status, expected);
                    assert_eq!(unit.target_count, 0);
                    assert!(unit.detail.contains("rescan"));
                }
                assert!(
                    report
                        .health
                        .coverage
                        .iter()
                        .filter(|unit| {
                            matches!(
                                unit.id.as_str(),
                                "windows.chrome.cache"
                                    | "windows.edge.cache"
                                    | "windows.firefox.cache"
                                    | "windows.vscode.cache"
                                    | "windows.cursor.cache"
                            )
                        })
                        .all(|unit| unit.status == expected)
                );
                let reviewed_id = &app_targets[0].id;
                let reviewed = Sweeper::default()
                    .full_scan_report_rescanning_target(
                        &ScanOptions {
                            include_projects: false,
                            include_global: true,
                            roots: vec![],
                        },
                        reviewed_id,
                        &mut |_| {},
                    )
                    .expect("reviewed Windows cache size uses the real report pipeline");
                validate_plan(&reviewed.plan).expect("reviewed inspect rows remain representable");
                let target = reviewed
                    .plan
                    .targets
                    .iter()
                    .find(|target| &target.id == reviewed_id)
                    .unwrap();
                assert!(matches!(target.intent, CleanupIntent::InspectOnly { .. }));
                assert!(!target.selected_by_default);
                assert!(target.size_complete);
                let reason = if scenario == "busy" {
                    "application is running"
                } else {
                    "activity could not be verified"
                };
                assert!(
                    target
                        .sizing_warnings
                        .iter()
                        .any(|warning| warning.detail.contains(reason)),
                    "reviewed sizing must preserve the current eligibility refusal: {:?}",
                    target.sizing_warnings
                );
            } else {
                let mut plan = report.plan.clone();
                plan.targets
                    .retain(|target| !matches!(target.intent, CleanupIntent::InspectOnly { .. }));
                assert_eq!(
                    plan.targets.len(),
                    approved.len(),
                    "the positive fixture must contain precisely the approved cache paths"
                );
                let plan = serde_json::from_slice(&serde_json::to_vec(&plan).unwrap())
                    .expect("saved v2 plan");
                let validated = validate_plan(&plan).expect("production trust boundary");
                let selected = validated
                    .targets()
                    .iter()
                    .map(|target| target.target().id.clone())
                    .collect::<Vec<_>>();
                let command = RecordingCommandRunner::default();
                let trash = RecordingTrashRunner::default();
                let executor = test_executor(command.clone(), trash.clone());
                let preview = executor
                    .run_plan(&validated, request(selected.clone(), false, None, &root))
                    .expect("live preview");
                assert!(trash.paths().is_empty());
                if scenario == "tampered" {
                    let mut altered: crate::model::UntrustedPlan = plan;
                    altered.targets[0].path = Some(root.join("Roaming/Code/User"));
                    assert!(
                        validate_plan(&altered).is_err(),
                        "profile/state root cannot inherit cache authority"
                    );
                } else {
                    if scenario == "profile-drift" {
                        write(
                            &root.join("Local/Google/Chrome/User Data/Local State"),
                            "{}",
                        );
                    } else if scenario == "secret-drift" {
                        write(
                            &root.join("Local/Google/Chrome/User Data/Default/Cache/.NETRC"),
                            "retained sentinel",
                        );
                    }
                    let run = || {
                        executor.run_plan(
                            &validated,
                            request(
                                selected,
                                true,
                                Some(preview.confirmation_digest.clone()),
                                &root,
                            ),
                        )
                    };
                    let outcome = if scenario == "owner-drift" {
                        with_owner_state_for_test(OwnerState::Busy, run)
                    } else {
                        run()
                    };
                    if matches!(scenario, "positive" | "unsafe-root") {
                        let outcome = outcome.expect("approved fake dispatch");
                        assert_eq!(outcome.succeeded, approved.len());
                        let mut actual = trash
                            .paths()
                            .iter()
                            .map(|path| crate::filesystem::normalize_absolute_path(path).unwrap())
                            .collect::<Vec<_>>();
                        let mut expected = approved
                            .iter()
                            .map(|path| crate::filesystem::normalize_absolute_path(path).unwrap())
                            .collect::<Vec<_>>();
                        actual.sort();
                        expected.sort();
                        assert_eq!(actual, expected);
                    } else {
                        assert!(outcome.is_err(), "live drift refuses before any action");
                        assert!(trash.paths().is_empty());
                    }
                }
                assert!(command.requests().is_empty());
            }
            assert_same_hashes(&before, &tracked);
        });
        for path in retained {
            assert_eq!(fs::read_to_string(path).unwrap(), "retained sentinel");
        }
        for path in approved {
            assert!(path.exists(), "recording trash never moves fixture data");
        }
    }

    const CASES: &str = "execution::tests::windows_cache_pipeline::catalogue_omissions_links_and_distinct_totals";
    const CASE_ENV: &str = "DEVSWEEP_WINDOWS_CACHE_CASE";

    fn spawn_case(scenario: &str) {
        spawn_isolated(CASES, CASE_ENV, scenario);
    }

    fn spawn_isolated(test: &str, env_key: &str, scenario: &str) {
        let fixture = crate::test_support::tempdir().unwrap();
        let root = fixture.path();
        fs::create_dir_all(root.join("Local/Temp")).unwrap();
        fs::create_dir_all(root.join("home")).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", test, "--nocapture"])
            .env_clear()
            .env(env_key, scenario)
            .env("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT", root)
            .env("USERPROFILE", root.join("home"))
            .env("HOME", root.join("home"))
            .env("LOCALAPPDATA", root.join("Local"))
            .env("APPDATA", root.join("Roaming"))
            .env("TEMP", root.join("Local/Temp"))
            .env("TMP", root.join("Local/Temp"))
            .env("PATH", root.join("no-tools"))
            .current_dir(root);
        for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
            if let Some(value) = std::env::var_os(key) {
                child.env(key, value);
            }
        }
        if matches!(scenario, "browser" | "catalogue") {
            // Local and Roaming belong to this account when checking Analyze's profile guard.
            child.env("USERPROFILE", root).env("HOME", root);
        }
        let output = child.output().expect("isolated native test child");
        assert!(
            output.status.success(),
            "{scenario}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn shader_occupancy_rechecked_after_preview_and_durable_start() {
        const TEST: &str = "execution::tests::windows_cache_pipeline::shader_occupancy_rechecked_after_preview_and_durable_start";
        const MODE: &str = "DEVSWEEP_SHADER_TEST";
        let Ok(mode) = std::env::var(MODE) else {
            for mode in [
                "deep-lock",
                "query-failure",
                "path-budget",
                "after-start",
                "replaced",
            ] {
                spawn_isolated(TEST, MODE, mode);
            }
            return;
        };
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        let busy = root.join("Local/NVIDIA/DXCache");
        let idle = root.join("Local/NVIDIA/GLCache");
        let file = busy.join("a/b/c/compiled.bin");
        write(&file, "preserve");
        write(&busy.join("side.bin"), "also preserve");
        write(&idle.join("unrelated.bin"), "idle");
        let scan = global_scan();
        let ids: Vec<_> = ["windows.nvidia.dxcache", "windows.nvidia.glcache"]
            .into_iter()
            .map(|rule| trash_targets(&scan, rule)[0].id.clone())
            .collect();
        let validated = validate_plan(&scan.plan).unwrap();
        let digest = confirmation_digest(&validated, &ids).expect("idle preview");
        let trash = RecordingTrashRunner::default();
        let mut executor = test_executor(RecordingCommandRunner::default(), trash.clone());
        let mut handle = None;
        match mode.as_str() {
            "deep-lock" => handle = Some(fs::File::open(&file).unwrap()),
            "query-failure" => {
                handle = Some(
                    fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0)
                        .custom_flags(
                            windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS,
                        )
                        .open(busy.join("a"))
                        .unwrap(),
                );
            }
            "path-budget" => {
                for n in 0..260 {
                    fs::create_dir(busy.join(format!("empty-{n}"))).unwrap();
                }
            }
            "after-start" => {
                struct HoldAfterSync {
                    path: PathBuf,
                    handle: Option<fs::File>,
                }
                impl JournalIo for HoldAfterSync {
                    fn write_line(&mut self, _: &str) -> Result<()> {
                        Ok(())
                    }
                    fn flush(&mut self) -> Result<()> {
                        Ok(())
                    }
                    fn sync_data(&mut self) -> Result<()> {
                        self.handle = Some(fs::File::open(&self.path)?);
                        Ok(())
                    }
                }
                executor = executor.with_journal_io(Box::new(HoldAfterSync {
                    path: file.clone(),
                    handle: None,
                }));
            }
            "replaced" => {
                fs::rename(&busy, root.join("old-shader")).unwrap();
                write(&file, "preserve");
                write(&busy.join("side.bin"), "also preserve");
            }
            _ => unreachable!(),
        }
        if matches!(mode.as_str(), "deep-lock" | "query-failure" | "path-budget") {
            let changed = global_scan();
            let cover = changed
                .health
                .coverage
                .iter()
                .find(|c| c.id == "windows.nvidia.dxcache")
                .unwrap();
            assert_eq!(
                cover.status,
                if mode == "deep-lock" {
                    crate::model::ScanCoverageStatus::Busy
                } else {
                    crate::model::ScanCoverageStatus::OwnershipUnknown
                }
            );
            assert!(trash_targets(&changed, "windows.nvidia.dxcache").is_empty());
            assert_eq!(trash_targets(&changed, "windows.nvidia.glcache").len(), 1);
            assert!(confirmation_digest(&validated, &ids).is_err());
            assert!(confirmation_digest(&validated, &ids[1..]).is_ok());
        }
        let outcome = executor
            .run_plan(&validated, request(ids, true, Some(digest), &root))
            .unwrap();
        assert_eq!((outcome.succeeded, outcome.skipped), (1, 1), "{outcome:?}");
        assert_eq!(trash.paths().len(), 1);
        assert!(crate::filesystem::paths_equal(&trash.paths()[0], &idle));
        drop(handle);
        assert_eq!(fs::read(file).unwrap(), b"preserve");
        assert_eq!(fs::read(busy.join("side.bin")).unwrap(), b"also preserve");
    }

    #[test]
    fn epic_reparse_generation_keeps_sentinels_and_healthy_sibling() {
        const TEST: &str = "execution::tests::windows_cache_pipeline::epic_reparse_generation_keeps_sentinels_and_healthy_sibling";
        const KEY: &str = "DEVSWEEP_EPIC_JUNCTION_TEST";
        if std::env::var_os(KEY).is_none() {
            spawn_isolated(TEST, KEY, "junction");
            return;
        }
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        let saved = root.join("Local/EpicGamesLauncher/Saved");
        let idle = saved.join("webcache_4430/Default/Cache");
        write(&idle.join("payload"), "cache");
        write(
            &saved.join("webcache_4430/Default/Network/Cookies"),
            "login",
        );
        let outside = root.join("external");
        write(&outside.join("Cache/payload"), "keep");
        point_junction(&saved.join("webcache_4147"), &outside);
        with_owner_state_for_test(OwnerState::Idle, || {
            let scan = global_scan();
            let approved = trash_targets(&scan, "windows.epic.webcache");
            assert_eq!(approved.len(), 1);
            assert!(crate::filesystem::paths_equal(
                approved[0].path.as_deref().unwrap(),
                &idle
            ));
            let validated = validate_plan(&scan.plan).unwrap();
            let ids = vec![approved[0].id.clone()];
            let digest = confirmation_digest(&validated, &ids).unwrap();
            point_junction(&idle, &outside);
            let trash = RecordingTrashRunner::default();
            let executor = test_executor(RecordingCommandRunner::default(), trash.clone());
            assert!(
                executor
                    .run_plan(&validated, request(ids, true, Some(digest), &root))
                    .is_err()
            );
            assert!(trash.paths().is_empty());
            assert_eq!(fs::read(outside.join("Cache/payload")).unwrap(), b"keep");
            assert_eq!(
                fs::read(saved.join("webcache_4430/Default/Network/Cookies")).unwrap(),
                b"login"
            );
        });
    }

    fn plant_omission_trees(root: &Path) -> Vec<PathBuf> {
        let files = [
            root.join("Local/UnreviewedVendor/ShaderCache/shader.bin"),
            root.join("Local/Microsoft/Windows/WER/ReportArchive/report.wer"),
            root.join("Windows/SoftwareDistribution/Download/update.bin"),
            root.join("Local/Microsoft/Windows/DeliveryOptimization/file.bin"),
            root.join("home/Downloads/tax.pdf"),
            root.join("home/.claude/projects/session.json"),
            root.join("home/.codex/sessions/session.json"),
            root.join("Roaming/Cursor/User/workspaceStorage/agent-session"),
        ];
        for path in &files {
            write(path, "omission sentinel");
        }
        files.to_vec()
    }

    fn install_cursor_without_caches(root: &Path) {
        let install = root.join("Local/Programs/cursor");
        write(
            &install.join("Cursor.exe"),
            "installation marker; never executed",
        );
        write(
            &install.join("resources/app/product.json"),
            r#"{"applicationName":"cursor"}"#,
        );
        fs::create_dir_all(root.join("Roaming/Cursor/User")).unwrap();
    }

    fn omissions_case(root: &Path) {
        let planted = plant_omission_trees(root);
        install_cursor_without_caches(root);
        let keep = root.join("Local/Temp/keep.tmp");
        write(&keep, "temp sentinel");
        old(&keep);
        let tracked = planted
            .iter()
            .cloned()
            .chain(std::iter::once(keep.clone()))
            .collect::<Vec<_>>();
        let before = file_hashes(&tracked);
        let report = global_scan();
        assert_same_hashes(&before, &tracked);
        assert!(
            report.health.is_complete(),
            "omission rows must not mark scan health partial: coverage={:?} diagnostics={:?}",
            report
                .health
                .coverage
                .iter()
                .map(|unit| (unit.id.clone(), unit.status, unit.detail.clone()))
                .collect::<Vec<_>>(),
            report.health.diagnostics
        );
        let catalogue = crate::rules::rule_catalogue();
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("delete_permanently"));
        for excluded in [
            "windows.wer.reports",
            "windows.update.download",
            "windows.delivery_optimization",
            "windows.user_downloads",
            "ai.claude.cache",
            "ai.codex.cache",
            "ai.cursor.sessions",
        ] {
            assert!(
                crate::rules::WINDOWS_CACHE_COVERAGE_OMISSIONS.iter()
                    .any(|(id, _)| *id == excluded),
                "{excluded}"
            );
        }
        for (id, detail) in crate::rules::WINDOWS_CACHE_COVERAGE_OMISSIONS {
            let rows: Vec<_> = report
                .health
                .coverage
                .iter()
                .filter(|unit| unit.id == *id)
                .collect();
            assert_eq!(rows.len(), 1, "{id}");
            assert_eq!(rows[0].scope, crate::model::ScanCoverageScope::Provider);
            assert!(rows[0].path.is_none(), "{id}");
            assert_eq!(rows[0].status, crate::model::ScanCoverageStatus::Unsupported);
            assert_eq!(rows[0].target_count, 0);
            assert_eq!(rows[0].detail, *detail);
            assert!(json.contains(detail), "{id}");
            assert!(catalogue.iter().all(|doc| doc.id != *id));
            assert!(crate::rules::windows_cache_family(id).is_none());
            assert!(report.plan.targets.iter().all(|target| target.rule_id != *id));
        }
        for path in &planted {
            assert!(
                report
                    .plan
                    .targets
                    .iter()
                    .all(|target| target.path.as_ref() != Some(path))
            );
            assert!(
                report
                    .health
                    .coverage
                    .iter()
                    .all(|unit| unit.path.as_ref() != Some(path))
            );
        }
        assert!(report.plan.targets.iter().all(|target| {
            target.rule_id != "docker" && target.rule_id != "cargo.home.inspect"
        }));
        let keep_id = {
            let temp = trash_targets(&report, "windows.user_temp.stale");
            assert_eq!(temp.len(), 1);
            temp[0].id.clone()
        };
        refuse_preview(&report, vec![keep_id], root);
        assert_same_hashes(&before, &tracked);

        let project = root.join("project");
        write(&project.join("tox.ini"), "[tox]\n");
        write(&project.join(".pytest_cache/payload"), "cache fixture");
        write(&project.join("target/fresh.bin"), "newer than sources");
        write(&project.join("dist/app.js"), "newer than sources");
        let project_report = Sweeper::default()
            .full_scan_report(
                &ScanOptions {
                    include_projects: true,
                    include_global: false,
                    roots: vec![project],
                },
                &mut |_| {},
            )
            .expect("project-only scan");
        let project_report: ScanReport =
            serde_json::from_slice(&serde_json::to_vec(&project_report).unwrap()).unwrap();
        for (id, _) in crate::rules::WINDOWS_CACHE_COVERAGE_OMISSIONS {
            assert!(
                project_report
                    .health
                    .coverage
                    .iter()
                    .all(|unit| unit.id != *id),
                "{id} leaked into a project-only scan"
            );
        }
        assert!(
            project_report
                .plan
                .targets
                .iter()
                .any(|target| target.rule_id == "python.pytest_cache")
        );
        assert!(project_report.plan.targets.iter().all(|target| {
            target.path.as_ref().is_none_or(|path| {
                !path.ends_with("target")
                    && !path.ends_with("dist")
                    && !path.ends_with("fresh.bin")
                    && !path.ends_with("app.js")
            })
        }));
        assert_same_hashes(&before, &tracked);
    }

    fn reparse_case(root: &Path) {
        let _fixture = make_fixture(root);
        let outside = root.join("outside-personal");
        let links = [
            root.join("Local/Google/Chrome/User Data/Default/Cache"),
            root.join("Local/Microsoft/Edge/User Data/Default/Cache"),
            root.join("Local/Mozilla/Firefox/Profiles/a.default/cache2"),
            root.join("Roaming/Code/Cache"),
            root.join("Roaming/Cursor/Cache"),
            root.join("Local/Temp/linked-dir"),
        ];
        for link in &links {
            point_junction(link, &outside);
        }
        let developer_roots = [
            ("windows.node_gyp.headers", "node-gyp/Cache"),
            ("windows.electron.downloads", "electron/Cache"),
            ("windows.tsserver.typings", "Microsoft/TypeScript"),
            ("windows.pyinstaller.bincache", "pyinstaller"),
        ];
        for (_, relative) in developer_roots {
            let path = root.join("Local").join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            point_junction(&path, &outside);
        }
        write(
            &root.join("Roaming/Mozilla/Firefox/profiles.ini"),
            "[Profile0]\nIsRelative=1\nPath=Profiles/a.default\n[Profile1]\nIsRelative=1\nPath=Profiles/b.default\n",
        );
        fs::create_dir_all(root.join("Roaming/Mozilla/Firefox/Profiles/b.default")).unwrap();
        write(
            &root
                .join("Local/Mozilla/Firefox/Profiles/b.default/cache2/entries/payload"),
            "cache fixture",
        );
        let secret = outside.join("secret");
        let sibling = root.join("Local/Google/Chrome/User Data/Profile 1/Cache/payload");
        let tracked = vec![secret.clone(), sibling, root.join("Local/Temp/stale.tmp")];
        let before = file_hashes(&tracked);
        let report = global_scan();
        assert_same_hashes(&before, &tracked);
        for (id, relative) in developer_roots {
            let path = root.join("Local").join(relative);
            let coverage = report.health.coverage.iter().find(|unit| unit.id == id).expect(id);
            assert_eq!(coverage.path.as_ref(), Some(&path));
            assert_eq!(coverage.status, crate::model::ScanCoverageStatus::Protected);
            assert_eq!(coverage.target_count, 0);
            assert!(report.plan.targets.iter().all(|target| target.rule_id != id));
        }
        for link in &links {
            assert!(
                report
                    .plan
                    .targets
                    .iter()
                    .all(|target| target.path.as_ref() != Some(link)),
                "reparse path became a target: {}",
                link.display()
            );
            assert!(
                report.health.diagnostics.iter().any(|diagnostic| {
                    &diagnostic.path == link && diagnostic.detail.contains("reparse")
                }),
                "missing reparse diagnostic for {}: {:?}",
                link.display(),
                report.health.diagnostics
            );
        }
        for rule in [
            "windows.chrome.cache",
            "windows.edge.cache",
            "windows.firefox.cache",
            "windows.vscode.cache",
            "windows.cursor.cache",
            "windows.user_temp.stale",
        ] {
            assert!(
                !trash_targets(&report, rule).is_empty(),
                "{rule} lost its healthy sibling"
            );
        }
        assert!(
            report
                .plan
                .targets
                .iter()
                .all(|target| target.path.as_ref() != Some(&secret))
        );
        assert!(!report.health.is_complete());
        assert!(!report.plan.targets.is_empty());
        let sibling_id = report
            .plan
            .targets
            .iter()
            .find(|target| {
                target.path.as_ref()
                    == Some(&root.join("Local/Google/Chrome/User Data/Profile 1/Cache"))
            })
            .unwrap()
            .id
            .clone();
        refuse_preview(&report, vec![sibling_id], root);
        assert_same_hashes(&before, &tracked);
        assert_eq!(
            fs::read_to_string(&secret).unwrap(),
            "personal reparse sentinel"
        );
    }

    fn hardlink_case(root: &Path) {
        let _fixture = make_fixture(root);
        let personal = root.join("home/personal.bin");
        write(&personal, "personal hardlink sentinel");
        let links = [
            root.join("Local/Google/Chrome/User Data/Default/Cache/payload"),
            root.join("Local/Microsoft/Edge/User Data/Default/Cache/payload"),
            root.join("Local/Mozilla/Firefox/Profiles/a.default/cache2/entries/payload"),
            root.join("Roaming/Code/Cache/payload"),
            root.join("Roaming/Cursor/Cache/payload"),
            root.join("Local/Temp/stale.tmp"),
        ];
        for link in &links {
            fs::remove_file(link).unwrap();
            fs::hard_link(&personal, link).unwrap_or_else(|error| {
                panic!("hard link {} -> {}: {error}", personal.display(), link.display())
            });
        }
        old(&links[5]);
        let tracked = [personal.clone()];
        let before = file_hashes(&tracked);
        let report = global_scan();
        assert_same_hashes(&before, &tracked);
        assert!(
            report
                .plan
                .targets
                .iter()
                .all(|target| target.path.as_ref() != Some(&personal))
        );
        for rule in [
            "windows.chrome.cache",
            "windows.edge.cache",
            "windows.firefox.cache",
            "windows.vscode.cache",
            "windows.cursor.cache",
            "windows.user_temp.stale",
        ] {
            assert!(!trash_targets(&report, rule).is_empty(), "{rule}");
        }
        let selected = {
            let targets = trash_targets(&report, "windows.chrome.cache");
            targets[0].id.clone()
        };
        refuse_preview(&report, vec![selected], root);
        assert_same_hashes(&before, &tracked);
        assert_eq!(
            fs::read_to_string(&personal).unwrap(),
            "personal hardlink sentinel"
        );
    }

    fn temp_busy_case(root: &Path) {
        let _fixture = make_fixture(root);
        let locked = root.join("Local/Temp/locked.bin");
        write(&locked, "locked sentinel");
        old(&locked);
        let sibling = root.join("Local/Temp/stale.tmp");
        let guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let tracked = [sibling.clone()];
        let before = file_hashes(&tracked);
        let report = global_scan();
        drop(guard);
        assert_same_hashes(&before, &tracked);
        assert_eq!(fs::read_to_string(&locked).unwrap(), "locked sentinel");
        let locked_target = report
            .plan
            .targets
            .iter()
            .find(|target| target.path.as_ref() == Some(&locked))
            .expect("locked temp entry stays visible");
        assert!(matches!(
            locked_target.intent,
            CleanupIntent::InspectOnly { .. }
        ));
        assert!(
            locked_target
                .sizing_warnings
                .iter()
                .any(|warning| warning.detail.contains("locked"))
        );
        let sibling_id = {
            let targets = trash_targets(&report, "windows.user_temp.stale");
            targets
                .iter()
                .find(|target| target.path.as_ref() == Some(&sibling))
                .expect("unlocked stale temp stays selectable")
                .id
                .clone()
        };
        refuse_preview(&report, vec![sibling_id], root);
        assert_same_hashes(&before, &tracked);
        assert_eq!(fs::read_to_string(&locked).unwrap(), "locked sentinel");
    }

    fn cache_dir(target: &crate::model::UntrustedTarget, profile: &str) -> bool {
        target.rule_id == "windows.chrome.cache"
            && target.path.as_ref().is_some_and(|path| {
                path.file_name().is_some_and(|name| name == "Cache")
                    && path.components().any(|component| component.as_os_str() == profile)
            })
    }

    fn distinct_case(root: &Path) {
        let data = root.join("Local/Google/Chrome/User Data");
        write(
            &data.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{},"Profile 1":{}}}}"#,
        );
        for profile in ["Default", "Profile 1"] {
            write(&data.join(profile).join("Preferences"), "{}");
        }
        let partial_path = data.join("Default/Cache/payload");
        fs::create_dir_all(partial_path.parent().unwrap()).unwrap();
        fs::write(&partial_path, vec![b'p'; 100]).unwrap();
        let mut deep = data.join("Default/Cache");
        for _ in 0..64 {
            deep.push("n");
        }
        fs::create_dir_all(&deep).unwrap();
        let sibling_path = data.join("Profile 1/Cache/payload");
        fs::create_dir_all(sibling_path.parent().unwrap()).unwrap();
        fs::write(&sibling_path, vec![b'v'; 40]).unwrap();
        let moved_path = root.join("Local/Temp/moved.bin");
        fs::create_dir_all(moved_path.parent().unwrap()).unwrap();
        fs::write(&moved_path, b"moved!!").unwrap();
        old(&moved_path);
        let cookies = data.join("Default/Cookies");
        write(&cookies, "retained sentinel");
        let tracked = vec![
            partial_path,
            sibling_path,
            moved_path.clone(),
            cookies.clone(),
        ];
        let before = file_hashes(&tracked);
        let report = global_scan();
        assert_same_hashes(&before, &tracked);
        let (estimated, moved_estimate, moved_id, verified) = {
            let partial = report
                .plan
                .targets
                .iter()
                .find(|target| cache_dir(target, "Default"))
                .expect("partial chrome cache");
            let sibling = report
                .plan
                .targets
                .iter()
                .find(|target| cache_dir(target, "Profile 1"))
                .expect("complete chrome cache");
            let moved = report
                .plan
                .targets
                .iter()
                .find(|target| target.path.as_ref() == Some(&moved_path))
                .expect("stale temp file");
            assert_eq!(partial.estimated_bytes, 100, "{partial:?}");
            assert!(!partial.size_complete, "{partial:?}");
            assert_eq!(sibling.estimated_bytes, 40, "{sibling:?}");
            assert!(sibling.size_complete, "{sibling:?}");
            assert_eq!(moved.estimated_bytes, 7, "{moved:?}");
            assert!(moved.size_complete);
            assert!(
                report
                    .plan
                    .targets
                    .iter()
                    .all(|target| target.path.as_ref() != Some(&cookies))
            );
            let estimated = partial.estimated_bytes;
            let sibling_bytes = sibling.estimated_bytes;
            let moved_estimate = moved.estimated_bytes;
            let moved_id = moved.id.clone();
            let verified = report.health.totals.verified_bytes;
            assert_eq!(verified, sibling_bytes + moved_estimate);
            assert_eq!(report.health.totals.partial_lower_bound_bytes, estimated);
            (estimated, moved_estimate, moved_id, verified)
        };
        assert_ne!(estimated, verified);
        refuse_preview(&report, vec![moved_id.clone()], root);
        assert_same_hashes(&before, &tracked);
        assert_eq!(
            crate::history::clean_moved_totals()
                .expect("history reader")
                .known_bytes,
            0
        );

        let validated = validate_plan(&report.plan).expect("production trust boundary");
        let command = RecordingCommandRunner::default();
        let trash = RecordingTrashRunner::default();
        let executor = test_executor(command.clone(), trash.clone());
        let audit = clean_audit_v1_path().expect("fixture history store");
        let preview = executor
            .run_plan(
                &validated,
                ExecutionRequest {
                    selected: vec![moved_id.clone()],
                    execute: false,
                    expected_digest: None,
                    audit_log: Some(audit.clone()),
                    cancel: None,
                },
            )
            .expect("live preview");
        let outcome = executor
            .run_plan(
                &validated,
                ExecutionRequest {
                    selected: vec![moved_id],
                    execute: true,
                    expected_digest: Some(preview.confirmation_digest),
                    audit_log: Some(audit),
                    cancel: None,
                },
            )
            .expect("recorded trash");
        assert_eq!(outcome.succeeded, 1);
        assert!(trash.paths().len() == 1);
        assert!(command.requests().is_empty());
        let history = crate::history::clean_moved_totals().expect("history reader");
        assert_ne!(verified, history.known_bytes);
        assert_ne!(estimated, history.known_bytes);
        assert_eq!(history.known_bytes, moved_estimate);
        let history_json = serde_json::to_string(&history).unwrap();
        let totals_json = serde_json::to_string(&report.health.totals).unwrap();
        assert!(history_json.contains("known_bytes"));
        assert!(!history_json.contains("verified_bytes"));
        assert!(totals_json.contains("verified_bytes"));
        assert!(!totals_json.contains("known_bytes"));
        assert_same_hashes(&before, &tracked);
        assert_eq!(fs::read(&moved_path).unwrap(), b"moved!!");
    }

    #[test]
    fn catalogue_omissions_links_and_distinct_totals() {
        // Child processes create fixture files too; own them as the user.
        crate::test_support::own_new_objects_as_current_user();
        let Some(scenario) = std::env::var_os(CASE_ENV) else {
            for scenario in ["omissions", "reparse", "hardlink", "temp-busy", "distinct"] {
                spawn_case(scenario);
            }
            return;
        };
        let scenario = scenario.to_str().unwrap();
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        with_owner_state_for_test(OwnerState::Idle, || match scenario {
            "omissions" => omissions_case(&root),
            "reparse" => reparse_case(&root),
            "hardlink" => hardlink_case(&root),
            "temp-busy" => temp_busy_case(&root),
            "distinct" => distinct_case(&root),
            other => panic!("unknown catalogue case {other}"),
        });
    }

    #[test]
    fn communication_plan_moves_only_registered_idle_web_caches() {
        const KEY: &str = "DEVSWEEP_COMMUNICATION_PIPELINE_FIXTURE";
        if std::env::var_os(KEY).is_none() {
            spawn_isolated(
                concat!(
                    module_path!(),
                    "::communication_plan_moves_only_registered_idle_web_caches"
                )
                .trim_start_matches("devsweep_core::"),
                KEY,
                "catalogue",
            );
            return;
        }
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        let products = [
            ("Discord", "windows.discord.webcache", "Roaming/discord"),
            ("Slack", "windows.slack.webcache", "Roaming/Slack"),
            (
                "Microsoft Teams",
                "windows.teams.webcache",
                "Local/Packages/MSTeams_8wekyb3d8bbwe/LocalCache/Microsoft/MSTeams/EBWebView/WV2Profile_tfw",
            ),
            (
                "Zoom Workplace",
                "windows.zoom.webcache",
                "Roaming/Zoom/data/WebviewCacheX64/EBWebView/Default",
            ),
            (
                "Vesktop",
                "windows.vesktop.webcache",
                "Roaming/vesktop/sessionData",
            ),
        ];
        let mut keep = vec![];
        for (name, _, subdir) in products {
            let profile = root.join(subdir);
            write(&root.join("Local/test-catalogue").join(name), "registered");
            for leaf in ["Cache", "Code Cache", "GPUCache"] {
                write(&profile.join(leaf).join("payload"), "transient");
            }
            for (s, bytes) in [
                ("Preferences", "{}"),
                ("Chat/messages.db", "chat"),
                ("Network/Cookies", "login"),
                ("settings.json", "settings"),
                ("IndexedDB/value", "personal"),
                ("Local Storage/session", "session"),
            ] {
                let path = profile.join(s);
                write(&path, bytes);
                keep.push(path);
            }
        }
        for item in [
            "Roaming/Spotify/Storage/offline-track",
            "Roaming/Spotify/Cache/payload",
            "Local/Packages/MSTeams_fake/LocalCache/Microsoft/MSTeams/EBWebView/WV2Profile_tfw/Cache/payload",
        ] {
            let path = root.join(item);
            write(&path, "retained");
            keep.push(path);
        }
        let hashes = file_hashes(&keep);
        with_owner_state_for_test(OwnerState::Idle, || {
            let report = global_scan();
            assert_eq!(report.plan.targets.len(), 15);
            assert!(report.plan.targets.iter().all(|t| !t.selected_by_default));
            let saved = root.join("communication-plan.json");
            fs::write(&saved, serde_json::to_vec(&report.plan).unwrap()).unwrap();
            let stored = serde_json::from_slice(&fs::read(saved).unwrap()).unwrap();
            let plan = validate_plan(&stored).unwrap();
            let trash = IsolatedRenameTrashRunner::default();
            let commands = RecordingCommandRunner::default();
            let executor = test_executor(commands.clone(), trash.clone());
            for (name, id, subdir) in products {
                let selected: Vec<_> = stored
                    .targets
                    .iter()
                    .filter(|t| t.rule_id == id)
                    .map(|t| t.id.clone())
                    .collect();
                assert_eq!(selected.len(), 3);
                let preview =
                    || executor.run_plan(&plan, request(selected.clone(), false, None, &root));
                let digest = preview().unwrap().confirmation_digest;
                let execute = || {
                    executor.run_plan(
                        &plan,
                        request(selected.clone(), true, Some(digest.clone()), &root),
                    )
                };
                let count = trash.destinations().len();
                for state in [OwnerState::Busy, OwnerState::Unknown] {
                    with_owner_state_for_test(state, || {
                        assert!(preview().is_err());
                        assert!(execute().is_err());
                    });
                }
                let marker = root.join("Local/test-catalogue").join(name);
                write(&marker, "damaged");
                assert!(execute().is_err());
                assert_eq!(trash.destinations().len(), count);
                write(&marker, "registered");
                assert_eq!(execute().unwrap().succeeded, 3);
                for leaf in ["Cache", "Code Cache", "GPUCache"] {
                    assert!(!root.join(subdir).join(leaf).exists());
                }
            }
            assert_eq!(hashes, file_hashes(&keep));
            assert!(commands.requests().is_empty());
            assert_eq!(trash.destinations().len(), 15);
            for (_, _, subdir) in products {
                let original = root.join(subdir);
                let relocated = root.join("relocated").join(subdir);
                fs::create_dir_all(relocated.parent().unwrap()).unwrap();
                fs::rename(&original, &relocated).unwrap();
                write(&relocated.join("Cache/payload"), "private");
                point_junction(&original, &relocated);
            }
            let reparse = global_scan();
            for (_, id, subdir) in products {
                assert!(reparse.plan.targets.iter().all(|t| t.rule_id != id), "{id}");
                assert!(reparse.health.coverage.iter().any(|c| c.id == id && c.target_count == 0));
                assert_eq!(
                    fs::read(root.join("relocated").join(subdir).join("Cache/payload")).unwrap(),
                    b"private"
                );
            }
        });
    }

    mod jetbrains {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/jetbrains.rs"));
    }

    #[test]
    fn jetbrains_rechecks_the_entire_ide_family_before_dispatch_and_keeps_history() {
        const KEY: &str = "DEVSWEEP_JETBRAINS_OWNER_TEST";
        if std::env::var_os(KEY).is_none() {
            spawn_isolated(concat!(module_path!(), "::jetbrains_rechecks_the_entire_ide_family_before_dispatch_and_keeps_history")
                .trim_start_matches("devsweep_core::"), KEY, "jetbrains");
            return;
        }
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        let (expected, kept) = jetbrains::plant(&root);
        let before = file_hashes(&kept);
        let outside = root.join("unrelated");
        write(&outside.join("caches/important"), "unrelated");
        let linked = root.join("Local/JetBrains/WebStorm2024.2");
        point_junction(&linked, &outside);
        let report = with_owner_state_for_test(OwnerState::Idle, global_scan);
        let vendor = report.plan.targets.iter().find(|t| t.rule_id == "jetbrains.caches").unwrap();
        assert!(matches!(vendor.intent, CleanupIntent::InspectOnly { .. }));
        assert!(!vendor.selected_by_default);
        let targets: Vec<_> = report.plan.targets.iter().filter(|t| t.rule_id == jetbrains::RULE).collect();
        assert_eq!(targets.len(), 4);
        assert!(targets.iter().all(|t| !t.selected_by_default && expected.contains(t.path.as_ref().unwrap())));
        let selected: Vec<_> = targets.iter().map(|t| t.id.clone()).collect();
        for forbidden in [linked.join("caches"), root.join("Local/JetBrains"), kept[0].parent().unwrap().to_path_buf()] {
            let mut forged = report.plan.clone();
            let target = forged.targets.iter_mut().find(|t|t.rule_id == jetbrains::RULE).unwrap();
            target.path = Some(forbidden);
            assert!(with_owner_state_for_test(OwnerState::Idle, || validate_plan(&forged)).is_err());
        }
        let encoded = serde_json::to_vec(&report.plan).unwrap();
        let plan = validate_plan(&serde_json::from_slice(&encoded).unwrap()).unwrap();
        let trash = IsolatedRenameTrashRunner::default();
        let command = RecordingCommandRunner::default();
        let executor = test_executor(command.clone(), trash.clone());
        let review = || executor.run_plan(&plan, request(selected.clone(), false, None, &root));
        let digest = with_owner_state_for_test(OwnerState::Idle, review).unwrap().confirmation_digest;
        let run = || executor.run_plan(&plan, request(selected.clone(), true, Some(digest.clone()), &root));

        // The system sort utility waits for EOF. Give this private child the Gateway
        // launcher basename so the real Windows process snapshot sees the new owner.
        let owner = root.join("gateway64.exe");
        fs::copy(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/sort.exe"), &owner).unwrap();
        let mut process = Command::new(owner).stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null()).spawn().unwrap();
        let busy = global_scan();
        let denied = run();
        drop(process.stdin.take());
        assert!(process.wait().unwrap().success());
        assert!(busy.plan.targets.iter().all(|t| t.rule_id != jetbrains::RULE));
        assert!(busy.health.coverage.iter().any(|unit| unit.id == jetbrains::RULE && unit.status == crate::model::ScanCoverageStatus::Busy));
        assert!(denied.is_err());
        with_owner_state_for_test(OwnerState::Unknown, || {
            assert!(review().is_err());
            assert!(run().is_err());
        });
        assert!(trash.destinations().is_empty());
        assert_eq!(file_hashes(&kept), before);
        with_owner_state_for_test(OwnerState::Idle, || {
            let sentinel = expected[0].join("LocalHistory/edits");
            write(&sentinel, "after preview");
            assert!(run().is_err());
            fs::remove_file(sentinel).unwrap();
            fs::remove_dir(expected[0].join("LocalHistory")).unwrap();
            // Repreview after removing the planted state so mtimes are freshly bound.
            let fresh = review().unwrap().confirmation_digest;
            let result = executor.run_plan(&plan, request(selected.clone(), true, Some(fresh), &root)).unwrap();
            assert_eq!(result.succeeded, 4);
        });
        assert!(command.requests().is_empty());
        assert_eq!(trash.destinations().len(), 4);
        assert!(expected.iter().all(|p| !p.exists()));
        assert_eq!(fs::read(outside.join("caches/important")).unwrap(), b"unrelated");
        assert_eq!(file_hashes(&kept), before);
    }

    mod stable_browsers {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/stable_browsers.rs"
        ));
    }

    fn fixture_node_id(snapshot: &crate::analysis::AnalyzeSnapshotV1, path: &Path) -> u32 {
        snapshot
            .nodes
            .iter()
            .find(|node| {
                crate::analysis::analyze_node_path(snapshot, node.id)
                    .is_ok_and(|actual| crate::filesystem::paths_equal(path, &actual))
            })
            .unwrap_or_else(|| panic!("missing {}", path.display()))
            .id
    }

    #[test]
    fn analyze_retains_registered_cache_ownership_across_activity_and_registration_changes() {
        use crate::analysis::{
            AnalyzeSnapshotV1, AnalyzeTrashRefusalCode, analyze_path, execute_analyze_trash_plan,
            plan_analyze_trash, preview_analyze_trash_plan,
        };
        const KEY: &str = "DEVSWEEP_COMMUNICATION_PIPELINE_FIXTURE";
        if std::env::var_os(KEY).is_none() {
            spawn_isolated(
                concat!(module_path!(), "::analyze_retains_registered_cache_ownership_across_activity_and_registration_changes")
                    .trim_start_matches("devsweep_core::"),
                KEY,
                "catalogue",
            );
            return;
        }
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        let registrations = [
            root.join("Roaming/Opera Software/Opera Stable/Local State"),
            root.join("Local/Google/Chrome Beta/User Data/Local State"),
            root.join("Local/test-catalogue/Discord"),
        ];
        for file in &registrations[..2] {
            write(file, r#"{"profile":{"info_cache":{"Default":{}}}}"#);
            write(&file.parent().unwrap().join("Default/Preferences"), "{}");
        }
        write(&registrations[2], "registered");
        write(&root.join("Roaming/discord/Preferences"), "{}");
        let profiles = [
            (
                "windows.opera.cache",
                "Local/Opera Software/Opera Stable/Default",
            ),
            (
                "windows.chrome_beta.cache",
                "Local/Google/Chrome Beta/User Data/Default",
            ),
            ("windows.discord.webcache", "Roaming/discord"),
        ];
        for (_, relative) in profiles {
            let profile = root.join(relative);
            write(&profile.join("Cache/payload"), "protected");
            write(&profile.join("personal/Cache/payload"), "independent");
        }
        let unregistered = root.join("Local/Google/Chrome Beta/User Data/Profile 1");
        write(&unregistered.join("Preferences"), "{}");
        write(&unregistered.join("Cache/payload"), "handmade");
        let observe = || analyze_path(&root, None, None).unwrap().snapshot().clone();
        let check = |snapshot: &AnalyzeSnapshotV1| {
            let mut managed = Vec::new();
            let mut ordinary = Vec::new();
            for (rule, relative) in profiles {
                let id = |name: &str| fixture_node_id(snapshot, &root.join(relative).join(name));
                for node in [id("Cache"), id("Cache/payload"), id("")] {
                    managed.push((node, rule));
                }
                ordinary.push(id("personal/Cache"));
            }
            ordinary.push(fixture_node_id(snapshot, &unregistered.join("Cache")));
            let mut ids: Vec<_> = managed.iter().map(|(node, _)| *node).collect();
            let only_managed = plan_analyze_trash(snapshot, &ids).unwrap();
            ids.extend(&ordinary);
            let mixed = plan_analyze_trash(snapshot, &ids).unwrap();
            let preview = preview_analyze_trash_plan(&mixed).unwrap();
            for (node_id, rule) in &managed {
                for refusals in [&mixed.refused, &preview.refused] {
                    assert!(
                        refusals.iter().any(|r| r.node_id == *node_id
                            && r.reason_code == AnalyzeTrashRefusalCode::CleanManaged
                            && r.rule_id.as_deref() == Some(rule)),
                        "{rule} node {node_id}: {refusals:?}"
                    );
                }
            }
            assert_eq!(
                preview.items.iter().map(|i| i.node_id).collect::<Vec<_>>(),
                ordinary
            );
            only_managed
        };
        let original = with_owner_state_for_test(OwnerState::Idle, observe);
        let reviewed = with_owner_state_for_test(OwnerState::Idle, || check(&original));
        let mut legacy = original.clone();
        for node in &mut legacy.nodes {
            node.clean_rule_id = None;
        }
        let first_seen_at_plan = with_owner_state_for_test(OwnerState::Idle, || check(&legacy));
        for state in [OwnerState::Busy, OwnerState::Unknown] {
            with_owner_state_for_test(state, || {
                let fresh = observe();
                for (rule, relative) in profiles {
                    let cache = root.join(relative).join("Cache");
                    let id = fixture_node_id(&fresh, &cache);
                    assert_eq!(
                        fresh.nodes[id as usize].clean_rule_id.as_deref(),
                        Some(rule)
                    );
                }
                check(&original);
                check(&fresh);
                let scan = global_scan();
                assert!(
                    scan.plan
                        .targets
                        .iter()
                        .all(|target| !profiles.iter().any(|(rule, _)| *rule == target.rule_id))
                );
            });
        }
        let before_drift = preview_analyze_trash_plan(&reviewed).unwrap();
        for file in &registrations[..2] {
            write(file, r#"{"profile":{"info_cache":{}}}"#);
        }
        write(&registrations[2], "removed");
        let mut sparse = original;
        for node in &mut sparse.nodes {
            if node.name == "payload" {
                node.clean_rule_id = None;
            }
        }
        check(&sparse);
        let from_plan = preview_analyze_trash_plan(&first_seen_at_plan).unwrap();
        assert!(from_plan.items.is_empty());
        assert_eq!(from_plan.refused.len(), profiles.len() * 3);
        let after_drift = preview_analyze_trash_plan(&reviewed).unwrap();
        assert!(after_drift.items.is_empty());
        assert_eq!(after_drift.digest, before_drift.digest);
        let report =
            execute_analyze_trash_plan(&reviewed, &before_drift.digest, true, None).unwrap();
        assert!(report.report.is_none() && report.moved_node_ids.is_empty());
        for (_, relative) in profiles {
            assert_eq!(
                fs::read(root.join(relative).join("Cache/payload")).unwrap(),
                b"protected"
            );
        }
    }

    #[test]
    fn stable_browser_preview_and_dispatch_recheck_registration_and_owner() {
        const KEY: &str = "DEVSWEEP_STABLE_BROWSER_TEST";
        if std::env::var_os(KEY).is_none() {
            spawn_isolated(
                concat!(
                    module_path!(),
                    "::stable_browser_preview_and_dispatch_recheck_registration_and_owner"
                )
                .trim_start_matches("devsweep_core::"),
                KEY,
                "browser",
            );
            return;
        }
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        let (expected, kept) = stable_browsers::plant(&root);
        let before = file_hashes(&kept);
        with_owner_state_for_test(OwnerState::Idle, || {
            let local_root = root.join("Local/Opera Software");
            let ordinary = local_root.join("ordinary.txt");
            fs::write(&ordinary, b"independent").unwrap();
            let outcome = crate::analysis::analyze_path(&local_root, None, None).unwrap();
            let snapshot = outcome.snapshot();
            for (rule, name) in [
                ("windows.opera.cache", "Opera Stable"),
                ("windows.opera_gx.cache", "Opera GX Stable"),
            ] {
                let parent = local_root.join(name);
                let cache = parent.join("Default/Cache");
                let id = |path: &Path| fixture_node_id(snapshot, path);
                let selection = [id(&cache), id(&parent), id(&ordinary)];
                assert_eq!(snapshot.nodes[selection[0] as usize].clean_rule_id.as_deref(), Some(rule));
                let plan = crate::analysis::plan_analyze_trash(snapshot, &selection).unwrap();
                let preview = crate::analysis::preview_analyze_trash_plan(&plan).unwrap();
                assert_eq!(preview.items.len(), 1);
                assert_eq!(preview.items[0].node_id, selection[2]);
                for &node_id in &selection[..2] {
                    assert!(preview.refused.iter().any(|r| {
                        r.node_id == node_id && r.rule_id.as_deref() == Some(rule)
                    }), "{rule}: {:?}", preview.refused);
                }
            }
            let report = global_scan();
            let mut paths: Vec<_> = report
                .plan
                .targets
                .iter()
                .map(|row| {
                    assert!(!row.selected_by_default);
                    (row.rule_id.clone(), row.path.clone().unwrap())
                })
                .collect();
            paths.sort();
            assert_eq!(paths, expected);
            let saved = root.join("browser-plan.json");
            fs::write(&saved, serde_json::to_vec(&report.plan).unwrap()).unwrap();
            let stored = serde_json::from_slice(&fs::read(saved).unwrap()).unwrap();
            let plan = validate_plan(&stored).unwrap();
            let trash = IsolatedRenameTrashRunner::default();
            let command = RecordingCommandRunner::default();
            let executor = test_executor(command.clone(), trash.clone());
            for (id, relative) in [
                (
                    "windows.brave.cache",
                    "Local/BraveSoftware/Brave-Browser/User Data",
                ),
                ("windows.vivaldi.cache", "Local/Vivaldi/User Data"),
                ("windows.opera.cache", "Roaming/Opera Software/Opera Stable"),
                (
                    "windows.opera_gx.cache",
                    "Roaming/Opera Software/Opera GX Stable",
                ),
            ] {
                let selected: Vec<_> = stored
                    .targets
                    .iter()
                    .filter(|t| t.rule_id == id)
                    .map(|t| t.id.clone())
                    .collect();
                assert_eq!(selected.len(), 2);
                let preview =
                    || executor.run_plan(&plan, request(selected.clone(), false, None, &root));
                let digest = preview().unwrap().confirmation_digest;
                let execute = || {
                    executor.run_plan(
                        &plan,
                        request(selected.clone(), true, Some(digest.clone()), &root),
                    )
                };
                let count = trash.destinations().len();
                for state in [OwnerState::Busy, OwnerState::Unknown] {
                    with_owner_state_for_test(state, || {
                        assert!(preview().is_err(), "{id} {state:?} preview");
                        assert!(execute().is_err(), "{id} {state:?} execute");
                    });
                }
                let state = root.join(relative).join("Local State");
                let registration = fs::read(&state).unwrap();
                write(&state, r#"{"profile":{"info_cache":{}}}"#);
                assert!(preview().is_err(), "{id} unregistered preview");
                assert!(execute().is_err(), "{id} unregistered execute");
                assert_eq!(trash.destinations().len(), count);
                write(
                    &state,
                    r#"{"profile":{"info_cache":{"Default":{"name":"replacement"}}}}"#,
                );
                assert_ne!(
                    preview().unwrap().confirmation_digest,
                    digest,
                    "{id} replaced registration"
                );
                assert!(execute().is_err(), "{id} old preview after replacement");
                assert_eq!(trash.destinations().len(), count);
                fs::write(&state, &registration).unwrap();
                let recording = RecordingTrashRunner::default();
                let mid_batch = test_executor(command.clone(), recording.clone()).run_plan_with_progress(
                    &plan, request(selected.clone(), true, Some(digest.clone()), &root),
                    |progress| {
                        if progress.completed == 1 {
                            write(&state, r#"{"profile":{"info_cache":{"Default":{"name":"swapped after first move"}}}}"#);
                        }
                    }).unwrap();
                assert_eq!(mid_batch.succeeded, 1, "{id} first dispatch");
                assert_eq!(recording.paths().len(), 1, "{id} second dispatch refused");
                fs::write(&state, &registration).unwrap();
                assert_eq!(execute().unwrap().succeeded, 2, "{id}");
            }
            assert!(command.requests().is_empty());
            assert_eq!(trash.destinations().len(), 8);
            for (_, path) in expected {
                assert!(!path.exists());
            }
            assert_eq!(before, file_hashes(&kept));
        });
    }

    const FREED: &str =
        "execution::tests::windows_cache_pipeline::verified_freed_bytes_after_isolated_rename";
    const FREED_ENV: &str = "DEVSWEEP_WINDOWS_CACHE_FREED";

    #[derive(Clone, Default)]
    struct IsolatedRenameTrashRunner {
        destinations: Rc<RefCell<Vec<PathBuf>>>,
    }

    impl IsolatedRenameTrashRunner {
        fn destinations(&self) -> Vec<PathBuf> {
            self.destinations.borrow().clone()
        }
    }

    impl TrashRunner for IsolatedRenameTrashRunner {
        fn move_to_trash(&self, path: &Path) -> Result<()> {
            let parent = path
                .parent()
                .ok_or_else(|| anyhow!("validated path has no parent"))?;
            let dest_dir = parent.join("isolated-trash");
            fs::create_dir_all(&dest_dir)?;
            let name = path
                .file_name()
                .ok_or_else(|| anyhow!("validated path has no file name"))?;
            let dest = dest_dir.join(name);
            fs::rename(path, &dest)?;
            self.destinations.borrow_mut().push(dest);
            Ok(())
        }
    }

    #[test]
    fn verified_freed_bytes_after_isolated_rename() {
        // Child processes create fixture files too; own them as the user.
        crate::test_support::own_new_objects_as_current_user();
        if std::env::var_os(FREED_ENV).is_none() {
            spawn_isolated(FREED, FREED_ENV, "freed");
            return;
        }
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_WINDOWS_CACHE_FIXTURE_ROOT").unwrap());
        with_owner_state_for_test(OwnerState::Idle, || {
            let data = root.join("Local/Google/Chrome/User Data");
            write(
                &data.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":{},"Profile 1":{}}}}"#,
            );
            for profile in ["Default", "Profile 1"] {
                write(&data.join(profile).join("Preferences"), "{}");
            }
            let partial_path = data.join("Default/Cache/payload");
            fs::create_dir_all(partial_path.parent().unwrap()).unwrap();
            fs::write(&partial_path, vec![b'p'; 100]).unwrap();
            let mut deep = data.join("Default/Cache");
            for _ in 0..64 {
                deep.push("n");
            }
            fs::create_dir_all(&deep).unwrap();
            let sibling_path = data.join("Profile 1/Cache/payload");
            fs::create_dir_all(sibling_path.parent().unwrap()).unwrap();
            fs::write(&sibling_path, vec![b'v'; 40]).unwrap();
            let source = root.join("Local/Temp/moved.bin");
            let payload = vec![b'f'; 17];
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            fs::write(&source, &payload).unwrap();
            old(&source);
            let cookies = data.join("Default/Cookies");
            write(&cookies, "retained sentinel");

            let report = global_scan();
            let (estimated, verified, moved_estimate, moved_id) = {
                let partial = report
                    .plan
                    .targets
                    .iter()
                    .find(|target| cache_dir(target, "Default"))
                    .expect("partial chrome cache");
                let sibling = report
                    .plan
                    .targets
                    .iter()
                    .find(|target| cache_dir(target, "Profile 1"))
                    .expect("complete chrome cache");
                let moved = report
                    .plan
                    .targets
                    .iter()
                    .find(|target| target.path.as_ref() == Some(&source))
                    .expect("stale temp file");
                assert_eq!(partial.estimated_bytes, 100, "{partial:?}");
                assert!(!partial.size_complete, "{partial:?}");
                assert_eq!(sibling.estimated_bytes, 40, "{sibling:?}");
                assert!(sibling.size_complete, "{sibling:?}");
                assert_eq!(moved.estimated_bytes, 17, "{moved:?}");
                assert!(moved.size_complete);
                assert!(matches!(
                    moved.intent,
                    crate::model::CleanupIntent::TrashProjectArtifact { .. }
                ));
                let estimated = partial.estimated_bytes;
                let verified = report.health.totals.verified_bytes;
                assert_eq!(verified, sibling.estimated_bytes + moved.estimated_bytes);
                assert_eq!(report.health.totals.partial_lower_bound_bytes, estimated);
                (
                    estimated,
                    verified,
                    moved.estimated_bytes,
                    moved.id.clone(),
                )
            };
            assert_ne!(estimated, verified);
            assert_eq!(
                crate::history::clean_moved_totals()
                    .expect("history reader")
                    .known_bytes,
                0
            );

            let validated = validate_plan(&report.plan).expect("production trust boundary");
            let command = RecordingCommandRunner::default();
            let trash = IsolatedRenameTrashRunner::default();
            let executor = test_executor(command.clone(), trash.clone());
            let audit = clean_audit_v1_path().expect("fixture history store");
            let preview = executor
                .run_plan(
                    &validated,
                    ExecutionRequest {
                        selected: vec![moved_id.clone()],
                        execute: false,
                        expected_digest: None,
                        audit_log: Some(audit.clone()),
                        cancel: None,
                    },
                )
                .expect("live preview");
            assert!(trash.destinations().is_empty());
            assert!(source.exists(), "preview must not move the fixture");
            let outcome = executor
                .run_plan(
                    &validated,
                    ExecutionRequest {
                        selected: vec![moved_id],
                        execute: true,
                        expected_digest: Some(preview.confirmation_digest),
                        audit_log: Some(audit),
                        cancel: None,
                    },
                )
                .expect("isolated rename trash");
            assert_eq!(outcome.succeeded, 1);
            assert!(!outcome.dry_run);
            assert!(command.requests().is_empty());
            assert_eq!(outcome.outcomes[0].action, ActionKind::MoveToTrash);
            assert_eq!(
                outcome.outcomes[0].estimated_recoverable,
                CapacityEstimate::Verified {
                    bytes: moved_estimate
                }
            );

            assert!(!source.exists(), "validated source must be gone after rename");
            let destinations = trash.destinations();
            assert_eq!(destinations.len(), 1);
            let dest = &destinations[0];
            assert!(
                dest.starts_with(&root),
                "renamed file left the isolated root: {}",
                dest.display()
            );
            assert_eq!(
                dest.parent().and_then(|parent| parent.file_name()),
                Some(std::ffi::OsStr::new("isolated-trash"))
            );
            let freed = fs::metadata(dest).expect("renamed file").len();
            assert_eq!(freed, u64::try_from(payload.len()).unwrap());
            assert_eq!(fs::read(dest).unwrap(), payload);

            let history = crate::history::clean_moved_totals().expect("history reader");
            assert_eq!(history.known_bytes, moved_estimate);
            assert_ne!(estimated, history.known_bytes);
            assert_ne!(verified, history.known_bytes);
            assert_ne!(estimated, freed);
            assert_ne!(verified, freed);

            let report_json = serde_json::to_string(&outcome).unwrap();
            let totals_json = serde_json::to_string(&report.health.totals).unwrap();
            let history_json = serde_json::to_string(&history).unwrap();
            assert!(report_json.contains("estimated_recoverable"));
            assert!(totals_json.contains("verified_bytes"));
            assert!(history_json.contains("known_bytes"));
            assert!(!history_json.contains("verified_bytes"));
            assert!(!totals_json.contains("known_bytes"));
            assert!(!report_json.contains("verified_freed_bytes"));
            assert!(!report_json.contains("delete_permanently"));
            assert!(report_json.contains("move_to_trash"));
            assert_eq!(
                serde_json::to_value(&outcome).unwrap()["outcomes"][0]["action"]["type"],
                "move_to_trash"
            );
            assert_eq!(fs::read_to_string(&cookies).unwrap(), "retained sentinel");
            assert_eq!(fs::read(&sibling_path).unwrap(), vec![b'v'; 40]);
        });
    }
}
