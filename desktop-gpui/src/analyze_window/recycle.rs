//! The worker owns the costly plan, including its retained snapshot copy.
//! The UI shares the scanned snapshot and moves the reviewed plan on confirmation.
use super::*;
use devsweep_core::process::CancelObserver as _;
use std::fmt::Write as _;

#[derive(Clone, Debug, Default)]
pub(super) struct Recycle {
    pending: Option<u64>,
    ready: Option<Box<Review>>,
    pub(super) line: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Review {
    generation: u64,
    checked_at: std::time::Instant,
    pub(crate) plan: AnalyzeTrashPlanV1,
    pub(crate) digest: String,
}

pub(crate) struct PreviewRequest {
    pub(crate) generation: u64,
    snapshot: Arc<AnalyzeSnapshotV1>,
    ids: Vec<u32>,
    locale: Locale,
}

pub(crate) struct PreviewDelivery {
    generation: u64,
    snapshot: Arc<AnalyzeSnapshotV1>,
    result: Result<(Box<Review>, String), String>,
}

impl PreviewRequest {
    pub(crate) fn run(self, cancel: &FlagCancelObserver) -> PreviewDelivery {
        let result = self.check(cancel);
        PreviewDelivery {
            generation: self.generation,
            snapshot: self.snapshot,
            result,
        }
    }

    fn check(&self, cancel: &FlagCancelObserver) -> Result<(Box<Review>, String), String> {
        let locale = self.locale;
        let message = |error| recycle_error_line(locale, &error);
        if cancel.is_cancel_requested() {
            return Err(message(AnalyzeSavedError::Canceled));
        }
        let plan = plan_analyze_trash(&self.snapshot, &self.ids).map_err(message)?;
        if cancel.is_cancel_requested() {
            return Err(message(AnalyzeSavedError::Canceled));
        }
        let preview = preview_analyze_trash_plan(&plan).map_err(message)?;
        let mut line = String::new();
        if !preview.items.is_empty() {
            line.push_str(copy::pick(locale, "Accepted:", "可移入回收站："));
            for item in &preview.items {
                write!(line, " #{}", item.node_id).unwrap();
            }
        }
        if !preview.refused.is_empty() {
            if !line.is_empty() {
                line.push('\n');
            }
            line.push_str(copy::pick(locale, "Refused:", "拒绝："));
            for row in &preview.refused {
                write!(
                    line,
                    " #{} {}",
                    row.node_id,
                    refusal_label(locale, row.reason_code)
                )
                .unwrap();
                if let Some(rule) = &row.rule_id {
                    line.push_str(" · ");
                    line.push_str(rule);
                }
            }
        }
        if preview.items.is_empty() {
            return Err(line);
        }
        if !preview.collapsed_node_ids.is_empty() {
            line.push_str(copy::pick(
                locale,
                "\nCovered by a parent:",
                "\n已由上级目录覆盖：",
            ));
            for id in preview.collapsed_node_ids {
                write!(line, " #{id}").unwrap();
            }
        }
        line.push('\n');
        line.push_str(&preview.digest);
        Ok((
            Box::new(Review {
                generation: self.generation,
                checked_at: std::time::Instant::now(),
                plan,
                digest: preview.digest,
            }),
            line,
        ))
    }
}

impl AnalyzeWindow {
    pub(crate) fn begin_preview(
        &mut self,
        generation: u64,
        locale: Locale,
    ) -> Option<PreviewRequest> {
        if self.stale || self.comparison.is_some() || self.board.checked_count() == 0 {
            return None;
        }
        self.cancel_recycle();
        self.recycle.pending = Some(generation);
        Some(PreviewRequest {
            generation,
            snapshot: self.snapshot.clone(),
            ids: self.board.recycle_ids(),
            locale,
        })
    }

    pub(crate) fn pending_preview(&self) -> Option<u64> {
        self.recycle.pending
    }

    pub(crate) fn preview_failed(&mut self, message: &str) {
        self.cancel_recycle();
        self.recycle.line = Some(message.to_owned());
    }

    pub(crate) fn finish_preview(&mut self, delivery: PreviewDelivery) -> bool {
        if self.recycle.pending != Some(delivery.generation)
            || !Arc::ptr_eq(&self.snapshot, &delivery.snapshot)
            || self.stale
        {
            return false;
        }
        self.recycle.pending = None;
        self.recycle.line = Some(match delivery.result {
            Ok((review, line)) => {
                self.recycle.ready = Some(review);
                line
            }
            Err(message) => message,
        });
        true
    }

    pub(crate) fn review_checked_at(&self) -> Option<std::time::Instant> {
        Some(self.recycle.ready.as_ref()?.checked_at)
    }

    pub(crate) fn review_generation(&self) -> Option<u64> {
        self.recycle.ready.as_ref().map(|review| review.generation)
    }

    pub(crate) fn recycle_digest(&self) -> Option<&str> {
        self.recycle
            .ready
            .as_ref()
            .map(|review| review.digest.as_str())
    }

    #[cfg(test)]
    pub(crate) fn recycle_plan(&self) -> Option<&AnalyzeTrashPlanV1> {
        self.recycle.ready.as_ref().map(|review| &review.plan)
    }

    pub(crate) fn take_review(&mut self) -> Result<Box<Review>, AnalyzeSavedError> {
        if self.stale {
            return Err(AnalyzeSavedError::StaleConfirmation);
        }
        let review = self
            .recycle
            .ready
            .take()
            .ok_or(AnalyzeSavedError::EmptySelection)?;
        self.recycle.line = None;
        Ok(review)
    }

    #[cfg(test)]
    pub(super) fn preview_selected(&mut self, locale: Locale) -> Result<(), String> {
        let request = self.begin_preview(1, locale).expect("eligible selection");
        let delivery = request.run(&FlagCancelObserver::new());
        assert!(self.finish_preview(delivery));
        self.review_generation()
            .map(|_| ())
            .ok_or_else(|| self.recycle_line().unwrap().to_owned())
    }
}
