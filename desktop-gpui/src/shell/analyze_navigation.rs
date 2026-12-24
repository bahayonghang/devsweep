//! Snapshot-local navigation through the same Session used by the native view.
use super::*;
use devsweep_core::analysis::{
    AnalyzeCompleteness, AnalyzeEvidence, AnalyzeNodeKind, AnalyzeNodeV1, AnalyzeRootIdentity,
    AnalyzeSnapshotV1,
};

fn snapshot() -> AnalyzeSnapshotV1 {
    let nodes = (0..=206)
        .map(|id| AnalyzeNodeV1 {
            id,
            parent_id: match id {
                0 => None,
                206 => Some(1),
                _ => Some(0),
            },
            kind: match id {
                0 | 1 => AnalyzeNodeKind::Directory,
                _ => AnalyzeNodeKind::File,
            },
            name: match id {
                0 => "project".into(),
                1 => "build".into(),
                2 => "cache".into(),
                61 => format!("项目-{}-61.bin", "release-".repeat(18)),
                204 => "zero.bin".into(),
                205 => "zz-unknown.bin".into(),
                206 => "inside.bin".into(),
                _ => format!("output-{id:03}.bin"),
            },
            clean_rule_id: (id == 2).then(|| "node.npm-cache".into()),
            bytes: match id {
                0 => (1..=203).sum::<u64>(),
                206 => 203,
                _ => 204u64.saturating_sub(u64::from(id)),
            } * 1024
                * 1024,
            immediate_count: match id {
                0 => 205,
                1 => 1,
                _ => 0,
            },
            recursive_count: match id {
                0 => 206,
                1 => 1,
                _ => 0,
            },
            evidence: match id {
                0 | 3 => AnalyzeEvidence::Incomplete,
                205 => AnalyzeEvidence::Unknown,
                _ => AnalyzeEvidence::Complete,
            },
            warnings: Vec::new(),
            last_accessed_ms: None,
            mtime_ms: None,
        })
        .collect();
    let root = std::env::temp_dir()
        .join(format!("devsweep-map-{}", std::process::id()))
        .join("project");
    let mut snapshot = AnalyzeSnapshotV1 {
        version: 1,
        root: AnalyzeRootIdentity {
            input: root.display().to_string(),
            normalized: root.display().to_string(),
            volume: "Synthetic".into(),
        },
        nodes,
        warnings: vec![],
        completeness: AnalyzeCompleteness::Complete,
        accounted_owned_bytes: 0,
    };
    snapshot.accounted_owned_bytes = snapshot.snapshot_owned_bytes();
    snapshot
}

fn open() -> Session {
    let mut session = Session::unbacked();
    session.show_mode(Mode::Analyze);
    session.analyze_display_only = true;
    let mut window = AnalyzeWindow::from_snapshot(snapshot()).unwrap();
    window.arm_stale();
    assert!(session.install_analyze_result(Ok(window)));
    session
}

#[cfg(windows)]
#[test]
#[ignore = "opens a display-only Analyze window on a private Windows desktop"]
fn native_analyze_navigation() {
    let scene = std::env::var("DEVSWEEP_MAP_SCENE").expect("en:light:100:mixed");
    let parts = scene.split(':').collect::<Vec<_>>();
    let [lang, palette, scale, sample] = parts.as_slice() else {
        panic!("invalid scene")
    };
    let mut session = open();
    session.set_locale(match *lang {
        "en" => Locale::En,
        "zh" => Locale::ZhCn,
        _ => panic!("language"),
    });
    session.set_theme(match *palette {
        "light" => DesktopTheme::Light,
        "dark" => DesktopTheme::Dark,
        _ => panic!("theme"),
    });
    session.set_text_scale(match *scale {
        "100" => 100,
        "110" => 110,
        "125" => 125,
        _ => panic!("scale"),
    });
    match *sample {
        "mixed" => session.analyze_mark(4, false),
        "zero" | "unknown" => {
            let mut data = snapshot();
            for node in &mut data.nodes {
                node.bytes = 0;
                node.evidence = if *sample == "zero" {
                    AnalyzeEvidence::Complete
                } else {
                    AnalyzeEvidence::Unknown
                };
            }
            let mut window = AnalyzeWindow::from_snapshot(data).unwrap();
            window.arm_stale();
            assert!(session.install_analyze_result(Ok(window)));
        }
        _ => panic!("sample"),
    }
    assert!(session.take_jobs().is_empty());
    crate::view::run(session);
}

#[test]
fn display_fixture_cannot_dispatch_or_switch_to_a_host_workflow() {
    let mut session = open();
    session.enable_background_jobs();
    session.analyze_mark(4, false);
    session.show_mode(Mode::Status);
    assert_eq!(session.shell().mode(), Mode::Analyze);
    session.apply_key(NavKey::Enter);
    assert!(session.confirmation().is_none());
    assert!(session.take_jobs().is_empty());
    assert!(!session.analyze_preview_recycle());
    session.analyze_open_clean();
    assert_eq!(session.shell().mode(), Mode::Clean);
    assert_eq!(session.clean.phase(), CleanPhase::Landing);
    assert!(session.clean.native_fixture().is_some());
    assert!(session.clean.rows().is_empty());
    assert!(session.take_jobs().is_empty());
}

#[test]
fn analyze_navigation_follows_the_list_past_the_map_and_the_old_cutoff() {
    let mut session = open();
    session.analyze_select(4);
    let installs = session.shell().row_set_install_count(Mode::Analyze);
    let mut seen = Vec::new();
    for start in [1, 49, 97, 145, 193] {
        if start != 1 {
            assert!(session.scroll_rows(48));
            assert_eq!(
                session.analyze_board().unwrap().list_selection(),
                Some(start)
            );
        }
        let ids = session.shell().visible_row_ids(Mode::Analyze);
        seen.extend(ids.iter().map(|key| key.parse::<u32>().unwrap()));
        for target in [61, 201, 205] {
            if (start..start + 48).contains(&target) {
                assert!(session.focus_visible_row(&target.to_string()));
                let board = session.analyze_board().unwrap();
                assert_eq!(board.list_selection(), Some(target));
                assert_eq!(board.recycle_ids(), [4]);
            }
        }
    }
    assert_eq!(seen, (1..=205).collect::<Vec<_>>());
    assert!(!session.scroll_rows(48));
    assert_eq!(
        session.shell().row_set_install_count(Mode::Analyze),
        installs
    );
    assert!(session.take_jobs().is_empty());
}

#[test]
fn checked_capacity_tracks_node_identity_and_does_not_double_count_descendants() {
    let mut session = open();
    let mib = 1024 * 1024;
    session.analyze_mark(1, false);
    assert_eq!(session.analyze_board().unwrap().selected_bytes(), 203 * mib);
    session.activate_mode_row(Mode::Analyze, "1");
    session.analyze_mark(206, false);
    assert_eq!(session.analyze_board().unwrap().checked_count(), 2);
    assert_eq!(session.analyze_board().unwrap().selected_bytes(), 203 * mib);
    session.analyze_go_up();
    session.analyze_mark(4, false);
    assert_eq!(session.analyze_board().unwrap().selected_bytes(), 403 * mib);
    session.analyze_mark(5, true);
    assert_eq!(session.analyze_board().unwrap().recycle_ids(), [4, 5]);
    assert_eq!(session.analyze_board().unwrap().selected_bytes(), 399 * mib);
    session.analyze_select(5);
    assert_eq!(session.analyze_board().unwrap().selected_bytes(), 199 * mib);
}

#[test]
fn analyze_navigation_keeps_the_checked_set_across_folders_and_ranking() {
    let mut session = open();
    session.analyze_mark(4, false);
    session.analyze_mark(61, false);
    session.activate_mode_row(Mode::Analyze, "1");
    let window = session.analyze_window().unwrap();
    assert_eq!(window.parent_id(), 1);
    assert_eq!(window.child_ids(), [206]);
    assert_eq!(window.treemap()[0].id, 206);
    assert_eq!(window.board().list_selection(), Some(206));
    assert_eq!(window.board().recycle_ids(), [4, 61]);
    assert_eq!(session.hidden_selection_count(), 2);
    session.analyze_show_largest(true);
    assert_eq!(session.hidden_selection_count(), 0);
    let window = session.analyze_window().unwrap();
    assert_eq!(window.largest().matching_files, 104);
    assert_eq!(window.child_ids().len(), 100);
    assert_eq!(window.board().list_selection(), Some(206));
    session.analyze_show_largest(false);
    assert!(session.analyze_go_up());
    assert_eq!(session.shell().focused_row(Mode::Analyze), Some("1"));
    assert_eq!(
        session.hidden_selection_count(),
        0,
        "off-page is not outside the folder"
    );
    let window = session.analyze_window().unwrap();
    assert_eq!(window.board().list_selection(), Some(1));
    assert_eq!(window.board().recycle_ids(), [4, 61]);
    assert!(session.take_jobs().is_empty());

    session.analyze_context_focus(205);
    assert_eq!(session.analyze_board().unwrap().recycle_ids(), [4, 61]);
    session.analyze_select(205);
    assert_eq!(session.analyze_board().unwrap().recycle_ids(), [4, 61]);
    session.analyze_select(4);
    assert_eq!(session.analyze_board().unwrap().recycle_ids(), [4]);
    session.analyze_select(61);
    assert_eq!(session.shell().row_window_start(Mode::Analyze), 48);
    assert_eq!(session.analyze_board().unwrap().recycle_ids(), [61]);

    let mut replacement = snapshot();
    replacement.nodes[61].bytes = 300 * 1024 * 1024;
    assert!(session.install_analyze_result(AnalyzeWindow::from_snapshot(replacement)));
    let window = session.analyze_window().unwrap();
    assert_eq!(window.child_ids()[0], 61);
    assert!(window.board().recycle_ids().is_empty());
    assert!(session.confirmation().is_none());
    assert_eq!(session.shell().focused_row(Mode::Analyze), None);
    assert_eq!(session.shell().selection(Mode::Analyze), None);
}
