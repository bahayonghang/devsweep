use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

pub mod downloads;
mod global;
mod project;
mod ranking;

pub use global::GlobalProviderScanner;
pub use project::ProjectScanner;
pub(crate) use project::{analyze_cargo_target, project_clean_rule_at};

pub(crate) use global::{provider_footprints, resolve_executable};
#[cfg(test)]
use ranking::FRESHNESS_GUARD_RULE_ID;

use crate::model::{
    CleanTarget, CleanupPlan, ScanHealth, ScanPreviewSnapshot, ScanReport, TargetId,
};
use crate::plan::untrusted_plan_from_scan;
use crate::process::{CancelObserver, FlagCancelObserver};

use project::rescan_target_size;
use ranking::{DEFAULT_FRESHNESS_FLOOR, rank_cleanup_plan_at, reposition_target};

#[derive(Debug, Clone, PartialEq, Eq)]
/// Project scan plan and associated health observations.
pub struct ProjectScanOutcome {
    /// Unranked project cleanup targets.
    pub plan: CleanupPlan,
    /// Project discovery and sizing health.
    pub health: ScanHealth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScanPipelineOutcome {
    plan: CleanupPlan,
    health: ScanHealth,
    canceled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Explicit terminal result for callers that must not promote canceled work.
pub enum ScanReportRunOutcome {
    /// Every requested scan phase reached its terminal boundary.
    Completed(ScanReport),
    /// Cooperative cancellation stopped the scan before completion.
    Canceled,
}

/// Injectable project-target scanner used by [`Sweeper`].
pub trait ProjectScan {
    /// Scans project roots while observing cooperative cancellation.
    fn scan_roots_with_cancel(
        &self,
        roots: &[PathBuf],
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<CleanupPlan>;

    /// Scans project roots and returns structured health observations.
    fn scan_roots_with_health(
        &self,
        roots: &[PathBuf],
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<ProjectScanOutcome> {
        Ok(ProjectScanOutcome {
            plan: self.scan_roots_with_cancel(roots, cancel)?,
            health: ScanHealth::complete(),
        })
    }

    /// Scans project roots and reports each fully constructed target as it is
    /// discovered. The default preserves compatibility for injected scanners.
    fn scan_roots_with_health_and_progress(
        &self,
        roots: &[PathBuf],
        cancel: Option<&Arc<FlagCancelObserver>>,
        on_target: &mut dyn FnMut(CleanTarget),
    ) -> Result<ProjectScanOutcome> {
        let outcome = self.scan_roots_with_health(roots, cancel)?;
        for target in outcome.plan.targets.iter().cloned() {
            on_target(target);
        }
        Ok(outcome)
    }
}

/// Injectable global-provider scanner used by [`Sweeper`].
pub trait GlobalScan {
    /// Scans global providers while observing cooperative cancellation.
    fn scan_with_cancel(&self, cancel: Option<&Arc<FlagCancelObserver>>) -> CleanupPlan;

    /// Returns provider coverage and failures alongside observations.
    fn scan_with_health_and_progress(
        &self,
        cancel: Option<&Arc<FlagCancelObserver>>,
        on_target: &mut dyn FnMut(CleanTarget),
    ) -> ProjectScanOutcome {
        ProjectScanOutcome {
            plan: self.scan_with_progress(cancel, on_target),
            health: ScanHealth::complete(),
        }
    }

    /// Scans global providers while reporting fully constructed targets.
    fn scan_with_progress(
        &self,
        cancel: Option<&Arc<FlagCancelObserver>>,
        on_target: &mut dyn FnMut(CleanTarget),
    ) -> CleanupPlan {
        let plan = self.scan_with_cancel(cancel);
        for target in plan.targets.iter().cloned() {
            on_target(target);
        }
        plan
    }
}

impl ProjectScan for ProjectScanner {
    fn scan_roots_with_cancel(
        &self,
        roots: &[PathBuf],
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<CleanupPlan> {
        Ok(ProjectScanner::scan_roots_with_diagnostics_and_cancel(self, roots, cancel)?.plan)
    }

    fn scan_roots_with_health(
        &self,
        roots: &[PathBuf],
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<ProjectScanOutcome> {
        let outcome = ProjectScanner::scan_roots_with_diagnostics_and_cancel(self, roots, cancel)?;

        Ok(ProjectScanOutcome {
            plan: outcome.plan,
            health: health_with_coverage(
                outcome.completeness,
                outcome.diagnostics,
                outcome.coverage,
            ),
        })
    }

    fn scan_roots_with_health_and_progress(
        &self,
        roots: &[PathBuf],
        cancel: Option<&Arc<FlagCancelObserver>>,
        on_target: &mut dyn FnMut(CleanTarget),
    ) -> Result<ProjectScanOutcome> {
        let outcome = ProjectScanner::scan_roots_with_diagnostics_and_cancel_and_progress(
            self, roots, cancel, on_target,
        )?;
        Ok(ProjectScanOutcome {
            plan: outcome.plan,
            health: health_with_coverage(
                outcome.completeness,
                outcome.diagnostics,
                outcome.coverage,
            ),
        })
    }
}

fn health_with_coverage(
    completeness: crate::model::ScanCompleteness,
    diagnostics: Vec<crate::model::ScanDiagnostic>,
    coverage: Vec<crate::model::ScanCoverage>,
) -> ScanHealth {
    let mut health = ScanHealth::new(completeness, diagnostics);
    for entry in coverage {
        health.record_coverage(entry);
    }
    health
}

impl GlobalScan for GlobalProviderScanner {
    fn scan_with_health_and_progress(
        &self,
        cancel: Option<&Arc<FlagCancelObserver>>,
        on_target: &mut dyn FnMut(CleanTarget),
    ) -> ProjectScanOutcome {
        GlobalProviderScanner::scan_with_health_and_progress(self, cancel, on_target)
    }
    fn scan_with_cancel(&self, cancel: Option<&Arc<FlagCancelObserver>>) -> CleanupPlan {
        GlobalProviderScanner::scan_with_cancel(self, cancel)
    }

    fn scan_with_progress(
        &self,
        cancel: Option<&Arc<FlagCancelObserver>>,
        on_target: &mut dyn FnMut(CleanTarget),
    ) -> CleanupPlan {
        GlobalProviderScanner::scan_with_cancel_and_progress(self, cancel, on_target)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Scope and roots for one scan request.
pub struct ScanOptions {
    /// Whether to discover project-level targets.
    pub include_projects: bool,
    /// Whether to discover global-provider targets.
    pub include_global: bool,
    /// Project roots to traverse.
    pub roots: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// Major phase of the scan pipeline.
pub enum ScanPhase {
    /// Project discovery and sizing phase.
    Projects,
    /// Global provider discovery phase.
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Cumulative progress snapshot emitted by the scan pipeline.
pub struct ScanProgress {
    /// Phase that emitted the update.
    pub phase: ScanPhase,
    /// Human-readable progress message.
    pub message: String,
    /// Cumulative, already-ranked partial plan for the phases finished so far.
    pub partial: Option<CleanupPlan>,
}

/// Projects an internal cumulative plan into a display-only preview.
///
/// Projection rejects malformed identities and duplicate target ids instead of
/// sending an ambiguous snapshot across an untrusted presentation boundary.
pub fn scan_preview_from_plan(plan: &CleanupPlan) -> Result<ScanPreviewSnapshot> {
    validate_scan_preview_plan(plan)?;
    Ok(ScanPreviewSnapshot::from_cleanup_plan(plan))
}

/// Validates every raw preview before an adapter may coalesce its projection.
/// This checks presentation identities without constructing a second target set.
pub fn validate_scan_preview_plan(plan: &CleanupPlan) -> Result<()> {
    validate_preview_target_ids(plan.targets.iter().map(|target| &target.id))
}

pub(super) fn validate_preview_target_ids<'a>(
    ids: impl IntoIterator<Item = &'a TargetId>,
) -> Result<()> {
    let ids = ids.into_iter();
    let mut seen = HashSet::with_capacity(ids.size_hint().0);
    for id in ids {
        if id.as_str().trim().is_empty() {
            bail!("scan preview target id must not be empty");
        }
        if !seen.insert(id) {
            bail!("duplicate scan preview target id {}", id.as_str());
        }
    }
    Ok(())
}

/// Controls observation work without changing discovery or the final report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScanProgressPolicy {
    /// Do not rank or clone intermediate plans for a terminal-only consumer.
    TerminalOnly,
    /// Publish the first target and at most once per 100 ms, plus phase boundaries.
    #[default]
    Interactive,
}

const SCAN_PUBLICATION_INTERVAL: Duration = Duration::from_millis(100);

struct ScanPublisher<'a> {
    policy: ScanProgressPolicy,
    observer: &'a mut dyn FnMut(ScanProgress),
    last_discovery: Option<Instant>,
}

impl ScanPublisher<'_> {
    fn enabled(&self) -> bool {
        self.policy == ScanProgressPolicy::Interactive
    }

    fn publish(&mut self, phase: ScanPhase, message: String, plan: Option<&CleanupPlan>) {
        if self.enabled() {
            (self.observer)(ScanProgress {
                phase,
                message,
                partial: plan.cloned(),
            });
        }
    }

    fn discovered(&mut self, phase: ScanPhase, plan: &CleanupPlan, now: Instant) {
        if !self.enabled()
            || self
                .last_discovery
                .is_some_and(|last| now.saturating_duration_since(last) < SCAN_PUBLICATION_INTERVAL)
        {
            return;
        }
        // The clone is deduped and ranked. The accumulator is not. The cooldown
        // starts when that snapshot finishes, so a slow canonicalize cannot
        // schedule another one on the next target.
        let mut snapshot = plan.clone();
        merge_and_rank_targets(&mut snapshot, [], SystemTime::now);
        let count = snapshot.targets.len();
        let message = match phase {
            ScanPhase::Projects => format!("Discovered {count} project {}", target_noun(count)),
            ScanPhase::Global => format!("Discovered {count} {} so far", target_noun(count)),
        };
        (self.observer)(ScanProgress {
            phase,
            message,
            partial: Some(snapshot),
        });
        self.last_discovery = Some(Instant::now());
    }
}

/// Orchestrates project and global scanning, merging, and ranking.
pub struct Sweeper<P = ProjectScanner, G = GlobalProviderScanner> {
    projects: P,
    global: G,
    progress_policy: ScanProgressPolicy,
    clock: fn() -> SystemTime,
    #[cfg(test)]
    review_probe: Option<Arc<dyn crate::filesystem::PathReparseProbe>>,
}

impl Default for Sweeper<ProjectScanner, GlobalProviderScanner> {
    fn default() -> Self {
        Self::new(ProjectScanner::new(), GlobalProviderScanner::new())
    }
}

impl<P, G> Sweeper<P, G> {
    /// Creates a sweeper from injectable project and global scanners.
    pub(crate) fn new(projects: P, global: G) -> Self {
        Self {
            projects,
            global,
            progress_policy: ScanProgressPolicy::Interactive,
            clock: SystemTime::now,
            #[cfg(test)]
            review_probe: None,
        }
    }

    /// Selects how much progress to materialize for this consumer.
    pub fn with_progress_policy(mut self, policy: ScanProgressPolicy) -> Self {
        self.progress_policy = policy;
        self
    }
}

impl<P: ProjectScan, G: GlobalScan> Sweeper<P, G> {
    /// Runs the scan pipeline and returns the merged plan. The returned plan is
    /// ranked with the freshness guard applied; callers must not rank again.
    #[cfg(test)]
    pub(crate) fn full_scan(
        &self,
        options: &ScanOptions,
        progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<CleanupPlan> {
        self.full_scan_with_cancel(options, progress, None)
    }

    #[cfg(test)]
    pub(crate) fn full_scan_with_cancel(
        &self,
        options: &ScanOptions,
        progress: &mut dyn FnMut(ScanProgress),
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<CleanupPlan> {
        Ok(self.full_scan_outcome(options, progress, cancel)?.plan)
    }

    /// Runs the pipeline and returns a non-authoritative report suitable for
    /// JSON export.
    pub fn full_scan_report(
        &self,
        options: &ScanOptions,
        progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<ScanReport> {
        self.full_scan_report_with_cancel(options, progress, None)
    }

    /// Runs the report pipeline while observing cooperative cancellation.
    pub fn full_scan_report_with_cancel(
        &self,
        options: &ScanOptions,
        progress: &mut dyn FnMut(ScanProgress),
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<ScanReport> {
        let outcome = self.full_scan_outcome(options, progress, cancel)?;
        let plan = untrusted_plan_from_scan(&outcome.plan)?;

        Ok(ScanReport::new(plan, outcome.health))
    }

    /// Runs the report pipeline and keeps cooperative cancellation distinct
    /// from a completed report with partial health.
    pub fn full_scan_report_run_with_cancel(
        &self,
        options: &ScanOptions,
        progress: &mut dyn FnMut(ScanProgress),
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<ScanReportRunOutcome> {
        let outcome = self.full_scan_outcome(options, progress, cancel)?;
        if outcome.canceled {
            return Ok(ScanReportRunOutcome::Canceled);
        }
        let plan = untrusted_plan_from_scan(&outcome.plan)?;
        Ok(ScanReportRunOutcome::Completed(ScanReport::new(
            plan,
            outcome.health,
        )))
    }

    /// Runs a normal scan, then re-estimates exactly one discovered target with
    /// the reviewed higher budget. The target ID must be present in this live
    /// scan; callers cannot provide an arbitrary path to the size walker.
    pub fn full_scan_report_rescanning_target(
        &self,
        options: &ScanOptions,
        target_id: &TargetId,
        progress: &mut dyn FnMut(ScanProgress),
    ) -> Result<ScanReport> {
        self.full_scan_report_rescanning_target_with_cancel(options, target_id, progress, None)
    }

    /// Re-estimates one discovered target. Cancellation in either discovery
    /// or review returns an error rather than a completed report.
    pub fn full_scan_report_rescanning_target_with_cancel(
        &self,
        options: &ScanOptions,
        target_id: &TargetId,
        progress: &mut dyn FnMut(ScanProgress),
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<ScanReport> {
        let mut outcome = self.full_scan_outcome(options, progress, cancel)?;
        if outcome.canceled || cancel.is_some_and(|flag| flag.is_cancel_requested()) {
            bail!("scan canceled before target size review");
        }
        let probe = &crate::filesystem::SystemPathReparseProbe;
        #[cfg(test)]
        let probe = self.review_probe.as_deref().unwrap_or(probe);
        let measured = rescan_target_size(&mut outcome.plan, target_id, cancel, probe);
        if cancel.is_some_and(|flag| flag.is_cancel_requested()) {
            bail!("target size review canceled");
        }
        reposition_target(&mut outcome.plan.targets, measured?, (self.clock)());
        let plan = untrusted_plan_from_scan(&outcome.plan)?;

        Ok(ScanReport::new(plan, outcome.health))
    }

    fn full_scan_outcome(
        &self,
        options: &ScanOptions,
        progress: &mut dyn FnMut(ScanProgress),
        cancel: Option<&Arc<FlagCancelObserver>>,
    ) -> Result<ScanPipelineOutcome> {
        let mut plan = CleanupPlan::empty();
        let mut health = ScanHealth::complete();
        let mut publisher = ScanPublisher {
            policy: self.progress_policy,
            observer: progress,
            last_discovery: None,
        };

        if options.include_projects {
            publisher.publish(
                ScanPhase::Projects,
                "Scanning current directory".into(),
                None,
            );
            let project_outcome = self.projects.scan_roots_with_health_and_progress(
                &options.roots,
                cancel,
                &mut |target| {
                    if publisher.enabled() {
                        plan.targets.push(target);
                        publisher.discovered(ScanPhase::Projects, &plan, Instant::now());
                    }
                },
            )?;
            let count = project_outcome.plan.targets.len();
            merge_and_rank_targets(&mut plan, project_outcome.plan.targets, self.clock);
            health.merge(project_outcome.health);
            publisher.publish(
                ScanPhase::Projects,
                format!("Project scan finished: {count} {}", target_noun(count)),
                Some(&plan),
            );
        }

        if cancel.is_some_and(|flag| flag.is_cancel_requested()) {
            health.mark_partial();
            let (phase, message) = if options.include_projects {
                (
                    ScanPhase::Projects,
                    "Project scan canceled at a safe boundary",
                )
            } else {
                (ScanPhase::Global, "Global scan canceled at a safe boundary")
            };
            publisher.publish(
                phase,
                message.into(),
                (!plan.targets.is_empty()).then_some(&plan),
            );
            return Ok(ScanPipelineOutcome {
                plan,
                health,
                canceled: true,
            });
        }

        if options.include_global {
            publisher.last_discovery = None;
            publisher.publish(ScanPhase::Global, "Scanning global providers".into(), None);
            publisher.publish(
                ScanPhase::Global,
                "Estimating global cache sizes".into(),
                None,
            );
            let global_outcome = self
                .global
                .scan_with_health_and_progress(cancel, &mut |target| {
                    if publisher.enabled() {
                        plan.targets.push(target);
                        publisher.discovered(ScanPhase::Global, &plan, Instant::now());
                    }
                });
            let count = global_outcome.plan.targets.len();
            merge_and_rank_targets(&mut plan, global_outcome.plan.targets, self.clock);
            health.merge(global_outcome.health);

            if cancel.is_some_and(|flag| flag.is_cancel_requested()) {
                health.mark_partial();
                publisher.publish(
                    ScanPhase::Global,
                    "Global scan canceled at a safe boundary".into(),
                    (!plan.targets.is_empty()).then_some(&plan),
                );
                return Ok(ScanPipelineOutcome {
                    plan,
                    health,
                    canceled: true,
                });
            }

            publisher.publish(
                ScanPhase::Global,
                format!("Global scan finished: {count} {}", target_noun(count)),
                Some(&plan),
            );
        }

        Ok(ScanPipelineOutcome {
            plan,
            health,
            canceled: false,
        })
    }
}

fn target_noun(count: usize) -> &'static str {
    if count == 1 { "target" } else { "targets" }
}

fn merge_and_rank_targets(
    plan: &mut CleanupPlan,
    targets: impl IntoIterator<Item = CleanTarget>,
    clock: fn() -> SystemTime,
) {
    let mut merged = std::mem::take(&mut plan.targets);
    merged.extend(targets);
    plan.targets = project::dedupe::dedupe_targets(merged);
    rank_cleanup_plan_at(plan, clock(), DEFAULT_FRESHNESS_FLOOR);
}

#[cfg(test)]
mod tests {
    mod reviewed;

    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::model::{
        CLEANUP_PLAN_VERSION, CleanAction, CleanTarget, Ecosystem, Evidence, RiskLevel,
        ScanCompleteness, ScanDiagnostic, ScanDiagnosticOutcome, ScanDiagnosticStage, Scope,
        TargetId, TargetKind,
    };

    #[test]
    fn scan_request_and_progress_types_round_trip_with_snake_case_json() {
        let options = ScanOptions {
            include_projects: true,
            include_global: false,
            roots: vec![PathBuf::from("C:/workspace/app")],
        };
        let progress = ScanProgress {
            phase: ScanPhase::Projects,
            message: "project scan complete".to_string(),
            partial: Some(plan_with(vec![target("cache", 42, None, true)])),
        };

        let options_json = serde_json::to_value(&options).expect("scan options serialize");
        let progress_json = serde_json::to_value(&progress).expect("scan progress serializes");

        assert_eq!(options_json["include_projects"], true);
        assert_eq!(progress_json["phase"], "projects");
        assert_eq!(
            progress_json["partial"]["targets"][0]["action"]["type"],
            "move_to_trash"
        );
        assert_eq!(
            serde_json::from_value::<ScanOptions>(options_json).expect("scan options deserialize"),
            options
        );
        assert_eq!(
            serde_json::from_value::<ScanProgress>(progress_json)
                .expect("scan progress deserializes"),
            progress
        );
    }

    #[test]
    fn full_scan_merges_and_ranks_once() {
        let sweeper = Sweeper::new(
            FakeProjects(vec![target("small", 100, None, false)]),
            FakeGlobal(vec![
                target("middle", 500, None, false),
                target("large", 900, None, false),
            ]),
        );

        let plan = sweeper
            .full_scan(&scan_all(), &mut |_| {})
            .expect("fake scan succeeds");

        assert_eq!(target_ids(&plan), ["large", "middle", "small"]);
    }

    #[test]
    fn terminal_policy_eliminates_snapshots_without_changing_final_plan_or_health() {
        let make_sweeper = || {
            Sweeper::new(
                FakeProjects(
                    (0..150)
                        .map(|i| target(&format!("project-{i}"), i, None, true))
                        .collect(),
                ),
                FakeGlobal(vec![target("global", 500, None, true)]),
            )
        };
        let mut interactive_events = 0;
        let interactive = make_sweeper()
            .full_scan_outcome(&scan_all(), &mut |_| interactive_events += 1, None)
            .unwrap();
        let mut terminal_events = 0;
        let terminal = make_sweeper()
            .with_progress_policy(ScanProgressPolicy::TerminalOnly)
            .full_scan_outcome(&scan_all(), &mut |_| terminal_events += 1, None)
            .unwrap();
        assert!(interactive_events >= 7);
        assert_eq!(terminal_events, 0);
        assert_eq!(terminal, interactive);
    }

    #[test]
    fn overlapping_root_aliases_preserve_ranked_report_and_preview_boundaries() {
        let fixture = crate::test_support::tempdir().unwrap();
        let app = fixture.path().join("app");
        let other = fixture.path().join("app-extra");
        for (root, data) in [(&app, "ab"), (&other, "payload")] {
            std::fs::create_dir_all(root.join("pkg/__pycache__")).unwrap();
            std::fs::write(root.join("pyproject.toml"), "[project]").unwrap();
            std::fs::write(root.join("pkg/__pycache__/entry"), data).unwrap();
        }
        let mut options = ScanOptions {
            roots: vec![
                app.join("pkg"),
                app.join("pkg/.."),
                other.clone(),
                app.clone(),
                app.clone(),
            ],
            include_projects: true,
            include_global: false,
        };
        let mut snapshots = Vec::new();
        let report = Sweeper::default()
            .full_scan_report(&options, &mut |event| {
                if let Some(plan) = event.partial {
                    snapshots.push(plan);
                }
            })
            .unwrap();
        options.roots.reverse();
        let terminal = Sweeper::default()
            .with_progress_policy(ScanProgressPolicy::TerminalOnly)
            .full_scan_report(&options, &mut |_| panic!("unexpected preview"))
            .unwrap();
        assert_eq!(terminal, report);
        assert_eq!(report.health.coverage.len(), 2);
        assert!(report.health.coverage.iter().all(|c| c.target_count == 1));
        assert_eq!(report.health.totals.verified_bytes, 9);
        assert_eq!(report.plan.targets.len(), 2);
        assert_eq!(snapshots.first().unwrap().targets.len(), 1);
        let last = snapshots.last().unwrap();
        assert_eq!(untrusted_plan_from_scan(last).unwrap(), report.plan);
        for (row, root) in report.plan.targets.iter().zip([other, app]) {
            let root = root.canonicalize().unwrap();
            let path = root.join("pkg").join("__pycache__");
            assert_eq!(
                row.id.as_str(),
                format!("{}:{}", row.rule_id, path.display())
            );
            assert_eq!(row.path.as_ref(), Some(&path));
            assert!(row.evidence.contains(&Evidence::MarkerFile {
                path: root.join("pyproject.toml"),
            }));
            assert!(!row.selected_by_default);
        }
    }

    #[test]
    fn discovery_publication_does_not_latch_freshness_before_final_ranking() {
        let now = SystemTime::now();
        let mut candidate = target("ages-during-scan", 100, Some(now), true);
        candidate.scope = Scope::Global;
        let mut interactive = CleanupPlan {
            version: CLEANUP_PLAN_VERSION,
            targets: vec![candidate],
        };
        let mut terminal = interactive.clone();
        let mut events = Vec::new();
        ScanPublisher {
            policy: ScanProgressPolicy::Interactive,
            observer: &mut |event| events.push(event),
            last_discovery: None,
        }
        .discovered(ScanPhase::Global, &interactive, Instant::now());
        assert!(!events[0].partial.as_ref().unwrap().targets[0].selected_by_default);

        // The two policies must rank the same original candidate at the final
        // boundary, even if it has crossed the freshness floor since discovery.
        let final_time = now + Duration::from_secs(8 * 86_400);
        for plan in [&mut interactive, &mut terminal] {
            ranking::rank_cleanup_plan_at(plan, final_time, ranking::DEFAULT_FRESHNESS_FLOOR);
        }
        assert!(terminal.targets[0].selected_by_default);
        assert_eq!(interactive, terminal);
    }

    #[test]
    fn publication_clock_bounds_materialization_and_keeps_pending_targets() {
        let mut events = Vec::new();
        let mut observer = |event| events.push(event);
        let mut publisher = ScanPublisher {
            policy: ScanProgressPolicy::Interactive,
            observer: &mut observer,
            last_discovery: None,
        };
        let now = Instant::now();
        let mut plan = CleanupPlan::empty();
        for i in 0..100 {
            plan.targets
                .push(target(&format!("target-{i}"), i, None, true));
            publisher.discovered(ScanPhase::Projects, &plan, now);
        }
        // The cooldown starts when the first snapshot finishes, on the real
        // clock. That start is no earlier than `now` and no later than
        // `finished`, so these two probes are deterministic.
        let finished = Instant::now();
        publisher.discovered(ScanPhase::Projects, &plan, now + Duration::from_millis(99));
        publisher.discovered(
            ScanPhase::Projects,
            &plan,
            finished + Duration::from_millis(100),
        );
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].partial.as_ref().unwrap().targets.len(), 1);
        assert_eq!(events[1].partial.as_ref().unwrap().targets.len(), 100);
        assert_eq!(target_ids(&plan)[0], "target-0");
        merge_and_rank_targets(&mut plan, [], SystemTime::now);
        assert_eq!(events[1].partial.as_ref().unwrap(), &plan);
        assert_eq!(target_ids(&plan)[0], "target-99");
    }

    #[test]
    fn full_scan_applies_freshness_guard_exactly_once() {
        let now = SystemTime::now();
        let sweeper = Sweeper::new(
            FakeProjects(vec![target(
                "fresh",
                100,
                Some(now - Duration::from_secs(86_400)),
                true,
            )]),
            FakeGlobal(vec![target("stale", 900, None, true)]),
        );

        let plan = sweeper
            .full_scan(&scan_all(), &mut |_| {})
            .expect("fake scan succeeds");

        let fresh = plan
            .targets
            .iter()
            .find(|target| target.id.as_str() == "fresh")
            .expect("fresh target kept");
        assert!(!fresh.selected_by_default);
        assert_eq!(
            fresh
                .evidence
                .iter()
                .filter(|evidence| matches!(
                    evidence,
                    Evidence::RuleMatched { rule_id } if rule_id == FRESHNESS_GUARD_RULE_ID
                ))
                .count(),
            1
        );
    }

    #[test]
    fn progress_events_follow_staged_sequence() {
        let sweeper = Sweeper::new(
            FakeProjects(vec![target("project", 100, None, false)]),
            FakeGlobal(vec![target("global-a", 500, None, false)]),
        );
        let mut events = Vec::new();

        let plan = sweeper
            .full_scan(&scan_all(), &mut |event| events.push(event))
            .expect("fake scan succeeds");

        let expected = [
            (ScanPhase::Projects, "Scanning current directory", false),
            (ScanPhase::Projects, "Discovered 1 project target", true),
            (ScanPhase::Projects, "Project scan finished: 1 target", true),
            (ScanPhase::Global, "Scanning global providers", false),
            (ScanPhase::Global, "Estimating global cache sizes", false),
            (ScanPhase::Global, "Discovered 2 targets so far", true),
            (ScanPhase::Global, "Global scan finished: 1 target", true),
        ];
        assert_eq!(events.len(), expected.len());
        for (event, (phase, message, has_partial)) in events.iter().zip(expected) {
            assert_eq!(event.phase, phase);
            assert_eq!(event.message, message);
            assert_eq!(event.partial.is_some(), has_partial);
        }
        assert_eq!(
            events.last().and_then(|event| event.partial.clone()),
            Some(plan)
        );
    }

    #[test]
    fn scan_options_skip_phases() {
        let projects_only = ScanOptions {
            include_projects: true,
            include_global: false,
            roots: vec![std::env::temp_dir().join("explicit-project")],
        };
        let mut events = Vec::new();
        let plan = sweeper_with_both_sides()
            .full_scan(&projects_only, &mut |event| events.push(event))
            .expect("fake scan succeeds");
        assert!(
            events
                .iter()
                .all(|event| event.phase == ScanPhase::Projects)
        );
        assert_eq!(target_ids(&plan), ["project"]);

        let global_only = ScanOptions {
            include_projects: false,
            include_global: true,
            roots: Vec::new(),
        };
        let mut events = Vec::new();
        let plan = sweeper_with_both_sides()
            .full_scan(&global_only, &mut |event| events.push(event))
            .expect("fake scan succeeds");
        assert!(events.iter().all(|event| event.phase == ScanPhase::Global));
        assert_eq!(target_ids(&plan), ["global"]);
    }

    #[test]
    fn empty_roots_are_valid_only_when_project_discovery_is_disabled() {
        let sweeper = Sweeper::new(ProjectScanner::new(), FakeGlobal(Vec::new()));
        let mut options = ScanOptions {
            include_projects: false,
            include_global: true,
            roots: Vec::new(),
        };
        assert!(sweeper.full_scan_report(&options, &mut |_| {}).is_ok());

        options.include_projects = true;
        options.include_global = false;
        let error = sweeper.full_scan_report(&options, &mut |_| {}).unwrap_err();
        assert!(error.to_string().contains("at least one explicit root"));
    }

    #[test]
    fn completed_report_preserves_global_defaults_and_clears_project_defaults() {
        let old = Some(SystemTime::now() - Duration::from_secs(10 * 86_400));
        let project = target("project", 200, old, true);
        let mut global = target("global", 100, old, true);
        global.scope = Scope::Global;
        let report = Sweeper::new(FakeProjects(vec![project]), FakeGlobal(vec![global]))
            .full_scan_report(&scan_all(), &mut |_| {})
            .expect("scopes merge into a compatible report");

        assert_eq!(report.version, crate::model::SCAN_REPORT_VERSION);
        assert_eq!(report.plan.version, CLEANUP_PLAN_VERSION);
        assert!(!report.plan.targets[0].selected_by_default);
        assert!(report.plan.targets[1].selected_by_default);
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<ScanReport>(&json).unwrap(), report);
    }

    #[test]
    fn partial_plans_are_cumulative_and_ranked() {
        let sweeper = sweeper_with_both_sides();
        let mut partials = Vec::new();

        sweeper
            .full_scan(&scan_all(), &mut |event| {
                if let Some(partial) = event.partial {
                    partials.push(partial);
                }
            })
            .expect("fake scan succeeds");

        assert_eq!(partials.len(), 4);
        assert_eq!(target_ids(&partials[0]), ["project"]);
        assert_eq!(target_ids(&partials[1]), ["project"]);
        assert_eq!(target_ids(&partials[2]), ["global", "project"]);
        assert_eq!(target_ids(&partials[3]), ["global", "project"]);
    }

    #[test]
    fn preview_projection_omits_cleanup_authority_and_rejects_duplicate_ids() {
        let mut command = target("command", 42, None, true);
        command.action = CleanAction::Command {
            program: "authority-fixture.exe".to_string(),
            args: vec!["--dangerous".to_string()],
            cwd: Some(PathBuf::from("C:/authority")),
            irreversible: true,
        };
        let preview = scan_preview_from_plan(&plan_with(vec![command.clone()]))
            .expect("typed target projects safely");
        let json = serde_json::to_string(&preview).expect("preview serializes");

        assert_eq!(preview.totals.target_count, 1);
        assert!(!json.contains("authority-fixture.exe"));
        assert!(!json.contains("--dangerous"));
        assert!(!json.contains("selected_by_default"));
        assert!(!json.contains("intent"));
        assert!(!json.contains("action"));
        assert!(!json.contains("version"));

        assert!(
            scan_preview_from_plan(&plan_with(vec![command.clone(), command])).is_err(),
            "duplicate ids fail closed"
        );
    }

    #[test]
    fn explicit_terminal_outcome_does_not_promote_canceled_work() {
        let cancel = Arc::new(FlagCancelObserver::new());
        cancel.request_cancel();
        let outcome = sweeper_with_both_sides()
            .full_scan_report_run_with_cancel(&scan_all(), &mut |_| {}, Some(&cancel))
            .expect("canceled scan returns a typed terminal outcome");

        assert_eq!(outcome, ScanReportRunOutcome::Canceled);
    }

    #[test]
    fn cancellation_requested_during_global_scan_is_not_promoted() {
        let cancel = Arc::new(FlagCancelObserver::new());
        let sweeper = Sweeper::new(FakeProjects(Vec::new()), CancelingGlobal);
        let mut events = Vec::new();
        let outcome = sweeper
            .full_scan_report_run_with_cancel(
                &ScanOptions {
                    include_projects: false,
                    include_global: true,
                    roots: Vec::new(),
                },
                &mut |event| events.push(event),
                Some(&cancel),
            )
            .expect("global cancellation returns a terminal outcome");

        assert_eq!(outcome, ScanReportRunOutcome::Canceled);
        assert!(events.last().is_some_and(|event| {
            event.phase == ScanPhase::Global
                && event.message == "Global scan canceled at a safe boundary"
        }));
    }

    #[test]
    fn full_scan_report_preserves_health_and_separates_size_totals() {
        let mut partial = target("partial", 40, None, false);
        partial.size_complete = false;
        let mut unknown = target("unknown", 0, None, false);
        unknown.size_complete = false;
        let sweeper = Sweeper::new(
            FakeProjectsWithOutcome(ProjectScanOutcome {
                plan: plan_with(vec![target("complete", 100, None, false), partial]),
                health: ScanHealth::new(
                    ScanCompleteness::Partial,
                    vec![ScanDiagnostic {
                        stage: ScanDiagnosticStage::Discovery,
                        path: PathBuf::from("C:/workspace/app/unreadable"),
                        outcome: ScanDiagnosticOutcome::Skipped,
                        detail: "failed to read directory".to_string(),
                        process: None,
                    }],
                ),
            }),
            FakeGlobal(vec![unknown]),
        );

        let report = sweeper
            .full_scan_report(&scan_all(), &mut |_| {})
            .expect("report scan succeeds");

        assert_eq!(report.health.completeness, ScanCompleteness::Partial);
        assert_eq!(report.health.diagnostics.len(), 1);
        assert_eq!(report.health.totals.verified_bytes, 100);
        assert_eq!(report.health.totals.partial_lower_bound_bytes, 40);
        assert_eq!(report.health.totals.unknown_target_count, 1);
        assert_eq!(
            target_ids_from_untrusted(&report.plan),
            ["complete", "partial", "unknown"]
        );
    }

    fn sweeper_with_both_sides() -> Sweeper<FakeProjects, FakeGlobal> {
        Sweeper::new(
            FakeProjects(vec![target("project", 100, None, false)]),
            FakeGlobal(vec![target("global", 900, None, false)]),
        )
    }

    fn scan_all() -> ScanOptions {
        ScanOptions {
            include_projects: true,
            include_global: true,
            roots: Vec::new(),
        }
    }

    struct FakeProjects(Vec<CleanTarget>);

    impl ProjectScan for FakeProjects {
        fn scan_roots_with_cancel(
            &self,
            _roots: &[PathBuf],
            _cancel: Option<&Arc<FlagCancelObserver>>,
        ) -> Result<CleanupPlan> {
            Ok(plan_with(self.0.clone()))
        }
    }

    struct FakeProjectsWithOutcome(ProjectScanOutcome);

    impl ProjectScan for FakeProjectsWithOutcome {
        fn scan_roots_with_cancel(
            &self,
            _roots: &[PathBuf],
            _cancel: Option<&Arc<FlagCancelObserver>>,
        ) -> Result<CleanupPlan> {
            Ok(self.0.plan.clone())
        }

        fn scan_roots_with_health(
            &self,
            _roots: &[PathBuf],
            _cancel: Option<&Arc<FlagCancelObserver>>,
        ) -> Result<ProjectScanOutcome> {
            Ok(self.0.clone())
        }
    }

    struct FakeGlobal(Vec<CleanTarget>);

    impl GlobalScan for FakeGlobal {
        fn scan_with_cancel(&self, _cancel: Option<&Arc<FlagCancelObserver>>) -> CleanupPlan {
            plan_with(self.0.clone())
        }
    }

    struct CancelingGlobal;

    impl GlobalScan for CancelingGlobal {
        fn scan_with_cancel(&self, cancel: Option<&Arc<FlagCancelObserver>>) -> CleanupPlan {
            if let Some(cancel) = cancel {
                cancel.request_cancel();
            }
            plan_with(vec![target("global-canceled", 1, None, false)])
        }
    }

    fn plan_with(targets: Vec<CleanTarget>) -> CleanupPlan {
        CleanupPlan {
            version: CLEANUP_PLAN_VERSION,
            targets,
        }
    }

    fn target(
        id: &str,
        estimated_bytes: u64,
        last_modified: Option<SystemTime>,
        selected_by_default: bool,
    ) -> CleanTarget {
        CleanTarget {
            id: TargetId::new(id),
            scope: Scope::Project {
                root: PathBuf::from("C:/workspace/app"),
            },
            ecosystem: Ecosystem::Generic,
            kind: TargetKind::ToolCache,
            path: Some(PathBuf::from(format!("C:/workspace/app/{id}"))),
            estimated_bytes,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified,
            risk: RiskLevel::Low,
            reversible: true,
            selected_by_default,
            evidence: vec![Evidence::RuleMatched {
                rule_id: "node.node_modules".to_string(),
            }],
            action: CleanAction::MoveToTrash {
                path: PathBuf::from(format!("C:/workspace/app/{id}")),
            },
        }
    }

    fn target_ids(plan: &CleanupPlan) -> Vec<&str> {
        plan.targets
            .iter()
            .map(|target| target.id.as_str())
            .collect()
    }

    fn target_ids_from_untrusted(plan: &crate::model::UntrustedPlan) -> Vec<&str> {
        plan.targets
            .iter()
            .map(|target| target.id.as_str())
            .collect()
    }
}
