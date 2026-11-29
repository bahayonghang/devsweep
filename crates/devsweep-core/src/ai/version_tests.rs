use super::*;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
    },
};

const OLDEST: &str = "2026.1.1-acde";
const OLD: &str = "2026.2.1-acde";
const ACTIVE: &str = "2026.11.2-cafe";

fn pin(home: &Path, ver: &str) {
    let ps = format!(
        "& \"$PSScriptRoot\\versions\\{ver}\\node.exe\" \"$PSScriptRoot\\versions\\{ver}\\index.js\" @args\nexit $LASTEXITCODE\n"
    );
    let cmd = format!(
        "@echo off\n\"%~dp0versions\\{ver}\\node.exe\" \"%~dp0versions\\{ver}\\index.js\" %*\n"
    );
    for alias in ["agent", "cursor-agent"] {
        fs::write(home.join(format!("{alias}.cmd")), &cmd).unwrap();
        fs::write(home.join(format!("{alias}.ps1")), &ps).unwrap();
    }
}

fn fixture() -> TempDir {
    let temp = TempDir::new().unwrap();
    for v in [OLDEST, OLD, ACTIVE] {
        let dir = temp.path().join("versions").join(v);
        fs::create_dir_all(&dir).unwrap();
        for f in ["node.exe", "index.js"] {
            fs::write(dir.join(f), b"version fixture").unwrap();
        }
    }
    pin(temp.path(), ACTIVE);
    temp
}
fn plan(home: &Path) -> AiPlanV1 {
    plan_ai(
        &scan_home(AiProvider::CursorAgent, home),
        AiClass::SupersededVersion,
    )
    .unwrap()
}
struct FixtureTrash(PathBuf);
impl TrashRunner for FixtureTrash {
    fn move_to_trash(&self, path: &Path) -> anyhow::Result<()> {
        fs::rename(path, self.0.join(path.file_name().unwrap()))?;
        Ok(())
    }
}

#[test]
fn mapped_version_late_open_and_budget_refuse_the_whole_tree_but_a_sibling_can_recover() {
    let home = fixture();
    let dir = home.path().join("versions").join(OLD);
    let file = fs::File::open(dir.join("index.js")).unwrap();
    // SAFETY: the open file backs the entire read-only section. Keep only the view.
    let section = unsafe {
        CreateFileMappingW(
            file.as_raw_handle(),
            std::ptr::null(),
            PAGE_READONLY,
            0,
            0,
            std::ptr::null(),
        )
    };
    assert!(!section.is_null());
    let mapping = unsafe { MapViewOfFile(section, FILE_MAP_READ, 0, 0, 0) };
    assert!(!mapping.Value.is_null());
    unsafe { CloseHandle(section) };
    drop(file);
    let guarded = plan(home.path());
    unsafe { UnmapViewOfFile(mapping) };
    assert_eq!(guarded.targets.len(), 1);
    assert!(guarded.targets[0].relative_path.ends_with(OLDEST));
    assert!(
        guarded
            .refused
            .iter()
            .any(|r| r.relative_path.ends_with(OLD) && r.reason.starts_with("version_"))
    );
    let reviewed = plan(home.path());
    assert_eq!(reviewed.targets.len(), 2);
    let digest = preview_ai(&reviewed).unwrap().digest;
    let trash_dir = TempDir::new().unwrap();
    let trash = FixtureTrash(trash_dir.path().into());
    let held = fs::File::open(dir.join("node.exe")).unwrap();
    let denied = execute_ai(&reviewed, &digest, true, &NoopCancelObserver, &trash).unwrap_err();
    assert_eq!(denied.exit, AiExit::Stale);
    assert_eq!(fs::read_dir(trash_dir.path()).unwrap().count(), 0);
    drop(held);

    // A bounded walk must also account for directories, even when every file seen is idle.
    for n in 0..520 {
        fs::create_dir(dir.join(format!("sub{n}"))).unwrap();
    }
    let eligible = plan(home.path());
    assert_eq!(eligible.targets.len(), 1);
    assert!(
        eligible
            .refused
            .iter()
            .any(|r| r.relative_path.ends_with(OLD) && r.reason == "version_occupancy_unknown")
    );
    let preview = preview_ai(&eligible).unwrap();
    let result = execute_ai(
        &eligible,
        &preview.digest,
        true,
        &NoopCancelObserver,
        &trash,
    )
    .unwrap();
    assert_eq!(result.moved.len(), 1);
    let bundles = super::super::recovery_list(home.path()).unwrap();
    assert_eq!(bundles.bundles.len(), 1);
    let restore = restore_plan(home.path(), &bundles.bundles[0].id).unwrap();
    let fresh = preview_ai(&restore).unwrap();
    assert_ne!(fresh.digest, preview.digest);
    execute_ai(&restore, &fresh.digest, true, &NoopCancelObserver, &trash).unwrap();
    assert_eq!(
        fs::read(home.path().join("versions").join(OLDEST).join("index.js")).unwrap(),
        b"version fixture"
    );
    assert!(dir.join("node.exe").is_file());
}

#[test]
fn late_launcher_switch_and_unreadable_home_refuse_without_dispatch() {
    let home = fixture();
    let reviewed = plan(home.path());
    let preview = preview_ai(&reviewed).unwrap();
    pin(home.path(), OLD);
    let trash = RecordingTrash {
        calls: Mutex::default(),
        fail: false,
    };
    let err = execute_ai(
        &reviewed,
        &preview.digest,
        true,
        &NoopCancelObserver,
        &trash,
    )
    .unwrap_err();
    assert_eq!(err.exit, AiExit::Stale);
    assert!(trash.calls.lock().unwrap().is_empty());
    assert!(!home.path().join(".devsweep-recovery").exists());
    let after = plan(home.path());
    assert_eq!(after.targets.len(), 1);
    assert!(after.targets[0].relative_path.ends_with(OLDEST));
    let root_lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(home.path())
        .unwrap();
    let locked = scan_home(AiProvider::CursorAgent, home.path());
    assert!(locked.providers[0].rows.is_empty());
    drop(root_lock);
}

#[test]
fn switch_between_two_trash_moves_reports_the_already_recoverable_sibling() {
    struct SwitchingTrash<'a> {
        home: &'a Path,
        destination: &'a Path,
    }
    impl TrashRunner for SwitchingTrash<'_> {
        fn move_to_trash(&self, path: &Path) -> anyhow::Result<()> {
            fs::rename(path, self.destination.join(path.file_name().unwrap()))?;
            pin(self.home, OLD);
            Ok(())
        }
    }
    let home = fixture();
    let destination = TempDir::new().unwrap();
    let plan = plan(home.path());
    let preview = preview_ai(&plan).unwrap();
    let trash = SwitchingTrash {
        home: home.path(),
        destination: destination.path(),
    };
    let report = execute_ai(&plan, &preview.digest, true, &NoopCancelObserver, &trash)
        .expect("truthful partial report");
    assert_eq!(report.outcome, "partial");
    assert_eq!(report.code.as_deref(), Some("changed_identity"));
    assert_eq!(report.moved, [plan.targets[0].id.clone()]);
    assert_eq!(report.bundle_ids.len(), 1);
    assert!(home.path().join("versions").join(OLD).exists());
    assert_eq!(
        super::super::recovery_list(home.path()).unwrap().bundles[0].id,
        report.bundle_ids[0]
    );
}
