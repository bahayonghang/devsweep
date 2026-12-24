use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

#[cfg(test)]
use std::cell::RefCell;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

mod audit;
mod command;
mod provider;
mod safety;
mod windows_action;

pub use windows_action::{
    ActionCapability, HelperFault, InjectedElevation, PreparedFixture, RefuseReason, RejectReason,
    UnknownKind, WindowsActionDispatch, WindowsActionOutcome, WindowsActionReport,
    execute_windows_action, prepare_windows_fixture, run_windows_action_helper,
};

use audit::default_audit_log_path;
pub use audit::{
    CleanAuditError, CleanAuditRecordV1, ProtectionErrorCode, ProtectionEvidence,
    ProtectionMutationAction, ProtectionOutcomeCode, append_clean_audit_record,
    clean_audit_v1_path, identity_sha256, legacy_audit_log_path,
};
pub use command::{
    CommandOutcome, CommandRequest, CommandRunner, ProcessCommandRunner, SystemTrashRunner,
    TrashRunner,
};
pub(crate) use safety::resolve_home_dir;
use safety::{
    AuthorizationContext, AuthorizedAction, ProtectionCategory, SELF_CLEAN_SKIP_MESSAGE,
    SafetyPolicy,
};
pub use safety::{
    ProtectionError, ProtectionMutationReport, UserProtectionList, canonical_protection_identity,
};

#[cfg(test)]
use audit::JournalIo;
use audit::{AuditJournal, ExecutionErrorCode};
pub(crate) use audit::{CapacityClass, ExecutionOutcomeCode, RedactedActionKind};
use command::command_argv;

use crate::{
    model::{CleanAction, CleanTarget, ScanTotals, TargetId},
    plan::{ValidatedPlan, ValidatedTarget},
    process::{CancelObserver, FlagCancelObserver, NoopCancelObserver, sanitize_process_output},
};

const EXECUTOR_DIAGNOSTIC_CAP: usize = 4 * 1024;

#[derive(Debug, Clone)]
/// Explicit selection and mode for one validated-plan execution.
pub struct ExecutionRequest {
    /// Whether to perform side effects instead of a dry run.
    pub execute: bool,
    /// Optional audit JSONL path used only during execution.
    pub audit_log: Option<PathBuf>,
    /// Exact target identifiers selected by the caller.
    pub selected: Vec<TargetId>,
    /// Confirmation digest to verify before execution. Legacy CLI/TUI callers may omit it.
    pub expected_digest: Option<ConfirmationDigest>,
    /// Cooperative cancel flag shared with the UI/runtime.
    pub cancel: Option<Arc<crate::process::FlagCancelObserver>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
/// Stable SHA-256 identity of a validated manifest and canonical target selection.
pub struct ConfirmationDigest(String);

impl ConfirmationDigest {
    /// Wraps a digest received from a serialized boundary for later comparison.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    fn from_canonical(value: String) -> Self {
        Self(value)
    }

    /// Returns the lowercase hexadecimal digest.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConfirmationDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case", deny_unknown_fields)]
/// Caller-correctable execution request error.
pub enum ExecutionError {
    /// A selected target is not present in the validated manifest.
    UnknownTarget {
        /// Unknown target identifier.
        target_id: TargetId,
    },
    /// An inspect-only target was selected for cleanup.
    InspectOnlyTarget {
        /// Inspect-only target identifier.
        target_id: TargetId,
    },
    /// The supplied confirmation no longer matches the manifest and selection.
    StaleConfirmation {
        /// Digest supplied by the caller.
        expected_digest: ConfirmationDigest,
        /// Digest calculated from the current validated request.
        actual_digest: ConfirmationDigest,
    },
}

impl fmt::Display for ExecutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTarget { target_id } => {
                write!(formatter, "unknown cleanup target: {}", target_id.as_str())
            }
            Self::InspectOnlyTarget { target_id } => write!(
                formatter,
                "target {} is inspect-only and cannot be executed",
                target_id.as_str()
            ),
            Self::StaleConfirmation { .. } => {
                formatter.write_str("cleanup confirmation digest is stale")
            }
        }
    }
}

impl std::error::Error for ExecutionError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
/// Public projection of a trusted cleanup action without command or path details.
pub enum ActionKind {
    /// Bounded command action.
    Command {
        /// Whether the command cannot be reversed.
        irreversible: bool,
    },
    /// Move an exact validated path to the operating-system trash.
    MoveToTrash,
    /// Inspect-only target with no cleanup authority.
    InspectOnly,
    /// Disabled permanent-delete deny case.
    PermanentDelete,
}

impl ActionKind {
    fn from_action(action: &CleanAction) -> Self {
        match action {
            CleanAction::Command { irreversible, .. } => Self::Command {
                irreversible: *irreversible,
            },
            CleanAction::MoveToTrash { .. } => Self::MoveToTrash,
            CleanAction::NoopInspectOnly => Self::InspectOnly,
            CleanAction::DeletePermanently { .. } => Self::PermanentDelete,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
/// Confidence-preserving recoverable-capacity estimate for one target.
pub enum CapacityEstimate {
    /// Complete byte estimate.
    Verified {
        /// Estimated bytes.
        bytes: u64,
    },
    /// Incomplete lower-bound estimate.
    Partial {
        /// Observed lower-bound bytes.
        lower_bound_bytes: u64,
    },
    /// No trustworthy byte estimate is available.
    Unknown,
}

impl CapacityEstimate {
    fn from_target(target: &CleanTarget) -> Self {
        if target.size_complete {
            Self::Verified {
                bytes: target.estimated_bytes,
            }
        } else if target.estimated_bytes == 0 {
            Self::Unknown
        } else {
            Self::Partial {
                lower_bound_bytes: target.estimated_bytes,
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
/// Terminal result for one selected target.
pub enum OutcomeStatus {
    /// The action completed successfully.
    Succeeded,
    /// The target failed or its result became unknown.
    Failed {
        /// Sanitized failure detail.
        message: String,
    },
    /// The target was not dispatched.
    Skipped {
        /// Sanitized skip reason.
        reason: String,
    },
}

impl OutcomeStatus {
    const CANCELED_BEFORE_START: &'static str = "canceled before action started";

    /// The executor stopped before dispatching this target, not just after
    /// receiving a cancellation request while an action was already underway.
    pub fn is_canceled_before_start(&self) -> bool {
        matches!(self, Self::Skipped { reason } if reason == Self::CANCELED_BEFORE_START)
    }

    /// A cancellation skip, with the existing serialized reason.
    pub fn canceled_before_start() -> Self {
        Self::Skipped {
            reason: Self::CANCELED_BEFORE_START.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Detailed result for one selected cleanup target.
pub struct TargetOutcome {
    /// Selected target identifier.
    pub target_id: TargetId,
    /// Public action classification.
    pub action: ActionKind,
    /// Terminal target status.
    pub status: OutcomeStatus,
    /// Confidence-preserving estimated recoverable capacity.
    pub estimated_recoverable: CapacityEstimate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
/// Non-fatal normalization note for an execution request.
pub enum ExecutionNote {
    /// A repeated selected target identifier was removed.
    DuplicateSelectionRemoved {
        /// Deduplicated target identifier.
        target_id: TargetId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Aggregate outcome of a dry run or cleanup execution.
pub struct ExecutionReport {
    /// Whether the run performed no side effects.
    pub dry_run: bool,
    /// Number of validated targets selected by the request.
    pub selected: usize,
    /// Number of selected targets represented by terminal outcomes.
    pub attempted: usize,
    /// Number of successful target actions.
    pub succeeded: usize,
    /// Number of failed target actions.
    pub failed: usize,
    /// Number of targets skipped before dispatch.
    pub skipped: usize,
    /// Per-target failure summaries.
    pub failures: Vec<ActionFailure>,
    /// One terminal outcome for every deduplicated selected target.
    pub outcomes: Vec<TargetOutcome>,
    /// Non-fatal request-normalization notes.
    pub notes: Vec<ExecutionNote>,
    /// Estimated recoverable capacity across all selected target outcomes.
    pub estimated_recoverable: ScanTotals,
    /// Confirmation identity for the validated manifest and canonical selection.
    pub confirmation_digest: ConfirmationDigest,
    /// Audit JSONL path used by an executing run.
    pub audit_log: Option<PathBuf>,
}

impl ExecutionReport {
    /// Returns whether any target action failed.
    pub fn has_failures(&self) -> bool {
        self.failed > 0
    }

    fn new(
        selected_targets: &[&ValidatedTarget],
        notes: Vec<ExecutionNote>,
        confirmation_digest: ConfirmationDigest,
        dry_run: bool,
        audit_log: Option<PathBuf>,
    ) -> Self {
        Self {
            dry_run,
            selected: selected_targets.len(),
            attempted: 0,
            succeeded: 0,
            failed: 0,
            skipped: 0,
            failures: Vec::new(),
            outcomes: Vec::with_capacity(selected_targets.len()),
            notes,
            estimated_recoverable: ScanTotals::from_sizes(selected_targets.iter().map(|target| {
                let target = target.target();
                (target.estimated_bytes, target.size_complete)
            })),
            confirmation_digest,
            audit_log,
        }
    }

    fn record_outcome(&mut self, target: &CleanTarget, status: OutcomeStatus) {
        self.attempted += 1;
        match &status {
            OutcomeStatus::Succeeded => self.succeeded += 1,
            OutcomeStatus::Failed { message } => {
                self.failed += 1;
                self.failures.push(ActionFailure {
                    target_id: target.id.clone(),
                    message: message.clone(),
                });
            }
            OutcomeStatus::Skipped { .. } => self.skipped += 1,
        }
        self.outcomes.push(TargetOutcome {
            target_id: target.id.clone(),
            action: ActionKind::from_action(&target.action),
            status,
            estimated_recoverable: CapacityEstimate::from_target(target),
        });
    }

    fn record_remaining_skipped(&mut self, selected_targets: &[&ValidatedTarget], reason: &str) {
        for validated in selected_targets.iter().skip(self.outcomes.len()) {
            self.record_outcome(
                validated.target(),
                OutcomeStatus::Skipped {
                    reason: reason.to_string(),
                },
            );
        }
    }

    fn assert_consistent(&self) {
        debug_assert_eq!(self.selected, self.outcomes.len());
        debug_assert_eq!(self.attempted, self.outcomes.len());
        debug_assert_eq!(self.attempted, self.succeeded + self.failed + self.skipped);
        debug_assert_eq!(self.failed, self.failures.len());
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Failure summary for one cleanup target.
pub struct ActionFailure {
    /// Target that failed or reached an unknown result.
    pub target_id: TargetId,
    /// Sanitized failure detail.
    pub message: String,
}

struct PreparedSelection<'a> {
    targets: Vec<&'a ValidatedTarget>,
    notes: Vec<ExecutionNote>,
}

/// Computes the confirmation identity for a validated manifest and target selection.
///
/// Unknown and inspect-only target identifiers are rejected using [`ExecutionError`].
/// Repeated identifiers are treated as one canonical selection.
pub fn confirmation_digest(
    plan: &ValidatedPlan,
    selected: &[TargetId],
) -> Result<ConfirmationDigest> {
    let prepared = prepare_selection(plan, selected)?;
    for target in &prepared.targets {
        check_project_occupancy(target)?;
    }
    live_bindings(&prepared.targets, true)?.digest(plan, &prepared.targets)
}

/// A live project artifact could not be confirmed idle for a new preview.
#[derive(Debug)]
pub struct ProjectPreviewRefusal {
    pub target_id: String,
    pub observation: crate::filesystem::occupancy::ProjectOccupancyRefusal,
}

impl fmt::Display for ProjectPreviewRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.target_id, self.observation.code())
    }
}

impl std::error::Error for ProjectPreviewRefusal {}

fn check_project_occupancy(target: &ValidatedTarget) -> Result<(), ProjectPreviewRefusal> {
    #[cfg(windows)]
    {
        use crate::rules::{
            GENERATED_PROJECT_RULES, PROJECT_DIR_RULES, PYCACHE_RULE_DOC, RUST_TARGET_RULE_DOC,
        };
        let rule = target.rule_id();
        if matches!(target.target().scope, crate::model::Scope::Project { .. })
            && let CleanAction::MoveToTrash { path } = &target.target().action
            && (rule == PYCACHE_RULE_DOC.id
                || rule == RUST_TARGET_RULE_DOC.id
                || PROJECT_DIR_RULES.iter().any(|r| r.id == rule)
                || GENERATED_PROJECT_RULES.iter().any(|r| r.id == rule))
        {
            crate::filesystem::occupancy::tree::require_idle(path).map_err(|observation| {
                ProjectPreviewRefusal {
                    target_id: target.target().id.as_str().to_owned(),
                    observation,
                }
            })?;
        }
    }
    #[cfg(not(windows))]
    let _ = target;
    Ok(())
}

fn is_shader_leaf(target: &ValidatedTarget) -> bool {
    crate::rules::windows_cache_family(target.rule_id())
        .is_some_and(|family| family.uses_file_occupancy())
}

struct LiveBindings {
    _native_provider_handles: Vec<std::fs::File>,
    providers: Vec<(String, provider::ProviderBinding)>,
    browser_registrations: BTreeMap<String, String>,
}

impl LiveBindings {
    fn digest(
        &self,
        plan: &ValidatedPlan,
        targets: &[&ValidatedTarget],
    ) -> Result<ConfirmationDigest> {
        let ids: Vec<_> = targets
            .iter()
            .map(|target| target.target().id.clone())
            .collect();
        let base = provider::digest(&plan.confirmation_digest(&ids)?, &self.providers)?;
        let digest = if self.browser_registrations.is_empty() {
            base
        } else {
            identity_sha256(&serde_json::to_string(&(
                "devsweep.browser-registration.v1",
                base,
                &self.browser_registrations,
            ))?)
        };
        Ok(ConfirmationDigest::from_canonical(digest))
    }
}

fn live_bindings(targets: &[&ValidatedTarget], preview: bool) -> Result<LiveBindings> {
    let mut browser_registrations = BTreeMap::new();
    for target in targets {
        if target.rule_id() == crate::scan::downloads::RULE {
            let path = target
                .target()
                .path
                .as_deref()
                .ok_or_else(|| anyhow!("Downloads installer path missing"))?;
            crate::scan::downloads::validate(path, &target.target().id)?;
        }
        if let Some(family) = crate::rules::windows_cache_family(target.rule_id())
            && (preview || !family.uses_file_occupancy())
        {
            let path = target
                .target()
                .path
                .as_deref()
                .ok_or_else(|| anyhow!("Windows cache path is missing"))?;
            crate::rules::windows_caches::validate_windows_cache(family, path)?;
            if let Some(registration) =
                crate::rules::windows_caches::stable_browser_registration(family, path)?
            {
                browser_registrations.insert(target.target().id.as_str().to_string(), registration);
            }
        }
        if let crate::model::Scope::Project { root } = &target.target().scope
            && let Some(rule) = crate::rules::GENERATED_PROJECT_RULES
                .iter()
                .find(|rule| rule.id == target.rule_id())
        {
            crate::rules::validate_generated_artifact(root, rule)?;
        }
    }
    let mut native_provider_handles = Vec::new();
    let providers = targets
        .iter()
        .filter_map(
            |target| match provider::resolve(target, &mut native_provider_handles) {
                Ok(Some(binding)) => Some(Ok((target.target().id.as_str().to_string(), binding))),
                Ok(None) => None,
                Err(error) => Some(Err(error)),
            },
        )
        .collect::<Result<_>>()?;
    Ok(LiveBindings {
        _native_provider_handles: native_provider_handles,
        providers,
        browser_registrations,
    })
}

fn prepare_selection<'a>(
    plan: &'a ValidatedPlan,
    requested: &[TargetId],
) -> Result<PreparedSelection<'a>> {
    let plan_ids = plan
        .targets()
        .iter()
        .map(|target| &target.target().id)
        .collect::<HashSet<_>>();
    let mut selected_ids = HashSet::new();
    let mut noted_duplicates = HashSet::new();
    let mut notes = Vec::new();

    for target_id in requested {
        if !plan_ids.contains(target_id) {
            bail!(ExecutionError::UnknownTarget {
                target_id: target_id.clone(),
            });
        }
        if !selected_ids.insert(target_id.clone()) && noted_duplicates.insert(target_id.clone()) {
            notes.push(ExecutionNote::DuplicateSelectionRemoved {
                target_id: target_id.clone(),
            });
        }
    }

    let targets = plan
        .targets()
        .iter()
        .filter(|target| selected_ids.contains(&target.target().id))
        .collect::<Vec<_>>();

    for target in &targets {
        match &target.target().action {
            CleanAction::NoopInspectOnly => {
                bail!(ExecutionError::InspectOnlyTarget {
                    target_id: target.target().id.clone(),
                });
            }
            CleanAction::DeletePermanently { .. } => {
                bail!("permanent delete is disabled in this build");
            }
            CleanAction::Command { .. } | CleanAction::MoveToTrash { .. } => {}
        }
    }

    Ok(PreparedSelection { targets, notes })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Terminal status reported for one target action.
pub enum ExecutionTargetStatus {
    /// The action completed successfully.
    Succeeded,
    /// The action failed.
    Failed,
    /// The action was safely skipped before dispatch.
    Skipped,
    /// Side effect may have run but durable terminal audit failed.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Progress snapshot emitted after processing one selected target.
pub struct ExecutionProgress {
    /// Number of selected targets processed so far.
    pub completed: usize,
    /// Total number of selected targets in the request.
    pub total: usize,
    /// Target associated with this progress update.
    pub target_id: TargetId,
    /// Terminal status for the target.
    pub status: ExecutionTargetStatus,
    /// Sanitized progress detail.
    pub message: String,
}

fn execution_audit_record(
    journal: &AuditJournal,
    transition: u64,
    outcome_code: ExecutionOutcomeCode,
    error_code: Option<ExecutionErrorCode>,
    target: &CleanTarget,
    duration_ms: Option<u64>,
) -> Result<CleanAuditRecordV1> {
    CleanAuditRecordV1::execution(
        journal.operation_id(),
        transition,
        outcome_code,
        error_code,
        target,
        duration_ms,
    )
    .map_err(anyhow::Error::from)
}

fn skip_error_code(message: &str) -> ExecutionErrorCode {
    if message.contains(SELF_CLEAN_SKIP_MESSAGE) {
        ExecutionErrorCode::SelfCleanSkip
    } else {
        ExecutionErrorCode::SafetySkip
    }
}

fn failure_error_code(action: &CleanAction) -> ExecutionErrorCode {
    match action {
        CleanAction::MoveToTrash { .. } => ExecutionErrorCode::TrashFailed,
        _ => ExecutionErrorCode::CommandFailed,
    }
}

/// Executes validated cleanup plans through command, trash, safety, and audit boundaries.
pub struct Executor<C = ProcessCommandRunner, T = SystemTrashRunner> {
    command_runner: C,
    trash_runner: T,
    safety: SafetyPolicy,
    #[cfg(test)]
    journal_io: RefCell<Option<Box<dyn JournalIo>>>,
}

impl Default for Executor<ProcessCommandRunner, SystemTrashRunner> {
    fn default() -> Self {
        Self::new(ProcessCommandRunner::new(), SystemTrashRunner)
    }
}

impl<C, T> Executor<C, T> {
    /// Creates an executor with injectable command and trash runners.
    pub(crate) fn new(command_runner: C, trash_runner: T) -> Self {
        Self {
            command_runner,
            trash_runner,
            safety: SafetyPolicy::default(),
            #[cfg(test)]
            journal_io: RefCell::new(None),
        }
    }

    #[cfg(test)]
    fn with_safety_policy(mut self, safety: SafetyPolicy) -> Self {
        self.safety = safety;
        self
    }

    #[cfg(test)]
    fn with_journal_io(self, io: Box<dyn JournalIo>) -> Self {
        *self.journal_io.borrow_mut() = Some(io);
        self
    }
}

impl<C, T> Executor<C, T>
where
    C: CommandRunner,
    T: TrashRunner,
{
    /// Runs a validated plan without progress callbacks.
    pub fn run_plan(
        &self,
        plan: &ValidatedPlan,
        request: ExecutionRequest,
    ) -> Result<ExecutionReport> {
        self.run_plan_with_progress(plan, request, |_| {})
    }

    /// Runs a validated plan and reports terminal progress per target.
    pub fn run_plan_with_progress<F>(
        &self,
        plan: &ValidatedPlan,
        request: ExecutionRequest,
        mut on_progress: F,
    ) -> Result<ExecutionReport>
    where
        F: FnMut(ExecutionProgress),
    {
        let prepared = prepare_selection(plan, &request.selected)?;
        let bindings = live_bindings(&prepared.targets, !request.execute)?;
        let confirmation_digest = bindings.digest(plan, &prepared.targets)?;
        if request.execute
            && let Some(expected_digest) = request.expected_digest.as_ref()
            && expected_digest != &confirmation_digest
        {
            bail!(ExecutionError::StaleConfirmation {
                expected_digest: expected_digest.clone(),
                actual_digest: confirmation_digest,
            });
        }
        let selected_targets = prepared.targets;

        if !request.execute {
            let mut report = ExecutionReport::new(
                &selected_targets,
                prepared.notes,
                confirmation_digest,
                true,
                None,
            );
            for validated in &selected_targets {
                check_project_occupancy(validated)?;
                report.record_outcome(
                    validated.target(),
                    OutcomeStatus::Skipped {
                        reason: "dry run; no cleanup action executed".to_string(),
                    },
                );
            }
            report.assert_consistent();
            return Ok(report);
        }

        #[cfg(test)]
        let audit_path = match request.audit_log {
            Some(path) => path,
            None => default_audit_log_path()?,
        };
        #[cfg(not(test))]
        let audit_path = default_audit_log_path()?;
        #[cfg(test)]
        let mut journal = match self.journal_io.borrow_mut().take() {
            Some(io) => AuditJournal::with_io(audit_path.clone(), io),
            None => AuditJournal::open(&audit_path)?,
        };
        #[cfg(not(test))]
        let mut journal = AuditJournal::open(&audit_path)?;
        let mut report = ExecutionReport::new(
            &selected_targets,
            prepared.notes,
            confirmation_digest,
            false,
            Some(audit_path.clone()),
        );

        let total = selected_targets.len();
        let mut executed_fingerprints = HashSet::new();
        let auth_context = AuthorizationContext {
            scan_roots: Vec::new(),
            audit_log: Some(audit_path.clone()),
            expected_identity: None,
        };
        let cancel = request.cancel.clone();
        let mut halt_reason = None;
        for validated_target in &selected_targets {
            if cancel
                .as_ref()
                .is_some_and(|flag| flag.is_cancel_requested())
            {
                report.record_outcome(
                    validated_target.target(),
                    OutcomeStatus::canceled_before_start(),
                );
                on_progress(ExecutionProgress {
                    completed: report.succeeded + report.failed + report.skipped,
                    total,
                    target_id: validated_target.target().id.clone(),
                    status: ExecutionTargetStatus::Skipped,
                    message: "canceled".to_string(),
                });
                // Remaining targets are not started once cancel is observed.
                halt_reason = Some(OutcomeStatus::CANCELED_BEFORE_START);
                break;
            }

            let target = validated_target.target();
            let started_at = Instant::now();
            let dispatch_attempted =
                executed_fingerprints.insert(validated_target.fingerprint().clone());

            if !dispatch_attempted {
                let message = format!(
                    "duplicate action fingerprint rejected before execution: {}",
                    validated_target.fingerprint().as_str()
                );
                report.record_outcome(
                    target,
                    OutcomeStatus::Failed {
                        message: message.clone(),
                    },
                );
                on_progress(ExecutionProgress {
                    completed: report.succeeded + report.failed + report.skipped,
                    total,
                    target_id: target.id.clone(),
                    status: ExecutionTargetStatus::Failed,
                    message,
                });
                continue;
            }

            let authorization = self.authorize_target(validated_target, &auth_context).and_then(|prepared| {
                let ActionPrep::Ready(mut authorized) = prepared else { return Ok(prepared); };
                if let Some(expected) = bindings.browser_registrations.get(target.id.as_str()) {
                    let family = crate::rules::windows_cache_family(validated_target.rule_id()).ok_or_else(|| anyhow!("browser rule unavailable"))?;
                    let path = target.path.as_deref().ok_or_else(|| anyhow!("browser cache path unavailable"))?;
                    let current = crate::rules::windows_caches::stable_browser_registration(family, path)?;
                    if current.as_ref() != Some(expected) {
                        bail!("browser profile registration changed immediately before dispatch; preview again");
                    }
                }
                if let Some((_, binding)) = bindings.providers.iter().find(|(id, _)| id == target.id.as_str()) {
                    let live = provider::resolve(validated_target, &mut Vec::new())?;
                    if live.as_ref() != Some(binding) { bail!("provider identity changed immediately before dispatch; preview again") }
                    authorized.bind_provider_program(&binding.program, &binding.prefix_args);
                }
                Ok(ActionPrep::Ready(authorized))
            });
            let authorized = match authorization {
                Ok(ActionPrep::Skipped { message }) => {
                    let transition = journal.next_transition();
                    let duration_ms = u64::try_from(started_at.elapsed().as_millis()).ok();
                    let terminal = execution_audit_record(
                        &journal,
                        transition,
                        ExecutionOutcomeCode::Skipped,
                        Some(skip_error_code(&message)),
                        target,
                        duration_ms,
                    )?;
                    if let Err(audit_error) = journal.write_terminal(terminal) {
                        let audit_message = format!(
                            "safety skip ({message}); audit persistence failed: {audit_error}"
                        );
                        let message = sanitize_process_output(
                            audit_message.as_bytes(),
                            EXECUTOR_DIAGNOSTIC_CAP,
                        );
                        report.record_outcome(
                            target,
                            OutcomeStatus::Failed {
                                message: message.clone(),
                            },
                        );
                        on_progress(ExecutionProgress {
                            completed: report.succeeded + report.failed + report.skipped,
                            total,
                            target_id: target.id.clone(),
                            status: ExecutionTargetStatus::Failed,
                            message,
                        });
                        halt_reason = Some("execution halted after audit persistence failure");
                        break;
                    }
                    report.record_outcome(
                        target,
                        OutcomeStatus::Skipped {
                            reason: message.clone(),
                        },
                    );
                    on_progress(ExecutionProgress {
                        completed: report.succeeded + report.failed + report.skipped,
                        total,
                        target_id: target.id.clone(),
                        status: ExecutionTargetStatus::Skipped,
                        message: format!("skipped: {message}"),
                    });
                    continue;
                }
                Ok(ActionPrep::Ready(authorized)) => authorized,
                Err(error) => {
                    let message = sanitize_process_output(
                        error.to_string().as_bytes(),
                        EXECUTOR_DIAGNOSTIC_CAP,
                    );
                    let transition = journal.next_transition();
                    let duration_ms = u64::try_from(started_at.elapsed().as_millis()).ok();
                    let terminal = execution_audit_record(
                        &journal,
                        transition,
                        ExecutionOutcomeCode::Failed,
                        Some(ExecutionErrorCode::AuthorizationDenied),
                        target,
                        duration_ms,
                    )?;
                    if let Err(audit_error) = journal.write_terminal(terminal) {
                        let audit_message = format!(
                            "authorization denied ({message}); audit persistence failed: {audit_error}"
                        );
                        let message = sanitize_process_output(
                            audit_message.as_bytes(),
                            EXECUTOR_DIAGNOSTIC_CAP,
                        );
                        report.record_outcome(
                            target,
                            OutcomeStatus::Failed {
                                message: message.clone(),
                            },
                        );
                        on_progress(ExecutionProgress {
                            completed: report.succeeded + report.failed + report.skipped,
                            total,
                            target_id: target.id.clone(),
                            status: ExecutionTargetStatus::Failed,
                            message,
                        });
                        halt_reason = Some("execution halted after audit persistence failure");
                        break;
                    }
                    report.record_outcome(
                        target,
                        OutcomeStatus::Failed {
                            message: message.clone(),
                        },
                    );
                    on_progress(ExecutionProgress {
                        completed: report.succeeded + report.failed + report.skipped,
                        total,
                        target_id: target.id.clone(),
                        status: ExecutionTargetStatus::Failed,
                        message,
                    });
                    continue;
                }
            };

            let transition = journal.next_transition();
            let started_event = execution_audit_record(
                &journal,
                transition,
                ExecutionOutcomeCode::Started,
                None,
                target,
                None,
            )?;
            if let Err(error) = journal.write_started_durable(&started_event) {
                let message = format!("audit-blocked before side effect: {error}");
                report.record_outcome(
                    target,
                    OutcomeStatus::Failed {
                        message: message.clone(),
                    },
                );
                on_progress(ExecutionProgress {
                    completed: report.succeeded + report.failed + report.skipped,
                    total,
                    target_id: target.id.clone(),
                    status: ExecutionTargetStatus::Failed,
                    message,
                });
                halt_reason = Some("execution halted after audit persistence failure");
                break;
            }

            // A holder or replacement can appear during the durable started write.
            // Recheck live eligibility and saved identity before either path is handed to trash.
            let outcome = if is_shader_leaf(validated_target)
                || validated_target.rule_id() == crate::scan::downloads::RULE
            {
                match self.safety.authorize(validated_target, &auth_context) {
                    Ok(live) => self.dispatch_authorized(&live, target, cancel.as_deref()),
                    Err(denial) => Ok(ActionStatus::Skipped {
                        message: denial.to_string(),
                    }),
                }
            } else {
                match check_project_occupancy(validated_target) {
                    Ok(()) => self.dispatch_authorized(&authorized, target, cancel.as_deref()),
                    Err(refusal) => Ok(ActionStatus::Skipped {
                        message: refusal.observation.code().to_owned(),
                    }),
                }
            };
            let duration_ms = u64::try_from(started_at.elapsed().as_millis()).ok();
            let finish_transition = journal.next_transition();
            let (progress_status, progress_message, outcome_status, terminal) = match outcome {
                Ok(ActionStatus::Success { .. }) => (
                    ExecutionTargetStatus::Succeeded,
                    "completed".to_string(),
                    OutcomeStatus::Succeeded,
                    execution_audit_record(
                        &journal,
                        finish_transition,
                        ExecutionOutcomeCode::Succeeded,
                        None,
                        target,
                        duration_ms,
                    )?,
                ),
                Ok(ActionStatus::Skipped { message }) => (
                    ExecutionTargetStatus::Skipped,
                    format!("skipped: {message}"),
                    OutcomeStatus::Skipped {
                        reason: message.clone(),
                    },
                    execution_audit_record(
                        &journal,
                        finish_transition,
                        ExecutionOutcomeCode::Skipped,
                        Some(skip_error_code(&message)),
                        target,
                        duration_ms,
                    )?,
                ),
                Err(error) => {
                    let message = error.to_string();
                    (
                        ExecutionTargetStatus::Failed,
                        message.clone(),
                        OutcomeStatus::Failed {
                            message: message.clone(),
                        },
                        execution_audit_record(
                            &journal,
                            finish_transition,
                            ExecutionOutcomeCode::Failed,
                            Some(failure_error_code(&target.action)),
                            target,
                            duration_ms,
                        )?,
                    )
                }
            };

            if let Err(error) = journal.write_terminal(terminal) {
                // Side effect already ran; durable terminal record failed.
                let message = format!(
                    "action result known ({progress_message}); audit persistence failed: {error}"
                );
                report.record_outcome(
                    target,
                    OutcomeStatus::Failed {
                        message: message.clone(),
                    },
                );
                on_progress(ExecutionProgress {
                    completed: report.succeeded + report.failed + report.skipped,
                    total,
                    target_id: target.id.clone(),
                    status: ExecutionTargetStatus::Unknown,
                    message,
                });
                halt_reason = Some("execution halted after audit persistence failure");
                break;
            }

            report.record_outcome(target, outcome_status);
            on_progress(ExecutionProgress {
                completed: report.succeeded + report.failed + report.skipped,
                total,
                target_id: target.id.clone(),
                status: progress_status,
                message: progress_message,
            });
        }

        if let Some(reason) = halt_reason {
            report.record_remaining_skipped(&selected_targets, reason);
        }
        let _ = journal.flush();
        report.assert_consistent();
        Ok(report)
    }

    fn authorize_target(
        &self,
        validated: &ValidatedTarget,
        context: &AuthorizationContext,
    ) -> Result<ActionPrep> {
        let mut context = AuthorizationContext {
            scan_roots: context.scan_roots.clone(),
            audit_log: context.audit_log.clone(),
            expected_identity: validated.path_identity().cloned(),
        };

        match self.safety.authorize(validated, &context) {
            Ok(authorized) => {
                context.expected_identity = None;
                Ok(ActionPrep::Ready(authorized))
            }
            Err(denial)
                if denial.category == ProtectionCategory::ProtectedSubtree
                    && denial.message.contains(SELF_CLEAN_SKIP_MESSAGE) =>
            {
                Ok(ActionPrep::Skipped {
                    message: SELF_CLEAN_SKIP_MESSAGE.to_string(),
                })
            }
            Err(denial) if is_shader_leaf(validated) => Ok(ActionPrep::Skipped {
                message: denial.to_string(),
            }),
            Err(denial) => Err(anyhow!(denial.to_string())),
        }
    }

    fn dispatch_authorized(
        &self,
        authorized: &AuthorizedAction,
        target: &CleanTarget,
        cancel: Option<&FlagCancelObserver>,
    ) -> Result<ActionStatus> {
        let _ = target;
        match authorized.action() {
            CleanAction::Command {
                program,
                args,
                cwd,
                irreversible: _,
            } => {
                let request = CommandRequest {
                    program: program.clone(),
                    args: args.clone(),
                    cwd: cwd.clone(),
                };
                let noop = NoopCancelObserver;
                let observer: &dyn CancelObserver = match cancel {
                    Some(flag) => flag,
                    None => &noop,
                };
                let outcome = self.command_runner.run_with_cancel(&request, observer)?;
                Ok(ActionStatus::Success {
                    command: Some(command_argv(&request)),
                    exit_code: outcome.code,
                    action_path: cwd.clone().or_else(|| Some(PathBuf::from(program))),
                })
            }
            CleanAction::MoveToTrash { path } => {
                let path = authorized.trash_path().unwrap_or(path.as_path());
                self.trash_runner.move_to_trash(path)?;
                Ok(ActionStatus::Success {
                    command: None,
                    exit_code: None,
                    action_path: Some(path.to_path_buf()),
                })
            }
            CleanAction::DeletePermanently { .. } => {
                bail!("permanent delete is disabled in this build")
            }
            CleanAction::NoopInspectOnly => Ok(ActionStatus::Skipped {
                message: "inspect-only target has no executable cleanup action".to_string(),
            }),
        }
    }
}

enum ActionPrep {
    Ready(AuthorizedAction),
    Skipped { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActionStatus {
    Success {
        command: Option<Vec<String>>,
        exit_code: Option<i32>,
        action_path: Option<PathBuf>,
    },
    Skipped {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        fs,
        path::{Path, PathBuf},
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use anyhow::{Result, anyhow};
    use serde_json::Value;
    use tempfile::TempDir;

    use super::*;
    use crate::model::{
        CleanAction, CleanTarget, CleanupPlan, Ecosystem, Evidence, RiskLevel, Scope, TargetKind,
    };

    fn test_validated_plan(plan: &CleanupPlan) -> ValidatedPlan {
        ValidatedPlan::from_cleanup_plan_for_test(plan.clone())
    }

    include!("windows_cache_tests.rs");
    include!("existing_rule_tests.rs");

    #[cfg(windows)]
    #[test]
    fn busy_after_preview_does_not_block_an_idle_sibling_move() {
        let fixture = TempDir::new().unwrap();
        let root = fixture.path();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::create_dir_all(root.join("node_modules/pkg/lib")).unwrap();
        let file = root.join("node_modules/pkg/lib/module.js");
        fs::write(&file, "module").unwrap();
        let idle = root.join(".next/cache");
        fs::create_dir_all(&idle).unwrap();
        let plan = crate::scan::ProjectScanner::new()
            .scan_roots(&[root.to_owned()])
            .unwrap();
        let ids = plan
            .targets
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 2);
        let validated = crate::plan::validate_scanned_plan(&plan).unwrap();
        let digest = confirmation_digest(&validated, &ids).unwrap();
        let _held = fs::File::open(&file).unwrap();
        let trash = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash.clone());
        let report = executor
            .run_plan(
                &validated,
                ExecutionRequest {
                    execute: true,
                    selected: ids,
                    expected_digest: Some(digest),
                    audit_log: Some(root.join("audit.jsonl")),
                    cancel: None,
                },
            )
            .unwrap();
        assert_eq!((report.succeeded, report.skipped), (1, 1), "{report:?}");
        let paths = trash.paths();
        assert_eq!(paths.len(), 1);
        assert!(crate::filesystem::paths_equal(&paths[0], &idle));
        assert!(file.is_file());
    }

    #[test]
    fn generated_rules_roundtrip_real_scan_plan_preview_and_fake_trash() {
        use crate::rules::windows_caches::{OwnerState, with_owner_state_for_test};
        with_owner_state_for_test(OwnerState::Idle, || {
            for rule in crate::rules::GENERATED_PROJECT_RULES {
                let (fixture, _, evidence) = crate::rules::generated_fixture(rule);
                let plan = crate::scan::ProjectScanner::new()
                    .scan_roots(&[fixture.path().to_path_buf()])
                    .expect("real scan");
                let observation =
                    crate::plan::untrusted_plan_from_scan(&plan).expect("real v2 conversion");
                let selected = observation
                    .targets
                    .iter()
                    .find(|target| target.rule_id == rule.id)
                    .unwrap_or_else(|| panic!("{} missing", rule.id));
                assert!(!selected.selected_by_default);
                if rule.id == "zig.out" {
                    assert!(matches!(
                        selected.intent,
                        crate::model::CleanupIntent::InspectOnly { .. }
                    ));
                    continue;
                }
                assert!(
                    matches!(
                        selected.intent,
                        crate::model::CleanupIntent::TrashProjectArtifact { .. }
                    ),
                    "{}: {:?}",
                    rule.id,
                    selected.sizing_warnings
                );
                let selected_id = selected.id.clone();
                let validated =
                    crate::plan::validate_plan(&observation).expect("production registry");
                let trash = RecordingTrashRunner::default();
                let executor = test_executor(RecordingCommandRunner::default(), trash.clone());
                let preview = executor
                    .run_plan(
                        &validated,
                        ExecutionRequest {
                            selected: vec![selected_id.clone()],
                            execute: false,
                            audit_log: None,
                            expected_digest: None,
                            cancel: None,
                        },
                    )
                    .expect("live preview");
                let request = ExecutionRequest {
                    selected: vec![selected_id],
                    execute: true,
                    audit_log: Some(fixture.path().join("audit.jsonl")),
                    expected_digest: Some(preview.confirmation_digest),
                    cancel: None,
                };
                let report = executor
                    .run_plan(&validated, request.clone())
                    .expect("fake execution");
                assert_eq!(report.succeeded, 1, "{}: {:?}", rule.id, report.failures);
                assert_eq!(trash.paths().len(), 1);
                assert!(evidence.exists(), "fake runner keeps fixture output");
                let secret = fixture.path().join(rule.relative).join(if cfg!(windows) {
                    ".ENV.local"
                } else {
                    ".env.local"
                });
                fs::write(&secret, "retained secret").expect("live drift sentinel");
                assert!(
                    executor.run_plan(&validated, request).is_err(),
                    "{} live secret drift",
                    rule.id
                );
                assert_eq!(trash.paths().len(), 1);
                assert_eq!(
                    fs::read_to_string(secret).expect("retained secret"),
                    "retained secret"
                );
            }
        });
    }

    #[test]
    fn dry_run_does_not_call_command_or_trash_runners() {
        let fixture = TempDir::new().expect("temp dir");
        let cleanup_path = fixture.path().join("node_modules");
        fs::create_dir_all(&cleanup_path).expect("cleanup dir");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path.clone()),
            )],
        };
        let command_runner = RecordingCommandRunner::default();
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(command_runner.clone(), trash_runner.clone());

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: false,
                    audit_log: None,
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("dry-run succeeds");

        assert!(report.dry_run);
        assert_eq!(report.selected, 1);
        assert_eq!(report.attempted, 1);
        assert_eq!(report.skipped, 1);
        assert_eq!(report.outcomes.len(), 1);
        assert_eq!(
            report.confirmation_digest,
            confirmation_digest(&test_validated_plan(&plan), &plan.default_selected_ids())
                .expect("confirmation digest")
        );
        assert!(cleanup_path.exists(), "dry-run must not move fixture");
        assert!(command_runner.requests().is_empty());
        assert!(trash_runner.paths().is_empty());
    }

    #[test]
    fn execution_report_round_trips_with_outcomes_and_capacity_confidence() {
        let fixture = TempDir::new().expect("temp dir");
        let mut verified = target(
            "verified",
            CleanAction::MoveToTrash {
                path: fixture.path().join("verified"),
            },
            Some(fixture.path().join("verified")),
        );
        verified.estimated_bytes = 100;
        let mut partial = target(
            "partial",
            CleanAction::MoveToTrash {
                path: fixture.path().join("partial"),
            },
            Some(fixture.path().join("partial")),
        );
        partial.estimated_bytes = 50;
        partial.size_complete = false;
        let mut unknown = target(
            "unknown",
            CleanAction::MoveToTrash {
                path: fixture.path().join("unknown"),
            },
            Some(fixture.path().join("unknown")),
        );
        unknown.estimated_bytes = 0;
        unknown.size_complete = false;
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![verified, partial, unknown],
        };
        let validated = test_validated_plan(&plan);

        let report = test_executor(
            RecordingCommandRunner::default(),
            RecordingTrashRunner::default(),
        )
        .run_plan(
            &validated,
            ExecutionRequest {
                selected: validated.default_selected_ids(),
                execute: false,
                audit_log: None,
                expected_digest: None,
                cancel: None,
            },
        )
        .expect("dry-run report");

        assert_eq!(report.selected, 3);
        assert_eq!(report.attempted, 3);
        assert_eq!(report.succeeded + report.failed + report.skipped, 3);
        assert_eq!(report.outcomes.len(), 3);
        assert_eq!(report.estimated_recoverable.verified_bytes, 100);
        assert_eq!(report.estimated_recoverable.partial_lower_bound_bytes, 50);
        assert_eq!(report.estimated_recoverable.unknown_target_count, 1);
        assert_eq!(
            report.outcomes[0].estimated_recoverable,
            CapacityEstimate::Verified { bytes: 100 }
        );
        assert_eq!(
            report.outcomes[1].estimated_recoverable,
            CapacityEstimate::Partial {
                lower_bound_bytes: 50
            }
        );
        assert_eq!(
            report.outcomes[2].estimated_recoverable,
            CapacityEstimate::Unknown
        );

        let json = serde_json::to_value(&report).expect("execution report serializes");
        assert_eq!(json["outcomes"][0]["action"]["type"], "move_to_trash");
        assert_eq!(json["outcomes"][0]["status"]["type"], "skipped");
        assert_eq!(
            serde_json::from_value::<ExecutionReport>(json).expect("execution report deserializes"),
            report
        );

        let failure = ActionFailure {
            target_id: TargetId::new("failed.target"),
            message: "sanitized failure".to_string(),
        };
        let failure_json = serde_json::to_string(&failure).expect("failure serializes");
        assert_eq!(
            serde_json::from_str::<ActionFailure>(&failure_json).expect("failure deserializes"),
            failure
        );
    }

    #[test]
    fn confirmation_digest_is_stable_and_sensitive_to_manifest_and_selection() {
        let fixture = TempDir::new().expect("temp dir");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "first",
                    CleanAction::MoveToTrash {
                        path: fixture.path().join("first"),
                    },
                    Some(fixture.path().join("first")),
                ),
                target(
                    "second",
                    CleanAction::MoveToTrash {
                        path: fixture.path().join("second"),
                    },
                    Some(fixture.path().join("second")),
                ),
            ],
        };
        let validated = test_validated_plan(&plan);
        let first_id = plan.targets[0].id.clone();
        let second_id = plan.targets[1].id.clone();

        let digest = confirmation_digest(&validated, &[first_id.clone(), second_id.clone()])
            .expect("confirmation digest");
        let reordered = confirmation_digest(
            &validated,
            &[second_id.clone(), first_id.clone(), first_id.clone()],
        )
        .expect("reordered confirmation digest");
        let different_selection =
            confirmation_digest(&validated, &[first_id]).expect("selection digest");
        let mut changed_plan = plan.clone();
        changed_plan.targets[0].estimated_bytes += 1;
        let changed_manifest = confirmation_digest(
            &test_validated_plan(&changed_plan),
            &changed_plan.default_selected_ids(),
        )
        .expect("changed manifest digest");

        assert_eq!(digest, reordered);
        assert_ne!(digest, different_selection);
        assert_ne!(digest, changed_manifest);
        assert_eq!(digest.as_str().len(), 64);
    }

    #[test]
    fn stale_confirmation_rejects_before_audit_or_side_effects() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let first_path = fixture.path().join("first");
        let second_path = fixture.path().join("second");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "first",
                    CleanAction::MoveToTrash {
                        path: first_path.clone(),
                    },
                    Some(first_path.clone()),
                ),
                target(
                    "second",
                    CleanAction::MoveToTrash {
                        path: second_path.clone(),
                    },
                    Some(second_path.clone()),
                ),
            ],
        };
        let validated = test_validated_plan(&plan);
        let stale = confirmation_digest(&validated, &[plan.targets[0].id.clone()])
            .expect("stale selection digest");
        let actual = confirmation_digest(&validated, &validated.default_selected_ids())
            .expect("current selection digest");
        let trash = RecordingTrashRunner::default();

        let error = test_executor(RecordingCommandRunner::default(), trash.clone())
            .run_plan(
                &validated,
                ExecutionRequest {
                    selected: validated.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: Some(stale.clone()),
                    cancel: None,
                },
            )
            .expect_err("stale confirmation rejects");

        assert!(matches!(
            error.downcast_ref::<ExecutionError>(),
            Some(ExecutionError::StaleConfirmation {
                expected_digest,
                actual_digest,
            }) if expected_digest == &stale && actual_digest == &actual
        ));
        assert!(trash.paths().is_empty());
        assert!(!audit_path.exists());
        assert!(first_path.exists());
        assert!(second_path.exists());
    }

    #[test]
    fn duplicate_selection_is_deduplicated_and_noted() {
        let fixture = TempDir::new().expect("temp dir");
        let cleanup_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path),
            )],
        };
        let validated = test_validated_plan(&plan);
        let selected_id = plan.targets[0].id.clone();

        let report = test_executor(
            RecordingCommandRunner::default(),
            RecordingTrashRunner::default(),
        )
        .run_plan(
            &validated,
            ExecutionRequest {
                selected: vec![
                    selected_id.clone(),
                    selected_id.clone(),
                    selected_id.clone(),
                ],
                execute: false,
                audit_log: None,
                expected_digest: None,
                cancel: None,
            },
        )
        .expect("duplicate selection is normalized");

        assert_eq!(report.selected, 1);
        assert_eq!(report.attempted, 1);
        assert_eq!(report.outcomes.len(), 1);
        assert_eq!(
            report.notes,
            vec![ExecutionNote::DuplicateSelectionRemoved {
                target_id: selected_id
            }]
        );
    }

    #[test]
    fn command_action_uses_program_and_argv_without_shell_composition() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let manifest = fixture.path().join("Cargo.toml");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "test.command",
                CleanAction::Command {
                    program: "cargo".to_string(),
                    args: vec![
                        "clean".to_string(),
                        "--manifest-path".to_string(),
                        manifest.display().to_string(),
                    ],
                    cwd: None,
                    irreversible: true,
                },
                Some(fixture.path().join("target")),
            )],
        };
        let command_runner = RecordingCommandRunner::default();
        let executor = test_executor(command_runner.clone(), RecordingTrashRunner::default());

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("execute succeeds");

        assert_eq!(report.succeeded, 1);
        assert_eq!(
            report.outcomes[0].action,
            ActionKind::Command { irreversible: true }
        );
        assert_eq!(
            command_runner.requests(),
            vec![CommandRequest {
                program: "cargo".to_string(),
                args: vec![
                    "clean".to_string(),
                    "--manifest-path".to_string(),
                    manifest.display().to_string(),
                ],
                cwd: None,
            }]
        );

        let records = read_jsonl(&audit_path);
        let text = serde_json::to_string(&records).expect("records serialize");
        assert!(
            !text.contains("\"command\":"),
            "journal must not store argv: {text}"
        );
        assert!(!text.contains(&manifest.display().to_string()));
        assert!(records.iter().any(|r| r["outcome_code"] == "started"));
        let finished = records
            .iter()
            .find(|r| r["outcome_code"] == "succeeded")
            .expect("finished record");
        assert_eq!(finished["record_kind"], "execution_transition");
        assert_eq!(finished["evidence"]["action_kind"], "command");
        assert_eq!(
            finished["evidence"]["target_identity_sha256"],
            identity_sha256(plan.targets[0].id.as_str())
        );
        assert!(finished.get("operation_id").is_some());
        assert!(finished.get("transition").is_some());
    }

    #[test]
    fn trash_action_uses_only_path_from_cleanup_plan() {
        let fixture = TempDir::new().expect("temp dir");
        let cleanup_path = fixture.path().join("node_modules");
        let audit_path = fixture.path().join("audit.jsonl");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path.clone()),
            )],
        };
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash_runner.clone());

        executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("execute succeeds");

        assert_eq!(trash_runner.paths(), vec![cleanup_path]);
    }

    #[test]
    fn audit_records_success_and_failure_while_job_continues() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let trash_path = fixture.path().join(".pytest_cache");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "python.pytest_cache",
                    CleanAction::MoveToTrash {
                        path: trash_path.clone(),
                    },
                    Some(trash_path),
                ),
                target(
                    "rust.target",
                    CleanAction::Command {
                        program: "cargo".to_string(),
                        args: vec!["clean".to_string()],
                        cwd: None,
                        irreversible: true,
                    },
                    None,
                ),
            ],
        };
        let command_runner = RecordingCommandRunner::failing("cargo unavailable");
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(command_runner, trash_runner.clone());

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("job returns failure report instead of aborting");

        assert_eq!(report.succeeded, 1);
        assert_eq!(report.failed, 1);
        assert!(report.has_failures());
        assert_eq!(trash_runner.paths().len(), 1);

        let records = read_jsonl(&audit_path);
        assert_eq!(records.len(), 4);
        let finished: Vec<_> = records
            .iter()
            .filter(|r| r["outcome_code"] == "succeeded" || r["outcome_code"] == "failed")
            .collect();
        assert_eq!(finished.len(), 2);
        assert_eq!(finished[0]["outcome_code"], "succeeded");
        assert_eq!(finished[1]["outcome_code"], "failed");
        assert_eq!(finished[1]["error_code"], "command_failed");
        let text = serde_json::to_string(&records).expect("records serialize");
        assert!(!text.contains("cargo unavailable"));
        assert!(!text.contains("\"command\":"));
    }

    #[test]
    fn trash_failure_reports_target_and_continues_remaining_targets() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let locked_path = fixture.path().join("node_modules");
        let later_path = fixture.path().join(".pytest_cache");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: locked_path.clone(),
                    },
                    Some(locked_path.clone()),
                ),
                target(
                    "python.pytest_cache",
                    CleanAction::MoveToTrash {
                        path: later_path.clone(),
                    },
                    Some(later_path.clone()),
                ),
            ],
        };
        let failed_id = plan.targets[0].id.clone();
        let trash_runner =
            RecordingTrashRunner::failing_on(&locked_path, "Access denied: file is locked");
        let executor = test_executor(RecordingCommandRunner::default(), trash_runner.clone());

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("job returns a partial-failure report");

        assert_eq!(report.attempted, 2);
        assert_eq!(report.succeeded, 1);
        assert_eq!(report.failed, 1);
        assert_eq!(report.failures[0].target_id, failed_id);
        assert!(
            report.failures[0].message.contains("locked"),
            "locked-file style error should be preserved"
        );
        assert_eq!(trash_runner.paths(), vec![locked_path, later_path]);

        let records = read_jsonl(&audit_path);
        assert_eq!(records.len(), 4);
        let finished: Vec<_> = records
            .iter()
            .filter(|r| r["outcome_code"] == "succeeded" || r["outcome_code"] == "failed")
            .collect();
        assert_eq!(finished.len(), 2);
        assert_eq!(finished[0]["outcome_code"], "failed");
        assert_eq!(finished[0]["error_code"], "trash_failed");
        assert_eq!(finished[1]["outcome_code"], "succeeded");
    }

    #[test]
    fn permanent_delete_action_is_rejected_before_execution() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let doomed = fixture.path().join("do-not-delete");
        fs::write(&doomed, "keep").expect("fixture file");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "dangerous.delete",
                CleanAction::DeletePermanently {
                    path: doomed.clone(),
                    requires_explicit_flag: true,
                },
                Some(doomed.clone()),
            )],
        };
        let executor = test_executor(
            RecordingCommandRunner::default(),
            RecordingTrashRunner::default(),
        );

        let error = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect_err("disabled permanent delete cannot be selected");

        assert!(error.to_string().contains("permanent delete is disabled"));
        assert!(doomed.exists(), "permanent delete must remain disabled");
    }

    #[test]
    fn observed_execution_reports_per_target_progress() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let first_path = fixture.path().join("node_modules");
        let second_path = fixture.path().join(".pytest_cache");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: first_path.clone(),
                    },
                    Some(first_path),
                ),
                target(
                    "python.pytest_cache",
                    CleanAction::MoveToTrash {
                        path: second_path.clone(),
                    },
                    Some(second_path),
                ),
            ],
        };
        let executor = test_executor(
            RecordingCommandRunner::default(),
            RecordingTrashRunner::default(),
        );
        let mut progress = Vec::new();

        let report = executor
            .run_plan_with_progress(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
                |event| progress.push(event),
            )
            .expect("execute succeeds");

        assert_eq!(report.succeeded, 2);
        assert_eq!(progress.len(), 2);
        assert_eq!(progress[0].completed, 1);
        assert_eq!(progress[0].total, 2);
        assert_eq!(progress[0].target_id, plan.targets[0].id);
        assert_eq!(progress[0].status, ExecutionTargetStatus::Succeeded);
        assert_eq!(progress[1].completed, 2);
        assert_eq!(progress[1].total, 2);
        assert_eq!(progress[1].target_id, plan.targets[1].id);
        assert_eq!(progress[1].status, ExecutionTargetStatus::Succeeded);
    }

    #[test]
    fn observed_execution_progress_reports_success_and_failure_outcomes() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let success_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: success_path.clone(),
                    },
                    Some(success_path),
                ),
                target(
                    "rust.target",
                    CleanAction::Command {
                        program: "cargo".to_string(),
                        args: vec!["clean".to_string()],
                        cwd: None,
                        irreversible: true,
                    },
                    None,
                ),
            ],
        };
        let executor = test_executor(
            RecordingCommandRunner::failing("cargo unavailable"),
            RecordingTrashRunner::default(),
        );
        let mut progress = Vec::new();

        let report = executor
            .run_plan_with_progress(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
                |event| progress.push(event),
            )
            .expect("execute returns partial-failure report");

        assert_eq!(report.succeeded, 1);
        assert_eq!(report.skipped, 0);
        assert_eq!(report.failed, 1);
        assert_eq!(progress.len(), 2);
        assert_eq!(progress[0].status, ExecutionTargetStatus::Succeeded);
        assert_eq!(progress[0].message, "completed");
        assert_eq!(progress[1].status, ExecutionTargetStatus::Failed);
        assert!(progress[1].message.contains("cargo unavailable"));
    }

    #[test]
    fn inspect_only_selection_is_rejected_before_audit_or_runner_calls() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "cargo.home.inspect",
                CleanAction::NoopInspectOnly,
                None,
            )],
        };
        let command_runner = RecordingCommandRunner::default();
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(command_runner.clone(), trash_runner.clone());

        let error = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect_err("inspect-only target cannot be selected");

        assert!(matches!(
            error.downcast_ref::<ExecutionError>(),
            Some(ExecutionError::InspectOnlyTarget { target_id })
                if target_id == &plan.targets[0].id
        ));
        assert!(command_runner.requests().is_empty());
        assert!(trash_runner.paths().is_empty());
        assert!(!audit_path.exists());
    }

    #[test]
    fn target_containing_running_executable_is_skipped_before_command_runs() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let current_exe = std::env::current_exe().expect("current executable path");
        let current_exe_dir = current_exe.parent().expect("current executable has parent");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "test.self_clean",
                CleanAction::Command {
                    program: "cargo".to_string(),
                    args: vec!["clean".to_string()],
                    cwd: None,
                    irreversible: true,
                },
                Some(current_exe_dir.to_path_buf()),
            )],
        };
        let command_runner = RecordingCommandRunner::default();
        let executor = test_executor(command_runner.clone(), RecordingTrashRunner::default());
        let mut progress = Vec::new();

        let report = executor
            .run_plan_with_progress(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
                |event| progress.push(event),
            )
            .expect("self-clean target is skipped");

        assert_eq!(
            report.failed, 0,
            "self-clean should skip, not fail: {:?}",
            report.failures
        );
        assert_eq!(report.succeeded, 0);
        assert_eq!(report.skipped, 1);
        assert!(command_runner.requests().is_empty());
        assert_eq!(progress.len(), 1);
        assert_eq!(progress[0].status, ExecutionTargetStatus::Skipped);
        assert!(progress[0].message.contains(SELF_CLEAN_SKIP_MESSAGE));

        let records = read_jsonl(&audit_path);
        assert_eq!(records[0]["outcome_code"], "skipped");
        assert_eq!(records[0]["error_code"], "self_clean_skip");
        let text = serde_json::to_string(&records).expect("records serialize");
        assert!(!text.contains(SELF_CLEAN_SKIP_MESSAGE));
        assert!(!text.contains("\"path\""));
    }

    #[test]
    fn safety_skip_audit_failure_halts_before_later_side_effects() {
        struct FailFirstWriteIo {
            writes: usize,
        }
        impl JournalIo for FailFirstWriteIo {
            fn write_line(&mut self, _line: &str) -> Result<()> {
                self.writes += 1;
                if self.writes == 1 {
                    bail!("injected safety-skip audit failure");
                }
                Ok(())
            }
            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
            fn sync_data(&mut self) -> Result<()> {
                Ok(())
            }
        }

        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let current_exe = std::env::current_exe().expect("current executable path");
        let self_clean_path = current_exe
            .parent()
            .expect("current executable has parent")
            .to_path_buf();
        let later_path = fixture.path().join("later").join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "test.self_clean",
                    CleanAction::Command {
                        program: "cargo".to_string(),
                        args: vec!["clean".to_string()],
                        cwd: None,
                        irreversible: true,
                    },
                    Some(self_clean_path),
                ),
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: later_path.clone(),
                    },
                    Some(later_path),
                ),
            ],
        };
        let trash = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash.clone())
            .with_journal_io(Box::new(FailFirstWriteIo { writes: 0 }));

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("audit failure is represented in the report");

        assert!(trash.paths().is_empty(), "later target must not dispatch");
        assert_eq!(report.selected, 2);
        assert_eq!(report.attempted, 2);
        assert_eq!(report.failed, 1);
        assert_eq!(report.skipped, 1);
        assert_eq!(report.outcomes.len(), 2);
        assert!(matches!(
            &report.outcomes[0].status,
            OutcomeStatus::Failed { message }
                if message.contains("injected safety-skip audit failure")
        ));
        assert!(matches!(
            &report.outcomes[1].status,
            OutcomeStatus::Skipped { reason }
                if reason.contains("audit persistence failure")
        ));
    }

    #[test]
    fn authorization_denial_is_audited_before_later_target_dispatch() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let denied_path = fixture.path().join("denied").join("node_modules");
        let allowed_path = fixture.path().join("allowed").join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: denied_path.clone(),
                    },
                    Some(denied_path.clone()),
                ),
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: allowed_path.clone(),
                    },
                    Some(allowed_path.clone()),
                ),
            ],
        };
        let command_runner = RecordingCommandRunner::default();
        let trash_runner = RecordingTrashRunner::default();
        let authorization_calls = Arc::new(AtomicUsize::new(0));
        let executor = test_executor(command_runner.clone(), trash_runner.clone())
            .with_safety_policy(
                SafetyPolicy::from_user_list(UserProtectionList::empty_in_memory_for_tests_only())
                    .with_home(None)
                    .with_current_exe_fn({
                        let authorization_calls = Arc::clone(&authorization_calls);
                        move || {
                            if authorization_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                                Err(std::io::Error::other("\x1b[31mauthorization denied\x07"))
                            } else {
                                std::env::current_exe()
                            }
                        }
                    }),
            );

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("authorization denial returns a partial-failure report");

        assert_eq!(report.attempted, 2);
        assert_eq!(report.failed, 1);
        assert_eq!(report.succeeded, 1);
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].target_id, plan.targets[0].id);
        assert!(!report.failures[0].message.as_bytes().contains(&0x1b));
        assert!(!report.failures[0].message.as_bytes().contains(&0x07));
        assert!(command_runner.requests().is_empty());
        assert_eq!(trash_runner.paths(), vec![allowed_path]);

        let records = read_jsonl(&audit_path);
        assert_eq!(records.len(), 3);
        assert_eq!(records[0]["record_kind"], "execution_transition");
        assert_eq!(records[0]["outcome_code"], "failed");
        assert_eq!(records[0]["error_code"], "authorization_denied");
        assert_eq!(
            records[0]["evidence"]["target_identity_sha256"],
            identity_sha256(plan.targets[0].id.as_str())
        );
        let text = serde_json::to_string(&records).expect("records serialize");
        assert!(!text.contains(&denied_path.display().to_string()));
        assert!(!text.contains("authorization denied"));
        assert!(!text.as_bytes().contains(&0x1b));
        assert!(!text.as_bytes().contains(&0x07));
        assert_eq!(records[1]["outcome_code"], "started");
        assert_eq!(
            records[1]["evidence"]["target_identity_sha256"],
            identity_sha256(plan.targets[1].id.as_str())
        );
    }

    #[test]
    fn explicit_selection_drives_execution() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let chosen_path = fixture.path().join("node_modules");
        let ignored_path = fixture.path().join(".pytest_cache");
        let mut plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: chosen_path.clone(),
                    },
                    Some(chosen_path.clone()),
                ),
                target(
                    "python.pytest_cache",
                    CleanAction::MoveToTrash {
                        path: ignored_path.clone(),
                    },
                    Some(ignored_path),
                ),
            ],
        };
        plan.targets[0].selected_by_default = false;
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash_runner.clone());

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: vec![plan.targets[0].id.clone()],
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("execute succeeds");

        assert_eq!(report.selected, 1);
        assert_eq!(report.succeeded, 1);
        assert_eq!(trash_runner.paths(), vec![chosen_path]);
    }

    #[test]
    fn empty_selection_executes_nothing() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let cleanup_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path),
            )],
        };
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash_runner.clone());

        let dry_run = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: Vec::new(),
                    execute: false,
                    audit_log: None,
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("dry-run succeeds");
        assert_eq!(dry_run.selected, 0);

        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: Vec::new(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("execute succeeds");

        assert_eq!(report.selected, 0);
        assert_eq!(report.attempted, 0);
        assert!(trash_runner.paths().is_empty());
    }

    #[test]
    fn once_ledger_rejects_a_duplicate_fingerprint_before_second_runner_call() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let cleanup_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "node.node_modules",
                    CleanAction::MoveToTrash {
                        path: cleanup_path.clone(),
                    },
                    Some(cleanup_path.clone()),
                ),
                target(
                    "duplicate.node_modules",
                    CleanAction::MoveToTrash {
                        path: cleanup_path.clone(),
                    },
                    Some(cleanup_path.clone()),
                ),
            ],
        };
        let validated = test_validated_plan(&plan);
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash_runner.clone());

        let report = executor
            .run_plan(
                &validated,
                ExecutionRequest {
                    selected: validated.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect("duplicate is recorded as a partial failure");

        assert_eq!(report.succeeded, 1);
        assert_eq!(report.failed, 1);
        assert_eq!(report.attempted, 2);
        assert_eq!(report.outcomes.len(), 2);
        assert_eq!(trash_runner.paths(), vec![cleanup_path]);
        assert!(
            report.failures[0]
                .message
                .contains("duplicate action fingerprint")
        );
        let records = read_jsonl(&audit_path);
        assert!(records.iter().any(|r| r["outcome_code"] == "succeeded"));
        assert_eq!(
            records
                .iter()
                .filter(|r| r["outcome_code"] == "started")
                .count(),
            1
        );
    }

    #[test]
    fn process_command_runner_sanitizes_control_chars_on_failure() {
        use crate::process::{sanitize_process_output, test_support::process_fixture_exe};

        let fixture = process_fixture_exe();

        let runner = ProcessCommandRunner::new();
        let error = runner
            .run_with_cancel(
                &CommandRequest {
                    program: fixture.to_string_lossy().into_owned(),
                    args: vec!["control-stderr".to_string()],
                    cwd: None,
                },
                &NoopCancelObserver,
            )
            .expect_err("control-stderr fixture exits nonzero");

        let message = error.to_string();
        assert!(
            !message.as_bytes().contains(&0x1b),
            "error message must not retain ESC control bytes: {message:?}"
        );
        assert!(
            !message.as_bytes().contains(&0x07),
            "error message must not retain BEL control bytes: {message:?}"
        );
        assert!(
            message.contains("exited with status"),
            "nonzero exit should stay typed in the message: {message}"
        );
        // Sanitizer contract shared with durable-audit consumers.
        let sample = sanitize_process_output(b"\x1b[31m\x07x", 64);
        assert!(!sample.as_bytes().contains(&0x1b));
    }

    #[test]
    fn cancel_is_passed_into_command_runner_for_in_flight_termination() {
        struct CancelAwareRunner {
            observer_polled: Rc<RefCell<bool>>,
        }
        impl CommandRunner for CancelAwareRunner {
            fn run_with_cancel(
                &self,
                _request: &CommandRequest,
                cancel: &dyn CancelObserver,
            ) -> Result<CommandOutcome> {
                // Prove the live observer is consulted during the command path
                // (ProcessCommandRunner forwards this into ProcessRunner).
                let _ = cancel.is_cancel_requested();
                *self.observer_polled.borrow_mut() = true;
                Ok(CommandOutcome {
                    code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                })
            }
        }

        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let target_dir = fixture.path().join("target");
        fs::create_dir_all(&target_dir).expect("target dir");
        let manifest = fixture.path().join("Cargo.toml");
        fs::write(&manifest, "[package]\nname=\"t\"\nversion=\"0.1.0\"\n").expect("manifest");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "test.command",
                CleanAction::Command {
                    program: "tool".to_string(),
                    args: vec!["clean".to_string()],
                    cwd: None,
                    irreversible: true,
                },
                Some(target_dir),
            )],
        };
        let _ = manifest;
        let cancel = Arc::new(FlagCancelObserver::new());
        let polled = Rc::new(RefCell::new(false));
        let executor = test_executor(
            CancelAwareRunner {
                observer_polled: polled.clone(),
            },
            RecordingTrashRunner::default(),
        );
        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: Some(cancel),
                },
            )
            .expect("report");
        assert!(
            *polled.borrow(),
            "command runner must receive cancel observer mid-action; report={report:?}"
        );
        assert_eq!(report.succeeded, 1);
    }

    #[test]
    fn cancel_flag_stops_later_targets_before_dispatch() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let first = fixture.path().join("a");
        let second = fixture.path().join("b");
        fs::create_dir_all(&first).ok();
        fs::create_dir_all(&second).ok();
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![
                target(
                    "first",
                    CleanAction::MoveToTrash {
                        path: first.clone(),
                    },
                    Some(first.clone()),
                ),
                target(
                    "second",
                    CleanAction::MoveToTrash {
                        path: second.clone(),
                    },
                    Some(second.clone()),
                ),
            ],
        };
        let cancel = Arc::new(crate::process::FlagCancelObserver::new());
        cancel.request_cancel();
        let trash = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash.clone());
        let report = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: Some(cancel),
                },
            )
            .expect("cancel produces report");
        assert_eq!(trash.paths().len(), 0, "no side effects after cancel");
        assert_eq!(report.selected, 2);
        assert_eq!(report.attempted, 2);
        assert_eq!(report.skipped, 2);
        assert_eq!(report.outcomes.len(), 2);
        assert!(
            report
                .outcomes
                .iter()
                .all(|outcome| outcome.status.is_canceled_before_start())
        );
    }

    #[test]
    fn started_sync_failure_blocks_side_effect() {
        struct FailSyncIo;
        impl JournalIo for FailSyncIo {
            fn write_line(&mut self, _line: &str) -> Result<()> {
                Ok(())
            }
            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
            fn sync_data(&mut self) -> Result<()> {
                bail!("injected sync failure")
            }
        }

        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let cleanup_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path.clone()),
            )],
        };
        let trash = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash.clone())
            .with_journal_io(Box::new(FailSyncIo));
        let mut progress = Vec::new();

        let report = executor
            .run_plan_with_progress(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
                |event| progress.push(event),
            )
            .expect("audit failure is reported per target");

        assert!(
            trash.paths().is_empty(),
            "started audit must precede dispatch"
        );
        assert_eq!(report.attempted, 1);
        assert_eq!(report.failed, 1);
        assert_eq!(progress.len(), 1);
        assert_eq!(progress[0].status, ExecutionTargetStatus::Failed);
        assert!(
            progress[0]
                .message
                .contains("audit-blocked before side effect")
        );
    }

    #[test]
    fn terminal_audit_failure_reports_unknown_after_side_effect() {
        struct FailTerminalIo {
            writes: usize,
        }
        impl JournalIo for FailTerminalIo {
            fn write_line(&mut self, _line: &str) -> Result<()> {
                self.writes += 1;
                if self.writes == 2 {
                    bail!("injected terminal write failure");
                }
                Ok(())
            }
            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
            fn sync_data(&mut self) -> Result<()> {
                Ok(())
            }
        }

        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let cleanup_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path.clone()),
            )],
        };
        let trash = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash.clone())
            .with_journal_io(Box::new(FailTerminalIo { writes: 0 }));
        let mut progress = Vec::new();

        let report = executor
            .run_plan_with_progress(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: plan.default_selected_ids(),
                    execute: true,
                    audit_log: Some(audit_path),
                    expected_digest: None,
                    cancel: None,
                },
                |event| progress.push(event),
            )
            .expect("terminal audit failure is reported per target");

        assert_eq!(trash.paths(), vec![cleanup_path]);
        assert_eq!(report.attempted, 1);
        assert_eq!(report.succeeded, 0);
        assert_eq!(report.failed, 1);
        assert_eq!(progress.len(), 1);
        assert_eq!(progress[0].status, ExecutionTargetStatus::Unknown);
        assert!(
            progress[0]
                .message
                .contains("injected terminal write failure")
        );
    }

    #[test]
    fn legacy_journal_bytes_fail_closed_and_are_preserved() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let original = concat!(
            r#"{"event":"action_started","timestamp_epoch_ms":1,"run_id":"r1","sequence":1,"plan_digest":"d","target_id":"t1","action":"move_to_trash","command":null,"action_path":"C:/x","estimated_bytes":1}"#,
            "\n"
        );
        fs::write(&audit_path, original).expect("write legacy journal");
        let cleanup_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path),
            )],
        };
        let report = test_executor(
            RecordingCommandRunner::default(),
            RecordingTrashRunner::default(),
        )
        .run_plan(
            &test_validated_plan(&plan),
            ExecutionRequest {
                selected: plan.default_selected_ids(),
                execute: true,
                audit_log: Some(audit_path.clone()),
                expected_digest: None,
                cancel: None,
            },
        )
        .expect("legacy bytes fail closed per target");
        assert_eq!(report.failed, 1);
        assert!(report.failures[0].message.contains("corrupt"));
        assert_eq!(
            fs::read_to_string(&audit_path).expect("preserved"),
            original
        );
    }

    #[test]
    fn unknown_ids_in_selection_are_rejected_atomically() {
        let fixture = TempDir::new().expect("temp dir");
        let audit_path = fixture.path().join("audit.jsonl");
        let cleanup_path = fixture.path().join("node_modules");
        let plan = CleanupPlan {
            version: crate::model::CLEANUP_PLAN_VERSION,
            targets: vec![target(
                "node.node_modules",
                CleanAction::MoveToTrash {
                    path: cleanup_path.clone(),
                },
                Some(cleanup_path.clone()),
            )],
        };
        let trash_runner = RecordingTrashRunner::default();
        let executor = test_executor(RecordingCommandRunner::default(), trash_runner.clone());

        let unknown_id = TargetId::new("ghost.target:none");
        let error = executor
            .run_plan(
                &test_validated_plan(&plan),
                ExecutionRequest {
                    selected: vec![unknown_id.clone(), plan.targets[0].id.clone()],
                    execute: true,
                    audit_log: Some(audit_path.clone()),
                    expected_digest: None,
                    cancel: None,
                },
            )
            .expect_err("unknown selection rejects before execution");

        assert!(matches!(
            error.downcast_ref::<ExecutionError>(),
            Some(ExecutionError::UnknownTarget { target_id }) if target_id == &unknown_id
        ));
        assert!(trash_runner.paths().is_empty());
        assert!(cleanup_path.exists());
        assert!(!audit_path.exists());
    }

    #[derive(Clone, Default)]
    struct RecordingCommandRunner {
        requests: Rc<RefCell<Vec<CommandRequest>>>,
        failure: Rc<RefCell<Option<String>>>,
    }

    impl RecordingCommandRunner {
        fn failing(message: &str) -> Self {
            Self {
                requests: Rc::new(RefCell::new(Vec::new())),
                failure: Rc::new(RefCell::new(Some(message.to_string()))),
            }
        }

        fn requests(&self) -> Vec<CommandRequest> {
            self.requests.borrow().clone()
        }
    }

    impl CommandRunner for RecordingCommandRunner {
        fn run_with_cancel(
            &self,
            request: &CommandRequest,
            cancel: &dyn CancelObserver,
        ) -> Result<CommandOutcome> {
            if cancel.is_cancel_requested() {
                return Err(anyhow!("canceled before command start"));
            }
            self.requests.borrow_mut().push(request.clone());
            if let Some(message) = self.failure.borrow().as_ref() {
                return Err(anyhow!(message.clone()));
            }
            Ok(CommandOutcome {
                code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    }

    #[derive(Clone, Default)]
    struct RecordingTrashRunner {
        paths: Rc<RefCell<Vec<PathBuf>>>,
        failure: Rc<RefCell<Option<(PathBuf, String)>>>,
    }

    impl RecordingTrashRunner {
        fn failing_on(path: &Path, message: &str) -> Self {
            Self {
                paths: Rc::new(RefCell::new(Vec::new())),
                failure: Rc::new(RefCell::new(Some((
                    path.to_path_buf(),
                    message.to_string(),
                )))),
            }
        }

        fn paths(&self) -> Vec<PathBuf> {
            self.paths.borrow().clone()
        }
    }

    impl TrashRunner for RecordingTrashRunner {
        fn move_to_trash(&self, path: &Path) -> Result<()> {
            self.paths.borrow_mut().push(path.to_path_buf());
            if let Some((failure_path, message)) = self.failure.borrow().as_ref()
                && failure_path == path
            {
                return Err(anyhow!(message.clone()));
            }
            Ok(())
        }
    }

    fn target(rule_id: &str, action: CleanAction, path: Option<PathBuf>) -> CleanTarget {
        let root = path
            .as_ref()
            .and_then(|path| path.parent().map(|parent| parent.to_path_buf()))
            .unwrap_or_else(|| {
                std::env::temp_dir().join(format!(
                    "devsweep-executor-{}-{rule_id}",
                    std::process::id()
                ))
            });
        // Ensure the project root exists so live revalidation can open markers.
        let _ = fs::create_dir_all(&root);
        let marker = root.join(if rule_id.starts_with("python.") {
            "pyproject.toml"
        } else {
            "package.json"
        });
        if !marker.exists() {
            let _ = fs::write(&marker, "{}");
        }
        if let Some(path) = path.as_ref() {
            let _ = fs::create_dir_all(path);
        }
        CleanTarget {
            id: TargetId::new(format!("{rule_id}:{}", path_display(path.as_deref()))),
            scope: Scope::Project { root: root.clone() },
            ecosystem: Ecosystem::Generic,
            kind: TargetKind::BuildArtifacts,
            path: path.clone(),
            estimated_bytes: 42,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::Low,
            reversible: true,
            selected_by_default: true,
            evidence: vec![
                Evidence::MarkerFile { path: marker },
                Evidence::RuleMatched {
                    rule_id: rule_id.to_string(),
                },
            ],
            action,
        }
    }

    fn test_executor<C: CommandRunner, T: TrashRunner>(
        command_runner: C,
        trash_runner: T,
    ) -> Executor<C, T> {
        let home = std::env::temp_dir().join("devsweep-test-home");
        let _ = fs::create_dir_all(&home);
        Executor::new(command_runner, trash_runner).with_safety_policy(
            SafetyPolicy::from_user_list(UserProtectionList::empty_in_memory_for_tests_only())
                .with_home(Some(home)),
        )
    }

    fn path_display(path: Option<&Path>) -> String {
        path.map(|path| path.display().to_string())
            .unwrap_or_else(|| "none".to_string())
    }

    fn read_jsonl(path: &Path) -> Vec<Value> {
        fs::read_to_string(path)
            .expect("audit log")
            .lines()
            .map(|line| serde_json::from_str(line).expect("audit record"))
            .collect()
    }
}
