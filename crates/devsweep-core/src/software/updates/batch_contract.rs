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

fn with_dispatch_count<'a>(
    count: &'a mut Vec<OsString>,
    table: &'a str,
    status: ProcessStatus,
) -> impl FnMut(&ProcessRequest<'_>) -> ProcessResult + 'a {
    move |r| {
        if r.args.get(1).is_some_and(|arg| arg == "--id") {
            count.push(r.args[2].clone());
            return ProcessResult {
                status: status.clone(),
                output: Default::default(),
            };
        }
        if r.args
            .get(1)
            .is_some_and(|arg| arg == "--disable-interactivity")
        {
            return success(table);
        }
        fake_probe(r)
    }
}

struct ReplayFixture {
    _root: tempfile::TempDir,
    path: PathBuf,
    audit: PathBuf,
    plan: SoftwareUpdatePlanV2,
    table: String,
    calls: Vec<OsString>,
}

impl ReplayFixture {
    fn new() -> Self {
        let (_root, path, audit, plan, _) = fixture();
        Self {
            _root,
            path,
            audit,
            plan,
            table: ENGLISH.into(),
            calls: vec![],
        }
    }

    fn single(
        &mut self,
        status: ProcessStatus,
        fail_terminal: bool,
    ) -> Result<SoftwareUpdateReportV1, SoftwareUpdateError> {
        let plan = self.plan.packages[0].single(&self.plan.provider_fingerprint);
        let rows = parse_winget_upgrade(&self.table).unwrap();
        let row = rows.iter().find(|r| r.id == plan.package_id).unwrap();
        execute_software_update_with(
            with_dispatch_count(&mut self.calls, &self.table, status),
            self.path.as_os_str(),
            &plan,
            &update_digest(&plan, row).unwrap(),
            &self.audit,
            SupportAppendFault {
                fail_terminal,
                ..SupportAppendFault::NONE
            },
            &NoopCancelObserver,
        )
    }

    fn batch(
        &mut self,
        status: ProcessStatus,
        fault: SupportAppendFault,
    ) -> Result<SoftwareUpdateReportV2, SoftwareUpdateError> {
        let mut run = with_dispatch_count(&mut self.calls, &self.table, status);
        let program = self.path.as_os_str();
        let digest = batch::preview_batch_with(program, &self.plan, &mut run)
            .unwrap()
            .digest;
        batch::execute_batch_with(
            batch::BatchRequest {
                program,
                plan: &self.plan,
                digest: &digest,
                audit_path: &self.audit,
                cancel: &NoopCancelObserver,
            },
            run,
            |_| fault,
        )
    }

    fn change_installed_version(&mut self) {
        self.table = self.table.replace("7.43", "7.42");
        self.plan.packages[0].installed_version = "7.42".into();
    }

    fn remove_single_selector_for_legacy_journal(&self) {
        let path = self.audit.with_file_name("software-support.jsonl");
        let plan = self.plan.packages[0].single(&self.plan.provider_fingerprint);
        let legacy =
            authority_digest(&("devsweep.software.update.plan.v2", &plan, UPDATE_SCOPE)).unwrap();
        let mut old = String::new();
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            let mut value: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(value["plan_identity"], legacy);
            if value["phase"] == "started" {
                assert!(
                    value
                        .as_object_mut()
                        .unwrap()
                        .remove("update_selector_digest")
                        .is_some()
                );
            }
            old.push_str(&value.to_string());
            old.push('\n');
        }
        std::fs::write(path, old).unwrap();
    }
}

#[test]
fn batch_uncertainty_blocks_single_dispatch_even_if_the_installed_version_changes() {
    for fail_terminal in [false, true] {
        let mut f = ReplayFixture::new();
        f.plan.packages.truncate(1);
        let report = f
            .batch(
                ProcessStatus::Timeout,
                SupportAppendFault {
                    fail_terminal,
                    ..SupportAppendFault::NONE
                },
            )
            .unwrap();
        assert_eq!(report.items[0].state, UpdateBatchState::Unknown);
        f.change_installed_version();
        assert_eq!(
            f.single(ProcessStatus::Success, false).unwrap_err().code(),
            "previous_update_unknown"
        );
        assert_eq!(f.calls.len(), 1);
        f.plan.packages[0].available_version = "7.47".into();
        f.table = f.table.replace("7.46", "7.47");
        f.single(ProcessStatus::Success, false).unwrap();
        assert_eq!(f.calls.len(), 2);
    }
}

#[test]
fn single_uncertainty_blocks_only_its_batch_member_with_current_and_legacy_journals() {
    for legacy in [false, true] {
        for fail_terminal in [false, true] {
            let mut f = ReplayFixture::new();
            assert_eq!(
                f.single(ProcessStatus::Timeout, fail_terminal)
                    .unwrap()
                    .outcome,
                SoftwareUpdateOutcome::Unknown
            );
            if legacy {
                f.remove_single_selector_for_legacy_journal();
            } else {
                f.change_installed_version();
            }
            let report = f
                .batch(ProcessStatus::Success, SupportAppendFault::NONE)
                .unwrap();
            assert_eq!(
                report.items[0].error_code.as_deref(),
                Some("previous_update_unknown")
            );
            assert_eq!(
                f.calls,
                f.plan
                    .packages
                    .iter()
                    .map(|p| OsString::from(&p.package_id))
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn shared_lock_and_known_outcomes_do_not_create_a_permanent_update_block() {
    let mut f = ReplayFixture::new();
    f.plan.packages.truncate(1);
    let lock = SoftwareSupportJournal::open(&f.audit).unwrap();
    assert_eq!(
        f.single(ProcessStatus::Success, false).unwrap_err().code(),
        "audit_unavailable"
    );
    assert_eq!(
        f.batch(ProcessStatus::Success, SupportAppendFault::NONE)
            .unwrap_err()
            .code(),
        "audit_unavailable"
    );
    assert!(f.calls.is_empty());
    drop(lock);
    let report = f
        .batch(
            ProcessStatus::Success,
            SupportAppendFault {
                fail_started: true,
                ..SupportAppendFault::NONE
            },
        )
        .unwrap();
    assert_eq!(report.items[0].state, UpdateBatchState::Skipped);
    assert!(f.calls.is_empty());
    let missing = f.single(ProcessStatus::NotFound, false).unwrap();
    assert_eq!(missing.outcome, SoftwareUpdateOutcome::Failed);
    assert_eq!(missing.error_code.as_deref(), Some("provider_missing"));
    let restart = ProcessStatus::Exit {
        code: Some(0x8A15_0109_u32 as i32),
    };
    let batch = f.batch(restart.clone(), SupportAppendFault::NONE).unwrap();
    assert_eq!(batch.items[0].state, UpdateBatchState::RestartRequired);
    assert_eq!(
        f.single(restart, false).unwrap().outcome,
        SoftwareUpdateOutcome::RestartRequired
    );
    assert_eq!(f.calls.len(), 3);
}
