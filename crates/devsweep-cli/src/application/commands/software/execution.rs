//! Frozen-grammar Software preview and current-user MSIX/MSI uninstall handlers.

use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use devsweep_core::software::{
    MsiWaitProgress, SoftwareAuditError, SoftwareExecutionError, SoftwareExecutionOutcome,
    SoftwareExecutionReportV1, SoftwareExecutionRequest, SoftwareExecutor, SoftwareInventorySource,
    SoftwarePreviewV1, SoftwareSelectionPlanV1, inventory_software, preview_selection_plan_live,
};

use super::super::super::{
    cli::{Cli, PlanExecutionCommand, PlanPresentationCommand},
    output::{
        ApplicationError, ExitClass, OutputSink, ResultFormat, preflight_action_output, write_json,
    },
};
use crate::i18n::Locale;

#[cfg(test)]
pub(super) struct Route;

pub(super) fn run_preview(
    command: &PlanPresentationCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    run_preview_with(command, locale, cli, |plan| {
        let live = inventory_software(SoftwareInventorySource::All, None).map_err(|error| {
            ApplicationError::new(
                ExitClass::Unavailable,
                "software_revalidation_unavailable",
                format!("Software live revalidation failed: {error:#}"),
            )
        })?;
        preview_selection_plan_live(plan, &live, unix_ms(SystemTime::now()))
            .map_err(super::inventory::map_plan_error)
    })
}

fn run_preview_with(
    command: &PlanPresentationCommand,
    locale: Locale,
    cli: &Cli,
    preview: impl FnOnce(&SoftwareSelectionPlanV1) -> Result<SoftwarePreviewV1, ApplicationError>,
) -> Result<(), ApplicationError> {
    let plan = load_plan(&command.plan)?;
    let preview = preview(&plan)?;
    emit_preview(cli, locale, &preview)
}

pub(super) fn run_uninstall(
    command: &PlanExecutionCommand,
    locale: Locale,
    cli: &Cli,
) -> Result<(), ApplicationError> {
    run_uninstall_with(command, locale, cli, |request, progress| {
        #[cfg(windows)]
        let mut console = super::msi_console::WaitCancellation::default();
        #[cfg(windows)]
        let request = SoftwareExecutionRequest {
            cancel: Some(console.flag.clone()),
            ..request
        };
        SoftwareExecutor::default().execute_with_msi_progress(request, |event| {
            #[cfg(windows)]
            console.observe(event);
            progress(event);
        })
    })
}

fn run_uninstall_with(
    command: &PlanExecutionCommand,
    locale: Locale,
    cli: &Cli,
    execute: impl FnOnce(
        SoftwareExecutionRequest<'_>,
        &mut dyn FnMut(MsiWaitProgress),
    ) -> Result<SoftwareExecutionReportV1, SoftwareExecutionError>,
) -> Result<(), ApplicationError> {
    if !command.confirm {
        return Err(ApplicationError::usage(
            "confirmation_required",
            "Software uninstall requires --confirm",
        ));
    }
    let plan = load_plan(&command.plan)?;
    preflight_action_output(cli.output_path())?;
    let report = execute(
        SoftwareExecutionRequest {
            plan: &plan,
            expected_preview_digest: &command.preview_digest,
            confirmed: command.confirm,
            cancel: None,
        },
        &mut |event| {
            if let MsiWaitProgress::Waiting(elapsed) = event
                && cli.result_format() == ResultFormat::Human
            {
                let message = crate::i18n::catalogue(locale)
                    .render(
                        "software.v1.msi.waiting",
                        &[("seconds", &elapsed.as_secs().to_string())],
                        None,
                    )
                    .expect("validated MSI wait catalogue");
                eprintln!("{message}");
            }
        },
    )
    .map_err(|error| {
        map_execution_error(
            error,
            if cli.result_format() == ResultFormat::Human {
                locale
            } else {
                Locale::En
            },
        )
    })?;
    emit_execution(cli, locale, &report)?;

    if report
        .outcomes
        .iter()
        .all(|outcome| outcome.outcome == SoftwareExecutionOutcome::CanceledBeforeStart)
    {
        return Err(ApplicationError::after_output(
            ExitClass::CanceledBeforeDispatch,
            "software_canceled_before_start",
            "Software uninstall was canceled before dispatch",
        ));
    }
    if !report.succeeded() {
        return Err(ApplicationError::after_output(
            ExitClass::Failed,
            "software_uninstall_not_removed",
            "Software uninstall did not prove removal",
        ));
    }
    Ok(())
}

fn load_plan(path: &Path) -> Result<SoftwareSelectionPlanV1, ApplicationError> {
    let bytes = fs::read(path).map_err(|error| {
        ApplicationError::failed(
            "software_plan_read_failed",
            format!("failed to read Software plan {}: {error}", path.display()),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        ApplicationError::failed(
            "invalid_software_plan",
            format!("failed to decode Software plan {}: {error}", path.display()),
        )
    })
}

fn emit_preview(
    cli: &Cli,
    locale: Locale,
    preview: &SoftwarePreviewV1,
) -> Result<(), ApplicationError> {
    match cli.result_format() {
        ResultFormat::Human => {
            let text = super::super::super::presentation::software::preview(locale, preview)
                .map_err(|error| {
                    ApplicationError::failed("catalogue_render_failed", error.to_string())
                })?;
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "software.preview",
            "succeeded",
            serde_json::to_value(preview).map_err(|error| {
                ApplicationError::failed("output_serialize_failed", error.to_string())
            })?,
        ),
    }
}

fn emit_execution(
    cli: &Cli,
    locale: Locale,
    report: &SoftwareExecutionReportV1,
) -> Result<(), ApplicationError> {
    let outcome = if report.succeeded() {
        "succeeded"
    } else if report
        .outcomes
        .iter()
        .all(|item| item.outcome == SoftwareExecutionOutcome::CanceledBeforeStart)
    {
        "canceled_before_start"
    } else {
        "failed"
    };
    match cli.result_format() {
        ResultFormat::Human => {
            let text = super::super::super::presentation::software::execution(locale, report)
                .map_err(|error| {
                    ApplicationError::failed("catalogue_render_failed", error.to_string())
                })?;
            write_human(cli, &text)
        }
        _ => write_envelope(
            cli,
            "software.uninstall",
            outcome,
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

fn map_execution_error(error: SoftwareExecutionError, locale: Locale) -> ApplicationError {
    match error {
        SoftwareExecutionError::Plan(error) => super::inventory::map_plan_error(error),
        SoftwareExecutionError::ConfirmationRequired => ApplicationError::usage(
            "confirmation_required",
            "Software uninstall requires --confirm",
        ),
        SoftwareExecutionError::MsiWaitTimedOut | SoftwareExecutionError::MsiWaitUnavailable => {
            let (code, key) = if matches!(error, SoftwareExecutionError::MsiWaitTimedOut) {
                ("msi_wait_timed_out", "software.v1.msi.wait_timeout")
            } else {
                ("msi_wait_unavailable", "software.v1.msi.wait_unavailable")
            };
            ApplicationError::new(
                ExitClass::Unavailable,
                code,
                crate::i18n::catalogue(locale)
                    .render(key, &[], None)
                    .expect("validated MSI wait catalogue"),
            )
        }
        SoftwareExecutionError::LiveRevalidationUnavailable => ApplicationError::new(
            ExitClass::Unavailable,
            "software_revalidation_unavailable",
            error.to_string(),
        ),
        SoftwareExecutionError::Audit(SoftwareAuditError::LockUnavailable(_))
        | SoftwareExecutionError::Audit(SoftwareAuditError::LocalAppDataUnavailable) => {
            ApplicationError::new(
                ExitClass::Unavailable,
                "software_audit_unavailable",
                error.to_string(),
            )
        }
        SoftwareExecutionError::AuditAfterDispatch(_) => {
            ApplicationError::failed("software_unknown_after_dispatch", error.to_string())
        }
        SoftwareExecutionError::Audit(_)
        | SoftwareExecutionError::PermitPoisoned
        | SoftwareExecutionError::CrashInjected(_) => {
            ApplicationError::failed("software_execution_failed", error.to_string())
        }
    }
}

fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |duration| {
        u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use devsweep_core::software::{
        SoftwareActionClass, SoftwareEligibilityReason, SoftwareIdentity, SoftwarePreviewItemV1,
        SoftwareRebootEvidence, SoftwareScope,
    };
    use tempfile::TempDir;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).expect("software CLI parses")
    }

    fn preview() -> SoftwarePreviewV1 {
        SoftwarePreviewV1 {
            version: 1,
            inventory_fingerprint: format!("sha256:{}", "1".repeat(64)),
            irreversible: true,
            selected: vec![SoftwarePreviewItemV1 {
                id: "software:v1:msix:fixture".to_string(),
                identity: SoftwareIdentity::Msix {
                    package_full_name: "Fixture_1.0.0.0_x64__publisher".to_string(),
                },
                action_class: SoftwareActionClass::RemoveCurrentUserMsix,
                scope: SoftwareScope::CurrentUser,
                eligibility: SoftwareEligibilityReason::EligibleCurrentUserMsix,
                strategy_token: format!("software-token:sha256:{}", "2".repeat(64)),
            }],
            digest: format!("sha256:{}", "3".repeat(64)),
        }
    }

    #[test]
    fn preview_machine_document_is_locale_invariant_and_irreversible() {
        let temp = TempDir::new().unwrap();
        let en_path = temp.path().join("en.json");
        let zh_path = temp.path().join("zh.json");
        let en = parse(&[
            "devsweep",
            "software",
            "preview",
            "--plan",
            "fixture.json",
            "--format",
            "json",
            "--output",
            en_path.to_str().unwrap(),
        ]);
        let zh = parse(&[
            "devsweep",
            "software",
            "preview",
            "--plan",
            "fixture.json",
            "--format",
            "json",
            "--output",
            zh_path.to_str().unwrap(),
        ]);
        emit_preview(&en, Locale::En, &preview()).unwrap();
        emit_preview(&zh, Locale::ZhCn, &preview()).unwrap();
        let en_bytes = fs::read(&en_path).unwrap();
        assert_eq!(en_bytes, fs::read(&zh_path).unwrap());
        let document: serde_json::Value = serde_json::from_slice(&en_bytes).unwrap();
        assert_eq!(document["data"]["irreversible"], true);
        assert_eq!(
            document["data"]["selected"][0]["identity"]["source"],
            "msix"
        );
        assert!(
            !String::from_utf8(en_bytes)
                .unwrap()
                .contains("UninstallString")
        );
    }

    #[test]
    fn hostile_plan_fields_fail_closed_before_any_live_or_adapter_call() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("hostile.json");
        fs::write(
            &path,
            format!(
                "{{\"version\":1,\"inventory_fingerprint\":\"sha256:{}\",\"inventory_observed_at_unix_ms\":1,\"expires_at_unix_ms\":2,\"selected_ids\":[\"x\"],\"UninstallString\":\"cmd.exe /c calc\",\"argv\":[\"hostile\"]}}",
                "1".repeat(64)
            ),
        )
        .unwrap();
        let error = load_plan(&path).expect_err("unknown executable fields fail closed");
        assert_eq!(error.code, "invalid_software_plan");
        assert!(!error.message.contains("cmd.exe"));
        assert!(!error.message.contains("Remove-Item"));
    }

    #[test]
    fn execution_machine_document_never_uses_partial_or_reversible() {
        let temp = TempDir::new().unwrap();
        let output = temp.path().join("result.json");
        let cli = parse(&[
            "devsweep",
            "software",
            "uninstall",
            "--plan",
            "fixture.json",
            "--preview-digest",
            &format!("sha256:{}", "4".repeat(64)),
            "--confirm",
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]);
        let report = SoftwareExecutionReportV1 {
            version: 1,
            irreversible: true,
            outcomes: vec![devsweep_core::software::SoftwareActionOutcomeV1 {
                msi: None,
                operation_id: "op".to_string(),
                software_id: "software:v1:msix:fixture".to_string(),
                outcome: SoftwareExecutionOutcome::UnknownAfterDispatch,
                installed_state: None,
                reboot_evidence: SoftwareRebootEvidence::None,
                error_code: None,
                irreversible: true,
            }],
        };
        emit_execution(&cli, Locale::En, &report).unwrap();
        let text = fs::read_to_string(output).unwrap();
        assert!(!text.contains("partial"));
        assert!(!text.contains("\"reversible\":"));
        assert!(text.contains("unknown_after_dispatch"));
    }

    #[test]
    fn emitted_failure_uses_one_machine_document_and_preserves_failed_exit() {
        let error = ApplicationError::after_output(
            ExitClass::Failed,
            "software_uninstall_not_removed",
            "not removed",
        );
        assert_eq!(
            error.delivery,
            crate::application::output::ErrorDelivery::AlreadyEmitted
        );
        assert_eq!(error.exit, ExitClass::Failed);
    }
}

#[cfg(test)]
mod msi_contract_tests {
    use super::*;
    use crate::application::cli::{Command, SoftwareCommand};
    use clap::Parser;
    use devsweep_core::software::{
        MsiExecutionEvidenceV1, MsiProcessEvidenceV1, SoftwareActionOutcomeV1,
        SoftwareInstalledState, SoftwareRebootEvidence,
    };
    use tempfile::TempDir;

    fn plan() -> SoftwareSelectionPlanV1 {
        SoftwareSelectionPlanV1 {
            version: 1,
            inventory_fingerprint: format!("sha256:{}", "a".repeat(64)),
            inventory_observed_at_unix_ms: 1,
            expires_at_unix_ms: 900001,
            selected_ids: vec!["software:v1:msi:fixture".to_string()],
        }
    }
    fn report() -> SoftwareExecutionReportV1 {
        SoftwareExecutionReportV1 {
            version: 1,
            irreversible: true,
            outcomes: vec![SoftwareActionOutcomeV1 {
                msi: Some(MsiExecutionEvidenceV1 {
                    user_sid: "S-1-5-21-100".to_string(),
                    process: Some(MsiProcessEvidenceV1 {
                        exit_code: Some(1641),
                        interruption: None,
                    }),
                }),
                operation_id: "msi-op".to_string(),
                software_id: "software:v1:msi:fixture".to_string(),
                outcome: SoftwareExecutionOutcome::RebootRequired,
                installed_state: Some(SoftwareInstalledState::Present),
                reboot_evidence: SoftwareRebootEvidence::Required,
                error_code: None,
                irreversible: true,
            }],
        }
    }
    #[test]
    fn msi_handlers_forward_saved_plan_digest_and_confirmation_without_an_env_override() {
        let temp = TempDir::new().unwrap();
        let input = temp.path().join("plan.json");
        let output = temp.path().join("result.json");
        fs::write(&input, serde_json::to_vec(&plan()).unwrap()).unwrap();
        let digest = format!("sha256:{}", "b".repeat(64));
        let cli = Cli::try_parse_from([
            "devsweep",
            "software",
            "uninstall",
            "--plan",
            input.to_str().unwrap(),
            "--preview-digest",
            &digest,
            "--confirm",
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ])
        .unwrap();
        let Some(Command::Software(group)) = &cli.command else {
            panic!()
        };
        let SoftwareCommand::Uninstall(command) = &group.command else {
            panic!()
        };
        run_uninstall_with(command, Locale::En, &cli, |request, _| {
            assert!(request.confirmed);
            assert_eq!(request.expected_preview_digest, digest);
            assert_eq!(request.plan, &plan());
            Ok(report())
        })
        .unwrap();
        let result = fs::read(&output).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&result).unwrap();
        assert_eq!(value["command"], "software.uninstall");
        let conflict = run_uninstall_with(command, Locale::En, &cli, |_, _| {
            panic!("uninstall called with an occupied result path")
        })
        .unwrap_err();
        assert_eq!(conflict.code, "output_exists");
        assert_eq!(fs::read(&output).unwrap(), result);
        assert_eq!(
            value["data"]["outcomes"][0]["msi"]["process"]["exit_code"],
            1641
        );
        let mut rejected = Cli::try_parse_from([
            "devsweep",
            "software",
            "uninstall",
            "--plan",
            input.to_str().unwrap(),
            "--preview-digest",
            &digest,
            "--confirm",
        ])
        .unwrap();
        if let Some(Command::Software(group)) = &mut rejected.command
            && let SoftwareCommand::Uninstall(command) = &mut group.command
        {
            command.confirm = false;
        }
        let Some(Command::Software(group)) = &rejected.command else {
            panic!()
        };
        let SoftwareCommand::Uninstall(command) = &group.command else {
            panic!()
        };
        let error = run_uninstall_with(command, Locale::En, &rejected, |_, _| {
            panic!("unconfirmed handler called executor")
        })
        .unwrap_err();
        assert_eq!(error.code, "confirmation_required");
    }
    #[test]
    fn msi_result_is_bilingual_and_numeric_reboot_initiated_evidence_survives_closed_wire() {
        let en =
            super::super::super::super::presentation::software::execution(Locale::En, &report())
                .unwrap();
        let zh =
            super::super::super::super::presentation::software::execution(Locale::ZhCn, &report())
                .unwrap();
        assert!(en.contains("1641") && en.contains("already initiated"));
        assert!(zh.contains("1641") && zh.contains("已触发重启"));
        let mut value = serde_json::to_value(report()).unwrap();
        let decoded: SoftwareExecutionReportV1 = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(decoded, report());
        value["outcomes"][0]["msi"]["process"]["command"] = "forbidden".into();
        assert!(serde_json::from_value::<SoftwareExecutionReportV1>(value).is_err());
    }
}
