//! The shell owns the page and cursor. Native handles exist for this page only.
use super::*;
use crate::shell::{NavKey, VISIBLE_ROW_CAPACITY};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Paging {
    mode: Option<Mode>,
    pub(super) handles: HashMap<String, FocusHandle>,
    pub(super) request_focus: bool,
    pub(super) page: gpui::ScrollHandle,
    pub(super) rows: gpui::ScrollHandle,
    pub(super) review: host_review::EvidenceScroll,
}

pub(super) enum FocusTarget {
    Section,
    Group,
    Font,
    Row { id: String, nested: bool },
    AnalyzeTile(u32),
}

impl FocusTarget {
    fn page_bounds(
        &self,
        mut bounds: Bounds<gpui::Pixels>,
        reveal_rows: impl FnOnce(Bounds<gpui::Pixels>) -> gpui::Pixels,
    ) -> Bounds<gpui::Pixels> {
        if matches!(
            self,
            Self::Group | Self::Font | Self::Row { nested: true, .. }
        ) {
            bounds.origin.y += reveal_rows(bounds);
        }
        bounds
    }
}

fn reveal_delta(viewport: Bounds<gpui::Pixels>, bounds: Bounds<gpui::Pixels>) -> gpui::Pixels {
    if bounds.top() < viewport.top() {
        viewport.top() - bounds.top()
    } else {
        (viewport.bottom() - bounds.bottom()).min(px(0.0))
    }
}

pub(super) fn reveal(scroll: &gpui::ScrollHandle, bounds: Bounds<gpui::Pixels>) -> gpui::Pixels {
    let delta = reveal_delta(scroll.bounds(), bounds);
    let mut offset = scroll.offset();
    let old = offset.y;
    offset.y = (old + delta).clamp(-scroll.max_offset().y, px(0.0));
    scroll.set_offset(offset);
    offset.y - old
}

impl ShellView {
    pub(super) fn prepare_paging(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shell = self.session.shell();
        let mode = shell.mode();
        let paging = &mut self.paging;
        if paging.mode != Some(mode) {
            *paging = Paging {
                mode: Some(mode),
                ..Default::default()
            };
        }
        let requested = std::mem::take(&mut paging.request_focus);
        if shell.surface() != Surface::Mode
            || shell.menu_open()
            || shell.screen_covered()
            || self.analyze_menu.is_some()
        {
            return;
        }
        let reviewing = match mode {
            Mode::Optimize => self.session.batch().showing_review(),
            Mode::Software | Mode::Status => {
                self.session.host_review().phase != crate::host_review::Phase::Idle
            }
            _ => false,
        };
        paging
            .review
            .prepare_focus(reviewing, requested && mode == Mode::Status, window, cx);
        if reviewing && mode == Mode::Optimize {
            return;
        }
        let ids = shell.visible_row_ids(mode);
        let had_focus = paging
            .handles
            .values()
            .any(|handle| handle.is_focused(window));
        if paging.handles.len() != ids.len()
            || ids.iter().any(|id| !paging.handles.contains_key(id))
        {
            paging.handles.retain(|id, _| ids.contains(id));
            for id in ids {
                if !paging.handles.contains_key(id) {
                    paging
                        .handles
                        .insert(id.clone(), cx.focus_handle().tab_stop(true));
                }
            }
        }
        if (requested || had_focus)
            && let Some(id) = shell.focused_row(mode)
            && let Some(handle) = paging.handles.get(id)
            && (requested || !handle.is_focused(window))
        {
            let handle = handle.clone();
            let view = cx.weak_entity();
            // Move only after the target page has been laid out. A second key,
            // filter or mode switch can supersede this request before then.
            window.on_next_frame(move |window, cx| {
                let Some(view) = view.upgrade() else { return };
                let this = view.read(cx);
                let shell = this.session.shell();
                if shell.mode() == mode
                    && shell.surface() == Surface::Mode
                    && !shell.menu_open()
                    && !shell.screen_covered()
                    && this.analyze_menu.is_none()
                    && shell
                        .focused_row(mode)
                        .and_then(|id| this.paging.handles.get(id))
                        == Some(&handle)
                {
                    window.focus(&handle, cx);
                    window.dispatch_action(Box::new(RevealCleanFocus), cx);
                }
            });
        }
    }

    pub(super) fn move_cursor(&mut self, key: NavKey, cx: &mut Context<Self>) {
        if self.analyze_menu.is_none() {
            self.session.apply_key(key);
            self.paging.request_focus = true;
            cx.notify();
        }
    }

    pub(super) fn turn_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        let step = VISIBLE_ROW_CAPACITY as isize;
        if self.analyze_menu.is_none()
            && self.session.scroll_rows(if forward { step } else { -step })
        {
            self.paging.request_focus = true;
            cx.notify();
        }
    }

    pub(super) fn paged_row(
        &self,
        row: gpui::Stateful<gpui::Div>,
        id: &str,
        nested: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let Some(handle) = self.paging.handles.get(id) else {
            return row;
        };
        self.reveal_target(
            row.track_focus(handle),
            FocusTarget::Row {
                id: id.to_owned(),
                nested,
            },
            cx,
        )
    }

    pub(super) fn reveal_section(
        &self,
        section: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.reveal_target(section, FocusTarget::Section, cx)
    }

    pub(super) fn reveal_target(
        &self,
        control: gpui::Stateful<gpui::Div>,
        target: FocusTarget,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let geometry = gpui::ScrollHandle::new();
        control.track_scroll(&geometry).on_action(cx.listener(
            move |this, _: &RevealCleanFocus, _, cx| {
                match &target {
                    FocusTarget::Row { id, .. } if !this.session.focus_visible_row(id) => return,
                    FocusTarget::AnalyzeTile(id) => this.session.analyze_context_focus(*id),
                    _ => {}
                }
                let rows = match target {
                    FocusTarget::Font => &this.support.font_list,
                    _ => &this.paging.rows,
                };
                let bounds = target.page_bounds(geometry.bounds(), |b| reveal(rows, b));
                let viewport = this
                    .support
                    .scroll(this.session.shell().surface())
                    .unwrap_or(&this.paging.page);
                reveal(viewport, bounds);
                cx.notify();
            },
        ))
    }

    pub(super) fn pager(
        &self,
        t: &Theme,
        previous: &'static str,
        next: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let shell = self.session.shell();
        let page = shell.row_page(shell.mode());
        let locale = self.session.locale();
        let hidden = self.session.hidden_selection_count();
        let mut range = format!(
            "{}–{} / {}",
            (page.start + 1).min(page.total),
            page.end,
            page.total
        );
        if hidden > 0 {
            match locale {
                copy::Locale::En => range.push_str(&format!(" · {hidden} selected outside filter")),
                copy::Locale::ZhCn => range.push_str(&format!(" · 筛选外已选 {hidden} 项")),
            }
        }
        let range = SharedString::from(range);
        let buttons = [
            (
                previous,
                false,
                page.start > 0,
                "chevron-left",
                copy::pick(locale, "Previous", "上一页"),
            ),
            (
                next,
                true,
                page.end < page.total,
                "chevron-right",
                copy::pick(locale, "Next", "下一页"),
            ),
        ]
        .map(|(id, forward, enabled, icon, label)| {
            ui::icon_button(
                t,
                id,
                icon,
                label,
                if enabled {
                    ButtonKind::Ghost
                } else {
                    ButtonKind::Disabled
                },
            )
            .accessibility_id(id)
            .when(enabled, |button| {
                button
                    .on_click(cx.listener(move |this, _, _, cx| this.turn_page(forward, cx)))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| this.turn_page(forward, cx)),
                    )
            })
        });
        self.reveal_section(div().id("row-pager"), cx)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(ui::SPACE_1)
            .child(
                ui::muted(t, range.clone())
                    .id("row-page-range")
                    .role(gpui::Role::Status)
                    .accessibility_id("row-page-range")
                    .aria_label(range)
                    .font_features(ui::tabular_numerals()),
            )
            .child(div().flex().flex_wrap().gap(ui::SPACE_1).children(buttons))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_reveals_group_headers_and_font_choices_inside_both_viewports() {
        let rect = |top, height| Bounds {
            origin: gpui::point(px(0.), px(top)),
            size: size(px(400.), px(height)),
        };
        let page = rect(0., 150.);
        for target in [FocusTarget::Group, FocusTarget::Font] {
            for (rows, item, expected_top) in [
                (rect(40., 130.), rect(164., 32.), 118.),
                (rect(-20., 130.), rect(-42., 32.), 0.),
            ] {
                let visible = target.page_bounds(item, |b| reveal_delta(rows, b));
                assert!(visible.top() >= rows.top() && visible.bottom() <= rows.bottom());
                assert_eq!(
                    visible.top() + reveal_delta(page, visible),
                    px(expected_top)
                );
            }
        }
    }
}
