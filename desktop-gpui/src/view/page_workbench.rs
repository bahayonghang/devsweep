//! Software and Optimize workbenches. Rows plan and preview through the same
//! Enter activation as the keyboard path; only the review bar confirms.

use super::*;
use crate::software_review::{SoftwareFilter, SoftwareSize, SoftwareSort};
use crate::workbench::SoftwareSegment;

impl ShellView {
    pub(super) fn software_page(
        &mut self,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let segment = self.session.software_review().segment();
        let loading = self.session.software_review().loading() || self.session.host_action_busy();
        let refresh = ui::icon_button(
            t,
            "software-refresh",
            "refresh",
            copy::pick(locale, "Refresh", "刷新"),
            if loading {
                ButtonKind::Disabled
            } else {
                ButtonKind::Secondary
            },
        )
        .accessibility_id("software-refresh")
        .on_click(cx.listener(|this, _, _, cx| {
            this.session.software_refresh();
            cx.notify();
        }))
        .on_a11y_action(
            gpui::AccessibleAction::Click,
            on_view_a11y(cx, |this, cx| {
                this.session.software_refresh();
                cx.notify();
            }),
        );
        let tabs = [
            (
                SoftwareSegment::Uninstall,
                "uninstall",
                copy::pick(locale, "Uninstall", "卸载"),
            ),
            (
                SoftwareSegment::Updates,
                "updates",
                copy::pick(locale, "Updates", "更新"),
            ),
            (
                SoftwareSegment::Startup,
                "startup",
                copy::pick(locale, "Startup", "启动项"),
            ),
        ]
        .map(|(value, id, label)| {
            let id = SharedString::from(format!("software-segment-{id}"));
            ui::segment(
                t,
                ElementId::Name(id.clone()),
                label,
                segment == Some(value),
            )
            .accessibility_id(id)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.session.software_open_segment(value);
                cx.notify();
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    this.session.software_open_segment(value);
                    cx.notify();
                }),
            )
        });
        let review = self.session.software_review();
        let status = if loading || (review.item_count() == 0 && !review.lines().is_empty()) {
            Some(
                review
                    .lines()
                    .iter()
                    .map(|line| copy::software_review_line(locale, line))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        } else if review.item_count() > 0 {
            Some(match locale {
                copy::Locale::En => {
                    format!(
                        "{} of {}",
                        self.session.shell().window_row_count(Mode::Software),
                        review.item_count()
                    )
                }
                copy::Locale::ZhCn => {
                    format!(
                        "{} / {} 项",
                        self.session.shell().window_row_count(Mode::Software),
                        review.item_count()
                    )
                }
            })
        } else {
            Some(copy::software_empty_status(locale).to_string())
        };
        let bar = page_bar(t, status, None, vec![ui::any(refresh)]);
        let mut page = div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_3)
            .children(self.shared_banners(t))
            .when(self.session.software_icons_unavailable(), |page| {
                let text = copy::pick(
                    locale,
                    "Icons unavailable. The list is ready. Refresh to retry icons.",
                    "图标不可用，仍可查看列表。刷新可重新加载图标。",
                );
                page.child(
                    ui::muted(t, text)
                        .id("software-icons-status")
                        .role(gpui::Role::Status)
                        .aria_label(text),
                )
            })
            .child(
                div().flex().child(
                    ui::segmented(t)
                        .id("software-segments")
                        .role(gpui::Role::TabList)
                        .aria_label(copy::pick(locale, "Software tasks", "软件任务"))
                        .children(tabs),
                ),
            );
        if let Some(notice) = self.session.workbench_notice() {
            page = page.child(ui::banner(
                t,
                Tone::Warning,
                workbench_notice_line(locale, notice),
            ));
        }
        let row_height =
            (window.viewport_size().height - window.rem_size() * 23.0).max(window.rem_size() * 8.0);
        scrollable_frame(
            bar,
            page.child(self.software_review_card(t, row_height, cx))
                .into_any_element(),
            self.host_review_bar(t, cx),
            Some(&self.paging.page),
        )
    }

    fn software_review_card(
        &self,
        t: &Theme,
        row_height: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let review = self.session.software_review();
        let updates = review.segment() == Some(SoftwareSegment::Updates);
        let selected = review.selected_updates();
        let selectable_batch = updates && !selected.is_empty() && !self.session.host_action_busy();
        let sort_label = match review.sort() {
            SoftwareSort::Name => copy::pick(locale, "Sort: name", "排序：名称"),
            SoftwareSort::Source => copy::pick(locale, "Sort: source", "排序：来源"),
            SoftwareSort::Version => copy::pick(locale, "Sort: version", "排序：版本"),
            SoftwareSort::Size => copy::pick(locale, "Sort: size", "排序：大小"),
            SoftwareSort::InstalledOn => {
                copy::pick(locale, "Sort: installed / serviced", "排序：安装/维护日期")
            }
        };
        let count_label = match locale {
            copy::Locale::En => format!(
                "{} of {}",
                self.session.shell().window_row_count(Mode::Software),
                review.item_count()
            ),
            copy::Locale::ZhCn => {
                format!(
                    "{} / {} 项",
                    self.session.shell().window_row_count(Mode::Software),
                    review.item_count()
                )
            }
        };
        let filter_label = match review.filter() {
            SoftwareFilter::All => copy::pick(locale, "All", "全部"),
            SoftwareFilter::Selectable => copy::pick(locale, "Eligible for review", "可审阅"),
            SoftwareFilter::Protected => copy::pick(locale, "Protected", "受保护"),
            SoftwareFilter::PermissionDenied => copy::pick(locale, "Needs admin", "需要管理员"),
        };
        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(ui::SPACE_1)
            .when(updates, |bar| {
                bar.child(
                    ui::button(
                        t,
                        "software-review-selected-updates",
                        format!(
                            "{} ({})",
                            copy::pick(locale, "Review selected", "审阅所选更新"),
                            selected.len()
                        ),
                        if selectable_batch {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Disabled
                        },
                    )
                    .accessibility_id("software-review-selected-updates")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if selectable_batch {
                            this.session.preview_selected_updates();
                        }
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            if selectable_batch {
                                this.session.preview_selected_updates();
                            }
                            cx.notify();
                        }),
                    ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(ui::SPACE_1)
                    .w(ui::SPACE_6 * 5.0)
                    .max_w_full()
                    .child(ui::icon("search", t.muted))
                    .child(div().flex_1().min_w_0().child(self.search.clone())),
            )
            .child(div().flex_1())
            .when(review.item_count() > 0, |bar| {
                bar.child(ui::badge(t, count_label, Tone::Neutral))
            })
            .child(
                ui::icon_button(t, "software-sort", "sort", sort_label, ButtonKind::Ghost)
                    .accessibility_id("software-sort")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.session.software_review().segment()
                            == Some(SoftwareSegment::Uninstall)
                        {
                            this.software_sort_open = !this.software_sort_open;
                        } else {
                            this.session.software_cycle_sort();
                        }
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| {
                            if this.session.software_review().segment()
                                == Some(SoftwareSegment::Uninstall)
                            {
                                this.software_sort_open = !this.software_sort_open;
                            } else {
                                this.session.software_cycle_sort();
                            }
                            cx.notify();
                        }),
                    ),
            )
            .when(
                review.segment() == Some(SoftwareSegment::Uninstall),
                |bar| {
                    bar.child(
                        ui::button(
                            t,
                            "software-source-filter",
                            review.source_filter().label(locale),
                            ButtonKind::Ghost,
                        )
                        .accessibility_id("software-source-filter")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.software_cycle_source_filter();
                            cx.notify();
                        }))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, |this, cx| {
                                this.session.software_cycle_source_filter();
                                cx.notify();
                            }),
                        ),
                    )
                },
            )
            .child(
                ui::icon_button(
                    t,
                    "software-filter",
                    "rules",
                    filter_label,
                    ButtonKind::Ghost,
                )
                .accessibility_id("software-filter")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session.software_cycle_filter();
                    cx.notify();
                }))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, |this, cx| {
                        this.session.software_cycle_filter();
                        cx.notify();
                    }),
                ),
            );
        let has_items = review.item_count() > 0;
        let summary = review
            .lines()
            .iter()
            .filter(|_| has_items)
            .map(|line| ui::muted(t, copy::software_review_line(locale, line)));
        let cursor = self
            .session
            .shell()
            .selection(Mode::Software)
            .map(str::to_string);
        let pending = review.pending_id();
        let mut rows = div()
            .id("software-rows")
            .track_scroll(&self.paging.rows)
            .role(gpui::Role::List)
            .flex()
            .flex_col();
        let mut any_row = false;
        for id in self.session.shell().visible_row_ids(Mode::Software) {
            let Some(item) = review.item(id) else {
                continue;
            };
            any_row = true;
            let focused = cursor == Some(id.as_str());
            let active = shell.selection(Mode::Software) == Some(id.as_str());
            let text = review.accessible_row(id, locale).unwrap_or_default();
            let needs_admin =
                item.permission.contains("permission") || item.permission.contains("administrator");
            // Each segment states what the row is: an app's uninstall
            // authority, an update's exact versions, or a startup entry's
            // state and who may change it.
            let (status, tone, subtitle) = match review.segment() {
                Some(SoftwareSegment::Updates) => (
                    copy::pick(locale, "Update available", "有可用更新"),
                    Tone::Info,
                    format!(
                        "{} → {} · {}",
                        item.installed_version.as_deref().unwrap_or("?"),
                        item.version,
                        copy::software_source_label(locale, &item.source)
                    ),
                ),
                Some(SoftwareSegment::Startup) => {
                    let (label, tone) = match item.version.as_str() {
                        "enabled" => (copy::pick(locale, "Enabled", "已启用"), Tone::Success),
                        "disabled" => (copy::pick(locale, "Disabled", "已禁用"), Tone::Neutral),
                        _ => (copy::pick(locale, "Unknown", "未知"), Tone::Warning),
                    };
                    let authority = if item.permission.contains("protected") {
                        copy::pick(
                            locale,
                            "protected, DevSweep leaves it",
                            "受保护，DevSweep 不改动",
                        )
                    } else if needs_admin {
                        copy::pick(locale, "needs admin to change", "需要管理员才能更改")
                    } else if item.permission == "allowed" {
                        copy::pick(locale, "change can be previewed", "可预览更改")
                    } else {
                        copy::pick(locale, "review only", "仅可审阅")
                    };
                    let location = copy::startup_location_label(locale, &item.source);
                    (label, tone, format!("{location} · {authority}"))
                }
                _ => {
                    let (label, tone) = if item.permission.contains("protected") {
                        (copy::pick(locale, "Protected", "受保护"), Tone::Neutral)
                    } else if needs_admin {
                        (
                            copy::pick(locale, "Needs admin", "需要管理员"),
                            Tone::Warning,
                        )
                    } else if item.selectable {
                        (
                            copy::pick(locale, "Eligible for review", "可审阅"),
                            Tone::Success,
                        )
                    } else {
                        (copy::pick(locale, "Review only", "仅可审阅"), Tone::Neutral)
                    };
                    (
                        label,
                        tone,
                        format!(
                            "{} · {} · {}",
                            copy::software_version_label(locale, &item.version),
                            item.publisher.as_deref().unwrap_or(copy::pick(
                                locale,
                                "Publisher unknown",
                                "发布者未知"
                            )),
                            copy::software_source_label(locale, &item.source)
                        ),
                    )
                }
            };
            let element_id = SharedString::from(format!("software-row-{id}"));
            let select_id = id.clone();
            let select_access_id = id.clone();
            let review_id = id.clone();
            let review_access_id = id.clone();
            let related_id = id.clone();
            let related_access_id = id.clone();
            let settings_only = review.needs_settings_handoff(id);
            let cli_guidance = review.administrator_cli(id);
            let preview_only = (pending == Some(id.as_str()) && review.host_backed())
                || self.session.host_action_busy()
                || (review.segment() == Some(SoftwareSegment::Startup)
                    && item.permission != "allowed")
                || (review.segment() == Some(SoftwareSegment::Updates) && item.source != "winget");
            let initial = item
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            let avatar = if let Some(image) = self.session.software_icon(id) {
                div()
                    .flex_shrink_0()
                    .size(ui::SPACE_5)
                    .child(img(image).size_full())
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .size(ui::SPACE_5)
                    .rounded(ui::RADIUS_ITEM)
                    .bg(rgb(t.input_wash))
                    .text_color(rgb(t.input))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(initial)
                    .into_any_element()
            };
            let checked = updates && selected.contains(id);
            let enabled_update = updates
                && !self.session.host_action_busy()
                && matches!(review.host_intent(id),Ok(Some(crate::host_review::Intent::Update{row})) if row.source=="winget");
            let item_row = ui::list_row(t, ElementId::Name(element_id.clone()), if updates{checked}else{active},focused)
                    .flex_wrap()
                    .accessibility_id(element_id)
                    .aria_label(SharedString::from(text))
                    .when(updates,|row|row.role(gpui::Role::CheckBox).aria_toggled(if checked{gpui::Toggled::True}else{gpui::Toggled::False})
                        .when(!enabled_update,|row|row.a11y_synthetic_children(|tree|tree.parent_node().set_disabled())))
                    .on_click(cx.listener(move|this,_,_,cx|{
                        if !updates{this.session.select_mode_row(Mode::Software,select_id.clone());}else if enabled_update{this.session.toggle_software_update(&select_id);}cx.notify();
                    }))
                    .on_a11y_action(gpui::AccessibleAction::Click,on_view_a11y(cx,move|this,cx|{
                        if !updates{this.session.select_mode_row(Mode::Software,select_access_id.clone());}else if enabled_update{this.session.toggle_software_update(&select_access_id);}cx.notify();
                    }))
                    .when(updates,|row|row.child(ui::checkbox(t,checked,enabled_update)))
                    .child(avatar)
                    .child(ui::two_line(t, item.name.clone(), subtitle))
                    .when(
                        review.segment() == Some(SoftwareSegment::Uninstall),
                        |row| {
                            row.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .flex_shrink_0()
                                    .text_size(ui::TYPE_META)
                                    .text_color(rgb(t.muted))
                                    .child(item.installed_on.clone().unwrap_or_else(|| {
                                        copy::pick(locale, "Date unknown", "日期未知").to_string()
                                    }))
                                    .child(if item.source == "msix_current_user" {
                                        copy::pick(
                                            locale,
                                            "Installed / updated (UTC)",
                                            "安装/更新（UTC）",
                                        )
                                    } else {
                                        copy::pick(locale, "Installed / serviced", "安装/维护日期")
                                    }),
                            )
                        },
                    )
                    .when_some(item.size, |row, size| {
                        // The qualifier always travels with the number.
                        let (prefix, note) = match size {
                            SoftwareSize::Estimate(_) => {
                                ("~", copy::pick(locale, "reported", "安装程序报告"))
                            }
                            SoftwareSize::Measured(_) => {
                                ("", copy::pick(locale, "measured", "实测"))
                            }
                            SoftwareSize::AtLeast(_) => {
                                ("≥ ", copy::pick(locale, "partial", "部分"))
                            }
                        };
                        row.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_end()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .text_size(ui::TYPE_BODY)
                                        .font_features(ui::tabular_numerals())
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(format!("{prefix}{}", ui::bytes(size.bytes()))),
                                )
                                .child(
                                    div()
                                        .text_size(ui::TYPE_META)
                                        .text_color(rgb(t.muted))
                                        .child(note),
                                ),
                        )
                    })
                    .when(
                        item.size.is_none() && review.segment() == Some(SoftwareSegment::Uninstall),
                        |row| {
                            row.child(ui::muted(t, copy::pick(locale, "Size unknown", "容量未知")))
                        },
                    )
                    .when(updates && item.last!=copy::workbench_not_run(locale),|row|row.child(ui::muted(t,item.last.clone())))
                    .when(!updates || item.last==copy::workbench_not_run(locale),|row|row.child(ui::badge(t,status,tone)))
                    .when(active && !updates, |row| {
                        row.child(
                            div()
                                .w_full()
                                .flex()
                                .justify_end()
                                .gap(ui::SPACE_1)
                                .when(
                                    review.segment() == Some(SoftwareSegment::Uninstall),
                                    |row| {
                                        row.child(
                                            ui::button(
                                                t,
                                                "software-related",
                                                copy::pick(
                                                    locale,
                                                    "Related directories",
                                                    "相关目录",
                                                ),
                                                ButtonKind::Secondary,
                                            )
                                            .accessibility_id("software-related")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.session.software_preview_related(&related_id);
                                                cx.notify();
                                            }))
                                            .on_a11y_action(
                                                gpui::AccessibleAction::Click,
                                                on_view_a11y(cx, move |this, cx| {
                                                    this.session.software_preview_related(
                                                        &related_access_id,
                                                    );
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                    },
                                )
                                .when(settings_only, |row| {
                                    row.child(ui::muted(t, copy::pick(locale, "Registry entry. Manage this app in Windows Settings.", "这是注册表条目，请在 Windows 设置中管理。")))
                                        .child(ui::button(t, "software-installed-apps", copy::pick(locale, "Open Windows Installed apps", "打开 Windows 已安装的应用"), ButtonKind::Secondary)
                                            .accessibility_id("software-installed-apps")
                                            .on_click(cx.listener(|_, _, _, cx| cx.open_url(crate::software_review::INSTALLED_APPS_URI)))
                                            .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, |_, cx| cx.open_url(crate::software_review::INSTALLED_APPS_URI))))
                                })
                                .when_some(cli_guidance, |row, command| {
                                    let accessible_command = command.clone();
                                    row.child(ui::muted(t, copy::pick(locale, "Administrator access required. The CLI applies the same checks.", "需要管理员权限。CLI 会进行相同的资格检查。")))
                                        .child(ui::button(t, "software-copy-cli", copy::pick(locale, "Copy equivalent CLI command", "复制等价 CLI 命令"), ButtonKind::Secondary)
                                            .accessibility_id("software-copy-cli")
                                            .on_click(cx.listener(move |_, _, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.clone()))))
                                            .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, move |_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(accessible_command.clone())))))
                                })
                                .when(!settings_only, |row| row.child(
                                    ui::button(
                                        t,
                                        "software-row-review",
                                        if preview_only {
                                            copy::pick(locale, "Preview only", "仅预览")
                                        } else {
                                            copy::pick(locale, "Review", "审阅")
                                        },
                                        if preview_only {
                                            ButtonKind::Disabled
                                        } else {
                                            ButtonKind::Secondary
                                        },
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !preview_only {
                                            this.session.activate_mode_row(
                                                Mode::Software,
                                                review_id.clone(),
                                            );
                                        }
                                        cx.notify();
                                    }))
                                    .on_a11y_action(
                                        gpui::AccessibleAction::Click,
                                        on_view_a11y(cx, move |this, cx| {
                                            if !preview_only {
                                                this.session.activate_mode_row(
                                                    Mode::Software,
                                                    review_access_id.clone(),
                                                );
                                            }
                                            cx.notify();
                                        }),
                                    ),
                                )),
                        )
                    });
            rows = rows.child(self.paged_row(item_row, id, true, cx));
        }
        if review.loading() {
            // The page bar already says what is being read.
            rows = rows.child(div().py(ui::SPACE_4).child(ui::progress_track(t)));
        } else if !any_row && review.item_count() > 0 {
            rows = rows.child(ui::empty_state(
                t,
                "search",
                copy::pick(locale, "No matching items", "没有匹配项目"),
                copy::pick(
                    locale,
                    "Change the search or filter to see more items.",
                    "调整搜索或筛选条件以显示更多项目。",
                ),
            ));
        } else if !any_row && !review.lines().is_empty() {
            let lines = review
                .lines()
                .iter()
                .map(|line| copy::software_review_line(locale, line))
                .collect::<Vec<_>>();
            rows = rows.child(ui::empty_state(
                t,
                "software",
                lines[0].clone(),
                lines[1..].join(" "),
            ));
        } else if !any_row {
            let (title, body) = match review.segment() {
                Some(SoftwareSegment::Updates) => (
                    copy::software_updates_title(locale),
                    copy::software_updates_not_checked(locale),
                ),
                Some(SoftwareSegment::Startup) => (
                    copy::software_startup_title(locale),
                    copy::software_startup_empty(locale),
                ),
                _ => (
                    copy::software_empty_title(locale),
                    copy::software_empty_detail(locale),
                ),
            };
            rows = rows.child(ui::empty_state(t, "software", title, body));
        }
        ui::card(t)
            .gap(ui::SPACE_3)
            .child(toolbar)
            .when(self.software_sort_open && review.segment() == Some(SoftwareSegment::Uninstall), |card| {
                card.child(div().id("software-sort-options").role(gpui::Role::Group)
                    .aria_label(copy::pick(locale, "Sort software", "软件排序"))
                    .flex().flex_wrap().gap(ui::SPACE_1)
                    .children([
                        (SoftwareSort::Name, "name", copy::pick(locale, "Name", "名称")),
                        (SoftwareSort::Size, "size", copy::pick(locale, "Size", "容量")),
                        (SoftwareSort::InstalledOn, "installed", copy::pick(locale, "Installed / serviced", "安装/维护日期")),
                    ].into_iter().map(|(sort, id, label)| {
                        let id = SharedString::from(format!("software-sort-{id}"));
                        ui::button(t, ElementId::Name(id.clone()), label,
                            if review.sort() == sort { ButtonKind::Primary } else { ButtonKind::Secondary })
                            .accessibility_id(id)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.software_set_sort(sort); this.software_sort_open = false; this.paging.request_focus = true; cx.notify();
                            }))
                            .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, move |this, cx| {
                                this.session.software_set_sort(sort); this.software_sort_open = false; this.paging.request_focus = true; cx.notify();
                            }))
                    })))
            })
            .child(ui::muted(t, match review.segment() {
                Some(SoftwareSegment::Updates) => copy::pick(locale, "Select apps in the order to update, then review.", "按更新顺序选择应用，再审阅所选项目。"),
                Some(SoftwareSegment::Startup) => copy::pick(locale, "Review the startup change and confirm to apply it.", "审阅启动项更改并确认后即可应用。"),
                _ => copy::pick(locale, "Eligible current-user MSIX and MSI apps can be uninstalled after review and confirmation.", "符合条件的当前用户 MSIX 和 MSI 应用可在审阅并确认后卸载。"),
            }))
            .child(div().flex().flex_col().children(summary))
            .when_some(self.software_related_panel(t, cx), |card, panel| card.child(panel))
            .child(ui::divider(t))
            .child(rows.max_h(if review.related().is_some() { row_height * 0.55 } else { row_height }).overflow_y_scroll())
            .when(!review.loading(), |card| card.child(self.pager(t, "software-page-up", "software-page-down", cx)))
            .into_any_element()
    }

    fn software_related_panel(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let locale = self.session.locale();
        let related = self.session.software_review().related()?;
        let mut panel = div().id("software-related-preview").role(gpui::Role::Group)
            .aria_label(copy::pick(locale, "Related directories, preview only", "相关目录，仅预览"))
            .flex().flex_col().gap(ui::SPACE_1)
            .child(div().flex().items_center().gap(ui::SPACE_1)
                .child(div().text_size(ui::TYPE_TITLE).font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} · {}", related.name, copy::pick(locale, "Related directories, preview only", "相关目录 · 仅预览"))))
                .child(div().flex_1())
                .child(ui::button(t, "software-related-close", copy::pick(locale, "Close", "关闭"), ButtonKind::Ghost)
                    .accessibility_id("software-related-close")
                    .on_click(cx.listener(|this, _, _, cx| { this.session.software_close_related(); cx.notify(); }))
                    .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, |this, cx| {
                        this.session.software_close_related(); cx.notify();
                    }))))
            .child(ui::muted(t, copy::pick(locale,
                "These directories may still be in use. Review candidates after uninstall; nothing is selected for removal.",
                "这些目录可能仍在使用。卸载后再审阅候选；此处不会选择或移除任何内容。")));
        panel = match &related.result {
            None => panel.child(ui::muted(t, copy::pick(locale, "Reading related directories…", "正在读取相关目录…"))),
            Some(Err(reason)) => panel.child(ui::muted(t, match reason.as_str() {
                "worker_start_failed" => copy::pick(locale, "The directory read could not start. Try again.", "目录读取任务未能启动，请重试。"),
                "worker_interrupted" => copy::pick(locale, "The directory read was interrupted. Try again.", "目录读取中断，请重试。"),
                "worker_timeout" => copy::pick(locale, "The directory read timed out. Try again.", "目录读取超时，请重试。"),
                "protection_unavailable" => copy::pick(locale,
                    "The protection list could not be read. Related directories were not scanned.",
                    "无法读取保护清单，未扫描相关目录。"),
                "unknown_selection" | "invalid_identity" => copy::pick(locale,
                    "The application identity changed. Refresh the inventory before trying again.",
                    "应用身份已变化，请刷新软件清单后重试。"),
                _ => copy::pick(locale,
                    "Related directories are unavailable. No conclusion about absence can be drawn.",
                    "无法读取相关目录，不能据此认定没有候选目录。"),
            })),
            Some(Ok(preview)) => {
                let candidates = preview.apps.iter().flat_map(|app| &app.candidates).collect::<Vec<_>>();
                let read_only: Vec<_> = preview.apps.iter().flat_map(|app| &app.read_only).collect();
                if candidates.is_empty() && read_only.is_empty() {
                    panel.child(ui::muted(t, copy::pick(locale,
                        "No candidates found in the locations checked. Other directories may exist.",
                        "已检查的位置中未发现候选；其他位置仍可能存在相关目录。")))
                } else {
                    let lines = candidates.into_iter().map(|candidate| {
                        let size = crate::software_review::SoftwareSize::from_evidence(&candidate.size);
                        let size = match size {
                            Some(SoftwareSize::Estimate(value)) => format!("~{}", ui::bytes(value)),
                            Some(SoftwareSize::Measured(value)) => ui::bytes(value),
                            Some(SoftwareSize::AtLeast(value)) => format!("{} {}", copy::pick(locale, "at least", "至少"), ui::bytes(value)),
                            None => copy::pick(locale, "Size unknown", "容量未知").to_string(),
                        };
                        ui::muted(t, format!("{} · {size}", ui::display_path(&candidate.path)))
                    });
                    panel.child(div().id("software-related-paths").flex().flex_col()
                        .max_h(ui::SPACE_6 * 2.0).overflow_y_scroll().children(lines)
                        .children(read_only.into_iter().map(|row| ui::muted(t, copy::leftover_read_only(locale, row)))))
                }
            }
        };
        Some(panel.into_any_element())
    }

    /// Domain review lines from the last activation, shown as a review panel.
    pub(super) fn workbench_review_card(&self, t: &Theme) -> Option<gpui::AnyElement> {
        let locale = self.session.locale();
        let lines = self.session.workbench_review_lines();
        if lines.is_empty() {
            return None;
        }
        Some(ui::any(
            ui::card(t)
                .id("workbench-review")
                .role(gpui::Role::Group)
                .aria_label(copy::pick(locale, "Review", "审阅"))
                .gap(ui::SPACE_1)
                .child(ui::card_header(t, copy::pick(locale, "Review", "审阅")))
                .children(lines.iter().map(|line| {
                    div()
                        .text_size(ui::TYPE_BODY)
                        .text_color(rgb(t.muted))
                        .child(line.clone())
                })),
        ))
    }
}
