use super::*;
use devsweep_core::optimize::{BatchOutcome, BatchSkipReason, PrecheckReason};

#[test]
fn desktop_batch_selection_preview_confirmation_and_history_use_the_same_executor() {
    let dir = std::env::temp_dir().join(format!(
        "devsweep-optimize-batch-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("optimize.jsonl");
    let mut session = Session::unbacked();
    session.optimize_batch.executor =
        Some(Arc::new(MaintenanceExecutor::isolated_batch_fixture(&path)));
    session.show_mode(Mode::Optimize);
    assert!(session.batch().selected.is_empty());
    session.toggle_batch_item("settings.search");
    session.toggle_batch_item("guidance.drive_optimize");
    assert!(session.batch().selected.is_empty());
    let ids = ["maintenance.clock_probe", "maintenance.retrim", "dns.flush"];
    for id in ids {
        session.toggle_batch_item(id);
    }
    session.review_batch();
    let old = session.take_jobs().pop().unwrap().run();
    session.toggle_batch_item("dns.flush");
    assert!(!session.apply_job(old));
    session.toggle_batch_item("dns.flush");
    session.review_batch();
    let review = session.take_jobs().pop().unwrap().run();
    assert!(session.apply_job(review));
    let previous = session.batch_generation();
    assert_eq!(
        session.batch().ordered_preview().unwrap().operations.len(),
        3
    );
    session.open_settings();
    session.confirm_batch(previous);
    assert!(session.take_jobs().is_empty());
    assert!(!session.batch().reviewed());
    session.show_mode(Mode::Clean);
    session.show_mode(Mode::Optimize);
    session.confirm_batch(previous);
    assert!(session.take_jobs().is_empty());
    session.review_batch();
    let review = session.take_jobs().pop().unwrap().run();
    assert!(session.apply_job(review));
    let generation = session.batch_generation();
    let ticket = session.confirmation().unwrap();
    assert!(session.confirm(ticket));
    assert!(!session.confirm(ticket));
    assert!(
        !session.apply_job(JobResult::OptimizeBatch {
            generation,
            result: Err(BatchError::Worker(Fault::Interrupted)),
        }),
        "a late preview failure must not release a confirmed batch"
    );
    let mut jobs = session.take_jobs();
    assert_eq!(jobs.len(), 1);
    assert!(session.batch().running());
    assert_eq!(session.request_window_close(false), WindowClose::Wait);
    session.cancel_batch(previous);
    session.toggle_batch_item("dns.flush");
    assert_eq!(session.batch().selected.len(), 3);
    assert!(session.apply_job(jobs.pop().unwrap().run()));
    assert_eq!(session.request_window_close(false), WindowClose::Exit);
    let report = session.batch().report.as_ref().unwrap();
    assert_eq!(report.outcomes.len(), 3);
    assert!(matches!(
        report.outcomes[0].outcome,
        BatchOutcome::Failed { .. }
    ));
    assert_eq!(
        report.outcomes[1].outcome,
        BatchOutcome::Skipped {
            reason: BatchSkipReason::Precheck(PrecheckReason::UacDeclined)
        }
    );
    assert_eq!(report.outcomes[2].outcome, BatchOutcome::Succeeded);
    let history = std::fs::read_to_string(&path).unwrap();
    assert!(
        report
            .outcomes
            .iter()
            .all(|item| history.contains(&item.operation_id))
    );
    assert!(history.lines().all(|line| line.contains(&report.batch_id)));

    // A single operation has an independent plan and live digest.
    for id in &ids[..2] {
        session.toggle_batch_item(id);
    }
    session.review_batch();
    let review = session.take_jobs().pop().unwrap().run();
    assert!(session.apply_job(review));
    let single = session.confirmation().unwrap();
    assert_eq!(
        session.batch().single_preview().unwrap().operation_id,
        "dns.flush"
    );
    assert!(!session.confirm(ticket));
    session.apply_key(NavKey::Enter);
    assert!(session.take_jobs().is_empty());
    assert!(session.confirm(single));
    assert!(!session.confirm(single));
    let job = session.take_jobs().pop().unwrap();
    assert!(session.apply_job(job.run()));
    let item = session.batch().single_result.as_ref().unwrap();
    assert_eq!(item.catalogue_id, "dns.flush");
    assert_eq!(
        item.outcome,
        devsweep_core::optimize::MaintenanceExecutionOutcome::Succeeded
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(dir.join("optimize.lock")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn single_settings_review_is_not_a_batch_or_a_completed_maintenance_task() {
    let dir = std::env::temp_dir().join(format!("devsweep-handoff-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("audit.jsonl");
    let mut session = Session::unbacked();
    session.optimize_batch.executor =
        Some(Arc::new(MaintenanceExecutor::isolated_batch_fixture(&path)));
    session.show_mode(Mode::Optimize);
    session.toggle_batch_item("dns.flush");
    session.toggle_batch_guidance();
    session.activate_mode_row(Mode::Optimize, "guidance.network_reset");
    assert!(session.take_jobs().is_empty());
    assert!(session.confirmation().is_none());
    session.activate_mode_row(Mode::Optimize, "settings.search");
    let preview = session
        .take_jobs()
        .pop()
        .expect("independent Settings preview");
    assert!(session.apply_job(preview.run()));
    assert_eq!(session.batch().selected, ["dns.flush"]);
    let stale = session.confirmation().unwrap();
    session.toggle_batch_item("maintenance.clock_probe");
    assert!(!session.confirm(stale));
    session.activate_mode_row(Mode::Optimize, "settings.search");
    let preview = session.take_jobs().pop().unwrap();
    assert!(session.apply_job(preview.run()));
    let ticket = session.confirmation().unwrap();
    assert!(session.confirm(ticket));
    assert!(!session.confirm(ticket));
    let job = session.take_jobs().pop().unwrap();
    assert!(session.apply_job(job.run()));
    assert!(session.batch().report.is_none());
    let audit = std::fs::read_to_string(&path).unwrap();
    assert!(audit.contains("settings.search") && audit.contains("launched"));
    assert!(!audit.contains("dns.flush"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unbacked_and_clean_fixture_sessions_cannot_run_maintenance() {
    let mut session = Session::unbacked();
    session.show_mode(Mode::Optimize);
    session.toggle_batch_item("dns.flush");
    session.review_batch();
    assert!(session.take_jobs().is_empty());
    assert!(session.install_clean_review_fixture("en:review"));
    session.review_batch();
    assert!(session.take_jobs().is_empty());
}

fn update_fixture() -> devsweep_core::optimize::WindowsUpdateObservation {
    use devsweep_core::optimize::{
        UpdateEvidence, UpdateEvidenceGap, UpdateObservationStatus, WindowsUpdateObservation,
    };
    WindowsUpdateObservation {
        status: UpdateObservationStatus::Partial,
        pending_updates: UpdateEvidence::Known { value: 3 },
        reboot_required: UpdateEvidence::Unknown {
            reason: UpdateEvidenceGap::AccessDenied,
        },
        reboot_indicators: Vec::new(),
    }
}

#[test]
fn update_observation_has_no_batch_or_dispatch_authority() {
    let mut session = Session::unbacked();
    session.update_probe = update_fixture;
    let read = session.toggle_update_observation().unwrap();
    assert!(session.toggle_update_observation().is_none());
    session.finish_update_observation(read());
    assert_eq!(
        session.update_observation.as_ref().unwrap(),
        &update_fixture()
    );
    assert!(session.batch().selected.is_empty());
    assert!(session.batch().review.is_none());
    assert!(session.toggle_update_observation().is_none());
    assert!(session.update_observation.is_none());
}

#[cfg(windows)]
#[test]
#[ignore = "opens an isolated native Optimize page for acceptance"]
fn native_windows_update_receipt() {
    let scene = std::env::var("DEVSWEEP_UPDATE_RECEIPT").unwrap();
    let (language, theme) = scene.split_once(':').unwrap();
    let mut session = Session::unbacked();
    session.show_mode(Mode::Optimize);
    session.update_probe = update_fixture;
    session.set_locale(if language == "zh" {
        Locale::ZhCn
    } else {
        Locale::En
    });
    session.set_theme(if theme == "dark" {
        crate::preferences::DesktopTheme::Dark
    } else {
        crate::preferences::DesktopTheme::Light
    });
    crate::view::run_update_receipt(session);
}
