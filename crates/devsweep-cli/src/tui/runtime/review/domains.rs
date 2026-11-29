use super::*;
use crate::application::presentation::software as copy;
use crate::tui::app::review::domains::{Choice, DomainRequest, ReviewRow};
use devsweep_core::{
    ai,
    execution::{SystemTrashRunner, TrashRunner},
    software as sw,
};
use std::path::PathBuf;

pub(super) enum DomainPlan {
    Ai(NamedTempFile),
    Update(NamedTempFile),
    Startup(NamedTempFile),
    Leftover(NamedTempFile, Box<sw::SoftwareInventoryV1>),
}

pub(super) struct DomainHost {
    pub(super) ai_home: Option<PathBuf>,
    pub(super) trash: Box<dyn TrashRunner + Send>,
    pub(super) software: Box<dyn super::software::SoftwareServices>,
}

impl Default for DomainHost {
    fn default() -> Self {
        Self {
            ai_home: None,
            trash: Box::new(SystemTrashRunner),
            software: Box::new(super::software::SystemSoftware),
        }
    }
}

fn tr(zh: bool, en: &'static str, cn: &'static str) -> &'static str {
    if zh { cn } else { en }
}
fn code<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

impl DomainHost {
    fn bundle_home(&self, provider: ai::AiProvider) -> Result<PathBuf> {
        self.ai_home
            .clone()
            .or_else(|| {
                let user = std::env::var_os("USERPROFILE").map(PathBuf::from);
                let data = std::env::var_os("APPDATA").map(PathBuf::from);
                ai::default_home_path(provider, user.as_deref(), data.as_deref())
            })
            .context("source_unavailable")
    }
    pub(super) fn run(
        &self,
        req: DomainRequest,
        out: &mut ReviewOutput,
        zh: bool,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<Option<DomainPlan>> {
        match req {
            DomainRequest::Scan(provider, class) => {
                let obs = ai::scan_ai(
                    &ai::AiScanRequest {
                        provider: Some(provider),
                        home: self.ai_home.clone(),
                    },
                    cancel.as_ref(),
                )?;
                let selected = obs.providers.first().context("source_unavailable")?;
                out.lines
                    .push(format!("{}  {}", provider.as_str(), selected.state));
                if selected.session_bounded {
                    out.lines
                        .push(tr(zh, "Partial session inventory", "会话清单不完整").into());
                }
                let mut candidates = false;
                for row in selected.rows.iter().filter(|r| r.class == class) {
                    out.lines.push(format!(
                        "{}  {}  {}",
                        row.relative_path,
                        code(&row.disposition),
                        row.reason
                    ));
                    candidates |= row.disposition == ai::AiDisposition::Candidate;
                }
                if let Some(tool) = &selected.installed_tool
                    && class == ai::AiClass::InstalledTool
                {
                    out.lines
                        .push(format!("{}  {}", tool.install_kind, tool.version));
                }
                if candidates && class != ai::AiClass::InstalledTool {
                    out.rows.push(ReviewRow {
                        label: format!("{} {}", tr(zh, "Review class", "审阅类别"), class.as_str()),
                        choice: Some(Choice::Ai(Box::new(obs), class)),
                    });
                }
            }
            DomainRequest::Bundles(provider) => {
                let home = self.bundle_home(provider)?;
                let list = ai::recovery_list(&home)?;
                out.lines.push(format!(
                    "{}  {}",
                    tr(zh, "Recovery bundles", "恢复包"),
                    list.bundles.len()
                ));
                for b in list.bundles {
                    let label = format!("{}  {}  {}", b.id, b.class.as_str(), b.relative_path);
                    out.rows.push(ReviewRow {
                        label,
                        choice: Some(Choice::Bundle { provider, id: b.id }),
                    });
                }
            }
            DomainRequest::Updates => match self.software.updates(cancel) {
                sw::SoftwareUpdatesV1::Available { rows, .. } => {
                    out.lines.push(format!(
                        "{}  {}",
                        tr(zh, "Available updates", "可用更新"),
                        rows.len()
                    ));
                    for r in rows {
                        let label = format!(
                            "{}  {} -> {} ({})",
                            r.id, r.installed_version, r.available_version, r.source
                        );
                        out.rows.push(ReviewRow {
                            label,
                            choice: Some(Choice::Update(r)),
                        });
                    }
                }
                sw::SoftwareUpdatesV1::Unavailable { reason_code, .. } => out.lines.push(format!(
                    "{}  {}",
                    tr(zh, "Update check unavailable", "无法检查更新"),
                    code(&reason_code)
                )),
            },
            DomainRequest::Startup => {
                let list = self.software.startup();
                out.lines.push(format!(
                    "{}  {}",
                    tr(zh, "Startup entries", "启动项"),
                    list.entries.len()
                ));
                out.lines.extend(list.sources.iter().filter_map(|s| {
                    s.reason_code
                        .as_ref()
                        .map(|r| format!("{}  {}", code(&s.location), r))
                }));
                for e in list.entries {
                    let writable = e.toggle == sw::SoftwareStartupToggle::Allowed
                        && e.state != sw::SoftwareStartupState::Unknown;
                    let label = format!(
                        "{}  {}  {}{}",
                        e.name,
                        code(&e.location),
                        code(&e.state),
                        if writable {
                            ""
                        } else {
                            tr(zh, " (read-only)", " (只读)")
                        }
                    );
                    out.rows.push(ReviewRow {
                        label,
                        choice: writable.then_some(Choice::Startup {
                            id: e.id,
                            enabled: e.state == sw::SoftwareStartupState::Disabled,
                        }),
                    });
                }
            }
            DomainRequest::Leftovers {
                inventory,
                software_id,
                operation,
            } => {
                let list = self.software.leftovers(&inventory, &software_id, cancel)?;
                out.lines.push(format!(
                    "{}  {}",
                    tr(zh, "Uninstall receipt", "卸载凭据"),
                    operation
                ));
                for a in list
                    .apps
                    .into_iter()
                    .filter(|a| a.software_id == software_id)
                {
                    for row in a.read_only {
                        out.lines.push(format!(
                            "{}  {}",
                            row.path.display(),
                            code(&row.reason_code)
                        ));
                    }
                    for row in a.candidates {
                        out.rows.push(ReviewRow {
                            label: format!("{}  {}", row.path.display(), code(&row.certainty)),
                            choice: Some(Choice::Leftover {
                                software_id: software_id.clone(),
                                operation: operation.clone(),
                                candidate: row.id,
                            }),
                        });
                    }
                }
                if out.rows.is_empty() {
                    out.lines
                        .push(tr(zh, "No eligible leftovers", "没有可移动的残留").into());
                }
            }
            DomainRequest::Prepare { choice, inventory } => {
                return self.prepare(choice, inventory, out, zh, cancel);
            }
        }
        Ok(None)
    }

    fn prepare(
        &self,
        choice: Choice,
        inventory: Option<Box<sw::SoftwareInventoryV1>>,
        out: &mut ReviewOutput,
        zh: bool,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<Option<DomainPlan>> {
        let (plan, digest) =
            match choice {
                Choice::Ai(obs, class) => {
                    let file = save(&ai::plan_ai(&obs, class)?)?;
                    let preview = ai::preview_ai(&load(&file)?)?;
                    out.lines
                        .push(format!("{}  {}", preview.provider.as_str(), class.as_str()));
                    out.lines.extend(preview.targets.iter().map(|r| {
                        format!("{}  {}", tr(zh, "Recycle", "移入回收站"), r.relative_path)
                    }));
                    out.lines.extend(
                        preview
                            .refused
                            .iter()
                            .map(|r| format!("{}  {}", r.relative_path, r.reason)),
                    );
                    if class == ai::AiClass::Worktree || preview.targets.is_empty() {
                        out.lines.push(
                            tr(
                                zh,
                                "Read-only under the cleanup policy",
                                "清理策略仅允许审阅",
                            )
                            .into(),
                        );
                        return Ok(None);
                    }
                    (DomainPlan::Ai(file), preview.digest)
                }
                Choice::Bundle { provider, id } => {
                    let home = self.bundle_home(provider)?;
                    let plan = ai::restore_plan(&home, &id)?;
                    out.lines
                        .push(tr(zh, "Restore plan only", "仅生成恢复计划").into());
                    out.lines.extend(
                        serde_json::to_string_pretty(&plan)?
                            .lines()
                            .map(str::to_owned),
                    );
                    return Ok(None);
                }
                Choice::Update(row) => {
                    let file = save(&self.software.update_plan(&row)?)?;
                    let p = self.software.update_preview(&load(&file)?)?;
                    out.lines.push(format!(
                        "{}  {} -> {} ({})",
                        p.package_id, p.installed_version, p.available_version, p.source
                    ));
                    (DomainPlan::Update(file), p.digest)
                }
                Choice::Startup { id, enabled } => {
                    let file = save(&self.software.startup_plan(&id, enabled)?)?;
                    let p = self.software.startup_preview(&load(&file)?)?;
                    out.lines.push(format!(
                        "{}  {} -> {}",
                        p.entry.name,
                        code(&p.before_state),
                        code(&p.after_state)
                    ));
                    (DomainPlan::Startup(file), p.digest)
                }
                Choice::Leftover {
                    software_id,
                    operation,
                    candidate,
                } => {
                    let inv = inventory.context("inventory_required")?;
                    let sel = sw::SoftwareLeftoverSelectionV1 {
                        software_id,
                        uninstall_operation_id: operation,
                        selected_candidate_ids: vec![candidate],
                    };
                    let file = save(&self.software.leftover_plan(&inv, &sel, cancel)?)?;
                    let p = self
                        .software
                        .leftover_preview(&inv, &load(&file)?, cancel)?;
                    out.lines.push(format!(
                        "{}  {}",
                        tr(zh, "Uninstall receipt", "卸载凭据"),
                        sel.uninstall_operation_id
                    ));
                    out.lines.push(
                        tr(
                            zh,
                            "Names are untrusted hints. Review the exact directory.",
                            "名称仅供参考，请核对确切目录。",
                        )
                        .into(),
                    );
                    out.lines.extend(p.items.iter().map(|r| {
                        format!("{}  {}", tr(zh, "Recycle", "移入回收站"), r.path.display())
                    }));
                    (DomainPlan::Leftover(file, inv), p.digest)
                }
            };
        out.digest = Some(digest);
        Ok(Some(plan))
    }
    pub(super) fn confirm(
        &self,
        plan: DomainPlan,
        digest: &str,
        out: &mut ReviewOutput,
        zh: bool,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<()> {
        let locale = if zh { Locale::ZhCn } else { Locale::En };
        match plan {
            DomainPlan::Ai(file) => {
                let r = ai::execute_ai(
                    &load(&file)?,
                    digest,
                    true,
                    cancel.as_ref(),
                    self.trash.as_ref(),
                )?;
                out.lines.push(format!(
                    "{}  {}  {}",
                    r.outcome,
                    tr(zh, "Moved", "已移动"),
                    r.moved.len()
                ));
                out.lines.extend(r.code);
                out.lines.extend(r.moved);
                out.lines.extend(r.bundle_ids);
            }
            DomainPlan::Update(file) => {
                let r = self
                    .software
                    .update_execute(&load(&file)?, digest, cancel.as_ref())?;
                out.lines
                    .extend(copy::update_report(locale, &r)?.lines().map(str::to_owned));
                out.lines.extend(r.operation_id);
                out.lines.extend(r.error_code);
            }
            DomainPlan::Startup(file) => {
                let r = self.software.startup_execute(&load(&file)?, digest)?;
                out.lines.push(r.entry.name.clone());
                out.lines.push(copy::startup_execute(locale, &r)?);
                out.lines.extend(r.operation_id);
                out.lines.extend(r.error_code);
            }
            DomainPlan::Leftover(file, inv) => {
                let r = self
                    .software
                    .leftover_execute(&inv, &load(&file)?, digest, cancel)?;
                out.lines.push(format!(
                    "{}  {} {}{} B",
                    code(&r.outcome),
                    tr(zh, "Moved", "已移动"),
                    if r.lower_bound { "≥" } else { "" },
                    r.moved_known_bytes
                ));
                out.lines.push(copy::leftovers_execute(locale, &r)?);
                out.lines.extend(r.operation_id);
                out.lines.extend(r.error_code);
                out.lines.extend(
                    r.outcomes
                        .into_iter()
                        .map(|r| format!("{}  {}", r.candidate_id, code(&r.outcome))),
                );
            }
        }
        Ok(())
    }
}
