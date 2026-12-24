//! Ignored Windows test only. The driver releases paused workers via files
//! outside the snapshot. There is no path from this executor to system trash.
use super::*;
use std::{
    env, fs,
    time::{Duration, Instant},
};

fn wait_for_driver(control: &Path, stage: &str, cancel: Option<&FlagCancelObserver>) {
    let start = Instant::now();
    fs::write(control.join(format!("{stage}.ready")), b"waiting").unwrap();
    let release = control.join(format!("{stage}.go"));
    while !release.exists() && !cancel.is_some_and(|flag| flag.is_cancel_requested()) {
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "driver did not release {stage}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    eprintln!("{stage} wait_ms={}", start.elapsed().as_millis());
}

fn sample(session: &mut Session, root: &Path, scene: &str) -> u32 {
    fs::create_dir(root).unwrap();
    fs::write(root.join("sample.bin"), b"confirmed sample").unwrap();
    fs::write(root.join("other.bin"), b"other").unwrap();
    fs::create_dir(root.join("folder")).unwrap();
    fs::write(root.join("folder/inside.bin"), b"inside").unwrap();
    fs::create_dir(root.join("node_modules")).unwrap();
    fs::write(root.join("node_modules/module.js"), b"cache").unwrap();
    session.show_mode(Mode::Analyze);
    session.offer_analyze_roots(&[root.to_owned()]);
    assert!(session.analyze_open_listed(0));
    session.analyze_fixture = true;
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
    eprintln!(
        "sample={file} folder={} other={} cache={cache}",
        find("folder"),
        find("other.bin")
    );
    // The cache was not Clean-owned at scan time. Make the live check discover it.
    fs::write(root.join("package.json"), b"{}").unwrap();
    if matches!(scene, "mixed" | "refused") {
        session.analyze_mark(cache, false);
    }
    if matches!(scene, "mixed" | "single") {
        session.analyze_mark(file, false);
    }
    assert!(session.analyze_window().unwrap().board().checked_count() > 0);
    file
}

fn counting_executor(dispatch: impl Fn(&[u32]) + Send + Sync + 'static) -> TestExecutor {
    Arc::new(move |plan, digest, cancel| {
        let live = devsweep_core::analysis::preview_analyze_trash_plan(plan)?;
        if live.digest != digest {
            return Err(AnalyzeSavedError::StaleConfirmation);
        }
        if cancel.is_cancel_requested() {
            return Err(AnalyzeSavedError::Canceled);
        }
        let moved: Vec<_> = live.items.iter().map(|row| row.node_id).collect();
        dispatch(&moved);
        Ok(AnalyzeTrashStrictReportV1 {
            version: 1,
            operation_id: plan.operation_id.clone(),
            moved_node_ids: moved,
            report: None,
        })
    })
}

#[test]
fn analyze_receipt_stays_with_its_snapshot_after_a_rescan() {
    check_receipt_source(false);
}

#[test]
fn analyze_receipt_arriving_after_snapshot_replacement_only_updates_history() {
    check_receipt_source(true);
}

fn check_receipt_source(late: bool) {
    let root = env::temp_dir().join(format!("devsweep-receipt-{late}-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for name in ["source", "replacement"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("sample.bin"), b"sample").unwrap();
    }
    let outcomes: [(TestExecutor, &str, &str); 3] = [
        (
            counting_executor(|ids| assert_eq!(ids, [1])),
            "Moved IDs: #1",
            "replacement",
        ),
        (
            Arc::new(|_, _, _| Err(AnalyzeSavedError::Execution(anyhow::anyhow!("interrupted")))),
            "unknown",
            "replacement",
        ),
        (
            Arc::new(|_, _, _| Err(AnalyzeSavedError::StaleConfirmation)),
            "stale_confirmation",
            "source",
        ),
    ];
    for (execute, expected, next_root) in outcomes {
        let mut session = Session::unbacked();
        session.show_mode(Mode::Analyze);
        assert!(session.analyze_open_isolated_root(root.join("source")));
        let source = session.analyze_window().unwrap();
        let origin = source.snapshot().root.normalized.clone();
        let id = source.first_file_id().unwrap();
        session.analyze_mark(id, false);
        let (sender, calls) = std::sync::mpsc::channel();
        session.recycle_executor = Some(Arc::new(move |plan, digest, cancel| {
            assert_eq!(plan.selected_node_ids, [id]);
            sender.send(plan.operation_id.clone()).unwrap();
            execute(plan, digest, cancel)
        }));
        assert!(session.analyze_preview_recycle());
        let preview = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(preview));
        assert!(session.confirm(session.confirmation().unwrap()));
        let job = session.take_jobs().pop().unwrap();
        if late {
            assert!(session.analyze_open_isolated_root(root.join(next_root)));
            assert_eq!(session.request_window_close(false), WindowClose::Wait);
        }
        assert!(session.apply_job(job.run()));
        let operation = calls.try_recv().unwrap();
        assert!(calls.try_recv().is_err());
        if !late {
            assert!(session.analyze_recycle_status().unwrap().contains(expected));
            assert!(session.analyze_open_isolated_root(root.join(next_root)));
        }
        let current = session.analyze_window().unwrap();
        assert_eq!(current.first_file_id(), Some(id));
        assert!(!current.stale());
        assert_eq!(session.analyze_recycle_status(), None);
        assert!(!session.analyze_moving());
        let history = session.shell().history_rows();
        assert!(history[0].contains(&operation));
        assert!(history[0].contains(&origin) && history[0].contains(expected));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn analyze_mixed_dispatch_rechecks_ownership_and_identifies_only_the_accepted_node() {
    let root = env::temp_dir().join(format!("devsweep-analyze-recheck-{}", std::process::id()));
    let mut session = Session::unbacked();
    let file = sample(&mut session, &root, "mixed");
    let (sender, calls) = std::sync::mpsc::channel();
    session.recycle_executor = Some(counting_executor(move |ids| {
        sender.send(ids.to_vec()).unwrap()
    }));
    session.apply_key(NavKey::Down);
    assert_eq!(session.shell().mode(), Mode::Analyze);
    session.show_mode(Mode::Status);
    session.open_settings();
    session.toggle_menu();
    assert_eq!(session.shell().mode(), Mode::Analyze);
    assert_eq!(session.shell().surface(), Surface::Mode);
    assert!(!session.shell().menu_open());
    assert!(session.take_jobs().is_empty());
    let preview = |session: &mut Session| {
        assert!(session.analyze_preview_recycle());
        let job = session.take_jobs().pop().unwrap();
        assert!(session.apply_job(job.run()));
        session.confirmation().unwrap()
    };

    // Two accepted when checked; ownership appears before confirmation.
    fs::rename(root.join("package.json"), root.join("inactive")).unwrap();
    let ticket = preview(&mut session);
    fs::rename(root.join("inactive"), root.join("package.json")).unwrap();
    assert!(session.confirm(ticket));
    let job = session.take_jobs().pop().unwrap();
    assert!(session.apply_job(job.run()));
    assert!(calls.try_recv().is_err());
    assert!(!session.confirm(ticket));
    assert!(
        session
            .analyze_recycle_status()
            .unwrap()
            .contains("stale_confirmation")
    );

    let fresh = preview(&mut session);
    assert!(session.confirm(fresh));
    let job = session.take_jobs().pop().unwrap();
    assert!(session.apply_job(job.run()));
    assert_eq!(calls.try_recv().unwrap(), [file]);
    let receipt = session.analyze_recycle_status().unwrap();
    assert!(
        receipt.contains(&format!("Moved IDs: #{file}")),
        "{receipt}"
    );
    assert_eq!(
        fs::read(root.join("sample.bin")).unwrap(),
        b"confirmed sample"
    );
    assert!(root.join("node_modules/module.js").is_file());
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "isolated full Analyze window with externally gated checks and counting executor"]
fn native_analyze_recycle_receipt() {
    let scene = env::var("DEVSWEEP_NATIVE_ANALYZE_RECEIPT").unwrap();
    let fields: Vec<_> = scene.split(':').collect();
    let [language, theme, scale, selection, expected] = fields.as_slice() else {
        panic!("en|zh:light|dark:100|110|125:single|mixed|refused:0|1")
    };
    assert!(matches!(*expected, "0" | "1"));
    assert!(matches!(*scale, "100" | "110" | "125"));
    let sandbox = PathBuf::from(env::var_os("DEVSWEEP_ANALYZE_SANDBOX").unwrap());
    assert!(sandbox.is_absolute() && sandbox.ends_with("devsweep-analyze-isolated"));
    for key in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
    ] {
        assert!(
            PathBuf::from(env::var_os(key).unwrap()).starts_with(&sandbox),
            "{key}"
        );
    }
    let control = sandbox.join(format!("receipt-{}", std::process::id()));
    fs::create_dir(&control).unwrap();
    let root = control.join("scan");
    let mut session = Session::unbacked();
    session.set_locale(match *language {
        "en" => Locale::En,
        "zh" => Locale::ZhCn,
        _ => panic!("language"),
    });
    session.set_theme(match *theme {
        "light" => DesktopTheme::Light,
        "dark" => DesktopTheme::Dark,
        _ => panic!("theme"),
    });
    session.set_text_scale(scale.parse().unwrap());
    let file = sample(&mut session, &root, selection);
    let previews = AtomicUsize::new(0);
    let gates = control.clone();
    session.recycle_pause = Some(Arc::new(move |cancel| {
        let n = previews.fetch_add(1, Ordering::SeqCst) + 1;
        wait_for_driver(&gates, &format!("preview-{n}"), Some(cancel));
    }));
    let (dispatch, calls) = std::sync::mpsc::channel();
    let gates = control.clone();
    session.recycle_executor = Some(counting_executor(move |ids| {
        dispatch.send(ids.to_vec()).unwrap();
        wait_for_driver(&gates, "execute", None);
    }));
    assert!(session.host_executor.is_none());
    crate::view::run(session);
    let deliveries: Vec<_> = calls.try_iter().collect();
    eprintln!("calls={} targets={deliveries:?}", deliveries.len());
    if *expected == "1" {
        assert_eq!(deliveries, [vec![file]]);
    } else {
        assert!(deliveries.is_empty());
    }
    assert_eq!(
        fs::read(root.join("sample.bin")).unwrap(),
        b"confirmed sample"
    );
    assert_eq!(
        fs::read(root.join("node_modules/module.js")).unwrap(),
        b"cache"
    );
}
