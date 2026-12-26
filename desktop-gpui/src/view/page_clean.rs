//! Clean page: landing, scope choice, progress, review, results, and the AI
//! tools subview. Every control calls an existing session action; nothing here
//! scans, previews, or moves files by itself.

use super::*;

mod review;
use review::action;

/// Disk map canvas size for the designed review.
const MAP_WIDTH: f32 = 640.0;
const MAP_HEIGHT: f32 = 260.0;

pub(super) const SCOPES: [CleanScope; 4] = [
    CleanScope::Project,
    CleanScope::Global,
    CleanScope::All,
    CleanScope::Downloads,
];

fn preview_status(
    t: &Theme,
    locale: copy::Locale,
    id: &'static str,
    ready: bool,
    digest_line: String,
) -> gpui::Stateful<gpui::Div> {
    let (tone, label) = if ready {
        (Tone::Success, digest_line)
    } else {
        (
            Tone::Warning,
            copy::clean_outcome_stale_preview(locale).to_owned(),
        )
    };
    ui::banner(t, tone, label.clone())
        .id(id)
        .role(gpui::Role::Status)
        .aria_label(label)
}

impl ShellView {
    pub(super) fn clean_page(
        &mut self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if self.session.clean_ai().open() {
            return self.clean_ai_page(t, cx);
        }
        let locale = self.session.locale();
        let phase = self.session.clean_workbench().phase();
        let ai = ui::icon_button(
            t,
            "clean-ai-open",
            "sparkle",
            copy::clean_ai_open_action(locale),
            ButtonKind::Ghost,
        )
        .accessibility_id("clean-ai-open")
        .on_click(cx.listener(|this, _, _, cx| this.clean_ai_open(cx)))
        .on_a11y_action(
            gpui::AccessibleAction::Click,
            on_view_a11y(cx, |this, cx| this.clean_ai_open(cx)),
        );
        if phase == CleanPhase::Landing {
            return self.clean_landing(t, ai, cx);
        }
        // Reserve chrome, scope, toolbar and actions; the row viewport uses the
        // remaining height. Short lists stay compact and long lists scroll.
        let wide = window.viewport_size().width >= window.rem_size() * 60.0;
        let row_height = (window.viewport_size().height - window.rem_size() * 24.0)
            .max(window.rem_size() * 10.0);
        let mut page = div().flex().flex_col().gap(ui::SPACE_3);
        let isolated = self.session.isolated_clean_scene();
        let counting = isolated && self.session.clean_workbench().native_fixture().is_none();
        if counting {
            page = page.child(ui::banner(
                t,
                Tone::Info,
                copy::pick(
                    locale,
                    "Synthetic projects · counts only, no files will move",
                    "合成项目演练 · 只计数，不移动文件",
                ),
            ));
        }
        let mut actions = if isolated {
            Vec::new()
        } else {
            vec![ui::any(ai)]
        };
        if matches!(
            phase,
            CleanPhase::Found | CleanPhase::AllClean | CleanPhase::Completed | CleanPhase::Failed
        ) && !isolated
            && !(phase == CleanPhase::Found && self.session.clean_workbench().reviewing())
        {
            if self
                .session
                .clean_workbench()
                .selected_scope()
                .uses_projects()
            {
                actions.push(ui::any(
                    ui::icon_button(
                        t,
                        "clean-root-choose",
                        "folder",
                        copy::pick(locale, "Edit folders", "修改文件夹"),
                        ButtonKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.clean_edit_folders(cx)))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| this.clean_edit_folders(cx)),
                    ),
                ));
            }
            actions.push(ui::any(
                ui::icon_button(
                    t,
                    "clean-retry",
                    "refresh",
                    copy::clean_retry_action(locale),
                    ButtonKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| this.clean_retry(cx)))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, Self::clean_retry),
                ),
            ));
        }
        if phase == CleanPhase::Found && !self.session.clean_workbench().reviewing() {
            actions.push(ui::any(action(
                t,
                "clean-review-results",
                copy::clean_review_action(locale),
                ButtonKind::Primary,
                cx,
                |this, cx| {
                    this.session.clean_begin_review();
                    cx.notify();
                },
            )));
        }
        let is_scanning = phase == CleanPhase::Scanning;
        if self.was_clean_scanning != is_scanning {
            self.paging.page.set_offset(gpui::point(px(0.), px(0.)));
            if !is_scanning && window.focused(cx).is_none() {
                window.focus(&self.focus_handle, cx);
            }
        }
        self.was_clean_scanning = is_scanning;
        if phase == CleanPhase::Scanning {
            self.session
                .clean_observe_scan_scroll(f32::from(self.paging.page.offset().y));
            let has_preview = self
                .session
                .clean_workbench()
                .live_preview()
                .is_some_and(|preview| preview.total_count > 0);
            if has_preview {
                let pinned = self.session.clean_workbench().scan_scroll().pinned_to_top();
                actions.push(ui::any(
                    ui::button(
                        t,
                        "clean-preview-back-to-top",
                        copy::clean_scan_back_to_top(locale),
                        if pinned {
                            ButtonKind::Ghost
                        } else {
                            ButtonKind::Secondary
                        },
                    )
                    .accessibility_id("clean-preview-back-to-top")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.clean_scan_back_to_top();
                        this.paging.page.set_offset(gpui::point(px(0.), px(0.)));
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| {
                            this.session.clean_scan_back_to_top();
                            this.paging.page.set_offset(gpui::point(px(0.), px(0.)));
                            cx.notify();
                        }),
                    ),
                ));
            }
        }
        let figure = None;
        let status = clean_phase_line(&self.session).map(|status| {
            if phase != CleanPhase::Scanning && self.session.clean_workbench().global_omitted() {
                format!("{status} · {}", copy::clean_global_omitted(locale))
            } else {
                status
            }
        });
        let bar = page_bar_on_field(t, status, figure, actions);
        let footer = (phase == CleanPhase::Found && self.session.clean_workbench().reviewing())
            .then(|| self.clean_action_bar(t, cx));
        if !counting && !matches!(phase, CleanPhase::Scanning | CleanPhase::Cleaning) {
            page = page.child(self.clean_scope_tabs(t, cx));
        }
        page = page.children(self.shared_notices(t));
        page = page.children(self.clean_context_banners(t, cx));
        let body = match phase {
            CleanPhase::Landing => unreachable!("setup has its own scroll frame"),
            CleanPhase::Scanning => {
                let animated = self.clean_scan_motion_allowed(window);
                self.clean_scanning_view(t, wide, animated, cx)
            }
            CleanPhase::Cleaning => self.clean_progress(t, cx),
            CleanPhase::Found if self.session.clean_workbench().reviewing() => {
                self.clean_rows_card(t, row_height, wide, cx)
            }
            CleanPhase::Found => self.clean_review(t, cx),
            CleanPhase::AllClean => ui::any(ui::paper(t).child(ui::empty_state(
                t,
                "check-circle",
                copy::clean_phase_all_clean(locale),
                copy::pick(
                    locale,
                    "Nothing in the chosen scope needs review right now.",
                    "所选范围内目前没有需要审阅的项目。",
                ),
            ))),
            CleanPhase::Completed => self.clean_result_card(t, cx),
            CleanPhase::Failed if self.session.clean_workbench().execution().is_some() => {
                self.clean_result_card(t, cx)
            }
            CleanPhase::Failed => self.clean_failed(t),
        };
        scrollable_frame(
            bar,
            page.child(body).into_any_element(),
            footer,
            Some(&self.paging.page),
        )
    }

    /// Root, protection, outcome and failure banners for the Clean workflow.
    fn clean_context_banners(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let locale = self.session.locale();
        let workbench = self.session.clean_workbench();
        let mut banners = Vec::new();
        if workbench.native_fixture().is_some() {
            banners.push(ui::any(ui::notice(
                t,
                Tone::Warning,
                copy::clean_fixture_notice(locale),
            )));
        }
        if let Some(notice) = self.session.clean_outcome() {
            let tone = match notice {
                CleanOutcomeNotice::TrashReported | CleanOutcomeNotice::Empty => Tone::Success,
                CleanOutcomeNotice::Failed | CleanOutcomeNotice::Unavailable => Tone::Danger,
                CleanOutcomeNotice::Canceled => Tone::Neutral,
                _ => Tone::Warning,
            };
            banners.push(ui::any(ui::notice(
                t,
                tone,
                clean_outcome_line(locale, notice),
            )));
        }
        if workbench.root_session_only() {
            banners.push(ui::any(ui::notice(
                t,
                Tone::Info,
                copy::clean_root_session_only(locale),
            )));
        }
        banners.extend(self.protection_feedback(t, cx));
        banners
    }

    fn clean_edit_folders(&mut self, cx: &mut Context<Self>) {
        self.session.clean_edit_folders();
        self.paging.page.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    fn clean_landing(
        &self,
        t: &Theme,
        ai: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let workbench = self.session.clean_workbench();
        let scope = workbench.selected_scope();
        let project = scope.uses_projects();
        let roots = self.session.shell().scan_roots();
        let confirming = workbench.prompt() == CleanLandingPrompt::ConfirmGlobal;
        let detail = copy::clean_scope_detail(locale, scope.id());
        let selection =
            SharedString::from(copy::clean_landing_status(locale, project, roots.len()));
        let mut setup = ui::paper(t)
            .w_full()
            .max_w(rems(44.0))
            .p(ui::SPACE_4)
            .gap(ui::SPACE_2)
            .child(
                ui::card_header(t, copy::clean_scope_prompt(locale))
                    .flex_wrap()
                    .child(
                        ui::muted(t, selection.clone())
                            .id("clean-setup-status")
                            .accessibility_id("clean-setup-status")
                            .role(gpui::Role::Status)
                            .aria_label(selection)
                            .font_features(ui::tabular_numerals()),
                    ),
            )
            .child(self.clean_scope_tabs(t, cx))
            .when(!confirming, |sheet| {
                sheet.child(
                    ui::muted(t, detail)
                        .id("clean-scope-detail")
                        .accessibility_id("clean-scope-detail")
                        .role(gpui::Role::Status)
                        .aria_label(detail),
                )
            })
            .children(self.shared_banners(t));
        if project {
            if let Some(notice) = self.session.root_notice() {
                use crate::shell::RootNotice;
                let text = match notice {
                    RootNotice::Invalid => copy::pick(
                        locale,
                        "Cannot use this folder. Choose an existing folder without links or junctions.",
                        "无法使用该文件夹。请选择已存在且不含链接或联接点的文件夹。",
                    ),
                    RootNotice::Reloaded => copy::pick(
                        locale,
                        "The saved folders changed elsewhere. Review the reloaded list and try again.",
                        "其他程序修改了已保存的文件夹。请核对重新加载的列表后重试。",
                    ),
                    RootNotice::CheckFailed => copy::pick(
                        locale,
                        "Could not check the saved folders. Verify the paths before scanning.",
                        "无法检查已保存的文件夹。扫描前请核对路径。",
                    ),
                };
                setup = setup.child(ui::banner(t, Tone::Warning, text));
            }
            if workbench.root_session_only() {
                setup = setup.child(ui::banner(
                    t,
                    Tone::Info,
                    copy::clean_root_session_only(locale),
                ));
            }
            if !roots.is_empty() {
                setup = setup.child(
                    div()
                        .id("clean-project-roots")
                        .flex()
                        .flex_col()
                        .gap(ui::SPACE_1)
                        .children(roots.iter().enumerate().map(|(index, root)| {
                            self.clean_setup_root(t, index, root, confirming, cx)
                        })),
                );
            }
        }
        let actions = if confirming {
            self.clean_global_confirm(t, cx)
        } else {
            self.clean_setup_actions(t, cx)
        };
        setup =
            setup.child(self.reveal_section(div().id("clean-setup-actions").child(actions), cx));
        if workbench.prompt() == CleanLandingPrompt::RootRequired
            && !workbench.suggestions().is_empty()
        {
            setup = setup.child(self.clean_root_picker(t, cx));
        }
        setup = setup.children(self.protection_feedback(t, cx));
        if workbench.native_fixture().is_some() {
            setup = setup.child(ui::banner(
                t,
                Tone::Warning,
                copy::clean_fixture_notice(locale),
            ));
        }
        let column = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(ui::SPACE_3)
            .py(ui::SPACE_3)
            .child(setup)
            .when(!confirming, |column| {
                column.child(self.reveal_section(ai, cx))
            });
        div()
            .id("page-scroll")
            .track_scroll(&self.paging.page)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(column)
            .into_any_element()
    }

    fn clean_setup_root(
        &self,
        t: &Theme,
        index: usize,
        root: &str,
        confirming: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let path = SharedString::from(ui::display_path_text(root));
        let mut row = div()
            .id(ElementId::named_usize("clean-saved-root", index))
            .flex()
            .items_center()
            .gap(ui::SPACE_1)
            .min_w_0()
            .child(ui::icon("folder", t.input))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(ui::TYPE_BODY)
                    .child(path.clone()),
            );
        if !confirming {
            let current = SharedString::from(root.to_owned());
            let change = current.clone();
            let invoke_change = current.clone();
            let remove = current.clone();
            let change_label = copy::pick(locale, "Change", "更换");
            let remove_label = copy::pick(locale, "Remove", "移除");
            row = row
                .child(
                    ui::button(
                        t,
                        ElementId::named_usize("clean-root-change", index),
                        change_label,
                        ButtonKind::Secondary,
                    )
                    .aria_label(format!("{change_label}: {path}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.clean_pick_root(Some(change.clone()), cx)
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.clean_pick_root(Some(invoke_change.clone()), cx)
                        }),
                    ),
                )
                .child(
                    ui::button(
                        t,
                        ElementId::named_usize("clean-root-remove", index),
                        remove_label,
                        ButtonKind::Ghost,
                    )
                    .aria_label(format!("{remove_label}: {path}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.clean_edit_scan_root(&remove, None);
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.session.clean_edit_scan_root(&current, None);
                            cx.notify();
                        }),
                    ),
                );
        }
        ui::card(t)
            .p(ui::SPACE_2)
            .gap(ui::SPACE_1)
            .child(self.reveal_section(row, cx))
            .when(self.session.root_unavailable(root), |card| {
                card.child(ui::banner(
                    t,
                    Tone::Warning,
                    copy::pick(
                        locale,
                        "Folder unavailable. Reconnect it, change it or remove it from the list.",
                        "文件夹不可用。请重新连接、更换文件夹或从列表中移除。",
                    ),
                ))
            })
            .into_any_element()
    }

    fn clean_setup_actions(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let scope = self.session.clean_workbench().selected_scope();
        let choose = scope.uses_projects() && self.session.shell().scan_roots().is_empty();
        let mut row = div().flex().flex_wrap().items_center().gap(ui::SPACE_1);
        if !choose {
            let label = match scope {
                CleanScope::Project | CleanScope::All => copy::pick(locale, "Scan", "扫描"),
                CleanScope::Downloads => copy::pick(locale, "Review installers", "审阅安装包"),
                CleanScope::Global => copy::pick(locale, "Review access…", "确认扫描范围…"),
            };
            row = row.child(
                ui::icon_button(t, "clean-scan-primary", "play", label, ButtonKind::Primary)
                    .accessibility_id("clean-scan-primary")
                    .on_click(cx.listener(|this, _, _, cx| this.clean_start_scope(cx)))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| this.clean_start_scope(cx)),
                    ),
            );
        }
        if scope.uses_projects() {
            let (label, kind) = if choose {
                (copy::clean_root_choose(locale), ButtonKind::Primary)
            } else {
                (
                    copy::pick(locale, "Add folder…", "添加文件夹…"),
                    ButtonKind::Secondary,
                )
            };
            row = row.child(
                ui::icon_button(t, "clean-root-choose", "folder", label, kind)
                    .accessibility_id("clean-root-choose")
                    .on_click(cx.listener(|this, _, _, cx| this.clean_pick_root(None, cx)))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| this.clean_pick_root(None, cx)),
                    ),
            );
        }
        if scope == CleanScope::All && !choose {
            let include = |this: &mut Self, cx: &mut Context<Self>| {
                this.session.clean_request_global_confirmation();
                cx.notify();
            };
            row = row.child(
                ui::button(
                    t,
                    "clean-include-global",
                    copy::clean_include_global(locale),
                    ButtonKind::Secondary,
                )
                .accessibility_id("clean-include-global")
                .on_click(cx.listener(move |this, _, _, cx| include(this, cx)))
                .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, include)),
            );
        }
        row.into_any_element()
    }

    /// Moving focus is not a scope edit: only activation can retire a preview.
    fn step_scope_focus(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.scope_focus.iter().position(|f| f.is_focused(window)) else {
            cx.propagate();
            return;
        };
        let n = SCOPES.len();
        let next = if forward { index + 1 } else { index + n - 1 } % n;
        window.focus(&self.scope_focus[next], cx);
        window.dispatch_action(Box::new(RevealCleanFocus), cx);
    }

    fn clean_scope_tabs(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let selected = self.session.clean_workbench().selected_scope();
        let tabs = self
            .reveal_section(ui::segmented(t).id("clean-scopes"), cx)
            .role(gpui::Role::TabList)
            .aria_label(copy::clean_scope_prompt(locale))
            .key_context("CleanScopes")
            .on_action(cx.listener(|this, _: &FocusPrevScope, window, cx| {
                this.step_scope_focus(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusNextScope, window, cx| {
                this.step_scope_focus(true, window, cx);
            }))
            .children(
                SCOPES
                    .into_iter()
                    .zip(&self.scope_focus)
                    .map(|(scope, focus)| {
                        let (id, label) = match scope {
                            CleanScope::Project => {
                                ("clean-scope-project", copy::clean_scope_project(locale))
                            }
                            CleanScope::Global => {
                                ("clean-scope-global", copy::clean_scope_global(locale))
                            }
                            CleanScope::All => ("clean-scope-all", copy::clean_scope_all(locale)),
                            CleanScope::Downloads => (
                                "clean-scope-downloads",
                                copy::pick(locale, "Downloads", "下载目录"),
                            ),
                        };
                        ui::segment(t, id, label, selected == scope)
                            .track_focus(focus)
                            .relative()
                            .when(selected == scope, |tab| {
                                tab.child(
                                    div()
                                        .absolute()
                                        .bottom(px(3.))
                                        .left(gpui::relative(0.34))
                                        .right(gpui::relative(0.34))
                                        .h(px(2.))
                                        .rounded_full()
                                        .bg(gpui::rgb(t.input)),
                                )
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.clean_scope(scope, cx)),
                            )
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, move |this, cx| this.clean_scope(scope, cx)),
                            )
                    }),
            );
        div().flex().child(tabs).into_any_element()
    }

    fn clean_root_picker(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let rows = self
            .session
            .clean_workbench()
            .suggestions()
            .iter()
            .enumerate()
            .map(|(index, root)| {
                let label = root.display().to_string();
                let shown = ui::display_path(root);
                let root = root.clone();
                let click = root.clone();
                ui::list_row(
                    t,
                    ElementId::Name(SharedString::from(format!("clean-root-suggestion-{index}"))),
                    false,
                    false,
                )
                .role(gpui::Role::Button)
                .aria_label(label)
                .on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.clean_pick_suggestion(click.clone(), cx)
                    }),
                )
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, move |this, cx| {
                        this.clean_pick_suggestion(root.clone(), cx)
                    }),
                )
                .child(ui::icon("folder", t.input))
                .child(div().flex_1().min_w_0().child(shown))
                .child(ui::icon("chevron-right", t.muted))
            });
        div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_1)
            .child(ui::muted(t, copy::clean_root_suggestions(locale)))
            .children(rows)
            .into_any_element()
    }

    fn clean_global_confirm(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let back = |this: &mut Self, cx: &mut Context<Self>| {
            this.session.clean_cancel_prompt();
            cx.notify();
        };
        let action = if self.session.clean_workbench().selected_scope() == CleanScope::All {
            copy::pick(
                locale,
                "Scan projects and global caches",
                "扫描项目和全局缓存",
            )
        } else {
            copy::clean_global_scan_action(locale)
        };
        div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_2)
            .child(ui::banner(
                t,
                Tone::Info,
                copy::clean_global_confirm(locale),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(ui::SPACE_1)
                    .child(
                        ui::button(
                            t,
                            "clean-global-back",
                            copy::back_label(locale),
                            ButtonKind::Ghost,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| back(this, cx)))
                        .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, back)),
                    )
                    .child(
                        ui::icon_button(
                            t,
                            "clean-global-confirm",
                            "play",
                            action,
                            ButtonKind::Primary,
                        )
                        .accessibility_id("clean-global-confirm")
                        .on_click(cx.listener(|this, _, _, cx| this.clean_confirm_global(cx)))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, |this, cx| this.clean_confirm_global(cx)),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn clean_scanning_view(
        &self,
        t: &Theme,
        wide: bool,
        animated: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use crate::clean_workbench::{CleanScanStage, CleanScanStageStatus};
        use devsweep_core::model::RiskLevel;

        let locale = self.session.locale();
        let workbench = self.session.clean_workbench();
        let canceling = workbench.scan_cancel_requested();
        // The fixed page status already announces phase, count and cancellation.
        let title = copy::pick(locale, "Capacity estimates", "容量估算");
        let live = workbench.live_preview();
        let found = workbench.found_so_far();
        let has_items = live.is_some_and(|preview| preview.total_count > 0);
        let stages = workbench.scan_stages();
        let active_stage_label = stages
            .iter()
            .find(|entry| {
                matches!(
                    entry.status,
                    CleanScanStageStatus::Active | CleanScanStageStatus::Canceling
                )
            })
            .map(|entry| {
                let key = match entry.stage {
                    CleanScanStage::Projects => "projects",
                    CleanScanStage::Global => "global",
                    CleanScanStage::Downloads => "downloads",
                };
                copy::clean_scan_stage_name(locale, key)
            })
            .unwrap_or_else(|| copy::clean_scope_project(locale));

        let (verified_val, verified_detail) = match live {
            Some(preview) => preview.verified_metric(locale),
            None => (
                "—".to_string(),
                copy::pick(locale, "Awaiting discoveries", "等待发现目标").to_string(),
            ),
        };
        let (partial_val, partial_detail) = match live {
            Some(preview) => preview.partial_unknown_metric(locale),
            None => (
                "—".to_string(),
                copy::pick(locale, "Awaiting discoveries", "等待发现目标").to_string(),
            ),
        };
        let found_val = found.to_string();
        let found_detail = if found == 0 {
            copy::pick(locale, "Awaiting discoveries", "等待发现目标")
        } else {
            active_stage_label
        };

        let metric_well = |id: &'static str, label: &'static str, value: String, detail: String| {
            let accessible = format!("{label}: {value} · {detail}");
            div()
                .id(id)
                .accessibility_id(id)
                .role(gpui::Role::Status)
                .aria_label(accessible)
                .flex_1()
                .min_w(rems(9.5))
                .p(ui::SPACE_2)
                .rounded(ui::RADIUS_WELL)
                .bg(t.well.color())
                .when(t.high_contrast, |d| d.border_1().border_color(rgb(t.ink)))
                .flex()
                .flex_col()
                .gap(ui::SPACE_1)
                .child(ui::eyebrow(t, label))
                .child(
                    div()
                        .text_size(ui::TYPE_TITLE)
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_features(ui::tabular_numerals())
                        .text_color(rgb(t.ink))
                        .child(value),
                )
                .child(ui::muted(t, detail).text_size(ui::TYPE_META))
        };

        let cancel_button = if canceling {
            ui::icon_button(
                t,
                "clean-cancel-scanning",
                "stop",
                copy::clean_scan_canceling_action(locale),
                ButtonKind::Disabled,
            )
            .accessibility_id("clean-cancel-scanning")
            .aria_label(copy::clean_scan_canceling_action(locale))
        } else {
            ui::icon_button(
                t,
                "clean-cancel-scanning",
                "stop",
                copy::clean_cancel_action(locale),
                ButtonKind::Secondary,
            )
            .accessibility_id("clean-cancel-scanning")
            .on_click(cx.listener(|this, _, _, cx| this.clean_cancel(cx)))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, |this, cx| this.clean_cancel(cx)),
            )
        };

        let accent = if canceling { t.warning } else { t.input };
        let status_card = ui::paper(t)
            .id("clean-progress")
            .role(gpui::Role::Group)
            .aria_label(title)
            .gap(ui::SPACE_3)
            .p(ui::SPACE_4)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(ui::SPACE_2)
                    .child(ui::icon_tile(t, "search", accent))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(rems(12.0))
                            .items_center()
                            .gap(ui::SPACE_1)
                            .child(ui::scan_phase_dot(t, accent, animated))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(ui::TYPE_TITLE)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .font_features(ui::tabular_numerals())
                                    .text_color(rgb(t.ink))
                                    .child(title),
                            ),
                    )
                    .child(cancel_button),
            )
            .child(ui::scan_progress_bar(t, accent, animated))
            .when(workbench.global_omitted(), |card| {
                card.child(ui::banner(
                    t,
                    Tone::Warning,
                    copy::clean_global_omitted(locale),
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(ui::SPACE_2)
                    .child(metric_well(
                        "clean-scan-metric-found",
                        copy::clean_scan_metric_found(locale),
                        found_val,
                        found_detail.to_string(),
                    ))
                    .child(metric_well(
                        "clean-scan-metric-verified",
                        copy::clean_scan_metric_verified(locale),
                        verified_val,
                        verified_detail,
                    ))
                    .child(metric_well(
                        "clean-scan-metric-partial",
                        copy::clean_scan_metric_partial_unknown(locale),
                        partial_val,
                        partial_detail,
                    )),
            );

        let stage_key = |stage: CleanScanStage| match stage {
            CleanScanStage::Projects => "projects",
            CleanScanStage::Global => "global",
            CleanScanStage::Downloads => "downloads",
        };
        let status_key = |status: CleanScanStageStatus| match status {
            CleanScanStageStatus::Pending => "pending",
            CleanScanStageStatus::Active => "active",
            CleanScanStageStatus::Completed => "completed",
            CleanScanStageStatus::Canceling => "canceling",
        };
        let status_tone = |status: CleanScanStageStatus| match status {
            CleanScanStageStatus::Completed => Tone::Success,
            CleanScanStageStatus::Active => Tone::Accent,
            CleanScanStageStatus::Canceling => Tone::Warning,
            CleanScanStageStatus::Pending => Tone::Neutral,
        };

        let mut preview_card = ui::paper(t)
            .id("clean-live-preview")
            .accessibility_id("clean-live-preview")
            .role(gpui::Role::Region)
            .aria_label(copy::clean_scan_preview_banner(locale))
            .gap(ui::SPACE_3)
            .p(ui::SPACE_4)
            .child(ui::banner(
                t,
                Tone::Info,
                copy::clean_scan_preview_banner(locale),
            ));

        if !has_items {
            let roots = self.session.shell().scan_roots();
            let checklist = div()
                .flex()
                .flex_col()
                .gap(ui::SPACE_2)
                .child(ui::card_header(t, copy::clean_scan_scope_heading(locale)))
                .children(stages.iter().map(|entry| {
                    let s_key = stage_key(entry.stage);
                    let st_key = status_key(entry.status);
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .gap(ui::SPACE_1)
                        .p(ui::SPACE_2)
                        .rounded(ui::RADIUS_WELL)
                        .bg(t.well.color())
                        .when(t.high_contrast, |d| d.border_1().border_color(rgb(t.ink)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(ui::SPACE_1)
                                .child(
                                    div()
                                        .text_size(ui::TYPE_BODY)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.ink))
                                        .child(copy::clean_scan_stage_name(locale, s_key)),
                                )
                                .child(ui::badge(
                                    t,
                                    copy::clean_scan_stage_status(locale, st_key),
                                    status_tone(entry.status),
                                )),
                        );
                    row = match entry.stage {
                        CleanScanStage::Projects => {
                            row.children(roots.iter().enumerate().map(|(index, root)| {
                                let path_text = ui::display_path_text(root);
                                ui::muted(t, review::readable(&path_text))
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "clean-scan-root-{index}"
                                    ))))
                                    .aria_label(path_text)
                                    .text_size(ui::TYPE_META)
                            }))
                        }
                        CleanScanStage::Global => row.child(
                            ui::muted(t, copy::clean_scope_detail(locale, "global"))
                                .text_size(ui::TYPE_META),
                        ),
                        CleanScanStage::Downloads => row.child(
                            ui::muted(t, copy::clean_scope_detail(locale, "downloads"))
                                .text_size(ui::TYPE_META),
                        ),
                    };
                    row
                }));
            preview_card = preview_card.child(checklist);
        } else if let Some(preview) = live {
            if let Some(shared) = preview.shared {
                preview_card = preview_card.child(ui::muted(
                    t,
                    format!(
                        "{} · {}",
                        copy::clean_scan_shared_preview(locale),
                        shared.label(locale)
                    ),
                ));
            }
            if let Some(unresolved) = preview.unresolved {
                preview_card = preview_card.child(ui::muted(
                    t,
                    format!(
                        "{} · {}",
                        copy::clean_scan_unattributed_preview(locale),
                        unresolved.label(locale)
                    ),
                ));
            }

            let preview_row = |item: &crate::clean_workbench::CleanPreviewItem| {
                let raw_path = item.path.as_deref().unwrap_or(item.rule_id.as_str());
                let path_text = ui::display_path_text(raw_path);
                let size_text = copy::clean_capacity(locale, item.bytes, !item.size_complete);
                let risk_label = match item.risk {
                    RiskLevel::Low => copy::pick(locale, "Low risk", "低风险"),
                    RiskLevel::Medium => copy::pick(locale, "Medium risk", "中风险"),
                    RiskLevel::High => copy::pick(locale, "High risk", "高风险"),
                    RiskLevel::Dangerous => copy::pick(locale, "Dangerous", "危险"),
                };
                let accessible = format!(
                    "{path_text} · {size_text} · {} · {} · {risk_label}{}",
                    item.rule_id,
                    item.confidence(locale),
                    if item.inspect_only {
                        format!(" · {}", copy::clean_row_inspect_only(locale))
                    } else {
                        String::new()
                    }
                );
                let occupancy = item.occupancy_label(locale);
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "clean-preview-row-{}",
                        item.id
                    ))))
                    .accessibility_id(SharedString::from(format!("clean-preview-row-{}", item.id)))
                    .role(gpui::Role::ListItem)
                    .aria_label(accessible)
                    .flex()
                    .flex_col()
                    .gap(ui::SPACE_1)
                    .p(ui::SPACE_2)
                    .rounded(ui::RADIUS_ITEM)
                    .bg(t.well.color())
                    .when(t.high_contrast, |d| d.border_1().border_color(rgb(t.ink)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .justify_between()
                            .items_start()
                            .gap(ui::SPACE_1)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(rems(10.0))
                                    .text_size(ui::TYPE_BODY)
                                    .text_color(rgb(t.ink))
                                    .child(review::readable(&path_text)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(ui::TYPE_BODY)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .font_features(ui::tabular_numerals())
                                    .text_color(rgb(t.ink))
                                    .child(size_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(ui::SPACE_1)
                            .child(
                                ui::muted(
                                    t,
                                    format!(
                                        "{} · {} · {risk_label}",
                                        item.rule_id,
                                        item.confidence(locale)
                                    ),
                                )
                                .text_size(ui::TYPE_META),
                            )
                            .when(item.inspect_only, |meta| {
                                meta.child(ui::badge(
                                    t,
                                    copy::clean_row_inspect_only(locale),
                                    Tone::Neutral,
                                ))
                            })
                            .when_some(occupancy, |meta, note| {
                                meta.child(ui::badge(t, note, Tone::Warning))
                            }),
                    )
            };

            let mut list = div()
                .id("clean-preview-list")
                .flex()
                .flex_col()
                .gap(ui::SPACE_3);
            for (group_index, group) in preview.project_groups.iter().enumerate() {
                let header_label = preview.project_exclusive_label(group.exclusive, locale);
                let path_text = ui::display_path_text(&group.root);
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(ui::SPACE_1)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_between()
                                .gap(ui::SPACE_1)
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "clean-preview-project-header-{group_index}"
                                        ))))
                                        .flex_1()
                                        .min_w(rems(10.0))
                                        .text_size(ui::TYPE_BODY)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.ink))
                                        .aria_label(path_text.clone())
                                        .child(review::readable(&path_text)),
                                )
                                .child(
                                    ui::muted(t, header_label)
                                        .text_size(ui::TYPE_META)
                                        .font_features(ui::tabular_numerals()),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "clean-preview-project-list-{group_index}"
                                ))))
                                .role(gpui::Role::List)
                                .aria_label(path_text)
                                .flex()
                                .flex_col()
                                .gap(ui::SPACE_1)
                                .children(group.items.iter().map(preview_row)),
                        ),
                );
            }
            for group in &preview.global_groups {
                let header_label = group.capacity.label(locale);
                let group_title = group.title(locale);
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(ui::SPACE_1)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_between()
                                .gap(ui::SPACE_1)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(rems(10.0))
                                        .text_size(ui::TYPE_BODY)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.ink))
                                        .child(group_title.clone()),
                                )
                                .child(
                                    ui::muted(t, header_label)
                                        .text_size(ui::TYPE_META)
                                        .font_features(ui::tabular_numerals()),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "clean-preview-global-list-{}",
                                    group.id
                                ))))
                                .role(gpui::Role::List)
                                .aria_label(group_title)
                                .flex()
                                .flex_col()
                                .gap(ui::SPACE_1)
                                .children(group.items.iter().map(preview_row)),
                        ),
                );
            }
            let summary_well = div()
                .id("clean-scan-summary")
                .accessibility_id("clean-scan-summary")
                .role(gpui::Role::Region)
                .aria_label(copy::clean_scan_summary_heading(locale))
                .when(wide, |d| d.w(rems(16.0)).flex_shrink_0())
                .when(!wide, |d| d.w_full())
                .p(ui::SPACE_2)
                .rounded(ui::RADIUS_WELL)
                .bg(t.well.color())
                .when(t.high_contrast, |d| d.border_1().border_color(rgb(t.ink)))
                .flex()
                .flex_col()
                .gap(ui::SPACE_1)
                .child(ui::eyebrow(t, copy::clean_scan_summary_heading(locale)))
                .children(stages.iter().map(|entry| {
                    let s_key = stage_key(entry.stage);
                    let st_key = status_key(entry.status);
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(ui::SPACE_1)
                        .child(
                            div()
                                .text_size(ui::TYPE_META)
                                .text_color(rgb(t.ink))
                                .child(copy::clean_scan_stage_name(locale, s_key)),
                        )
                        .child(ui::badge(
                            t,
                            copy::clean_scan_stage_status(locale, st_key),
                            status_tone(entry.status),
                        ))
                }))
                .child(ui::eyebrow(t, copy::clean_scan_ecosystems_heading(locale)))
                .children(preview.ecosystem_counts.iter().map(|(ecosystem, count)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(ui::SPACE_1)
                        .child(
                            div()
                                .text_size(ui::TYPE_META)
                                .text_color(rgb(t.ink))
                                .child(copy::clean_ecosystem_name(locale, ecosystem)),
                        )
                        .child(
                            ui::muted(t, count.to_string())
                                .text_size(ui::TYPE_META)
                                .font_features(ui::tabular_numerals()),
                        )
                }));
            let content = if wide {
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(ui::SPACE_3)
                    .child(list.flex_1().min_w_0())
                    .child(summary_well)
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(ui::SPACE_3)
                    .child(list)
                    .child(summary_well)
            };
            preview_card = preview_card.child(content);
            if preview.overflow_count > 0 {
                preview_card = preview_card.child(ui::muted(
                    t,
                    copy::clean_scan_overflow_note(
                        locale,
                        preview.shown_count,
                        preview.total_count,
                        preview.overflow_count,
                    ),
                ));
            }
        }

        div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_3)
            .child(status_card)
            .child(preview_card)
            .into_any_element()
    }

    fn clean_progress(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let workbench = self.session.clean_workbench();
        let phase = workbench.phase();
        let (title, icon) = if phase == CleanPhase::Scanning {
            (workbench.scan_progress_label(locale), "search")
        } else {
            (copy::clean_phase_cleaning(locale).to_string(), "trash")
        };
        ui::paper(t)
            .id("clean-progress")
            .role(gpui::Role::Status)
            .aria_label(SharedString::from(title.clone()))
            .gap(ui::SPACE_3)
            .p(ui::SPACE_5)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(ui::SPACE_3)
                    .child(ui::icon_tile(t, icon, t.input))
                    .child(
                        div()
                            .flex_1()
                            .text_size(ui::TYPE_TITLE)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        ui::icon_button(
                            t,
                            ElementId::Name(SharedString::from(format!(
                                "clean-cancel-{}",
                                phase.id()
                            ))),
                            "stop",
                            copy::clean_cancel_action(locale),
                            ButtonKind::Secondary,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.clean_cancel(cx)))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, |this, cx| this.clean_cancel(cx)),
                        ),
                    ),
            )
            .when_some(workbench.moving_digest(), |page, digest| {
                page.child(ui::muted(t, review::readable(digest)))
            })
            .when(phase == CleanPhase::Scanning, |page| {
                page.child(ui::muted(
                t,
                copy::pick(
                    locale,
                    "Read-only discovery. Nothing moves until you preview and confirm a selection.",
                    "只读扫描。预览并确认所选项目后才会移动文件。",
                ),
            ))
            })
            .into_any_element()
    }

    fn clean_failed(&self, t: &Theme) -> gpui::AnyElement {
        let locale = self.session.locale();
        let title = match self.session.clean_outcome() {
            Some(CleanOutcomeNotice::UnknownAfterDispatch | CleanOutcomeNotice::NotStarted) => {
                copy::pick(locale, "No result available", "未收到操作结果")
            }
            _ => copy::clean_phase_failed(locale),
        };
        let detail = self
            .session
            .clean_workbench()
            .failure_detail()
            .unwrap_or_default();
        ui::paper(t)
            .id("clean-failure")
            .role(gpui::Role::Alert)
            .aria_label(format!("{title}: {detail}"))
            .p(ui::SPACE_3)
            .child(ui::empty_state(t, "alert", title, detail.to_owned()))
            .into_any_element()
    }

    fn clean_result_card(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        use devsweep_core::execution::OutcomeStatus;
        let locale = self.session.locale();
        let workbench = self.session.clean_workbench();
        let Some(execution) = workbench.execution() else {
            return ui::any(div());
        };
        let mut card = ui::paper(t)
            .p(ui::SPACE_3)
            .id("clean-results")
            .gap(ui::SPACE_3)
            .child(ui::card_header(
                t,
                if execution.canceled {
                    copy::pick(
                        locale,
                        "Canceled · recorded outcomes",
                        "已取消 · 已记录的结果",
                    )
                } else if execution.failed > 0 || execution.skipped > 0 {
                    copy::pick(locale, "Some targets were not moved", "部分目标未移动")
                } else {
                    copy::clean_phase_completed(locale)
                },
            ))
            .when_some(execution.late_stop_note(locale), |card, note| {
                card.child(ui::muted(t, note))
            })
            .when_some(execution.digest.as_deref(), |card, digest| {
                card.child(ui::muted(t, review::readable(digest)))
            })
            .child(ui::muted(
                t,
                copy::clean_moved_summary(
                    locale,
                    execution.moved_count,
                    &execution.moved.label(locale),
                ),
            ))
            .child(ui::muted(
                t,
                copy::clean_result_status(locale, execution.failed, execution.skipped),
            ))
            .child(ui::banner(
                t,
                if execution.history_incomplete {
                    Tone::Warning
                } else {
                    Tone::Info
                },
                copy::clean_history_evidence(locale, execution.history_incomplete),
            ));
        let visible = self.session.shell().visible_row_ids(Mode::Clean);
        for group in &execution.groups {
            let mut details = div()
                .flex()
                .flex_col()
                .gap(ui::SPACE_1)
                .child(ui::card_header(t, group.group.title(locale)))
                .child(ui::muted(
                    t,
                    copy::clean_moved_summary(
                        locale,
                        group.moved_count,
                        &group.moved.label(locale),
                    ),
                ))
                .child(ui::muted(
                    t,
                    copy::clean_result_status(locale, group.failed, group.skipped),
                ));
            for outcome in visible
                .iter()
                .filter_map(|id| execution.outcome(id))
                .filter(|outcome| {
                    workbench
                        .group_for_row(outcome.target_id.as_str())
                        .map(|entry| entry.id.as_str())
                        .unwrap_or("unmatched")
                        == group.group.id
                })
            {
                let status = match &outcome.status {
                    OutcomeStatus::Succeeded => copy::pick(locale, "Succeeded", "成功").to_string(),
                    OutcomeStatus::Failed { message } => {
                        format!("{}: {}", copy::pick(locale, "Failed", "失败"), message)
                    }
                    status if status.is_canceled_before_start() => copy::pick(
                        locale,
                        "Skipped: canceled before the move started",
                        "跳过：移动开始前已取消",
                    )
                    .to_string(),
                    OutcomeStatus::Skipped { reason } => {
                        format!("{}: {}", copy::pick(locale, "Skipped", "跳过"), reason)
                    }
                };
                let title = workbench
                    .row(outcome.target_id.as_str())
                    .map(|row| {
                        let scope = match &row.scope {
                            crate::clean_workbench::CleanRowScope::Project { root } => {
                                ui::display_path_text(root)
                            }
                            crate::clean_workbench::CleanRowScope::Global => {
                                copy::clean_scope_global(locale).to_owned()
                            }
                        };
                        format!(
                            "{scope} · {} · {}",
                            row.rule_id,
                            row.path
                                .as_deref()
                                .map(ui::display_path_text)
                                .unwrap_or_default()
                        )
                    })
                    .unwrap_or_else(|| outcome.target_id.as_str().to_string());
                let id = outcome.target_id.as_str();
                let text = SharedString::from(format!("{title} · {id} · {status}"));
                let key = SharedString::from(format!("clean-result-{id}"));
                let item = ui::muted(t, review::readable(&text))
                    .id(ElementId::Name(key.clone()))
                    .accessibility_id(key)
                    .role(gpui::Role::ListItem)
                    .aria_label(text)
                    .border_1()
                    .border_color(ui::NO_EDGE)
                    .keyboard_focus(t);
                details = details.child(self.paged_row(item, id, false, cx));
            }
            card = card.child(details);
        }
        card.child(self.pager(t, "clean-result-prev", "clean-result-next", cx))
            .into_any_element()
    }

    /// Found review puts the targets and staged actions before secondary maps.
    fn clean_review(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let projection = review::overview(&self.session);
        let summary = &projection.map.summary;
        let stats = ui::paper(t)
            .id("clean-map-stats")
            .p(ui::SPACE_3)
            .gap(ui::SPACE_2)
            .child(ui::card_header(
                t,
                copy::pick(locale, "Map · matching targets", "地图 · 匹配范围"),
            ))
            .child(ui::stat_on(
                div(),
                t,
                copy::clean_map_card_mapped(locale),
                copy::clean_map_count(locale, summary.mapped_count),
                projection.mapped.label(locale),
                t.output,
            ))
            .children(
                [
                    (
                        copy::clean_map_card_recommended(locale),
                        projection.recommended,
                        summary.recommended_count,
                    ),
                    (
                        copy::clean_map_card_review(locale),
                        projection.review,
                        summary.review_count,
                    ),
                    (
                        copy::clean_map_card_blocked(locale),
                        projection.blocked,
                        summary.blocked_count,
                    ),
                ]
                .map(|(title, amount, count)| {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(ui::SPACE_1)
                        .justify_between()
                        .child(ui::muted(t, format!("{title} · {count}")))
                        .child(
                            ui::muted(t, amount.label(locale))
                                .font_features(ui::tabular_numerals()),
                        )
                }),
            );
        let workbench = self.session.clean_workbench();
        let overview = ui::paper(t)
            .child(ui::card_header(
                t,
                copy::pick(locale, "Full category totals", "完整分类小计"),
            ))
            .p(ui::SPACE_3)
            .gap(ui::SPACE_2)
            .children(workbench.groups().iter().map(|group| {
                ui::any(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .gap(ui::SPACE_2)
                        .child(ui::muted(t, group.title(locale)))
                        .child(ui::muted(t, group.capacity.label(locale))),
                )
            }))
            .child(ui::muted(t, copy::clean_review_only_detail(locale)));
        div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_3)
            .child(overview)
            .child(stats)
            .when(
                !self.session.shell().row_query(Mode::Clean).is_empty(),
                |d| {
                    d.child(
                        div()
                            .text_size(ui::TYPE_BODY)
                            .text_color(rgb(t.ink))
                            .child(copy::clean_map_filtered_note(locale)),
                    )
                },
            )
            .child(self.clean_disk_map(t, &projection.map, cx))
            .into_any_element()
    }

    fn clean_disk_map(
        &self,
        t: &Theme,
        map: &clean_map::DiskMap,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let workbench = self.session.clean_workbench();
        let mut canvas = div()
            .id("clean-disk-map-canvas")
            .relative()
            .w(px(MAP_WIDTH))
            .max_w_full()
            .h(px(MAP_HEIGHT))
            .overflow_hidden()
            .rounded(ui::RADIUS_ITEM)
            .bg(t.well.color());
        if map.groups.is_empty() {
            canvas = canvas.child(
                div()
                    .p(ui::SPACE_3)
                    .child(ui::muted(t, copy::clean_map_empty(locale))),
            );
        }
        // Tile labels are rem sized, so their fit thresholds follow the text
        // scale while the map geometry stays in pixels.
        let text_scale = f32::from(self.session.text_scale()) / 100.0;
        for (group_index, group) in map.groups.iter().enumerate() {
            let title = if group.other {
                copy::clean_map_other(locale, group.represented)
            } else {
                workbench
                    .groups()
                    .iter()
                    .find(|review| review.id == group.title)
                    .map(|review| review.title(locale))
                    .unwrap_or_else(|| group.title.clone())
            };
            let group_label = format!(
                "{} {} {}",
                title,
                copy::clean_bytes_short(group.bytes),
                copy::clean_map_category(locale, group.category.as_str())
            );
            let mut node = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "clean-map-group-{group_index}"
                ))))
                // The group box is the whole group rectangle. Each tile
                // insets itself by one pixel, so a box inset as well would
                // clip the right and bottom edge of its last tiles.
                .absolute()
                .left(gpui::relative(group.x / MAP_WIDTH))
                .top(px(group.y))
                .w(gpui::relative(group.width.max(1.0) / MAP_WIDTH))
                .h(px(group.height.max(1.0)))
                .rounded(ui::RADIUS_CHECK)
                .overflow_hidden()
                .aria_label(SharedString::from(group_label));
            if group.height >= 30.0 && group.width >= 60.0 {
                node = node.child(
                    // The band has a fixed pixel height while the label is
                    // rem sized: one line of exactly the band height keeps
                    // the label inside it at every text scale.
                    div()
                        .absolute()
                        .left(px(6.0))
                        .top(px(0.0))
                        .right(px(4.0))
                        .h(px(clean_map::GROUP_HEADER as f32))
                        .line_height(px(clean_map::GROUP_HEADER as f32))
                        .truncate()
                        .text_size(ui::TYPE_META)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(t.muted))
                        .child(SharedString::from(format!(
                            "{title} · {}",
                            copy::clean_bytes_short(group.bytes)
                        ))),
                );
            }
            for (leaf_index, leaf) in group.leaves.iter().enumerate() {
                let hue = t.category(category_index(leaf.category));
                let selected = leaf
                    .id
                    .as_deref()
                    .is_some_and(|id| workbench.is_selected(id));
                let leaf_title = if leaf.other {
                    copy::clean_map_other(locale, leaf.represented)
                } else {
                    leaf.title.clone()
                };
                let label = format!(
                    "{} {} {} {} {}",
                    copy::clean_map_category(locale, leaf.category.as_str()),
                    leaf_title,
                    copy::clean_bytes_short(leaf.bytes),
                    copy::clean_map_band(locale, leaf.band.as_str()),
                    if selected {
                        copy::clean_row_selected_marker(locale)
                    } else {
                        copy::clean_row_unselected_marker(locale)
                    }
                );
                let element_id = match leaf.id.as_deref() {
                    Some(id) => format!("clean-map-tile-{id}"),
                    None => format!("clean-map-other-{group_index}-{leaf_index}"),
                };
                let (x, y) = (leaf.x + 1.0, leaf.y + 1.0);
                let (w, h) = ((leaf.width - 2.0).max(1.0), (leaf.height - 2.0).max(1.0));
                let mut tile = div()
                    .id(ElementId::Name(SharedString::from(element_id)))
                    .absolute()
                    .left(gpui::relative(x / group.width.max(1.0)))
                    .top(px(y))
                    .w(gpui::relative(w / group.width.max(1.0)))
                    .h(px(h))
                    .overflow_hidden()
                    .rounded(ui::RADIUS_CHECK)
                    // Horizontal padding only: the smallest spacing step on
                    // all four sides would leave a short tile no line height.
                    .px(ui::SPACE_1)
                    .bg(t.tint(hue, if selected { 0x30 } else { 0x18 }))
                    .border_1()
                    .border_color(if selected { rgb(t.ink) } else { rgb(hue) })
                    .aria_label(SharedString::from(label));
                if let Some(id) = leaf.id.as_ref().filter(|id| {
                    workbench
                        .row(id)
                        .is_some_and(|row| workbench.row_selectable(row))
                }) {
                    let id = id.clone();
                    tile = tile
                        .role(gpui::Role::Button)
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(t.ink)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // A map tile is an explicit jump by stable ID; list
                            // callbacks on the old page must still fail closed.
                            this.session.select_mode_row(Mode::Clean, id.clone());
                            this.session.clean_click_row(&id);
                            this.paging.request_focus = true;
                            cx.notify();
                        }));
                }
                if w >= 56.0 * text_scale && h >= 24.0 * text_scale {
                    tile = tile.child(
                        div()
                            .truncate()
                            .text_size(ui::TYPE_META)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.ink))
                            .child(SharedString::from(leaf_title)),
                    );
                    if h >= 40.0 * text_scale {
                        tile = tile.child(
                            div()
                                .text_size(ui::TYPE_META)
                                .text_color(rgb(t.ink))
                                .child(SharedString::from(copy::clean_bytes_short(leaf.bytes))),
                        );
                    }
                }
                node = node.child(tile);
            }
            canvas = canvas.child(node);
        }
        let legend = div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_1)
            .min_w(rems(10.0))
            .child(ui::eyebrow(
                t,
                copy::pick(locale, "CONTENT CLASS", "内容类别"),
            ))
            .children(map.categories.iter().map(|category| {
                ui::legend_key(
                    t,
                    t.category(category_index(*category)),
                    copy::clean_map_category(locale, category.as_str()),
                )
            }));
        ui::paper(t)
            .p(ui::SPACE_3)
            .id("clean-disk-map")
            .role(gpui::Role::Group)
            .aria_label(copy::clean_map_title(locale))
            .gap(ui::SPACE_3)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(ui::card_header(t, copy::clean_map_title(locale)))
                    .child(ui::muted(t, copy::clean_map_subtitle(locale)))
                    .when(
                        !self.session.shell().row_query(Mode::Clean).is_empty(),
                        |d| d.child(ui::muted(t, copy::clean_map_filtered_note(locale))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_start()
                    .gap(ui::SPACE_4)
                    .child(canvas)
                    .child(legend),
            )
            .into_any_element()
    }

    fn clean_rows_card(
        &self,
        t: &Theme,
        row_height: gpui::Pixels,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        let shell = self.session.shell();
        let workbench = self.session.clean_workbench();
        let only = workbench.selected_only();
        let sort_label = match workbench.sort() {
            CleanSort::ReportOrder => copy::clean_sort_report_order(locale),
            CleanSort::Name => copy::clean_sort_name(locale),
            CleanSort::Size => copy::clean_sort_size(locale),
        };
        let toolbar = self
            .reveal_section(div().id("clean-review-toolbar"), cx)
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(ui::SPACE_1)
            .when(!only, |bar| {
                bar.child(div().w(rems(15.)).max_w_full().child(self.search.clone()))
            })
            .when(only, |bar| {
                bar.child(ui::card_header(
                    t,
                    copy::pick(locale, "All selected targets", "全部已选目标"),
                ))
            })
            .child(action(
                t,
                "clean-sort",
                sort_label,
                ButtonKind::Ghost,
                cx,
                Self::clean_sort,
            ))
            .when(workbench.can_group_projects(), |bar| {
                bar.child(action(
                    t,
                    "clean-grouping",
                    if workbench.by_project() {
                        copy::pick(locale, "By category", "按类别")
                    } else {
                        copy::pick(locale, "By project", "按项目")
                    },
                    ButtonKind::Secondary,
                    cx,
                    |this, cx| {
                        this.session.clean_toggle_grouping();
                        cx.notify();
                    },
                ))
            })
            .when(!only, |bar| {
                bar.child(action(
                    t,
                    "clean-select-matches",
                    copy::pick(locale, "Select matches", "全选匹配项"),
                    ButtonKind::Secondary,
                    cx,
                    |this, cx| {
                        this.session.clean_select_matching();
                        cx.notify();
                    },
                ))
                .child(action(
                    t,
                    "clean-select-recommended",
                    copy::clean_select_recommended(locale),
                    ButtonKind::Ghost,
                    cx,
                    Self::clean_select_recommended,
                ))
            })
            .child(action(
                t,
                "clean-clear-selection",
                if only {
                    copy::pick(locale, "Clear all", "全部取消")
                } else {
                    copy::pick(locale, "Clear matches", "取消匹配项")
                },
                ButtonKind::Ghost,
                cx,
                Self::clean_clear_selection,
            ))
            .when(!only && workbench.validating().is_none(), |bar| {
                bar.child(action(
                    t,
                    "clean-map-overview",
                    copy::pick(locale, "Map", "地图"),
                    ButtonKind::Ghost,
                    cx,
                    |this, cx| {
                        this.session.clean_overview();
                        cx.notify();
                    },
                ))
            })
            .when(!only && !self.session.isolated_clean_scene(), |bar| {
                bar.child(action(
                    t,
                    "clean-retry",
                    copy::clean_retry_action(locale),
                    ButtonKind::Ghost,
                    cx,
                    Self::clean_retry,
                ))
            });
        let cursor = shell.focused_row(Mode::Clean);
        let mut items = Vec::new();
        let mut last_group: Option<&str> = None;
        for id in shell.visible_row_ids(Mode::Clean) {
            let Some(row) = workbench.row(id) else {
                continue;
            };
            if workbench.by_project() {
                let (root, project) = match &row.scope {
                    crate::clean_workbench::CleanRowScope::Project { root } => {
                        (root.as_str(), true)
                    }
                    crate::clean_workbench::CleanRowScope::Global => {
                        (copy::clean_scope_global(locale), false)
                    }
                };
                if last_group != Some(root) {
                    items.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(ui::SPACE_1)
                            .flex_shrink_0()
                            .p(ui::SPACE_1)
                            .child(
                                ui::muted(t, review::readable(root))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .when(project, |header| {
                                let label = match workbench.project_capacity(root) {
                                    Some(total) => format!(
                                        "{} · {}",
                                        copy::pick(locale, "Project only", "项目独占"),
                                        total.label(locale)
                                    ),
                                    None => copy::pick(
                                        locale,
                                        "No exclusive measurement",
                                        "没有项目独占容量数据",
                                    )
                                    .to_string(),
                                };
                                header.child(ui::muted(t, label))
                            })
                            .into_any_element(),
                    );
                    last_group = Some(root);
                }
            } else if let Some(group) = workbench.group_for_row(id)
                && last_group != Some(group.id.as_str())
            {
                items.push(
                    self.reveal_target(
                        self.clean_group_header(t, group, cx),
                        paging::FocusTarget::Group,
                        cx,
                    )
                    .into_any_element(),
                );
                last_group = Some(group.id.as_str());
            }
            let focused = cursor == Some(id.as_str());
            items.push(
                self.paged_row(self.clean_row(t, row, focused, cx), id, true, cx)
                    .into_any_element(),
            );
        }
        let rows = div()
            .id("clean-rows")
            .track_scroll(&self.paging.rows)
            .role(gpui::Role::List)
            .max_h(row_height)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(items);
        ui::paper(t)
            .p(ui::SPACE_3)
            .id("clean-map-recommendations")
            .role(gpui::Role::Group)
            .aria_label(copy::clean_map_recommendations(locale))
            .gap(ui::SPACE_3)
            .child(toolbar)
            .when(workbench.by_project(), |panel| {
                panel
                    .when_some(workbench.shared_capacity(), |panel, total| {
                        panel.child(ui::muted(
                            t,
                            format!(
                                "{} · {}",
                                copy::pick(locale, "Shared across the report", "全报告共享容量"),
                                total.label(locale)
                            ),
                        ))
                    })
                    .when_some(workbench.unresolved_capacity(), |panel, total| {
                        panel.child(ui::muted(
                            t,
                            format!(
                                "{} · {}",
                                copy::pick(locale, "Unattributed in report", "全报告归属不明"),
                                total.label(locale)
                            ),
                        ))
                    })
            })
            .when(
                workbench.report_partial()
                    && self.session.clean_outcome() != Some(CleanOutcomeNotice::Partial),
                |p| {
                    p.child(ui::banner(
                        t,
                        Tone::Warning,
                        copy::clean_outcome_partial(locale),
                    ))
                },
            )
            .when_some(workbench.failure_detail(), |p, text| {
                p.child(ui::muted(t, review::readable(text)))
            })
            .when_some(workbench.preview(), |panel, preview| {
                let label = copy::clean_preview_digest_line(locale, &preview.digest, preview.count);
                panel.child(
                    preview_status(
                        t,
                        locale,
                        "clean-preview-status",
                        true,
                        review::readable(&label),
                    )
                    .aria_label(label),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(ui::SPACE_3)
                    .when(!wide, |d| d.flex_col())
                    .items_start()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .when(wide, |d| d.flex_1())
                            .when(!wide, |d| d.w_full())
                            .gap(ui::SPACE_1)
                            .child(rows)
                            .child(self.pager(t, "clean-page-up", "clean-page-down", cx)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .when(wide, |d| d.w(rems(22.)))
                            .when(!wide, |d| d.w_full())
                            .child(self.clean_detail(t, cx)),
                    ),
            )
            .into_any_element()
    }

    fn clean_group_header(
        &self,
        t: &Theme,
        group: &crate::clean_workbench::CleanGroup,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use crate::clean_workbench::GroupSelection;
        let locale = self.session.locale();
        let toggled = match group.selection {
            GroupSelection::None => gpui::Toggled::False,
            GroupSelection::Mixed => gpui::Toggled::Mixed,
            GroupSelection::All => gpui::Toggled::True,
        };
        let enabled = group.matching_eligible > 0
            && self.session.clean_workbench().phase() == CleanPhase::Found;
        let id = group.id.clone();
        let accessible_id = id.clone();
        let label = format!(
            "{} · {} · {} {}",
            group.title(locale),
            group.capacity.label(locale),
            group.ids.len(),
            match (locale, group.ids.len()) {
                (copy::Locale::En, 1) => "target in full scope",
                (copy::Locale::En, _) => "targets in full scope",
                (copy::Locale::ZhCn, _) => "个目标（完整范围）",
            }
        );
        let selection_label = match group.selection {
            GroupSelection::None => copy::pick(locale, "None selected", "未选"),
            GroupSelection::Mixed => copy::pick(locale, "Partially selected", "部分选中"),
            GroupSelection::All => copy::pick(locale, "All selected", "全选"),
        };
        let label = format!(
            "{label} · {selection_label} · {}/{} {}",
            group.selected_count,
            group.matching_eligible,
            copy::pick(locale, "eligible matches", "个匹配且可选")
        );
        div()
            .id(ElementId::Name(format!("clean-group-{}", group.id).into()))
            .flex()
            .items_center()
            .gap(ui::SPACE_1)
            .p(ui::SPACE_1)
            .flex_shrink_0()
            .rounded(ui::RADIUS_ITEM)
            .bg(t.well.color())
            .border_1()
            .border_color(ui::NO_EDGE)
            .aria_label(label.clone())
            .child(
                ui::muted(t, label)
                    .flex_1()
                    .min_w_0()
                    .text_size(ui::TYPE_META),
            )
            .when(!enabled, |button| {
                button.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
            })
            .when(enabled, |button| button.cursor_pointer().keyboard_focus(t))
            .accessibility_id(SharedString::from(format!("clean-group-{}", group.id)))
            .role(gpui::Role::CheckBox)
            .aria_toggled(toggled)
            .child(ui::checkbox_state(t, toggled, enabled))
            .when(enabled, |button| {
                button
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.clean_toggle_group(&id);
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.session.clean_toggle_group(&accessible_id);
                            cx.notify();
                        }),
                    )
            })
    }

    fn clean_row(
        &self,
        t: &Theme,
        row: &CleanRow,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let locale = self.session.locale();
        let workbench = self.session.clean_workbench();
        let selected = workbench.is_selected(&row.id);
        let protected = row_protected(&self.session, row);
        let ignored = workbench.is_ignored(&row.id);
        let selectable = workbench.row_selectable(row);
        let text =
            crate::clean_workbench::row_text(locale, row, selected, focused, protected, ignored);
        let category = clean_map::category_of(&row.rule_id);
        let band = clean_map::review_band(selectable, row.selected_by_default);
        let band_tone = match band {
            ReviewBand::Recommended => Tone::Success,
            ReviewBand::NeedsReview => Tone::Warning,
            ReviewBand::NotSelectable => Tone::Neutral,
        };
        let title = clean_map::leaf_title(&row.rule_id, row.path.as_deref());
        let subtitle = match row.path.as_deref() {
            Some(path) => ui::display_path_text(path),
            None => copy::clean_row_global(locale).to_string(),
        };
        let element_id = SharedString::from(format!("clean-row-{}", row.id));
        let clicked = row.id.clone();
        let accessible_id = clicked.clone();
        let mut badges = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(ui::SPACE_1)
            .child(ui::badge(
                t,
                copy::clean_map_band(locale, band.as_str()),
                band_tone,
            ));
        if !row.size_complete {
            badges = badges.child(ui::badge(t, row.confidence(locale), Tone::Warning));
        }
        if let Some(reason) = row.occupancy_label(locale) {
            badges = badges.child(ui::badge(t, reason, Tone::Warning));
        } else if row.inspect_only {
            badges = badges.child(ui::badge(
                t,
                copy::clean_row_inspect_only(locale),
                Tone::Neutral,
            ));
        }
        if protected {
            badges = badges.child(ui::badge(t, copy::clean_row_protected(locale), Tone::Info));
        }
        if ignored {
            badges = badges.child(ui::badge(t, copy::clean_row_ignored(locale), Tone::Neutral));
        }
        ui::list_row(t, ElementId::Name(element_id.clone()), selected, focused)
            .accessibility_id(element_id)
            .aria_label(SharedString::from(text))
            .flex_shrink_0()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.session.clean_click_row(&clicked);
                cx.notify();
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    this.session.clean_click_row(&accessible_id);
                    cx.notify();
                }),
            )
            .child(ui::checkbox(t, selected, selectable))
            .child(
                div()
                    .w(rems(0.25))
                    .h(rems(2.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgb(t.category(category_index(category)))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(ui::two_line(t, title, subtitle))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(ui::SPACE_1)
                            .child(badges)
                            .child(
                                div()
                                    .text_size(ui::TYPE_META)
                                    .text_color(rgb(t.muted))
                                    .child(copy::clean_row_rebuild_cost(locale, &row.rule_id)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(ui::TYPE_TITLE)
                    .font_features(ui::tabular_numerals())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if row.size_complete || row.bytes > 0 {
                        copy::clean_bytes_short(row.bytes)
                    } else {
                        copy::pick(locale, "Unknown", "未知").into()
                    }),
            )
    }

    /// AI tools subview. It never scans until its own scan button is pressed.
    fn clean_ai_page(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let view = self.session.clean_ai();
        let phase = view.phase();
        let busy = matches!(phase, AiSubviewPhase::Scanning | AiSubviewPhase::Cleaning);
        let eligible = view.home().is_some();
        let available = !busy
            && (self.session.shell().operation_id().is_none() || self.session.ai_preview_pending());
        let bar = self.page_title(
            t,
            copy::clean_ai_title(locale),
            vec![ui::any(
                ui::icon_button(
                    t,
                    "clean-ai-close",
                    "chevron-left",
                    copy::clean_ai_close_action(locale),
                    if available {
                        ButtonKind::Ghost
                    } else {
                        ButtonKind::Disabled
                    },
                )
                .accessibility_id("clean-ai-close")
                .when(available, |button| {
                    button
                        .on_click(cx.listener(|this, _, _, cx| this.clean_ai_close(cx)))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, |this, cx| this.clean_ai_close(cx)),
                        )
                }),
            )],
        );
        let gate = copy::clean_ai_gate(locale, view.gate());
        let scan = available && eligible;
        let mut page = div()
            .id("clean-ai-controls")
            .role(gpui::Role::Group)
            .aria_label(copy::clean_ai_title(locale))
            .flex()
            .flex_col()
            .gap(ui::SPACE_3)
            // Secondary text does not sit on the field: the subtitle and the
            // profile line share one paper.
            .child(
                ui::paper(t)
                    .p(ui::SPACE_3)
                    .gap(ui::SPACE_1)
                    .child(
                        div()
                            .id("clean-ai-isolation")
                            .accessibility_id("clean-ai-isolation")
                            .role(gpui::Role::Status)
                            .aria_label(gate.clone())
                            .text_color(rgb(if eligible { t.ink } else { t.warning }))
                            .child(gate),
                    )
                    .child(ui::muted(t, copy::clean_ai_subtitle(locale)))
                    .when(!busy, |intro| {
                        intro.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(ui::SPACE_2)
                                .child(
                                    ui::icon_button(
                                        t,
                                        "clean-ai-provider",
                                        "refresh",
                                        copy::clean_ai_provider(locale, view.provider().as_str()),
                                        if available {
                                            ButtonKind::Secondary
                                        } else {
                                            ButtonKind::Disabled
                                        },
                                    )
                                    .accessibility_id("clean-ai-provider")
                                    .when(
                                        available,
                                        |button| {
                                            button
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.clean_ai_provider(cx)
                                                }))
                                                .on_a11y_action(
                                                    gpui::AccessibleAction::Click,
                                                    on_view_a11y(cx, |this, cx| {
                                                        this.clean_ai_provider(cx)
                                                    }),
                                                )
                                        },
                                    ),
                                )
                                .child(
                                    ui::icon_button(
                                        t,
                                        "clean-ai-scan",
                                        "search",
                                        copy::clean_ai_scan_action(locale),
                                        if !scan {
                                            ButtonKind::Disabled
                                        } else if phase == AiSubviewPhase::Review {
                                            ButtonKind::Secondary
                                        } else {
                                            ButtonKind::Primary
                                        },
                                    )
                                    .accessibility_id("clean-ai-scan")
                                    .when(scan, |button| {
                                        button
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.clean_ai_scan(cx)
                                                }),
                                            )
                                            .on_a11y_action(
                                                gpui::AccessibleAction::Click,
                                                on_view_a11y(cx, |this, cx| this.clean_ai_scan(cx)),
                                            )
                                    }),
                                ),
                        )
                    }),
            )
            .children(self.shared_notices(t));
        if phase == AiSubviewPhase::Review
            && let Some(notice) = view.notice()
            && view.recovery_issue() != Some(notice)
        {
            let text = clean_outcome_line(locale, notice);
            page = page.child(
                ui::notice(t, Tone::Warning, text)
                    .id("clean-ai-review-notice")
                    .accessibility_id("clean-ai-review-notice")
                    .role(gpui::Role::Status)
                    .aria_label(text),
            );
        }
        if phase == AiSubviewPhase::Review
            && let Some(detail) = view.failure_detail()
        {
            page = page.child(ui::notice(t, Tone::Warning, detail.to_owned()));
        }
        let body = match phase {
            AiSubviewPhase::Landing => {
                return scrollable_frame(
                    bar,
                    page.into_any_element(),
                    None,
                    Some(&self.paging.page),
                );
            }
            AiSubviewPhase::Scanning | AiSubviewPhase::Cleaning => {
                let title = if phase == AiSubviewPhase::Scanning {
                    copy::clean_ai_phase_scanning(locale)
                } else {
                    copy::clean_ai_phase_cleaning(locale)
                };
                ui::any(
                    ui::paper(t)
                        .p(ui::SPACE_3)
                        .gap(ui::SPACE_3)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(ui::SPACE_3)
                                .child(ui::icon_tile(t, "search", t.input))
                                .child(
                                    div()
                                        .flex_1()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .child(
                                    ui::icon_button(
                                        t,
                                        ElementId::Name(SharedString::from(format!(
                                            "clean-ai-cancel-{}",
                                            phase.id()
                                        ))),
                                        "stop",
                                        copy::clean_cancel_action(locale),
                                        ButtonKind::Secondary,
                                    )
                                    .accessibility_id("clean-ai-cancel")
                                    .on_a11y_action(
                                        gpui::AccessibleAction::Click,
                                        on_view_a11y(cx, Self::clean_cancel),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.clean_cancel(cx))),
                                ),
                        )
                        .child(ui::progress_track(t)),
                )
            }
            AiSubviewPhase::Failed | AiSubviewPhase::Completed => {
                let (icon, tone, title) = view.result_status(locale);
                ui::any(
                    ui::paper(t)
                        .id("clean-ai-result")
                        .accessibility_id("clean-ai-result")
                        .role(gpui::Role::Status)
                        .aria_label(title.clone())
                        .p(ui::SPACE_3)
                        .flex_row()
                        .items_center()
                        .gap(ui::SPACE_3)
                        .child(ui::icon_tile(t, icon, t.tone(tone)))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                                .when_some(view.failure_detail(), |d, detail| {
                                    d.child(ui::muted(t, detail.to_string()))
                                }),
                        ),
                )
            }
            AiSubviewPhase::Review => self.clean_ai_review(t, cx),
        };
        page = page.child(body);
        if view.home().is_some() && !busy {
            page = page.child(self.clean_ai_recovery(t, cx));
        }
        let footer = (phase == AiSubviewPhase::Review).then(|| self.clean_ai_actions(t, cx));
        scrollable_frame(
            bar,
            page.into_any_element(),
            footer,
            Some(&self.paging.page),
        )
    }

    fn ai_button(
        t: &Theme,
        id: &'static str,
        label: &'static str,
        kind: ButtonKind,
        action: impl Fn(&mut Self, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        ui::button(t, id, label, kind).accessibility_id(id).when(
            kind != ButtonKind::Disabled,
            |button| {
                button
                    .on_click(cx.listener(move |this, _, _, cx| action(this, cx)))
                    .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, action))
            },
        )
    }

    fn clean_ai_actions(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let view = self.session.clean_ai();
        let category = copy::clean_ai_category_name(locale, view.category().id());
        let total = view.total_selected_count();
        let selected = view.selected_count();
        let hidden = self.session.hidden_selection_count();
        let summary = match locale {
            copy::Locale::En => format!(
                "{total} selected · {hidden} outside filter · {category}: {selected} · Size unknown"
            ),
            copy::Locale::ZhCn => format!(
                "共选 {total} 项 · 筛选外 {hidden} 项 · {category} {selected} 项 · 大小未知"
            ),
        };
        let ready = view.preview_matches_current();
        let mut actions = div().flex().flex_wrap().items_center().gap(ui::SPACE_1);
        if ready || view.showing_selected() {
            actions = actions.child(Self::ai_button(
                t,
                "clean-ai-edit",
                copy::pick(locale, "Edit selection", "修改选择"),
                ButtonKind::Secondary,
                |this, cx| {
                    this.session.clean_ai_edit_preview();
                    cx.notify();
                },
                cx,
            ));
            if ready {
                actions = actions.child(self.confirmation_button(
                    t,
                    "clean-ai-confirm",
                    copy::clean_ai_confirm_action(locale),
                    ButtonKind::Danger,
                    cx,
                ));
            }
        } else if self.session.ai_preview_pending() {
            let label = copy::pick(locale, "Checking selected paths…", "正在核对所选路径…");
            actions = actions
                .child(
                    ui::muted(t, label)
                        .id("clean-ai-reading")
                        .accessibility_id("clean-ai-reading")
                        .role(gpui::Role::Status)
                        .aria_label(label),
                )
                .child(Self::ai_button(
                    t,
                    "clean-ai-cancel-preview",
                    copy::clean_cancel_action(locale),
                    ButtonKind::Secondary,
                    Self::clean_cancel,
                    cx,
                ));
        } else {
            actions = actions
                .child(Self::ai_button(
                    t,
                    "clean-ai-selected",
                    copy::pick(locale, "All selected", "查看全部已选"),
                    if total > 0 {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Disabled
                    },
                    |this, cx| {
                        this.session.clean_ai_show_selected();
                        cx.notify();
                    },
                    cx,
                ))
                .child(Self::ai_button(
                    t,
                    "clean-ai-preview",
                    copy::pick(locale, "Preview category", "预览当前分类"),
                    if selected > 0 && self.session.shell().operation_id().is_none() {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Disabled
                    },
                    Self::clean_ai_preview,
                    cx,
                ));
        }
        ui::overlay(t)
            .id("clean-ai-actions")
            .gap(ui::SPACE_1)
            .p(ui::SPACE_2)
            .child(
                ui::muted(t, summary.clone())
                    .id("clean-ai-count")
                    .accessibility_id("clean-ai-count")
                    .role(gpui::Role::Status)
                    .aria_label(summary)
                    .font_features(ui::tabular_numerals()),
            )
            .child(actions)
            .into_any_element()
    }

    fn clean_ai_review(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let view = self.session.clean_ai();
        let ready = view.preview_matches_current();
        let inspecting = ready || view.showing_selected();
        let segments = AiCategory::ALL.map(|category| {
            let label = format!(
                "{} {}",
                copy::clean_ai_category_name(locale, category.id()),
                view.category_count(category)
            );
            ui::segment(
                t,
                ElementId::Name(SharedString::from(format!(
                    "clean-ai-category-{}",
                    category.id()
                ))),
                label,
                !view.showing_selected() && view.category() == category,
            )
            .accessibility_id(SharedString::from(format!(
                "clean-ai-category-{}",
                category.id()
            )))
            .on_click(cx.listener(move |this, _, _, cx| this.clean_ai_category(category, cx)))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| this.clean_ai_category(category, cx)),
            )
        });
        let cursor = self.session.shell().focused_row(Mode::Clean);
        let mut rows = div()
            .id("clean-ai-rows")
            .role(gpui::Role::List)
            .flex()
            .flex_col();
        for id in self.session.shell().visible_row_ids(Mode::Clean) {
            let Some(row) = view.row(id) else {
                continue;
            };
            let focused = cursor == Some(id.as_str());
            let selected = view.is_selected(id);
            let text = view.row_text(locale, id, focused).unwrap_or_default();
            let (status, tone) = if row.sensitive {
                (copy::clean_ai_row_sensitive(locale), Tone::Danger)
            } else if row.selectable() {
                (copy::clean_ai_row_selectable(locale), Tone::Success)
            } else {
                (copy::clean_ai_row_inspect_only(locale), Tone::Neutral)
            };
            let element_id = SharedString::from(format!("ai-row-{id}"));
            let clicked = id.clone();
            let accessible_id = id.clone();
            let item = ui::list_row(t, ElementId::Name(element_id.clone()), selected, focused)
                .when(!row.selectable(), |r| {
                    r.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                })
                .when(row.selectable() && !inspecting, |r| {
                    r.on_click(cx.listener(move |this, _, _, cx| {
                        this.session.clean_click_row(&clicked);
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.session.clean_click_row(&accessible_id);
                            cx.notify();
                        }),
                    )
                })
                .accessibility_id(element_id)
                .aria_label(SharedString::from(text))
                .when(!inspecting, |item| {
                    item.child(ui::checkbox(t, selected, row.selectable()))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(row.relative_path.clone())
                        .child(ui::muted(
                            t,
                            format!(
                                "{} · {}",
                                copy::clean_ai_row_class(locale, row.class.as_str()),
                                copy::clean_ai_reason(locale, &row.reason)
                            ),
                        )),
                )
                .child(ui::badge(t, status, tone));
            rows = rows.child(self.paged_row(item, id, false, cx));
        }
        if self.session.shell().visible_row_ids(Mode::Clean).is_empty() {
            rows = rows.child(ui::empty_state(
                t,
                "check-circle",
                copy::clean_ai_active_category(
                    locale,
                    copy::clean_ai_category_name(locale, view.category().id()),
                    0,
                ),
                String::new(),
            ));
        }
        let bulk = [
            (
                true,
                "clean-ai-select-matches",
                copy::pick(locale, "Select matches", "选择匹配项"),
            ),
            (
                false,
                "clean-ai-clear-selection",
                copy::pick(locale, "Clear matches", "取消匹配项"),
            ),
        ]
        .map(|(checked, id, label)| {
            let enabled = self
                .session
                .shell()
                .filtered_row_ids(Mode::Clean)
                .iter()
                .any(|id| {
                    view.row(id).is_some_and(|row| row.selectable())
                        && view.is_selected(id) != checked
                });
            Self::ai_button(
                t,
                id,
                label,
                if enabled {
                    ButtonKind::Secondary
                } else {
                    ButtonKind::Disabled
                },
                move |this, cx| this.clean_ai_bulk(checked, cx),
                cx,
            )
        });
        ui::paper(t)
            .p(ui::SPACE_3)
            .gap(ui::SPACE_3)
            .when(!inspecting, |paper| {
                paper
                    .child(
                        self.reveal_section(
                            ui::segmented(t)
                                .id("clean-ai-categories")
                                .role(gpui::Role::TabList)
                                .children(segments),
                            cx,
                        ),
                    )
                    .child(
                        self.reveal_section(
                            div()
                                .id("clean-ai-filter")
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(ui::SPACE_1)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(ui::SPACE_1)
                                        .w(rems(16.0))
                                        .max_w_full()
                                        .child(ui::icon("search", t.muted))
                                        .child(div().flex_1().min_w_0().child(self.search.clone())),
                                )
                                .children(bulk),
                            cx,
                        ),
                    )
                    .child(ui::muted(
                        t,
                        copy::clean_ai_phase_review(
                            locale,
                            view.rows().len(),
                            view.sensitive_count(),
                        ),
                    ))
            })
            .when(view.showing_selected(), |paper| {
                paper.child(copy::pick(
                    locale,
                    "Selected across all categories",
                    "所有分类的已选项",
                ))
            })
            .when(view.hidden_tool_rows() > 0, |c| {
                c.child(ui::muted(
                    t,
                    copy::clean_ai_tool_rows(locale, view.hidden_tool_rows()),
                ))
            })
            .child(ui::divider(t))
            .when_some(view.preview(), |c, preview| {
                c.child(
                    preview_status(
                        t,
                        locale,
                        "clean-ai-preview-status",
                        ready,
                        copy::clean_ai_digest_line(locale, &preview.digest, preview.count),
                    )
                    .accessibility_id("clean-ai-preview-status"),
                )
            })
            .child(self.pager(t, "ai-page-up", "ai-page-down", cx))
            .child(rows)
            .into_any_element()
    }

    fn clean_ai_recovery(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let view = self.session.clean_ai();
        let mut list = div().flex().flex_col().gap(ui::SPACE_1);
        if let Some(issue) = view.recovery_issue() {
            let text = clean_outcome_line(locale, issue);
            list = list.child(
                ui::banner(t, Tone::Warning, text)
                    .id("clean-ai-recovery-issue")
                    .accessibility_id("clean-ai-recovery-issue")
                    .role(gpui::Role::Status)
                    .aria_label(text),
            );
        }
        if view.recovery_loaded() {
            let count = view.recovery().len();
            let text = if count == 0 {
                copy::clean_ai_recovery_empty(locale).to_string()
            } else {
                format!("{}: {count}", copy::clean_ai_recovery_title(locale))
            };
            list = list.child(
                ui::muted(t, text.clone())
                    .id("clean-ai-bundles")
                    .accessibility_id("clean-ai-bundles")
                    .role(gpui::Role::Status)
                    .aria_label(text),
            );
        }
        for bundle in view.recovery() {
            let bundle_id = bundle.id.clone();
            let accessible_id = bundle.id.clone();
            list = list.child(
                self.reveal_section(
                    div().id(SharedString::from(format!("clean-ai-bundle-{bundle_id}"))),
                    cx,
                )
                .flex()
                .flex_row()
                .items_center()
                .gap(ui::SPACE_1)
                .px(ui::SPACE_2)
                .py(ui::SPACE_1)
                .rounded(ui::RADIUS_ITEM)
                .bg(t.well.color())
                .child(ui::icon("history", t.muted))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(bundle.relative_path.clone())
                        .child(ui::muted(t, bundle.id.clone())),
                )
                .child(
                    ui::button(
                        t,
                        ElementId::Name(SharedString::from(format!(
                            "clean-ai-restore-{bundle_id}"
                        ))),
                        copy::clean_ai_restore_action(locale),
                        ButtonKind::Secondary,
                    )
                    .accessibility_id(SharedString::from(format!("clean-ai-restore-{bundle_id}")))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.clean_ai_restore(accessible_id.clone(), cx)
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.clean_ai_restore(bundle_id.clone(), cx)
                    })),
                ),
            );
        }
        if let Some(plan) = view.planned_restore()
            && let Some(target) = plan.targets.first()
        {
            let text =
                copy::clean_ai_restore_ready(locale, &target.relative_path, &target.content_sha256);
            list = list.child(
                ui::banner(t, Tone::Info, text.clone())
                    .id("clean-ai-restore-plan")
                    .accessibility_id("clean-ai-restore-plan")
                    .role(gpui::Role::Status)
                    .aria_label(text),
            );
        }
        if let Some(bundle) = view.restore_refused_bundle() {
            list = list.child(ui::banner(
                t,
                Tone::Warning,
                format!("{} {bundle}", copy::clean_ai_restore_refused(locale)),
            ));
        }
        ui::paper(t)
            .p(ui::SPACE_3)
            .gap(ui::SPACE_2)
            .child(
                self.reveal_section(
                    ui::card_header(t, copy::clean_ai_recovery_title(locale))
                        .id("clean-ai-recovery"),
                    cx,
                )
                .child(
                    ui::icon_button(
                        t,
                        "clean-ai-recovery-refresh",
                        "refresh",
                        copy::clean_ai_recovery_refresh(locale),
                        ButtonKind::Ghost,
                    )
                    .accessibility_id("clean-ai-recovery-refresh")
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| this.clean_ai_refresh_recovery(cx)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.clean_ai_refresh_recovery(cx))),
                ),
            )
            .child(list)
            .into_any_element()
    }
}

fn category_index(category: clean_map::MapCategory) -> usize {
    use clean_map::MapCategory;
    match category {
        MapCategory::BuildOutput => 0,
        MapCategory::SafeToClear => 1,
        MapCategory::AgentHistory => 2,
        MapCategory::AiModels => 3,
        MapCategory::Docker => 4,
        MapCategory::SystemApps => 5,
        MapCategory::Other => 6,
    }
}
