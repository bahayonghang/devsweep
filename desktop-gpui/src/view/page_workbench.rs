//! Software and Optimize workbenches. Rows plan and preview through the same
//! Enter activation as the keyboard path; only the review bar confirms.

use super::*;
use crate::software_review::{SoftwareFilter, SoftwareSize, SoftwareSort};
use crate::workbench::SoftwareSegment;

pub(super) fn software_status(session: &Session, loading: bool) -> String {
    let locale = session.locale();
    let review = session.software_review();
    if review.loading() && review.item_count() > 0 {
        return match locale {
            copy::Locale::En => format!("{} apps · Reading more sources…", review.item_count()),
            copy::Locale::ZhCn => format!("{} 个应用 · 正在读取其他来源…", review.item_count()),
        };
    }
    if !loading
        && review.item_count() == 0
        && let Some(first) = review.lines().first()
    {
        return copy::software_review_line(locale, first);
    }
    if loading {
        review
            .lines()
            .iter()
            .map(|line| copy::software_review_line(locale, line))
            .collect::<Vec<_>>()
            .join(" ")
    } else if review.item_count() > 0 {
        let visible = session.shell().window_row_count(Mode::Software);
        let total = review.item_count();
        match (locale, visible == total) {
            (copy::Locale::En, true) if total == 1 => "1 item".to_string(),
            (copy::Locale::En, true) => format!("{total} items"),
            (copy::Locale::ZhCn, true) => format!("共 {total} 项"),
            (copy::Locale::En, false) => format!("{visible} of {total} matched"),
            (copy::Locale::ZhCn, false) => format!("匹配 {visible} 项 · 共 {total} 项"),
        }
    } else {
        copy::software_empty_status(locale).to_string()
    }
}

fn software_source_feedback(
    review: &crate::software_review::SoftwareReview,
    any_row: bool,
    locale: copy::Locale,
) -> (Option<&'static str>, &[String]) {
    // Only a genuinely empty inventory puts the source details in the empty state.
    if review.item_count() == 0 {
        return (None, &[]);
    }
    let warning = review.incomplete().then(|| {
        if any_row {
            copy::pick(
                locale,
                "Some sources are incomplete. You can inspect the rows already listed.",
                "部分来源不完整，可先查看已列出的条目。",
            )
        } else {
            copy::pick(
                locale,
                "Some sources are incomplete. Matches may be missing.",
                "部分来源不完整，可能遗漏匹配项目。",
            )
        }
    });
    let details: &[String] = if review.loading() {
        &[]
    } else if any_row || warning.is_some() {
        review.lines()
    } else {
        review.missing_identity_notice()
    };
    (warning, details)
}

#[test]
fn software_refresh_explains_a_missing_item_when_the_search_matches_nothing() {
    use crate::shell::software_tests::deliver_identity_snapshot;

    for segment in [
        SoftwareSegment::Updates,
        SoftwareSegment::Uninstall,
        SoftwareSegment::Startup,
    ] {
        let mut session = Session::unbacked();
        session.enable_background_jobs();
        session.show_mode(Mode::Software);
        session.software_open_segment(segment);
        deliver_identity_snapshot(&mut session, false);
        let id = session.shell().visible_row_ids(Mode::Software)[0].clone();
        session.select_mode_row(Mode::Software, &id);
        if segment == SoftwareSegment::Updates {
            assert!(session.toggle_software_update(&id));
        }
        session.software_set_query("Atlas");
        assert_eq!(
            session.shell().visible_row_ids(Mode::Software),
            std::slice::from_ref(&id)
        );

        session.software_refresh();
        deliver_identity_snapshot(&mut session, true);
        assert!(session.shell().visible_row_ids(Mode::Software).is_empty());
        assert_eq!(session.shell().selection(Mode::Software), None);
        assert!(session.software_review().selected_updates().is_empty());
        for locale in [copy::Locale::En, copy::Locale::ZhCn] {
            let (warning, details) =
                software_source_feedback(session.software_review(), false, locale);
            assert!(warning.is_none());
            let reason = copy::pick(locale, "no longer", "找不到原条目");
            assert_eq!(
                details
                    .iter()
                    .filter(|line| copy::software_review_line(locale, line).contains(reason))
                    .count(),
                1,
                "{segment:?}: {details:?}"
            );
        }

        let assert_no_notice = |session: &Session| {
            let (warning, details) =
                software_source_feedback(session.software_review(), false, session.locale());
            assert!(warning.is_none() && details.is_empty());
        };
        session.software_refresh();
        assert!(session.software_review().loading());
        assert_no_notice(&session);
        deliver_identity_snapshot(&mut session, true);
        assert_no_notice(&session);
        session.software_set_query("");
        let [other] = session.shell().visible_row_ids(Mode::Software) else {
            panic!("only Boreal should remain")
        };
        assert_ne!(other, &id);
        assert_eq!(session.shell().selection(Mode::Software), None);
        assert!(session.software_review().selected_updates().is_empty());
    }
}

#[test]
fn software_source_failure_survives_a_search_with_no_matches() {
    use crate::software_review::{SoftwareHostLoad, SoftwareReview};

    for locale in [copy::Locale::En, copy::Locale::ZhCn] {
        let mut review = SoftwareReview::new();
        review.begin_host_load(SoftwareSegment::Uninstall, locale);
        review.apply_host_load(
            SoftwareHostLoad::Inventory(Err("MSI: access_denied".into())),
            locale,
        );
        // With no inventory the empty state already includes the failure.
        let (warning, details) = software_source_feedback(&review, false, locale);
        assert!(warning.is_none() && details.is_empty());

        let rows = serde_json::from_str(include_str!(
            "../../../crates/devsweep-core/tests/fixtures/software/inventory-evidence.json"
        ))
        .unwrap();
        review.apply_host_load(SoftwareHostLoad::Inventory(Ok(rows)), locale);
        for query in ["Fixture", "missing-from-104-apps"] {
            review.set_query(query);
            let any_row = !review.filtered_ids().is_empty();
            assert_eq!(any_row, query == "Fixture");
            let (warning, details) = software_source_feedback(&review, any_row, locale);
            assert!(warning.is_some(), "{query}");
            let count = details
                .iter()
                .filter(|line| {
                    copy::software_review_line(locale, line).contains("MSI: access_denied")
                })
                .count();
            assert_eq!(count, 1, "{query}");
        }
    }
}

fn software_empty_state(
    t: &Theme,
    icon: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
) -> gpui::Stateful<gpui::Div> {
    let title = title.into();
    let body = body.into();
    let name = if body.is_empty() {
        title.clone()
    } else {
        format!("{title} {body}").into()
    };
    ui::empty_state(t, icon, title, body)
        .id("software-empty-status")
        .accessibility_id("software-empty-status")
        .role(gpui::Role::Status)
        .aria_label(name)
}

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
                this.open_software_tab(value, cx);
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    this.open_software_tab(value, cx);
                }),
            )
        });
        let status = software_status(&self.session, self.session.software_review().loading());
        let bar = page_bar(t, Some(status), None, vec![ui::any(refresh)]);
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
        scrollable_frame(
            bar,
            page.child(self.software_review_card(t, window, cx))
                .into_any_element(),
            self.host_review_bar(t, cx),
            Some(&self.paging.page),
        )
    }

    fn open_software_tab(&mut self, segment: SoftwareSegment, cx: &mut Context<Self>) {
        if self.session.software_review().segment() != Some(segment) {
            self.session.software_open_segment(segment);
            self.paging.page.set_offset(Default::default());
            self.paging.rows.set_offset(Default::default());
            self.paging.request_focus = self.session.shell().focused_row(Mode::Software).is_some();
            cx.notify();
        }
    }

    fn software_review_card(
        &self,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let wide = window.viewport_size().width >= window.rem_size() * 60.0;
        let row_height = (window.viewport_size().height - window.rem_size() * 22.0)
            .max(window.rem_size() * 10.0);
        let review = self.session.software_review();
        let updates = review.segment() == Some(SoftwareSegment::Updates);
        let selected = review.selected_updates();
        let selectable_batch = updates && !selected.is_empty() && !self.session.host_action_busy();
        let sort_label = match review.sort() {
            SoftwareSort::Name => copy::pick(locale, "Sort: name", "排序：名称"),
            SoftwareSort::Source => copy::pick(locale, "Sort: source", "排序：来源"),
            SoftwareSort::Version if review.segment() == Some(SoftwareSegment::Startup) => {
                copy::pick(locale, "Sort: state", "排序：状态")
            }
            SoftwareSort::Version => copy::pick(locale, "Sort: version", "排序：版本"),
            SoftwareSort::Size => copy::pick(locale, "Sort: size", "排序：大小"),
            SoftwareSort::InstalledOn => {
                copy::pick(locale, "Sort: installed / serviced", "排序：安装/维护日期")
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
                        if !selectable_batch {
                            ButtonKind::Disabled
                        } else if self.session.confirmation().is_some() {
                            ButtonKind::Secondary
                        } else {
                            ButtonKind::Primary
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
            .child(
                ui::icon_button(t, "software-sort", "sort", sort_label, ButtonKind::Ghost)
                    .accessibility_id("software-sort")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.software_activate_sort();
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| {
                            this.session.software_activate_sort();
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
            .when(
                review.segment() == Some(SoftwareSegment::Uninstall),
                |bar| {
                    bar.child(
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
                    )
                },
            );
        let shell = self.session.shell();
        let cursor = shell.focused_row(Mode::Software);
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
            let enabled_update = review.can_check_update(item) && !self.session.host_action_busy();
            let status = if updates && !review.can_check_update(item) {
                copy::pick(locale, "Review only", "仅供查看")
            } else {
                status
            };
            let item_row = ui::list_row(
                t,
                ElementId::Name(element_id.clone()),
                if updates { checked } else { active },
                focused,
            )
            .flex_shrink_0()
            .accessibility_id(element_id)
            .aria_label(SharedString::from(format!("{text} · {status}")))
            .when(enabled_update, |row| {
                row.role(gpui::Role::CheckBox).aria_toggled(if checked {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.inspect_software_row(&select_id, enabled_update, cx);
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    this.inspect_software_row(&select_access_id, enabled_update, cx);
                }),
            )
            .when(updates, |row| {
                row.child(ui::checkbox(t, checked, enabled_update))
            })
            .child(avatar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(ui::SPACE_1)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(ui::SPACE_1)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(rems(8.0))
                                    .text_size(ui::TYPE_BODY)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(item.name.clone()),
                            )
                            .child(ui::badge(t, status, tone)),
                    )
                    .child(ui::muted(t, subtitle))
                    .when(
                        review.segment() == Some(SoftwareSegment::Uninstall),
                        |row| {
                            let date = item.installed_on.as_deref().unwrap_or(copy::pick(
                                locale,
                                "Date unknown",
                                "日期未知",
                            ));
                            let size = item
                                .size
                                .map(|size| size.description(locale))
                                .unwrap_or_else(|| {
                                    copy::pick(locale, "Size unknown", "容量未知").to_string()
                                });
                            row.child(
                                ui::muted(t, format!("{date} · {size}"))
                                    .font_features(ui::tabular_numerals())
                                    .text_size(ui::TYPE_META),
                            )
                        },
                    )
                    .when(item.last != copy::workbench_not_run(locale), |row| {
                        row.child(ui::muted(t, item.last.clone()))
                    }),
            );
            rows = rows.child(self.paged_row(item_row, id, true, cx));
        }
        if review.loading() && !any_row {
            // The page bar already says what is being read.
            rows = rows.child(div().py(ui::SPACE_4).child(ui::progress_track(t)));
        } else if !any_row && review.item_count() > 0 {
            rows = rows.child(software_empty_state(
                t,
                "search",
                copy::pick(locale, "No matching items", "没有匹配项目"),
                copy::pick(
                    locale,
                    "Change the search or filter to see more items.",
                    "调整搜索或筛选条件以显示更多项目。",
                ),
            ));
        } else if !any_row && let Some((_, details)) = review.lines().split_first() {
            let body = details
                .iter()
                .map(|line| copy::software_review_line(locale, line))
                .collect::<Vec<_>>()
                .join(" ");
            if !body.is_empty() {
                rows = rows.child(software_empty_state(
                    t,
                    "software",
                    copy::pick(locale, "Source details", "来源详情"),
                    body,
                ));
            }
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
            rows = rows.child(software_empty_state(t, "software", title, body));
        }
        let detail = shell
            .selection(Mode::Software)
            .filter(|id| {
                shell
                    .visible_row_ids(Mode::Software)
                    .iter()
                    .any(|value| value == id)
            })
            .or(cursor)
            .or_else(|| {
                shell
                    .visible_row_ids(Mode::Software)
                    .first()
                    .map(String::as_str)
            });
        let (warning, details) = software_source_feedback(review, any_row, locale);
        let list = div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_1)
            .min_w_0()
            .when(wide, |list| list.flex_1())
            .child(rows.max_h(row_height).overflow_y_scroll())
            .when(any_row, |list| {
                list.child(self.pager(t, "software-page-up", "software-page-down", cx))
            });
        div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_3)
            .child(toolbar)
            .when(self.session.software_sort_open(), |card| {
                card.child(
                    div()
                        .id("software-sort-options")
                        .role(gpui::Role::Group)
                        .aria_label(copy::pick(locale, "Sort software", "软件排序"))
                        .flex()
                        .flex_wrap()
                        .gap(ui::SPACE_1)
                        .children(
                            [
                                (
                                    SoftwareSort::Name,
                                    "name",
                                    copy::pick(locale, "Name", "名称"),
                                ),
                                (
                                    SoftwareSort::Source,
                                    "source",
                                    copy::pick(locale, "Source", "来源"),
                                ),
                                (
                                    SoftwareSort::Version,
                                    "version",
                                    copy::pick(locale, "Version", "版本"),
                                ),
                                (
                                    SoftwareSort::Size,
                                    "size",
                                    copy::pick(locale, "Size", "容量"),
                                ),
                                (
                                    SoftwareSort::InstalledOn,
                                    "installed",
                                    copy::pick(locale, "Installed / serviced", "安装/维护日期"),
                                ),
                            ]
                            .into_iter()
                            .map(|(sort, id, label)| {
                                let id = SharedString::from(format!("software-sort-{id}"));
                                ui::button(
                                    t,
                                    ElementId::Name(id.clone()),
                                    label,
                                    if review.sort() == sort {
                                        ButtonKind::Secondary
                                    } else {
                                        ButtonKind::Ghost
                                    },
                                )
                                .accessibility_id(id)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session.software_set_sort(sort);
                                    this.paging.request_focus = true;
                                    cx.notify();
                                }))
                                .on_a11y_action(
                                    gpui::AccessibleAction::Click,
                                    on_view_a11y(cx, move |this, cx| {
                                        this.session.software_set_sort(sort);
                                        this.paging.request_focus = true;
                                        cx.notify();
                                    }),
                                )
                            }),
                        ),
                )
            })
            .when_some(warning, |page, warning| {
                page.child(
                    ui::notice(t, Tone::Warning, warning)
                        .id("software-source-warning")
                        .accessibility_id("software-source-warning")
                        .role(gpui::Role::Status)
                        .aria_label(warning),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(ui::SPACE_3)
                    .when(!wide, |columns| columns.flex_col())
                    .child(list)
                    .when_some(detail, |columns, id| {
                        columns.child(self.software_detail(t, id, wide, row_height, cx))
                    }),
            )
            .when(!details.is_empty(), |page| {
                page.child(div().flex().flex_col().gap(ui::SPACE_1).children(
                    details.iter().enumerate().map(|(index, line)| {
                        let text = SharedString::from(copy::software_review_line(locale, line));
                        let id = SharedString::from(format!("software-source-detail-{index}"));
                        ui::muted(t, text.clone())
                            .id(ElementId::Name(id.clone()))
                            .accessibility_id(id)
                            .role(gpui::Role::ListItem)
                            .aria_label(text)
                    }),
                ))
            })
            .into_any_element()
    }

    fn inspect_software_row(&mut self, id: &str, check: bool, cx: &mut Context<Self>) {
        if self.session.focus_visible_row(id) {
            self.session.select_mode_row(Mode::Software, id);
            if check {
                self.session.toggle_software_update(id);
            }
            cx.notify();
        }
    }

    fn software_detail(
        &self,
        t: &Theme,
        id: &str,
        wide: bool,
        height: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let review = self.session.software_review();
        let locale = self.session.locale();
        let Some(item) = review.item(id) else {
            return div().into_any_element();
        };
        let selected = self.session.shell().selection(Mode::Software) == Some(id);
        let uninstall = review.segment() == Some(SoftwareSegment::Uninstall);
        let updates = review.segment() == Some(SoftwareSegment::Updates);
        let settings_only = review.needs_settings_handoff(id);
        let cli_guidance = review.administrator_cli(id);
        let busy = self.session.host_action_busy();
        let (action, allowed) = if updates {
            (
                copy::pick(
                    locale,
                    "Select updates in order, then review the batch.",
                    "按顺序勾选更新，再审阅整个批次。",
                ),
                false,
            )
        } else if uninstall {
            if item.selectable && item.source.starts_with("arp:") {
                (
                    copy::pick(locale, "Review Steam handoff", "审阅 Steam 转交"),
                    true,
                )
            } else if item.selectable {
                (copy::pick(locale, "Review uninstall", "审阅卸载"), true)
            } else {
                (copy::pick(locale, "Review only", "仅供查看"), false)
            }
        } else {
            (
                match item.version.as_str() {
                    "enabled" => copy::pick(locale, "Review disabling", "审阅禁用"),
                    "disabled" => copy::pick(locale, "Review enabling", "审阅启用"),
                    _ => copy::pick(locale, "State unknown", "状态未知"),
                },
                item.permission == "allowed"
                    && matches!(item.version.as_str(), "enabled" | "disabled"),
            )
        };
        let evidence = review.accessible_row(id, locale).unwrap_or_default();
        let review_id = item.id.clone();
        let review_access_id = review_id.clone();
        let related_id = review_id.clone();
        let related_access_id = review_id.clone();
        let mut detail = ui::card(t)
            .id("software-detail")
            .role(gpui::Role::Group)
            .aria_label(SharedString::from(evidence.clone()))
            .gap(ui::SPACE_2)
            .min_w_0()
            .when(wide, |detail| detail.w(rems(22.0)).flex_shrink_0())
            .child(
                div()
                    .text_size(ui::TYPE_TITLE)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(copy::pick(locale, "Details", "条目详情")),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("software-evidence-{id}").into()))
                    .max_h(height * 0.55)
                    .overflow_y_scroll()
                    .text_size(ui::TYPE_BODY)
                    .child(evidence),
            );
        if updates {
            let message = if item.permission == "ambiguous_package" {
                copy::pick(
                    locale,
                    "Multiple packages match this ID. No update can be selected.",
                    "此标识匹配多个软件包，不能选择更新。",
                )
            } else if !review.can_check_update(item) {
                copy::pick(
                    locale,
                    "This source is for inspection only.",
                    "此来源仅供查看。",
                )
            } else {
                action
            };
            return detail.child(ui::muted(t, message)).into_any_element();
        }
        if !selected {
            return detail
                .child(ui::muted(
                    t,
                    copy::pick(
                        locale,
                        "Select this row to see its actions.",
                        "选择此行查看可用操作。",
                    ),
                ))
                .into_any_element();
        }
        let mut actions = div().flex().flex_wrap().gap(ui::SPACE_1);
        if uninstall {
            let related = ui::button(
                t,
                "software-related",
                copy::pick(locale, "Related directories", "相关目录"),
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
                    this.session.software_preview_related(&related_access_id);
                    cx.notify();
                }),
            );
            actions = actions.child(self.reveal_section(related, cx));
        }
        if settings_only {
            detail = detail.child(ui::muted(
                t,
                copy::pick(
                    locale,
                    "Manage this registry entry in Windows Settings.",
                    "请在 Windows 设置中管理此注册表条目。",
                ),
            ));
            let settings = ui::button(
                t,
                "software-installed-apps",
                copy::pick(
                    locale,
                    "Open Windows Installed apps",
                    "打开 Windows 已安装的应用",
                ),
                ButtonKind::Secondary,
            )
            .accessibility_id("software-installed-apps")
            .on_click(
                cx.listener(|_, _, _, cx| cx.open_url(crate::software_review::INSTALLED_APPS_URI)),
            )
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, |_, cx| {
                    cx.open_url(crate::software_review::INSTALLED_APPS_URI)
                }),
            );
            actions = actions.child(self.reveal_section(settings, cx));
        } else if let Some(command) = cli_guidance {
            detail = detail.child(ui::muted(
                t,
                copy::pick(
                    locale,
                    "Administrator access required. The CLI applies the same checks.",
                    "需要管理员权限。CLI 会进行相同的资格检查。",
                ),
            ));
            let accessible_command = command.clone();
            let guidance = ui::button(
                t,
                "software-copy-cli",
                copy::pick(locale, "Copy equivalent CLI command", "复制等价 CLI 命令"),
                ButtonKind::Secondary,
            )
            .accessibility_id("software-copy-cli")
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.clone()))
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |_, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                        accessible_command.clone(),
                    ))
                }),
            );
            actions = actions.child(self.reveal_section(guidance, cx));
        } else if allowed {
            let enabled = !busy && review.pending_id() != Some(id);
            let button = ui::button(
                t,
                "software-row-review",
                action,
                if enabled {
                    ButtonKind::Secondary
                } else {
                    ButtonKind::Disabled
                },
            )
            .accessibility_id("software-row-review")
            .on_click(cx.listener(move |this, _, _, cx| {
                if enabled {
                    this.session.activate_mode_row(Mode::Software, &review_id);
                    cx.notify();
                }
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    if enabled {
                        this.session
                            .activate_mode_row(Mode::Software, &review_access_id);
                        cx.notify();
                    }
                }),
            );
            actions = actions.child(self.reveal_section(button, cx));
        } else {
            detail = detail.child(ui::muted(t, format!("{action} · {}", item.permission)));
        }
        detail
            .child(actions)
            .when_some(self.software_related_panel(t, cx), |detail, panel| {
                detail.child(panel)
            })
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
            .min_w_0().w_full()
            .aria_label(copy::pick(locale, "Related directories, preview only", "相关目录，仅预览"))
            .flex().flex_col().gap(ui::SPACE_1)
            .child(div().flex().items_center().flex_wrap().gap(ui::SPACE_1)
                .child(div().flex_1().min_w(rems(10.)).text_size(ui::TYPE_TITLE).font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} · {}", related.name, copy::pick(locale, "Related directories, preview only", "相关目录 · 仅预览"))))
                .child(self.reveal_section(ui::button(t, "software-related-close", copy::pick(locale, "Close", "关闭"), ButtonKind::Ghost)
                    .accessibility_id("software-related-close")
                    .on_click(cx.listener(|this, _, _, cx| { this.session.software_close_related(); cx.notify(); }))
                    .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, |this, cx| {
                        this.session.software_close_related(); cx.notify();
                    })), cx)))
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
                        let text = SharedString::from(format!("{} · {size}", ui::display_path(&candidate.path)));
                        ui::muted(t, text.clone())
                            .id(ElementId::Name(SharedString::from(candidate.id.clone())))
                            .role(gpui::Role::ListItem).aria_label(text)
                            .min_w_0().w_full().flex_shrink_0()
                    });
                    panel.child(div().id("software-related-paths").role(gpui::Role::List).flex().flex_col()
                        .min_w_0().w_full().max_h(rems(9.)).overflow_y_scroll().children(lines)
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
