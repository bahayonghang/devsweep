use super::*;
use crate::host_review::Phase;
use devsweep_core::optimize::{MaintenanceActionClass, published_entries};

fn impact(locale: copy::Locale, id: &str) -> &'static str {
    let pick = |en, zh| copy::pick(locale, en, zh);
    match id {
        "dns.flush" => pick(
            "Clears cached DNS answers. The next lookup may be slower.",
            "清空 DNS 缓存，下次查询可能较慢。",
        ),
        "maintenance.clock_probe" => pick(
            "Sends three requests to time.windows.com without setting the clock.",
            "向 time.windows.com 请求三次采样，不更改时钟。",
        ),
        "maintenance.clock_sync" => pick(
            "Administrator · Clock changes can affect time-sensitive apps.",
            "需要管理员权限。校时可能影响依赖系统时间的应用。",
        ),
        "maintenance.retrim" => pick(
            "Administrator · Retrims eligible SSDs. This cannot be undone.",
            "需要管理员权限。重新修剪符合条件的 SSD，无法撤销。",
        ),
        "maintenance.image_scan" => pick(
            "Administrator · Scans the Windows image without repairing it.",
            "需要管理员权限。扫描 Windows 映像，不执行修复。",
        ),
        "maintenance.image_repair" => pick(
            "Administrator · Repairs a verified repairable Windows image. No rollback.",
            "需要管理员权限。修复已证实可修复的 Windows 映像，无法回退。",
        ),
        "maintenance.dead_startup" => pick(
            "Administrator · Backs up and removes startup entries with missing targets. No automatic undo.",
            "需要管理员权限。备份并移除目标已丢失的启动项，不会自动恢复。",
        ),
        _ => pick(
            "Only opens Windows Settings. You decide what to change there.",
            "仅打开 Windows 设置，是否更改由你决定。",
        ),
    }
}

fn confirm_label(locale: copy::Locale, id: Option<&str>) -> &'static str {
    let pick = |en, zh| copy::pick(locale, en, zh);
    match id {
        Some("dns.flush") => pick("Flush DNS cache", "刷新 DNS 缓存"),
        Some("maintenance.clock_probe") => pick("Check clock offset", "检查时钟偏差"),
        Some("maintenance.clock_sync") => pick("Resync clock", "重新同步时钟"),
        Some("maintenance.retrim") => pick("Retrim SSDs", "重新修剪 SSD"),
        Some("maintenance.image_scan") => pick("Scan Windows image", "扫描 Windows 映像"),
        Some("maintenance.image_repair") => pick("Repair Windows image", "修复 Windows 映像"),
        Some("maintenance.dead_startup") => pick("Remove broken entries", "移除失效启动项"),
        Some("settings.search") => pick("Open search settings", "打开搜索设置"),
        Some("settings.storage_recommendations") => pick("Open storage settings", "打开存储设置"),
        Some("settings.energy_recommendations") => pick("Open energy settings", "打开节能设置"),
        _ => pick("Run reviewed maintenance", "执行已审阅的维护任务"),
    }
}

impl ShellView {
    fn toggle_update_observation(&mut self, cx: &mut Context<Self>) {
        if let Some(read) = self.session.toggle_update_observation() {
            let task = cx.background_spawn(async move { read() });
            cx.spawn(async move |this, cx| {
                let report = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.session.finish_update_observation(report);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn optimize_page(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let zh = locale == copy::Locale::ZhCn;
        let pick = |en, zh_text| copy::pick(locale, en, zh_text);
        let batch = self.session.batch();
        if batch.showing_review() {
            return self.maintenance_review(t, cx);
        }
        let count = batch.selected.len();
        let catalogue = copy::optimize_catalogue_status(
            locale,
            published_entries().len(),
            published_entries()
                .iter()
                .filter(|e| e.action_class == MaintenanceActionClass::Execute)
                .count(),
        );
        let status = format!(
            "{catalogue} · {}",
            pick("Disk health is read-only", "磁盘健康为只读检查")
        );
        let button = ui::button(
            t,
            "optimize-batch-review",
            pick("Review plan", "审阅计划"),
            if count == 0 {
                ButtonKind::Disabled
            } else {
                ButtonKind::Primary
            },
        )
        .accessibility_id("optimize-batch-review")
        .when(count != 0, |button| {
            button
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session.review_batch();
                    cx.notify();
                }))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, |this, cx| {
                        this.session.review_batch();
                        cx.notify();
                    }),
                )
        });
        let total = if zh {
            format!("已选 {count} 项")
        } else {
            format!("{count} selected")
        };
        let bar = page_bar(
            t,
            Some(status),
            Some(total),
            vec![button.into_any_element()],
        );
        let mut body = div().flex().flex_col().gap(ui::SPACE_2);
        let update_label = if self.session.reading_updates {
            pick("Reading local update data…", "正在读取本机更新数据…")
        } else if self.session.update_observation.is_some() {
            pick("Hide Windows update status", "收起 Windows 更新状态")
        } else {
            pick(
                "Check local Windows update status",
                "查看本机 Windows 更新状态",
            )
        };
        let mut updates = ui::card(t).gap(ui::SPACE_1).child(
            ui::button(
                t,
                "optimize-windows-updates",
                update_label,
                ButtonKind::Ghost,
            )
            .accessibility_id("optimize-windows-updates")
            .on_click(cx.listener(|this, _, _, cx| this.toggle_update_observation(cx)))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, |this, cx| this.toggle_update_observation(cx)),
            ),
        );
        if let Some(report) = &self.session.update_observation {
            let (pending, reboot) = copy::windows_update_values(locale, report);
            updates = updates
                .child(ui::two_line(
                    t,
                    pick("Pending updates in local cache", "本机缓存的待安装更新"),
                    pending,
                ))
                .child(ui::two_line(t, pick("Reboot required", "需要重启"), reboot));
        }
        body = body.child(updates);
        if batch.fixture {
            body = body.child(
                ui::muted(t, pick("Isolated maintenance fixture", "隔离维护夹具"))
                    .id("optimize-isolated-fixture")
                    .role(gpui::Role::Status)
                    .accessibility_id("optimize-isolated-fixture"),
            );
        }
        let mut rows = ui::card(t).gap(ui::SPACE_1).child(ui::card_header(
            t,
            pick("Maintenance operations", "维护项目"),
        ));
        let shell = self.session.shell();
        let visible = shell.visible_row_ids(Mode::Optimize);
        for entry in published_entries().iter().filter(|e| {
            e.action_class == MaintenanceActionClass::Execute && visible.iter().any(|id| id == e.id)
        }) {
            let id = entry.id;
            let checked = batch.selected.iter().any(|s| s == id);
            let key = SharedString::from(format!("optimize-check-{id}"));
            let title = copy::optimize_task_title(locale, id);
            let detail = format!(
                "{} · {}",
                copy::optimize_class_label(locale, "execute"),
                impact(locale, id)
            );
            let item = ui::list_row(
                t,
                ElementId::Name(key.clone()),
                checked,
                shell.focused_row(Mode::Optimize) == Some(id),
            )
            .accessibility_id(key)
            .role(gpui::Role::CheckBox)
            .aria_label(SharedString::from(format!("{title} · {detail}")))
            .aria_toggled(if checked {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.session.focus_visible_row(id) {
                    this.session.toggle_batch_item(id);
                    cx.notify();
                }
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    if this.session.focus_visible_row(id) {
                        this.session.toggle_batch_item(id);
                        cx.notify();
                    }
                }),
            )
            .child(ui::checkbox(t, checked, true))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .child(ui::muted(t, detail).text_size(ui::TYPE_META)),
            );
            rows = rows.child(self.paged_row(item, id, false, cx));
        }
        body = body.child(rows);
        let mut guides = ui::card(t).gap(ui::SPACE_1).child(
            ui::button(
                t,
                "optimize-guidance",
                if batch.guidance_open {
                    pick("Hide guidance and settings", "收起指引与系统设置")
                } else {
                    pick("Guidance and system settings", "指引与系统设置")
                },
                ButtonKind::Ghost,
            )
            .accessibility_id("optimize-guidance")
            .on_click(cx.listener(|this, _, _, cx| {
                this.session.toggle_batch_guidance();
                cx.notify();
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, |this, cx| {
                    this.session.toggle_batch_guidance();
                    cx.notify();
                }),
            ),
        );
        if batch.guidance_open {
            for entry in published_entries().iter().filter(|e| {
                visible.iter().any(|id| id == e.id)
                    && matches!(
                        e.action_class,
                        MaintenanceActionClass::Guidance | MaintenanceActionClass::SettingsHandoff
                    )
            }) {
                let id = entry.id;
                let key = SharedString::from(format!("optimize-guide-{id}"));
                let detail = if let Some(floor) = entry.build_floor {
                    format!(
                        "{} · Windows {floor}+",
                        copy::optimize_class_label(locale, "settings_handoff")
                    )
                } else {
                    copy::optimize_class_label(locale, "guidance").into()
                };
                let title = copy::optimize_task_title(locale, id);
                let guide = div()
                    .id(ElementId::Name(key.clone()))
                    .px(ui::SPACE_2)
                    .py(ui::SPACE_1)
                    .rounded(ui::RADIUS_ITEM)
                    .border_1()
                    .border_color(ui::NO_EDGE)
                    .cursor_pointer()
                    .keyboard_focus(t)
                    .hover(|row| row.bg(t.well.color()))
                    .active(|row| row.bg(t.control_fill.color()))
                    .role(gpui::Role::Button)
                    .accessibility_id(key)
                    .aria_label(SharedString::from(format!("{title} · {detail}")))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(title)
                            .child(ui::muted(t, detail).text_size(ui::TYPE_META)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session
                            .activate_mode_row(Mode::Optimize, id.to_string());
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.session
                                .activate_mode_row(Mode::Optimize, id.to_string());
                            cx.notify();
                        }),
                    );
                guides = guides.child(self.paged_row(guide, id, false, cx));
            }
            guides = guides.children(self.workbench_review_card(t));
        }
        body = body.child(guides);
        body = body.child(self.pager(t, "optimize-page-up", "optimize-page-down", cx));
        scrollable_frame(bar, body.into_any_element(), None, Some(&self.paging.page))
    }

    fn maintenance_review(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let pick = |en, zh| copy::pick(locale, en, zh);
        let batch = self.session.batch();
        let generation = self.session.batch_generation();
        let evidence = batch.evidence(locale);
        let count = evidence.rows.len();
        let phase = if batch.previewing() {
            Phase::Preparing
        } else if batch.reviewed() {
            Phase::Ready
        } else if batch.running() {
            Phase::Running
        } else {
            Phase::Finished
        };
        let stopping = batch.cancel_requested();
        let heading = match phase {
            Phase::Preparing => pick("Checking prerequisites", "正在核对前置条件").into(),
            Phase::Ready if batch.settings() => {
                pick("Review Settings handoff", "审阅设置跳转").into()
            }
            Phase::Ready => pick("Review maintenance plan", "审阅维护计划").into(),
            Phase::Running if stopping => pick(
                "Cancellation requested. Waiting for the current item.",
                "已请求取消，正在等待当前项目结束。",
            )
            .into(),
            Phase::Running if batch.settings() => {
                pick("Opening Windows Settings", "正在打开 Windows 设置").into()
            }
            Phase::Running => match evidence.current {
                Some(i) => format!(
                    "{} {}/{} · {}",
                    pick("Running", "正在执行"),
                    i + 1,
                    count,
                    copy::optimize_task_title(locale, evidence.rows[i].id)
                ),
                None => pick("Checking the live plan", "正在核对实时计划").into(),
            },
            _ if batch.error.is_some() => pick("Maintenance interrupted", "维护中断").into(),
            _ if batch.settings() => evidence.rows[0].status.clone(),
            _ => format!(
                "{} · {} / {}",
                pick("Successful maintenance tasks", "成功维护项数"),
                evidence.completed,
                count
            ),
        };
        let ready = phase == Phase::Ready;
        let result = phase == Phase::Finished;
        let group = if result {
            "optimize-batch-results"
        } else {
            "optimize-batch-preview"
        };
        let mut details = div()
            .id(group)
            .role(gpui::Role::Group)
            .accessibility_id(group)
            .aria_label(SharedString::from(heading.clone()))
            .flex()
            .flex_col()
            .w_full()
            .gap(ui::SPACE_2)
            .p(ui::SPACE_1);
        if let Some(error) = batch.error {
            details = details.child(ui::banner(t, Tone::Warning, error.label(locale)));
        }
        if result && evidence.completed > 0 {
            details = details.child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui::SPACE_1)
                    .child(ui::icon("check-circle", t.tone(Tone::Accent)))
                    .child(pick(
                        "Only successful tasks are counted.",
                        "只统计成功执行的维护任务。",
                    )),
            );
        }
        if !batch.settings() && !result {
            details = details.child(ui::muted(t, pick("Tasks run in the order shown. Stopping between items does not undo any task already started.",
            "按下列顺序执行。取消只在项间生效，不会撤销已开始的任务。")));
        }
        for (index, row) in evidence.rows.iter().enumerate() {
            let title = copy::optimize_task_title(locale, row.id);
            let state = format!("{}. {title} · {}", index + 1, row.status);
            let prefix = if result {
                "optimize-result"
            } else {
                "optimize-preview"
            };
            let key = SharedString::from(format!("{prefix}-{}", row.id));
            let mut item = ui::card(t)
                .id(ElementId::Name(key.clone()))
                .role(gpui::Role::ListItem)
                .accessibility_id(key)
                .aria_label(SharedString::from(state.clone()))
                .gap(ui::SPACE_1)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(state))
                .child(ui::muted(
                    t,
                    format!(
                        "{}: {}",
                        pick("Windows catalogue", "Windows 维护目录"),
                        row.id
                    ),
                ));
            if !result {
                item = item.child(format!(
                    "{}: {}",
                    pick("Impact", "影响"),
                    impact(locale, row.id)
                ));
            }
            if let Some(id) = &row.audit {
                item = item.child(ui::muted(
                    t,
                    format!("{}: {id}", pick("Audit ID", "审计标识")),
                ));
            }
            details = details.child(item);
        }
        if let Some(digest) = batch
            .single_preview()
            .map(|p| &p.digest)
            .or_else(|| batch.ordered_preview().map(|p| &p.digest))
        {
            details = details.child(
                ui::muted(t, format!("{}: {digest}", pick("Live digest", "实时摘要")))
                    .id("optimize-preview-digest")
                    .accessibility_id("optimize-preview-digest")
                    .role(gpui::Role::Label)
                    .aria_label(SharedString::from(digest.clone())),
            );
        }
        if let Some(id) = evidence.batch_id {
            details = details.child(
                ui::muted(t, format!("{}: {id}", pick("Batch ID", "批次标识")))
                    .id("optimize-result-history-id")
                    .accessibility_id("optimize-result-history-id")
                    .role(gpui::Role::Label)
                    .aria_label(SharedString::from(id)),
            );
        }
        let mut actions = ui::overlay(t)
            .flex_row()
            .flex_wrap()
            .flex_shrink_0()
            .justify_end()
            .gap(ui::SPACE_1)
            .p(ui::SPACE_1);
        if batch.running() {
            if count > 1 && !stopping {
                actions = actions.child(
                    ui::button(
                        t,
                        "optimize-batch-cancel",
                        pick("Stop after current item", "当前项结束后停止"),
                        ButtonKind::Secondary,
                    )
                    .accessibility_id("optimize-batch-cancel")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.cancel_batch(generation);
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.session.cancel_batch(generation);
                            cx.notify();
                        }),
                    ),
                );
            } else {
                actions = actions.child(ui::muted(
                    t,
                    pick("Waiting for the actual result", "等待实际结果"),
                ));
            }
        } else {
            let back = move |this: &mut Self, cx: &mut Context<Self>| {
                this.session.dismiss_maintenance(generation);
                this.paging.request_focus = true;
                cx.notify();
            };
            actions = actions.child(
                ui::button(
                    t,
                    "optimize-back",
                    pick("Back to list", "返回列表"),
                    ButtonKind::Secondary,
                )
                .accessibility_id("optimize-back")
                .on_click(cx.listener(move |this, _, _, cx| back(this, cx)))
                .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, back)),
            );
            if ready {
                actions = actions.child(self.confirmation_button(
                    t,
                    "optimize-batch-confirm",
                    confirm_label(locale, (count == 1).then(|| evidence.rows[0].id)),
                    ButtonKind::Primary,
                    cx,
                ));
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(ui::SPACE_2)
            .child(page_bar(t, Some(heading), None, Vec::new()))
            .child(
                self.review_reader(t, generation, phase, cx)
                    .flex_1()
                    .min_h_0()
                    .child(details),
            )
            .child(actions)
            .into_any_element()
    }
}
