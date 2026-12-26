//! One native window. The capsule order is Clean, Software, Optimize, Analyze, Status.
//!
//! Layout: a top bar (beaver menu, centered mode capsule, screen toggles), a
//! scrollable page built from the `ui` design system. Each page lives in a
//! `view/page_*.rs` submodule; the shell owns fallback keyboard focus.
//!
//! The in-window beaver control uses the packaged DevSweep master PNG. The
//! window and notification-area glyph use the offline-derived multi-size ICO
//! from `icon.rs`.
//! Render does not request an animation frame and never starts a scan.

use std::{borrow::Cow, path::PathBuf, time::Duration};

use gpui::{
    Action, App, AssetSource, Bounds, Context, ElementId, Entity, FocusHandle, Focusable,
    FontWeight, KeyBinding, PathPromptOptions, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowControlArea, WindowOptions, actions, div, img, prelude::*, px, rems, rgb, size,
};
#[cfg(not(windows))]
use gpui_platform::application;
#[cfg(windows)]
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};

use crate::{
    clean_ai::{AiCategory, AiSubviewPhase},
    clean_map::{self, MapBounds, MapInput, ReviewBand},
    clean_workbench::{CleanLandingPrompt, CleanPhase, CleanRow, CleanScope, CleanSort},
    copy,
    input::{self, InputStyle, TextInput},
    preferences::{DesktopFont, DesktopTheme},
    shell::{Activity, CleanOutcomeNotice, MENU, Mode, Session, Surface, WorkbenchNotice},
    ui::{self, ButtonKind, KeyboardFocus, Theme, Tone},
};

mod confirmation;
mod host_review;
#[cfg(all(windows, test))]
pub(crate) use host_review::receipt::{
    run_clean_receipt, run_host_receipt, run_software_batch_receipt, run_update_receipt,
};
mod page_analyze;
mod page_clean;
mod page_optimize;
mod page_status;
mod page_support;
mod page_workbench;
mod paging;
#[cfg(windows)]
mod tray_panel;

const ICON_NAME: &str = "devsweep-titlebar.png";
const COPY_NAME: &str = "copy.txt";
const EARTH_NAME: &str = "earth-still.png";
// Offline 128px Lanczos reduction of the 1254px master, including alpha.
const ICON_BYTES: &[u8] = include_bytes!("../assets/devsweep-titlebar.png");
const COPY_BYTES: &[u8] = include_bytes!("../assets/copy.txt");
// Natural Earth still (SHA-256
// 1826f0bd821a838717f4cd8756d3fa50c85ada38395f8a8bfaa638e0620cfe18, public
// domain; provenance in desktop-gpui/THIRD_PARTY_NOTICES.txt).
const EARTH_BYTES: &[u8] = include_bytes!("../assets/earth-still.png");
const WINDOW_TITLE: &str = "DevSweep";

fn system_high_contrast() -> bool {
    #[cfg(windows)]
    {
        windows_high_contrast_on()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn windows_high_contrast_on() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SPI_GETHIGHCONTRAST only. Do not call SPI_SETHIGHCONTRAST or pass update flags.
    let queried = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    queried.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// Conservative static fallback: failed or unsupported OS queries disable
/// active scan animations instead of risking unwanted motion.
fn client_area_animation_from_query(queried: Option<bool>) -> bool {
    queried.unwrap_or(false)
}

fn system_client_area_animation() -> bool {
    #[cfg(windows)]
    {
        windows_client_area_animation_on()
    }
    #[cfg(not(windows))]
    {
        client_area_animation_from_query(None)
    }
}

#[cfg(windows)]
fn windows_client_area_animation_on() -> bool {
    let mut enabled: i32 = 0;
    // SPI_GETCLIENTAREAANIMATION only. Do not mutate system settings or pass update flags.
    let queried = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    client_area_animation_from_query(queried.ok().map(|()| enabled != 0))
}

/// System preferences that pick the colour group and the paper opacity. The
/// window itself is always opaque: the application paints the field, and no
/// system backdrop is requested (`desktop-gpui/DESIGN.md`, "Window").
#[derive(Default)]
struct WindowMaterial {
    high_contrast: bool,
    /// Windows app mode as reported by the window; resolves the `system` theme.
    system_dark: bool,
    /// Windows "Transparency effects" is off: paper is painted opaque.
    reduce_transparency: bool,
    /// Windows `SPI_GETCLIENTAREAANIMATION`; defaults to `false` (conservative fallback).
    client_area_animation: bool,
}

impl WindowMaterial {
    fn read_preferences(&mut self) {
        self.high_contrast = system_high_contrast();
        self.client_area_animation = system_client_area_animation();
        #[cfg(windows)]
        {
            // A failed query keeps the translucent paper: the field under it
            // is the application's own opaque paint, so nothing can show
            // through from outside the window.
            self.reduce_transparency = windows::UI::ViewManagement::UISettings::new()
                .and_then(|settings| settings.AdvancedEffectsEnabled())
                .is_ok_and(|enabled| !enabled);
        }
        self.apply_preview_override();
    }

    /// Debug builds only: `DEVSWEEP_PREVIEW_MATERIAL=solid` or
    /// `high-contrast` forces that state, so a review host can look at it
    /// without changing a Windows setting. Release builds never read it.
    #[cfg(debug_assertions)]
    fn apply_preview_override(&mut self) {
        match std::env::var("DEVSWEEP_PREVIEW_MATERIAL").as_deref() {
            Ok("solid") => self.reduce_transparency = true,
            Ok("high-contrast") => self.high_contrast = true,
            _ => {}
        }
    }

    #[cfg(not(debug_assertions))]
    fn apply_preview_override(&mut self) {}

    /// The tokens for a saved theme under these system preferences. High
    /// contrast wins over the saved theme; reduced transparency keeps the
    /// colour group and makes its paper opaque.
    fn theme(&self, saved: DesktopTheme) -> Theme {
        let theme = Theme::for_preferences(saved, self.system_dark, self.high_contrast);
        if self.reduce_transparency {
            theme.with_solid_paper()
        } else {
            theme
        }
    }
}

actions!(
    shell_view,
    [
        ModePrev,
        ModeNext,
        MenuUp,
        MenuDown,
        RowDown,
        RowUp,
        RowFirst,
        RowLast,
        Back,
        Activate,
        MenuToggle,
        RequestProjectRows,
        ToggleRow,
        CleanPageUp,
        CleanPageDown,
        CycleCleanSort,
        OpenAiReview,
        ToggleCleanScreen,
        RevealCleanFocus,
        AnalyzeContextMenu,
        AnalyzeMenuNext,
        AnalyzeMenuPrevious,
        AnalyzeMenuClose,
        AnalyzeMenuChoose,
        FocusNextControl,
        FocusPrevControl,
        FocusNextScope,
        FocusPrevScope
    ]
);

pub struct PackagedAssets;

impl AssetSource for PackagedAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match path {
            ICON_NAME => Ok(Some(Cow::Borrowed(ICON_BYTES))),
            COPY_NAME => Ok(Some(Cow::Borrowed(COPY_BYTES))),
            EARTH_NAME => Ok(Some(Cow::Borrowed(EARTH_BYTES))),
            other => Ok(ui::icon_bytes(other).map(Cow::Borrowed)),
        }
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut names = vec![
            SharedString::from(ICON_NAME),
            SharedString::from(COPY_NAME),
            SharedString::from(EARTH_NAME),
        ];
        names.extend(
            ui::ICONS
                .iter()
                .map(|name| SharedString::from(format!("icons/{name}.svg"))),
        );
        Ok(names)
    }
}

pub struct ShellView {
    focus_handle: FocusHandle,
    scope_focus: [FocusHandle; page_clean::SCOPES.len()],
    material: WindowMaterial,
    /// The bundled default face registered at startup.
    bundled_font: bool,
    session: Session,
    save_error: Option<String>,
    search: Entity<TextInput>,
    font_search: Entity<TextInput>,
    fonts: crate::fonts::FontCatalogue,
    analyze_menu: Option<page_analyze::NodeMenu>,
    analyze_expiry: Option<(std::time::Instant, gpui::Task<()>)>,
    paging: paging::Paging,
    support: page_support::Support,
    was_clean_scanning: bool,
}

/// Route a resolved mode action to the session.
///
/// The shell root owns the `ModePrev`/`ModeNext` listeners, and it sits on the
/// search field's action dispatch path, so its `alt-left`/`alt-right` chord
/// arrives here through the same bubbling path `down`/`up` already use. Keeping
/// the decision on the action (not the keystroke) is what lets a test drive a
/// resolved keystroke through the real handler.
fn route_mode_action(action: &dyn Action, session: &mut Session) -> bool {
    if action.partial_eq(&ModePrev) {
        session.apply_key(crate::shell::NavKey::Left);
    } else if action.partial_eq(&ModeNext) {
        session.apply_key(crate::shell::NavKey::Right);
    } else {
        return false;
    }
    true
}

/// UIA actions arrive as `FnMut(Option<&ActionData>, ...)`, which does not
/// match [`Context::listener`]. The handler runs on the view after the
/// platform has queued the action.
pub(crate) fn on_view_a11y(
    cx: &mut Context<ShellView>,
    run: impl Fn(&mut ShellView, &mut Context<ShellView>) + 'static,
) -> impl FnMut(Option<&gpui::accesskit::ActionData>, &mut Window, &mut App) + 'static {
    let view = cx.entity().downgrade();
    move |_data, _window, app| {
        let _ = view.update(app, |this, cx| run(this, cx));
    }
}

fn next_titlebar_theme(current: DesktopTheme, system_dark: bool) -> DesktopTheme {
    if Theme::for_preferences(current, system_dark, false).dark {
        DesktopTheme::Light
    } else {
        DesktopTheme::Dark
    }
}

#[cfg(test)]
fn toggle_titlebar_theme(session: &mut Session, system_dark: bool) {
    session.set_theme(next_titlebar_theme(session.theme(), system_dark));
}

fn titlebar_theme_light(session: &mut Session) {
    session.set_theme(DesktopTheme::Light);
}

fn titlebar_theme_dark(session: &mut Session) {
    session.set_theme(DesktopTheme::Dark);
}

impl ShellView {
    fn prev(&mut self, action: &ModePrev, _: &mut Window, cx: &mut Context<Self>) {
        route_mode_action(action, &mut self.session);
        cx.notify();
    }

    fn next(&mut self, action: &ModeNext, _: &mut Window, cx: &mut Context<Self>) {
        route_mode_action(action, &mut self.session);
        cx.notify();
    }

    fn up(&mut self, _: &MenuUp, _: &mut Window, cx: &mut Context<Self>) {
        self.session.apply_key(crate::shell::NavKey::Up);
        cx.notify();
    }

    fn down(&mut self, _: &MenuDown, _: &mut Window, cx: &mut Context<Self>) {
        self.session.apply_key(crate::shell::NavKey::Down);
        cx.notify();
    }

    fn row_down(&mut self, _: &RowDown, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(crate::shell::NavKey::RowDown, cx);
    }

    fn row_up(&mut self, _: &RowUp, _: &mut Window, cx: &mut Context<Self>) {
        self.move_cursor(crate::shell::NavKey::RowUp, cx);
    }

    /// Space toggles the focused Clean row only while review is active.
    ///
    /// Propagate when an input or clickable control owns focus. The shell's
    /// review shortcut must not swallow typed spaces or keyboard clicks.
    fn toggle_row(&mut self, _: &ToggleRow, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.focus_handle(cx).is_focused(window) || self.control_focused(window, cx) {
            cx.propagate();
            return;
        }
        if !self.clean_review_active() {
            cx.propagate();
            return;
        }
        self.session.clean_toggle_focused_row();
        cx.notify();
    }

    /// True when keyboard focus sits on a clickable control rather than the
    /// search field or the shell root. Enter and Space then belong
    /// to that control's keyboard click, not to the shell's chords.
    fn control_focused(&self, window: &Window, cx: &App) -> bool {
        window.focused(cx).is_some()
            && !self.search.focus_handle(cx).is_focused(window)
            && !self.font_search.focus_handle(cx).is_focused(window)
            && !self.focus_handle.is_focused(window)
    }

    /// Tab walks the visible controls in paint order: top bar, then page.
    fn focus_next_control(
        &mut self,
        _: &FocusNextControl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus_next(cx);
        window.dispatch_action(Box::new(RevealCleanFocus), cx);
    }

    fn focus_prev_control(
        &mut self,
        _: &FocusPrevControl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus_prev(cx);
        window.dispatch_action(Box::new(RevealCleanFocus), cx);
    }

    fn cycle_clean_sort(&mut self, _: &CycleCleanSort, _: &mut Window, cx: &mut Context<Self>) {
        match self.session.shell().mode() {
            Mode::Software => {
                self.session.software_cycle_sort();
                self.paging.request_focus = true;
            }
            Mode::Status => self.session.status_cycle_sort(),
            Mode::Clean => self.clean_sort(cx),
            _ => return,
        }
        cx.notify();
    }

    /// Clean mode on the mode surface, with a Found report or the AI review.
    fn clean_review_active(&self) -> bool {
        clean_review_is_active(&self.session)
    }

    fn clean_page_up(&mut self, _: &CleanPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.turn_page(false, cx);
    }

    fn clean_page_down(&mut self, _: &CleanPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.turn_page(true, cx);
    }

    fn back(&mut self, _: &Back, host: &mut Window, cx: &mut Context<Self>) {
        if self.analyze_menu.is_some() {
            self.close_analyze_menu(host, cx);
            return;
        }
        if !self.session.shell().menu_open() && self.session.shell().surface() == Surface::Mode {
            self.paging.request_focus = match self.session.shell().mode() {
                Mode::Optimize => {
                    self.session.batch().showing_review() && !self.session.batch().running()
                }
                Mode::Software | Mode::Status => {
                    self.session.host_review().phase != crate::host_review::Phase::Idle
                }
                _ => false,
            };
        }
        if self.fonts.open
            && self.session.shell().surface() == Surface::Settings
            && !self.session.shell().menu_open()
        {
            self.fonts.open = false;
        } else {
            self.session.apply_key(crate::shell::NavKey::Escape);
        }
        cx.notify();
    }

    fn activate(&mut self, _: &Activate, window: &mut Window, cx: &mut Context<Self>) {
        // Enter in the font filter must never activate a domain row or Save.
        if self.font_search.focus_handle(cx).is_focused(window) {
            return;
        }
        // A focused button, tab, card or row clicks itself on Enter.
        if self.control_focused(window, cx) {
            cx.propagate();
            return;
        }
        let before_operation = self.session.shell().operation_id();
        self.session.apply_key(crate::shell::NavKey::Enter);
        let started_worker = self.session.clean_workbench().validating().is_some()
            || (self.session.shell().operation_id() != before_operation
                && self.session.shell().activity() == Activity::Busy);
        self.after_clean_action(started_worker, cx);
    }

    fn menu_toggle(&mut self, _: &MenuToggle, _: &mut Window, cx: &mut Context<Self>) {
        self.session.toggle_menu();
        cx.notify();
    }

    fn toggle_clean_screen(
        &mut self,
        _: &ToggleCleanScreen,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.screen_covered() {
            self.session.apply_key(crate::shell::NavKey::Escape);
        } else {
            self.session.begin_clean_screen();
        }
        cx.notify();
    }

    fn open_ai_review(&mut self, _: &OpenAiReview, _: &mut Window, cx: &mut Context<Self>) {
        if self.session.shell().menu_open()
            || self.session.shell().surface() != Surface::Mode
            || self.session.shell().mode() != Mode::Clean
        {
            return;
        }
        self.session.clean_ai_open();
        cx.notify();
    }

    fn request_project_rows(
        &mut self,
        _: &RequestProjectRows,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = self.session.request_project_rows();
        self.after_clean_action(started, cx);
    }

    fn clean_start_scope(&mut self, cx: &mut Context<Self>) {
        let started = self.session.clean_start_selected_scope();
        self.after_clean_action(started, cx);
    }

    fn clean_scope(&mut self, scope: CleanScope, cx: &mut Context<Self>) {
        let previous = self.session.clean_workbench().selected_scope();
        self.session.clean_choose_scope(scope);
        if self.session.clean_workbench().selected_scope() != previous {
            self.paging.page.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        }
    }

    fn clean_confirm_global(&mut self, cx: &mut Context<Self>) {
        let started = self.session.clean_confirm_global_scan();
        self.after_clean_action(started, cx);
    }

    fn clean_cancel(&mut self, cx: &mut Context<Self>) {
        self.session.clean_request_cancel();
        cx.notify();
    }

    fn clean_pick_root(&mut self, current: Option<SharedString>, cx: &mut Context<Self>) {
        if self.session.isolated_clean_scene() {
            return;
        }
        let scope = self.session.clean_workbench().selected_scope();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(root) = picked else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let shell = this.session.shell();
                let workbench = this.session.clean_workbench();
                if shell.mode() != Mode::Clean
                    || shell.surface() != Surface::Mode
                    || this.session.clean_ai().open()
                    || workbench.phase() != CleanPhase::Landing
                    || workbench.selected_scope() != scope
                {
                    return;
                }
                if let Some(current) = current {
                    this.session.clean_edit_scan_root(&current, Some(root));
                } else {
                    this.session.clean_pick_scan_root(root);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clean_pick_suggestion(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.session.clean_pick_scan_root(root);
        cx.notify();
    }

    fn analyze_pick_root(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(root) = picked else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let _ = this.session.analyze_open_isolated_root(root);
                cx.notify();
            });
        })
        .detach();
    }

    fn clean_retry(&mut self, cx: &mut Context<Self>) {
        let started = self.session.clean_rescan();
        self.after_clean_action(started, cx);
    }

    fn clean_preview(&mut self, cx: &mut Context<Self>) {
        let started = self.session.clean_preview_selection();
        self.after_clean_action(started, cx);
    }

    fn clean_sort(&mut self, cx: &mut Context<Self>) {
        if self.session.clean_cycle_sort() {
            self.paging.request_focus = true;
            cx.notify();
        }
    }

    fn clean_select_recommended(&mut self, cx: &mut Context<Self>) {
        self.session.clean_select_recommended();
        cx.notify();
    }

    fn clean_clear_selection(&mut self, cx: &mut Context<Self>) {
        self.session.clean_clear_selected();
        cx.notify();
    }

    fn clean_ai_open(&mut self, cx: &mut Context<Self>) {
        self.session.clean_ai_open();
        cx.notify();
    }

    fn clean_ai_close(&mut self, cx: &mut Context<Self>) {
        self.session.clean_ai_close();
        cx.notify();
    }

    fn clean_ai_provider(&mut self, cx: &mut Context<Self>) {
        self.session.clean_ai_cycle_provider();
        cx.notify();
    }

    fn clean_ai_category(&mut self, category: AiCategory, cx: &mut Context<Self>) {
        self.session.clean_ai_set_category(category);
        cx.notify();
    }

    fn clean_ai_scan(&mut self, cx: &mut Context<Self>) {
        let started = self.session.clean_ai_scan();
        self.after_clean_action(started, cx);
    }

    fn clean_ai_preview(&mut self, cx: &mut Context<Self>) {
        let started = self.session.clean_ai_preview();
        self.after_clean_action(started, cx);
    }

    fn clean_ai_bulk(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.session.clean_ai_select_matches(checked);
        cx.notify();
    }

    fn clean_ai_refresh_recovery(&mut self, cx: &mut Context<Self>) {
        let started = self.session.clean_ai_refresh_recovery();
        self.after_clean_action(started, cx);
    }

    fn clean_ai_restore(&mut self, bundle_id: String, cx: &mut Context<Self>) {
        let started = self.session.clean_ai_restore_plan(bundle_id);
        self.after_clean_action(started, cx);
    }

    /// Starts work or a prompt change and, when a worker started, drains its
    /// mailbox until the shell reports idle again.
    fn after_clean_action(&mut self, started: bool, cx: &mut Context<Self>) {
        if started {
            self.start_clean_poll(cx);
        } else {
            cx.notify();
        }
    }

    fn start_clean_poll(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.start_worker_poll(cx);
    }

    fn start_worker_poll(&mut self, cx: &mut Context<Self>) {
        if !self.session.begin_worker_poll() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let mut last_progress = (None, None);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let pending = this
                    .update(cx, |this, cx| {
                        let poll = this.session.drain_mail();
                        let progress = (
                            this.session.batch().current(),
                            this.session.host_review().msi_wait.elapsed(),
                        );
                        if poll.applied > 0 || progress != last_progress {
                            last_progress = progress;
                            cx.notify();
                        }
                        this.session.workers_pending()
                    })
                    .unwrap_or(false);
                if !pending {
                    break;
                }
            }
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.save_error = match self.session.save_settings() {
            Ok(_) => None,
            Err(error) => Some(error.to_string()),
        };
        cx.notify();
    }
}

/// True when Tab and Space should operate on the Clean review.
///
/// A Found report counts only while the AI subview is closed, because opening
/// that subview replaces the search field. An open subview counts only in its
/// Review phase. Other phases leave the review shortcut inactive.
pub(crate) fn clean_review_is_active(session: &Session) -> bool {
    if session.shell().surface() != Surface::Mode || session.shell().mode() != Mode::Clean {
        return false;
    }
    if session.clean_ai().open() {
        return session.clean_ai().phase() == AiSubviewPhase::Review;
    }
    session.clean_workbench().phase() == CleanPhase::Found && session.clean_workbench().reviewing()
}

impl Focusable for ShellView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ShellView {
    fn display_family(&self) -> SharedString {
        match self.session.font() {
            DesktopFont::Installed { family } if !self.fonts.missing(self.session.font()) => {
                SharedString::from(family.clone())
            }
            _ if self.bundled_font => SharedString::from(ui::FONT_FAMILY),
            _ => gpui::TextStyle::default().font_family,
        }
    }
}

impl Render for ShellView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GPUI caches the window appearance and refreshes it on the system
        // notification, so this is not a per-frame Windows query.
        self.material.system_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        let t = self.material.theme(self.session.theme());
        // Spacing and type are rem based, so the stored text scale scales the
        // whole layout, not only the root font.
        window.set_rem_size(px(16.0 * f32::from(self.session.text_scale()) / 100.0));
        let compact = window.viewport_size().width < window.rem_size() * 69.0;
        self.update_support_focus(window, cx);
        self.sync_inputs(&t, cx);
        #[cfg(all(windows, test))]
        if let Some(release) = self.session.activation_release.clone() {
            self.dispatch_jobs(cx);
            return host_review::receipt::activation_controls(
                self,
                &t,
                release,
                window.is_maximized(),
                cx,
            );
        }
        // The beaver PNG and the Earth still are single frames. Do not request
        // a decorative animation frame.
        let _ = self.session.shell().decorative_deadline();
        let locale = self.session.locale();
        let (menu_open, selected, surface, menu_index) = {
            let shell = self.session.shell();
            (
                shell.menu_open(),
                shell.mode(),
                shell.surface(),
                shell.menu_index(),
            )
        };
        if selected == Mode::Analyze {
            self.session.prepare_analyze_landing();
        }
        self.session.software_prepare_icons();
        self.dispatch_jobs(cx);
        self.sync_analyze_expiry(cx);
        // Status samples while its page is on screen and stops when it is not.
        let status_main = selected == Mode::Status && surface == Surface::Mode;
        #[cfg(windows)]
        let status_main = status_main && crate::tray::main_visible(window);
        self.session.status_set_main_visible(status_main);
        #[cfg(windows)]
        if let Some(tray) = cx.try_global::<tray_panel::Runtime>() {
            tray.tray.set_locale(locale);
        }
        if let Some(generation) = self.session.take_status_poll_request() {
            self.start_status_poll(generation, cx);
        }
        let review_surface = self.clean_review_active();
        let key_context = if self.analyze_menu.is_some() {
            "ShellRoot AnalyzeMenu"
        } else if menu_open {
            "ShellMenu"
        } else if review_surface {
            "ShellRoot CleanReview"
        } else {
            "ShellRoot"
        };
        let shell_access = accessible_control(locale, AccessibleSlot::Shell);
        let maximized = window.is_maximized();
        let top_bar = self.top_bar(
            &t, locale, selected, surface, menu_open, maximized, window, cx,
        );
        self.prepare_paging(window, cx);
        let page = self.page(&t, window, cx);
        let font_family = self.display_family();
        // Clean lays several papers straight onto the field. The other pages
        // have not been reworked yet and keep one paper around the page.
        let on_field = selected == Mode::Clean && surface == Surface::Mode;
        let panel = if on_field {
            div().flex().flex_col()
        } else {
            ui::paper(&t).p(if compact { ui::SPACE_3 } else { ui::SPACE_4 })
        };

        div()
            .id("shell-root")
            .role(gpui::Role::Application)
            .accessibility_id(shell_access.id)
            .aria_label(shell_access.label)
            .track_focus(&self.focus_handle)
            .key_context(key_context)
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::row_down))
            .on_action(cx.listener(Self::row_up))
            .on_action(cx.listener(|this, _: &RowFirst, _, cx| {
                this.move_cursor(crate::shell::NavKey::RowFirst, cx)
            }))
            .on_action(cx.listener(|this, _: &RowLast, _, cx| {
                this.move_cursor(crate::shell::NavKey::RowLast, cx)
            }))
            .on_action(cx.listener(Self::toggle_row))
            .on_action(cx.listener(Self::cycle_clean_sort))
            .on_action(cx.listener(Self::clean_page_up))
            .on_action(cx.listener(Self::clean_page_down))
            .on_action(cx.listener(|this, _: &AnalyzeMenuClose, host, cx| {
                cx.stop_propagation();
                this.close_analyze_menu(host, cx);
            }))
            .on_action(cx.listener(|this, _: &AnalyzeMenuNext, host, cx| {
                cx.stop_propagation();
                this.step_analyze_menu(false, host, cx);
            }))
            .on_action(cx.listener(|this, _: &AnalyzeMenuPrevious, host, cx| {
                cx.stop_propagation();
                this.step_analyze_menu(true, host, cx);
            }))
            .on_action(cx.listener(|this, _: &AnalyzeMenuChoose, host, cx| {
                cx.stop_propagation();
                if let Some(index) = this
                    .analyze_menu
                    .as_ref()
                    .and_then(|m| m.items.iter().position(|item| item.is_focused(host)))
                {
                    this.choose_analyze_menu(index, host, cx);
                }
            }))
            .on_action(cx.listener(Self::back))
            .on_action(cx.listener(Self::activate))
            .on_action(cx.listener(Self::menu_toggle))
            .on_action(cx.listener(Self::open_ai_review))
            .on_action(cx.listener(Self::toggle_clean_screen))
            .on_action(cx.listener(Self::request_project_rows))
            .on_action(cx.listener(Self::focus_next_control))
            .on_action(cx.listener(Self::focus_prev_control))
            // A click on a non-focusable surface must not strand the keyboard:
            // with nothing focused, return to the shell. A focused input or
            // control keeps its focus and owns its editing/activation keys.
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if window.focused(cx).is_none() {
                        window.focus(&this.focus_handle, cx);
                    }
                }),
            )
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(rgb(t.ink))
            .font_family(font_family)
            .text_size(ui::TYPE_BODY)
            // L1: the opaque field is the window's first child. Everything
            // else paints over it.
            .child(ui::field(&t))
            .child(top_bar)
            .children(self.close_notice(&t))
            .when_some(self.session.worker_wait_message(), |root, message| {
                root.child(
                    ui::notice(&t, Tone::Warning, message)
                        .id("worker-wait")
                        .role(gpui::Role::Status)
                        .aria_label(message),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    // The field stays visible at the window edge.
                    .px(if compact { ui::SPACE_3 } else { ui::SPACE_4 })
                    .pb(if compact { ui::SPACE_3 } else { ui::SPACE_4 })
                    .child(
                        // Pages scroll inside the panel through `sheet_frame`.
                        panel
                            .id("mode-panel")
                            .role(gpui::Role::TabPanel)
                            .aria_label(panel_title(&self.session))
                            .w_full()
                            .max_w(rems(76.0))
                            .flex_1()
                            .min_h_0()
                            .child(page),
                    ),
            )
            .when(menu_open, |root| {
                root.child(self.brand_menu(&t, locale, menu_index, cx))
            })
            .when(self.session.screen_covered(), |root| {
                root.child(
                    div()
                        .id("clean-screen-cover")
                        .role(gpui::Role::Status)
                        .aria_label(copy::clean_screen_active(locale))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(rgb(ui::SCREEN_COVER))
                        .flex()
                        .items_end()
                        .justify_center()
                        .pb(ui::SPACE_5)
                        .child(
                            div()
                                .text_size(ui::TYPE_META)
                                .text_color(rgb(if t.high_contrast {
                                    t.ink
                                } else {
                                    ui::SCREEN_COVER_TEXT
                                }))
                                .child(copy::clean_screen_active(locale)),
                        ),
                )
            })
    }
}

impl ShellView {
    /// Runs queued observation and explicitly confirmed host jobs on workers.
    /// Session generations reject superseded UI deliveries.
    fn dispatch_jobs(&mut self, cx: &mut Context<Self>) {
        if self.session.take_awake_poll_request() {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let current = this
                        .update(cx, |this, cx| {
                            if !this.session.awake_poll_current() {
                                return false;
                            }
                            if this.session.queue_awake_poll() {
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !current {
                        break;
                    }
                }
            })
            .detach();
        }
        self.session.dispatch_queued();
        self.start_worker_poll(cx);
    }

    /// Keeps search on the app scale, locale, and design tokens.
    fn sync_inputs(&self, t: &Theme, cx: &mut Context<Self>) {
        let locale = self.session.locale();
        let base = InputStyle::from_theme(t);
        self.search.update(cx, |search, cx| {
            // Presentation updates notify observers too. Restore the active
            // model first so another mode's query cannot be published here.
            search.restore_content(self.session.search_query());
            search.set_style(base, cx);
            let placeholder = if self.session.shell().surface().support_index().is_some() {
                copy::pick(locale, "Search this list", "搜索当前列表")
            } else if self.session.shell().mode() == Mode::Status {
                copy::pick(locale, "Process name or PID", "进程名或 PID")
            } else if self.session.shell().mode() == Mode::Software {
                match self.session.software_review().segment() {
                    Some(crate::workbench::SoftwareSegment::Updates) => {
                        copy::pick(locale, "Search updates", "搜索更新")
                    }
                    Some(crate::workbench::SoftwareSegment::Startup) => {
                        copy::pick(locale, "Search startup entries", "搜索启动项")
                    }
                    _ => copy::pick(locale, "Search installed apps", "搜索已安装应用"),
                }
            } else {
                copy::clean_search_placeholder(locale)
            };
            search.set_placeholder(placeholder, cx);
            search.set_accessible_label(placeholder, cx);
        });
        self.font_search.update(cx, |search, cx| {
            search.set_style(base, cx);
            search.set_placeholder(
                copy::pick(locale, "Search installed fonts", "搜索已安装字体"),
                cx,
            );
            search.set_accessible_label(
                copy::pick(locale, "Search installed fonts", "搜索已安装字体"),
                cx,
            );
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn top_bar(
        &self,
        t: &Theme,
        locale: copy::Locale,
        selected: Mode,
        surface: Surface,
        menu_open: bool,
        maximized: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let tooltip_theme = *t;
        let busy =
            self.session.shell().activity() == Activity::Busy || self.session.background_busy();
        // Budget the caption in logical pixels, the label/drag group and
        // utility controls in rem. Never trade mode names for extra space.
        let mut available = window.viewport_size().width;
        if CUSTOM_CAPTION {
            available -= ui::CAPTION_WIDTH * 3.0;
        }
        if busy {
            available -= window.rem_size() * 7.0;
        }
        let stacked = available < window.rem_size() * 64.0;
        let icons = window.viewport_size().width >= window.rem_size() * 44.0;
        let tabs = Mode::ORDER
            .into_iter()
            .map(|mode| {
                let access = accessible_control(locale, AccessibleSlot::Mode(mode));
                let active = mode == selected && surface == Surface::Mode;
                ui::segment_surface(t, mode.element_id(), active)
                    .role(gpui::Role::Tab)
                    .accessibility_id(access.id)
                    .aria_label(access.label)
                    .aria_selected(active)
                    // A directly focusable tab must not be its own active descendant.
                    .keyboard_focus(t)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.show_mode(mode);
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.session.show_mode(mode);
                            cx.notify();
                        }),
                    )
                    .when(icons, |tab| {
                        tab.child(ui::icon(
                            mode_icon(mode),
                            if active { t.input } else { t.ink },
                        ))
                    })
                    .child(access.label)
                    .tooltip(move |_, cx| {
                        cx.new(|_| TooltipText(access.label.into(), tooltip_theme))
                            .into()
                    })
            })
            .collect::<Vec<_>>();
        let mut titlebar_button = |id: &'static str,
                                   icon: &'static str,
                                   label: &'static str,
                                   run: fn(&mut Session)| {
            // An icon-only button on the field: no outline. The icon is the
            // identifying mark and is `ink`.
            let hover_bg = t.control_fill.color();
            div()
                .id(id)
                .occlude()
                .role(gpui::Role::Button)
                .accessibility_id(id)
                .aria_label(label)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .size(ui::CONTROL_HEIGHT)
                .rounded_full()
                .border_1()
                .border_color(ui::NO_EDGE)
                .when(t.high_contrast, |b| b.border_color(rgb(t.ink)))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .active(move |s| s.bg(t.control_fill.plus(t.control_fill)))
                .keyboard_focus(t)
                .tooltip(move |_, cx| cx.new(|_| TooltipText(label.into(), tooltip_theme)).into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    run(&mut this.session);
                    cx.notify();
                }))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, move |this, cx| {
                        run(&mut this.session);
                        cx.notify();
                    }),
                )
                .child(ui::icon(icon, t.ink).size(rems(1.0)))
        };
        // The direction is resolved against the palette on screen, so the
        // button also leaves `system` for the opposite of the current mode.
        let (theme_icon, theme_label, theme_run): (_, _, fn(&mut Session)) =
            if next_titlebar_theme(self.session.theme(), self.material.system_dark)
                == DesktopTheme::Light
            {
                (
                    "sun",
                    copy::pick(locale, "Switch to light theme", "切换到浅色主题"),
                    titlebar_theme_light,
                )
            } else {
                (
                    "moon",
                    copy::pick(locale, "Switch to dark theme", "切换到深色主题"),
                    titlebar_theme_dark,
                )
            };
        let theme_button = titlebar_button("titlebar-theme", theme_icon, theme_label, theme_run);
        let settings_button = titlebar_button(
            "titlebar-settings",
            "settings",
            copy::settings_title(locale),
            Session::open_settings,
        )
        .track_focus(&self.support.settings);
        let tabs = ui::segmented(t)
            .id("mode-tabs")
            .occlude()
            .role(gpui::Role::TabList)
            .aria_label(copy::modes_label(locale))
            .children(tabs);
        let (inline_tabs, lower_tabs) = if stacked {
            (None, Some(tabs))
        } else {
            (Some(tabs), None)
        };
        let bar = div()
            .id("top-bar")
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .min_h(rems(3.75))
            .pl(ui::SPACE_3)
            .when(!CUSTOM_CAPTION, |bar| bar.pr(ui::SPACE_4))
            // The bar has no fill and no rule: the field shows through, and
            // only `ink` text and icons sit on it.
            // The bar is the custom title bar. Its blank area drags the window
            // and double-click maximizes (HTCAPTION). Every control inside
            // occludes it, so clicks on controls never start a drag.
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .child(
                        div()
                            .id("beaver-menu")
                            .accessibility_id("beaver-menu")
                            .occlude()
                            .role(gpui::Role::Button)
                            .aria_label(copy::menu_label(locale))
                            .tooltip(move |_, cx| {
                                cx.new(|_| {
                                    TooltipText(copy::mode_keys_hint(locale).into(), tooltip_theme)
                                })
                                .into()
                            })
                            .aria_expanded(menu_open)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(ui::SPACE_1)
                            .h(ui::CONTROL_HEIGHT)
                            .pl(ui::SPACE_1)
                            .pr(ui::SPACE_1)
                            .rounded(ui::RADIUS_ITEM)
                            .cursor_pointer()
                            .border_1()
                            .border_color(ui::NO_EDGE)
                            .keyboard_focus(t)
                            .track_focus(&self.support.menu)
                            .when(menu_open, |b| b.bg(t.control_fill.color()))
                            .hover(|s| s.bg(t.control_fill.color()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.session.toggle_menu();
                                cx.notify();
                            }))
                            // aria-expanded makes this ExpandCollapse, not Invoke.
                            // AccessKit sends Expand/Collapse, which GPUI does not
                            // route to on_click.
                            .on_a11y_action(
                                gpui::AccessibleAction::Expand,
                                on_view_a11y(cx, |this, cx| {
                                    if !this.session.shell().menu_open() {
                                        this.session.toggle_menu();
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_a11y_action(
                                gpui::AccessibleAction::Collapse,
                                on_view_a11y(cx, |this, cx| {
                                    if this.session.shell().menu_open() {
                                        this.session.toggle_menu();
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(
                                img(ICON_NAME)
                                    .id("beaver-icon")
                                    .size(rems(1.75))
                                    .with_fallback(|| div().child("DevSweep").into_any_element()),
                            )
                            .when(icons, |brand| {
                                brand.child(
                                    div()
                                        .text_size(ui::TYPE_TITLE)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(WINDOW_TITLE),
                                )
                            })
                            .child(ui::icon("chevron-right", t.ink).size(rems(0.75))),
                    ),
            )
            .child(div().flex_1().min_w(ui::SPACE_6))
            .children(inline_tabs)
            .when(busy, |bar| {
                bar.child(
                    ui::badge(
                        t,
                        copy::pick(locale, "Working…", "正在处理…"),
                        Tone::Warning,
                    )
                    .id("shell-busy")
                    .role(gpui::Role::Status)
                    .ml(ui::SPACE_1),
                )
            })
            .child(
                div()
                    .flex_grow(1.0)
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .items_center()
                    .gap(ui::SPACE_1)
                    // Keeps a gap after the busy badge or the inline tabs when
                    // they leave this row no free width.
                    .pl(ui::SPACE_2)
                    .child(theme_button)
                    .child(settings_button)
                    .when(CUSTOM_CAPTION, |row| {
                        row.child(caption_buttons(t, locale, maximized, cx))
                    }),
            );
        div()
            .flex()
            .flex_col()
            .relative()
            .flex_shrink_0()
            .child(bar)
            .when_some(lower_tabs, |shell, tabs| {
                shell.child(
                    div()
                        .flex()
                        .justify_center()
                        .px(ui::SPACE_3)
                        .pb(ui::SPACE_1)
                        .child(tabs),
                )
            })
            .into_any_element()
    }

    fn brand_menu(
        &self,
        t: &Theme,
        locale: copy::Locale,
        menu_index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let items = MENU
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let access = accessible_control(locale, AccessibleSlot::Menu(item));
                let highlighted = menu_index == index;
                let hover_bg = t.well.color();
                div()
                    .id(surface_element_id(item))
                    .role(gpui::Role::MenuItem)
                    .accessibility_id(access.id)
                    .aria_label(access.label)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(ui::SPACE_2)
                    .px(ui::SPACE_2)
                    .py(ui::SPACE_1)
                    .rounded(ui::RADIUS_ITEM)
                    .cursor_pointer()
                    .border_1()
                    .border_color(ui::NO_EDGE)
                    .keyboard_focus(t)
                    .track_focus(&self.support.menu_items[index])
                    .when(highlighted, |row| row.bg(t.control_fill.color()))
                    .when(!highlighted, |row| row.hover(move |s| s.bg(hover_bg)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.open_menu_item(index);
                        cx.notify();
                    }))
                    .on_a11y_action(
                        gpui::AccessibleAction::Click,
                        on_view_a11y(cx, move |this, cx| {
                            this.session.open_menu_item(index);
                            cx.notify();
                        }),
                    )
                    .child(ui::icon(surface_icon(item), t.muted))
                    .child(div().flex_1().text_size(ui::TYPE_BODY).child(access.label))
            })
            .collect::<Vec<_>>();
        let language = self.menu_language_rows(t, locale, cx);
        div()
            .absolute()
            .top(rems(3.75))
            .left_0()
            .size_full()
            .child(
                div()
                    .id("brand-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.toggle_menu();
                        cx.notify();
                    })),
            )
            .child(
                // L4 overlay: the solid fill, the paper edge and the one
                // heavier shadow. No gray outline.
                ui::overlay(t)
                    .id("brand-menu")
                    .role(gpui::Role::Menu)
                    .aria_label(copy::menu_label(locale))
                    .absolute()
                    .top(ui::SPACE_1)
                    .left(ui::SPACE_3)
                    .w(rems(15.0))
                    .p(ui::SPACE_1)
                    .children(items)
                    .child(ui::divider(t))
                    .child(
                        div()
                            .px(ui::SPACE_2)
                            .pt(ui::SPACE_1)
                            .text_size(ui::TYPE_META)
                            .text_color(rgb(t.muted))
                            .child(copy::language_label(locale)),
                    )
                    .children(language),
            )
            .into_any_element()
    }

    /// English and 简体中文 live in the open menu so a UIA client can switch
    /// language without a second page. They stay MenuItems: a selected tab
    /// would hide Invoke.
    fn menu_language_rows(
        &self,
        t: &Theme,
        locale: copy::Locale,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        [
            ("menu-language-en", "English", copy::Locale::En),
            ("menu-language-zh", "简体中文", copy::Locale::ZhCn),
        ]
        .into_iter()
        .map(|(id, label, choice)| {
            let active = locale == choice;
            let hover_bg = t.well.color();
            div()
                .id(id)
                .accessibility_id(id)
                .role(gpui::Role::MenuItem)
                .aria_label(label)
                .flex()
                .flex_row()
                .items_center()
                .gap(ui::SPACE_2)
                .px(ui::SPACE_2)
                .py(ui::SPACE_1)
                .rounded(ui::RADIUS_ITEM)
                .cursor_pointer()
                .border_1()
                .border_color(ui::NO_EDGE)
                .keyboard_focus(t)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.session.set_locale(choice);
                    cx.notify();
                }))
                .on_a11y_action(
                    gpui::AccessibleAction::Click,
                    on_view_a11y(cx, move |this, cx| {
                        this.session.set_locale(choice);
                        cx.notify();
                    }),
                )
                .child(ui::icon("globe", t.muted))
                .child(div().flex_1().text_size(ui::TYPE_BODY).child(label))
                .when(active, |row| row.child(ui::icon("check", t.input)))
                .into_any_element()
        })
        .collect()
    }

    /// Evaluates the full active Clean scan motion gate for the current frame.
    fn clean_scan_motion_allowed(&self, window: &Window) -> bool {
        let shell = self.session.shell();
        #[cfg(windows)]
        let window_visible = crate::tray::main_visible(window);
        #[cfg(not(windows))]
        let window_visible = true;
        crate::shell::active_scan_motion_allowed(crate::shell::ScanMotionInput {
            scanning: self.session.clean_workbench().phase() == CleanPhase::Scanning,
            clean_page_visible: shell.surface() == Surface::Mode
                && shell.mode() == Mode::Clean
                && !self.session.clean_ai().open(),
            window_visible,
            window_minimized: false,
            window_active: window.is_window_active(),
            high_contrast: self.material.high_contrast,
            motion: self.session.motion(),
            system_animation_enabled: self.material.client_area_animation,
        })
    }

    /// The page body for the active surface.
    fn page(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.session.shell().mode() != Mode::Analyze
            || self.session.shell().surface() != Surface::Mode
            || self.session.analyze_window().is_none()
        {
            self.analyze_menu = None;
        }
        match self.session.shell().surface() {
            Surface::Mode => match self.session.shell().mode() {
                Mode::Clean => self.clean_page(t, window, cx),
                Mode::Software => self.software_page(t, window, cx),
                Mode::Optimize => self.optimize_page(t, cx),
                Mode::Analyze => self.analyze_page(t, window, cx),
                Mode::Status => self.status_page(t, window, cx),
            },
            Surface::Diagnostics => self.diagnostics_page(t, cx),
            Surface::Settings => self.settings_page(t, cx),
            Surface::Protection => self.protection_page(t, cx),
            Surface::Rules => self.rules_page(t, cx),
            Surface::History => self.history_page(t, cx),
        }
    }

    /// Session-wide notices shared by every page: preserved stores, a save
    /// error and stale review notices.
    fn shared_banner_lines(&self) -> Vec<(Tone, String)> {
        let locale = self.session.locale();
        let mut lines = Vec::new();
        for notice in self.session.notices() {
            lines.push((
                Tone::Warning,
                copy::preserved(locale, copy::store_name(locale, *notice)).to_string(),
            ));
        }
        if let Some(error) = self.save_error.as_deref() {
            lines.push((Tone::Danger, error.to_string()));
        }
        if self.session.shell().surface() == Surface::Mode {
            let mode = self.session.shell().mode();
            match self.session.shell().review(mode) {
                crate::shell::Review::StaleScanRoots => {
                    if mode != Mode::Clean
                        || self.session.clean_workbench().phase() != CleanPhase::Landing
                    {
                        lines.push((Tone::Warning, copy::stale_scan_roots(locale).to_string()));
                    }
                }
                crate::shell::Review::StaleProtection => {
                    lines.push((Tone::Warning, copy::stale_protection(locale).to_string()));
                }
                crate::shell::Review::Valid => {}
            }
            if let Some(report) = self.session.shell().report(mode) {
                lines.push((Tone::Info, report.to_string()));
            }
        }
        lines
    }

    /// The shared notices as wells, for a page that lives inside one paper.
    fn shared_banners(&self, t: &Theme) -> Vec<gpui::AnyElement> {
        self.shared_banner_lines()
            .into_iter()
            .map(|(tone, text)| ui::any(ui::banner(t, tone, text)))
            .collect()
    }

    /// The shared notices as strips of paper, for a page laid on the field.
    fn shared_notices(&self, t: &Theme) -> Vec<gpui::AnyElement> {
        self.shared_banner_lines()
            .into_iter()
            .map(|(tone, text)| ui::any(ui::notice(t, tone, text)))
            .collect()
    }

    /// Title row of a non-tab page (Settings, Protection, Rules, History and
    /// the AI review): one title and its trailing actions.
    fn page_title(
        &self,
        t: &Theme,
        title: impl Into<SharedString>,
        actions: Vec<gpui::AnyElement>,
    ) -> gpui::AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(ui::SPACE_3)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(ui::TYPE_TITLE)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(t.ink))
                    .child(title.into()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .gap(ui::SPACE_1)
                    .children(actions),
            )
            .into_any_element()
    }

    /// One Status snapshot, the same path as Enter on the Status surface.
    fn status_refresh(&mut self, cx: &mut Context<Self>) {
        if self.session.shell().mode() == Mode::Status {
            self.session.apply_key(crate::shell::NavKey::Enter);
        }
        cx.notify();
    }

    /// Drain live Status samples every 250 ms while the subscription of
    /// `generation` is open. Redraw only when a sample or terminal arrived;
    /// no animation frame is requested.
    fn start_status_poll(&mut self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let stop = this
                    .update(cx, |this, cx| {
                        if !this.session.status_poll_current(generation) {
                            return true;
                        }
                        use crate::shell::StatusRefresh;
                        match this.session.status_update() {
                            StatusRefresh::Main => cx.notify(),
                            StatusRefresh::Tray => {
                                #[cfg(windows)]
                                tray_panel::refresh(cx);
                            }
                            StatusRefresh::None => {}
                        }
                        !this.session.status_poll_current(generation)
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
            }
        })
        .detach();
    }
}

/// First row of a mode page: status, then the lead figure, then the actions.
/// The tabs already name the page, so there is no title here. With neither a
/// status nor a figure the status node is left out, so the row never holds an
/// empty `Role::Status` element or an empty band.
fn page_bar(
    t: &Theme,
    status: Option<String>,
    figure: Option<String>,
    actions: Vec<gpui::AnyElement>,
) -> gpui::AnyElement {
    page_bar_styled(t, status, figure, actions, false)
}

/// The first row of a page laid directly on the field. Secondary text does
/// not sit on the field, so the status reads as the page title, in `ink`.
fn page_bar_on_field(
    t: &Theme,
    status: Option<String>,
    figure: Option<String>,
    actions: Vec<gpui::AnyElement>,
) -> gpui::AnyElement {
    page_bar_styled(t, status, figure, actions, true)
}

fn page_status_access<T: gpui::StatefulInteractiveElement>(
    node: T,
    status: Option<&SharedString>,
    figure: Option<&SharedString>,
) -> T {
    // UIA does not derive the status name from the painted child text.
    let name = match (status, figure) {
        (Some(status), Some(figure)) => format!("{status} {figure}").into(),
        (Some(text), None) | (None, Some(text)) => text.clone(),
        (None, None) => return node,
    };
    node.role(gpui::Role::Status)
        .accessibility_id("page-status")
        .aria_label(name)
}

fn page_bar_styled(
    t: &Theme,
    status: Option<String>,
    figure: Option<String>,
    actions: Vec<gpui::AnyElement>,
    on_field: bool,
) -> gpui::AnyElement {
    let text = |value: String| (!value.trim().is_empty()).then(|| SharedString::from(value));
    let status = status.and_then(text);
    let figure = figure.and_then(text);
    let lead = status.is_some() || figure.is_some();
    let status_is_title = on_field || figure.is_none();
    let has_actions = !actions.is_empty();
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(ui::SPACE_3)
        .when(lead, |row| {
            row.child(
                page_status_access(div().id("page-status"), status.as_ref(), figure.as_ref())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(rems(12.0))
                    .when_some(status, |column, status| {
                        let line = div().font_features(ui::tabular_numerals()).child(status);
                        column.child(if status_is_title {
                            line.text_size(ui::TYPE_TITLE)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.ink))
                        } else {
                            line.text_size(ui::TYPE_BODY).text_color(rgb(t.muted))
                        })
                    })
                    .when_some(figure, |column, figure| {
                        column.child(
                            div()
                                .text_size(ui::TYPE_DISPLAY)
                                .font_weight(FontWeight::BOLD)
                                .font_features(ui::tabular_numerals())
                                .text_color(rgb(t.output))
                                .child(figure),
                        )
                    }),
            )
        })
        // Without a lead, an unsized spacer keeps the actions at the right.
        .when(!lead, |row| row.child(div().flex_1()))
        .when(has_actions, |row| {
            row.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .flex_shrink_0()
                    .items_center()
                    .gap(ui::SPACE_1)
                    .children(actions),
            )
        })
        .into_any_element()
}

/// Page layout inside the paper: a fixed first row, a scrolling body and an
/// optional fixed action row.
fn sheet_frame(
    top: gpui::AnyElement,
    body: gpui::AnyElement,
    bottom: Option<gpui::AnyElement>,
) -> gpui::AnyElement {
    scrollable_frame(top, body, bottom, None)
}

fn scrollable_frame(
    top: gpui::AnyElement,
    body: gpui::AnyElement,
    bottom: Option<gpui::AnyElement>,
    scroll: Option<&gpui::ScrollHandle>,
) -> gpui::AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(ui::SPACE_3)
        .child(div().flex_shrink_0().child(top))
        .child(
            div()
                .id("page-scroll")
                .when_some(scroll, |page, handle| page.track_scroll(handle))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        )
        .children(bottom.map(|bottom| div().flex_shrink_0().child(bottom)))
        .into_any_element()
}

/// The Clean phase as one status sentence. Landing has one only for a prompt.
fn clean_phase_line(session: &Session) -> Option<String> {
    let locale = session.locale();
    let workbench = session.clean_workbench();
    match workbench.phase() {
        CleanPhase::Landing => match workbench.prompt() {
            CleanLandingPrompt::None => None,
            CleanLandingPrompt::RootRequired => Some(copy::clean_root_prompt(locale).to_string()),
            CleanLandingPrompt::ConfirmGlobal => {
                Some(copy::clean_global_confirm(locale).to_string())
            }
        },
        CleanPhase::Scanning => Some(workbench.scan_progress_label(locale)),
        CleanPhase::Found => Some(if workbench.validating().is_some() {
            copy::pick(
                locale,
                "Checking paths · edits discard this preview",
                "正在检查路径，改选后此次预览作废",
            )
            .into()
        } else if workbench.preview_matches_current() && workbench.selected_only() {
            copy::pick(
                locale,
                "Preview ready · confirm Recycle Bin move",
                "摘要已生成 · 确认移入回收站",
            )
            .to_string()
        } else if workbench.native_fixture() == Some("previewed") {
            copy::pick(
                locale,
                "Read-only preview scene · no executable digest",
                "只读预览场景 · 无可执行摘要",
            )
            .to_string()
        } else if workbench
            .groups()
            .iter()
            .all(|group| group.selectable_ids.is_empty())
        {
            copy::pick(
                locale,
                "Inspect only · no eligible targets",
                "仅供查看 · 无可选目标",
            )
            .into()
        } else if workbench.reviewing() {
            copy::pick(
                locale,
                "Review targets · nothing has moved",
                "复核目标 · 尚未移动文件",
            )
            .into()
        } else {
            copy::clean_found_capacity(
                locale,
                &workbench.capacity().label(locale),
                &workbench.recommended_capacity().label(locale),
            )
        }),
        CleanPhase::AllClean => Some(copy::clean_phase_all_clean(locale).to_string()),
        CleanPhase::Cleaning => Some(copy::clean_phase_cleaning(locale).to_string()),
        CleanPhase::Completed => Some(
            workbench
                .execution()
                .map(|execution| {
                    copy::clean_moved_summary(
                        locale,
                        execution.moved_count,
                        &execution.moved.label(locale),
                    )
                })
                .unwrap_or_else(|| copy::clean_phase_completed(locale).to_string()),
        ),
        CleanPhase::Failed => Some(
            workbench
                .execution()
                .map(|execution| {
                    copy::clean_result_status(locale, execution.failed, execution.skipped)
                })
                .unwrap_or_else(|| copy::clean_phase_failed(locale).to_string()),
        ),
    }
}

/// Found, cleaning, and completed scans with rows show the disk map.
/// Landing never scans, and the AI subview keeps its own list.
#[cfg(test)]
fn disk_map_active(session: &Session) -> bool {
    let shell = session.shell();
    shell.surface() == Surface::Mode
        && shell.mode() == Mode::Clean
        && !session.clean_ai().open()
        && matches!(
            session.clean_workbench().phase(),
            CleanPhase::Found | CleanPhase::Cleaning | CleanPhase::Completed
        )
        && !session.clean_workbench().rows().is_empty()
}

fn map_inputs(session: &Session) -> Vec<MapInput<'_>> {
    let workbench = session.clean_workbench();
    let mut inputs = Vec::with_capacity(session.shell().filtered_row_ids(Mode::Clean).len());
    workbench.map_footprints(|row, bytes, size_complete| {
        inputs.push(MapInput {
            group_id: workbench
                .group_for_row(&row.id)
                .map(|group| group.id.as_str()),
            id: row.id.as_str(),
            rule_id: row.rule_id.as_str(),
            path: row.path.as_deref(),
            bytes,
            size_complete,
            selected_by_default: row.selected_by_default,
            selectable: workbench.row_selectable(row),
        });
    });
    inputs
}

fn map_capacity(
    rows: &[MapInput<'_>],
    band: Option<ReviewBand>,
) -> crate::clean_workbench::CleanCapacity {
    rows.iter()
        .filter(|row| {
            band.is_none_or(|band| {
                clean_map::review_band(row.selectable, row.selected_by_default) == band
            })
        })
        .fold(
            crate::clean_workbench::CleanCapacity::default(),
            |mut total, row| {
                total.add(row.bytes, row.size_complete);
                total
            },
        )
}

#[cfg(test)]
fn disk_map_summary_line(session: &Session) -> String {
    let summary = clean_map::summarize(&map_inputs(session));
    copy::clean_map_summary_line(
        session.locale(),
        summary.mapped_bytes,
        summary.mapped_count,
        summary.recommended_count,
        summary.review_count,
        summary.blocked_count,
        summary.partial_count,
    )
}

/// Plain tooltip body for icon-only controls.
struct TooltipText(SharedString, Theme);

impl Render for TooltipText {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(ui::SPACE_1)
            .rounded(ui::RADIUS_ITEM)
            // A small overlay: the solid fill and the paper edge.
            .bg(rgb(self.1.sheet_solid.rgb))
            .border_1()
            .border_color(if self.1.high_contrast {
                rgb(self.1.ink)
            } else {
                self.1.sheet_edge.color()
            })
            .text_color(rgb(self.1.ink))
            .text_size(ui::TYPE_META)
            .child(self.0.clone())
    }
}

fn mode_icon(mode: Mode) -> &'static str {
    match mode {
        Mode::Clean => "clean",
        Mode::Software => "software",
        Mode::Optimize => "optimize",
        Mode::Analyze => "analyze",
        Mode::Status => "status",
    }
}

fn surface_icon(surface: Surface) -> &'static str {
    match surface {
        Surface::Mode => "clean",
        Surface::Diagnostics => "status",
        Surface::Settings => "settings",
        Surface::Protection => "shield",
        Surface::Rules => "rules",
        Surface::History => "history",
    }
}

/// True when a session protection covers the row ownership path.
fn row_protected(session: &Session, row: &CleanRow) -> bool {
    session.clean_workbench().is_protected(&row.id)
}

fn panel_title(session: &Session) -> String {
    let locale = session.locale();
    match session.shell().surface() {
        Surface::Mode => copy::mode_name(locale, session.shell().mode().id()).to_string(),
        other => surface_title(locale, other).to_string(),
    }
}

fn surface_title(locale: copy::Locale, surface: Surface) -> &'static str {
    match surface {
        Surface::Mode => copy::modes_label(locale),
        Surface::Diagnostics => copy::pick(locale, "Environment diagnostics", "环境诊断"),
        Surface::Settings => copy::settings_title(locale),
        Surface::Protection => copy::protection_title(locale),
        Surface::Rules => copy::rules_title(locale),
        Surface::History => copy::history_title(locale),
    }
}

fn surface_element_id(surface: Surface) -> &'static str {
    match surface {
        Surface::Mode => "surface-mode",
        Surface::Diagnostics => "settings-diagnostics",
        Surface::Settings => "menu-settings",
        Surface::Protection => "menu-protection",
        Surface::Rules => "menu-rules",
        Surface::History => "menu-history",
    }
}

/// AccessKit author id and name. GPUI `.id` stays inside the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AccessibleControl {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccessibleSlot {
    Shell,
    CleanSearch,
    FontSearch,
    Mode(Mode),
    Menu(Surface),
}

pub(crate) fn accessible_control(locale: copy::Locale, slot: AccessibleSlot) -> AccessibleControl {
    match slot {
        AccessibleSlot::Shell => AccessibleControl {
            id: "shell-root",
            label: WINDOW_TITLE,
        },
        AccessibleSlot::CleanSearch => AccessibleControl {
            id: "clean-search-input",
            label: copy::clean_search_placeholder(locale),
        },
        AccessibleSlot::FontSearch => AccessibleControl {
            id: "settings-font-search",
            label: copy::pick(locale, "Search installed fonts", "搜索已安装字体"),
        },
        AccessibleSlot::Mode(mode) => AccessibleControl {
            id: mode.element_id(),
            label: copy::mode_name(locale, mode.id()),
        },
        AccessibleSlot::Menu(item) => AccessibleControl {
            id: surface_element_id(item),
            label: surface_title(locale, item),
        },
    }
}

fn workbench_notice_line(locale: copy::Locale, notice: &WorkbenchNotice) -> String {
    match notice {
        WorkbenchNotice::ProviderUiPending => {
            copy::workbench_provider_ui_pending(locale).to_string()
        }
        WorkbenchNotice::PrivilegeDecline => copy::workbench_privilege_decline(locale).to_string(),
        WorkbenchNotice::RebootRequired => copy::workbench_reboot_required(locale).to_string(),
        WorkbenchNotice::FailedUninstall => copy::workbench_failed_uninstall(locale).to_string(),
        WorkbenchNotice::ChangedSelection { selection_id } => {
            copy::workbench_changed_selection(locale, selection_id)
        }
    }
}

fn clean_outcome_line(locale: copy::Locale, notice: CleanOutcomeNotice) -> &'static str {
    match notice {
        CleanOutcomeNotice::Unavailable => copy::clean_outcome_unavailable(locale),
        CleanOutcomeNotice::Empty => copy::clean_outcome_empty(locale),
        CleanOutcomeNotice::Partial => copy::clean_outcome_partial(locale),
        CleanOutcomeNotice::Failed => copy::clean_outcome_failed(locale),
        CleanOutcomeNotice::NotStarted => {
            copy::pick(locale, "The task did not start.", "任务未启动。")
        }
        CleanOutcomeNotice::UnknownAfterDispatch => copy::clean_outcome_unknown(locale),
        CleanOutcomeNotice::Canceled => copy::clean_outcome_canceled(locale),
        CleanOutcomeNotice::StalePreview => copy::clean_outcome_stale_preview(locale),
        CleanOutcomeNotice::ConfirmationRequired => {
            copy::clean_outcome_confirmation_required(locale)
        }
        CleanOutcomeNotice::Mixed => copy::clean_outcome_mixed(locale),
        CleanOutcomeNotice::TrashReported => copy::clean_outcome_trash_reported(locale),
    }
}

#[cfg(test)]
/// One entry of the text projection of the active surface. Clean and AI rows
/// carry the metadata the designed pages use for their interactive rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PanelEntry {
    Text(String),
    CleanRow {
        id: String,
        text: String,
        selected: bool,
    },
    AiRow {
        id: String,
        text: String,
        selected: bool,
    },
}

#[cfg(test)]
impl PanelEntry {
    /// The text this entry paints. Used by the test-only text projection of
    /// [`panel_entries`]; the window paints each entry with its own element.
    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::CleanRow { text, .. } => text,
            Self::AiRow { text, .. } => text,
        }
    }
}

/// The panel as text lines, derived from [`panel_entries`].
///
/// The window paints designed pages (cards, tables, tiles) from the same
/// session state; this projection keeps every fact those pages show as one
/// line each so tests can assert state, notices and row names without a
/// window. Interactive rows reuse these exact strings as accessible names.
#[cfg(test)]
pub(crate) fn panel_lines(session: &Session, save_error: Option<&str>) -> Vec<String> {
    panel_entries(session, save_error)
        .into_iter()
        .map(|entry| entry.text().to_string())
        .collect()
}

#[cfg(test)]
fn mode_row_text(session: &Session, mode: Mode, id: &str, focused: bool) -> String {
    let locale = session.locale();
    if mode == Mode::Software
        && let Some(line) = session.software_review().row_line(id, locale, focused)
    {
        return line;
    }
    if mode == Mode::Optimize {
        if let Some(line) = session.optimize_board().row_line(id, locale, focused) {
            return line;
        }
        if let Some(group) = crate::optimize_board::group_from_id(id) {
            let mark = if focused { "> " } else { "" };
            return format!(
                "{mark}{id} | {}",
                copy::optimize_group_name(locale, group.key())
            );
        }
    }
    if focused {
        format!("> {id}")
    } else {
        id.to_string()
    }
}

#[cfg(test)]
pub(crate) fn panel_entries(session: &Session, save_error: Option<&str>) -> Vec<PanelEntry> {
    let locale = session.locale();
    let shell = session.shell();
    // The chord line stays at the top so `lines.last()` keeps meaning "newest
    // notice", and so the hint survives any surface or notice state.
    let mut entries = vec![PanelEntry::Text(copy::mode_keys_hint(locale).to_string())];
    if shell.surface() == Surface::Mode && shell.mode() == Mode::Clean {
        entries.push(PanelEntry::Text(copy::clean_keys_hint(locale).to_string()));
    }
    for notice in session.notices() {
        entries.push(PanelEntry::Text(copy::preserved(
            locale,
            copy::store_name(locale, *notice),
        )));
    }
    if let Some(error) = save_error {
        entries.push(PanelEntry::Text(error.to_string()));
    }
    match shell.surface() {
        Surface::Mode => {
            let mode = shell.mode();
            entries.push(PanelEntry::Text(
                copy::mode_name(locale, mode.id()).to_string(),
            ));
            entries.push(PanelEntry::Text(
                copy::mode_subtitle(locale, mode.id()).to_string(),
            ));
            if let Some(report) = shell.report(mode) {
                entries.push(PanelEntry::Text(report.to_string()));
            }
            match shell.review(mode) {
                crate::shell::Review::StaleScanRoots => {
                    entries.push(PanelEntry::Text(copy::stale_scan_roots(locale).to_string()));
                }
                crate::shell::Review::StaleProtection => {
                    entries.push(PanelEntry::Text(copy::stale_protection(locale).to_string()));
                }
                crate::shell::Review::Valid => {}
            }
            if mode == Mode::Clean {
                if session.clean_ai().open() {
                    push_clean_ai_lines(session, &mut entries);
                } else {
                    push_clean_review_lines(session, &mut entries);
                }
            }
            if matches!(
                mode,
                Mode::Clean | Mode::Software | Mode::Optimize | Mode::Analyze
            ) {
                let visible = shell.visible_row_ids(mode);
                let cursor = matches!(
                    mode,
                    Mode::Clean | Mode::Software | Mode::Optimize | Mode::Analyze
                )
                .then(|| shell.selection(mode))
                .flatten();
                let ai_open = mode == Mode::Clean && session.clean_ai().open();
                for id in visible {
                    let focused = shell.focused_row(mode) == Some(id.as_str());
                    if ai_open {
                        if let Some(entry) = clean_ai_row_entry(session, id, focused) {
                            entries.push(entry);
                        } else {
                            entries.push(PanelEntry::Text(if focused {
                                format!("> {id}")
                            } else {
                                id.clone()
                            }));
                        }
                    } else if mode == Mode::Clean && session.clean_workbench().row(id).is_some() {
                        entries.push(clean_row_entry(session, id, focused));
                    } else {
                        entries.push(PanelEntry::Text(mode_row_text(session, mode, id, focused)));
                    }
                }
                if let Some(selection) = cursor
                    && !visible.iter().any(|id| id == selection)
                {
                    // Identity summary only. Never paint an off-page row or its actions.
                    entries.push(PanelEntry::Text(if mode == Mode::Clean {
                        selection.to_owned()
                    } else {
                        format!("> {selection}")
                    }));
                }
                if mode == Mode::Analyze {
                    let analyze_lines = session.analyze_window_lines();
                    if analyze_lines.is_empty() {
                        if let Some(line) = session.analyze_face_line() {
                            entries.push(PanelEntry::Text(line));
                        }
                    } else {
                        for line in analyze_lines {
                            entries.push(PanelEntry::Text(line));
                        }
                    }
                    if let Some(notice) = session.analyze_notice() {
                        entries.push(PanelEntry::Text(crate::analyze_window::localized_error(
                            locale, notice,
                        )));
                    }
                }
            } else if mode == Mode::Status {
                if let Some(line) = session.status_sensor_line() {
                    entries.push(PanelEntry::Text(line));
                }
                if let Some(line) = session.status_pid_line() {
                    entries.push(PanelEntry::Text(line));
                }
                for line in session.status_lines() {
                    entries.push(PanelEntry::Text(line.clone()));
                }
            }
            if mode == Mode::Software {
                for line in crate::workbench::software_row_lines(locale) {
                    entries.push(PanelEntry::Text(line));
                }
                if session.software_review().is_open() {
                    for line in session.software_review().lines() {
                        entries.push(PanelEntry::Text(line.clone()));
                    }
                }
            }
            if mode == Mode::Optimize {
                entries.push(PanelEntry::Text(
                    session.optimize_board().phase_line(locale),
                ));
                for line in session.optimize_board().group_lines(locale) {
                    entries.push(PanelEntry::Text(line));
                }
                for line in crate::workbench::optimize_row_lines(locale) {
                    entries.push(PanelEntry::Text(line));
                }
            }
            if mode == Mode::Analyze && session.analyze_window().is_none() {
                if session.analyze_roots().is_empty() && session.analyze_landing_prepared() {
                    entries.push(PanelEntry::Text(
                        copy::analyze_empty_title(locale).to_string(),
                    ));
                    entries.push(PanelEntry::Text(
                        copy::analyze_empty_detail(locale).to_string(),
                    ));
                }
                for (index, choice) in session.analyze_roots().iter().enumerate() {
                    let state = choice.error.clone().unwrap_or_else(|| "ready".to_string());
                    entries.push(PanelEntry::Text(format!(
                        "root:{index} | {} | {state}",
                        choice.input
                    )));
                }
            }
            if mode == Mode::Status {
                let live = !session.status_paused()
                    && session.status_phase() == crate::status_panel::StatusPhase::Live;
                let phase = if session.status_paused() {
                    copy::status_phase_paused(locale)
                } else if live {
                    copy::status_phase_live(locale)
                } else {
                    copy::status_phase_landing(locale)
                };
                entries.push(PanelEntry::Text(format!("phase={phase}")));
                if live {
                    entries.push(PanelEntry::Text(copy::status_live_started(
                        locale,
                        crate::shell::STATUS_LIVE_INTERVAL_MS / 1_000,
                        crate::shell::STATUS_PROCESS_LIMIT,
                    )));
                }
                if let Some(snapshot) = session.status_main_snapshot() {
                    for line in crate::status_panel::group_lines(snapshot, locale) {
                        entries.push(PanelEntry::Text(line));
                    }
                    for line in crate::status_panel::process_lines(
                        snapshot,
                        session.status_query(),
                        session.status_sort(),
                    ) {
                        entries.push(PanelEntry::Text(line));
                    }
                }
            }
            if session.screen_covered() {
                entries.push(PanelEntry::Text(
                    copy::clean_screen_active(locale).to_string(),
                ));
            }
            if matches!(mode, Mode::Software | Mode::Optimize) {
                for line in session.workbench_review_lines() {
                    entries.push(PanelEntry::Text(line.clone()));
                }
                if let Some(notice) = session.workbench_notice() {
                    entries.push(PanelEntry::Text(workbench_notice_line(locale, notice)));
                }
            }
            if mode == Mode::Clean {
                let notice = if session.clean_ai().open() {
                    session.clean_ai().notice()
                } else {
                    session.clean_outcome()
                };
                if let Some(notice) = notice {
                    entries.push(PanelEntry::Text(
                        clean_outcome_line(locale, notice).to_string(),
                    ));
                }
            }
        }
        Surface::Diagnostics => entries.extend(session.diagnostics_text().map(PanelEntry::Text)),
        Surface::Settings => {
            entries.push(PanelEntry::Text(copy::settings_title(locale).to_string()));
            entries.push(PanelEntry::Text(
                copy::settings_subtitle(locale).to_string(),
            ));
            entries.push(PanelEntry::Text(format!(
                "{}: {}",
                copy::language_label(locale),
                copy::language_option(locale)
            )));
            entries.push(PanelEntry::Text(format!(
                "{}: {}",
                copy::theme_label(locale),
                session.theme().as_str()
            )));
            entries.push(PanelEntry::Text(format!("{}%", session.text_scale())));
            entries.push(PanelEntry::Text(session.motion().as_str().to_string()));
            entries.push(PanelEntry::Text(copy::project_folders(locale).to_string()));
            entries.extend(shell.scan_roots().iter().cloned().map(PanelEntry::Text));
            entries.push(PanelEntry::Text(
                copy::separate_protection(locale).to_string(),
            ));
        }
        Surface::Protection => {
            entries.push(PanelEntry::Text(copy::protection_title(locale).to_string()));
            entries.push(PanelEntry::Text(
                copy::protection_subtitle(locale).to_string(),
            ));
            entries.extend(session.support_rows().into_iter().map(PanelEntry::Text));
        }
        Surface::Rules => {
            entries.push(PanelEntry::Text(copy::rules_title(locale).to_string()));
            entries.push(PanelEntry::Text(copy::rules_subtitle(locale).to_string()));
            if shell.rules().is_empty() {
                entries.push(PanelEntry::Text(copy::rules_empty(locale).to_string()));
            } else {
                entries.extend(session.support_rows().into_iter().map(PanelEntry::Text));
            }
        }
        Surface::History => {
            entries.push(PanelEntry::Text(copy::history_title(locale).to_string()));
            entries.push(PanelEntry::Text(copy::history_subtitle(locale).to_string()));
            entries.push(PanelEntry::Text(
                copy::history_no_replay(locale).to_string(),
            ));
            let history = session.support_rows();
            if history.is_empty() {
                entries.push(PanelEntry::Text(
                    match shell.history_store() {
                        crate::shell::HistoryStoreView::Unavailable => {
                            copy::history_unavailable(locale)
                        }
                        _ => copy::history_empty(locale),
                    }
                    .to_string(),
                ));
            } else {
                entries.extend(history.into_iter().map(PanelEntry::Text));
            }
        }
    }
    entries
}

#[cfg(test)]
/// Clean phase, root, selection, preview digest and result lines.
fn push_clean_review_lines(session: &Session, entries: &mut Vec<PanelEntry>) {
    let locale = session.locale();
    let shell = session.shell();
    let workbench = session.clean_workbench();
    if let Some(line) = clean_phase_line(session) {
        entries.push(PanelEntry::Text(line));
    }
    if disk_map_active(session) {
        entries.push(PanelEntry::Text(disk_map_summary_line(session)));
    }
    for root in shell.scan_roots() {
        entries.push(PanelEntry::Text(copy::clean_root_line(locale, root)));
    }
    if workbench.root_session_only() {
        entries.push(PanelEntry::Text(
            copy::clean_root_session_only(locale).to_string(),
        ));
    }
    if session.protection_session_only() {
        entries.push(PanelEntry::Text(
            copy::clean_protection_session_only(locale).to_string(),
        ));
    }
    if let Some(detail) = workbench.failure_detail() {
        entries.push(PanelEntry::Text(detail.to_string()));
    }
    if matches!(
        workbench.phase(),
        CleanPhase::Found | CleanPhase::Cleaning | CleanPhase::Completed
    ) && !workbench.rows().is_empty()
    {
        let selected_ids = workbench.selected_ids();
        entries.push(PanelEntry::Text(copy::clean_selection_count(
            locale,
            selected_ids.len(),
            workbench.rows().len(),
        )));
        // Bounded review summary straight from the selection set, so an
        // offscreen or filtered selection stays visible as an identity list.
        if !selected_ids.is_empty() {
            let sample = selected_ids
                .iter()
                .take(4)
                .map(String::as_str)
                .collect::<Vec<_>>();
            entries.push(PanelEntry::Text(copy::clean_selection_summary(
                locale,
                &sample,
                selected_ids.len(),
            )));
        }
    }
    if let Some(preview) = workbench.preview() {
        entries.push(PanelEntry::Text(copy::clean_preview_digest_line(
            locale,
            &preview.digest,
            preview.count,
        )));
    }
    if let Some((moved, total)) = workbench.result_counts() {
        entries.push(PanelEntry::Text(copy::clean_result_counts(
            locale, moved, total,
        )));
    }
}

#[cfg(test)]
/// One interactive Clean row entry with its selection state.
fn clean_row_entry(session: &Session, id: &str, focused: bool) -> PanelEntry {
    let workbench = session.clean_workbench();
    let row = workbench.row(id).expect("row was checked");
    let selected = workbench.is_selected(id);
    let text = crate::clean_workbench::row_text(
        session.locale(),
        row,
        selected,
        focused,
        row_protected(session, row),
        workbench.is_ignored(id),
    );
    PanelEntry::CleanRow {
        id: id.to_string(),
        text,
        selected,
    }
}

#[cfg(test)]
/// One interactive AI row entry with its selection state.
fn clean_ai_row_entry(session: &Session, id: &str, focused: bool) -> Option<PanelEntry> {
    let view = session.clean_ai();
    let text = view.row_text(session.locale(), id, focused)?;
    Some(PanelEntry::AiRow {
        id: id.to_string(),
        text,
        selected: view.is_selected(id),
    })
}

#[cfg(test)]
/// AI subview phase, provider, categories, selection, digest and recovery.
///
/// Category rows themselves are painted by the bounded row window, so this
/// function only pushes the non-row lines.
fn push_clean_ai_lines(session: &Session, entries: &mut Vec<PanelEntry>) {
    let locale = session.locale();
    let view = session.clean_ai();
    entries.push(PanelEntry::Text(copy::clean_ai_title(locale).to_string()));
    entries.push(PanelEntry::Text(
        copy::clean_ai_subtitle(locale).to_string(),
    ));
    entries.push(PanelEntry::Text(copy::clean_ai_provider(
        locale,
        view.provider().as_str(),
    )));
    entries.push(PanelEntry::Text(copy::clean_ai_gate(locale, view.gate())));
    entries.push(PanelEntry::Text(
        copy::clean_ai_keys_hint(locale).to_string(),
    ));
    let phase_line = match view.phase() {
        AiSubviewPhase::Landing => copy::clean_ai_landing_prompt(locale).to_string(),
        AiSubviewPhase::Scanning => copy::clean_ai_phase_scanning(locale).to_string(),
        AiSubviewPhase::Review => {
            copy::clean_ai_phase_review(locale, view.rows().len(), view.sensitive_count())
        }
        AiSubviewPhase::Cleaning => copy::clean_ai_phase_cleaning(locale).to_string(),
        AiSubviewPhase::Completed | AiSubviewPhase::Failed => view.result_status(locale).2,
    };
    entries.push(PanelEntry::Text(phase_line));
    if let Some(detail) = view.failure_detail() {
        entries.push(PanelEntry::Text(detail.to_string()));
    }
    let counts = AiCategory::ALL
        .into_iter()
        .map(|category| (category.id(), view.category_count(category)))
        .collect::<Vec<_>>();
    entries.push(PanelEntry::Text(copy::clean_ai_category_counts(
        locale, &counts,
    )));
    entries.push(PanelEntry::Text(copy::clean_ai_active_category(
        locale,
        copy::clean_ai_category_name(locale, view.category().id()),
        view.selectable_count(),
    )));
    if view.hidden_tool_rows() > 0 {
        entries.push(PanelEntry::Text(copy::clean_ai_tool_rows(
            locale,
            view.hidden_tool_rows(),
        )));
    }
    if !view.rows().is_empty() {
        entries.push(PanelEntry::Text(copy::clean_ai_selection_count(
            locale,
            view.selected_count(),
            view.selectable_count(),
        )));
        if view.total_selected_count() > view.selected_count() {
            let others = AiCategory::ALL
                .into_iter()
                .filter(|category| *category != view.category())
                .filter_map(|category| {
                    let selected = view.selection_for(category).len();
                    (selected > 0).then(|| {
                        format!(
                            "{} {selected}",
                            copy::clean_ai_category_name(locale, category.id())
                        )
                    })
                })
                .collect::<Vec<_>>()
                .join(" · ");
            if !others.is_empty() {
                entries.push(PanelEntry::Text(copy::clean_ai_other_selections(
                    locale, &others,
                )));
            }
        }
    }
    if let Some(preview) = view.preview() {
        entries.push(PanelEntry::Text(copy::clean_ai_digest_line(
            locale,
            &preview.digest,
            preview.count,
        )));
    }
    entries.push(PanelEntry::Text(
        copy::clean_ai_recovery_title(locale).to_string(),
    ));
    if view.recovery_loaded() {
        if view.recovery().is_empty() {
            entries.push(PanelEntry::Text(
                copy::clean_ai_recovery_empty(locale).to_string(),
            ));
        } else {
            for bundle in view.recovery() {
                entries.push(PanelEntry::Text(copy::clean_ai_recovery_line(
                    locale,
                    &bundle.id,
                    &bundle.content_sha256,
                    &bundle.relative_path,
                )));
            }
        }
    }
    if let Some(plan) = view.planned_restore()
        && let Some(target) = plan.targets.first()
    {
        entries.push(PanelEntry::Text(copy::clean_ai_restore_ready(
            locale,
            &target.relative_path,
            &target.content_sha256,
        )));
    }
    if let Some(bundle) = view.restore_refused_bundle() {
        entries.push(PanelEntry::Text(format!(
            "{} {bundle}",
            copy::clean_ai_restore_refused(locale)
        )));
    }
}

/// Review-host override of the initial window size (`WIDTHxHEIGHT`). Only the
/// opt-in Linux preview build reads it; the Windows product never does.
#[cfg(feature = "linux-preview")]
fn preview_window_size() -> Option<(f32, f32)> {
    let value = std::env::var("DEVSWEEP_PREVIEW_WINDOW").ok()?;
    let (w, h) = value.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// The window draws its own caption: the top bar is the title bar and holds
/// minimize, maximize/restore and close. On Windows the OS still owns those
/// areas through non-client hit tests, so Snap layouts, double-click and the
/// close lifecycle stay native. The Linux preview paints the same buttons.
const CUSTOM_CAPTION: bool = cfg!(any(windows, feature = "linux-preview"));

/// Minimize, maximize/restore and close at the top-right corner.
///
/// Each button is a window control area. On Windows the hit test answers
/// HTMINBUTTON, HTMAXBUTTON or HTCLOSE, so the OS performs the action and a
/// close goes through the normal `WM_CLOSE` path. The click listeners only
/// run where no non-client hit test exists (the Linux preview).
fn caption_buttons(
    t: &Theme,
    locale: copy::Locale,
    maximized: bool,
    cx: &mut Context<ShellView>,
) -> gpui::AnyElement {
    let hover_bg = t.control_fill.color();
    let fg = t.ink;
    let text = t.ink;
    let button = |id: &'static str, icon: &'static str, label: &'static str, area| {
        let (bg, ink) = if area == WindowControlArea::Close {
            (rgb(ui::CAPTION_CLOSE_HOVER), ui::CAPTION_CLOSE_INK)
        } else {
            (hover_bg, text)
        };
        div()
            .id(id)
            .group(id)
            .occlude()
            .role(gpui::Role::Button)
            .aria_label(label)
            .window_control_area(area)
            .flex()
            .items_center()
            .justify_center()
            .w(ui::CAPTION_WIDTH)
            .h_full()
            .hover(move |s| s.bg(bg))
            .child(
                ui::icon(icon, fg)
                    .size(px(16.0))
                    .group_hover(id, move |s| s.text_color(rgb(ink))),
            )
    };
    let (max_icon, max_label) = if maximized {
        ("window-restore", copy::pick(locale, "Restore", "向下还原"))
    } else {
        ("window-max", copy::pick(locale, "Maximize", "最大化"))
    };
    div()
        .id("caption-buttons")
        .flex()
        .flex_row()
        .flex_shrink_0()
        .h(rems(3.75))
        .ml(ui::SPACE_2)
        .child(
            button(
                "caption-min",
                "window-min",
                copy::pick(locale, "Minimize", "最小化"),
                WindowControlArea::Min,
            )
            .on_click(cx.listener(|_, _, window, _| window.minimize_window())),
        )
        .child(
            button("caption-max", max_icon, max_label, WindowControlArea::Max)
                .on_click(cx.listener(|_, _, window, _| window.zoom_window())),
        )
        .child(
            button(
                "caption-close",
                "x",
                copy::pick(locale, "Close", "关闭"),
                WindowControlArea::Close,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if should_close_main(this, window, cx) {
                    window.remove_window();
                }
            })),
        )
        .into_any_element()
}

#[cfg(not(feature = "linux-preview"))]
fn preview_window_size() -> Option<(f32, f32)> {
    None
}

fn should_close_main(
    view: &mut ShellView,
    _window: &mut Window,
    cx: &mut Context<ShellView>,
) -> bool {
    use crate::shell::WindowClose;
    #[cfg(windows)]
    let can_hide = cx
        .try_global::<tray_panel::Runtime>()
        .is_some_and(|r| r.tray.available());
    #[cfg(not(windows))]
    let can_hide = false;
    match view.session.request_window_close(can_hide) {
        WindowClose::Wait => {
            cx.notify();
            false
        }
        WindowClose::Hide => {
            #[cfg(windows)]
            if crate::tray::hide(_window) {
                cx.global::<tray_panel::Runtime>().tray.set_tucked(true);
                view.session.status_set_main_visible(false);
                cx.notify();
                return false;
            }
            // A failed hide must not strand the app without a usable tray.
            view.session.request_window_close(false) == WindowClose::Exit
        }
        WindowClose::Exit => true,
    }
}

#[cfg(windows)]
fn application() -> gpui::Application {
    let platform = gpui_windows::WindowsPlatform::new_windowed()
        .expect("failed to initialize Windows platform");
    gpui::Application::with_platform(std::rc::Rc::new(platform))
}

pub fn run(session: Session) {
    // Window HICONs also live for the whole run; `WM_SETICON` does not copy.
    #[cfg(windows)]
    let window_icons = crate::icon::WindowIcons::load();
    #[cfg(all(windows, test))]
    let review_fixture = session.review_fixture;
    application()
        .with_assets(PackagedAssets)
        .run(move |cx: &mut App| {
            cx.bind_keys([
                KeyBinding::new("left", ModePrev, None),
                KeyBinding::new("right", ModeNext, None),
                KeyBinding::new("alt-left", ModePrev, None),
                KeyBinding::new("alt-right", ModeNext, None),
                KeyBinding::new("up", MenuUp, None),
                KeyBinding::new("down", MenuDown, None),
                KeyBinding::new("alt-down", RowDown, None),
                KeyBinding::new("alt-up", RowUp, None),
                KeyBinding::new("alt-home", RowFirst, None),
                KeyBinding::new("alt-end", RowLast, None),
                // Review shortcuts yield to focused inputs and controls.
                KeyBinding::new("space", ToggleRow, Some("CleanReview")),
                KeyBinding::new("space", ToggleRow, Some("SpikeInput")),
                // Tab walks the window tab order, including search fields. Buttons,
                // tabs, segments, cards and rows are tab stops; Enter and
                // Space click the focused one.
                KeyBinding::new("tab", FocusNextControl, None),
                KeyBinding::new("shift-tab", FocusPrevControl, None),
                KeyBinding::new("left", FocusPrevScope, Some("CleanScopes")),
                KeyBinding::new("right", FocusNextScope, Some("CleanScopes")),
                // F7 cycles Found-phase sort and does not change mode.
                KeyBinding::new("f7", CycleCleanSort, None),
                KeyBinding::new("pageup", CleanPageUp, None),
                KeyBinding::new("pagedown", CleanPageDown, None),
                KeyBinding::new("escape", Back, None),
                KeyBinding::new("f8", OpenAiReview, None),
                KeyBinding::new("f8", OpenAiReview, Some("SpikeInput")),
                KeyBinding::new("f9", RequestProjectRows, None),
                KeyBinding::new("f11", ToggleCleanScreen, None),
                KeyBinding::new("f11", ToggleCleanScreen, Some("SpikeInput")),
                KeyBinding::new("escape", Back, Some("SpikeInput")),
                KeyBinding::new("f10", MenuToggle, None),
                KeyBinding::new("f10", MenuToggle, Some("SpikeInput")),
                KeyBinding::new("down", MenuDown, Some("SpikeInput")),
                KeyBinding::new("up", MenuUp, Some("SpikeInput")),
                KeyBinding::new("enter", Activate, None),
                KeyBinding::new("enter", Activate, Some("SpikeInput")),
                KeyBinding::new("backspace", input::Backspace, Some("SpikeInput")),
                KeyBinding::new("delete", input::Delete, Some("SpikeInput")),
                KeyBinding::new("left", input::Left, Some("SpikeInput")),
                KeyBinding::new("right", input::Right, Some("SpikeInput")),
                KeyBinding::new("alt-left", ModePrev, Some("SpikeInput")),
                KeyBinding::new("alt-right", ModeNext, Some("SpikeInput")),
                KeyBinding::new("home", input::Home, Some("SpikeInput")),
                KeyBinding::new("end", input::End, Some("SpikeInput")),
                KeyBinding::new("ctrl-a", input::SelectAll, Some("SpikeInput")),
                KeyBinding::new("ctrl-v", input::Paste, Some("SpikeInput")),
            ]);
            cx.bind_keys(page_analyze::menu_bindings());
            cx.on_window_closed(|cx, _window_id| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            // The default face ships inside the binary. A failure leaves the
            // system UI font in place and is reported on stderr.
            let bundled_font = match cx
                .text_system()
                .add_fonts(vec![Cow::Borrowed(ui::FONT_BYTES)])
            {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("devsweep: bundled font not registered: {error}");
                    false
                }
            };
            let (width, height) = preview_window_size().unwrap_or((1240.0, 820.0));
            #[cfg(all(windows, test))]
            let (width, height) = {
                let key = if std::env::var_os("DEVSWEEP_NATIVE_TRAY_RECEIPT").is_some() {
                    "DEVSWEEP_TRAY_WINDOW"
                } else {
                    "DEVSWEEP_CONFIRM_WINDOW"
                };
                match std::env::var(key).as_deref() {
                    Ok("720x560") => (720., 560.),
                    Ok("720x820") => (720., 820.),
                    Ok("1240x560") => (1240., 560.),
                    _ => (width, height),
                }
            };
            #[cfg(all(windows, test))]
            let isolated_window =
                session.software_fixture || session.analyze_fixture || review_fixture;
            #[cfg(windows)]
            let isolated_clean = session.isolated_clean_scene();
            #[cfg(all(windows, test))]
            let install_tray = !session.support_fixture;
            #[cfg(all(windows, not(test)))]
            let install_tray = true;
            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(
                            px(ui::WINDOW_MIN_WIDTH),
                            px(ui::WINDOW_MIN_HEIGHT),
                        )),
                        // The application paints an opaque field; no system
                        // backdrop is requested.
                        window_background: gpui::WindowBackgroundAppearance::Opaque,
                        titlebar: Some(TitlebarOptions {
                            title: Some(SharedString::from(WINDOW_TITLE)),
                            // Windows hides the system caption; the top bar
                            // draws it (see `caption_buttons`).
                            appears_transparent: cfg!(windows),
                            ..Default::default()
                        }),
                        app_id: Some("devsweep".to_string()),
                        focus: true,
                        show: true,
                        ..Default::default()
                    },
                    move |window, cx| {
                        // The row search never steals startup focus. Its edits
                        // drive the existing row query through the shell model.
                        let search = cx.new(|cx| {
                            TextInput::new_secondary(
                                cx,
                                copy::clean_search_placeholder(session.locale()),
                                "clean-search-input",
                                accessible_control(session.locale(), AccessibleSlot::CleanSearch),
                            )
                        });
                        let mut session = session;
                        let font_search = cx.new(|cx| {
                            TextInput::new_secondary(
                                cx,
                                copy::pick(
                                    session.locale(),
                                    "Search installed fonts",
                                    "搜索已安装字体",
                                ),
                                "settings-font-search",
                                accessible_control(session.locale(), AccessibleSlot::FontSearch),
                            )
                        });
                        // The window never blocks its UI thread on host reads.
                        #[cfg(windows)]
                        let enable_workers = !isolated_clean && !tray_panel::fixture_enabled();
                        #[cfg(all(windows, test))]
                        let enable_workers = enable_workers && !review_fixture;
                        #[cfg(not(windows))]
                        let enable_workers = true;
                        if enable_workers {
                            session.enable_background_jobs();
                        }
                        let mut material = WindowMaterial::default();
                        material.read_preferences();
                        let view = cx.new(|cx| ShellView {
                            material,
                            bundled_font,
                            focus_handle: cx.focus_handle(),
                            scope_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                            session,
                            save_error: None,
                            search: search.clone(),
                            font_search: font_search.clone(),
                            fonts: crate::fonts::FontCatalogue::default(),
                            analyze_menu: None,
                            analyze_expiry: None,
                            paging: Default::default(),
                            support: page_support::Support::new(cx),
                            was_clean_scanning: false,
                        });
                        let closing_view = view.downgrade();
                        window.on_window_should_close(cx, move |window, cx| {
                            closing_view
                                .update(cx, |this, cx| {
                                    cx.notify();
                                    should_close_main(this, window, cx)
                                })
                                .unwrap_or(true)
                        });
                        view.update(cx, |_view, cx| {
                            cx.observe(&font_search, |this, observed, cx| {
                                this.fonts
                                    .set_query(observed.read(cx).content().to_string());
                                cx.notify();
                            })
                            .detach();
                            // A keyboard click can remove the focused control
                            // (a page change). Nothing focused would strand
                            // every chord, so focus falls back to the shell.
                            cx.observe_window_appearance(window, |this, _, cx| {
                                this.material.read_preferences();
                                cx.notify();
                            })
                            .detach();
                            cx.observe_window_activation(window, |this, _, cx| {
                                if this.session.clean_workbench().phase() == CleanPhase::Scanning
                                    && this.session.shell().surface() == Surface::Mode
                                    && this.session.shell().mode() == Mode::Clean
                                    && !this.session.clean_ai().open()
                                {
                                    cx.notify();
                                }
                            })
                            .detach();
                            cx.on_focus_lost(window, |this, window, cx| {
                                if window.focused(cx).is_none() {
                                    if this.session.shell().surface() == Surface::Mode {
                                        window.focus(&this.focus_handle, cx);
                                    } else {
                                        window.focus(&this.support.back, cx);
                                    }
                                }
                            })
                            .detach();
                            cx.observe(&search, |this, observed, cx| {
                                let query = observed.read(cx).content();
                                if query == this.session.search_query() {
                                    return;
                                }
                                if let Some(scroll) =
                                    this.support.scroll(this.session.shell().surface())
                                {
                                    scroll.set_offset(Default::default());
                                }
                                this.session.set_search_query(query.to_owned());
                                cx.notify();
                            })
                            .detach();
                        });
                        view
                    },
                )
                .expect("open native window");
            window
                .update(cx, |view, window, cx| {
                    // The titlebar and taskbar read these HICONs from the real
                    // HWND; the handles are kept alive by `window_icons`.
                    #[cfg(windows)]
                    let _ = window_icons.apply(window);
                    // The shell owns startup chords; Tab reaches actual controls.
                    window.focus(&view.focus_handle, cx);
                    cx.activate(true);
                })
                .expect("focus shell");
            #[cfg(all(windows, test))]
            if isolated_window {
                cx.on_window_closed(move |cx, id| {
                    if window.window_id() == id {
                        cx.quit();
                    }
                })
                .detach();
                return;
            }
            #[cfg(windows)]
            if install_tray && !isolated_clean {
                tray_panel::install(window, cx);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy::Locale;
    use crate::preferences::DesktopMotion;
    use crate::shell::NavKey;
    use devsweep_core::{
        ai::{AiError, AiExecuteReportV1, AiExit},
        optimize::PrecheckReason,
        software::{AdapterOutcome, SoftwareExecutionOutcome, SoftwarePlanError},
    };

    #[test]
    fn system_preferences_pick_the_paper_opacity_and_the_contrast_palette() {
        let mut material = WindowMaterial::default();
        assert!(!material.client_area_animation);
        assert_eq!(material.theme(DesktopTheme::Light), ui::LIGHT);
        assert!(material.theme(DesktopTheme::Light).sheet.alpha < 1.0);
        material.reduce_transparency = true;
        let solid = material.theme(DesktopTheme::Dark);
        assert_eq!(solid.sheet.rgb, ui::DARK.sheet_solid.rgb);
        assert_eq!(solid.sheet.alpha, 1.0);
        assert_eq!(solid.field_start, ui::DARK.field_start);
        material.high_contrast = true;
        assert_eq!(material.theme(DesktopTheme::Light), ui::HIGH_CONTRAST);
    }

    #[test]
    fn client_area_animation_query_falls_back_statically_on_failure() {
        assert!(!client_area_animation_from_query(None));
        assert!(!client_area_animation_from_query(Some(false)));
        assert!(client_area_animation_from_query(Some(true)));
    }

    /// The window is opaque and no platform backdrop is requested: the field
    /// is the application's own paint (bahayonghang/devsweep#6).
    #[test]
    fn the_window_requests_no_system_backdrop() {
        let source = crate::source_lf(include_str!("view.rs"));
        let production = source.split("#[cfg(test)]\nmod tests").next().unwrap();
        assert!(production.contains("WindowBackgroundAppearance::Opaque"));
        for forbidden in [
            "try_enable_window_blur",
            "WindowBackgroundAppearance::Blurred",
            "WindowBackgroundAppearance::Transparent",
            "MicaBackdrop",
            "set_background_appearance",
        ] {
            assert!(!production.contains(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn titlebar_theme_toggles_from_every_supported_palette() {
        use DesktopTheme::*;
        let mut session = Session::unbacked();
        session.open_settings();
        for (current, first, second) in [
            (Dark, Light, Dark),
            (Light, Dark, Light),
            (CatppuccinLatte, Dark, Light),
            (CatppuccinMocha, Light, Dark),
            (Codex, Light, Dark),
            (Claude, Light, Dark),
        ] {
            session.set_theme(current);
            toggle_titlebar_theme(&mut session, true);
            assert_eq!(session.theme(), first);
            assert!(Theme::for_preferences(session.theme(), true, true).high_contrast);
            toggle_titlebar_theme(&mut session, false);
            assert_eq!(session.theme(), second);
            assert_eq!(session.shell().surface(), Surface::Settings);
        }
        // `system` leaves for the opposite of the Windows app mode in effect.
        for (system_dark, first) in [(true, Light), (false, Dark)] {
            session.set_theme(System);
            toggle_titlebar_theme(&mut session, system_dark);
            assert_eq!(session.theme(), first);
        }
    }

    #[test]
    fn system_theme_follows_the_windows_app_mode() {
        assert_eq!(
            Theme::for_preferences(DesktopTheme::System, true, false),
            ui::DARK
        );
        assert_eq!(
            Theme::for_preferences(DesktopTheme::System, false, false),
            ui::LIGHT
        );
        // The stored palettes do not depend on the system mode.
        for system_dark in [true, false] {
            assert_eq!(
                Theme::for_preferences(DesktopTheme::Light, system_dark, false),
                ui::LIGHT
            );
            assert_eq!(
                Theme::for_preferences(DesktopTheme::Dark, system_dark, false),
                ui::DARK
            );
            assert_eq!(
                Theme::for_preferences(DesktopTheme::System, system_dark, true),
                ui::HIGH_CONTRAST
            );
        }
    }

    #[test]
    fn titlebar_theme_previews_without_committing_other_drafts() {
        use crate::preferences::PreferenceFiles;
        use std::{fs, time::SystemTime};

        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "devsweep-gpui-titlebar-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let files = PreferenceFiles::new(root.join("settings"), root.join("protected-paths.json"));
        let mut session = Session::launch(files.clone());
        session.set_text_scale(125);
        session.set_locale(Locale::ZhCn);
        toggle_titlebar_theme(&mut session, true);
        assert!(session.settings_dirty());
        assert_eq!(session.theme(), DesktopTheme::Light);
        assert_eq!(session.text_scale(), 125);
        assert_eq!(session.locale(), Locale::ZhCn);
        let reopened = Session::launch(files.clone());
        assert_eq!(reopened.theme(), DesktopTheme::Dark);
        assert_eq!(reopened.text_scale(), 100);
        assert!(!files.settings_dir.exists());
        assert!(session.save_settings().unwrap());
        let saved = Session::launch(files);
        assert_eq!(saved.theme(), DesktopTheme::Light);
        assert_eq!(saved.text_scale(), 125);
        assert_eq!(saved.locale(), Locale::ZhCn);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn settings_button_reopens_the_same_surface_and_returns_to_each_mode() {
        let mut session = Session::unbacked();
        for mode in Mode::ORDER {
            session.show_mode(mode);
            session.toggle_menu();
            session.open_settings();
            session.set_text_scale(125);
            session.open_settings();
            assert_eq!(session.shell().surface(), Surface::Settings);
            assert!(!session.shell().menu_open());
            assert!(!session.screen_covered());
            assert_eq!(session.text_scale(), 125);
            session.apply_key(NavKey::Escape);
            assert_eq!(session.shell().surface(), Surface::Mode);
            assert_eq!(session.shell().mode(), mode);
        }
        session.show_mode(Mode::Clean);
        assert!(session.clean_ai_open());
        session.open_settings();
        session.apply_key(NavKey::Escape);
        assert_eq!(session.shell().surface(), Surface::Mode);
        assert!(session.clean_ai().open());
        session.apply_key(NavKey::Escape);
        assert!(!session.clean_ai().open());
    }

    #[test]
    fn clean_screen_escape_restores_the_covered_mode_and_surface() {
        let mut session = Session::unbacked();
        session.show_mode(Mode::Software);
        session.open_settings();
        session.begin_clean_screen();
        assert!(session.screen_covered());
        assert!(!session.input_locked());
        session.apply_key(NavKey::Right);
        session.apply_key(NavKey::Escape);
        assert!(!session.screen_covered());
        assert_eq!(session.shell().mode(), Mode::Software);
        assert_eq!(session.shell().surface(), Surface::Settings);
    }

    #[test]
    fn light_theme_canvas_is_not_dark() {
        let light = Theme::for_preferences(DesktopTheme::Light, false, false);
        let dark = Theme::for_preferences(DesktopTheme::Dark, false, false);
        assert_ne!(light.field_start, dark.field_start);
        assert_ne!(light.ink, dark.ink);
        assert_eq!(light, ui::LIGHT);
        assert!(!light.dark);
    }

    #[test]
    fn high_contrast_palette_is_distinct() {
        let high_dark = Theme::for_preferences(DesktopTheme::Dark, false, true);
        let high_light = Theme::for_preferences(DesktopTheme::Light, false, true);
        let dark = Theme::for_preferences(DesktopTheme::Dark, false, false);
        let light = Theme::for_preferences(DesktopTheme::Light, false, false);

        assert_eq!(high_dark, ui::HIGH_CONTRAST);
        assert_eq!(high_dark, high_light);
        assert_ne!(high_dark, dark);
        assert_ne!(high_dark, light);
        assert_ne!(dark, light);
        // Every themed system tone stays distinct from the high-contrast field.
        for tone in [Tone::Success, Tone::Warning, Tone::Danger, Tone::Info] {
            assert_ne!(high_dark.tone(tone), high_dark.field_start);
        }
    }

    #[test]
    fn c10_ac4_packaged_icon_and_copy_are_offline() {
        let icon = PackagedAssets.load(ICON_NAME).unwrap().expect("icon");
        assert!(icon.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(PackagedAssets.load("mole-planet.png").unwrap().is_none());
        let listed = PackagedAssets.list("").unwrap();
        assert_eq!(
            &listed[..3],
            &[
                SharedString::from(ICON_NAME),
                SharedString::from(COPY_NAME),
                SharedString::from(EARTH_NAME)
            ]
        );
        // Everything else is an original packaged stroke icon.
        for extra in &listed[3..] {
            assert!(
                extra.starts_with("icons/") && extra.ends_with(".svg"),
                "{extra}"
            );
            assert!(PackagedAssets.load(extra).unwrap().is_some(), "{extra}");
        }
        assert_eq!(listed.len(), 3 + ui::ICONS.len());
        // The landing still is the repository's licensed Earth image, not a
        // newly fetched asset. The packaged bytes must match the hash pinned in
        // THIRD_PARTY_NOTICES.txt (the constant in this file documents the same
        // hash), and it is a single still frame: the render path
        // paints it with `img` and never requests an animation frame.
        let earth = PackagedAssets
            .load(EARTH_NAME)
            .unwrap()
            .expect("earth still");
        assert!(earth.starts_with(b"\x89PNG\r\n\x1a\n"));
        let earth_hash = {
            use sha2::{Digest, Sha256};
            let digest = Sha256::digest(earth.as_ref());
            digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            earth_hash, "1826f0bd821a838717f4cd8756d3fa50c85ada38395f8a8bfaa638e0620cfe18",
            "packaged Earth still must match the hash pinned in THIRD_PARTY_NOTICES.txt"
        );
        assert!(!earth.is_empty());
        let view_source = crate::source_lf(include_str!("view.rs"));
        assert!(
            view_source.contains("desktop-gpui/THIRD_PARTY_NOTICES.txt"),
            "the earth-still provenance must stay documented in view.rs"
        );
        let notices = include_str!("../THIRD_PARTY_NOTICES.txt");
        assert!(
            notices.contains(&earth_hash),
            "THIRD_PARTY_NOTICES.txt must pin the packaged Earth still"
        );
        let copy_bytes = PackagedAssets.load(COPY_NAME).unwrap().expect("copy");
        let packaged_copy = std::str::from_utf8(copy_bytes.as_ref()).unwrap();
        assert!(packaged_copy.contains("Clean, Software, Optimize, Analyze, Status"));
        assert!(packaged_copy.contains("清理、软件、优化、分析、状态"));
        assert!(packaged_copy.contains("清理只来自已保存的预览计划"));
        assert!(packaged_copy.contains("No asset conversion"));
        assert!(packaged_copy.contains("existing DevSweep master PNG"));
        assert!(!packaged_copy.contains("http://"));
        assert!(!packaged_copy.contains("https://"));
        assert!(!packaged_copy.to_ascii_lowercase().contains("mole"));
    }

    #[test]
    fn workbench_notices_render_in_panel_lines() {
        let mut session = Session::unbacked();
        assert_eq!(session.locale(), Locale::En);
        session.show_mode(Mode::Software);

        let selection_id = "selection-42";
        let notices = [
            WorkbenchNotice::from_software_adapter(AdapterOutcome::Unfinished)
                .expect("unfinished adapter is provider UI pending"),
            WorkbenchNotice::from_precheck_reason(PrecheckReason::UacDeclined)
                .expect("uac_declined is privilege decline"),
            WorkbenchNotice::from_software_execution(SoftwareExecutionOutcome::RebootRequired)
                .expect("reboot required maps"),
            WorkbenchNotice::from_software_execution(SoftwareExecutionOutcome::Failed)
                .expect("failed uninstall maps"),
            WorkbenchNotice::from_software_plan_error(&SoftwarePlanError::StaleSelection(
                selection_id.to_string(),
            ))
            .expect("stale selection maps"),
        ];
        assert_eq!(PrecheckReason::UacDeclined.code(), "uac_declined");
        assert_eq!(
            WorkbenchNotice::from_software_adapter(AdapterOutcome::Success),
            None,
            "success is not a workbench notice"
        );
        assert_eq!(
            WorkbenchNotice::from_software_execution(SoftwareExecutionOutcome::Removed),
            None,
            "removed is not a workbench notice"
        );

        let en = [
            "The provider UI is still pending.".to_string(),
            "Elevation was declined.".to_string(),
            "A reboot is required.".to_string(),
            "The uninstall failed.".to_string(),
            format!(
                "The selection changed. The previous plan is not confirmed. Selection id: {selection_id}."
            ),
        ];
        let zh = [
            "提供程序界面仍在等待处理。".to_string(),
            "已拒绝提升权限。".to_string(),
            "需要重新启动计算机。".to_string(),
            "卸载失败。".to_string(),
            format!("选择已更改。先前计划未确认。选择标识：{selection_id}。"),
        ];

        session.set_workbench_notice(None);
        let baseline = panel_lines(&session, None);
        for expected in &en {
            assert!(
                !baseline.iter().any(|line| line == expected),
                "no notice must not add {expected}"
            );
        }

        let mut seen_en = Vec::new();
        for (notice, expected) in notices.iter().zip(en.iter()) {
            session.set_workbench_notice(Some(notice.clone()));
            let lines = panel_lines(&session, None);
            assert_eq!(lines.len(), baseline.len() + 1);
            assert!(
                lines.contains(expected),
                "panel_lines missing {expected:?}: {lines:?}"
            );
            assert_eq!(lines.last(), Some(expected));
            let lower = expected.to_ascii_lowercase();
            assert!(!lower.contains("succeed"));
            assert!(!lower.contains("removed"));
            assert!(!lower.contains("uninstalled"));
            seen_en.push(expected.clone());
        }
        assert_distinct(&seen_en);

        session.set_workbench_notice(Some(notices[0].clone()));
        session.show_mode(Mode::Optimize);
        assert!(panel_lines(&session, None).contains(&en[0]));
        session.show_mode(Mode::Clean);
        assert!(!panel_lines(&session, None).contains(&en[0]));
        session.show_mode(Mode::Software);
        assert!(panel_lines(&session, None).contains(&en[0]));

        session.cycle_language();
        assert_eq!(session.locale(), Locale::ZhCn);
        session.set_workbench_notice(None);
        let zh_baseline = panel_lines(&session, None);
        let mut seen_zh = Vec::new();
        for (notice, expected) in notices.iter().zip(zh.iter()) {
            session.set_workbench_notice(Some(notice.clone()));
            let lines = panel_lines(&session, None);
            assert_eq!(lines.len(), zh_baseline.len() + 1);
            assert!(
                lines.contains(expected),
                "panel_lines missing {expected:?}: {lines:?}"
            );
            assert_eq!(lines.last(), Some(expected));
            seen_zh.push(expected.clone());
        }
        assert_distinct(&seen_zh);
        for (english, chinese) in en.iter().zip(zh.iter()) {
            assert_ne!(english, chinese);
        }

        session.set_workbench_notice(None);
        assert_eq!(panel_lines(&session, None), zh_baseline);
    }

    #[test]
    fn clean_outcome_lines_render_in_panel_lines() {
        let mut session = Session::unbacked();
        assert_eq!(session.locale(), Locale::En);
        session.show_mode(Mode::Clean);

        let unavailable = CleanOutcomeNotice::from_ai_error(&AiError {
            exit: AiExit::Unavailable,
            code: "source_unavailable",
            message: "AI home is absent".to_string(),
        })
        .expect("source_unavailable is unavailable");
        let empty = CleanOutcomeNotice::Empty;
        let partial = CleanOutcomeNotice::from_ai_error(&AiError {
            exit: AiExit::Partial,
            code: "incomplete_observation",
            message: "session enumeration stopped at the bound".to_string(),
        })
        .expect("partial exit is partial");
        let failed = CleanOutcomeNotice::from_ai_error(&AiError {
            exit: AiExit::Failed,
            code: "execute_failed",
            message: "AI execute failed".to_string(),
        })
        .expect("failed exit is failed");
        let canceled = CleanOutcomeNotice::from_ai_error(&AiError {
            exit: AiExit::Canceled,
            code: "canceled",
            message: "canceled before dispatch".to_string(),
        })
        .expect("canceled is canceled");
        let stale = CleanOutcomeNotice::from_ai_error(&AiError {
            exit: AiExit::Stale,
            code: "stale_confirmation",
            message: "the live AI identity does not match the preview digest".to_string(),
        })
        .expect("stale_confirmation is stale preview");
        let confirmation = CleanOutcomeNotice::from_ai_error(&AiError {
            exit: AiExit::Usage,
            code: "confirmation_required",
            message: "AI execute requires confirmation".to_string(),
        })
        .expect("confirmation_required is confirmation required");
        let trash = CleanOutcomeNotice::from_ai_execute_report(&AiExecuteReportV1 {
            schema: "devsweep.ai.execute.v1".to_string(),
            version: 1,
            outcome: "succeeded".to_string(),
            bundle_ids: vec!["bundle-1".to_string()],
            moved: vec!["target-1".to_string()],
            code: None,
        })
        .expect("succeeded with moved is trash reported");
        let mixed = CleanOutcomeNotice::from_ai_execute_report(&AiExecuteReportV1 {
            schema: "devsweep.ai.execute.v1".to_string(),
            version: 1,
            outcome: "partial".to_string(),
            bundle_ids: vec!["bundle-1".to_string()],
            moved: vec!["target-1".to_string()],
            code: None,
        })
        .expect("partial with moved is mixed");
        assert_eq!(mixed, CleanOutcomeNotice::Mixed);
        assert_eq!(
            CleanOutcomeNotice::from_ai_error(&AiError {
                exit: AiExit::Usage,
                code: "confirmation_required",
                message: "AI execute requires confirmation".to_string(),
            }),
            Some(CleanOutcomeNotice::ConfirmationRequired)
        );
        assert_eq!(stale, CleanOutcomeNotice::StalePreview);
        assert_eq!(
            CleanOutcomeNotice::from_ai_execute_report(&AiExecuteReportV1 {
                schema: "devsweep.ai.execute.v1".to_string(),
                version: 1,
                outcome: "succeeded".to_string(),
                bundle_ids: Vec::new(),
                moved: Vec::new(),
                code: None,
            }),
            None,
            "success with no moved list is not a Clean outcome notice"
        );

        let notices = [
            unavailable,
            empty,
            partial,
            failed,
            canceled,
            stale,
            confirmation,
            trash,
            mixed,
        ];
        let en = [
            "The source is unavailable.".to_string(),
            "There is nothing to clean.".to_string(),
            "The result is partial.".to_string(),
            "The clean failed.".to_string(),
            "The clean was canceled.".to_string(),
            "The preview digest is stale.".to_string(),
            "Confirmation is required.".to_string(),
            "The move was recorded.".to_string(),
            "Some targets moved and some did not.".to_string(),
        ];
        let zh = [
            "来源不可用。".to_string(),
            "没有可清理的内容。".to_string(),
            "结果为部分完成。".to_string(),
            "清理失败。".to_string(),
            "清理已取消。".to_string(),
            "预览摘要已过期。".to_string(),
            "需要确认。".to_string(),
            "已记录移动结果。".to_string(),
            "部分目标已移出，部分目标未移出。".to_string(),
        ];

        session.set_clean_outcome(None);
        let baseline = panel_lines(&session, None);
        for expected in &en {
            assert!(
                !baseline.iter().any(|line| line == expected),
                "no notice must not add {expected}"
            );
        }

        let mut seen_en = Vec::new();
        for (notice, expected) in notices.iter().zip(en.iter()) {
            session.set_clean_outcome(Some(*notice));
            let lines = panel_lines(&session, None);
            assert_eq!(lines.len(), baseline.len() + 1);
            assert_eq!(
                lines.iter().filter(|line| *line == expected).count(),
                1,
                "panel_lines must add exactly one {expected:?}: {lines:?}"
            );
            assert_eq!(lines.last(), Some(expected));
            let lower = expected.to_ascii_lowercase();
            assert!(!lower.contains("succeed"));
            seen_en.push(expected.clone());
        }
        for (index, line) in seen_en.iter().enumerate() {
            assert_eq!(
                seen_en.iter().filter(|other| *other == line).count(),
                1,
                "duplicate English notice line at {index}: {line}"
            );
        }
        assert_eq!(seen_en.len(), 9);
        assert!(
            !en[7].contains("Recycle Bin") && !en[7].contains("回收站"),
            "trash-reported English must not name the Recycle Bin: {}",
            en[7]
        );
        assert!(
            !en[8].contains("Recycle Bin") && !en[8].contains("回收站"),
            "mixed English must not name the Recycle Bin: {}",
            en[8]
        );

        session.cycle_language();
        assert_eq!(session.locale(), Locale::ZhCn);
        session.set_clean_outcome(None);
        let zh_baseline = panel_lines(&session, None);
        let mut seen_zh = Vec::new();
        for (notice, expected) in notices.iter().zip(zh.iter()) {
            session.set_clean_outcome(Some(*notice));
            let lines = panel_lines(&session, None);
            assert_eq!(lines.len(), zh_baseline.len() + 1);
            assert_eq!(
                lines.iter().filter(|line| *line == expected).count(),
                1,
                "panel_lines missing {expected:?}: {lines:?}"
            );
            assert_eq!(lines.last(), Some(expected));
            assert!(!expected.contains("成功"));
            seen_zh.push(expected.clone());
        }
        for (index, line) in seen_zh.iter().enumerate() {
            assert_eq!(
                seen_zh.iter().filter(|other| *other == line).count(),
                1,
                "duplicate Chinese notice line at {index}: {line}"
            );
        }
        assert_eq!(seen_zh.len(), 9);
        for (english, chinese) in en.iter().zip(zh.iter()) {
            assert_ne!(english, chinese);
        }
        assert!(
            !zh[7].contains("Recycle Bin") && !zh[7].contains("回收站"),
            "trash-reported Chinese must not name the Recycle Bin: {}",
            zh[7]
        );
        assert!(
            !zh[8].contains("Recycle Bin") && !zh[8].contains("回收站"),
            "mixed Chinese must not name the Recycle Bin: {}",
            zh[8]
        );

        session.set_clean_outcome(None);
        assert_eq!(panel_lines(&session, None), zh_baseline);
    }

    #[test]
    fn mixed_execute_report_is_not_trash_reported() {
        fn execute_report(outcome: &str) -> AiExecuteReportV1 {
            AiExecuteReportV1 {
                schema: "devsweep.ai.execute.v1".to_string(),
                version: 1,
                outcome: outcome.to_string(),
                bundle_ids: Vec::new(),
                moved: vec!["target-1".to_string()],
                code: None,
            }
        }

        let mut session = Session::unbacked();
        session.show_mode(Mode::Clean);

        let mixed = CleanOutcomeNotice::from_ai_execute_report(&execute_report("partial"))
            .expect("partial with one moved id maps");
        assert_eq!(mixed, CleanOutcomeNotice::Mixed);
        session.set_clean_outcome(Some(mixed));
        let mixed_line = panel_lines(&session, None)
            .pop()
            .expect("Clean panel has a mixed line");
        assert_eq!(mixed_line, "Some targets moved and some did not.");
        assert_ne!(mixed_line, copy::clean_outcome_trash_reported(Locale::En));

        let trash = CleanOutcomeNotice::from_ai_execute_report(&execute_report("succeeded"))
            .expect("succeeded with one moved id maps");
        assert_eq!(trash, CleanOutcomeNotice::TrashReported);
        session.set_clean_outcome(Some(trash));
        let trash_line = panel_lines(&session, None)
            .pop()
            .expect("Clean panel has a trash-reported line");

        let failed = CleanOutcomeNotice::from_ai_execute_report(&execute_report("failed"))
            .expect("failed with one moved id maps");
        assert_eq!(failed, CleanOutcomeNotice::Failed);
        session.set_clean_outcome(Some(failed));
        let failed_line = panel_lines(&session, None)
            .pop()
            .expect("Clean panel has a failed line");

        for line in [&mixed_line, &trash_line, &failed_line] {
            let lower = line.to_ascii_lowercase();
            assert!(
                !lower.contains("recycle bin was emptied"),
                "must not say the Recycle Bin was emptied: {line}"
            );
            assert!(
                !(lower.contains("recycle bin") && lower.contains("emptied")),
                "must not say the Recycle Bin was emptied: {line}"
            );
        }
    }

    #[test]
    fn selected_clean_row_is_marked_in_panel_lines() {
        let mut session = Session::unbacked();
        session.set_row_ids(Mode::Clean, vec!["row-a".to_string(), "row-b".to_string()]);
        session.apply_key(NavKey::RowDown);
        let lines = panel_lines(&session, None);
        assert!(
            lines.iter().any(|line| line == "> row-a"),
            "first RowDown must mark row-a: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line == "row-b"),
            "row-b stays unmarked: {lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line == "> row-b"),
            "row-b must not be marked: {lines:?}"
        );

        session.apply_key(NavKey::RowDown);
        let lines = panel_lines(&session, None);
        assert!(
            lines.iter().any(|line| line == "row-a"),
            "row-a is unmarked after second RowDown: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line == "> row-b"),
            "second RowDown must mark row-b: {lines:?}"
        );
        assert_eq!(session.shell().mode(), Mode::Clean);
    }

    #[test]
    fn software_status_announces_worker_start_failure_and_retry() {
        use crate::shell::{BackgroundJob, JobResult};
        use crate::software_review::SoftwareHostLoad;

        // Observe what the production page hands to GPUI without opening a native window.
        #[derive(Default)]
        struct StatusNode {
            interaction: gpui::Interactivity,
            role: Option<gpui::Role>,
            label: Option<SharedString>,
            id: Option<SharedString>,
        }
        impl gpui::InteractiveElement for StatusNode {
            fn interactivity(&mut self) -> &mut gpui::Interactivity {
                &mut self.interaction
            }
        }
        impl gpui::StatefulInteractiveElement for StatusNode {
            fn role(mut self, role: gpui::Role) -> Self {
                self.role = Some(role);
                self
            }
            fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
                self.label = Some(label.into());
                self
            }
            fn accessibility_id(mut self, id: impl Into<SharedString>) -> Self {
                self.id = Some(id.into());
                self
            }
        }

        let announced = |session: &Session| {
            let loading = session.software_review().loading() || session.host_action_busy();
            let text = page_workbench::software_status(session, loading);
            let node = page_status_access(StatusNode::default(), Some(&text.into()), None);
            let name = node.label.expect("the status must have an accessible name");
            assert_eq!(node.role, Some(gpui::Role::Status));
            assert_eq!(node.id.as_deref(), Some("page-status"));
            name
        };
        for (locale, failure, ready) in [
            (
                Locale::En,
                "The task could not start. No action was dispatched.",
                "1 item",
            ),
            (Locale::ZhCn, "任务未能启动，未派发操作。", "共 1 项"),
        ] {
            let mut session = Session::unbacked();
            session.set_locale(locale);
            session.enable_background_jobs();
            session.show_mode(Mode::Software);
            session.refuse_worker_start();
            session.dispatch_queued();
            assert_eq!(announced(&session).as_ref(), failure);
            session.software_refresh();
            assert_eq!(
                announced(&session).as_ref(),
                copy::software_loading(locale, "uninstall")
            );
            let retry = session.take_jobs().pop().unwrap();
            let BackgroundJob::SoftwareHost { generation, .. } = retry else {
                panic!("expected a software inventory retry")
            };
            let rows = serde_json::from_str(include_str!(
                "../../crates/devsweep-core/tests/fixtures/software/inventory-evidence.json"
            ))
            .unwrap();
            assert!(session.apply_job(JobResult::SoftwareHost {
                generation,
                load: Some(SoftwareHostLoad::Inventory(Ok(rows))),
            }));
            assert_eq!(announced(&session).as_ref(), ready);
        }
    }

    #[test]
    fn accessible_control_ids_and_labels() {
        let english_clean = accessible_control(Locale::En, AccessibleSlot::Mode(Mode::Clean));
        assert_eq!(english_clean.id, "mode-clean");
        assert_eq!(english_clean.label, "Clean");

        let chinese_clean = accessible_control(Locale::ZhCn, AccessibleSlot::Mode(Mode::Clean));
        assert_eq!(chinese_clean.id, "mode-clean");
        assert_eq!(chinese_clean.label, "清理");

        let shell = accessible_control(Locale::En, AccessibleSlot::Shell);
        assert_eq!(shell.id, "shell-root");
        assert_eq!(shell.label, "DevSweep");

        let search = accessible_control(Locale::En, AccessibleSlot::CleanSearch);
        assert_eq!(search.id, "clean-search-input");
        assert_eq!(search.label, copy::clean_search_placeholder(Locale::En));
    }

    #[test]
    fn interactive_rows_use_their_row_text_as_accessible_names() {
        // The designed rows paint structured cells, but their accessible name
        // stays the full row line (selection, rebuild cost, protection, ignore,
        // confidence), so UIA and the text projection read the same facts.
        let source = crate::source_lf(include_str!("view/page_clean.rs"));
        let row = source
            .find("fn clean_row(")
            .expect("the Clean row builder must exist");
        let snippet = &source[row..];
        let text = snippet
            .find("crate::clean_workbench::row_text(")
            .expect("the row name must come from row_text");
        let aria = snippet
            .find(".aria_label(SharedString::from(text))")
            .expect("the row must use that text as its accessible name");
        let list_item = crate::source_lf(include_str!("ui.rs"))
            .find(".role(gpui::Role::ListItem)")
            .expect("list rows must keep Role::ListItem");
        assert!(text < aria);
        assert!(list_item > 0);
        let ai = crate::source_lf(include_str!("view/page_clean.rs"));
        assert!(ai.contains("let text = view.row_text(locale, id, focused)"));
    }

    #[test]
    fn uia_can_open_process_explanations_the_menu_and_uninstall() {
        // Role::Row is a UIA DataItem. aria-selected suppresses Invoke, and a
        // DataItem does not expose SelectionItem, so the row would have no
        // action. Click stays on the row and still opens the local explanation.
        let status = crate::source_lf(include_str!("view/page_status.rs"));
        let processes = status
            .split_once("fn status_processes(")
            .expect("process table")
            .1
            .split_once("fn status_process_detail(")
            .expect("detail follows the table")
            .0;
        assert!(processes.contains(".role(gpui::Role::Row)"));
        assert!(processes.contains("AccessibleAction::Click"));
        assert!(processes.contains("status_toggle_process"));
        assert!(processes.contains("status-process-"));
        assert!(
            !processes.contains("aria_selected"),
            "a selected DataItem exposes neither Invoke nor SelectionItem"
        );

        // The beaver exposes ExpandCollapse, which GPUI does not route to
        // on_click. Settings is a menu item. English and 简体中文 are menu
        // items too, without aria-selected, so Invoke stays available.
        let view = crate::source_lf(include_str!("view.rs"));
        let bar = view
            .split_once("fn top_bar(")
            .expect("top bar")
            .1
            .split_once("fn brand_menu(")
            .expect("brand menu follows")
            .0;
        assert!(bar.contains("AccessibleAction::Expand"));
        assert!(bar.contains("AccessibleAction::Collapse"));
        let menu = view
            .split_once("fn brand_menu(")
            .expect("brand menu")
            .1
            .split_once("fn page(")
            .expect("page follows the menu")
            .0;
        assert!(view.contains("Surface::Settings => \"menu-settings\""));
        assert!(menu.contains("surface_element_id(item)"));
        assert!(menu.contains("open_menu_item"));
        assert!(menu.contains("\"menu-language-en\""));
        assert!(menu.contains("\"menu-language-zh\""));
        assert!(menu.contains("\"简体中文\""));
        assert!(menu.contains("Role::MenuItem"));
        assert!(menu.contains("AccessibleAction::Click"));
        let languages = menu
            .split_once("fn menu_language_rows(")
            .expect("language rows")
            .1;
        assert!(
            !languages.contains("aria_selected"),
            "a selected menu item would hide Invoke"
        );
        assert!(
            !languages.contains("toggle_menu"),
            "switching language must leave the menu item mounted"
        );

        // Tabs own segment navigation; obsolete UIA handles must be reacquired.
        let work = crate::source_lf(include_str!("view/page_workbench.rs"));
        let page = work
            .split_once("fn software_page(")
            .unwrap()
            .1
            .split_once("fn software_review_card(")
            .unwrap()
            .0;
        assert!(!page.contains("software_landing"));
        assert!(!page.contains("software-card-uninstall"));
        assert!(!page.contains("software-close-segment"));
        assert!(page.contains("software-segment-{id}"));
        assert!(page.contains(".accessibility_id(id)"));
        assert!(page.contains("AccessibleAction::Click"));
    }

    #[test]
    fn alt_down_moves_clean_selection_without_changing_mode() {
        let source = crate::source_lf(include_str!("view.rs"));
        assert!(
            source.contains(r#"KeyBinding::new("alt-down", RowDown, None)"#),
            "alt-down must bind RowDown with context None"
        );

        let mut session = Session::unbacked();
        session.set_row_ids(
            Mode::Clean,
            vec![
                "clean-0".to_string(),
                "clean-1".to_string(),
                "clean-2".to_string(),
            ],
        );
        session.apply_key(NavKey::RowDown);
        session.apply_key(NavKey::RowDown);
        assert_eq!(session.shell().selection(Mode::Clean), Some("clean-1"));
        assert_eq!(session.shell().mode(), Mode::Clean);
        session.apply_key(NavKey::Down);
        assert_eq!(session.shell().mode(), Mode::Software);
    }

    #[test]
    fn the_windows_binary_reserves_a_main_thread_stack_for_debug_frames() {
        // GPUI renders on the main thread. A debug build overflowed the 1 MiB
        // Windows default (silent freeze, then exit), so the bin reserves 8 MiB.
        let build = crate::source_lf(include_str!("../build.rs"));
        assert!(build.contains("const MAIN_STACK_BYTES: u64 = 8 * 1024 * 1024;"));
        assert!(build.contains("/STACK:{MAIN_STACK_BYTES}"));
        assert!(build.contains("cargo:rustc-link-arg-bins="));
        // Debug builds keep a console so the overflow or panic is visible.
        let main = crate::source_lf(include_str!("main.rs"));
        assert!(
            main.contains(r#"#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]"#)
        );
        assert!(main.contains("install_crash_log();"));
    }

    /// Source guard for the type, radius and spacing scales
    /// (`desktop-gpui/DESIGN.md`, "Type" and "Layout").
    ///
    /// Checked, in the production part of `view.rs` (everything before its
    /// test module) and in every `view/page_*.rs`, with whitespace removed:
    /// - `.text_size(...)` names a `ui::TYPE_` token and takes no `rems(` or
    ///   `px(` literal, so a local bound to a literal does not pass;
    /// - `.rounded(...)` and its per-corner forms name a `ui::RADIUS_` token
    ///   and take no `rems(` or `px(` literal, and the only shorthand radius
    ///   is `rounded_full`;
    /// - `gap`, padding and margin setters (`gap`, `gap_x`, `gap_y`, `p`,
    ///   `px`, `py`, `pt`, `pb`, `pl`, `pr`, `m`, `mx`, `my`, `mt`, `mb`,
    ///   `ml`, `mr`) take only `ui::SPACE_1` to `ui::SPACE_6`, optionally
    ///   chosen by a condition;
    /// - no numbered shorthand such as `gap_2()`, `p_4()` or `text_sm()`.
    ///
    /// Not checked: element heights, widths, `size`, `min_*`/`max_*`, icon
    /// sizes and absolute offsets (`top`, `left`, `right`, `bottom`), which
    /// remain literals; colour literals; `ui.rs`, which defines the tokens;
    /// and whether a token is the right one for its role.
    #[test]
    fn view_code_uses_only_named_type_radius_and_spacing_tokens() {
        const SPACING: [&str; 17] = [
            "gap", "gap_x", "gap_y", "p", "px", "py", "pt", "pb", "pl", "pr", "m", "mx", "my",
            "mt", "mb", "ml", "mr",
        ];
        const TEXT_SHORTHAND: [&str; 7] = ["xs", "sm", "base", "lg", "xl", "2xl", "3xl"];
        /// The argument text of the call whose opening parenthesis ends `at`.
        fn argument(source: &str, at: usize) -> &str {
            let mut depth = 1;
            for (offset, byte) in source.as_bytes()[at..].iter().enumerate() {
                match byte {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    return &source[at..at + offset];
                }
            }
            &source[at..]
        }
        let view = crate::source_lf(include_str!("view.rs"));
        let production = view
            .find("\n#[cfg(test)]\nmod tests {")
            .map(|end| view[..end].to_string())
            .expect("view.rs ends with its test module");
        let files = [
            ("view.rs", production),
            (
                "view/host_review.rs",
                crate::source_lf(include_str!("view/host_review.rs")),
            ),
            (
                "view/page_analyze.rs",
                crate::source_lf(include_str!("view/page_analyze.rs")),
            ),
            (
                "view/page_clean.rs",
                crate::source_lf(include_str!("view/page_clean.rs")),
            ),
            (
                "view/page_status.rs",
                crate::source_lf(include_str!("view/page_status.rs")),
            ),
            (
                "view/page_support.rs",
                crate::source_lf(include_str!("view/page_support.rs")),
            ),
            (
                "view/page_workbench.rs",
                crate::source_lf(include_str!("view/page_workbench.rs")),
            ),
            (
                "view/page_optimize.rs",
                crate::source_lf(include_str!("view/page_optimize.rs")),
            ),
        ];
        let mut faults = Vec::new();
        for (name, source) in files {
            let source: String = source.chars().filter(|c| !c.is_whitespace()).collect();
            for (setter, token) in [
                ("text_size", "ui::TYPE_"),
                ("rounded", "ui::RADIUS_"),
                ("rounded_t", "ui::RADIUS_"),
                ("rounded_b", "ui::RADIUS_"),
                ("rounded_l", "ui::RADIUS_"),
                ("rounded_r", "ui::RADIUS_"),
            ] {
                let call = format!(".{setter}(");
                for (at, _) in source.match_indices(&call) {
                    let value = argument(&source, at + call.len());
                    if value.contains("rems(") || value.contains("px(") || !value.contains(token) {
                        faults.push(format!("{name}: {call}{value})"));
                    }
                }
            }
            for setter in SPACING {
                let call = format!(".{setter}(");
                for (at, _) in source.match_indices(&call) {
                    let value = argument(&source, at + call.len());
                    let mut rest = value.to_string();
                    for step in 1..=6 {
                        rest = rest.replace(&format!("ui::SPACE_{step}"), "");
                    }
                    let literal = rest.contains('(') || rest.bytes().any(|b| b.is_ascii_digit());
                    if literal || rest.len() == value.len() {
                        faults.push(format!("{name}: {call}{value})"));
                    }
                }
                let numbered = format!(".{setter}_");
                for (at, _) in source.match_indices(&numbered) {
                    let next = source.as_bytes().get(at + numbered.len());
                    if next.is_some_and(u8::is_ascii_digit) {
                        faults.push(format!("{name}: numbered shorthand {numbered}"));
                    }
                }
            }
            for (at, _) in source.match_indices(".rounded_") {
                let tail = &source[at + ".rounded_".len()..];
                let per_corner = ["t(", "b(", "l(", "r("].iter().any(|p| tail.starts_with(p));
                if !tail.starts_with("full()") && !per_corner {
                    faults.push(format!("{name}: shorthand radius .rounded_{}", &tail[..4]));
                }
            }
            for size in TEXT_SHORTHAND {
                if source.contains(&format!(".text_{size}()")) {
                    faults.push(format!("{name}: shorthand type size .text_{size}()"));
                }
            }
        }
        assert!(
            faults.is_empty(),
            "off-scale values:\n{}",
            faults.join("\n")
        );
    }

    #[test]
    fn the_top_bar_is_the_title_bar_and_the_os_owns_its_caption_buttons() {
        let source = crate::source_lf(include_str!("view.rs"));
        assert!(source.contains("appears_transparent: cfg!(windows)"));
        assert!(source.contains(".window_control_area(WindowControlArea::Drag)"));
        for area in [
            "WindowControlArea::Min",
            "WindowControlArea::Max",
            "WindowControlArea::Close",
        ] {
            assert!(source.contains(area), "missing caption area: {area}");
        }
        // Controls inside the drag region occlude it, so a click on a tab,
        // the beaver menu, a toggle or a caption button never starts a drag.
        let bar_at = source.find("fn top_bar(").expect("top bar");
        let bar_end = source[bar_at..]
            .find("fn brand_menu(")
            .map(|offset| bar_at + offset)
            .expect("brand menu follows");
        let bar = &source[bar_at..bar_end];
        assert!(
            bar.matches(".occlude()").count() >= 3,
            "beaver, tabs, toggles"
        );
        let captions = &source[source.find("fn caption_buttons(").expect("captions")..];
        assert!(captions.contains(".occlude()"));
        for icon in ["window-min", "window-max", "window-restore"] {
            assert!(
                ui::icon_bytes(&format!("icons/{icon}.svg")).is_some(),
                "{icon}"
            );
        }
    }

    #[test]
    fn mode_tabs_use_real_focus_without_active_descendant_override() {
        let source = crate::source_lf(include_str!("view.rs"));
        let tabs = source
            .split_once("let tabs = Mode::ORDER")
            .expect("mode tab builder")
            .1
            .split_once(".collect::<Vec<_>>()")
            .expect("end of mode tab builder")
            .0;
        assert!(tabs.contains(".role(gpui::Role::Tab)"));
        assert!(tabs.contains(".aria_selected(active)"));
        assert!(tabs.contains(".keyboard_focus(t)"));
        assert!(
            !tabs.contains(".aria_active_descendant()"),
            "a mode tab owns real focus; making it its own active descendant panics in GPUI"
        );
    }

    #[test]
    fn every_clickable_surface_is_a_tab_stop_and_enter_clicks_the_focused_one() {
        let source = crate::source_lf(include_str!("view.rs"));
        for binding in [
            r#"KeyBinding::new("tab", FocusNextControl, None)"#,
            r#"KeyBinding::new("shift-tab", FocusPrevControl, None)"#,
        ] {
            assert!(source.contains(binding), "missing binding: {binding}");
        }
        // Enter and Space yield to GPUI's keyboard click on a focused control.
        assert!(
            source.contains("if self.control_focused(window, cx) {\n            cx.propagate();")
        );
        assert!(source.contains(
            "self.search.focus_handle(cx).is_focused(window) || self.control_focused(window, cx)"
        ));
        // A removed control never strands the keyboard.
        assert!(source.contains("cx.on_focus_lost(window"));

        // The shared builders opt in, so every button, segment and row is
        // reachable; the custom cards and chrome opt in where they are built.
        let ui = crate::source_lf(include_str!("ui.rs"));
        assert!(ui.contains("self.tab_index(0).focus_visible("));
        assert!(
            ui.matches(".keyboard_focus(t)").count() >= 3,
            "button, segment, list_row"
        );
        for (file, text) in [
            ("view.rs", source),
            (
                "host_review.rs",
                crate::source_lf(include_str!("view/host_review.rs")),
            ),
            (
                "page_clean.rs",
                crate::source_lf(include_str!("view/page_clean.rs")),
            ),
            (
                "page_workbench.rs",
                crate::source_lf(include_str!("view/page_workbench.rs")),
            ),
            (
                "page_optimize.rs",
                crate::source_lf(include_str!("view/page_optimize.rs")),
            ),
            (
                "page_analyze.rs",
                crate::source_lf(include_str!("view/page_analyze.rs")),
            ),
        ] {
            let clickable = text.matches(".cursor_pointer()").count();
            let reachable = text.matches(".keyboard_focus(t)").count();
            // Treemap tiles are pointer shortcuts for rows the list already
            // exposes, so they are the only clickables without a tab stop.
            let tiles = text.matches("let mut tile = div()").count();
            assert!(
                reachable + tiles >= clickable,
                "{file}: {clickable} clickables, {reachable} tab stops, {tiles} tiles"
            );
        }

        // Inputs share tab index 0 so the order follows the painted layout.
        let input = crate::source_lf(include_str!("input.rs"));
        assert!(!input.contains(".tab_index(1)") && !input.contains(".tab_index(2)"));
    }

    #[test]
    fn clean_review_keys_preserve_search_and_startup_focuses_the_shell() {
        let source = crate::source_lf(include_str!("view.rs"));
        let run_at = source
            .find("pub fn run(session: Session)")
            .expect("run must own the binding list and startup focus");
        let tests_at = source[run_at..]
            .find("\n#[cfg(test)]\n")
            .map(|offset| run_at + offset)
            .expect("tests follow run");
        let run = &source[run_at..tests_at];
        for binding in [
            r#"KeyBinding::new("space", ToggleRow, Some("SpikeInput"))"#,
            r#"KeyBinding::new("space", ToggleRow, Some("CleanReview"))"#,
            r#"KeyBinding::new("tab", FocusNextControl, None)"#,
            r#"KeyBinding::new("shift-tab", FocusPrevControl, None)"#,
            r#"KeyBinding::new("f7", CycleCleanSort, None)"#,
        ] {
            assert!(run.contains(binding), "missing binding: {binding}");
        }
        assert!(
            run.contains("window.focus(&view.focus_handle, cx)"),
            "startup must focus the shell"
        );
        assert!(
            !run.contains("search.focus_handle"),
            "startup must not focus the search field"
        );

        let session = Session::unbacked();
        assert_eq!(session.shell().mode(), Mode::Clean);
        let hint = copy::clean_keys_hint(Locale::En).to_string();
        assert!(
            panel_lines(&session, None).contains(&hint),
            "the Clean hint must be visible on the mode surface"
        );
    }

    #[test]
    fn mode_chord_routes_to_the_mode_action_while_search_owns_the_caret() {
        let mut session = Session::unbacked();
        assert_eq!(session.shell().mode(), Mode::Clean);

        // The search field's SpikeInput context keeps plain arrows for the caret,
        // so the mode chord must be a different keystroke that still resolves to
        // ModeNext/ModePrev on the shell's dispatch path.
        assert!(
            route_mode_action(&ModeNext, &mut session),
            "ModeNext must be a mode action"
        );
        assert_eq!(session.shell().mode(), Mode::Software);
        assert!(route_mode_action(&ModeNext, &mut session));
        assert_eq!(session.shell().mode(), Mode::Optimize);
        assert!(
            route_mode_action(&ModePrev, &mut session),
            "ModePrev must be a mode action"
        );
        assert_eq!(session.shell().mode(), Mode::Software);
        assert!(route_mode_action(&ModePrev, &mut session));
        assert_eq!(session.shell().mode(), Mode::Clean);

        // An unrelated shell action is not a mode action and must not move mode.
        let before = session.shell().mode();
        assert!(
            !route_mode_action(&MenuToggle, &mut session),
            "MenuToggle must not route as a mode action"
        );
        assert_eq!(session.shell().mode(), before);
        assert!(
            !session.shell().menu_open(),
            "routing must not toggle the menu"
        );
        assert!(!route_mode_action(&RowDown, &mut session));
        assert_eq!(session.shell().mode(), before);
        assert!(!route_mode_action(&Back, &mut session));
        assert_eq!(session.shell().mode(), before);
    }

    #[test]
    fn mode_chords_reach_the_shell_without_a_footer_input() {
        let source = crate::source_lf(include_str!("view.rs"));
        let production = source.split("#[cfg(test)]\nmod tests").next().unwrap();
        for binding in [
            r#"KeyBinding::new("alt-left", ModePrev, None)"#,
            r#"KeyBinding::new("alt-right", ModeNext, None)"#,
            r#"KeyBinding::new("alt-left", ModePrev, Some("SpikeInput"))"#,
            r#"KeyBinding::new("alt-right", ModeNext, Some("SpikeInput"))"#,
            r#"KeyBinding::new("left", input::Left, Some("SpikeInput"))"#,
            r#"KeyBinding::new("right", input::Right, Some("SpikeInput"))"#,
        ] {
            assert!(production.contains(binding), "missing binding: {binding}");
        }
        assert!(!production.contains("self.note"));
        assert!(!production.contains(r#".id("status-bar")"#));
        assert!(production.contains("if window.focused(cx).is_none()"));
        assert!(production.contains("window.focus(&this.focus_handle, cx)"));
        let input = crate::source_lf(include_str!("input.rs"));
        assert!(!input.contains("note-input"));
        let element = input.split(".id(self.element_id)").nth(1).unwrap();
        let handlers = element.split(".on_mouse_down").next().unwrap();
        assert!(!handlers.contains("ModePrev") && !handlers.contains("ModeNext"));
    }

    #[test]
    fn mode_keys_hint_renders_in_every_panel() {
        let mut session = Session::unbacked();
        assert_eq!(session.locale(), Locale::En);
        let hint = copy::mode_keys_hint(Locale::En);
        assert!(hint.contains("Alt+Left"));
        assert!(hint.contains("Alt+Right"));
        for surface in [Surface::Mode, Surface::Settings, Surface::Protection] {
            session.show_mode(Mode::Clean);
            match surface {
                Surface::Mode => {}
                other => {
                    let index = MENU
                        .iter()
                        .position(|item| *item == other)
                        .expect("surface is in MENU");
                    session.toggle_menu();
                    session.open_menu_item(index);
                }
            }
            assert_eq!(session.shell().surface(), surface);
            let lines = panel_lines(&session, None);
            assert_eq!(
                lines.first(),
                Some(&hint.to_string()),
                "the chord hint must lead the {surface:?} panel: {lines:?}"
            );
            assert_eq!(
                lines.iter().filter(|line| *line == hint).count(),
                1,
                "the chord hint must appear once in {surface:?}: {lines:?}"
            );
        }

        session.cycle_language();
        assert_eq!(session.locale(), Locale::ZhCn);
        let zh = copy::mode_keys_hint(Locale::ZhCn);
        assert_ne!(zh, hint);
        assert!(zh.contains("Alt+"));
        assert_eq!(panel_lines(&session, None).first(), Some(&zh.to_string()));
    }

    #[test]
    fn f10_then_enter_opens_reduced_motion_settings() {
        let source = crate::source_lf(include_str!("view.rs"));
        assert!(
            source.contains(r#"KeyBinding::new("f10", MenuToggle, None)"#),
            "f10 must bind MenuToggle with context None"
        );
        assert!(
            source.contains(r#"KeyBinding::new("down", MenuDown, Some("SpikeInput"))"#),
            "down must also bind while search holds SpikeInput focus"
        );
        assert!(
            source.contains(r#"KeyBinding::new("f8", OpenAiReview, Some("SpikeInput"))"#),
            "f8 must open AI review without scanning"
        );
        assert!(
            source.contains(r#"KeyBinding::new("enter", Activate, None)"#),
            "enter must bind Activate with context None"
        );

        let mut session = Session::unbacked();
        session.set_motion(DesktopMotion::Reduced);
        assert_eq!(MENU[0], Surface::Settings);
        session.toggle_menu();
        session.apply_key(NavKey::Enter);
        assert_eq!(session.shell().surface(), Surface::Settings);
        let text = panel_lines(&session, None).join("\n");
        assert!(
            text.to_ascii_lowercase().contains("reduced"),
            "settings panel text must contain reduced: {text}"
        );
    }

    #[test]
    fn found_scan_summary_names_the_disk_map() {
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(vec![
            CleanRow {
                id: "modules".to_string(),
                plan_index: 0,
                rule_id: "node.node_modules".to_string(),
                provider: "node".to_string(),
                scope: crate::clean_workbench::CleanRowScope::Project {
                    root: "C:/work/app".to_string(),
                },
                path: Some("C:/work/app/node_modules".to_string()),
                bytes: 13_800_000_000,
                size_complete: true,
                inspect_only: false,
                occupancy: None,
                ecosystem: devsweep_core::model::Ecosystem::Python,
                kind: devsweep_core::model::TargetKind::ToolCache,
                recycle_eligible: true,
                selected_by_default: false,
            },
            CleanRow {
                id: "target".to_string(),
                plan_index: 1,
                rule_id: "rust.target".to_string(),
                provider: "rust".to_string(),
                scope: crate::clean_workbench::CleanRowScope::Project {
                    root: "C:/work/app".to_string(),
                },
                path: Some("C:/work/app/target".to_string()),
                bytes: 4_400_000_000,
                size_complete: false,
                inspect_only: false,
                occupancy: None,
                ecosystem: devsweep_core::model::Ecosystem::Python,
                kind: devsweep_core::model::TargetKind::ToolCache,
                recycle_eligible: true,
                selected_by_default: true,
            },
        ]);
        let lines = panel_lines(&session, None);
        let summary = lines
            .iter()
            .find(|line| line.starts_with("Disk map:"))
            .expect("disk map summary");
        assert!(summary.contains("2 targets"), "{summary}");
        assert!(summary.contains("1 recommended"), "{summary}");
        assert!(summary.contains("1 to review"), "{summary}");
        assert!(summary.contains("1 size is a lower bound."), "{summary}");
        assert!(lines.iter().any(|line| line.contains("node.node_modules")));
        assert!(lines.iter().any(|line| line.contains("rust.target")));
        session.cycle_language();
        let zh = panel_lines(&session, None)
            .into_iter()
            .find(|line| line.starts_with("磁盘地图"))
            .expect("chinese disk map summary");
        assert!(zh.contains("建议清理"), "{zh}");
        assert!(zh.contains("需要复查"), "{zh}");
    }

    #[test]
    fn clean_group_controls_keep_toggle_semantics_and_fixed_actions() {
        let source = crate::source_lf(include_str!("view/page_clean.rs"));
        let group = source
            .split_once("fn clean_group_header(")
            .unwrap()
            .1
            .split_once("fn clean_row(")
            .unwrap()
            .0;
        assert!(group.contains(".role(gpui::Role::CheckBox)"));
        assert!(group.contains(".aria_toggled(toggled)"));
        assert!(group.contains(".accessibility_id("));
        assert!(group.contains(".on_a11y_action("));
        assert!(group.contains("GroupSelection::Mixed"));
        assert!(!group.contains("aria_selected"));
        assert!(!group.contains("aria_active_descendant"));
        assert!(source.contains("page.child(body).into_any_element(),\n            footer,"));
    }

    #[test]
    fn clean_scan_status_keeps_the_count_when_the_provider_phase_has_no_snapshot() {
        let mut session = Session::unbacked();
        for (locale, projects, global) in [("en", "Project", "Global"), ("zh", "项目", "全局")]
        {
            for (scene, phase) in [("scanning", projects), ("scanning-global", global)] {
                assert!(session.install_clean_review_fixture(&format!("{locale}:{scene}")));
                let status = clean_phase_line(&session).unwrap();
                assert!(status.contains(phase) && status.contains('3'), "{status}");
                assert!(!status.contains('%'));
                assert!(session.clean_workbench().rows().is_empty());
                assert!(
                    session
                        .clean_workbench()
                        .live_preview()
                        .unwrap()
                        .project_groups
                        .iter()
                        .flat_map(|g| &g.items)
                        .any(|item| item
                            .path
                            .as_deref()
                            .is_some_and(|p| p.contains("workspaceworkspace")))
                );
            }
            assert!(session.install_clean_review_fixture(&format!("{locale}:scanning-empty")));
            let empty_status = clean_phase_line(&session).unwrap();
            assert!(empty_status.contains(projects) && empty_status.contains('0'));
            assert!(session.clean_workbench().live_preview().is_none());
            assert!(session.clean_workbench().rows().is_empty());

            assert!(session.install_clean_review_fixture(&format!("{locale}:scanning-canceling")));
            let cancel_status = clean_phase_line(&session).unwrap();
            assert!(session.clean_workbench().scan_cancel_requested());
            assert!(
                cancel_status.contains(copy::clean_scan_canceling(session.locale())),
                "{cancel_status}"
            );
            assert!(session.clean_workbench().rows().is_empty());
        }
    }

    #[test]
    fn clean_map_capacities_preserve_confidence_and_filtered_scope() {
        let mut session = Session::unbacked();
        assert!(session.install_clean_review_fixture("en:review"));
        let rows = map_inputs(&session);
        assert_eq!(map_capacity(&rows, None).bytes, 40960);
        assert_eq!(map_capacity(&rows, None).incomplete, 1);
        assert_eq!(
            map_capacity(&rows, Some(ReviewBand::Recommended)).bytes,
            24576
        );
        assert_eq!(
            map_capacity(&rows, Some(ReviewBand::Recommended)).incomplete,
            1
        );
        assert_eq!(
            map_capacity(&rows, Some(ReviewBand::NotSelectable)).bytes,
            16384
        );
        assert_eq!(
            map_capacity(&rows, Some(ReviewBand::NotSelectable)).incomplete,
            0
        );
        session.set_search_query("fixture-2".to_string());
        let filtered = map_inputs(&session);
        assert_eq!(map_capacity(&filtered, None).bytes, 12288);
        for locale in [copy::Locale::En, copy::Locale::ZhCn] {
            assert!(
                map_capacity(&filtered, None)
                    .label(locale)
                    .contains(copy::pick(locale, "At least", "至少"))
            );
        }
        assert_eq!(session.clean_workbench().capacity().bytes, 40960);
    }

    #[test]
    fn disk_map_summary_does_not_replace_the_outcome_line() {
        let mut session = Session::unbacked();
        session.install_clean_rows_for_test(vec![CleanRow {
            id: "target".to_string(),
            plan_index: 0,
            rule_id: "rust.target".to_string(),
            provider: "rust".to_string(),
            scope: crate::clean_workbench::CleanRowScope::Project {
                root: "C:/work/app".to_string(),
            },
            path: Some("C:/work/app/target".to_string()),
            bytes: 1024,
            size_complete: true,
            inspect_only: false,
            occupancy: None,
            ecosystem: devsweep_core::model::Ecosystem::Python,
            kind: devsweep_core::model::TargetKind::ToolCache,
            recycle_eligible: true,
            selected_by_default: true,
        }]);
        session.set_clean_outcome(Some(CleanOutcomeNotice::StalePreview));
        let lines = panel_lines(&session, None);
        assert!(lines.iter().any(|line| line.starts_with("Disk map:")));
        assert_eq!(
            lines.last().map(String::as_str),
            Some(copy::clean_outcome_stale_preview(Locale::En))
        );
    }

    fn assert_distinct(lines: &[String]) {
        for (index, line) in lines.iter().enumerate() {
            assert_eq!(
                lines.iter().filter(|other| *other == line).count(),
                1,
                "duplicate notice line at {index}: {line}"
            );
        }
        assert_eq!(lines.len(), 5);
    }
}
