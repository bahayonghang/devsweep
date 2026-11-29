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
                    material: WindowMaterial::default(),
                    bundled_font: true,
                    save_error: None,
                    search: input.clone(),
                    font_search: input,
                    fonts: crate::fonts::FontCatalogue::default(),
                    software_sort_open: false,
                    analyze_menu: None,
                    clean_page_scroll: gpui::ScrollHandle::new(),
                    clean_rows_scroll: gpui::ScrollHandle::new(),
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
