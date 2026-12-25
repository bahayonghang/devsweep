//! Settings and the supporting destinations opened from the beaver menu.

use super::*;
use crate::preferences::DesktopMotion;

pub(super) struct Support {
    scrolls: [gpui::ScrollHandle; 5],
    pub(super) font_list: gpui::ScrollHandle,
    pub(super) menu: FocusHandle,
    pub(super) menu_items: [FocusHandle; MENU.len()],
    pub(super) settings: FocusHandle,
    pub(super) back: FocusHandle,
    diagnostics: FocusHandle,
    fonts: FocusHandle,
    route: SupportFocus,
    compact: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Destination {
    Back,
    Menu,
    MenuItem(usize),
    Settings,
    Diagnostics,
    Fonts,
    FontSearch,
}

struct SupportFocus {
    previous: Surface,
    menu_item: Option<usize>,
    from_menu: bool,
    fonts_open: bool,
}

impl SupportFocus {
    fn new() -> Self {
        Self {
            previous: Surface::Mode,
            menu_item: None,
            from_menu: false,
            fonts_open: false,
        }
    }

    fn update(&mut self, session: &Session, fonts_open: bool) -> Option<Destination> {
        let shell = session.shell();
        let surface = shell.surface();
        let previous = std::mem::replace(&mut self.previous, surface);
        let menu = shell.menu_open().then(|| shell.menu_index());
        let last_item = std::mem::replace(&mut self.menu_item, menu);
        let had_fonts = std::mem::replace(&mut self.fonts_open, fonts_open);

        if let Some(item) = menu {
            return (last_item != menu).then_some(Destination::MenuItem(item));
        }
        if surface != previous {
            if surface == Surface::Mode {
                return Some(if self.from_menu {
                    Destination::Menu
                } else {
                    Destination::Settings
                });
            }
            if surface == Surface::Settings
                && previous == Surface::Diagnostics
                && last_item.is_none()
            {
                return Some(Destination::Diagnostics);
            }
            if surface != Surface::Diagnostics {
                self.from_menu = last_item.is_some();
            }
            return Some(Destination::Back);
        }
        if last_item.is_some() {
            return Some(Destination::Menu);
        }
        if surface == Surface::Settings && had_fonts != fonts_open {
            return Some(if fonts_open {
                Destination::FontSearch
            } else {
                Destination::Fonts
            });
        }
        None
    }
}

impl Support {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            scrolls: Default::default(),
            font_list: gpui::ScrollHandle::new(),
            menu: cx.focus_handle().tab_stop(true),
            menu_items: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            settings: cx.focus_handle().tab_stop(true),
            back: cx.focus_handle().tab_stop(true),
            diagnostics: cx.focus_handle().tab_stop(true),
            fonts: cx.focus_handle().tab_stop(true),
            route: SupportFocus::new(),
            compact: true,
        }
    }

    pub(super) fn scroll(&self, surface: Surface) -> Option<&gpui::ScrollHandle> {
        Some(
            &self.scrolls[match surface {
                Surface::Settings => 3,
                Surface::Diagnostics => 4,
                other => other.support_index()?,
            }],
        )
    }
}

impl ShellView {
    pub(super) fn update_support_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.support;
        state.compact = window.viewport_size().width < window.rem_size() * 55.0;
        let Some(destination) = state.route.update(&self.session, self.fonts.open) else {
            return;
        };
        let target = match destination {
            Destination::Back => &state.back,
            Destination::Menu => &state.menu,
            Destination::MenuItem(index) => &state.menu_items[index],
            Destination::Settings => &state.settings,
            Destination::Diagnostics => &state.diagnostics,
            Destination::Fonts => &state.fonts,
            Destination::FontSearch => &self.font_search.focus_handle(cx),
        };
        window.focus(target, cx);
        if matches!(destination, Destination::Fonts | Destination::FontSearch) {
            // The list changes the page geometry. Reveal only after layout and
            // only if a subsequent key hasn't moved focus elsewhere.
            let target = target.clone();
            window.on_next_frame(move |window, cx| {
                if target.is_focused(window) {
                    window.dispatch_action(Box::new(RevealCleanFocus), cx);
                }
            });
        }
    }

    fn load_fonts(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if !self.fonts.begin(refresh) {
            return;
        }
        let text_system = cx.text_system().clone();
        let catalogue = cx
            .background_executor()
            .spawn(async move { text_system.all_font_names() });
        cx.spawn(async move |this, cx| {
            let names = catalogue.await;
            let _ = this.update(cx, |this, cx| {
                this.fonts.complete(names);
                cx.notify();
            });
        })
        .detach();
    }

    fn font_settings(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let selected = self.session.font().clone();
        let selected_label = match &selected {
            DesktopFont::System {} => copy::pick(locale, "App default", "应用默认").to_owned(),
            DesktopFont::Installed { family } => family.clone(),
        };
        let toggle = ui::button(
            t,
            "settings-font-toggle",
            if self.fonts.open {
                copy::pick(locale, "Close font list", "收起字体列表")
            } else {
                copy::pick(locale, "Choose font", "选择字体")
            },
            ButtonKind::Secondary,
        )
        .accessibility_id("settings-font-toggle")
        .track_focus(&self.support.fonts)
        .on_click(cx.listener(|this, _, _, cx| {
            this.fonts.open = !this.fonts.open;
            cx.notify();
        }))
        .on_a11y_action(
            gpui::AccessibleAction::Click,
            on_view_a11y(cx, |this, cx| {
                this.fonts.open = !this.fonts.open;
                cx.notify();
            }),
        );
        let mut section = div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_2)
            .child(self.setting_row(
                t,
                copy::pick(locale, "Font", "字体"),
                selected_label,
                self.reveal_section(toggle, cx),
            ));
        if self.fonts.missing(&selected) {
            section = section.child(ui::banner(t, Tone::Warning, copy::pick(locale,
                "The saved font is unavailable. Using the app default without changing your preference.",
                "保存的字体当前不可用，已回退为应用默认字体，原偏好仍保留。")));
        }
        if self.fonts.open {
            let busy = self.fonts.loading;
            let system_selected = matches!(selected, DesktopFont::System {});
            let mut list = div()
                .id("settings-font-list")
                .track_scroll(&self.support.font_list)
                .role(gpui::Role::List)
                .max_h(rems(11.0))
                .overflow_y_scroll()
                .flex()
                .flex_col();
            let system = ui::button(
                t,
                "settings-font-system",
                copy::pick(locale, "App default", "应用默认"),
                if system_selected {
                    ButtonKind::Secondary
                } else {
                    ButtonKind::Ghost
                },
            )
            .aria_selected(system_selected)
            .when(system_selected, |button| button.border_color(rgb(t.input)))
            .accessibility_id("settings-font-system")
            .on_click(cx.listener(|this, _, _, cx| {
                let _ = this.session.set_font(DesktopFont::System {});
                cx.notify();
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, |this, cx| {
                    let _ = this.session.set_font(DesktopFont::System {});
                    cx.notify();
                }),
            );
            list = list.child(self.reveal_target(system, paging::FocusTarget::Font, cx));
            for family in self.fonts.visible() {
                let chosen = selected
                    == (DesktopFont::Installed {
                        family: family.clone(),
                    });
                let select = family.clone();
                let accessible_select = family.clone();
                let option = ui::button(
                    t,
                    ElementId::Name(format!("settings-font-{family}").into()),
                    family,
                    if chosen {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .aria_selected(chosen)
                .when(chosen, |button| button.border_color(rgb(t.input)))
                .accessibility_id(SharedString::from(format!("settings-font-{select}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(error) = this.session.set_font(DesktopFont::Installed {
                        family: select.clone(),
                    }) {
                        this.save_error = Some(error.to_string());
                    }
                    cx.notify();
                }))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, move |this, cx| {
                        if let Err(error) = this.session.set_font(DesktopFont::Installed {
                            family: accessible_select.clone(),
                        }) {
                            this.save_error = Some(error.to_string());
                        }
                        cx.notify();
                    }),
                );
                list = list.child(self.reveal_target(option, paging::FocusTarget::Font, cx));
            }
            section = section.child(
                self.reveal_section(div().id("settings-font-tools"), cx)
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(ui::SPACE_1)
                    .child(
                        div()
                            .w(rems(22.0))
                            .max_w_full()
                            .child(self.font_search.clone()),
                    )
                    .child(
                        ui::button(
                            t,
                            "settings-font-refresh",
                            copy::pick(locale, "Refresh fonts", "刷新字体"),
                            if busy {
                                ButtonKind::Disabled
                            } else {
                                ButtonKind::Ghost
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_fonts(true, cx);
                            cx.notify();
                        }))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, |this, cx| {
                                this.load_fonts(true, cx);
                                cx.notify();
                            }),
                        ),
                    ),
            );
            if busy {
                section = section.child(ui::muted(
                    t,
                    copy::pick(locale, "Reading local fonts…", "正在读取本机字体…"),
                ));
            } else if self.fonts.families.as_ref().is_some_and(Vec::is_empty) {
                section = section.child(ui::muted(
                    t,
                    copy::pick(
                        locale,
                        "No local font families were reported. App default remains available.",
                        "未读取到本机字体，仍可选择应用默认字体。",
                    ),
                ));
            } else if self.fonts.count() == 0 {
                section = section.child(ui::muted(
                    t,
                    copy::pick(
                        locale,
                        "No matching fonts. Try another search.",
                        "没有匹配字体，请修改搜索条件。",
                    ),
                ));
            }
            section = section.child(list);
            if self.fonts.pages() > 1 {
                let first = self.fonts.page() == 0;
                let last = self.fonts.page() + 1 == self.fonts.pages();
                section = section.child(
                    self.reveal_section(div().id("settings-font-pages"), cx)
                        .flex()
                        .items_center()
                        .gap(ui::SPACE_1)
                        .child(
                            ui::button(
                                t,
                                "settings-font-previous",
                                copy::pick(locale, "Previous", "上一页"),
                                if first {
                                    ButtonKind::Disabled
                                } else {
                                    ButtonKind::Ghost
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.fonts.move_page(false);
                                cx.notify();
                            }))
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, |this, cx| {
                                    this.fonts.move_page(false);
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(ui::muted(
                            t,
                            format!("{} / {}", self.fonts.page() + 1, self.fonts.pages()),
                        ))
                        .child(
                            ui::button(
                                t,
                                "settings-font-next",
                                copy::pick(locale, "Next", "下一页"),
                                if last {
                                    ButtonKind::Disabled
                                } else {
                                    ButtonKind::Ghost
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.fonts.move_page(true);
                                cx.notify();
                            }))
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                on_view_a11y(cx, |this, cx| {
                                    this.fonts.move_page(true);
                                    cx.notify();
                                }),
                            ),
                        ),
                );
            }
        }
        section
            .child(
                div()
                    .pb(ui::SPACE_1)
                    .text_size(ui::TYPE_TITLE)
                    .child("DevSweep 字体预览 0123456789"),
            )
            .into_any_element()
    }

    fn about_settings(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        #[cfg(all(windows, test))]
        if self.session.support_fixture {
            return ui::any(ui::card(t).child(ui::muted(
                t,
                copy::pick(
                    locale,
                    "Isolated support fixture · external links disabled",
                    "隔离支持场景 · 外部链接已禁用",
                ),
            )));
        }
        ui::card(t)
            .gap(ui::SPACE_2)
            .child(ui::card_header(
                t,
                copy::pick(locale, "About DevSweep", "关于 DevSweep"),
            ))
            .child(ui::muted(
                t,
                format!(
                    "{} {}  |  {}",
                    copy::pick(locale, "GPUI build", "GPUI 构建版本"),
                    env!("CARGO_PKG_VERSION"),
                    env!("CARGO_PKG_LICENSE")
                ),
            ))
            .child(ui::muted(t, env!("CARGO_PKG_REPOSITORY")))
            .child(
                self.reveal_section(div().id("about-links"), cx)
                    .flex()
                    .flex_wrap()
                    .gap(ui::SPACE_1)
                    .child(
                        ui::icon_button(
                            t,
                            "about-repository",
                            "external",
                            copy::pick(locale, "Project repository", "项目仓库"),
                            ButtonKind::Secondary,
                        )
                        .on_click(
                            cx.listener(|_, _, _, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY"))),
                        )
                        .on_a11y_action(gpui::AccessibleAction::Click, |_, _, cx| {
                            cx.open_url(env!("CARGO_PKG_REPOSITORY"))
                        }),
                    )
                    .child(
                        ui::button(
                            t,
                            "about-issues",
                            copy::pick(locale, "Report an issue", "反馈问题"),
                            ButtonKind::Ghost,
                        )
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.open_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"))
                        }))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            |_, _, cx| {
                                cx.open_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"))
                            },
                        ),
                    )
                    .child(
                        ui::button(
                            t,
                            "about-copy-link",
                            copy::pick(locale, "Copy project link", "复制项目链接"),
                            ButtonKind::Ghost,
                        )
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                env!("CARGO_PKG_REPOSITORY").into(),
                            ))
                        }))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            |_, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    env!("CARGO_PKG_REPOSITORY").into(),
                                ))
                            },
                        ),
                    ),
            )
            .into_any_element()
    }

    fn copy_diagnostics(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.session.diagnostics_text() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.session.diagnostics_copied = true;
            cx.notify();
        }
    }

    pub(super) fn diagnostics_page(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let mut actions = vec![self.surface_back_button(t, cx)];
        let body = if let Some(report) = self.session.diagnostics_text() {
            let copy_label = if self.session.diagnostics_copied {
                copy::pick(locale, "Copied", "已复制")
            } else {
                copy::pick(locale, "Copy report", "复制报告")
            };
            actions.push(ui::any(
                ui::button(t, "doctor-copy", copy_label, ButtonKind::Primary)
                    .accessibility_id("doctor-copy")
                    .on_click(cx.listener(|this, _, _, cx| this.copy_diagnostics(cx)))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| this.copy_diagnostics(cx)),
                    ),
            ));
            let mut lines = report.lines();
            let mut rows = ui::card(t).gap(ui::SPACE_2).child(ui::card_header(
                t,
                lines.next().unwrap_or_default().to_owned(),
            ));
            for (index, line) in lines.enumerate() {
                let line = SharedString::from(line.to_owned());
                let row = div()
                    .id(gpui::ElementId::named_usize("doctor-check", index))
                    .accessibility_id(format!("doctor-check-{index}"))
                    .role(gpui::Role::ListItem)
                    .keyboard_focus(t)
                    .aria_label(line.clone())
                    .p(ui::SPACE_1)
                    .child(line);
                rows = rows
                    .child(ui::divider(t))
                    .child(self.reveal_section(row, cx));
            }
            ui::any(rows)
        } else {
            let message = if let Some(message) = self.session.diagnostics_failure() {
                actions.push(ui::any(
                    ui::button(
                        t,
                        "doctor-retry",
                        copy::pick(locale, "Retry diagnostics", "重新诊断"),
                        ButtonKind::Secondary,
                    )
                    .accessibility_id("doctor-retry")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.open_diagnostics();
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| {
                            this.session.open_diagnostics();
                            cx.notify();
                        }),
                    ),
                ));
                message
            } else {
                copy::pick(locale, "Reading local evidence…", "正在读取本地信息…")
            };
            ui::any(
                ui::muted(t, message)
                    .id("doctor-status")
                    .role(gpui::Role::Status)
                    .aria_label(message),
            )
        };
        let bar = self.page_title(t, surface_title(locale, Surface::Diagnostics), actions);
        scrollable_frame(bar, body, None, self.support.scroll(Surface::Diagnostics))
    }

    fn surface_back_button(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        ui::any(
            ui::icon_button(
                t,
                "surface-back",
                "chevron-left",
                copy::back_label(locale),
                ButtonKind::Ghost,
            )
            .accessibility_id("surface-back")
            .track_focus(&self.support.back)
            .on_click(cx.listener(|this, _, _, cx| {
                this.session.apply_key(crate::shell::NavKey::Escape);
                cx.notify();
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, |this, cx| {
                    this.session.apply_key(crate::shell::NavKey::Escape);
                    cx.notify();
                }),
            ),
        )
    }

    fn setting_row(
        &self,
        t: &Theme,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        control: impl IntoElement,
    ) -> gpui::AnyElement {
        div()
            .flex()
            .when(self.support.compact, |row| row.flex_col().items_start())
            .when(!self.support.compact, |row| {
                row.flex_row().items_center().flex_wrap()
            })
            .gap(ui::SPACE_2)
            .py(ui::SPACE_2)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when(self.support.compact, |label| label.w_full())
                    .when(!self.support.compact, |label| {
                        label.flex_1().min_w(rems(14.0))
                    })
                    .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
                    .child(ui::muted(t, detail)),
            )
            .child(control)
            .into_any_element()
    }

    fn choice(
        &self,
        t: &Theme,
        id: &'static str,
        label: impl Into<SharedString>,
        selected: bool,
        update: impl Fn(&mut Session) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let button = ui::segment(t, id, label, selected)
            .accessibility_id(id)
            .on_click(cx.listener(move |this, _, _, cx| {
                update(&mut this.session);
                cx.notify();
            }))
            .on_a11y_action(
                gpui::AccessibleAction::Click,
                on_view_a11y(cx, move |this, cx| {
                    update(&mut this.session);
                    cx.notify();
                }),
            );
        self.reveal_section(button, cx)
    }

    pub(super) fn settings_page(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.load_fonts(false, cx);
        let locale = self.session.locale();
        let theme = self.session.theme();
        let follows_system = theme == DesktopTheme::System;
        let dark =
            !follows_system && Theme::for_preferences(theme, self.material.system_dark, false).dark;
        let language = ui::segmented(t)
            .id("settings-language")
            .role(gpui::Role::TabList)
            .aria_label(copy::language_label(locale))
            .children(
                [
                    ("settings-language-en", "English", copy::Locale::En),
                    ("settings-language-zh", "简体中文", copy::Locale::ZhCn),
                ]
                .map(|(id, label, value)| {
                    self.choice(
                        t,
                        id,
                        label,
                        locale == value,
                        move |session| session.set_locale(value),
                        cx,
                    )
                }),
            );
        let appearance = ui::segmented(t)
            .id("settings-theme")
            .role(gpui::Role::TabList)
            .aria_label(copy::theme_label(locale))
            .children(
                [
                    (
                        "settings-theme-dark",
                        copy::pick(locale, "Dark", "深色"),
                        dark,
                        DesktopTheme::Dark,
                    ),
                    (
                        "settings-theme-light",
                        copy::pick(locale, "Light", "浅色"),
                        !dark && !follows_system,
                        DesktopTheme::Light,
                    ),
                    (
                        "settings-theme-system",
                        copy::pick(locale, "Follow system", "跟随系统"),
                        follows_system,
                        DesktopTheme::System,
                    ),
                ]
                .map(|(id, label, selected, value)| {
                    self.choice(
                        t,
                        id,
                        label,
                        selected,
                        move |session| session.set_theme(value),
                        cx,
                    )
                }),
            );
        let closing_label = copy::pick(locale, "When closing the main window", "关闭主窗口时");
        let closing = ui::segmented(t)
            .id("settings-close-behavior")
            .role(gpui::Role::TabList)
            .aria_label(closing_label)
            .children(
                [
                    (false, "close-exit", copy::pick(locale, "Exit", "退出")),
                    (
                        true,
                        "close-tray",
                        copy::pick(locale, "Stay in tray", "驻留托盘"),
                    ),
                ]
                .map(|(value, id, label)| {
                    self.choice(
                        t,
                        id,
                        label,
                        self.session.draft_close_to_tray() == value,
                        move |session| session.set_close_to_tray(value),
                        cx,
                    )
                }),
            );
        let scale = self.session.text_scale();
        let scales = ui::segmented(t)
            .id("settings-text-scale")
            .role(gpui::Role::TabList)
            .aria_label(copy::pick(locale, "Text size", "文字大小"))
            .children(
                [
                    ("settings-scale-100", 100),
                    ("settings-scale-110", 110),
                    ("settings-scale-125", 125),
                ]
                .map(|(id, value)| {
                    self.choice(
                        t,
                        id,
                        format!("{value}%"),
                        scale == value,
                        move |session| session.set_text_scale(value),
                        cx,
                    )
                }),
            );
        let motion = ui::segmented(t)
            .id("settings-motion")
            .role(gpui::Role::TabList)
            .aria_label(copy::pick(locale, "Motion", "动效"))
            .children(
                [
                    (
                        "settings-motion-system",
                        copy::pick(locale, "System", "跟随系统"),
                        DesktopMotion::System,
                    ),
                    (
                        "settings-motion-reduced",
                        copy::pick(locale, "Reduced", "减少"),
                        DesktopMotion::Reduced,
                    ),
                ]
                .map(|(id, label, value)| {
                    self.choice(
                        t,
                        id,
                        label,
                        self.session.motion() == value,
                        move |session| session.set_motion(value),
                        cx,
                    )
                }),
            );
        let roots = self.session.shell().scan_roots();
        let roots_list = if roots.is_empty() {
            ui::any(ui::muted(
                t,
                copy::pick(
                    locale,
                    "No project folders saved yet.",
                    "尚未保存项目文件夹。",
                ),
            ))
        } else {
            ui::any(div().flex().flex_col().gap(ui::SPACE_1).children(
                roots.iter().enumerate().map(|(index, root)| {
                    let root = SharedString::from(ui::display_path_text(root));
                    let row = div()
                        .id(gpui::ElementId::named_usize("settings-root", index))
                        .accessibility_id(format!("settings-root-{index}"))
                        .role(gpui::Role::ListItem)
                        .keyboard_focus(t)
                        .aria_label(root.clone())
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(ui::SPACE_1)
                        .px(ui::SPACE_2)
                        .py(ui::SPACE_1)
                        .rounded(ui::RADIUS_ITEM)
                        .bg(t.control_fill.color())
                        .child(ui::icon("folder", t.input))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(ui::TYPE_BODY)
                                .child(root),
                        );
                    self.reveal_section(row, cx)
                }),
            ))
        };
        let enabled = self.session.can_save();
        let failure = self.session.save_failure();
        let feedback = self.session.save_feedback();
        let save = ui::icon_button(
            t,
            "settings-save",
            "check",
            if failure.is_some() {
                copy::pick(locale, "Retry save", "重试保存")
            } else {
                copy::save_label(locale)
            },
            if enabled {
                ButtonKind::Primary
            } else {
                ButtonKind::Disabled
            },
        )
        .accessibility_id("settings-save")
        .when(enabled, |button| {
            button
                .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, |this, cx| this.save(cx)),
                )
        });
        let footer = ui::overlay(t)
            .p(ui::SPACE_2)
            .flex_row()
            .items_center()
            .gap(ui::SPACE_2)
            .child(
                ui::muted(t, feedback.clone())
                    .id("settings-save-status")
                    .accessibility_id("settings-save-status")
                    .role(gpui::Role::Status)
                    .aria_label(feedback)
                    .flex_1()
                    .min_w_0(),
            )
            .child(save)
            .into_any_element();
        let bar = self.page_title(
            t,
            copy::settings_title(locale),
            vec![
                self.surface_back_button(t, cx),
                ui::any(
                    ui::button(
                        t,
                        "settings-diagnostics",
                        copy::pick(locale, "Diagnostics", "环境诊断"),
                        ButtonKind::Secondary,
                    )
                    .accessibility_id("settings-diagnostics")
                    .track_focus(&self.support.diagnostics)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.open_diagnostics();
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| {
                            this.session.open_diagnostics();
                            cx.notify();
                        }),
                    ),
                ),
            ],
        );
        let about = self.about_settings(t, cx);
        let fonts = self.font_settings(t, cx);
        let body =
            div()
                .flex()
                .flex_col()
                .gap(ui::SPACE_4)
                .child(ui::muted(t, copy::settings_subtitle(locale)))
                .children(self.shared_banners(t))
                .when_some(failure, |d, error| {
                    d.child(ui::banner(t, Tone::Danger, format!("{} {error}", copy::pick(locale,
                    "Save failed. Completed changes were kept. Check storage and retry.",
                    "保存失败，已写入的更改会保留。请检查存储后重试。"))))
                })
                .child(
                    ui::card(t)
                        .child(ui::card_header(t, copy::pick(locale,"Appearance","外观")))
                        .child(self.setting_row(
                            t,
                            copy::theme_label(locale),
                            format!(
                                "{} · {}",
                                theme.as_str(),
                                copy::pick(
                                    locale,
                                    "Windows high contrast always wins",
                                    "Windows 高对比度始终优先"
                                )
                            ),
                            appearance,
                        )))
                .child(ui::card(t)
                        .child(ui::card_header(t,copy::pick(locale,"Text","文字")))
                        .child(self.setting_row(t,copy::language_label(locale),copy::language_option(locale),language))
                        .child(ui::divider(t))
                        .child(fonts)
                        .child(ui::divider(t))
                        .child(self.setting_row(
                            t,
                            copy::pick(locale, "Text size", "文字大小"),
                            copy::pick(
                                locale,
                                "Scales text and spacing together.",
                                "文字与间距一同缩放。",
                            ),
                            scales,
                        )))
                .child(ui::card(t)
                        .child(ui::card_header(t,copy::pick(locale,"Interaction","交互")))
                        .child(self.setting_row(
                            t,
                            copy::pick(locale, "Motion", "动效"),
                            copy::pick(
                                locale,
                                "Controls active progress motion such as scanning. Switches to static feedback when Reduced or when system animations are off. Static pages do not change.",
                                "控制扫描进度等活跃动效；选择减少动画或系统关闭动画时切换为静态反馈，静态页面保持不变。",
                            ),
                            motion,
                        )))
                .child(ui::card(t)
                        .child(ui::card_header(t,copy::pick(locale,"Background behavior","驻留")))
                        .child(self.setting_row(
                            t,
                            closing_label,
                            copy::pick(
                                locale,
                                "After saving, Stay in tray lets you reopen from the notification area when available.",
                                "保存驻留偏好后，托盘可用时可从通知区域重新打开。",
                            ),
                            closing,
                        )),
                )
                .child(
                    ui::card(t)
                        .gap(ui::SPACE_2)
                        .child(ui::card_header(t, copy::project_folders(locale)))
                        .child(roots_list)
                        .child(ui::muted(t, copy::separate_protection(locale))),
                )
                .child(about)
                .into_any_element();
        scrollable_frame(
            bar,
            body,
            Some(footer),
            self.support.scroll(Surface::Settings),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn simple_list_page(
        &self,
        t: &Theme,
        icon: &'static str,
        title: &'static str,
        subtitle: &'static str,
        empty: SharedString,
        row_icon: &'static str,
        extra: Option<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let surface = self.session.shell().surface();
        let rows = self.session.support_rows();
        let empty = if self.session.search_query().trim().is_empty() {
            empty
        } else {
            copy::pick(
                self.session.locale(),
                "No matches. Change or clear the search.",
                "无匹配结果，请修改或清空搜索。",
            )
            .into()
        };
        let list = if rows.is_empty() {
            ui::any(ui::empty_state(t, icon, title, empty))
        } else {
            ui::any(
                div()
                    .id("support-list")
                    .role(gpui::Role::List)
                    .flex()
                    .flex_col()
                    .children(rows.into_iter().enumerate().map(|(index, row)| {
                        let row = SharedString::from(row);
                        let entry = div()
                            .id(gpui::ElementId::named_usize("support-row", index))
                            .accessibility_id(format!("support-row-{index}"))
                            .role(gpui::Role::ListItem)
                            .keyboard_focus(t)
                            .aria_label(row.clone())
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(ui::SPACE_2)
                            .px(ui::SPACE_2)
                            .py(ui::SPACE_1)
                            .rounded(ui::RADIUS_ITEM)
                            .child(ui::icon(row_icon, t.muted))
                            .child(div().flex_1().min_w_0().text_size(ui::TYPE_BODY).child(row));
                        self.reveal_section(entry, cx)
                    })),
            )
        };
        let mut actions = vec![self.surface_back_button(t, cx)];
        if self.session.shell().surface() == Surface::History {
            let reading =
                self.session.shell().history_store() == crate::shell::HistoryStoreView::Loading;
            actions.push(ui::any(
                ui::button(
                    t,
                    "history-refresh",
                    copy::pick(self.session.locale(), "Refresh", "刷新"),
                    if reading {
                        ButtonKind::Disabled
                    } else {
                        ButtonKind::Secondary
                    },
                )
                .accessibility_id("history-refresh")
                .when(!reading, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        this.session.refresh_history_from_store();
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, |this, cx| {
                            this.session.refresh_history_from_store();
                            cx.notify();
                        }),
                    )
                }),
            ));
        }
        let bar = ui::any(
            div()
                .flex()
                .flex_col()
                .gap(ui::SPACE_2)
                .child(self.page_title(t, title, actions))
                .child(self.search.clone()),
        );
        let body = div()
            .flex()
            .flex_col()
            .gap(ui::SPACE_4)
            .child(ui::muted(t, subtitle))
            .children(self.shared_banners(t))
            .children(extra)
            .child(ui::card(t).child(list))
            .into_any_element();
        scrollable_frame(bar, body, None, self.support.scroll(surface))
    }

    pub(super) fn protection_feedback(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let message = self.session.protection_message()?;
        let retry = self.session.can_retry_protection();
        Some(ui::any(
            div()
                .flex()
                .flex_col()
                .gap(ui::SPACE_1)
                .child(
                    ui::banner(
                        t,
                        if self.session.protection_pending() {
                            Tone::Info
                        } else {
                            Tone::Warning
                        },
                        message.clone(),
                    )
                    .id("protection-status")
                    .accessibility_id("protection-status")
                    .role(gpui::Role::Status)
                    .aria_label(message),
                )
                .when(retry, |panel| {
                    panel.child(
                        ui::button(
                            t,
                            "retry-protection",
                            copy::pick(
                                self.session.locale(),
                                "Retry protection change",
                                "重试保护更改",
                            ),
                            ButtonKind::Secondary,
                        )
                        .accessibility_id("retry-protection")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.retry_protection();
                            cx.notify();
                        }))
                        .on_a11y_action(
                            gpui::AccessibleAction::Click,
                            on_view_a11y(cx, |this, cx| {
                                this.session.retry_protection();
                                cx.notify();
                            }),
                        ),
                    )
                }),
        ))
    }

    pub(super) fn protection_page(
        &mut self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let locale = self.session.locale();
        self.simple_list_page(
            t,
            "shield",
            copy::protection_title(locale),
            copy::protection_subtitle(locale),
            if self.session.notices().contains(&copy::StoreName::Protections) {
                copy::pick(locale, "Protection list unavailable. Check the saved file and reopen DevSweep.", "无法读取保护列表。请检查保存的文件后重新打开 DevSweep。")
            } else {
                copy::pick(locale, "No protected paths. Protect a row in Clean review to exclude it from selection.", "暂无受保护路径。在清理审阅中保护某一行，即可将其排除在选择之外。")
            }.into(),
            "lock",
            self.protection_feedback(t, cx),
            cx,
        )
    }

    pub(super) fn rules_page(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        self.simple_list_page(
            t,
            "rules",
            copy::rules_title(locale),
            copy::rules_subtitle(locale),
            copy::rules_empty(locale).into(),
            "code",
            None,
            cx,
        )
    }

    pub(super) fn history_page(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let empty = match self.session.shell().history_store() {
            crate::shell::HistoryStoreView::Unavailable => copy::history_unavailable(locale),
            _ => copy::history_empty(locale),
        };
        self.simple_list_page(
            t,
            "history",
            copy::history_title(locale),
            copy::history_subtitle(locale),
            empty.into(),
            "history",
            Some(ui::any(ui::banner(
                t,
                Tone::Info,
                copy::history_no_replay(locale),
            ))),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::NavKey;

    #[test]
    fn diagnostics_focus_moves_to_back_then_returns_to_each_launcher() {
        let mut session = Session::unbacked();
        let mut focus = SupportFocus::new();
        session.open_settings();
        assert_eq!(focus.update(&session, false), Some(Destination::Back));
        session.open_diagnostics();
        assert_eq!(focus.update(&session, false), Some(Destination::Back));
        assert_eq!(focus.update(&session, false), None);
        session.apply_key(NavKey::Escape);
        assert_eq!(
            focus.update(&session, false),
            Some(Destination::Diagnostics)
        );
        session.apply_key(NavKey::Escape);
        assert_eq!(focus.update(&session, false), Some(Destination::Settings));
    }

    #[test]
    fn font_chooser_focuses_search_only_on_open_and_restores_the_toggle() {
        let mut session = Session::unbacked();
        let mut focus = SupportFocus::new();
        session.open_settings();
        focus.update(&session, false);
        assert_eq!(focus.update(&session, true), Some(Destination::FontSearch));
        assert_eq!(focus.update(&session, true), None);
        assert_eq!(focus.update(&session, false), Some(Destination::Fonts));
        assert_eq!(focus.update(&session, false), None);
    }

    #[test]
    fn menu_navigation_follows_the_highlight_and_preserves_the_settings_opener() {
        let mut session = Session::unbacked();
        let mut focus = SupportFocus::new();
        session.open_settings();
        focus.update(&session, false);
        session.toggle_menu();
        assert_eq!(
            focus.update(&session, false),
            Some(Destination::MenuItem(0))
        );
        session.apply_key(NavKey::Escape);
        assert_eq!(focus.update(&session, false), Some(Destination::Menu));
        session.apply_key(NavKey::Escape);
        assert_eq!(focus.update(&session, false), Some(Destination::Settings));

        session.toggle_menu();
        focus.update(&session, false);
        session.apply_key(NavKey::Down);
        assert_eq!(
            focus.update(&session, false),
            Some(Destination::MenuItem(1))
        );
        session.apply_key(NavKey::Enter);
        assert_eq!(focus.update(&session, false), Some(Destination::Back));
        session.apply_key(NavKey::Escape);
        assert_eq!(focus.update(&session, false), Some(Destination::Menu));
    }
}
