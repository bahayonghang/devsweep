//! Real settings and audit stores in a fresh child; no host dispatch or real Doctor probes.
use super::*;
use std::sync::atomic::Ordering;

// The sidecar is normally a persistent regular file. Replace only the
// synthetic child's sidecar with an unopenable directory for this attempt.
fn block_language_write(files: &PreferenceFiles) -> PathBuf {
    let root = PathBuf::from(env::var_os("DEVSWEEP_SUPPORT_CHILD").unwrap());
    assert!(files.settings_dir.starts_with(&root));
    let lock = files.settings_dir.join("presentation-v1.lock");
    if lock.is_file() {
        fs::remove_file(&lock).unwrap();
    }
    fs::create_dir_all(&lock).unwrap();
    lock
}

fn finish(session: &mut Session) -> usize {
    // The window reads mail on this cadence. No polling after the last receipt.
    let mut polls = 0;
    while session.workers_pending() {
        assert!(polls < 250, "support work failed to drain");
        thread::sleep(Duration::from_millis(40));
        polls += 1;
        session.drain_mail();
        session.dispatch_queued();
    }
    assert!(!session.background_busy());
    assert!(!session.begin_worker_poll());
    assert_eq!(session.drain_mail().applied, 0);
    assert!(session.take_jobs().is_empty());
    polls
}

#[test]
#[ignore = "isolated latency measurement, not a unit-test timing gate"]
fn support_latency() {
    let Some(root) = isolated_support("support_latency") else {
        return;
    };
    let files = PreferenceFiles::from_env().unwrap();
    support_audit(&root);
    SUPPORT_DELAY_MS.store(150, Ordering::Relaxed);
    for run in 1..=5 {
        let mut session = Session::launch(files.clone());
        let language = if session.locale() == Locale::ZhCn {
            Locale::En
        } else {
            Locale::ZhCn
        };
        session.set_locale(language);
        session.set_theme(DesktopTheme::Light);
        let started = Instant::now();
        // Inline control: same jobs, data and delay, but run on the caller.
        session.open_menu_item(3);
        let read = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(read));
        session.set_search_query("moved".into());
        let inline_read_input = started.elapsed();
        let lock = block_language_write(&files);
        let started = Instant::now();
        assert!(session.save_settings().is_err());
        session.set_search_query("clean".into());
        let inline_save_input = started.elapsed();
        assert_eq!(Session::launch(files.clone()).theme(), DesktopTheme::Light);
        fs::remove_dir(lock).unwrap();
        preferences::save_desktop_patch(
            &files,
            DesktopPatch::Theme {
                value: DesktopTheme::System,
            },
        )
        .unwrap();
        let started = Instant::now();
        assert!(session.save_settings().unwrap());
        let inline_recovered = started.elapsed();
        assert_eq!(Session::launch(files.clone()).theme(), DesktopTheme::System);

        session.enable_background_jobs();
        let language = if language == Locale::ZhCn {
            Locale::En
        } else {
            Locale::ZhCn
        };
        session.open_settings();
        session.set_locale(language);
        session.set_theme(DesktopTheme::Dark);
        let lock = block_language_write(&files);
        let started = Instant::now();
        session.open_menu_item(3);
        session.dispatch_queued();
        assert!(session.begin_worker_poll());
        assert_eq!(session.shell.history_store(), HistoryStoreView::Loading);
        session.set_search_query("incomplete".into());
        let read_input = started.elapsed();
        let save_started = Instant::now();
        assert!(session.save_settings().unwrap());
        session.dispatch_queued();
        session.set_search_query("moved".into());
        let save_input = save_started.elapsed();
        assert_eq!(session.search_query(), "moved");
        assert_eq!(session.request_window_close(false), WindowClose::Wait);
        let polls = finish(&mut session);
        let failed = started.elapsed();
        assert_eq!(session.shell.history_store(), HistoryStoreView::Partial);
        assert!(
            session
                .support_rows()
                .iter()
                .any(|row| row.contains("moved-43"))
        );
        assert!(session.save_failure().is_some());
        assert_eq!(Session::launch(files.clone()).theme(), DesktopTheme::Dark);
        fs::remove_dir(lock).unwrap();
        preferences::save_desktop_patch(
            &files,
            DesktopPatch::Theme {
                value: DesktopTheme::System,
            },
        )
        .unwrap();
        let started = Instant::now();
        assert!(session.save_settings().unwrap());
        session.dispatch_queued();
        assert!(session.begin_worker_poll());
        session.set_search_query("status".into());
        let retry_input = started.elapsed();
        let recovery_polls = finish(&mut session);
        let recovered = started.elapsed();
        assert!(!session.settings_dirty());
        let restored = Session::launch(files.clone());
        assert_eq!(restored.theme(), DesktopTheme::System);
        assert_eq!(restored.locale(), language);
        println!(
            "run={run} delay_ms=150 cadence_ms=40 inline_read_input_us={} inline_save_input_us={} inline_recovered_us={} read_input_us={} save_input_us={} failed_us={} retry_input_us={} recovered_us={} polls={polls} recovery_polls={recovery_polls} idle_mail=0",
            inline_read_input.as_micros(),
            inline_save_input.as_micros(),
            inline_recovered.as_micros(),
            read_input.as_micros(),
            save_input.as_micros(),
            failed.as_micros(),
            retry_input.as_micros(),
            recovered.as_micros()
        );
    }
}

#[test]
#[ignore = "release footprint and exit observation, one isolated process per arm"]
fn support_resources() {
    let Some(root) = isolated_support("support_resources") else {
        return;
    };
    let queued = match env::var("DEVSWEEP_SUPPORT_ARM").as_deref() {
        Ok("queued") => true,
        Ok("inline") => false,
        _ => panic!("choose inline or queued"),
    };
    support_audit(&root);
    SUPPORT_DELAY_MS.store(150, Ordering::Relaxed);
    let mut session = Session::launch(PreferenceFiles::from_env().unwrap());
    if queued {
        session.enable_background_jobs();
    }
    let started = Instant::now();
    session.open_menu_item(3);
    if queued {
        session.dispatch_queued();
    } else {
        let read = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(read));
    }
    session.set_search_query("moved".into());
    let feedback = started.elapsed();
    if queued {
        finish(&mut session);
    }
    assert!(
        session
            .support_rows()
            .iter()
            .any(|row| row.contains("moved-43"))
    );
    let read_done = started.elapsed();
    session.open_settings();
    session.set_text_scale(125);
    let save = Instant::now();
    session.save_settings().unwrap();
    session.dispatch_queued();
    let submitted = save.elapsed();
    if queued {
        finish(&mut session);
    }
    assert!(!session.settings_dirty());
    let saved = save.elapsed();
    println!(
        "measure_pid={} queued={queued} first_input_us={} read_done_us={} submit_us={} saved_us={} read_jobs=1 save_jobs=1",
        std::process::id(),
        feedback.as_micros(),
        read_done.as_micros(),
        submitted.as_micros(),
        saved.as_micros()
    );
    // An inline reader cannot service Exit before it returns. For the queued
    // reader this measures the actual exit cancellation + join, not a timeout.
    session.open_menu_item(3);
    let exit = Instant::now();
    if queued {
        session.dispatch_queued();
    } else {
        let read = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(read));
    }
    assert_eq!(session.request_window_close(false), WindowClose::Exit);
    let join = Instant::now();
    session.finish_workers();
    assert!(!session.workers_pending());
    if queued {
        assert!(matches!(session.shell.history_error, Some(Fault::Canceled)));
    }
    println!(
        "queued={queued} exit_including_pending_read_us={} cancel_join_us={} idle_mail={}",
        exit.elapsed().as_micros(),
        join.elapsed().as_micros(),
        session.drain_mail().applied
    );
}

#[cfg(windows)]
pub(in crate::shell) fn doctor() -> devsweep_core::doctor::DoctorReport {
    use devsweep_core::doctor::{CheckStatus, DoctorCheck, DoctorReport};
    DoctorReport {
        checks: [
            (
                "audit.clean",
                CheckStatus::Failed,
                "path_missing",
                "check_first_run",
                Some(false),
            ),
            (
                "audit.software",
                CheckStatus::Failed,
                "permission_denied",
                "review_permissions",
                Some(true),
            ),
            (
                "audit.optimize",
                CheckStatus::Unsupported,
                "permission_unknown",
                "append_unverified",
                Some(true),
            ),
            (
                "settings.protections",
                CheckStatus::Available,
                "store_readable",
                "none",
                Some(true),
            ),
        ]
        .into_iter()
        .map(|(id, status, reason, next_step, exists)| DoctorCheck {
            id: id.into(),
            status,
            reason,
            next_step,
            exists,
            value: None,
        })
        .collect(),
    }
}

#[cfg(windows)]
fn support_fixture(root: &Path, scenario: &str) -> Session {
    let mut parts = scenario.split(':');
    let mut session = Session::unbacked();
    let files = PreferenceFiles::from_env().unwrap();
    session.files = Some(files.clone());
    session.support_fixture = true;
    session.set_locale(match parts.next() {
        Some("zh") => Locale::ZhCn,
        Some("en") => Locale::En,
        _ => panic!("en or zh"),
    });
    session.set_theme(match parts.next() {
        Some("light") => DesktopTheme::Light,
        Some("dark") => DesktopTheme::Dark,
        Some("system") => DesktopTheme::System,
        _ => panic!("light, dark or system"),
    });
    session.set_text_scale(match parts.next() {
        Some("100") => 100,
        Some("110") => 110,
        Some("125") => 125,
        _ => panic!("100, 110 or 125"),
    });
    let scene = parts.next().unwrap();
    assert!(parts.next().is_none());
    if scene == "font" {
        session
            .set_font(DesktopFont::Installed {
                family: "DevSweep Missing Fixture Family".to_owned(),
            })
            .unwrap();
    }
    if scene == "failure" {
        session.cycle_language();
    }
    session.save_settings().unwrap();
    let paths = (0..32)
        .map(|index| {
            root.join(format!(
                "projects/{index}/合成项目 workspace/{}",
                "subpackage-".repeat(10)
            ))
            .display()
            .to_string()
        })
        .collect::<Vec<_>>();
    session.shell.scan_roots = paths[..2].to_vec();
    session.shell.protections = paths;
    session
        .shell
        .push_history(vec!["fixture-17 · canceled".into()]);
    if scene != "empty" {
        support_audit(root);
    }
    session.open_settings();
    match scene {
        "settings" | "font" => {}
        "failure" => {
            let language = if session.locale() == Locale::En {
                Locale::ZhCn
            } else {
                Locale::En
            };
            session.set_locale(language);
            session.set_motion(DesktopMotion::Reduced);
            let lock = block_language_write(&files);
            session.enable_background_jobs();
            session.save_settings().unwrap();
            session.dispatch_queued();
            session.finish_workers();
            assert!(session.save_failure().is_some());
            fs::remove_dir(lock).unwrap();
        }
        "protection" => session.open_menu_item(1),
        "rules" => session.open_menu_item(2),
        "history" | "empty" => session.open_menu_item(3),
        "diagnostics" => session.open_diagnostics(),
        _ => panic!("unknown support scenario"),
    }
    session
}

#[cfg(windows)]
#[test]
fn support_fixture_never_routes_to_host_or_ordinary_workflows() {
    let Some(root) = isolated_support("support_fixture_never_routes_to_host_or_ordinary_workflows")
    else {
        return;
    };
    let mut session = support_fixture(&root, "en:light:125:failure");
    assert!(session.host_executor.is_none());
    assert!(session.save_feedback().contains("Unsaved:"));
    session.save_settings().unwrap();
    drain_support(&mut session);
    assert!(!session.settings_dirty());
    for mode in Mode::ORDER {
        session.show_mode(mode);
        session.apply_key(NavKey::Escape);
        assert_eq!(session.shell().surface(), Surface::Settings);
        assert!(!session.request_project_rows());
    }
    session.open_diagnostics();
    let text = session.diagnostics_text().unwrap();
    for code in ["path_missing", "permission_denied", "permission_unknown"] {
        assert!(text.contains(code));
    }
    assert!(session.take_jobs().is_empty());
}

#[cfg(windows)]
#[test]
#[ignore = "manual isolated native support window"]
fn native_support_window() {
    let Some(root) = isolated_support("native_support_window") else {
        return;
    };
    let scenario = env::var("DEVSWEEP_SUPPORT_WINDOW").expect("language:theme:scale:scene");
    let session = support_fixture(&root, &scenario);
    SUPPORT_DELAY_MS.store(500, Ordering::Relaxed);
    crate::view::run(session);
}
