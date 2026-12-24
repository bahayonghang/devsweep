//! Independent, read-only observations. A broken store must not hide the
//! remaining domains or turn a session receipt into durable evidence.
use super::*;
use crate::copy::{self, pick};
use devsweep_core::history::{
    HistoryDomain, HistoryListOptions, HistoryListV1, HistoryStoreState, HistoryStoreStatusV1,
    HistoryTotalsV1, history_totals, list_history,
};

const RECENT: u32 = 20;

pub struct Evidence {
    list: HistoryListV1,
    totals: Option<HistoryTotalsV1>,
}

impl Evidence {
    pub(super) fn read(cancel: &FlagCancelObserver) -> Result<Self, Fault> {
        #[cfg(test)]
        delay_support_io();
        let mut list = HistoryListV1 {
            operations: Vec::new(),
            stores: Vec::new(),
        };
        for domain in [
            HistoryDomain::Clean,
            HistoryDomain::Software,
            HistoryDomain::Optimize,
            HistoryDomain::Status,
        ] {
            if cancel.is_cancel_requested() {
                return Err(Fault::Canceled);
            }
            match list_history(HistoryListOptions {
                domain: Some(domain),
                limit: RECENT,
            }) {
                Ok(part) => {
                    list.operations.extend(part.operations);
                    list.stores.extend(part.stores);
                }
                Err(error) => list.stores.push(HistoryStoreStatusV1 {
                    domain,
                    state: HistoryStoreState::Unavailable,
                    reason_code: Some(error.code().into()),
                }),
            }
        }
        list.operations.sort_by(|a, b| {
            b.last_timestamp_unix_ms
                .cmp(&a.last_timestamp_unix_ms)
                .then_with(|| a.operation_id.cmp(&b.operation_id))
        });
        list.operations.truncate(RECENT as usize);
        if cancel.is_cancel_requested() {
            return Err(Fault::Canceled);
        }
        Ok(Self {
            list,
            totals: history_totals().ok(),
        })
    }

    fn status(&self) -> HistoryStoreView {
        let failed = |s: &HistoryStoreStatusV1| {
            matches!(
                s.state,
                HistoryStoreState::Unavailable | HistoryStoreState::Unsupported
            )
        };
        if self.list.operations.is_empty() && self.list.stores.iter().any(failed) {
            return HistoryStoreView::Unavailable;
        }
        if self
            .list
            .stores
            .iter()
            .any(|s| failed(s) || s.reason_code.is_some())
            || self.totals.is_some_and(|totals| totals.partial())
        {
            return HistoryStoreView::Partial;
        }
        if self.list.operations.is_empty() {
            HistoryStoreView::Empty
        } else {
            HistoryStoreView::Ready
        }
    }

    fn rows(&self, locale: Locale, rows: &mut Vec<String>) {
        for store in &self.list.stores {
            let detail = match store.state {
                HistoryStoreState::Unavailable => pick(locale, "Read failed", "读取失败"),
                HistoryStoreState::Unsupported => {
                    pick(locale, "Unsupported records", "不支持的记录")
                }
                HistoryStoreState::Empty => pick(locale, "No records", "无记录"),
                HistoryStoreState::Available if store.reason_code.is_some() => {
                    pick(locale, "Partial read", "仅读到部分记录")
                }
                HistoryStoreState::Available => continue,
            };
            rows.push(format!(
                "{} · {detail} {}",
                store.domain.as_str(),
                store.reason_code.as_deref().unwrap_or_default()
            ));
        }
        if let Some(totals) = self.totals {
            let bound = |partial| {
                if partial {
                    pick(locale, "At least ", "至少 ")
                } else {
                    ""
                }
            };
            let total = pick(locale, "Cumulative", "累计");
            let readable = |domain| {
                self.list.stores.iter().any(|s| {
                    s.domain == domain
                        && matches!(
                            s.state,
                            HistoryStoreState::Available | HistoryStoreState::Empty
                        )
                })
            };
            if readable(HistoryDomain::Clean) {
                rows.push(format!(
                    "{total} · {}: {}{} · {}: {}",
                    pick(locale, "Clean moved estimates", "清理移入回收站的估算量"),
                    bound(totals.clean.lower_bound),
                    copy::clean_bytes_label(totals.clean.known_bytes),
                    pick(locale, "Unknown sizes", "大小未知项"),
                    totals.clean.unknown_records
                ));
            }
            for (domain, label, count) in [
                (
                    HistoryDomain::Software,
                    pick(locale, "Software removals", "软件卸载"),
                    totals.software,
                ),
                (
                    HistoryDomain::Optimize,
                    pick(locale, "Maintenance completed", "维护完成"),
                    totals.optimize,
                ),
            ] {
                if !readable(domain) {
                    continue;
                }
                rows.push(format!(
                    "{total} · {label}: {}{}",
                    bound(count.lower_bound),
                    count.succeeded
                ));
            }
        } else {
            rows.push(pick(locale, "Cumulative totals unavailable", "无法获取累计值").into());
        }
        if !self.list.operations.is_empty() {
            rows.push(
                pick(
                    locale,
                    "Recent audit · up to 20 summaries, not a complete item list",
                    "近期审计 · 最多 20 条摘要，并非完整逐项清单",
                )
                .into(),
            );
        }
        for op in &self.list.operations {
            let code = match op.outcome_code.as_str() {
                _ if op.unsupported => "unsupported",
                "dispatch_started" | "started" | "requested" | "pending" | "" => "unknown",
                _ if op.unknown => "unknown",
                _ if op.partial => "partial",
                // Clean summaries de-duplicate transitions across targets.
                // A recorded success can coexist with an unterminated start.
                _ if op.domain == HistoryDomain::Clean
                    && op.stable_codes.iter().any(|s| s == "started") =>
                {
                    pick(locale, "target evidence only", "仅有逐项证据")
                }
                code => code,
            };
            let mut row = copy::history_operation_line(op.domain.as_str(), &op.operation_id, code);
            if !op.stable_codes.is_empty() {
                row.push_str(pick(locale, " · recorded: ", " · 已记录："));
                row.push_str(&op.stable_codes.join(", "));
            }
            rows.push(row);
        }
    }
}

impl ShellState {
    pub(crate) fn history_rows(&self) -> Vec<String> {
        let prefix = pick(self.locale, "This session", "本次会话");
        let mut rows = self
            .history()
            .iter()
            .rev()
            .flatten()
            .map(|line| format!("{prefix}: {line}"))
            .collect::<Vec<_>>();
        let message = match self.history_store {
            HistoryStoreView::NotLoaded => None,
            HistoryStoreView::Loading => Some(pick(
                self.locale,
                "Reading audit records…",
                "正在读取审计记录…",
            )),
            HistoryStoreView::Unavailable => Some(copy::history_unavailable(self.locale)),
            HistoryStoreView::Empty => Some(copy::history_empty(self.locale)),
            HistoryStoreView::Partial => Some(pick(
                self.locale,
                "Partial evidence. Check the affected stores and refresh.",
                "证据不完整，请检查相关存储后刷新。",
            )),
            HistoryStoreView::Ready => None,
        };
        rows.extend(message.map(str::to_owned));
        if let Some(error) = self.history_error {
            rows.push(error.message(self.locale).into());
        }
        if let Some(evidence) = &self.audit {
            evidence.rows(self.locale, &mut rows);
        }
        let query = self.support_queries[Surface::History.support_index().unwrap()].trim();
        if !query.is_empty() {
            let query = query.to_lowercase();
            let error = self.history_error.map(|fault| fault.message(self.locale));
            rows.retain(|row| {
                message == Some(row.as_str())
                    || error == Some(row.as_str())
                    || row.to_lowercase().contains(&query)
            });
        }
        rows
    }
}

impl Session {
    pub fn refresh_history_from_store(&mut self) {
        let generation = self.next_generation();
        self.history_job = Some(generation);
        self.shell.history_store = HistoryStoreView::Loading;
        self.shell.history_error = None;
        self.jobs.push(BackgroundJob::History { generation });
    }

    pub(super) fn finish_history(
        &mut self,
        generation: u64,
        result: Result<Evidence, Fault>,
    ) -> bool {
        if self.history_job != Some(generation) {
            return false;
        }
        self.history_job = None;
        match result {
            Ok(evidence) => {
                self.shell.history_store = evidence.status();
                self.shell.audit = Some(evidence);
            }
            Err(error) => {
                self.shell.history_store = HistoryStoreView::Unavailable;
                self.shell.history_error = Some(error);
                self.shell.audit = None;
            }
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn apply_history_list(&mut self, listed: Option<HistoryListV1>) {
        self.shell.audit = listed.map(|list| Evidence { list, totals: None });
        self.shell.history_store = self
            .shell
            .audit
            .as_ref()
            .map_or(HistoryStoreView::Unavailable, Evidence::status);
    }
}
