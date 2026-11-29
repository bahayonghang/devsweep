use super::*;
use devsweep_core::{
    ai::{AiClass, AiObservationV1, AiProvider},
    software::{
        SoftwareExecutionOutcome, SoftwareInstalledState, SoftwareInventoryV1, SoftwareUpdateRowV1,
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Choice {
    Ai(Box<AiObservationV1>, AiClass),
    Bundle {
        provider: AiProvider,
        id: String,
    },
    Update(SoftwareUpdateRowV1),
    Startup {
        id: String,
        enabled: bool,
    },
    Leftover {
        software_id: String,
        operation: String,
        candidate: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct ReviewRow {
    pub label: String,
    pub choice: Option<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) enum DomainRequest {
    Scan(AiProvider, AiClass),
    Bundles(AiProvider),
    Updates,
    Startup,
    Leftovers {
        inventory: Box<SoftwareInventoryV1>,
        software_id: String,
        operation: String,
    },
    Prepare {
        choice: Choice,
        inventory: Option<Box<SoftwareInventoryV1>>,
    },
}

const CLASSES: [AiClass; 5] = [
    AiClass::RegenerableCache,
    AiClass::SupersededVersion,
    AiClass::SessionArchive,
    AiClass::Worktree,
    AiClass::InstalledTool,
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct DomainControls {
    provider: usize,
    class: usize,
    pub cursor: usize,
}

impl DomainControls {
    pub(in crate::tui) fn selection(&self) -> (AiProvider, AiClass) {
        let provider = AiProvider::ALL[self.provider];
        let class = if provider.versions_only() {
            AiClass::SupersededVersion
        } else {
            CLASSES[self.class]
        };
        (provider, class)
    }
}

impl App {
    pub(super) fn domain_key(&mut self, key: KeyCode) -> Vec<Effect> {
        let clean = self.shell.active == ModeId::Clean;
        let (provider, class) = self.review.controls.selection();
        let req = match key {
            KeyCode::Char('v' | 'd') if clean => {
                let c = &mut self.review.controls;
                if key == KeyCode::Char('v') {
                    c.provider = (c.provider + 1) % AiProvider::ALL.len();
                } else if !provider.versions_only() {
                    c.class = (c.class + 1) % CLASSES.len();
                }
                c.cursor = 0;
                self.reset_review_output();
                return Vec::new();
            }
            KeyCode::Char('s') if clean => DomainRequest::Scan(provider, class),
            KeyCode::Char('b') if clean => DomainRequest::Bundles(provider),
            KeyCode::Char('u') if !clean => DomainRequest::Updates,
            KeyCode::Char('s') if !clean => DomainRequest::Startup,
            KeyCode::Char('l') if !clean => {
                let selected = self.software.focused_entry().and_then(|e| {
                    self.software.report.as_ref()?.outcomes.iter().find(|r| {
                        r.software_id == e.id
                            && r.outcome == SoftwareExecutionOutcome::Removed
                            && r.installed_state == Some(SoftwareInstalledState::Absent)
                    })
                });
                let Some((receipt, inventory)) = selected.zip(self.software.inventory.as_ref())
                else {
                    self.reset_review_output();
                    self.review.output.lines.push(
                        self.review_text(
                            "Select the software whose exact uninstall succeeded.",
                            "请选择有对应成功卸载记录的软件。",
                        )
                        .into(),
                    );
                    return Vec::new();
                };
                DomainRequest::Leftovers {
                    inventory: Box::new(inventory.clone()),
                    software_id: receipt.software_id.clone(),
                    operation: receipt.operation_id.clone(),
                }
            }
            KeyCode::Down | KeyCode::Up | KeyCode::Char('j' | 'k') => {
                let delta = if matches!(key, KeyCode::Up | KeyCode::Char('k')) {
                    -1
                } else {
                    1
                };
                self.review.controls.cursor = self
                    .review
                    .controls
                    .cursor
                    .saturating_add_signed(delta)
                    .min(self.review.output.rows.len().saturating_sub(1));
                self.review.scroll = 0;
                self.review.preview_id = None;
                self.review.output.digest = None;
                return Vec::new();
            }
            KeyCode::Char('p') => {
                let Some(choice) = self
                    .review
                    .output
                    .rows
                    .get(self.review.controls.cursor)
                    .and_then(|r| r.choice.clone())
                else {
                    return Vec::new();
                };
                let inventory = matches!(&choice, Choice::Leftover { .. })
                    .then(|| self.software.inventory.clone())
                    .flatten()
                    .map(Box::new);
                DomainRequest::Prepare { choice, inventory }
            }
            _ => return Vec::new(),
        };
        self.review.controls.cursor = 0;
        self.start_review(ReviewRequest::Domain(req))
    }
}
