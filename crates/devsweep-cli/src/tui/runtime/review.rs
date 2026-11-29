//! Calls the same saved-plan and live-preview services as the CLI.
mod domains;
mod software;
use crate::{
    i18n::Locale,
    tui::app::{
        JobId,
        review::{ReviewOutput, ReviewRequest},
    },
};
use anyhow::{Context, Result, ensure};
use devsweep_core::{analysis, history, optimize, process::FlagCancelObserver, status};
use serde::{Serialize, de::DeserializeOwned};
use std::{sync::Arc, time::Duration};
use tempfile::NamedTempFile;

enum Prepared {
    Domain(domains::DomainPlan),
    Trash(NamedTempFile),
    Process(NamedTempFile),
    Batch(NamedTempFile),
    Awake(status::KeepAwakePlan),
}

fn save(plan: &impl Serialize) -> Result<NamedTempFile> {
    let file = NamedTempFile::new()?;
    serde_json::to_writer(file.as_file(), plan)?;
    file.as_file().sync_all()?;
    Ok(file)
}

fn load<T: DeserializeOwned>(file: &NamedTempFile) -> Result<T> {
    Ok(serde_json::from_reader(file.reopen()?)?)
}

pub(super) struct ReviewHost {
    domains: domains::DomainHost,
    reveal: fn(&analysis::AnalyzeSnapshotV1, u32) -> Result<(), analysis::AnalyzeSavedError>,
    totals: fn() -> Result<history::HistoryTotalsV1, history::HistoryError>,
    maintenance: optimize::MaintenanceExecutor,
    probe: Box<dyn status::ProcessProbe + Send>,
    killer: Box<dyn status::ProcessKiller + Send>,
    audit: Box<dyn status::ProcessActionAudit + Send>,
    prepared: Option<(JobId, Prepared)>,
    awake_service: Option<status::KeepAwakeService>,
    awake_session: Option<status::KeepAwakeSession>,
}

impl Default for ReviewHost {
    fn default() -> Self {
        Self {
            domains: Default::default(),
            reveal: analysis::reveal_saved_analyze_node,
            totals: history::history_totals,
            maintenance: Default::default(),
            probe: Box::new(status::HostProcessControl),
            killer: Box::new(status::HostProcessControl),
            audit: Box::new(status::FileProcessActionAudit::production()),
            prepared: None,
            awake_service: None,
            awake_session: None,
        }
    }
}

impl ReviewHost {
    pub(super) fn release(&mut self) -> Result<()> {
        self.prepared = None;
        if let Some(mut session) = self.awake_session.take() {
            session.shutdown()?;
        }
        self.awake_service.take();
        Ok(())
    }

    pub(super) fn run(
        &mut self,
        job: JobId,
        request: ReviewRequest,
        locale: Locale,
        cancel: Arc<FlagCancelObserver>,
    ) -> Result<ReviewOutput> {
        use devsweep_core::process::CancelObserver;
        let zh = locale == Locale::ZhCn;
        let tr = |en, cn| if zh { cn } else { en };
        let mut out = ReviewOutput::default();
        let previous = self.prepared.take();
        ensure!(!cancel.is_cancel_requested(), "canceled_before_start");
        match request {
            ReviewRequest::Domain(req) => {
                if let Some(plan) = self.domains.run(req, &mut out, zh, &cancel)? {
                    self.prepared = Some((job, Prepared::Domain(plan)));
                }
            }
            ReviewRequest::Largest(snapshot) => {
                let result = analysis::largest_analyze_files(&snapshot, 0, 100)?;
                out.lines.push(format!(
                    "{} {} · {}",
                    tr("Matching files", "匹配文件"),
                    result.matching_files,
                    if result.scan_complete() {
                        tr("Complete", "完整")
                    } else {
                        tr("Partial", "部分")
                    }
                ));
                out.lines.extend(
                    result
                        .files
                        .into_iter()
                        .map(|f| format!("{} B  {}", f.bytes, f.path)),
                );
            }
            ReviewRequest::Reveal(snapshot, id) => {
                (self.reveal)(&snapshot, id)?;
                out.lines.push(format!(
                    "{} #{id}",
                    tr("Explorer handoff", "已交给文件资源管理器")
                ));
            }
            ReviewRequest::Trash(snapshot, ids) => {
                let file = save(&analysis::plan_analyze_trash(&snapshot, &ids)?)?;
                let preview = analysis::preview_analyze_trash_plan(&load(&file)?)?;
                for item in &preview.items {
                    out.lines.push(format!(
                        "{} #{}  {}",
                        tr("Recycle", "移入回收站"),
                        item.node_id,
                        item.path.display()
                    ));
                }
                for refused in &preview.refused {
                    let row = serde_json::to_value(refused)?;
                    let code = row["reason_code"].as_str().unwrap_or("unknown");
                    let hint = if code == "clean_managed" {
                        tr(" — c: review in Clean", " — 按 c 到清理重新审阅")
                    } else {
                        ""
                    };
                    out.lines.push(format!(
                        "{} #{}  {} {}{}",
                        tr("Refused", "拒绝"),
                        refused.node_id,
                        code,
                        row["rule_id"].as_str().unwrap_or(""),
                        hint
                    ));
                }
                for id in &preview.collapsed_node_ids {
                    out.lines.push(format!(
                        "{} #{id}",
                        tr("Covered by ancestor", "已由上级目录覆盖")
                    ));
                }
                if !preview.items.is_empty() {
                    self.prepared = Some((job, Prepared::Trash(file)));
                    out.digest = Some(preview.digest);
                }
            }
            ReviewRequest::Process(pid, name) => {
                let live = self.probe.lookup(pid)?.context("process_unavailable")?;
                ensure!(
                    live.pid == pid && name.eq_ignore_ascii_case(&live.name),
                    "invalid_identity"
                );
                let plan = status::bind_process_termination_plan(
                    pid,
                    live.creation_time_filetime,
                    &live.name,
                )?;
                let preview = status::preview_bound_process(&plan, self.probe.as_ref())?;
                out.lines = vec![
                    format!(
                        "PID {}   {}   FILETIME {}",
                        pid, preview.name, preview.creation_time_filetime
                    ),
                    tr(
                        "Termination can discard unsaved work.",
                        "结束进程可能丢失未保存的工作。",
                    )
                    .into(),
                ];
                self.prepared = Some((job, Prepared::Process(save(&plan)?)));
                out.digest = Some(preview.digest);
            }
            ReviewRequest::Awake => {
                if let Some(session) = self.awake_session.as_ref()
                    && session.status()?.state != "active"
                {
                    self.release()?;
                }
                let duration = Duration::from_secs(3600);
                let (plan, preview) = if let Some(session) = &self.awake_session {
                    let plan = session.plan_stop()?;
                    let preview = session.preview(&plan)?;
                    (plan, preview)
                } else {
                    let service = self
                        .awake_service
                        .get_or_insert_with(status::KeepAwakeService::production);
                    let plan = service
                        .plan_start(&format!("devsweep-tui-{}", std::process::id()), duration)?;
                    let preview = service.preview(&plan)?;
                    (plan, preview)
                };
                out.lines.push(
                    if self.awake_session.is_some() {
                        tr("Stop the current keep-awake lease", "停止当前保持唤醒租约")
                    } else {
                        tr("Keep awake for one hour", "保持唤醒一小时")
                    }
                    .into(),
                );
                self.prepared = Some((job, Prepared::Awake(plan)));
                out.digest = Some(preview.digest);
            }
            ReviewRequest::Batch(ids) => {
                let plan = optimize::MaintenancePlanV2::new(&ids)?;
                let preview = self.maintenance.preview_batch(&plan)?;
                let mut ready = false;
                for op in &preview.operations {
                    let label = match op.state {
                        optimize::BatchReadiness::Ready { .. } => {
                            ready = true;
                            tr("Ready", "就绪").into()
                        }
                        optimize::BatchReadiness::Skipped { reason } => {
                            format!("{} {}", tr("Skip", "跳过"), reason.label(zh))
                        }
                    };
                    out.lines.push(format!("{}  {label}", op.operation_id));
                }
                if ready {
                    self.prepared = Some((job, Prepared::Batch(save(&plan)?)));
                    out.digest = Some(preview.digest);
                }
            }
            ReviewRequest::Totals => {
                let total = (self.totals)()?;
                let prefix = |lower| if lower { "≥" } else { "" };
                out.lines = vec![
                    format!(
                        "{}  {}{} B",
                        tr("Clean moved", "清理已移动"),
                        prefix(total.clean.lower_bound),
                        total.clean.known_bytes
                    ),
                    format!(
                        "{}  {}{}",
                        tr("Software uninstalled", "软件已卸载"),
                        prefix(total.software.lower_bound),
                        total.software.succeeded
                    ),
                    format!(
                        "{}  {}{}",
                        tr("Optimize succeeded", "优化成功"),
                        prefix(total.optimize.lower_bound),
                        total.optimize.succeeded
                    ),
                ];
            }
            ReviewRequest::Confirm { preview_id, digest } => {
                let (owner, plan) = previous.context("preview_required")?;
                ensure!(owner == preview_id, "stale_preview");
                match plan {
                    Prepared::Domain(plan) => {
                        self.domains.confirm(plan, &digest, &mut out, zh, &cancel)?
                    }
                    Prepared::Trash(file) => {
                        let report = analysis::execute_analyze_trash_plan(
                            &load(&file)?,
                            &digest,
                            true,
                            Some(cancel),
                        )?;
                        out.lines.push(format!(
                            "{} {:?}",
                            tr("Moved nodes", "已移动节点"),
                            report.moved_node_ids
                        ));
                        if let Some(report) = report.report {
                            out.lines.extend(report.outcomes.iter().map(|item| {
                                format!("{}  {:?}", item.target_id.as_str(), item.status)
                            }));
                        }
                    }
                    Prepared::Process(file) => {
                        let report = status::terminate_bound_process_audited_cancellable(
                            &load(&file)?,
                            &digest,
                            true,
                            self.probe.as_ref(),
                            self.killer.as_mut(),
                            self.audit.as_mut(),
                            cancel.as_ref(),
                        )?;
                        out.lines.push(format!(
                            "{} PID {}  {}",
                            report.name, report.pid, report.outcome
                        ));
                    }
                    Prepared::Awake(plan) => {
                        let result = if let Some(session) = self.awake_session.as_ref() {
                            let result = session.execute_stop(&plan, &digest, true)?;
                            self.awake_session.take();
                            result
                        } else {
                            let svc = self
                                .awake_service
                                .take()
                                .context("keep_awake_unavailable")?;
                            let session =
                                status::KeepAwakeSession::start(svc, &plan, &digest, true)?;
                            let result = session.status()?;
                            self.awake_session = Some(session);
                            result
                        };
                        out.lines.push(format!(
                            "{}  {}",
                            tr("Keep-awake lease", "保持唤醒租约"),
                            result.state
                        ));
                    }
                    Prepared::Batch(file) => {
                        let report = self.maintenance.execute_batch(
                            &load(&file)?,
                            &digest,
                            true,
                            Some(cancel.as_ref()),
                            |_, _| {},
                        )?;
                        out.lines.extend(report.outcomes.into_iter().map(|item| {
                            format!("{}  {}", item.catalogue_id, item.outcome.label(zh))
                        }));
                    }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod domain_tests;
#[cfg(test)]
mod tests;
