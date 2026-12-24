//! Opt-in visual acceptance, launched by an isolated, non-input Windows desktop.
use super::*;
use crate::preferences::DesktopTheme;
use devsweep_core::status::{FakeClock, KeepAwakeService, RecordingBackend};

#[test]
#[ignore = "interactive debug window: explicit confirmation with an isolated counting executor"]
fn native_explicit_confirmation_receipt() {
    let scene = std::env::var("DEVSWEEP_NATIVE_CONFIRM_RECEIPT")
        .expect("expected locale:theme:scale:count");
    let parts: Vec<_> = scene.split(':').collect();
    let [language, theme, scale, expected] = parts.as_slice() else {
        panic!("expected en|zh:light|dark:100|110|125:0|1")
    };
    assert!(matches!(*expected, "0" | "1"));
    let (mut session, calls, release) = paused_update();
    session.set_locale(match *language {
        "en" => Locale::En,
        "zh" => Locale::ZhCn,
        _ => panic!("unknown language"),
    });
    session.set_theme(match *theme {
        "light" => DesktopTheme::Light,
        "dark" => DesktopTheme::Dark,
        _ => panic!("unknown theme"),
    });
    assert!(matches!(*scale, "100" | "110" | "125"));
    session.set_text_scale(scale.parse().unwrap());
    session.activation_release = Some(release);
    crate::view::run(session);
    let targets: Vec<_> = calls.try_iter().collect();
    eprintln!("confirmation calls={} targets={targets:?}", targets.len());
    if *expected == "1" {
        assert_eq!(targets, ["Atlas.Editor"]);
    } else {
        assert!(targets.is_empty());
    }
}

#[test]
#[ignore = "opens a fixed native review window for the Windows receipt harness"]
fn native_host_review_receipt() {
    let Ok(scene) = std::env::var("DEVSWEEP_NATIVE_HOST_RECEIPT") else {
        return;
    };
    let parts: Vec<_> = scene.split(':').collect();
    let [action, stage, language, theme] = parts.as_slice() else {
        panic!("expected action:stage:language:theme")
    };
    let locale = match *language {
        "en" => Locale::En,
        "zh" => Locale::ZhCn,
        _ => panic!("unknown language"),
    };
    let theme = match *theme {
        "light" => DesktopTheme::Light,
        "dark" => DesktopTheme::Dark,
        _ => panic!("unknown theme"),
    };
    if *action == "batch-updates" {
        let mut session = Session::unbacked();
        let fake = Arc::new(FakeExecutor::default());
        session.host_executor = Some(fake.clone());
        session.set_locale(locale);
        session.set_theme(theme);
        session.show_mode(Mode::Software);
        let rows = [
            "Atlas.Editor",
            "Birch.Terminal",
            "Cedar.Viewer",
            "Delta.Tools",
            "Elm.Notes",
        ]
        .map(|id| {
            let HostIntent::Update { row } = update(id) else {
                unreachable!()
            };
            row
        });
        session.software_review.open_updates(rows.to_vec(), locale);
        session.sync_software_rows();
        crate::view::run_software_batch_receipt(session);
        if *stage == "interactive" {
            assert_eq!(
                fake.calls.load(Ordering::SeqCst),
                1,
                "one confirmed fixture batch"
            );
        }
        return;
    }
    if *action == "clean-versions" {
        assert_eq!(*stage, "interactive");
        let mut session = Session::unbacked();
        session.set_locale(locale);
        session.set_theme(theme);
        session.show_mode(Mode::Clean);
        crate::view::run_clean_receipt(session);
        return;
    }
    if *action == "msi" && *stage == "waiting" {
        let (mut session, _fixture, worker) = super::msix::waiting_session(locale);
        session.set_theme(theme);
        crate::view::run_host_receipt(session);
        let JobResult::HostExecute { results, .. } = worker.join().unwrap() else {
            panic!("expected MSI worker")
        };
        assert_eq!(results[0].code, "canceled_before_start");
        return;
    }
    assert!(matches!(*stage, "review" | "result"));
    let mut session = match *action {
        "steam" => {
            let (mut session, _, id) = super::msix::Fixture::steam();
            session.activate_mode_row(Mode::Software, id);
            session
        }
        "msix" | "msi" => {
            let (mut session, _, id) = if *action == "msi" {
                super::msix::Fixture::msi(SoftwareExecutionOutcome::Removed, 0)
            } else {
                super::msix::Fixture::session(SoftwareExecutionOutcome::Removed)
            };
            session.activate_mode_row(Mode::Software, id);
            session
        }
        "leftover-choices" => {
            let (mut session, _) = super::leftovers::Fixture::session();
            assert!(session.review_leftovers(session.host_review.generation));
            session
        }
        "leftovers" => {
            let (mut session, _) = super::leftovers::Fixture::session();
            super::leftovers::start_review(&mut session);
            session
        }
        "process" => {
            let mut session = ProcessFixture::new().session();
            assert!(session.status_preview_process_termination());
            session
        }
        "awake" => {
            let (backend, _) = RecordingBackend::pair();
            let mut session = Session::unbacked();
            session.host_executor = Some(Arc::new(host_review::CoreExecutor::with_awake(
                KeepAwakeService::new(Arc::new(FakeClock::new()), Box::new(backend), true),
            )));
            assert!(session.keep_awake_preview_toggle());
            session
        }
        "update" => {
            let mut session = Session::unbacked();
            session.host_executor = Some(Arc::new(FakeExecutor::default()));
            assert!(session.host_preview(vec![update("DevSweep Receipt Fixture")]));
            session
        }
        "startup" => {
            let mut session = Session::unbacked();
            let path = std::env::temp_dir().join(format!(
                "devsweep-startup-receipt-{}.json",
                std::process::id()
            ));
            let hive = StartupFixtureHiveV1 {
                version: 1,
                entries: vec![StartupFixtureEntryV1 {
                    name: "DevSweep Receipt Fixture".into(),
                    location: SoftwareStartupLocation::CurrentUserRun,
                    class: StartupFixtureClass::Ordinary,
                    run_value: b"fixture".to_vec(),
                    approval: None,
                }],
            };
            std::fs::File::create_new(&path)
                .and_then(|mut file| {
                    std::io::Write::write_all(&mut file, &serde_json::to_vec(&hive).unwrap())
                })
                .expect("create isolated fixture hive");
            session.show_mode(Mode::Software);
            session.software_review.open_hive(&path, locale);
            session.sync_software_rows();
            let id = session.software_review.filtered_ids()[0].clone();
            session.activate_mode_row(Mode::Software, id);
            session
        }
        _ => panic!("unknown action"),
    };
    apply_one(&mut session);
    if *action == "leftover-choices" {
        assert_eq!(session.host_review.phase, HostPhase::Choosing);
    } else {
        assert_eq!(session.host_review.phase, HostPhase::Ready);
    }
    if *stage == "result" {
        assert!(session.host_confirm(true));
        apply_one(&mut session);
        assert_eq!(session.host_review.phase, HostPhase::Finished);
    }
    if *action == "startup" {
        let HostIntent::Startup {
            source: host_review::StartupSource::Hive(path),
            ..
        } = &session.host_review.intents[0]
        else {
            panic!("fixture hive")
        };
        std::fs::remove_file(path).expect("remove the isolated fixture");
    }
    // The receipt window renders the production bar without a worker loop.
    // A Steam confirmation can advance its session using only the fixture executor.
    let mut display = Session::unbacked();
    if *action == "steam" {
        display.host_executor = session.host_executor.take();
    }
    display.host_review = std::mem::take(&mut session.host_review);
    drop(session);
    display.set_locale(locale);
    display.set_theme(theme);
    crate::view::run_host_receipt(display);
}
