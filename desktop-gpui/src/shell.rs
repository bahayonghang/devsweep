//! Five-mode shell state, explicit preference edits, and operation fences.
//!
//! Navigation tests call this model directly. Rendering does not own cleanup
//! authority. A completion applies only when its operation id is still current
//! and has not been canceled.

#[cfg(test)]
mod analyze_navigation;
mod analyze_recycle;
#[cfg(all(test, windows))]
mod clean_receipt;
mod confirmation;
mod history;
mod optimize_batch;
mod protection;
mod settings;
#[cfg(test)]
mod status_replay;
mod workers;
pub(crate) use confirmation::Confirmation;
pub(crate) use optimize_batch::{BatchDelivery, BatchError, BatchJob, BatchState};
use workers::{Fault, Kind, Workers};

#[cfg(all(test, windows))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
};

use crate::{
    analyze::AnalyzeBoard,
    analyze_window::{AnalyzeRootChoice, AnalyzeWindow, recycle},
    clean_ai::{
        AiCategory, AiSubviewPhase, CleanAiExecutePayload, CleanAiRecoveryPayload,
        CleanAiRestorePayload, CleanAiScanPayload, CleanAiView,
    },
    clean_workbench::{
        CleanExecutePayload, CleanExecutionStart, CleanLandingPrompt, CleanPhase, CleanScanPayload,
        CleanScanProgress, CleanScope, CleanWorkbench, execute_clean_plan, scan_clean_rows,
    },
    copy::{Locale, StoreName},
    host_review::{self, ActionExecutor, HostReview, Intent as HostIntent, Phase as HostPhase},
    optimize_board::OptimizeBoard,
    preferences::{
        self, DesktopFont, DesktopMotion, DesktopPatch, DesktopPreferences, DesktopTheme,
        LanguageTag, PreferenceFiles, StoreError,
    },
    software_icons::{IconRequest, SoftwareIcons},
    software_review::{SoftwareHostLoad, SoftwareReview},
    status_panel::{ProcessSort, StatusPanel, StatusPhase},
    workbench_review::WorkbenchReview,
};
use devsweep_core::{
    ai::{AiError, AiExecuteReportV1, AiExit},
    doctor::DoctorReport,
    execution::ExecutionReport,
    optimize::PrecheckReason,
    presentation_settings::PresentationLanguageTag,
    process::{CancelObserver as _, FlagCancelObserver},
    software::{AdapterOutcome, SoftwareExecutionOutcome, SoftwarePlanError},
    status::{LiveControl, StatusEventV1, StatusSnapshotV1},
};

#[cfg(test)]
#[path = "host_action_tests.rs"]
mod host_action_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Clean,
    Software,
    Optimize,
    Analyze,
    Status,
}

impl Mode {
    pub const ORDER: [Self; 5] = [
        Self::Clean,
        Self::Software,
        Self::Optimize,
        Self::Analyze,
        Self::Status,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Software => "software",
            Self::Optimize => "optimize",
            Self::Analyze => "analyze",
            Self::Status => "status",
        }
    }

    pub fn element_id(self) -> &'static str {
        match self {
            Self::Clean => "mode-clean",
            Self::Software => "mode-software",
            Self::Optimize => "mode-optimize",
            Self::Analyze => "mode-analyze",
            Self::Status => "mode-status",
        }
    }

    pub fn index(self) -> usize {
        Self::ORDER
            .iter()
            .position(|mode| *mode == self)
            .unwrap_or(0)
    }

    pub fn move_by(self, delta: isize) -> Self {
        let next = self.index() as isize + delta;
        let next = next.clamp(0, Self::ORDER.len() as isize - 1) as usize;
        Self::ORDER[next]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Mode,
    Settings,
    Diagnostics,
    Protection,
    Rules,
    History,
}

impl Surface {
    pub(crate) fn support_index(self) -> Option<usize> {
        match self {
            Self::Protection => Some(0),
            Self::Rules => Some(1),
            Self::History => Some(2),
            _ => None,
        }
    }
}

pub const MENU: [Surface; 4] = [
    Surface::Settings,
    Surface::Protection,
    Surface::Rules,
    Surface::History,
];

/// Whether the History page has read the fixed audit stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryStoreView {
    NotLoaded,
    Loading,
    Partial,
    Empty,
    Unavailable,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKey {
    Left,
    Right,
    Up,
    Down,
    RowDown,
    RowUp,
    RowFirst,
    RowLast,
    Escape,
    Enter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Review {
    Valid,
    StaleScanRoots,
    StaleProtection,
}

/// Closed Software/Optimize panel notices. Mapped from domain facts only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkbenchNotice {
    ProviderUiPending,
    PrivilegeDecline,
    RebootRequired,
    FailedUninstall,
    ChangedSelection { selection_id: String },
}

impl WorkbenchNotice {
    /// Provider UI pending is `AdapterOutcome::Unfinished` only. Success is never mapped.
    #[must_use]
    pub fn from_software_adapter(outcome: AdapterOutcome) -> Option<Self> {
        match outcome {
            AdapterOutcome::Unfinished => Some(Self::ProviderUiPending),
            AdapterOutcome::Success | AdapterOutcome::Failure | AdapterOutcome::RebootRequired => {
                None
            }
        }
    }

    /// Privilege decline is `PrecheckReason::UacDeclined` (`uac_declined`) only.
    #[must_use]
    pub fn from_precheck_reason(reason: PrecheckReason) -> Option<Self> {
        match reason {
            PrecheckReason::UacDeclined => Some(Self::PrivilegeDecline),
            PrecheckReason::NotSsd
            | PrecheckReason::LowBattery
            | PrecheckReason::DiskProblem
            | PrecheckReason::RebootPending
            | PrecheckReason::Cooldown
            | PrecheckReason::ProgramMissing
            | PrecheckReason::ImageNotRepairable
            | PrecheckReason::BackupWriteFailed => None,
        }
    }

    /// Reboot and failed uninstall are the matching `SoftwareExecutionOutcome` terminals.
    #[must_use]
    pub fn from_software_execution(outcome: SoftwareExecutionOutcome) -> Option<Self> {
        match outcome {
            SoftwareExecutionOutcome::RebootRequired => Some(Self::RebootRequired),
            SoftwareExecutionOutcome::Failed => Some(Self::FailedUninstall),
            SoftwareExecutionOutcome::CanceledBeforeStart
            | SoftwareExecutionOutcome::Removed
            | SoftwareExecutionOutcome::StillPresent
            | SoftwareExecutionOutcome::UnknownAfterDispatch => None,
        }
    }

    /// Changed selection is `SoftwarePlanError::StaleSelection` and keeps the selection id.
    #[must_use]
    pub fn from_software_plan_error(error: &SoftwarePlanError) -> Option<Self> {
        match error {
            SoftwarePlanError::StaleSelection(selection_id) => Some(Self::ChangedSelection {
                selection_id: selection_id.clone(),
            }),
            SoftwarePlanError::UnsupportedInventoryVersion(_)
            | SoftwarePlanError::UnsupportedPlanVersion(_)
            | SoftwarePlanError::InvalidFingerprint
            | SoftwarePlanError::InventoryFingerprintMismatch
            | SoftwarePlanError::InventoryExpired
            | SoftwarePlanError::EmptySelection
            | SoftwarePlanError::DuplicateSelection(_)
            | SoftwarePlanError::UnknownSelection(_)
            | SoftwarePlanError::ManualSelection(_)
            | SoftwarePlanError::InvalidSelectedIdentity(_)
            | SoftwarePlanError::DigestMismatch
            | SoftwarePlanError::SerializationFailed => None,
        }
    }
}

/// Closed Clean panel outcome. Mapped from domain facts only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanOutcomeNotice {
    Unavailable,
    Empty,
    Partial,
    Failed,
    NotStarted,
    UnknownAfterDispatch,
    Canceled,
    StalePreview,
    ConfirmationRequired,
    Mixed,
    TrashReported,
}

impl CleanOutcomeNotice {
    /// `source_unavailable`, `stale_confirmation`, `confirmation_required`,
    /// `canceled`, partial, and failed map from `execute_ai` errors. Success is
    /// never mapped.
    #[must_use]
    pub fn from_ai_error(error: &AiError) -> Option<Self> {
        match error.code {
            "source_unavailable" => Some(Self::Unavailable),
            "stale_confirmation" => Some(Self::StalePreview),
            "confirmation_required" => Some(Self::ConfirmationRequired),
            "canceled" => Some(Self::Canceled),
            "unknown_after_dispatch" => Some(Self::UnknownAfterDispatch),
            _ => match error.exit {
                AiExit::Partial => Some(Self::Partial),
                AiExit::Failed => Some(Self::Failed),
                AiExit::Unavailable => Some(Self::Unavailable),
                AiExit::Canceled => Some(Self::Canceled),
                AiExit::Stale => Some(Self::StalePreview),
                AiExit::Usage => None,
            },
        }
    }

    /// Succeeded with a non-empty isolated `moved` list is trash reported.
    /// Partial is mixed. Either unknown signal takes precedence over failure:
    /// the disposition of the last dispatched move could not be verified.
    #[must_use]
    pub fn from_ai_execute_report(report: &AiExecuteReportV1) -> Option<Self> {
        let dispatch_unknown = report.code.as_deref() == Some("unknown_after_dispatch");
        if report.outcome == "unknown" || dispatch_unknown {
            return Some(Self::UnknownAfterDispatch);
        }
        match report.outcome.as_str() {
            "succeeded" if !report.moved.is_empty() => Some(Self::TrashReported),
            "partial" => Some(Self::Mixed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    /// Aggregates one core execution report into a closed Clean notice.
    ///
    /// Mixed means some selected targets moved and some did not. Failed means
    /// nothing moved and at least one target failed. Partial means nothing
    /// failed and at least one target was skipped before dispatch. Trash
    /// reported means every selected target moved. Dry runs and empty
    /// selections never map. This is not a Recycle Bin claim.
    #[must_use]
    pub fn from_execution_report(report: &ExecutionReport) -> Option<Self> {
        if report.dry_run || report.selected == 0 {
            return None;
        }
        let moved = report.succeeded;
        if report.failed > 0 && moved > 0 {
            Some(Self::Mixed)
        } else if report.failed > 0 {
            Some(Self::Failed)
        } else if report.skipped > 0 && moved > 0 {
            Some(Self::Mixed)
        } else if report.skipped > 0 {
            Some(Self::Partial)
        } else if moved > 0 {
            Some(Self::TrashReported)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Visible,
    Minimized,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationClass {
    ReadOnly,
    Mutating,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    Quit,
    CancelAndJoin { id: u64 },
    WaitOnly { id: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailEvent {
    Completion {
        id: u64,
        report: String,
    },
    CleanScan {
        id: u64,
        payload: CleanScanPayload,
    },
    CleanExecute {
        id: u64,
        payload: CleanExecutePayload,
    },
    CleanAiScan {
        id: u64,
        payload: CleanAiScanPayload,
    },
    CleanAiPreview {
        id: u64,
        payload: Result<Box<crate::clean_ai::AiPreviewState>, AiError>,
    },
    CleanAiExecute {
        id: u64,
        payload: CleanAiExecutePayload,
    },
    CleanAiRecovery {
        id: u64,
        payload: CleanAiRecoveryPayload,
    },
    CleanAiRestore {
        id: u64,
        payload: CleanAiRestorePayload,
    },
    Lifecycle {
        seq: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailboxFull;

#[derive(Debug)]
pub struct SharedMailbox {
    events: Mutex<VecDeque<MailEvent>>,
}

impl SharedMailbox {
    pub fn new() -> Self {
        Self {
            events: Mutex::new(VecDeque::new()),
        }
    }

    pub fn try_post(&self, event: MailEvent) -> Result<(), MailboxFull> {
        let mut events = self.events.lock().expect("mailbox lock");
        if events.len() >= 32 {
            return Err(MailboxFull);
        }
        events.push_back(event);
        Ok(())
    }

    /// Removes and returns at most `limit` queued events in arrival order.
    pub fn take_batch(&self, limit: usize) -> Vec<MailEvent> {
        let mut events = self.events.lock().expect("mailbox lock");
        let count = events.len().min(limit);
        events.drain(..count).collect()
    }
}

impl Default for SharedMailbox {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poll {
    pub applied: usize,
    pub decorative_frame: bool,
}

/// Maximum number of data rows in one page. Group headers are not rows.
pub const VISIBLE_ROW_CAPACITY: usize = 48;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowPage {
    pub start: usize,
    pub end: usize,
    pub total: usize,
}

impl RowPage {
    fn containing(index: usize, total: usize) -> Self {
        let index = index.min(total.saturating_sub(1));
        let start = index - index % VISIBLE_ROW_CAPACITY;
        Self {
            start,
            end: start.saturating_add(VISIBLE_ROW_CAPACITY).min(total),
            total,
        }
    }

    pub fn range(self) -> std::ops::Range<usize> {
        self.start..self.end
    }
}

#[derive(Clone, Debug)]
struct ModeMemory {
    report: Option<String>,
    selection: Option<String>,
    review: Review,
    row_ids: Vec<String>,
    row_window_start: usize,
    // Only a position in the current projection. Rebind by ID before replacing
    // that projection; page moves must never rewrite a checked or reviewed ID.
    cursor: Option<usize>,
    // Retain identity through an empty search or the loading frame of a refresh.
    suspended_cursor: Option<(String, usize)>,
    row_query: String,
    filtered_row_ids: Vec<String>,
    /// Number of times the filtered projection was rebuilt. Read-only
    /// observers can prove that rendering does not rebuild it.
    filter_rebuilds: u64,
    /// Number of times the full id set was replaced.
    row_set_installs: u64,
}

impl Default for ModeMemory {
    fn default() -> Self {
        Self {
            report: None,
            selection: None,
            review: Review::Valid,
            row_ids: Vec::new(),
            row_window_start: 0,
            cursor: None,
            suspended_cursor: None,
            row_query: String::new(),
            filtered_row_ids: Vec::new(),
            filter_rebuilds: 0,
            row_set_installs: 0,
        }
    }
}

impl ModeMemory {
    fn window_ids(&self) -> &[String] {
        if self.row_query.is_empty() {
            &self.row_ids
        } else {
            &self.filtered_row_ids
        }
    }

    fn rebuild_filtered_rows(&mut self, matches: impl Fn(&str, &str) -> bool) {
        self.filter_rebuilds += 1;
        if self.row_query.is_empty() {
            self.filtered_row_ids.clear();
            return;
        }
        self.filtered_row_ids = self
            .row_ids
            .iter()
            .filter(|id| matches(id, &self.row_query))
            .cloned()
            .collect();
    }

    fn cursor_id(&self) -> Option<&str> {
        self.cursor.map(|index| self.window_ids()[index].as_str())
    }

    fn reveal(&mut self, index: usize) {
        let total = self.window_ids().len();
        self.row_window_start = RowPage::containing(index, total).start;
        self.cursor = total.checked_sub(1).map(|last| index.min(last));
    }

    fn take_anchor(&mut self) -> Option<(String, usize)> {
        self.cursor
            .map(|index| (self.window_ids()[index].clone(), index))
            .or_else(|| self.suspended_cursor.take())
    }

    fn restore_cursor(&mut self, anchor: Option<(String, usize)>) {
        if self.window_ids().is_empty() {
            self.cursor = None;
            self.row_window_start = 0;
            self.suspended_cursor = anchor;
            return;
        }
        let index = anchor
            .as_ref()
            .map(|(id, _)| id.as_str())
            .or(self.selection.as_deref())
            .and_then(|id| self.window_ids().iter().position(|item| item == id))
            .or_else(|| anchor.map(|(_, index)| index));
        if let Some(index) = index {
            self.reveal(index);
        } else {
            self.row_window_start = 0;
        }
    }
}

/// The host review never follows a parked tab. A partially published
/// inventory keeps its own receiver until the remaining providers finish.
struct SoftwareTab {
    review: SoftwareReview,
    memory: ModeMemory,
    hidden_updates: usize,
    read: Option<SoftwareRead>,
}

struct SoftwareRead {
    generation: u64,
    updates: std::sync::mpsc::Receiver<SoftwareHostLoad>,
    // While parked, at most three provider messages and one terminal can
    // accumulate. Apply them together on return, never to the foreground tab.
    terminal: Option<Result<SoftwareHostLoad, &'static str>>,
}

struct LiveOperation {
    id: u64,
    class: OperationClass,
    mode: Mode,
    canceled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Draft {
    close_to_tray: bool,
    committed: DesktopPreferences,
    theme: DesktopTheme,
    font: DesktopFont,
    text_scale_percent: u8,
    motion: DesktopMotion,
    language: Option<LanguageTag>,
    committed_language: Option<LanguageTag>,
}

impl Draft {
    /// Rebase untouched fields after every successful patch, including when a
    /// later patch fails and the user retries Save. Keep remaining user edits.
    fn commit_desktop(
        &mut self,
        saved: DesktopPreferences,
        submitted: &Draft,
        completed: &settings::Completed,
    ) {
        if (completed.font || self.font == self.committed.font) && self.font == submitted.font {
            self.font = saved.font.clone();
        }
        if (completed.theme || self.theme == self.committed.theme) && self.theme == submitted.theme
        {
            self.theme = saved.theme;
        }
        if (completed.scale || self.text_scale_percent == self.committed.text_scale_percent)
            && self.text_scale_percent == submitted.text_scale_percent
        {
            self.text_scale_percent = saved.text_scale_percent;
        }
        if (completed.motion || self.motion == self.committed.motion)
            && self.motion == submitted.motion
        {
            self.motion = saved.motion;
        }
        if (completed.closing || self.close_to_tray != self.committed.close_behavior.is_exit())
            && self.close_to_tray == submitted.close_to_tray
        {
            self.close_to_tray = !saved.close_behavior.is_exit();
        }
        self.committed = saved;
    }
}

pub struct ShellState {
    mode: Mode,
    surface: Surface,
    menu_open: bool,
    menu_index: usize,
    memories: [ModeMemory; 5],
    history: Vec<Vec<String>>,
    audit: Option<history::Evidence>,
    history_error: Option<Fault>,
    history_store: HistoryStoreView,
    history_selection: Option<String>,
    support_queries: [String; 3],
    scan_roots: Vec<String>,
    protections: Vec<String>,
    operation: Option<LiveOperation>,
    next_operation: u64,
    rejected_results: u32,
    lifecycle_applied: u32,
    presence: Presence,
    activity: Activity,
    motion: DesktopMotion,
    decorative_rejections: u32,
    locale: Locale,
    workbench_notice: Option<WorkbenchNotice>,
    cover: Option<CleanScreen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CleanScreen {
    mode: Mode,
    surface: Surface,
}

impl ShellState {
    pub fn new() -> Self {
        Self::from_preferences(DesktopPreferences::default(), Locale::En)
    }

    fn from_preferences(preferences: DesktopPreferences, locale: Locale) -> Self {
        Self {
            mode: Mode::Clean,
            surface: Surface::Mode,
            menu_open: false,
            menu_index: 0,
            memories: Default::default(),
            history: Vec::new(),
            audit: None,
            history_error: None,
            history_store: HistoryStoreView::NotLoaded,
            history_selection: None,
            support_queries: Default::default(),
            scan_roots: Vec::new(),
            protections: Vec::new(),
            operation: None,
            next_operation: 0,
            rejected_results: 0,
            lifecycle_applied: 0,
            presence: Presence::Visible,
            activity: Activity::Idle,
            motion: preferences.motion,
            decorative_rejections: 0,
            locale,
            workbench_notice: None,
            cover: None,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn surface(&self) -> Surface {
        self.surface
    }

    pub fn menu_open(&self) -> bool {
        self.menu_open
    }

    pub fn menu_index(&self) -> usize {
        self.menu_index
    }

    pub fn report(&self, mode: Mode) -> Option<&str> {
        self.memories[mode.index()].report.as_deref()
    }

    pub fn selection(&self, mode: Mode) -> Option<&str> {
        self.memories[mode.index()].selection.as_deref()
    }

    pub fn review(&self, mode: Mode) -> Review {
        self.memories[mode.index()].review
    }

    pub fn history(&self) -> &[Vec<String>] {
        &self.history
    }

    pub(crate) fn history_store(&self) -> HistoryStoreView {
        self.history_store
    }

    pub fn rules(&self) -> &[String] {
        use crate::copy::{clean_row_rebuild_cost, pick};
        use std::sync::LazyLock;
        static EN: LazyLock<Vec<String>> = LazyLock::new(|| catalog(Locale::En));
        static ZH: LazyLock<Vec<String>> = LazyLock::new(|| catalog(Locale::ZhCn));
        fn catalog(locale: Locale) -> Vec<String> {
            devsweep_core::rules::rule_projections()
                .into_iter()
                .map(|rule| {
                    let scope = if rule.scope == "project" {
                        pick(locale, "Project", "项目")
                    } else {
                        pick(locale, "Global", "全局")
                    };
                    let effect = match rule.safety_class {
                        "trash" => pick(locale, "Recycle Bin", "回收站"),
                        "command" => pick(locale, "Tool command", "工具命令"),
                        "deferred" => {
                            pick(locale, "Deferred · not executable", "已推迟 · 不可执行")
                        }
                        _ => pick(locale, "Inspect only", "仅供查看"),
                    };
                    let detail = if rule.inspect_only {
                        String::new()
                    } else {
                        clean_row_rebuild_cost(locale, &rule.id)
                    };
                    format!(
                        "{} · {scope} · {effect}\n{}",
                        rule.id,
                        if detail.is_empty() {
                            rule.rationale
                        } else {
                            detail
                        }
                    )
                })
                .collect()
        }
        match self.locale {
            Locale::En => &EN,
            Locale::ZhCn => &ZH,
        }
    }

    pub fn history_selection(&self) -> Option<&str> {
        self.history_selection.as_deref()
    }

    pub fn scan_roots(&self) -> &[String] {
        &self.scan_roots
    }

    pub fn protections(&self) -> &[String] {
        &self.protections
    }

    pub fn workbench_notice(&self) -> Option<&WorkbenchNotice> {
        self.workbench_notice.as_ref()
    }

    pub fn set_workbench_notice(&mut self, notice: Option<WorkbenchNotice>) {
        self.workbench_notice = notice;
    }

    pub fn activity(&self) -> Activity {
        self.activity
    }

    pub fn rejected_results(&self) -> u32 {
        self.rejected_results
    }

    pub fn lifecycle_applied(&self) -> u32 {
        self.lifecycle_applied
    }

    pub fn select(&mut self, mode: Mode, selection: impl Into<String>) {
        let id = selection.into();
        let memory = &mut self.memories[mode.index()];
        if memory.cursor_id() != Some(&id)
            && let Some(index) = memory.window_ids().iter().position(|item| item == &id)
        {
            memory.reveal(index);
        }
        memory.selection = Some(id);
    }

    pub fn focused_row(&self, mode: Mode) -> Option<&str> {
        self.memories[mode.index()].cursor_id()
    }

    pub fn focus_visible_row(&mut self, mode: Mode, id: &str) -> bool {
        let Some(offset) = self
            .visible_row_ids(mode)
            .iter()
            .position(|item| item == id)
        else {
            return false;
        };
        let memory = &mut self.memories[mode.index()];
        memory.cursor = Some(memory.row_window_start + offset);
        true
    }

    pub fn set_row_ids(&mut self, mode: Mode, ids: Vec<String>) {
        let memory = &mut self.memories[mode.index()];
        let anchor = memory.take_anchor();
        memory.row_set_installs += 1;
        memory.row_ids = ids;
        memory.rebuild_filtered_rows(|id, query| id.contains(query));
        memory.restore_cursor(anchor);
    }

    /// Number of filtered-projection rebuilds. Repeated reads through
    /// [`Self::visible_row_ids`] must not increase this.
    pub fn filter_rebuild_count(&self, mode: Mode) -> u64 {
        self.memories[mode.index()].filter_rebuilds
    }

    /// Number of full id-set installs for this mode.
    pub fn row_set_install_count(&self, mode: Mode) -> u64 {
        self.memories[mode.index()].row_set_installs
    }

    fn set_row_window_start(&mut self, mode: Mode, start: usize) -> bool {
        let memory = &mut self.memories[mode.index()];
        let page = RowPage::containing(start, memory.window_ids().len());
        if page.start == memory.row_window_start {
            return false;
        }
        memory.reveal(page.start);
        true
    }

    /// Current window start for the filtered row projection.
    pub fn row_window_start(&self, mode: Mode) -> usize {
        self.memories[mode.index()].row_window_start
    }

    /// Number of ids in the current filtered row projection.
    pub fn window_row_count(&self, mode: Mode) -> usize {
        self.memories[mode.index()].window_ids().len()
    }

    /// Current row filter query.
    pub fn row_query(&self, mode: Mode) -> &str {
        &self.memories[mode.index()].row_query
    }

    /// Clears the row cursor without touching row ids or the window.
    pub fn clear_row_selection(&mut self, mode: Mode) {
        let memory = &mut self.memories[mode.index()];
        memory.selection = None;
        memory.cursor = None;
        memory.suspended_cursor = None;
    }

    /// Filter visible ids by substring. An empty query uses the unfiltered window.
    /// This does not clear [`Self::selection`].
    pub fn set_row_query(&mut self, mode: Mode, query: impl Into<String>) {
        let memory = &mut self.memories[mode.index()];
        let anchor = memory.take_anchor();
        memory.row_query = query.into();
        memory.rebuild_filtered_rows(|id, query| id.contains(query));
        memory.restore_cursor(anchor);
    }

    pub fn row_page(&self, mode: Mode) -> RowPage {
        RowPage::containing(self.row_window_start(mode), self.window_row_count(mode))
    }

    /// At most [`VISIBLE_ROW_CAPACITY`] ids, beginning at the mode window start.
    pub fn visible_row_ids(&self, mode: Mode) -> &[String] {
        &self.filtered_row_ids(mode)[self.row_page(mode).range()]
    }

    /// Every id in the current search projection, not only the painted window.
    pub fn filtered_row_ids(&self, mode: Mode) -> &[String] {
        self.memories[mode.index()].window_ids()
    }

    pub fn select_history(&mut self, selection: impl Into<String>) {
        self.history_selection = Some(selection.into());
    }

    pub fn show_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.surface = Surface::Mode;
        self.menu_open = false;
        // Classify the landing identity only. Do not scan, mutate, or record success.
        match mode {
            Mode::Software => {
                let _ = crate::workbench::software_landing();
            }
            Mode::Optimize => {
                let _ = crate::workbench::resolve(crate::workbench::WorkbenchAction::Catalogue(
                    "dns.flush",
                ));
            }
            Mode::Clean | Mode::Analyze | Mode::Status => {}
        }
    }

    pub fn open_surface(&mut self, surface: Surface) {
        self.surface = surface;
        self.menu_open = false;
    }

    pub fn toggle_menu(&mut self) {
        self.menu_open = !self.menu_open;
        if self.menu_open {
            self.menu_index = 0;
        }
    }

    pub fn open_menu_item(&mut self, index: usize) {
        let Some(surface) = MENU.get(index).copied() else {
            return;
        };
        self.menu_index = index;
        self.open_surface(surface);
    }

    pub fn begin_clean_screen(&mut self) {
        if self.cover.is_none() {
            self.cover = Some(CleanScreen {
                mode: self.mode,
                surface: self.surface,
            });
        }
    }

    pub fn screen_covered(&self) -> bool {
        self.cover.is_some()
    }

    /// Clean Screen covers the view. It is not an input lock.
    pub fn input_locked(&self) -> bool {
        false
    }

    pub fn apply_key(&mut self, key: NavKey) {
        if let Some(cover) = self.cover {
            if key == NavKey::Escape {
                self.mode = cover.mode;
                self.surface = cover.surface;
                self.menu_open = false;
                self.cover = None;
            }
            return;
        }
        match key {
            NavKey::Escape => {
                if self.menu_open {
                    self.menu_open = false;
                } else if self.surface == Surface::Diagnostics {
                    self.surface = Surface::Settings;
                } else {
                    self.surface = Surface::Mode;
                }
            }
            NavKey::Enter => {
                if self.menu_open {
                    self.open_menu_item(self.menu_index);
                }
            }
            NavKey::Up | NavKey::Down if self.menu_open => {
                let delta = if key == NavKey::Down { 1 } else { -1 };
                self.menu_index = move_index(self.menu_index, delta, MENU.len());
            }
            NavKey::Left | NavKey::Up => {
                if !self.menu_open && self.surface == Surface::Mode {
                    self.mode = self.mode.move_by(-1);
                }
            }
            NavKey::Right | NavKey::Down => {
                if !self.menu_open && self.surface == Surface::Mode {
                    self.mode = self.mode.move_by(1);
                }
            }
            NavKey::RowDown | NavKey::RowUp | NavKey::RowFirst | NavKey::RowLast => {
                if self.surface == Surface::Mode && !self.menu_open {
                    self.move_row(key);
                }
            }
        }
    }

    fn move_row(&mut self, key: NavKey) {
        let memory = &mut self.memories[self.mode.index()];
        let Some(last) = memory.window_ids().len().checked_sub(1) else {
            return;
        };
        let index = match key {
            NavKey::RowFirst => 0,
            NavKey::RowLast => last,
            NavKey::RowDown => memory.cursor.map_or(memory.row_window_start, |i| i + 1),
            NavKey::RowUp => memory.cursor.map_or(last, |i| i.saturating_sub(1)),
            _ => return,
        };
        memory.reveal(index);
        memory.selection = memory.cursor_id().map(str::to_owned);
    }

    pub fn set_scan_roots(&mut self, roots: Vec<String>) {
        self.scan_roots = roots;
        self.scan_roots_changed();
    }

    fn scan_roots_changed(&mut self) {
        self.clear_row_selection(Mode::Clean);
        self.memories[Mode::Clean.index()].review = Review::StaleScanRoots;
    }

    pub fn set_protections(&mut self, paths: Vec<String>) {
        self.protections = paths;
        self.clear_row_selection(Mode::Clean);
        self.memories[Mode::Clean.index()].review = Review::StaleProtection;
    }

    /// Replaces the protection list without marking the review stale.
    ///
    /// The in-app protection toggle re-derives the read-only rows from this
    /// list directly, so no rescan is needed for that edit.
    pub fn replace_protections(&mut self, paths: Vec<String>) {
        self.protections = paths;
    }

    pub(crate) fn clear_clean_review_stale(&mut self) {
        self.memories[Mode::Clean.index()].review = Review::Valid;
    }

    pub fn begin_operation(&mut self, class: OperationClass) -> u64 {
        // A live mutating operation is single-flight. Do not replace or cancel it.
        if let Some(operation) = &self.operation
            && operation.class == OperationClass::Mutating
        {
            return operation.id;
        }
        self.next_operation += 1;
        let id = self.next_operation;
        self.operation = Some(LiveOperation {
            id,
            class,
            mode: self.mode,
            canceled: false,
        });
        self.activity = Activity::Busy;
        id
    }

    pub fn cancel(&mut self, id: u64) -> bool {
        let Some(operation) = &mut self.operation else {
            return false;
        };
        if operation.id != id || operation.class != OperationClass::ReadOnly {
            return false;
        }
        operation.canceled = true;
        true
    }

    pub fn request_close(&mut self) -> CloseAction {
        let Some(operation) = &mut self.operation else {
            return CloseAction::Quit;
        };
        if operation.class == OperationClass::ReadOnly {
            operation.canceled = true;
            CloseAction::CancelAndJoin { id: operation.id }
        } else {
            CloseAction::WaitOnly { id: operation.id }
        }
    }

    pub fn settle(&mut self, id: u64) -> bool {
        match &self.operation {
            Some(operation) if operation.id == id && operation.canceled => {
                self.operation = None;
                self.activity = Activity::Idle;
                true
            }
            _ => false,
        }
    }

    /// Returns the live operation id, if any.
    pub fn operation_id(&self) -> Option<u64> {
        self.operation.as_ref().map(|operation| operation.id)
    }

    /// Clears one terminal operation regardless of its cancel flag. A worker
    /// result that already reached the shell owns this transition.
    pub fn finish_operation(&mut self, id: u64) -> bool {
        match &self.operation {
            Some(operation) if operation.id == id => {
                self.operation = None;
                self.activity = Activity::Idle;
                true
            }
            _ => false,
        }
    }

    /// Evict whole operations, never individual rows from a batch receipt.
    fn push_history(&mut self, receipt: Vec<String>) {
        const HISTORY_CAP: usize = 20;
        if self.history.len() == HISTORY_CAP {
            self.history.remove(0);
        }
        self.history.push(receipt);
    }

    pub(crate) fn reject_result(&mut self) {
        self.rejected_results += 1;
    }

    pub fn apply_completion(&mut self, id: u64, report: impl Into<String>) -> bool {
        let Some(operation) = &self.operation else {
            self.rejected_results += 1;
            return false;
        };
        if operation.id != id || operation.canceled {
            self.rejected_results += 1;
            return false;
        }
        let mode = operation.mode;
        let memory = &mut self.memories[mode.index()];
        memory.report = Some(report.into());
        memory.review = Review::Valid;
        self.operation = None;
        self.activity = Activity::Idle;
        true
    }

    pub fn drain_mailbox(&mut self, mailbox: &SharedMailbox) -> Poll {
        let batch = mailbox.take_batch(32);
        for event in &batch {
            self.apply_mail(event);
        }
        Poll {
            applied: batch.len(),
            decorative_frame: self.decorative_deadline().is_some(),
        }
    }

    /// Applies one mailbox event. Clean worker events are owned by the session,
    /// which pairs the workbench projection with these shell transitions.
    pub(crate) fn apply_mail(&mut self, event: &MailEvent) {
        match event {
            MailEvent::Lifecycle { .. } => self.lifecycle_applied += 1,
            MailEvent::Completion { id, report } => {
                let _ = self.apply_completion(*id, report.clone());
            }
            MailEvent::CleanScan { .. }
            | MailEvent::CleanExecute { .. }
            | MailEvent::CleanAiScan { .. }
            | MailEvent::CleanAiPreview { .. }
            | MailEvent::CleanAiExecute { .. }
            | MailEvent::CleanAiRecovery { .. }
            | MailEvent::CleanAiRestore { .. } => {}
        }
    }

    pub fn set_presence(&mut self, presence: Presence) {
        self.presence = presence;
    }

    pub fn set_motion(&mut self, motion: DesktopMotion) {
        self.motion = motion;
    }

    /// C10 paints stills only. No presence or activity schedules a repeating frame.
    pub fn decorative_deadline(&self) -> Option<std::time::Duration> {
        match (self.presence, self.activity, self.motion) {
            (Presence::Minimized | Presence::Hidden, _, _) => None,
            (_, Activity::Idle, _) => None,
            (_, _, DesktopMotion::Reduced) => None,
            (Presence::Visible, Activity::Busy, DesktopMotion::System) => None,
        }
    }

    pub fn request_decorative_frame(&mut self) -> bool {
        self.decorative_rejections += 1;
        false
    }

    pub fn decorative_frames_scheduled(&self) -> u32 {
        0
    }

    pub fn decorative_rejections(&self) -> u32 {
        self.decorative_rejections
    }
}

/// Inputs to the active Clean scan progress motion gate.
///
/// Separate from [`ShellState::decorative_deadline`], which remains permanently
/// disabled across all pages and states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanMotionInput {
    pub scanning: bool,
    pub clean_page_visible: bool,
    pub window_visible: bool,
    pub window_minimized: bool,
    pub window_active: bool,
    pub high_contrast: bool,
    pub motion: DesktopMotion,
    pub system_animation_enabled: bool,
}

/// Returns `true` only when active Clean scan progress motion may request
/// animation frames. Any single false condition stops frame scheduling and
/// falls back to static progress feedback while live preview keeps updating.
#[must_use]
pub fn active_scan_motion_allowed(input: ScanMotionInput) -> bool {
    input.scanning
        && input.clean_page_visible
        && input.window_visible
        && !input.window_minimized
        && input.window_active
        && !input.high_contrast
        && input.motion == DesktopMotion::System
        && input.system_animation_enabled
}

impl Default for ShellState {
    fn default() -> Self {
        Self::new()
    }
}

/// Classifies one worker error into the shared AI failure shape.
///
/// A stable `AiError` survives the helper boundary unchanged; anything else
/// becomes an honest failed diagnostic instead of being dropped.
fn ai_failure(error: anyhow::Error) -> AiError {
    let classified = error.downcast_ref::<AiError>().cloned();
    classified.unwrap_or_else(|| AiError {
        exit: AiExit::Failed,
        code: "ai_worker_failed",
        message: error.to_string(),
    })
}

fn move_index(index: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let next = index as isize + delta;
    next.clamp(0, len as isize - 1) as usize
}

/// Live Status sampling interval: 60 samples cover the last minute.
pub const STATUS_LIVE_INTERVAL_MS: u32 = 1_000;
/// Process rows per Status sample.
pub const STATUS_PROCESS_LIMIT: u32 = devsweep_core::status::DEFAULT_PROCESS_LIMIT;

/// A main notification also invalidates its observing popup. A tray-only
/// update must not present a hidden, unrelated or paused main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusRefresh {
    None,
    Main,
    Tray,
}

/// Why live sampling is not running although the panel wants it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusLiveFault {
    /// The sampler could not be spawned.
    StartFailed,
    /// The producer sent its terminal record.
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootNotice {
    Invalid,
    Reloaded,
    CheckFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowClose {
    Wait,
    Hide,
    Exit,
}

pub struct Session {
    shell: ShellState,
    workers: Workers,
    diagnostics_failure: Option<Fault>,
    overview_job: Option<u64>,
    overview_failure: Option<Fault>,
    failed_icons: Option<u64>,
    preview_generation: u64,
    host_execute_generation: Option<u64>,
    close_blocked: bool,
    #[cfg(all(windows, test))]
    pub(crate) activation_release: Option<std::sync::mpsc::Sender<&'static str>>,
    #[cfg(all(windows, test))]
    pub(crate) support_fixture: bool,
    #[cfg(all(windows, test))]
    pub(crate) review_fixture: bool,
    #[cfg(all(test, windows))]
    clean_receipt: Option<clean_receipt::Receipt>,
    files: Option<PreferenceFiles>,
    draft: Draft,
    saves: settings::Saves,
    desktop_blocked: bool,
    language_blocked: bool,
    scan_blocked: bool,
    committed_scan_roots: Vec<String>,
    root_check: Option<u64>,
    unavailable_roots: HashSet<String>,
    root_notice: Option<RootNotice>,
    protection_blocked: bool,
    pub(crate) diagnostics: Option<DoctorReport>,
    pub(crate) diagnostics_job: Option<u64>,
    pub(crate) diagnostics_copied: bool,
    notices: Vec<StoreName>,
    #[cfg(test)]
    analyze_board: Option<AnalyzeBoard>,
    analyze_window: Option<AnalyzeWindow>,
    #[cfg(test)]
    pub(crate) analyze_fixture: bool,
    recycle_dispatch: Option<analyze_recycle::Dispatch>,
    recycle_receipt: Option<String>,
    #[cfg(test)]
    recycle_executor: Option<analyze_recycle::TestExecutor>,
    #[cfg(all(test, windows))]
    pub(crate) recycle_pause: Option<analyze_recycle::TestPause>,
    status_panel: Option<StatusPanel>,
    status_lines: Vec<String>,
    workbench_review: WorkbenchReview,
    software_review: SoftwareReview,
    software_tabs: Vec<SoftwareTab>,
    #[cfg(test)]
    pub(crate) software_fixture: bool,
    software_sort_open: bool,
    hidden_updates: usize,
    host_review: HostReview,
    host_executor: Option<Arc<dyn ActionExecutor>>,
    host_job: Option<(u64, Arc<FlagCancelObserver>)>,
    host_running: Vec<HostIntent>,
    awake_snapshot: Option<host_review::AwakeSnapshot>,
    awake_error: Option<String>,
    awake_poll_job: Option<u64>,
    awake_poll_request: bool,
    awake_poll_started: bool,
    optimize_board: OptimizeBoard,
    optimize_batch: BatchState,
    pub(crate) update_observation: Option<devsweep_core::optimize::WindowsUpdateObservation>,
    pub(crate) reading_updates: bool,
    update_probe: fn() -> devsweep_core::optimize::WindowsUpdateObservation,
    analyze_roots: Vec<AnalyzeRootChoice>,
    analyze_notice: Option<String>,
    analyze_landing_prepared: bool,
    analyze_overview: Option<devsweep_core::analysis::AnalyzeOverviewV1>,
    status_phase: StatusPhase,
    status_snapshot: Option<Arc<StatusSnapshotV1>>,
    status_frozen: Option<Arc<StatusSnapshotV1>>,
    status_received: bool,
    status_query: String,
    status_sort: ProcessSort,
    status_pick: Option<crate::status_panel::ProcessPick>,
    #[cfg(test)]
    status_fixture: Option<status_replay::Replay>,
    status_live: Option<LiveControl>,
    status_receiver: Option<devsweep_core::status::StatusEventReceiver>,
    status_subscription_starts: u32,
    status_subscription_stops: u32,
    /// A live subscription is open. In the window it owns `status_live`;
    /// without host jobs (tests, `Session::unbacked`) it is bookkeeping only.
    status_subscribed: bool,
    /// Bumped on every open, so a poll loop from an earlier subscription ends.
    status_poll_generation: u64,
    status_poll_request: Option<u64>,
    status_live_fault: Option<StatusLiveFault>,
    clean: CleanWorkbench,
    clean_ai: CleanAiView,
    ai_preview_job: Option<u64>,
    #[cfg(test)]
    ai_trash: Option<Arc<dyn devsweep_core::execution::TrashRunner + Send + Sync>>,
    #[cfg(test)]
    pub(crate) ai_window: bool,
    clean_cancel: Option<Arc<FlagCancelObserver>>,
    /// Out-of-band scan progress. Progress never occupies the mailbox, so the
    /// only event a woken drain can observe is a terminal payload.
    clean_progress: Option<(u64, Arc<Mutex<CleanScanProgress>>)>,
    protection: protection::Protection,
    history_job: Option<u64>,
    /// When true (the running window), slow read-only work is queued as
    /// [`BackgroundJob`]s instead of running inline on the UI thread. Tests and
    /// `Session::unbacked` keep the synchronous behavior.
    background_jobs: bool,
    jobs: Vec<BackgroundJob>,
    job_generation: u64,
    software_read: Option<SoftwareRead>,
    software_icons: SoftwareIcons,
    software_icon_job: Option<u64>,
    software_related_job: Option<(u64, Arc<FlagCancelObserver>)>,
    status_job: Option<u64>,
    analyze_job: Option<(u64, PathBuf, Arc<FlagCancelObserver>)>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.status_close_subscription();
        #[cfg(test)]
        self.status_replay_report();
        self.finish_workers();
        // A pending status-query worker may still hold an executor Arc. Clear
        // and join explicitly instead of relying on the last Arc being dropped
        // before the native app exits.
        if let Some(executor) = &self.host_executor
            && let Err(error) = executor.shutdown()
        {
            eprintln!("keep-awake shutdown: {error}");
        }
    }
}

/// One slow operation run on a worker. Host dispatch holds an immutable
/// reviewed plan. Preference writes carry only explicit settings changes.
pub enum BackgroundJob {
    History {
        generation: u64,
    },
    Protect {
        generation: u64,
        change: protection::Change,
    },
    Save {
        generation: u64,
        request: Box<settings::Save>,
    },
    CleanRoots {
        generation: u64,
        roots: Vec<String>,
    },
    Doctor {
        generation: u64,
        language: PresentationLanguageTag,
    },
    OptimizeBatch(BatchJob),
    AwakeStatus {
        generation: u64,
        executor: Arc<dyn ActionExecutor>,
    },
    HostPreview {
        generation: u64,
        intents: Vec<HostIntent>,
        executor: Arc<dyn ActionExecutor>,
        cancel: Arc<FlagCancelObserver>,
    },
    HostExecute {
        generation: u64,
        prepared: Vec<host_review::Prepared>,
        progress: host_review::MsiWaitStatus,
        executor: Arc<dyn ActionExecutor>,
        cancel: Arc<FlagCancelObserver>,
    },
    SoftwareIcons {
        generation: u64,
        cache_generation: u64,
        requests: Vec<IconRequest>,
    },
    SoftwareRelated {
        generation: u64,
        inventory: Arc<devsweep_core::software::SoftwareInventoryV1>,
        id: String,
        cancel: Arc<FlagCancelObserver>,
    },
    SoftwareHost {
        generation: u64,
        segment: crate::workbench::SoftwareSegment,
        progress: std::sync::mpsc::Sender<crate::software_review::SoftwareHostLoad>,
    },
    StatusSnapshot {
        generation: u64,
    },
    AnalyzePreview(recycle::PreviewRequest),
    AnalyzeExecute(analyze_recycle::Execute),
    AnalyzeOverview {
        generation: u64,
    },
    AnalyzeScan {
        generation: u64,
        path: PathBuf,
        cancel: Arc<FlagCancelObserver>,
    },
}

/// The finished result of one [`BackgroundJob`].
pub enum JobResult {
    History {
        generation: u64,
        result: Result<history::Evidence, Fault>,
    },
    Protected {
        generation: u64,
        result: Result<Vec<String>, &'static str>,
    },
    Saved {
        generation: u64,
        result: Result<settings::Receipt, Fault>,
    },
    Clean(MailEvent),
    CleanValidation {
        generation: u64,
        preview: Option<crate::clean_workbench::CleanPreview>,
    },
    CleanRoots {
        generation: u64,
        result: Result<HashSet<String>, String>,
    },
    Doctor {
        generation: u64,
        report: Option<DoctorReport>,
    },
    OptimizeBatch {
        generation: u64,
        result: Result<BatchDelivery, BatchError>,
    },
    AwakeStatus {
        generation: u64,
        result: Result<Option<host_review::AwakeSnapshot>, String>,
    },
    HostPreview {
        generation: u64,
        result: Result<Vec<host_review::Prepared>, String>,
    },
    HostExecute {
        generation: u64,
        results: Vec<host_review::ActionResult>,
        awake: Result<Option<host_review::AwakeSnapshot>, String>,
    },
    SoftwareIcons {
        generation: u64,
        cache_generation: u64,
        results: Vec<crate::software_icons::IconResult>,
    },
    SoftwareRelated {
        generation: u64,
        id: String,
        result: Result<devsweep_core::software::SoftwareLeftoverPreviewV1, String>,
    },
    SoftwareHost {
        generation: u64,
        load: Option<crate::software_review::SoftwareHostLoad>,
    },
    StatusSnapshot {
        generation: u64,
        /// Boxed: a snapshot is far larger than the other results.
        result: Result<Box<StatusSnapshotV1>, String>,
    },
    AnalyzePreview(recycle::PreviewDelivery),
    AnalyzeExecute {
        generation: u64,
        result: Result<
            Box<devsweep_core::analysis::AnalyzeTrashStrictReportV1>,
            devsweep_core::analysis::AnalyzeSavedError,
        >,
    },
    AnalyzeOverview {
        generation: u64,
        report: devsweep_core::analysis::AnalyzeOverviewV1,
    },
    AnalyzeScan {
        generation: u64,
        result: Result<Box<AnalyzeWindow>, String>,
    },
}

impl BackgroundJob {
    #[cfg(test)]
    pub fn run(self) -> JobResult {
        self.run_with_cancel(&Arc::default())
    }

    fn run_with_cancel(self, flag: &Arc<FlagCancelObserver>) -> JobResult {
        match self {
            Self::History { generation } => JobResult::History {
                generation,
                result: history::Evidence::read(flag),
            },
            Self::Protect { generation, change } => JobResult::Protected {
                generation,
                result: change.write().map_err(|error| error.code()),
            },
            Self::Save {
                generation,
                request,
            } => JobResult::Saved {
                generation,
                result: Ok(request.write()),
            },
            Self::CleanRoots { generation, roots } => JobResult::CleanRoots {
                generation,
                result: Ok(roots
                    .into_iter()
                    .take_while(|_| !flag.is_cancel_requested())
                    .filter(|root| {
                        devsweep_core::scan_preferences::observe_saved_root(Path::new(root))
                            .readable
                            != Some(true)
                    })
                    .collect()),
            },
            Self::Doctor {
                generation,
                language,
            } => JobResult::Doctor {
                generation,
                report: Some(devsweep_core::doctor::diagnose(language)),
            },
            Self::OptimizeBatch(job) => job.run(),
            Self::AwakeStatus {
                generation,
                executor,
            } => JobResult::AwakeStatus {
                generation,
                result: executor.query_awake(),
            },
            Self::HostPreview {
                generation,
                intents,
                executor,
                cancel,
            } => JobResult::HostPreview {
                generation,
                result: host_review::run_previews(executor.as_ref(), intents, cancel.as_ref()),
            },
            Self::HostExecute {
                generation,
                prepared,
                executor,
                cancel,
                progress,
            } => JobResult::HostExecute {
                generation,
                results: host_review::run_actions(executor.clone(), prepared, &cancel, &progress),
                // A failed follow-up observation cannot erase dispatch receipts.
                awake: std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    executor.query_awake()
                }))
                .unwrap_or_else(|_| Err("worker_interrupted".into())),
            },
            Self::SoftwareIcons {
                generation,
                cache_generation,
                requests,
            } => JobResult::SoftwareIcons {
                generation,
                cache_generation,
                results: crate::software_icons::load_batch(
                    requests
                        .into_iter()
                        .take_while(|_| !flag.is_cancel_requested()),
                ),
            },
            Self::SoftwareRelated {
                generation,
                inventory,
                id,
                cancel,
            } => {
                let result = devsweep_core::software::discover_software_leftovers(
                    &inventory,
                    std::slice::from_ref(&id),
                    Some(&cancel),
                )
                .map_err(|error| error.code().to_string());
                JobResult::SoftwareRelated {
                    generation,
                    id,
                    result,
                }
            }
            Self::SoftwareHost {
                generation,
                segment,
                progress,
            } => JobResult::SoftwareHost {
                generation,
                load: crate::software_review::load_host(segment, flag, progress),
            },
            Self::StatusSnapshot { generation } => JobResult::StatusSnapshot {
                generation,
                result: devsweep_core::status::capture_snapshot(
                    STATUS_PROCESS_LIMIT,
                    Some(flag.as_ref()),
                )
                .map(Box::new)
                .map_err(|error| error.to_string()),
            },
            Self::AnalyzePreview(request) => JobResult::AnalyzePreview(request.run(flag)),
            Self::AnalyzeExecute(execute) => execute.run(),
            Self::AnalyzeOverview { generation } => JobResult::AnalyzeOverview {
                generation,
                report: devsweep_core::analysis::analyze_overview(),
            },
            Self::AnalyzeScan {
                generation,
                path,
                cancel,
            } => JobResult::AnalyzeScan {
                generation,
                result: AnalyzeWindow::scan_with_cancel(&path, Some(cancel.as_ref())).map(Box::new),
            },
        }
    }
}

impl Session {
    pub fn launch(files: PreferenceFiles) -> Self {
        let loaded = preferences::load_stores(&files);
        Self::from_loaded(Some(files), loaded)
    }

    pub fn unbacked() -> Self {
        Self::from_loaded(
            None,
            preferences::LoadedStores {
                desktop: DesktopPreferences::default(),
                desktop_blocked: false,
                language: None,
                language_blocked: false,
                scan_roots: Vec::new(),
                scan_blocked: false,
                protections: Vec::new(),
                protection_blocked: false,
            },
        )
    }

    fn from_loaded(files: Option<PreferenceFiles>, loaded: preferences::LoadedStores) -> Self {
        let optimize_batch = BatchState::new(files.is_some());
        let host_executor = files
            .as_ref()
            .map(|_| Arc::new(host_review::CoreExecutor::default()) as Arc<dyn ActionExecutor>);
        let locale = match loaded.language {
            Some(LanguageTag::ZhCn) => Locale::ZhCn,
            Some(LanguageTag::En) | None => Locale::En,
        };
        let mut shell = ShellState::from_preferences(loaded.desktop.clone(), locale);
        shell.scan_roots = loaded.scan_roots.clone();
        shell.protections = loaded.protections;
        let mut clean = CleanWorkbench::new();
        clean.set_protected_paths(shell.protections.clone());
        let mut notices = Vec::new();
        if loaded.desktop_blocked {
            notices.push(StoreName::Desktop);
        }
        if loaded.language_blocked {
            notices.push(StoreName::Language);
        }
        if loaded.scan_blocked {
            notices.push(StoreName::ScanRoots);
        }
        if loaded.protection_blocked {
            notices.push(StoreName::Protections);
        }
        Self {
            shell,
            workers: Workers::default(),
            saves: settings::Saves::default(),
            diagnostics_failure: None,
            overview_job: None,
            overview_failure: None,
            failed_icons: None,
            preview_generation: 0,
            host_execute_generation: None,
            close_blocked: false,
            #[cfg(all(windows, test))]
            activation_release: None,
            #[cfg(all(windows, test))]
            support_fixture: false,
            #[cfg(all(windows, test))]
            review_fixture: false,
            #[cfg(all(test, windows))]
            clean_receipt: None,
            files,
            draft: Draft {
                close_to_tray: !loaded.desktop.close_behavior.is_exit(),
                theme: loaded.desktop.theme,
                font: loaded.desktop.font.clone(),
                text_scale_percent: loaded.desktop.text_scale_percent,
                motion: loaded.desktop.motion,
                language: loaded.language,
                committed_language: loaded.language,
                committed: loaded.desktop,
            },
            desktop_blocked: loaded.desktop_blocked,
            language_blocked: loaded.language_blocked,
            scan_blocked: loaded.scan_blocked,
            committed_scan_roots: loaded.scan_roots,
            root_check: None,
            unavailable_roots: HashSet::new(),
            root_notice: None,
            protection_blocked: loaded.protection_blocked,
            notices,
            #[cfg(test)]
            analyze_board: None,
            analyze_window: None,
            #[cfg(test)]
            analyze_fixture: false,
            recycle_dispatch: None,
            recycle_receipt: None,
            #[cfg(test)]
            recycle_executor: None,
            #[cfg(all(test, windows))]
            recycle_pause: None,
            status_panel: None,
            status_lines: Vec::new(),
            workbench_review: WorkbenchReview::new(),
            software_review: SoftwareReview::new(),
            software_tabs: Vec::new(),
            #[cfg(test)]
            software_fixture: false,
            software_sort_open: false,
            hidden_updates: 0,
            host_review: HostReview::default(),
            host_executor,
            host_job: None,
            host_running: Vec::new(),
            awake_snapshot: None,
            awake_error: None,
            awake_poll_job: None,
            awake_poll_request: false,
            awake_poll_started: false,
            optimize_board: OptimizeBoard::new(),
            optimize_batch,
            update_observation: None,
            reading_updates: false,
            update_probe: devsweep_core::optimize::observe_windows_updates,
            analyze_roots: Vec::new(),
            analyze_notice: None,
            analyze_landing_prepared: false,
            analyze_overview: None,
            status_phase: StatusPhase::Landing,
            status_snapshot: None,
            status_frozen: None,
            status_received: false,
            status_query: String::new(),
            status_sort: ProcessSort::Name,
            status_pick: None,
            #[cfg(test)]
            status_fixture: None,
            status_live: None,
            status_receiver: None,
            status_subscription_starts: 0,
            status_subscription_stops: 0,
            status_subscribed: false,
            status_poll_generation: 0,
            status_poll_request: None,
            status_live_fault: None,
            clean,
            clean_ai: CleanAiView::new(),
            ai_preview_job: None,
            #[cfg(test)]
            ai_trash: None,
            #[cfg(test)]
            ai_window: false,
            clean_cancel: None,
            clean_progress: None,
            protection: protection::Protection::default(),
            history_job: None,
            diagnostics: None,
            diagnostics_job: None,
            diagnostics_copied: false,
            background_jobs: false,
            jobs: Vec::new(),
            job_generation: 0,
            software_read: None,
            software_icons: SoftwareIcons::default(),
            software_icon_job: None,
            software_related_job: None,
            status_job: None,
            analyze_job: None,
        }
    }

    /// The window opts in: slow read-only work becomes background jobs.
    pub fn enable_background_jobs(&mut self) {
        self.background_jobs = true;
        self.check_scan_roots();
    }

    /// Only annotate the visible list. A stale probe can neither replace a
    /// folder nor shrink the set the user requested.
    fn check_scan_roots(&mut self) {
        self.root_check = None;
        #[cfg(all(windows, test))]
        if self.support_fixture {
            return;
        }
        if self.isolated_clean_scene() {
            return;
        }
        self.unavailable_roots.clear();
        if !self.background_jobs || self.files.is_none() || self.shell.scan_roots().is_empty() {
            return;
        }
        let generation = self.next_generation();
        self.root_check = Some(generation);
        self.jobs.push(BackgroundJob::CleanRoots {
            generation,
            roots: self.shell.scan_roots().to_vec(),
        });
    }

    pub fn root_unavailable(&self, root: &str) -> bool {
        self.unavailable_roots.contains(root)
    }

    pub fn root_notice(&self) -> Option<RootNotice> {
        self.root_notice
    }

    /// Drains queued jobs for the window to run off the UI thread.
    pub fn take_jobs(&mut self) -> Vec<BackgroundJob> {
        std::mem::take(&mut self.jobs)
    }

    fn next_generation(&mut self) -> u64 {
        self.job_generation = self.job_generation.wrapping_add(1);
        self.job_generation
    }

    /// True while any background job is outstanding.
    pub fn background_busy(&self) -> bool {
        self.host_action_busy()
            || self.optimize_batch.previewing()
            || self.overview_job.is_some()
            || self.diagnostics_job.is_some()
            || self.history_job.is_some()
            || self.saves.generation().is_some()
            || self.protection_pending()
            || self.software_related_job.is_some()
            || self.software_reads().next().is_some()
            || self.status_job.is_some()
            || self.analyze_job.is_some()
            || self.analyze_pending_preview().is_some()
            || self.analyze_moving()
    }

    /// True while a Status snapshot is being sampled off the UI thread.
    pub fn status_sampling(&self) -> bool {
        self.status_job.is_some()
    }

    /// The folder an Analyze walk is reading, while it runs.
    pub fn analyze_scanning(&self) -> Option<&Path> {
        self.analyze_job.as_ref().map(|(_, path, _)| path.as_path())
    }

    /// Requests cooperative cancellation of the running Analyze walk.
    pub fn analyze_cancel_scan(&mut self) -> bool {
        let Some((_, _, cancel)) = self.analyze_job.take() else {
            return false;
        };
        cancel.request_cancel();
        self.analyze_notice = Some(workers::Fault::Canceled.code().into());
        true
    }

    /// Applies one finished job. Results whose generation no longer matches
    /// the outstanding request (superseded or canceled) are dropped.
    pub fn apply_job(&mut self, result: JobResult) -> bool {
        match result {
            JobResult::Protected { generation, result } => {
                self.finish_protection(generation, result)
            }
            JobResult::History { generation, result } => self.finish_history(generation, result),
            JobResult::Saved { generation, result } => self.finish_save(generation, result),
            JobResult::Clean(event) => self.apply_clean_mail(event),
            JobResult::CleanValidation {
                generation,
                preview,
            } => {
                let accepted = self.clean.finish_validation(generation, preview);
                if accepted && self.clean.preview_matches_current() && !self.clean_ai.open() {
                    self.clean_show_selected(true);
                }
                accepted
            }
            JobResult::CleanRoots { generation, result } => {
                if self.root_check != Some(generation) {
                    return false;
                }
                self.root_check = None;
                match result {
                    Ok(unavailable) => self.unavailable_roots = unavailable,
                    Err(_) => self.root_notice = Some(RootNotice::CheckFailed),
                }
                true
            }
            JobResult::Doctor { generation, report } => {
                if self.diagnostics_job != Some(generation) {
                    return false;
                }
                self.diagnostics_job = None;
                if self.shell.surface() != Surface::Diagnostics {
                    // The shell still needs to clear its busy indicator after Back.
                    self.diagnostics_failure = None;
                    return true;
                }
                if report.is_none() && self.diagnostics_failure.is_none() {
                    self.diagnostics_failure = Some(workers::Fault::Interrupted);
                }
                self.diagnostics = report;
                true
            }
            JobResult::OptimizeBatch { generation, result } => self.apply_batch(generation, result),
            JobResult::AwakeStatus { generation, result } => {
                if self.awake_poll_job != Some(generation) {
                    return false;
                }
                self.awake_poll_job = None;
                self.apply_awake_status(result);
                true
            }
            JobResult::HostPreview { generation, result } => {
                if self.host_job.as_ref().map(|job| job.0) != Some(generation) {
                    return false;
                }
                self.host_job = None;
                self.host_running.clear();
                self.host_review.apply_preview(generation, result)
            }
            JobResult::HostExecute {
                generation,
                results,
                awake,
            } => {
                if self.host_job.as_ref().map(|job| job.0) != Some(generation) {
                    return false;
                }
                self.host_job = None;
                self.host_execute_generation = None;
                self.host_running.clear();
                if results
                    .iter()
                    .any(|result| matches!(result.intent, HostIntent::KeepAwake { .. }))
                {
                    let failure = results
                        .iter()
                        .find(|result| {
                            matches!(result.intent, HostIntent::KeepAwake { .. })
                                && !matches!(
                                    result.code.as_str(),
                                    "active" | "stopped" | "expired" | "canceled"
                                )
                        })
                        .map(|result| result.code.clone());
                    self.apply_awake_status(failure.map_or(awake, Err));
                    self.awake_poll_request = self.awake_monitoring();
                }
                let locale = self.locale();
                if self.host_review.generation != generation {
                    let receipt = results
                        .into_iter()
                        .map(|result| {
                            format!(
                                "#{generation} {}: {}",
                                result.intent.label(locale),
                                host_review::result_label(locale, &result.code)
                            )
                        })
                        .collect();
                    self.shell.push_history(receipt);
                    return false;
                }
                for result in &results {
                    self.software_review.apply_host_action(result, locale);
                }
                self.host_review.apply_results(generation, results)
            }
            JobResult::SoftwareIcons {
                generation,
                cache_generation,
                results,
            } => {
                if self.software_icon_job != Some(generation) {
                    return false;
                }
                self.software_icon_job = None;
                if cache_generation != self.software_icons.generation() {
                    return false;
                }
                // A submitted batch always contains requests. Even an unreadable
                // icon has its own negative cache entry; no entries is a fault.
                if results.is_empty() {
                    self.failed_icons = Some(cache_generation);
                    return true;
                }
                self.software_icons.apply(cache_generation, results)
            }
            JobResult::SoftwareRelated {
                generation,
                id,
                result,
            } => {
                if self.software_related_job.as_ref().map(|job| job.0) != Some(generation) {
                    return false;
                }
                self.software_related_job = None;
                if self.shell.selection(Mode::Software) != Some(id.as_str()) {
                    return false;
                }
                self.software_review.apply_related(&id, result)
            }
            JobResult::SoftwareHost { generation, load } => self.complete_software_read(
                generation,
                load.ok_or_else(|| {
                    crate::copy::pick(
                        self.locale(),
                        "Could not load software. Refresh to try again.",
                        "未能读取软件列表，请刷新重试。",
                    )
                }),
            ),
            JobResult::StatusSnapshot { generation, result } => {
                if self.status_job != Some(generation) {
                    return false;
                }
                self.status_job = None;
                self.apply_status_capture(result.map(|snapshot| *snapshot));
                true
            }
            JobResult::AnalyzeExecute { generation, result } => {
                self.finish_recycle(generation, result)
            }
            JobResult::AnalyzePreview(delivery) => self
                .analyze_window
                .as_mut()
                .is_some_and(|window| window.finish_preview(delivery)),
            JobResult::AnalyzeOverview { generation, report } => {
                if self.overview_job != Some(generation) {
                    return false;
                }
                self.overview_job = None;
                self.analyze_overview = Some(report);
                true
            }
            JobResult::AnalyzeScan { generation, result } => {
                if self.analyze_job.as_ref().map(|job| job.0) != Some(generation) {
                    return false;
                }
                self.analyze_job = None;
                self.install_analyze_result(result.map(|window| *window));
                true
            }
        }
    }

    pub fn shell(&self) -> &ShellState {
        &self.shell
    }

    pub fn locale(&self) -> Locale {
        self.shell.locale
    }

    pub fn theme(&self) -> DesktopTheme {
        self.draft.theme
    }

    pub fn font(&self) -> &DesktopFont {
        &self.draft.font
    }

    /// Preview a validated font; only explicit Save writes the preference.
    pub fn set_font(&mut self, font: DesktopFont) -> Result<(), StoreError> {
        let validated = self
            .draft
            .committed
            .clone()
            .patched(DesktopPatch::Font { value: font })?;
        self.draft.font = validated.font;
        Ok(())
    }

    pub fn text_scale(&self) -> u8 {
        self.draft.text_scale_percent
    }

    pub fn motion(&self) -> DesktopMotion {
        self.draft.motion
    }

    pub fn set_motion(&mut self, motion: DesktopMotion) {
        self.draft.motion = motion;
        self.shell.set_motion(motion);
    }

    pub fn notices(&self) -> &[StoreName] {
        &self.notices
    }

    pub fn workbench_notice(&self) -> Option<&WorkbenchNotice> {
        self.shell.workbench_notice()
    }

    pub fn set_workbench_notice(&mut self, notice: Option<WorkbenchNotice>) {
        self.shell.set_workbench_notice(notice);
    }

    /// The Clean outcome notice is owned by the workbench state machine. It is
    /// the single source for the rendered outcome line.
    pub fn clean_outcome(&self) -> Option<CleanOutcomeNotice> {
        self.clean.notice()
    }

    /// Replaces the workbench outcome notice without touching the rows or the
    /// selection. The workbench still derives its own notices from scan and
    /// execution results.
    pub fn set_clean_outcome(&mut self, notice: Option<CleanOutcomeNotice>) {
        self.clean.set_notice(notice);
    }

    #[cfg(test)]
    pub fn set_analyze_board(&mut self, board: Option<AnalyzeBoard>) {
        self.analyze_board = board;
    }

    pub fn analyze_board(&self) -> Option<&AnalyzeBoard> {
        #[cfg(test)]
        if self.analyze_window.is_none() {
            return self.analyze_board.as_ref();
        }
        self.analyze_window.as_ref().map(AnalyzeWindow::board)
    }

    pub fn analyze_face_line(&self) -> Option<String> {
        self.analyze_board()
            .and_then(AnalyzeBoard::selected_face_line)
    }

    pub fn set_status_panel(&mut self, panel: Option<StatusPanel>) {
        self.status_panel = panel;
    }

    pub fn status_sensor_line(&self) -> Option<String> {
        self.status_panel
            .as_ref()
            .and_then(|panel| panel.sensor_line().map(str::to_string))
    }

    pub fn status_pid_line(&self) -> Option<String> {
        self.status_panel
            .as_ref()
            .and_then(StatusPanel::displayed_pid_line)
    }

    fn navigation_isolated(&self) -> bool {
        #[cfg(test)]
        if self.ai_window || self.analyze_fixture {
            return true;
        }
        self.isolated_clean_scene()
    }

    pub fn apply_key(&mut self, key: NavKey) {
        #[cfg(all(windows, test))]
        if self.support_fixture {
            let before = self.shell.surface();
            self.shell.apply_key(key);
            if self.shell.surface() == Surface::Mode {
                self.shell.open_surface(Surface::Settings);
            }
            self.note_history_opened(before);
            return;
        }
        #[cfg(test)]
        if self.analyze_fixture
            && !matches!(
                key,
                NavKey::RowDown
                    | NavKey::RowUp
                    | NavKey::RowFirst
                    | NavKey::RowLast
                    | NavKey::Enter
            )
        {
            return;
        }
        #[cfg(all(windows, test))]
        if self.review_fixture
            && matches!(
                key,
                NavKey::Left | NavKey::Right | NavKey::Up | NavKey::Down
            )
        {
            return;
        }
        #[cfg(test)]
        if self.software_fixture
            && matches!(
                key,
                NavKey::Left | NavKey::Right | NavKey::Up | NavKey::Down
            )
        {
            return;
        }
        if self.navigation_isolated()
            && (self.shell.menu_open()
                || matches!(
                    key,
                    NavKey::Left | NavKey::Right | NavKey::Up | NavKey::Down
                ))
        {
            return;
        }
        if self.shell.screen_covered() {
            self.shell.apply_key(key);
            return;
        }
        if key == NavKey::Escape && self.software_sort_open() {
            self.software_sort_open = false;
            return;
        }
        // Escape from Settings returns to the workbench that opened it.
        // Only Escape on the Clean workbench can cancel its worker or close AI.
        if key == NavKey::Escape
            && self.shell.surface() == Surface::Mode
            && self.shell.mode() == Mode::Clean
            && !self.shell.menu_open()
            && (self.clean_request_cancel() || self.clean_back())
        {
            return;
        }
        if key == NavKey::Escape
            && self.shell.surface() == Surface::Mode
            && !self.shell.menu_open()
            && self.close_nested_review()
        {
            return;
        }
        let before = self.shell.surface();
        let mode_before = self.shell.mode();
        if !self.shell.menu_open() && self.shell.surface() == Surface::Mode {
            if mode_before == Mode::Optimize
                && self.batch().showing_review()
                && matches!(
                    key,
                    NavKey::Enter
                        | NavKey::RowDown
                        | NavKey::RowUp
                        | NavKey::RowFirst
                        | NavKey::RowLast
                )
            {
                // The catalogue is not mounted while the evidence reader is open.
                return;
            }
            if key == NavKey::Enter {
                // A focused control handles its own click. Once Confirm disappears,
                // a second Enter must not select a row and cancel the running review.
                let software_running =
                    mode_before == Mode::Software && self.host_review.phase == HostPhase::Running;
                if software_running
                    || (mode_before != Mode::Analyze && self.confirmation().is_some())
                {
                    return;
                }
                if self.activate_mode_enter() {
                    return;
                }
            }
            if matches!(
                key,
                NavKey::RowDown | NavKey::RowUp | NavKey::RowFirst | NavKey::RowLast
            ) && !self.shell.visible_row_ids(mode_before).is_empty()
            {
                self.shell.move_row(key);
                if matches!(mode_before, Mode::Software | Mode::Optimize | Mode::Analyze) {
                    self.host_cancel();
                }
                if mode_before == Mode::Software {
                    self.software_close_related();
                    self.software_review.cancel_review(self.locale());
                }
                if mode_before == Mode::Analyze {
                    self.sync_analyze_focus();
                }
                return;
            }
        }
        self.shell.apply_key(key);
        if self.shell.mode() != mode_before || self.shell.surface() != before {
            match mode_before {
                Mode::Analyze => self.retire_analyze_review(),
                Mode::Clean => self.retire_ai_preview(),
                _ => {}
            }
        }
        if mode_before == Mode::Optimize
            && (self.shell.mode() != mode_before
                || self.shell.surface() != before
                || self.shell.menu_open())
        {
            self.leave_batch();
        }
        if self.shell.mode() != mode_before {
            self.host_cancel();
            self.ensure_workbench_rows();
        }
        self.note_history_opened(before);
    }

    fn activate_mode_enter(&mut self) -> bool {
        match self.shell.mode() {
            Mode::Clean => {
                if self.clean_ai.open() {
                    self.clean_ai_enter()
                } else {
                    self.clean_enter()
                }
            }
            Mode::Software | Mode::Optimize => {
                self.workbench_enter();
                true
            }
            Mode::Analyze => {
                self.analyze_enter();
                true
            }
            Mode::Status => {
                self.status_enter();
                true
            }
        }
    }

    fn workbench_enter(&mut self) {
        self.ensure_workbench_rows();
        let mode = self.shell.mode();
        let id = self
            .shell
            .focused_row(mode)
            .or_else(|| {
                self.shell.selection(mode).filter(|id| {
                    mode == Mode::Software || crate::optimize_board::group_from_id(id).is_some()
                })
            })
            .map(str::to_string)
            .or_else(|| self.shell.visible_row_ids(mode).first().cloned());
        let Some(id) = id else {
            return;
        };
        if self.shell.selection(mode) != Some(&id) {
            self.select_mode_row(mode, id.clone());
        }
        let locale = self.locale();
        if mode == Mode::Software {
            self.software_enter(&id, locale);
            return;
        }
        if mode == Mode::Optimize {
            if self.activate_maintenance(&id) {
                return;
            }
            if let Some(group) = crate::optimize_board::group_from_id(&id) {
                self.optimize_board.open_group(group);
                self.sync_optimize_rows();
                return;
            }
            if !crate::optimize_board::schedule_allowed(&id) {
                self.optimize_board.note_failed(&id);
            }
        }
        self.workbench_review.activate(&id, locale);
        if let Some(reason) = self.workbench_review.precheck() {
            self.optimize_board.note_admin_wait(&id);
            if let Some(notice) = WorkbenchNotice::from_precheck_reason(reason) {
                self.shell.set_workbench_notice(Some(notice));
            }
        } else if !crate::optimize_board::schedule_allowed(&id) {
            self.optimize_board.note_failed(&id);
        }
    }

    fn software_enter(&mut self, id: &str, locale: Locale) {
        if self.isolated_clean_scene() {
            return;
        }
        if id == "leftovers" {
            self.cancel_uninstall_review();
            self.workbench_review.activate(id, locale);
            return;
        }
        if self.software_review.is_open() {
            if !self
                .shell
                .visible_row_ids(Mode::Software)
                .iter()
                .any(|row| row == id)
            {
                return;
            }
            if self.software_review.segment() == Some(crate::workbench::SoftwareSegment::Updates)
                && matches!(
                    self.software_review.host_intent(id),
                    Ok(Some(HostIntent::Update { .. }))
                )
            {
                self.toggle_software_update(id);
                return;
            }
            let host_uninstall = self.software_review.segment()
                == Some(crate::workbench::SoftwareSegment::Uninstall)
                && self.software_review.host_backed();
            if host_uninstall
                || matches!(
                    self.software_review.segment(),
                    Some(
                        crate::workbench::SoftwareSegment::Startup
                            | crate::workbench::SoftwareSegment::Updates
                    )
                )
            {
                if self.host_job.is_none() {
                    match self.software_review.host_intent(id) {
                        Ok(Some(intent)) => {
                            self.host_preview(vec![intent]);
                        }
                        Ok(None) if host_uninstall => {
                            // Keep the existing read-only preview for other inventory sources.
                            if self.software_review.pending_id() != Some(id) {
                                self.software_review.activate(id, locale, None);
                                self.sync_software_rows();
                            }
                        }
                        Err(error) => {
                            self.host_review.invalidate();
                            self.host_review.phase = HostPhase::Finished;
                            self.host_review.error = Some(error);
                        }
                        _ => {}
                    }
                }
                return;
            }
            self.software_review.activate(id, locale, None);
            self.sync_software_rows();
            return;
        }
        let segment = match id {
            "uninstall" => Some(crate::workbench::SoftwareSegment::Uninstall),
            "updates" => Some(crate::workbench::SoftwareSegment::Updates),
            "startup" => Some(crate::workbench::SoftwareSegment::Startup),
            _ => None,
        };
        if let Some(segment) = segment {
            if self.background_jobs && !SoftwareReview::has_fixture(segment) {
                self.queue_software_load(segment, locale);
                return;
            }
            self.software_review.open_segment(segment, locale);
            self.sync_software_rows();
            return;
        }
        self.workbench_review.activate(id, locale);
    }

    fn queue_software_load(&mut self, segment: crate::workbench::SoftwareSegment, locale: Locale) {
        self.software_close_related();
        if segment == crate::workbench::SoftwareSegment::Uninstall {
            self.software_icons.invalidate();
        }
        self.software_review.begin_host_load(segment, locale);
        self.sync_software_rows();
        let generation = self.next_generation();
        let (progress, updates) = std::sync::mpsc::channel();
        self.software_read = Some(SoftwareRead {
            generation,
            updates,
            terminal: None,
        });
        self.jobs.push(BackgroundJob::SoftwareHost {
            generation,
            segment,
            progress,
        });
    }

    fn close_nested_review(&mut self) -> bool {
        if self.host_review.phase != HostPhase::Idle {
            self.host_cancel();
            return true;
        }
        if self.shell.mode() == Mode::Analyze && self.analyze_cancel_scan() {
            return true;
        }
        if self.shell.mode() == Mode::Software {
            if self.software_review.related().is_some() {
                self.software_close_related();
                return true;
            }
            return self.software_review.cancel_review(self.locale());
        }
        if self.shell.mode() == Mode::Optimize && self.batch().showing_review() {
            self.dismiss_maintenance(self.batch_generation());
            return true;
        }
        if self.shell.mode() == Mode::Optimize && self.optimize_board.group().is_some() {
            self.optimize_board.close_group();
            self.sync_optimize_rows();
            return true;
        }
        if self.shell.mode() == Mode::Analyze && self.analyze_window.is_some() {
            self.analyze_window = None;
            self.shell.clear_row_selection(Mode::Analyze);
            self.shell
                .set_row_ids(Mode::Analyze, self.analyze_root_ids());
            return true;
        }
        false
    }

    fn software_reads(&self) -> impl Iterator<Item = &SoftwareRead> {
        self.software_read
            .iter()
            .chain(
                self.software_tabs
                    .iter()
                    .filter_map(|tab| tab.read.as_ref()),
            )
            .filter(|read| read.terminal.is_none())
    }

    fn complete_software_read(
        &mut self,
        generation: u64,
        result: Result<SoftwareHostLoad, &'static str>,
    ) -> bool {
        if self.software_read.as_ref().map(|read| read.generation) != Some(generation) {
            let Some(parked) = self
                .software_tabs
                .iter_mut()
                .filter_map(|tab| tab.read.as_mut())
                .find(|read| read.generation == generation && read.terminal.is_none())
            else {
                return false;
            };
            parked.terminal = Some(result);
            return true;
        }
        self.sync_software_progress();
        self.software_read = None;
        match result {
            Ok(load) => {
                let streamed = matches!(load, SoftwareHostLoad::InventoryFinished);
                self.software_review.apply_host_load(load, self.locale());
                self.finish_software_refresh(!streamed);
            }
            Err(message) => {
                self.software_review.host_load_failed(message);
                self.finish_software_refresh(false);
            }
        }
        true
    }

    fn sync_software_progress(&mut self) -> bool {
        let Some(read) = &self.software_read else {
            return false;
        };
        let locale = self.locale();
        let mut changed = false;
        let previous = self.software_review.item_count();
        while let Ok(SoftwareHostLoad::Inventory(result)) = read.updates.try_recv() {
            self.software_review.append_inventory(result, locale);
            changed = true;
        }
        if previous != self.software_review.item_count() {
            let memory = &mut self.shell.memories[Mode::Software.index()];
            // A refresh can have its anchor in a later source. Never choose
            // a similarly positioned row from the first provider instead.
            let waiting = memory.suspended_cursor.take_if(|(id, _)| {
                memory.cursor.is_none() && self.software_review.item(id).is_none()
            });
            self.sync_software_rows();
            if let Some(anchor) = waiting {
                let memory = &mut self.shell.memories[Mode::Software.index()];
                memory.cursor = None;
                memory.row_window_start = 0;
                memory.suspended_cursor = Some(anchor);
            }
        }
        changed
    }

    fn finish_software_refresh(&mut self, install: bool) {
        let memory = &mut self.shell.memories[Mode::Software.index()];
        let missing = |id: &str| self.software_review.item(id).is_none();
        let lost_selection = memory.selection.as_deref().is_some_and(missing);
        let lost_cursor = memory
            .cursor_id()
            .or_else(|| memory.suspended_cursor.as_ref().map(|(id, _)| id.as_str()))
            .is_some_and(missing);
        if lost_selection {
            memory.selection = None;
        }
        if install {
            self.sync_software_rows();
        }
        if lost_cursor {
            // Streamed rows are already installed. Only the terminal can rule
            // out a late match; clamp the old position without selecting it.
            let memory = &mut self.shell.memories[Mode::Software.index()];
            if let Some((_, index)) = memory.suspended_cursor.take() {
                memory.reveal(index);
            }
        }
        if lost_selection || lost_cursor {
            self.software_review.note_missing_identity();
        }
    }

    fn sync_software_rows(&mut self) {
        if self.software_review.is_open() {
            let ids = self.software_review.filtered_ids();
            // Only a projection change can hide a checked update. Checkbox
            // actions are restricted to visible IDs; renders need no rescan.
            let selected = self.software_review.selected_updates();
            self.hidden_updates =
                if selected.is_empty() || ids.len() == self.software_review.item_count() {
                    0
                } else {
                    let checked: std::collections::HashSet<_> = selected.iter().collect();
                    checked.len() - ids.iter().filter(|id| checked.contains(*id)).count()
                };
            if self
                .software_review
                .related()
                .is_some_and(|related| !ids.contains(&related.id))
            {
                self.software_close_related();
            }
            self.shell.set_row_ids(Mode::Software, ids);
        }
    }

    fn sync_optimize_rows(&mut self) {
        use devsweep_core::optimize::{MaintenanceActionClass, published_entries};
        let query = self.optimize_board.query().to_ascii_lowercase();
        let entries = published_entries()
            .iter()
            .filter(|entry| entry.id.contains(&query));
        // Keep page order identical to the two sections painted by the view.
        let ids = entries
            .clone()
            .filter(|entry| entry.action_class == MaintenanceActionClass::Execute)
            .chain(entries.filter(|entry| {
                self.optimize_batch.guidance_open
                    && matches!(
                        entry.action_class,
                        MaintenanceActionClass::Guidance | MaintenanceActionClass::SettingsHandoff
                    )
            }))
            .map(|entry| entry.id.to_string())
            .collect();
        self.shell.set_row_ids(Mode::Optimize, ids);
    }

    fn analyze_enter(&mut self) {
        // Landing never reads DEVSWEEP_ANALYZE_ROOT. A listed root or an
        // explicit folder pick is the only scan.
        if self.analyze_window.is_none() {
            let _ = self.open_selected_analyze_root();
            return;
        }
        let selected = self
            .shell
            .focused_row(Mode::Analyze)
            .or_else(|| {
                self.shell
                    .visible_row_ids(Mode::Analyze)
                    .first()
                    .map(String::as_str)
            })
            .and_then(|id| id.parse::<u32>().ok());
        if let Some(id) = selected
            && self.analyze_drill(id)
        {
            return;
        }
        let Some(window) = self.analyze_window.as_mut() else {
            return;
        };
        if window.comparison.is_some() {
            return;
        }
        if window.board().checked_count() == 0
            && let Some(id) = selected
        {
            window.select(id);
        }
        if self.confirmation().is_none() {
            self.analyze_preview_recycle();
        }
    }

    fn status_enter(&mut self) {
        // Enter cannot launch a competing one-shot probe while either
        // surface already owns live sampling.
        if self.status_subscribed {
            if self.status_paused() {
                self.status_frozen = self.status_snapshot.clone();
            }
            return;
        }
        #[cfg(test)]
        if let Some(replay) = &self.status_fixture {
            self.apply_status_capture(Ok(replay.sample.clone()));
            return;
        }
        if self.background_jobs {
            if self.status_job.is_none() {
                let generation = self.next_generation();
                self.status_lines.clear();
                self.status_job = Some(generation);
                self.jobs.push(BackgroundJob::StatusSnapshot { generation });
            }
            return;
        }
        let result = devsweep_core::status::capture_snapshot(STATUS_PROCESS_LIMIT, None)
            .map_err(|error| error.to_string());
        self.apply_status_capture(result);
    }

    fn apply_status_capture(&mut self, result: Result<StatusSnapshotV1, String>) {
        // Linux preview builds have no collectors. A snapshot JSON file stands
        // in so the Status layout can be reviewed; Windows builds never read it.
        #[cfg(feature = "linux-preview")]
        let result = std::env::var_os("DEVSWEEP_PREVIEW_STATUS_FILE")
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<StatusSnapshotV1>(&bytes).ok())
            .map_or(result, Ok);
        let mut panel = self.status_panel.take().unwrap_or_default();
        match result {
            Ok(snapshot) => {
                self.status_lines = crate::status_panel::snapshot_lines(&snapshot);
                if self
                    .status_lines
                    .iter()
                    .any(|line| line.contains("unavailable") || line.contains("permission_denied"))
                {
                    panel.set_sensor(&devsweep_core::status::AvailabilityV1::<()>::unavailable(
                        "sensor_unavailable",
                    ));
                }
                if let Some(pid) = crate::status_panel::displayed_pid_from_snapshot(&snapshot) {
                    panel.set_displayed_pid(Some(pid));
                    let error = panel
                        .request_kill_displayed_pid()
                        .expect_err("displayed pid is not a kill");
                    self.status_lines.push(error.to_string());
                }
                self.apply_status_snapshot(snapshot);
                if panel.paused() {
                    self.status_frozen = self.status_snapshot.clone();
                }
            }
            Err(error) => {
                panel.set_sensor(&devsweep_core::status::AvailabilityV1::<()>::unavailable(
                    "snapshot_unavailable",
                ));
                self.status_lines = vec![format!("unavailable snapshot_unavailable: {error}")];
            }
        }
        self.status_panel = Some(panel);
    }

    fn ensure_workbench_rows(&mut self) {
        match self.shell.mode() {
            Mode::Software if !self.software_review.is_open() => {
                self.software_open_segment(crate::workbench::SoftwareSegment::Uninstall);
            }
            Mode::Optimize if self.shell.filtered_row_ids(Mode::Optimize).is_empty() => {
                self.sync_optimize_rows();
            }
            _ => {}
        }
    }

    /// Analyze clicks navigate or select by ID, never request a live review.
    /// Software and Optimize keep the existing Enter activation.
    pub fn activate_mode_row(&mut self, mode: Mode, id: impl Into<String>) {
        if self.isolated_clean_scene() && mode != Mode::Clean {
            return;
        }
        if self.shell.mode() != mode || self.shell.surface() != Surface::Mode {
            return;
        }
        let id = id.into();
        if mode == Mode::Software && !self.shell.focus_visible_row(mode, &id) {
            return;
        }
        if mode == Mode::Analyze
            && let Ok(node) = id.parse()
        {
            if !self.analyze_drill(node) {
                self.analyze_select(node);
            }
            return;
        }
        self.select_mode_row(mode, id);
        self.activate_mode_enter();
    }

    /// Switches the one Software workspace. Repeated tab activation is a no-op.
    pub fn software_open_segment(&mut self, segment: crate::workbench::SoftwareSegment) {
        #[cfg(all(windows, test))]
        if self.review_fixture {
            return;
        }
        #[cfg(test)]
        if self.analyze_fixture {
            return;
        }
        if self.navigation_isolated() {
            return;
        }
        if self.shell.mode() != Mode::Software || self.shell.surface() != Surface::Mode {
            return;
        }
        if segment == crate::workbench::SoftwareSegment::Leftovers {
            self.cancel_uninstall_review();
            self.workbench_review.activate("leftovers", self.locale());
            return;
        }
        if self.software_review.segment() == Some(segment) {
            return;
        }
        self.software_sort_open = false;
        self.host_cancel();
        if self.software_related_job.is_some() {
            self.software_close_related();
        }
        self.sync_software_progress();
        let read = self.software_read.take().filter(|_| {
            self.software_review.segment() == Some(crate::workbench::SoftwareSegment::Uninstall)
                && self.software_review.item_count() > 0
        });
        if read.is_none() {
            self.jobs
                .retain(|job| !matches!(job, BackgroundJob::SoftwareHost { .. }));
        }
        self.workbench_review = WorkbenchReview::new();
        let locale = self.locale();
        self.software_review.cancel_review(locale);
        let memory = &mut self.shell.memories[Mode::Software.index()];
        if self.software_review.is_open() {
            self.software_tabs.push(SoftwareTab {
                review: std::mem::take(&mut self.software_review),
                memory: std::mem::take(memory),
                hidden_updates: std::mem::take(&mut self.hidden_updates),
                read,
            });
        }
        if let Some(index) = self
            .software_tabs
            .iter()
            .position(|tab| tab.review.segment() == Some(segment))
        {
            let tab = self.software_tabs.swap_remove(index);
            self.software_review = tab.review;
            *memory = tab.memory;
            self.hidden_updates = tab.hidden_updates;
            if let Some(mut read) = tab.read {
                let generation = read.generation;
                let terminal = read.terminal.take();
                self.software_read = Some(read);
                if let Some(result) = terminal {
                    self.complete_software_read(generation, result);
                } else {
                    self.sync_software_progress();
                }
            } else if self.software_review.loading() {
                self.queue_software_load(segment, locale);
            }
            return;
        }
        let id = match segment {
            crate::workbench::SoftwareSegment::Uninstall => "uninstall",
            crate::workbench::SoftwareSegment::Updates => "updates",
            crate::workbench::SoftwareSegment::Startup => "startup",
            crate::workbench::SoftwareSegment::Leftovers => "leftovers",
        };
        self.shell.clear_row_selection(Mode::Software);
        self.software_enter(id, locale);
    }

    /// Leaves an open Optimize group, or the Analyze detail, like Escape.
    pub fn close_mode_detail(&mut self) -> bool {
        self.close_nested_review()
    }

    pub fn select_mode_row(&mut self, mode: Mode, id: impl Into<String>) {
        let id = id.into();
        if mode == Mode::Software && self.shell.selection(mode) != Some(id.as_str()) {
            self.host_cancel();
            self.software_close_related();
            self.software_review.cancel_review(self.locale());
        }
        if mode == Mode::Software {
            self.shell.focus_visible_row(mode, &id);
        }
        self.shell.select(mode, id);
    }

    /// Reveal a zero-based match, not an offset measured from the page end.
    pub fn set_mode_row_window(&mut self, mode: Mode, index: usize) {
        self.shell.memories[mode.index()].reveal(index);
    }

    pub fn focus_visible_row(&mut self, id: &str) -> bool {
        let mode = self.shell.mode();
        let changed = self.shell.focus_visible_row(mode, id);
        if changed && mode == Mode::Analyze {
            self.sync_analyze_focus();
        }
        changed
    }

    fn sync_analyze_focus(&mut self) {
        if let Some(id) = self
            .shell
            .focused_row(Mode::Analyze)
            .and_then(|id| id.parse().ok())
            && let Some(window) = self.analyze_window.as_mut()
        {
            window.focus_node(id);
        }
    }

    pub fn workbench_review_lines(&self) -> &[String] {
        self.workbench_review.lines()
    }

    pub fn offer_analyze_roots(&mut self, paths: &[std::path::PathBuf]) {
        self.analyze_landing_prepared = true;
        self.analyze_roots = crate::analyze_window::landing_roots(paths);
        self.shell
            .set_row_ids(Mode::Analyze, self.analyze_root_ids());
    }

    pub fn prepare_analyze_landing(&mut self) {
        if self.analyze_landing_prepared || self.analyze_window.is_some() {
            return;
        }
        self.analyze_landing_prepared = true;
        if self.background_jobs {
            self.retry_overview();
        }
        let drives = crate::analyze_window::landing_roots(&[]);
        let extras = self
            .shell
            .scan_roots()
            .iter()
            .filter(|root| !root.is_empty())
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        let extra_choices = if extras.is_empty() {
            Vec::new()
        } else {
            crate::analyze_window::landing_roots(&extras)
        };
        self.analyze_roots = merge_analyze_roots(drives, extra_choices);
        if self.shell.mode() == Mode::Analyze {
            self.shell
                .set_row_ids(Mode::Analyze, self.analyze_root_ids());
        }
    }

    pub(crate) fn retry_overview(&mut self) {
        if self.overview_job.is_some() || self.shell.mode() != Mode::Analyze {
            return;
        }
        let generation = self.next_generation();
        self.overview_failure = None;
        self.overview_job = Some(generation);
        self.jobs
            .push(BackgroundJob::AnalyzeOverview { generation });
    }

    pub(crate) fn overview_failure(&self) -> Option<&'static str> {
        self.overview_failure
            .map(|fault| fault.message(self.locale()))
    }

    pub fn analyze_overview(&self) -> Option<&devsweep_core::analysis::AnalyzeOverviewV1> {
        self.analyze_overview.as_ref()
    }

    pub fn review_overview_row(&mut self, index: usize) {
        let Some(row) = self
            .analyze_overview
            .as_ref()
            .and_then(|report| report.rows.get(index))
        else {
            return;
        };
        use devsweep_core::analysis::OverviewMode;
        match row.mode {
            OverviewMode::Clean => {
                let ai = row.location == devsweep_core::analysis::OverviewLocation::AiHome;
                self.analyze_open_clean();
                if ai {
                    self.clean_ai_open();
                }
            }
            OverviewMode::Analyze => {
                if let Some(path) = row.path.clone() {
                    self.install_analyze_scan(&path);
                }
            }
            OverviewMode::Status => self.show_mode(Mode::Status),
        }
    }

    fn analyze_root_ids(&self) -> Vec<String> {
        self.analyze_roots
            .iter()
            .enumerate()
            .map(|(index, _)| format!("root:{index}"))
            .collect()
    }

    fn open_selected_analyze_root(&mut self) -> bool {
        let Some(selected) = self.shell.selection(Mode::Analyze) else {
            return false;
        };
        let Some(index) = selected
            .strip_prefix("root:")
            .and_then(|value| value.parse::<usize>().ok())
        else {
            return false;
        };
        self.open_analyze_choice(index)
    }

    /// Opens one drive or folder the window already listed. Does not read
    /// `DEVSWEEP_ANALYZE_ROOT`.
    pub fn analyze_open_listed(&mut self, index: usize) -> bool {
        if index >= self.analyze_roots.len() {
            return false;
        }
        self.shell.select(Mode::Analyze, format!("root:{index}"));
        self.open_analyze_choice(index)
    }

    /// Scans one folder the user picked. The path is the scan root; the
    /// analyze environment variable is not consulted.
    pub fn analyze_open_isolated_root(&mut self, root: PathBuf) -> bool {
        self.install_analyze_scan(&root)
    }

    /// Selects one snapshot node in both the list and the treemap.
    pub fn analyze_select(&mut self, id: u32) {
        if let Some(window) = self.analyze_window.as_mut() {
            self.shell.select(Mode::Analyze, id.to_string());
            window.select(id);
        }
    }

    pub fn analyze_mark(&mut self, id: u32, extend: bool) {
        let Some(window) = self.analyze_window.as_mut() else {
            return;
        };
        if extend {
            window.extend_range(id);
        } else {
            window.toggle(id);
        }
        self.shell.select(Mode::Analyze, id.to_string());
    }

    pub fn analyze_context_focus(&mut self, id: u32) {
        if let Some(window) = self.analyze_window.as_mut() {
            window.focus_node(id);
            self.shell.select(Mode::Analyze, id.to_string());
        }
    }

    pub fn analyze_explain(&mut self, id: u32) {
        if let Some(window) = self.analyze_window.as_mut() {
            window.explain(id);
        }
    }

    pub fn analyze_show_largest(&mut self, active: bool) {
        if let Some(window) = self.analyze_window.as_mut()
            && window.largest_active() != active
        {
            let focus = window.board().list_selection();
            window.show_largest(active);
            self.install_analyze_rows(focus);
        }
    }

    fn install_analyze_rows(&mut self, focus: Option<u32>) {
        let Some(window) = self.analyze_window.as_mut() else {
            return;
        };
        let ids = window.child_ids();
        let focus = focus
            .filter(|id| ids.contains(id))
            .or_else(|| ids.first().copied());
        self.shell.clear_row_selection(Mode::Analyze);
        self.shell
            .set_row_ids(Mode::Analyze, ids.iter().map(u32::to_string).collect());
        if let Some(id) = focus {
            self.shell.select(Mode::Analyze, id.to_string());
            window.focus_node(id);
        } else {
            window.focus_node(window.parent_id());
        }
    }

    fn analyze_drill(&mut self, id: u32) -> bool {
        let Some(window) = self.analyze_window.as_mut() else {
            return false;
        };
        if window.largest_active() || !window.drill(id) {
            return false;
        }
        self.install_analyze_rows(None);
        true
    }

    pub fn analyze_notice(&self) -> Option<&str> {
        self.analyze_notice.as_deref()
    }

    /// True when the list shows a folder below the scan root.
    pub fn analyze_can_go_up(&self) -> bool {
        self.analyze_window.as_ref().is_some_and(|window| {
            !window.largest_active()
                && window
                    .board()
                    .node(window.parent_id())
                    .is_some_and(|node| node.parent_id.is_some())
        })
    }

    /// Moves the list to the parent folder. Does not rescan.
    pub fn analyze_go_up(&mut self) -> bool {
        let Some(window) = self.analyze_window.as_mut() else {
            return false;
        };
        let current = window.parent_id();
        let Some(up) = window.board().node(current).and_then(|node| node.parent_id) else {
            return false;
        };
        if window.largest_active() || !window.drill(up) {
            return false;
        }
        self.install_analyze_rows(Some(current));
        true
    }

    pub(crate) fn analyze_pending_preview(&self) -> Option<u64> {
        self.analyze_window.as_ref()?.pending_preview()
    }

    /// Button and file-row Enter enqueue the same read. No file access here.
    pub fn analyze_preview_recycle(&mut self) -> bool {
        #[cfg(test)]
        if self.analyze_fixture && self.recycle_executor.is_none() {
            return false;
        }
        if self.shell.mode() != Mode::Analyze
            || self.shell.surface() != Surface::Mode
            || self.clean.native_fixture().is_some()
            || self.analyze_job.is_some()
            || self.analyze_pending_preview().is_some()
            || self.analyze_moving()
        {
            return false;
        }
        let generation = self.next_generation();
        let locale = self.locale();
        let Some(request) = self
            .analyze_window
            .as_mut()
            .and_then(|window| window.begin_preview(generation, locale))
        else {
            return false;
        };
        self.recycle_receipt = None;
        self.jobs.push(BackgroundJob::AnalyzePreview(request));
        true
    }

    fn retire_analyze_review(&mut self) {
        if let Some(window) = self.analyze_window.as_mut() {
            window.cancel_recycle();
        }
    }

    /// Shows the selected node in Explorer. Program and argv stay separate;
    /// off Windows the core refuses before starting a process.
    pub fn analyze_reveal(&mut self) -> Result<(), String> {
        let Some(window) = self.analyze_window.as_ref() else {
            return Err("analyze snapshot is not open".to_string());
        };
        match window.reveal_selected(true) {
            Ok(_) => {
                self.analyze_notice = None;
                Ok(())
            }
            Err(error) => {
                self.analyze_notice = Some(error.clone());
                Err(error)
            }
        }
    }

    fn open_analyze_choice(&mut self, index: usize) -> bool {
        let Some(choice) = self.analyze_roots.get(index) else {
            return false;
        };
        if choice.error.is_some() {
            self.analyze_notice = choice.error.clone();
            return true;
        }
        let path = choice
            .normalized
            .clone()
            .unwrap_or_else(|| choice.input.clone());
        let opened = self.install_analyze_scan(Path::new(&path));
        opened || self.analyze_notice.is_some()
    }

    fn install_analyze_scan(&mut self, path: &Path) -> bool {
        self.retire_analyze_review();
        if self.background_jobs {
            if let Some((_, _, cancel)) = self.analyze_job.take() {
                cancel.request_cancel();
            }
            let generation = self.next_generation();
            let cancel = Arc::new(FlagCancelObserver::new());
            self.analyze_notice = None;
            self.analyze_job = Some((generation, path.to_path_buf(), cancel.clone()));
            self.jobs.push(BackgroundJob::AnalyzeScan {
                generation,
                path: path.to_path_buf(),
                cancel,
            });
            return true;
        }
        self.install_analyze_result(AnalyzeWindow::scan(path))
    }

    fn install_analyze_result(&mut self, result: Result<AnalyzeWindow, String>) -> bool {
        match result {
            Ok(window) => {
                self.shell.clear_row_selection(Mode::Analyze);
                let ids = window.child_ids().iter().map(u32::to_string).collect();
                self.analyze_window = Some(window);
                self.recycle_receipt = None;
                self.analyze_notice = None;
                self.shell.set_row_ids(Mode::Analyze, ids);
                true
            }
            Err(error) => {
                self.analyze_notice = Some(error);
                false
            }
        }
    }

    pub fn analyze_window(&self) -> Option<&AnalyzeWindow> {
        self.analyze_window.as_ref()
    }

    pub fn analyze_window_mut(&mut self) -> Option<&mut AnalyzeWindow> {
        self.analyze_window.as_mut()
    }

    pub fn analyze_roots(&self) -> &[AnalyzeRootChoice] {
        &self.analyze_roots
    }

    #[must_use]
    pub fn analyze_landing_prepared(&self) -> bool {
        self.analyze_landing_prepared
    }

    pub fn software_review(&self) -> &SoftwareReview {
        &self.software_review
    }

    pub fn host_review(&self) -> &HostReview {
        &self.host_review
    }

    // A cancellation can dismiss the UI review before the worker finishes.
    // Follow the actual dispatch slot, not the visible page or review phase.
    fn mutation_running(&self) -> bool {
        self.saves.generation().is_some()
            || self.protection_pending()
            || self.analyze_moving()
            || self
                .host_job
                .as_ref()
                .is_some_and(|(id, _)| Some(*id) == self.host_execute_generation)
            || self.optimize_batch.running()
            || self
                .shell
                .operation
                .as_ref()
                .is_some_and(|op| op.class == OperationClass::Mutating)
    }

    pub(crate) fn close_blocked(&self) -> bool {
        self.close_blocked && self.mutation_running()
    }

    pub(crate) fn request_window_close(&mut self, can_hide: bool) -> WindowClose {
        self.close_blocked = self.mutation_running();
        if self.close_blocked {
            if self.screen_covered() || self.shell.menu_open() {
                self.shell.apply_key(NavKey::Escape);
            }
            return WindowClose::Wait;
        }
        if can_hide && self.close_to_tray() {
            return WindowClose::Hide;
        }
        // Hiding keeps reads alive. Only a real exit asks readers to stop;
        // their owners retain responsibility for shutdown and joining.
        if let Some((_, cancel)) = &self.host_job {
            cancel.request_cancel();
            self.host_review.invalidate();
        }
        if let Some((_, _, cancel)) = &self.analyze_job {
            cancel.request_cancel();
        }
        if matches!(
            self.shell.request_close(),
            CloseAction::CancelAndJoin { .. }
        ) && let Some(cancel) = &self.clean_cancel
        {
            cancel.request_cancel();
        }
        WindowClose::Exit
    }

    pub fn host_action_busy(&self) -> bool {
        self.host_job.is_some() || self.optimize_batch.running()
    }

    pub fn host_review_lines(&self) -> Vec<String> {
        let lines = self.host_review.lines(self.locale());
        if !lines.is_empty() || self.host_job.is_none() {
            return lines;
        }
        let mut lines = vec![
            crate::copy::pick(
                self.locale(),
                "Waiting for the current worker. Dispatched changes cannot be undone by canceling.",
                "正在等待当前任务结束，取消不会撤销已派发的更改。",
            )
            .to_string(),
        ];
        lines.extend(
            self.host_running
                .iter()
                .map(|intent| intent.label(self.locale())),
        );
        lines
    }

    pub fn keep_awake_line(&self) -> String {
        let locale = self.locale();
        if let Some(error) = &self.awake_error {
            return host_review::result_label(locale, error);
        }
        match &self.awake_snapshot {
            Some(snapshot) => format!(
                "{} · {} {}",
                host_review::result_label(locale, &snapshot.state),
                snapshot.remaining_ms / 1_000,
                crate::copy::pick(locale, "seconds remaining", "秒剩余")
            ),
            None => crate::copy::pick(
                locale,
                "No keep-awake request from this session",
                "此会话未请求保持唤醒",
            )
            .to_string(),
        }
    }

    pub fn keep_awake_connection(&self) -> Option<&host_review::AwakeSnapshot> {
        self.awake_snapshot.as_ref()
    }

    #[cfg(windows)]
    pub fn keep_awake_available(&self) -> bool {
        self.host_executor.is_some()
    }

    pub fn keep_awake_preview_toggle(&mut self) -> bool {
        // A failed clear remains unknown until an explicit Stop retry succeeds.
        // Polling that same error is observational, never a recovery action.
        let enabled = if self.awake_error.is_some() {
            self.awake_snapshot.is_none()
        } else {
            !self
                .awake_snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.state == "active")
        };
        self.host_preview(vec![HostIntent::KeepAwake { enabled }])
    }

    fn apply_awake_status(&mut self, result: Result<Option<host_review::AwakeSnapshot>, String>) {
        let previous_error = self.awake_error.clone();
        let previous = self
            .awake_snapshot
            .as_ref()
            .map(|snapshot| snapshot.state.clone());
        match result {
            Ok(None) if self.awake_error.is_some() => {}
            Ok(snapshot) => {
                self.awake_snapshot = snapshot;
                self.awake_error = None;
            }
            Err(error) => {
                self.awake_error = Some(error);
            }
        }
        let changed = previous
            != self
                .awake_snapshot
                .as_ref()
                .map(|snapshot| snapshot.state.clone())
            || previous_error != self.awake_error;
        if changed
            && self.host_review.phase == HostPhase::Ready
            && self
                .host_review
                .intents
                .iter()
                .any(|intent| matches!(intent, HostIntent::KeepAwake { .. }))
        {
            self.host_review.invalidate();
        }
    }

    pub fn take_awake_poll_request(&mut self) -> bool {
        let requested = std::mem::take(&mut self.awake_poll_request);
        if self.awake_poll_started || !requested {
            return false;
        }
        self.awake_poll_started = true;
        true
    }

    fn awake_monitoring(&self) -> bool {
        self.awake_error.is_none()
            && self
                .awake_snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.state == "active")
    }

    pub fn awake_poll_current(&mut self) -> bool {
        self.awake_poll_started &= self.host_executor.is_some() && self.awake_monitoring();
        self.awake_poll_started
    }

    pub fn queue_awake_poll(&mut self) -> bool {
        if self.isolated_clean_scene() || self.awake_poll_job.is_some() || self.host_job.is_some() {
            return false;
        }
        let Some(executor) = self.host_executor.clone() else {
            return false;
        };
        let generation = self.next_generation();
        self.awake_poll_job = Some(generation);
        self.jobs.push(BackgroundJob::AwakeStatus {
            generation,
            executor,
        });
        true
    }

    fn action_executor(&self, intents: &[HostIntent]) -> Option<Arc<dyn ActionExecutor>> {
        #[cfg(test)]
        if self.status_fixture.is_some() && !matches!(intents, [HostIntent::KeepAwake { .. }]) {
            return None;
        }
        if self.isolated_clean_scene() {
            return None;
        }
        self.host_executor.clone().or_else(|| {
            intents
                .iter()
                .all(|intent| {
                    matches!(
                        intent,
                        HostIntent::Startup {
                            source: host_review::StartupSource::Hive(_),
                            ..
                        }
                    )
                })
                .then(|| {
                    Arc::new(host_review::CoreExecutor::for_startup_hive())
                        as Arc<dyn ActionExecutor>
                })
        })
    }

    pub fn host_preview(&mut self, intents: Vec<HostIntent>) -> bool {
        if self.isolated_clean_scene() || self.host_action_busy() || intents.is_empty() {
            return false;
        }
        if intents.len() > 1
            && intents
                .iter()
                .any(|intent| matches!(intent, HostIntent::Uninstall(_) | HostIntent::Leftovers(_)))
        {
            return false;
        }
        let Some(executor) = self.action_executor(&intents) else {
            self.host_review.invalidate();
            self.host_review.phase = HostPhase::Finished;
            self.host_review.error = Some("unbacked_session".to_string());
            return false;
        };
        let generation = self.host_review.begin(intents.clone());
        self.host_running = intents.clone();
        let cancel = Arc::new(FlagCancelObserver::new());
        self.host_job = Some((generation, cancel.clone()));
        self.jobs.push(BackgroundJob::HostPreview {
            generation,
            intents,
            executor,
            cancel,
        });
        true
    }

    fn cancel_uninstall_review(&mut self) {
        if self
            .host_review
            .intents
            .iter()
            .any(|intent| matches!(intent, HostIntent::Uninstall(_) | HostIntent::Leftovers(_)))
        {
            self.host_cancel();
        }
    }

    pub fn host_confirm(&mut self, confirmed: bool) -> bool {
        if self.isolated_clean_scene() || self.host_action_busy() {
            return false;
        }
        let Some(executor) = self.action_executor(&self.host_review.intents) else {
            return false;
        };
        let Some(prepared) = self.host_review.take_confirmed(confirmed) else {
            return false;
        };
        if self
            .host_review
            .intents
            .iter()
            .any(|intent| matches!(intent, HostIntent::KeepAwake { .. }))
        {
            // A query sampled before this action cannot overwrite its later
            // terminal state, including a failed clear reported as unknown.
            self.awake_poll_job = None;
        }
        self.host_running = self.host_review.intents.clone();
        let generation = self.host_review.generation;
        let cancel = Arc::new(FlagCancelObserver::new());
        self.host_job = Some((generation, cancel.clone()));
        self.host_execute_generation = Some(generation);
        self.jobs.push(BackgroundJob::HostExecute {
            progress: self.host_review.msi_wait.clone(),
            generation,
            prepared,
            executor,
            cancel,
        });
        true
    }

    pub fn toggle_software_update(&mut self, id: &str) -> bool {
        if self.host_action_busy()
            || !self.shell.focus_visible_row(Mode::Software, id)
            || !self.software_review.toggle_update(id)
        {
            return false;
        }
        self.host_review.invalidate();
        true
    }
    pub fn preview_selected_updates(&mut self) -> bool {
        if self.shell.mode() != Mode::Software || self.shell.surface() != Surface::Mode {
            return false;
        }
        self.software_review
            .batch_intent()
            .is_some_and(|intent| self.host_preview(vec![intent]))
    }
    /// Cancellation invalidates UI authority immediately. A dispatched core
    /// call finishes truthfully; the token prevents later items from starting.
    pub fn dismiss_or_cancel_host_review(&mut self) {
        if self
            .host_running
            .iter()
            .any(|i| matches!(i, HostIntent::UpdateBatch { .. }))
            && let Some((_, flag)) = &self.host_job
        {
            flag.request_cancel();
            return;
        }
        self.host_cancel();
    }
    pub fn host_cancel(&mut self) {
        if let Some((_, cancel)) = &self.host_job {
            cancel.request_cancel();
        }
        self.host_review.invalidate();
    }

    /// Undo is a new reverse intent, not a direct registry restore. A worker
    /// must build a new live plan/digest and the user confirms it again.
    pub fn can_review_leftovers(&self) -> bool {
        self.host_review.phase == HostPhase::Finished && self.host_review.results.iter().any(|result| {
            matches!((&result.intent, &result.uninstall), (HostIntent::Uninstall(row), Some(outcome)) if row.allows_leftovers(outcome))
        })
    }

    pub fn review_leftovers(&mut self, generation: u64) -> bool {
        if generation != self.host_review.generation || !self.can_review_leftovers() {
            return false;
        }
        let Some(context) = self.host_review.results.iter().find_map(|result| {
            let inventory = self.software_review.inventory_for(result.intent.id())?;
            host_review::Leftovers::after(result, inventory)
        }) else {
            return false;
        };
        self.host_preview(vec![HostIntent::Leftovers(context)])
    }

    pub fn choose_leftover(&mut self, generation: u64, index: usize) -> bool {
        if generation != self.host_review.generation
            || self.host_review.phase != HostPhase::Choosing
        {
            return false;
        }
        let [
            host_review::Prepared {
                intent: HostIntent::Leftovers(context),
                plan:
                    host_review::Plan::LeftoverChoices {
                        candidates: items, ..
                    },
                ..
            },
        ] = self.host_review.prepared.as_slice()
        else {
            return false;
        };
        let Some(candidate) = items.get(index) else {
            return false;
        };
        let mut selected = context.clone();
        selected.candidate = Some(Box::new(candidate.clone()));
        self.host_preview(vec![HostIntent::Leftovers(selected)])
    }

    pub fn host_preview_restore(&mut self) -> bool {
        let intents = self
            .host_review
            .results
            .iter()
            .filter_map(|result| result.reverse.clone())
            .collect::<Vec<_>>();
        self.host_preview(intents)
    }

    pub fn software_set_query(&mut self, query: impl Into<String>) {
        let query = query.into();
        if self.software_review.query() == query {
            return;
        }
        self.host_cancel();
        self.software_review.cancel_review(self.locale());
        self.software_review.set_query(query);
        self.sync_software_rows();
    }

    pub(crate) fn software_sort_open(&self) -> bool {
        self.software_sort_open
            && self.shell.mode() == Mode::Software
            && self.shell.surface() == Surface::Mode
            && self.software_review.segment() == Some(crate::workbench::SoftwareSegment::Uninstall)
    }

    pub(crate) fn software_activate_sort(&mut self) {
        if self.software_review.segment() == Some(crate::workbench::SoftwareSegment::Uninstall) {
            self.software_sort_open = !self.software_sort_open;
        } else {
            self.software_cycle_sort();
        }
    }

    pub fn software_cycle_sort(&mut self) {
        self.software_review.cycle_sort();
        self.sync_software_rows();
    }

    pub fn software_set_sort(&mut self, sort: crate::software_review::SoftwareSort) {
        self.software_sort_open = false;
        if self.software_review.sort() == sort {
            return;
        }
        self.software_review.set_sort(sort);
        self.sync_software_rows();
    }

    pub fn software_cycle_source_filter(&mut self) {
        self.host_cancel();
        self.software_review.cancel_review(self.locale());
        self.software_review.cycle_source_filter();
        self.sync_software_rows();
    }

    pub(crate) fn software_icons_unavailable(&self) -> bool {
        self.software_review.inventory().is_some()
            && self.failed_icons == Some(self.software_icons.generation())
    }

    /// Small batches are queued after text is installed. There is at most one
    /// icon worker, even when refresh supersedes the cache generation.
    pub fn software_prepare_icons(&mut self) {
        let Some(inventory) = self.software_review.inventory() else {
            return;
        };
        self.software_icons
            .synchronize(Some(&inventory.fingerprint));
        if !self.background_jobs
            || self.software_icon_job.is_some()
            || self.software_icons_unavailable()
            || self.shell.mode() != Mode::Software
            || self.shell.surface() != Surface::Mode
        {
            return;
        }
        let requests = self.software_icons.next_batch(
            self.shell
                .visible_row_ids(Mode::Software)
                .iter()
                .filter_map(|id| {
                    Some(IconRequest {
                        id: id.clone(),
                        evidence: self.software_review.item(id)?.icon.clone()?,
                    })
                }),
        );
        if requests.is_empty() {
            return;
        }
        let generation = self.next_generation();
        self.software_icon_job = Some(generation);
        self.jobs.push(BackgroundJob::SoftwareIcons {
            generation,
            cache_generation: self.software_icons.generation(),
            requests,
        });
    }

    pub fn software_icon(&self, id: &str) -> Option<Arc<gpui::RenderImage>> {
        self.software_icons.image(&IconRequest {
            id: id.to_string(),
            evidence: self.software_review.item(id)?.icon.clone()?,
        })
    }

    /// Explicit, read-only discovery for the focused row. Eligibility to
    /// uninstall is deliberately irrelevant and no selection plan is created.
    pub fn software_preview_related(&mut self, id: &str) {
        #[cfg(all(windows, test))]
        if self.review_fixture {
            return;
        }
        if self.shell.selection(Mode::Software) != Some(id)
            || self.software_review.segment() != Some(crate::workbench::SoftwareSegment::Uninstall)
        {
            return;
        }
        self.software_close_related();
        let Some(inventory) = self.software_review.begin_related(id, self.locale()) else {
            return;
        };
        let generation = self.next_generation();
        let cancel = Arc::new(FlagCancelObserver::default());
        self.software_related_job = Some((generation, cancel.clone()));
        self.jobs.push(BackgroundJob::SoftwareRelated {
            generation,
            inventory,
            id: id.to_string(),
            cancel,
        });
    }

    pub fn software_close_related(&mut self) {
        if let Some((_, cancel)) = self.software_related_job.take() {
            cancel.request_cancel();
        }
        self.jobs
            .retain(|job| !matches!(job, BackgroundJob::SoftwareRelated { .. }));
        self.software_review.clear_related();
    }

    pub fn software_cycle_filter(&mut self) {
        if self.software_review.segment() != Some(crate::workbench::SoftwareSegment::Uninstall) {
            return;
        }
        self.host_cancel();
        self.software_review.cancel_review(self.locale());
        self.software_review.cycle_filter();
        self.sync_software_rows();
    }

    pub fn software_refresh(&mut self) {
        #[cfg(all(windows, test))]
        if self.review_fixture {
            return;
        }
        self.host_cancel();
        let locale = self.locale();
        if self.software_review.loading() {
            return;
        }
        self.software_close_related();
        if self.background_jobs
            && let Some(segment) = self.software_review.segment()
            && !SoftwareReview::has_fixture(segment)
        {
            self.queue_software_load(segment, locale);
            return;
        }
        if self.software_review.inventory().is_some() {
            self.software_icons.invalidate();
        }
        self.software_review.refresh(locale);
        self.finish_software_refresh(true);
    }

    pub fn optimize_board(&self) -> &OptimizeBoard {
        &self.optimize_board
    }

    pub fn optimize_set_query(&mut self, query: impl Into<String>) {
        self.optimize_board.set_query(query);
        self.sync_optimize_rows();
    }

    pub fn status_phase(&self) -> StatusPhase {
        self.status_phase
    }

    pub fn status_snapshot(&self) -> Option<&StatusSnapshotV1> {
        self.status_snapshot.as_deref()
    }

    pub fn status_main_snapshot(&self) -> Option<&StatusSnapshotV1> {
        if self.status_paused() {
            self.status_frozen.as_deref()
        } else {
            self.status_snapshot()
        }
    }

    pub fn status_main_visible(&self) -> bool {
        self.status_panel
            .as_ref()
            .is_some_and(StatusPanel::main_visible)
    }

    pub fn status_received(&self) -> bool {
        self.status_received
    }

    pub fn status_set_query(&mut self, query: impl Into<String>) {
        let query = query.into();
        if self.status_query != query {
            self.invalidate_process_review();
        }
        self.status_query = query;
    }

    pub fn status_cycle_sort(&mut self) {
        self.invalidate_process_review();
        self.status_sort = match self.status_sort {
            ProcessSort::Name => ProcessSort::Cpu,
            ProcessSort::Cpu => ProcessSort::Memory,
            ProcessSort::Memory => ProcessSort::Pid,
            ProcessSort::Pid => ProcessSort::Name,
        };
    }

    pub fn status_sort(&self) -> ProcessSort {
        self.status_sort
    }

    pub fn status_query(&self) -> &str {
        &self.status_query
    }

    /// The shared field displays each mode's own query after navigation.
    pub fn search_query(&self) -> &str {
        if let Some(index) = self.shell.surface().support_index() {
            return &self.shell.support_queries[index];
        }
        match self.shell.mode() {
            Mode::Clean => self.shell.row_query(Mode::Clean),
            Mode::Software => self.software_review.query(),
            Mode::Optimize => self.optimize_board.query(),
            Mode::Status => self.status_query(),
            Mode::Analyze => "",
        }
    }

    pub fn set_search_query(&mut self, query: String) {
        if self.search_query() == query {
            return;
        }
        if let Some(index) = self.shell.surface().support_index() {
            self.shell.support_queries[index] = query;
            return;
        }
        match self.shell.mode() {
            Mode::Clean => {
                self.clean_set_search(query);
            }
            Mode::Software => self.software_set_query(query),
            Mode::Optimize => self.optimize_set_query(query),
            Mode::Status => self.status_set_query(query),
            Mode::Analyze => {}
        }
    }

    pub(crate) fn support_rows(&self) -> Vec<String> {
        let source = match self.shell.surface() {
            Surface::Protection => self.shell.protections(),
            Surface::Rules => self.shell.rules(),
            Surface::History => return self.shell.history_rows(),
            _ => return Vec::new(),
        };
        let query = self.search_query().trim().to_lowercase();
        source
            .iter()
            .filter(|row| query.is_empty() || row.to_lowercase().contains(&query))
            .cloned()
            .collect()
    }

    /// Pick a process row for its local explanation. Picking the same row
    /// again closes it. It identifies the row to inspect, never execution authority.
    pub fn status_toggle_process(&mut self, row: &devsweep_core::status::ProcessV1) {
        self.invalidate_process_review();
        let pick = crate::status_panel::ProcessPick::of(row);
        if self.status_pick.as_ref() == Some(&pick) {
            self.status_pick = None;
        } else {
            self.status_pick = Some(pick);
        }
    }

    pub fn status_clear_process(&mut self) {
        self.invalidate_process_review();
        self.status_pick = None;
    }

    fn invalidate_process_review(&mut self) {
        if self
            .host_review
            .intents
            .iter()
            .chain(self.host_running.iter())
            .any(|intent| matches!(intent, HostIntent::Process { .. }))
        {
            self.host_cancel();
        }
    }

    pub fn status_process_action_error(&self) -> Option<&'static str> {
        let Some(pick) = &self.status_pick else {
            return Some("invalid_identity");
        };
        if devsweep_core::status::protected_process_class(&pick.name).is_some() {
            return Some("protected");
        }
        if !self
            .status_snapshot
            .as_ref()
            .is_some_and(|snapshot| pick.find(snapshot).is_some())
        {
            return Some("invalid_identity");
        }
        if self.isolated_clean_scene() {
            return Some("fixture_read_only");
        }
        #[cfg(test)]
        if self.status_fixture.is_some() {
            return Some("fixture_read_only");
        }
        if self.host_executor.is_none() {
            return Some("unbacked_session");
        }
        None
    }

    pub fn status_preview_process_termination(&mut self) -> bool {
        if self.status_process_action_error().is_some() || self.host_action_busy() {
            return false;
        }
        let Some(pick) = &self.status_pick else {
            return false;
        };
        self.host_preview(vec![HostIntent::Process {
            pid: pick.pid,
            name: pick.name.clone(),
        }])
    }

    pub fn status_picked_process(&self) -> Option<&crate::status_panel::ProcessPick> {
        self.status_pick.as_ref()
    }

    pub fn apply_status_snapshot(&mut self, snapshot: StatusSnapshotV1) {
        let process_missing = self
            .host_review
            .intents
            .iter()
            .chain(self.host_running.iter())
            .any(|intent| match intent {
                HostIntent::Process { pid, name } => crate::status_panel::ProcessPick {
                    pid: *pid,
                    name: name.clone(),
                }
                .find(&snapshot)
                .is_none(),
                _ => false,
            });
        if process_missing
            && matches!(
                self.host_review.phase,
                HostPhase::Preparing | HostPhase::Ready | HostPhase::Running
            )
        {
            self.invalidate_process_review();
        }
        self.status_snapshot = Some(Arc::new(snapshot));
    }

    /// One live sample: it becomes the shown snapshot and, unless the main
    /// panel is paused, one more point on every trend.
    pub fn status_receive_live(&mut self, snapshot: StatusSnapshotV1) -> bool {
        // Delivery may repeat the last observation. Equal values at a new
        // sample time still belong in the trend.
        let changed = self.status_job.take().is_some()
            || !self.status_lines.is_empty()
            || !self.status_received;
        self.status_received = true;
        self.status_lines.clear();
        if let Some(last) = self.status_snapshot.as_mut()
            && crate::status_panel::same_observation(last, &snapshot)
        {
            if last.snapshot_id != snapshot.snapshot_id {
                if let Some(unique) = Arc::get_mut(last) {
                    unique.snapshot_id = snapshot.snapshot_id;
                } else {
                    *last = Arc::new(snapshot);
                }
            }
            return changed;
        }
        self.status_panel
            .get_or_insert_with(StatusPanel::new)
            .record_live_sample(&snapshot);
        self.apply_status_snapshot(snapshot);
        true
    }

    /// Live trends, once a panel exists.
    pub fn status_trends(&self) -> Option<&crate::status_panel::StatusTrends> {
        self.status_panel.as_ref().map(StatusPanel::trends)
    }

    /// Main and tray share one live control. A second start does not spawn
    /// again. The main panel samples while it is visible and not paused.
    pub fn status_set_main_visible(&mut self, visible: bool) {
        self.status_set_visible(Some(visible), None);
    }

    pub fn status_set_tray_visible(&mut self, visible: bool) {
        self.status_set_visible(None, Some(visible));
    }

    fn status_set_visible(&mut self, main: Option<bool>, tray: Option<bool>) {
        let panel = self.status_panel.get_or_insert_with(StatusPanel::new);
        if let Some(visible) = main {
            panel.set_main_visible(visible);
            if !visible && self.shell.mode() != Mode::Status {
                panel.set_paused(false);
                self.status_frozen = None;
            }
        }
        if let Some(visible) = tray {
            panel.set_tray_visible(visible);
        }
        self.status_reconcile();
    }

    fn status_reconcile(&mut self) {
        let panel = self.status_panel.get_or_insert_with(StatusPanel::new);
        let mut start = false;
        let mut stop = false;
        panel.reconcile(|| start = true, || stop = true);
        if start {
            self.status_open_subscription();
        }
        if stop {
            self.status_close_subscription();
        }
    }

    /// Open the live subscription. Only the window (host jobs enabled) spawns
    /// the sampler; elsewhere the subscription is bookkeeping, so tests never
    /// take the process-wide live permit.
    fn status_open_subscription(&mut self) {
        if self.background_jobs {
            let request = devsweep_core::status::LiveRequest {
                interval_ms: STATUS_LIVE_INTERVAL_MS,
                process_limit: STATUS_PROCESS_LIMIT,
                operation_id: "gpui-status".to_string(),
                cancel: None,
            };
            match devsweep_core::status::spawn_live(request) {
                Ok((receiver, control)) => {
                    self.status_receiver = Some(receiver);
                    self.status_live = Some(control);
                }
                Err(error) => {
                    // The panel stays marked running so render does not retry
                    // every frame. Resume clears the mark and tries again.
                    self.status_lines
                        .push(format!("unavailable live_start_failed: {error}"));
                    self.status_live_fault = Some(StatusLiveFault::StartFailed);
                    self.status_phase = StatusPhase::Landing;
                    return;
                }
            }
        }
        self.status_poll_generation = self.status_poll_generation.wrapping_add(1);
        if self.has_status_stream() {
            self.status_poll_request = Some(self.status_poll_generation);
        }
        self.status_live_fault = None;
        self.status_received = false;
        self.status_subscribed = true;
        self.status_subscription_starts = self.status_subscription_starts.saturating_add(1);
        #[cfg(test)]
        if self.status_fixture.is_some() {
            println!("tray-sampler start {}", self.status_subscription_starts);
        }
        self.status_phase = StatusPhase::Live;
    }

    /// Cancel and join the producer. The receiver goes with it, so no later
    /// sample can arrive.
    fn status_close_subscription(&mut self) {
        if let Some(mut live) = self.status_live.take() {
            live.join();
        }
        self.status_receiver = None;
        self.status_poll_request = None;
        self.status_received = false;
        if let Some(snapshot) = self.status_snapshot.as_mut()
            && crate::status_panel::value_of(&snapshot.processes).is_some_and(|rows| {
                rows.items
                    .iter()
                    .any(|row| row.sustained_cpu_since_unix_ms.is_some())
            })
        {
            use devsweep_core::status::AvailabilityV1;
            if let AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } =
                &mut Arc::make_mut(snapshot).processes
            {
                for row in &mut value.items {
                    row.sustained_cpu_since_unix_ms = None;
                }
            }
        }
        if self.status_subscribed {
            self.status_subscribed = false;
            self.status_subscription_stops = self.status_subscription_stops.saturating_add(1);
            #[cfg(test)]
            if self.status_fixture.is_some() {
                println!("tray-sampler stop {}", self.status_subscription_stops);
            }
        }
        self.status_phase = StatusPhase::Landing;
    }

    #[cfg(test)]
    pub(crate) fn install_tray_fixture(
        &mut self,
        sample: StatusSnapshotV1,
        files: PreferenceFiles,
    ) {
        let (backend, _) = devsweep_core::status::RecordingBackend::pair();
        self.host_executor = Some(Arc::new(host_review::CoreExecutor::with_awake(
            devsweep_core::status::KeepAwakeService::new(
                Arc::new(devsweep_core::status::FakeClock::new()),
                Box::new(backend),
                true,
            ),
        )));
        self.install_status_replay(sample, false);
        self.files = Some(files);
    }

    fn has_status_stream(&self) -> bool {
        #[cfg(test)]
        if self.status_fixture.is_some() {
            return true;
        }
        self.status_receiver.is_some()
    }

    pub fn status_subscription_starts(&self) -> u32 {
        self.status_subscription_starts
    }

    pub fn status_subscription_stops(&self) -> u32 {
        self.status_subscription_stops
    }

    /// Keep the main page on one observation even if the tray keeps sampling.
    pub fn status_pause(&mut self) {
        if !self.status_paused() {
            self.status_panel
                .get_or_insert_with(StatusPanel::new)
                .set_paused(true);
            self.status_reconcile();
            self.status_frozen = self.status_snapshot.clone();
        }
    }

    /// Resume after a pause, a failed start or a producer that ended.
    pub fn status_resume(&mut self) {
        self.status_frozen = None;
        let ended = self.status_live_fault.is_some();
        if ended {
            self.status_close_subscription();
        }
        let panel = self.status_panel.get_or_insert_with(StatusPanel::new);
        panel.set_paused(false);
        if ended {
            panel.note_stopped();
        }
        self.status_reconcile();
    }

    pub fn status_paused(&self) -> bool {
        self.status_panel.as_ref().is_some_and(StatusPanel::paused)
    }

    pub fn status_live_fault(&self) -> Option<StatusLiveFault> {
        self.status_live_fault
    }

    /// A newly opened host subscription asks the window for one poll loop.
    pub fn take_status_poll_request(&mut self) -> Option<u64> {
        self.status_poll_request.take()
    }

    /// The poll loop of `generation` keeps running only while it belongs to
    /// the open subscription.
    pub fn status_poll_current(&self, generation: u64) -> bool {
        generation == self.status_poll_generation
            && self.status_phase == StatusPhase::Live
            && self.has_status_stream()
    }

    pub(crate) fn status_update(&mut self) -> StatusRefresh {
        let paused_pick =
            self.status_main_visible() && self.status_paused() && self.status_pick.is_some();
        let previous = paused_pick.then(|| self.status_process_action_error());
        let refresh = if !self.poll_status_live() {
            StatusRefresh::None
        } else if self.status_main_visible()
            && (!self.status_paused()
                || self.status_live_fault().is_some()
                || previous.is_some_and(|error| error != self.status_process_action_error()))
        {
            StatusRefresh::Main
        } else {
            StatusRefresh::Tray
        };
        #[cfg(test)]
        if let Some(replay) = self.status_fixture.as_mut() {
            replay.record(refresh);
        }
        refresh
    }

    fn status_ended(&mut self) {
        self.status_close_subscription();
        self.status_live_fault = Some(StatusLiveFault::Ended);
    }

    /// Drain the live receiver. True when a snapshot or terminal was applied.
    pub fn poll_status_live(&mut self) -> bool {
        #[cfg(test)]
        if self.status_subscribed && self.status_fixture.is_some() {
            return self.poll_replay();
        }
        let mut applied = false;
        while let Some(receiver) = self.status_receiver.as_ref() {
            use std::sync::mpsc::RecvTimeoutError;
            match receiver.recv_timeout(std::time::Duration::ZERO) {
                Ok(StatusEventV1::Snapshot { data, .. }) => {
                    applied |= self.status_receive_live(*data);
                }
                Ok(StatusEventV1::Terminal { .. }) | Err(RecvTimeoutError::Disconnected) => {
                    self.status_ended();
                    return true;
                }
                Err(RecvTimeoutError::Timeout) => break,
                Ok(_) => {}
            }
        }
        applied
    }

    pub fn analyze_window_lines(&self) -> Vec<String> {
        let Some(window) = &self.analyze_window else {
            return Vec::new();
        };
        crate::analyze_window::window_lines(
            window,
            self.locale(),
            self.shell.visible_row_ids(Mode::Analyze),
        )
    }

    pub(crate) fn snapshot_failure(&self) -> Option<&str> {
        self.status_lines
            .first()?
            .strip_prefix("unavailable snapshot_unavailable: ")
    }

    pub fn status_lines(&self) -> &[String] {
        &self.status_lines
    }

    fn note_history_opened(&mut self, before: Surface) {
        if self.shell.surface() == Surface::History && before != Surface::History {
            self.refresh_history_from_store();
        }
    }

    pub fn set_row_ids(&mut self, mode: Mode, ids: Vec<String>) {
        self.shell.set_row_ids(mode, ids);
    }

    pub fn begin_clean_screen(&mut self) {
        self.cancel_uninstall_review();
        self.leave_batch();
        self.retire_ai_preview();
        self.shell.begin_clean_screen();
    }

    pub fn screen_covered(&self) -> bool {
        self.shell.screen_covered()
    }

    pub fn input_locked(&self) -> bool {
        self.shell.input_locked()
    }

    pub fn show_mode(&mut self, mode: Mode) {
        #[cfg(all(windows, test))]
        if self.support_fixture {
            return;
        }
        #[cfg(test)]
        if self.software_fixture && mode != Mode::Software {
            return;
        }
        #[cfg(all(windows, test))]
        if self.review_fixture {
            return;
        }
        #[cfg(test)]
        if self.analyze_fixture {
            if mode != Mode::Clean {
                return;
            }
            assert!(self.clean.install_native_fixture("landing"));
            self.analyze_fixture = false;
        }
        if self.navigation_isolated() && mode != Mode::Clean {
            return;
        }
        if mode != self.shell.mode() {
            self.retire_analyze_review();
            self.retire_ai_preview();
            self.leave_batch();
            self.host_cancel();
        }
        if mode != Mode::Software {
            self.software_close_related();
        }
        self.shell.show_mode(mode);
        self.ensure_workbench_rows();
    }

    pub fn toggle_menu(&mut self) {
        #[cfg(test)]
        if self.software_fixture || self.analyze_fixture {
            return;
        }
        #[cfg(all(windows, test))]
        if self.review_fixture {
            return;
        }
        if self.navigation_isolated() {
            return;
        }
        self.cancel_uninstall_review();
        self.leave_batch();
        self.shell.toggle_menu();
    }

    pub fn open_menu_item(&mut self, index: usize) {
        if self.navigation_isolated() {
            return;
        }
        let before = self.shell.surface();
        self.cancel_uninstall_review();
        self.leave_batch();
        self.retire_analyze_review();
        self.retire_ai_preview();
        self.shell.open_menu_item(index);
        self.note_history_opened(before);
    }

    pub(crate) fn diagnostic_language(&self) -> PresentationLanguageTag {
        match self.locale() {
            Locale::En => PresentationLanguageTag::En,
            Locale::ZhCn => PresentationLanguageTag::ZhCn,
        }
    }

    pub(crate) fn diagnostics_failure(&self) -> Option<&'static str> {
        self.diagnostics_failure
            .map(|fault| fault.message(self.locale()))
    }

    pub(crate) fn open_diagnostics(&mut self) {
        match self.shell.surface() {
            Surface::Settings => self.shell.open_surface(Surface::Diagnostics),
            Surface::Diagnostics if self.diagnostics_failure.is_some() => {}
            _ => return,
        }
        self.diagnostics_failure = None;
        self.diagnostics = None;
        self.diagnostics_copied = false;
        #[cfg(all(windows, test))]
        if self.support_fixture {
            self.diagnostics = Some(tests::support::doctor());
            return;
        }
        let generation = self.next_generation();
        self.diagnostics_job = Some(generation);
        self.jobs.push(BackgroundJob::Doctor {
            generation,
            language: self.diagnostic_language(),
        });
    }

    pub(crate) fn diagnostics_text(&self) -> Option<String> {
        if self.shell.surface() != Surface::Diagnostics {
            return None;
        }
        Some(self.diagnostics.as_ref()?.text(self.diagnostic_language()))
    }

    pub fn open_settings(&mut self) {
        #[cfg(test)]
        if self.software_fixture || self.analyze_fixture {
            return;
        }
        #[cfg(all(windows, test))]
        if self.review_fixture {
            return;
        }
        if self.navigation_isolated() {
            return;
        }
        self.cancel_uninstall_review();
        self.leave_batch();
        self.retire_analyze_review();
        self.retire_ai_preview();
        self.shell.open_surface(Surface::Settings);
    }

    pub fn cycle_language(&mut self) {
        self.draft.language = Some(match self.draft.language {
            Some(LanguageTag::En) | None => LanguageTag::ZhCn,
            Some(LanguageTag::ZhCn) => LanguageTag::En,
        });
        self.shell.locale = match self.draft.language {
            Some(LanguageTag::ZhCn) => Locale::ZhCn,
            Some(LanguageTag::En) | None => Locale::En,
        };
    }

    /// Draft a theme choice. Saving stays an explicit action.
    pub fn draft_close_to_tray(&self) -> bool {
        self.draft.close_to_tray
    }
    pub fn close_to_tray(&self) -> bool {
        !self.draft.committed.close_behavior.is_exit()
    }
    pub fn set_close_to_tray(&mut self, value: bool) {
        self.draft.close_to_tray = value;
    }

    pub fn set_theme(&mut self, theme: DesktopTheme) {
        self.draft.theme = theme;
    }

    /// Draft a language choice. Saving stays an explicit action.
    pub fn set_locale(&mut self, locale: Locale) {
        if self.locale() != locale {
            self.cycle_language();
        }
    }

    /// Draft one of the stored text scales (100, 110, 125). Other values are
    /// ignored so the draft never holds a value the store rejects.
    pub fn set_text_scale(&mut self, percent: u8) {
        if matches!(percent, 100 | 110 | 125) {
            self.draft.text_scale_percent = percent;
        }
    }

    /// True when the draft differs from the committed preferences.
    pub fn settings_dirty(&self) -> bool {
        self.draft_desktop_dirty() || self.draft.language != self.draft.committed_language
    }

    pub fn set_scan_roots(&mut self, roots: Vec<String>) {
        self.host_cancel();
        if self.clean.phase() == CleanPhase::Scanning && self.shell.scan_roots() != roots {
            self.clean_request_cancel();
        }
        self.shell.set_scan_roots(roots);
        self.clean.invalidate_review();
        self.clean.cancel_prompt();
        self.check_scan_roots();
    }

    /// The accepted Clean scan projection owned by this session.
    pub fn clean_workbench(&self) -> &CleanWorkbench {
        &self.clean
    }

    pub fn install_clean_review_fixture(&mut self, scene: &str) -> bool {
        let Some((locale, state)) = scene.split_once(':') else {
            return false;
        };
        let locale = match locale {
            "en" => Locale::En,
            "zh" => Locale::ZhCn,
            _ => return false,
        };
        let (state, scale) = match state.split_once(':') {
            Some((scene, "100")) => (scene, 100),
            Some((scene, "110")) => (scene, 110),
            Some((scene, "125")) => (scene, 125),
            None => (state, 100),
            _ => return false,
        };
        let phase = match state {
            "empty" | "session" | "missing" | "long" => "landing",
            _ => state,
        };
        if !self.clean.install_native_fixture(phase) {
            return false;
        }
        self.shell.locale = locale;
        self.set_text_scale(scale);
        self.clean.set_root_session_only(state == "session");
        self.unavailable_roots.clear();
        self.root_check = None;
        self.root_notice = None;
        let roots = match state {
            "empty" => Vec::new(),
            "long" => vec![
                format!(
                    "C:/review-fixture/项目开发/{}/output",
                    "workspace".repeat(14)
                ),
                "D:/review-fixture/项目开发/output".into(),
            ],
            "missing" => {
                let root = String::from("C:/review-fixture/unavailable");
                self.unavailable_roots.insert(root.clone());
                vec![root]
            }
            _ => vec!["C:/review-fixture".to_string()],
        };
        self.shell.set_scan_roots(roots);
        // The fixed display observations already match this display-only root.
        // This does not clear production invalidations or grant a fixture plan.
        self.shell.memories[Mode::Clean.index()].review = Review::Valid;
        self.reset_clean_row_view();
        true
    }

    /// Installs an accepted Found report for tests and mirrors its ids.
    #[cfg(test)]
    pub(crate) fn install_clean_rows_for_test(
        &mut self,
        rows: Vec<crate::clean_workbench::CleanRow>,
    ) {
        self.show_mode(Mode::Clean);
        self.clean.install_rows_for_test(rows);
        let ids = self.clean.row_ids().to_vec();
        self.shell.set_row_ids(Mode::Clean, ids);
    }

    /// Changes the visible scan configuration without dispatching work.
    pub fn analyze_open_clean(&mut self) {
        if self.shell.operation_id().is_some() {
            return;
        }
        self.show_mode(Mode::Clean);
        self.clean.reset_to_landing();
        self.clean_ai = CleanAiView::new();
        self.reset_clean_row_view();
    }

    pub fn clean_choose_scope(&mut self, scope: CleanScope) {
        #[cfg(all(test, windows))]
        if self.clean_receipt.is_some() {
            return;
        }
        if self.shell.operation_id().is_some() || self.clean.selected_scope() == scope {
            return;
        }
        self.clean.select_scope(scope);
        self.reset_clean_row_view();
    }

    /// The explicit scan action. Global still requires its second scope prompt.
    pub fn clean_start_selected_scope(&mut self) -> bool {
        if self.clean.phase() != CleanPhase::Landing {
            return false;
        }
        match self.clean.selected_scope() {
            CleanScope::Global => {
                self.clean.require_global_confirmation();
                false
            }
            CleanScope::Downloads => {
                self.start_clean_scan(CleanScope::Downloads, Vec::new(), false)
            }
            CleanScope::Project | CleanScope::All => self.request_project_scan(),
        }
    }

    /// Starts the global scan only after the explicit confirmation prompt.
    pub fn clean_confirm_global_scan(&mut self) -> bool {
        if !self.clean.take_global_confirmation() {
            return false;
        }
        let scope = self.clean.selected_scope();
        let roots = self.shell.scan_roots().iter().map(PathBuf::from).collect();
        self.start_clean_scan(scope, roots, true)
    }

    /// Explicitly request a new global confirmation; choosing All alone never grants it.
    pub fn clean_request_global_confirmation(&mut self) {
        if self.shell.operation_id().is_some()
            || (self.clean.selected_scope() == CleanScope::All
                && self.shell.scan_roots().is_empty())
            || !matches!(
                self.clean.selected_scope(),
                CleanScope::Global | CleanScope::All
            )
        {
            return;
        }
        self.clean.reset_to_landing();
        self.clean.require_global_confirmation();
        self.reset_clean_row_view();
    }

    pub fn clean_begin_review(&mut self) {
        self.clean.begin_review();
    }
    pub fn clean_toggle_grouping(&mut self) {
        self.clean.toggle_grouping();
        self.refresh_clean_row_ids();
    }

    pub fn clean_overview(&mut self) {
        self.clean_show_selected(false);
        self.clean.show_overview();
    }

    pub fn clean_toggle_group(&mut self, id: &str) {
        self.clean.toggle_group(id);
        self.refresh_checked_rows();
    }

    pub fn clean_edit_folders(&mut self) {
        if self.isolated_clean_scene() {
            return;
        }
        if self.shell.operation_id().is_some() || !self.clean.selected_scope().uses_projects() {
            return;
        }
        self.clean.reset_to_landing();
        self.reset_clean_row_view();
        self.check_scan_roots();
    }

    /// Adds an explicitly picked folder without replacing saved siblings.
    ///
    /// The folder is remembered through the existing scan-root store when one
    /// is available; otherwise it stays explicit for this session only.
    pub fn clean_pick_scan_root(&mut self, root: PathBuf) -> bool {
        if self.shell.operation_id().is_some() || !self.clean.selected_scope().uses_projects() {
            return false;
        }
        let Some(picked) = self.validate_clean_root(root) else {
            return false;
        };
        if !self.shell.scan_roots.contains(&picked) {
            self.shell.scan_roots.push(picked);
        }
        self.commit_clean_roots()
    }

    /// Target the displayed path, not an index that a concurrent edit can reuse.
    pub fn clean_edit_scan_root(&mut self, current: &str, replacement: Option<PathBuf>) -> bool {
        if self.shell.operation_id().is_some() || !self.clean.selected_scope().uses_projects() {
            return false;
        }
        let Some(index) = self
            .shell
            .scan_roots()
            .iter()
            .position(|path| path == current)
        else {
            return false;
        };
        if let Some(path) = replacement {
            let Some(picked) = self.validate_clean_root(path) else {
                return false;
            };
            if current != picked && self.shell.scan_roots().contains(&picked) {
                self.shell.scan_roots.remove(index);
            } else {
                self.shell.scan_roots[index] = picked;
            }
        } else {
            self.shell.scan_roots.remove(index);
        }
        self.commit_clean_roots()
    }

    fn validate_clean_root(&mut self, root: PathBuf) -> Option<String> {
        match devsweep_core::scan_preferences::validate_scan_roots(&[root]) {
            Ok(mut roots) => roots.pop().map(|root| root.display().to_string()),
            Err(_) => {
                self.root_notice = Some(RootNotice::Invalid);
                None
            }
        }
    }

    fn commit_clean_roots(&mut self) -> bool {
        self.shell.scan_roots_changed();
        self.root_notice = None;
        // Disarm before attempting persistence: even a stale edit can replace
        // the on-screen list with a different one from the shared CLI store.
        self.clean.reset_to_landing();
        self.reset_clean_row_view();
        let result = self.save_scan_roots();
        let reloaded = matches!(result, Err(StoreError::ScanRootsChanged));
        if reloaded {
            self.root_notice = Some(RootNotice::Reloaded);
        }
        self.clean
            .set_root_session_only(result.is_err() && !reloaded);
        self.check_scan_roots();
        !reloaded
    }

    /// Cancels a landing prompt without starting anything.
    pub fn clean_cancel_prompt(&mut self) {
        self.clean.cancel_prompt();
    }

    /// True only when a scan, AI preview or execution accepted cooperative cancellation.
    pub fn clean_request_cancel(&mut self) -> bool {
        let active = self.ai_preview_job.is_some()
            || matches!(
                self.clean.phase(),
                CleanPhase::Scanning | CleanPhase::Cleaning
            )
            || (self.clean_ai.open()
                && matches!(
                    self.clean_ai.phase(),
                    AiSubviewPhase::Scanning | AiSubviewPhase::Cleaning
                ));
        if !active {
            return false;
        }
        let Some(cancel) = self.clean_cancel.as_ref() else {
            return false;
        };
        cancel.request_cancel();
        if self.clean.phase() == CleanPhase::Scanning {
            self.clean.mark_scan_cancel_requested();
        }
        true
    }

    pub fn clean_observe_scan_scroll(&mut self, offset_y: f32) {
        self.clean.observe_scan_scroll(offset_y);
    }

    pub fn clean_scan_back_to_top(&mut self) {
        self.clean.scan_back_to_top();
    }

    /// Space toggles the focused row. Without a cursor the first visible row
    /// becomes the cursor. Inspect-only, protected, ignored, and sensitive
    /// rows never enter the selection.
    pub fn clean_toggle_focused_row(&mut self) -> bool {
        let Some(id) = self
            .shell
            .focused_row(Mode::Clean)
            .or_else(|| {
                self.shell
                    .visible_row_ids(Mode::Clean)
                    .first()
                    .map(String::as_str)
            })
            .map(str::to_owned)
        else {
            return false;
        };
        self.clean_click_row(&id)
    }

    /// A stale mouse, keyboard or accessibility action must not toggle a hidden ID.
    pub fn clean_click_row(&mut self, id: &str) -> bool {
        if !self.shell.focus_visible_row(Mode::Clean, id) {
            return false;
        }
        if self.clean_ai.open() {
            if self.clean_ai.phase() != AiSubviewPhase::Review
                || self.clean_ai.showing_selected()
                || self.clean_ai.preview().is_some()
            {
                return false;
            }
            if !self.clean_ai.row(id).is_some_and(|row| row.selectable()) {
                return false;
            }
            self.retire_ai_preview();
            self.shell.select(Mode::Clean, id.to_string());
            return self.clean_ai.toggle_selected(id);
        }
        if self.clean.phase() != CleanPhase::Found {
            return false;
        }
        if self.clean.row(id).is_none() {
            return false;
        }
        self.shell.select(Mode::Clean, id.to_string());
        let checked = self.clean.toggle_selected(id);
        self.refresh_checked_rows();
        checked
    }

    /// Selects eligible recommendations in the current filter across all pages.
    pub fn clean_select_recommended(&mut self) -> usize {
        if self.clean.phase() != CleanPhase::Found {
            return self.clean.selected_count();
        }
        self.clean.select_recommended()
    }

    pub fn clean_clear_selected(&mut self) {
        self.clean.clear_selected();
        self.refresh_checked_rows();
    }

    pub fn clean_select_matching(&mut self) {
        self.clean.select_matching();
    }

    pub fn clean_show_selected(&mut self, only: bool) {
        if self.clean_ai.open()
            || self.clean.phase() != CleanPhase::Found
            || only == self.clean.selected_only()
        {
            return;
        }
        let query = self.clean.show_selected(only);
        self.shell.set_row_query(Mode::Clean, query);
        self.refresh_clean_row_ids();
    }

    pub(crate) fn refresh_checked_rows(&mut self) {
        if self.clean.selected_only() {
            self.refresh_clean_row_ids();
        }
    }

    /// The AI review subview owned by this session.
    pub fn clean_ai(&self) -> &CleanAiView {
        &self.clean_ai
    }

    /// Opens the AI review subview from the Clean surface. Opening never scans.
    pub fn clean_ai_open(&mut self) -> bool {
        #[cfg(test)]
        let gate = crate::clean::ExplicitAiHome::Unset;
        #[cfg(not(test))]
        let gate = crate::clean::explicit_ai_review_home();
        self.open_ai_with(gate)
    }

    fn open_ai_with(&mut self, gate: crate::clean::ExplicitAiHome) -> bool {
        if self.isolated_clean_scene() || self.shell.operation_id().is_some() {
            return false;
        }
        if !self.clean_ai.open_subview() {
            return false;
        }
        self.clean_ai.set_gate(gate);
        self.shell.clear_row_selection(Mode::Clean);
        self.shell.set_row_query(Mode::Clean, "");
        self.reload_clean_ai_rows();
        true
    }

    /// Closes the AI review subview and restores the Clean row projection.
    pub fn clean_ai_close(&mut self) -> bool {
        self.retire_ai_preview();
        if self.shell.operation_id().is_some() {
            return false;
        }
        if !self.clean_ai.close_subview() {
            return false;
        }
        #[cfg(test)]
        if self.ai_window {
            // Leaving the receipt returns to the existing non-dispatching
            // display fixture, never to a host-backed landing page.
            let locale = match self.locale() {
                Locale::En => "en",
                Locale::ZhCn => "zh",
            };
            assert!(
                self.install_clean_review_fixture(&format!("{locale}:empty:{}", self.text_scale()))
            );
        }
        self.reset_clean_row_view();
        true
    }

    /// Escape dismisses a scope prompt without starting the scan.
    pub fn clean_back(&mut self) -> bool {
        if self.clean_ai.open() {
            return self.clean_ai_close();
        }
        if self.clean.prompt() != CleanLandingPrompt::None {
            self.clean_cancel_prompt();
            return true;
        }
        false
    }

    /// Cycles the closed provider set the next explicit scan will use.
    pub fn clean_ai_cycle_provider(&mut self) -> bool {
        self.retire_ai_preview();
        if !self.clean_ai.open() || self.shell.operation_id().is_some() {
            return false;
        }
        self.clean_ai.cycle_provider();
        self.reload_clean_ai_rows();
        true
    }

    /// Switches the active AI section and reloads the bounded window.
    pub fn clean_ai_set_category(&mut self, category: AiCategory) -> bool {
        if !self.clean_ai.open() {
            return false;
        }
        if !self.clean_ai.set_category(category) {
            return false;
        }
        self.retire_ai_preview();
        self.reload_clean_ai_rows();
        true
    }

    /// Scans only an explicit temporary home. Unset and refused overrides do
    /// not fall back to `USERPROFILE`, `.codex`, `.claude`, or Cursor.
    pub fn clean_ai_scan(&mut self) -> bool {
        let Some(home) = self.clean_ai.home() else {
            return false;
        };
        self.clean_ai_scan_home(home.to_owned())
    }

    /// Scans one explicit temporary AI home on a worker. A real profile is
    /// refused before any provider directory is opened.
    pub fn clean_ai_scan_home(&mut self, home: PathBuf) -> bool {
        self.retire_ai_preview();
        if self.shell.operation_id().is_some() || !self.clean_ai.open() {
            return false;
        }
        let gate = crate::clean::classify_explicit_ai_review_home(
            Some(home.as_os_str()),
            &std::env::temp_dir(),
        );
        if !matches!(gate, crate::clean::ExplicitAiHome::Isolated(_)) {
            self.clean_ai.set_gate(gate);
            self.reload_clean_ai_rows();
            return false;
        }
        let provider = self.clean_ai.provider();
        let id = self.shell.begin_operation(OperationClass::ReadOnly);
        self.clean_ai.on_scan_started(home.clone());
        self.reload_clean_ai_rows();
        self.start_mail(Kind::AiScan, id, move |cancel| {
            let payload = match crate::clean::ai_scan_home(provider, &home, cancel.as_ref()) {
                Ok(observation) => CleanAiScanPayload {
                    observation: Some(observation),
                    error: None,
                },
                Err(error) => CleanAiScanPayload {
                    observation: None,
                    error: Some(error),
                },
            };
            MailEvent::CleanAiScan { id, payload }
        })
    }

    pub fn ai_preview_pending(&self) -> bool {
        self.ai_preview_job.is_some()
    }

    /// Retire only a read. The worker remains owned until joined, but its
    /// generation can no longer install authority or release a newer task.
    fn retire_ai_preview(&mut self) {
        if self.clean_ai.preview().is_some() {
            self.clean_ai.invalidate_preview();
            self.reload_clean_ai_rows();
        }
        if let Some(id) = self.ai_preview_job.take()
            && self.shell.operation_id() == Some(id)
        {
            if let Some(cancel) = &self.clean_cancel {
                cancel.request_cancel();
            }
            self.finish_clean(id);
        }
    }

    pub fn clean_ai_preview(&mut self) -> bool {
        if !self.clean_ai.open() || self.shell.operation_id().is_some() {
            return false;
        }
        if self.clean_ai.showing_selected() {
            return false;
        }
        let Some(read) = self.clean_ai.prepare_preview() else {
            return false;
        };
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let id = self.shell.begin_operation(OperationClass::ReadOnly);
        self.ai_preview_job = Some(id);
        self.start_mail(Kind::AiPreview, id, move |cancel| {
            MailEvent::CleanAiPreview {
                id,
                payload: read(cancel.as_ref()).map(Box::new).map_err(ai_failure),
            }
        })
    }

    pub fn clean_ai_select_matches(&mut self, checked: bool) -> bool {
        if !self.clean_ai.open()
            || self.clean_ai.phase() != AiSubviewPhase::Review
            || self.clean_ai.showing_selected()
            || self.clean_ai.preview().is_some()
        {
            return false;
        }
        let changed = self
            .clean_ai
            .select_matches(self.shell.filtered_row_ids(Mode::Clean), checked);
        if changed {
            self.retire_ai_preview();
        }
        changed
    }

    pub fn clean_ai_show_selected(&mut self) -> bool {
        if !self.clean_ai.open()
            || self.clean_ai.phase() != AiSubviewPhase::Review
            || self.clean_ai.total_selected_count() == 0
        {
            return false;
        }
        self.retire_ai_preview();
        self.clean_ai.show_selected();
        self.shell.memories[Mode::Clean.index()].row_query.clear();
        self.reload_clean_ai_rows();
        true
    }

    pub fn clean_ai_edit_preview(&mut self) -> bool {
        self.clean_ai_set_category(self.clean_ai.category())
    }

    /// Executes the confirmed AI plan. The gate refuses a missing or stale
    /// digest before any worker starts.
    pub fn clean_ai_confirm_execute(&mut self) -> bool {
        if self.shell.operation_id().is_some()
            || !self.clean_ai.open()
            || self.shell.mode() != Mode::Clean
            || self.shell.surface() != Surface::Mode
            || self.shell.menu_open()
            || self.shell.screen_covered()
        {
            return false;
        }
        let Some(start) = self.clean_ai.begin_execute() else {
            return false;
        };
        let id = self.shell.begin_operation(OperationClass::Mutating);
        #[cfg(test)]
        let trash = self.ai_trash.clone();
        self.start_mail(Kind::AiExecute, id, move |cancel| {
            #[cfg(test)]
            let result = crate::clean::ai_execute(
                &start.plan,
                &start.digest,
                true,
                cancel.as_ref(),
                trash
                    .as_deref()
                    .expect("AI tests require an isolated adapter"),
            );
            #[cfg(not(test))]
            let result = crate::clean::ai_execute_production(
                &start.plan,
                &start.digest,
                true,
                cancel.as_ref(),
            );
            let payload = match result {
                Ok(report) => CleanAiExecutePayload {
                    report: Some(report),
                    error: None,
                    canceled: cancel.is_cancel_requested(),
                },
                Err(error) => CleanAiExecutePayload {
                    report: None,
                    error: Some(ai_failure(error)),
                    canceled: cancel.is_cancel_requested(),
                },
            };
            MailEvent::CleanAiExecute { id, payload }
        })
    }

    /// Lists recovery bundles under the scanned home. Listing never restores.
    pub fn clean_ai_refresh_recovery(&mut self) -> bool {
        if self.shell.operation_id().is_some() || !self.clean_ai.open() {
            return false;
        }
        let Some(home) = self.clean_ai.home().map(PathBuf::from) else {
            return false;
        };
        let id = self.shell.begin_operation(OperationClass::ReadOnly);
        self.start_mail(Kind::AiRecovery, id, move |cancel| {
            let payload = match crate::clean::ai_recovery_list(&home, cancel.as_ref()) {
                Ok(list) => CleanAiRecoveryPayload {
                    list: Some(list),
                    error: None,
                },
                Err(error) => CleanAiRecoveryPayload {
                    list: None,
                    error: Some(ai_failure(error)),
                },
            };
            MailEvent::CleanAiRecovery { id, payload }
        })
    }

    /// Builds the restore plan for one recovery bundle. The plan copies no
    /// bytes and is never executed from here.
    pub fn clean_ai_restore_plan(&mut self, bundle_id: impl Into<String>) -> bool {
        if self.shell.operation_id().is_some() || !self.clean_ai.open() {
            return false;
        }
        let Some(home) = self.clean_ai.home().map(PathBuf::from) else {
            return false;
        };
        let bundle_id = bundle_id.into();
        let id = self.shell.begin_operation(OperationClass::ReadOnly);
        self.start_mail(Kind::AiRestore, id, move |cancel| {
            let payload = match crate::clean::ai_restore_plan(&home, &bundle_id, cancel.as_ref()) {
                Ok(plan) => CleanAiRestorePayload {
                    bundle_id,
                    plan: Some(plan),
                    error: None,
                },
                Err(error) => CleanAiRestorePayload {
                    bundle_id,
                    plan: None,
                    error: Some(ai_failure(error)),
                },
            };
            MailEvent::CleanAiRestore { id, payload }
        })
    }

    /// Installs the AI subview's bounded row projection for the current row
    /// query. The core row id embeds the C15 class name (`regenerable_cache`
    /// contains `regen`), so filtering raw ids would match every row of a class;
    /// the projection filters the user-visible relative path instead and hands
    /// the surviving ids to the shell table.
    fn reload_clean_ai_rows(&mut self) {
        if !self.clean_ai.open() {
            return;
        }
        let memory = &mut self.shell.memories[Mode::Clean.index()];
        let anchor = memory.take_anchor();
        memory.row_set_installs += 1;
        memory.row_ids = self.clean_ai.review_ids();
        memory.rebuild_filtered_rows(|id, query| self.clean_ai.matches_query(id, query));
        memory.restore_cursor(anchor);
    }

    fn clean_ai_enter(&mut self) -> bool {
        match self.clean_ai.phase() {
            AiSubviewPhase::Landing | AiSubviewPhase::Failed => self.clean_ai_scan(),
            AiSubviewPhase::Review => {
                self.clean_ai.preview_matches_current() || self.clean_ai_preview()
            }
            AiSubviewPhase::Scanning | AiSubviewPhase::Cleaning | AiSubviewPhase::Completed => {
                false
            }
        }
    }

    /// Wires the Found search input to the existing row query projection. The AI
    /// subview re-projects its rows through the model's path search key.
    pub fn clean_set_search(&mut self, query: impl Into<String>) -> bool {
        let query = query.into();
        if self.shell.row_query(Mode::Clean) == query {
            return false;
        }
        if self.clean_ai.open() {
            if self.clean_ai.showing_selected() || self.clean_ai.preview().is_some() {
                return false;
            }
            let memory = &mut self.shell.memories[Mode::Clean.index()];
            let anchor = memory.take_anchor();
            memory.row_query = query;
            memory.rebuild_filtered_rows(|id, query| self.clean_ai.matches_query(id, query));
            memory.restore_cursor(anchor);
        } else {
            let restoring = self.clean.selected_only();
            self.clean.filter(&query);
            self.shell.set_row_query(Mode::Clean, query);
            if restoring {
                self.refresh_clean_row_ids();
            }
        }
        true
    }

    /// Cycles report/name/size order and refreshes the bounded window.
    pub fn clean_cycle_sort(&mut self) -> bool {
        if self.clean_ai.open() || self.clean.phase() != CleanPhase::Found {
            return false;
        }
        self.clean.cycle_sort();
        self.refresh_clean_row_ids();
        true
    }

    /// A page change affects only the active list, never its checked IDs.
    pub fn scroll_rows(&mut self, delta: isize) -> bool {
        let mode = self.shell.mode();
        if self.shell.surface() != Surface::Mode
            || self.shell.menu_open()
            || self.shell.screen_covered()
        {
            return false;
        }
        let active = match mode {
            Mode::Clean if self.clean_ai.open() => self.clean_ai.phase() == AiSubviewPhase::Review,
            Mode::Clean => {
                self.clean.phase() == CleanPhase::Found || self.clean.execution().is_some()
            }
            Mode::Software | Mode::Analyze | Mode::Optimize => true,
            Mode::Status => false,
        };
        let start = self.shell.row_window_start(mode);
        let changed = active
            && self
                .shell
                .set_row_window_start(mode, start.saturating_add_signed(delta));
        if changed && mode == Mode::Analyze {
            self.sync_analyze_focus();
        }
        changed
    }

    pub fn hidden_selection_count(&self) -> usize {
        let mode = self.shell.mode();
        let query = self.shell.row_query(mode);
        match mode {
            Mode::Clean if self.clean_ai.open() => {
                let ai = &self.clean_ai;
                if ai.showing_selected() {
                    return ai.total_selected_count() - self.shell.filtered_row_ids(mode).len();
                }
                if query.is_empty() {
                    return ai.total_selected_count() - ai.selected_count();
                }
                let matching = ai
                    .selection_for(ai.category())
                    .iter()
                    .filter(|id| ai.matches_query(id, query))
                    .count();
                ai.total_selected_count() - matching
            }
            Mode::Clean if !query.is_empty() => {
                self.clean.selected_count()
                    - self
                        .clean
                        .groups()
                        .iter()
                        .map(|group| group.selected_count)
                        .sum::<usize>()
            }
            Mode::Software => self.hidden_updates,
            Mode::Analyze => self.analyze_window.as_ref().map_or(0, |window| {
                let board = window.board();
                let matching = if window.largest_active() {
                    window
                        .child_ids()
                        .iter()
                        .filter(|id| board.is_checked(**id))
                        .count()
                } else {
                    board.checked_in_folder(window.parent_id())
                };
                board.checked_count() - matching
            }),
            Mode::Optimize => self
                .optimize_batch
                .selected
                .iter()
                .filter(|id| !self.shell.filtered_row_ids(mode).contains(id))
                .count(),
            _ => 0,
        }
    }

    pub(crate) fn isolated_clean_scene(&self) -> bool {
        #[cfg(all(test, windows))]
        if self.clean_receipt.is_some() {
            return true;
        }
        self.clean.native_fixture().is_some()
    }

    pub fn clean_can_edit_protection(&self) -> bool {
        self.shell.operation_id().is_none()
            && !self.protection_pending()
            && !self.protection_session_only()
    }

    pub fn clean_preview_selection(&mut self) -> bool {
        if !self.clean_can_edit_protection() || self.clean_ai.open() {
            return false;
        }
        let generation = self.next_generation();
        let Some(request) = self.clean.start_validation(generation) else {
            return false;
        };
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.start_clean_validation(generation, request)
    }

    /// Executes only when the stored preview still matches the selection.
    pub fn clean_confirm_execute(&mut self) -> bool {
        if self.clean.preview_matches_current()
            && !matches!(self.confirmation(), Some(Confirmation::Clean(_)))
        {
            return false;
        }
        self.clean_confirm_execute_with(Self::spawn_clean_execute)
    }

    fn clean_confirm_execute_with(
        &mut self,
        dispatch: impl FnOnce(&mut Self, CleanExecutionStart) -> bool,
    ) -> bool {
        if !self.clean_can_edit_protection() {
            return false;
        }
        let Some(start) = self.clean.begin_execute() else {
            return false;
        };
        dispatch(self, start)
    }

    /// Retries the accepted scope. A failed global scan asks again first.
    pub fn clean_rescan(&mut self) -> bool {
        match self.clean.last_scope() {
            Some(CleanScope::Project | CleanScope::All) => self.request_project_scan(),
            Some(CleanScope::Downloads) => {
                self.start_clean_scan(CleanScope::Downloads, Vec::new(), false)
            }
            Some(CleanScope::Global) => {
                self.clean.reset_to_landing();
                self.clean.require_global_confirmation();
                false
            }
            None => false,
        }
    }

    /// F9 belongs to the ordinary Clean page, not an overlay or the AI review.
    pub fn request_project_rows(&mut self) -> bool {
        self.shell.mode() == Mode::Clean
            && self.shell.surface() == Surface::Mode
            && !self.shell.menu_open()
            && !self.shell.screen_covered()
            && !self.clean_ai.open()
            && self.request_project_scan()
    }

    fn request_project_scan(&mut self) -> bool {
        if self.shell.operation_id().is_some()
            || self.clean.prompt() == CleanLandingPrompt::ConfirmGlobal
            || !self.clean.selected_scope().uses_projects()
        {
            return false;
        }
        let roots: Vec<PathBuf> = self
            .shell
            .scan_roots()
            .iter()
            .filter(|root| !root.is_empty())
            .map(PathBuf::from)
            .collect();
        if roots.is_empty() {
            if self.clean.phase() == CleanPhase::Landing && !self.isolated_clean_scene() {
                self.clean
                    .require_root(devsweep_core::scan_preferences::scan_root_suggestions());
            }
            return false;
        }
        self.start_clean_scan(self.clean.selected_scope(), roots, false)
    }

    fn start_clean_scan(
        &mut self,
        scope: CleanScope,
        roots: Vec<PathBuf>,
        confirmed_global: bool,
    ) -> bool {
        if self.isolated_clean_scene() {
            return false;
        }
        if self.shell.operation_id().is_some() {
            return false;
        }
        let Some(options) =
            crate::clean_workbench::clean_scan_options(scope, confirmed_global, roots)
        else {
            self.clean
                .require_root(devsweep_core::scan_preferences::scan_root_suggestions());
            return false;
        };
        let id = self.shell.begin_operation(OperationClass::ReadOnly);
        self.shell.clear_clean_review_stale();
        self.clean.on_scan_started(scope);
        self.clean.filter("");
        self.shell.set_row_query(Mode::Clean, "");
        self.clean
            .set_effective_scope(if scope == CleanScope::All && !options.include_global {
                CleanScope::Project
            } else {
                scope
            });
        self.refresh_clean_row_ids();
        let progress = Arc::new(Mutex::new(CleanScanProgress::default()));
        self.clean_progress = Some((id, Arc::clone(&progress)));
        self.start_mail(Kind::CleanScan, id, move |cancel| {
            let payload = if scope == CleanScope::Downloads {
                crate::clean_workbench::scan_download_rows_with_progress(&cancel, &mut |latest| {
                    progress.lock().unwrap().merge_from(&latest);
                })
            } else {
                scan_clean_rows(&options, &cancel, &mut |latest| {
                    progress.lock().unwrap().merge_from(&latest);
                })
            };
            MailEvent::CleanScan { id, payload }
        })
    }

    fn spawn_clean_execute(&mut self, start: CleanExecutionStart) -> bool {
        if self.clean.native_fixture().is_some() {
            return false;
        }
        let id = self.shell.begin_operation(OperationClass::Mutating);
        #[cfg(all(test, windows))]
        if let Some(receipt) = self.clean_receipt.clone() {
            return self.start_mail(Kind::CleanExecute, id, move |cancel| {
                MailEvent::CleanExecute {
                    id,
                    payload: receipt.execute(start, &cancel),
                }
            });
        }
        self.start_mail(Kind::CleanExecute, id, move |cancel| {
            let payload =
                execute_clean_plan(&start.saved_plan, start.selected, &start.digest, &cancel);
            MailEvent::CleanExecute { id, payload }
        })
    }

    fn clean_enter(&mut self) -> bool {
        match self.clean.phase() {
            CleanPhase::Landing => match self.clean.prompt() {
                CleanLandingPrompt::None => {
                    let _ = self.clean_start_selected_scope();
                    true
                }
                CleanLandingPrompt::RootRequired => false,
                // Enter on a focused button clicks it. Shell Enter is not consent.
                CleanLandingPrompt::ConfirmGlobal => true,
            },
            CleanPhase::Found => {
                if !self.clean.reviewing() {
                    self.clean.begin_review();
                    true
                } else {
                    self.clean.preview_matches_current() || self.clean_preview_selection()
                }
            }
            CleanPhase::Failed => self.clean_rescan(),
            CleanPhase::Scanning
            | CleanPhase::AllClean
            | CleanPhase::Cleaning
            | CleanPhase::Completed => false,
        }
    }

    fn reset_clean_row_view(&mut self) {
        if self.clean_ai.open() {
            return;
        }
        self.shell.clear_row_selection(Mode::Clean);
        self.shell.set_row_query(Mode::Clean, "");
        self.clean.filter("");
        self.refresh_clean_row_ids();
    }

    fn accept_clean_scan(&mut self, payload: CleanScanPayload) {
        if payload.plan.is_some() {
            self.shell.memories[Mode::Clean.index()].review = Review::Valid;
        }
        self.clean.on_scan_result(payload);
        self.refresh_clean_row_ids();
    }

    fn refresh_clean_row_ids(&mut self) {
        // The two workbenches retain their own results but share one row window.
        if self.clean_ai.open() {
            return;
        }
        let ids = match self.clean.execution() {
            Some(execution) => execution
                .groups
                .iter()
                .flat_map(|group| &group.outcomes)
                .map(|outcome| outcome.target_id.as_str().to_owned())
                .collect(),
            None if self.clean.selected_only() => self
                .clean
                .row_ids()
                .iter()
                .filter(|id| self.clean.is_selected(id))
                .cloned()
                .collect(),
            None => self.clean.row_ids().to_vec(),
        };
        self.shell.set_row_ids(Mode::Clean, ids);
    }

    /// Each launch owns a distinct generation-tagged slot. Phase changes and
    /// snapshots merge separately; trailing coalesced snapshots flush at `now`.
    fn sync_clean_progress_at(&mut self, now: std::time::Instant) -> bool {
        let Some((slot_id, progress)) = self.clean_progress.as_ref() else {
            return self.clean.flush_pending_progress_at(now);
        };
        if self.shell.operation_id() != Some(*slot_id) {
            return false;
        }
        let latest = progress.lock().unwrap().clone();
        self.clean.on_scan_progress_at(latest, now)
    }

    #[cfg(test)]
    pub(crate) fn clean_progress_slot_for_test(&self) -> Arc<Mutex<CleanScanProgress>> {
        self.clean_progress
            .as_ref()
            .expect("active clean scan progress slot")
            .1
            .clone()
    }

    fn finish_clean(&mut self, id: u64) {
        if self.ai_preview_job == Some(id) {
            self.ai_preview_job = None;
        }
        self.clean_cancel = None;
        self.clean_progress = None;
        self.shell.finish_operation(id);
    }

    fn apply_clean_mail(&mut self, event: MailEvent) -> bool {
        let id = match &event {
            MailEvent::CleanScan { id, .. }
            | MailEvent::CleanExecute { id, .. }
            | MailEvent::CleanAiScan { id, .. }
            | MailEvent::CleanAiPreview { id, .. }
            | MailEvent::CleanAiExecute { id, .. }
            | MailEvent::CleanAiRecovery { id, .. }
            | MailEvent::CleanAiRestore { id, .. } => *id,
            _ => return false,
        };
        if self.shell.operation_id() != Some(id) {
            self.shell.reject_result();
            return false;
        }
        // A stop can arrive between worker return and receipt delivery.
        let stop_requested = self
            .clean_cancel
            .as_ref()
            .is_some_and(|flag| flag.is_cancel_requested());
        self.finish_clean(id);
        match event {
            MailEvent::CleanScan { payload, .. } => self.accept_clean_scan(payload),
            MailEvent::CleanExecute { mut payload, .. } => {
                payload.canceled |= stop_requested;
                self.clean.on_execute_result(payload);
                if self.clean.execution().is_some() {
                    self.reset_clean_row_view();
                }
                if let Some(entry) = self.clean.history_entry(self.locale()) {
                    self.shell.push_history(vec![entry]);
                }
            }
            MailEvent::CleanAiScan { payload, .. } => {
                self.clean_ai.on_scan_result(payload);
                self.reload_clean_ai_rows();
            }
            MailEvent::CleanAiPreview { payload, .. } => {
                self.clean_ai
                    .on_preview_result(payload.map(|preview| *preview));
                if self.clean_ai.preview_matches_current() {
                    self.shell.memories[Mode::Clean.index()].row_query.clear();
                    self.reload_clean_ai_rows();
                }
            }
            MailEvent::CleanAiExecute { payload, .. } => {
                self.clean_ai.on_execute_result(payload);
                if let Some(entry) = self.clean_ai.history_entry(self.locale()) {
                    self.shell.push_history(vec![entry]);
                }
            }
            MailEvent::CleanAiRecovery { payload, .. } => self.clean_ai.on_recovery_result(payload),
            MailEvent::CleanAiRestore { payload, .. } => self.clean_ai.on_restore_result(payload),
            MailEvent::Completion { .. } | MailEvent::Lifecycle { .. } => unreachable!(),
        }
        true
    }

    /// Applies an external protection-list replacement and re-derives the
    /// read-only row projection from it.
    pub fn set_protections(&mut self, paths: Vec<String>) {
        if self.clean.phase() == CleanPhase::Scanning && self.shell.protections() != paths {
            self.clean_request_cancel();
        }
        self.shell.set_protections(paths.clone());
        self.clean.set_protected_paths(paths);
        self.clean.invalidate_review();
        self.refresh_clean_row_ids();
    }

    /// The focused Clean row id, if any cursor exists.
    #[cfg(test)]
    pub fn clean_focused_row_id(&self) -> Option<String> {
        self.shell.focused_row(Mode::Clean).map(str::to_string)
    }

    /// Toggles one row's ignore state. The row stays visible as inspect-only
    /// and leaves the selection and the recommendation. Returns the new state.
    pub fn clean_toggle_row_ignored(&mut self, id: &str) -> bool {
        let ignored = self.clean.toggle_ignored(id).unwrap_or_default();
        self.refresh_checked_rows();
        ignored
    }

    pub fn save_scan_roots(&mut self) -> Result<(), StoreError> {
        let Some(files) = self.files.clone() else {
            return Err(StoreError::Unavailable);
        };
        if self.scan_blocked {
            return Err(StoreError::Blocked);
        }
        let roots = match preferences::save_scan_roots(
            &files,
            &self.committed_scan_roots,
            self.shell.scan_roots(),
        ) {
            Err(StoreError::ScanRootsChanged) => {
                let latest = preferences::read_scan_roots(&files)?;
                self.shell.scan_roots = latest.clone();
                self.committed_scan_roots = latest;
                return Err(StoreError::ScanRootsChanged);
            }
            result => result?,
        };
        self.committed_scan_roots = roots.clone();
        self.shell.scan_roots = roots;
        Ok(())
    }

    fn draft_desktop_dirty(&self) -> bool {
        self.draft.close_to_tray == self.draft.committed.close_behavior.is_exit()
            || self.draft.theme != self.draft.committed.theme
            || self.draft.font != self.draft.committed.font
            || self.draft.text_scale_percent != self.draft.committed.text_scale_percent
            || self.draft.motion != self.draft.committed.motion
    }
}

/// Keeps every listed drive and appends an explicit folder that is not already there.
fn merge_analyze_roots(
    mut drives: Vec<AnalyzeRootChoice>,
    extras: Vec<AnalyzeRootChoice>,
) -> Vec<AnalyzeRootChoice> {
    for choice in extras {
        let key = analyze_choice_key(&choice);
        if key.is_empty() {
            continue;
        }
        let present = drives
            .iter()
            .any(|existing| analyze_choice_key(existing) == key);
        if !present {
            drives.push(choice);
        }
    }
    drives
}

fn analyze_choice_key(choice: &AnalyzeRootChoice) -> String {
    choice
        .normalized
        .clone()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| choice.input.clone())
}

#[cfg(test)]
pub(crate) mod software_tests;

#[cfg(test)]
static SUPPORT_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
fn delay_support_io() {
    let ms = SUPPORT_DELAY_MS.load(std::sync::atomic::Ordering::Relaxed);
    if ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

#[cfg(test)]
mod tests {
    pub(super) mod support;

    use std::{
        env, fs,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant},
    };

    use super::*;

    #[test]
    fn doctor_session_copies_only_the_current_completed_core_report() {
        use devsweep_core::doctor::{CheckStatus, DoctorCheck, DoctorReport};
        let mut session = Session::unbacked();
        session.open_settings();
        session.open_diagnostics();
        let BackgroundJob::Doctor {
            generation,
            language,
        } = session.take_jobs().pop().unwrap()
        else {
            panic!("diagnostic read")
        };
        let report = DoctorReport {
            checks: vec![DoctorCheck {
                id: "audit.clean".into(),
                status: CheckStatus::Unsupported,
                reason: "permission_unknown",
                next_step: "review_permissions",
                value: None,
                exists: Some(true),
            }],
        };
        let expected = report.text(language);
        assert!(session.diagnostics_text().is_none());
        assert!(session.apply_job(JobResult::Doctor {
            generation,
            report: Some(report.clone())
        }));
        assert_eq!(
            session.diagnostics_text().as_deref(),
            Some(expected.as_str())
        );
        session.apply_key(NavKey::Escape);
        assert_eq!(session.shell().surface(), Surface::Settings);
        session.open_diagnostics();
        assert!(!session.apply_job(JobResult::Doctor {
            generation,
            report: Some(report)
        }));
        assert!(session.diagnostics_text().is_none());
    }

    #[test]
    fn support_save_serializes_explicit_snapshots_and_preserves_newer_edits() {
        let root = env::temp_dir().join(format!("devsweep-support-save-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let files = PreferenceFiles::new(root.join("settings"), root.join("protected.json"));
        let mut session = Session::launch(files.clone());
        session.enable_background_jobs();
        session.open_settings();
        session.set_theme(DesktopTheme::Light);
        assert!(session.save_settings().unwrap());
        let mut jobs = session.take_jobs();
        assert_eq!(jobs.len(), 1, "Save must queue, not write on the UI thread");
        assert!(!files.settings_dir.exists());
        session.set_theme(DesktopTheme::Dark);
        session.set_text_scale(110);
        assert!(session.save_settings().unwrap());
        assert!(session.take_jobs().is_empty());
        session.set_text_scale(125);
        session.apply_key(NavKey::Escape);
        preferences::save_desktop_patch(
            &files,
            DesktopPatch::Motion {
                value: DesktopMotion::Reduced,
            },
        )
        .unwrap();
        assert!(session.apply_job(jobs.pop().unwrap().run()));
        assert_eq!(session.theme(), DesktopTheme::Dark);
        assert_eq!(session.text_scale(), 125);
        assert_eq!(session.motion(), DesktopMotion::Reduced);
        let next = session.take_jobs().pop().unwrap();
        assert!(session.apply_job(next.run()));
        let restored = Session::launch(files);
        assert_eq!(restored.theme(), DesktopTheme::Dark);
        assert_eq!(restored.text_scale(), 110);
        assert_eq!(restored.motion(), DesktopMotion::Reduced);
        assert!(session.settings_dirty());
        assert_eq!(session.text_scale(), 125);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn support_save_retry_does_not_resubmit_the_completed_desktop_patch() {
        let root = env::temp_dir().join(format!("devsweep-support-retry-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let files = PreferenceFiles::new(root.join("settings"), root.join("protected.json"));
        let mut session = Session::launch(files.clone());
        session.enable_background_jobs();
        session.set_locale(Locale::ZhCn);
        session.set_theme(DesktopTheme::Light);
        session.save_settings().unwrap();
        assert!(!session.save_settings().unwrap());
        assert_eq!(session.request_window_close(false), WindowClose::Wait);
        let blocked = files.settings_dir.join("presentation-v1.lock");
        fs::create_dir_all(&blocked).unwrap();
        session.dispatch_queued();
        session.finish_workers();
        assert!(session.settings_dirty());
        assert!(session.save_feedback().contains("未保存"));
        assert_eq!(Session::launch(files.clone()).theme(), DesktopTheme::Light);
        fs::remove_dir(blocked).unwrap();
        preferences::save_desktop_patch(
            &files,
            DesktopPatch::Theme {
                value: DesktopTheme::System,
            },
        )
        .unwrap();
        session.save_settings().unwrap();
        session.dispatch_queued();
        session.finish_workers();
        assert!(!session.settings_dirty());
        assert!(!session.workers_pending());
        let restored = Session::launch(files);
        assert_eq!(restored.locale(), Locale::ZhCn);
        assert_eq!(restored.theme(), DesktopTheme::System);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn partial_save_rebases_concurrent_untouched_fields_before_retry() {
        let mut session = Session::unbacked();
        session.draft.font = DesktopFont::Installed {
            family: "Consolas".to_string(),
        };
        session.draft.text_scale_percent = 125;
        let mut saved = session.draft.committed.clone();
        saved.font = session.draft.font.clone();
        saved.theme = DesktopTheme::Light;
        saved.motion = DesktopMotion::Reduced;
        // The font patch succeeded; a later scale patch may fail. Concurrent
        // theme/motion changes must already be rebased for the next Save.
        let submitted = session.draft.clone();
        let mut completed = settings::Completed {
            font: true,
            ..Default::default()
        };
        session
            .draft
            .commit_desktop(saved.clone(), &submitted, &completed);
        assert_eq!(session.draft.font, saved.font);
        assert_eq!(session.draft.theme, saved.theme);
        assert_eq!(session.draft.motion, saved.motion);
        assert_eq!(session.draft.text_scale_percent, 125);
        assert_ne!(session.draft.text_scale_percent, saved.text_scale_percent);
        assert!(session.draft_desktop_dirty());
        saved.text_scale_percent = 125;
        completed.scale = true;
        session.draft.commit_desktop(saved, &submitted, &completed);
        assert!(!session.draft_desktop_dirty());
    }

    #[test]
    fn support_queries_do_not_filter_the_underlying_workbench() {
        let mut session = Session::unbacked();
        session.set_search_query("target".into());
        session.open_menu_item(2);
        assert_eq!(session.search_query(), "");
        session.set_search_query("PYTEST".into());
        let rules = session.support_rows();
        assert!(
            rules
                .iter()
                .any(|row| row.contains("python.pytest_cache") && row.contains("Recycle Bin"))
        );
        assert!(
            rules
                .iter()
                .all(|row| row.to_lowercase().contains("pytest"))
        );
        session.open_menu_item(1);
        assert_eq!(session.search_query(), "");
        session.shell.protections = vec![
            "C:\\workspace\\node".into(),
            "C:\\workspace\\测试 folder".into(),
        ];
        session.set_search_query("测试".into());
        assert_eq!(session.support_rows(), ["C:\\workspace\\测试 folder"]);
        session.open_menu_item(3);
        session.set_search_query("operation".into());
        session.open_menu_item(2);
        assert_eq!(session.search_query(), "PYTEST");
        session.set_locale(Locale::ZhCn);
        assert!(
            session
                .support_rows()
                .iter()
                .any(|row| row.contains("回收站"))
        );
        session.open_menu_item(1);
        assert_eq!(session.search_query(), "测试");
        session.open_menu_item(3);
        assert_eq!(session.search_query(), "operation");
        session.apply_key(NavKey::Escape);
        assert_eq!(session.search_query(), "target");
    }

    #[test]
    fn shared_search_restores_each_modes_query_across_routes_and_settings() {
        let mut session = Session::unbacked();
        let queries = [
            (Mode::Clean, "cache"),
            (Mode::Software, "editor"),
            (Mode::Optimize, "image_"),
            (Mode::Status, "rust"),
        ];
        for (mode, query) in queries {
            session.show_mode(mode);
            assert_eq!(session.search_query(), "");
            session.set_search_query(query.to_string());
        }
        for (mode, query) in queries.into_iter().rev() {
            session.show_mode(mode);
            assert_eq!(session.search_query(), query);
            // Style/label changes notify the field observer without an edit.
            session.set_search_query(session.search_query().to_string());
            session.open_settings();
            assert_eq!(session.search_query(), query);
            session.apply_key(NavKey::Escape);
            assert_eq!(session.search_query(), query);
        }
        session.show_mode(Mode::Analyze);
        session.set_search_query("stale input".to_string());
        assert_eq!(session.search_query(), "");
        session.show_mode(Mode::Clean);
        assert_eq!(session.search_query(), "cache");
    }

    #[test]
    fn analyze_up_returns_to_the_parent_folder_without_rescanning() {
        let root =
            std::env::temp_dir().join(format!("devsweep-gpui-analyze-up-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("inner")).expect("inner");
        std::fs::write(root.join("inner").join("keep.bin"), b"keep").expect("file");
        std::fs::write(root.join("outside.bin"), b"outside").expect("sibling file");

        let mut session = Session::unbacked();
        session.show_mode(Mode::Analyze);
        assert!(session.analyze_open_isolated_root(root.clone()));
        assert!(!session.analyze_can_go_up(), "the scan root has no parent");
        let inner = session
            .analyze_window()
            .expect("window")
            .snapshot()
            .nodes
            .iter()
            .find(|node| node.name == "inner")
            .map(|node| node.id)
            .expect("inner node");
        let sibling = session.analyze_window().unwrap().first_file_id().unwrap();
        session.analyze_mark(sibling, false);
        assert!(session.focus_visible_row(&inner.to_string()));
        session.apply_key(NavKey::Enter);
        assert!(session.take_jobs().is_empty());
        assert_eq!(session.analyze_board().unwrap().recycle_ids(), [sibling]);
        assert!(session.confirmation().is_none());
        assert_eq!(session.analyze_window().expect("window").parent_id(), inner);
        assert!(session.analyze_can_go_up());

        let snapshot_before = session.analyze_window().expect("window").snapshot().clone();
        assert!(session.analyze_go_up());
        let window = session.analyze_window().expect("window");
        assert_ne!(window.parent_id(), inner);
        assert_eq!(window.snapshot(), &snapshot_before, "Up must not rescan");
        assert_eq!(window.board().list_selection(), Some(inner));
        assert_eq!(window.board().recycle_ids(), [sibling]);
        assert!(!session.analyze_can_go_up());
        assert!(!session.analyze_go_up());
        assert!(root.join("inner").join("keep.bin").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn window_jobs_queue_slow_reads_and_drop_superseded_results() {
        let mut session = Session::unbacked();
        session.enable_background_jobs();

        // Status: Enter queues one snapshot job instead of sampling inline.
        session.show_mode(Mode::Status);
        session.apply_key(NavKey::Enter);
        assert!(session.status_sampling());
        assert!(session.status_snapshot().is_none());
        let jobs = session.take_jobs();
        assert_eq!(jobs.len(), 1);
        let BackgroundJob::StatusSnapshot { generation } = jobs[0] else {
            panic!("expected a status job");
        };
        // A second Enter while sampling does not queue a duplicate collector.
        session.apply_key(NavKey::Enter);
        assert!(session.take_jobs().is_empty());
        // A stale generation is dropped; the live one applies.
        assert!(!session.apply_job(JobResult::StatusSnapshot {
            generation: generation + 99,
            result: Err("stale".to_string()),
        }));
        assert!(session.status_sampling());
        assert!(session.apply_job(JobResult::StatusSnapshot {
            generation,
            result: Err("snapshot_unavailable".to_string()),
        }));
        assert!(!session.status_sampling());
        assert!(
            session
                .status_lines()
                .iter()
                .any(|line| line.contains("snapshot_unavailable"))
        );

        // Analyze: a listed root queues a cancellable walk; Escape cancels it
        // and a late result installs nothing.
        let root = std::env::temp_dir();
        session.show_mode(Mode::Analyze);
        session.offer_analyze_roots(std::slice::from_ref(&root));
        assert!(session.analyze_open_listed(0));
        assert!(session.analyze_window().is_none());
        // The listed root is stored in normalized form: lowercase, forward
        // slashes, and no trailing separator. `temp_dir()` keeps the raw
        // Windows spelling, including its trailing separator.
        let expected = session.analyze_roots[0]
            .normalized
            .clone()
            .expect("normalized temp root");
        assert_eq!(
            session.analyze_scanning(),
            Some(std::path::Path::new(&expected))
        );
        let jobs = session.take_jobs();
        let Some(BackgroundJob::AnalyzeScan {
            generation, cancel, ..
        }) = jobs.into_iter().next()
        else {
            panic!("expected an analyze job");
        };
        session.apply_key(NavKey::Escape);
        assert!(session.analyze_scanning().is_none());
        assert!(devsweep_core::process::CancelObserver::is_cancel_requested(
            cancel.as_ref()
        ));
        assert!(!session.apply_job(JobResult::AnalyzeScan {
            generation,
            result: Err("late".to_string()),
        }));
        assert!(session.analyze_window().is_none());
    }

    #[test]
    fn software_icons_are_text_first_single_flight_and_ignore_refreshed_evidence() {
        use crate::software_icons::{IconRequest, IconResult};
        let mut inventory: devsweep_core::software::SoftwareInventoryV1 =
            serde_json::from_str(include_str!(
                "../../crates/devsweep-core/tests/fixtures/software/inventory-evidence.json"
            ))
            .expect("fixture");
        let id = inventory.entries[0].id.clone();
        let old_evidence = inventory.entries[0].icon.clone().expect("icon");
        let mut session = Session::unbacked();
        session.show_mode(Mode::Software);
        session
            .software_review
            .open_inventory(inventory.clone(), Locale::En);
        session.sync_software_rows();
        session.enable_background_jobs();
        assert_eq!(
            session.software_review.item_count(),
            1,
            "text is installed before an icon is queued"
        );
        assert!(session.software_icon(&id).is_none());
        session.software_prepare_icons();
        let jobs = session.take_jobs();
        let [
            BackgroundJob::SoftwareIcons {
                generation,
                cache_generation,
                requests,
            },
        ] = jobs.as_slice()
        else {
            panic!("one icon job");
        };
        assert_eq!(requests.len(), 1);
        session.software_prepare_icons();
        assert!(
            session.take_jobs().is_empty(),
            "only one icon loader may be active"
        );
        inventory.entries[0].icon.as_mut().expect("icon").index = 2;
        crate::software_review::seal_inventory(&mut inventory).expect("seal");
        session
            .software_review
            .open_inventory(inventory, Locale::En);
        session.software_prepare_icons();
        assert!(
            session.take_jobs().is_empty(),
            "refresh waits for the previous bounded batch"
        );
        assert!(!session.apply_job(JobResult::SoftwareIcons {
            generation: *generation,
            cache_generation: *cache_generation,
            results: vec![IconResult {
                request: IconRequest {
                    id: id.clone(),
                    evidence: old_evidence
                },
                pixels: Some(image::RgbaImage::new(1, 1))
            }]
        }));
        assert!(
            session.software_icon(&id).is_none(),
            "obsolete pixels cannot replace refreshed evidence"
        );
        session.software_prepare_icons();
        assert_eq!(
            session.take_jobs().len(),
            1,
            "new evidence is retried after old work settles"
        );
    }

    #[test]
    fn related_directory_jobs_are_read_only_and_canceled_when_focus_changes() {
        let mut inventory: devsweep_core::software::SoftwareInventoryV1 =
            serde_json::from_str(include_str!(
                "../../crates/devsweep-core/tests/fixtures/software/inventory-evidence.json"
            ))
            .expect("fixture");
        // A real ARP-shaped manual entry remains inspectable without uninstall authority.
        let identity = devsweep_core::software::SoftwareIdentity::Arp {
            hive: devsweep_core::software::RegistryHive::CurrentUser,
            view: devsweep_core::software::RegistryView::Registry64,
            subkey: "ReadOnlyDirectoryFixture".to_string(),
        };
        let id = crate::software_review::entry_id(&identity).expect("ARP id");
        inventory.entries[0].identity = identity;
        inventory.entries[0].id = id.clone();
        inventory.entries[0].eligibility = devsweep_core::software::SoftwareEligibility {
            state: devsweep_core::software::SoftwareEligibilityState::Manual,
            reason: devsweep_core::software::SoftwareEligibilityReason::RegistryOnlyManual,
        };
        crate::software_review::seal_inventory(&mut inventory).expect("seal");
        let mut session = Session::unbacked();
        session.show_mode(Mode::Software);
        session
            .software_review
            .open_inventory(inventory.clone(), Locale::ZhCn);
        session.sync_software_rows();
        session.select_mode_row(Mode::Software, id.clone());
        session.software_preview_related(&id);
        assert!(session.software_review.pending_id().is_none());
        assert_eq!(session.software_review.executor_calls(), 0);
        let jobs = session.take_jobs();
        let [
            BackgroundJob::SoftwareRelated {
                generation,
                inventory: supplied,
                id: requested,
                cancel,
            },
        ] = jobs.as_slice()
        else {
            panic!("read-only related directory job");
        };
        assert_eq!(supplied.as_ref(), &inventory);
        assert_eq!(requested, &id);
        session.select_mode_row(Mode::Software, "another-row");
        assert!(cancel.is_cancel_requested());
        assert!(session.software_review.related().is_none());
        assert!(!session.apply_job(JobResult::SoftwareRelated {
            generation: *generation,
            id,
            result: Ok(devsweep_core::software::SoftwareLeftoverPreviewV1 {
                version: 1,
                apps: Vec::new()
            })
        }));
        let source = crate::source_lf(include_str!("shell.rs"));
        let branch = source
            .split("Self::SoftwareRelated {")
            .nth(1)
            .expect("related job")
            .split("Self::SoftwareHost {")
            .next()
            .expect("branch");
        assert!(branch.contains("discover_software_leftovers("));
        for forbidden in [
            "plan_software_leftovers(",
            "execute_software_leftovers(",
            "build_selection_plan(",
            "audit::",
        ] {
            assert!(
                !branch.contains(forbidden),
                "read-only job must not use {forbidden}"
            );
        }
    }

    #[test]
    fn terminal_inventory_start_failure_allows_retry_without_leaving_software() {
        let mut session = Session::unbacked();
        session.enable_background_jobs();
        session.show_mode(Mode::Software);
        session.refuse_worker_start();
        session.dispatch_queued();
        assert!(!session.software_review().loading());
        assert!(!session.background_busy());
        session.software_refresh();
        assert!(session.software_review().loading());
        assert!(matches!(
            session.take_jobs().as_slice(),
            [BackgroundJob::SoftwareHost { .. }]
        ));
    }

    #[test]
    fn software_workspace_loads_once_preserves_navigation_and_rejects_stale_jobs() {
        use crate::workbench::SoftwareSegment;
        if SoftwareReview::has_fixture(SoftwareSegment::Uninstall)
            || SoftwareReview::has_fixture(SoftwareSegment::Startup)
        {
            return;
        }
        let mut session = Session::unbacked();
        session.enable_background_jobs();
        session.show_mode(Mode::Software);
        assert_eq!(
            session.software_review.segment(),
            Some(SoftwareSegment::Uninstall)
        );
        let jobs = session.take_jobs();
        assert_eq!(jobs.len(), 1);
        let BackgroundJob::SoftwareHost {
            generation: old_generation,
            segment,
            ..
        } = &jobs[0]
        else {
            panic!("expected initial inventory");
        };
        assert_eq!(*segment, SoftwareSegment::Uninstall);
        session.software_open_segment(SoftwareSegment::Uninstall);
        session.show_mode(Mode::Software);
        assert!(
            session.take_jobs().is_empty(),
            "same tab/route must not reload"
        );
        session.software_open_segment(SoftwareSegment::Startup);
        assert!(!session.apply_job(JobResult::SoftwareHost {
            generation: *old_generation,
            load: None
        }));
        let jobs = session.take_jobs();
        assert_eq!(jobs.len(), 1);
        let BackgroundJob::SoftwareHost {
            generation,
            segment,
            ..
        } = &jobs[0]
        else {
            panic!("startup job");
        };
        assert_eq!(*segment, SoftwareSegment::Startup);
        assert!(session.apply_job(JobResult::SoftwareHost {
            generation: *generation,
            load: Some(crate::software_review::SoftwareHostLoad::Startup(
                devsweep_core::software::SoftwareStartupListV1 {
                    version: 1,
                    observed_at_unix_ms: 0,
                    sources: Vec::new(),
                    entries: Vec::new(),
                }
            ))
        }));
        session.software_set_query("retained query");
        session.software_cycle_filter();
        assert_eq!(
            session.software_review.filter(),
            crate::software_review::SoftwareFilter::All
        );
        session.open_settings();
        session.apply_key(NavKey::Escape);
        assert_eq!(session.software_review.query(), "retained query");
        session.show_mode(Mode::Optimize);
        session.apply_key(NavKey::Escape);
        assert_eq!(
            session.software_review.segment(),
            Some(SoftwareSegment::Startup)
        );
        session.show_mode(Mode::Software);
        assert!(
            session.take_jobs().is_empty(),
            "return must retain loaded segment"
        );
        assert!(
            session.shell.filtered_row_ids(Mode::Software).is_empty(),
            "no landing identities in empty list"
        );
        session.software_refresh();
        assert_eq!(session.take_jobs().len(), 1, "explicit refresh reloads");
        session.software_open_segment(SoftwareSegment::Leftovers);
        assert_eq!(
            session.software_review.segment(),
            Some(SoftwareSegment::Startup)
        );
        assert!(
            session
                .workbench_review
                .lines()
                .iter()
                .any(|line| line == crate::copy::software_leftovers_unavailable(Locale::En))
        );
    }

    #[test]
    fn software_empty_review_never_recreates_navigation_rows() {
        use crate::workbench::SoftwareSegment;
        let mut session = Session::unbacked();
        session.show_mode(Mode::Software);
        session.software_open_segment(SoftwareSegment::Updates);
        session.software_review.open_updates(Vec::new(), Locale::En);
        session.sync_software_rows();
        session.workbench_enter();
        assert!(session.shell.filtered_row_ids(Mode::Software).is_empty());
        assert_eq!(
            session.software_review.segment(),
            Some(SoftwareSegment::Updates)
        );
        assert!(
            session
                .software_review
                .lines()
                .iter()
                .any(|line| line == "No updates were reported.")
        );
        session.apply_key(NavKey::Escape);
        assert_eq!(
            session.software_review.segment(),
            Some(SoftwareSegment::Updates)
        );
    }

    #[test]
    fn window_software_segments_load_from_the_host_off_thread() {
        if crate::software_review::SoftwareReview::has_fixture(
            crate::workbench::SoftwareSegment::Startup,
        ) {
            return;
        }
        let mut session = Session::unbacked();
        session.enable_background_jobs();
        session.show_mode(Mode::Software);
        session.software_open_segment(crate::workbench::SoftwareSegment::Startup);
        assert!(session.software_review().loading());
        assert!(session.background_busy());
        let jobs = session.take_jobs();
        let Some(BackgroundJob::SoftwareHost {
            generation,
            segment,
            ..
        }) = jobs.into_iter().next()
        else {
            panic!("expected a software job");
        };
        assert_eq!(segment, crate::workbench::SoftwareSegment::Startup);
        let list = devsweep_core::software::SoftwareStartupListV1 {
            version: 1,
            observed_at_unix_ms: 0,
            sources: Vec::new(),
            entries: Vec::new(),
        };
        assert!(session.apply_job(JobResult::SoftwareHost {
            generation,
            load: Some(crate::software_review::SoftwareHostLoad::Startup(list)),
        }));
        assert!(!session.software_review().loading());
        assert!(!session.background_busy());
        assert!(session.software_review().host_backed());
    }
    use crate::clean::{cleanup, isolated_pytest_project};
    use crate::clean_workbench::{
        CleanSort, cleanup as workbench_cleanup, isolated_multi_cache_project,
    };

    #[test]
    fn three_downs_from_the_open_menu_highlight_history() {
        let mut session = Session::unbacked();
        session.toggle_menu();
        assert!(session.shell().menu_open());
        assert_eq!(session.shell().menu_index(), 0);
        assert_eq!(MENU[0], Surface::Settings);
        session.apply_key(NavKey::Down);
        session.apply_key(NavKey::Down);
        session.apply_key(NavKey::Down);
        assert!(session.shell().menu_open());
        assert_eq!(session.shell().menu_index(), 3);
        assert_eq!(MENU[3], Surface::History);
    }

    fn drain_support(session: &mut Session) {
        let deadline = Instant::now() + Duration::from_secs(10);
        session.dispatch_queued();
        while session.workers_pending() {
            assert!(Instant::now() < deadline, "support job failed to stop");
            session.drain_mail();
            session.dispatch_queued();
            thread::yield_now();
        }
        assert!(!session.begin_worker_poll());
        assert_eq!(session.drain_mail().applied, 0);
    }

    fn support_audit(root: &Path) -> PathBuf {
        let audit = root.join("Local/DevSweep/audit/v1");
        fs::create_dir_all(&audit).unwrap();
        fs::write(audit.join("clean.jsonl"), concat!(
            "{\"record_kind\":\"execution_transition\",\"schema_version\":1,\"domain\":\"clean\",\"operation_id\":\"incomplete-42\",\"timestamp_epoch_ms\":1,\"transition\":1,\"outcome_code\":\"started\",\"error_code\":null,\"evidence\":{\"target_identity_sha256\":\"ab\",\"action_kind\":\"move_to_trash\",\"irreversible\":false,\"capacity_class\":\"verified\",\"duration_ms\":null}}\n",
            "{\"record_kind\":\"execution_transition\",\"schema_version\":1,\"domain\":\"clean\",\"operation_id\":\"moved-43\",\"timestamp_epoch_ms\":2,\"transition\":2,\"outcome_code\":\"succeeded\",\"error_code\":null,\"evidence\":{\"target_identity_sha256\":\"ac\",\"action_kind\":\"move_to_trash\",\"irreversible\":false,\"capacity_class\":\"verified\",\"duration_ms\":3,\"estimated_bytes\":24}}\n",
            "broken\n"
        )).unwrap();
        fs::create_dir(audit.join("status.jsonl")).unwrap();
        audit
    }

    #[test]
    fn support_history_retains_partial_evidence_and_rejects_older_reads() {
        let Some(root) =
            isolated_support("support_history_retains_partial_evidence_and_rejects_older_reads")
        else {
            return;
        };
        let mut session = Session::launch(PreferenceFiles::from_env().unwrap());
        session.enable_background_jobs();
        session.open_menu_item(3);
        let mut jobs = session.take_jobs();
        assert_eq!(jobs.len(), 1, "opening History queues the read");
        let older = jobs.pop().unwrap().run();
        session.open_settings();
        session.set_text_scale(125);
        session.save_settings().unwrap();
        let save = session.take_jobs().pop().unwrap();
        let audit = support_audit(&root);
        let store = audit.join("clean.jsonl");
        let records = fs::read_to_string(&store).unwrap();
        let mixed = records
            .replace("incomplete-42", "mixed-44")
            .replace("moved-43", "mixed-44");
        fs::write(&store, format!("{records}{mixed}")).unwrap();
        session.open_menu_item(3);
        session.set_search_query("mixed-44".to_owned());
        assert!(session.support_rows().join(" ").contains("Reading audit"));
        let newer = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(newer));
        assert!(!session.apply_job(older));
        assert!(session.apply_job(save.run()));
        assert_eq!(session.text_scale(), 125);
        let filtered = session.support_rows().join("\n");
        assert!(
            filtered.contains("Partial") && filtered.contains("mixed-44"),
            "{filtered}"
        );
        assert!(
            !filtered.contains("mixed-44 | succeeded"),
            "one incomplete target is not a complete operation: {filtered}"
        );
        session.set_search_query(String::new());
        let report = session.shell().history_rows().join("\n");
        for expected in [
            "incomplete-42 | unknown",
            "moved-43",
            "corrupt_record",
            "status",
            "At least 48 B",
            "Partial",
        ] {
            assert!(report.contains(expected), "{expected}: {report}");
        }
        assert!(!report.contains("No audit operations"));
        fs::remove_dir(audit.join("status.jsonl")).unwrap();
        fs::write(&store, "unreadable\n").unwrap();
        session.refresh_history_from_store();
        drain_support(&mut session);
        let report = session.shell().history_rows().join("\n");
        assert!(report.contains("could not be read") && report.contains("corrupt_record"));
        assert!(
            !report.contains("Clean moved estimates: At least 0 B"),
            "{report}"
        );
        fs::remove_file(store).unwrap();
        session.refresh_history_from_store();
        drain_support(&mut session);
        assert!(
            session
                .shell()
                .history_rows()
                .join(" ")
                .contains("No audit operations")
        );
        assert!(!session.background_busy());
    }

    #[test]
    fn history_page_shows_store_rows_and_not_an_unread_empty_claim() {
        use devsweep_core::history::{
            HistoryDomain, HistoryListV1, HistoryOperationSummaryV1, HistoryStoreState,
            HistoryStoreStatusV1,
        };

        let mut session = Session::unbacked();
        session.shell.open_surface(Surface::History);
        session.apply_history_list(Some(HistoryListV1 {
            operations: vec![HistoryOperationSummaryV1 {
                domain: HistoryDomain::Clean,
                operation_id: "op-9".to_string(),
                first_timestamp_unix_ms: 1,
                last_timestamp_unix_ms: 2,
                outcome_code: "succeeded".to_string(),
                stable_codes: Vec::new(),
                partial: false,
                unknown: false,
                unsupported: false,
            }],
            stores: vec![HistoryStoreStatusV1 {
                domain: HistoryDomain::Clean,
                state: HistoryStoreState::Available,
                reason_code: None,
            }],
        }));
        let lines = crate::view::panel_lines(&session, None);
        assert!(
            lines.iter().any(|line| line == "clean | op-9 | succeeded"),
            "store row missing: {lines:?}"
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("No audit operations")),
            "a loaded store must not claim it is empty: {lines:?}"
        );

        session.apply_history_list(Some(HistoryListV1 {
            operations: Vec::new(),
            stores: vec![HistoryStoreStatusV1 {
                domain: HistoryDomain::Clean,
                state: HistoryStoreState::Unavailable,
                reason_code: Some("io".to_string()),
            }],
        }));
        let lines = crate::view::panel_lines(&session, None);
        assert!(lines.iter().any(|line| line.contains("could not be read")));
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("No audit operations"))
        );
    }

    /// Waits for the worker terminal event, applies it, and returns the applied
    /// count. Progress events may arrive before the terminal payload.
    fn drain_until_idle(session: &mut Session) -> usize {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut applied = 0;
        while session.shell().activity() == Activity::Busy || session.clean.validating().is_some() {
            applied += session.drain_mail().applied;
            assert!(
                Instant::now() < deadline,
                "worker did not finish within 10 seconds"
            );
            thread::sleep(Duration::from_millis(5));
        }
        applied
    }

    #[test]
    fn c10_ac1_route_back_preserves_state_and_stale_results_do_not_apply() {
        let mut shell = ShellState::new();
        let mut seen = vec![shell.mode()];
        while shell.mode() != Mode::Status {
            shell.apply_key(NavKey::Right);
            seen.push(shell.mode());
        }
        assert_eq!(
            seen,
            vec![
                Mode::Clean,
                Mode::Software,
                Mode::Optimize,
                Mode::Analyze,
                Mode::Status
            ]
        );
        while shell.mode() != Mode::Clean {
            shell.apply_key(NavKey::Left);
        }
        shell.apply_key(NavKey::Left);
        assert_eq!(shell.mode(), Mode::Clean);

        shell.toggle_menu();
        shell.apply_key(NavKey::Right);
        assert_eq!(shell.mode(), Mode::Clean);
        shell.apply_key(NavKey::Down);
        shell.apply_key(NavKey::Enter);
        assert_eq!(shell.surface(), Surface::Protection);
        assert!(!shell.menu_open());
        shell.apply_key(NavKey::Escape);
        assert_eq!(shell.surface(), Surface::Mode);

        shell.select(Mode::Clean, "cache");
        shell.select(Mode::Software, "app");
        let id = shell.begin_operation(OperationClass::ReadOnly);
        assert!(shell.apply_completion(id, "clean-report"));
        shell.open_surface(Surface::Settings);
        shell.apply_key(NavKey::Escape);
        shell.open_surface(Surface::History);
        shell.select_history("op-1");
        shell.show_mode(Mode::Analyze);
        assert_eq!(shell.selection(Mode::Clean), Some("cache"));
        assert_eq!(shell.report(Mode::Clean), Some("clean-report"));
        assert_eq!(shell.selection(Mode::Software), Some("app"));
        assert_eq!(shell.review(Mode::Clean), Review::Valid);
        shell.open_surface(Surface::History);
        assert_eq!(shell.history_selection(), Some("op-1"));
        assert_eq!(shell.report(Mode::Clean), Some("clean-report"));

        shell.show_mode(Mode::Clean);
        shell.set_scan_roots(vec!["D:\\work".to_string()]);
        assert_eq!(shell.report(Mode::Clean), Some("clean-report"));
        assert_eq!(shell.selection(Mode::Clean), None);
        assert_eq!(shell.review(Mode::Clean), Review::StaleScanRoots);
        assert_eq!(shell.selection(Mode::Software), Some("app"));
        shell.set_protections(vec!["D:\\keep".to_string()]);
        assert_eq!(shell.review(Mode::Clean), Review::StaleProtection);
        assert_eq!(shell.report(Mode::Clean), Some("clean-report"));

        let canceled = shell.begin_operation(OperationClass::ReadOnly);
        assert!(shell.cancel(canceled));
        assert!(!shell.apply_completion(canceled, "late"));
        assert_eq!(shell.report(Mode::Clean), Some("clean-report"));

        let replaced = shell.begin_operation(OperationClass::ReadOnly);
        let current = shell.begin_operation(OperationClass::ReadOnly);
        assert!(!shell.apply_completion(replaced, "old"));
        assert_eq!(shell.report(Mode::Clean), Some("clean-report"));
        assert!(shell.apply_completion(current, "fresh"));
        assert_eq!(shell.report(Mode::Clean), Some("fresh"));
        assert_eq!(shell.review(Mode::Clean), Review::Valid);

        let read = shell.begin_operation(OperationClass::ReadOnly);
        assert_eq!(
            shell.request_close(),
            CloseAction::CancelAndJoin { id: read }
        );
        assert!(!shell.apply_completion(read, "after-close"));
        assert_eq!(shell.report(Mode::Clean), Some("fresh"));
        assert!(shell.settle(read));
        assert!(!shell.apply_completion(read, "after-join"));

        shell.show_mode(Mode::Optimize);
        let mutating = shell.begin_operation(OperationClass::Mutating);
        assert!(!shell.cancel(mutating));
        assert_eq!(
            shell.request_close(),
            CloseAction::WaitOnly { id: mutating }
        );
        assert!(!shell.settle(mutating));
        assert!(shell.apply_completion(mutating, "finished"));
        assert_eq!(shell.report(Mode::Optimize), Some("finished"));
        assert_eq!(shell.report(Mode::Clean), Some("fresh"));
    }

    #[test]
    fn window_close_waits_for_clean_and_ai_terminals_even_after_leaving_the_page() {
        for ai in [false, true] {
            let mut session = Session::unbacked();
            let id = session.shell.begin_operation(OperationClass::Mutating);
            let cancel = Arc::new(FlagCancelObserver::new());
            session.clean_cancel = Some(cancel.clone());
            session.show_mode(Mode::Optimize);
            session.draft.committed.close_behavior =
                devsweep_core::desktop_preferences::CloseBehavior::StayInTray;
            assert_eq!(session.request_window_close(true), WindowClose::Wait);
            assert_eq!(session.request_window_close(false), WindowClose::Wait);
            assert!(!cancel.is_cancel_requested());
            cancel.request_cancel();
            let terminal = if ai {
                MailEvent::CleanAiExecute {
                    id,
                    payload: CleanAiExecutePayload {
                        report: None,
                        error: Some(ai_failure(anyhow::anyhow!("fixture failure"))),
                        canceled: true,
                    },
                }
            } else {
                MailEvent::CleanExecute {
                    id,
                    payload: CleanExecutePayload {
                        report: None,
                        failure: Some(crate::clean_workbench::CleanExecuteFailure::Failed),
                        canceled: true,
                    },
                }
            };
            assert_eq!(session.request_window_close(false), WindowClose::Wait);
            assert_eq!(session.shell().operation_id(), Some(id));
            assert!(session.apply_job(JobResult::Clean(terminal)));
            assert_eq!(session.request_window_close(true), WindowClose::Hide);
            assert_eq!(session.request_window_close(false), WindowClose::Exit);
        }
    }

    #[test]
    fn mode_change_does_not_cancel_mutating_operation() {
        let mut shell = ShellState::new();
        assert_eq!(shell.mode(), Mode::Clean);
        let id = shell.begin_operation(OperationClass::Mutating);
        shell.apply_key(NavKey::Right);
        assert_eq!(shell.mode(), Mode::Software);
        shell.show_mode(Mode::Optimize);
        assert_eq!(shell.mode(), Mode::Optimize);
        assert!(!shell.cancel(id));
        assert_eq!(shell.request_close(), CloseAction::WaitOnly { id });
        assert!(shell.apply_completion(id, "still-current"));
        assert_eq!(shell.report(Mode::Clean), Some("still-current"));
        assert_eq!(shell.report(Mode::Software), None);
        assert_eq!(shell.report(Mode::Optimize), None);
    }

    #[test]
    fn first_launch_does_not_scan() {
        let main = crate::source_lf(include_str!("main.rs"));
        let view = crate::source_lf(include_str!("view.rs"));
        let sweeper = format!("{}{}", "Sweep", "er");
        let spawn_live = format!("{}{}", "spawn_", "live");
        let full_scan_report = format!("{}{}", "full_scan_", "report");
        for source in [main, view] {
            assert!(
                !source.contains(&sweeper),
                "launch path must not construct a sweeper"
            );
            assert!(
                !source.contains(&spawn_live),
                "launch path must not spawn live work"
            );
            assert!(
                !source.contains(&full_scan_report),
                "launch path must not request a full scan report"
            );
        }

        let root = env::temp_dir().join(format!(
            "devsweep-gpui-c11-{}-first-launch",
            std::process::id()
        ));
        assert!(
            root.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.starts_with("devsweep-gpui-c11-")),
            "refusing a preference fixture outside the temp prefix"
        );
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("settings")).unwrap();
        let files = PreferenceFiles::new(
            root.join("settings"),
            root.join("protect").join("protected-paths.json"),
        );
        let mut session = Session::launch(files);
        assert!(session.shell.scan_roots().is_empty());
        assert_eq!(session.shell.activity(), Activity::Idle);
        assert_eq!(session.shell.request_close(), CloseAction::Quit);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn empty_scan_roots_do_not_request_project_rows() {
        let mut session = Session::unbacked();
        assert!(session.shell.scan_roots().is_empty());
        assert!(!session.request_project_rows());
        assert_eq!(session.shell.activity(), Activity::Idle);
        assert!(session.shell.visible_row_ids(Mode::Clean).is_empty());
    }

    #[test]
    fn clean_landing_all_needs_a_root_before_global_consent() {
        let mut session = Session::unbacked();
        session.clean_choose_scope(CleanScope::All);
        session.clean_request_global_confirmation();
        assert_ne!(
            session.clean_workbench().prompt(),
            CleanLandingPrompt::ConfirmGlobal
        );
        assert!(session.shell().scan_roots().is_empty());
        assert_eq!(session.shell().activity(), Activity::Idle);

        let root = isolated_multi_cache_project();
        assert!(session.clean_pick_scan_root(root.clone()));
        session.clean_request_global_confirmation();
        assert_eq!(
            session.clean_workbench().prompt(),
            CleanLandingPrompt::ConfirmGlobal
        );
        assert!(!session.request_project_rows());
        assert_eq!(session.shell().activity(), Activity::Idle);
        session.clean_cancel_prompt();
        assert!(!session.clean_confirm_global_scan());
        assert_eq!(session.shell().activity(), Activity::Idle);
        cleanup(&root);
    }

    #[test]
    fn clean_scope_and_folder_edits_never_scan_and_scan_uses_explicit_roots() {
        let root = isolated_multi_cache_project();
        let mut session = Session::unbacked();
        assert_eq!(
            session.clean_workbench().selected_scope(),
            CleanScope::Project
        );
        session.clean_choose_scope(CleanScope::Global);
        assert_eq!(
            session.clean_workbench().prompt(),
            crate::clean_workbench::CleanLandingPrompt::None
        );
        assert_eq!(session.shell().activity(), Activity::Idle);
        assert!(
            !session.clean_confirm_global_scan(),
            "a tab does not arm confirmation"
        );
        assert!(
            !session.clean_start_selected_scope(),
            "global only arms its prompt"
        );
        assert_eq!(
            session.clean_workbench().prompt(),
            crate::clean_workbench::CleanLandingPrompt::ConfirmGlobal
        );
        session.clean_choose_scope(CleanScope::Project);
        assert!(
            !session.clean_confirm_global_scan(),
            "switching scope invalidates confirmation"
        );
        assert!(session.clean_pick_scan_root(root.clone()));
        assert_eq!(session.shell().activity(), Activity::Idle);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Landing);
        assert!(session.clean_workbench().rows().is_empty());
        assert_eq!(session.drain_mail().applied, 0);
        assert_eq!(session.shell().scan_roots().len(), 1);

        assert!(session.clean_start_selected_scope());
        assert_eq!(
            session.clean_workbench().last_scope(),
            Some(CleanScope::Project)
        );
        session.clean_choose_scope(CleanScope::Global);
        assert_eq!(
            session.clean_workbench().selected_scope(),
            CleanScope::Project,
            "busy scope is locked"
        );
        assert!(
            !session.clean_pick_scan_root(root.clone()),
            "busy root edits are refused"
        );
        assert!(drain_until_idle(&mut session) > 0);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);
        assert!(session.clean_workbench().rows().iter().all(|row| matches!(
            row.scope,
            crate::clean_workbench::CleanRowScope::Project { .. }
        )));
        assert!(root.join(".pytest_cache").join("payload").is_file());
        cleanup(&root);
    }

    #[test]
    fn clean_scope_replacement_clears_review_but_reselecting_scope_preserves_it() {
        let root = isolated_multi_cache_project();
        let mut session = Session::unbacked();
        assert!(session.clean_pick_scan_root(root.clone()));
        assert!(session.clean_start_selected_scope());
        assert!(drain_until_idle(&mut session) > 0);
        let id = session
            .clean_workbench()
            .rows()
            .iter()
            .find(|row| row.rule_id == "python.pytest_cache")
            .expect("pytest row")
            .id
            .clone();
        session.clean.clear_selected();
        assert!(session.clean_click_row(&id));
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        session.clean_choose_scope(CleanScope::Project);
        assert!(session.clean_workbench().preview_matches_current());
        session.clean_choose_scope(CleanScope::Global);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Landing);
        assert!(session.clean_workbench().preview().is_none());
        assert_eq!(session.clean_workbench().selected_count(), 0);
        assert!(session.shell().visible_row_ids(Mode::Clean).is_empty());
        assert!(!session.clean_confirm_execute());
        assert!(root.join(".pytest_cache").join("payload").is_file());
        cleanup(&root);
    }

    #[test]
    fn isolated_project_rows_apply_after_drain() {
        let root = isolated_pytest_project();
        let name = root
            .file_name()
            .and_then(|value| value.to_str())
            .expect("utf-8 fixture name");
        assert!(
            name.starts_with("devsweep-gpui-c11-"),
            "fixture directory must start with devsweep-gpui-c11-: {name}"
        );
        let mut session = Session::unbacked();
        session.set_scan_roots(vec![root.to_str().expect("utf-8 project root").to_string()]);
        assert!(session.request_project_rows());
        assert!(drain_until_idle(&mut session) > 0);
        assert!(!session.shell.visible_row_ids(Mode::Clean).is_empty());
        assert_eq!(session.shell.activity(), Activity::Idle);
        assert_eq!(session.shell.mode(), Mode::Clean);
        cleanup(&root);

        let mut empty = Session::unbacked();
        assert!(empty.shell.scan_roots().is_empty());
        assert!(!empty.request_project_rows());
        assert_eq!(empty.drain_mail().applied, 0);
        assert!(empty.shell.visible_row_ids(Mode::Clean).is_empty());
        assert_eq!(empty.shell.activity(), Activity::Idle);
        assert_eq!(empty.shell.mode(), Mode::Clean);
    }

    #[test]
    fn clean_row_window_keeps_offscreen_selection() {
        let mut session = Session::unbacked();
        assert_eq!(session.shell.mode(), Mode::Clean);
        let ids: Vec<String> = (0..10_000).map(|i| format!("clean-{i}")).collect();
        let far = ids[9000].clone();
        let before = crate::view::panel_lines(&session, None);
        session.shell.set_row_ids(Mode::Clean, ids);
        session.shell.select(Mode::Clean, far.clone());
        session.shell.set_row_window_start(Mode::Clean, 0);

        let visible = session.shell.visible_row_ids(Mode::Clean);
        assert!(visible.len() <= VISIBLE_ROW_CAPACITY);
        assert!(!visible.contains(&far));
        assert_eq!(session.shell.selection(Mode::Clean), Some(far.as_str()));

        let lines = crate::view::panel_lines(&session, None);
        assert_eq!(lines.iter().filter(|line| *line == &far).count(), 1);
        assert!(lines.len().saturating_sub(before.len()) <= VISIBLE_ROW_CAPACITY + 1);
        assert!(
            lines.len() < 10_000,
            "panel_lines must not paint 10_000 rows: {}",
            lines.len()
        );

        session.show_mode(Mode::Software);
        session.show_mode(Mode::Clean);
        assert_eq!(session.shell.selection(Mode::Clean), Some(far.as_str()));

        session.set_mode_row_window(Mode::Clean, 9000);
        let visible = session.shell.visible_row_ids(Mode::Clean);
        assert!(visible.len() <= VISIBLE_ROW_CAPACITY);
        assert!(visible.contains(&far));
        let lines = crate::view::panel_lines(&session, None);
        let marked = format!("> {far}");
        assert_eq!(lines.iter().filter(|line| *line == &marked).count(), 1);
        assert_eq!(lines.iter().filter(|line| *line == &far).count(), 0);
        assert!(lines.len().saturating_sub(before.len()) <= VISIBLE_ROW_CAPACITY + 1);
        assert!(lines.len() < 10_000);
    }

    #[test]
    fn clean_search_filters_without_dropping_selection() {
        let mut session = Session::unbacked();
        assert_eq!(session.shell.mode(), Mode::Clean);
        let ids: Vec<String> = (0..10_000).map(|i| format!("clean-{i}")).collect();
        let far = ids[9000].clone();
        session.shell.set_row_ids(Mode::Clean, ids.clone());
        session.shell.select(Mode::Clean, far.clone());
        session.shell.set_row_window_start(Mode::Clean, 0);

        session.shell.set_row_query(Mode::Clean, "clean-9000");
        let visible = session.shell.visible_row_ids(Mode::Clean);
        assert!(visible.contains(&far));
        assert_eq!(visible.len(), 1);
        let lines = crate::view::panel_lines(&session, None);
        let marked = format!("> {far}");
        assert_eq!(lines.iter().filter(|line| *line == &marked).count(), 1);
        assert_eq!(lines.iter().filter(|line| *line == &far).count(), 0);
        assert_eq!(session.shell.selection(Mode::Clean), Some(far.as_str()));

        session.shell.set_row_query(Mode::Clean, "missing-row");
        let visible = session.shell.visible_row_ids(Mode::Clean);
        assert!(visible.is_empty());
        assert_eq!(session.shell.selection(Mode::Clean), Some(far.as_str()));
        let lines = crate::view::panel_lines(&session, None);
        assert_eq!(lines.iter().filter(|line| *line == &far).count(), 1);
        assert!(
            lines.len() < 10_000,
            "panel_lines must stay far below 10_000 rows: {}",
            lines.len()
        );

        session.shell.set_row_query(Mode::Clean, "clean-90");
        let visible = session.shell.visible_row_ids(Mode::Clean);
        assert!(visible.len() <= VISIBLE_ROW_CAPACITY);
        let matches: Vec<String> = ids
            .iter()
            .filter(|id| id.contains("clean-90"))
            .cloned()
            .collect();
        assert!(matches.len() > VISIBLE_ROW_CAPACITY);
        let lines = crate::view::panel_lines(&session, None);
        assert!(!matches.iter().all(|id| lines.iter().any(|line| line == id)));
        assert_eq!(session.shell.selection(Mode::Clean), Some(far.as_str()));

        let op = session.shell.begin_operation(OperationClass::ReadOnly);
        assert!(session.shell.cancel(op));
        let visible = session.shell.visible_row_ids(Mode::Clean);
        assert!(visible.contains(&far));
        assert!(visible.iter().any(|id| id == "clean-90"));
        assert!(!visible.iter().any(|id| id == "clean-0"));
        assert_eq!(session.shell.selection(Mode::Clean), Some(far.as_str()));

        session.shell.set_row_query(Mode::Clean, "");
        let visible = session.shell.visible_row_ids(Mode::Clean);
        assert_eq!(visible.len(), VISIBLE_ROW_CAPACITY);
        assert_eq!(visible, &ids[8976..9024]);
        assert_eq!(session.shell.selection(Mode::Clean), Some(far.as_str()));
        let lines = crate::view::panel_lines(&session, None);
        assert_eq!(lines.iter().filter(|line| *line == &marked).count(), 1);
    }

    #[test]
    fn visible_row_window_hides_offscreen_ids() {
        let mut session = Session::unbacked();
        session.show_mode(Mode::Software);
        let ids: Vec<String> = (0..10_000).map(|i| format!("row-{i}")).collect();
        let far = ids[9000].clone();
        let before = crate::view::panel_lines(&session, None);
        session.shell.set_row_ids(Mode::Software, ids);
        session.shell.select(Mode::Software, far.clone());
        session.shell.set_row_window_start(Mode::Software, 0);

        let visible = session.shell.visible_row_ids(Mode::Software);
        assert!(visible.len() <= VISIBLE_ROW_CAPACITY);
        assert!(!visible.contains(&far));
        assert_eq!(session.shell.selection(Mode::Software), Some(far.as_str()));

        let lines = crate::view::panel_lines(&session, None);
        assert!(!lines.iter().any(|line| line == &far));
        // An offscreen selection adds one summary; an empty workspace has no
        // synthetic landing selection to offset that line anymore.
        assert!(lines.len().saturating_sub(before.len()) <= VISIBLE_ROW_CAPACITY + 1);
        assert!(
            lines.len() < 10_000,
            "panel_lines must not paint 10_000 rows: {}",
            lines.len()
        );

        session.set_mode_row_window(Mode::Software, 9000);
        let visible = session.shell.visible_row_ids(Mode::Software);
        assert!(visible.len() <= VISIBLE_ROW_CAPACITY);
        assert!(visible.contains(&far));
        let lines = crate::view::panel_lines(&session, None);
        let marked = format!("> {far}");
        assert!(
            lines.iter().any(|line| line == &marked || line == &far),
            "visible selection must stay in the bounded window: {lines:?}"
        );
        assert!(lines.len().saturating_sub(before.len()) <= VISIBLE_ROW_CAPACITY + 1);
        assert!(lines.len() < 10_000);

        session.show_mode(Mode::Optimize);
        session.apply_key(NavKey::Right);
        assert_eq!(session.shell.selection(Mode::Software), Some(far.as_str()));
    }

    #[test]
    fn mutating_single_flight_rejects_replacement() {
        let mut shell = ShellState::new();
        shell.show_mode(Mode::Software);
        let original = shell.begin_operation(OperationClass::Mutating);
        assert_eq!(shell.begin_operation(OperationClass::Mutating), original);
        assert_eq!(shell.begin_operation(OperationClass::ReadOnly), original);
        shell.show_mode(Mode::Optimize);
        shell.apply_key(NavKey::Right);
        assert!(!shell.cancel(original));
        assert_eq!(
            shell.request_close(),
            CloseAction::WaitOnly { id: original }
        );
        assert!(shell.apply_completion(original, "software-mutating"));
        assert_eq!(shell.report(Mode::Software), Some("software-mutating"));
        assert_eq!(shell.report(Mode::Optimize), None);
        assert_eq!(shell.report(Mode::Analyze), None);
    }

    #[test]
    fn mailbox_stops_at_32_and_a_canceled_worker_cannot_revive_state() {
        let mailbox = Arc::new(SharedMailbox::new());
        for seq in 0..32 {
            mailbox
                .try_post(MailEvent::Lifecycle { seq })
                .expect("capacity includes 32");
        }
        assert!(mailbox.try_post(MailEvent::Lifecycle { seq: 32 }).is_err());
        let mut shell = ShellState::new();
        let poll = shell.drain_mailbox(&mailbox);
        assert_eq!(poll.applied, 32);
        assert!(!poll.decorative_frame);
        shell.apply_key(NavKey::Right);
        assert_eq!(shell.mode(), Mode::Software);
        assert_eq!(shell.drain_mailbox(&mailbox).applied, 0);
        assert_eq!(shell.lifecycle_applied(), 32);

        shell.show_mode(Mode::Clean);
        let id = shell.begin_operation(OperationClass::ReadOnly);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let caller = thread::current().id();
        let (worker_tx, worker_rx) = mpsc::channel();
        let pending = mailbox.clone();
        let worker = thread::spawn(move || {
            worker_tx.send(thread::current().id()).unwrap();
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            pending
                .try_post(MailEvent::Completion {
                    id,
                    report: "late".to_string(),
                })
                .unwrap();
        });
        started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker start");
        assert_ne!(caller, worker_rx.recv().expect("worker thread"));
        assert!(shell.cancel(id));
        release_tx.send(()).unwrap();
        worker.join().unwrap();
        let poll = shell.drain_mailbox(&mailbox);
        assert_eq!(poll.applied, 1);
        assert!(!poll.decorative_frame);
        assert_eq!(shell.report(Mode::Clean), None);
        assert!(shell.rejected_results() >= 1);
    }

    #[test]
    fn c10_ac4_idle_minimized_and_hidden_schedule_no_decorative_frame() {
        let mut shell = ShellState::new();
        assert_eq!(shell.activity(), Activity::Idle);
        for presence in [Presence::Visible, Presence::Minimized, Presence::Hidden] {
            shell.set_presence(presence);
            assert!(!shell.request_decorative_frame());
            assert!(shell.decorative_deadline().is_none());
        }
        shell.set_motion(DesktopMotion::Reduced);
        shell.set_presence(Presence::Visible);
        assert!(!shell.request_decorative_frame());
        let _id = shell.begin_operation(OperationClass::ReadOnly);
        assert_eq!(shell.activity(), Activity::Busy);
        assert!(shell.decorative_deadline().is_none());
        assert_eq!(shell.decorative_frames_scheduled(), 0);
        assert!(shell.decorative_rejections() >= 4);
        let poll = shell.drain_mailbox(&SharedMailbox::new());
        assert!(!poll.decorative_frame);
    }

    #[test]
    fn active_scan_motion_truth_table_requires_all_conditions() {
        let allowed = ScanMotionInput {
            scanning: true,
            clean_page_visible: true,
            window_visible: true,
            window_minimized: false,
            window_active: true,
            high_contrast: false,
            motion: DesktopMotion::System,
            system_animation_enabled: true,
        };
        assert!(active_scan_motion_allowed(allowed));

        // Each single veto immediately disables progress motion frames.
        for veto in [
            ScanMotionInput {
                scanning: false,
                ..allowed
            },
            ScanMotionInput {
                clean_page_visible: false,
                ..allowed
            },
            ScanMotionInput {
                window_visible: false,
                ..allowed
            },
            ScanMotionInput {
                window_minimized: true,
                ..allowed
            },
            ScanMotionInput {
                window_active: false,
                ..allowed
            },
            ScanMotionInput {
                high_contrast: true,
                ..allowed
            },
            ScanMotionInput {
                motion: DesktopMotion::Reduced,
                ..allowed
            },
            ScanMotionInput {
                system_animation_enabled: false,
                ..allowed
            },
        ] {
            assert!(!active_scan_motion_allowed(veto), "{veto:?}");
        }

        // High contrast vetoes even when user & OS animation are both on.
        assert!(!active_scan_motion_allowed(ScanMotionInput {
            high_contrast: true,
            motion: DesktopMotion::System,
            system_animation_enabled: true,
            ..allowed
        }));

        // Decorative frames stay disabled even when active scan motion is allowed.
        let mut shell = ShellState::new();
        let _id = shell.begin_operation(OperationClass::ReadOnly);
        assert!(shell.decorative_deadline().is_none());
        assert!(!shell.request_decorative_frame());
        assert_eq!(shell.decorative_frames_scheduled(), 0);
    }

    #[test]
    fn active_scan_motion_mid_scan_toggles_stop_frames_without_blocking_live_preview() {
        use crate::clean_workbench::{CleanScanOutcome, CleanScanPayload};
        use devsweep_core::model::{
            Ecosystem, Evidence, RiskLevel, ScanPreviewDisposition, ScanPreviewSnapshot,
            ScanPreviewTarget, ScanPreviewTotals, Scope, TargetId, TargetKind,
        };
        use devsweep_core::scan::ScanPhase;
        use std::time::{Duration, Instant};

        let mut wb = CleanWorkbench::new();
        wb.on_scan_started(CleanScope::Project);
        let t0 = Instant::now();
        let make_snapshot = |id: &str, bytes: u64| ScanPreviewSnapshot {
            targets: vec![ScanPreviewTarget {
                id: TargetId::new(id),
                scope: Scope::Project {
                    root: PathBuf::from("C:/review-work/proj"),
                },
                ecosystem: Ecosystem::Python,
                kind: TargetKind::TestCache,
                path: Some(PathBuf::from(format!("C:/review-work/proj/{id}"))),
                estimated_bytes: bytes,
                size_complete: true,
                sizing_warnings: Vec::new(),
                last_modified: None,
                risk: RiskLevel::Low,
                disposition: ScanPreviewDisposition::Candidate,
                evidence: vec![Evidence::RuleMatched {
                    rule_id: "python.pytest_cache".to_owned(),
                }],
            }],
            totals: ScanPreviewTotals {
                target_count: 1,
                verified_bytes: bytes,
                ..Default::default()
            },
        };

        let mut gate = ScanMotionInput {
            scanning: wb.phase() == CleanPhase::Scanning,
            clean_page_visible: true,
            window_visible: true,
            window_minimized: false,
            window_active: true,
            high_contrast: false,
            motion: DesktopMotion::System,
            system_animation_enabled: true,
        };
        assert!(active_scan_motion_allowed(gate));

        // Initial discovery arrives while motion is allowed.
        let mut slot = CleanScanProgress::default();
        slot.observe_snapshot(ScanPhase::Projects, make_snapshot("cache-1", 1024));
        assert!(wb.on_scan_progress_at(slot.clone(), t0));
        assert_eq!(wb.live_preview().unwrap().total_count, 1);

        // Dynamic high-contrast switch mid-scan stops animation frames immediately,
        // while live preview updates continue to be applied.
        gate.high_contrast = true;
        assert!(!active_scan_motion_allowed(gate));
        slot.observe_snapshot(ScanPhase::Projects, make_snapshot("cache-2", 2048));
        assert!(wb.on_scan_progress_at(slot.clone(), t0 + Duration::from_millis(250)));
        assert_eq!(
            wb.live_preview().unwrap().totals.bytes,
            2048,
            "high contrast must not block live preview updates"
        );
        assert_eq!(wb.live_preview().unwrap().totals.incomplete, 0);

        // Restoring contrast resumes motion until OS disables animations.
        gate.high_contrast = false;
        assert!(active_scan_motion_allowed(gate));
        gate.system_animation_enabled = false;
        assert!(!active_scan_motion_allowed(gate));
        slot.observe_snapshot(ScanPhase::Projects, make_snapshot("cache-3", 4096));
        assert!(wb.on_scan_progress_at(slot, t0 + Duration::from_millis(500)));
        assert_eq!(
            wb.live_preview().unwrap().totals.bytes,
            4096,
            "disabled OS animation must not block live preview updates"
        );
        assert_eq!(wb.live_preview().unwrap().totals.incomplete, 0);

        // Finishing or canceling stops motion even if OS animation turns back on.
        gate.system_animation_enabled = true;
        wb.on_scan_result(CleanScanPayload {
            rows: Vec::new(),
            plan: None,
            outcome: CleanScanOutcome::Canceled,
            detail: None,
        });
        gate.scanning = wb.phase() == CleanPhase::Scanning;
        assert!(!active_scan_motion_allowed(gate));
    }

    #[test]
    fn font_preview_save_restart_and_concurrent_unrelated_fields() {
        let root = env::temp_dir().join(format!("devsweep-font-session-{}", std::process::id()));
        let settings = root.join("settings");
        fs::create_dir_all(&settings).unwrap();
        let files = PreferenceFiles::new(settings.clone(), root.join("protected.json"));
        let mut session = Session::launch(files.clone());
        let font = DesktopFont::Installed {
            family: "测试 Font Family".into(),
        };
        session.set_font(font.clone()).unwrap();
        assert_eq!(session.font(), &font);
        assert!(session.settings_dirty());
        assert!(!settings.join("desktop-preferences-v2.json").exists());
        assert_eq!(
            Session::launch(files.clone()).font(),
            &DesktopFont::default()
        );

        preferences::save_desktop_patch(
            &files,
            DesktopPatch::Theme {
                value: DesktopTheme::Light,
            },
        )
        .unwrap();
        preferences::save_desktop_patch(&files, DesktopPatch::StatusIntervalSeconds { value: 10 })
            .unwrap();
        assert!(session.save_settings().unwrap());
        let saved = preferences::load_stores(&files).desktop;
        assert_eq!(saved.font, font);
        assert_eq!(
            saved.theme,
            DesktopTheme::Light,
            "font save must not overwrite an untouched concurrent theme"
        );
        assert_eq!(saved.status_interval_seconds, 10);
        assert_eq!(session.theme(), DesktopTheme::Light);
        assert!(!session.settings_dirty());
        assert!(!session.save_settings().unwrap());
        assert_eq!(Session::launch(files.clone()).font(), &font);
        assert!(
            session
                .set_font(DesktopFont::Installed {
                    family: "bad\nfont".into()
                })
                .is_err()
        );
        assert_eq!(session.font(), &font);
        session.set_font(DesktopFont::default()).unwrap();
        session.save_settings().unwrap();
        assert_eq!(Session::launch(files).font(), &DesktopFont::default());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn font_save_failure_preserves_bytes_and_preview_draft() {
        let root = env::temp_dir().join(format!("devsweep-font-blocked-{}", std::process::id()));
        let settings = root.join("settings");
        fs::create_dir_all(&settings).unwrap();
        let path = settings.join("desktop-preferences-v2.json");
        let future = br#"{"schema_version":99,"private":"preserve"}"#;
        fs::write(&path, future).unwrap();
        let files = PreferenceFiles::new(settings, root.join("protected.json"));
        let mut session = Session::launch(files.clone());
        let font = DesktopFont::Installed {
            family: "Missing later".into(),
        };
        session.set_font(font.clone()).unwrap();
        assert!(matches!(session.save_settings(), Err(StoreError::Blocked)));
        assert_eq!(session.font(), &font);
        assert!(session.settings_dirty());
        assert_eq!(fs::read(&path).unwrap(), future);
        fs::remove_file(&path).unwrap();
        let mut session = Session::launch(files);
        session.set_font(font.clone()).unwrap();
        fs::write(&path, b"corrupt after launch").unwrap();
        assert!(session.save_settings().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"corrupt after launch");
        assert_eq!(session.font(), &font);
        assert!(session.settings_dirty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn launch_does_not_migrate_and_an_unchanged_save_writes_nothing() {
        let root =
            env::temp_dir().join(format!("devsweep-gpui-c10-{}-session", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let settings = root.join("settings");
        fs::create_dir_all(&settings).unwrap();
        let files = PreferenceFiles::new(
            settings.clone(),
            root.join("protect").join("protected-paths.json"),
        );
        let legacy = br#"{"schema_version":1,"theme":"light","font_family":"segoe_ui","text_scale_percent":110,"motion":"system","planet_fps":30,"status_interval_seconds":2,"status_process_limit":15,"hud_interval_seconds":2}"#;
        fs::write(settings.join("desktop-preferences-v1.json"), legacy).unwrap();
        let mut session = Session::launch(files);
        assert!(!settings.join("desktop-preferences-v2.json").exists());
        assert_eq!(session.theme(), DesktopTheme::Light);
        assert_eq!(session.text_scale(), 110);
        assert_eq!(
            session.font(),
            &DesktopFont::Installed {
                family: "Segoe UI".into()
            }
        );
        assert_eq!(
            session.shell().report(Mode::Clean),
            None,
            "launch does not invent a clean report"
        );
        assert!(!session.save_settings().unwrap());
        assert!(!settings.join("desktop-preferences-v2.json").exists());
        assert!(session.shell().scan_roots().is_empty());
        session.set_scan_roots(vec![root.join("missing").display().to_string()]);
        assert!(!settings.join("clean-scan-roots-v1.json").exists());
        assert!(session.save_scan_roots().is_err());
        assert!(!settings.join("clean-scan-roots-v1.json").exists());
        assert!(!settings.join("desktop-preferences-v2.json").exists());
        let protected = root.join("keep");
        fs::create_dir_all(&protected).unwrap();
        session.set_protections(vec![protected.display().to_string()]);
        assert!(!root.join("protect").join("protected-paths.json").exists());
        preferences::save_protections(
            session.files.as_ref().unwrap(),
            session.shell().protections(),
        )
        .unwrap();
        let protection_bytes = fs::read(root.join("protect").join("protected-paths.json")).unwrap();
        assert!(
            String::from_utf8(protection_bytes)
                .unwrap()
                .contains("keep")
        );
        assert!(!settings.join("clean-scan-roots-v1.json").exists());
        assert!(!settings.join("desktop-preferences-v2.json").exists());
        session.cycle_language();
        assert_eq!(session.locale(), Locale::ZhCn);
        assert_eq!(crate::copy::mode_name(session.locale(), "clean"), "清理");
        assert!(!settings.join("presentation-v1.json").exists());
        assert!(session.save_settings().unwrap());
        assert!(settings.join("presentation-v1.json").exists());
        assert!(
            !settings.join("desktop-preferences-v2.json").exists(),
            "a language save must not migrate desktop preferences"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn game_caches_require_explicit_desktop_selection() {
        const LEAVES: &[(&str, &str)] = &[
            ("windows.steam.webcache", "Steam/htmlcache/Cache"),
            (
                "windows.epic.webcache",
                "EpicGamesLauncher/Saved/webcache_4430/Cache",
            ),
            ("windows.nvidia.dxcache", "NVIDIA/DXCache"),
            ("windows.nvidia.glcache", "NVIDIA/GLCache"),
            ("windows.amd.dxcache", "AMD/DxCache"),
            ("windows.intel.shadercache", "Intel/ShaderCache"),
            ("windows.d3d.shadercache", "D3DSCache"),
            ("windows.intel.low_shadercache", "Intel/ShaderCache"),
        ];
        let Some(root) = std::env::var_os("DEVSWEEP_GAME_CACHE_FIXTURE").map(PathBuf::from) else {
            // Keep the native global scan in a child with its own application-data roots.
            let root = std::env::temp_dir().join(format!("devsweep-games-{}", std::process::id()));
            fs::create_dir(&root).unwrap();
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.env_clear();
            for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
                if let Some(value) = std::env::var_os(key) {
                    child.env(key, value);
                }
            }
            let output = child
                .args([
                    "game_caches_require_explicit_desktop_selection",
                    "--nocapture",
                ])
                .env("DEVSWEEP_GAME_CACHE_FIXTURE", &root)
                .env("LOCALAPPDATA", root.join("Local"))
                .env("APPDATA", root.join("Roaming"))
                .env("USERPROFILE", &root)
                .env("HOME", &root)
                .env("TEMP", root.join("Local/Temp"))
                .env("PATH", root.join("no-tools"))
                .current_dir(&root)
                .output()
                .unwrap();
            fs::remove_dir_all(&root).unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("devsweep-games-")
        );
        assert_eq!(
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()),
            root.join("Local")
        );
        for &(rule, leaf) in LEAVES {
            let base = if rule == "windows.intel.low_shadercache" {
                "AppData/LocalLow"
            } else {
                "Local"
            };
            let path = root.join(base).join(leaf);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("cached.bin"), "cached").unwrap();
        }
        let mut session = Session::unbacked();
        session.clean_choose_scope(CleanScope::Global);
        session.clean_request_global_confirmation();
        assert!(session.clean_confirm_global_scan());
        drain_until_idle(&mut session);
        session.clean_begin_review();
        for (rule, _) in LEAVES {
            let row = session
                .clean
                .rows()
                .iter()
                .find(|r| r.rule_id == *rule)
                .unwrap();
            assert!(!session.clean.is_selected(&row.id), "{rule}");
        }
        let id = session
            .clean
            .rows()
            .iter()
            .find(|r| r.rule_id == "windows.d3d.shadercache")
            .unwrap()
            .id
            .clone();
        if let Ok(scene) = std::env::var("DEVSWEEP_GAME_NATIVE_REVIEW") {
            let (language, theme) = scene.split_once(':').unwrap();
            session.set_locale(match language {
                "en" => Locale::En,
                "zh" => Locale::ZhCn,
                _ => panic!("invalid language"),
            });
            session.set_theme(match theme {
                "light" => DesktopTheme::Light,
                "dark" => DesktopTheme::Dark,
                _ => panic!("invalid theme"),
            });
            crate::view::run(session);
            return;
        }
        assert!(!session.clean_preview_selection());
        assert!(session.clean_click_row(&id));
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        let mut dispatched = Vec::new();
        assert!(
            session.clean_confirm_execute_with(|_, start: CleanExecutionStart| {
                dispatched.extend(start.selected);
                true
            })
        );
        assert_eq!(dispatched.len(), 1);
        assert_eq!(dispatched[0].as_str(), id);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens native Analyze on an isolated Windows desktop"]
    fn native_analyze_storage_overview() {
        let root = PathBuf::from(
            std::env::var_os("DEVSWEEP_OVERVIEW_FIXTURE").expect("isolated overview root"),
        );
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("devsweep-overview-")
        );
        assert_eq!(
            std::env::var_os("USERPROFILE").map(PathBuf::from),
            Some(root.join("Home"))
        );
        let scene = std::env::var("DEVSWEEP_OVERVIEW_SCENE").unwrap();
        let (language, theme) = scene.split_once(':').unwrap();
        let mut session = Session::unbacked();
        session.set_locale(if language == "en" {
            Locale::En
        } else {
            Locale::ZhCn
        });
        session.set_theme(if theme == "light" {
            DesktopTheme::Light
        } else {
            DesktopTheme::Dark
        });
        session.show_mode(Mode::Analyze);
        session.offer_analyze_roots(&[root.join("project")]);
        let overview = devsweep_core::analysis::analyze_overview();
        assert!(
            overview
                .rows
                .iter()
                .any(|row| row.rule_id.as_deref() == Some("maven.repository"))
        );
        session.retry_overview();
        let Some(BackgroundJob::AnalyzeOverview { generation }) = session.take_jobs().pop() else {
            panic!("overview request")
        };
        assert!(session.apply_job(JobResult::AnalyzeOverview {
            generation,
            report: overview
        }));
        crate::view::run(session);
    }

    #[cfg(windows)]
    #[test]
    fn clean_managed_analyze_node_is_visible_and_cannot_be_checked() {
        let root = isolated_multi_cache_project();
        let project = root.join("sample");
        fs::create_dir_all(project.join("node_modules/pkg")).unwrap();
        fs::write(project.join("package.json"), "{}").unwrap();
        fs::create_dir_all(root.join("plain/node_modules")).unwrap();
        let mut session = Session::unbacked();
        session.show_mode(Mode::Analyze);
        session.offer_analyze_roots(std::slice::from_ref(&root));
        assert!(session.analyze_open_listed(0));
        let window = session.analyze_window().unwrap();
        let managed = window
            .snapshot()
            .nodes
            .iter()
            .find(|row| {
                row.clean_rule_id.as_deref() == Some("node.node_modules")
                    && row.name == "node_modules"
            })
            .unwrap();
        assert_eq!(managed.clean_rule_id.as_deref(), Some("node.node_modules"));
        let id = managed.id;
        let parent_id = managed.parent_id.unwrap();
        assert!(!window.board().eligible(parent_id));
        let plain_id = window
            .snapshot()
            .nodes
            .iter()
            .find(|row| row.name == "node_modules" && row.clean_rule_id.is_none())
            .unwrap()
            .id;
        assert!(window.board().eligible(plain_id));
        assert!(!window.board().eligible(id));
        session.analyze_mark(id, false);
        assert!(
            session
                .analyze_window()
                .unwrap()
                .board()
                .recycle_ids()
                .is_empty()
        );
        session.analyze_mark(plain_id, false);
        session.analyze_mark(parent_id, false);
        assert_eq!(
            session.analyze_window().unwrap().board().recycle_ids(),
            vec![plain_id]
        );
        #[cfg(windows)]
        {
            assert!(session.analyze_preview_recycle());
            let job = session.take_jobs().pop().unwrap();
            assert!(session.apply_job(job.run()));
            let (tx, rx) = std::sync::mpsc::channel();
            session.recycle_executor = Some(Arc::new(move |plan, digest, _| {
                let preview = devsweep_core::analysis::preview_analyze_trash_plan(plan)?;
                assert_eq!(preview.digest, digest);
                let moved: Vec<_> = preview.items.into_iter().map(|item| item.node_id).collect();
                tx.send(moved.clone()).unwrap();
                Ok(devsweep_core::analysis::AnalyzeTrashStrictReportV1 {
                    version: 1,
                    operation_id: plan.operation_id.clone(),
                    moved_node_ids: moved,
                    report: None,
                })
            }));
            assert!(session.confirm(session.confirmation().unwrap()));
            let job = session.take_jobs().pop().unwrap();
            assert!(session.apply_job(job.run()));
            assert_eq!(rx.try_recv().unwrap(), vec![plain_id]);
        }
        assert!(
            project.join("node_modules/pkg").is_dir() && root.join("plain/node_modules").is_dir()
        );
        session.analyze_open_clean();
        assert_eq!(session.shell.mode(), Mode::Clean);
        assert_eq!(session.clean.phase(), CleanPhase::Landing);
        assert!(session.clean.rows().is_empty());
        cleanup(&root);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens the native Clean review on an isolated Windows desktop"]
    fn native_project_occupancy_review() {
        let root = PathBuf::from(
            std::env::var_os("DEVSWEEP_OCCUPANCY_REVIEW_ROOT").expect("isolated project root"),
        );
        assert!(root.starts_with(std::env::temp_dir()));
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("devsweep-occupancy-")
        );
        let scene = std::env::var("DEVSWEEP_OCCUPANCY_REVIEW").unwrap();
        let (language, theme) = scene.split_once(':').unwrap();
        let mut source = Session::unbacked();
        source.set_scan_roots(vec![root.display().to_string()]);
        assert!(source.request_project_rows());
        drain_until_idle(&mut source);
        let rows = source.clean.rows().to_vec();
        assert!(
            rows.iter()
                .any(|r| r.rule_id == "node.node_modules" && !r.selectable())
        );
        assert!(
            rows.iter()
                .any(|r| r.rule_id == "node.next_cache" && r.selectable())
        );
        source.clean_begin_review();
        show_native_project_review(source, language, theme);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "isolated native project artifact review"]
    fn native_generated_project_review() {
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_GENERATED_ROOT").unwrap());
        assert!(root.starts_with(std::env::temp_dir()));
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("devsweep-generated-")
        );
        let scene = std::env::var("DEVSWEEP_GENERATED_REVIEW").unwrap();
        let (language, theme) = scene.split_once(':').unwrap();
        let mut source = Session::unbacked();
        source.set_scan_roots(vec![root.display().to_string()]);
        assert!(source.request_project_rows());
        drain_until_idle(&mut source);
        source.clean_begin_review();
        let rows = source.clean.rows().to_vec();
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|row| !row.selected_by_default && !source.clean.is_selected(&row.id))
        );
        let inspect = rows.iter().find(|r| r.rule_id == "zig.out").unwrap();
        assert!(!source.clean_click_row(&inspect.id));
        assert!(!source.clean_preview_selection());
        let vendor = rows
            .iter()
            .find(|r| r.rule_id == "composer.vendor")
            .unwrap();
        assert!(source.clean_click_row(&vendor.id));
        assert!(source.clean_preview_selection());
        drain_until_idle(&mut source);
        let mut dispatched = Vec::new();
        assert!(source.clean_confirm_execute_with(
            |_: &mut Session, start: CleanExecutionStart| {
                dispatched.extend(start.selected);
                true
            }
        ));
        assert_eq!(dispatched.len(), 1);
        assert_eq!(dispatched[0].as_str(), vendor.id);
        let mut live = Session::unbacked();
        live.set_scan_roots(vec![root.display().to_string()]);
        assert!(live.request_project_rows());
        drain_until_idle(&mut live);
        live.clean_begin_review();
        show_native_project_review(live, language, theme);
    }

    #[cfg(windows)]
    fn show_native_project_review(mut source: Session, language: &str, theme: &str) {
        source.set_locale(match language {
            "en" => Locale::En,
            "zh" => Locale::ZhCn,
            _ => panic!("unknown test language"),
        });
        source.set_theme(match theme {
            "light" => DesktopTheme::Light,
            "dark" => DesktopTheme::Dark,
            _ => panic!("unknown test theme"),
        });
        crate::view::run(source);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens the Software search fixture on a native private Windows desktop"]
    fn native_software_literal_search_receipt() {
        let scene = std::env::var("DEVSWEEP_SEARCH_SCENE").unwrap();
        let (lang, theme) = scene.split_once(':').unwrap();
        let mut session = Session::unbacked();
        session.set_locale(match lang {
            "en" => Locale::En,
            "zh" => Locale::ZhCn,
            _ => panic!("language"),
        });
        session.set_theme(match theme {
            "light" => DesktopTheme::Light,
            "dark" => DesktopTheme::Dark,
            _ => panic!("theme"),
        });
        session.show_mode(Mode::Software);
        let path = PathBuf::from(std::env::var_os("DEVSWEEP_SEARCH_INVENTORY").unwrap());
        assert!(path.starts_with(std::env::temp_dir()));
        let locale = session.locale();
        session.software_review.open_inventory_file(&path, locale);
        assert!(session.software_review.filtered_ids().len() >= 3);
        session.sync_software_rows();
        drop(session.take_jobs());
        crate::view::run(session);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens a native Analyze window for a disposable access-time fixture"]
    fn native_analyze_access_time_receipt() {
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_ACCESS_FIXTURE").unwrap());
        assert!(root.starts_with(std::env::temp_dir()));
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("devsweep-access-")
        );
        let scene = std::env::var("DEVSWEEP_ACCESS_SCENE").unwrap();
        let (lang, theme) = scene.split_once(':').unwrap();
        let mut session = Session::unbacked();
        session.set_locale(match lang {
            "en" => Locale::En,
            "zh" => Locale::ZhCn,
            _ => panic!("language"),
        });
        session.set_theme(match theme {
            "light" => DesktopTheme::Light,
            "dark" => DesktopTheme::Dark,
            _ => panic!("theme"),
        });
        session.show_mode(Mode::Analyze);
        assert!(session.analyze_open_isolated_root(root));
        assert!(session.analyze_window().unwrap().largest().files.len() >= 2);
        crate::view::run(session);
    }

    #[cfg(windows)]
    #[test]
    fn project_occupancy_session_excludes_busy_row_and_names_holder() {
        let root = isolated_multi_cache_project();
        let held = fs::File::open(root.join(".venv/payload")).unwrap();
        let mut session = Session::unbacked();
        session.set_scan_roots(vec![root.display().to_string()]);
        assert!(session.request_project_rows());
        drain_until_idle(&mut session);
        session.clean_begin_review();
        let id = session
            .clean
            .rows()
            .iter()
            .find(|row| row.rule_id == "python.venv_dot")
            .unwrap()
            .id
            .clone();
        assert!(!session.clean_click_row(&id));
        assert!(!session.clean_toggle_focused_row());
        assert!(!session.clean_preview_selection());
        let mut dispatched = Vec::new();
        let mut record = |_: &mut Session, start: CleanExecutionStart| {
            dispatched.extend(start.selected);
            true
        };
        assert!(!session.clean_confirm_execute_with(&mut record));
        let lines = crate::view::panel_lines(&session, None).join("\n");
        assert!(
            lines.contains(&format!("PID {}", std::process::id())),
            "{lines}"
        );
        let sibling = session
            .clean
            .rows()
            .iter()
            .find(|row| row.rule_id == "python.pytest_cache")
            .unwrap()
            .id
            .clone();
        assert!(session.clean_click_row(&sibling));
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        assert!(session.clean_confirm_execute_with(record));
        assert_eq!(dispatched.len(), 1);
        assert_eq!(dispatched[0].as_str(), sibling);
        drop(held);
        cleanup(&root);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens the comparison on a private Windows desktop"]
    fn native_analyze_comparison_receipt() {
        let root = PathBuf::from(std::env::var_os("DEVSWEEP_COMPARE_FIXTURE").unwrap());
        assert!(root.starts_with(std::env::temp_dir()));
        let baseline = root.with_file_name("baseline.json");
        let scene = std::env::var("DEVSWEEP_COMPARE_SCENE").unwrap();
        let (lang, theme) = scene.split_once(':').unwrap();
        let mut session = Session::unbacked();
        session.set_locale(if lang == "en" {
            Locale::En
        } else {
            Locale::ZhCn
        });
        session.set_theme(if theme == "light" {
            DesktopTheme::Light
        } else {
            DesktopTheme::Dark
        });
        session.show_mode(Mode::Analyze);
        assert!(session.analyze_open_isolated_root(root));
        let window = session.analyze_window_mut().unwrap();
        let (snapshot, first) = window.begin_comparison();
        let (_, second) = window.begin_comparison();
        window.finish_comparison(&snapshot, first, Err("stale"));
        assert!(window.comparison.is_none());
        let result = AnalyzeWindow::compare_file(&baseline, &snapshot).unwrap();
        assert!(result.rows.len() >= 3);
        window.finish_comparison(&snapshot, second, Ok(result));
        crate::view::run(session);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens native Clean with a redirected, disposable Downloads known folder"]
    fn native_downloads_review() {
        mod test_hive {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../crates/devsweep-core/tests/support/downloads_hive.rs"
            ));
        }
        test_hive::use_fixture_hive();
        let build = || {
            let mut session = Session::unbacked();
            session.clean_choose_scope(CleanScope::Downloads);
            assert!(session.clean_start_selected_scope());
            drain_until_idle(&mut session);
            session.clean_begin_review();
            assert_eq!(session.clean.rows().len(), 1);
            assert_eq!(session.clean.selected_count(), 0);
            let row = &session.clean.rows()[0];
            assert_eq!(row.rule_id, "windows.downloads.old_msi");
            assert_eq!(
                PathBuf::from(row.path.as_ref().unwrap()),
                PathBuf::from(env::var_os("DEVSWEEP_DOWNLOADS_TARGET").unwrap())
            );
            assert!(row.selectable() && !row.selected_by_default);
            session
        };
        let mut session = build();
        assert!(!session.clean_preview_selection());
        let id = session.clean.rows()[0].id.clone();
        assert!(session.clean.toggle_selected(&id));
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        assert!(session.clean_confirm_execute_with(|_, start| {
            assert_eq!(start.selected.len(), 1);
            true
        }));
        let mut session = build();
        let scene = env::var("DEVSWEEP_DOWNLOADS_SCENE").unwrap();
        let (lang, theme) = scene.split_once(':').unwrap();
        session.set_locale(if lang == "zh" {
            Locale::ZhCn
        } else {
            Locale::En
        });
        session.set_theme(if theme == "dark" {
            DesktopTheme::Dark
        } else {
            DesktopTheme::Light
        });
        crate::view::run(session);
    }

    #[cfg(windows)]
    mod stable_browsers {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../crates/devsweep-core/tests/support/stable_browsers.rs"
        ));
    }

    #[cfg(windows)]
    mod jetbrains_fixture {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../crates/devsweep-core/tests/support/jetbrains.rs"
        ));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens an isolated native JetBrains Clean review"]
    fn native_jetbrains_cache_review() {
        let root = PathBuf::from(env::var_os("DEVSWEEP_JETBRAINS_FIXTURE").unwrap());
        assert!(
            root.is_absolute()
                && root
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("devsweep-jetbrains-")
        );
        for (key, sub) in [
            ("LOCALAPPDATA", "Local"),
            ("APPDATA", "Roaming"),
            ("USERPROFILE", "Home"),
            ("TEMP", "Temp"),
        ] {
            assert_eq!(PathBuf::from(env::var_os(key).unwrap()), root.join(sub));
        }
        let (mut expected, kept) = jetbrains_fixture::plant(&root);
        expected.sort();
        let cli = std::process::Command::new(env::var_os("DEVSWEEP_JETBRAINS_CLI").unwrap())
            .args(["clean", "scan", "--scope", "global", "--format", "json"])
            .output()
            .unwrap();
        assert!(matches!(cli.status.code(), Some(0 | 5)));
        let json: serde_json::Value = serde_json::from_slice(&cli.stdout).unwrap();
        let rows = json["data"]["plan"]["targets"].as_array().unwrap();
        let mut paths: Vec<_> = rows
            .iter()
            .filter(|r| r["rule_id"] == jetbrains_fixture::RULE)
            .map(|r| {
                assert_eq!(r["selected_by_default"], false);
                PathBuf::from(r["path"].as_str().unwrap())
            })
            .collect();
        paths.sort();
        assert_eq!(paths, expected);
        let fresh = || {
            let mut session = Session::unbacked();
            session.clean_choose_scope(CleanScope::Global);
            assert!(!session.clean_start_selected_scope());
            assert!(session.clean_confirm_global_scan());
            drain_until_idle(&mut session);
            session.clean_begin_review();
            session
        };
        let mut session = fresh();
        let mut desktop: Vec<_> = session
            .clean
            .rows()
            .iter()
            .filter(|r| r.rule_id == jetbrains_fixture::RULE)
            .map(|r| {
                assert!(r.selectable() && !r.selected_by_default);
                PathBuf::from(r.path.as_ref().unwrap())
            })
            .collect();
        desktop.sort();
        assert_eq!(desktop, paths);
        let vendor = session
            .clean
            .rows()
            .iter()
            .find(|r| r.rule_id == "jetbrains.caches")
            .unwrap();
        assert!(!vendor.selectable());
        assert!(!session.clean_confirm_execute_with(|_, _| panic!("no selection")));
        let expected_ids = session
            .clean
            .groups()
            .iter()
            .find(|g| g.id == jetbrains_fixture::RULE)
            .unwrap()
            .selectable_ids
            .clone();
        session.clean_toggle_group(jetbrains_fixture::RULE);
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        assert!(session.clean_confirm_execute_with(|_, start| {
            let mut ids: Vec<_> = start
                .selected
                .iter()
                .map(|id| id.as_str().to_string())
                .collect();
            ids.sort();
            let mut expected_ids = expected_ids;
            expected_ids.sort();
            assert_eq!(ids, expected_ids);
            true
        }));
        assert!(kept.iter().all(|p| p.is_file()));
        let mut session = fresh();
        let scene = env::var("DEVSWEEP_JETBRAINS_SCENE").unwrap();
        let (lang, theme) = scene.split_once(':').unwrap();
        session.set_locale(if lang == "en" {
            Locale::En
        } else {
            Locale::ZhCn
        });
        session.set_theme(if theme == "light" {
            DesktopTheme::Light
        } else {
            DesktopTheme::Dark
        });
        crate::view::run(session);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "compares an isolated CLI fixture and opens the native Clean review"]
    fn native_stable_browser_review() {
        let root = PathBuf::from(env::var_os("DEVSWEEP_BROWSER_REVIEW_ROOT").unwrap());
        assert!(
            root.is_absolute()
                && root
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("devsweep-browsers-")
        );
        for (key, subdir) in [
            ("LOCALAPPDATA", "Local"),
            ("APPDATA", "Roaming"),
            ("USERPROFILE", "Home"),
            ("TEMP", "Temp"),
        ] {
            assert_eq!(PathBuf::from(env::var_os(key).unwrap()), root.join(subdir));
        }
        let (expected, _) = stable_browsers::plant(&root);
        let cli = std::process::Command::new(env::var_os("DEVSWEEP_BROWSER_REVIEW_CLI").unwrap())
            .args(["clean", "scan", "--scope", "global", "--format", "json"])
            .output()
            .unwrap();
        // The registered but malformed Profile 2 is a partial coverage result.
        assert_eq!(
            cli.status.code(),
            Some(5),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&cli.stdout).unwrap();
        let targets = json["data"]["plan"]["targets"].as_array().unwrap();
        let mut cli_rows: Vec<_> = targets
            .iter()
            .map(|row| {
                assert_eq!(row["selected_by_default"], false);
                (
                    row["rule_id"].as_str().unwrap().to_string(),
                    PathBuf::from(row["path"].as_str().unwrap()),
                )
            })
            .collect();
        cli_rows.sort();
        assert_eq!(cli_rows, expected);
        let mut session = Session::unbacked();
        session.clean_choose_scope(CleanScope::Global);
        assert!(!session.clean_start_selected_scope());
        assert!(session.clean_confirm_global_scan());
        drain_until_idle(&mut session);
        session.clean_begin_review();
        let mut desktop: Vec<_> = session
            .clean
            .rows()
            .iter()
            .map(|row| {
                assert!(row.selectable() && !row.selected_by_default);
                (
                    row.rule_id.clone(),
                    PathBuf::from(row.path.as_ref().unwrap()),
                )
            })
            .collect();
        desktop.sort();
        assert_eq!(desktop, cli_rows);
        for (id, name) in [
            ("brave", "Brave"),
            ("vivaldi", "Vivaldi"),
            ("opera", "Opera"),
            ("opera_gx", "Opera GX"),
        ] {
            let group_id = format!("windows.{id}.cache");
            let group = session
                .clean
                .groups()
                .iter()
                .find(|g| g.id == group_id)
                .unwrap();
            assert_eq!(group.title(Locale::En), format!("{name} · Browser cache"));
            assert_eq!(group.title(Locale::ZhCn), format!("{name} · 浏览器缓存"));
            assert_eq!(group.selectable_ids.len(), 2);
        }
        let mut dispatch = Vec::new();
        assert!(!session.clean_confirm_execute_with(|_, _| panic!("no selection")));
        session.clean_toggle_group("windows.brave.cache");
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        assert!(session.clean_confirm_execute_with(|_, start| {
            dispatch.extend(start.selected);
            true
        }));
        assert_eq!(dispatch.len(), 2);
        let mut session = Session::unbacked();
        session.clean_choose_scope(CleanScope::Global);
        assert!(!session.clean_start_selected_scope());
        assert!(session.clean_confirm_global_scan());
        drain_until_idle(&mut session);
        session.clean_begin_review();
        assert_eq!(session.clean.selected_count(), 0);
        let scene = env::var("DEVSWEEP_BROWSER_REVIEW_SCENE").unwrap();
        let (lang, theme) = scene.split_once(':').unwrap();
        session.set_locale(match lang {
            "en" => Locale::En,
            "zh" => Locale::ZhCn,
            _ => unreachable!(),
        });
        session.set_theme(match theme {
            "light" => DesktopTheme::Light,
            "dark" => DesktopTheme::Dark,
            _ => unreachable!(),
        });
        crate::view::run(session);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens the native Clean review with disposable application registrations"]
    fn native_communication_review() {
        mod registry {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../crates/devsweep-core/tests/support/communication_hives.rs"
            ));
        }
        registry::use_fixture_hives();
        let mut session = Session::unbacked();
        session.clean_choose_scope(CleanScope::Global);
        assert!(!session.clean_start_selected_scope());
        assert!(session.clean_confirm_global_scan());
        drain_until_idle(&mut session);
        session.clean_begin_review();
        let mut desktop: Vec<_> = session
            .clean
            .rows()
            .iter()
            .filter(|r| r.rule_id.ends_with(".webcache") && r.selectable())
            .map(|r| {
                assert!(!r.selected_by_default);
                (r.rule_id.clone(), PathBuf::from(r.path.as_ref().unwrap()))
            })
            .collect();
        desktop.sort();
        let input = std::fs::read(env::var_os("DEVSWEEP_COMMUNICATION_SCAN").unwrap()).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&input).unwrap();
        let mut cli: Vec<_> = report["data"]["plan"]["targets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["rule_id"].as_str().unwrap().ends_with(".webcache"))
            .map(|r| {
                (
                    r["rule_id"].as_str().unwrap().to_owned(),
                    PathBuf::from(r["path"].as_str().unwrap()),
                )
            })
            .collect();
        cli.sort();
        assert_eq!(desktop, cli);
        assert_eq!(desktop.len(), 12);
        for (rule, name) in [
            ("discord", "Discord"),
            ("slack", "Slack"),
            ("zoom", "Zoom Workplace"),
            ("vesktop", "Vesktop"),
        ] {
            let id = format!("windows.{rule}.webcache");
            let group = session.clean.groups().iter().find(|g| g.id == id).unwrap();
            assert_eq!(group.title(Locale::En), format!("{name} · Web cache"));
            assert_eq!(group.title(Locale::ZhCn), format!("{name} · 网页缓存"));
            assert_eq!(group.selectable_ids.len(), 3);
        }
        assert_eq!(session.clean.selected_count(), 0);
        session.clean_toggle_group("windows.discord.webcache");
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        assert!(session.clean_confirm_execute_with(|_, start| {
            assert_eq!(start.selected.len(), 3);
            true
        }));
        let mut session = Session::unbacked();
        session.clean_choose_scope(CleanScope::Global);
        assert!(!session.clean_start_selected_scope());
        assert!(session.clean_confirm_global_scan());
        drain_until_idle(&mut session);
        session.clean_begin_review();
        registry::restore_hives();
        let scene = env::var("DEVSWEEP_COMMUNICATION_SCENE").unwrap();
        let (language, theme) = scene.split_once(':').unwrap();
        session.set_locale(if language == "zh" {
            Locale::ZhCn
        } else {
            Locale::En
        });
        session.set_theme(if theme == "dark" {
            DesktopTheme::Dark
        } else {
            DesktopTheme::Light
        });
        crate::view::run(session);
    }

    #[test]
    fn clean_session_keyboard_flow_previews_and_refuses_a_stale_digest() {
        let root = isolated_multi_cache_project();
        let mut session = Session::unbacked();
        assert_eq!(session.shell().mode(), Mode::Clean);
        session.set_scan_roots(vec![root.display().to_string()]);

        // The landing render never scans; requesting rows is an explicit action.
        assert!(session.request_project_rows());
        assert_eq!(session.shell().activity(), Activity::Busy);
        assert!(drain_until_idle(&mut session) > 0);
        assert_eq!(session.shell().activity(), Activity::Idle);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);
        assert!(session.clean_workbench().rows().len() >= 3);
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean),
            session.clean_workbench().row_ids()
        );
        assert_eq!(
            session.clean_outcome(),
            None,
            "a completed scan with rows has no outcome notice"
        );

        // Alt+Down moves the row cursor without changing the mode; Space
        // toggles the focused row and keeps the marker in the painted panel.
        session.apply_key(NavKey::RowDown);
        let cursor = session
            .shell()
            .selection(Mode::Clean)
            .expect("row cursor")
            .to_string();
        assert_eq!(session.shell().mode(), Mode::Clean);
        let rule = session
            .clean_workbench()
            .row(&cursor)
            .expect("cursor row exists")
            .rule_id
            .clone();
        assert!(session.clean_toggle_focused_row(), "space selects the row");
        assert!(session.clean_workbench().is_selected(&cursor));
        let lines = crate::view::panel_lines(&session, None);
        let marked = format!("> [x] {rule}");
        assert!(
            lines.iter().any(|line| line.starts_with(&marked)),
            "panel missing {marked:?}: {lines:?}"
        );
        assert!(
            !session.clean_toggle_focused_row(),
            "space toggles the row back off"
        );
        assert!(
            session.clean_toggle_focused_row(),
            "space toggles the row on"
        );
        let summary = lines
            .iter()
            .find(|line| line.starts_with("Selected: "))
            .expect("selection summary line");
        assert!(
            summary.contains(&cursor),
            "the review summary lists the selected id: {summary}"
        );

        // The preview digest comes from the shared core services.
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        let preview = session
            .clean_workbench()
            .preview()
            .expect("preview")
            .clone();
        assert!(preview.digest.starts_with("sha256:"));
        assert_eq!(preview.count, 1);
        let lines = crate::view::panel_lines(&session, None);
        assert!(
            lines.iter().any(|line| line.contains(&preview.digest)),
            "panel must render the live digest: {lines:?}"
        );

        session.clean_begin_review();
        let prior = session.confirmation().unwrap();
        assert!(session.clean_preview_selection());
        drain_until_idle(&mut session);
        assert_ne!(session.confirmation(), Some(prior));
        session.clean_set_search("cache");
        for _ in 0..3 {
            session.apply_key(NavKey::Enter);
            assert_eq!(session.shell().activity(), Activity::Idle);
            assert!(session.clean_workbench().preview_matches_current());
        }
        session.clean_set_search("");

        // Any selection change invalidates the digest. The confirm gate
        // refuses without starting a worker and never moves a file.
        let second = session
            .clean_workbench()
            .rows()
            .iter()
            .map(|row| row.id.clone())
            .find(|id| id != &cursor)
            .expect("second row");
        assert!(session.clean_click_row(&second));
        assert!(
            !session.clean_confirm_execute(),
            "a changed selection must refuse to execute"
        );
        assert_eq!(
            session.clean_outcome(),
            Some(CleanOutcomeNotice::ConfirmationRequired)
        );
        assert_eq!(
            session.shell().activity(),
            Activity::Idle,
            "a refused confirm must not start a worker"
        );
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);
        assert!(session.clean_workbench().preview().is_none());
        let lines = crate::view::panel_lines(&session, None);
        assert_eq!(
            lines.last(),
            Some(&crate::copy::clean_outcome_confirmation_required(Locale::En).to_string())
        );
        assert!(
            root.join(".pytest_cache").join("payload").is_file(),
            "a stale digest must never move the fixture"
        );
        workbench_cleanup(&root);
    }

    #[test]
    fn clean_all_keeps_requested_and_effective_scope_separate_on_rescan() {
        let root = isolated_multi_cache_project();
        let mut session = Session::unbacked();
        session.set_scan_roots(vec![root.display().to_string()]);
        session.clean_choose_scope(CleanScope::All);
        assert!(session.clean_start_selected_scope());
        drain_until_idle(&mut session);
        assert_eq!(session.clean.selected_scope(), CleanScope::All);
        assert_eq!(session.clean.effective_scope(), Some(CleanScope::Project));
        assert!(session.clean.global_omitted());
        assert!(session.clean_rescan());
        drain_until_idle(&mut session);
        assert!(session.clean.global_omitted());
        session.clean_request_global_confirmation();
        assert!(session.clean.take_global_confirmation());
        assert!(!session.clean.take_global_confirmation());
        workbench_cleanup(&root);
    }

    #[test]
    fn clean_landing_root_check_start_failure_keeps_folders_editable() {
        let root = isolated_multi_cache_project();
        let files = PreferenceFiles::new(root.join("settings"), root.join("protect.json"));
        let mut session = Session::launch(files);
        session.enable_background_jobs();
        session.refuse_worker_start();
        assert!(session.clean_pick_scan_root(root.clone()));
        session.dispatch_queued();
        assert_eq!(session.root_notice(), Some(RootNotice::CheckFailed));
        assert!(!session.workers_pending());
        let saved = session.shell().scan_roots()[0].clone();
        assert!(session.clean_edit_scan_root(&saved, None));
        assert!(session.shell().scan_roots().is_empty());
        assert_eq!(session.root_notice(), None);
        assert!(root.join(".pytest_cache").join("payload").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clean_landing_adding_a_folder_preserves_unavailable_siblings_and_rejects_late_checks() {
        let root = isolated_multi_cache_project();
        let files = PreferenceFiles::new(root.join("settings"), root.join("protect.json"));
        let old = root.join("旧项目");
        fs::create_dir(&old).unwrap();
        let mut first = Session::launch(files.clone());
        assert!(first.clean_pick_scan_root(old.clone()));
        fs::remove_dir(&old).unwrap();

        let mut session = Session::launch(files.clone());
        session.enable_background_jobs();
        let initial = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(initial));
        let retained = session.shell().scan_roots()[0].clone();
        assert!(session.root_unavailable(&retained));
        assert!(!session.clean_pick_scan_root(old));
        assert_eq!(session.root_notice(), Some(RootNotice::Invalid));
        assert!(session.clean_pick_scan_root(root.clone()));
        assert_eq!(session.shell().scan_roots().len(), 2);
        assert_eq!(session.shell().scan_roots()[0], retained);
        assert_eq!(session.root_notice(), None);
        let late = session.take_jobs().pop().unwrap().run();
        assert!(session.clean_pick_scan_root(root.clone()));
        assert_eq!(session.shell().scan_roots().len(), 2);
        assert!(!session.apply_job(late));
        let latest = session.take_jobs().pop().unwrap().run();
        assert!(session.apply_job(latest));
        assert!(session.root_unavailable(&retained));
        assert!(!session.root_unavailable(&session.shell().scan_roots()[1]));
        assert_eq!(
            Session::launch(files.clone()).shell().scan_roots(),
            session.shell().scan_roots()
        );
        let sibling = session.shell().scan_roots()[1].clone();
        assert!(session.clean_edit_scan_root(&retained, Some(root.join(".pytest_cache"))));
        assert_eq!(session.shell().scan_roots()[1], sibling);
        assert!(!session.clean_edit_scan_root(&retained, None));
        assert!(session.clean_edit_scan_root(&sibling, None));
        let remaining = session.shell().scan_roots()[0].clone();
        assert!(remaining.ends_with(".pytest_cache"));
        assert_eq!(
            Session::launch(files.clone()).shell().scan_roots(),
            &[remaining.as_str()]
        );
        session.clean_choose_scope(CleanScope::All);
        session.clean_request_global_confirmation();
        assert!(session.clean_edit_scan_root(&remaining, None));
        assert!(Session::launch(files).shell().scan_roots().is_empty());
        assert!(!session.clean_confirm_global_scan());
        assert!(root.join(".pytest_cache").join("payload").is_file());
        assert_eq!(session.shell().activity(), Activity::Idle);
        cleanup(&root);
    }

    #[test]
    fn clean_landing_root_enter_cannot_consume_global_consent() {
        for scope in [CleanScope::Global, CleanScope::All] {
            let mut session = Session::unbacked();
            assert!(session.install_clean_review_fixture("en:landing"));
            session.clean_choose_scope(scope);
            session.clean_request_global_confirmation();
            session.apply_key(NavKey::Enter);
            assert_eq!(
                session.clean_workbench().prompt(),
                CleanLandingPrompt::ConfirmGlobal
            );
            session.apply_key(NavKey::Escape);
            assert_eq!(session.clean_workbench().prompt(), CleanLandingPrompt::None);
            assert_eq!(session.shell().activity(), Activity::Idle);
        }
    }

    #[test]
    fn clean_landing_stale_folder_edit_disarms_consent_before_showing_reloaded_roots() {
        let root = isolated_multi_cache_project();
        let files = PreferenceFiles::new(root.join("settings"), root.join("protect.json"));
        let mut session = Session::launch(files.clone());
        assert!(session.clean_pick_scan_root(root.clone()));
        assert!(!session.clean_workbench().root_session_only());
        session.clean_choose_scope(CleanScope::All);
        session.clean_request_global_confirmation();
        assert_eq!(
            session.clean_workbench().prompt(),
            CleanLandingPrompt::ConfirmGlobal
        );

        preferences::save_scan_roots(&files, session.shell().scan_roots(), &[]).unwrap();
        assert!(!session.clean_pick_scan_root(root.clone()));
        assert!(session.shell().scan_roots().is_empty());
        assert_eq!(session.clean_workbench().prompt(), CleanLandingPrompt::None);
        assert_eq!(session.shell().activity(), Activity::Idle);
        cleanup(&root);
    }

    #[test]
    fn clean_landing_fixtures_keep_scale_and_scope_but_never_grant_a_scan() {
        for (scene, locale, scale, roots, temporary) in [
            ("zh:empty:125", Locale::ZhCn, 125, 0, false),
            ("en:session:110", Locale::En, 110, 1, true),
            ("zh:missing", Locale::ZhCn, 100, 1, false),
            ("en:long:100", Locale::En, 100, 2, false),
        ] {
            let mut session = Session::unbacked();
            assert!(session.install_clean_review_fixture(scene), "{scene}");
            session.enable_background_jobs();
            assert_eq!(session.locale(), locale);
            assert_eq!(session.text_scale(), scale);
            assert_eq!(session.shell().scan_roots().len(), roots);
            assert_eq!(session.clean_workbench().root_session_only(), temporary);
            assert_eq!(session.clean_workbench().phase(), CleanPhase::Landing);
            for scope in [
                CleanScope::Project,
                CleanScope::All,
                CleanScope::Global,
                CleanScope::Downloads,
            ] {
                session.clean_choose_scope(scope);
                assert!(!session.clean_start_selected_scope());
                assert!(!session.clean_confirm_global_scan());
                assert_eq!(session.shell().activity(), Activity::Idle);
            }
            assert!(session.take_jobs().is_empty());
        }
        for invalid in ["en:empty:101", "zh:long:", "en:landing:125:extra"] {
            assert!(!Session::unbacked().install_clean_review_fixture(invalid));
        }
    }

    #[test]
    fn clean_native_fixture_blocks_dispatch_even_after_scope_and_root_edits() {
        let mut session = Session::unbacked();
        assert!(session.install_clean_review_fixture("en:review"));
        session.clean_choose_scope(CleanScope::All);
        assert!(!session.clean_start_selected_scope());
        session.clean_request_global_confirmation();
        assert!(!session.clean_confirm_global_scan());
        assert!(session.shell.operation_id().is_none());
        assert!(session.clean.native_fixture().is_some());
        assert!(!session.clean_confirm_execute());
    }

    #[test]
    fn clean_native_fixture_cannot_navigate_to_host_backed_surfaces() {
        let mut session = Session::unbacked();
        assert!(session.install_clean_review_fixture("en:review"));
        session.enable_background_jobs();
        for mode in [Mode::Software, Mode::Optimize, Mode::Analyze, Mode::Status] {
            session.show_mode(mode);
            assert_eq!(session.shell.mode(), Mode::Clean);
        }
        for key in [NavKey::Left, NavKey::Right, NavKey::Up, NavKey::Down] {
            session.apply_key(key);
            assert_eq!(session.shell.mode(), Mode::Clean);
            assert!(!session.shell.menu_open());
        }
        session.toggle_menu();
        assert!(!session.shell.menu_open());
        for index in 0..MENU.len() {
            session.open_menu_item(index);
            assert_eq!(session.shell.surface(), Surface::Mode);
        }
        session.open_settings();
        assert_eq!(session.shell.surface(), Surface::Mode);
        assert!(!session.clean_ai_open());
        assert!(session.jobs.is_empty());
        assert!(session.shell.operation_id().is_none());
        for invalid in ["", "en", "fr:review", "en:unknown", "en:review:extra"] {
            let mut invalid_session = Session::unbacked();
            assert!(!invalid_session.install_clean_review_fixture(invalid));
            assert!(invalid_session.clean.native_fixture().is_none());
        }
    }

    #[test]
    fn clean_session_partial_outcome_is_rendered_from_the_workbench_notice() {
        let root = env::temp_dir().join(format!(
            "devsweep-gpui-c11-{}-session-missing-root",
            std::process::id()
        ));
        assert!(
            root.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.starts_with("devsweep-gpui-c11-")),
            "refusing a scan root outside the temp prefix"
        );
        let _ = fs::remove_dir_all(&root);
        let mut session = Session::unbacked();
        session.set_scan_roots(vec![root.display().to_string()]);
        // A leftover notice must not survive the next scan result.
        session.set_clean_outcome(Some(CleanOutcomeNotice::Canceled));
        assert_eq!(session.clean_outcome(), Some(CleanOutcomeNotice::Canceled));

        assert!(session.request_project_rows());
        assert!(drain_until_idle(&mut session) > 0);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Failed);
        assert_eq!(session.clean_outcome(), Some(CleanOutcomeNotice::Partial));
        assert!(session.clean_workbench().failure_detail().is_some());
        assert!(session.clean_workbench().rows().is_empty());
        assert!(session.shell().visible_row_ids(Mode::Clean).is_empty());
        let lines = crate::view::panel_lines(&session, None);
        assert_eq!(
            lines.last(),
            Some(&crate::copy::clean_outcome_partial(Locale::En).to_string())
        );
        assert!(
            lines
                .iter()
                .any(|line| line == crate::copy::clean_phase_failed(Locale::En))
        );

        // Retry keeps the accepted project scope and stays explicit.
        assert!(session.clean_rescan());
        assert!(drain_until_idle(&mut session) > 0);
        assert_eq!(session.clean_outcome(), Some(CleanOutcomeNotice::Partial));
        assert_eq!(session.shell().activity(), Activity::Idle);
        workbench_cleanup(&root);
    }

    #[test]
    fn clean_session_search_sort_and_window_stay_bounded_and_keep_selection() {
        let root = isolated_multi_cache_project();
        let mut session = Session::unbacked();
        session.set_scan_roots(vec![root.display().to_string()]);
        assert!(session.request_project_rows());
        assert!(drain_until_idle(&mut session) > 0);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);

        session.apply_key(NavKey::RowDown);
        let cursor = session
            .shell()
            .selection(Mode::Clean)
            .expect("row cursor")
            .to_string();
        assert!(session.clean_toggle_focused_row());

        // The search field drives the existing row query and keeps the
        // selection even while the selected row is filtered out.
        assert!(session.clean_set_search("mypy"));
        assert_eq!(session.shell().row_query(Mode::Clean), "mypy");
        let visible = session.shell().visible_row_ids(Mode::Clean);
        assert!(visible.len() <= VISIBLE_ROW_CAPACITY);
        assert!(visible.iter().all(|id| id.contains("mypy")), "{visible:?}");
        assert!(session.clean_workbench().is_selected(&cursor));
        assert!(
            !session.clean_set_search("mypy"),
            "unchanged query is a no-op"
        );
        assert!(session.clean_set_search(""));
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean),
            session.clean_workbench().row_ids()
        );

        // Sort cycles are projections over the accepted report: rows reorder
        // and the selection survives every step.
        let report_order = session.clean_workbench().rows().to_vec();
        assert!(session.clean_cycle_sort());
        assert_eq!(session.clean_workbench().sort(), CleanSort::Name);
        assert!(session.clean_workbench().is_selected(&cursor));
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean),
            session.clean_workbench().row_ids()
        );
        assert!(session.clean_cycle_sort());
        assert_eq!(session.clean_workbench().sort(), CleanSort::Size);
        assert!(session.clean_workbench().is_selected(&cursor));
        assert!(session.clean_cycle_sort());
        assert_eq!(session.clean_workbench().sort(), CleanSort::ReportOrder);
        assert_eq!(session.clean_workbench().rows(), report_order.as_slice());
        assert!(session.clean_workbench().is_selected(&cursor));

        // The bounded row window clamps at both ends.
        assert!(!session.scroll_rows(48));
        assert!(!session.scroll_rows(-48));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 0);
        assert!(
            !session.scroll_rows(-1),
            "scrolling past the start is a no-op"
        );
        assert!(session.clean_workbench().is_selected(&cursor));
        workbench_cleanup(&root);
    }

    #[test]
    fn clean_cycle_sort_reorders_a_found_workbench_without_changing_mode() {
        use crate::clean_workbench::{CleanRow, CleanRowScope};

        fn row(id: &str, rule_id: &str, bytes: u64) -> CleanRow {
            CleanRow {
                id: id.to_string(),
                plan_index: 0,
                rule_id: rule_id.to_string(),
                provider: "fixture".to_string(),
                scope: CleanRowScope::Global,
                path: Some(id.to_string()),
                bytes,
                size_complete: true,
                inspect_only: false,
                occupancy: None,
                ecosystem: devsweep_core::model::Ecosystem::Python,
                kind: devsweep_core::model::TargetKind::ToolCache,
                recycle_eligible: true,
                selected_by_default: false,
            }
        }

        let mut session = Session::unbacked();
        assert_eq!(session.shell().mode(), Mode::Clean);
        assert!(
            !session.clean_cycle_sort(),
            "a landing workbench is not Found"
        );
        assert_eq!(session.shell().mode(), Mode::Clean);

        session.clean.install_rows_for_test(vec![
            row("row-b", "node.dist", 10),
            row("row-a", "python.pytest_cache", 40),
            row("row-c", "python.mypy_cache", 40),
        ]);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);
        assert_eq!(
            session.clean_workbench().row_ids().to_vec(),
            ["row-b", "row-a", "row-c"]
        );

        assert!(session.clean_cycle_sort());
        assert_eq!(session.shell().mode(), Mode::Clean);
        assert_eq!(session.clean_workbench().sort(), CleanSort::Name);
        assert_eq!(
            session.clean_workbench().row_ids().to_vec(),
            ["row-b", "row-c", "row-a"]
        );
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean).to_vec(),
            ["row-b", "row-c", "row-a"]
        );

        session.show_mode(Mode::Software);
        assert!(session.clean_cycle_sort());
        assert_eq!(
            session.shell().mode(),
            Mode::Software,
            "sort must not change mode"
        );
        assert_eq!(session.clean_workbench().sort(), CleanSort::Size);
        assert_eq!(
            session.clean_workbench().row_ids().to_vec(),
            ["row-a", "row-c", "row-b"]
        );
    }

    #[test]
    fn clean_review_is_active_only_for_the_found_report_or_the_ai_review() {
        use crate::view::clean_review_is_active;
        use devsweep_core::ai::AiObservationV1;

        fn row(id: &str) -> crate::clean_workbench::CleanRow {
            crate::clean_workbench::CleanRow {
                id: id.to_string(),
                plan_index: 0,
                rule_id: "python.pytest_cache".to_string(),
                provider: "fixture".to_string(),
                scope: crate::clean_workbench::CleanRowScope::Global,
                path: Some(id.to_string()),
                bytes: 4,
                size_complete: true,
                inspect_only: false,
                occupancy: None,
                ecosystem: devsweep_core::model::Ecosystem::Python,
                kind: devsweep_core::model::TargetKind::ToolCache,
                recycle_eligible: true,
                selected_by_default: false,
            }
        }

        let mut session = Session::unbacked();
        assert!(!clean_review_is_active(&session), "landing is not a review");

        session.clean.install_rows_for_test(vec![row("row-a")]);
        assert!(clean_review_is_active(&session), "found rows are a review");

        session.show_mode(Mode::Software);
        assert!(
            !clean_review_is_active(&session),
            "another mode is not the Clean review"
        );
        session.show_mode(Mode::Clean);
        assert!(clean_review_is_active(&session));

        // Opening AI replaces the Found search field. Landing must not keep
        // Tab and Space bound to a field that is no longer painted.
        assert!(session.clean_ai_open());
        assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Landing);
        assert!(
            !clean_review_is_active(&session),
            "an AI landing over a Found report is not a review"
        );

        session.clean_ai.on_scan_result(CleanAiScanPayload {
            observation: Some(AiObservationV1 {
                schema: "devsweep.ai.observation.v1".to_string(),
                version: 1,
                providers: Vec::new(),
            }),
            error: None,
        });
        assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Review);
        assert!(
            clean_review_is_active(&session),
            "the AI review phase is a review"
        );

        session.open_menu_item(0);
        assert_eq!(session.shell().surface(), Surface::Settings);
        assert!(
            !clean_review_is_active(&session),
            "a menu surface is not a review"
        );
        session.apply_key(NavKey::Escape);
        assert_eq!(session.shell().surface(), Surface::Mode);
        assert!(clean_review_is_active(&session));

        assert!(session.clean_ai_close());
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);
        assert!(
            clean_review_is_active(&session),
            "closing AI returns review to the Found report"
        );
    }

    #[test]
    fn filtered_projection_is_cached_across_reads() {
        let mut shell = ShellState::new();
        let ids: Vec<String> = (0..10_000).map(|i| format!("clean-{i}")).collect();
        shell.set_row_ids(Mode::Clean, ids);
        let baseline = shell.filter_rebuild_count(Mode::Clean);
        for _ in 0..100 {
            assert!(shell.visible_row_ids(Mode::Clean).len() <= VISIBLE_ROW_CAPACITY);
        }
        assert_eq!(
            shell.filter_rebuild_count(Mode::Clean),
            baseline,
            "reads must never rebuild the row projection"
        );

        // A query change rebuilds the filtered projection exactly once.
        shell.set_row_query(Mode::Clean, "clean-900");
        assert_eq!(shell.filter_rebuild_count(Mode::Clean), baseline + 1);
        for _ in 0..100 {
            let visible = shell.visible_row_ids(Mode::Clean);
            assert!(visible.len() <= VISIBLE_ROW_CAPACITY);
            assert!(visible.iter().all(|id| id.contains("clean-900")));
        }
        assert_eq!(
            shell.filter_rebuild_count(Mode::Clean),
            baseline + 1,
            "filtered reads must be cached, not rebuilt per read"
        );

        // A new id set rebuilds the filtered projection exactly once more.
        shell.set_row_ids(Mode::Clean, vec!["clean-9000".to_string()]);
        assert_eq!(shell.filter_rebuild_count(Mode::Clean), baseline + 2);
        assert_eq!(shell.visible_row_ids(Mode::Clean), ["clean-9000"]);
        assert_eq!(shell.row_set_install_count(Mode::Clean), 2);
    }

    #[test]
    fn page_navigation_visits_exactly_the_matching_rows_in_both_directions() {
        for count in [0, 1, 47, 48, 49, 96, 97, 100, 10_000] {
            let mut session = Session::unbacked();
            let expected: Vec<_> = (0..count).map(|i| format!("id-{i}")).collect();
            session.set_row_ids(Mode::Software, expected.clone());
            let mut start = 0;
            for page in expected.chunks(48) {
                session.set_mode_row_window(Mode::Software, start);
                assert_eq!(session.shell().visible_row_ids(Mode::Software), page);
                start += 48;
            }
            session.set_mode_row_window(Mode::Software, usize::MAX);
            assert_eq!(
                session.shell().visible_row_ids(Mode::Software),
                expected.chunks(48).next_back().unwrap_or_default()
            );
            for page in expected.chunks(48).rev() {
                start -= 48;
                session.set_mode_row_window(Mode::Software, start);
                assert_eq!(session.shell().visible_row_ids(Mode::Software), page);
            }
            assert_eq!(session.shell().row_window_start(Mode::Software), 0);
        }
    }

    fn page_rows(count: usize) -> Vec<crate::clean_workbench::CleanRow> {
        use crate::clean_workbench::{CleanRow, CleanRowScope};
        (0..count)
            .map(|index| CleanRow {
                id: format!("clean-{index}"),
                plan_index: index as u32,
                rule_id: "python.fixture_rule".to_string(),
                provider: "python".to_string(),
                scope: CleanRowScope::Global,
                path: Some(format!("C:/fixture/clean-{index}")),
                bytes: 1,
                size_complete: true,
                inspect_only: false,
                occupancy: None,
                ecosystem: devsweep_core::model::Ecosystem::Python,
                kind: devsweep_core::model::TargetKind::ToolCache,
                recycle_eligible: true,
                selected_by_default: false,
            })
            .collect()
    }

    #[test]
    fn clean_distinguishes_same_name_roots_and_keeps_category_and_report_identity() {
        use crate::clean_workbench::CleanRowScope;
        let mut rows = page_rows(3);
        for (row, root) in rows
            .iter_mut()
            .zip(["C:/one/api", "D:/two/api", "C:/one/api"])
        {
            row.scope = CleanRowScope::Project { root: root.into() };
        }
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(rows);
        assert_eq!(
            session.shell.visible_row_ids(Mode::Clean),
            ["clean-0", "clean-2", "clean-1"]
        );
        assert!(session.clean_click_row("clean-2"));
        session.clean_toggle_grouping();
        assert_eq!(
            session.shell.visible_row_ids(Mode::Clean),
            ["clean-0", "clean-1", "clean-2"]
        );
        assert!(session.clean.is_selected("clean-2"));
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-2"));
    }

    #[test]
    fn clean_all_matches_preserves_hidden_selection_and_review_restores_search() {
        let mut rows = page_rows(4);
        for (row, id) in rows
            .iter_mut()
            .zip(["find-A", "B", "find-C", "find-command"])
        {
            row.id = id.into();
        }
        rows[3].recycle_eligible = false;
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(rows);
        assert!(session.clean_click_row("find-A"));
        assert!(session.clean_click_row("B"));
        assert!(session.clean_set_search("find-"));
        session.clean_clear_selected();
        assert_eq!(session.clean.selected_count(), 1);
        assert!(session.clean.is_selected("B"));
        session.clean_select_matching();
        assert_eq!(session.clean.selected_count(), 3);
        assert_eq!(session.hidden_selection_count(), 1);
        session.clean_show_selected(true);
        assert_eq!(
            session.shell.visible_row_ids(Mode::Clean),
            ["find-A", "B", "find-C"]
        );
        assert!(!session.clean_click_row("find-C"));
        assert_eq!(session.shell.visible_row_ids(Mode::Clean), ["find-A", "B"]);
        session.clean_show_selected(false);
        assert_eq!(session.search_query(), "find-");
        assert_eq!(
            session.shell.visible_row_ids(Mode::Clean),
            ["find-A", "find-C", "find-command"]
        );
    }

    #[test]
    fn clean_group_toggle_scopes_mixed_state_to_matching_eligible_rows_across_pages() {
        use crate::clean_workbench::GroupSelection;
        let mut rows = page_rows(102);
        rows[0].id = "match-a".into();
        rows[1].id = "hidden-b".into();
        rows[101].id = "match-c".into();
        for row in &mut rows[2..101] {
            row.id = format!("match-{}", row.plan_index);
        }
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(rows);
        assert!(session.clean_click_row("match-a"));
        assert!(session.clean_click_row("hidden-b"));
        assert!(session.clean_set_search("match-"));
        let group = session.clean.group_for_row("match-a").unwrap();
        assert_eq!(group.selection, GroupSelection::Mixed);
        assert_eq!(group.selected_count, 1);
        assert_eq!(group.ids.len(), 102);
        let group = group.id.clone();
        session.clean_toggle_group(&group);
        assert_eq!(session.clean.selected_count(), 102);
        assert!(session.clean.is_selected("match-c"));
        session.clean_toggle_group(&group);
        assert_eq!(session.clean.selected_count(), 1);
        assert!(session.clean.is_selected("hidden-b"));
        assert_eq!(session.hidden_selection_count(), 1);
    }

    #[test]
    fn page_navigation_keeps_focus_and_checks_independent_when_matches_change() {
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(page_rows(97));
        // Ignoring keeps this target at the page boundary; Inspect Only
        // targets instead belong to a separate review group.
        assert!(session.clean_toggle_row_ignored("clean-48"));
        assert!(session.clean_click_row("clean-47"));
        session.apply_key(NavKey::RowDown);
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-48"));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 48);
        assert!(!session.clean_toggle_focused_row());
        session.apply_key(NavKey::RowUp);
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-47"));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 0);
        assert!(session.scroll_rows(48));
        assert!(!session.clean_click_row("clean-47"));
        assert!(session.clean_workbench().is_selected("clean-47"));
        assert!(session.clean_set_search("nothing matches"));
        assert!(session.clean_focused_row_id().is_none());
        assert!(session.clean_set_search(""));
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-48"));
        assert_eq!(session.shell().selection(Mode::Clean), Some("clean-47"));
        assert!(session.scroll_rows(48));
        assert!(session.clean_click_row("clean-96"));
        assert_eq!(session.hidden_selection_count(), 0);
        assert!(session.clean_set_search("clean-96"));
        assert_eq!(session.hidden_selection_count(), 1);
        assert_eq!(session.shell().visible_row_ids(Mode::Clean), ["clean-96"]);
        assert!(session.clean_set_search("no matches"));
        assert!(session.clean_focused_row_id().is_none());
        assert!(!session.clean_toggle_focused_row());
        assert!(session.clean_set_search(""));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 96);
        assert!(session.clean_cycle_sort());
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-96"));
        assert!(
            session
                .shell()
                .visible_row_ids(Mode::Clean)
                .iter()
                .any(|id| id == "clean-96")
        );
        assert_eq!(session.clean_workbench().selected_count(), 2);
        assert!(session.clean_cycle_sort());
        session.set_row_ids(
            Mode::Clean,
            page_rows(96).into_iter().map(|row| row.id).collect(),
        );
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-95"));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 48);
        assert!(!session.clean_workbench().is_selected("clean-95"));
        session.apply_key(NavKey::RowFirst);
        session.apply_key(NavKey::RowUp);
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-0"));
        session.apply_key(NavKey::RowLast);
        session.apply_key(NavKey::RowDown);
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-95"));
    }

    #[test]
    fn page_navigation_restores_an_adjacent_cursor_after_loading_removes_the_last_row() {
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(page_rows(97));
        assert!(session.clean_click_row("clean-2"));
        assert!(session.scroll_rows(96));
        assert!(session.focus_visible_row("clean-96"));
        session.set_row_ids(Mode::Clean, Vec::new());
        assert!(session.clean_focused_row_id().is_none());
        session.set_row_ids(
            Mode::Clean,
            page_rows(96).into_iter().map(|row| row.id).collect(),
        );
        assert_eq!(session.clean_focused_row_id().as_deref(), Some("clean-95"));
        assert!(!session.clean_workbench().is_selected("clean-95"));
        assert!(session.clean_workbench().is_selected("clean-2"));
        assert!(session.focus_visible_row("clean-52"));
        assert!(session.clean_toggle_focused_row());
        assert!(session.clean_workbench().is_selected("clean-52"));
        assert_eq!(session.clean_workbench().selected_count(), 2);
    }

    #[test]
    fn page_navigation_keeps_filtered_maintenance_checks_without_dispatch() {
        let mut session = Session::unbacked();
        session.show_mode(Mode::Optimize);
        session.select_mode_row(Mode::Optimize, "maintenance.retrim");
        session.apply_key(NavKey::Enter);
        session.set_search_query("not-in-the-catalogue".into());
        assert!(session.shell().visible_row_ids(Mode::Optimize).is_empty());
        assert_eq!(session.hidden_selection_count(), 1);
        session.apply_key(NavKey::Enter);
        session.set_search_query("ReTrim".into());
        assert_eq!(
            session.shell().visible_row_ids(Mode::Optimize),
            ["maintenance.retrim"]
        );
        assert_eq!(session.hidden_selection_count(), 0);
        assert_eq!(session.batch().selected, ["maintenance.retrim"]);
        assert!(session.take_jobs().is_empty());
    }

    #[test]
    fn page_navigation_in_results_and_review_is_bounded_and_never_grants_authority() {
        for scene in ["en:pages", "zh:results-pages"] {
            let mut session = Session::unbacked();
            assert!(session.install_clean_review_fixture(scene));
            assert!(!session.scroll_rows(-48));
            for (start, end, delta) in [(0, 48, 48), (48, 96, 48), (96, 100, -48), (48, 96, -48)] {
                let page = session.shell().row_page(Mode::Clean);
                assert_eq!(page.range(), start..end);
                assert_eq!(page.total, 100);
                for (index, id) in (start..end).zip(session.shell().visible_row_ids(Mode::Clean)) {
                    assert_eq!(id, &format!("fixture-{index}"));
                    if let Some(results) = session.clean_workbench().execution() {
                        assert!(results.outcome(id).is_some());
                    }
                }
                if start == 96 {
                    assert!(!session.scroll_rows(48));
                    assert!(!session.clean_click_row("fixture-99"));
                }
                assert!(session.scroll_rows(delta));
            }
            assert_eq!(session.shell().row_window_start(Mode::Clean), 0);
            assert!(!session.clean_preview_selection());
            assert!(!session.clean_confirm_execute());
        }
    }

    #[test]
    fn project_shortcut_only_scans_from_the_foreground_clean_page() {
        let root = isolated_pytest_project();
        let mut session = Session::unbacked();
        session.set_scan_roots(vec![root.display().to_string()]);
        session.toggle_menu();
        assert!(!session.request_project_rows());
        session.toggle_menu();
        session.open_settings();
        assert!(!session.request_project_rows());
        session.apply_key(NavKey::Escape);
        session.begin_clean_screen();
        assert!(!session.request_project_rows());
        session.apply_key(NavKey::Escape);
        session.show_mode(Mode::Status);
        assert!(!session.request_project_rows());
        assert_eq!(session.shell().activity(), Activity::Idle);

        session.show_mode(Mode::Clean);
        assert!(session.request_project_rows());
        session.show_mode(Mode::Status);
        assert!(drain_until_idle(&mut session) > 0);
        assert!(session.shell().visible_row_ids(Mode::Status).is_empty());
        session.show_mode(Mode::Clean);
        assert!(!session.shell().visible_row_ids(Mode::Clean).is_empty());
        cleanup(&root);
    }

    #[test]
    fn page_navigation_in_ai_keeps_the_path_match_and_rejects_sensitive_rows() {
        use crate::clean_ai::{AiCategory, isolated_ai_review_home};
        let home = isolated_ai_review_home();
        for index in 0..97 {
            let dir = home.join(format!("cache/regen-{index:02}"));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("data.bin"), b"test").unwrap();
        }
        let root = isolated_pytest_project();
        let mut session = Session::unbacked();
        session.set_scan_roots(vec![root.display().to_string()]);
        assert!(session.clean_ai_open());
        assert!(session.clean_ai_scan_home(home.clone()));
        assert!(drain_until_idle(&mut session) > 0);
        let ids = session.clean_ai().active_row_ids().to_vec();
        assert_eq!(ids.len(), 100);
        assert!(session.scroll_rows(48));
        let started = session.request_project_rows();
        drain_until_idle(&mut session);
        cleanup(&root);
        assert_eq!(session.shell().row_page(Mode::Clean).range(), 48..96);
        assert!(!started, "F9 must not dispatch a project scan in AI review");
        assert_eq!(session.shell().visible_row_ids(Mode::Clean), &ids[48..96]);
        let id = ids[48..96]
            .iter()
            .find(|id| session.clean_ai().row(id).unwrap().selectable())
            .unwrap();
        assert!(session.clean_click_row(id));
        let path = session.clean_ai().row(id).unwrap().relative_path.clone();
        assert!(session.clean_set_search(path));
        assert_eq!(session.clean_focused_row_id().as_ref(), Some(id));
        assert!(session.clean_set_search(""));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 48);
        assert!(session.clean_ai_set_category(AiCategory::Sensitive));
        assert_eq!(session.hidden_selection_count(), 1);
        session.apply_key(NavKey::RowFirst);
        assert!(!session.clean_toggle_focused_row());
        assert_eq!(session.clean_ai().total_selected_count(), 1);
        assert!(session.clean_ai_set_category(AiCategory::Cache));
        assert!(session.clean_ai().is_selected(id));
        crate::clean::cleanup(&home);
    }

    #[test]
    fn page_navigation_moves_over_the_full_ten_thousand_id_set() {
        let started = std::time::Instant::now();
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(page_rows(10_000));
        assert_eq!(session.shell().window_row_count(Mode::Clean), 10_000);
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean).len(),
            VISIBLE_ROW_CAPACITY
        );

        let first = started.elapsed();
        let mut visited = 0;
        for reverse in [false, true] {
            for step in 0..209 {
                let page = if reverse { 208 - step } else { step };
                let expected = page * 48..(page * 48 + 48).min(10_000);
                let ids = session.shell().visible_row_ids(Mode::Clean);
                assert_eq!(ids.len(), expected.len());
                for (id, index) in ids.iter().zip(expected) {
                    let row = session.clean_workbench().row(id).unwrap();
                    assert_eq!(row.id, format!("clean-{index}"));
                    assert!(session.clean_workbench().row_selectable(row));
                    visited += 1;
                }
                assert_eq!(
                    session.scroll_rows(if reverse { -48 } else { 48 }),
                    step < 208
                );
            }
        }
        eprintln!(
            "first={first:?} traversal={:?} visits={visited}",
            started.elapsed()
        );
        assert_eq!(visited, 20_000);
        // PageDown and PageUp scroll over the full filtered count and clamp at
        // both ends.
        assert!(session.scroll_rows(VISIBLE_ROW_CAPACITY as isize));
        assert_eq!(
            session.shell().row_window_start(Mode::Clean),
            VISIBLE_ROW_CAPACITY
        );
        assert!(session.scroll_rows(20_000));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 9_984);
        let visible = session.shell().visible_row_ids(Mode::Clean);
        assert_eq!(visible, &session.clean_workbench().row_ids()[9_984..10_000]);
        assert!(!session.scroll_rows(48));
        assert!(session.scroll_rows(-20_000));
        assert_eq!(session.shell().row_window_start(Mode::Clean), 0);
        assert!(
            !session.scroll_rows(-1),
            "scrolling past the start is a no-op"
        );

        // Explicit targeting reveals an off-page ID. Manual paging then wins.
        session.select_mode_row(Mode::Clean, "clean-9000");
        assert_eq!(session.shell().row_window_start(Mode::Clean), 8_976);
        assert_eq!(
            session.clean_focused_row_id().as_deref(),
            Some("clean-9000")
        );
        assert!(session.scroll_rows(VISIBLE_ROW_CAPACITY as isize));
        let visible = session.shell().visible_row_ids(Mode::Clean);
        assert!(!visible.iter().any(|id| id == "clean-9000"));
        assert_eq!(session.shell().selection(Mode::Clean), Some("clean-9000"));
        let lines = crate::view::panel_lines(&session, None);
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("C:/fixture/clean-9000"))
        );

        // Search keeps operating over the full id set while the window moved.
        assert!(session.clean_set_search("clean-9999"));
        let visible = session.shell().visible_row_ids(Mode::Clean);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0], "clean-9999");
        assert_eq!(session.shell().selection(Mode::Clean), Some("clean-9000"));
        assert!(session.clean_set_search(""));
        assert_eq!(
            session.shell().window_row_count(Mode::Clean),
            10_000,
            "clearing the query must restore the full filtered count"
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "10k page navigation must stay under one second: {:?}",
            started.elapsed()
        );
    }

    fn isolated_support(test: &str) -> Option<PathBuf> {
        const KEY: &str = "DEVSWEEP_SUPPORT_CHILD";
        if let Some(root) = env::var_os(KEY).map(PathBuf::from) {
            assert_eq!(env::current_dir().unwrap(), root);
            assert!(
                root.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("devsweep-support-")
            );
            assert_eq!(env::var_os("APPDATA").unwrap(), root.join("Roaming"));
            assert_eq!(env::var_os("LOCALAPPDATA").unwrap(), root.join("Local"));
            return Some(root);
        }
        let root = env::temp_dir().join(format!("devsweep-support-{test}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("Temp")).unwrap();
        let result = std::process::Command::new(env::current_exe().unwrap())
            .args([test, "--include-ignored", "--nocapture"])
            .env(KEY, &root)
            .env("APPDATA", root.join("Roaming"))
            .env("XDG_CONFIG_HOME", root.join("Roaming"))
            .env("LOCALAPPDATA", root.join("Local"))
            .env("TEMP", root.join("Temp"))
            .env("TMP", root.join("Temp"))
            .env("TMPDIR", root.join("Temp"))
            .env("USERPROFILE", &root)
            .env("HOME", &root)
            .current_dir(&root)
            .status()
            .unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(result.success());
        None
    }

    #[test]
    fn protection_toggle_persists_through_the_existing_store() {
        let Some(root) = isolated_support("protection_toggle_persists_through_the_existing_store")
        else {
            return;
        };
        let files = PreferenceFiles::from_env().unwrap();
        let protection_path = files.protection_path.clone();
        let mut session = Session::launch(files);
        session.enable_background_jobs();
        let project = isolated_multi_cache_project();
        session.set_scan_roots(vec![project.display().to_string()]);
        assert!(session.request_project_rows());
        assert!(drain_until_idle(&mut session) > 0);
        assert_eq!(session.clean_workbench().phase(), CleanPhase::Found);
        let row_id = session
            .clean_workbench()
            .rows()
            .iter()
            .find(|row| row.rule_id == "python.pytest_cache")
            .expect("pytest row")
            .id
            .clone();
        let row_path = session
            .clean_workbench()
            .row(&row_id)
            .and_then(|row| row.path.clone())
            .expect("pytest path");

        session.clean_begin_review();
        assert!(session.clean_click_row(&row_id));
        assert!(session.clean_workbench().is_selected(&row_id));
        assert!(session.clean_preview_selection());
        assert!(drain_until_idle(&mut session) > 0);
        let Some(old @ Confirmation::Clean(_)) = session.confirmation() else {
            panic!("review must be ready before changing protection");
        };
        assert!(session.clean_toggle_row_protection(&row_id));
        assert!(!session.clean_can_edit_protection());
        assert!(session.confirmation().is_none());
        assert!(!session.confirm(old));
        assert!(
            !protection_path.exists(),
            "protection changes must not write on the UI thread"
        );
        assert!(!session.clean_workbench().preview_matches_current());
        assert_eq!(session.request_window_close(false), WindowClose::Wait);
        assert!(!session.clean_toggle_row_protection(&row_id));
        assert!(!session.clean_preview_selection());
        assert!(session.clean_workbench().is_protected(&row_id));
        assert!(
            !session.clean_workbench().is_selected(&row_id),
            "protecting a row must drop it from the reviewed selection"
        );
        assert!(session.shell().visible_row_ids(Mode::Clean).is_empty());
        session.clean_show_selected(false);
        assert!(session.focus_visible_row(&row_id));
        assert!(
            !session.clean_toggle_focused_row(),
            "a protected row refuses selection"
        );
        assert!(
            session.clean_workbench().row(&row_id).is_some(),
            "a protected row stays visible"
        );
        let audit = root.join("Local/DevSweep/audit");
        fs::create_dir_all(audit.parent().unwrap()).unwrap();
        fs::write(&audit, "blocked").unwrap();
        session.dispatch_queued();
        session.finish_workers();
        assert!(session.protection_session_only());
        assert!(!session.clean_can_edit_protection());
        assert!(session.clean_workbench().is_protected(&row_id));
        assert!(!session.confirm(old));
        assert!(!protection_path.exists());
        fs::remove_file(&audit).unwrap();
        session.open_menu_item(1);
        assert!(session.retry_protection());
        session.dispatch_queued();
        session.finish_workers();
        assert!(!session.protection_session_only());
        assert!(session.clean_can_edit_protection());
        assert!(!session.clean_workbench().preview_matches_current());
        assert!(session.clean_workbench().is_protected(&row_id));
        let stored = fs::read(&protection_path).expect("protection store written");
        // The JSON store escapes `\` on Windows, so compare the decoded
        // document instead of the raw text.
        let document: serde_json::Value =
            serde_json::from_slice(&stored).expect("protection store JSON");
        assert_eq!(document["version"], 1, "{document}");
        let paths = document["paths"].as_array().expect("stored paths array");
        assert_eq!(paths.len(), 1, "{document}");
        use devsweep_core::execution::canonical_protection_identity;
        assert_eq!(
            canonical_protection_identity(Path::new(paths[0].as_str().unwrap())),
            canonical_protection_identity(Path::new(&row_path)),
            "{document}"
        );

        // Toggling again removes the exact entry from the same store.
        session.apply_key(NavKey::Escape);
        assert!(!session.clean_toggle_row_protection(&row_id));
        let mut external = devsweep_core::execution::UserProtectionList::load().unwrap();
        let unrelated = root.join("other-project");
        fs::create_dir(&unrelated).unwrap();
        external.add(&unrelated).unwrap();
        session.dispatch_queued();
        session.finish_workers();
        assert_eq!(session.shell().protections().len(), 1);
        assert!(!session.clean_workbench().is_protected(&row_id));
        assert!(session.focus_visible_row(&row_id));
        assert!(
            session.clean_toggle_focused_row(),
            "the unprotected focused row enters the selection again"
        );
        assert!(session.clean_workbench().is_selected(&row_id));
        let stored = fs::read(&protection_path).expect("protection store updated");
        assert!(!String::from_utf8(stored).unwrap().contains("pytest_cache"));
        let journal = fs::read_to_string(audit.join("v1/clean.jsonl")).unwrap();
        assert_eq!(journal.matches("\"committed\"").count(), 3);
        assert!(!journal.contains("pytest_cache"));
        workbench_cleanup(&project);
    }

    #[test]
    fn ai_subview_review_flow_uses_explicit_home_and_bounded_window() {
        use crate::clean::cleanup as ai_cleanup;
        use crate::clean_ai::{AiCategory, AiSubviewPhase, isolated_ai_review_home};
        use devsweep_core::ai::AiProvider;

        let home = isolated_ai_review_home();
        let name = home
            .file_name()
            .and_then(|value| value.to_str())
            .expect("utf-8 fixture name");
        assert!(
            name.starts_with("devsweep-gpui-c11-"),
            "fixture directory must start with devsweep-gpui-c11-: {name}"
        );
        let mut session = Session::unbacked();

        // Opening the subview never scans.
        assert!(!session.clean_ai().open());
        assert!(session.clean_ai_open());
        assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Landing);
        assert_eq!(session.shell().activity(), Activity::Idle);
        assert!(session.shell().visible_row_ids(Mode::Clean).is_empty());

        // The closed provider set cycles and returns to the default.
        assert_eq!(session.clean_ai().provider(), AiProvider::Codex);
        assert!(session.clean_ai_cycle_provider());
        assert_eq!(session.clean_ai().provider(), AiProvider::ClaudeCode);
        assert!(session.clean_ai_cycle_provider());
        assert_eq!(session.clean_ai().provider(), AiProvider::Cursor);
        assert!(session.clean_ai_cycle_provider());
        assert_eq!(session.clean_ai().provider(), AiProvider::GithubCopilotCli);
        assert!(session.clean_ai_cycle_provider());
        assert_eq!(session.clean_ai().provider(), AiProvider::CursorAgent);
        assert!(session.clean_ai_cycle_provider());
        assert_eq!(session.clean_ai().provider(), AiProvider::Codex);

        // The scan is one explicit action against the explicit home only.
        assert!(session.clean_ai_scan_home(home.clone()));
        assert_eq!(session.shell().activity(), Activity::Busy);
        assert!(drain_until_idle(&mut session) > 0);
        assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Review);
        assert_eq!(session.shell().activity(), Activity::Idle);
        let cache_ids = session.clean_ai().category_ids(AiCategory::Cache).to_vec();
        assert_eq!(cache_ids.len(), 3);
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean),
            cache_ids.as_slice()
        );
        let regen_a = cache_ids
            .iter()
            .find(|id| id.ends_with("cache/regen-a"))
            .expect("regen-a row")
            .clone();
        let regen_b = cache_ids
            .iter()
            .find(|id| id.ends_with("cache/regen-b"))
            .expect("regen-b row")
            .clone();

        // Search and the bounded window operate over the full AI id set.
        assert!(session.clean_set_search("regen"));
        assert_eq!(session.shell().visible_row_ids(Mode::Clean).len(), 2);
        assert!(session.clean_set_search("regen-a"));
        assert_eq!(session.shell().visible_row_ids(Mode::Clean).len(), 1);
        assert_eq!(
            session.shell().visible_row_ids(Mode::Clean)[0],
            regen_a.as_str()
        );
        assert!(session.clean_set_search(""));

        // Clicking selects one AI candidate; a sensitive row refuses.
        assert!(session.clean_click_row(&regen_a));
        assert!(session.clean_ai().is_selected(&regen_a));
        let sensitive = session
            .clean_ai()
            .category_ids(AiCategory::Sensitive)
            .to_vec();
        assert_eq!(sensitive.len(), 7);
        assert!(!session.clean_click_row(&sensitive[0]));
        assert!(!session.clean_ai().is_selected(&sensitive[0]));

        // The live digest comes from the shared core service and is painted.
        assert!(session.clean_ai_preview());
        assert!(drain_until_idle(&mut session) > 0);
        let preview = session.clean_ai().preview().expect("preview").clone();
        assert!(preview.digest.starts_with("sha256:"));
        assert_eq!(preview.count, 1);
        let lines = crate::view::panel_lines(&session, None);
        assert!(
            lines.iter().any(|line| line.contains(&preview.digest)),
            "panel must render the AI digest: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("sensitive")),
            "panel must mark sensitive rows: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line == "AI tool review"),
            "{lines:?}"
        );

        let prior = session.confirmation().unwrap();
        assert!(session.clean_ai_preview());
        assert!(session.confirmation().is_none());
        assert!(drain_until_idle(&mut session) > 0);
        assert_ne!(session.confirmation(), Some(prior));
        session.clean_set_search("regen-a");
        for _ in 0..3 {
            session.apply_key(NavKey::Enter);
            assert_eq!(session.shell().activity(), Activity::Idle);
            assert!(session.clean_ai().preview_matches_current());
        }
        session.clean_set_search("");

        // Toggling back to the original selection must not revive a digest.
        assert!(session.clean_ai_edit_preview());
        assert!(session.clean_click_row(&regen_b));
        assert!(session.confirmation().is_none());
        assert!(!session.clean_click_row(&regen_b));
        assert!(!session.clean_ai().preview_matches_current());
        assert!(session.clean_ai().preview().is_none());
        assert!(session.clean_ai_preview());
        assert!(session.clean_ai_select_matches(false));
        assert!(session.clean_click_row(&regen_a));
        assert!(session.clean_ai().preview().is_none());

        // A changed selection refuses the confirm gate without starting work.
        assert!(session.clean_ai_preview());
        assert!(session.clean_click_row(&regen_b));
        assert!(!session.clean_ai_confirm_execute());
        assert_eq!(
            session.clean_ai().notice(),
            Some(CleanOutcomeNotice::ConfirmationRequired)
        );
        assert_eq!(
            session.shell().activity(),
            Activity::Idle,
            "a refused AI confirm must not start a worker"
        );
        assert_eq!(session.clean_ai().phase(), AiSubviewPhase::Review);
        assert!(session.clean_ai().preview().is_none());

        // Recovery refresh is explicit, reads the same home, and copies
        // nothing; this fixture has no bundles.
        assert!(session.clean_ai_refresh_recovery());
        assert!(drain_until_idle(&mut session) > 0);
        assert!(session.clean_ai().recovery_loaded());
        assert!(session.clean_ai().recovery().is_empty());
        assert!(home.join("cache/regen-a/data.bin").is_file());

        // Escape leaves the subview before the surface back key.
        assert!(session.clean_back());
        assert!(!session.clean_ai().open());
        assert!(session.shell().visible_row_ids(Mode::Clean).is_empty());
        ai_cleanup(&home);
    }

    #[test]
    fn window_ai_scan_rejects_before_activation_and_rechecks_a_vanished_directory() {
        use crate::clean::{
            ExplicitAiHome, ExplicitAiHomeRefusal, classify_explicit_ai_review_home,
        };
        for gate in [
            ExplicitAiHome::Unset,
            ExplicitAiHome::Refused(ExplicitAiHomeRefusal::OutsideTemp),
            ExplicitAiHome::Refused(ExplicitAiHomeRefusal::NotAbsolute),
            ExplicitAiHome::Refused(ExplicitAiHomeRefusal::MissingPrefix),
        ] {
            let mut session = Session::unbacked();
            assert!(session.open_ai_with(gate.clone()));
            assert_eq!(session.clean_ai().gate(), &gate);
            for locale in [Locale::En, Locale::ZhCn] {
                session.set_locale(locale);
                let explanation = crate::copy::clean_ai_gate(locale, &gate);
                assert!(crate::view::panel_lines(&session, None).contains(&explanation));
                session.apply_key(NavKey::Enter);
                assert!(!session.clean_ai_scan());
                assert!(!session.workers_pending());
                assert!(session.clean_ai().home().is_none());
                assert_eq!(session.shell().activity(), Activity::Idle);
            }
        }
        let home = crate::clean_ai::isolated_ai_review_home();
        let gate = classify_explicit_ai_review_home(Some(home.as_os_str()), &env::temp_dir());
        let mut session = Session::unbacked();
        assert!(session.open_ai_with(gate));
        crate::clean::cleanup(&home);
        session.apply_key(NavKey::Enter);
        assert_eq!(
            session.clean_ai().gate(),
            &ExplicitAiHome::Refused(ExplicitAiHomeRefusal::NotADirectory)
        );
        assert!(!session.workers_pending());
    }

    #[test]
    fn window_ai_scan_uses_only_the_explicit_temp_home() {
        use crate::clean_ai::{AiCategory, isolated_ai_review_home};

        let home = isolated_ai_review_home();
        let mut session = Session::unbacked();
        session.show_mode(Mode::Clean);
        assert!(session.open_ai_with(crate::clean::ExplicitAiHome::Isolated(home.clone())));
        assert!(session.clean_ai_scan());
        assert!(drain_until_idle(&mut session) > 0);
        let scanned = session
            .clean_ai()
            .home()
            .expect("explicit home")
            .to_path_buf();
        assert_eq!(scanned, home);
        assert!(
            !session
                .clean_ai()
                .category_ids(AiCategory::Cache)
                .is_empty()
        );
        assert!(
            !session
                .clean_ai()
                .category_ids(AiCategory::Sessions)
                .is_empty()
        );
        assert!(
            !session
                .clean_ai()
                .category_ids(AiCategory::Worktrees)
                .is_empty()
        );
        assert!(session.clean_ai().sensitive_count() > 0);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn analyze_roots_keep_a_listed_drive_and_an_isolated_folder() {
        let drives = vec![AnalyzeRootChoice {
            capacity: None,
            input: "C:\\".to_string(),
            normalized: Some("C:\\".to_string()),
            error: None,
        }];
        let extras = vec![
            AnalyzeRootChoice {
                capacity: None,
                input: "C:\\".to_string(),
                normalized: Some("C:\\".to_string()),
                error: None,
            },
            AnalyzeRootChoice {
                capacity: None,
                input: "D:\\isolated".to_string(),
                normalized: Some("D:\\isolated".to_string()),
                error: None,
            },
        ];
        let merged = super::merge_analyze_roots(drives, extras);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].input, "C:\\");
        assert_eq!(merged[1].input, "D:\\isolated");
    }
}
