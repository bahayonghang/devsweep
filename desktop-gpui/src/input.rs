use std::ops::Range;

use gpui::{
    App, Bounds, Context, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    FocusHandle, Focusable, GlobalElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    PaintQuad, Pixels, ShapedLine, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, actions, div, fill, point, prelude::*, px, relative, rgb, size,
};

use crate::buffer::{BufferError, TextBuffer};
use crate::ui;
use crate::view::AccessibleControl;

actions!(
    spike_input,
    [Backspace, Delete, Left, Right, Home, End, SelectAll, Paste]
);

/// Theme colors for one field. The shell passes the active design tokens so
/// the field follows dark, light, and high-contrast palettes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputStyle {
    /// The 1px control boundary. The field has no fill of its own, so the
    /// edge mixes over the paper it sits on.
    pub border: ui::Tint,
    pub focus_border: u32,
    pub text: u32,
    pub placeholder: u32,
    pub caret: u32,
    pub selection: u32,
}

impl InputStyle {
    pub fn from_theme(theme: &ui::Theme) -> Self {
        Self {
            border: theme.control_edge,
            focus_border: theme.input,
            text: theme.ink,
            placeholder: theme.muted,
            caret: theme.input,
            selection: (theme.input << 8) | 0x55,
        }
    }
}

pub struct TextInput {
    style: InputStyle,
    focus_handle: FocusHandle,
    buffer: TextBuffer,
    placeholder: &'static str,
    access: AccessibleControl,
    element_id: &'static str,
    tab_index: isize,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
}

impl TextInput {
    /// Creates a secondary field (the Clean row search). It never steals focus.
    pub fn new_secondary(
        cx: &mut Context<Self>,
        placeholder: &'static str,
        element_id: &'static str,
        access: AccessibleControl,
    ) -> Self {
        let focus_handle = cx.focus_handle().tab_index(0).tab_stop(true);
        Self {
            style: InputStyle::from_theme(&ui::DARK),
            focus_handle,
            buffer: TextBuffer::new(),
            placeholder,
            access,
            element_id,
            tab_index: 0,
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.0),
        }
    }

    /// Follow the active design tokens. Notifies only when the value changes.
    pub fn set_style(&mut self, style: InputStyle, cx: &mut Context<Self>) {
        if self.style == style {
            return;
        }
        self.style = style;
        cx.notify();
    }

    /// Follow the active locale. Notifies only when the value changes.
    pub fn set_placeholder(&mut self, placeholder: &'static str, cx: &mut Context<Self>) {
        if self.placeholder == placeholder {
            return;
        }
        self.placeholder = placeholder;
        cx.notify();
    }

    pub fn set_accessible_label(&mut self, label: &'static str, cx: &mut Context<Self>) {
        if self.access.label != label {
            self.access.label = label;
            cx.notify();
        }
    }

    pub fn content(&self) -> &str {
        self.buffer.content()
    }

    /// Restore a model-owned query during render without publishing an edit.
    pub fn restore_content(&mut self, text: &str) {
        if self.content() != text {
            self.buffer = TextBuffer::new();
            self.buffer
                .replace_utf16(None, text)
                .expect("empty valid buffer");
            self.last_layout = None;
            self.scroll_x = px(0.0);
        }
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.move_left();
        self.selection_changed(window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.move_right();
        self.selection_changed(window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.buffer.move_to(0);
        self.selection_changed(window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.buffer.move_to(self.buffer.content().len());
        self.selection_changed(window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.select_all();
        self.selection_changed(window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let result = self
                .buffer
                .replace_utf16(None, &text.replace(['\r', '\n'], " "));
            self.apply(result, window, cx);
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if !self.buffer.backspace() {
            window.play_system_bell();
            return;
        }
        self.text_changed(window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if !self.buffer.delete_forward() {
            window.play_system_bell();
            return;
        }
        self.text_changed(window, cx);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Clicking this field gives it the caret without affecting other fields.
        window.focus(&self.focus_handle, cx);
        window.request_virtual_keyboard();
        let offset = self.index_for_mouse_position(event.position);
        if self.buffer.move_to(offset).is_err() {
            return;
        }
        self.selection_changed(window, cx);
    }

    fn index_for_mouse_position(&self, position: gpui::Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.buffer.content().len();
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll_x)
    }

    fn selection_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn apply(
        &mut self,
        result: Result<(), BufferError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if result.is_ok() {
            self.text_changed(window, cx);
        }
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.buffer.text_for_utf16_range(range_utf16.clone()).ok()?;
        *actual_range = Some(range_utf16);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buffer.selected_utf16(),
            reversed: false,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.buffer.set_selected_utf16(range_utf16).is_ok() {
            self.selection_changed(window, cx);
        }
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.buffer.utf16_len())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.buffer.marked_utf16()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.unmark();
        self.text_changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.buffer.replace_utf16(range_utf16, new_text);
        self.apply(result, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result =
            self.buffer
                .replace_and_mark_utf16(range_utf16, new_text, new_selected_range_utf16);
        self.apply(result, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.buffer.content() {
            return None;
        }
        let utf8 = self.buffer.byte_range_from_utf16(range_utf16).ok()?;
        Some(Bounds::from_corners(
            point(
                bounds.left() - self.scroll_x + last_layout.x_for_index(utf8.start),
                bounds.top(),
            ),
            point(
                bounds.left() - self.scroll_x + last_layout.x_for_index(utf8.end),
                bounds.bottom(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.buffer.content() {
            return None;
        }
        let content = self.buffer.content();
        let mut utf8_index = last_layout.closest_index_for_x(line_point.x + self.scroll_x);
        if utf8_index > content.len() {
            utf8_index = content.len();
        }
        while utf8_index > 0 && !content.is_char_boundary(utf8_index) {
            utf8_index -= 1;
        }
        Some(content[..utf8_index].encode_utf16().count())
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    scroll_x: Pixels,
    line: Option<ShapedLine>,
    placeholder: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

/// Keep the insertion caret in the visible single-line field, including after resize.
fn caret_scroll(previous: Pixels, cursor: Pixels, width: Pixels, text_width: Pixels) -> Pixels {
    let available = (width - px(2.)).max(px(0.));
    previous
        .min(cursor)
        .max(cursor - available)
        .min((text_width - available).max(px(0.)))
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content().to_string();
        let placeholder = input.placeholder.to_string();
        let selected_range = input.buffer.selected_range();
        let cursor = input.buffer.cursor_offset();
        let marked_range = input.buffer.marked_range();
        let placeholder_color = rgb(input.style.placeholder);
        let caret_color = rgb(input.style.caret);
        let selection_color = gpui::rgba(input.style.selection);
        let style = window.text_style();
        let run = TextRun {
            len: content.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = marked_range.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end.saturating_sub(marked_range.start),
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: content.len().saturating_sub(marked_range.end),
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(content.clone().into(), font_size, &runs, None);
        let placeholder_line = if content.is_empty() {
            let placeholder_run = TextRun {
                len: placeholder.len(),
                font: style.font(),
                color: placeholder_color.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            Some(window.text_system().shape_line(
                placeholder.into(),
                font_size,
                &[placeholder_run],
                None,
            ))
        } else {
            None
        };
        let cursor_pos = line.x_for_index(cursor);
        let scroll_x = caret_scroll(input.scroll_x, cursor_pos, bounds.size.width, line.width);
        let text_left = bounds.left() - scroll_x;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(text_left + cursor_pos, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    caret_color,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            text_left + line.x_for_index(selected_range.start),
                            bounds.top(),
                        ),
                        point(
                            text_left + line.x_for_index(selected_range.end),
                            bounds.bottom(),
                        ),
                    ),
                    selection_color,
                )),
                None,
            )
        };
        PrepaintState {
            scroll_x,
            line: Some(line),
            placeholder: placeholder_line,
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let line = prepaint.line.take().unwrap();
        if let Some(placeholder) = prepaint.placeholder.take() {
            placeholder
                .paint(
                    bounds.origin,
                    window.line_height(),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .ok();
        } else {
            line.paint(
                point(bounds.left() - prepaint.scroll_x, bounds.top()),
                window.line_height(),
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();
        }
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = prepaint.scroll_x;
        });
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = cx.entity().downgrade();
        let access = self.access;
        let style = self.style;
        div()
            .id(self.element_id)
            .role(gpui::Role::TextInput)
            .accessibility_id(access.id)
            .aria_label(access.label)
            .aria_value(self.content())
            .aria_placeholder(self.placeholder)
            .on_a11y_action(
                gpui::accesskit::Action::SetValue,
                move |data, window, app| {
                    if let Some(gpui::accesskit::ActionData::Value(value)) = data {
                        let _ = input.update(app, |this, cx| {
                            this.buffer.replace_all(&value.replace(['\r', '\n'], " "));
                            this.text_changed(window, cx);
                        });
                    }
                },
            )
            .key_context("SpikeInput")
            .track_focus(&self.focus_handle)
            .tab_index(self.tab_index)
            .tab_stop(true)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::paste))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .w_full()
            .flex()
            .flex_col()
            .justify_center()
            .h(ui::CONTROL_HEIGHT)
            .px(ui::SPACE_2)
            .border_1()
            .border_color(style.border.color())
            .rounded(ui::RADIUS_ITEM)
            .text_color(rgb(style.text))
            .text_size(ui::TYPE_BODY)
            .line_height(ui::CONTROL_LINE)
            // The focus ring is drawn inside the control: the edge turns to
            // the focus colour and a 2px inset ring joins it.
            .focus(move |focused| {
                focused
                    .border_color(rgb(style.focus_border))
                    .shadow(vec![gpui::BoxShadow {
                        color: rgb(style.focus_border).into(),
                        offset: gpui::point(px(0.0), px(0.0)),
                        blur_radius: px(0.0),
                        spread_radius: px(2.0),
                        inset: true,
                    }])
            })
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .child(TextElement { input: cx.entity() }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_keeps_its_caret_visible_after_navigation_and_resize() {
        assert_eq!(caret_scroll(px(0.), px(160.), px(100.), px(160.)), px(62.));
        assert_eq!(caret_scroll(px(62.), px(130.), px(100.), px(160.)), px(62.));
        assert_eq!(caret_scroll(px(62.), px(10.), px(100.), px(160.)), px(10.));
        assert_eq!(caret_scroll(px(62.), px(160.), px(200.), px(160.)), px(0.));
    }
}
