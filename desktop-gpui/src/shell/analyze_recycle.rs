//! The dispatch slot survives leaving Analyze and replacing its snapshot.
use super::*;
use crate::{analyze_window::recycle_error_line, copy::pick};
use devsweep_core::analysis::{AnalyzeSavedError, AnalyzeSnapshotV1, AnalyzeTrashStrictReportV1};
use std::fmt::Write as _;

#[cfg(all(test, windows))]
mod native;

#[cfg(all(test, windows))]
pub(crate) type TestPause = Arc<dyn Fn(&FlagCancelObserver) + Send + Sync>;

#[cfg(test)]
pub(super) type TestExecutor = Arc<
    dyn Fn(
            &devsweep_core::analysis::AnalyzeTrashPlanV1,
            &str,
            Arc<FlagCancelObserver>,
        ) -> Result<AnalyzeTrashStrictReportV1, AnalyzeSavedError>
        + Send
        + Sync,
>;

pub(super) struct Dispatch {
    generation: u64,
    snapshot: Arc<AnalyzeSnapshotV1>,
    cancel: Arc<FlagCancelObserver>,
    operation: String,
}

pub(crate) struct Execute {
    pub(super) generation: u64,
    pub(super) cancel: Arc<FlagCancelObserver>,
    review: Box<recycle::Review>,
    #[cfg(test)]
    executor: Option<TestExecutor>,
}

impl Execute {
    pub(super) fn run(self) -> JobResult {
        let review = self.review;
        #[cfg(not(test))]
        let result = devsweep_core::analysis::execute_analyze_trash_plan(
            &review.plan,
            &review.digest,
            true,
            Some(self.cancel),
        );
        // A test window cannot fall through to the system Recycle Bin.
        #[cfg(test)]
        let result = self.executor.expect("isolated Analyze executor")(
            &review.plan,
            &review.digest,
            self.cancel,
        );
        JobResult::AnalyzeExecute {
            generation: self.generation,
            result: result.map(Box::new),
        }
    }
}

impl Session {
    pub(crate) fn analyze_review_deadline(&self) -> Option<std::time::Instant> {
        Some(self.analyze_window.as_ref()?.review_checked_at()? + workers::WORKER_DEADLINE)
    }

    pub(crate) fn expire_analyze_review(&mut self, now: std::time::Instant) -> bool {
        if self.analyze_review_deadline().is_none_or(|end| now < end) {
            return false;
        }
        let message = pick(
            self.locale(),
            "Preview expired. Check the selection again.",
            "预览已过期，请重新复核所选项。",
        );
        self.analyze_window
            .as_mut()
            .unwrap()
            .preview_failed(message);
        true
    }

    pub(super) fn recycle_generation(&self) -> Option<u64> {
        self.recycle_dispatch.as_ref().map(|job| job.generation)
    }

    pub(crate) fn analyze_moving(&self) -> bool {
        self.recycle_dispatch.is_some()
    }

    pub(crate) fn analyze_cancel_requested(&self) -> bool {
        self.recycle_dispatch
            .as_ref()
            .is_some_and(|job| job.cancel.is_cancel_requested())
    }

    pub(crate) fn analyze_recycle_status(&self) -> Option<&str> {
        let locale = self.locale();
        if self.analyze_cancel_requested() {
            Some(pick(
                locale,
                "Cancel requested. Waiting for the result; sent moves cannot be undone.",
                "已请求取消。正在等待结果，已派发的移动不会撤销。",
            ))
        } else if self.analyze_moving() {
            Some(pick(
                locale,
                "Rechecking and moving to the Recycle Bin…",
                "正在重新核验并移入回收站…",
            ))
        } else if self.analyze_pending_preview().is_some() {
            Some(pick(locale, "Checking the selection…", "正在复核所选项…"))
        } else {
            self.analyze_window
                .as_ref()
                .and_then(AnalyzeWindow::recycle_line)
                .or(self.recycle_receipt.as_deref())
        }
    }

    pub(crate) fn analyze_cancel_generation(&self) -> Option<u64> {
        if self.analyze_cancel_requested() {
            return None;
        }
        self.recycle_generation()
            .or_else(|| self.analyze_pending_preview())
            .or_else(|| self.analyze_window.as_ref()?.review_generation())
    }

    pub(crate) fn analyze_cancel_recycle(&mut self, generation: u64) {
        if self.analyze_cancel_generation() != Some(generation) {
            return;
        }
        if let Some(job) = &self.recycle_dispatch {
            job.cancel.request_cancel();
        } else {
            let message = pick(
                self.locale(),
                "Review canceled. Nothing was moved.",
                "复核已取消，未移动任何项目。",
            );
            if let Some(window) = &mut self.analyze_window {
                window.preview_failed(message);
            }
        }
    }

    pub(super) fn analyze_confirm_recycle(&mut self, generation: u64) -> bool {
        if self.analyze_moving()
            || self.analyze_job.is_some()
            || self.expire_analyze_review(std::time::Instant::now())
        {
            return false;
        }
        let Some(window) = self.analyze_window.as_mut() else {
            return false;
        };
        if window.review_generation() != Some(generation) {
            return false;
        }
        let Ok(review) = window.take_review() else {
            return false;
        };
        let snapshot = window.snapshot_handle();
        let generation = self.next_generation();
        let cancel = Arc::new(FlagCancelObserver::new());
        self.recycle_dispatch = Some(Dispatch {
            generation,
            snapshot,
            operation: review.plan.operation_id.clone(),
            cancel: cancel.clone(),
        });
        self.jobs.push(BackgroundJob::AnalyzeExecute(Execute {
            generation,
            cancel,
            review,
            #[cfg(test)]
            executor: self.recycle_executor.clone(),
        }));
        true
    }

    pub(super) fn finish_recycle(
        &mut self,
        generation: u64,
        result: Result<Box<AnalyzeTrashStrictReportV1>, AnalyzeSavedError>,
    ) -> bool {
        if self.recycle_generation() != Some(generation) {
            return false;
        }
        let locale = self.locale();
        let (line, stale) = match result {
            Ok(report) => {
                let moved = report.moved_node_ids.len();
                let (failed, skipped) = report
                    .report
                    .as_ref()
                    .map_or((0, 0), |r| (r.failed, r.skipped));
                let mut line = match locale {
                    Locale::En => format!(
                        "Moved {moved} to the Recycle Bin · {failed} failed · {skipped} skipped. Rescan to refresh sizes."
                    ),
                    Locale::ZhCn => format!(
                        "已移到回收站 {moved} 项，失败 {failed} 项，跳过 {skipped} 项。请重新扫描以刷新大小。"
                    ),
                };
                if moved > 0 {
                    line.push_str(pick(locale, "\nMoved IDs:", "\n已移动编号："));
                    for id in report.moved_node_ids {
                        let _ = write!(line, " #{id}");
                    }
                }
                if let Some(report) = report.report {
                    for outcome in report.outcomes {
                        use devsweep_core::execution::OutcomeStatus;
                        let reason = match outcome.status {
                            OutcomeStatus::Succeeded => continue,
                            OutcomeStatus::Skipped { reason } => reason,
                            OutcomeStatus::Failed { message } => message,
                        };
                        let _ = write!(line, "\n{}: {reason}", outcome.target_id.as_str());
                    }
                }
                (line, true)
            }
            Err(AnalyzeSavedError::Execution(_)) => (Fault::Unknown.message(locale).into(), true),
            Err(error) => (recycle_error_line(locale, &error), false),
        };
        self.record_recycle(line, stale);
        true
    }

    pub(super) fn recycle_fault(&mut self, fault: Fault) {
        self.record_recycle(
            fault.message(self.locale()).into(),
            matches!(fault, Fault::Unknown),
        );
    }

    fn record_recycle(&mut self, line: String, stale: bool) {
        let job = self
            .recycle_dispatch
            .take()
            .expect("matching Analyze dispatch");
        self.shell.push_history(vec![format!(
            "Analyze {} · {}: {line}",
            job.operation, job.snapshot.root.normalized
        )]);
        if let Some(window) = self.analyze_window.as_mut()
            && std::ptr::eq(window.snapshot(), job.snapshot.as_ref())
        {
            if stale {
                window.arm_stale();
            }
            self.recycle_receipt = Some(line);
        }
    }
}
