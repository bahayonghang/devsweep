//! Deterministic adapter for isolated CLI and native-window acceptance.
use super::{
    LivePreflight, MaintenanceCatalogueEntryV1, MaintenanceExecutor, OptimizeAuditErrorCode,
    OptimizePlanError, PrecheckReason, ResolvedMaintenanceAction, ValidatedMaintenanceAction,
    execution::{AdapterEvidence, DispatchTiming, MaintenanceDispatch},
    maintenance::{DeadStartupDeletion, DeadStartupKind},
};
use crate::process::FlagCancelObserver;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
struct Isolated;
impl LivePreflight for Isolated {
    fn resolve(
        &self,
        entry: &MaintenanceCatalogueEntryV1,
    ) -> Result<ResolvedMaintenanceAction, OptimizePlanError> {
        if let Some((uri, observed_build)) = super::catalogue::settings_handoff(entry.id) {
            return Ok(ResolvedMaintenanceAction::SettingsHandoff {
                uri,
                observed_build,
            });
        }
        match entry.id {
            "dns.flush" | "maintenance.clock_probe" => {
                Ok(ResolvedMaintenanceAction::NativeCommand {
                    program: PathBuf::from("isolated-unlaunchable"),
                    argv: vec![entry.id.to_string()],
                })
            }
            _ => Err(OptimizePlanError::PrecheckRefused {
                operation_id: entry.id.to_string(),
                reason: PrecheckReason::UacDeclined,
            }),
        }
    }
}
struct Observed<F>(F);

impl<F: Send + Sync> LivePreflight for Observed<F> {
    fn resolve(
        &self,
        entry: &MaintenanceCatalogueEntryV1,
    ) -> Result<ResolvedMaintenanceAction, OptimizePlanError> {
        match entry.id {
            "maintenance.clock_sync" => Err(OptimizePlanError::PrecheckRefused {
                operation_id: entry.id.into(),
                reason: PrecheckReason::Cooldown,
            }),
            "maintenance.image_scan" => Ok(ResolvedMaintenanceAction::NativeCommand {
                program: PathBuf::from("isolated-unlaunchable"),
                argv: vec![entry.id.into()],
            }),
            super::catalogue::MAINTENANCE_DEAD_STARTUP_ID => {
                Ok(ResolvedMaintenanceAction::DeadStartup {
                    backup_path: "isolated-startup.reg".into(),
                    backup_body: "; isolated fixture".into(),
                    deletions: vec![DeadStartupDeletion {
                        name: "Atlas".into(),
                        kind: DeadStartupKind::StartupLink,
                        target: "missing-atlas.exe".into(),
                        link_path: Some("Atlas.lnk".into()),
                    }],
                    skip_names: Vec::new(),
                })
            }
            _ => Isolated.resolve(entry),
        }
    }
}

impl<F: Fn(&str) + Send + Sync> MaintenanceDispatch for Observed<F> {
    fn dispatch(
        &self,
        action: &ValidatedMaintenanceAction,
        cancel: Option<&Arc<FlagCancelObserver>>,
        timing: DispatchTiming,
    ) -> AdapterEvidence {
        (self.0)(&action.operation_id);
        if action.operation_id == "maintenance.image_scan" {
            return AdapterEvidence::unfinished(OptimizeAuditErrorCode::AdapterTimedOut);
        }
        Isolated.dispatch(action, cancel, timing)
    }
}

impl MaintenanceDispatch for Isolated {
    fn dispatch(
        &self,
        action: &ValidatedMaintenanceAction,
        _: Option<&Arc<FlagCancelObserver>>,
        _: DispatchTiming,
    ) -> AdapterEvidence {
        if action.operation_id == "maintenance.clock_probe" {
            AdapterEvidence::failure(OptimizeAuditErrorCode::AdapterOperationFailed)
        } else {
            AdapterEvidence::success()
        }
    }
}
impl MaintenanceExecutor {
    /// Observe or pause synthetic dispatches without replacing their outcomes.
    pub fn observed_batch_fixture(
        audit_path: &Path,
        observe: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        let adapter = Arc::new(Observed(observe));
        Self::for_test(
            audit_path.to_owned(),
            adapter.clone(),
            adapter,
            DispatchTiming::default(),
        )
    }

    /// This fixture never delegates to a real preflight or dispatch implementation.
    pub fn isolated_batch_fixture(audit_path: &Path) -> Self {
        Self::for_test(
            audit_path.to_owned(),
            Arc::new(Isolated),
            Arc::new(Isolated),
            DispatchTiming::default(),
        )
    }
}
