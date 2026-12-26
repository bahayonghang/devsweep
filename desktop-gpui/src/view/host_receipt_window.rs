//! Native acceptance windows mounting the production review surfaces.
//! The ShellView itself is never mounted, so it cannot start its render workers.
use super::*;

struct HostReceipt {
    shell: Entity<ShellView>,
    theme: Theme,
    surface: ReceiptSurface,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReceiptSurface {
    Host,
    Optimize,
    Software,
    Clean,
}

impl Render for HostReceipt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16.));
        if self.surface != ReceiptSurface::Host {
            let page = self.shell.update(cx, |shell, cx| {
                if self.surface == ReceiptSurface::Software {
                    // Only the opt-in test fixture constructs this view. Drive its injected
                    // executor jobs after actual row, review and confirmation interactions.
                    for job in shell.session.take_jobs() {
                        shell.session.apply_job(job.run());
                    }
                    shell.software_page(&self.theme, window, cx)
                } else if self.surface == ReceiptSurface::Clean {
                    shell.clean_page(&self.theme, window, cx)
                } else {
                    shell.optimize_page(&self.theme, cx)
                }
            });
            return div()
                .when(self.surface == ReceiptSurface::Software, |node| {
                    node.flex().flex_col().min_h_0()
                })
                .size_full()
                .p(ui::SPACE_4)
                .bg(self.theme.sheet_solid.color())
                .text_color(rgb(self.theme.ink))
                .font_family(ui::FONT_FAMILY)
                .text_size(ui::TYPE_BODY)
                .child(page)
                .into_any_element();
        }
        let bar = self
            .shell
            .update(cx, |shell, cx| shell.host_review_bar(&self.theme, cx));
        div()
            .size_full()
            .p(ui::SPACE_4)
            .text_color(rgb(self.theme.ink))
            .bg(self.theme.sheet_solid.color())
            .font_family(ui::FONT_FAMILY)
            .text_size(ui::TYPE_BODY)
            .children(bar)
            .into_any_element()
    }
}

pub(crate) fn run_host_receipt(session: Session) {
    run_receipt(session, ReceiptSurface::Host);
}

pub(crate) fn run_update_receipt(session: Session) {
    run_receipt(session, ReceiptSurface::Optimize);
}

pub(crate) fn run_software_batch_receipt(session: Session) {
    run_receipt(session, ReceiptSurface::Software);
}

pub(crate) fn run_clean_receipt(session: Session) {
    run_receipt(session, ReceiptSurface::Clean);
}

/// Mount the production activation handlers, not the product's host-loading
/// pages. The only available action is the injected, paused synthetic update.
pub(crate) fn activation_controls(
    shell: &ShellView,
    t: &Theme,
    release: std::sync::mpsc::Sender<&'static str>,
    maximized: bool,
    cx: &mut Context<ShellView>,
) -> gpui::Stateful<gpui::Div> {
    let locale = shell.session.locale();
    let menu = shell.session.shell().menu_open();
    div()
        .id("activation-receipt")
        .role(gpui::Role::Application)
        .aria_label("DevSweep Atlas.Editor")
        .relative()
        .key_context(if menu { "ShellMenu" } else { "ShellRoot" })
        .track_focus(&shell.focus_handle)
        .on_action(cx.listener(ShellView::activate))
        .on_action(cx.listener(ShellView::focus_next_control))
        .on_action(cx.listener(ShellView::focus_prev_control))
        .on_action(cx.listener(ShellView::menu_toggle))
        .on_action(cx.listener(ShellView::back))
        .flex()
        .flex_col()
        .size_full()
        .gap(ui::SPACE_2)
        .p(ui::SPACE_3)
        .font_family(ui::FONT_FAMILY)
        .text_size(ui::TYPE_BODY)
        .bg(t.sheet_solid.color())
        .text_color(rgb(t.ink))
        .child(caption_buttons(t, locale, maximized, cx))
        .children(shell.close_notice(t))
        .child(div().h(rems(2.25)).child(shell.search.clone()))
        .child(div().h(rems(2.25)).child(shell.font_search.clone()))
        .child(
            ui::list_row(t, "fixture-row", false, false)
                .aria_label("Atlas.Editor")
                .child("Atlas.Editor")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session
                        .activate_mode_row(Mode::Software, "Atlas.Editor");
                    cx.notify();
                })),
        )
        .child(
            ui::button(
                t,
                "fixture-menu",
                copy::menu_label(locale),
                ButtonKind::Secondary,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.session.toggle_menu();
                cx.notify();
            })),
        )
        .children(shell.host_review_bar(t, cx))
        .when(shell.session.host_action_busy(), |root| {
            root.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(ui::SPACE_2)
                    .child(
                        ui::button(
                            t,
                            "fixture-tray-exit",
                            copy::pick(locale, "Tray exit", "托盘退出"),
                            ButtonKind::Secondary,
                        )
                        .accessibility_id("fixture-tray-exit")
                        .on_click(|_, _, cx| {
                            cx.global::<tray_panel::Runtime>()
                                .tray
                                .emit(crate::tray::Event::Exit)
                        })
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            |_, _, cx| {
                                cx.global::<tray_panel::Runtime>()
                                    .tray
                                    .emit(crate::tray::Event::Exit)
                            },
                        ),
                    )
                    .child(
                        ui::button(
                            t,
                            "fixture-release",
                            copy::pick(locale, "Release fixture", "结束模拟操作"),
                            ButtonKind::Secondary,
                        )
                        .accessibility_id("fixture-release")
                        .on_a11y_action(gpui::AccessibleAction::Click, {
                            let release = release.clone();
                            move |_, _, _| {
                                let _ = release.send("updated");
                            }
                        })
                        .on_click(move |_, _, _| {
                            let _ = release.send("updated");
                        }),
                    ),
            )
        })
        .when(
            shell.session.host_review().phase == Phase::Finished,
            |root| {
                root.child(
                    div()
                        .id("fixture-terminal")
                        .role(gpui::Role::Status)
                        .accessibility_id("fixture-terminal")
                        .aria_label("Atlas.Editor")
                        .child("Atlas.Editor"),
                )
            },
        )
        .when(menu, |root| {
            root.child(shell.brand_menu(t, locale, shell.session.shell().menu_index(), cx))
        })
}

fn run_receipt(session: Session, surface: ReceiptSurface) {
    application().with_assets(PackagedAssets).run(move |cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(ui::FONT_BYTES)])
            .expect("fixture font");
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let theme = Theme::for_preferences(session.theme(), false, false);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    match surface {
                        ReceiptSurface::Software => size(px(980.), px(830.)),
                        ReceiptSurface::Clean => size(px(980.), px(800.)),
                        ReceiptSurface::Optimize => size(px(860.), px(620.)),
                        ReceiptSurface::Host => size(px(860.), px(340.)),
                    },
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some(WINDOW_TITLE.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| {
                let input = cx.new(|cx| {
                    TextInput::new_secondary(
                        cx,
                        "",
                        "receipt-unused",
                        accessible_control(session.locale(), AccessibleSlot::CleanSearch),
                    )
                });
                let shell = cx.new(|cx| ShellView {
                    session,
                    focus_handle: cx.focus_handle(),
                    scope_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                    material: WindowMaterial::default(),
                    bundled_font: true,
                    save_error: None,
                    search: input.clone(),
                    font_search: input,
                    fonts: crate::fonts::FontCatalogue::default(),
                    analyze_menu: None,
                    analyze_expiry: None,
                    paging: Default::default(),
                    support: page_support::Support::new(cx),
                    was_clean_scanning: false,
                });
                cx.new(|cx| {
                    cx.observe(&shell, |_, _, cx| cx.notify()).detach();
                    HostReceipt {
                        shell,
                        theme,
                        surface,
                    }
                })
            },
        )
        .expect("open receipt window");
    });
}
