//! A JoinHandle is a single-use terminal mailbox. An unfinished handle is
//! pending; joining it yields either the receipt or an explicit worker fault.
//! Neither progress nor the bounded lifecycle queue can displace a receipt.
use super::*;
use std::time::{Duration, Instant};

pub(super) const WORKER_DEADLINE: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    CleanRoots,
    CleanScan,
    CleanValidation,
    CleanExecute,
    AiScan,
    AiPreview,
    AiExecute,
    AiRecovery,
    AiRestore,
    Doctor,
    History,
    Save,
    Protect,
    Awake,
    HostPreview,
    HostExecute,
    BatchPreview,
    BatchExecute,
    SoftwareHost,
    Icons(u64),
    Related,
    Snapshot,
    Overview,
    Analyze,
    AnalyzePreview,
    AnalyzeExecute,
}

impl Kind {
    fn writes(self) -> bool {
        matches!(
            self,
            Self::CleanExecute
                | Self::AiExecute
                | Self::HostExecute
                | Self::BatchExecute
                | Self::AnalyzeExecute
                | Self::Save
                | Self::Protect
        )
    }
}

#[derive(Clone, Copy)]
struct TaskId {
    kind: Kind,
    generation: u64,
}

impl TaskId {
    fn current(self, session: &Session) -> bool {
        use Kind::*;
        let slot = match self.kind {
            CleanScan | CleanExecute | AiScan | AiExecute | AiRecovery | AiRestore => {
                session.shell.operation_id()
            }
            AiPreview => session.ai_preview_job,
            CleanRoots => session.root_check,
            CleanValidation => session.clean.validating(),
            Doctor => session.diagnostics_job,
            History => session.history_job,
            Save => session.saves.generation(),
            Protect => session.protection.generation,
            Awake => session.awake_poll_job,
            HostPreview | HostExecute => session.host_job.as_ref().map(|job| job.0),
            BatchPreview | BatchExecute => return session.batch_generation() == self.generation,
            SoftwareHost => session.software_job,
            Icons(_) => session.software_icon_job,
            Related => session.software_related_job.as_ref().map(|job| job.0),
            Snapshot => session.status_job,
            Overview => session.overview_job,
            Analyze => session.analyze_job.as_ref().map(|job| job.0),
            AnalyzePreview => session.analyze_pending_preview(),
            AnalyzeExecute => session.recycle_generation(),
        };
        slot == Some(self.generation)
    }
}

impl BackgroundJob {
    fn task(&self) -> TaskId {
        use Kind::*;
        let (kind, generation) = match self {
            Self::CleanRoots { generation, .. } => (CleanRoots, generation),
            Self::Doctor { generation, .. } => (Doctor, generation),
            Self::History { generation } => (History, generation),
            Self::Save { generation, .. } => (Save, generation),
            Self::Protect { generation, .. } => (Protect, generation),
            Self::AwakeStatus { generation, .. } => (Awake, generation),
            Self::HostPreview { generation, .. } => (HostPreview, generation),
            Self::HostExecute { generation, .. } => (HostExecute, generation),
            Self::OptimizeBatch(BatchJob::Preview { generation, .. }) => (BatchPreview, generation),
            Self::OptimizeBatch(BatchJob::Execute { generation, .. }) => (BatchExecute, generation),
            Self::SoftwareHost { generation, .. } => (SoftwareHost, generation),
            Self::SoftwareIcons {
                generation,
                cache_generation,
                ..
            } => (Icons(*cache_generation), generation),
            Self::SoftwareRelated { generation, .. } => (Related, generation),
            Self::StatusSnapshot { generation } => (Snapshot, generation),
            Self::AnalyzeOverview { generation } => (Overview, generation),
            Self::AnalyzeScan { generation, .. } => (Analyze, generation),
            Self::AnalyzePreview(request) => (AnalyzePreview, &request.generation),
            Self::AnalyzeExecute(execute) => (AnalyzeExecute, &execute.generation),
        };
        TaskId {
            kind,
            generation: *generation,
        }
    }

    fn cancel_flag(&self) -> Arc<FlagCancelObserver> {
        match self {
            Self::AnalyzeExecute(execute) => execute.cancel.clone(),
            Self::HostPreview { cancel, .. }
            | Self::HostExecute { cancel, .. }
            | Self::OptimizeBatch(BatchJob::Execute { cancel, .. })
            | Self::SoftwareRelated { cancel, .. }
            | Self::AnalyzeScan { cancel, .. } => cancel.clone(),
            _ => Arc::default(),
        }
    }
}

struct Running {
    task: TaskId,
    cancel: Arc<FlagCancelObserver>,
    handle: thread::JoinHandle<JobResult>,
    started: Instant,
    overdue: bool,
}

#[cfg(test)]
type TestSpawn = Box<
    dyn FnMut(TaskId, Arc<FlagCancelObserver>) -> std::io::Result<thread::JoinHandle<JobResult>>
        + Send,
>;

struct PendingAiPreview {
    task: TaskId,
    cancel: Arc<FlagCancelObserver>,
    work: Box<dyn FnOnce(Arc<FlagCancelObserver>) -> JobResult + Send>,
    queued: Instant,
}

#[derive(Default)]
pub(super) struct Workers {
    running: Vec<Running>,
    next_ai_preview: Option<PendingAiPreview>,
    polling: bool,
    #[cfg(test)]
    spawn: Option<TestSpawn>,
}

#[derive(Clone, Copy)]
pub(crate) enum Fault {
    NotStarted,
    Interrupted,
    TimedOut,
    Canceled,
    Unknown,
}

impl Fault {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::NotStarted => "worker_start_failed",
            Self::Interrupted => "worker_interrupted",
            Self::TimedOut => "worker_timeout",
            Self::Canceled => "worker_canceled",
            Self::Unknown => "unknown_after_dispatch",
        }
    }

    pub(super) fn message(self, locale: Locale) -> &'static str {
        use crate::copy::pick;
        match self {
            Self::NotStarted => pick(
                locale,
                "The task could not start. No action was dispatched.",
                "任务未能启动，未派发操作。",
            ),
            Self::Interrupted => pick(
                locale,
                "The read was interrupted. Try again.",
                "读取中断，请重试。",
            ),
            Self::TimedOut => pick(
                locale,
                "The read timed out and stopped. Try again.",
                "读取超时，任务已停止。请重试。",
            ),
            Self::Canceled => pick(locale, "Read canceled.", "读取已取消。"),
            Self::Unknown => pick(
                locale,
                "Result unknown after dispatch. Check history before retrying.",
                "派发后结果未知，请先核对历史记录。",
            ),
        }
    }
}

impl Session {
    #[cfg(test)]
    pub(crate) fn refuse_worker_start(&mut self) {
        self.workers.spawn = Some(Box::new(|_, _| Err(std::io::ErrorKind::WouldBlock.into())));
    }

    pub(crate) fn dispatch_queued(&mut self) {
        for job in self.take_jobs() {
            let task = job.task();
            if !task.current(self) {
                continue;
            }
            let cancel = job.cancel_flag();
            #[cfg(test)]
            if self.software_fixture {
                self.start_worker(task, cancel, move |_| software_tests::deliver(job));
                continue;
            }
            #[cfg(all(test, windows))]
            let pause = self.recycle_pause.clone();
            self.start_worker(task, cancel, move |cancel| {
                #[cfg(all(test, windows))]
                if let Some(pause) = pause
                    && task.kind == Kind::AnalyzePreview
                {
                    pause(&cancel);
                }
                job.run_with_cancel(&cancel)
            });
        }
    }

    pub(super) fn start_clean_validation(
        &mut self,
        generation: u64,
        request: crate::clean_workbench::Validation,
    ) -> bool {
        self.start_worker(
            TaskId {
                kind: Kind::CleanValidation,
                generation,
            },
            Arc::new(FlagCancelObserver::new()),
            move |cancel| JobResult::CleanValidation {
                generation,
                preview: request.run(&cancel),
            },
        )
    }

    pub(super) fn start_mail(
        &mut self,
        kind: Kind,
        id: u64,
        work: impl FnOnce(Arc<FlagCancelObserver>) -> MailEvent + Send + 'static,
    ) -> bool {
        let cancel = Arc::new(FlagCancelObserver::new());
        self.clean_cancel = Some(cancel.clone());
        let task = TaskId {
            kind,
            generation: id,
        };
        let run = move |cancel| JobResult::Clean(work(cancel));
        if kind == Kind::AiPreview && self.ai_reader_running() {
            // A retired read may still be in a filesystem call. Keep just the
            // latest request, not a thread per selection edit waiting on it.
            self.workers.next_ai_preview = Some(PendingAiPreview {
                task,
                cancel,
                work: Box::new(run),
                queued: Instant::now(),
            });
            return true;
        }
        self.start_worker(task, cancel, run)
    }

    fn ai_reader_running(&self) -> bool {
        self.workers
            .running
            .iter()
            .any(|worker| worker.task.kind == Kind::AiPreview)
    }

    fn poll_queued_ai_preview(&mut self, now: Instant) -> bool {
        let Some(next) = self.workers.next_ai_preview.take() else {
            return false;
        };
        if !next.task.current(self) {
            return false;
        }
        if next.cancel.is_cancel_requested() {
            self.fail_task(next.task, Fault::Canceled);
        } else if now.duration_since(next.queued) >= WORKER_DEADLINE {
            self.fail_task(next.task, Fault::TimedOut);
        } else if self.ai_reader_running() {
            self.workers.next_ai_preview = Some(next);
            return false;
        } else {
            return !self.start_worker(next.task, next.cancel, next.work);
        }
        true
    }

    fn start_worker(
        &mut self,
        task: TaskId,
        cancel: Arc<FlagCancelObserver>,
        work: impl FnOnce(Arc<FlagCancelObserver>) -> JobResult + Send + 'static,
    ) -> bool {
        let launch = || {
            thread::Builder::new()
                .name("devsweep-gpui-job".into())
                .spawn({
                    let cancel = cancel.clone();
                    move || work(cancel)
                })
        };
        #[cfg(test)]
        let handle = match self.workers.spawn.as_mut() {
            Some(spawn) => spawn(task, cancel.clone()),
            None => launch(),
        };
        #[cfg(not(test))]
        let handle = launch();
        match handle {
            Ok(handle) => {
                self.workers.running.push(Running {
                    task,
                    cancel,
                    handle,
                    started: Instant::now(),
                    overdue: false,
                });
                true
            }
            Err(_) => {
                self.fail_task(task, Fault::NotStarted);
                false
            }
        }
    }

    pub(crate) fn workers_pending(&self) -> bool {
        !self.workers.running.is_empty()
    }

    pub(crate) fn begin_worker_poll(&mut self) -> bool {
        self.workers_pending() && !std::mem::replace(&mut self.workers.polling, true)
    }

    pub(crate) fn worker_wait_message(&self) -> Option<&'static str> {
        use crate::copy::pick;
        let locale = self.locale();
        if self
            .workers
            .running
            .iter()
            .any(|w| w.overdue && w.task.kind.writes())
        {
            Some(pick(
                locale,
                "Still waiting for the change. Do not retry until the result arrives.",
                "更改仍在进行，收到结果前请勿重试。",
            ))
        } else if self
            .workers
            .running
            .iter()
            .any(|w| w.overdue && w.task.current(self))
        {
            Some(pick(
                locale,
                "Read timed out. Waiting for cancellation…",
                "读取超时，正在等待任务停止…",
            ))
        } else if self
            .clean_cancel
            .as_ref()
            .is_some_and(|flag| flag.is_cancel_requested())
        {
            Some(pick(
                locale,
                "Cancellation requested. Waiting for the result…",
                "已请求取消，正在等待结果…",
            ))
        } else {
            None
        }
    }

    pub fn drain_mail(&mut self) -> Poll {
        self.poll_workers(Instant::now())
    }

    fn poll_workers(&mut self, now: Instant) -> Poll {
        let mut applied = usize::from(self.sync_clean_progress());
        applied += usize::from(self.sync_software_progress());
        applied += usize::from(self.expire_analyze_review(now));
        for index in (0..self.workers.running.len()).rev() {
            let worker = &self.workers.running[index];
            if worker.handle.is_finished() {
                let worker = self.workers.running.swap_remove(index);
                applied += usize::from(self.join_worker(worker));
            } else if !worker.task.current(self) {
                if !worker.task.kind.writes() {
                    worker.cancel.request_cancel();
                }
            } else if !worker.overdue && now.duration_since(worker.started) >= WORKER_DEADLINE {
                if !worker.task.kind.writes() {
                    worker.cancel.request_cancel();
                }
                self.workers.running[index].overdue = true;
                applied += 1;
            }
        }
        applied += usize::from(self.poll_queued_ai_preview(now));
        if !self.workers_pending() {
            self.workers.polling = false;
        }
        Poll {
            applied,
            decorative_frame: false,
        }
    }

    fn join_worker(&mut self, worker: Running) -> bool {
        let task = worker.task;
        let result = worker.handle.join();
        if !task.current(self) {
            return false;
        }
        let writes = task.kind.writes();
        let fault = match result {
            Err(_) if writes => Fault::Unknown,
            Err(_) => Fault::Interrupted,
            Ok(_) if !writes && worker.overdue => Fault::TimedOut,
            Ok(_) if !writes && worker.cancel.is_cancel_requested() => Fault::Canceled,
            Ok(result) => {
                let changed = self.apply_job(result);
                // A canceled preview or an obsolete icon batch may still release
                // the single-flight gate for the next request.
                return changed
                    || matches!(
                        task.kind,
                        Kind::Icons(_) | Kind::HostExecute | Kind::HostPreview
                    );
            }
        };
        self.fail_task(task, fault);
        true
    }

    pub(super) fn finish_workers(&mut self) {
        if self.workers.next_ai_preview.take().is_some() {
            self.retire_ai_preview();
        }
        for worker in &self.workers.running {
            if !worker.task.kind.writes() {
                worker.cancel.request_cancel();
            }
        }
        while let Some(worker) = self.workers.running.pop() {
            self.join_worker(worker);
        }
    }

    fn fail_task(&mut self, task: TaskId, fault: Fault) {
        use Kind::*;
        let generation = task.generation;
        let message = fault.message(self.locale());
        let result = match task.kind {
            CleanValidation => {
                if self.clean.finish_validation(generation, None) {
                    self.clean.set_notice(Some(match fault {
                        Fault::NotStarted => CleanOutcomeNotice::NotStarted,
                        Fault::Canceled => CleanOutcomeNotice::Canceled,
                        _ => CleanOutcomeNotice::Failed,
                    }));
                }
                return;
            }
            CleanRoots => JobResult::CleanRoots {
                generation,
                result: Err(fault.code().into()),
            },
            History => JobResult::History {
                generation,
                result: Err(fault),
            },
            Protect => JobResult::Protected {
                generation,
                result: Err(fault.code()),
            },
            Save => JobResult::Saved {
                generation,
                result: Err(fault),
            },
            Doctor => {
                self.diagnostics_failure = Some(fault);
                JobResult::Doctor {
                    generation,
                    report: None,
                }
            }
            Awake => JobResult::AwakeStatus {
                generation,
                result: Err(fault.code().into()),
            },
            HostPreview => JobResult::HostPreview {
                generation,
                result: Err(fault.code().into()),
            },
            HostExecute => JobResult::HostExecute {
                generation,
                results: self
                    .host_running
                    .drain(..)
                    .map(|intent| host_review::ActionResult {
                        intent,
                        code: fault.code().into(),
                        reverse: None,
                        uninstall: None,
                    })
                    .collect(),
                awake: Err(fault.code().into()),
            },
            BatchPreview | BatchExecute => JobResult::OptimizeBatch {
                generation,
                result: Err(BatchError::Worker(fault)),
            },
            SoftwareHost => {
                self.sync_software_progress();
                self.software_progress = None;
                self.software_job = None;
                self.software_review.host_load_failed(message);
                self.finish_software_refresh(false);
                return;
            }
            Icons(cache) => {
                self.software_icon_job = None;
                if cache == self.software_icons.generation() {
                    self.failed_icons = Some(cache);
                }
                return;
            }
            Related => {
                self.software_related_job = None;
                if let Some(id) = self.shell.selection(Mode::Software) {
                    self.software_review
                        .apply_related(id, Err(fault.code().into()));
                }
                return;
            }
            Snapshot => JobResult::StatusSnapshot {
                generation,
                result: Err(message.into()),
            },
            Overview => {
                self.overview_job = None;
                self.overview_failure = Some(fault);
                return;
            }
            AnalyzeExecute => {
                self.recycle_fault(fault);
                return;
            }
            AnalyzePreview => {
                if let Some(window) = self.analyze_window.as_mut() {
                    window.preview_failed(message);
                }
                return;
            }
            Analyze => JobResult::AnalyzeScan {
                generation,
                result: Err(fault.code().into()),
            },
            AiPreview => {
                self.clean_ai.on_preview_result(Err(AiError {
                    exit: if matches!(fault, Fault::Canceled) {
                        AiExit::Canceled
                    } else {
                        AiExit::Failed
                    },
                    code: fault.code(),
                    message: message.into(),
                }));
                if matches!(fault, Fault::NotStarted) {
                    self.clean_ai
                        .set_notice(Some(CleanOutcomeNotice::NotStarted));
                }
                self.finish_clean(generation);
                return;
            }
            CleanScan | CleanExecute | AiScan | AiExecute | AiRecovery | AiRestore => {
                if task.kind.writes() {
                    let domain = if task.kind == AiExecute {
                        "AI"
                    } else {
                        "Clean"
                    };
                    self.shell
                        .push_history(vec![format!("{domain} #{generation}: {message}")]);
                }
                let notice = match fault {
                    Fault::NotStarted => CleanOutcomeNotice::NotStarted,
                    Fault::Unknown => CleanOutcomeNotice::UnknownAfterDispatch,
                    Fault::Canceled => CleanOutcomeNotice::Canceled,
                    Fault::Interrupted | Fault::TimedOut => CleanOutcomeNotice::Failed,
                };
                if matches!(task.kind, CleanScan | CleanExecute) {
                    self.clean.worker_failed(message, notice);
                    self.reset_clean_row_view();
                } else {
                    self.clean_ai.worker_failed(
                        message,
                        notice,
                        matches!(task.kind, AiRecovery | AiRestore),
                    );
                    self.reload_clean_ai_rows();
                }
                self.finish_clean(generation);
                return;
            }
        };
        self.apply_job(result);
    }
}

#[cfg(test)]
mod tests;
