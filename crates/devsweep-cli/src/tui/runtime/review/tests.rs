use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

fn run(host: &mut ReviewHost, job: JobId, request: ReviewRequest) -> Result<ReviewOutput> {
    host.run(
        job,
        request,
        Locale::En,
        Arc::new(FlagCancelObserver::new()),
    )
}
fn confirm(host: &mut ReviewHost, id: JobId, digest: String) -> Result<ReviewOutput> {
    run(
        host,
        id + 1,
        ReviewRequest::Confirm {
            preview_id: id,
            digest,
        },
    )
}
struct ProcessFixture(Arc<AtomicU64>);
impl status::ProcessProbe for ProcessFixture {
    fn lookup(
        &self,
        pid: u32,
    ) -> Result<Option<status::ObservedProcess>, status::ProcessActionError> {
        Ok(Some(status::ObservedProcess {
            pid,
            creation_time_filetime: self.0.load(Ordering::SeqCst),
            name: "fixture.exe".into(),
        }))
    }
}
struct Killer(Arc<Mutex<Vec<(u32, u64)>>>);
impl status::ProcessKiller for Killer {
    fn terminate(&mut self, pid: u32, time: u64) -> Result<(), status::ProcessActionError> {
        self.0.lock().unwrap().push((pid, time));
        Ok(())
    }
}

#[test]
fn review_process_refuses_pid_reuse_and_dispatches_only_the_confirmed_identity() {
    let time = Arc::new(AtomicU64::new(100));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut host = ReviewHost {
        probe: Box::new(ProcessFixture(time.clone())),
        killer: Box::new(Killer(calls.clone())),
        audit: Box::new(status::RecordingProcessActionAudit::default()),
        ..Default::default()
    };
    let request = ReviewRequest::Process(12345, "fixture.exe".into());
    let first = run(&mut host, 1, request.clone()).unwrap();
    assert!(first.lines[0].contains("FILETIME 100"));
    assert!(calls.lock().unwrap().is_empty());
    time.store(200, Ordering::SeqCst);
    assert!(confirm(&mut host, 1, first.digest.unwrap()).is_err());
    assert!(calls.lock().unwrap().is_empty());
    let next = run(&mut host, 3, request).unwrap();
    let result = confirm(&mut host, 3, next.digest.unwrap()).unwrap();
    assert!(result.lines[0].contains("terminated"));
    assert_eq!(*calls.lock().unwrap(), vec![(12345, 200)]);
}

#[test]
fn review_lease_requires_the_live_digest_and_is_released_on_status_exit_and_teardown() {
    let (backend, calls) = status::RecordingBackend::pair();
    let service =
        status::KeepAwakeService::new(Arc::new(status::SystemClock), Box::new(backend), true);
    let mut host = ReviewHost {
        awake_service: Some(service),
        ..Default::default()
    };
    let preview = run(&mut host, 10, ReviewRequest::Awake).unwrap();
    assert!(calls.lock().unwrap().is_empty());
    assert!(confirm(&mut host, 10, "sha256:wrong".into()).is_err());
    assert!(calls.lock().unwrap().is_empty());
    assert!(preview.digest.is_some());
    for shutdown in ["stop", "switch", "drop"] {
        let (backend, calls) = status::RecordingBackend::pair();
        let mut host = ReviewHost {
            awake_service: Some(status::KeepAwakeService::new(
                Arc::new(status::SystemClock),
                Box::new(backend),
                true,
            )),
            ..Default::default()
        };
        let live = run(&mut host, 11, ReviewRequest::Awake).unwrap();
        confirm(&mut host, 11, live.digest.unwrap()).unwrap();
        match shutdown {
            "stop" => {
                let stop = run(&mut host, 13, ReviewRequest::Awake).unwrap();
                assert!(stop.lines.iter().any(|l| l.contains("Stop")));
                confirm(&mut host, 13, stop.digest.unwrap()).unwrap();
            }
            "switch" => host.release().unwrap(),
            _ => drop(host),
        }
        assert!(matches!(
            calls.lock().unwrap().as_slice(),
            [
                status::BackendCall::Acquire(_),
                status::BackendCall::Release(_)
            ]
        ));
    }
}

#[test]
fn review_batch_refuses_stale_digest_and_reports_each_recorded_item() {
    let tmp = tempfile::tempdir().unwrap();
    let audit = tmp.path().join("optimize.jsonl");
    let mut host = ReviewHost {
        maintenance: optimize::MaintenanceExecutor::isolated_batch_fixture(&audit),
        ..Default::default()
    };
    let req = ReviewRequest::Batch(vec!["dns.flush".into(), "maintenance.clock_probe".into()]);
    let first = run(&mut host, 20, req.clone()).unwrap();
    assert_eq!(first.lines.len(), 2);
    assert!(confirm(&mut host, 20, "sha256:stale".into()).is_err());
    assert!(
        !std::fs::read_to_string(&audit)
            .unwrap_or_default()
            .contains("\"started\"")
    );
    let fresh = run(&mut host, 22, req).unwrap();
    let result = confirm(&mut host, 22, fresh.digest.unwrap()).unwrap();
    assert_eq!(result.lines.len(), 2);
    assert!(
        result.lines[0].contains("dns.flush")
            && result.lines[1].contains("maintenance.clock_probe")
    );
    assert!(audit.exists());
}

#[test]
fn review_queries_return_ranked_files_and_qualified_totals_without_authority() {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/analyze/cli-parity.json"
    ))
    .unwrap();
    let snap: analysis::AnalyzeSnapshotV1 = serde_json::from_value(data["data"].clone()).unwrap();
    let expected = analysis::largest_analyze_files(&snap, 0, 100).unwrap();
    let mut host = ReviewHost {
        totals: || {
            Ok(history::HistoryTotalsV1 {
                clean: history::CleanMovedTotalsV1 {
                    known_bytes: 19,
                    unknown_records: 1,
                    lower_bound: true,
                },
                software: history::SuccessTotalV1 {
                    succeeded: 2,
                    lower_bound: false,
                },
                optimize: history::SuccessTotalV1 {
                    succeeded: 3,
                    lower_bound: true,
                },
            })
        },
        ..Default::default()
    };
    let files = run(&mut host, 30, ReviewRequest::Largest(Box::new(snap))).unwrap();
    assert!(files.digest.is_none());
    assert!(files.lines[1].contains(&expected.files[0].path));
    let totals = run(&mut host, 31, ReviewRequest::Totals).unwrap();
    assert_eq!(
        totals.lines,
        [
            "Clean moved  ≥19 B",
            "Software uninstalled  2",
            "Optimize succeeded  ≥3"
        ]
    );
    assert!(totals.digest.is_none() && host.prepared.is_none());
}

#[cfg(windows)]
#[test]
fn review_analyze_trash_rechecks_saved_plan_and_reveal_calls_only_the_selected_node() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("document.txt");
    std::fs::write(&file, "sample").unwrap();
    let analysis::AnalyzeRunOutcome::Completed { snapshot } =
        analysis::analyze_path(dir.path(), None, None).unwrap()
    else {
        panic!("snapshot")
    };
    let id = snapshot
        .nodes
        .iter()
        .find(|n| n.name == "document.txt")
        .unwrap()
        .id;
    let mut host = ReviewHost {
        reveal: |snap, id| {
            assert!(
                snap.nodes
                    .iter()
                    .any(|n| n.id == id && n.name == "document.txt")
            );
            Ok(())
        },
        ..Default::default()
    };
    let reveal = run(
        &mut host,
        40,
        ReviewRequest::Reveal(Box::new(snapshot.clone()), id),
    )
    .unwrap();
    assert!(reveal.digest.is_none() && reveal.lines[0].contains("Explorer"));
    let req = ReviewRequest::Trash(Box::new(snapshot), vec![0, id]);
    let preview = run(&mut host, 41, req).unwrap();
    assert!(preview.lines.iter().any(|s| s.contains("analysis_root")));
    assert!(preview.lines.iter().any(|s| s.contains("document.txt")));
    std::fs::write(&file, "replacement content").unwrap();
    assert!(confirm(&mut host, 41, preview.digest.unwrap()).is_err());
    assert_eq!(
        std::fs::read_to_string(file).unwrap(),
        "replacement content"
    );
}

#[cfg(windows)]
#[test]
fn analyze_review_mixed_clean_managed_selection_uses_the_shared_plan() {
    use crate::tui::{
        app::{App, Effect},
        shell::ModeId,
        test_support::key,
    };
    use crossterm::event::KeyCode;
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join("node_modules/pkg")).unwrap();
    std::fs::write(project.join("package.json"), "{}").unwrap();
    std::fs::create_dir_all(dir.path().join("plain/node_modules")).unwrap();
    let analysis::AnalyzeRunOutcome::Completed { snapshot } =
        analysis::analyze_path(dir.path(), None, None).unwrap()
    else {
        panic!("snapshot")
    };
    let mut app = App::with_plan(crate::model::CleanupPlan::empty());
    app.shell.activate(ModeId::Analyze);
    app.analyze.snapshot = Some(snapshot);
    app.update(key(KeyCode::F(2)));
    let mut ids = Vec::new();
    for (folder, name) in [
        ("project", "node_modules"),
        ("", "project"),
        ("plain", "node_modules"),
    ] {
        app.analyze.current_node_id = if folder.is_empty() {
            0
        } else {
            app.analyze
                .snapshot
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|n| n.name == folder)
                .unwrap()
                .id
        };
        app.analyze.cursor = app
            .analyze
            .page_rows()
            .iter()
            .position(|n| n.name == name)
            .unwrap();
        ids.push(app.analyze.focused_node().unwrap().id);
        assert!(app.update(key(KeyCode::Char(' '))).is_empty());
    }
    let effects = app.update(key(KeyCode::Char('p')));
    let [
        Effect::Review {
            request, job_id, ..
        },
    ] = effects.as_slice()
    else {
        panic!("shared plan")
    };
    let mut host = ReviewHost::default();
    let preview = run(&mut host, *job_id, request.clone()).unwrap();
    assert!(preview.digest.is_some());
    assert_eq!(
        preview
            .lines
            .iter()
            .filter(|row| row.starts_with("Recycle #"))
            .count(),
        1
    );
    for id in &ids[..2] {
        assert!(
            preview
                .lines
                .iter()
                .any(|row| row.contains(&format!("Refused #{id} "))
                    && row.contains("clean_managed")
                    && row.contains("node.node_modules")
                    && row.contains("review in Clean"))
        );
    }
    assert!(
        preview
            .lines
            .iter()
            .any(|row| row.contains(&format!("Recycle #{} ", ids[2])))
    );
    app.update(crate::tui::app::UiEvent::Worker(
        crate::tui::app::WorkerEvent::ReviewFinished {
            job_id: *job_id,
            output: Ok(preview),
        },
    ));
    app.selected_ids
        .insert(crate::model::TargetId::new("previous-clean-session"));
    let handoff = app.update(key(KeyCode::Char('c')));
    assert!(matches!(
        handoff.as_slice(),
        [Effect::ReleaseReview, Effect::StartScan { .. }]
    ));
    assert_eq!(app.shell.active, ModeId::Clean);
    assert!(app.selected_ids.is_empty() && app.analyze.snapshot.is_none());
    assert!(!app.review.open && app.review.nodes.is_empty() && app.review.preview_id.is_none());
}
