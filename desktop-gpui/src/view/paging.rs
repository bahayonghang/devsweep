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
}

fn reveal(scroll: &gpui::ScrollHandle, top: gpui::Pixels, bottom: gpui::Pixels) {
    let viewport = scroll.bounds();
    let delta = if top < viewport.top() {
        viewport.top() - top
    } else {
        (viewport.bottom() - bottom).min(px(0.0))
    };
    let mut offset = scroll.offset();
    offset.y = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.0));
    scroll.set_offset(offset);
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
        let geometry = gpui::ScrollHandle::new();
        let id = id.to_owned();
        row.track_focus(handle)
            .track_scroll(&geometry)
            .on_action(cx.listener(move |this, _: &RevealCleanFocus, _, cx| {
                if !this.session.focus_visible_row(&id) {
                    return;
                }
                let bounds = geometry.bounds();
                let rows = &this.paging.rows;
                let old = rows.offset().y;
                if nested {
                    reveal(rows, bounds.top(), bounds.bottom());
                }
                let shift = rows.offset().y - old;
                reveal(
                    &this.paging.page,
                    bounds.top() + shift,
                    bounds.bottom() + shift,
                );
                cx.notify();
            }))
    }

    pub(super) fn reveal_section(
        &self,
        section: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let geometry = gpui::ScrollHandle::new();
        section.track_scroll(&geometry).on_action(cx.listener(
            move |this, _: &RevealCleanFocus, _, cx| {
                let bounds = geometry.bounds();
                reveal(&this.paging.page, bounds.top(), bounds.bottom());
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
