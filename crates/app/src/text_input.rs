//! A reusable single-line text input entity. GPUI has no built-in text field
//! (pre-1.0, see CLAUDE.md GPUI guidelines), so this adapts the pattern from
//! gpui's own `examples/input.rs` (pinned rev) into a themed component other
//! views can embed.

use std::ops::Range;

use gpui::{
    actions, div, fill, point, prelude::*, px, relative, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{GlassTheme, TypeScale};

pub type ConfirmHandler = Box<dyn Fn(&str, &mut Window, &mut Context<TextInput>)>;
pub type CancelHandler = Box<dyn Fn(&mut Window, &mut Context<TextInput>)>;

actions!(
    devspace_text_input,
    [
        TiBackspace,
        TiDelete,
        TiLeft,
        TiRight,
        TiSelectLeft,
        TiSelectRight,
        TiSelectAll,
        TiWordLeft,
        TiWordRight,
        TiSelectWordLeft,
        TiSelectWordRight,
        TiDeleteWordLeft,
        TiDeleteWordRight,
        TiHome,
        TiEnd,
        TiPaste,
        TiCut,
        TiCopy,
        TiConfirm,
        TiCancel,
        TiUp,
        TiDown,
    ]
);

/// Registers the key bindings this component relies on. Call once at
/// startup; harmless to call more than once (gpui dedupes identical binds).
pub fn init_key_bindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", TiBackspace, Some("TextInput")),
        KeyBinding::new("delete", TiDelete, Some("TextInput")),
        KeyBinding::new("left", TiLeft, Some("TextInput")),
        KeyBinding::new("right", TiRight, Some("TextInput")),
        KeyBinding::new("shift-left", TiSelectLeft, Some("TextInput")),
        KeyBinding::new("shift-right", TiSelectRight, Some("TextInput")),
        KeyBinding::new("ctrl-left", TiWordLeft, Some("TextInput")),
        KeyBinding::new("ctrl-right", TiWordRight, Some("TextInput")),
        KeyBinding::new("alt-left", TiWordLeft, Some("TextInput")),
        KeyBinding::new("alt-right", TiWordRight, Some("TextInput")),
        KeyBinding::new("ctrl-shift-left", TiSelectWordLeft, Some("TextInput")),
        KeyBinding::new("ctrl-shift-right", TiSelectWordRight, Some("TextInput")),
        KeyBinding::new("alt-shift-left", TiSelectWordLeft, Some("TextInput")),
        KeyBinding::new("alt-shift-right", TiSelectWordRight, Some("TextInput")),
        KeyBinding::new("ctrl-backspace", TiDeleteWordLeft, Some("TextInput")),
        KeyBinding::new("ctrl-delete", TiDeleteWordRight, Some("TextInput")),
        KeyBinding::new("cmd-a", TiSelectAll, Some("TextInput")),
        KeyBinding::new("ctrl-a", TiSelectAll, Some("TextInput")),
        KeyBinding::new("cmd-v", TiPaste, Some("TextInput")),
        KeyBinding::new("ctrl-v", TiPaste, Some("TextInput")),
        KeyBinding::new("cmd-c", TiCopy, Some("TextInput")),
        KeyBinding::new("ctrl-c", TiCopy, Some("TextInput")),
        KeyBinding::new("cmd-x", TiCut, Some("TextInput")),
        KeyBinding::new("ctrl-x", TiCut, Some("TextInput")),
        KeyBinding::new("home", TiHome, Some("TextInput")),
        KeyBinding::new("end", TiEnd, Some("TextInput")),
        KeyBinding::new("enter", TiConfirm, Some("TextInput")),
        // Only multi-line boxes move between lines; single-line boxes leave the
        // arrow keys to the list or palette around them.
        KeyBinding::new("up", TiUp, Some("TextInput && multiline")),
        KeyBinding::new("down", TiDown, Some("TextInput && multiline")),
        KeyBinding::new("escape", TiCancel, Some("TextInput")),
    ]);
}

pub struct TextInput {
    pub focus_handle: FocusHandle,
    pub content: SharedString,
    pub placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    /// Start byte of each drawn line, and the line as shaped (one entry unless multi-line).
    last_lines: Vec<(usize, ShapedLine)>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    /// Called when the user presses Enter. The input is cleared afterward.
    pub on_confirm: Option<ConfirmHandler>,
    /// Called when the user presses Escape.
    pub on_cancel: Option<CancelHandler>,
    /// Draw one `*` per character instead of the text (secret entry). Copy and
    /// cut are disabled so a secret cannot leave through the clipboard.
    pub masked: bool,
    /// Keep the text after Enter instead of clearing it, so a form can leave a
    /// typed secret in place when saving fails.
    pub keep_on_confirm: bool,
    /// Enter inserts a new line instead of confirming, and the box grows with
    /// its text (at least `min_rows` tall).
    pub multiline: bool,
    pub min_rows: usize,
    pub theme: GlassTheme,
}

impl TextInput {
    pub fn new(
        cx: &mut Context<Self>,
        placeholder: impl Into<SharedString>,
        theme: GlassTheme,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_lines: Vec::new(),
            last_bounds: None,
            is_selecting: false,
            on_confirm: None,
            on_cancel: None,
            masked: false,
            keep_on_confirm: false,
            multiline: false,
            min_rows: 1,
            theme,
        }
    }

    fn left(&mut self, _: &TiLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, _: &TiRight, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn select_left(&mut self, _: &TiSelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &TiSelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn word_left(&mut self, _: &TiWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let from = if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.start
        };
        let to = if self.masked {
            0
        } else {
            crate::text_nav::word_start_before(&self.content, from)
        };
        self.move_to(to, window, cx);
    }

    fn word_right(&mut self, _: &TiWordRight, window: &mut Window, cx: &mut Context<Self>) {
        let from = if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.end
        };
        let to = if self.masked {
            self.content.len()
        } else {
            crate::text_nav::word_end_after(&self.content, from)
        };
        self.move_to(to, window, cx);
    }

    fn select_word_left(
        &mut self,
        _: &TiSelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = if self.masked {
            0
        } else {
            crate::text_nav::word_start_before(&self.content, self.cursor_offset())
        };
        self.select_to(to, window, cx);
    }

    fn select_word_right(
        &mut self,
        _: &TiSelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = if self.masked {
            self.content.len()
        } else {
            crate::text_nav::word_end_after(&self.content, self.cursor_offset())
        };
        self.select_to(to, window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &TiDeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let to = if self.masked {
                0
            } else {
                crate::text_nav::word_start_before(&self.content, self.cursor_offset())
            };
            if to == self.cursor_offset() {
                return;
            }
            self.select_to(to, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete_word_right(
        &mut self,
        _: &TiDeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let to = if self.masked {
                self.content.len()
            } else {
                crate::text_nav::word_end_after(&self.content, self.cursor_offset())
            };
            if to == self.cursor_offset() {
                return;
            }
            self.select_to(to, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn select_all(&mut self, _: &TiSelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &TiHome, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.multiline {
            line_bounds(&self.content, self.cursor_offset()).0
        } else {
            0
        };
        self.move_to(to, window, cx);
    }

    fn end(&mut self, _: &TiEnd, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.multiline {
            line_bounds(&self.content, self.cursor_offset()).1
        } else {
            self.content.len()
        };
        self.move_to(to, window, cx);
    }

    fn up(&mut self, _: &TiUp, window: &mut Window, cx: &mut Context<Self>) {
        let to = vertical_target(&self.content, self.cursor_offset(), true);
        self.move_to(to, window, cx);
    }

    fn down(&mut self, _: &TiDown, window: &mut Window, cx: &mut Context<Self>) {
        let to = vertical_target(&self.content, self.cursor_offset(), false);
        self.move_to(to, window, cx);
    }

    fn backspace(&mut self, _: &TiBackspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &TiDelete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn confirm(&mut self, _: &TiConfirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.replace_text_in_range(
                None, "
", window, cx,
            );
            return;
        }
        if let Some(handler) = self.on_confirm.take() {
            handler(&self.content.clone(), window, cx);
            self.on_confirm = Some(handler);
        }
        if !self.keep_on_confirm {
            self.reset(window, cx);
        }
    }

    fn cancel(&mut self, _: &TiCancel, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handler) = self.on_cancel.take() {
            handler(window, cx);
            self.on_cancel = Some(handler);
        }
        self.reset(window, cx);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn paste(&mut self, _: &TiPaste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = if self.multiline {
                text.replace("\r\n", "\n").replace('\r', "\n")
            } else {
                text.replace('\n', " ")
            };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &TiCopy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &TiCut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// Byte offset in `content` -> offset in the drawn text (`*` per char when masked).
    fn byte_to_display(&self, byte: usize) -> usize {
        if self.masked {
            masked_offset(&self.content, byte)
        } else {
            byte
        }
    }

    /// Inverse of [`Self::byte_to_display`].
    fn display_to_byte(&self, display: usize) -> usize {
        if self.masked {
            byte_offset(&self.content, display)
        } else {
            display
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() || self.last_lines.is_empty() {
            return 0;
        }
        let Some(bounds) = self.last_bounds.as_ref() else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let rows = self.last_lines.len();
        let row_height = bounds.size.height / rows as f32;
        let row = (((position.y - bounds.top()) / row_height) as usize).min(rows - 1);
        let (start, line) = &self.last_lines[row];
        let index = line.closest_index_for_x(position.x - bounds.left());
        if self.masked {
            self.display_to_byte(index)
        } else {
            start + index
        }
    }

    /// Row and x position (relative to the box) of a byte offset in the drawn lines.
    fn locate(&self, offset: usize) -> Option<(usize, Pixels)> {
        let row = self
            .last_lines
            .iter()
            .rposition(|(start, _)| *start <= offset)?;
        let (start, line) = &self.last_lines[row];
        Some((row, line.x_for_index(offset - start)))
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    /// Fills the input with `text` and selects all of it, so typing replaces it
    /// (used when editing an existing value, e.g. renaming).
    pub fn set_text_selected(&mut self, text: impl Into<SharedString>) {
        self.content = text.into();
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
    }

    /// Fills the input with `text` and puts the caret at the end, without
    /// selecting everything (used when opening the `.env` block for editing).
    pub fn set_text_at_end(&mut self, text: impl Into<SharedString>) {
        self.content = text.into();
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
    }

    pub fn reset(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.content = "".into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_lines.clear();
        self.last_bounds = None;
        self.is_selecting = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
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
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.masked {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        let (row, start_x) = self.locate(range.start)?;
        let (_, end_x) = self
            .locate(range.end)
            .filter(|(r, _)| *r == row)
            .unwrap_or((row, start_x));
        let row_height = bounds.size.height / self.last_lines.len().max(1) as f32;
        let top = bounds.top() + row_height * row as f32;
        Some(Bounds::from_corners(
            point(bounds.left() + start_x, top),
            point(bounds.left() + end_x, top + row_height),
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
        if self.masked {
            return None;
        }
        if self.last_lines.is_empty() || self.content.is_empty() {
            return None;
        }
        let rows = self.last_lines.len();
        let row_height = self.last_bounds?.size.height / rows as f32;
        let row = ((line_point.y / row_height) as usize).min(rows - 1);
        let (start, line) = &self.last_lines[row];
        let utf8_index = start + line.closest_index_for_x(line_point.x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct TextElement {
    input: Entity<TextInput>,
    theme: GlassTheme,
}

struct PrepaintState {
    /// Start byte and shaped text of each line.
    lines: Vec<(usize, ShapedLine)>,
    cursor: Option<PaintQuad>,
    selections: Vec<PaintQuad>,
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
        let input = self.input.read(cx);
        let rows = if input.multiline && !input.content.is_empty() {
            input.content.split('\n').count().max(input.min_rows)
        } else if input.multiline {
            input.min_rows
        } else {
            1
        };
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (window.line_height() * rows as f32).into();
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
        let content = input.content.clone();
        let masked = input.masked;
        let multiline = input.multiline && !masked;
        let selected_range = input.selected_range.start..input.selected_range.end;
        let cursor = input.cursor_offset();
        // Masked inputs draw one `*` per character, so every byte offset into
        // the content is converted to an offset into what is drawn.
        let (selected_range, cursor) = if masked {
            (
                input.byte_to_display(selected_range.start)
                    ..input.byte_to_display(selected_range.end),
                input.byte_to_display(cursor),
            )
        } else {
            (selected_range, cursor)
        };
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), self.theme.text_muted)
        } else if masked {
            (
                SharedString::from("*".repeat(content.chars().count())),
                self.theme.text_primary,
            )
        } else {
            (content.clone(), self.theme.text_primary)
        };

        // One shaped line per text line (a single one unless multi-line).
        let mut pieces: Vec<(usize, SharedString)> = Vec::new();
        if multiline && !content.is_empty() {
            let mut start = 0;
            for part in display_text.split('\n') {
                pieces.push((start, SharedString::from(part.to_owned())));
                start += part.len() + 1;
            }
        } else {
            pieces.push((0, display_text.clone()));
        }
        let marked = input
            .marked_range
            .clone()
            .filter(|_| !masked && !multiline && !content.is_empty());
        let mut lines: Vec<(usize, ShapedLine)> = Vec::with_capacity(pieces.len());
        for (start, text) in pieces {
            let run = TextRun {
                len: text.len(),
                font: style.font(),
                color: text_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let runs: Vec<TextRun> = if text.is_empty() {
                Vec::new()
            } else if let Some(marked_range) = marked.as_ref() {
                vec![
                    TextRun {
                        len: marked_range.start,
                        ..run.clone()
                    },
                    TextRun {
                        len: marked_range.end - marked_range.start,
                        underline: Some(UnderlineStyle {
                            color: Some(run.color),
                            thickness: px(1.0),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun {
                        len: text.len() - marked_range.end,
                        ..run
                    },
                ]
                .into_iter()
                .filter(|run| run.len > 0)
                .collect()
            } else {
                vec![run]
            };
            let line = window
                .text_system()
                .shape_line(text, font_size, &runs, None);
            lines.push((start, line));
        }

        let mut selections = Vec::new();
        let mut cursor_quad = None;
        if selected_range.is_empty() {
            let row = lines
                .iter()
                .rposition(|(start, _)| *start <= cursor)
                .unwrap_or(0);
            let (start, line) = &lines[row];
            let x = line.x_for_index(cursor.saturating_sub(*start));
            cursor_quad = Some(fill(
                Bounds::new(
                    point(bounds.left() + x, bounds.top() + line_height * row as f32),
                    size(px(2.), line_height),
                ),
                self.theme.accent,
            ));
        } else {
            for (row, (start, line)) in lines.iter().enumerate() {
                let end = start + line.len();
                if selected_range.end < *start || selected_range.start > end {
                    continue;
                }
                // The newline after a line counts as selected: draw a little tail.
                let tail = if selected_range.end > end && row + 1 < lines.len() {
                    px(5.0)
                } else {
                    px(0.0)
                };
                let from = selected_range.start.max(*start) - start;
                let to = selected_range.end.min(end) - start;
                let top = bounds.top() + line_height * row as f32;
                selections.push(fill(
                    Bounds::from_corners(
                        point(bounds.left() + line.x_for_index(from), top),
                        point(
                            bounds.left() + line.x_for_index(to) + tail,
                            top + line_height,
                        ),
                    ),
                    self.theme.accent.opacity(0.25),
                ));
            }
        }
        PrepaintState {
            lines,
            cursor: cursor_quad,
            selections,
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
        for selection in prepaint.selections.drain(..) {
            window.paint_quad(selection)
        }
        let line_height = window.line_height();
        for (row, (_, line)) in prepaint.lines.iter().enumerate() {
            let origin = point(bounds.origin.x, bounds.origin.y + line_height * row as f32);
            line.paint(origin, line_height, gpui::TextAlign::Left, None, window, cx)
                .unwrap();
        }

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        let lines = std::mem::take(&mut prepaint.lines);
        self.input.update(cx, |input, _cx| {
            input.last_lines = lines;
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = crate::theme::current(cx);
        let theme = self.theme;
        div()
            .flex()
            .key_context(if self.multiline {
                "TextInput multiline"
            } else {
                "TextInput"
            })
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            .items_center()
            .min_h(px(28.0))
            .px(theme.space_3)
            .py(px(3.0))
            .rounded(theme.radius_sm)
            .bg(theme.surface_sunken)
            .border_1()
            .border_color(if self.focus_handle.is_focused(window) {
                theme.accent
            } else {
                theme.border_light
            })
            .t_body()
            .child(TextElement {
                input: cx.entity(),
                theme,
            })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Start and end byte of the line containing `offset`.
fn line_bounds(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    (start, end)
}

/// Where the cursor lands moving one line up or down, keeping its column
/// (counted in characters). At the first line, up goes to the start; at the
/// last line, down goes to the end.
fn vertical_target(text: &str, offset: usize, up: bool) -> usize {
    let (start, end) = line_bounds(text, offset);
    let column = text[start..offset.min(text.len())].chars().count();
    let (target_start, target_end) = if up {
        if start == 0 {
            return 0;
        }
        line_bounds(text, start - 1)
    } else {
        if end >= text.len() {
            return text.len();
        }
        line_bounds(text, end + 1)
    };
    let line = &text[target_start..target_end];
    target_start
        + line
            .char_indices()
            .nth(column)
            .map_or(line.len(), |(i, _)| i)
}

/// Offset in a masked line (one `*` per character) for a byte offset into
/// `content`. `byte` must be a char boundary.
fn masked_offset(content: &str, byte: usize) -> usize {
    content[..byte].chars().count()
}

/// Byte offset into `content` for an offset in the masked line; past the end
/// it is the content's length.
fn byte_offset(content: &str, masked: usize) -> usize {
    content
        .char_indices()
        .nth(masked)
        .map_or(content.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_vertical_moves() {
        let t = "ab\ncdef\n\nxyz";
        assert_eq!(line_bounds(t, 0), (0, 2));
        assert_eq!(line_bounds(t, 4), (3, 7));
        assert_eq!(line_bounds(t, 8), (8, 8));
        assert_eq!(line_bounds(t, t.len()), (9, 12));
        // Column 3 of the second line, up to a short line, clamps to its end.
        assert_eq!(vertical_target(t, 6, true), 2);
        assert_eq!(vertical_target(t, 6, false), 8);
        assert_eq!(vertical_target(t, 0, true), 0);
        assert_eq!(vertical_target(t, t.len(), false), t.len());
        assert_eq!(vertical_target("é\nab", 4, true), 2);
    }

    #[test]
    fn masked_offsets_count_characters_not_bytes() {
        let text = "aé€😀z";
        for (chars, (byte, _)) in text.char_indices().enumerate() {
            assert_eq!(masked_offset(text, byte), chars);
            assert_eq!(byte_offset(text, chars), byte);
        }
        assert_eq!(masked_offset(text, text.len()), 5);
        assert_eq!(byte_offset(text, 5), text.len());
        assert_eq!(byte_offset(text, 99), text.len());
        assert_eq!(byte_offset("", 0), 0);
    }
}
