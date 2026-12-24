//! A rendered confirmation names one review, not whichever plan is ready at click time.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Confirmation {
    Clean(u64),
    Ai(u64),
    Analyze(u64),
    Host(u64),
    Batch(u64),
}

impl Confirmation {
    pub(crate) fn control_id(self) -> &'static str {
        match self {
            Self::Clean(_) => "clean-confirm",
            Self::Ai(_) => "clean-ai-confirm",
            Self::Analyze(_) => "analyze-confirm-recycle",
            Self::Host(_) => "host-action-confirm",
            Self::Batch(_) => "optimize-batch-confirm",
        }
    }

    pub(crate) fn generation(self) -> u64 {
        match self {
            Self::Clean(id)
            | Self::Ai(id)
            | Self::Analyze(id)
            | Self::Host(id)
            | Self::Batch(id) => id,
        }
    }
}

impl Session {
    pub(crate) fn confirmation(&self) -> Option<Confirmation> {
        if self.shell.surface() != Surface::Mode
            || self.shell.menu_open()
            || self.shell.screen_covered()
            || self.clean.native_fixture().is_some()
        {
            return None;
        }
        match self.shell.mode() {
            Mode::Clean if self.shell.operation_id().is_some() => None,
            Mode::Clean if self.clean_ai.open() => (self.clean_ai.phase()
                == AiSubviewPhase::Review
                && self.clean_ai.preview_matches_current())
            .then_some(Confirmation::Ai(self.preview_generation)),
            Mode::Clean => (self.clean.phase() == CleanPhase::Found
                && self.clean.reviewing()
                && self.clean.selected_only()
                && self.clean.preview_matches_current())
            .then_some(Confirmation::Clean(self.preview_generation)),
            Mode::Analyze => self
                .analyze_window
                .as_ref()
                .and_then(AnalyzeWindow::review_generation)
                .filter(|_| {
                    self.analyze_review_deadline()
                        .is_some_and(|end| std::time::Instant::now() < end)
                })
                .map(Confirmation::Analyze),
            Mode::Software | Mode::Status => {
                let status = matches!(
                    self.host_review.intents.first()?,
                    HostIntent::Process { .. } | HostIntent::KeepAwake { .. }
                );
                ((self.shell.mode() == Mode::Status) == status
                    && self.host_review.phase == HostPhase::Ready
                    && !self.host_action_busy())
                .then_some(Confirmation::Host(self.host_review.generation))
            }
            Mode::Optimize => (self.batch().review.is_some() && !self.host_action_busy())
                .then_some(Confirmation::Batch(self.batch_generation())),
        }
    }

    /// The domain gates still consume the reviewed proof and validate live state.
    pub(crate) fn confirm(&mut self, expected: Confirmation) -> bool {
        if self.software_sort_open() || self.confirmation() != Some(expected) {
            return false;
        }
        if !self.mutation_running() {
            self.close_blocked = false;
        }
        match expected {
            Confirmation::Clean(_) => self.clean_confirm_execute(),
            Confirmation::Ai(_) => self.clean_ai_confirm_execute(),
            Confirmation::Analyze(id) => self.analyze_confirm_recycle(id),
            Confirmation::Host(_) => self.host_confirm(true),
            Confirmation::Batch(id) => {
                self.confirm_batch(id);
                self.batch().running()
            }
        }
    }
}
