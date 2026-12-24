//! Explicit confirmation is a control activation, never a shell shortcut.
use super::*;
use crate::shell::Confirmation;
use std::{cell::Cell, rc::Rc};

impl ShellView {
    pub(super) fn confirmation_button(
        &self,
        t: &Theme,
        id: &'static str,
        label: &'static str,
        kind: ButtonKind,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let Some(ticket) = self
            .session
            .confirmation()
            .filter(|ticket| ticket.control_id() == id)
        else {
            return ui::button(t, id, label, ButtonKind::Disabled).accessibility_id(id);
        };
        // Tab focus, a held key and pending mouse clicks belong to one preview.
        // Keep the automation name stable but give a new review a new GPUI id.
        let visible = Rc::new(Cell::new(false));
        let painted = visible.clone();
        let view = cx.entity().downgrade();
        let activate = move |_window: &mut Window, app: &mut App| {
            if !visible.get() {
                return;
            }
            #[cfg(windows)]
            if !crate::tray::main_visible(_window) {
                return;
            }
            let _ = view.update(app, |this, cx| {
                if (this.session.shell().mode() == Mode::Software && this.software_sort_open)
                    || (this.session.shell().mode() == Mode::Analyze && this.analyze_menu.is_some())
                {
                    return;
                }
                let started = this.session.confirm(ticket);
                if matches!(ticket, Confirmation::Clean(_) | Confirmation::Ai(_)) {
                    this.after_clean_action(started, cx);
                } else {
                    cx.notify();
                }
            });
        };
        let invoke = activate.clone();
        ui::button(t, (id, ticket.generation()), label, kind)
            .accessibility_id(id)
            .relative()
            .child(
                gpui::canvas(
                    |bounds, window, _| window.content_mask().bounds.contains(&bounds.center()),
                    move |_, in_view, _, _| painted.set(in_view),
                )
                .absolute()
                .inset_0(),
            )
            .capture_key_down(|event, window, _| {
                if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    window.prevent_default();
                }
            })
            .on_click(move |_, window, app| activate(window, app))
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, app| {
                invoke(window, app)
            })
    }

    pub(super) fn close_notice(&self, t: &Theme) -> Option<gpui::Stateful<gpui::Div>> {
        self.session.close_blocked().then(|| {
            let message = copy::pick(
                self.session.locale(),
                "A change is still running. Wait for the result before closing.",
                "操作仍在执行，请等待结果后再关闭窗口。",
            );
            ui::notice(t, Tone::Warning, message)
                .id("close-blocked")
                .accessibility_id("close-blocked")
                .role(gpui::Role::Status)
                .aria_label(message)
                .flex_shrink_0()
        })
    }
}
