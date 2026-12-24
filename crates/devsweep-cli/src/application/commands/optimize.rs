//! Frozen-grammar Optimize list, plan, preview, and run handlers.

use std::{fs, path::Path};

use devsweep_core::optimize::{
    BatchReadiness, MaintenanceExecutionError, MaintenanceExecutionOutcome, MaintenanceExecutor,
    MaintenancePlanV1, MaintenancePlanV2, OptimizePlanError, observe_disk_health, plan_operation,
    preview_maintenance_plan_live, published_catalogue_version, published_entries,
};

use super::super::{
    cli::{Cli, Command, OptimizeCommand, PlanExecutionCommand, PlanPresentationCommand},
    output::{
        ApplicationError, ExitClass, OutputSink, ResultFormat, preflight_action_files, write_json,
    },
    presentation,
};
use crate::i18n::Locale;

#[cfg(test)]
pub(super) struct Route;

pub(super) fn run(cli: &Cli, locale: Locale) -> Result<(), ApplicationError> {
    match cli.command.as_ref() {
        Some(Command::Optimize(group)) => match &group.command {
            OptimizeCommand::List(_) => emit_list(cli, locale),
            OptimizeCommand::Plan(command) => run_plan(command),
            OptimizeCommand::Preview(command) => run_preview(command, locale, cli),
            OptimizeCommand::Run(command) => run_run(command, locale, cli),
            OptimizeCommand::Health(_) => run_health(cli, locale),
            OptimizeCommand::Updates(_) => run_updates(cli, locale),
        },
        _ => Err(mode_unavailable(cli, locale)),
    }
}

fn mode_unavailable(cli: &Cli, locale: Locale) -> ApplicationError {
    let command = cli.command_name().unwrap_or("optimize");
    let message = crate::i18n::catalogue(locale)
        .render("error.mode_unavailable", &[("command", command)], None)
        .unwrap_or_else(|_| format!("unavailable: {command}"));
    ApplicationError::unavailable(message)
}

fn emit_list(cli: &Cli, locale: Locale) -> Result<(), ApplicationError> {
    let entries = published_entries();
    match cli.result_format() {
        ResultFormat::Human => {
            let text = presentation::optimize::list(locale, entries).map_err(|error| {
                ApplicationError::failed("catalogue_render_failed", error.to_string())
            })?;
            write_human(cli, &text)
        }
        _ => {
            let mut sink = OutputSink::open(cli.output_path())?;
            write_json(
                &mut sink,
                &serde_json::json!({
                    "schema_version": 1,
                    "command": "optimize.list",
                    "outcome": "succeeded",
                    "data": {
                        "catalogue_version": published_catalogue_version(entries),
                        "entries": entries,
                    },
                    "warnings": [],
                    "error": null
                }),
            )
        }
    }
}

fn run_updates(cli: &Cli, locale: Locale) -> Result<(), ApplicationError> {
    let report = devsweep_core::optimize::observe_windows_updates();
    if cli.result_format() == ResultFormat::Human {
        let text = presentation::optimize::updates(locale, &report)
            .map_err(|e| ApplicationError::failed("catalogue_render_failed", e.to_string()))?;
        return write_human(cli, &text);
    }
    let data = serde_json::to_value(report)
        .map_err(|e| ApplicationError::failed("output_serialize_failed", e.to_string()))?;
    write_envelope(cli, "optimize.updates", "succeeded", data)
}

fn run_health(cli: &Cli, locale: Locale) -> Result<(), ApplicationError> {
    let report = observe_disk_health();
    match cli.result_format() {
        ResultFormat::Human => {
            let text = presentation::optimize::health(locale, &report).map_err(|error| {
                ApplicationError::failed("catalogue_render_failed", error.to_string())
            })?;
            write_human(cli, &text)
        }
        _ => {
            let data = serde_json::to_value(&report).map_err(|error| {
                ApplicationError::failed("output_serialize_failed", error.to_string())
            })?;
            write_envelope(cli, "optimize.health", "succeeded", data)
        }
    }
}

fn run_plan(command: &super::super::cli::OptimizePlanCommand) -> Result<(), ApplicationError> {
    let plan = match command.operation.as_slice() {
        [id] => SavedPlan::Single(plan_operation(id).map_err(map_plan_error)?),
        ids => SavedPlan::Batch(MaintenancePlanV2::new(ids).map_err(map_plan_error)?),
    };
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
    let plan = load_plan(&command.plan)?;
    let plan = match plan {
        SavedPlan::Single(plan) => plan,
        SavedPlan::Batch(plan) => {
            return batch_preview(&MaintenanceExecutor::default(), &plan, cli, locale);
        }
    };
    let preview = preview_maintenance_plan_live(&plan).map_err(map_plan_error)?;
    match cli.result_format() {
        ResultFormat::Human => {
            let text = presentation::optimize::preview(locale, &preview).map_err(|error| {
                ApplicationError::failed("catalogue_render_failed", error.to_string())
            })?;
            write_human(cli, &text)?;
        }
        _ => {
            write_envelope(
                cli,
                "optimize.preview",
                "succeeded",
                serde_json::to_value(&preview).map_err(|error| {
                    ApplicationError::failed("output_serialize_failed", error.to_string())
                })?,
            )?;
        }
    }
    Ok(())
}

fn run_run(
    command: &PlanExecutionCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    if !command.confirm {
        return Err(ApplicationError::usage(
            "confirmation_required",
            "Optimize run requires --confirm",
        ));
    }
    let plan = load_plan(&command.plan)?;
    let plan = match plan {
        SavedPlan::Single(plan) => plan,
        SavedPlan::Batch(plan) => {
            return batch_run(&MaintenanceExecutor::default(), &plan, command, cli, locale);
        }
    };
    preflight_action_files(cli, |output| {
        devsweep_core::optimize::operation_requires_backup(&plan.operation_id, output)
    })?;
    let report = MaintenanceExecutor::default()
        .execute(devsweep_core::optimize::MaintenanceExecutionRequest {
            plan: &plan,
            expected_preview_digest: &command.preview_digest,
            confirmed: command.confirm,
            cancel: None,
        })
        .map_err(map_execution_error)?;
    let canceled = report
        .outcomes
        .iter()
        .all(|outcome| outcome.outcome == MaintenanceExecutionOutcome::CanceledBeforeStart);
    let succeeded = report.succeeded();
    match cli.result_format() {
        ResultFormat::Human => {
            let text = presentation::optimize::execution(locale, &report).map_err(|error| {
                ApplicationError::failed("catalogue_render_failed", error.to_string())
            })?;
            write_human(cli, &text)?;
        }
        _ => {
            let outcome = if succeeded {
                "succeeded"
            } else if canceled {
                "canceled_before_start"
            } else {
                "failed"
            };
            write_envelope(
                cli,
                "optimize.run",
                outcome,
                serde_json::to_value(&report).map_err(|error| {
                    ApplicationError::failed("output_serialize_failed", error.to_string())
                })?,
            )?;
        }
    }

    if canceled {
        return Err(ApplicationError::after_output(
            ExitClass::CanceledBeforeDispatch,
            "optimize_canceled_before_start",
            "Optimize run was canceled before dispatch",
        ));
    }
    if !succeeded {
        return Err(ApplicationError::after_output(
            ExitClass::Failed,
            "optimize_run_not_successful",
            "Optimize run did not reach a successful terminal outcome",
        ));
    }
    Ok(())
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum SavedPlan {
    Single(MaintenancePlanV1),
    Batch(MaintenancePlanV2),
}

fn batch_preview(
    executor: &MaintenanceExecutor,
    plan: &MaintenancePlanV2,
    cli: &Cli,
    locale: Locale,
) -> Result<(), ApplicationError> {
    let preview = executor.preview_batch(plan).map_err(map_plan_error)?;
    if cli.result_format() == ResultFormat::Human {
        let mut lines = vec![preview.digest.clone()];
        for item in &preview.operations {
            let status = match item.state {
                BatchReadiness::Ready { .. } => bilingual(locale, "Ready", "就绪").to_string(),
                BatchReadiness::Skipped { reason } => format!(
                    "{} · {}",
                    bilingual(locale, "Skipped", "已跳过"),
                    reason.label(locale == Locale::ZhCn)
                ),
            };
            lines.push(format!("{} · {status}", item.operation_id));
        }
        return write_human(cli, &lines.join("\n"));
    }
    write_envelope(
        cli,
        "optimize.preview",
        "succeeded",
        serde_json::json!(preview),
    )
}

fn bilingual<'a>(locale: Locale, en: &'a str, zh: &'a str) -> &'a str {
    if locale == Locale::ZhCn { zh } else { en }
}

fn batch_run(
    executor: &MaintenanceExecutor,
    plan: &MaintenancePlanV2,
    command: &PlanExecutionCommand,
    cli: &Cli,
    locale: Locale,
) -> Result<(), ApplicationError> {
    preflight_action_files(cli, |output| {
        plan.operations.iter().any(|item| {
            devsweep_core::optimize::operation_requires_backup(&item.operation_id, output)
        })
    })?;
    let report = executor
        .execute_batch(
            plan,
            &command.preview_digest,
            command.confirm,
            None,
            |_, _| {},
        )
        .map_err(map_execution_error)?;
    let failed = report.has_failures();
    let mut sink = OutputSink::open(cli.output_path())?;
    if cli.result_format() == ResultFormat::Human {
        let mut text = String::new();
        for item in &report.outcomes {
            text.push_str(&format!(
                "{} · {}\n",
                item.catalogue_id,
                item.outcome.label(locale == Locale::ZhCn)
            ));
        }
        sink.write_all(text.as_bytes())
            .map_err(|err| ApplicationError::failed("output_write_failed", err.to_string()))?;
    } else {
        write_json(
            &mut sink,
            &serde_json::json!({"schema_version":1,"command":"optimize.run","outcome":if failed{"failed"}else{"succeeded"},"data":report,"warnings":[],"error":null}),
        )?;
    }
    if failed {
        return Err(ApplicationError::after_output(
            ExitClass::Failed,
            "optimize_run_not_successful",
            "One or more maintenance operations failed",
        ));
    }
    Ok(())
}

fn load_plan(path: &Path) -> Result<SavedPlan, ApplicationError> {
    let bytes = fs::read(path).map_err(|error| {
        ApplicationError::failed(
            "optimize_plan_read_failed",
            format!("failed to read Optimize plan {}: {error}", path.display()),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        ApplicationError::failed(
            "invalid_optimize_plan",
            format!("failed to decode Optimize plan {}: {error}", path.display()),
        )
    })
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
            "warnings": [],
            "error": null
        }),
    )
}

pub(super) fn map_plan_error(error: OptimizePlanError) -> ApplicationError {
    let (exit, code) = match &error {
        OptimizePlanError::UnsupportedPlanVersion(_)
        | OptimizePlanError::UnsupportedCatalogueVersion(_)
        | OptimizePlanError::DigestMismatch => {
            (ExitClass::InvalidAuthority, "invalid_optimize_authority")
        }
        OptimizePlanError::InvalidBatchSelection
        | OptimizePlanError::UnknownOperation(_)
        | OptimizePlanError::GuidanceNotExecutable(_)
        | OptimizePlanError::ObserveNotPlanable(_) => {
            (ExitClass::Failed, "invalid_optimize_selection")
        }
        OptimizePlanError::PrecheckRefused { reason, .. } => {
            (ExitClass::Unavailable, reason.code())
        }
        OptimizePlanError::PlatformUnsupported
        | OptimizePlanError::OsBuildUnavailable
        | OptimizePlanError::BuildUnsupported { .. }
        | OptimizePlanError::ResolverUnavailable => {
            (ExitClass::Unavailable, "optimize_preflight_unavailable")
        }
        OptimizePlanError::SerializationFailed => {
            (ExitClass::Failed, "optimize_plan_serialize_failed")
        }
    };
    ApplicationError::new(exit, code, error.to_string())
}

fn map_execution_error(error: MaintenanceExecutionError) -> ApplicationError {
    match error {
        MaintenanceExecutionError::Plan(error) => map_plan_error(error),
        MaintenanceExecutionError::ConfirmationRequired => {
            ApplicationError::usage("confirmation_required", "Optimize run requires --confirm")
        }
        MaintenanceExecutionError::Audit(_) => ApplicationError::new(
            ExitClass::Unavailable,
            "optimize_audit_unavailable",
            error.to_string(),
        ),
        MaintenanceExecutionError::PermitPoisoned => {
            ApplicationError::failed("optimize_execution_failed", error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use devsweep_core::optimize::{
        MaintenanceActionClass, MaintenanceActionOutcomeV1, MaintenanceExecutionOutcome,
        MaintenanceExecutionReportV1, PrecheckReason,
    };
    use tempfile::TempDir;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).expect("optimize CLI parses")
    }

    fn report(outcome: MaintenanceExecutionOutcome) -> MaintenanceExecutionReportV1 {
        MaintenanceExecutionReportV1 {
            version: 1,
            catalogue_version: 1,
            outcomes: vec![MaintenanceActionOutcomeV1 {
                operation_id: "optimize-op-fixture".to_string(),
                catalogue_id: "dns.flush".to_string(),
                action_class: MaintenanceActionClass::Execute,
                outcome,
                error_code: None,
            }],
        }
    }

    #[test]
    fn list_documents_are_locale_invariant_and_closed() {
        let temp = TempDir::new().unwrap();
        let en_path = temp.path().join("en.json");
        let zh_path = temp.path().join("zh.json");
        let en = parse(&[
            "devsweep",
            "optimize",
            "list",
            "--format",
            "json",
            "--output",
            en_path.to_str().unwrap(),
        ]);
        let zh = parse(&[
            "devsweep",
            "optimize",
            "list",
            "--format",
            "json",
            "--output",
            zh_path.to_str().unwrap(),
        ]);
        emit_list(&en, Locale::En).unwrap();
        emit_list(&zh, Locale::ZhCn).unwrap();
        let en_bytes = fs::read(&en_path).unwrap();
        assert_eq!(en_bytes, fs::read(&zh_path).unwrap());
        let document: serde_json::Value = serde_json::from_slice(&en_bytes).unwrap();
        assert_eq!(document["command"], "optimize.list");
        assert_eq!(document["data"]["catalogue_version"], 2);
        let entries = document["data"]["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 20);
        assert_eq!(entries[0]["id"], "dns.flush");
        assert_eq!(entries[0]["action_class"], "execute");
        assert_eq!(entries[14]["id"], "maintenance.disk_health");
        assert_eq!(entries[14]["action_class"], "observe");
        assert_eq!(entries[15]["id"], "maintenance.update_cache");
        assert_eq!(entries[15]["action_class"], "guidance");
        let hostile = serde_json::to_string(&entries).unwrap();
        assert!(!hostile.contains("program"));
        assert!(!hostile.contains("argv"));
    }

    #[test]
    fn plan_writes_versioned_single_id_json_and_rejects_selections() {
        let temp = TempDir::new().unwrap();
        let plan_path = temp.path().join("plan.json");
        let command = super::super::super::cli::OptimizePlanCommand {
            operation: vec!["dns.flush".to_string()],
            output: plan_path.clone(),
        };
        run_plan(&command).unwrap();
        let text = fs::read_to_string(&plan_path).unwrap();
        let document: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(document["version"], 1);
        assert_eq!(document["catalogue_version"], 1);
        assert_eq!(document["operation_id"], "dns.flush");
        assert!(!text.contains("program"));

        let hostile = super::super::super::cli::OptimizePlanCommand {
            operation: vec!["cmd.exe /c calc".to_string()],
            output: temp.path().join("hostile.json"),
        };
        let error = run_plan(&hostile).expect_err("hostile operation fails closed");
        assert_eq!(error.code, "invalid_optimize_selection");
        assert!(!temp.path().join("hostile.json").exists());

        let guidance = super::super::super::cli::OptimizePlanCommand {
            operation: vec!["guidance.drive_optimize".to_string()],
            output: temp.path().join("guidance.json"),
        };
        let error = run_plan(&guidance).expect_err("guidance never plans");
        assert_eq!(error.code, "invalid_optimize_selection");
        assert!(!temp.path().join("guidance.json").exists());

        let v2_path = temp.path().join("update-cache.json");
        run_plan(&super::super::super::cli::OptimizePlanCommand {
            operation: vec!["maintenance.update_cache".to_string()],
            output: v2_path.clone(),
        })
        .unwrap();
        let v2: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&v2_path).unwrap()).unwrap();
        assert_eq!(v2["catalogue_version"], 2);
        assert_eq!(v2["operation_id"], "maintenance.update_cache");
        assert_eq!(v2["action_class"], "guidance");
        let preview = parse(&[
            "devsweep",
            "optimize",
            "preview",
            "--plan",
            v2_path.to_str().unwrap(),
            "--format",
            "json",
        ]);
        let error = run(&preview, Locale::En).expect_err("guidance plan does not launch");
        assert_eq!(error.code, "invalid_optimize_selection");

        let health_path = temp.path().join("disk-health.json");
        let refused = run_plan(&super::super::super::cli::OptimizePlanCommand {
            operation: vec!["maintenance.disk_health".to_string()],
            output: health_path.clone(),
        })
        .expect_err("observe is not planable");
        assert_eq!(refused.code, "invalid_optimize_selection");
        assert!(!health_path.exists());
    }

    #[test]
    fn preview_is_locale_invariant_or_fails_closed_off_windows() {
        let temp = TempDir::new().unwrap();
        let plan_path = temp.path().join("plan.json");
        run_plan(&super::super::super::cli::OptimizePlanCommand {
            operation: vec!["dns.flush".to_string()],
            output: plan_path.clone(),
        })
        .unwrap();
        let en_path = temp.path().join("en.json");
        let zh_path = temp.path().join("zh.json");
        let en = parse(&[
            "devsweep",
            "optimize",
            "preview",
            "--plan",
            plan_path.to_str().unwrap(),
            "--format",
            "json",
            "--output",
            en_path.to_str().unwrap(),
        ]);
        let zh = parse(&[
            "devsweep",
            "optimize",
            "preview",
            "--plan",
            plan_path.to_str().unwrap(),
            "--format",
            "json",
            "--output",
            zh_path.to_str().unwrap(),
        ]);
        let Some(Command::Optimize(group)) = en.command.as_ref() else {
            panic!("optimize command");
        };
        let OptimizeCommand::Preview(en_command) = &group.command else {
            panic!("preview command");
        };
        match run_preview(en_command, Locale::En, &en) {
            Ok(()) => {
                let Some(Command::Optimize(group)) = zh.command.as_ref() else {
                    panic!("optimize command");
                };
                let OptimizeCommand::Preview(zh_command) = &group.command else {
                    panic!("preview command");
                };
                run_preview(zh_command, Locale::ZhCn, &zh).unwrap();
                let en_bytes = fs::read(&en_path).unwrap();
                assert_eq!(en_bytes, fs::read(&zh_path).unwrap());
                let text = String::from_utf8(en_bytes).unwrap();
                assert!(text.contains("sha256:"));
                assert!(!text.contains("ipconfig"));
                assert!(!text.contains("ms-settings"));
            }
            Err(error) => {
                // Non-Windows host: the live preflight fails closed before any
                // document is emitted.
                assert_eq!(error.code, "optimize_preflight_unavailable");
                assert!(!en_path.exists());
            }
        }
    }

    #[test]
    fn execution_machine_document_never_claims_settings_completion() {
        let temp = TempDir::new().unwrap();
        let output = temp.path().join("result.json");
        let cli = parse(&[
            "devsweep",
            "optimize",
            "run",
            "--plan",
            "fixture.json",
            "--preview-digest",
            &format!("sha256:{}", "3".repeat(64)),
            "--confirm",
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]);
        write_envelope(
            &cli,
            "optimize.run",
            "succeeded",
            serde_json::to_value(report(MaintenanceExecutionOutcome::Launched)).unwrap(),
        )
        .unwrap();
        let text = fs::read_to_string(&output).unwrap();
        assert!(text.contains("launched"));
        assert!(!text.contains("completed"));
        assert!(!text.contains("\"reversible\":"));
    }

    #[test]
    fn plan_error_mapping_is_typed_by_exit_class() {
        let cases = [
            OptimizePlanError::UnsupportedPlanVersion(9),
            OptimizePlanError::UnsupportedCatalogueVersion(9),
            OptimizePlanError::DigestMismatch,
            OptimizePlanError::UnknownOperation("x".to_string()),
            OptimizePlanError::GuidanceNotExecutable("x".to_string()),
            OptimizePlanError::ObserveNotPlanable("maintenance.disk_health".to_string()),
            OptimizePlanError::PrecheckRefused {
                operation_id: "maintenance.retrim".to_string(),
                reason: PrecheckReason::UacDeclined,
            },
            OptimizePlanError::PlatformUnsupported,
            OptimizePlanError::OsBuildUnavailable,
            OptimizePlanError::BuildUnsupported { build: 1, floor: 2 },
            OptimizePlanError::ResolverUnavailable,
        ];
        for error in cases {
            let mapped = map_plan_error(error.clone());
            match error {
                OptimizePlanError::UnknownOperation(_)
                | OptimizePlanError::GuidanceNotExecutable(_)
                | OptimizePlanError::ObserveNotPlanable(_) => {
                    assert_eq!(mapped.code, "invalid_optimize_selection")
                }
                OptimizePlanError::PrecheckRefused { reason, .. } => {
                    assert_eq!(mapped.code, reason.code())
                }
                OptimizePlanError::PlatformUnsupported
                | OptimizePlanError::OsBuildUnavailable
                | OptimizePlanError::BuildUnsupported { .. }
                | OptimizePlanError::ResolverUnavailable => {
                    assert_eq!(mapped.code, "optimize_preflight_unavailable")
                }
                _ => assert_eq!(mapped.code, "invalid_optimize_authority"),
            }
        }
    }

    #[test]
    fn ordered_batch_cli_plan_preview_and_run_report_each_item_and_partial_failure() {
        let temp = TempDir::new().unwrap();
        let plan_path = temp.path().join("plan.json");
        let path = plan_path.to_str().unwrap();
        let ids = ["maintenance.clock_probe", "maintenance.retrim", "dns.flush"];
        let cli = parse(&[
            "devsweep",
            "optimize",
            "plan",
            "--operation",
            ids[0],
            "--operation",
            ids[1],
            "--operation",
            ids[2],
            "--output",
            path,
        ]);
        run(&cli, Locale::En).unwrap();
        let SavedPlan::Batch(plan) = load_plan(&plan_path).unwrap() else {
            panic!("batch expected")
        };
        assert_eq!(
            plan.operations
                .iter()
                .map(|i| i.operation_id.as_str())
                .collect::<Vec<_>>(),
            ids
        );
        let executor =
            MaintenanceExecutor::isolated_batch_fixture(&temp.path().join("audit/optimize.jsonl"));
        let preview_path = temp.path().join("preview.json");
        let cli = parse(&[
            "devsweep",
            "optimize",
            "preview",
            "--plan",
            path,
            "--format",
            "json",
            "--output",
            preview_path.to_str().unwrap(),
        ]);
        batch_preview(&executor, &plan, &cli, Locale::ZhCn).unwrap();
        let preview: serde_json::Value =
            serde_json::from_slice(&fs::read(preview_path).unwrap()).unwrap();
        let digest = preview["data"]["digest"].as_str().unwrap();
        let output = temp.path().join("results.json");
        let cli = parse(&[
            "devsweep",
            "optimize",
            "run",
            "--plan",
            path,
            "--preview-digest",
            digest,
            "--confirm",
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]);
        let Some(Command::Optimize(group)) = &cli.command else {
            unreachable!()
        };
        let OptimizeCommand::Run(command) = &group.command else {
            unreachable!()
        };
        let stale = parse(&[
            "devsweep",
            "optimize",
            "run",
            "--plan",
            path,
            "--preview-digest",
            &format!("sha256:{}", "0".repeat(64)),
            "--confirm",
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]);
        let Some(Command::Optimize(group)) = &stale.command else {
            unreachable!()
        };
        let OptimizeCommand::Run(stale_command) = &group.command else {
            unreachable!()
        };
        let refusal = batch_run(&executor, &plan, stale_command, &stale, Locale::En).unwrap_err();
        assert_eq!(refusal.exit, ExitClass::InvalidAuthority);
        assert!(!output.exists(), "preflight must not reserve an empty file");
        assert_eq!(
            batch_run(&executor, &plan, command, &cli, Locale::En)
                .unwrap_err()
                .exit,
            ExitClass::Failed
        );
        let result: serde_json::Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
        let outcomes = result["data"]["outcomes"].as_array().unwrap();
        assert_eq!(
            outcomes
                .iter()
                .map(|r| r["status"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["failed", "skipped", "succeeded"]
        );
        assert_eq!(outcomes[1]["reason"]["detail"], "uac_declined");
        assert!(
            Cli::try_parse_from([
                "devsweep",
                "optimize",
                "run",
                "--plan",
                path,
                "--preview-digest",
                digest
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from(["devsweep", "optimize", "run", "--plan", path, "--confirm"])
                .is_err()
        );
    }

    #[test]
    fn hostile_plan_fields_fail_closed_without_echoing_payloads() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("hostile.json");
        fs::write(
            &path,
            "{\"version\":1,\"catalogue_version\":1,\"operation_id\":\"dns.flush\",\
             \"program\":\"cmd.exe\",\"argv\":[\"/c\",\"calc\"]}",
        )
        .unwrap();
        let error = load_plan(&path).expect_err("unknown executable fields fail closed");
        assert_eq!(error.code, "invalid_optimize_plan");
        assert!(!error.message.contains("cmd.exe"));
        assert!(!error.message.contains("calc"));
    }
}
