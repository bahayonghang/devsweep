//! Read-only summaries of completed Scan Reports.

use std::fmt::Write;

use devsweep_core::{
    filesystem::project_root_key,
    model::{
        CleanupIntent, Evidence, ScanCompleteness, ScanCoverage, ScanCoverageStatus,
        ScanDiagnostic, ScanReport, ScanTotals, Scope, SizingWarningKind, UntrustedTarget,
    },
};
use serde_json::{Value, json};

use super::{
    ApplicationError, CleanScope, Cli, ExitClass, ResultFormat, human_message, presentation,
};
use crate::application::cli::CleanReviewCommand;
use crate::i18n::{CatalogueError, Locale, format_binary_bytes, sanitize_terminal_data};

#[derive(Clone, Copy, Default, serde::Serialize)]
struct Summary {
    count: usize,
    recycle: usize,
    command: usize,
    inspect_only: usize,
    totals: ScanTotals,
}

impl Summary {
    fn record(&mut self, target: &UntrustedTarget) {
        self.count_action(&target.intent);
        self.totals
            .record_size(target.estimated_bytes, target.size_complete);
    }

    fn count_action(&mut self, intent: &CleanupIntent) {
        self.count += 1;
        match intent {
            CleanupIntent::TrashProjectArtifact { .. } => self.recycle += 1,
            CleanupIntent::RunBuiltInAction { .. } => self.command += 1,
            CleanupIntent::InspectOnly { .. } => self.inspect_only += 1,
        }
    }

    fn append(&self, text: &mut String, locale: Locale) -> Result<(), CatalogueError> {
        let counts = presentation::render(
            locale,
            "clean.v1.summary.counts",
            &[
                ("count", &self.count.to_string()),
                ("recycle", &self.recycle.to_string()),
                ("command", &self.command.to_string()),
                ("inspect", &self.inspect_only.to_string()),
            ],
            None,
        )?;
        let sizes = presentation::render(
            locale,
            "clean.v1.summary.sizes",
            &[
                ("verified", &format_binary_bytes(self.totals.verified_bytes)),
                (
                    "partial",
                    &format_binary_bytes(self.totals.partial_lower_bound_bytes),
                ),
                ("unknown", &self.totals.unknown_target_count.to_string()),
            ],
            None,
        )?;
        write!(text, "\n{counts}\n{sizes}").unwrap();
        Ok(())
    }
}

struct Page<'a> {
    report: Summary,
    matched: Summary,
    rows: Vec<&'a UntrustedTarget>,
}

impl<'a> Page<'a> {
    fn select(
        report: &'a ScanReport,
        command: &CleanReviewCommand,
    ) -> Result<Self, ApplicationError> {
        let mut all = Summary::default();
        let mut matched = Summary::default();
        let mut rows = Vec::new();
        for target in &report.plan.targets {
            all.record(target);
            let position = if let Some(filter) = &command.project {
                let Scope::Project { root } = &target.scope else {
                    continue;
                };
                let owner = project_root_key(root).map_err(|error| {
                    ApplicationError::failed("invalid_observation", error.to_string())
                })?;
                if owner != *filter {
                    continue;
                }
                matched.record(target);
                matched.count
            } else {
                all.count
            };
            // Compare the one-based position directly to avoid offset + limit overflow.
            if position as u64 > command.offset && rows.len() < command.limit as usize {
                rows.push(target);
            }
        }
        if command.project.is_none() {
            matched = all;
        }
        Ok(Self {
            report: all,
            matched,
            rows,
        })
    }

    fn json<'r>(&self, report: &'r ScanReport, command: &CleanReviewCommand) -> ReviewPage<'r> {
        let health = &report.health;
        ReviewPage {
            matched: self.matched,
            offset: command.offset,
            limit: command.limit,
            returned: self.rows.len(),
            report: ReportSummary {
                totals: self.report,
                completeness: &health.completeness,
                coverage: (!health.coverage.is_empty()).then_some(&health.coverage),
                diagnostics: &health.diagnostics,
            },
            rows: self.rows.iter().map(|target| row_json(target)).collect(),
        }
    }
}

#[derive(serde::Serialize)]
struct ReviewPage<'a> {
    matched: Summary,
    offset: u64,
    limit: u32,
    returned: usize,
    report: ReportSummary<'a>,
    rows: Vec<Value>,
}

#[derive(serde::Serialize)]
struct ReportSummary<'a> {
    #[serde(flatten)]
    totals: Summary,
    completeness: &'a ScanCompleteness,
    coverage: Option<&'a [ScanCoverage]>,
    diagnostics: &'a [ScanDiagnostic],
}

fn row_json(target: &UntrustedTarget) -> Value {
    let action = match target.intent {
        CleanupIntent::TrashProjectArtifact { .. } => "recycle",
        CleanupIntent::RunBuiltInAction { .. } => "command",
        CleanupIntent::InspectOnly { .. } => "inspect_only",
    };
    let (bytes, confidence) = match (target.size_complete, target.estimated_bytes) {
        (true, n) => (Some(n), "verified"),
        (false, 0) => (None, "unknown"),
        (false, n) => (Some(n), "lower_bound"),
    };
    let mut row = json!({
        "id":target.id, "scope":target.scope, "path":target.path,
        "rule_id":target.rule_id, "risk":target.risk, "action":action,
        "estimated_bytes":bytes, "size_confidence":confidence,
        "sizing_warnings":target.sizing_warnings,
    });
    row["evidence"] = target
        .evidence
        .iter()
        .map(|fact| match fact {
            // Cache sources can also contain probe commands, including in older reports.
            Evidence::OfficialCommand { .. } => json!({"type":"official_command"}),
            Evidence::KnownCacheDir { path, .. } => json!({"type":"known_cache_dir","path":path}),
            Evidence::MarkerFile { .. }
            | Evidence::RuleMatched { .. }
            | Evidence::ProjectOccupancy { .. }
            | Evidence::UserConfigured => json!(fact),
        })
        .collect();
    row
}

pub(super) fn run(
    cli: &Cli,
    command: &CleanReviewCommand,
    locale: Locale,
) -> Result<(), ApplicationError> {
    let report = super::load_scan_report(&command.observation, locale)?;
    let page = Page::select(&report, command)?;
    let complete = report.health.is_complete();
    if cli.result_format() == ResultFormat::Human {
        let mut text = presentation::clean::scan_report(locale, &report).map_err(render_error)?;
        write!(text, "\n{}", human_message(locale, "clean.v1.review.whole")).unwrap();
        page.report
            .append(&mut text, locale)
            .map_err(render_error)?;
        append_coverage(&mut text, locale, &report);
        write!(
            text,
            "\n{}",
            human_message(locale, "clean.v1.review.matched")
        )
        .unwrap();
        if let Some(project) = &command.project {
            write!(text, ": {}", sanitize_terminal_data(project)).unwrap();
        }
        page.matched
            .append(&mut text, locale)
            .map_err(render_error)?;
        let heading = presentation::render(
            locale,
            "clean.v1.review.page",
            &[
                ("offset", &command.offset.to_string()),
                ("limit", &command.limit.to_string()),
                ("returned", &page.rows.len().to_string()),
            ],
            None,
        )
        .map_err(render_error)?;
        write!(text, "\n{heading}").unwrap();
        if !page.rows.is_empty() {
            write!(
                text,
                "\n{}",
                human_message(locale, "clean.v1.detail.columns")
            )
            .unwrap();
        }
        for row in page.rows {
            super::append_target(&mut text, locale, row);
            append_evidence(&mut text, locale, row);
        }
        super::write_human(cli, &text)?;
    } else {
        super::write_envelope(
            cli,
            "clean.review",
            if complete { "succeeded" } else { "partial" },
            page.json(&report, command),
        )?;
    }
    if !complete {
        return Err(ApplicationError::after_output(
            ExitClass::Partial,
            "partial_scan",
            human_message(locale, "clean.v1.scan.partial"),
        ));
    }
    Ok(())
}

fn append_evidence(text: &mut String, locale: Locale, target: &UntrustedTarget) {
    match &target.scope {
        Scope::Global => write!(
            text,
            "\n  {}",
            human_message(locale, "clean.v1.scope.global")
        ),
        Scope::Project { root } => write!(
            text,
            "\n  {}: {}",
            human_message(locale, "clean.v1.review.project"),
            sanitize_terminal_data(&root.to_string_lossy())
        ),
    }
    .unwrap();
    for fact in &target.evidence {
        match fact {
            Evidence::MarkerFile { path } => write!(
                text,
                "\n  {}: {}",
                human_message(locale, "clean.v1.review.marker"),
                sanitize_terminal_data(&path.to_string_lossy())
            ),
            Evidence::RuleMatched { rule_id } => write!(
                text,
                "\n  {}: {}",
                human_message(locale, "clean.v1.review.rule"),
                sanitize_terminal_data(rule_id)
            ),
            Evidence::KnownCacheDir { path, .. } => write!(
                text,
                "\n  {}: {}",
                human_message(locale, "clean.v1.review.cache"),
                sanitize_terminal_data(&path.to_string_lossy())
            ),
            Evidence::OfficialCommand { .. } => write!(
                text,
                "\n  {}",
                human_message(locale, "clean.v1.review.probe")
            ),
            Evidence::UserConfigured => write!(
                text,
                "\n  {}",
                human_message(locale, "clean.v1.review.configured")
            ),
            // The shared target line already explains the owner refusal.
            Evidence::ProjectOccupancy { .. } => continue,
        }
        .unwrap();
    }
    for warning in &target.sizing_warnings {
        let key = match warning.kind {
            SizingWarningKind::Canceled => "clean.v1.review.warning.canceled",
            SizingWarningKind::EntryBudgetExhausted => "clean.v1.review.warning.entry_limit",
            SizingWarningKind::MetadataUnavailable => "clean.v1.review.warning.metadata",
            SizingWarningKind::ReparseSafetyUnverified => "clean.v1.review.warning.reparse",
            SizingWarningKind::MaxDepthReached => "clean.v1.review.warning.depth_limit",
            SizingWarningKind::DirectoryReadFailed => "clean.v1.review.warning.directory",
            SizingWarningKind::DirectoryEntryReadFailed => "clean.v1.review.warning.entry",
            SizingWarningKind::PathUnresolved => "clean.v1.review.warning.path",
        };
        write!(
            text,
            "\n  {}{}",
            human_message(locale, key),
            sanitize_terminal_data(&warning.detail)
        )
        .unwrap();
    }
}

fn render_error(error: CatalogueError) -> ApplicationError {
    ApplicationError::failed("catalogue_render_failed", error.to_string())
}

pub(super) fn scan_summary(
    locale: Locale,
    scope: CleanScope,
    requested_roots: usize,
    report: &ScanReport,
) -> Result<String, ApplicationError> {
    let mut text = presentation::clean::scan_report(locale, report).map_err(render_error)?;
    let requested = match scope {
        CleanScope::Projects => "clean.v1.scope.projects",
        CleanScope::Global => "clean.v1.scope.global",
        CleanScope::All => "clean.v1.scope.all",
        CleanScope::Downloads => "clean.v1.scope.downloads",
    };
    write!(
        text,
        "\n{}{}",
        human_message(locale, "clean.v1.summary.requested"),
        human_message(locale, requested)
    )
    .unwrap();
    if matches!(scope, CleanScope::Projects | CleanScope::All) {
        write!(
            text,
            " | {}: {requested_roots}",
            human_message(locale, "clean.v1.summary.roots")
        )
        .unwrap();
    }
    if !report.health.coverage.is_empty() {
        let checked = report
            .health
            .coverage
            .iter()
            .filter(|entry| {
                matches!(
                    entry.status,
                    ScanCoverageStatus::Complete | ScanCoverageStatus::Empty
                )
            })
            .count();
        let other = report.health.coverage.len() - checked;
        write!(
            text,
            "\n{}: {checked} | {}: {other}",
            human_message(locale, "clean.v1.coverage.complete"),
            human_message(locale, "clean.v1.summary.other")
        )
        .unwrap();
    }
    let mut summary = Summary {
        totals: report.health.totals,
        ..Summary::default()
    };
    for target in &report.plan.targets {
        summary.count_action(&target.intent);
    }
    summary.append(&mut text, locale).map_err(render_error)?;
    let next = match summary.count {
        0 if report.health.is_complete() => "clean.v1.summary.empty",
        0 => "clean.v1.summary.partial_empty",
        n if n == summary.inspect_only => "clean.v1.summary.inspect",
        _ => "clean.v1.detail.next",
    };
    write!(text, "\n{}", human_message(locale, next)).unwrap();
    append_coverage(&mut text, locale, report);
    Ok(text)
}

fn append_coverage(text: &mut String, locale: Locale, report: &ScanReport) {
    if report.health.coverage.is_empty() {
        write!(
            text,
            "\n{}",
            human_message(locale, "clean.v1.detail.coverage_missing")
        )
        .unwrap();
    }
    for unit in &report.health.coverage {
        let status = serde_json::to_value(unit.status).unwrap();
        let detail =
            devsweep_core::rules::owner_coverage_detail(&unit.id, &unit.detail, locale.into())
                .unwrap_or(&unit.detail);
        write!(
            text,
            "\n{}: {} | {} | {}",
            human_message(locale, "clean.v1.detail.coverage"),
            sanitize_terminal_data(&unit.id),
            human_message(
                locale,
                &format!("clean.v1.coverage.{}", status.as_str().unwrap())
            ),
            sanitize_terminal_data(detail),
        )
        .unwrap();
    }
    for diagnostic in &report.health.diagnostics {
        write!(
            text,
            "\n{:?}: {} — {}",
            diagnostic.outcome,
            sanitize_terminal_data(&diagnostic.path.to_string_lossy()),
            sanitize_terminal_data(&diagnostic.detail),
        )
        .unwrap();
    }
}
