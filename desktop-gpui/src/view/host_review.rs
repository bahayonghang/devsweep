//! Fixed, keyboard reachable confirmation shared by the authorized host actions.
use super::*;
use crate::host_review::Phase;

#[cfg(all(windows, test))]
#[path = "host_receipt_window.rs"]
pub(crate) mod receipt;

#[derive(Default)]
pub(super) struct EvidenceScroll {
    handle: gpui::ScrollHandle,
    focus: Option<FocusHandle>,
    return_to: Option<FocusHandle>,
    identity: std::cell::Cell<Option<(u64, Phase)>>,
}

impl EvidenceScroll {
    pub(super) fn prepare_focus(
        &mut self,
        active: bool,
        return_requested: bool,
        window: &mut Window,
        cx: &mut Context<ShellView>,
    ) {
        if active && self.focus.is_none() {
            self.return_to = window.focused(cx);
            let handle = cx.focus_handle().tab_stop(true);
            self.focus = Some(handle.clone());
            let view = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                if let Some(view) = view.upgrade()
                    && view.read(cx).paging.review.focus.as_ref() == Some(&handle)
                {
                    window.focus(&handle, cx);
                }
            });
        } else if !active && self.focus.take().is_some() {
            if let Some(handle) = self.return_to.take().filter(|_| return_requested) {
                window.focus(&handle, cx);
            }
            self.identity.set(None);
        }
    }
}

fn evidence_offset(
    current: gpui::Pixels,
    height: gpui::Pixels,
    end: gpui::Pixels,
    action: &dyn Action,
) -> gpui::Pixels {
    let fraction = if action.partial_eq(&CleanPageDown) {
        -0.70
    } else if action.partial_eq(&CleanPageUp) {
        0.70
    } else if action.partial_eq(&MenuUp) {
        0.20
    } else {
        -0.20
    };
    (current + height * fraction).clamp(-end, px(0.))
}

impl ShellView {
    fn read_evidence<A: Action>(&mut self, action: &A, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let scroll = &self.paging.review.handle;
        let mut offset = scroll.offset();
        offset.y = evidence_offset(
            offset.y,
            scroll.bounds().size.height,
            scroll.max_offset().y,
            action,
        );
        scroll.set_offset(offset);
        cx.notify();
    }

    pub(super) fn review_reader(
        &self,
        t: &Theme,
        generation: u64,
        phase: Phase,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let scroll = &self.paging.review;
        let key = Some((generation, phase));
        if scroll.identity.replace(key) != key {
            scroll.handle.set_offset(Default::default());
        }
        div()
            .id("host-review-details")
            .accessibility_id("host-review-details")
            .role(gpui::Role::Group)
            .aria_label(copy::pick(
                self.session.locale(),
                "Review evidence. Use arrow keys or Page Up and Page Down.",
                "复核证据。按上下方向键或翻页键滚动。",
            ))
            .when_some(scroll.focus.as_ref(), |reader, focus| {
                reader.track_focus(focus)
            })
            .track_scroll(&scroll.handle)
            .overflow_y_scroll()
            .min_w_0()
            .border_1()
            .border_color(ui::NO_EDGE)
            .rounded(ui::RADIUS_ITEM)
            .keyboard_focus(t)
            .on_action(cx.listener(Self::read_evidence::<CleanPageDown>))
            .on_action(cx.listener(Self::read_evidence::<CleanPageUp>))
            .on_action(cx.listener(Self::read_evidence::<MenuDown>))
            .on_action(cx.listener(Self::read_evidence::<MenuUp>))
    }

    fn dismiss_host(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.session.host_review().generation == generation {
            self.session.dismiss_or_cancel_host_review();
            self.paging.request_focus = self.session.host_review().phase == Phase::Idle;
            cx.notify();
        }
    }
    pub(super) fn host_review_bar(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let review = self.session.host_review();
        if review.phase == Phase::Idle
            && (!self.session.host_action_busy() || self.session.batch().running())
        {
            return None;
        }
        let locale = self.session.locale();
        let generation = review.generation;
        let ready = review.phase == Phase::Ready && !self.session.host_action_busy();
        let leftovers = self.session.can_review_leftovers();
        let restore = review.results.iter().any(|result| result.reverse.is_some());
        let mut details = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(ui::SPACE_1)
            .p(ui::SPACE_1);
        for (index, line) in self.session.host_review_lines().into_iter().enumerate() {
            let label = SharedString::from(line);
            details = details.child(
                div()
                    .id(("host-evidence", index))
                    .role(if index == 0 {
                        gpui::Role::Status
                    } else {
                        gpui::Role::Label
                    })
                    .aria_label(label.clone())
                    .when(index == 0, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .flex_shrink_0()
                    .w_full()
                    .child(label),
            );
        }
        if let [
            crate::host_review::Prepared {
                plan:
                    crate::host_review::Plan::LeftoverChoices {
                        candidates,
                        read_only,
                    },
                ..
            },
        ] = review.prepared.as_slice()
        {
            for row in read_only {
                details = details.child(ui::muted(t, copy::leftover_read_only(locale, row)));
            }
            for (index, item) in candidates.iter().enumerate() {
                let path = item.path.display().to_string();
                let action = format!(
                    "{} {}",
                    copy::pick(locale, "Review directory", "审阅目录"),
                    index + 1
                );
                let geometry = gpui::ScrollHandle::new();
                details = details
                    .child(div().w_full().child(format!("{}. {path}", index + 1)))
                    .child(
                        ui::button(
                            t,
                            ("host-leftover-choice", index),
                            action.clone(),
                            ButtonKind::Secondary,
                        )
                        .aria_label(SharedString::from(format!("{action}: {path}")))
                        .track_scroll(&geometry)
                        .on_action(cx.listener(move |this, _: &RevealCleanFocus, _, cx| {
                            paging::reveal(&this.paging.review.handle, geometry.bounds());
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.choose_leftover(generation, index);
                            cx.notify();
                        }))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, move |this, cx| {
                                this.session.choose_leftover(generation, index);
                                cx.notify();
                            }),
                        ),
                    );
            }
        }
        let cancel_label = match review.phase {
            Phase::Running => copy::pick(locale, "Request cancellation", "请求取消"),
            Phase::Preparing => copy::pick(locale, "Cancel review", "取消审阅"),
            Phase::Idle => copy::pick(locale, "Waiting for result", "等待结果"),
            _ => copy::pick(locale, "Back to list", "返回列表"),
        };
        Some(
            ui::overlay(t)
                .id("host-action-review")
                .role(gpui::Role::Group)
                .aria_label(copy::pick(locale, "Review host changes", "审阅主机更改"))
                .accessibility_id("host-action-review")
                .gap(ui::SPACE_1)
                .p(ui::SPACE_1)
                .on_action(cx.listener(move |this, _: &Back, _, cx| {
                    cx.stop_propagation();
                    this.dismiss_host(generation, cx);
                }))
                .child(
                    self.review_reader(t, generation, review.phase, cx)
                        .h(rems(6.5))
                        .child(details),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap(ui::SPACE_1)
                        .child(
                            ui::button(
                                t,
                                "host-action-cancel",
                                cancel_label,
                                if review.phase == Phase::Idle {
                                    ButtonKind::Disabled
                                } else {
                                    ButtonKind::Secondary
                                },
                            )
                            .accessibility_id("host-action-cancel")
                            .when(
                                review.phase != Phase::Idle,
                                |button| {
                                    button
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.dismiss_host(generation, cx)
                                        }))
                                        .on_a11y_action(
                                            gpui::AccessibleAction::Click,
                                            on_view_a11y(cx, move |this, cx| {
                                                this.dismiss_host(generation, cx)
                                            }),
                                        )
                                },
                            ),
                        )
                        .when(leftovers, |row| {
                            row.child(
                                ui::button(
                                    t,
                                    "host-leftovers",
                                    copy::pick(locale, "Review leftovers", "审阅卸载残留"),
                                    ButtonKind::Secondary,
                                )
                                .accessibility_id("host-leftovers")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session.review_leftovers(generation);
                                    cx.notify();
                                }))
                                .on_a11y_action(
                                    gpui::AccessibleAction::Click,
                                    on_view_a11y(cx, move |this, cx| {
                                        this.session.review_leftovers(generation);
                                        cx.notify();
                                    }),
                                ),
                            )
                        })
                        .when(restore, |row| {
                            row.child(
                                ui::button(
                                    t,
                                    "host-action-restore",
                                    copy::pick(locale, "Review reverse change", "审阅恢复更改"),
                                    ButtonKind::Secondary,
                                )
                                .accessibility_id("host-action-restore")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session.host_preview_restore();
                                    cx.notify();
                                }))
                                .on_a11y_action(
                                    gpui::AccessibleAction::Click,
                                    on_view_a11y(cx, |this, cx| {
                                        this.session.host_preview_restore();
                                        cx.notify();
                                    }),
                                ),
                            )
                        })
                        .when_some(review.intents.first().filter(|_| ready), |row, intent| {
                            use crate::host_review::Intent;
                            let kind = match intent {
                                Intent::Process { .. }
                                | Intent::Uninstall(_)
                                | Intent::Leftovers(_) => ButtonKind::Danger,
                                _ => ButtonKind::Primary,
                            };
                            row.child(self.confirmation_button(
                                t,
                                "host-action-confirm",
                                intent.confirmation_label(locale),
                                kind,
                                cx,
                            ))
                        }),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_reader_reaches_both_edges_of_long_evidence_without_skipping_a_line() {
        let height = px(108.);
        let bottom = px(603.);
        let mut y = px(0.);
        for _ in 0..10 {
            let next = evidence_offset(y, height, bottom, &CleanPageDown);
            assert!(next <= y && y - next < height);
            y = next;
        }
        assert_eq!(y, -bottom);
        assert!(evidence_offset(y, height, bottom, &MenuUp) > y);
        for _ in 0..10 {
            y = evidence_offset(y, height, bottom, &CleanPageUp);
        }
        assert_eq!(y, px(0.));
    }
}
