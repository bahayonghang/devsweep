//! Read-only summaries of completed Scan Reports.

use std::fmt::Write;

use devsweep_core::model::{CleanupIntent, ScanReport, ScanTotals};

use super::{ApplicationError, CleanScope, human_message, presentation};
use crate::i18n::{CatalogueError, Locale, format_binary_bytes, sanitize_terminal_data};

#[derive(Default)]
struct Summary {
    count: usize,
    recycle: usize,
    command: usize,
    inspect_only: usize,
    totals: ScanTotals,
}

impl Summary {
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

fn render_error(error: CatalogueError) -> ApplicationError {
    ApplicationError::failed("catalogue_render_failed", error.to_string())
}

pub(super) fn scan_summary(
    locale: Locale,
    scope: CleanScope,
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
