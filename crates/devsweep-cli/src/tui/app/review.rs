//! Keyboard adapter for the reviewed Analyze, Status, Optimize and History services.
pub(in crate::tui) mod domains;
use super::*;
use devsweep_core::{
    analysis::AnalyzeSnapshotV1,
    optimize::{MaintenanceCatalogueEntryV1, published_entries},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) enum ReviewRequest {
    Domain(domains::DomainRequest),
    Largest(Box<AnalyzeSnapshotV1>),
    Reveal(Box<AnalyzeSnapshotV1>, u32),
    Trash(Box<AnalyzeSnapshotV1>, Vec<u32>),
    Process(u32, String),
    Awake,
    Batch(Vec<String>),
    Totals,
    Confirm { preview_id: JobId, digest: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct ReviewOutput {
    pub lines: Vec<String>,
    pub rows: Vec<domains::ReviewRow>,
    pub digest: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct ReviewState {
    pub open: bool,
    pub controls: domains::DomainControls,
    pub owns_review: bool,
    pub history: bool,
    pub nodes: Vec<u32>,
    pub operations: Vec<String>,
    batch_cursor: usize,
    pub pending: Option<JobId>,
    pub preview_id: Option<JobId>,
    pub output: ReviewOutput,
    pub scroll: u16,
}

impl ReviewState {
    pub(in crate::tui) fn focused_batch_entry(
        &self,
    ) -> Option<&'static MaintenanceCatalogueEntryV1> {
        published_entries().get(self.batch_cursor)
    }
}

fn toggle<T: Eq>(items: &mut Vec<T>, item: T) {
    if let Some(i) = items.iter().position(|x| x == &item) {
        items.remove(i);
    } else {
        items.push(item);
    }
}

impl App {
    pub(in crate::tui) fn review_text(&self, en: &'static str, zh: &'static str) -> &'static str {
        if self.shell.locale == Locale::ZhCn {
            zh
        } else {
            en
        }
    }

    pub(super) fn review_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if key.code == KeyCode::Char('q') {
            return self.request_quit();
        }
        if self.review.pending.is_some() {
            return Vec::new();
        }
        match key.code {
            KeyCode::Char('c') if self.shell.active == ModeId::Analyze && !self.review.history => {
                return self.request_transition(ModeTransition::ReviewInClean);
            }
            KeyCode::Esc | KeyCode::F(2) => {
                self.review.open = false;
                self.review.history = false;
                self.reset_review_output();
                return Vec::new();
            }
            KeyCode::PageDown => {
                self.review.scroll = self.review.scroll.saturating_add(5).min(
                    self.review
                        .output
                        .lines
                        .len()
                        .saturating_add(self.review.output.rows.len().min(5))
                        .saturating_sub(1)
                        .min(u16::MAX as usize) as u16,
                );
                return Vec::new();
            }
            KeyCode::PageUp => {
                self.review.scroll = self.review.scroll.saturating_sub(5);
                return Vec::new();
            }
            KeyCode::Char('Y') => {
                if let (Some(preview_id), Some(digest)) = (
                    self.review.preview_id.take(),
                    self.review.output.digest.take(),
                ) {
                    return self.start_review(ReviewRequest::Confirm { preview_id, digest });
                }
                return Vec::new();
            }
            _ => {}
        }
        if self.review.history {
            return if key.code == KeyCode::Char('t') {
                self.start_review(ReviewRequest::Totals)
            } else {
                Vec::new()
            };
        }
        if matches!(self.shell.active, ModeId::Clean | ModeId::Software) {
            return self.domain_key(key.code);
        }
        let delta = match key.code {
            KeyCode::Up | KeyCode::Char('k') => Some(-1),
            KeyCode::Down | KeyCode::Char('j') => Some(1),
            _ => None,
        };
        if let Some(delta) = delta {
            match self.shell.active {
                ModeId::Analyze => self.analyze.reduce(AnalyzeAction::MoveCursor(delta)),
                ModeId::Optimize => {
                    self.review.batch_cursor = self
                        .review
                        .batch_cursor
                        .saturating_add_signed(delta)
                        .min(published_entries().len().saturating_sub(1));
                }
                ModeId::Status => self
                    .status
                    .reduce(crate::tui::modes::status::StatusAction::MoveCursor(delta)),
                _ => {}
            }
            self.reset_review_output();
            return Vec::new();
        }
        let request = match self.shell.active {
            ModeId::Analyze => {
                let Some(snap) = self.analyze.snapshot.as_ref() else {
                    return Vec::new();
                };
                let focused = self.analyze.focused_node().map(|n| n.id);
                match (key.code, focused) {
                    (KeyCode::Char(' '), Some(id)) => {
                        toggle(&mut self.review.nodes, id);
                        self.reset_review_output();
                        return Vec::new();
                    }
                    (KeyCode::Char('l'), _) => ReviewRequest::Largest(Box::new(snap.clone())),
                    (KeyCode::Char('r'), Some(id)) => {
                        ReviewRequest::Reveal(Box::new(snap.clone()), id)
                    }
                    (KeyCode::Char('p'), _) if !self.review.nodes.is_empty() => {
                        ReviewRequest::Trash(Box::new(snap.clone()), self.review.nodes.clone())
                    }
                    _ => return Vec::new(),
                }
            }
            ModeId::Status => match key.code {
                KeyCode::Char('p') => {
                    let rows = self.status.sorted_processes();
                    let Some(row) = rows.get(self.status.cursor) else {
                        return Vec::new();
                    };
                    if devsweep_core::status::protected_process_class(&row.name).is_some()
                        || row.pid == std::process::id()
                    {
                        self.reset_review_output();
                        self.review
                            .output
                            .lines
                            .push(self.review_text("Protected process", "受保护进程").into());
                        return Vec::new();
                    }
                    ReviewRequest::Process(row.pid, row.name.clone())
                }
                KeyCode::Char('w') => ReviewRequest::Awake,
                _ => return Vec::new(),
            },
            ModeId::Optimize => match key.code {
                KeyCode::Char(' ') => {
                    if let Some(entry) = self.review.focused_batch_entry()
                        && entry.action_class
                            == devsweep_core::optimize::MaintenanceActionClass::Execute
                    {
                        toggle(&mut self.review.operations, entry.id.to_string());
                        self.reset_review_output();
                    }
                    return Vec::new();
                }
                KeyCode::Char('p') if !self.review.operations.is_empty() => {
                    ReviewRequest::Batch(self.review.operations.clone())
                }
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        self.start_review(request)
    }

    pub(super) fn reset_review_output(&mut self) {
        self.review.preview_id = None;
        self.review.output = ReviewOutput::default();
        self.review.scroll = 0;
    }

    pub(super) fn start_review(&mut self, request: ReviewRequest) -> Vec<Effect> {
        if self.jobs.iter().any(|job| job.status.is_active()) {
            self.review.output.lines = vec![
                self.review_text(
                    "Wait for the current job or stop live sampling.",
                    "请先等待任务完成或停止实时采样。",
                )
                .into(),
            ];
            return Vec::new();
        }
        let kind = match self.shell.active {
            ModeId::Clean => JobKind::Clean,
            ModeId::Software => JobKind::Software,
            ModeId::Analyze => JobKind::Analyze,
            ModeId::Optimize => JobKind::Optimize,
            _ => JobKind::Status,
        };
        if matches!(
            &request,
            ReviewRequest::Domain(domains::DomainRequest::Prepare { .. })
                | ReviewRequest::Awake
                | ReviewRequest::Process(..)
                | ReviewRequest::Trash(..)
                | ReviewRequest::Batch(..)
        ) {
            self.review.owns_review = true;
        }
        self.reset_review_output();
        let job_id = self.start_job(kind, "Review");
        self.review.pending = Some(job_id);
        vec![Effect::Review {
            job_id,
            request,
            locale: self.shell.locale,
        }]
    }
}
