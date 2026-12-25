//! All host reads and mutations are replaced at the thread boundary.
use super::*;
use crate::workbench::SoftwareSegment;
use std::sync::mpsc;

fn refuse(session: &mut Session) {
    session.refuse_worker_start();
}

fn crash(session: &mut Session) {
    session.workers.spawn = Some(Box::new(|_, _| {
        thread::Builder::new().spawn(|| panic!("injected worker failure"))
    }));
}

type Started = mpsc::Receiver<(TaskId, Arc<FlagCancelObserver>)>;

/// A return is not delivered until the test authorizes it. No clock sleeps.
fn hold(session: &mut Session) -> (mpsc::Sender<JobResult>, Started) {
    let (release, wait) = mpsc::channel();
    let (started, ready) = mpsc::channel();
    let mut wait = Some(wait);
    session.workers.spawn = Some(Box::new(move |task, cancel| {
        let wait = wait.take().expect("one worker per signal");
        let started = started.clone();
        thread::Builder::new().spawn(move || {
            started.send((task, cancel)).unwrap();
            wait.recv_timeout(Duration::from_secs(5))
                .expect("completion signal")
        })
    }));
    (release, ready)
}

fn flush(session: &mut Session) -> usize {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut notifications = 0;
    while session.workers_pending() {
        notifications += usize::from(session.drain_mail().applied != 0);
        assert!(Instant::now() < deadline, "worker was not reaped");
        thread::yield_now();
    }
    assert_eq!(session.drain_mail().applied, 0, "idle must not notify");
    notifications
}

fn software() -> Session {
    let mut session = Session::unbacked();
    session.enable_background_jobs();
    session.show_mode(Mode::Software);
    session
}

fn inventory() -> devsweep_core::software::SoftwareInventoryV1 {
    serde_json::from_str(include_str!(
        "../../../../crates/devsweep-core/tests/fixtures/software/inventory-evidence.json"
    ))
    .unwrap()
}

#[test]
fn terminal_inventory_a_after_b_cannot_install_old_rows_or_unlock_b() {
    let mut session = software();
    let (send_a, started) = hold(&mut session);
    session.dispatch_queued();
    let (a, cancel) = started.recv().unwrap();
    session.software_open_segment(SoftwareSegment::Startup);
    let (send_b, started) = hold(&mut session);
    session.dispatch_queued();
    let (b, _) = started.recv().unwrap();
    assert_ne!(a.generation, b.generation);
    assert_eq!(session.drain_mail().applied, 0);
    assert!(cancel.is_cancel_requested());
    send_a
        .send(JobResult::SoftwareHost {
            generation: a.generation,
            load: Some(crate::software_review::SoftwareHostLoad::Inventory(Ok(
                inventory(),
            ))),
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.workers.running.len() > 1 {
        assert_eq!(session.drain_mail().applied, 0);
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    assert!(session.software_review().loading());
    assert_eq!(
        session.software_review().segment(),
        Some(SoftwareSegment::Startup)
    );
    assert_eq!(session.software_review().item_count(), 0);
    send_b
        .send(JobResult::SoftwareHost {
            generation: b.generation,
            load: Some(crate::software_review::SoftwareHostLoad::Startup(
                devsweep_core::software::SoftwareStartupListV1 {
                    version: 1,
                    observed_at_unix_ms: 0,
                    sources: Vec::new(),
                    entries: Vec::new(),
                },
            )),
        })
        .unwrap();
    assert_eq!(flush(&mut session), 1);
    assert!(!session.software_review().loading());
    assert!(session.software_review().host_backed());
}

#[test]
fn terminal_icon_crash_keeps_text_and_related_failure_can_retry() {
    let mut session = software();
    let (send, started) = hold(&mut session);
    session.dispatch_queued();
    let (job, _) = started.recv().unwrap();
    let rows = inventory();
    let id = rows.entries[0].id.clone();
    send.send(JobResult::SoftwareHost {
        generation: job.generation,
        load: Some(crate::software_review::SoftwareHostLoad::Inventory(Ok(
            rows,
        ))),
    })
    .unwrap();
    flush(&mut session);
    session.software_prepare_icons();
    crash(&mut session);
    session.dispatch_queued();
    assert_eq!(flush(&mut session), 1);
    assert_eq!(session.software_review().item_count(), 1);
    assert!(session.software_icon(&id).is_none());
    assert!(session.software_icons_unavailable());
    session.software_prepare_icons();
    assert!(session.take_jobs().is_empty(), "no render retry loop");
    session.select_mode_row(Mode::Software, id.clone());
    for start_failure in [true, false] {
        session.software_preview_related(&id);
        if start_failure {
            refuse(&mut session);
        } else {
            crash(&mut session);
        }
        session.dispatch_queued();
        flush(&mut session);
        assert!(matches!(
            session.software_review().related().unwrap().result,
            Some(Err(_))
        ));
        assert_eq!(session.shell().selection(Mode::Software), Some(id.as_str()));
    }
    session.software_refresh();
    assert!(!session.software_icons_unavailable());
    assert!(session.software_review().loading());
}

#[test]
fn terminal_inventory_b_survives_late_a_and_an_empty_icon_receipt() {
    let mut session = software();
    let (send_a, started) = hold(&mut session);
    session.dispatch_queued();
    let (a, _) = started.recv().unwrap();
    session.software_open_segment(SoftwareSegment::Startup);
    session.software_open_segment(SoftwareSegment::Uninstall);
    let (send_b, started) = hold(&mut session);
    session.dispatch_queued();
    let (b, _) = started.recv().unwrap();
    let rows = inventory();
    let id = rows.entries[0].id.clone();
    send_b
        .send(JobResult::SoftwareHost {
            generation: b.generation,
            load: Some(crate::software_review::SoftwareHostLoad::Inventory(Ok(
                rows,
            ))),
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.software_review().loading() {
        session.drain_mail();
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    session.select_mode_row(Mode::Software, id.clone());
    send_a
        .send(JobResult::SoftwareHost {
            generation: a.generation,
            load: None,
        })
        .unwrap();
    assert_eq!(flush(&mut session), 0);
    assert_eq!(session.shell().selection(Mode::Software), Some(id.as_str()));
    let (send, started) = hold(&mut session);
    session.software_prepare_icons();
    session.dispatch_queued();
    let (icons, _) = started.recv().unwrap();
    let Kind::Icons(cache_generation) = icons.kind else {
        panic!("expected an icon job")
    };
    send.send(JobResult::SoftwareIcons {
        generation: icons.generation,
        cache_generation,
        results: vec![],
    })
    .unwrap();
    assert_eq!(flush(&mut session), 1);
    assert!(session.software_icons_unavailable());
    session.software_prepare_icons();
    assert!(session.take_jobs().is_empty());
    assert_eq!(session.software_review().item_count(), 1);
}

#[test]
#[ignore = "Release measurement: scan and preview 128 synthetic AI caches, no execution"]
fn ai_review_latency() {
    let home = crate::clean_ai::isolated_ai_review_home();
    for i in 0..128 {
        std::fs::write(home.join(format!("cache/regen-bench-{i:03}")), [42; 8192]).unwrap();
    }
    let mut session = Session::unbacked();
    assert!(session.clean_ai_open());
    let scan = Instant::now();
    assert!(session.clean_ai_scan_home(home.clone()));
    let scan_feedback = scan.elapsed();
    flush(&mut session);
    let scanned = scan.elapsed();
    session.clean_set_search("bench-");
    for page in 0..3 {
        if page > 0 {
            assert!(session.scroll_rows(48));
        }
        for id in session.shell().visible_row_ids(Mode::Clean).to_vec() {
            assert!(session.clean_click_row(&id));
        }
    }
    assert_eq!(session.clean_ai().selected_count(), 128);
    let preview = Instant::now();
    assert!(session.clean_ai_preview());
    let feedback = preview.elapsed();
    let pending = session.workers_pending();
    flush(&mut session);
    let ready = preview.elapsed();
    assert_eq!(session.clean_ai().preview().unwrap().count, 128);
    let checks = Instant::now();
    for _ in 0..10_000 {
        assert!(std::hint::black_box(&session).confirmation().is_some());
    }
    let checks = checks.elapsed();
    assert!(session.clean_ai_edit_preview());
    let cancel = Instant::now();
    assert!(session.clean_ai_preview());
    let requested = session.clean_request_cancel();
    flush(&mut session);
    eprintln!(
        "scan_feedback={scan_feedback:?} scan={scanned:?} preview_feedback={feedback:?} pending={pending} preview={ready:?} ready_checks_10000={checks:?} cancel_requested={requested} cancel_total={:?}",
        cancel.elapsed()
    );
    assert!(pending && requested);
    assert!(session.confirmation().is_none());
    assert!(home.join("cache/regen-bench-127").is_file());
    crate::clean::cleanup(&home);
}

#[cfg(windows)]
#[test]
#[ignore = "Full native AI receipt. Use only the isolated fake tray and adapter."]
fn ai_native_window() {
    use crate::clean::classify_explicit_ai_review_home;
    use std::env;
    assert_eq!(
        env::var("DEVSWEEP_NATIVE_CONFIRM_RECEIPT").as_deref(),
        Ok("ai")
    );
    let options = env::var("DEVSWEEP_AI_SCENE").unwrap();
    let mut parts = options.split(':');
    let mut session = Session::unbacked();
    session.set_locale(match parts.next().unwrap() {
        "en" => Locale::En,
        "zh" => Locale::ZhCn,
        _ => panic!("language"),
    });
    session.set_theme(match parts.next().unwrap() {
        "light" => DesktopTheme::Light,
        "dark" => DesktopTheme::Dark,
        "system" => DesktopTheme::System,
        _ => panic!("theme"),
    });
    session.set_text_scale(match parts.next().unwrap() {
        "100" => 100,
        "110" => 110,
        "125" => 125,
        _ => panic!("text scale"),
    });
    let home = crate::clean_ai::isolated_ai_review_home();
    for i in 0..97 {
        std::fs::write(
            home.join(format!("cache/regen-临时目录-项目-人工智能-{i:03}")),
            [i; 2048],
        )
        .unwrap();
    }
    let value = match parts.next().unwrap() {
        "unset" => None,
        "refused" => Some(std::ffi::OsStr::new("relative/path")),
        "ready" => Some(home.as_os_str()),
        _ => panic!("scene"),
    };
    assert!(parts.next().is_none());
    let adapter = Arc::new(crate::clean::RecordingAiTrash::new(home.clone()));
    session.ai_trash = Some(adapter.clone());
    session.ai_window = true;
    session.draft.close_to_tray = false;
    assert!(session.open_ai_with(classify_explicit_ai_review_home(value, &env::temp_dir())));
    crate::view::run(session);
    assert_eq!(
        std::fs::read(home.join("cache/regen-a/data.bin")).unwrap(),
        b"cache-bytes-a"
    );
    eprintln!(
        "AI synthetic adapter calls={} paths={:?}",
        adapter.call_count(),
        adapter.paths()
    );
    crate::clean::cleanup(&home);
}

#[test]
fn ai_slow_confirm_is_single_use_and_recovery_is_read_only() {
    let home = crate::clean_ai::isolated_ai_review_home();
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let adapter =
        Arc::new(crate::clean::RecordingAiTrash::new(home.clone()).pause(started, wait_release));
    let mut session = Session::unbacked();
    session.ai_trash = Some(adapter.clone());
    assert!(session.clean_ai_open());
    assert!(session.clean_ai_scan_home(home.clone()));
    flush(&mut session);
    session.clean_set_search("regen-a");
    assert!(session.clean_ai_select_matches(true));
    let original = home.join("cache/regen-a/data.bin");
    let bytes = std::fs::read(&original).unwrap();
    assert!(session.clean_ai_preview());
    flush(&mut session);
    let ticket = session.confirmation().unwrap();
    assert!(session.confirm(ticket));
    wait_started
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(!session.confirm(ticket));
    assert!(!session.clean_ai_close());
    assert_eq!(session.request_window_close(false), WindowClose::Wait);
    session.clean_request_cancel();
    assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Cleaning);
    release.send(()).unwrap();
    flush(&mut session);
    assert_eq!(adapter.paths(), [std::path::PathBuf::from("cache/regen-a")]);
    assert_eq!(
        session.clean_ai().notice(),
        Some(CleanOutcomeNotice::TrashReported)
    );
    assert!(!session.confirm(ticket));
    assert!(session.clean_ai_refresh_recovery());
    flush(&mut session);
    let [bundle] = session.clean_ai().recovery() else {
        panic!("expected one actual bundle")
    };
    let id = bundle.id.clone();
    assert!(session.clean_ai_restore_plan(&id));
    flush(&mut session);
    assert!(session.clean_ai().planned_restore().is_some());
    assert_eq!(
        session.clean_ai().notice(),
        Some(CleanOutcomeNotice::TrashReported)
    );
    assert_eq!(std::fs::read(original).unwrap(), bytes);
    assert_eq!(adapter.paths(), [std::path::PathBuf::from("cache/regen-a")]);
    crate::clean::cleanup(&home);
}

#[test]
fn ai_preview_retries_wait_for_the_retired_reader_and_timeout_releases_the_slot() {
    let home = crate::clean_ai::isolated_ai_review_home();
    let mut session = Session::unbacked();
    assert!(session.clean_ai_open());
    assert!(session.clean_ai_scan_home(home.clone()));
    flush(&mut session);
    session.clean_set_search("regen-a");
    assert!(session.clean_ai_select_matches(true));
    let (release, started) = hold(&mut session);
    assert!(session.clean_ai_preview());
    let (first, cancel) = started.recv().unwrap();

    let (finish, second) = hold(&mut session);
    for _ in 0..3 {
        assert!(session.clean_ai_select_matches(false));
        assert!(cancel.is_cancel_requested());
        assert!(session.clean_ai_select_matches(true));
        assert!(session.clean_ai_preview());
        assert!(session.ai_preview_pending());
        assert!(!session.clean_ai_preview());
        assert!(session.confirmation().is_none());
        assert_eq!(session.workers.running.len(), 1, "readers must not pile up");
    }
    release
        .send(JobResult::Clean(MailEvent::CleanAiPreview {
            id: first.generation,
            payload: Err(ai_failure(anyhow::anyhow!("old reader"))),
        }))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let (current, cancel) = loop {
        session.drain_mail();
        if let Ok(started) = second.try_recv() {
            break started;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    };
    assert!(!cancel.is_cancel_requested());
    assert!(session.clean_ai().failure_detail().is_none());
    let now = Instant::now() + WORKER_DEADLINE;
    assert_eq!(session.poll_workers(now).applied, 1);
    assert!(cancel.is_cancel_requested());
    assert!(session.worker_wait_message().is_some());
    assert!(session.ai_preview_pending());
    finish
        .send(JobResult::Clean(MailEvent::CleanAiPreview {
            id: current.generation,
            payload: Err(ai_failure(anyhow::anyhow!("late response"))),
        }))
        .unwrap();
    assert_eq!(flush(&mut session), 1);
    assert_eq!(session.shell().activity(), Activity::Idle);
    assert!(session.confirmation().is_none());
    assert_eq!(
        session.clean_ai().notice(),
        Some(CleanOutcomeNotice::Failed)
    );
    session.workers.spawn = None;
    assert!(session.clean_ai_preview());
    flush(&mut session);
    assert!(session.confirmation().is_some());
    crate::clean::cleanup(&home);
}

#[test]
fn ai_replaced_preview_cannot_override_new_confirmation_and_stale_input_never_moves() {
    let home = crate::clean_ai::isolated_ai_review_home();
    let adapter = Arc::new(crate::clean::RecordingAiTrash::new(home.clone()));
    let mut session = Session::unbacked();
    session.ai_trash = Some(adapter.clone());
    assert!(session.clean_ai_open());
    assert!(session.clean_ai_scan_home(home.clone()));
    flush(&mut session);
    session.clean_set_search("regen-a");
    assert!(session.clean_ai_select_matches(true));
    let late = session.clean_ai.prepare_preview().unwrap();
    let (release, started) = hold(&mut session);
    assert!(session.clean_ai_preview());
    let (old, cancel) = started.recv().unwrap();
    session.clean_set_search("regen-b");
    assert!(session.clean_ai_select_matches(true));
    assert!(cancel.is_cancel_requested());
    session.workers.spawn = None;
    assert!(session.clean_ai_preview());
    let old_preview = late(&FlagCancelObserver::new()).unwrap();
    release
        .send(JobResult::Clean(MailEvent::CleanAiPreview {
            id: old.generation,
            payload: Ok(Box::new(old_preview.clone())),
        }))
        .unwrap();
    assert_eq!(flush(&mut session), 1);
    let current = session.confirmation().unwrap();
    // Even a duplicate delivery after the new confirmation cannot rearm A.
    assert!(!session.apply_clean_mail(MailEvent::CleanAiPreview {
        id: old.generation,
        payload: Ok(Box::new(old_preview)),
    }));
    assert_eq!(flush(&mut session), 0);
    assert_eq!(session.confirmation(), Some(current));
    assert_eq!(session.clean_ai().preview().unwrap().count, 2);
    std::fs::write(home.join("cache/regen-a/data.bin"), b"changed").unwrap();
    assert!(session.confirm(current));
    flush(&mut session);
    assert_eq!(adapter.call_count(), 0);
    assert_eq!(
        session.clean_ai().notice(),
        Some(CleanOutcomeNotice::StalePreview)
    );
    assert!(!session.confirm(current));
    crate::clean::cleanup(&home);
}

#[test]
fn ai_filtered_bulk_review_covers_all_pages_and_previews_one_complete_category() {
    use crate::clean_ai::{AiCategory, isolated_ai_review_home};
    let home = isolated_ai_review_home();
    for i in 0..100 {
        std::fs::write(home.join(format!("cache/regen-选项-{i:03}")), [i]).unwrap();
    }
    let mut session = Session::unbacked();
    assert!(session.clean_ai_open());
    assert!(session.clean_ai_scan_home(home.clone()));
    flush(&mut session);
    assert!(session.clean_ai_set_category(AiCategory::Sessions));
    assert!(session.clean_ai_select_matches(true));
    assert_eq!(session.clean_ai().selected_count(), 1);
    assert!(session.clean_ai_set_category(AiCategory::Cache));
    assert!(session.clean_ai_select_matches(true));
    assert_eq!(
        session.clean_ai().selected_count(),
        102,
        "skip inspect only"
    );
    assert!(session.clean_set_search("选项"));
    assert!(session.clean_ai_select_matches(false));
    assert_eq!(session.hidden_selection_count(), 3);
    assert_eq!(session.clean_ai().selected_count(), 2);
    assert!(session.clean_ai_select_matches(true));
    assert!(session.clean_ai_show_selected());
    assert_eq!(session.shell().filtered_row_ids(Mode::Clean).len(), 103);
    assert_eq!(session.hidden_selection_count(), 0);
    assert!(session.clean_ai_set_category(AiCategory::Cache));
    session.clean_set_search("regen-a");
    assert!(session.clean_ai_preview());
    flush(&mut session);
    let preview = session.clean_ai().preview().unwrap();
    assert_eq!(preview.count, 102);
    assert_eq!(
        session.shell().filtered_row_ids(Mode::Clean),
        preview
            .plan
            .targets
            .iter()
            .map(|row| &row.id)
            .cloned()
            .collect::<Vec<_>>()
    );
    assert_eq!(session.hidden_selection_count(), 1);
    let ticket = session.confirmation().unwrap();
    session.apply_key(NavKey::Enter);
    assert_eq!(session.confirmation(), Some(ticket));
    assert!(session.clean_ai_edit_preview());
    assert!(!session.confirm(ticket));
    assert_eq!(session.clean_ai().total_selected_count(), 103);
    crate::clean::cleanup(&home);
}

#[test]
fn ai_preview_late_success_cannot_rearm_confirmation_after_an_edit_or_navigation() {
    use crate::clean_ai::{AiCategory, isolated_ai_review_home};
    let home = isolated_ai_review_home();
    for action in ["edit", "close", "provider", "category", "mode", "rescan"] {
        let mut session = Session::unbacked();
        assert!(session.clean_ai_open());
        assert!(session.clean_ai_scan_home(home.clone()));
        flush(&mut session);
        let id = session
            .clean_ai()
            .active_row_ids()
            .iter()
            .find(|id| id.ends_with("cache/regen-a"))
            .unwrap()
            .clone();
        assert!(session.clean_click_row(&id));
        assert!(session.clean_ai_preview());
        assert!(
            session.workers_pending(),
            "preview must not read on the caller"
        );
        flush(&mut session);
        let prior = session.confirmation().unwrap();
        // Run a real second read, but withhold delivery until after the edit.
        assert!(session.clean_ai_preview());
        assert!(!session.clean_ai_preview(), "no duplicate read");
        assert!(session.clean_set_search("regen-a"));
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean),
            std::slice::from_ref(&id)
        );
        assert!(!session.confirm(prior));
        match action {
            "edit" => {
                assert!(!session.clean_click_row(&id));
                assert!(session.clean_click_row(&id));
            }
            "close" => {
                assert!(session.clean_ai_close());
                assert!(session.open_ai_with(crate::clean::ExplicitAiHome::Isolated(home.clone())));
            }
            "provider" => assert!(session.clean_ai_cycle_provider()),
            "category" => {
                assert!(session.clean_ai_set_category(AiCategory::Sessions));
                assert!(session.clean_ai_set_category(AiCategory::Cache));
            }
            "mode" => {
                session.show_mode(Mode::Optimize);
                session.show_mode(Mode::Clean);
            }
            "rescan" => assert!(session.clean_ai_scan()),
            _ => unreachable!(),
        }
        flush(&mut session);
        assert_eq!(session.shell().activity(), Activity::Idle);
        assert!(session.confirmation().is_none(), "{action}");
        assert!(!session.confirm(prior));
        assert!(home.join("cache/regen-a/data.bin").is_file());
    }
    crate::clean::cleanup(&home);
}

#[test]
fn terminal_ai_recovery_refusal_and_interrupted_change_leave_the_isolated_files_intact() {
    use crate::clean_ai::{AiCategory, isolated_ai_review_home};
    let home = isolated_ai_review_home();
    let mut session = Session::unbacked();
    assert!(session.clean_ai_open());
    assert!(session.clean_ai_scan_home(home.clone()));
    flush(&mut session);
    assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Review);
    refuse(&mut session);
    assert!(!session.clean_ai_refresh_recovery());
    assert!(!session.clean_ai().recovery_loaded());
    assert_eq!(
        session.clean_ai().notice(),
        Some(CleanOutcomeNotice::NotStarted)
    );
    assert_eq!(session.shell().activity(), Activity::Idle);
    session.workers.spawn = None;
    assert!(session.clean_ai_refresh_recovery());
    flush(&mut session);
    assert!(session.clean_ai().recovery_loaded());
    assert!(session.clean_ai().failure_detail().is_none());
    let id = session
        .clean_ai()
        .category_ids(AiCategory::Cache)
        .iter()
        .find(|id| id.ends_with("cache/regen-a"))
        .unwrap()
        .clone();
    assert!(session.clean_click_row(&id));
    assert!(session.clean_ai_preview());
    flush(&mut session);
    crash(&mut session);
    assert!(session.clean_ai_confirm_execute());
    assert_eq!(flush(&mut session), 1);
    assert_eq!(
        session.clean_ai().notice(),
        Some(CleanOutcomeNotice::UnknownAfterDispatch)
    );
    assert!(session.clean_ai().preview().is_none());
    assert!(!session.clean_ai_confirm_execute());
    assert!(home.join("cache/regen-a/data.bin").is_file());
    crate::clean::cleanup(&home);
}

#[test]
fn terminal_doctor_after_back_notifies_once_without_publishing_the_report() {
    let mut session = Session::unbacked();
    session.enable_background_jobs();
    session.open_settings();
    session.open_diagnostics();
    let (send, started) = hold(&mut session);
    session.dispatch_queued();
    let (task, _) = started.recv().unwrap();
    session.apply_key(NavKey::Escape);
    assert_eq!(session.shell().surface(), Surface::Settings);
    assert!(session.background_busy());
    assert_eq!(session.drain_mail().applied, 0);

    send.send(JobResult::Doctor {
        generation: task.generation,
        report: Some(DoctorReport { checks: Vec::new() }),
    })
    .unwrap();
    assert_eq!(flush(&mut session), 1);
    assert!(!session.background_busy());
    assert!(session.diagnostics.is_none());
}

#[test]
fn terminal_doctor_overview_and_snapshot_recover_in_place() {
    let mut session = Session::unbacked();
    session.enable_background_jobs();
    session.open_settings();
    session.open_diagnostics();
    crash(&mut session);
    session.dispatch_queued();
    assert_eq!(flush(&mut session), 1);
    assert!(session.diagnostics_text().is_none());
    assert!(session.diagnostics_job.is_none());
    session.open_diagnostics();
    assert!(session.diagnostics_job.is_some());
    refuse(&mut session);
    session.dispatch_queued();
    assert!(session.diagnostics_job.is_none());
    session.show_mode(Mode::Analyze);
    session.retry_overview();
    refuse(&mut session);
    session.dispatch_queued();
    assert!(session.overview_failure().is_some());
    session.retry_overview();
    crash(&mut session);
    session.dispatch_queued();
    assert_eq!(flush(&mut session), 1);
    assert!(session.overview_failure().is_some());
    assert!(session.analyze_open_isolated_root(std::env::temp_dir()));
    crash(&mut session);
    session.dispatch_queued();
    flush(&mut session);
    assert!(session.analyze_scanning().is_none());
    assert!(session.analyze_notice().is_some());
    session.show_mode(Mode::Status);
    for start_failure in [true, false] {
        session.apply_key(NavKey::Enter);
        assert!(session.status_sampling());
        if start_failure {
            refuse(&mut session);
        } else {
            crash(&mut session);
        }
        session.dispatch_queued();
        flush(&mut session);
        assert!(!session.status_sampling());
        assert!(session.status_snapshot().is_none());
        assert!(
            session
                .status_lines()
                .iter()
                .any(|s| s.contains("snapshot_unavailable"))
        );
    }
}

#[test]
fn terminal_clean_read_timeout_cancels_and_reaps_without_promoting_late_success() {
    let mut session = Session::unbacked();
    session.set_scan_roots(vec![std::env::temp_dir().display().to_string()]);
    let (send, started) = hold(&mut session);
    assert!(session.request_project_rows());
    let (task, cancel) = started.recv().unwrap();
    assert!(session.begin_worker_poll());
    assert!(!session.begin_worker_poll());
    let now = Instant::now() + WORKER_DEADLINE;
    assert_eq!(session.drain_mail().applied, 0);
    assert_eq!(session.poll_workers(now).applied, 1);
    assert!(cancel.is_cancel_requested());
    assert!(session.worker_wait_message().is_some());
    assert_eq!(session.poll_workers(now).applied, 0);
    let canceled_at = Instant::now();
    send.send(JobResult::Clean(MailEvent::CleanScan {
        id: task.generation,
        payload: CleanScanPayload {
            rows: Vec::new(),
            plan: None,
            outcome: crate::clean_workbench::CleanScanOutcome::Completed,
            detail: None,
        },
    }))
    .unwrap();
    assert_eq!(flush(&mut session), 1);
    assert_eq!(session.shell().activity(), Activity::Idle);
    assert_eq!(session.clean_workbench().phase(), CleanPhase::Failed);
    assert!(!session.clean_preview_selection());
    assert!(!session.begin_worker_poll());
    assert!(!session.workers.polling);
    assert!(session.worker_wait_message().is_none());
    eprintln!(
        "read: before deadline 0 notifications, deadline 1, while stopping 0, joined 1, idle 0; cancel to join {:?}",
        canceled_at.elapsed()
    );
    refuse(&mut session);
    session.clean_rescan();
    assert_eq!(session.shell().activity(), Activity::Idle);
    assert_eq!(session.clean_workbench().phase(), CleanPhase::Failed);
    assert!(session.clean_workbench().failure_detail().is_some());
}

#[test]
fn terminal_ai_start_failure_and_panic_never_fall_back_to_a_profile() {
    let root = crate::clean::isolated_pytest_project();
    let mut session = Session::unbacked();
    assert!(session.clean_ai_open());
    for start_failure in [true, false] {
        if start_failure {
            refuse(&mut session);
        } else {
            crash(&mut session);
        }
        session.clean_ai_scan_home(root.clone());
        flush(&mut session);
        assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Failed);
        assert!(session.clean_ai().failure_detail().is_some());
        assert_eq!(session.shell().activity(), Activity::Idle);
        assert!(session.clean_ai().preview().is_none());
    }
    assert!(session.clean_ai_close());
    crate::clean::cleanup(&root);
}

#[test]
fn terminal_drop_requests_read_cancellation_before_join() {
    let (stopped, received) = mpsc::channel();
    let mut session = software();
    session.workers.spawn = Some(Box::new(move |task, cancel| {
        let stopped = stopped.clone();
        thread::Builder::new().spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cancel.is_cancel_requested() {
                assert!(Instant::now() < deadline);
                thread::yield_now();
            }
            stopped.send(()).unwrap();
            JobResult::SoftwareHost {
                generation: task.generation,
                load: None,
            }
        })
    }));
    session.dispatch_queued();
    drop(session);
    received
        .try_recv()
        .expect("Drop joined the canceled reader");
}

#[test]
fn clean_validation_does_not_block_edits_or_restore_a_retired_digest() {
    let root = crate::clean::isolated_pytest_project();
    let mut session = Session::unbacked();
    assert!(session.clean_pick_scan_root(root.clone()));
    assert!(session.clean_start_selected_scope());
    flush(&mut session);
    session.clean_begin_review();
    let id = session.clean_workbench().rows()[0].id.clone();
    assert!(session.clean_click_row(&id));
    let mut original = session.clean.clone();
    assert!(original.preview_selection());
    let (send, started) = hold(&mut session);
    assert!(session.clean_preview_selection());
    assert!(session.confirmation().is_none());
    let (task, _) = started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(session.clean_set_search("pytest"));
    assert!(!session.clean_click_row(&id));
    assert!(session.clean_click_row(&id));
    send.send(JobResult::CleanValidation {
        generation: task.generation,
        preview: original.preview().cloned(),
    })
    .unwrap();
    flush(&mut session);
    assert!(session.confirmation().is_none());
    assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);
    crate::clean::cleanup(&root);
}

#[test]
fn terminal_clean_write_timeout_does_not_release_an_execution_or_claim_cancellation() {
    let root = crate::clean::isolated_pytest_project();
    let mut session = Session::unbacked();
    assert!(session.clean_pick_scan_root(root.clone()));
    assert!(session.clean_start_selected_scope());
    flush(&mut session);
    let id = session.clean_workbench().rows()[0].id.clone();
    session.clean_clear_selected();
    assert!(session.clean_click_row(&id));
    assert!(session.clean_preview_selection());
    flush(&mut session);
    let (send, started) = hold(&mut session);
    assert!(session.clean_confirm_execute());
    let (task, cancel) = started.recv().unwrap();
    session.show_mode(Mode::Optimize);
    assert_eq!(
        session
            .poll_workers(Instant::now() + WORKER_DEADLINE)
            .applied,
        1
    );
    assert!(session.worker_wait_message().is_some());
    assert!(!cancel.is_cancel_requested());
    assert_eq!(session.shell().activity(), Activity::Busy);
    assert!(!session.clean_confirm_execute());
    assert!(session.clean_request_cancel());
    assert!(cancel.is_cancel_requested());
    assert_ne!(session.clean_outcome(), Some(CleanOutcomeNotice::Canceled));
    assert_eq!(session.shell().activity(), Activity::Busy);
    send.send(JobResult::Clean(MailEvent::CleanExecute {
        id: task.generation,
        payload: CleanExecutePayload {
            report: None,
            failure: Some(crate::clean_workbench::CleanExecuteFailure::Unavailable),
            canceled: false,
        },
    }))
    .unwrap();
    assert_eq!(flush(&mut session), 1);
    assert_eq!(session.shell().activity(), Activity::Idle);
    assert_eq!(session.shell().mode(), Mode::Optimize);
    assert_eq!(
        session.clean_outcome(),
        Some(CleanOutcomeNotice::Unavailable)
    );
    assert!(session.worker_wait_message().is_none());
    assert!(root.join(".pytest_cache/payload").is_file());
    crate::clean::cleanup(&root);
}

#[test]
fn terminal_clean_old_receipt_and_replaced_roots_cannot_publish_a_new_review() {
    let mut session = Session::unbacked();
    session.set_scan_roots(vec![std::env::temp_dir().display().to_string()]);
    let result = |id| {
        JobResult::Clean(MailEvent::CleanScan {
            id,
            payload: CleanScanPayload {
                rows: Vec::new(),
                plan: None,
                outcome: crate::clean_workbench::CleanScanOutcome::Completed,
                detail: None,
            },
        })
    };
    let (send, started) = hold(&mut session);
    assert!(session.request_project_rows());
    let (a, _) = started.recv().unwrap();
    assert!(session.clean_request_cancel());
    assert!(session.worker_wait_message().is_some());
    send.send(result(a.generation)).unwrap();
    assert_eq!(flush(&mut session), 1);
    assert_eq!(session.clean_outcome(), Some(CleanOutcomeNotice::Canceled));
    let (send, started) = hold(&mut session);
    assert!(session.request_project_rows());
    let (b, cancel) = started.recv().unwrap();
    assert_ne!(a.generation, b.generation);
    assert!(!session.apply_job(result(a.generation)));
    assert_eq!(session.shell().operation_id(), Some(b.generation));
    assert_eq!(session.clean_workbench().phase(), CleanPhase::Scanning);
    session.set_scan_roots(Vec::new());
    send.send(result(b.generation)).unwrap();
    assert_eq!(flush(&mut session), 1);
    assert!(cancel.is_cancel_requested());
    assert_eq!(session.clean_outcome(), Some(CleanOutcomeNotice::Canceled));
    assert!(session.clean_workbench().preview().is_none());
    assert_eq!(session.shell().activity(), Activity::Idle);
}

#[test]
fn terminal_clean_write_before_and_after_dispatch_never_reuses_the_preview() {
    let root = crate::clean::isolated_pytest_project();
    for start_failure in [true, false] {
        let mut session = Session::unbacked();
        assert!(session.clean_pick_scan_root(root.clone()));
        assert!(session.clean_start_selected_scope());
        flush(&mut session);
        let id = session.clean_workbench().rows()[0].id.clone();
        session.clean_clear_selected();
        assert!(session.clean_click_row(&id));
        assert!(session.clean_preview_selection());
        flush(&mut session);
        if start_failure {
            refuse(&mut session);
        } else {
            crash(&mut session);
        }
        assert_eq!(session.clean_confirm_execute(), !start_failure);
        flush(&mut session);
        assert_eq!(session.shell().activity(), Activity::Idle);
        let notice = if start_failure {
            CleanOutcomeNotice::NotStarted
        } else {
            CleanOutcomeNotice::UnknownAfterDispatch
        };
        assert_eq!(session.clean_outcome(), Some(notice));
        assert!(!session.clean_confirm_execute());
        assert_eq!(session.shell().history().len(), 1);
        assert!(root.join(".pytest_cache/payload").is_file());
    }
    crate::clean::cleanup(&root);
}

#[test]
fn terminal_snapshot_error_clears_on_retry_and_live_sample_supersedes_outstanding_read() {
    let mut session = Session::unbacked();
    session.enable_background_jobs();
    session.show_mode(Mode::Status);
    session.apply_key(NavKey::Enter);
    refuse(&mut session);
    session.dispatch_queued();
    assert!(!session.status_sampling());
    assert!(
        session
            .status_lines()
            .iter()
            .any(|line| line.contains("snapshot_unavailable"))
    );
    let (send, started) = hold(&mut session);
    session.apply_key(NavKey::Enter);
    session.dispatch_queued();
    let (a, _) = started.recv().unwrap();
    let visible_error = |session: &Session| {
        session
            .status_lines()
            .iter()
            .any(|line| line.contains("snapshot_unavailable"))
    };
    assert!(session.status_sampling());
    let during = visible_error(&session);
    let snapshot = serde_json::from_str(include_str!(
        "../../../../crates/devsweep-cli/tests/fixtures/status/snapshot.json"
    ))
    .unwrap();
    session.status_receive_live(snapshot);
    send.send(JobResult::StatusSnapshot {
        generation: a.generation,
        result: Err("obsolete".into()),
    })
    .unwrap();
    assert_eq!(flush(&mut session), 0);
    assert!(!session.status_sampling());
    assert!(session.status_snapshot().is_some());
    assert!(!during && !visible_error(&session));
}

#[test]
fn terminal_inventory_failure_explicitly_distinguishes_an_absent_result_from_a_loading_list() {
    let mut session = software();
    let (send, started) = hold(&mut session);
    session.dispatch_queued();
    let (a, _) = started.recv().unwrap();
    send.send(JobResult::SoftwareHost {
        generation: a.generation,
        load: None,
    })
    .unwrap();
    assert_eq!(flush(&mut session), 1);
    assert!(!session.software_review().loading());
    assert!(
        session
            .software_review()
            .lines()
            .iter()
            .any(|line| line.contains("Refresh"))
    );
    session.software_refresh();
    assert!(session.software_review().loading());
    crash(&mut session);
    session.dispatch_queued();
    assert_eq!(flush(&mut session), 1);
    assert!(!session.software_review().loading());
    assert!(
        session
            .software_review()
            .lines()
            .iter()
            .any(|line| line.contains("interrupted"))
    );
}

#[cfg(windows)]
#[test]
fn analyze_slow_check_accepts_input_and_cannot_rearm_after_cancel_or_timeout() {
    let root = std::env::temp_dir().join(format!("devsweep-preview-slow-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    for name in ["alpha", "beta"] {
        std::fs::write(root.join(name), b"sample").unwrap();
    }
    let mut session = Session::unbacked();
    session.show_mode(Mode::Analyze);
    assert!(session.analyze_open_isolated_root(root.clone()));
    let ids: [u32; 2] = session
        .analyze_window()
        .unwrap()
        .child_ids()
        .try_into()
        .unwrap();
    session.analyze_select(ids[0]);
    session.enable_background_jobs();
    for timeout in [false, true] {
        let (entered, ready) = mpsc::channel();
        let (go, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        session.recycle_pause = Some(Arc::new(move |_| {
            entered.send(()).unwrap();
            wait.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }));
        let started = Instant::now();
        session.apply_key(NavKey::Enter);
        session.dispatch_queued();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let feedback = started.elapsed();
        session.apply_key(NavKey::RowLast);
        let input = started.elapsed();
        let board = session.analyze_window().unwrap().board();
        assert_eq!(board.list_selection(), Some(ids[1]));
        assert_eq!(board.recycle_ids(), [ids[0]]);
        assert!(
            session
                .analyze_recycle_status()
                .unwrap()
                .contains("Checking")
        );
        let canceled = Instant::now();
        if timeout {
            session.poll_workers(Instant::now() + WORKER_DEADLINE);
            assert!(session.worker_wait_message().is_some());
        } else {
            session.analyze_cancel_recycle(session.analyze_cancel_generation().unwrap());
            session.drain_mail();
        }
        assert!(session.workers_pending());
        assert!(session.confirmation().is_none());
        go.send(()).unwrap();
        flush(&mut session);
        eprintln!(
            "paused=true timeout={timeout} feedback_us={} input_us={} terminal_us={} cancel_wait_us={}",
            feedback.as_micros(),
            input.as_micros(),
            started.elapsed().as_micros(),
            canceled.elapsed().as_micros()
        );
        let line = session.analyze_recycle_status().unwrap();
        assert!(
            line.contains(if timeout { "timed out" } else { "canceled" }),
            "{line}"
        );
        assert!(session.confirmation().is_none());
        session.apply_key(NavKey::RowFirst);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
fn analyze_mixed_preview_expires_and_all_refused_never_authorizes_a_move() {
    let root = std::env::temp_dir().join(format!("devsweep-review-mixed-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(root.join("node_modules")).unwrap();
    std::fs::write(root.join("node_modules/sample"), b"cache").unwrap();
    std::fs::write(root.join("sample.bin"), b"sample").unwrap();
    let mut session = Session::unbacked();
    session.show_mode(Mode::Analyze);
    assert!(session.analyze_open_isolated_root(root.clone()));
    let window = session.analyze_window().unwrap();
    let find = |name| {
        window
            .snapshot()
            .nodes
            .iter()
            .find(|node| node.name == name)
            .unwrap()
            .id
    };
    let file = find("sample.bin");
    let cache = find("node_modules");
    // Ownership appears after the scan; the checked directory itself is unchanged.
    std::fs::write(root.join("package.json"), b"{}").unwrap();
    session.analyze_mark(file, false);
    session.analyze_mark(cache, false);
    assert!(session.analyze_preview_recycle());
    let preview = session.take_jobs().pop().unwrap().run();
    assert!(session.apply_job(preview));
    let status = session.analyze_recycle_status().unwrap();
    assert!(status.contains(&format!("Accepted: #{file}\n")), "{status}");
    assert!(
        status.contains(&format!(
            "Refused: #{cache} Review in Clean · node.node_modules"
        )),
        "{status}"
    );
    let expired = session.confirmation().unwrap();
    session.poll_workers(Instant::now() + WORKER_DEADLINE);
    assert!(session.confirmation().is_none());
    assert!(!session.confirm(expired));
    assert!(
        session
            .analyze_recycle_status()
            .unwrap()
            .contains("expired")
    );
    session.analyze_mark(file, false);
    assert!(session.analyze_preview_recycle());
    let preview = session.take_jobs().pop().unwrap().run();
    assert!(session.apply_job(preview));
    assert!(session.confirmation().is_none());
    let status = session.analyze_recycle_status().unwrap();
    assert!(
        status.contains("Review in Clean") && !status.contains("sha256:"),
        "{status}"
    );
    assert!(std::fs::read(root.join("node_modules/sample")).unwrap() == b"cache");
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
fn analyze_cancel_and_failed_dispatch_are_bound_to_their_own_generation() {
    let root = std::env::temp_dir().join(format!("devsweep-faults-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("sample.bin"), b"sample").unwrap();
    let mut session = Session::unbacked();
    session.show_mode(Mode::Analyze);
    assert!(session.analyze_open_isolated_root(root.clone()));
    let id = session.analyze_window().unwrap().first_file_id().unwrap();
    session.analyze_mark(id, false);
    let mut previous_dispatch = None;
    for unknown in [false, true] {
        assert!(session.analyze_preview_recycle());
        let preview = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(preview));
        let ticket = session.confirmation().unwrap();
        assert!(session.confirm(ticket));
        session.analyze_cancel_recycle(ticket.generation());
        assert!(
            !session.analyze_cancel_requested(),
            "pending click belongs to the old read"
        );
        if let Some(old) = previous_dispatch {
            assert!(!session.finish_recycle(
                old,
                Err(devsweep_core::analysis::AnalyzeSavedError::Canceled)
            ));
            assert_eq!(session.request_window_close(false), WindowClose::Wait);
        }
        previous_dispatch = session.recycle_generation();
        if unknown {
            crash(&mut session);
        } else {
            refuse(&mut session);
        }
        session.dispatch_queued();
        flush(&mut session);
        let line = session.analyze_recycle_status().unwrap();
        assert!(
            line.contains(if unknown {
                "unknown"
            } else {
                "No action was dispatched"
            }),
            "{line}"
        );
        assert_eq!(session.analyze_window().unwrap().stale(), unknown);
        assert!(!session.confirm(ticket));
        assert!(!session.analyze_moving());
    }
    assert_eq!(session.request_window_close(false), WindowClose::Exit);
    assert_eq!(std::fs::read(root.join("sample.bin")).unwrap(), b"sample");
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
fn analyze_execution_holds_close_until_the_single_real_terminal_even_after_cancel() {
    let root = std::env::temp_dir().join(format!("devsweep-dispatch-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("sample.bin"), b"sample").unwrap();
    let mut session = Session::unbacked();
    session.show_mode(Mode::Analyze);
    assert!(session.analyze_open_isolated_root(root.clone()));
    let id = session.analyze_window().unwrap().first_file_id().unwrap();
    session.analyze_mark(id, false);
    session.enable_background_jobs();
    let (started, calls) = mpsc::channel();
    let (release, waiting) = mpsc::channel();
    let waiting = Mutex::new(waiting);
    session.recycle_executor = Some(Arc::new(move |plan, digest, cancel| {
        let live = devsweep_core::analysis::preview_analyze_trash_plan(plan)?;
        assert_eq!(live.digest, digest);
        let moved: Vec<_> = live.items.iter().map(|item| item.node_id).collect();
        started.send((moved.clone(), cancel)).unwrap();
        waiting
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(15))
            .unwrap();
        Ok(devsweep_core::analysis::AnalyzeTrashStrictReportV1 {
            version: 1,
            operation_id: plan.operation_id.clone(),
            moved_node_ids: moved,
            report: None,
        })
    }));
    assert!(session.analyze_preview_recycle());
    let preview = session.take_jobs().pop().unwrap().run();
    assert!(session.apply_job(preview));
    let ticket = session.confirmation().unwrap();
    let submitted = Instant::now();
    assert!(session.confirm(ticket));
    assert!(!session.confirm(ticket));
    assert_eq!(session.request_window_close(true), WindowClose::Wait);
    session.dispatch_queued();
    let feedback = submitted.elapsed();
    let (targets, cancel) = calls.recv_timeout(Duration::from_secs(45)).unwrap();
    assert_eq!(targets, [id]);
    session.poll_workers(Instant::now() + WORKER_DEADLINE);
    assert!(session.worker_wait_message().is_some());
    let dispatched = submitted.elapsed();
    let canceled = Instant::now();
    assert!(!cancel.is_cancel_requested());
    session.analyze_cancel_recycle(session.analyze_cancel_generation().unwrap());
    assert!(cancel.is_cancel_requested());
    session.show_mode(Mode::Clean);
    assert_eq!(session.request_window_close(false), WindowClose::Wait);
    let input = canceled.elapsed();
    release.send(()).unwrap();
    assert_eq!(flush(&mut session), 1);
    eprintln!(
        "paused_move=true feedback_us={} dispatched_us={} navigate_and_close_us={} terminal_us={} cancel_wait_us={}",
        feedback.as_micros(),
        dispatched.as_micros(),
        input.as_micros(),
        submitted.elapsed().as_micros(),
        canceled.elapsed().as_micros()
    );
    assert_eq!(session.shell().mode(), Mode::Clean);
    assert_eq!(session.request_window_close(false), WindowClose::Exit);
    assert!(calls.try_recv().is_err());
    assert!(session.shell().history().last().unwrap()[0].contains("Moved 1"));
    session.show_mode(Mode::Analyze);
    assert!(session.analyze_window().unwrap().stale());
    assert_eq!(std::fs::read(root.join("sample.bin")).unwrap(), b"sample");
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
#[ignore = "opens the full Windows shell with isolated worker delivery"]
fn native_terminal_inventory_retry() {
    let scene = std::env::var("DEVSWEEP_WORKER_SCENE").expect("language:theme:scale");
    let mut parts = scene.split(':');
    let mut session = software();
    session.set_locale(match parts.next() {
        Some("en") => Locale::En,
        Some("zh") => Locale::ZhCn,
        _ => panic!("language"),
    });
    session.set_theme(match parts.next() {
        Some("light") => DesktopTheme::Light,
        Some("dark") => DesktopTheme::Dark,
        _ => panic!("theme"),
    });
    let scale = parts.next().unwrap().parse().unwrap();
    assert!(matches!(scale, 100 | 110 | 125));
    session.set_text_scale(scale);
    assert_eq!(session.text_scale(), scale);
    assert!(session.host_executor.is_none());
    let mut first = true;
    session.workers.spawn = Some(Box::new(move |task, _| {
        if std::mem::take(&mut first) || task.kind != Kind::SoftwareHost {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        thread::Builder::new().spawn(move || JobResult::SoftwareHost {
            generation: task.generation,
            load: Some(crate::software_review::SoftwareHostLoad::Inventory(Ok(
                inventory(),
            ))),
        })
    }));
    crate::view::run(session);
}

#[test]
fn clean_scan_clears_stale_banners_preserves_phase_only_preview_and_isolates_slots() {
    use devsweep_core::model::{
        Ecosystem, Evidence, RiskLevel, ScanPreviewDisposition, ScanPreviewSnapshot,
        ScanPreviewTarget, ScanPreviewTotals, Scope, TargetId, TargetKind,
    };

    let mut session = Session::unbacked();
    let root = std::env::temp_dir().join("devsweep-t57-slot");
    session.set_scan_roots(vec![root.display().to_string()]);
    assert_eq!(session.shell().review(Mode::Clean), Review::StaleScanRoots);

    let (_send, started) = hold(&mut session);
    assert!(session.request_project_rows());
    assert_eq!(session.shell().review(Mode::Clean), Review::Valid);
    let (task_a, _cancel) = started.recv().unwrap();

    // Populate slot with 1 project snapshot then two phase-only Global updates.
    let targets: Vec<ScanPreviewTarget> = (0..3)
        .map(|i| ScanPreviewTarget {
            id: TargetId::new(format!("slot-{i}")),
            scope: Scope::Project { root: root.clone() },
            ecosystem: Ecosystem::Python,
            kind: TargetKind::TestCache,
            path: Some(root.join(format!("p-{i}/.pytest_cache"))),
            estimated_bytes: 1024 * (i as u64 + 1),
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::Low,
            disposition: ScanPreviewDisposition::Candidate,
            evidence: vec![Evidence::RuleMatched {
                rule_id: "python.pytest_cache".into(),
            }],
        })
        .collect();
    let snap = ScanPreviewSnapshot {
        totals: ScanPreviewTotals {
            target_count: targets.len() as u64,
            verified_bytes: 6144,
            partial_lower_bound_bytes: 0,
            unknown_target_count: 0,
        },
        targets,
    };
    let old_slot = session.clean_progress_slot_for_test();
    {
        let mut guard = old_slot.lock().unwrap();
        guard.observe_snapshot(devsweep_core::scan::ScanPhase::Projects, snap.clone());
        guard.observe_phase(devsweep_core::scan::ScanPhase::Global);
        guard.observe_phase(devsweep_core::scan::ScanPhase::Global);
    }
    assert!(session.drain_mail().applied >= 1);
    assert_eq!(session.clean_workbench().found_so_far(), 3);
    assert_eq!(
        session
            .clean_workbench()
            .live_preview()
            .expect("snapshot kept across partial:None")
            .total_count,
        3
    );
    assert!(
        session
            .clean_workbench()
            .scan_progress_label(Locale::En)
            .contains("Global")
    );

    // Cancel marks explicit canceling-waiting state without creating a report.
    assert!(session.clean_request_cancel());
    assert!(session.clean_workbench().scan_cancel_requested());
    assert!(
        session
            .clean_workbench()
            .scan_progress_label(Locale::En)
            .contains("Cancellation requested")
    );
    assert!(session.clean_workbench().rows().is_empty());

    // Finish scan A as canceled, start scan B after changing protections, and
    // verify stale protection banner clears and old_slot cannot leak into B.
    _send
        .send(JobResult::Clean(MailEvent::CleanScan {
            id: task_a.generation,
            payload: CleanScanPayload {
                rows: Vec::new(),
                plan: None,
                outcome: crate::clean_workbench::CleanScanOutcome::Canceled,
                detail: None,
            },
        }))
        .unwrap();
    let _ = flush(&mut session);
    assert_eq!(session.clean_workbench().phase(), CleanPhase::Failed);
    assert_eq!(session.clean_outcome(), Some(CleanOutcomeNotice::Canceled));
    assert!(session.clean_workbench().live_preview().is_none());

    session.set_protections(vec![root.display().to_string()]);
    assert_eq!(session.shell().review(Mode::Clean), Review::StaleProtection);
    let (send_b, started_b) = hold(&mut session);
    assert!(session.request_project_rows());
    assert_eq!(session.shell().review(Mode::Clean), Review::Valid);
    let (task_b, _cancel_b) = started_b.recv().unwrap();

    // Late write into scan A's slot must not affect scan B.
    old_slot
        .lock()
        .unwrap()
        .observe_snapshot(devsweep_core::scan::ScanPhase::Global, snap);
    let _ = session.drain_mail();
    assert_eq!(session.clean_workbench().found_so_far(), 0);
    assert!(session.clean_workbench().live_preview().is_none());

    send_b
        .send(JobResult::Clean(MailEvent::CleanScan {
            id: task_b.generation,
            payload: CleanScanPayload {
                rows: Vec::new(),
                plan: None,
                outcome: crate::clean_workbench::CleanScanOutcome::Canceled,
                detail: None,
            },
        }))
        .unwrap();
    let _ = flush(&mut session);
}

#[test]
fn downloads_scan_shares_clean_progress_slot_and_keeps_downloads_stage() {
    use crate::clean_workbench::{
        CleanScanStage, CleanScanStageEntry, CleanScanStageStatus, CleanScope,
    };
    use devsweep_core::model::{
        Ecosystem, Evidence, RiskLevel, ScanPreviewDisposition, ScanPreviewSnapshot,
        ScanPreviewTarget, ScanPreviewTotals, Scope, TargetId, TargetKind,
    };

    let mut session = Session::unbacked();
    let (send, started) = hold(&mut session);
    session.clean_choose_scope(CleanScope::Downloads);
    assert!(session.clean_start_selected_scope());
    let (task, _cancel) = started.recv().unwrap();

    let slot = session.clean_progress_slot_for_test();
    slot.lock().unwrap().observe_downloads_stage();
    assert!(session.drain_mail().applied >= 1);
    assert_eq!(
        session.clean_workbench().scan_stages(),
        vec![CleanScanStageEntry {
            stage: CleanScanStage::Downloads,
            status: CleanScanStageStatus::Active,
        }]
    );
    assert!(session.clean_workbench().live_preview().is_none());
    assert!(
        session
            .clean_workbench()
            .scan_progress_label(Locale::En)
            .contains("Downloads")
    );
    assert!(
        !session
            .clean_workbench()
            .scan_progress_label(Locale::En)
            .contains("Global")
    );
    assert!(
        session
            .clean_workbench()
            .scan_progress_label(Locale::ZhCn)
            .contains("下载目录")
    );
    assert!(
        !session
            .clean_workbench()
            .scan_progress_label(Locale::ZhCn)
            .contains("全局")
    );

    let snap = ScanPreviewSnapshot {
        totals: ScanPreviewTotals {
            target_count: 1,
            verified_bytes: 4096,
            partial_lower_bound_bytes: 0,
            unknown_target_count: 0,
        },
        targets: vec![ScanPreviewTarget {
            id: TargetId::new("dl-slot-1"),
            scope: Scope::Global,
            ecosystem: Ecosystem::Generic,
            kind: TargetKind::InstallerPackage,
            path: Some(std::path::PathBuf::from("C:/fixtures/downloads/old.msi")),
            estimated_bytes: 4096,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::High,
            disposition: ScanPreviewDisposition::Candidate,
            evidence: vec![Evidence::RuleMatched {
                rule_id: "windows.downloads.old_msi".into(),
            }],
        }],
    };
    slot.lock().unwrap().observe_downloads_snapshot(snap);
    assert!(session.drain_mail().applied >= 1);
    assert_eq!(session.clean_workbench().found_so_far(), 1);
    assert_eq!(
        session
            .clean_workbench()
            .live_preview()
            .expect("downloads live preview")
            .total_count,
        1
    );
    assert!(
        session
            .clean_workbench()
            .scan_progress_label(Locale::En)
            .contains("Downloads")
    );
    assert!(
        !session
            .clean_workbench()
            .scan_progress_label(Locale::En)
            .contains("Global")
    );
    assert!(
        session
            .clean_workbench()
            .scan_progress_label(Locale::ZhCn)
            .contains("下载目录")
    );
    assert!(
        !session
            .clean_workbench()
            .scan_progress_label(Locale::ZhCn)
            .contains("全局")
    );
    assert!(session.clean_workbench().rows().is_empty());
    assert_eq!(session.clean_workbench().selected_count(), 0);
    assert!(session.clean_workbench().preview().is_none());

    assert!(session.clean_request_cancel());
    assert!(session.clean_workbench().scan_cancel_requested());
    assert!(
        session
            .clean_workbench()
            .scan_progress_label(Locale::En)
            .contains("Cancellation requested")
    );

    send.send(JobResult::Clean(MailEvent::CleanScan {
        id: task.generation,
        payload: CleanScanPayload {
            rows: Vec::new(),
            plan: None,
            outcome: crate::clean_workbench::CleanScanOutcome::Canceled,
            detail: None,
        },
    }))
    .unwrap();
    let _ = flush(&mut session);
    assert_eq!(session.clean_workbench().phase(), CleanPhase::Failed);
    assert_eq!(session.clean_outcome(), Some(CleanOutcomeNotice::Canceled));
    assert!(session.clean_workbench().live_preview().is_none());
}
