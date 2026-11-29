use super::tests::{ENGLISH, fake_probe, native_fixture, success};
use super::*;
fn fixture() -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    SoftwareUpdatePlanV2,
    String,
) {
    let root = tempfile::tempdir().unwrap();
    let path = native_fixture(root.path());
    let audit = root.path().join("audit/software.jsonl");
    let fingerprint = bind_update_provider(path.as_os_str(), &mut fake_probe)
        .unwrap()
        .fingerprint;
    let packages = parse_winget_upgrade(ENGLISH)
        .unwrap()
        .into_iter()
        .take(3)
        .map(|r| PlannedUpdate {
            package_id: r.id,
            source: r.source,
            installed_version: r.installed_version,
            available_version: r.available_version,
        })
        .collect();
    let plan = SoftwareUpdatePlanV2 {
        version: 2,
        packages,
        provider_fingerprint: fingerprint,
    };
    let digest = batch::preview_batch_with(path.as_os_str(), &plan, &mut fake_probe)
        .unwrap()
        .digest;
    (root, path, audit, plan, digest)
}

#[test]
fn three_ordered_updates_bind_before_execution_and_drift_only_skips_the_late_item() {
    let (_root, path, audit, plan, digest) = fixture();
    let mut dispatched = Vec::new();
    let run = |req: &ProcessRequest<'_>| {
        if req.args.get(1).is_some_and(|s| s == "--id") {
            dispatched.push(req.args[2].to_string_lossy().into_owned());
            if dispatched.len() == 2 {
                return ProcessResult {
                    status: ProcessStatus::Exit { code: Some(27) },
                    output: Default::default(),
                };
            }
            return success("");
        }
        if req
            .args
            .get(1)
            .is_some_and(|s| s == "--disable-interactivity")
            && !dispatched.is_empty()
        {
            let changed = ENGLISH
                .lines()
                .filter(|l| !l.contains("Bandisoft.Bandizip"))
                .collect::<Vec<_>>()
                .join("\n")
                .replace("1.1.83", "1.1.84");
            return success(&changed);
        }
        fake_probe(req)
    };
    let report = batch::execute_batch_with(
        batch::BatchRequest {
            program: path.as_os_str(),
            plan: &plan,
            digest: &digest,
            audit_path: &audit,
            cancel: &NoopCancelObserver,
        },
        run,
        |_| SupportAppendFault::NONE,
    )
    .unwrap();
    assert_eq!(
        dispatched,
        ["Bandisoft.Bandizip", "DuongDieuPhap.ImageGlass"]
    );
    let outcomes = report.items.iter().map(|r| r.state).collect::<Vec<_>>();
    assert_eq!(
        outcomes,
        [
            UpdateBatchState::Updated,
            UpdateBatchState::Failed,
            UpdateBatchState::Skipped
        ]
    );
    assert_eq!(
        report.items[2].error_code.as_deref(),
        Some("version_changed")
    );
    let journal = std::fs::read_to_string(audit.with_file_name("software-support.jsonl")).unwrap();
    let records: Vec<serde_json::Value> = journal
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        report
            .items
            .iter()
            .map(|r| &r.operation_id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        3
    );
    for (i, item) in report.items.iter().enumerate() {
        let rows: Vec<_> = records
            .iter()
            .filter(|r| r["operation_id"] == item.operation_id)
            .collect();
        assert_eq!(rows.len(), if i == 2 { 2 } else { 3 });
        assert!(rows.iter().all(|r| r["item"]["batch_id"] == report.batch_id
            && r["item"]["package_id"] == plan.packages[i].package_id));
    }
}
#[test]
fn entry_drift_rejects_every_item_before_audit_or_target_process() {
    let (_root, path, audit, plan, digest) = fixture();
    let mut issued = 0;
    let run = |r: &ProcessRequest<'_>| {
        if r.args.get(1).is_some_and(|v| v == "--id") {
            issued += 1;
        }
        if r.args
            .get(1)
            .is_some_and(|v| v == "--disable-interactivity")
        {
            return success(&ENGLISH.replace("1.1.83", "1.1.84"));
        }
        fake_probe(r)
    };
    let res = batch::execute_batch_with(
        batch::BatchRequest {
            program: path.as_os_str(),
            plan: &plan,
            digest: &digest,
            audit_path: &audit,
            cancel: &NoopCancelObserver,
        },
        run,
        |_| SupportAppendFault::NONE,
    );
    assert!(matches!(res, Err(SoftwareUpdateError::StaleConfirmation)));
    assert_eq!(issued, 0);
    assert!(!audit.with_file_name("software-support.jsonl").exists());
}

#[test]
fn terminal_audit_failure_stops_the_batch_and_a_new_run_skips_the_unknown_item() {
    let (_root, path, audit, plan, digest) = fixture();
    let request = || batch::BatchRequest {
        program: path.as_os_str(),
        plan: &plan,
        digest: &digest,
        audit_path: &audit,
        cancel: &NoopCancelObserver,
    };
    let mut issued = Vec::new();
    let mut run = |r: &ProcessRequest<'_>| {
        if r.args.get(1).is_some_and(|v| v == "--id") {
            issued.push(r.args[2].clone());
        }
        fake_probe(r)
    };
    let report = batch::execute_batch_with(request(), &mut run, |i| SupportAppendFault {
        fail_terminal: i == 0,
        fail_started: false,
    })
    .unwrap();
    assert_eq!(
        report.items.iter().map(|i| i.state).collect::<Vec<_>>(),
        [
            UpdateBatchState::Unknown,
            UpdateBatchState::Skipped,
            UpdateBatchState::Skipped
        ]
    );
    assert_eq!(
        report.items[0].error_code.as_deref(),
        Some("terminal_audit_unavailable")
    );
    let journal = std::fs::read_to_string(audit.with_file_name("software-support.jsonl")).unwrap();
    assert_eq!(journal.lines().count(), 4);
    let report =
        batch::execute_batch_with(request(), &mut run, |_| SupportAppendFault::NONE).unwrap();
    assert_eq!(
        report.items[0].error_code.as_deref(),
        Some("previous_update_unknown")
    );
    assert_eq!(
        issued,
        plan.packages
            .iter()
            .map(|p| OsString::from(&p.package_id))
            .collect::<Vec<_>>()
    );
}

#[test]
fn cancellation_during_installer_preserves_its_restart_and_skips_remaining_items() {
    let (_root, path, audit, plan, digest) = fixture();
    let cancel = FlagCancelObserver::default();
    let mut issued = 0;
    let run = |r: &ProcessRequest<'_>| {
        if r.args.get(1).is_some_and(|v| v == "--id") {
            issued += 1;
            cancel.request_cancel();
            assert!(!r.cancel.is_cancel_requested());
            return ProcessResult {
                status: ProcessStatus::Exit {
                    code: Some(0x8A15_0109_u32 as i32),
                },
                output: Default::default(),
            };
        }
        fake_probe(r)
    };
    let report = batch::execute_batch_with(
        batch::BatchRequest {
            program: path.as_os_str(),
            plan: &plan,
            digest: &digest,
            audit_path: &audit,
            cancel: &cancel,
        },
        run,
        |_| SupportAppendFault::NONE,
    )
    .unwrap();
    assert_eq!(issued, 1);
    assert_eq!(
        report.items.iter().map(|i| i.state).collect::<Vec<_>>(),
        [
            UpdateBatchState::RestartRequired,
            UpdateBatchState::Skipped,
            UpdateBatchState::Skipped
        ]
    );
    assert!(
        report.items[1..]
            .iter()
            .all(|i| i.error_code.as_deref() == Some("canceled_before_start"))
    );
}
#[test]
fn interrupted_installer_stays_unknown_and_start_failure_prevents_later_dispatch() {
    let (_root, path, audit, plan, digest) = fixture();
    let mut issued = 0;
    let run = |r: &ProcessRequest<'_>| {
        if r.args.get(1).is_some_and(|v| v == "--id") {
            issued += 1;
            return ProcessResult {
                status: ProcessStatus::Timeout,
                output: Default::default(),
            };
        }
        fake_probe(r)
    };
    let report = batch::execute_batch_with(
        batch::BatchRequest {
            program: path.as_os_str(),
            plan: &plan,
            digest: &digest,
            audit_path: &audit,
            cancel: &NoopCancelObserver,
        },
        run,
        |i| SupportAppendFault {
            fail_started: i == 1,
            fail_terminal: false,
        },
    )
    .unwrap();
    assert_eq!(issued, 1);
    assert_eq!(
        report.items.iter().map(|i| i.state).collect::<Vec<_>>(),
        [
            UpdateBatchState::Unknown,
            UpdateBatchState::Skipped,
            UpdateBatchState::Skipped
        ]
    );
    assert_eq!(
        report.items[0].error_code.as_deref(),
        Some("unknown_after_dispatch")
    );
}
