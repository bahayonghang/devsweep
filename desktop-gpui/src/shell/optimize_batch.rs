use super::*;
use crate::copy;
mod evidence;
use devsweep_core::optimize::{
    BatchSkipReason, MaintenanceActionClass, MaintenanceActionOutcomeV1, MaintenanceBatchPreview,
    MaintenanceBatchReport, MaintenanceExecutionError, MaintenanceExecutionRequest,
    MaintenanceExecutor, MaintenancePlanV1, MaintenancePlanV2, MaintenancePreviewV1,
    OptimizePlanError, catalogue_entry, plan_operation,
};
use evidence::Progress;

#[derive(Default)]
pub(crate) struct BatchState {
    pub selected: Vec<String>,
    pub guidance_open: bool,
    pub review: Option<Reviewed>,
    pub single_id: Option<&'static str>,
    pub single_result: Option<MaintenanceActionOutcomeV1>,
    pub report: Option<MaintenanceBatchReport>,
    pub error: Option<BatchError>,
    generation: u64,
    pending: Option<u64>,
    running: Option<(Arc<FlagCancelObserver>, Arc<Mutex<Progress>>)>,
    interrupted: Option<usize>,
    executor: Option<Arc<MaintenanceExecutor>>,
    pub fixture: bool,
    #[cfg(all(windows, test))]
    stop_release: Option<std::sync::mpsc::Sender<()>>,
}

#[derive(Clone, Copy)]
pub(crate) enum BatchError {
    Stale,
    Refused(BatchSkipReason),
    Audit,
    Worker(Fault),
    Invalid,
}
impl BatchError {
    fn plan(error: OptimizePlanError) -> Self {
        Self::Refused(match error {
            OptimizePlanError::PrecheckRefused { reason, .. } => BatchSkipReason::Precheck(reason),
            OptimizePlanError::PlatformUnsupported => BatchSkipReason::PlatformUnsupported,
            OptimizePlanError::OsBuildUnavailable => BatchSkipReason::OsBuildUnavailable,
            OptimizePlanError::BuildUnsupported { .. } => BatchSkipReason::BuildUnsupported,
            OptimizePlanError::ResolverUnavailable => BatchSkipReason::ResolverUnavailable,
            OptimizePlanError::DigestMismatch => return Self::Stale,
            _ => return Self::Invalid,
        })
    }

    pub(crate) fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Stale => copy::pick(
                locale,
                "The live plan changed. Review it again.",
                "实时计划已变更，请重新审阅。",
            ),
            Self::Audit => copy::pick(
                locale,
                "Audit could not be saved or read. Check history before retrying.",
                "无法写入或读取审计。重试前请核对历史。",
            ),
            Self::Refused(reason) => reason.label(locale == Locale::ZhCn),
            Self::Worker(fault) => fault.message(locale),
            Self::Invalid => copy::pick(
                locale,
                "The maintenance plan is unavailable.",
                "维护计划不可用。",
            ),
        }
    }
}

impl BatchState {
    pub(super) fn new(backed: bool) -> Self {
        if !backed {
            return Self::default();
        }
        #[cfg(feature = "optimize-fixtures")]
        if std::env::var_os("DEVSWEEP_OPTIMIZE_FIXTURE").is_some() {
            let executor = devsweep_core::optimize::optimize_audit_v1_path()
                .ok()
                .map(|path| Arc::new(MaintenanceExecutor::isolated_batch_fixture(&path)));
            return Self {
                executor,
                fixture: true,
                ..Self::default()
            };
        }
        Self {
            executor: Some(Arc::new(MaintenanceExecutor::default())),
            ..Self::default()
        }
    }
    pub(crate) fn running(&self) -> bool {
        self.running.is_some()
    }
    pub(crate) fn showing_review(&self) -> bool {
        self.pending.is_some()
            || self.reviewed()
            || self.report.is_some()
            || self.single_result.is_some()
            || self.error.is_some()
    }
    pub(crate) fn settings(&self) -> bool {
        self.single_id
            .and_then(catalogue_entry)
            .is_some_and(|e| e.action_class == MaintenanceActionClass::SettingsHandoff)
    }
    pub(crate) fn single_preview(&self) -> Option<&MaintenancePreviewV1> {
        match self.review.as_ref()? {
            Reviewed::Single(_, preview) => Some(preview),
            Reviewed::Ordered(_, _) => None,
        }
    }
    pub(crate) fn ordered_preview(&self) -> Option<&MaintenanceBatchPreview> {
        match self.review.as_ref()? {
            Reviewed::Ordered(_, preview) => Some(preview),
            Reviewed::Single(_, _) => None,
        }
    }
    pub(crate) fn reviewed(&self) -> bool {
        self.review.is_some()
    }
    pub(crate) fn previewing(&self) -> bool {
        self.pending.is_some() && !self.running()
    }
    pub(crate) fn current(&self) -> Option<usize> {
        self.running
            .as_ref()
            .and_then(|(_, progress)| progress.lock().expect("progress").current)
    }
    pub(crate) fn cancel_requested(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|(flag, _)| flag.is_cancel_requested())
    }
    fn reset_review(&mut self) {
        if self.running() {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        self.review = None;
        self.single_id = None;
        self.single_result = None;
        self.interrupted = None;
        self.pending = None;
        self.report = None;
        self.error = None;
    }
    pub(crate) fn cancel(&self) {
        if let Some((flag, _)) = &self.running {
            flag.request_cancel()
        }
    }
}

pub(crate) enum Plan {
    Single(MaintenancePlanV1),
    Ordered(MaintenancePlanV2),
}
pub(crate) enum Reviewed {
    Single(MaintenancePlanV1, MaintenancePreviewV1),
    Ordered(MaintenancePlanV2, MaintenanceBatchPreview),
}

impl Reviewed {
    fn matches(&self, state: &BatchState) -> bool {
        use crate::host_review::valid_digest;
        use devsweep_core::optimize::BatchReadiness;
        match self {
            Self::Single(plan, preview) => {
                state.single_id == Some(plan.operation_id.as_str())
                    && preview.operation_id == plan.operation_id
                    && preview.catalogue_version == plan.catalogue_version
                    && catalogue_entry(&plan.operation_id)
                        .is_some_and(|e| e.action_class == preview.action_class)
                    && (state.settings()
                        || state.selected.as_slice() == std::slice::from_ref(&plan.operation_id))
                    && valid_digest(&preview.digest)
            }
            Self::Ordered(plan, preview) => {
                state.single_id.is_none()
                    && valid_digest(&preview.digest)
                    && plan
                        .operations
                        .iter()
                        .map(|item| &item.operation_id)
                        .eq(&state.selected)
                    && preview
                        .operations
                        .iter()
                        .map(|item| &item.operation_id)
                        .eq(&state.selected)
                    && preview.operations.iter().all(|item| match &item.state {
                        BatchReadiness::Ready { digest } => valid_digest(digest),
                        BatchReadiness::Skipped { .. } => true,
                    })
            }
        }
    }
}

pub(crate) enum BatchJob {
    Preview {
        generation: u64,
        plan: Plan,
        executor: Arc<MaintenanceExecutor>,
    },
    Execute {
        generation: u64,
        plan: Plan,
        digest: String,
        executor: Arc<MaintenanceExecutor>,
        cancel: Arc<FlagCancelObserver>,
        progress: Arc<Mutex<Progress>>,
    },
}
pub(crate) enum BatchDelivery {
    Review(Reviewed),
    Single(MaintenanceActionOutcomeV1),
    Result(MaintenanceBatchReport),
}
impl BatchJob {
    pub(super) fn run(self) -> JobResult {
        let (generation, result) = match self {
            Self::Preview {
                generation,
                plan,
                executor,
            } => {
                let result = match plan {
                    Plan::Single(plan) => executor
                        .preview(&plan)
                        .map(|preview| Reviewed::Single(plan, preview)),
                    Plan::Ordered(plan) => executor
                        .preview_batch(&plan)
                        .map(|preview| Reviewed::Ordered(plan, preview)),
                }
                .map(BatchDelivery::Review)
                .map_err(BatchError::plan);
                (generation, result)
            }
            Self::Execute {
                generation,
                plan,
                digest,
                executor,
                cancel,
                progress,
            } => {
                let report = match plan {
                    Plan::Single(plan) => executor
                        .execute(MaintenanceExecutionRequest {
                            plan: &plan,
                            expected_preview_digest: &digest,
                            confirmed: true,
                            cancel: None,
                        })
                        .map(|mut report| {
                            BatchDelivery::Single(report.outcomes.pop().expect("one operation"))
                        }),
                    Plan::Ordered(plan) => executor
                        .execute_batch_observed(
                            &plan,
                            &digest,
                            true,
                            Some(cancel.as_ref()),
                            |event| {
                                progress.lock().expect("progress").observe(event);
                            },
                        )
                        .map(BatchDelivery::Result),
                };
                (
                    generation,
                    report.map_err(|error| match error {
                        MaintenanceExecutionError::Plan(error) => BatchError::plan(error),
                        MaintenanceExecutionError::Audit(_) => BatchError::Audit,
                        _ => BatchError::Invalid,
                    }),
                )
            }
        };
        JobResult::OptimizeBatch { generation, result }
    }
}

impl Session {
    /// A second activation dismisses the result. Refreshing requires a new read.
    pub(crate) fn toggle_update_observation(
        &mut self,
    ) -> Option<fn() -> devsweep_core::optimize::WindowsUpdateObservation> {
        if self.reading_updates || self.update_observation.take().is_some() {
            return None;
        }
        self.reading_updates = true;
        Some(self.update_probe)
    }

    pub(crate) fn finish_update_observation(
        &mut self,
        report: devsweep_core::optimize::WindowsUpdateObservation,
    ) {
        self.update_observation = Some(report);
        self.reading_updates = false;
    }

    pub(crate) fn batch(&self) -> &BatchState {
        &self.optimize_batch
    }
    fn batch_surface(&self) -> bool {
        self.shell.mode() == Mode::Optimize
            && self.shell.surface() == Surface::Mode
            && !self.shell.menu_open()
            && !self.shell.screen_covered()
            && self.clean.native_fixture().is_none()
    }
    pub(crate) fn toggle_batch_item(&mut self, id: &str) {
        if !self.batch_surface()
            || self.optimize_batch.running()
            || !catalogue_entry(id)
                .is_some_and(|e| e.action_class == MaintenanceActionClass::Execute)
        {
            return;
        }
        let state = &mut self.optimize_batch;
        state.reset_review();
        if let Some(index) = state.selected.iter().position(|other| other == id) {
            state.selected.remove(index);
        } else {
            state.selected.push(id.to_string());
        }
    }
    pub(crate) fn toggle_batch_guidance(&mut self) {
        self.optimize_batch.guidance_open = !self.optimize_batch.guidance_open;
        self.sync_optimize_rows();
    }
    pub(super) fn activate_maintenance(&mut self, id: &str) -> bool {
        let Some(entry) = catalogue_entry(id) else {
            return false;
        };
        match entry.action_class {
            MaintenanceActionClass::Execute => self.toggle_batch_item(id),
            MaintenanceActionClass::SettingsHandoff => {
                if self.batch().guidance_open
                    && self
                        .shell
                        .visible_row_ids(Mode::Optimize)
                        .iter()
                        .any(|row| row == id)
                {
                    self.review_maintenance(Some(entry.id));
                }
            }
            MaintenanceActionClass::Guidance | MaintenanceActionClass::Observe => {
                self.leave_batch();
                return false;
            }
        }
        true
    }

    pub(crate) fn dismiss_maintenance(&mut self, generation: u64) {
        if self.batch_generation() == generation && self.batch_surface() {
            self.optimize_batch.reset_review();
        }
    }

    pub(crate) fn review_batch(&mut self) {
        // Startup removal must retain the V2 backup-content binding even alone.
        let single = match self.batch().selected.as_slice() {
            [id] if id != "maintenance.dead_startup" => catalogue_entry(id).map(|entry| entry.id),
            _ => None,
        };
        self.review_maintenance(single);
    }

    fn review_maintenance(&mut self, single: Option<&'static str>) {
        if !self.batch_surface() || self.host_job.is_some() || self.batch().running() {
            return;
        }
        let state = &mut self.optimize_batch;
        let Some(executor) = state.executor.clone() else {
            return;
        };
        if state.pending.is_some() && state.single_id == single {
            return;
        }
        let plan = match single {
            Some(id) => plan_operation(id).map(Plan::Single),
            None => MaintenancePlanV2::new(&state.selected).map(Plan::Ordered),
        };
        let Ok(plan) = plan else { return };
        state.reset_review();
        state.single_id = single;
        state.pending = Some(state.generation);
        self.jobs
            .push(BackgroundJob::OptimizeBatch(BatchJob::Preview {
                generation: state.generation,
                plan,
                executor,
            }));
    }
    pub(crate) fn confirm_batch(&mut self, generation: u64) {
        if !self.batch_surface() || self.host_job.is_some() {
            return;
        }
        let state = &mut self.optimize_batch;
        if state.generation != generation || state.pending.is_some() {
            return;
        }
        let Some(executor) = state.executor.clone() else {
            return;
        };
        let (plan, digest) = match state.review.take() {
            Some(Reviewed::Single(plan, preview)) => (Plan::Single(plan), preview.digest),
            Some(Reviewed::Ordered(plan, preview)) => (Plan::Ordered(plan), preview.digest),
            None => return,
        };
        // Retire the preview identity before arming the write. A duplicate
        // preview terminal must not consume the execution slot.
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let cancel = Arc::new(FlagCancelObserver::new());
        let progress = Arc::new(Mutex::new(Progress::new(state.single_id.is_some())));
        state.pending = Some(generation);
        state.running = Some((cancel.clone(), progress.clone()));
        self.jobs
            .push(BackgroundJob::OptimizeBatch(BatchJob::Execute {
                generation,
                plan,
                digest,
                executor,
                cancel,
                progress,
            }));
    }
    pub(crate) fn batch_generation(&self) -> u64 {
        self.optimize_batch.generation
    }
    pub(crate) fn cancel_batch(&self, generation: u64) {
        if self.batch_surface() && self.batch_generation() == generation {
            self.optimize_batch.cancel();
            #[cfg(all(windows, test))]
            if let Some(release) = &self.optimize_batch.stop_release {
                let _ = release.send(());
            }
        }
    }
    pub(super) fn apply_batch(
        &mut self,
        generation: u64,
        result: Result<BatchDelivery, BatchError>,
    ) -> bool {
        let state = &mut self.optimize_batch;
        if state.pending != Some(generation) {
            return false;
        }
        let finished_execution = state.running();
        state.pending = None;
        if let Some((_, progress)) = state.running.take()
            && result.is_err()
        {
            let mut progress = progress.lock().expect("progress");
            state.report = progress.report.take();
            state.interrupted = progress.current;
        }
        match result {
            Ok(BatchDelivery::Review(review)) if !finished_execution && review.matches(state) => {
                state.review = Some(review)
            }
            Ok(BatchDelivery::Review(_)) => state.error = Some(BatchError::Stale),
            Ok(BatchDelivery::Single(outcome)) => state.single_result = Some(outcome),
            Ok(BatchDelivery::Result(report)) => state.report = Some(report),
            Err(error) => state.error = Some(error),
        }
        if finished_execution && self.shell.surface() == Surface::History {
            self.refresh_history_from_store();
        }
        true
    }
    pub(super) fn leave_batch(&mut self) {
        if !self.optimize_batch.running()
            && (self.optimize_batch.previewing() || self.optimize_batch.reviewed())
        {
            self.optimize_batch.reset_review()
        }
    }
}

#[cfg(test)]
mod tests;
