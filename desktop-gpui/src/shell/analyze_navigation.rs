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
    assert!(session.install_analyze_result(AnalyzeWindow::from_snapshot(snapshot())));
    session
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
    session.analyze_show_largest(true);
    let window = session.analyze_window().unwrap();
    assert_eq!(window.largest().matching_files, 104);
    assert_eq!(window.child_ids().len(), 100);
    assert_eq!(window.board().list_selection(), Some(206));
    session.analyze_show_largest(false);
    assert!(session.analyze_go_up());
    assert_eq!(session.shell().focused_row(Mode::Analyze), Some("1"));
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
