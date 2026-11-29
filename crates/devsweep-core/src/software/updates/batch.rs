//! Ordered update selections and their shared live authority.
use super::*;
use std::collections::HashSet;

/// Exact selection from a read-only update table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSelection {
    pub package_id: String,
    pub source: String,
    pub available_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedUpdate {
    pub package_id: String,
    pub source: String,
    pub available_version: String,
    pub installed_version: String,
}

/// Ordered wire plan. The native program and source share one binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoftwareUpdatePlanV2 {
    pub version: u32,
    pub packages: Vec<PlannedUpdate>,
    pub provider_fingerprint: String,
}

fn validate_selection<'a>(
    items: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) -> Result<(), SoftwareUpdateError> {
    let mut ids = HashSet::new();
    for (id, source, version) in items {
        validate_update_selector(id, source, version)?;
        if !id
            .bytes()
            .chain(version.bytes())
            .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
            || !ids.insert(id.to_ascii_lowercase())
            || ids.len() > 128
        {
            return Err(SoftwareUpdateError::InvalidPlan);
        }
    }
    if ids.is_empty() {
        return Err(SoftwareUpdateError::InvalidPlan);
    }
    Ok(())
}

pub fn plan_software_update_batch(
    program: &OsStr,
    selections: &[UpdateSelection],
) -> Result<SoftwareUpdatePlanV2, SoftwareUpdateError> {
    validate_selection(selections.iter().map(|s| {
        (
            s.package_id.as_str(),
            s.source.as_str(),
            s.available_version.as_str(),
        )
    }))?;
    let runner = ProcessRunner::default();
    let mut run = |req: &ProcessRequest<'_>| runner.run(req);
    let binding = bind_update_provider(program, &mut run)?;
    let rows = probe_rows(&mut run, binding.file.path.as_os_str())?;
    let packages = selections
        .iter()
        .map(|s| {
            let row =
                match_update_row(&rows, &s.package_id, &s.source, &s.available_version, None)?;
            Ok(PlannedUpdate {
                package_id: row.id.clone(),
                source: row.source.clone(),
                installed_version: row.installed_version.clone(),
                available_version: row.available_version.clone(),
            })
        })
        .collect::<Result<_, SoftwareUpdateError>>()?;
    Ok(SoftwareUpdatePlanV2 {
        version: 2,
        packages,
        provider_fingerprint: binding.fingerprint,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoftwareUpdatePreviewV2 {
    pub version: u32,
    pub packages: Vec<PlannedUpdate>,
    pub digest: String,
}

impl SoftwareUpdatePlanV2 {
    fn validate(&self) -> Result<(), SoftwareUpdateError> {
        if self.version != 2 {
            return Err(SoftwareUpdateError::UnsupportedPlanVersion(self.version));
        }
        validate_selection(self.packages.iter().map(|p| {
            (
                p.package_id.as_str(),
                p.source.as_str(),
                p.available_version.as_str(),
            )
        }))?;
        if !is_preview_digest(&self.provider_fingerprint)
            || self
                .packages
                .iter()
                .any(|p| !update_token(&p.installed_version))
        {
            return Err(SoftwareUpdateError::InvalidPlan);
        }
        Ok(())
    }
}

pub(super) fn preview_batch_with(
    program: &OsStr,
    plan: &SoftwareUpdatePlanV2,
    run: &mut impl FnMut(&ProcessRequest<'_>) -> ProcessResult,
) -> Result<SoftwareUpdatePreviewV2, SoftwareUpdateError> {
    plan.validate()?;
    let binding = bind_update_provider(program, run)?;
    if binding.fingerprint != plan.provider_fingerprint {
        return Err(SoftwareUpdateError::ProviderChanged);
    }
    let rows = probe_rows(run, binding.file.path.as_os_str())?;
    for item in &plan.packages {
        match_update_row(
            &rows,
            &item.package_id,
            &item.source,
            &item.available_version,
            Some(&item.installed_version),
        )?;
    }
    let digest = authority_digest(&(
        "devsweep.software.updates.batch.preview.v2",
        UPDATE_SCOPE,
        plan,
    ))
    .map_err(|_| SoftwareUpdateError::InvalidPlan)?;
    Ok(SoftwareUpdatePreviewV2 {
        version: 2,
        packages: plan.packages.clone(),
        digest,
    })
}

pub fn preview_software_update_batch(
    program: &OsStr,
    plan: &SoftwareUpdatePlanV2,
) -> Result<SoftwareUpdatePreviewV2, SoftwareUpdateError> {
    let runner = ProcessRunner::default();
    preview_batch_with(program, plan, &mut |req| runner.run(req))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateItemResult {
    pub operation_id: String,
    pub package: PlannedUpdate,
    pub state: UpdateBatchState,
    pub error_code: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoftwareUpdateReportV2 {
    pub version: u32,
    pub batch_id: String,
    pub items: Vec<UpdateItemResult>,
}

pub(super) struct BatchRequest<'a> {
    pub program: &'a OsStr,
    pub plan: &'a SoftwareUpdatePlanV2,
    pub digest: &'a str,
    pub audit_path: &'a Path,
    pub cancel: &'a dyn CancelObserver,
}

impl PlannedUpdate {
    pub(super) fn single(&self, fingerprint: &str) -> SoftwareUpdatePlanV1 {
        SoftwareUpdatePlanV1 {
            version: 1,
            package_id: self.package_id.clone(),
            source: self.source.clone(),
            installed_version: self.installed_version.clone(),
            available_version: self.available_version.clone(),
            provider_fingerprint: fingerprint.into(),
        }
    }
}

/// Use a no-op observer for CLI. A running installer completes before the next cancellation boundary.
pub fn execute_software_update_batch(
    program: &OsStr,
    plan: &SoftwareUpdatePlanV2,
    digest: &str,
    confirmed: bool,
    cancel: &dyn CancelObserver,
) -> Result<SoftwareUpdateReportV2, SoftwareUpdateError> {
    if !confirmed {
        return Err(SoftwareUpdateError::ConfirmationRequired);
    }
    let path = super::super::software_audit_v1_path()
        .map_err(|_| SoftwareUpdateError::AuditUnavailable)?;
    let runner = ProcessRunner::default();
    execute_batch_with(
        BatchRequest {
            program,
            plan,
            digest,
            audit_path: &path,
            cancel,
        },
        |r| runner.run(r),
        |_| SupportAppendFault::NONE,
    )
}

fn live_item(
    program: &OsStr,
    plan: &SoftwareUpdatePlanV1,
    cancel: &dyn CancelObserver,
    run: &mut impl FnMut(&ProcessRequest<'_>) -> ProcessResult,
) -> Result<UpdateBinding, SoftwareUpdateError> {
    if cancel.is_cancel_requested() {
        return Err(SoftwareUpdateError::CanceledBeforeStart);
    }
    let binding = (|| {
        let mut probe = |r: &ProcessRequest<'_>| update_preflight_probe(run, r, cancel);
        let binding = bind_update_provider(program, &mut probe)?;
        bound_update_row(&mut probe, &binding, plan)?;
        Ok(binding)
    })();
    if cancel.is_cancel_requested() {
        return Err(SoftwareUpdateError::CanceledBeforeStart);
    }
    binding
}

fn dispatch_batch_item(
    program: &OsStr,
    plan: &SoftwareUpdatePlanV1,
    cancel: &dyn CancelObserver,
    run: &mut impl FnMut(&ProcessRequest<'_>) -> ProcessResult,
    persist_start: impl FnOnce() -> bool,
) -> Result<(UpdateBatchState, Option<String>), SoftwareUpdateError> {
    // Keep the same physical tool pinned across durable start and final row/source validation.
    let _pinned = live_item(program, plan, cancel, run)?;
    if !persist_start() {
        return Err(SoftwareUpdateError::AuditUnavailable);
    }
    let live = live_item(program, plan, cancel, run)?;
    let (outcome, reason) = dispatch_bound_update(run, program, plan, &live);
    let state = match outcome {
        SoftwareUpdateOutcome::Updated => UpdateBatchState::Updated,
        SoftwareUpdateOutcome::Failed => UpdateBatchState::Failed,
        SoftwareUpdateOutcome::Unknown => UpdateBatchState::Unknown,
        SoftwareUpdateOutcome::RestartRequired => UpdateBatchState::RestartRequired,
    };
    Ok((state, reason))
}

pub(super) fn execute_batch_with(
    req: BatchRequest<'_>,
    mut run: impl FnMut(&ProcessRequest<'_>) -> ProcessResult,
    fault: impl Fn(usize) -> SupportAppendFault,
) -> Result<SoftwareUpdateReportV2, SoftwareUpdateError> {
    let BatchRequest {
        program,
        plan,
        digest,
        audit_path,
        cancel,
    } = req;
    if !is_preview_digest(digest) {
        return Err(SoftwareUpdateError::InvalidPlan);
    }
    plan.validate()?;
    if cancel.is_cancel_requested() {
        return Err(SoftwareUpdateError::CanceledBeforeStart);
    }
    let preview = preview_batch_with(program, plan, &mut |r| {
        update_preflight_probe(&mut run, r, cancel)
    });
    if cancel.is_cancel_requested() {
        return Err(SoftwareUpdateError::CanceledBeforeStart);
    }
    if preview.map(|p| p.digest).ok().as_deref() != Some(digest) {
        return Err(SoftwareUpdateError::StaleConfirmation);
    }
    let mut journal = SoftwareSupportJournal::open(audit_path)
        .map_err(|_| SoftwareUpdateError::AuditUnavailable)?;
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = unix_ms(SystemTime::now());
    let batch_id = format!(
        "software-batch-{now:016x}-{:08x}-{:016x}",
        std::process::id(),
        SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let mut records = Vec::new();
    for (index, item) in plan.packages.iter().enumerate() {
        let record = UpdateBatchRecord {
            schema_version: 1,
            domain: "software_support".into(),
            operation_id: format!("{batch_id}-{index:03}"),
            timestamp_unix_ms: now,
            item: UpdateBatchMember {
                batch_id: batch_id.clone(),
                index,
                count: plan.packages.len(),
                package_id: item.package_id.clone(),
                source: item.source.clone(),
                available_version: item.available_version.clone(),
            },
            plan_identity: authority_digest(&(
                "devsweep.software.update.item.v2",
                UPDATE_SCOPE,
                item,
            ))
            .map_err(|_| SoftwareUpdateError::InvalidPlan)?,
            preview_digest: digest.into(),
            state: UpdateBatchState::Planned,
            error_code: None,
        };
        journal
            .append_lifecycle(
                SoftwareSupportLifecycleRecordV1::BatchUpdate(record.clone()),
                SupportAppendFault::NONE,
            )
            .map_err(|_| SoftwareUpdateError::AuditUnavailable)?;
        records.push(record);
    }
    let mut audit_available = true;
    let mut items = Vec::new();
    for (item, mut record) in plan.packages.iter().zip(records) {
        let single = item.single(&plan.provider_fingerprint);
        let fault = fault(record.item.index);
        let (plan_identity, selector_digest) = single.audit_identities()?;
        let unresolved = journal.unresolved_update(&single, &plan_identity, &selector_digest);
        let mut write = |state, reason: Option<String>| {
            record.timestamp_unix_ms = unix_ms(SystemTime::now());
            record.state = state;
            record.error_code = reason;
            journal
                .append_lifecycle(
                    SoftwareSupportLifecycleRecordV1::BatchUpdate(record.clone()),
                    fault,
                )
                .is_ok()
        };
        let (mut state, mut reason) = if !audit_available {
            (UpdateBatchState::Skipped, Some("audit_unavailable".into()))
        } else if unresolved {
            (
                UpdateBatchState::Skipped,
                Some("previous_update_unknown".into()),
            )
        } else {
            dispatch_batch_item(program, &single, cancel, &mut run, || {
                write(UpdateBatchState::DispatchStarted, None)
            })
            .unwrap_or_else(|error| {
                if matches!(error, SoftwareUpdateError::AuditUnavailable) {
                    audit_available = false;
                }
                (UpdateBatchState::Skipped, Some(error.code().into()))
            })
        };
        if audit_available && !write(state, reason.clone()) {
            audit_available = false;
            if state != UpdateBatchState::Skipped {
                state = UpdateBatchState::Unknown;
                reason = Some("terminal_audit_unavailable".into());
            } else {
                reason = Some("audit_unavailable".into());
            }
        }
        items.push(UpdateItemResult {
            operation_id: record.operation_id,
            package: item.clone(),
            state,
            error_code: reason,
        });
    }
    Ok(SoftwareUpdateReportV2 {
        version: 2,
        batch_id,
        items,
    })
}
