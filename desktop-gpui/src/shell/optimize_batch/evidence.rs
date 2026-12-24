//! Keep completed rows visible even if a later item loses its worker terminal.
use super::*;
use devsweep_core::optimize::{
    BatchOutcome, BatchProgress, BatchReadiness, MaintenanceExecutionOutcome,
};

pub(crate) struct Progress {
    pub(super) current: Option<usize>,
    pub(super) report: Option<MaintenanceBatchReport>,
}

impl Progress {
    pub(super) fn new(single: bool) -> Self {
        Self {
            current: single.then_some(0),
            report: None,
        }
    }

    pub(super) fn observe(&mut self, event: BatchProgress<'_>) {
        match event {
            BatchProgress::Starting { index, .. } => self.current = Some(index),
            BatchProgress::Recorded { batch_id, item } => {
                let report = self.report.get_or_insert_with(|| MaintenanceBatchReport {
                    version: 2,
                    batch_id: batch_id.into(),
                    outcomes: Vec::new(),
                });
                report.outcomes.push(item.clone());
                self.current = None;
            }
        }
    }
}

pub(crate) struct Evidence<'a> {
    pub rows: Vec<Row<'a>>,
    pub current: Option<usize>,
    pub completed: usize,
    pub batch_id: Option<String>,
}

pub(crate) struct Row<'a> {
    pub id: &'a str,
    pub status: String,
    pub audit: Option<String>,
}

fn skip(locale: Locale, reason: BatchSkipReason) -> String {
    let label = reason.label(locale == Locale::ZhCn);
    let status = match reason {
        BatchSkipReason::Canceled => return label.into(),
        BatchSkipReason::IdentityChanged
        | BatchSkipReason::ResolverUnavailable
        | BatchSkipReason::Precheck(PrecheckReason::UacDeclined) => {
            copy::pick(locale, "Refused", "已拒绝")
        }
        _ => copy::pick(locale, "Skipped", "已跳过"),
    };
    format!("{status} · {label}")
}

fn outcome(locale: Locale, result: &BatchOutcome) -> String {
    match result {
        BatchOutcome::Skipped { reason } => skip(locale, *reason),
        BatchOutcome::UnknownAfterDispatch { .. } => format!(
            "{} · {}",
            copy::pick(locale, "Dispatched", "已派发"),
            result.label(locale == Locale::ZhCn)
        ),
        _ => result.label(locale == Locale::ZhCn),
    }
}

impl BatchState {
    pub(crate) fn evidence(&self, locale: Locale) -> Evidence<'_> {
        let pick = |en, zh| copy::pick(locale, en, zh);
        let live = self
            .running
            .as_ref()
            .map(|(_, progress)| progress.lock().expect("progress"));
        let report = self
            .report
            .as_ref()
            .or_else(|| live.as_ref()?.report.as_ref());
        let current = live.as_ref().and_then(|progress| progress.current);
        let count = if self.single_id.is_some() {
            1
        } else {
            self.selected.len()
        };
        let mut rows = Vec::with_capacity(count);
        let mut completed = 0;
        for index in 0..count {
            let id = match self.single_id {
                Some(id) => id,
                None => &self.selected[index],
            };
            let mut audit = None;
            let status = if let Some(item) = report.and_then(|r| r.outcomes.get(index)) {
                completed += usize::from(item.outcome == BatchOutcome::Succeeded);
                audit = Some(item.operation_id.clone());
                outcome(locale, &item.outcome)
            } else if let Some(item) = &self.single_result {
                use MaintenanceExecutionOutcome::*;
                audit = Some(item.operation_id.clone());
                match item.outcome {
                    Launched => pick(
                        "Settings opened. No setting was changed by DevSweep.",
                        "已打开设置，DevSweep 未修改设置。",
                    )
                    .into(),
                    CanceledBeforeStart => skip(locale, BatchSkipReason::Canceled),
                    Succeeded => {
                        completed +=
                            usize::from(item.action_class == MaintenanceActionClass::Execute);
                        outcome(locale, &BatchOutcome::Succeeded)
                    }
                    Failed => outcome(
                        locale,
                        &BatchOutcome::Failed {
                            reason: item.error_code,
                        },
                    ),
                    UnknownAfterDispatch => outcome(
                        locale,
                        &BatchOutcome::UnknownAfterDispatch {
                            reason: item.error_code,
                        },
                    ),
                }
            } else if current == Some(index) {
                if self.settings() {
                    pick("Opening Settings", "正在打开设置")
                } else {
                    pick("Running", "正在执行")
                }
                .into()
            } else if let Some(error) = self.error {
                match error {
                    BatchError::Worker(Fault::Unknown) | BatchError::Audit
                        if self.interrupted == Some(index) =>
                    {
                        pick(
                            "Outcome unknown · Check the audit before retrying",
                            "结果未知，请先核对审计再重试",
                        )
                        .into()
                    }
                    BatchError::Stale | BatchError::Refused(_) | BatchError::Invalid => {
                        format!("{} · {}", pick("Refused", "已拒绝"), error.label(locale))
                    }
                    _ => pick("Not started", "未开始").into(),
                }
            } else if let Some(item) = self.ordered_preview().and_then(|p| p.operations.get(index))
            {
                match item.state {
                    BatchReadiness::Ready { .. } => pick("Ready", "就绪").into(),
                    BatchReadiness::Skipped { reason } => skip(locale, reason),
                }
            } else if self.single_preview().is_some() {
                pick("Ready", "就绪").into()
            } else {
                pick("Not started", "未开始").into()
            };
            rows.push(Row { id, status, audit });
        }
        Evidence {
            rows,
            current,
            completed,
            batch_id: report.map(|r| r.batch_id.clone()),
        }
    }
}
