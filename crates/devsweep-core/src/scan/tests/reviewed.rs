use std::{cell::Cell, fs, path::Path, sync::Mutex, time::UNIX_EPOCH};

use super::*;
use crate::filesystem::{PathReparseProbe, ReparseProbeResult};
use crate::model::{
    CleanupIntent, ScanCoverage, ScanCoverageScope, ScanCoverageStatus, ScanTotals, SizingWarning,
    SizingWarningKind,
};

fn stamp() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_600_000_000)
}

fn comparison_clock() -> SystemTime {
    stamp() + Duration::from_secs(8 * 86_400)
}

fn artifact(root: &Path, id: &str, bytes: u64) -> CleanTarget {
    let path = root.join(id);
    let file = fs::File::create(&path).unwrap();
    file.set_len(bytes).unwrap();
    file.set_modified(stamp()).unwrap();
    let mut candidate = target(id, bytes, Some(stamp()), true);
    candidate.scope = Scope::Project { root: root.into() };
    candidate.path = Some(path.clone());
    candidate.action = CleanAction::MoveToTrash { path };
    candidate
}

fn lower_bound(candidate: &mut CleanTarget, bytes: u64) {
    candidate.size_complete = false;
    candidate.estimated_bytes = bytes;
    candidate.selected_by_default = false;
    candidate.sizing_warnings.push(SizingWarning {
        kind: SizingWarningKind::EntryBudgetExhausted,
        detail: "ordinary budget exhausted".into(),
    });
}

struct Providers {
    calls: Cell<usize>,
    targets: Vec<CleanTarget>,
}

impl GlobalScan for Providers {
    fn scan_with_cancel(&self, _: Option<&Arc<FlagCancelObserver>>) -> CleanupPlan {
        self.calls.set(self.calls.get() + 1);
        plan_with(self.targets.clone())
    }

    fn scan_with_health_and_progress(
        &self,
        cancel: Option<&Arc<FlagCancelObserver>>,
        on_target: &mut dyn FnMut(CleanTarget),
    ) -> ProjectScanOutcome {
        let plan = self.scan_with_progress(cancel, on_target);
        let mut health = ScanHealth::complete();
        health.record_coverage(ScanCoverage {
            id: "fixture.provider".into(),
            scope: ScanCoverageScope::Provider,
            path: None,
            status: ScanCoverageStatus::Timeout,
            target_count: plan.targets.len(),
            detail: "provider timed out".into(),
        });
        ProjectScanOutcome { plan, health }
    }
}

#[test]
fn reviewed_scan_preserves_requested_roots_provider_failures_and_sibling_observations() {
    let dir = crate::test_support::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("zig-out/bin")).unwrap();
    fs::write(root.join("build.zig"), "// project").unwrap();
    fs::write(root.join("zig-out/bin/example"), "installed").unwrap();

    let mut partial = artifact(dir.path(), "partial", 99);
    lower_bound(&mut partial, 4);
    let mut unknown = artifact(dir.path(), "unknown", 77);
    lower_bound(&mut unknown, 0);
    let mut targets = vec![partial, unknown, artifact(dir.path(), "old", 5)];
    for row in &mut targets {
        row.scope = Scope::Global;
    }
    let mut sweeper = Sweeper::new(
        ProjectScanner::new(),
        Providers {
            calls: Cell::new(0),
            targets,
        },
    )
    .with_progress_policy(ScanProgressPolicy::TerminalOnly);
    sweeper.clock = comparison_clock;
    let probe = Arc::new(ReviewProbe::default());
    sweeper.review_probe = Some(probe.clone());
    let mut options = ScanOptions {
        include_projects: true,
        include_global: false,
        roots: vec![root.clone(), dir.path().join("missing")],
    };
    let project = sweeper.full_scan_report(&options, &mut |_| {}).unwrap();
    let id = &project.plan.targets[0].id;
    let project_review = sweeper
        .full_scan_report_rescanning_target(&options, id, &mut |_| {})
        .unwrap();
    assert_eq!(sweeper.global.calls.get(), 0);
    assert!(!project_review.health.is_complete());
    assert_eq!(project_review.health.coverage.len(), 2);
    assert_eq!(project_review.health.coverage, project.health.coverage);
    assert_eq!(
        project_review.health.diagnostics,
        project.health.diagnostics
    );
    assert!(project_review.health.coverage.iter().any(|unit| {
        unit.status == ScanCoverageStatus::Failed
            && unit
                .path
                .as_deref()
                .is_some_and(|path| path.ends_with("missing"))
    }));

    options.include_global = true;
    let original = sweeper.full_scan_report(&options, &mut |_| {}).unwrap();
    let reviewed = sweeper
        .full_scan_report_rescanning_target(&options, id, &mut |_| {})
        .unwrap();
    assert_eq!(sweeper.global.calls.get(), 2);
    assert!(!reviewed.health.is_complete());
    assert_eq!(reviewed.health.coverage.len(), 3);
    assert_eq!(reviewed.health.coverage, original.health.coverage);
    assert_eq!(reviewed.health.diagnostics, original.health.diagnostics);
    assert_eq!(
        reviewed.health.totals,
        ScanTotals {
            verified_bytes: 14,
            partial_lower_bound_bytes: 4,
            unknown_target_count: 1,
        }
    );
    assert_eq!(reviewed.plan.targets.len(), 4);
    for row in &reviewed.plan.targets {
        let prior = original
            .plan
            .targets
            .iter()
            .find(|t| t.id == row.id)
            .unwrap();
        if &row.id == id {
            assert!(matches!(row.intent, CleanupIntent::InspectOnly { .. }));
            assert!(!row.selected_by_default);
            assert!(row.sizing_warnings.iter().any(|warning| {
                warning.kind == SizingWarningKind::PathUnresolved
                    && warning.detail.contains("cleanup unavailable")
            }));
        } else {
            assert_eq!(row, prior);
            assert_eq!(row.selected_by_default, row.id.as_str() == "old");
        }
    }
    let paths = probe.paths.lock().unwrap();
    let reviewed_root = root.join("zig-out").canonicalize().unwrap();
    assert!(paths.iter().all(|path| path.starts_with(&reviewed_root)));
    assert_eq!(
        paths.iter().filter(|p| p.ends_with("bin/example")).count(),
        2
    );
    println!(
        "coverage: {:?}; provider calls: {}; review paths: {paths:?}",
        reviewed.health.coverage,
        sweeper.global.calls.get()
    );
}

#[test]
fn unknown_or_pathless_id_cannot_start_an_arbitrary_walk() {
    let dir = crate::test_support::tempdir().unwrap();
    let mut row = target("pathless", 0, None, false);
    row.path = None;
    row.action = CleanAction::NoopInspectOnly;
    let sweeper = Sweeper::new(FakeProjects(vec![row]), FakeGlobal(vec![]));
    for (id, reason) in [
        (dir.path().to_str().unwrap(), "not found"),
        ("pathless", "no path"),
    ] {
        let error = sweeper
            .full_scan_report_rescanning_target(&scan_all(), &TargetId::new(id), &mut |_| {})
            .expect_err("only a path-backed target in the live scan can be measured");
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[derive(Default)]
struct ReviewProbe {
    paths: Mutex<Vec<PathBuf>>,
    cancel: Option<Arc<FlagCancelObserver>>,
    failure: Option<ReparseProbeResult>,
}

impl PathReparseProbe for ReviewProbe {
    fn probe(&self, path: &Path) -> ReparseProbeResult {
        self.paths.lock().unwrap().push(path.to_path_buf());
        if path.ends_with("stop")
            && let Some(cancel) = &self.cancel
        {
            cancel.request_cancel();
        }
        self.failure
            .clone()
            .unwrap_or(ReparseProbeResult::NotReparsePoint)
    }
}

#[test]
fn denied_or_unsafe_review_path_refuses_the_report() {
    let dir = crate::test_support::tempdir().unwrap();
    for failure in [
        ReparseProbeResult::Error {
            detail: "permission denied".into(),
        },
        ReparseProbeResult::ReparsePoint { tag: 0x9000_001a },
    ] {
        let row = artifact(dir.path(), "review", 12);
        let mut sweeper = Sweeper::new(FakeProjects(vec![row]), FakeGlobal(vec![]));
        let probe = Arc::new(ReviewProbe {
            failure: Some(failure),
            ..Default::default()
        });
        sweeper.review_probe = Some(probe.clone());
        let error = sweeper
            .full_scan_report_rescanning_target(&scan_all(), &TargetId::new("review"), &mut |_| {})
            .expect_err("an unverifiable path must not become a measured target");
        assert!(error.to_string().contains("unsafe"), "{error}");
        assert_eq!(*probe.paths.lock().unwrap(), [dir.path().join("review")]);
    }
}

#[test]
fn cancellation_during_review_stops_before_the_next_child_and_rejects_completion() {
    let dir = crate::test_support::tempdir().unwrap();
    let root = dir.path().join("review");
    fs::create_dir_all(root.join("stop")).unwrap();
    fs::write(root.join("stop/unreached"), "unmeasured").unwrap();
    let mut row = target("review", 1, Some(stamp()), false);
    row.path = Some(root);
    row.scope = Scope::Project {
        root: dir.path().into(),
    };
    row.action = CleanAction::NoopInspectOnly;
    let mut sweeper = Sweeper::new(FakeProjects(vec![row]), FakeGlobal(vec![]));
    let cancel = Arc::new(FlagCancelObserver::new());
    let probe = Arc::new(ReviewProbe {
        cancel: Some(cancel.clone()),
        ..Default::default()
    });
    sweeper.review_probe = Some(probe.clone());
    let result = sweeper.full_scan_report_rescanning_target_with_cancel(
        &scan_all(),
        &TargetId::new("review"),
        &mut |_| {},
        Some(&cancel),
    );
    assert!(cancel.is_cancel_requested());
    let paths = probe.paths.lock().unwrap();
    assert!(paths.iter().any(|path| path.ends_with("stop")));
    assert!(!paths.iter().any(|path| path.ends_with("unreached")));
    let error = result.expect_err("a canceled measurement must not return a completed report");
    assert!(error.to_string().contains("canceled"), "{error}");
}

#[test]
fn cancellation_after_a_discovery_precedes_even_the_review_path_check() {
    let mut row = target("found", 2, Some(stamp()), false);
    row.path = None;
    row.action = CleanAction::NoopInspectOnly;
    let sweeper = Sweeper::new(FakeProjects(vec![row]), FakeGlobal(vec![]));
    let cancel = Arc::new(FlagCancelObserver::new());
    let result = sweeper.full_scan_report_rescanning_target_with_cancel(
        &scan_all(),
        &TargetId::new("found"),
        &mut |event| {
            if event.partial.is_some() {
                cancel.request_cancel();
            }
        },
        Some(&cancel),
    );
    assert!(cancel.is_cancel_requested());
    let error = result.expect_err("canceled discovery must not produce a reviewed report");
    assert!(error.to_string().contains("canceled"), "{error}");
}

#[test]
fn reviewed_report_moves_only_the_resized_target_and_replaces_its_lower_bound() {
    let dir = crate::test_support::tempdir().unwrap();
    let root = dir.path();
    for (before, after, order) in [
        (1, 30, ["b", "a", "c"]),
        (30, 1, ["a", "c", "b"]),
        (1, 10, ["a", "b", "c"]),
        (30, 0, ["a", "c", "b"]),
    ] {
        let mut reviewed = artifact(root, "b", after);
        if before < after {
            lower_bound(&mut reviewed, before);
        } else {
            reviewed.estimated_bytes = before;
        }
        let mut sweeper = Sweeper::new(
            FakeProjects(vec![
                artifact(root, "a", 10),
                reviewed,
                artifact(root, "c", 10),
            ]),
            FakeGlobal(vec![]),
        )
        .with_progress_policy(ScanProgressPolicy::TerminalOnly);
        sweeper.clock = comparison_clock;
        let options = ScanOptions {
            include_projects: true,
            include_global: false,
            roots: vec![root.into()],
        };
        let original = sweeper.full_scan_report(&options, &mut |_| {}).unwrap();
        let report = sweeper
            .full_scan_report_rescanning_target(&options, &TargetId::new("b"), &mut |_| {})
            .unwrap();
        assert_eq!(target_ids_from_untrusted(&report.plan), order);
        assert!(report.health.is_complete());
        assert_eq!(
            report.health.totals,
            ScanTotals {
                verified_bytes: 20 + after,
                partial_lower_bound_bytes: 0,
                unknown_target_count: 0,
            }
        );
        for row in &report.plan.targets {
            assert!(!row.selected_by_default);
            let prior = original
                .plan
                .targets
                .iter()
                .find(|t| t.id == row.id)
                .unwrap();
            if row.id.as_str() == "b" {
                assert_eq!(prior.estimated_bytes, before);
                assert_eq!(row.estimated_bytes, after);
                assert!(row.size_complete && row.sizing_warnings.is_empty());
                assert_eq!(row.evidence, prior.evidence);
            } else {
                assert_eq!(row, prior);
            }
        }
    }
}
