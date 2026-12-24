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
fn maintenance_confirmation_warns_only_for_removals_ready_in_this_preview() {
    use crate::ui::ButtonKind::{Danger, Primary};

    let path = Path::new("unused-preview-only.jsonl");
    let mut session = Session::unbacked();
    session.optimize_batch.executor = Some(Arc::new(MaintenanceExecutor::observed_batch_fixture(
        path,
        |_| panic!("a preview cannot dispatch"),
    )));
    session.show_mode(Mode::Optimize);
    let review = |session: &mut Session| {
        session.review_batch();
        let preview = session.take_jobs().pop().unwrap();
        assert!(session.apply_job(preview.run()));
        session.batch().confirmation_control(Locale::En).unwrap()
    };
    session.toggle_batch_item("dns.flush");
    assert_eq!(review(&mut session), ("Flush DNS cache", Primary));
    session.toggle_batch_item("maintenance.dead_startup");
    assert_eq!(review(&mut session), ("Run reviewed maintenance", Danger));
    session.toggle_batch_item("dns.flush");
    assert_eq!(review(&mut session), ("Remove broken entries", Danger));
    assert_eq!(
        session.batch().confirmation_control(Locale::ZhCn),
        Some(("移除失效启动项", Danger))
    );

    session.apply_key(NavKey::Escape);
    session.toggle_batch_guidance();
    session.activate_mode_row(Mode::Optimize, "guidance.network_reset");
    assert!(session.batch().confirmation_control(Locale::En).is_none());
    session.activate_mode_row(Mode::Optimize, "settings.search");
    let preview = session.take_jobs().pop().unwrap();
    assert!(session.apply_job(preview.run()));
    assert_eq!(
        session.batch().confirmation_control(Locale::En),
        Some(("Open search settings", Primary))
    );

    session.optimize_batch.executor =
        Some(Arc::new(MaintenanceExecutor::isolated_batch_fixture(path)));
    session.toggle_batch_item("dns.flush");
    assert_eq!(review(&mut session), ("Run reviewed maintenance", Primary));
    session.toggle_batch_item("dns.flush");
    assert_eq!(review(&mut session).1, Primary);
}

#[test]
fn discarded_review_keeps_focus_and_a_mismatched_preview_never_arms_confirm() {
    let mut session = Session::unbacked();
    session.optimize_batch.executor = Some(Arc::new(MaintenanceExecutor::isolated_batch_fixture(
        Path::new("unused-preview-only.jsonl"),
    )));
    session.show_mode(Mode::Optimize);
    for id in ["maintenance.retrim", "dns.flush"] {
        assert!(session.focus_visible_row(id));
        session.toggle_batch_item(id);
    }
    session.review_batch();
    let mut preview = session.take_jobs().pop().unwrap().run();
    let JobResult::OptimizeBatch {
        result: Ok(BatchDelivery::Review(Reviewed::Ordered(_, items))),
        ..
    } = &mut preview
    else {
        panic!("ordered preview")
    };
    items.operations.swap(0, 1);
    session.apply_job(preview);
    assert!(session.confirmation().is_none());
    session.apply_key(NavKey::RowDown);
    session.apply_key(NavKey::Enter);
    assert!(session.batch().showing_review());
    assert_eq!(
        session.shell().focused_row(Mode::Optimize),
        Some("dns.flush")
    );
    session.apply_key(NavKey::Escape);
    assert_eq!(
        session.shell().focused_row(Mode::Optimize),
        Some("dns.flush")
    );
    assert_eq!(
        session.batch().selected,
        ["maintenance.retrim", "dns.flush"]
    );
    session.review_batch();
    let preview = session.take_jobs().pop().unwrap().run();
    session.apply_job(preview);
    let old = session.confirmation().unwrap();
    session.apply_key(NavKey::Escape);
    assert!(!session.confirm(old));
    assert!(!session.batch().showing_review());
}

#[test]
fn stale_and_mixed_maintenance_never_count_refusals_or_unverified_changes() {
    let dir = std::env::temp_dir().join(format!("devsweep-mixed-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("audit.jsonl");
    let (calls, invoked) = std::sync::mpsc::channel();
    let mut session = Session::unbacked();
    session.optimize_batch.executor = Some(Arc::new(MaintenanceExecutor::observed_batch_fixture(
        &path,
        move |id| calls.send(id.to_owned()).unwrap(),
    )));
    session.show_mode(Mode::Optimize);
    let ids = [
        "maintenance.clock_probe",
        "maintenance.clock_sync",
        "dns.flush",
        "maintenance.image_scan",
        "maintenance.retrim",
    ];
    for id in ids {
        session.toggle_batch_item(id);
    }
    for stale in [true, false] {
        session.review_batch();
        let preview = session.take_jobs().pop().unwrap().run();
        session.apply_job(preview);
        let ticket = session.confirmation().unwrap();
        assert!(session.confirm(ticket));
        let mut job = session.take_jobs().pop().unwrap();
        if stale {
            let BackgroundJob::OptimizeBatch(BatchJob::Execute { digest, .. }) = &mut job else {
                panic!("execute")
            };
            *digest = format!("sha256:{}", "0".repeat(64));
        }
        assert!(session.apply_job(job.run()));
        assert!(!session.confirm(ticket));
        if stale {
            assert!(matches!(session.batch().error, Some(BatchError::Stale)));
            assert!(invoked.try_iter().next().is_none());
            session.apply_key(NavKey::Escape);
        }
    }
    let receipt = session.batch().evidence(Locale::En);
    assert_eq!(receipt.completed, 1);
    assert_eq!(
        receipt.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        ids
    );
    for (row, status) in receipt.rows.iter().zip([
        "Failed",
        "Skipped",
        "Succeeded",
        "Outcome unknown",
        "Refused",
    ]) {
        assert!(row.status.contains(status), "{} · {}", row.id, row.status);
    }
    assert_eq!(
        invoked.try_iter().collect::<Vec<_>>(),
        [ids[0], ids[2], ids[3]]
    );
    let chinese = session.batch().evidence(Locale::ZhCn);
    assert!(
        chinese.rows[3].status.contains("已派发") && chinese.rows[3].status.contains("结果未知")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cancel_during_dispatch_retains_receipts_and_stops_only_between_items() {
    use std::sync::mpsc;
    let dir = std::env::temp_dir().join(format!("devsweep-stop-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("audit.jsonl");
    let (calls, invoked) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let mut session = Session::unbacked();
    session.optimize_batch.executor = Some(Arc::new(MaintenanceExecutor::observed_batch_fixture(
        &path,
        move |id| {
            calls.send(id.to_owned()).unwrap();
            if id == "dns.flush" {
                wait.lock().unwrap().recv().unwrap();
            }
        },
    )));
    session.show_mode(Mode::Optimize);
    for id in ["maintenance.clock_probe", "dns.flush", "maintenance.retrim"] {
        session.toggle_batch_item(id);
    }
    session.review_batch();
    let preview = session.take_jobs().pop().unwrap().run();
    session.apply_job(preview);
    let ticket = session.confirmation().unwrap();
    assert!(session.confirm(ticket));
    let job = session.take_jobs().pop().unwrap();
    let worker = std::thread::spawn(move || job.run());
    assert_eq!(invoked.recv().unwrap(), "maintenance.clock_probe");
    assert_eq!(invoked.recv().unwrap(), "dns.flush");
    let current = session.batch().evidence(Locale::En);
    assert!(current.rows[0].status.contains("Failed"));
    assert!(current.rows[1].status.contains("Running"));
    assert!(current.rows[2].status.contains("Not started"));
    session.cancel_batch(session.batch_generation());
    assert!(session.batch().cancel_requested());
    assert_eq!(session.request_window_close(false), WindowClose::Wait);
    release.send(()).unwrap();
    assert!(session.apply_job(worker.join().unwrap()));
    let done = session.batch().evidence(Locale::En);
    assert_eq!(done.completed, 1);
    assert!(done.rows[1].status.contains("Succeeded"));
    assert!(done.rows[2].status.starts_with("Canceled"));
    assert!(invoked.try_iter().next().is_none());
    let audit = std::fs::read_to_string(&path).unwrap();
    for row in &done.rows {
        assert!(audit.contains(row.audit.as_ref().unwrap()));
    }
    std::fs::remove_dir_all(dir).unwrap();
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
    let receipt = session.batch().evidence(Locale::En);
    assert_eq!(receipt.completed, 0);
    assert!(receipt.rows[0].status.contains("Settings opened"));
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
impl Session {
    pub(crate) fn run_review_receipt(mut self, scene: &str) -> usize {
        let value = std::env::var("DEVSWEEP_REVIEW_RECEIPT").unwrap();
        let parts: Vec<_> = value.split(':').collect();
        let [name, lang, theme, scale, calls] = parts.as_slice() else {
            panic!("expected scene:en|zh:light|dark:100|110|125:expected_dispatches");
        };
        assert_eq!(*name, scene);
        self.set_locale(match *lang {
            "en" => Locale::En,
            "zh" => Locale::ZhCn,
            _ => panic!("invalid language"),
        });
        self.set_theme(match *theme {
            "dark" => DesktopTheme::Dark,
            "light" => DesktopTheme::Light,
            _ => panic!("invalid theme"),
        });
        assert!(matches!(*scale, "100" | "110" | "125"));
        self.set_text_scale(scale.parse().unwrap());
        let expected = calls.parse().unwrap();
        assert!(self.files.is_none() && !self.background_jobs);
        self.review_fixture = true;
        self.update_probe = update_fixture;
        crate::view::run(self);
        expected
    }
}

#[cfg(windows)]
#[test]
#[ignore = "full Windows shell with isolated maintenance executor and synthetic update observations"]
fn native_maintenance_review_receipt() {
    let value = std::env::var("DEVSWEEP_REVIEW_RECEIPT").unwrap();
    let scene = value.split(':').next().unwrap();
    let dir = std::env::temp_dir().join(format!("devsweep-review-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("audit.jsonl");
    let (calls, invoked) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let pause = scene == "cancel";
    let mut session = Session::unbacked();
    session.optimize_batch.executor = Some(Arc::new(MaintenanceExecutor::observed_batch_fixture(
        &path,
        move |id| {
            calls.send(id.to_owned()).unwrap();
            if pause && id == "dns.flush" {
                wait.lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(120))
                    .expect("activate Stop after current item");
            }
        },
    )));
    session.optimize_batch.fixture = true;
    session.show_mode(Mode::Optimize);
    let ids: &[&str] = match scene {
        "catalogue" => &[],
        "single" => &["dns.flush"],
        "refused" => &["maintenance.retrim"],
        "mixed" => &[
            "maintenance.clock_probe",
            "maintenance.clock_sync",
            "dns.flush",
            "maintenance.image_scan",
            "maintenance.retrim",
        ],
        "cancel" => {
            session.optimize_batch.stop_release = Some(release);
            &["dns.flush", "maintenance.clock_probe", "maintenance.retrim"]
        }
        "settings" => {
            session.toggle_batch_guidance();
            session.activate_mode_row(Mode::Optimize, "settings.search");
            &[]
        }
        _ => panic!("unknown scene"),
    };
    for id in ids {
        assert!(session.focus_visible_row(id));
        session.toggle_batch_item(id);
    }
    if !ids.is_empty() {
        session.review_batch();
    }
    let expected = session.run_review_receipt(scene);
    let targets: Vec<_> = invoked.try_iter().collect();
    eprintln!("scene={scene} targets={targets:?}");
    assert_eq!(targets.len(), expected);
    if expected != 0 {
        match scene {
            "mixed" => assert_eq!(
                targets,
                [
                    "maintenance.clock_probe",
                    "dns.flush",
                    "maintenance.image_scan"
                ]
            ),
            "settings" => assert_eq!(targets, ["settings.search"]),
            "cancel" | "single" => assert_eq!(targets, ["dns.flush"]),
            "catalogue" => (),
            _ => panic!("refused operation was dispatched"),
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn review_window_restricts_navigation_without_granting_execution() {
    let mut session = Session::unbacked();
    session.show_mode(Mode::Optimize);
    session.review_fixture = true;
    session.show_mode(Mode::Status);
    session.apply_key(NavKey::Left);
    session.toggle_menu();
    session.open_settings();
    assert_eq!(session.shell().mode(), Mode::Optimize);
    assert!(!session.shell().menu_open());
    assert_eq!(session.shell().surface(), Surface::Mode);
    session.toggle_batch_item("dns.flush");
    session.review_batch();
    assert!(session.take_jobs().is_empty());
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
