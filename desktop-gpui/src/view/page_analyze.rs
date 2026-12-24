//! Analyze page: root choice, then a treemap and an accessible list of the
//! current folder that share one node id and one selection. The recycle
//! preview binds a digest; only the explicit confirm button hands that digest
//! to the CLI's executor, which moves to the Recycle Bin and never deletes.

use super::*;
use crate::analyze::{
    MAP_LIMIT, NodeFace, TREEMAP_HEIGHT as TREEMAP_H, TREEMAP_WIDTH as TREEMAP_W,
};
use devsweep_core::analysis::{AnalyzeEvidence, AnalyzeNodeKind, AnalyzeNodeV1};

fn category(locale: copy::Locale, node: &AnalyzeNodeV1) -> (usize, &'static str) {
    if node.clean_rule_id.is_some() {
        return (1, copy::mode_name(locale, "clean"));
    }
    match node.kind {
        AnalyzeNodeKind::Directory => (0, copy::pick(locale, "Folder", "文件夹")),
        AnalyzeNodeKind::File => (6, copy::pick(locale, "File", "文件")),
        AnalyzeNodeKind::Reparse => (5, copy::pick(locale, "Link", "链接")),
    }
}

fn observed_size(locale: copy::Locale, bytes: u64, evidence: AnalyzeEvidence) -> String {
    match evidence {
        AnalyzeEvidence::Complete => ui::bytes(bytes),
        AnalyzeEvidence::Incomplete => match locale {
            copy::Locale::En => format!("At least {}", ui::bytes(bytes)),
            copy::Locale::ZhCn => format!("至少 {}", ui::bytes(bytes)),
        },
        AnalyzeEvidence::Unknown => copy::pick(locale, "Size unknown", "容量未知").to_string(),
    }
}

fn map_coverage(locale: copy::Locale, view: &crate::analyze::Projection) -> String {
    let drawn = view.cells.len();
    let other = view.ids.len() - drawn;
    let zero = view.zero;
    let unknown = view.unknown;
    if drawn == 0 {
        return match locale {
            copy::Locale::En => format!(
                "No positive sizes to draw (limit {MAP_LIMIT}). Use the list: {other} not drawn · {zero} zero · {unknown} unknown."
            ),
            copy::Locale::ZhCn => format!(
                "没有正数容量可绘制（上限 {MAP_LIMIT} 项）。请查看列表：未画 {other} 项，零值 {zero} 项，未知 {unknown} 项。"
            ),
        };
    }
    let total = observed_size(
        locale,
        view.drawn_bytes,
        if view.lower_bound {
            AnalyzeEvidence::Incomplete
        } else {
            AnalyzeEvidence::Complete
        },
    );
    match locale {
        copy::Locale::En => format!(
            "Drawn {drawn} (limit {MAP_LIMIT}) · Not drawn {other}, including {zero} zero and {unknown} unknown. Area relative to drawn sizes: {total}."
        ),
        copy::Locale::ZhCn => format!(
            "已画 {drawn} 项（上限 {MAP_LIMIT}）· 未画 {other} 项，含零值 {zero} 项、未知 {unknown} 项。面积按已画容量合计计算：{total}。"
        ),
    }
}

pub(super) fn menu_bindings() -> [KeyBinding; 9] {
    [
        KeyBinding::new("menu", AnalyzeContextMenu, Some("AnalyzeNode")),
        KeyBinding::new("shift-f10", AnalyzeContextMenu, Some("AnalyzeNode")),
        KeyBinding::new("escape", AnalyzeMenuClose, Some("AnalyzeMenu")),
        KeyBinding::new("down", AnalyzeMenuNext, Some("AnalyzeMenu")),
        KeyBinding::new("tab", AnalyzeMenuNext, Some("AnalyzeMenu")),
        KeyBinding::new("up", AnalyzeMenuPrevious, Some("AnalyzeMenu")),
        KeyBinding::new("shift-tab", AnalyzeMenuPrevious, Some("AnalyzeMenu")),
        KeyBinding::new("enter", AnalyzeMenuChoose, Some("AnalyzeMenu")),
        KeyBinding::new("space", AnalyzeMenuChoose, Some("AnalyzeMenu")),
    ]
}

/// The focused originating control remains alive while its in-window menu is open.
pub(super) struct NodeMenu {
    node: u32,
    tile: bool,
    origin: FocusHandle,
    pub(super) items: [FocusHandle; 3],
    position: Option<gpui::Point<gpui::Pixels>>,
    recycle_refusal: Option<String>,
}

impl ShellView {
    /// One wake-up for the visible review, never an idle redraw loop.
    pub(super) fn sync_analyze_expiry(&mut self, cx: &mut Context<Self>) {
        let Some(deadline) = self.session.analyze_review_deadline() else {
            self.analyze_expiry = None;
            return;
        };
        if self
            .analyze_expiry
            .as_ref()
            .is_some_and(|(end, _)| *end == deadline)
        {
            return;
        }
        self.analyze_expiry = Some((
            deadline,
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(deadline.saturating_duration_since(std::time::Instant::now()))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.session.expire_analyze_review(deadline) {
                        cx.notify();
                    }
                });
            }),
        ));
    }

    fn choose_analyze_baseline(&mut self, cx: &mut Context<Self>) {
        let Some(window) = self.session.analyze_window_mut() else {
            return;
        };
        let (current, generation) = window.begin_comparison();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let input = current.clone();
            let result =
                cx.background_executor()
                    .spawn(async move {
                        crate::analyze_window::AnalyzeWindow::compare_file(&path, &input)
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(window) = this.session.analyze_window_mut() {
                    window.finish_comparison(&current, generation, result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn analyze_menu_target(
        &self,
        target: gpui::Stateful<gpui::Div>,
        t: &Theme,
        (id, tile): (u32, bool),
        host: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let focus = if tile {
            host.use_keyed_state(
                gpui::ElementId::named_usize("analyze-tile-focus", id as usize),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone()
        } else {
            let Some(handle) = self.paging.handles.get(&id.to_string()) else {
                return target;
            };
            handle.clone()
        };
        let origin = focus.clone();
        let row_focus = focus.clone();
        let mut target = target
            .track_focus(&focus)
            .key_context("AnalyzeNode")
            .when(!tile, |row| {
                row.on_action(cx.listener(move |this, _: &Activate, host, cx| {
                    if !row_focus.is_focused(host) || this.analyze_menu.is_some() {
                        cx.propagate();
                        return;
                    }
                    cx.stop_propagation();
                    host.prevent_default();
                    if this.session.focus_visible_row(&id.to_string()) {
                        this.session.apply_key(crate::shell::NavKey::Enter);
                        cx.notify();
                    }
                }))
            })
            .on_action(cx.listener(move |this, _: &AnalyzeContextMenu, host, cx| {
                cx.stop_propagation();
                this.open_analyze_menu(id, tile, origin.clone(), None, host, cx);
            }))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, host, cx| {
                    cx.stop_propagation();
                    // A focusable row normally takes focus on mouse-down. The
                    // popup now owns it, including during deferred painting.
                    host.prevent_default();
                    this.open_analyze_menu(id, tile, focus.clone(), Some(event.position), host, cx);
                }),
            );
        if let Some(menu) = self
            .analyze_menu
            .as_ref()
            .filter(|menu| menu.node == id && menu.tile == tile)
        {
            let mut anchor = gpui::anchored().snap_to_window();
            if let Some(position) = menu.position {
                anchor = anchor.position(position);
            }
            target = target.child(
                gpui::deferred(anchor.child(self.analyze_menu_items(t, menu, cx))).with_priority(5),
            );
        }
        target
    }

    fn open_analyze_menu(
        &mut self,
        id: u32,
        tile: bool,
        origin: FocusHandle,
        position: Option<gpui::Point<gpui::Pixels>>,
        host: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(test)]
        if self.session.analyze_display_only {
            return;
        }
        let Some(window) = self.session.analyze_window() else {
            return;
        };
        let locale = self.session.locale();
        let recycle_refusal = if let Some(rule) = window
            .board()
            .node(id)
            .and_then(|node| node.clean_rule_id.as_deref())
        {
            Some(format!(
                "{} · {rule}",
                copy::pick(locale, "Review in Clean", "前往清理审阅")
            ))
        } else if !window.board().eligible(id) || window.stale() {
            Some(
                copy::pick(
                    locale,
                    "Rescan or choose an eligible item",
                    "请重新扫描或选择符合条件的项目",
                )
                .to_string(),
            )
        } else {
            // Checking an observed row grants no authority. The preview worker
            // reports live refusals for the entire selection in one review.
            None
        };
        let items = std::array::from_fn(|_| cx.focus_handle().tab_stop(true));
        self.session.analyze_context_focus(id);
        host.focus(&items[0], cx);
        let first = items[0].clone();
        let view = cx.weak_entity();
        host.on_next_frame(move |host, cx| {
            if view.upgrade().is_some_and(|view| {
                view.read(cx)
                    .analyze_menu
                    .as_ref()
                    .is_some_and(|menu| menu.items[0] == first)
            }) {
                host.focus(&first, cx);
            }
        });
        self.analyze_menu = Some(NodeMenu {
            node: id,
            tile,
            origin,
            items,
            position,
            recycle_refusal,
        });
        cx.notify();
    }

    pub(super) fn close_analyze_menu(&mut self, host: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.analyze_menu.take() {
            host.focus(&menu.origin, cx);
            cx.notify();
        }
    }

    pub(super) fn step_analyze_menu(&self, back: bool, host: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = &self.analyze_menu {
            let mut i = menu
                .items
                .iter()
                .position(|item| item.is_focused(host))
                .unwrap_or(0);
            loop {
                i = (i + if back { 2 } else { 1 }) % 3;
                if i != 1 || menu.recycle_refusal.is_none() {
                    break;
                }
            }
            host.focus(&menu.items[i], cx);
        }
    }

    pub(super) fn choose_analyze_menu(
        &mut self,
        index: usize,
        host: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &self.analyze_menu else {
            return;
        };
        let id = menu.node;
        if index == 1 && menu.recycle_refusal.is_some() {
            return;
        }
        self.close_analyze_menu(host, cx);
        match index {
            0 => {
                let _ = self.session.analyze_reveal();
            }
            1 => self.session.analyze_mark(id, false),
            _ => self.session.analyze_explain(id),
        }
        cx.notify();
    }

    fn analyze_menu_items(
        &self,
        t: &Theme,
        menu: &NodeMenu,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let marked = self
            .session
            .analyze_window()
            .is_some_and(|w| w.board().is_checked(menu.node));
        let toggle = if marked {
            copy::pick(locale, "Remove from selection", "从选择中移除")
        } else {
            copy::pick(locale, "Add to Recycle Bin plan", "加入回收站计划")
        };
        let labels = [
            copy::pick(locale, "Show in Explorer", "在资源管理器中显示"),
            toggle,
            copy::pick(locale, "Explain item", "解释项目"),
        ];
        let mut popup = ui::overlay(t)
            .p(ui::SPACE_2)
            .gap(ui::SPACE_1)
            .id("analyze-node-menu")
            .accessibility_id("analyze-node-menu")
            .role(gpui::Role::Menu)
            .occlude()
            .key_context("AnalyzeMenu")
            .on_mouse_down_out(cx.listener(|this, _, host, cx| this.close_analyze_menu(host, cx)));
        for (index, label) in labels.into_iter().enumerate() {
            let enabled = index != 1 || menu.recycle_refusal.is_none();
            let item = ui::button(
                t,
                ["analyze-reveal", "analyze-menu-mark", "analyze-explain"][index],
                label,
                ButtonKind::Ghost,
            )
            .accessibility_id(["analyze-reveal", "analyze-menu-mark", "analyze-explain"][index])
            .role(gpui::Role::MenuItem)
            .track_focus(&menu.items[index])
            .when(enabled, |item| {
                item.on_click(cx.listener(move |this, _, host, cx| {
                    cx.stop_propagation();
                    this.choose_analyze_menu(index, host, cx);
                }))
            })
            .when(!enabled, |item| {
                item.tab_stop(false)
                    .opacity(0.5)
                    .a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
            });
            popup = popup.child(item);
        }
        popup
            .when_some(menu.recycle_refusal.as_ref(), |panel, reason| {
                panel.child(ui::muted(t, reason.clone()))
            })
            .into_any_element()
    }

    pub(super) fn analyze_page(
        &mut self,
        t: &Theme,
        host: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let detail = self.session.analyze_window().is_some();
        #[cfg(test)]
        let browse_host = !self.session.analyze_display_only;
        #[cfg(not(test))]
        let browse_host = true;
        let mut actions = vec![ui::any(
            ui::icon_button(
                t,
                "analyze-choose-root",
                "folder",
                copy::clean_root_choose(locale),
                if !browse_host {
                    ButtonKind::Disabled
                } else if !detail && self.session.analyze_roots().is_empty() {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Secondary
                },
            )
            .when(browse_host, |button| {
                button.on_click(cx.listener(|this, _, _, cx| this.analyze_pick_root(cx)))
            }),
        )];
        if detail {
            actions.insert(
                0,
                ui::any(
                    ui::button(
                        t,
                        "analyze-baseline",
                        copy::pick(locale, "Compare snapshot…", "对比快照…"),
                        if browse_host {
                            ButtonKind::Secondary
                        } else {
                            ButtonKind::Disabled
                        },
                    )
                    .when(browse_host, |button| {
                        button.on_click(
                            cx.listener(|this, _, _, cx| this.choose_analyze_baseline(cx)),
                        )
                    }),
                ),
            );
            actions.insert(
                0,
                ui::any(
                    ui::icon_button(
                        t,
                        "analyze-back",
                        "chevron-left",
                        copy::back_label(locale),
                        if browse_host {
                            ButtonKind::Ghost
                        } else {
                            ButtonKind::Disabled
                        },
                    )
                    .when(browse_host, |button| {
                        button.on_click(cx.listener(|this, _, _, cx| {
                            this.session.close_mode_detail();
                            cx.notify();
                        }))
                    }),
                ),
            );
        }
        // The full path belongs in the scrollable body, not fixed chrome.
        let status = Some(match self.session.analyze_window() {
            Some(window) if window.largest_active() => {
                copy::pick(locale, "Largest files", "最大文件").to_owned()
            }
            Some(_) => copy::pick(locale, "Folder", "文件夹").to_owned(),
            None => copy::analyze_locations_status(locale, self.session.analyze_roots().len()),
        });
        let bar = page_bar(t, status, None, actions);
        let mut page = div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_4)
            .children(self.shared_banners(t));
        if let Some(notice) = self.session.analyze_notice() {
            page = page.child(ui::banner(
                t,
                Tone::Warning,
                crate::analyze_window::localized_error(locale, notice),
            ));
        }
        if let Some(path) = self.session.analyze_scanning() {
            let label = path.display().to_string();
            let shown = ui::display_path(path);
            page = page.child(
                ui::card(t)
                    .id("analyze-scanning")
                    .role(gpui::Role::Status)
                    .aria_label(SharedString::from(label.clone()))
                    .gap(ui::SPACE_3)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(ui::SPACE_3)
                            .child(ui::icon_tile(t, "search", t.input))
                            .child(ui::two_line(
                                t,
                                copy::pick(locale, "Mapping folder…", "正在分析文件夹…"),
                                shown,
                            ))
                            .child(
                                ui::icon_button(
                                    t,
                                    "analyze-cancel",
                                    "stop",
                                    copy::clean_cancel_action(locale),
                                    ButtonKind::Secondary,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session.analyze_cancel_scan();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(ui::progress_track(t))
                    .child(ui::muted(
                        t,
                        copy::pick(
                            locale,
                            "Read-only walk. Large drives take a while; the window stays responsive.",
                            "只读遍历。大磁盘需要一些时间，窗口保持可用。",
                        ),
                    )),
            );
        }
        page = if detail {
            page.child(self.analyze_detail(t, host, cx))
        } else {
            page.child(self.analyze_landing(t, cx))
        };
        let comparing = self
            .session
            .analyze_window()
            .is_some_and(|w| w.comparison.is_some());
        let footer = ((detail && !comparing) || self.session.analyze_recycle_status().is_some())
            .then(|| self.analyze_footer(t, cx));
        scrollable_frame(
            bar,
            page.into_any_element(),
            footer,
            Some(&self.paging.page),
        )
    }

    fn analyze_landing(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let roots = self.session.analyze_roots();
        let language = match locale {
            copy::Locale::En => devsweep_core::presentation_settings::PresentationLanguageTag::En,
            copy::Locale::ZhCn => {
                devsweep_core::presentation_settings::PresentationLanguageTag::ZhCn
            }
        };
        let mut overview =
            ui::card(t)
                .id("analyze-overview")
                .gap(ui::SPACE_2)
                .child(ui::card_header(
                    t,
                    copy::pick(locale, "Storage overview", "空间占用概览"),
                ));
        if let Some(report) = self.session.analyze_overview() {
            let mut grid = div().flex().flex_row().flex_wrap().gap(ui::SPACE_2);
            for (index, row) in report.rows.iter().enumerate() {
                use devsweep_core::analysis::OverviewSize;
                let size = match row.size {
                    OverviewSize::Measured { bytes } => ui::bytes(bytes),
                    OverviewSize::LowerBound { bytes } => {
                        observed_size(locale, bytes, AnalyzeEvidence::Incomplete)
                    }
                    OverviewSize::Unknown => observed_size(locale, 0, AnalyzeEvidence::Unknown),
                };
                let id = SharedString::from(format!("analyze-overview-{index}"));
                let label = row.location.label(language);
                let caption = row.included_in.map_or_else(
                    || {
                        if row.additive {
                            copy::pick(locale, "Additive", "可相加").to_string()
                        } else {
                            copy::pick(locale, "Separate observation", "单独观察").to_string()
                        }
                    },
                    |parent| match locale {
                        copy::Locale::En => format!(
                            "Included in {}",
                            if parent == devsweep_core::analysis::OverviewLocation::Home {
                                "Home"
                            } else {
                                parent.label(language)
                            }
                        ),
                        copy::Locale::ZhCn => format!(
                            "已计入{}",
                            if parent == devsweep_core::analysis::OverviewLocation::Home {
                                "主目录"
                            } else {
                                parent.label(language)
                            }
                        ),
                    },
                );
                let target = copy::mode_name(locale, row.mode.as_str());
                let description = row
                    .rule_id
                    .as_ref()
                    .map_or_else(|| target.to_string(), |r| format!("{target} · {r}"));
                let source = row
                    .path
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str());
                let name = if matches!(
                    row.location,
                    devsweep_core::analysis::OverviewLocation::AiHome
                        | devsweep_core::analysis::OverviewLocation::PackageCache
                        | devsweep_core::analysis::OverviewLocation::WslDisk
                ) {
                    source.map_or_else(|| label.to_string(), |leaf| format!("{label} · {leaf}"))
                } else {
                    label.to_string()
                };
                grid = grid.child(
                    div()
                        .id(ElementId::Name(id.clone()))
                        .accessibility_id(id)
                        .role(gpui::Role::Button)
                        .aria_label(SharedString::from(format!(
                            "{name} {size} {caption} {description}"
                        )))
                        .keyboard_focus(t)
                        .cursor_pointer()
                        .w(rems(19.))
                        .max_w_full()
                        .p(ui::SPACE_2)
                        .rounded(ui::RADIUS_WELL)
                        .bg(t.well.color())
                        .hover({
                            let fill = t.control_fill.color();
                            move |s| s.bg(fill)
                        })
                        .child(div().text_size(ui::TYPE_BODY).child(name))
                        .child(ui::muted(t, format!("{size} · {caption}")))
                        .child(ui::muted(t, description))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, move |this, cx| {
                                this.session.review_overview_row(index);
                                cx.notify();
                            }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.review_overview_row(index);
                            cx.notify();
                        })),
                );
            }
            overview = overview.child(grid);
        } else if let Some(reason) = self.session.overview_failure() {
            overview = overview
                .child(
                    ui::muted(t, reason)
                        .id("overview-status")
                        .role(gpui::Role::Status)
                        .aria_label(reason),
                )
                .child(
                    ui::button(
                        t,
                        "overview-retry",
                        copy::pick(locale, "Retry overview", "重新读取概览"),
                        ButtonKind::Secondary,
                    )
                    .accessibility_id("overview-retry")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.retry_overview();
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| {
                            this.session.retry_overview();
                            cx.notify();
                        }),
                    ),
                );
        } else {
            overview = overview.child(ui::muted(
                t,
                copy::pick(locale, "Measuring locations…", "正在测量位置…"),
            ));
        }
        let shell = self.session.shell();
        let cards = shell.row_page(Mode::Analyze).range().map(|index| {
            let choice = &roots[index];
            let ready = choice.error.is_none();
            let label = choice
                .normalized
                .clone()
                .unwrap_or_else(|| choice.input.clone());
            let hover = t.input;
            let hover_fill = t.control_fill.color();
            let high_contrast = t.high_contrast;
            let card = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "analyze-root-{index}"
                ))))
                .role(gpui::Role::Button)
                .accessibility_id(SharedString::from(format!("analyze-root-{index}")))
                .aria_label(SharedString::from(format!(
                    "{label} {}",
                    choice
                        .error
                        .as_deref()
                        .map(|err| crate::analyze_window::localized_error(locale, err))
                        .unwrap_or_else(|| copy::pick(locale, "Ready", "可用").to_string())
                )))
                .flex()
                .flex_row()
                .items_center()
                .gap(ui::SPACE_2)
                .w(rems(20.0))
                .max_w_full()
                .p(ui::SPACE_3)
                .rounded(ui::RADIUS_WELL)
                // A filled well; fill carries the boundary. High contrast
                // keeps the 1px border.
                .bg(t.well.color())
                .when(t.high_contrast, |c| c.border_1().border_color(rgb(t.ink)))
                .when(ready, |c| {
                    c.cursor_pointer()
                        .hover(move |s| {
                            if high_contrast {
                                s.border_color(rgb(hover))
                            } else {
                                s.bg(hover_fill)
                            }
                        })
                        .keyboard_focus(t)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.session.analyze_open_listed(index);
                            cx.notify();
                        }))
                })
                .when(!ready, |c| {
                    c.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                })
                .child(ui::icon_tile(
                    t,
                    "drive",
                    if ready { t.input } else { t.muted },
                ))
                .child(ui::two_line(
                    t,
                    ui::display_path_text(&label),
                    if ready {
                        match choice.capacity {
                            Some(devsweep_core::analysis::AnalyzeVolumeCapacityV1::Available {
                                total_bytes,
                                available_bytes,
                            }) => match locale {
                                copy::Locale::En => format!(
                                    "{} available of {}",
                                    ui::bytes(available_bytes),
                                    ui::bytes(total_bytes)
                                ),
                                copy::Locale::ZhCn => format!(
                                    "共 {}，可用 {}",
                                    ui::bytes(total_bytes),
                                    ui::bytes(available_bytes)
                                ),
                            },
                            _ => copy::pick(locale, "Capacity unavailable", "容量未知").to_string(),
                        }
                    } else {
                        crate::analyze_window::localized_error(
                            locale,
                            choice.error.as_deref().unwrap_or_default(),
                        )
                    },
                ))
                .when_some(
                    choice.capacity.and_then(|capacity| match capacity {
                        devsweep_core::analysis::AnalyzeVolumeCapacityV1::Available {
                            total_bytes,
                            available_bytes,
                        } if total_bytes > 0 => {
                            Some(1.0 - available_bytes as f32 / total_bytes as f32)
                        }
                        _ => None,
                    }),
                    |card, used| card.child(div().w(rems(3.)).child(ui::meter(t, used, t.input))),
                )
                .when(ready, |c| c.child(ui::icon("chevron-right", t.muted)));
            self.paged_row(
                card,
                &shell.filtered_row_ids(Mode::Analyze)[index],
                false,
                cx,
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_2)
            .child(overview)
            .when(roots.is_empty(), |col| {
                col.child(ui::empty_state(
                    t,
                    "drive",
                    copy::analyze_empty_title(locale),
                    copy::analyze_empty_detail(locale),
                ))
            })
            .child(ui::eyebrow(t, copy::pick(locale, "LOCATIONS", "位置")))
            .child(
                div()
                    .id("analyze-actions")
                    .role(gpui::Role::Group)
                    .aria_label(copy::mode_name(locale, "analyze"))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(ui::SPACE_3)
                    .children(cards),
            )
            .when(!roots.is_empty(), |col| {
                col.child(self.pager(t, "locations-page-up", "locations-page-down", cx))
            })
            .into_any_element()
    }

    fn analyze_detail(
        &self,
        t: &Theme,
        host: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let Some(window) = self.session.analyze_window() else {
            return div().into_any_element();
        };
        let snapshot = window.snapshot();
        if let Some(comparison) = &window.comparison {
            use devsweep_core::analysis::{
                AnalyzeCompleteness, AnalyzeDifference, AnalyzeEvidence,
            };
            let mut card = ui::card(t).gap(ui::SPACE_2).child(ui::card_header(
                t,
                copy::pick(locale, "Snapshot comparison", "快照对比"),
            ));
            match comparison {
                Err(code) => {
                    let message = match *code {
                        "analyze_unknown_volume" => copy::pick(
                            locale,
                            "A snapshot has unknown volume identity.",
                            "有一份快照的卷身份未知。",
                        ),
                        "analyze_different_volumes" => copy::pick(
                            locale,
                            "The snapshots belong to different volumes.",
                            "两份快照属于不同的卷。",
                        ),
                        "analyze_different_roots" => copy::pick(
                            locale,
                            "The snapshot roots differ.",
                            "两份快照的根目录不同。",
                        ),
                        "baseline_read_failed" => copy::pick(
                            locale,
                            "Could not read the baseline file.",
                            "无法读取基准文件。",
                        ),
                        _ => copy::pick(locale, "Invalid saved snapshot.", "保存的快照无效。"),
                    };
                    card = card.child(ui::muted(t, message));
                }
                Ok(report) => {
                    let summary = |s: &devsweep_core::analysis::SnapshotCoverage| match (
                        s.completeness,
                        s.root_evidence,
                    ) {
                        (AnalyzeCompleteness::Canceled, _) => {
                            copy::pick(locale, "canceled", "已取消")
                        }
                        (AnalyzeCompleteness::PartialBudget, _) => {
                            copy::pick(locale, "scan limit reached", "扫描达到上限")
                        }
                        (_, AnalyzeEvidence::Complete) => copy::pick(locale, "complete", "完整"),
                        _ => copy::pick(locale, "partial", "不完整"),
                    };
                    card = card.child(ui::muted(
                        t,
                        format!(
                            "{} {}  ·  {} {}",
                            copy::pick(locale, "Baseline", "基准"),
                            summary(&report.before),
                            copy::pick(locale, "Current", "当前"),
                            summary(&report.after)
                        ),
                    ));
                    for row in &report.rows {
                        let label = match row.change {
                            AnalyzeDifference::Added => copy::pick(locale, "Added", "新增"),
                            AnalyzeDifference::Removed => copy::pick(locale, "Removed", "消失"),
                            AnalyzeDifference::Changed => copy::pick(locale, "Changed", "大小变化"),
                            AnalyzeDifference::Incomparable => {
                                copy::pick(locale, "Not comparable", "不可比较")
                            }
                        };
                        let delta = row
                            .delta_bytes
                            .map(|n| format!("  {n:+} B"))
                            .unwrap_or_default();
                        card = card.child(ui::two_line(
                            t,
                            row.path.clone(),
                            format!("{label}{delta}"),
                        ));
                    }
                    if report.truncated {
                        card = card.child(ui::muted(
                            t,
                            copy::pick(
                                locale,
                                "More differences exist beyond the displayed limit.",
                                "差异超出显示上限。",
                            ),
                        ));
                    }
                    if report.rows.is_empty() {
                        card = card.child(ui::muted(
                            t,
                            copy::pick(
                                locale,
                                "No differences in the retained entries.",
                                "保留条目中没有差异。",
                            ),
                        ));
                    }
                }
            }
            return card
                .child(
                    ui::button(
                        t,
                        "analyze-close-comparison",
                        copy::pick(locale, "Return to folder", "返回文件夹"),
                        ButtonKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(w) = this.session.analyze_window_mut() {
                            w.dismiss_comparison();
                        }
                        cx.notify();
                    })),
                )
                .into_any_element();
        }
        let node = |id: u32| window.board().node(id);
        let selected = window.board().list_selection();
        let can_go_up = self.session.analyze_can_go_up();
        let largest = window.largest_active();
        let ranked = window.largest();
        let projection = window.projection();
        let wide = host.viewport_size().width >= host.rem_size() * 57.;
        let map_title = if largest {
            copy::pick(locale, "Largest files by size", "最大文件占用")
        } else {
            copy::analyze_treemap_title(locale)
        };
        let list_title = if largest {
            copy::pick(locale, "Largest files", "最大文件")
        } else {
            copy::analyze_list_title(locale)
        };
        let mut legend = [None; 7];
        let mut canvas = div()
            .id("analyze-treemap")
            .role(gpui::Role::Group)
            .aria_label(map_title)
            .relative()
            .w_full()
            .h(px(TREEMAP_H))
            .rounded(ui::RADIUS_ITEM)
            .overflow_hidden()
            .bg(t.control_fill.color());
        // Tile labels are rem sized, so their fit thresholds follow the text
        // scale while the map geometry stays in pixels.
        let text_scale = f32::from(self.session.text_scale()) / 100.0;
        for rect in window.treemap() {
            let child = node(rect.id).expect("mapped node");
            let id = child.id;
            let is_selected = window.board().is_checked(id);
            let size = observed_size(locale, child.bytes, child.evidence);
            let tile_label = child.clean_rule_id.as_ref().map_or_else(
                || child.name.clone(),
                |rule| format!("{} · {rule}", child.name),
            );
            let (color, label) = category(locale, child);
            legend[color] = Some(label);
            let hue = t.category(color);
            let tint = t.tint(hue, 0x40);
            let (w, h) = (rect.width, rect.height);
            let mut tile = div()
                .id(gpui::ElementId::named_usize("analyze-tile", id as usize))
                .accessibility_id(SharedString::from(format!("analyze-tile-{id}")))
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(format!(
                    "{label} · {tile_label} · {size}"
                )))
                .aria_selected(is_selected)
                .absolute()
                .left(gpui::relative(rect.x / TREEMAP_W))
                .top(px(rect.y))
                .w(gpui::relative(w / TREEMAP_W))
                .h(px(h))
                .rounded(ui::RADIUS_CHECK)
                .overflow_hidden()
                // Horizontal padding only: the smallest spacing step on all
                // four sides would leave a short tile no line height.
                .when(w >= 54.0 * text_scale, |tile| tile.px(ui::SPACE_1))
                .bg(t.tint(hue, if is_selected { 0x30 } else { 0x18 }))
                .when(w > 4. && h > 2., |tile| tile.border_1())
                .border_color(if selected == Some(id) {
                    rgb(t.input)
                } else if is_selected {
                    rgb(t.ink)
                } else {
                    rgb(hue)
                })
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(t.ink)))
                .keyboard_focus(t)
                .active(move |s| s.bg(tint))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, move |this, cx| {
                        this.activate_analyze_node(id, cx);
                    }),
                )
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    this.analyze_node_click(id, event, cx);
                }));
            tile = self.analyze_menu_target(tile, t, (id, true), host, cx);
            if w >= 54.0 * text_scale && h >= 22.0 * text_scale {
                tile = tile.child(
                    div()
                        .truncate()
                        .text_size(ui::TYPE_META)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(t.ink))
                        .child(SharedString::from(tile_label)),
                );
                if h >= 38.0 * text_scale {
                    tile = tile.child(
                        div()
                            .text_size(ui::TYPE_META)
                            .text_color(rgb(t.ink))
                            .child(SharedString::from(size)),
                    );
                }
            }
            canvas =
                canvas.child(self.reveal_target(tile, paging::FocusTarget::AnalyzeTile(id), cx));
        }
        // Size-ranked list.
        let mut list = div()
            .id("analyze-list")
            .track_scroll(&self.paging.rows)
            .role(gpui::Role::List)
            .aria_label(list_title)
            .max_h(rems(24.0))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        let shell = self.session.shell();
        let now = std::time::SystemTime::now();
        for key in shell.visible_row_ids(Mode::Analyze) {
            let child = node(key.parse().expect("snapshot node id")).expect("retained node");
            let id = child.id;
            let size = observed_size(locale, child.bytes, child.evidence);
            let unused = match devsweep_core::analysis::unused_days(child.last_accessed_ms, now) {
                Some(days) => match locale {
                    copy::Locale::En => format!("Unused: {days} d"),
                    copy::Locale::ZhCn => format!("{days} 天未访问"),
                },
                None => copy::pick(locale, "Last access unknown", "上次访问未知").to_owned(),
            };
            let name = if largest {
                window.display_path(id)
            } else {
                child.name.clone()
            };
            let face = window.board().face(id).unwrap_or(NodeFace::Present);
            let is_selected = window.board().is_checked(id);
            let (color, label) = category(locale, child);
            let icon = match child.kind {
                AnalyzeNodeKind::Directory => "folder",
                AnalyzeNodeKind::File => "rules",
                AnalyzeNodeKind::Reparse => "external",
            };
            let element_id = SharedString::from(format!("analyze-row-{id}"));
            let face_badge = match face {
                NodeFace::Present => None,
                NodeFace::Empty => Some((copy::analyze_face_label(locale, "empty"), Tone::Neutral)),
                NodeFace::Unreadable => Some((
                    copy::analyze_face_label(locale, "unreadable"),
                    Tone::Warning,
                )),
            };
            let drillable = child.kind == AnalyzeNodeKind::Directory;
            let row = ui::list_row(
                t,
                ElementId::Name(element_id.clone()),
                is_selected,
                shell.focused_row(Mode::Analyze) == Some(key.as_str()),
            )
            .accessibility_id(element_id)
            .aria_label(SharedString::from(format!(
                "{label} · {} {} {} {}",
                name,
                size,
                unused,
                copy::analyze_face_label(locale, face.as_str())
            )))
            .flex_shrink_0()
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    this.activate_analyze_node(id, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                this.analyze_node_click(id, event, cx);
            }))
            .child(
                ui::checkbox(t, is_selected, window.board().eligible(id))
                    .id(gpui::ElementId::named_usize("analyze-check", id as usize))
                    .accessibility_id(SharedString::from(format!("analyze-check-{id}")))
                    .role(gpui::Role::CheckBox)
                    .aria_label(SharedString::from(name.clone()))
                    .aria_toggled(if is_selected {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .when(window.board().eligible(id), |check| {
                        check
                            .keyboard_focus(t)
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, move |this, cx| {
                                    this.session.analyze_mark(id, false);
                                    cx.notify();
                                }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.session.analyze_mark(id, false);
                                cx.notify();
                            }))
                    })
                    .when(!window.board().eligible(id), |check| {
                        check.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                    }),
            )
            .child(ui::icon(icon, if drillable { t.input } else { t.muted }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(ui::TYPE_BODY).truncate().child(name))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(ui::SPACE_1)
                            .child(ui::legend_key(t, t.category(color), label))
                            .when_some(face_badge, |row, (text, tone)| {
                                row.child(ui::badge(t, text, tone))
                            })
                            .child(
                                div()
                                    .text_size(ui::TYPE_META)
                                    .text_color(rgb(t.muted))
                                    .child(unused),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .text_size(ui::TYPE_BODY)
                                    .font_features(ui::tabular_numerals())
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(size),
                            ),
                    )
                    .when_some(child.clean_rule_id.as_ref(), |row, rule| {
                        row.child(
                            ui::button(
                                t,
                                ElementId::named_usize("analyze-clean-handoff", id as usize),
                                copy::pick(locale, "Review in Clean", "前往清理审阅"),
                                ButtonKind::Ghost,
                            )
                            .aria_label(format!(
                                "{} · {rule}",
                                copy::pick(locale, "Review in Clean", "前往清理审阅")
                            ))
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, |this, cx| {
                                    this.session.analyze_open_clean();
                                    cx.notify();
                                }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.session.analyze_open_clean();
                                cx.notify();
                            })),
                        )
                    }),
            )
            .when(drillable, |row| {
                row.child(ui::icon("chevron-right", t.muted))
            });
            let row = self.analyze_menu_target(row, t, (id, false), host, cx);
            list = list.child(self.paged_row(row, key, true, cx));
        }

        let detail = selected.and_then(node).map(|chosen| {
            let path = window.display_path(chosen.id);
            let size = observed_size(locale, chosen.bytes, chosen.evidence);
            let (color, label) = category(locale, chosen);
            let reason = if chosen.clean_rule_id.is_some() {
                copy::pick(locale, "Start a new Clean review. No checks, plan or approval carry over.",
                    "请在清理中重新复核。勾选、计划和确认摘要不会沿用。")
            } else if chosen.id == 0 {
                copy::pick(locale, "The scan root is read-only.", "扫描根目录只可查看。")
            } else if chosen.kind == AnalyzeNodeKind::Reparse {
                copy::pick(locale, "Links are not followed or moved.", "不跟随或移动重解析点。")
            } else if chosen.evidence != AnalyzeEvidence::Complete {
                copy::pick(locale, "Incomplete evidence. Rescan before selecting.", "证据不完整，重新扫描后再选择。")
            } else if !window.board().eligible(chosen.id) {
                copy::pick(locale, "Contains Clean-managed items. Review them in Clean.", "包含清理管辖的项目，请前往清理复核。")
            } else {
                copy::pick(locale, "Preview checks protection and overlapping paths. Protected items cannot be moved.",
                    "预览会核对保护和路径重叠。受保护项不能移动。")
            };
            let mut card = div().id("analyze-selection")
                .accessibility_id("analyze-selection")
                .role(gpui::Role::Group)
                .aria_label(format!("{label} · {path} · {size} · {reason}"))
                .flex().flex_col().min_w_0().gap(ui::SPACE_1)
                .child(div().flex().items_center().gap(ui::SPACE_1).flex_wrap()
                    .child(ui::legend_key(t, t.category(color), label))
                    .child(div().font_features(ui::tabular_numerals()).child(size)))
                .child(div().text_size(ui::TYPE_BODY).child(path))
                .child(ui::muted(t, reason));
            if let Some(rule) = chosen.clean_rule_id.as_deref() {
                card = card.child(ui::muted(t, rule.to_owned())).child(
                    ui::button(
                        t,
                        "analyze-clean-review",
                        copy::pick(locale, "Review in Clean", "前往清理审阅"),
                        ButtonKind::Secondary,
                    )
                    .accessibility_id("analyze-clean-review")
                    .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, |this, cx| {
                        this.session.analyze_open_clean();
                        cx.notify();
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.analyze_open_clean();
                        cx.notify();
                    })),
                );
            }
            if let Some(result) = window.explanation(chosen.id) {
                card = card.child(match result {
                    Ok(explained) => {
                        let class =
                            copy::analyze_class_label(locale, &format!("{:?}", explained.class));
                        let owner_count = explained.lock.owners.len();
                        let label = match locale {
                            copy::Locale::En => {
                                format!("{class} · {owner_count} observed lock owners")
                            }
                            copy::Locale::ZhCn => {
                                format!("{class} · 检测到 {owner_count} 个占用进程")
                            }
                        };
                        ui::muted(
                            t,
                            if explained.lock.supported {
                                label
                            } else {
                                class.to_string()
                            },
                        )
                    }
                    Err(error) => {
                        ui::muted(t, crate::analyze_window::localized_error(locale, error))
                    }
                });
            }
            card
        });
        let list_card = ui::card(t)
            .min_w_0()
            .gap(ui::SPACE_1)
            .when(wide, |card| card.w(gpui::relative(0.48)).flex_shrink_0())
            .when(!wide, |card| card.w_full())
            .child(ui::card_header(t, list_title))
            .when(largest, |card| {
                card.child(ui::muted(
                    t,
                    match locale {
                        copy::Locale::En => format!(
                            "Across the snapshot: {} of {} files at least {} (limit {}).",
                            ranked.files.len(),
                            ranked.matching_files,
                            ui::bytes(ranked.min_bytes),
                            ranked.limit
                        ),
                        copy::Locale::ZhCn => format!(
                            "整个快照中至少 {} 的文件：显示 {} / {} 项（上限 {}）。",
                            ui::bytes(ranked.min_bytes),
                            ranked.files.len(),
                            ranked.matching_files,
                            ranked.limit
                        ),
                    },
                ))
            })
            .when(largest && projection.ids.is_empty(), |card| {
                card.child(ui::muted(
                    t,
                    copy::pick(locale, "No matching files", "没有符合条件的文件"),
                ))
            })
            .child(list)
            .child(self.pager(t, "analyze-page-up", "analyze-page-down", cx));
        let map_card = ui::card(t)
            .min_w_0()
            .gap(ui::SPACE_2)
            .when(wide, |card| card.flex_1())
            .when(!wide, |card| card.w_full())
            .children(detail)
            .child(ui::card_header(t, map_title))
            .child({
                let coverage = SharedString::from(map_coverage(locale, projection));
                ui::muted(t, coverage.clone())
                    .id("analyze-map-coverage")
                    .accessibility_id("analyze-map-coverage")
                    .role(gpui::Role::Status)
                    .aria_label(coverage)
                    .font_features(ui::tabular_numerals())
            })
            .when(!projection.cells.is_empty(), |card| {
                card.child(div().flex().flex_wrap().gap(ui::SPACE_2).children(
                    legend.into_iter().enumerate().filter_map(|(color, label)| {
                        label.map(|label| ui::legend_key(t, t.category(color), label))
                    }),
                ))
                .child(canvas)
            });
        let complete = ranked.scan_complete();
        let location = SharedString::from(if largest {
            window.display_path(0)
        } else {
            window.breadcrumb()
        });
        div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_3)
            .child(
                div()
                    .id("analyze-location")
                    .accessibility_id("analyze-location")
                    .role(gpui::Role::Group)
                    .aria_label(location.clone())
                    .min_w_0()
                    .text_size(ui::TYPE_BODY)
                    .child(location),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(ui::SPACE_2)
                    .children(
                        [
                            (false, copy::pick(locale, "Folder", "文件夹")),
                            (true, copy::pick(locale, "Largest files", "最大文件")),
                        ]
                        .into_iter()
                        .map(|(show, label)| {
                            ui::button(
                                t,
                                if show {
                                    "analyze-largest"
                                } else {
                                    "analyze-folder"
                                },
                                label,
                                if show == largest {
                                    ButtonKind::Secondary
                                } else {
                                    ButtonKind::Ghost
                                },
                            )
                            .accessibility_id(if show {
                                "analyze-largest"
                            } else {
                                "analyze-folder"
                            })
                            .aria_selected(show == largest)
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, move |this, cx| {
                                    this.session.analyze_show_largest(show);
                                    this.paging.request_focus = true;
                                    cx.notify();
                                }),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.session.analyze_show_largest(show);
                                    this.paging.request_focus = true;
                                    cx.notify();
                                },
                            ))
                        }),
                    )
                    .when(can_go_up && !largest, |row| {
                        row.child(
                            ui::icon_button(
                                t,
                                "analyze-up",
                                "chevron-left",
                                copy::pick(locale, "Up", "上一级"),
                                ButtonKind::Ghost,
                            )
                            .accessibility_id("analyze-up")
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, |this, cx| {
                                    this.paging.request_focus = this.session.analyze_go_up();
                                    cx.notify();
                                }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.paging.request_focus = this.session.analyze_go_up();
                                cx.notify();
                            })),
                        )
                    })
                    .child(ui::badge(
                        t,
                        if complete {
                            copy::pick(locale, "Scan complete", "扫描完成")
                        } else {
                            copy::pick(locale, "Partial snapshot", "快照不完整")
                        },
                        Tone::Neutral,
                    ))
                    .child(ui::muted(
                        t,
                        match locale {
                            copy::Locale::En => format!(
                                "{} nodes retained, including the root",
                                snapshot.nodes.len()
                            ),
                            copy::Locale::ZhCn => {
                                format!("快照保留 {} 个节点（含根目录）", snapshot.nodes.len())
                            }
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .when(wide, |d| d.flex_row())
                    .when(!wide, |d| d.flex_col())
                    .gap(ui::SPACE_3)
                    .child(list_card)
                    .child(map_card),
            )
            .into_any_element()
    }

    fn analyze_node_click(&mut self, id: u32, event: &gpui::ClickEvent, cx: &mut Context<Self>) {
        let mods = event.modifiers();
        if !mods.control && !mods.shift {
            self.activate_analyze_node(id, cx);
            return;
        }
        self.session.analyze_mark(id, mods.shift);
        self.paging.request_focus = true;
        cx.notify();
    }

    fn activate_analyze_node(&mut self, id: u32, cx: &mut Context<Self>) {
        self.session
            .activate_mode_row(Mode::Analyze, id.to_string());
        self.paging.request_focus = true;
        cx.notify();
    }

    fn analyze_footer(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let window = self
            .session
            .analyze_window()
            .filter(|w| w.comparison.is_none());
        let label = window.map(|w| {
            let count = w.board().checked_count();
            let bytes = ui::bytes(w.board().selected_bytes());
            match locale {
                copy::Locale::En => format!("{count} selected · {bytes}"),
                copy::Locale::ZhCn => format!("已选 {count} 项 · {bytes}"),
            }
        });
        let cancel = self.session.analyze_cancel_generation();
        let can_preview = cancel.is_none()
            && !self.session.analyze_moving()
            && self.session.analyze_scanning().is_none()
            && window.is_some_and(|w| !w.stale() && w.board().checked_count() > 0);
        let armed = window.is_some_and(|w| w.recycle_digest().is_some());
        ui::overlay(t)
            .p(ui::SPACE_2)
            .gap(ui::SPACE_1)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(ui::SPACE_2)
                    .child(
                        div()
                            .flex_1()
                            .font_features(ui::tabular_numerals())
                            .children(label),
                    )
                    .when(can_preview, |bar| {
                        bar.child(
                            ui::button(
                                t,
                                "analyze-preview-recycle",
                                copy::pick(locale, "Preview Recycle Bin move", "预览移到回收站"),
                                ButtonKind::Primary,
                            )
                            .accessibility_id("analyze-preview-recycle")
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, |this, cx| {
                                    this.session.analyze_preview_recycle();
                                    cx.notify();
                                }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.session.analyze_preview_recycle();
                                cx.notify();
                            })),
                        )
                    })
                    .when(armed, |bar| {
                        bar.child(self.confirmation_button(
                            t,
                            "analyze-confirm-recycle",
                            copy::clean_confirm_action(locale),
                            ButtonKind::Danger,
                            cx,
                        ))
                    })
                    .when_some(cancel, |bar, generation| {
                        bar.child(
                            ui::button(
                                t,
                                ("analyze-cancel-recycle", generation),
                                copy::clean_cancel_action(locale),
                                ButtonKind::Ghost,
                            )
                            .accessibility_id("analyze-cancel-recycle")
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, move |this, cx| {
                                    this.session.analyze_cancel_recycle(generation);
                                    cx.notify();
                                }),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.session.analyze_cancel_recycle(generation);
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
            .when_some(self.session.analyze_recycle_status(), |bar, line| {
                let status = SharedString::from(line.to_owned());
                bar.child(
                    div()
                        .id("analyze-recycle-status")
                        .accessibility_id("analyze-recycle-status")
                        .role(gpui::Role::Status)
                        .aria_label(status.clone())
                        .max_h(rems(5.0))
                        .overflow_y_scroll()
                        .child(ui::muted(t, status)),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmeasured_snapshot_has_no_byte_denominator_in_either_locale() {
        let view = crate::analyze::Projection::new(std::iter::empty());
        for (locale, explanation) in [
            (copy::Locale::En, "No positive"),
            (copy::Locale::ZhCn, "没有正数"),
        ] {
            let caption = map_coverage(locale, &view);
            assert!(caption.contains(explanation), "{caption}");
            assert!(!caption.contains("0 B"), "{caption}");
        }
    }

    #[test]
    fn observed_sizes_distinguish_zero_unknown_and_lower_bound_in_both_languages() {
        for (locale, unknown, minimum) in [
            (copy::Locale::En, "Size unknown", "At least"),
            (copy::Locale::ZhCn, "容量未知", "至少"),
        ] {
            assert_eq!(observed_size(locale, 0, AnalyzeEvidence::Unknown), unknown);
            assert_eq!(
                observed_size(locale, 0, AnalyzeEvidence::Complete),
                ui::bytes(0)
            );
            assert_eq!(
                observed_size(locale, 42, AnalyzeEvidence::Incomplete),
                format!("{minimum} {}", ui::bytes(42))
            );
        }
    }

    #[test]
    fn analyze_menu_shortcuts_win_over_shell_f10_and_escape() {
        let mut keymap = gpui::Keymap::new(vec![
            KeyBinding::new("f10", MenuToggle, None),
            KeyBinding::new("escape", Back, None),
        ]);
        keymap.add_bindings(menu_bindings());
        let action = |context: &str, key: &str| {
            let (bindings, pending) = keymap.bindings_for_input(
                &[gpui::Keystroke::parse(key).unwrap()],
                &[gpui::KeyContext::parse(context).unwrap()],
            );
            assert!(!pending);
            bindings[0].action().name().to_string()
        };
        for key in ["menu", "shift-f10"] {
            assert_eq!(action("AnalyzeNode", key), AnalyzeContextMenu.name());
        }
        assert_eq!(
            action("ShellRoot AnalyzeMenu", "escape"),
            AnalyzeMenuClose.name()
        );
        assert_eq!(action("ShellRoot", "escape"), Back.name());
        assert_eq!(action("ShellRoot", "f10"), MenuToggle.name());
    }
}
