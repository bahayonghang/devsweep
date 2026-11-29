#[cfg(windows)]
use std::path::Path;

use devsweep_core::filesystem::occupancy::{
    FileOccupancy, OccupancyBudget, UnknownReason, query_file_occupancy,
};

#[cfg(not(windows))]
#[test]
fn every_path_on_an_unsupported_platform_is_unknown() {
    let temp = tempfile::tempdir().unwrap();
    let existing = temp.path().join("existing");
    std::fs::write(&existing, b"unused").unwrap();
    let missing = temp.path().join("missing");
    let facts: Vec<_> = query_file_occupancy(
        [existing.as_path(), missing.as_path()],
        OccupancyBudget::default(),
    )
    .collect();
    assert_eq!(
        facts,
        [
            (
                existing.as_path(),
                FileOccupancy::Unknown {
                    reason: UnknownReason::UnsupportedPlatform,
                    observed_owners: vec![]
                }
            ),
            (
                missing.as_path(),
                FileOccupancy::Unknown {
                    reason: UnknownReason::UnsupportedPlatform,
                    observed_owners: vec![]
                }
            )
        ]
    );
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        fs::{self, File},
        io::{BufRead, BufReader, Read, Write},
        os::windows::{io::AsRawHandle, process::CommandExt},
        process::{Child, Command, Stdio},
    };
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{CREATE_NO_WINDOW, GetProcessTimes},
    };

    const FIXTURE: &str = "DEVSWEEP_OCCUPANCY_FIXTURE";

    #[test]
    fn file_holder_fixture() {
        let Some(path) = std::env::var_os(FIXTURE) else {
            return;
        };
        let _file = File::open(path).unwrap();
        println!("HOLDER_READY");
        std::io::stdout().flush().unwrap();
        std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
    }

    struct Holder(Child);
    impl Holder {
        fn start(dir: &Path, stem: &str, file: &Path) -> Self {
            let exe = dir.join(format!("{stem}.exe"));
            fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
            let mut holder = Self(
                Command::new(exe)
                    .args(["--exact", "windows::file_holder_fixture", "--nocapture"])
                    .env(FIXTURE, file)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .unwrap(),
            );
            let output = holder.0.stdout.as_mut().unwrap();
            assert!(
                BufReader::new(output)
                    .lines()
                    .map_while(Result::ok)
                    .any(|line| line.contains("HOLDER_READY"))
            );
            holder
        }
        fn creation_time(&self) -> u64 {
            let mut creation = FILETIME::default();
            let mut exit = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            // SAFETY: the child handle is live and the four FILETIME buffers are writable.
            assert_ne!(
                unsafe {
                    GetProcessTimes(
                        self.0.as_raw_handle(),
                        &mut creation,
                        &mut exit,
                        &mut kernel,
                        &mut user,
                    )
                },
                0
            );
            u64::from(creation.dwHighDateTime) << 32 | u64::from(creation.dwLowDateTime)
        }
    }
    impl Drop for Holder {
        fn drop(&mut self) {
            drop(self.0.stdin.take());
            let _ = self.0.wait();
        }
    }

    #[test]
    fn each_file_reports_only_its_own_live_process_or_idle() {
        let temp = tempfile::tempdir().unwrap();
        let paths = ["first.txt", "idle.txt", "second.txt"].map(|name| temp.path().join(name));
        for path in &paths {
            fs::write(path, b"fixture").unwrap();
        }
        let first = Holder::start(temp.path(), "first-holder", &paths[0]);
        let second = Holder::start(temp.path(), "second-holder", &paths[2]);
        let paths = paths.map(|path| path.canonicalize().unwrap());
        let facts: Vec<_> = query_file_occupancy(
            paths.each_ref().map(|path| path.as_path()),
            OccupancyBudget::default(),
        )
        .collect();
        assert_eq!(facts.len(), paths.len());
        assert_eq!(facts[1], (paths[1].as_path(), FileOccupancy::Idle));
        for (index, holder, stem) in [(0, &first, "first-holder"), (2, &second, "second-holder")] {
            assert_eq!(facts[index].0, paths[index]);
            let FileOccupancy::Occupied(owners) = &facts[index].1 else {
                panic!("missing owners: {:?}", facts[index]);
            };
            assert_eq!(owners.len(), 1, "{owners:?}");
            assert_eq!(owners[0].pid, holder.0.id());
            assert_eq!(owners[0].creation_time_filetime, holder.creation_time());
            assert_eq!(Path::new(&owners[0].name).file_stem().unwrap(), stem);
        }
    }

    #[test]
    fn missing_or_unexamined_files_are_unknown() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing.txt");
        let existing = temp.path().join("existing.txt");
        fs::write(&existing, b"fixture").unwrap();
        let budget = OccupancyBudget {
            max_paths: 1,
            ..OccupancyBudget::default()
        };
        let facts: Vec<_> =
            query_file_occupancy([missing.as_path(), existing.as_path()], budget).collect();
        assert_eq!(
            facts,
            [
                (
                    missing.as_path(),
                    FileOccupancy::Unknown {
                        reason: UnknownReason::QueryFailed,
                        observed_owners: vec![]
                    }
                ),
                (
                    existing.as_path(),
                    FileOccupancy::Unknown {
                        reason: UnknownReason::PathLimit,
                        observed_owners: vec![]
                    }
                )
            ]
        );
        let budget = OccupancyBudget {
            max_duration: std::time::Duration::ZERO,
            ..OccupancyBudget::default()
        };
        assert_eq!(
            query_file_occupancy([existing.as_path()], budget)
                .next()
                .unwrap()
                .1,
            FileOccupancy::Unknown {
                reason: UnknownReason::TimeLimit,
                observed_owners: vec![]
            }
        );
    }
    #[test]
    fn file_with_only_a_mapped_view_cannot_be_idle() {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Memory::{
                CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
            },
        };
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mapped.bin");
        fs::write(&path, b"view-only fixture").unwrap();
        let file = File::open(&path).unwrap();
        // SAFETY: the file handle is live. The anonymous mapping uses the existing file size.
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
        // SAFETY: section is a valid read-only mapping, mapped at offset zero.
        let view = unsafe { MapViewOfFile(section, FILE_MAP_READ, 0, 0, 0) };
        // SAFETY: the section handle is no longer needed and is closed exactly once.
        unsafe {
            CloseHandle(section);
        }
        drop(file);
        assert!(!view.Value.is_null());
        let (_, result) = query_file_occupancy([path.as_path()], OccupancyBudget::default())
            .next()
            .unwrap();
        let held = Holder::start(temp.path(), "reported-holder", &path);
        let snapshot = devsweep_core::analysis::analyze_path(temp.path(), None, None).unwrap();
        let node = snapshot
            .snapshot()
            .nodes
            .iter()
            .find(|node| node.name == "mapped.bin")
            .unwrap();
        let explain =
            devsweep_core::analysis::explain_analyze_node(snapshot.snapshot(), node.id).unwrap();
        drop(held);
        // SAFETY: this is the live view returned by MapViewOfFile, released once.
        unsafe {
            UnmapViewOfFile(view);
        }
        assert!(
            explain
                .lock
                .owners
                .iter()
                .any(|owner| owner.name.starts_with("reported-holder"))
        );
        match result {
            FileOccupancy::Occupied(owners) => {
                assert!(owners.iter().any(|owner| owner.pid == std::process::id()))
            }
            FileOccupancy::Unknown {
                reason: UnknownReason::OwnerIdentityUnverified,
                ..
            } => {}
            unexpected => panic!(
                "expected a mapped owner or an unverified owner identity, got {unexpected:?}"
            ),
        }
        assert_eq!(
            query_file_occupancy([path.as_path()], OccupancyBudget::default())
                .next()
                .unwrap()
                .1,
            FileOccupancy::Idle
        );
    }
}
