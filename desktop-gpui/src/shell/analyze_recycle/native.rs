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
    session.recycle_executor = Some(Arc::new(move |plan, digest, cancel| {
        let live = devsweep_core::analysis::preview_analyze_trash_plan(plan)?;
        if live.digest != digest {
            return Err(AnalyzeSavedError::StaleConfirmation);
        }
        if cancel.is_cancel_requested() {
            return Err(AnalyzeSavedError::Canceled);
        }
        let moved: Vec<_> = live.items.iter().map(|row| row.node_id).collect();
        dispatch.send(moved.clone()).unwrap();
        wait_for_driver(&gates, "execute", None);
        Ok(AnalyzeTrashStrictReportV1 {
            version: 1,
            operation_id: plan.operation_id.clone(),
            moved_node_ids: moved,
            report: None,
        })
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
