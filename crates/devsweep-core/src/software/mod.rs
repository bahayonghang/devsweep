//! Read-only Software V1 inventory and preview planning.
//!
//! This domain never creates a [`crate::model::CleanupPlan`] and never reads or
//! executes vendor uninstall command fields.

use std::{collections::BTreeMap, sync::Arc, thread, time::SystemTime};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use crate::digest_encoding::hex_digest;

use crate::process::FlagCancelObserver;

mod arp;
#[cfg(windows)]
pub(crate) use arp::registered_cache_install;
#[cfg(windows)]
pub(crate) use msix::registered_teams_package;
#[path = "execution/audit.rs"]
mod audit;
mod evidence;
mod execution;
mod file_authority;
mod launch;
mod leftovers;
mod model;
mod msi;
mod msi_authority;
mod msix;
mod plan;
mod startup;
mod steam;
mod updates;

pub use audit::{
    SoftwareSupportAuditRecordV1, SoftwareSupportLifecycleRecordV1, SoftwareSupportOperation,
    SoftwareSupportTerminalResult, UpdateBatchMember, UpdateBatchRecord, UpdateBatchState,
};
pub use evidence::validated_installed_on;
pub use execution::{
    AdapterOutcome, MSIX_CANCEL_GRACE, MSIX_MONITOR_TIMEOUT, MSIX_REQUERY_OFFSETS,
    MsiExecutionEvidenceV1, MsiInterruption, MsiProcessEvidenceV1, MsiWaitProgress,
    SOFTWARE_AUDIT_VERSION, SOFTWARE_EXECUTION_VERSION, SoftwareActionOutcomeV1,
    SoftwareAuditError, SoftwareAuditErrorCode, SoftwareAuditRecordV1, SoftwareAuditRequeryResult,
    SoftwareAuditStatusCode, SoftwareAuditTransition, SoftwareExecutionError,
    SoftwareExecutionOutcome, SoftwareExecutionReportV1, SoftwareExecutionRequest,
    SoftwareExecutor, SoftwareInstalledState, SoftwareRebootEvidence, ValidatedSoftwareAction,
    software_audit_v1_path,
};
pub use leftovers::{
    LeftoverRefusalReason, REGISTRY_RESIDUE_KEY_NAME, REGISTRY_RESIDUE_VERSION,
    SOFTWARE_LEFTOVER_VERSION, SoftwareLeftoverAppV1, SoftwareLeftoverCandidateV1,
    SoftwareLeftoverCertainty, SoftwareLeftoverError, SoftwareLeftoverExecutionRequest,
    SoftwareLeftoverLabelTrust, SoftwareLeftoverOrigin, SoftwareLeftoverOutcomeV1,
    SoftwareLeftoverPlanPreviewV1, SoftwareLeftoverPlanV1, SoftwareLeftoverPreviewV1,
    SoftwareLeftoverReadOnlyV1, SoftwareLeftoverReportV1, SoftwareLeftoverSelectionV1,
    SoftwareLeftoverStrictOutcome, SoftwareLeftoverStrictPreviewV1, SoftwareLeftoverStrictReportV1,
    SoftwareRegistryResiduePlanV1, SoftwareRegistryResiduePreviewV1,
    SoftwareRegistryResidueReportV1, SoftwareRegistryResidueRestorePlanV1,
    SoftwareRegistryResidueRestorePreviewV1, discover_software_leftovers, execute_registry_residue,
    execute_registry_residue_restore, execute_software_leftover_plan,
    execute_software_leftover_plan_with_output, execute_software_leftovers, plan_registry_residue,
    plan_registry_residue_restore, plan_software_leftovers, preview_registry_residue,
    preview_registry_residue_restore, preview_software_leftover_plan,
};
pub use model::{
    FixtureLaunch, FixtureLaunchKind, IconEvidenceV1, MsiContext, MsiRegistrationEvidenceV1,
    RegistryHive, RegistryView, SOFTWARE_INVENTORY_VERSION, SOFTWARE_PLAN_VERSION,
    SOFTWARE_PREVIEW_VERSION, SoftwareActionClass, SoftwareEligibility, SoftwareEligibilityReason,
    SoftwareEligibilityState, SoftwareEntryV1, SoftwareIdentity, SoftwareInventorySource,
    SoftwareInventoryV1, SoftwareLastUsedEvidence, SoftwareLastUsedReason, SoftwarePreviewItemV1,
    SoftwarePreviewV1, SoftwareScope, SoftwareSelectionPlanV1, SoftwareSizeBasis,
    SoftwareSizeEvidence, SoftwareSizeSourceCode, SoftwareSourceEvidence, SoftwareSourceId,
    SoftwareSourceState,
};
pub use plan::{
    SOFTWARE_INVENTORY_TTL_MS, SoftwarePlanError, build_selection_plan, preview_selection_plan,
    preview_selection_plan_live, validate_preview_digest,
};
pub use startup::{
    SOFTWARE_STARTUP_VERSION, STARTUP_FIXTURE_HIVE_VERSION, STARTUP_TOGGLE_PLAN_VERSION,
    SoftwareStartupEntryV1, SoftwareStartupError, SoftwareStartupListV1, SoftwareStartupLocation,
    SoftwareStartupSourceV1, SoftwareStartupState, SoftwareStartupToggle,
    SoftwareStartupToggleReportV1, SoftwareSupportErrorCode, SoftwareSupportOutcomeCode,
    StartupBackupV1, StartupFixtureClass, StartupFixtureEntryV1, StartupFixtureHiveV1,
    StartupHiveExecuteReportV1, StartupRestorePlanV1, StartupRestorePreviewV1,
    StartupStrictOutcome, StartupTogglePlanV1, StartupTogglePreviewV1, StartupToggleStrictReportV1,
    execute_startup_hive, execute_startup_restore, execute_startup_toggle, list_startup_entries,
    plan_startup_hive, plan_startup_restore, plan_startup_toggle, preview_startup_hive,
    preview_startup_restore, preview_startup_toggle, set_startup_enabled, startup_fixture_entry_id,
};
pub use updates::{
    PlannedUpdate, SOFTWARE_UPDATE_PLAN_VERSION, SOFTWARE_UPDATES_VERSION, SoftwareUpdateError,
    SoftwareUpdateOutcome, SoftwareUpdatePlanV1, SoftwareUpdatePlanV2, SoftwareUpdatePreviewV1,
    SoftwareUpdatePreviewV2, SoftwareUpdateReportV1, SoftwareUpdateReportV2, SoftwareUpdateRowV1,
    SoftwareUpdatesReason, SoftwareUpdatesV1, UpdateItemResult, UpdateSelection,
    check_software_updates, execute_software_update, execute_software_update_batch,
    execute_software_update_cancellable, plan_software_update, plan_software_update_batch,
    preview_software_update, preview_software_update_batch,
};

use model::{EligibilityFlags, SoftwareObservation};

/// Inventories the requested Software sources without creating cleanup authority.
pub fn inventory_software(
    source: SoftwareInventorySource,
    cancel: Option<&Arc<FlagCancelObserver>>,
) -> Result<SoftwareInventoryV1> {
    let observed_at_unix_ms = unix_ms(SystemTime::now());
    let collected = match source {
        SoftwareInventorySource::All => {
            overlapped_all_sources(observed_at_unix_ms, cancel.cloned())
        }
        SoftwareInventorySource::Arp => arp::inventory(observed_at_unix_ms),
        SoftwareInventorySource::Msi => msi::inventory(observed_at_unix_ms),
        SoftwareInventorySource::Msix => msix::inventory(observed_at_unix_ms, cancel.cloned()),
    };
    assemble_inventory(
        observed_at_unix_ms,
        collected.evidence,
        collected.observations,
    )
}

fn overlapped_all_sources(
    observed_at_unix_ms: u64,
    cancel: Option<Arc<FlagCancelObserver>>,
) -> SourceInventory {
    let arp_job = spawn_source("devsweep-software-arp", move || {
        arp::inventory(observed_at_unix_ms)
    });
    let msi_job = spawn_source("devsweep-software-msi", move || {
        msi::inventory(observed_at_unix_ms)
    });
    let msix = msix::inventory(observed_at_unix_ms, cancel);
    let arp = finish_source(
        arp_job,
        || arp::inventory(observed_at_unix_ms),
        failed_arp_inventory,
    );
    let msi = finish_source(
        msi_job,
        || msi::inventory(observed_at_unix_ms),
        failed_msi_inventory,
    );
    let mut merged = arp;
    merged.evidence.extend(msi.evidence);
    merged.observations.extend(msi.observations);
    merged.evidence.extend(msix.evidence);
    merged.observations.extend(msix.observations);
    merged
}

fn spawn_source(
    name: &str,
    job: impl FnOnce() -> SourceInventory + Send + 'static,
) -> Option<thread::JoinHandle<SourceInventory>> {
    thread::Builder::new()
        .name(name.to_string())
        .spawn(job)
        .ok()
}

fn finish_source(
    job: Option<thread::JoinHandle<SourceInventory>>,
    fallback: impl FnOnce() -> SourceInventory,
    panicked: impl FnOnce() -> SourceInventory,
) -> SourceInventory {
    match job {
        Some(handle) => handle.join().unwrap_or_else(|_| panicked()),
        None => fallback(),
    }
}

fn failed_arp_inventory() -> SourceInventory {
    let mut evidence = Vec::new();
    for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
        for view in [RegistryView::Registry32, RegistryView::Registry64] {
            evidence.push(SoftwareSourceEvidence::unavailable(
                SoftwareSourceId::Arp { hive, view },
                SoftwareSourceState::Partial,
                "source_worker_panicked",
            ));
        }
    }
    SourceInventory {
        evidence,
        observations: Vec::new(),
    }
}

fn failed_msi_inventory() -> SourceInventory {
    SourceInventory {
        evidence: [
            MsiContext::UserUnmanaged,
            MsiContext::UserManaged,
            MsiContext::Machine,
        ]
        .into_iter()
        .map(|context| {
            SoftwareSourceEvidence::unavailable(
                SoftwareSourceId::Msi { context },
                SoftwareSourceState::Partial,
                "source_worker_panicked",
            )
        })
        .collect(),
        observations: Vec::new(),
    }
}

pub(crate) struct SourceInventory {
    evidence: Vec<SoftwareSourceEvidence>,
    observations: Vec<SoftwareObservation>,
}

impl SourceInventory {
    fn one(evidence: SoftwareSourceEvidence, observations: Vec<SoftwareObservation>) -> Self {
        Self {
            evidence: vec![evidence],
            observations,
        }
    }
}

fn assemble_inventory(
    observed_at_unix_ms: u64,
    mut sources: Vec<SoftwareSourceEvidence>,
    observations: Vec<SoftwareObservation>,
) -> Result<SoftwareInventoryV1> {
    sources.sort();
    sources.dedup();

    let mut exact = BTreeMap::<SoftwareIdentity, SoftwareObservation>::new();
    for mut observation in observations {
        observation.provenance.sort();
        observation.provenance.dedup();
        let authoritative_scope = scope_for_identity(&observation.identity);
        if observation.scope != authoritative_scope {
            observation.scope = authoritative_scope;
            observation.flags.conflicting_identity = true;
        }
        if let Some(existing) = exact.get_mut(&observation.identity) {
            if existing.msi_registration != observation.msi_registration {
                existing.msi_registration = None;
                existing.flags.conflicting_identity = true;
            }
            if existing.display_name != observation.display_name {
                existing.display_name = None;
                existing.flags.conflicting_identity = true;
            }
            if existing.publisher != observation.publisher {
                existing.publisher = None;
                existing.flags.conflicting_identity = true;
            }
            if existing.version != observation.version {
                existing.version = None;
                existing.flags.conflicting_identity = true;
            }
            if existing.size != observation.size {
                existing.size = SoftwareSizeEvidence::Unknown {
                    reason_code: "conflicting_identity".to_string(),
                };
                existing.flags.conflicting_identity = true;
            }
            if existing.icon != observation.icon {
                existing.icon = None;
            }
            if existing.installed_on != observation.installed_on {
                existing.installed_on = None;
            }
            merge_flags(&mut existing.flags, observation.flags);
            existing.provenance.extend(observation.provenance);
            existing.provenance.sort();
            existing.provenance.dedup();
            continue;
        }
        exact.insert(observation.identity.clone(), observation);
    }

    let mut entries = Vec::with_capacity(exact.len());
    let client = std::cell::OnceCell::new();
    for (_, observation) in exact {
        let eligibility = ordered_eligibility(
            &observation.identity,
            observation.flags,
            observation.msi_registration.as_ref(),
        );
        let (eligibility, steam_client_digest) =
            steam::eligibility(eligibility, &observation.identity, || {
                client.get_or_init(steam::registered_client_digest).clone()
            });
        entries.push(SoftwareEntryV1 {
            steam_client_digest,
            id: software_id(&observation.identity)?,
            identity: observation.identity,
            scope: observation.scope,
            display_name: observation.display_name,
            publisher: observation.publisher,
            version: observation.version,
            icon: observation.icon,
            installed_on: observation.installed_on,
            provenance: observation.provenance,
            eligibility,
            size: observation.size,
            last_used: SoftwareLastUsedEvidence::default(),
            msi_registration: observation.msi_registration,
            launch: None,
        });
    }
    entries.sort_by(|left, right| left.id.cmp(&right.id));

    let mut inventory = SoftwareInventoryV1 {
        version: SOFTWARE_INVENTORY_VERSION,
        observed_at_unix_ms,
        sources,
        entries,
        fingerprint: String::new(),
    };
    inventory.fingerprint = inventory_fingerprint(&inventory)?;
    Ok(inventory)
}

pub(crate) fn scope_for_identity(identity: &SoftwareIdentity) -> SoftwareScope {
    match identity {
        SoftwareIdentity::Arp { hive, .. } => {
            if *hive == RegistryHive::CurrentUser {
                SoftwareScope::CurrentUser
            } else {
                SoftwareScope::Machine
            }
        }
        SoftwareIdentity::Msi { context, .. } => {
            if *context == MsiContext::Machine {
                SoftwareScope::Machine
            } else {
                SoftwareScope::CurrentUser
            }
        }
        SoftwareIdentity::Msix { .. } => SoftwareScope::CurrentUser,
    }
}

fn merge_flags(existing: &mut EligibilityFlags, incoming: EligibilityFlags) {
    existing.manifest_unavailable |= incoming.manifest_unavailable;
    existing.protected |= incoming.protected;
    existing.source_incomplete |= incoming.source_incomplete;
    existing.conflicting_identity |= incoming.conflicting_identity;
    existing.no_remove |= incoming.no_remove;
    existing.hidden |= incoming.hidden;
    existing.system_or_update |= incoming.system_or_update;
    existing.dependency |= incoming.dependency;
    existing.stub |= incoming.stub;
    existing.unhealthy |= incoming.unhealthy;
    existing.unsupported |= incoming.unsupported;
}

fn ordered_eligibility(
    identity: &SoftwareIdentity,
    flags: EligibilityFlags,
    msi_registration: Option<&MsiRegistrationEvidenceV1>,
) -> SoftwareEligibility {
    use SoftwareEligibilityReason as Reason;
    let reason = if flags.protected {
        Reason::ProtectedProduct
    } else if flags.source_incomplete {
        Reason::SourceIncomplete
    } else if flags.conflicting_identity {
        Reason::ConflictingIdentity
    } else if flags.no_remove {
        Reason::NoRemove
    } else if flags.hidden {
        Reason::HiddenEntry
    } else if flags.system_or_update {
        Reason::SystemOrUpdate
    } else if flags.dependency {
        Reason::DependencyPackage
    } else if flags.stub {
        Reason::StubPackage
    } else if flags.unhealthy {
        Reason::UnhealthyPackage
    } else if flags.manifest_unavailable {
        Reason::MsixManifestUnavailable
    } else if let SoftwareIdentity::Msi { context, .. } = identity {
        if *context != MsiContext::UserUnmanaged {
            Reason::MsiContextUnsupported
        } else if flags.unsupported {
            Reason::MsiRequiresAdministrator
        } else if msi_registration.is_some() {
            Reason::EligibleCurrentUserMsi
        } else {
            Reason::MsiAuthorityUnavailable
        }
    } else if matches!(identity, SoftwareIdentity::Arp { .. }) {
        Reason::RegistryOnlyManual
    } else if flags.unsupported {
        Reason::UnsupportedSource
    } else {
        Reason::EligibleCurrentUserMsix
    };
    SoftwareEligibility {
        state: if matches!(
            reason,
            Reason::EligibleCurrentUserMsix | Reason::EligibleCurrentUserMsi
        ) {
            SoftwareEligibilityState::Selectable
        } else {
            SoftwareEligibilityState::Manual
        },
        reason,
    }
}

fn software_id(identity: &SoftwareIdentity) -> Result<String> {
    let canonical = serde_json::to_vec(&("devsweep.software.identity.v1", identity))
        .context("failed to serialize software identity")?;
    let family = match identity {
        SoftwareIdentity::Arp { .. } => "arp",
        SoftwareIdentity::Msi { .. } => "msi",
        SoftwareIdentity::Msix { .. } => "msix",
    };
    Ok(format!(
        "software:v1:{family}:{}",
        hex_digest(Sha256::digest(canonical))
    ))
}

/// Stable selection id for one exact identity. Does not scan or uninstall.
pub fn software_entry_id(identity: &SoftwareIdentity) -> Result<String> {
    software_id(identity)
}

/// Recomputes the inventory fingerprint. Does not scan or uninstall.
pub fn software_inventory_fingerprint(inventory: &SoftwareInventoryV1) -> Result<String> {
    inventory_fingerprint(inventory)
}

/// Stable source names shared by installed-software search and desktop filters.
pub fn software_source_token(source: &SoftwareSourceId) -> String {
    match source {
        SoftwareSourceId::MsixCurrentUser => "msix_current_user".into(),
        SoftwareSourceId::Msi { context } => format!("msi:{context:?}"),
        SoftwareSourceId::Arp { hive, view } => format!("arp:{hive:?}:{view:?}"),
    }
}

/// Every whitespace-separated query term must occur literally in a searchable field.
pub fn matches_software_terms(query: &str, fields: &[&str]) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    let text = fields.join("\n").to_lowercase();
    query
        .split_whitespace()
        .all(|term| text.contains(&term.to_lowercase()))
}

impl SoftwareEntryV1 {
    pub fn matches_search(&self, query: &str) -> bool {
        let source = self
            .provenance
            .iter()
            .map(software_source_token)
            .collect::<Vec<_>>()
            .join("\n");
        matches_software_terms(
            query,
            &[
                &self.id,
                self.display_name.as_deref().unwrap_or(""),
                self.publisher.as_deref().unwrap_or(""),
                self.version.as_deref().unwrap_or(""),
                &source,
            ],
        )
    }
}

fn inventory_fingerprint(inventory: &SoftwareInventoryV1) -> Result<String> {
    let canonical = serde_json::to_vec(&(
        "devsweep.software.inventory.v1",
        inventory.version,
        inventory.observed_at_unix_ms,
        &inventory.sources,
        &inventory.entries,
    ))
    .context("failed to serialize software inventory fingerprint")?;
    Ok(format!("sha256:{}", hex_digest(Sha256::digest(canonical))))
}

fn reported_size(
    kib: Option<u64>,
    source_code: SoftwareSizeSourceCode,
    observed_at_unix_ms: u64,
) -> SoftwareSizeEvidence {
    match kib.and_then(|value| value.checked_mul(1024)) {
        Some(value_bytes) => SoftwareSizeEvidence::Available {
            value_bytes,
            basis: SoftwareSizeBasis::ReportedEstimate,
            source_code,
            observed_at_unix_ms,
        },
        None => SoftwareSizeEvidence::Unknown {
            reason_code: if kib.is_some() {
                "reported_estimate_overflow"
            } else {
                "not_reported"
            }
            .to_string(),
        },
    }
}

fn is_protected_product(display_name: Option<&str>, publisher: Option<&str>) -> bool {
    display_name.is_some_and(|name| name.trim().eq_ignore_ascii_case("devsweep"))
        || publisher.is_some_and(|value| {
            value
                .split(|character: char| !character.is_ascii_alphanumeric())
                .any(|word| word.eq_ignore_ascii_case("devsweep"))
        })
}

fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
#[path = "tests.rs"]
mod inventory_tests;

#[cfg(all(test, windows))]
mod windows {
    #[test]
    fn current_process_sid_is_exact_and_mta_worker_joins() {
        let _mta_test = super::msix::mta_test_guard();
        let sid = super::msix::current_process_sid().expect("current process SID");
        assert!(sid.starts_with("S-1-"));
        let _ = super::msix::inventory(1, None);
        assert_eq!(super::msix::active_mta_workers(), 0);
    }
}
