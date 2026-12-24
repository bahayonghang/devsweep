//! Software update check and saved single-package or batch plan, preview and execution.

use std::{fs, path::Path};

use devsweep_core::software::{
    SoftwareUpdateError, SoftwareUpdateOutcome, SoftwareUpdatePlanV1, SoftwareUpdatePreviewV1,
    SoftwareUpdateReportV1, SoftwareUpdatesV1, check_software_updates, execute_software_update,
    plan_software_update, preview_software_update,
};

use super::super::super::{
    cli::{
        Cli, SoftwareUpdatesCheckCommand, SoftwareUpdatesExecuteCommand,
        SoftwareUpdatesPlanCommand, SoftwareUpdatesPreviewCommand,
    },
    output::{
        ApplicationError, ExitClass, OutputSink, ResultFormat, from_domain_code,
        preflight_action_output, write_json,
    },
    presentation,
};
use crate::i18n::Locale;

#[cfg(test)]
pub(super) struct Route;

pub(super) fn run_check(
    command: &SoftwareUpdatesCheckCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    let inventory = match &command.inventory {
        Some(path) => Some(super::inventory::load_inventory(path)?),
        None => None,
    };
    let report = check_software_updates(inventory.as_ref(), None);
    emit(cli, locale, &report)
}

pub(super) fn run_plan(command: &SoftwareUpdatesPlanCommand) -> Result<(), ApplicationError> {
    if command.package_id.len() != command.source.len()
        || command.package_id.len() != command.version.len()
    {
        return Err(ApplicationError::usage(
            "invalid_plan",
            "each package requires an explicit source and available version",
        ));
    }
    if command.package_id.len() == 1 {
        let plan = plan_software_update(
            command.provider.as_os_str(),
            &command.package_id[0],
            &command.source[0],
            &command.version[0],
        )
        .map_err(map_update)?;
        return write_plan(&command.output, &plan);
    }
    let selections = command
        .package_id
        .iter()
        .zip(&command.source)
        .zip(&command.version)
        .map(
            |((id, source), version)| devsweep_core::software::UpdateSelection {
                package_id: id.clone(),
                source: source.clone(),
                available_version: version.clone(),
            },
        )
        .collect::<Vec<_>>();
    let plan = devsweep_core::software::plan_software_update_batch(
        command.provider.as_os_str(),
        &selections,
    )
    .map_err(map_update)?;
    write_plan(&command.output, &plan)
}

pub(super) fn run_preview(
    command: &SoftwareUpdatesPreviewCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    let plan = load_plan(&command.plan)?;
    let program = command.provider.as_os_str();
    match plan {
        SavedPlan::Single(plan) => {
            let preview = preview_software_update(program, &plan).map_err(map_update)?;
            emit_preview(cli, locale, &preview)
        }
        SavedPlan::Batch(plan) => {
            let preview = devsweep_core::software::preview_software_update_batch(program, &plan)
                .map_err(map_update)?;
            match cli.result_format() {
                ResultFormat::Human => {
                    let heading = match locale {
                        Locale::En => "Review updates",
                        Locale::ZhCn => "审阅更新",
                    };
                    let mut lines = vec![format!("{heading} ({})", preview.packages.len())];
                    for p in preview.packages {
                        lines.push(format!(
                            "{} · {} · {} → {}",
                            p.package_id, p.source, p.installed_version, p.available_version
                        ));
                    }
                    lines.push(preview.digest);
                    write_human(cli, &lines.join("\n"))
                }
                _ => write_envelope(
                    cli,
                    "software.updates.preview",
                    "succeeded",
                    serde_json::json!(preview),
                ),
            }
        }
    }
}

pub(super) fn run_execute(
    command: &SoftwareUpdatesExecuteCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    if !command.confirm {
        return Err(ApplicationError::usage(
            "confirmation_required",
            "package update requires explicit confirmation",
        ));
    }
    let plan = load_plan(&command.plan)?;
    preflight_action_output(cli.output_path())?;
    let plan = match plan {
        SavedPlan::Single(p) => p,
        SavedPlan::Batch(p) => return run_batch(command, cli, locale, &p),
    };
    let report = execute_software_update(
        command.provider.as_os_str(),
        &plan,
        &command.preview_digest,
        command.confirm,
    )
    .map_err(map_update)?;
    emit_report(cli, locale, &report)?;
    match report.outcome {
        SoftwareUpdateOutcome::Updated | SoftwareUpdateOutcome::RestartRequired => Ok(()),
        SoftwareUpdateOutcome::Failed => Err(ApplicationError::after_output(
            ExitClass::Failed,
            "update_failed",
            "package update failed",
        )),
        SoftwareUpdateOutcome::Unknown => Err(ApplicationError::after_output(
            ExitClass::Failed,
            "update_result_unknown",
            "package update result is unknown",
        )),
    }
}

fn run_batch(
    command: &SoftwareUpdatesExecuteCommand,
    cli: &Cli,
    locale: Locale,
    plan: &devsweep_core::software::SoftwareUpdatePlanV2,
) -> Result<(), ApplicationError> {
    #[cfg(windows)]
    let mut console = super::msi_console::WaitCancellation::default();
    #[cfg(windows)]
    let cancel = {
        console.install();
        console.flag.as_ref()
    };
    #[cfg(not(windows))]
    let cancel = &devsweep_core::process::FlagCancelObserver::default();
    let report = devsweep_core::software::execute_software_update_batch(
        command.provider.as_os_str(),
        plan,
        &command.preview_digest,
        command.confirm,
        cancel,
    )
    .map_err(map_update)?;
    emit_batch_report(cli, locale, &report)
}

fn emit_batch_report(
    cli: &Cli,
    locale: Locale,
    report: &devsweep_core::software::SoftwareUpdateReportV2,
) -> Result<(), ApplicationError> {
    use devsweep_core::software::UpdateBatchState;
    let failed = report.items.iter().any(|r| {
        matches!(
            r.state,
            UpdateBatchState::Unknown | UpdateBatchState::Failed
        )
    });
    let skipped = report
        .items
        .iter()
        .any(|r| r.state == UpdateBatchState::Skipped);
    let all_canceled = !report.items.is_empty()
        && report.items.iter().all(|item| {
            item.state == UpdateBatchState::Skipped
                && item.error_code.as_deref() == Some("canceled_before_start")
        });
    let outcome = if failed {
        "failed"
    } else if skipped {
        "partial"
    } else {
        "succeeded"
    };
    match cli.result_format() {
        ResultFormat::Human => {
            let mut lines = vec![format!(
                "{} {}",
                match locale {
                    Locale::En => "Update batch",
                    Locale::ZhCn => "更新批次",
                },
                report.batch_id
            )];
            for item in &report.items {
                let state = match (locale, item.state) {
                    (Locale::En, UpdateBatchState::Updated) => "Updated",
                    (Locale::ZhCn, UpdateBatchState::Updated) => "已更新",
                    (Locale::En, UpdateBatchState::Failed) => "Failed",
                    (Locale::ZhCn, UpdateBatchState::Failed) => "失败",
                    (Locale::En, UpdateBatchState::Skipped) => "Skipped",
                    (Locale::ZhCn, UpdateBatchState::Skipped) => "已跳过",
                    (Locale::En, UpdateBatchState::RestartRequired) => "Restart required",
                    (Locale::ZhCn, UpdateBatchState::RestartRequired) => "需要重启",
                    (Locale::En, _) => "Unknown after dispatch",
                    (Locale::ZhCn, _) => "派发后结果未知",
                };
                let reason = item
                    .error_code
                    .as_deref()
                    .map(|r| format!(" · {r}"))
                    .unwrap_or_default();
                lines.push(format!(
                    "{} · {} → {} · {state}{reason} · {}",
                    item.package.package_id,
                    item.package.installed_version,
                    item.package.available_version,
                    item.operation_id
                ));
            }
            write_human(cli, &lines.join("\n"))?;
        }
        _ => write_envelope(
            cli,
            "software.updates.execute",
            outcome,
            serde_json::json!(report),
        )?,
    }
    if failed {
        Err(ApplicationError::after_output(
            ExitClass::Failed,
            "update_failed",
            "one or more updates failed or have an unknown result",
        ))
    } else if all_canceled {
        Err(ApplicationError::after_output(
            ExitClass::CanceledBeforeDispatch,
            "canceled_before_start",
            "remaining updates were canceled",
        ))
    } else if skipped {
        Err(ApplicationError::after_output(
            ExitClass::Partial,
            "update_skipped",
            "one or more updates were skipped",
        ))
    } else {
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum SavedPlan {
    Single(SoftwareUpdatePlanV1),
    Batch(devsweep_core::software::SoftwareUpdatePlanV2),
}

fn load_plan(path: &Path) -> Result<SavedPlan, ApplicationError> {
    let bytes = fs::read(path).map_err(|error| {
        ApplicationError::failed(
            "plan_read_failed",
            format!("failed to read update plan {}: {error}", path.display()),
        )
    })?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ApplicationError::usage("invalid_plan", "update plan is invalid"))
}

fn map_update(error: SoftwareUpdateError) -> ApplicationError {
    if matches!(error, SoftwareUpdateError::CanceledBeforeStart) {
        ApplicationError::new(
            ExitClass::CanceledBeforeDispatch,
            error.code(),
            error.to_string(),
        )
    } else if matches!(
        error,
        SoftwareUpdateError::ProviderMissing | SoftwareUpdateError::UnsupportedProvider
    ) {
        ApplicationError::new(ExitClass::Unavailable, error.code(), error.to_string())
    } else {
        from_domain_code(error.code(), error.to_string())
    }
}

fn write_plan(path: &Path, plan: &impl serde::Serialize) -> Result<(), ApplicationError> {
    let mut sink = OutputSink::open(Some(path))?;
    let mut bytes = serde_json::to_vec_pretty(plan)
        .map_err(|error| ApplicationError::failed("output_serialize_failed", error.to_string()))?;
    bytes.push(b'\n');
    sink.write_all(&bytes)
        .map_err(|error| ApplicationError::failed("output_write_failed", error.to_string()))
}

fn emit_preview(
    cli: &Cli,
    locale: Locale,
    preview: &SoftwareUpdatePreviewV1,
) -> Result<(), ApplicationError> {
    match cli.result_format() {
        ResultFormat::Human => {
            let text =
                presentation::software::update_preview(locale, preview).map_err(|error| {
                    ApplicationError::failed("catalogue_render_failed", error.to_string())
                })?;
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "software.updates.preview",
            "succeeded",
            serde_json::to_value(preview).map_err(|error| {
                ApplicationError::failed("output_serialize_failed", error.to_string())
            })?,
        ),
    }
}

fn emit_report(
    cli: &Cli,
    locale: Locale,
    report: &SoftwareUpdateReportV1,
) -> Result<(), ApplicationError> {
    let outcome = match report.outcome {
        SoftwareUpdateOutcome::Updated => "succeeded",
        SoftwareUpdateOutcome::RestartRequired => "restart_required",
        SoftwareUpdateOutcome::Failed => "failed",
        SoftwareUpdateOutcome::Unknown => "unknown",
    };
    match cli.result_format() {
        ResultFormat::Human => {
            let text = presentation::software::update_report(locale, report).map_err(|error| {
                ApplicationError::failed("catalogue_render_failed", error.to_string())
            })?;
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "software.updates.execute",
            outcome,
            serde_json::to_value(report).map_err(|error| {
                ApplicationError::failed("output_serialize_failed", error.to_string())
            })?,
        ),
    }
}

fn emit(cli: &Cli, locale: Locale, report: &SoftwareUpdatesV1) -> Result<(), ApplicationError> {
    match cli.result_format() {
        ResultFormat::Human => {
            let text = presentation::software::updates(locale, report).map_err(|error| {
                ApplicationError::failed("catalogue_render_failed", error.to_string())
            })?;
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "software.updates.check",
            "succeeded",
            serde_json::to_value(report).map_err(|error| {
                ApplicationError::failed("output_serialize_failed", error.to_string())
            })?,
        ),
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
            "warnings": [],
            "error": null
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use devsweep_core::software::SoftwareUpdatesReason;
    use std::fs;
    use tempfile::TempDir;

    fn parse(args: &[&str]) -> Cli {
        let cli = Cli::try_parse_from(args).expect("updates command parses");
        cli.validate().expect("updates command validates");
        cli
    }

    #[test]
    fn batch_cancel_exit_preserves_the_dispatched_item_and_remaining_json() {
        assert_eq!(
            map_update(SoftwareUpdateError::CanceledBeforeStart)
                .exit
                .code(),
            130
        );
        for (state, err, expected) in [
            ("skipped", Some("canceled_before_start"), 130),
            ("updated", None, 5),
            ("restart_required", None, 5),
            ("failed", Some("update_failed"), 6),
            ("unknown", Some("unknown_after_dispatch"), 6),
        ] {
            let fixture = TempDir::new().unwrap();
            let output = fixture.path().join("out.json");
            let cli = parse(&[
                "devsweep",
                "software",
                "updates",
                "check",
                "--format",
                "json",
                "--output",
                output.to_str().unwrap(),
            ]);
            let make_item = |op, id, state, reason: Option<&str>| {
                serde_json::json!({
                    "operation_id": op, "package": {"package_id": id, "source":"winget",
                        "installed_version":"1", "available_version":"2"},
                    "state":state, "error_code": reason,
                })
            };
            let report = serde_json::from_value(serde_json::json!({
                "version":2, "batch_id":"reviewed",
                "items":[make_item("first", "Package.A", state, err),
                    make_item("next", "Package.B", "skipped", Some("canceled_before_start"))],
            }))
            .unwrap();
            let error = emit_batch_report(&cli, Locale::En, &report).unwrap_err();
            assert_eq!(error.exit.code(), expected);
            assert_eq!(
                error.delivery,
                crate::application::output::ErrorDelivery::AlreadyEmitted
            );
            let json: serde_json::Value =
                serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
            assert_eq!(json["command"], "software.updates.execute");
            assert_eq!(json["data"], serde_json::to_value(&report).unwrap());
            use crate::application::output::test_channel::{self, Fault};
            for format in ["human", "json"] {
                let cli = parse(&[
                    "devsweep",
                    "software",
                    "updates",
                    "execute",
                    "--plan",
                    "batch.json",
                    "--confirm",
                    "--preview-digest",
                    &format!("sha256:{}", "0".repeat(64)),
                    "--format",
                    format,
                ]);
                let error = test_channel::with(Fault::ClosedOnWrite, || {
                    emit_batch_report(&cli, Locale::En, &report)
                })
                .unwrap_err();
                assert_eq!(error.exit.code(), expected, "{state} {format}");
                assert_eq!(
                    error.delivery,
                    crate::application::output::ErrorDelivery::AlreadyEmitted
                );
            }
        }
    }

    #[test]
    fn missing_inventory_fails_before_a_winget_probe() {
        let fixture = TempDir::new().unwrap();
        let missing = fixture.path().join("missing.json");
        let output = fixture.path().join("out.json");
        let cli = parse(&[
            "devsweep",
            "software",
            "updates",
            "check",
            "--inventory",
            missing.to_str().unwrap(),
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]);
        let super::super::super::super::cli::Command::Software(group) =
            cli.command.as_ref().unwrap()
        else {
            panic!("software");
        };
        let super::super::super::super::cli::SoftwareCommand::Updates(group) = &group.command
        else {
            panic!("updates");
        };
        let super::super::super::super::cli::SoftwareUpdatesCommand::Check(command) =
            &group.command
        else {
            panic!("check");
        };
        let error = run_check(command, Locale::En, &cli).expect_err("missing inventory");
        assert_eq!(error.code, "inventory_read_failed");
        assert_eq!(
            error.exit,
            super::super::super::super::output::ExitClass::Failed
        );
        assert!(!output.exists());
    }

    #[test]
    fn unavailable_winget_shape_stays_in_the_json_data() {
        let fixture = TempDir::new().unwrap();
        let output = fixture.path().join("out.json");
        let cli = parse(&[
            "devsweep",
            "software",
            "updates",
            "check",
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]);
        let report = SoftwareUpdatesV1::Unavailable {
            version: 1,
            observed_at_unix_ms: 7,
            reason_code: SoftwareUpdatesReason::WingetMissing,
        };
        emit(&cli, Locale::En, &report).unwrap();
        emit(&cli, Locale::ZhCn, &report).expect_err("second write collides");
        let document: serde_json::Value =
            serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(document["command"], "software.updates.check");
        assert_eq!(document["outcome"], "succeeded");
        assert_eq!(document["data"], serde_json::to_value(&report).unwrap());
    }
}
