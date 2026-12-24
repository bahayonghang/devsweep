//! Shared host-action review. Only a worker may prepare or dispatch an action.
//! Display fixtures never become production update or startup authority.

mod leftovers;
pub(crate) use leftovers::Leftovers;
mod uninstall;
pub(crate) use uninstall::UninstallSelection;

use std::{
    ffi::OsStr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use devsweep_core::{
    process::{CancelObserver, FlagCancelObserver},
    software::{self, SoftwareUpdatePlanV1, SoftwareUpdateRowV1, StartupTogglePlanV1},
    status::{
        self, KeepAwakePlan, KeepAwakeService, KeepAwakeSession, ProcessActionAudit, ProcessKiller,
        ProcessProbe, ProcessTerminationPlanV1,
    },
};

use crate::copy::{self, Locale};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupSource {
    Host,
    Hive(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    Uninstall(uninstall::UninstallSelection),
    Leftovers(Leftovers),
    KeepAwake {
        enabled: bool,
    },
    Startup {
        source: StartupSource,
        id: String,
        name: String,
        enabled: bool,
    },
    UpdateBatch {
        rows: Vec<SoftwareUpdateRowV1>,
    },
    Update {
        row: SoftwareUpdateRowV1,
    },
    Process {
        pid: u32,
        name: String,
    },
}

impl Intent {
    pub(crate) fn confirmation_label(&self, locale: Locale) -> &'static str {
        match self {
            Self::Uninstall(row) if row.is_steam() => {
                copy::pick(locale, "Confirm Steam handoff", "确认交给 Steam")
            }
            Self::Uninstall(_) => copy::pick(locale, "Confirm uninstall", "确认卸载"),
            Self::Leftovers(_) => copy::clean_confirm_action(locale),
            Self::Process { .. } => copy::pick(locale, "Confirm ending process", "确认结束进程"),
            Self::Update { .. } => copy::pick(locale, "Confirm update", "确认更新"),
            Self::UpdateBatch { .. } => copy::pick(locale, "Confirm updates", "确认更新"),
            Self::Startup { enabled: true, .. } => {
                copy::pick(locale, "Confirm enabling startup", "确认启用启动项")
            }
            Self::Startup { enabled: false, .. } => {
                copy::pick(locale, "Confirm disabling startup", "确认禁用启动项")
            }
            Self::KeepAwake { enabled: true } => {
                copy::pick(locale, "Confirm keep awake", "确认保持唤醒")
            }
            Self::KeepAwake { enabled: false } => {
                copy::pick(locale, "Confirm stopping keep awake", "确认停止保持唤醒")
            }
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Uninstall(row) => &row.id,
            Self::Leftovers(row) => &row.id,
            Self::KeepAwake { .. } => "keep-awake",
            Self::Startup { id, .. } => id,
            Self::UpdateBatch { .. } => "software-update-batch",
            Self::Update { row } => &row.id,
            Self::Process { .. } => "process-termination",
        }
    }

    fn evidence(&self, locale: Locale, lines: &mut Vec<String>) {
        let pick = |en, zh| copy::pick(locale, en, zh);
        let (source, risk) = match self {
            Self::Leftovers(row) => (
                format!("{} · {}", row.name, row.operation),
                pick(
                    "This directory may contain personal files. Check its entire contents before recycling.",
                    "此目录可能包含个人文件，移入回收站前请核对全部内容。",
                ),
            ),
            Self::Uninstall(row) if row.is_steam() => (
                format!("Steam · {}", row.identity_label()),
                pick(
                    "Steam handles removal. Uninstalling may delete local data.",
                    "由 Steam 处理卸载，卸载可能删除本机数据。",
                ),
            ),
            Self::Uninstall(row) => (
                format!("Windows · {}", row.identity_label()),
                pick(
                    "Windows will remove this app for the current user. This action cannot be undone.",
                    "Windows 将为当前用户卸载此应用，无法撤销。",
                ),
            ),
            Self::Process { pid, .. } => (
                format!("Windows · PID {pid}"),
                pick(
                    status::PROCESS_TERMINATION_DATA_LOSS_TEXT,
                    "结束此进程可能丢失未保存的工作和内存中的数据。",
                ),
            ),
            Self::KeepAwake { enabled } => (
                pick("Windows power request", "Windows 电源请求").into(),
                if *enabled {
                    pick(
                        "Prevents idle sleep and can drain the battery.",
                        "阻止空闲休眠，可能加快电量消耗。",
                    )
                } else {
                    pick(
                        "Idle sleep may interrupt work.",
                        "恢复空闲休眠后可能中断任务。",
                    )
                },
            ),
            Self::Startup {
                source,
                id,
                enabled,
                ..
            } => (
                match source {
                    StartupSource::Host => format!("Windows · {id}"),
                    StartupSource::Hive(path) => format!("{} · {id}", path.display()),
                },
                if *enabled {
                    pick(
                        "This program can start at sign-in.",
                        "此程序可在登录时启动。",
                    )
                } else {
                    pick(
                        "This program may stop starting at sign-in.",
                        "此程序可能不再随登录启动。",
                    )
                },
            ),
            Self::Update { .. } | Self::UpdateBatch { .. } => (
                match self {
                    Self::Update { row } => format!("{} · {}", row.source, row.id),
                    _ => "winget".into(),
                },
                pick(
                    "Installers may restart apps. DevSweep cannot roll back an update.",
                    "安装程序可能重启应用，DevSweep 无法回退更新。",
                ),
            ),
        };
        lines.push(format!(
            "{}: {}",
            pick("Target", "对象"),
            match self {
                Self::Leftovers(row) if row.candidate.is_some() => format!(
                    "{} · {}",
                    copy::pick(locale, "Move to Recycle Bin", "移入回收站"),
                    row.name
                ),
                _ => self.label(locale),
            }
        ));
        lines.push(format!("{}: {source}", pick("Source", "来源")));
        lines.push(format!("{}: {risk}", pick("Risk", "风险")));
        if let Self::Leftovers(row) = self
            && let Some(candidate) = &row.candidate
        {
            lines.push(format!(
                "{}: {}",
                pick("Directory", "目录"),
                candidate.path.display()
            ));
        }
    }

    pub fn label(&self, locale: Locale) -> String {
        match self {
            Self::Leftovers(row) => row.label(locale),
            Self::Uninstall(row) if row.is_steam() => format!(
                "{} · {} · {}",
                copy::pick(locale, "Hand off to Steam", "交给 Steam"),
                row.name,
                row.identity_label()
            ),
            Self::Uninstall(row) => format!(
                "{} {} · {}",
                copy::pick(
                    locale,
                    "Uninstall for the current user:",
                    "为当前用户卸载："
                ),
                row.name,
                row.identity_label()
            ),
            Self::KeepAwake { enabled } => if *enabled {
                copy::pick(
                    locale,
                    "Keep this session awake for one hour; release on exit",
                    "此会话保持唤醒一小时，退出时释放",
                )
            } else {
                copy::pick(
                    locale,
                    "Stop this session's keep-awake request",
                    "停止此会话的保持唤醒请求",
                )
            }
            .to_string(),
            Self::Startup { name, enabled, .. } => format!(
                "{} {name}",
                if *enabled {
                    copy::pick(locale, "Enable startup:", "启用启动项：")
                } else {
                    copy::pick(locale, "Disable startup:", "禁用启动项：")
                }
            ),
            Self::UpdateBatch { rows } => format!(
                "{} ({})",
                copy::pick(locale, "Update selected apps", "更新所选应用"),
                rows.len()
            ),
            Self::Update { row } => format!(
                "{}: {} ({} → {})",
                copy::pick(locale, "Update current-user app", "更新当前用户应用"),
                row.name,
                row.installed_version,
                row.available_version
            ),
            Self::Process { pid, name } => format!(
                "{} {name} (PID {pid})",
                copy::pick(locale, "End process:", "结束进程：")
            ),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Plan {
    Uninstall(software::SoftwareSelectionPlanV1),
    LeftoverChoices {
        candidates: Vec<software::SoftwareLeftoverCandidateV1>,
        read_only: Vec<software::SoftwareLeftoverReadOnlyV1>,
    },
    Leftover(software::SoftwareLeftoverPlanV1),
    KeepAwake(KeepAwakePlan),
    Startup(StartupTogglePlanV1),
    Update(SoftwareUpdatePlanV1),
    UpdateBatch(software::SoftwareUpdatePlanV2),
    Process(ProcessTerminationPlanV1),
}

#[derive(Clone, Debug)]
pub struct Prepared {
    pub intent: Intent,
    pub plan: Plan,
    pub digest: String,
}

#[derive(Clone, Debug)]
pub struct ActionResult {
    pub intent: Intent,
    pub code: String,
    pub reverse: Option<Intent>,
    pub uninstall: Option<software::SoftwareActionOutcomeV1>,
}

#[derive(Clone, Debug)]
pub struct AwakeSnapshot {
    pub state: String,
    pub endpoint: String,
    pub token: String,
    pub owner: String,
    pub remaining_ms: u64,
}

struct AwakeOwner {
    service: Option<KeepAwakeService>,
    session: Option<KeepAwakeSession>,
    production_allowed: bool,
}

impl Default for AwakeOwner {
    fn default() -> Self {
        Self {
            service: None,
            session: None,
            production_allowed: true,
        }
    }
}

/// Production is closed over core's trusted functions. Tests inject this
/// boundary directly; environment variables cannot replace an executor.
pub trait ActionExecutor: Send + Sync {
    fn prepare(&self, intent: Intent) -> Result<Prepared, String>;
    fn execute(&self, prepared: &Prepared, confirmed: bool) -> Result<ActionResult, String>;
    fn execute_cancellable(
        &self,
        prepared: &Prepared,
        confirmed: bool,
        cancel: &Arc<FlagCancelObserver>,
        _progress: &MsiWaitStatus,
    ) -> Result<ActionResult, String> {
        if cancel.is_cancel_requested() {
            return Err("canceled_before_start".to_string());
        }
        self.execute(prepared, confirmed)
    }
    fn execute_update_batch(
        &self,
        _prepared: &Prepared,
        _cancel: &Arc<FlagCancelObserver>,
    ) -> Result<Vec<ActionResult>, String> {
        Err("unbacked_session".into())
    }
    fn query_awake(&self) -> Result<Option<AwakeSnapshot>, String> {
        Ok(None)
    }
    fn shutdown(&self) -> Result<(), String> {
        Ok(())
    }
}

pub struct CoreExecutor {
    awake: Mutex<AwakeOwner>,
    process: Option<Mutex<ProcessOwner>>,
    hive_only: bool,
}

struct ProcessOwner {
    probe: Box<dyn ProcessProbe + Send>,
    killer: Box<dyn ProcessKiller + Send>,
    audit: Box<dyn ProcessActionAudit + Send>,
}

impl Default for CoreExecutor {
    fn default() -> Self {
        Self {
            awake: Mutex::new(AwakeOwner::default()),
            hive_only: false,
            process: Some(Mutex::new(ProcessOwner {
                probe: Box::new(status::HostProcessControl),
                killer: Box::new(status::HostProcessControl),
                audit: Box::new(status::FileProcessActionAudit::production()),
            })),
        }
    }
}

impl CoreExecutor {
    pub(crate) fn for_startup_hive() -> Self {
        Self {
            awake: Mutex::new(AwakeOwner {
                production_allowed: false,
                ..AwakeOwner::default()
            }),
            process: None,
            hive_only: true,
        }
    }

    fn check_intent(&self, intent: &Intent) -> Result<(), String> {
        if self.hive_only
            && !matches!(
                intent,
                Intent::Startup {
                    source: StartupSource::Hive(_),
                    ..
                }
            )
        {
            return Err("unbacked_session".into());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn with_awake(service: KeepAwakeService) -> Self {
        Self {
            awake: Mutex::new(AwakeOwner {
                service: Some(service),
                session: None,
                production_allowed: false,
            }),
            process: None,
            hive_only: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_process(
        probe: Box<dyn ProcessProbe + Send>,
        killer: Box<dyn ProcessKiller + Send>,
        audit: Box<dyn ProcessActionAudit + Send>,
    ) -> Self {
        Self {
            hive_only: false,
            awake: Mutex::new(AwakeOwner {
                production_allowed: false,
                ..AwakeOwner::default()
            }),
            process: Some(Mutex::new(ProcessOwner {
                probe,
                killer,
                audit,
            })),
        }
    }
}

impl ActionExecutor for CoreExecutor {
    fn prepare(&self, intent: Intent) -> Result<Prepared, String> {
        self.check_intent(&intent)?;
        let (plan, digest) = match &intent {
            Intent::Leftovers(row) => return row.prepare(),
            Intent::Uninstall(row) => {
                let inventory = software::inventory_software(row.source(), None)
                    .map_err(|_| "software_revalidation_unavailable")?;
                let (plan, digest) =
                    row.preview(&inventory, crate::software_review::unix_now_ms())?;
                (Plan::Uninstall(plan), digest)
            }
            Intent::Process { pid, name } => {
                let process = self
                    .process
                    .as_ref()
                    .ok_or("unbacked_session")?
                    .lock()
                    .map_err(|_| "worker_unavailable")?;
                let live = process
                    .probe
                    .lookup(*pid)
                    .map_err(|error| error.code())?
                    .ok_or("invalid_identity")?;
                if live.pid != *pid || !live.name.eq_ignore_ascii_case(name) {
                    return Err("invalid_identity".into());
                }
                let plan = status::bind_process_termination_plan(
                    live.pid,
                    live.creation_time_filetime,
                    &live.name,
                )
                .map_err(|error| error.code())?;
                let preview = status::preview_bound_process(&plan, process.probe.as_ref())
                    .map_err(|error| error.code())?;
                (Plan::Process(plan), preview.digest)
            }
            Intent::KeepAwake { enabled } => {
                let mut owner = self
                    .awake
                    .lock()
                    .map_err(|_| "worker_unavailable".to_string())?;
                let duration = Duration::from_secs(3_600);
                let plan = if let Some(session) = &owner.session {
                    if *enabled {
                        session.plan_start(duration)
                    } else {
                        session.plan_stop()
                    }
                } else if *enabled {
                    if owner.service.is_none() && !owner.production_allowed {
                        return Err("keep_awake_unavailable".to_string());
                    }
                    let service = owner
                        .service
                        .get_or_insert_with(KeepAwakeService::production);
                    service.plan_start(&format!("devsweep-gpui-{}", std::process::id()), duration)
                } else {
                    return Err("keep_awake_unavailable".to_string());
                }
                .map_err(|error| error.code().to_string())?;
                let preview = if let Some(session) = &owner.session {
                    session.preview(&plan)
                } else {
                    owner
                        .service
                        .as_ref()
                        .ok_or("worker_unavailable")?
                        .preview(&plan)
                }
                .map_err(|error| error.code().to_string())?;
                (Plan::KeepAwake(plan), preview.digest)
            }
            Intent::Startup {
                source,
                id,
                enabled,
                ..
            } => {
                let plan = match source {
                    StartupSource::Host => software::plan_startup_toggle(id, *enabled),
                    StartupSource::Hive(path) => software::plan_startup_hive(path, id, *enabled),
                }
                .map_err(|error| error.code().to_string())?;
                let preview = match source {
                    StartupSource::Host => software::preview_startup_toggle(&plan),
                    StartupSource::Hive(path) => software::preview_startup_hive(path, &plan),
                }
                .map_err(|error| error.code().to_string())?;
                (Plan::Startup(plan), preview.digest)
            }
            Intent::UpdateBatch { rows } => {
                let selections = rows
                    .iter()
                    .map(|r| software::UpdateSelection {
                        package_id: r.id.clone(),
                        source: r.source.clone(),
                        available_version: r.available_version.clone(),
                    })
                    .collect::<Vec<_>>();
                let program = OsStr::new("winget");
                let plan = software::plan_software_update_batch(program, &selections)
                    .map_err(|e| e.code().to_owned())?;
                if !plan
                    .packages
                    .iter()
                    .zip(rows)
                    .all(|(p, r)| p.installed_version == r.installed_version)
                {
                    return Err("version_changed".into());
                }
                let preview = software::preview_software_update_batch(program, &plan)
                    .map_err(|e| e.code().to_owned())?;
                (Plan::UpdateBatch(plan), preview.digest)
            }
            Intent::Update { row } => {
                let program = OsStr::new("winget");
                let plan = software::plan_software_update(
                    program,
                    &row.id,
                    &row.source,
                    &row.available_version,
                )
                .map_err(|error| error.code().to_string())?;
                if plan.installed_version != row.installed_version {
                    return Err("version_changed".to_string());
                }
                let preview = software::preview_software_update(program, &plan)
                    .map_err(|error| error.code().to_string())?;
                (Plan::Update(plan), preview.digest)
            }
        };
        Ok(Prepared {
            intent,
            plan,
            digest,
        })
    }

    fn execute(&self, prepared: &Prepared, confirmed: bool) -> Result<ActionResult, String> {
        self.execute_cancellable(
            prepared,
            confirmed,
            &Arc::default(),
            &MsiWaitStatus::default(),
        )
    }

    fn execute_cancellable(
        &self,
        prepared: &Prepared,
        confirmed: bool,
        cancel: &Arc<FlagCancelObserver>,
        progress: &MsiWaitStatus,
    ) -> Result<ActionResult, String> {
        if !confirmed {
            return Err("confirmation_required".to_string());
        }
        if cancel.is_cancel_requested() {
            return Err("canceled_before_start".to_string());
        }
        self.check_intent(&prepared.intent)?;
        let (code, reverse) =
            match (&prepared.intent, &prepared.plan) {
                (Intent::Leftovers(row), Plan::Leftover(plan)) => (
                    row.execute(
                        plan,
                        &prepared.digest,
                        confirmed,
                        cancel,
                        software::execute_software_leftover_plan,
                    )?,
                    None,
                ),
                (Intent::Uninstall(row), Plan::Uninstall(plan)) => {
                    return row.execute(
                        plan,
                        &prepared.digest,
                        confirmed,
                        Arc::clone(cancel),
                        |request| {
                            software::SoftwareExecutor::default()
                                .execute_with_msi_progress(request, |event| progress.observe(event))
                        },
                    );
                }
                (Intent::Process { pid, name }, Plan::Process(plan)) => {
                    if *pid != plan.pid || !name.eq_ignore_ascii_case(&plan.name) {
                        return Err("invalid_plan".into());
                    }
                    let mut owner = self
                        .process
                        .as_ref()
                        .ok_or("unbacked_session")?
                        .lock()
                        .map_err(|_| "worker_unavailable")?;
                    let ProcessOwner {
                        probe,
                        killer,
                        audit,
                    } = &mut *owner;
                    let report = status::terminate_bound_process_audited_cancellable(
                        plan,
                        &prepared.digest,
                        confirmed,
                        probe.as_ref(),
                        killer.as_mut(),
                        audit.as_mut(),
                        cancel.as_ref(),
                    )
                    .map_err(|error| error.code().to_string())?;
                    (report.outcome, None)
                }
                (Intent::KeepAwake { enabled }, Plan::KeepAwake(plan)) => {
                    let mut owner = self
                        .awake
                        .lock()
                        .map_err(|_| "worker_unavailable".to_string())?;
                    let status = if let Some(session) = &owner.session {
                        if *enabled {
                            session.execute_start(plan, &prepared.digest, confirmed)
                        } else {
                            session.execute_stop(plan, &prepared.digest, confirmed)
                        }
                    } else if *enabled {
                        let service = owner.service.take().ok_or("keep_awake_unavailable")?;
                        let session =
                            KeepAwakeSession::start(service, plan, &prepared.digest, confirmed)
                                .map_err(|error| error.code().to_string())?;
                        let result = session.status();
                        owner.session = Some(session);
                        result
                    } else {
                        return Err("keep_awake_unavailable".to_string());
                    }
                    .map_err(|error| error.code().to_string())?;
                    (status.state, None)
                }
                (
                    Intent::Startup {
                        source,
                        id,
                        name,
                        enabled,
                    },
                    Plan::Startup(plan),
                ) => {
                    let report = match source {
                        StartupSource::Host => {
                            software::execute_startup_toggle(plan, &prepared.digest, confirmed)
                        }
                        StartupSource::Hive(path) => {
                            software::execute_startup_hive(path, plan, &prepared.digest, confirmed)
                                .map(|report| report.toggle)
                        }
                    }
                    .map_err(|error| error.code().to_string())?;
                    let code = match report.outcome {
                        software::StartupStrictOutcome::Succeeded => "succeeded",
                        software::StartupStrictOutcome::Failed => "failed",
                        software::StartupStrictOutcome::Unknown => "unknown",
                        software::StartupStrictOutcome::AlreadyInState => "already_in_state",
                    };
                    let reverse = (report.outcome == software::StartupStrictOutcome::Succeeded)
                        .then(|| Intent::Startup {
                            source: source.clone(),
                            id: id.clone(),
                            name: name.clone(),
                            enabled: !enabled,
                        });
                    (
                        report.error_code.unwrap_or_else(|| code.to_string()),
                        reverse,
                    )
                }
                (Intent::Update { .. }, Plan::Update(plan)) => {
                    let report = software::execute_software_update_cancellable(
                        OsStr::new("winget"),
                        plan,
                        &prepared.digest,
                        confirmed,
                        cancel.as_ref(),
                    )
                    .map_err(|error| error.code().to_string())?;
                    let code = match report.outcome {
                        software::SoftwareUpdateOutcome::Updated => "updated",
                        software::SoftwareUpdateOutcome::RestartRequired => "restart_required",
                        software::SoftwareUpdateOutcome::Failed => "failed",
                        software::SoftwareUpdateOutcome::Unknown => "unknown",
                    };
                    (
                        report
                            .error_code
                            .map_or_else(|| code.to_string(), |error| format!("{code}:{error}")),
                        None,
                    )
                }
                _ => return Err("invalid_plan".to_string()),
            };
        Ok(ActionResult {
            intent: prepared.intent.clone(),
            code,
            reverse,
            uninstall: None,
        })
    }

    fn execute_update_batch(
        &self,
        prepared: &Prepared,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<Vec<ActionResult>, String> {
        self.check_intent(&prepared.intent)?;
        let (Intent::UpdateBatch { rows }, Plan::UpdateBatch(plan)) =
            (&prepared.intent, &prepared.plan)
        else {
            return Err("invalid_plan".into());
        };
        if plan.packages.len() != rows.len()
            || !plan.packages.iter().zip(rows).all(|(p, r)| {
                p.package_id == r.id
                    && p.source == r.source
                    && p.installed_version == r.installed_version
                    && p.available_version == r.available_version
            })
        {
            return Err("stale_confirmation".into());
        }
        let report = software::execute_software_update_batch(
            OsStr::new("winget"),
            plan,
            &prepared.digest,
            true,
            cancel.as_ref(),
        )
        .map_err(|e| e.code().to_owned())?;
        Ok(rows
            .iter()
            .zip(report.items)
            .map(|(row, item)| {
                let state = item.state.code();
                ActionResult {
                    intent: Intent::Update { row: row.clone() },
                    code: item
                        .error_code
                        .map_or_else(|| state.into(), |reason| format!("{state}:{reason}")),
                    reverse: None,
                    uninstall: None,
                }
            })
            .collect())
    }
    fn query_awake(&self) -> Result<Option<AwakeSnapshot>, String> {
        let owner = self
            .awake
            .lock()
            .map_err(|_| "worker_unavailable".to_string())?;
        let Some(session) = &owner.session else {
            return Ok(None);
        };
        let status = session.status().map_err(|error| error.code().to_string())?;
        Ok(Some(AwakeSnapshot {
            state: status.state,
            endpoint: session.endpoint().to_string(),
            token: session.token().to_string(),
            owner: session.owner().to_string(),
            remaining_ms: status.remaining_ms,
        }))
    }

    fn shutdown(&self) -> Result<(), String> {
        let mut owner = match self.awake.lock() {
            Ok(owner) => owner,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(session) = owner.session.as_mut() {
            session
                .shutdown()
                .map(|_| ())
                .map_err(|error| error.code().to_string())
        } else if let Some(service) = owner.service.as_ref() {
            service.shutdown().map_err(|error| error.code().to_string())
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Preparing,
    Choosing,
    Ready,
    Running,
    Finished,
}

#[derive(Clone, Default)]
pub struct MsiWaitStatus(Arc<Mutex<Option<Duration>>>);

impl MsiWaitStatus {
    pub fn observe(&self, event: software::MsiWaitProgress) {
        *self.0.lock().expect("MSI progress") = match event {
            software::MsiWaitProgress::Waiting(elapsed) => Some(elapsed),
            software::MsiWaitProgress::Finished => None,
        };
    }

    pub fn elapsed(&self) -> Option<Duration> {
        *self.0.lock().expect("MSI progress")
    }
}

#[derive(Default)]
pub struct HostReview {
    pub generation: u64,
    pub phase: Phase,
    pub msi_wait: MsiWaitStatus,
    pub prepared: Vec<Prepared>,
    pub intents: Vec<Intent>,
    pub results: Vec<ActionResult>,
    pub error: Option<String>,
}

impl HostReview {
    pub fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.prepared.clear();
        self.intents.clear();
        self.results.clear();
        self.error = None;
        self.phase = Phase::Idle;
        self.msi_wait = MsiWaitStatus::default();
    }

    pub fn begin(&mut self, intents: Vec<Intent>) -> u64 {
        self.invalidate();
        self.intents = intents;
        self.phase = Phase::Preparing;
        self.generation
    }

    pub fn apply_preview(
        &mut self,
        generation: u64,
        result: Result<Vec<Prepared>, String>,
    ) -> bool {
        if self.generation != generation || self.phase != Phase::Preparing {
            return false;
        }
        let result = result.and_then(|items| {
            if items.iter().map(|item| &item.intent).eq(&self.intents) {
                Ok(items)
            } else {
                Err("invalid_preview".into())
            }
        });
        match result {
            Ok(prepared) if matches!(prepared.as_slice(), [Prepared { intent: Intent::Leftovers(Leftovers { candidate: None, .. }), plan: Plan::LeftoverChoices { .. }, digest }] if digest.is_empty()) =>
            {
                self.prepared = prepared;
                self.phase = Phase::Choosing;
            }
            Ok(prepared)
                if !prepared.is_empty()
                    && prepared.iter().all(|item| valid_digest(&item.digest)) =>
            {
                self.prepared = prepared;
                self.phase = Phase::Ready;
            }
            Ok(_) => {
                self.error = Some("invalid_preview".to_string());
                self.phase = Phase::Finished;
            }
            Err(error) => {
                self.error = Some(error);
                self.phase = Phase::Finished;
            }
        }
        true
    }

    pub fn take_confirmed(&mut self, confirmed: bool) -> Option<Vec<Prepared>> {
        if !confirmed || self.phase != Phase::Ready || self.prepared.is_empty() {
            return None;
        }
        // A delayed preview delivery must not release the execution worker's lock.
        self.generation = self.generation.wrapping_add(1);
        self.phase = Phase::Running;
        Some(std::mem::take(&mut self.prepared))
    }

    pub fn apply_results(&mut self, generation: u64, results: Vec<ActionResult>) -> bool {
        if self.generation != generation || self.phase != Phase::Running {
            return false;
        }
        self.results = results;
        self.phase = Phase::Finished;
        true
    }

    pub fn lines(&self, locale: Locale) -> Vec<String> {
        if self.phase == Phase::Idle {
            return Vec::new();
        }
        let mut lines = vec![
            match self.phase {
                Phase::Preparing => {
                    copy::pick(locale, "Checking the live plan…", "正在检查实时计划…")
                }
                Phase::Choosing => copy::pick(
                    locale,
                    "Choose a directory to review. Name matches can include personal files.",
                    "选择要审阅的目录。名称匹配可能包含个人文件。",
                ),
                Phase::Ready => copy::pick(
                    locale,
                    "Review these changes, then confirm.",
                    "审阅以下更改后再确认。",
                ),
                Phase::Running if self.intents.iter().any(|intent|matches!(intent,Intent::Uninstall(row) if row.is_steam())) => copy::pick(locale,"Waiting for Steam. Checking the Windows entry every 2 seconds for up to 10 minutes.","正在等待 Steam，每 2 秒检查一次 Windows 登记，最长 10 分钟。"),
                Phase::Running => copy::pick(
                    locale,
                    "Running the reviewed item. Wait for its result.",
                    "正在执行已审阅项目，请等待结果。",
                ),
                _ => copy::pick(locale, "Action results", "动作结果"),
            }
            .to_string(),
        ];
        if self.phase == Phase::Running
            && let Some(elapsed) = self.msi_wait.elapsed()
        {
            let seconds = elapsed.as_secs();
            lines[0] = match locale {
                Locale::En => {
                    format!("Waiting for Windows Installer · {seconds}s of 600s. You can cancel.")
                }
                Locale::ZhCn => format!(
                    "正在等待 Windows Installer 空闲 · 已过 {seconds} 秒，最多 600 秒。可以取消。"
                ),
            };
        }
        for intent in &self.intents {
            intent.evidence(locale, &mut lines);
        }
        if self.phase == Phase::Running {
            lines.push(
                copy::pick(
                    locale,
                    "Cancel stops pending work. It cannot undo dispatched changes.",
                    "取消仅停止尚未开始的工作，无法撤销已派发的更改。",
                )
                .into(),
            );
        }
        for item in &self.prepared {
            if let Plan::LeftoverChoices {
                candidates,
                read_only,
            } = &item.plan
            {
                if candidates.is_empty() && read_only.is_empty() {
                    lines.push(
                        copy::pick(
                            locale,
                            "No matching directories found.",
                            "未找到匹配的目录。",
                        )
                        .into(),
                    );
                }
                lines.push(copy::pick(locale, "Registry residue: the CLI supports backup and conditional restore of its DevSweepResidue fixture.", "注册表残留：CLI 支持备份 DevSweepResidue 夹具，并在状态匹配时恢复。").into());
            }
            if matches!(&item.intent,Intent::Uninstall(row) if row.is_steam()) {
                lines.push(copy::pick(locale,"Confirm the uninstall in Steam. Only disappearance of this exact Windows entry confirms removal.","请在 Steam 中确认卸载。只有这条 Windows 登记消失后才会显示已移除。").into());
            }
            if let Plan::Process(plan) = &item.plan {
                lines.push(format!(
                    "{} · PID {} · {} {}",
                    plan.name,
                    plan.pid,
                    copy::pick(locale, "Creation FILETIME:", "创建时间 FILETIME："),
                    plan.creation_time_filetime
                ));
            }
        }
        for item in &self.prepared {
            if let Plan::UpdateBatch(plan) = &item.plan {
                lines.extend(plan.packages.iter().map(|p| {
                    format!(
                        "{} · {} · {} → {}",
                        p.package_id, p.source, p.installed_version, p.available_version
                    )
                }));
            }
        }
        lines.extend(
            self.prepared
                .iter()
                .filter(|item| !item.digest.is_empty())
                .map(|item| {
                    format!(
                        "{}: {}",
                        copy::pick(locale, "Live digest", "实时摘要"),
                        item.digest
                    )
                }),
        );
        lines.extend(self.results.iter().map(|result| {
            if matches!(self.intents.as_slice(), [Intent::UpdateBatch { .. }])
                && let Intent::Update { row } = &result.intent
            {
                return format!(
                    "{} · {} → {} · {}",
                    row.name,
                    row.installed_version,
                    row.available_version,
                    update_result_label(locale, &result.code)
                );
            }
            format!(
                "{} · {}",
                result.intent.label(locale),
                result_label(locale, &result.code)
            )
        }));
        for outcome in self
            .results
            .iter()
            .filter_map(|result| result.uninstall.as_ref())
        {
            lines.extend(uninstall::evidence_lines(outcome, locale));
        }
        if let Some(error) = &self.error {
            lines.push(result_label(locale, error));
        }
        lines
    }
}

pub fn run_previews(
    executor: &dyn ActionExecutor,
    intents: Vec<Intent>,
    cancel: &FlagCancelObserver,
) -> Result<Vec<Prepared>, String> {
    intents
        .into_iter()
        .map(|intent| {
            if cancel.is_cancel_requested() {
                return Err("canceled_before_start".to_string());
            }
            executor.prepare(intent)
        })
        .collect()
}

pub fn run_actions(
    executor: Arc<dyn ActionExecutor>,
    prepared: Vec<Prepared>,
    cancel: &Arc<FlagCancelObserver>,
    progress: &MsiWaitStatus,
) -> Vec<ActionResult> {
    let mut interrupted = false;
    prepared
        .into_iter()
        .flat_map(|item| {
            let result = if interrupted || cancel.is_cancel_requested() {
                Err("canceled_before_start".into())
            } else {
                // An adapter panic affects this dispatch, not receipts already
                // returned or the remaining intents that have not been sent.
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if matches!(item.intent, Intent::UpdateBatch { .. }) {
                        executor.execute_update_batch(&item, cancel)
                    } else {
                        executor
                            .execute_cancellable(&item, true, cancel, progress)
                            .map(|r| vec![r])
                    }
                }))
                .unwrap_or_else(|_| {
                    interrupted = true;
                    Err("unknown_after_dispatch".into())
                })
            };
            result.unwrap_or_else(|code| {
                vec![ActionResult {
                    intent: item.intent,
                    code,
                    reverse: None,
                    uninstall: None,
                }]
            })
        })
        .collect()
}

pub(crate) fn valid_digest(digest: &str) -> bool {
    digest.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub fn update_result_label(locale: Locale, code: &str) -> String {
    let (state, reason) = code.split_once(':').unwrap_or((code, ""));
    let outcome = match state {
        "updated" => copy::pick(locale, "Updated", "已更新"),
        "failed" => copy::pick(locale, "Failed", "失败"),
        "skipped" => copy::pick(locale, "Skipped", "已跳过"),
        "restart_required" => copy::pick(locale, "Restart required", "需要重启"),
        "unknown" | "unknown_after_dispatch" => {
            copy::pick(locale, "Unknown after dispatch", "派发后结果未知")
        }
        _ => return result_label(locale, code),
    };
    if reason.is_empty() || reason == state {
        return outcome.into();
    }
    let detail = match reason {
        "version_changed" => copy::pick(locale, "version changed", "版本已变更").into(),
        "previous_update_unknown" => copy::pick(
            locale,
            "previous update has an unknown result",
            "上次更新结果未知",
        )
        .into(),
        "terminal_audit_unavailable" => copy::pick(
            locale,
            "could not save the final history record",
            "无法保存终态历史记录",
        )
        .into(),
        "audit_unavailable" => copy::pick(locale, "history unavailable", "无法写入历史记录").into(),
        "canceled_before_start" => {
            copy::pick(locale, "canceled before starting", "启动前已取消").into()
        }
        "update_not_observed" => copy::pick(
            locale,
            "the installed version did not change",
            "已安装版本未变更",
        )
        .into(),
        s if s.starts_with("winget_exit_") => format!(
            "{} {}",
            copy::pick(locale, "WinGet exit code", "WinGet 退出码"),
            &s["winget_exit_".len()..]
        ),
        s => s.to_owned(),
    };
    format!("{outcome} · {detail}")
}

pub fn result_label(locale: Locale, code: &str) -> String {
    let label = match code.split_once(':').map_or(code, |(kind, _)| kind) {
        "succeeded" | "updated" => copy::pick(locale, "Completed", "已完成"),
        "skipped" => copy::pick(locale, "Skipped", "已跳过"),
        "removed" => copy::pick(locale, "Uninstalled", "已卸载"),
        "leftover_audit_unknown" => copy::pick(
            locale,
            "The final move could not be verified in history",
            "无法通过历史记录验证最终移动结果",
        ),
        "leftover_moved" => copy::pick(locale, "Moved to Recycle Bin", "已移入回收站"),
        "leftover_missing" => copy::pick(
            locale,
            "Skipped because the directory is gone",
            "已跳过，目录已不存在",
        ),
        "leftover_protected" => copy::pick(
            locale,
            "Skipped because the directory is protected",
            "已跳过，目录受保护",
        ),
        "leftover_unsafe" => copy::pick(
            locale,
            "Skipped because the path is unsafe",
            "已跳过，路径不安全",
        ),
        "leftover_skipped" => copy::pick(locale, "Skipped the directory", "已跳过该目录"),
        "leftover_failed" => copy::pick(
            locale,
            "The directory could not be moved",
            "目录未能移入回收站",
        ),
        "stale_candidate" | "candidate_changed" | "digest_mismatch" => copy::pick(
            locale,
            "The directory changed. Review it again.",
            "目录已变化，请重新审阅。",
        ),
        "uninstall_not_succeeded" => copy::pick(
            locale,
            "The software history has no matching successful uninstall",
            "软件历史中未找到对应的成功卸载记录",
        ),
        "protection_unavailable" => copy::pick(
            locale,
            "Directory protection could not be verified",
            "无法验证目录保护状态",
        ),
        "still_present" => copy::pick(locale, "The app is still installed", "应用仍已安装"),
        "msi_context_unsupported" => copy::pick(
            locale,
            "Only a unique, unmanaged installation for this user can be removed here",
            "此处只能卸载当前用户唯一的非托管安装",
        ),
        "msi_authority_unavailable" => copy::pick(
            locale,
            "Windows could not verify this installation and its restrictions",
            "Windows 无法验证这项安装及其限制",
        ),
        "conflicting_identity" => copy::pick(
            locale,
            "Conflicting installation identities",
            "安装身份存在冲突",
        ),
        "arp_settings_only" => copy::pick(
            locale,
            "Manage this registry entry in Windows Installed apps",
            "请在 Windows 已安装的应用中管理此注册表条目",
        ),
        "software_not_eligible" => copy::pick(
            locale,
            "This app cannot be uninstalled here",
            "此处无法卸载该应用",
        ),
        "msi_wait_timed_out" => copy::pick(
            locale,
            "Windows Installer remained busy for ten minutes. Uninstall did not start.",
            "Windows Installer 忙碌已满十分钟，卸载未启动。",
        ),
        "msi_wait_unavailable" => copy::pick(
            locale,
            "Windows Installer activity could not be verified. Uninstall did not start.",
            "无法核实 Windows Installer 是否空闲，卸载未启动。",
        ),
        "software_revalidation_unavailable" => copy::pick(
            locale,
            "Windows could not verify the selected app",
            "Windows 无法验证所选应用",
        ),
        "terminated" => copy::pick(locale, "Process termination requested", "已请求结束进程"),
        "active" => copy::pick(locale, "Keep awake active", "正在保持唤醒"),
        "stopped" => copy::pick(locale, "Keep awake stopped", "已停止保持唤醒"),
        "expired" => copy::pick(locale, "Keep awake lease expired", "保持唤醒租期已结束"),
        "already_in_state" => copy::pick(
            locale,
            "Already in this state; no change",
            "已处于此状态，未更改",
        ),
        "restart_required" => copy::pick(locale, "Restart required", "需要重启"),
        "failed" | "verification_failed" | "registry_write_failed" => copy::pick(
            locale,
            "Failed; review the current state",
            "执行失败，请检查当前状态",
        ),
        "stale_confirmation"
        | "startup_state_changed"
        | "startup_entry_changed"
        | "version_changed"
        | "invalid_identity"
        | "provider_changed" => copy::pick(
            locale,
            "The host changed. Preview again.",
            "主机状态已变化，请重新预览。",
        ),
        "worker_start_failed" => copy::pick(
            locale,
            "Could not start. No action was dispatched.",
            "任务未能启动，未派发操作。",
        ),
        "worker_interrupted" => copy::pick(
            locale,
            "The read was interrupted. Try again.",
            "读取中断，请重试。",
        ),
        "worker_timeout" => copy::pick(
            locale,
            "The read timed out and stopped. Try again.",
            "读取超时，任务已停止。请重试。",
        ),
        "worker_canceled" => copy::pick(locale, "Read canceled.", "读取已取消。"),
        "canceled_before_start" => copy::pick(locale, "Canceled before dispatch", "已在派发前取消"),
        "requires_administrator" => copy::pick(
            locale,
            "Administrator permission required; unavailable here",
            "需要管理员权限，此处不可用",
        ),
        "protected" => copy::pick(locale, "Protected; no change", "受保护，未更改"),
        "identity_unavailable" => copy::pick(
            locale,
            "The process could not be inspected or ended without elevation",
            "无法查询或结束此进程，不会请求提权",
        ),
        "fixture_read_only" => copy::pick(
            locale,
            "Display fixture; execution is unavailable",
            "显示夹具不可执行主机动作",
        ),
        "unbacked_session" => copy::pick(
            locale,
            "Host actions are unavailable in this session",
            "此会话不可执行主机动作",
        ),
        "probe_failed" | "network_unavailable" | "package_not_found" | "unsupported_source" => {
            copy::pick(
                locale,
                "Update provider unavailable; refresh and review its source",
                "更新工具或来源不可用，请刷新并检查来源",
            )
        }
        "provider_missing" => copy::pick(
            locale,
            "Microsoft App Installer is unavailable",
            "Microsoft 应用安装程序不可用",
        ),
        "unsupported_provider" => copy::pick(
            locale,
            "The update tool version, capabilities, source identity or file layout is unsupported",
            "更新工具版本、能力、来源身份或文件布局不受支持",
        ),
        "source_agreement_pending" => copy::pick(
            locale,
            "The source requires an agreement; no update started",
            "来源要求协议确认，未开始更新",
        ),
        "audit_unavailable" => copy::pick(
            locale,
            "History could not be saved; no action started",
            "无法保存历史，动作未开始",
        ),
        "keep_awake_acquire_failed" => copy::pick(
            locale,
            "The OS did not acquire the keep-awake request",
            "操作系统未获取保持唤醒请求",
        ),
        "keep_awake_clear_failed" => copy::pick(
            locale,
            "The OS could not clear the request; state is unknown",
            "操作系统未能清除请求，状态未知",
        ),
        "unknown_after_dispatch" => copy::pick(
            locale,
            "Result unknown after dispatch; no automatic retry",
            "派发后结果未知，不会自动重试",
        ),
        _ => copy::pick(
            locale,
            "Unavailable or unknown; refresh before retrying",
            "不可用或结果未知，重试前请刷新",
        ),
    };
    format!("{label} ({code})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use devsweep_core::status::{FakeClock, RecordingBackend};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[derive(Default)]
    struct FakeExecutor {
        calls: AtomicUsize,
        stale: AtomicBool,
        cancel_after_first: Option<Arc<FlagCancelObserver>>,
    }

    fn update(id: &str) -> Intent {
        Intent::Update {
            row: SoftwareUpdateRowV1 {
                id: id.into(),
                name: id.into(),
                installed_version: "1".into(),
                available_version: "2".into(),
                source: "winget".into(),
                name_truncated: false,
                matched_software_ids: Vec::new(),
            },
        }
    }

    impl ActionExecutor for FakeExecutor {
        fn prepare(&self, intent: Intent) -> Result<Prepared, String> {
            Ok(Prepared {
                intent,
                plan: Plan::Update(SoftwareUpdatePlanV1 {
                    version: 1,
                    package_id: "fixture".into(),
                    source: "winget".into(),
                    installed_version: "1".into(),
                    available_version: "2".into(),
                    provider_fingerprint: format!("sha256:{}", "a".repeat(64)),
                }),
                digest: format!("sha256:{}", "b".repeat(64)),
            })
        }
        fn execute(&self, prepared: &Prepared, confirmed: bool) -> Result<ActionResult, String> {
            if !confirmed {
                return Err("confirmation_required".into());
            }
            if self.stale.load(Ordering::SeqCst) {
                return Err("stale_confirmation".into());
            }
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(cancel) = &self.cancel_after_first {
                cancel.request_cancel();
            }
            Ok(ActionResult {
                intent: prepared.intent.clone(),
                code: if prepared.intent.id() == "bad" {
                    "failed"
                } else {
                    "updated"
                }
                .into(),
                reverse: None,
                uninstall: None,
            })
        }
    }

    #[test]
    fn shared_review_requires_live_digest_and_confirmation_and_rejects_old_delivery() {
        let fake = FakeExecutor::default();
        let mut review = HostReview::default();
        assert!(review.take_confirmed(true).is_none());
        let generation = review.begin(vec![update("a")]);
        let prepared = fake.prepare(update("a")).expect("prepare");
        assert!(review.apply_preview(generation, Ok(vec![prepared.clone()])));
        assert!(review.take_confirmed(false).is_none());
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
        review.invalidate();
        assert!(review.prepared.is_empty());
        assert!(!review.apply_preview(generation, Ok(vec![prepared.clone()])));
        assert!(review.take_confirmed(true).is_none());
        let newer = review.begin(vec![update("bad")]);
        assert!(review.apply_preview(
            newer,
            Ok(vec![fake.prepare(update("bad")).expect("prepare")])
        ));
        assert!(review.take_confirmed(true).is_some());
        assert!(!review.apply_results(generation, Vec::new()));
        assert_eq!(review.phase, Phase::Running);
        fake.stale.store(true, Ordering::SeqCst);
        assert_eq!(
            fake.execute(&prepared, true).expect_err("stale"),
            "stale_confirmation"
        );
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
        review.invalidate();
        let invalid = review.begin(vec![update("a")]);
        let mut prepared = prepared;
        prepared.digest.clear();
        review.apply_preview(invalid, Ok(vec![prepared]));
        assert_eq!(review.phase, Phase::Finished);
        assert!(review.take_confirmed(true).is_none());
    }

    #[test]
    fn per_item_failure_and_cancel_never_dispatch_remaining_items() {
        let fake = Arc::new(FakeExecutor::default());
        let cancel = Arc::new(FlagCancelObserver::new());
        let prepared = run_previews(fake.as_ref(), vec![update("good"), update("bad")], &cancel)
            .expect("preview");
        let results = run_actions(fake.clone(), prepared, &cancel, &MsiWaitStatus::default());
        assert_eq!(
            results
                .iter()
                .map(|item| item.code.as_str())
                .collect::<Vec<_>>(),
            ["updated", "failed"]
        );
        let fake = Arc::new(FakeExecutor {
            cancel_after_first: Some(cancel.clone()),
            ..Default::default()
        });
        let prepared = run_previews(fake.as_ref(), vec![update("good"), update("bad")], &cancel)
            .expect("preview");
        let results = run_actions(fake.clone(), prepared, &cancel, &MsiWaitStatus::default());
        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
        assert_eq!(results[1].code, "canceled_before_start");
    }

    #[test]
    fn keep_awake_fake_service_confirms_reuses_endpoint_and_releases_on_drop() {
        let clock = Arc::new(FakeClock::new());
        let (backend, log) = RecordingBackend::pair();
        let executor = CoreExecutor::with_awake(KeepAwakeService::new(
            clock.clone(),
            Box::new(backend),
            true,
        ));
        let start = executor
            .prepare(Intent::KeepAwake { enabled: true })
            .expect("start preview");
        assert!(executor.execute(&start, false).is_err());
        assert!(log.lock().expect("log").is_empty());
        // A failed first confirmation consumes no lease. Preview anew.
        let start = executor
            .prepare(Intent::KeepAwake { enabled: true })
            .expect("new start preview");
        assert_eq!(
            executor.execute(&start, true).expect("start").code,
            "active"
        );
        let active = executor.query_awake().expect("query").expect("session");
        let stop = executor
            .prepare(Intent::KeepAwake { enabled: false })
            .expect("stop preview");
        assert_eq!(executor.execute(&stop, true).expect("stop").code, "stopped");
        let stopped = executor.query_awake().expect("query").expect("session");
        assert_eq!(active.endpoint, stopped.endpoint);
        assert_eq!(active.token, stopped.token);
        let restart = executor
            .prepare(Intent::KeepAwake { enabled: true })
            .expect("restart preview");
        executor.execute(&restart, true).expect("restart");
        let stale = executor
            .prepare(Intent::KeepAwake { enabled: false })
            .expect("stop preview");
        clock.advance(Duration::from_secs(3_601));
        assert!(executor.execute(&stale, true).is_err());
        drop(executor);
        let log = log.lock().expect("log");
        assert_eq!(
            log.iter()
                .filter(|call| matches!(call, devsweep_core::status::BackendCall::Acquire(_)))
                .count(),
            2
        );
        assert_eq!(
            log.iter()
                .filter(|call| matches!(call, devsweep_core::status::BackendCall::Release(_)))
                .count(),
            2
        );
    }

    #[test]
    fn cli_stop_changes_core_generation_and_refuses_the_old_gui_review() {
        use devsweep_core::status::{BackendCall, KeepAwakeVerb, query_keep_awake};
        let (backend, log) = RecordingBackend::pair();
        let executor = CoreExecutor::with_awake(KeepAwakeService::new(
            Arc::new(FakeClock::new()),
            Box::new(backend),
            true,
        ));
        let start = executor
            .prepare(Intent::KeepAwake { enabled: true })
            .expect("start preview");
        executor.execute(&start, true).expect("fake acquire");
        let stop = executor
            .prepare(Intent::KeepAwake { enabled: false })
            .expect("GUI stop preview");
        let connection = executor.query_awake().expect("query").expect("session");
        let status = query_keep_awake(
            &connection.endpoint,
            KeepAwakeVerb::Stop,
            &connection.token,
            &connection.owner,
        )
        .expect("CLI stops the fake session");
        assert_eq!(status.state, "stopped");
        assert_eq!(
            executor.execute(&stop, true).expect_err("old GUI review"),
            "stale_confirmation"
        );
        let log = log.lock().expect("backend calls");
        assert_eq!(
            log.iter()
                .filter(|call| matches!(call, BackendCall::Release(_)))
                .count(),
            1,
            "stale GUI confirmation must not release again"
        );
    }

    #[test]
    fn keep_awake_acquire_and_clear_failures_never_claim_active_or_stopped() {
        struct FailingBackend {
            fail_acquire: bool,
        }
        impl devsweep_core::status::AwakeBackend for FailingBackend {
            fn acquire(&mut self, _: &str) -> Result<(), devsweep_core::status::KeepAwakeError> {
                if self.fail_acquire {
                    Err(devsweep_core::status::KeepAwakeError::BackendFailed {
                        operation: "acquire",
                        message: "fixture".into(),
                    })
                } else {
                    Ok(())
                }
            }
            fn release(&mut self, _: &str) -> Result<(), devsweep_core::status::KeepAwakeError> {
                Err(devsweep_core::status::KeepAwakeError::BackendFailed {
                    operation: "clear",
                    message: "fixture".into(),
                })
            }
        }
        for fail_acquire in [true, false] {
            let service = KeepAwakeService::new(
                Arc::new(FakeClock::new()),
                Box::new(FailingBackend { fail_acquire }),
                true,
            );
            let executor = CoreExecutor::with_awake(service);
            let plan = executor
                .prepare(Intent::KeepAwake { enabled: true })
                .expect("preview");
            let result = executor.execute(&plan, true);
            if fail_acquire {
                assert_eq!(
                    result.expect_err("acquire fails"),
                    "keep_awake_acquire_failed"
                );
                assert!(executor.query_awake().expect("no lease").is_none());
                assert!(
                    executor
                        .prepare(Intent::KeepAwake { enabled: true })
                        .is_err(),
                    "fake session cannot fall back to OS backend"
                );
            } else {
                assert_eq!(result.expect("start").code, "active");
                let plan = executor
                    .prepare(Intent::KeepAwake { enabled: false })
                    .expect("stop preview");
                assert_eq!(
                    executor.execute(&plan, true).expect_err("clear fails"),
                    "keep_awake_clear_failed"
                );
                assert!(
                    executor.query_awake().is_err(),
                    "clear failure is unknown, not stopped"
                );
            }
        }
    }

    #[test]
    fn startup_changed_hive_identity_refuses_saved_digest_without_writing() {
        use software::{
            SoftwareStartupLocation, StartupFixtureClass, StartupFixtureEntryV1,
            StartupFixtureHiveV1,
        };
        let path =
            std::env::temp_dir().join(format!("devsweep-host-stale-{}.json", std::process::id()));
        let mut hive = StartupFixtureHiveV1 {
            version: 1,
            entries: vec![StartupFixtureEntryV1 {
                name: "Fixture".into(),
                location: SoftwareStartupLocation::CurrentUserRun,
                class: StartupFixtureClass::Ordinary,
                run_value: b"before".to_vec(),
                approval: None,
            }],
        };
        std::fs::write(&path, serde_json::to_vec(&hive).expect("hive")).expect("write");
        let id =
            software::startup_fixture_entry_id(SoftwareStartupLocation::CurrentUserRun, "Fixture");
        let executor = CoreExecutor::default();
        let plan = executor
            .prepare(Intent::Startup {
                source: StartupSource::Hive(path.clone()),
                id,
                name: "Fixture".into(),
                enabled: false,
            })
            .expect("preview");
        let before = std::fs::read(&path).expect("read");
        assert!(executor.execute(&plan, false).is_err());
        assert_eq!(std::fs::read(&path).expect("read"), before);
        hive.entries[0].run_value = b"changed".to_vec();
        let changed = serde_json::to_vec(&hive).expect("changed");
        std::fs::write(&path, &changed).expect("change fixture identity");
        assert_eq!(
            executor.execute(&plan, true).expect_err("stale identity"),
            "startup_entry_changed"
        );
        assert_eq!(std::fs::read(&path).expect("read"), changed);
        std::fs::remove_file(path).expect("remove owned fixture");
    }

    #[test]
    fn hive_only_executor_has_no_native_owner_and_refuses_other_intents() {
        let executor = CoreExecutor::for_startup_hive();
        assert!(executor.process.is_none());
        assert!(!executor.awake.lock().expect("owner").production_allowed);
        for intent in [
            Intent::Process {
                pid: 42,
                name: "fixture.exe".into(),
            },
            Intent::KeepAwake { enabled: true },
            update("fixture"),
            Intent::Startup {
                source: StartupSource::Host,
                id: "fixture".into(),
                name: "fixture".into(),
                enabled: true,
            },
        ] {
            assert_eq!(
                executor
                    .prepare(intent.clone())
                    .expect_err("non-hive prepare"),
                "unbacked_session"
            );
            let prepared = FakeExecutor::default()
                .prepare(intent)
                .expect("fixture plan");
            assert_eq!(
                executor
                    .execute(&prepared, true)
                    .expect_err("non-hive execute"),
                "unbacked_session"
            );
        }
    }

    #[test]
    fn shared_review_rejects_another_targets_preview_even_for_the_current_generation() {
        let fake = FakeExecutor::default();
        let mut review = HostReview::default();
        let generation = review.begin(vec![update("App"), update("Other")]);
        let reversed = ["Other", "App"].map(|id| fake.prepare(update(id)).unwrap());
        assert!(review.apply_preview(generation, Ok(reversed.into())));
        assert!(review.take_confirmed(true).is_none());
        assert_eq!(review.phase, Phase::Finished);
    }

    #[test]
    fn shared_review_has_bilingual_action_digest_and_result_projection() {
        let fake = FakeExecutor::default();
        let mut review = HostReview::default();
        let generation = review.begin(vec![update("App")]);
        review.apply_preview(
            generation,
            Ok(vec![fake.prepare(update("App")).expect("preview")]),
        );
        assert!(
            review
                .lines(Locale::En)
                .join("\n")
                .contains("Review these changes")
        );
        assert!(
            review
                .lines(Locale::ZhCn)
                .join("\n")
                .contains("审阅以下更改")
        );
        assert!(review.lines(Locale::En).join("\n").contains("sha256:"));
        review.take_confirmed(true);
        review.apply_results(
            review.generation,
            vec![ActionResult {
                intent: update("App"),
                code: "failed".into(),
                reverse: None,
                uninstall: None,
            }],
        );
        assert!(review.lines(Locale::En).join("\n").contains("Failed"));
        assert!(review.lines(Locale::ZhCn).join("\n").contains("执行失败"));
        let intent = &review.results[0].intent;
        assert_eq!(intent.confirmation_label(Locale::En), "Confirm update");
        assert_eq!(intent.confirmation_label(Locale::ZhCn), "确认更新");
    }
}
