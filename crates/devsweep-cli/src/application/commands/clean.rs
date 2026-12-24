//! Frozen-grammar Clean handler.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    fs,
    path::Path,
};

use devsweep_core::{
    execution::{ConfirmationDigest, ExecutionError, ExecutionReport, ExecutionRequest, Executor},
    model::{
        CLEANUP_PLAN_VERSION, CleanupIntent, ScanReport, TargetId, UntrustedPlan, UntrustedTarget,
    },
    plan::validate_plan,
    scan::{ScanOptions, ScanProgressPolicy, Sweeper},
};

use super::super::{
    cli::{
        CleanCommand, CleanPlanCommand, CleanScanCommand, CleanScope, Cli, Command,
        PlanExecutionCommand, PlanPresentationCommand,
    },
    output::{
        ApplicationError, ExitClass, OutputSink, ResultFormat, preflight_action_files, write_json,
    },
    presentation,
};
use crate::i18n::{Locale, catalogue, occupancy_message, sanitize_terminal_data};

#[path = "clean_ai.rs"]
mod clean_ai;
#[path = "clean_review.rs"]
mod clean_review;
#[path = "clean_roots.rs"]
mod clean_roots;

#[cfg(test)]
pub(super) struct Route;

pub(super) fn run(cli: &Cli, locale: Locale) -> Result<(), ApplicationError> {
    match cli.command.as_ref() {
        Some(Command::Clean(group)) => match &group.command {
            CleanCommand::Scan(command) => run_scan(command, locale, cli),
            CleanCommand::Review(command) => clean_review::run(cli, command, locale),
            CleanCommand::Plan(command) => run_plan(command, locale),
            CleanCommand::Preview(command) => run_preview(command, locale, cli),
            CleanCommand::Execute(command) => run_execute(command, locale, cli),
            CleanCommand::Roots(group) => clean_roots::run(cli, locale, &group.command),
            CleanCommand::Protect(_) => super::protect::run(cli, locale),
            CleanCommand::Rules(_) => super::rules::run(cli, locale),
            CleanCommand::Ai(_) => clean_ai::run(cli, locale),
        },
        _ => Err(mode_unavailable(cli, locale)),
    }
}

fn mode_unavailable(cli: &Cli, locale: Locale) -> ApplicationError {
    let command = cli.command_name().unwrap_or("clean");
    let message = catalogue(locale)
        .render("error.mode_unavailable", &[("command", command)], None)
        .unwrap_or_else(|_| format!("unavailable: {command}"));
    ApplicationError::unavailable(message)
}

fn run_scan(command: &CleanScanCommand, locale: Locale, cli: &Cli) -> Result<(), ApplicationError> {
    let options = ScanOptions {
        include_projects: matches!(command.scope, CleanScope::Projects | CleanScope::All),
        include_global: matches!(command.scope, CleanScope::Global | CleanScope::All),
        roots: clean_roots::effective_roots(command, locale)?,
    };
    let mut progress = |_event| {};
    let sweeper = Sweeper::default().with_progress_policy(ScanProgressPolicy::TerminalOnly);
    let report = if command.scope == CleanScope::Downloads {
        match devsweep_core::scan::downloads::scan(None)
            .map_err(|error| map_anyhow("scan_failed", error))?
        {
            devsweep_core::scan::ScanReportRunOutcome::Completed(report) => report,
            devsweep_core::scan::ScanReportRunOutcome::Canceled => {
                return Err(ApplicationError::failed("scan_canceled", "scan canceled"));
            }
        }
    } else if let Some(target_id) = &command.rescan_target {
        sweeper
            .full_scan_report_rescanning_target(
                &options,
                &TargetId::new(target_id.clone()),
                &mut progress,
            )
            .map_err(|error| map_anyhow("scan_failed", error))?
    } else {
        sweeper
            .full_scan_report(&options, &mut progress)
            .map_err(|error| map_anyhow("scan_failed", error))?
    };
    emit_scan(cli, locale, command.scope, options.roots.len(), &report)?;
    if !report.health.is_complete() {
        return Err(ApplicationError::after_output(
            ExitClass::Partial,
            "partial_scan",
            human_message(locale, "clean.v1.scan.partial"),
        ));
    }
    Ok(())
}

fn run_plan(command: &CleanPlanCommand, locale: Locale) -> Result<(), ApplicationError> {
    let observation = load_scan_report(&command.observation, locale)?;
    // Borrow the argument strings and move only requested observations into the index.
    let mut requested = HashMap::with_capacity(command.select.len());
    for id in &command.select {
        requested.insert(id.as_str(), None);
    }
    for target in observation.plan.targets {
        if let Some(slot) = requested.get_mut(target.id.as_str()) {
            *slot = Some(target);
        }
    }

    let mut selected = Vec::with_capacity(requested.len());
    let mut duplicate = None;
    for id in &command.select {
        let Some(slot) = requested.remove(id.as_str()) else {
            // As before, unknown and Inspect Only errors precede plan validation.
            duplicate.get_or_insert(id);
            continue;
        };
        let mut target = slot.ok_or_else(|| {
            ApplicationError::failed("unknown_target", format!("unknown cleanup target: {id}"))
        })?;
        if matches!(target.intent, CleanupIntent::InspectOnly { .. }) {
            let message = catalogue(locale)
                .render("clean.v1.error.inspect_only", &[], None)
                .unwrap_or_else(|_| "inspect-only".to_string());
            return Err(ApplicationError::failed("inspect_only_target", message));
        }
        target.selected_by_default = true;
        selected.push(target);
    }
    if let Some(id) = duplicate {
        return Err(ApplicationError::failed(
            "invalid_plan",
            format!("duplicate cleanup target id: {id}"),
        ));
    }
    drop(requested);
    let plan = UntrustedPlan {
        version: observation.plan.version,
        targets: selected,
    };
    let _ = validate_plan(&plan).map_err(|error| map_anyhow("invalid_plan", error))?;
    let mut sink = OutputSink::open(Some(&command.output))?;
    let mut bytes = serde_json::to_vec_pretty(&plan)
        .map_err(|error| ApplicationError::failed("output_serialize_failed", error.to_string()))?;
    bytes.push(b'\n');
    sink.write_all(&bytes)
        .map_err(|error| ApplicationError::failed("output_write_failed", error.to_string()))
}

fn run_preview(
    command: &PlanPresentationCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    let (validated, selected, plan) = load_validated_selection(&command.plan)?;
    let report = Executor::default()
        .run_plan(
            &validated,
            ExecutionRequest {
                execute: false,
                audit_log: None,
                selected,
                expected_digest: None,
                cancel: None,
            },
        )
        .map_err(|error| {
            if let Some(refusal) =
                error.downcast_ref::<devsweep_core::execution::ProjectPreviewRefusal>()
            {
                ApplicationError::new(
                    ExitClass::Unavailable,
                    refusal.observation.code(),
                    if matches!(cli.result_format(), ResultFormat::Human) {
                        format!(
                            "{} — {}",
                            refusal.target_id,
                            occupancy_message(locale, &refusal.observation)
                        )
                    } else {
                        refusal.to_string()
                    },
                )
            } else {
                map_anyhow("preview_failed", error)
            }
        })?;
    let digest = prefixed_digest(&report);
    emit_preview(cli, locale, &report, &digest, &plan)
}

fn run_execute(
    command: &PlanExecutionCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    let (validated, selected, _) = load_validated_selection(&command.plan)?;
    let digest = command
        .preview_digest
        .strip_prefix("sha256:")
        .unwrap_or(&command.preview_digest);
    preflight_action_files(cli, |output| validated.default_selection_contains(output))?;
    let report = match Executor::default().run_plan(
        &validated,
        ExecutionRequest {
            execute: true,
            audit_log: None,
            selected,
            expected_digest: Some(ConfirmationDigest::new(digest)),
            cancel: None,
        },
    ) {
        Ok(report) => report,
        Err(error) => {
            if let Some(ExecutionError::StaleConfirmation { .. }) = error.downcast_ref() {
                let message = catalogue(locale)
                    .render("clean.v1.error.stale", &[], None)
                    .unwrap_or_else(|_| "stale preview digest".to_string());
                return Err(ApplicationError::new(
                    ExitClass::InvalidAuthority,
                    "stale_confirmation",
                    message,
                ));
            }
            return Err(map_anyhow("execute_failed", error));
        }
    };
    emit_execution(cli, locale, &report)?;
    if (report.failed > 0 || report.skipped > 0) && report.succeeded > 0 {
        return Err(ApplicationError::after_output(
            ExitClass::Partial,
            "partial_execution",
            catalogue(locale)
                .render("clean.v1.execute.partial", &[], None)
                .unwrap_or_else(|_| "partial".to_string()),
        ));
    }
    if report.failed > 0 {
        return Err(ApplicationError::after_output(
            ExitClass::Failed,
            "execution_failed",
            catalogue(locale)
                .render("clean.v1.execute.failed", &[], None)
                .unwrap_or_else(|_| "failed".to_string()),
        ));
    }
    if report.skipped > 0 {
        return Err(ApplicationError::after_output(
            ExitClass::Partial,
            "execution_skipped",
            human_message(locale, "clean.v1.detail.skipped"),
        ));
    }
    Ok(())
}

fn load_scan_report(path: &Path, locale: Locale) -> Result<ScanReport, ApplicationError> {
    let failed = |code, key: &str, values: &[(&str, &str)]| match presentation::render(
        locale, key, values, None,
    ) {
        Ok(message) => ApplicationError::failed(code, message),
        Err(error) => ApplicationError::failed("catalogue_render_failed", error.to_string()),
    };
    let invalid_report = |key: &str| {
        failed(
            "invalid_observation",
            key,
            &[("path", &path.to_string_lossy())],
        )
    };
    let bytes = fs::read(path).map_err(|error| {
        failed(
            "observation_read_failed",
            "clean.v1.error.scan_read",
            &[
                ("path", &path.to_string_lossy()),
                ("detail", &error.to_string()),
            ],
        )
    })?;
    // Serde also accepts positional arrays for structs. Require an object for
    // the embedded report before handing its fields to the closed core DTO.
    fn report_object<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ScanReport, D::Error> {
        struct Report;
        impl<'de> serde::de::Visitor<'de> for Report {
            type Value = ScanReport;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a scan report object")
            }

            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> Result<Self::Value, M::Error> {
                serde::Deserialize::deserialize(serde::de::value::MapAccessDeserializer::new(map))
            }
        }
        deserializer.deserialize_map(Report)
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        schema_version: u32,
        command: String,
        outcome: String,
        #[serde(deserialize_with = "report_object")]
        data: ScanReport,
        #[serde(rename = "warnings")]
        _warnings: Vec<String>,
        #[serde(rename = "error")]
        _error: (),
    }

    let decode_error = |error: serde_json::Error| {
        let key = if error.is_data() {
            "clean.v1.error.scan_structure"
        } else {
            "clean.v1.error.scan_json"
        };
        failed(
            "invalid_observation",
            key,
            &[
                ("path", &path.to_string_lossy()),
                ("line", &error.line().to_string()),
                ("column", &error.column().to_string()),
            ],
        )
    };
    // The two closed objects have disjoint keys. Peek only at the first key,
    // then decode the entire document once, without retrying the other format.
    #[derive(serde::Deserialize)]
    #[serde(field_identifier)]
    enum FirstKey {
        #[serde(rename = "version", alias = "plan", alias = "health")]
        Report,
        #[serde(other)]
        Envelope,
    }
    let Some(fields) = bytes.trim_ascii_start().strip_prefix(b"{") else {
        return Err(invalid_report("clean.v1.error.scan_object"));
    };
    let mut header = serde_json::Deserializer::from_slice(fields);
    let first: FirstKey = serde::Deserialize::deserialize(&mut header)
        .map_err(|_| invalid_report("clean.v1.error.scan_object"))?;
    let report = if matches!(first, FirstKey::Report) {
        serde_json::from_slice(&bytes).map_err(decode_error)?
    } else {
        let envelope: Envelope = serde_json::from_slice(&bytes).map_err(decode_error)?;
        let expected = if envelope.data.health.is_complete() {
            "succeeded"
        } else {
            "partial"
        };
        if envelope.schema_version != 1
            || envelope.command != "clean.scan"
            || envelope.outcome != expected
        {
            return Err(invalid_report("clean.v1.error.scan_envelope"));
        }
        envelope.data
    };
    if !report.has_supported_version() {
        return Err(failed(
            "invalid_observation",
            "clean.v1.error.scan_version",
            &[
                ("path", &path.to_string_lossy()),
                ("version", &report.version.to_string()),
            ],
        ));
    }
    if report.plan.version != CLEANUP_PLAN_VERSION {
        return Err(failed(
            "invalid_plan",
            "clean.v1.error.plan_version",
            &[("version", &report.plan.version.to_string())],
        ));
    }
    let mut ids = HashSet::with_capacity(report.plan.targets.len());
    let mut totals = devsweep_core::model::ScanTotals::default();
    for target in &report.plan.targets {
        let id = target.id.as_str();
        if id.trim().is_empty() {
            return Err(invalid_report("clean.v1.error.empty_target_id"));
        }
        if !ids.insert(id) {
            return Err(failed(
                "ambiguous_target",
                "clean.v1.error.ambiguous_target",
                &[("id", id)],
            ));
        }
        totals.record_size(target.estimated_bytes, target.size_complete);
    }
    if report.health.totals != totals {
        return Err(invalid_report("clean.v1.error.scan_totals"));
    }
    if report.health.is_complete()
        && (totals.unknown_target_count != 0
            || totals.partial_lower_bound_bytes != 0
            || !report.health.diagnostics.is_empty())
    {
        return Err(invalid_report("clean.v1.error.scan_health"));
    }
    Ok(report)
}

fn load_validated_selection(
    path: &Path,
) -> Result<
    (
        devsweep_core::plan::ValidatedPlan,
        Vec<TargetId>,
        UntrustedPlan,
    ),
    ApplicationError,
> {
    let bytes = fs::read(path).map_err(|error| {
        ApplicationError::failed(
            "plan_read_failed",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
    let plan: UntrustedPlan = serde_json::from_slice(&bytes).map_err(|error| {
        ApplicationError::failed(
            "invalid_plan",
            format!("failed to decode plan {}: {error}", path.display()),
        )
    })?;
    let validated = validate_plan(&plan).map_err(|error| map_anyhow("invalid_plan", error))?;
    let selected = validated.default_selected_ids();
    Ok((validated, selected, plan))
}

fn prefixed_digest(report: &ExecutionReport) -> String {
    format!("sha256:{}", report.confirmation_digest.as_str())
}
fn emit_scan(
    cli: &Cli,
    locale: Locale,
    scope: CleanScope,
    requested_roots: usize,
    report: &ScanReport,
) -> Result<(), ApplicationError> {
    match cli.result_format() {
        ResultFormat::Human => {
            let mut text = clean_review::scan_summary(locale, scope, requested_roots, report)?;
            text.push_str(&render_targets(locale, &report.plan));
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "clean.scan",
            if report.health.is_complete() {
                "succeeded"
            } else {
                "partial"
            },
            serde_json::to_value(report).unwrap(),
        ),
    }
}

fn emit_preview(
    cli: &Cli,
    locale: Locale,
    report: &ExecutionReport,
    digest: &str,
    plan: &UntrustedPlan,
) -> Result<(), ApplicationError> {
    match cli.result_format() {
        ResultFormat::Human => {
            let mut text =
                presentation::clean::preview(locale, report, digest).map_err(|error| {
                    ApplicationError::failed("catalogue_render_failed", error.to_string())
                })?;
            if report.outcomes.is_empty() {
                write!(
                    text,
                    "\n{}",
                    human_message(locale, "clean.v1.preview.empty")
                )
                .unwrap();
                return write_human(cli, &text);
            }
            let skipped = human_message(locale, "clean.v1.preview.skipped");
            write!(
                text,
                "\n{}",
                human_message(locale, "clean.v1.detail.columns")
            )
            .unwrap();
            // Outcomes are in validated plan order. Advance once, even across unselected rows.
            let mut targets = plan.targets.iter();
            for outcome in &report.outcomes {
                let target = targets
                    .find(|target| target.id == outcome.target_id)
                    .expect("each preview outcome belongs to the validated plan");
                append_target(&mut text, locale, target);
                if let Some(note) =
                    devsweep_core::rules::project_artifact_note(&target.rule_id, locale.into())
                        .or_else(|| {
                            devsweep_core::rules::owner_command_description(
                                &target.rule_id,
                                locale.into(),
                            )
                        })
                {
                    write!(text, "\n  {note}").unwrap();
                }
                write!(text, "\n  {skipped}").unwrap();
            }
            write!(
                text,
                "\n{}",
                human_message(locale, "clean.v1.detail.preview_note")
            )
            .unwrap();
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "clean.preview",
            "succeeded",
            serde_json::json!({ "digest": digest, "report": report }),
        ),
    }
}

fn emit_execution(
    cli: &Cli,
    locale: Locale,
    report: &ExecutionReport,
) -> Result<(), ApplicationError> {
    let outcome = if (report.failed > 0 || report.skipped > 0) && report.succeeded > 0 {
        "partial"
    } else if report.failed > 0 {
        "failed"
    } else if report.skipped > 0 {
        "skipped"
    } else {
        "succeeded"
    };
    match cli.result_format() {
        ResultFormat::Human => {
            let key = match outcome {
                "partial" => "clean.v1.execute.partial",
                "failed" => "clean.v1.execute.failed",
                "skipped" => "clean.v1.detail.skipped",
                _ => "clean.v1.execute.completed",
            };
            let text = presentation::render(locale, key, &[], None).map_err(|error| {
                ApplicationError::failed("catalogue_render_failed", error.to_string())
            })?;
            let mut text = text;
            for target in &report.outcomes {
                let action = match target.action {
                    devsweep_core::execution::ActionKind::Command { .. } => {
                        "clean.v1.detail.command"
                    }
                    devsweep_core::execution::ActionKind::MoveToTrash => "clean.v1.detail.trash",
                    _ => "clean.v1.detail.inspect",
                };
                let status = match &target.status {
                    devsweep_core::execution::OutcomeStatus::Succeeded => {
                        human_message(locale, "clean.v1.execute.completed")
                    }
                    devsweep_core::execution::OutcomeStatus::Failed { message } => {
                        presentation::render(
                            locale,
                            "clean.v1.result.failed_detail",
                            &[("detail", message)],
                            None,
                        )
                        .unwrap_or_else(|_| message.clone())
                    }
                    devsweep_core::execution::OutcomeStatus::Skipped { reason } => {
                        presentation::render(
                            locale,
                            "clean.v1.outcome.skipped",
                            &[("reason", reason)],
                            None,
                        )
                        .unwrap_or_else(|_| reason.clone())
                    }
                };
                text.push_str(&format!(
                    "\n{} | {} | {}",
                    target.target_id.as_str(),
                    human_message(locale, action),
                    status
                ));
            }
            text.push_str(&format!(
                "\n{}",
                human_message(locale, "clean.v1.detail.result_note")
            ));
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "clean.execute",
            outcome,
            serde_json::to_value(report).unwrap(),
        ),
    }
}

fn human_message(locale: Locale, key: &str) -> String {
    presentation::render(locale, key, &[], None).unwrap_or_else(|_| key.to_string())
}

fn render_targets(locale: Locale, plan: &UntrustedPlan) -> String {
    let mut result = format!("\n{}", human_message(locale, "clean.v1.detail.columns"));
    for target in &plan.targets {
        append_target(&mut result, locale, target);
    }
    result
}

fn append_target(result: &mut String, locale: Locale, target: &UntrustedTarget) {
    let action = match target.intent {
        CleanupIntent::InspectOnly { .. } => "clean.v1.detail.inspect",
        CleanupIntent::RunBuiltInAction { .. } => "clean.v1.detail.command",
        _ => "clean.v1.detail.trash",
    };
    let size = if target.size_complete {
        crate::i18n::format_binary_bytes(target.estimated_bytes)
    } else if target.estimated_bytes > 0 {
        format!(
            "≥ {}",
            crate::i18n::format_binary_bytes(target.estimated_bytes)
        )
    } else {
        human_message(locale, "clean.v1.detail.unknown")
    };
    let risk = serde_json::to_value(&target.risk).unwrap();
    write!(
        result,
        "\n{}\n  {} | {} | {} | {}\n  {}",
        sanitize_terminal_data(target.id.as_str()),
        sanitize_terminal_data(&target.rule_id),
        size,
        human_message(locale, &format!("clean.v1.risk.{}", risk.as_str().unwrap())),
        human_message(locale, action),
        target
            .path
            .as_ref()
            .map(|path| sanitize_terminal_data(&path.to_string_lossy()))
            .unwrap_or_else(|| human_message(locale, "clean.v1.detail.unknown"))
    )
    .unwrap();
    if let Some(cost) =
        devsweep_core::rules::windows_cache_rebuild_cost(&target.rule_id, locale.into())
    {
        result.push_str(&format!("\n  {cost}"));
    }
    for evidence in &target.evidence {
        if target.rule_id == "mise.cache.clear"
            && let devsweep_core::model::Evidence::KnownCacheDir { path, .. } = evidence
            && target.path.as_ref() != Some(path)
        {
            write!(
                result,
                "\n  {}",
                sanitize_terminal_data(&path.to_string_lossy())
            )
            .unwrap();
        }
        if let devsweep_core::model::Evidence::ProjectOccupancy { observation } = evidence {
            result.push_str(&format!("\n  {}", occupancy_message(locale, observation)));
        }
    }
}

fn write_human(cli: &Cli, text: &str) -> Result<(), ApplicationError> {
    let mut sink = OutputSink::open(cli.output_path())?;
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(b'\n');
    sink.write_all(&bytes)
        .map_err(|error| ApplicationError::failed("output_write_failed", error.to_string()))
}

fn write_envelope(
    cli: &Cli,
    command: &str,
    outcome: &str,
    data: serde_json::Value,
) -> Result<(), ApplicationError> {
    let mut sink = OutputSink::open(cli.output_path())?;
    write_json(
        &mut sink,
        &serde_json::json!({
            "schema_version": 1,
            "command": command,
            "outcome": outcome,
            "data": data,
            "warnings": if outcome == "partial" || outcome == "skipped" { vec![outcome] } else { Vec::<&str>::new() },
            "error": null
        }),
    )
}

fn map_anyhow(code: &'static str, error: anyhow::Error) -> ApplicationError {
    ApplicationError::failed(code, format!("{error:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use tempfile::TempDir;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).expect("cli parses")
    }

    #[test]
    fn preview_empty_plan_is_dry_run() {
        let fixture = TempDir::new().unwrap();
        let plan_path = fixture.path().join("plan.json");
        fs::write(
            &plan_path,
            serde_json::to_vec(&UntrustedPlan::empty()).unwrap(),
        )
        .unwrap();
        let cli = parse(&[
            "devsweep",
            "clean",
            "preview",
            "--plan",
            plan_path.to_str().unwrap(),
            "--format",
            "json",
        ]);
        run(&cli, Locale::En).expect("preview succeeds");
    }

    #[test]
    fn plan_rejects_inspect_only_selection() {
        let fixture = TempDir::new().unwrap();
        let observation_path = fixture.path().join("observation.json");
        let output_path = fixture.path().join("plan.json");
        let target = UntrustedTarget {
            id: TargetId::new("cargo.home.inspect:x"),
            rule_id: "cargo.home.inspect".to_string(),
            scope: devsweep_core::model::Scope::Global,
            ecosystem: devsweep_core::model::Ecosystem::Rust,
            kind: devsweep_core::model::TargetKind::PackageCache,
            path: None,
            estimated_bytes: 0,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: devsweep_core::model::RiskLevel::Low,
            reversible: true,
            selected_by_default: false,
            evidence: vec![devsweep_core::model::Evidence::RuleMatched {
                rule_id: "cargo.home.inspect".to_string(),
            }],
            intent: CleanupIntent::InspectOnly {
                rule_id: "cargo.home.inspect".to_string(),
            },
        };
        let report = ScanReport::new(
            UntrustedPlan {
                version: devsweep_core::model::CLEANUP_PLAN_VERSION,
                targets: vec![target],
            },
            devsweep_core::model::ScanHealth::complete(),
        );
        fs::write(&observation_path, serde_json::to_vec(&report).unwrap()).unwrap();
        let cli = parse(&[
            "devsweep",
            "clean",
            "plan",
            "--observation",
            observation_path.to_str().unwrap(),
            "--select",
            "cargo.home.inspect:x",
            "--output",
            output_path.to_str().unwrap(),
        ]);
        let error = run(&cli, Locale::En).expect_err("inspect-only is refused");
        assert_eq!(error.code, "inspect_only_target");
        assert!(!output_path.exists());
    }

    #[test]
    fn stale_execute_is_invalid_authority() {
        let fixture = TempDir::new().unwrap();
        let plan_path = fixture.path().join("plan.json");
        fs::write(
            &plan_path,
            serde_json::to_vec(&UntrustedPlan::empty()).unwrap(),
        )
        .unwrap();
        let digest = format!("sha256:{}", "a".repeat(64));
        let cli = parse(&[
            "devsweep",
            "clean",
            "execute",
            "--plan",
            plan_path.to_str().unwrap(),
            "--preview-digest",
            &digest,
            "--confirm",
        ]);
        let error = run(&cli, Locale::En).expect_err("stale digest");
        assert_eq!(error.code, "stale_confirmation");
        assert_eq!(error.exit, ExitClass::InvalidAuthority);
    }
}
