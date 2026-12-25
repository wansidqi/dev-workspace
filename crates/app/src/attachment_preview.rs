//! In-app attachment preview: images, PDFs, markdown and plain text are shown
//! inside a modal without leaving the app or launching an external program.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use devspace_core::Attachment;
use devspace_storage::{ObjectStore, WorkspacePaths};
use gpui::{
    div, img, prelude::*, px, relative, AnyElement, App, ClipboardItem, Context, Entity,
    FocusHandle, Focusable, Image, ImageFormat, KeyDownEvent, MouseButton, ScrollDelta,
    ScrollHandle, ScrollWheelEvent, SharedString, Window,
};

use crate::external::open_url;
use crate::markdown::{self, Block};
use crate::markdown_view;
use crate::preview_select;
use crate::state::{cached_attachment_path, AppState};
use crate::theme::{GlassTheme, TypeScale};
use crate::ui::{button, icon, icon_button, notice, spinner, ButtonKind, Icon};

const MAX_TEXT_BYTES: usize = 512 * 1024;
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PDF_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PDF_PAGES: usize = 25;
const PDF_PAGE_WIDTH: i32 = 1400;
const PDF_PAGE_MAX_HEIGHT: i32 = 2000;
const MIN_ZOOM: f32 = 0.5;
const MAX_ZOOM: f32 = 3.0;
const ZOOM_STEP: f32 = 0.25;

enum PreviewContent {
    Loading,
    Image {
        image: Arc<Image>,
        natural_width: Option<u32>,
    },
    Markdown {
        blocks: Vec<Block>,
    },
    Text(String),
    Pdf {
        pages: Vec<Arc<Image>>,
        total_pages: usize,
    },
    Unsupported(String),
    Error(String),
}

struct OpenPreview {
    attachment: Attachment,
    path: Option<PathBuf>,
    content: PreviewContent,
    note: Option<String>,
}

struct LoadedPreview {
    path: Option<PathBuf>,
    content: PreviewContent,
    note: Option<String>,
}

pub struct AttachmentPreview {
    state: Entity<AppState>,
    theme: GlassTheme,
    open: Option<OpenPreview>,
    generation: u64,
    scroll: ScrollHandle,
    focus: FocusHandle,
    select: preview_select::Shared,
    folds: markdown_view::AlertFolds,
    copied: Option<usize>,
    zoom: f32,
}

impl AttachmentPreview {
    pub fn new(cx: &mut Context<Self>, state: Entity<AppState>, theme: GlassTheme) -> Self {
        Self {
            state,
            theme,
            open: None,
            generation: 0,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            select: Default::default(),
            folds: Default::default(),
            copied: None,
            zoom: 1.0,
        }
    }

    pub fn open(&mut self, attachment: &Attachment, window: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.copied = None;
        self.zoom = 1.0;
        self.select = Default::default();
        self.folds = Default::default();
        self.scroll = ScrollHandle::new();
        self.open = Some(OpenPreview {
            attachment: attachment.clone(),
            path: None,
            content: PreviewContent::Loading,
            note: None,
        });
        window.focus(&self.focus, cx);
        cx.notify();

        let paths = self.state.read(cx).workspace_paths().clone();
        let objects = self.state.read(cx).object_store();
        let attachment = attachment.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { load_preview(&paths, objects.as_ref(), &attachment) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                if let Some(open) = &mut this.open {
                    open.path = loaded.path;
                    open.content = loaded.content;
                    open.note = loaded.note;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.open = None;
        cx.notify();
    }

    fn zoomable(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.content),
            Some(PreviewContent::Image { .. }) | Some(PreviewContent::Pdf { .. })
        )
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = ((zoom.clamp(MIN_ZOOM, MAX_ZOOM)) * 4.0).round() / 4.0;
        cx.notify();
    }

    fn zoom_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom + delta, cx);
    }

    /// Ctrl/Cmd + mouse wheel zooms PDFs and images. The handler sits on the
    /// scroll content so it runs before the scroll container's own wheel
    /// handler; stopping propagation keeps the page from scrolling while
    /// zooming. Without Ctrl the event bubbles and scrolls normally.
    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.zoomable() || !(event.modifiers.control || event.modifiers.platform) {
            return;
        }
        let delta: f32 = match event.delta {
            ScrollDelta::Pixels(pixels) => pixels.y.into(),
            ScrollDelta::Lines(lines) => lines.y * 20.0,
        };
        if delta != 0.0 {
            self.zoom_by(if delta > 0.0 { ZOOM_STEP } else { -ZOOM_STEP }, cx);
        }
        cx.stop_propagation();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close(cx);
            cx.stop_propagation();
            return;
        }
        let modifiers = &event.keystroke.modifiers;
        if self.zoomable() && (modifiers.control || modifiers.platform) {
            match key {
                "=" | "+" | "add" => {
                    self.zoom_by(ZOOM_STEP, cx);
                    cx.stop_propagation();
                }
                "-" | "_" | "subtract" => {
                    self.zoom_by(-ZOOM_STEP, cx);
                    cx.stop_propagation();
                }
                "0" => {
                    self.set_zoom(1.0, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
        }
    }

    fn header(&self, open: &OpenPreview, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let attachment = open.attachment.clone();
        let name = attachment.name.clone();
        let kind = match &open.content {
            PreviewContent::Loading => "Loading",
            PreviewContent::Image { .. } => "Image",
            PreviewContent::Markdown { .. } => "Markdown",
            PreviewContent::Text(_) => "Text",
            PreviewContent::Pdf { .. } => "PDF",
            PreviewContent::Unsupported(_) => "File",
            PreviewContent::Error(_) => "Unavailable",
        };
        let size = open
            .path
            .as_ref()
            .and_then(|path| std::fs::metadata(path).ok())
            .map(|meta| format!(" · {}", format_size(meta.len())))
            .unwrap_or_default();

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme.space_3)
            .px(theme.space_4)
            .py(theme.space_3)
            .border_b_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(34.0))
                    .rounded(theme.radius_md)
                    .bg(theme.surface_raised)
                    .child(icon(Icon::FileText, 18.0, theme.accent)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .t_body()
                            .t_strong()
                            .text_color(theme.text_primary)
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .t_small()
                            .t_code()
                            .text_color(theme.text_muted)
                            .child(SharedString::from(format!("{kind}{size}"))),
                    ),
            )
            .child({
                let mut actions = div().flex().flex_none().items_center().gap(theme.space_1);
                if self.zoomable() {
                    actions = actions
                        .child(
                            icon_button(
                                &theme,
                                Icon::Minus,
                                "attachment-preview-zoom-out",
                                theme.text_primary,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_by(-ZOOM_STEP, cx))),
                        )
                        .child(
                            button(
                                &theme,
                                "attachment-preview-zoom-reset",
                                ButtonKind::Ghost,
                                None,
                                format!("{}%", (self.zoom * 100.0).round() as i32),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.set_zoom(1.0, cx))),
                        )
                        .child(
                            icon_button(
                                &theme,
                                Icon::Plus,
                                "attachment-preview-zoom-in",
                                theme.text_primary,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, cx))),
                        );
                }
                actions.child(
                    icon_button(
                        &theme,
                        Icon::X,
                        "attachment-preview-close",
                        theme.text_primary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                )
            })
            .into_any_element()
    }

    fn markdown_body(&self, blocks: &[Block], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = self.theme;
        let me = cx.entity();
        let copy_me = me.clone();
        let hook = markdown_view::CopyHook {
            select: self.select.clone(),
            on_edit: None,
            copied: self.copied,
            on_copy: Rc::new(move |index, _text, _window, cx| {
                copy_me.update(cx, |this, cx| {
                    this.copied = Some(index);
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(1600))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.copied == Some(index) {
                                this.copied = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                });
            }),
            on_toggle: Rc::new(move |_range, _window, cx| {
                let _ = cx;
            }),
            on_link: Rc::new(move |href, _window, cx| {
                if let Err(message) = open_url(&href) {
                    let _ = message;
                }
                let _ = cx;
            }),
            refs: None,
            folds: Some(self.folds.clone()),
        };
        markdown_view::render_blocks(blocks, &theme, &hook)
    }

    fn body(&mut self, content_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let zoom = self.zoom;
        let Some(open) = &self.open else {
            return div().into_any_element();
        };
        let note = open.note.clone();
        let scroll = self.scroll.clone();
        match &open.content {
            PreviewContent::Loading => div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(theme.space_3)
                .child(spinner(&theme, 18.0, "attachment-preview-spinner"))
                .child(
                    div()
                        .t_body()
                        .text_color(theme.text_secondary)
                        .child("Loading preview…"),
                )
                .into_any_element(),
            PreviewContent::Error(message) => empty_message(&theme, message, true),
            PreviewContent::Unsupported(message) => empty_message(&theme, message, false),
            PreviewContent::Text(text) => div()
                .id("attachment-preview-scroll")
                .flex()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex_col()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .items_center()
                .when_some(note, |el, note| {
                    el.child(
                        div()
                            .w_full()
                            .max_w(px(900.0))
                            .px(theme.space_5)
                            .pt(theme.space_4)
                            .child(notice(&theme, SharedString::from(note), false)),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_w(px(900.0))
                        .p(theme.space_5)
                        .t_code()
                        .text_color(theme.text_primary)
                        .line_height(relative(1.55))
                        .whitespace_normal()
                        .child(SharedString::from(text.clone())),
                )
                .into_any_element(),
            PreviewContent::Image {
                image,
                natural_width,
            } => {
                let image = image.clone();
                let natural = natural_width.map(|width| width as f32).unwrap_or(860.0);
                let fit = natural.min((content_width - 32.0).max(240.0));
                let display_width = (fit * zoom).max(64.0);
                let inner_width = content_width.max(display_width + 32.0);
                div()
                    .id("attachment-preview-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_scroll()
                    .track_scroll(&scroll)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .items_center()
                            .gap(theme.space_3)
                            .px(theme.space_4)
                            .py(theme.space_4)
                            .w(px(inner_width))
                            .min_h_full()
                            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
                            .when_some(note, |el, note| {
                                el.child(notice(&theme, SharedString::from(note), false))
                            })
                            .child(
                                img(image)
                                    .w(px(display_width))
                                    .rounded(theme.radius_md)
                                    .border_1()
                                    .border_color(theme.border_subtle),
                            ),
                    )
                    .into_any_element()
            }
            PreviewContent::Pdf { pages, total_pages } => {
                let images = pages.clone();
                let total = *total_pages;
                let fit = (content_width - 32.0).max(240.0);
                let page_width = (fit * zoom).max(120.0);
                let inner_width = content_width.max(page_width + 32.0);
                let mut list = div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_center()
                    .gap(theme.space_4)
                    .px(theme.space_4)
                    .py(theme.space_4)
                    .w(px(inner_width))
                    .min_h_full()
                    .on_scroll_wheel(cx.listener(Self::on_scroll_wheel));
                if note.is_some() {
                    if let Some(note) = note.clone() {
                        list = list.child(notice(&theme, SharedString::from(note), false));
                    }
                }
                for (index, image) in images.into_iter().enumerate() {
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(theme.space_2)
                            .child(
                                img(image)
                                    .w(px(page_width))
                                    .rounded(theme.radius_md)
                                    .border_1()
                                    .border_color(theme.border_subtle),
                            )
                            .child(
                                div()
                                    .t_micro()
                                    .t_code()
                                    .text_color(theme.text_muted)
                                    .child(format!("Page {} of {}", index + 1, total)),
                            ),
                    );
                }
                div()
                    .id("attachment-preview-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_scroll()
                    .track_scroll(&scroll)
                    .child(list)
                    .into_any_element()
            }
            PreviewContent::Markdown { blocks } => {
                let blocks = blocks.clone();
                let elements = self.markdown_body(&blocks, cx);
                let (copy_select, me, focus) =
                    (self.select.clone(), cx.entity(), self.focus.clone());
                let (down_select, move_select, move_me) =
                    (self.select.clone(), self.select.clone(), cx.entity());
                let (up_select, up_me) = (self.select.clone(), cx.entity());
                let (all_select, all_me) = (self.select.clone(), cx.entity());
                let mut list = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .max_w(px(980.0))
                    .gap(theme.space_3)
                    .px(theme.space_6)
                    .py(theme.space_5);
                if note.is_some() {
                    if let Some(note) = note.clone() {
                        list = list.child(notice(&theme, SharedString::from(note), false));
                    }
                }
                list = list.children(elements);
                div()
                    .id("attachment-preview-scroll")
                    .key_context("NotePreview")
                    .track_focus(&focus)
                    .on_action(move |_: &preview_select::PreviewCopy, _, cx| {
                        if let Some(text) = copy_select.borrow().selected_text() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                    })
                    .on_action(move |_: &preview_select::PreviewSelectAll, _, cx| {
                        all_select.borrow_mut().select_all();
                        all_me.update(cx, |_, cx| cx.notify());
                    })
                    .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                        window.focus(&focus, cx);
                        if event.click_count == 1 {
                            down_select.borrow_mut().start(event.position);
                        }
                        me.update(cx, |_, cx| cx.notify());
                    })
                    .on_mouse_move(move |event, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left)
                            && move_select.borrow().is_dragging()
                            && move_select.borrow_mut().drag(event.position)
                        {
                            move_me.update(cx, |_, cx| cx.notify());
                        }
                    })
                    .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                        up_select.borrow_mut().finish();
                        up_me.update(cx, |_, cx| cx.notify());
                    })
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .flex_col()
                    .items_center()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(list)
                    .into_any_element()
            }
        }
    }
}

fn empty_message(theme: &GlassTheme, message: &str, is_error: bool) -> AnyElement {
    div()
        .flex()
        .flex_1()
        .min_h(px(0.0))
        .items_center()
        .justify_center()
        .px(theme.space_6)
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(theme.space_3)
                .max_w(px(420.0))
                .child(icon(
                    if is_error {
                        Icon::Alert
                    } else {
                        Icon::FileText
                    },
                    28.0,
                    if is_error {
                        theme.danger
                    } else {
                        theme.text_muted
                    },
                ))
                .child(
                    div()
                        .t_body()
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(message.to_owned())),
                ),
        )
        .into_any_element()
}

impl Render for AttachmentPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = crate::theme::current(cx);
        let theme = self.theme;
        let Some(open) = &self.open else {
            return div().id("attachment-preview-closed").into_any_element();
        };
        let viewport = window.viewport_size();
        let viewport_width: f32 = viewport.width.into();
        let viewport_height: f32 = viewport.height.into();
        let panel_width = (viewport_width - 24.0).clamp(320.0, viewport_width.max(320.0));
        let panel_height = (viewport_height - 24.0).clamp(240.0, viewport_height.max(240.0));
        let header = self.header(open, cx);
        let body = self.body(panel_width, cx);

        let panel = div()
            .id("attachment-preview-panel")
            .flex()
            .flex_col()
            .w(px(panel_width))
            .h(px(panel_height))
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .rounded(theme.radius_lg)
            .bg(theme.surface_solid)
            .border_1()
            .border_color(theme.border_strong)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body);

        let backdrop = div()
            .id("attachment-preview-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(12.0))
            .bg(theme.scrim)
            .occlude()
            .key_context("AttachmentPreview")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close(cx)),
            )
            .child(crate::motion::enter(
                panel,
                "attachment-preview-enter",
                crate::motion::STANDARD,
            ));
        crate::motion::enter_by(
            backdrop,
            "attachment-preview-fade",
            crate::motion::FAST,
            0.0,
        )
        .into_any_element()
    }
}

impl Focusable for AttachmentPreview {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn is_pdf(extension: &str) -> bool {
    extension == "pdf"
}

fn image_format(extension: &str) -> Option<ImageFormat> {
    match extension {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "gif" => Some(ImageFormat::Gif),
        "webp" => Some(ImageFormat::Webp),
        "svg" => Some(ImageFormat::Svg),
        "bmp" => Some(ImageFormat::Bmp),
        "tif" | "tiff" => Some(ImageFormat::Tiff),
        "ico" => Some(ImageFormat::Ico),
        "pnm" | "pbm" | "pgm" | "ppm" => Some(ImageFormat::Pnm),
        _ => None,
    }
}

fn is_markdown(extension: &str) -> bool {
    matches!(extension, "md" | "markdown" | "mdown" | "mkd")
}

fn is_text_extension(extension: &str) -> bool {
    matches!(
        extension,
        "txt"
            | "text"
            | "log"
            | "json"
            | "jsonc"
            | "json5"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "csv"
            | "tsv"
            | "ini"
            | "cfg"
            | "conf"
            | "env"
            | "properties"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "py"
            | "go"
            | "java"
            | "kt"
            | "kts"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "cxx"
            | "hpp"
            | "cs"
            | "php"
            | "rb"
            | "swift"
            | "dart"
            | "lua"
            | "r"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "ps1"
            | "bat"
            | "cmd"
            | "sql"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "sass"
            | "less"
            | "vue"
            | "svelte"
            | "graphql"
            | "gql"
            | "proto"
            | "dockerfile"
            | "makefile"
            | "cmake"
            | "gradle"
            | "lock"
            | "diff"
            | "patch"
            | "tex"
            | "rst"
            | "adoc"
    )
}

fn looks_like_text(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.contains(&0) {
        return false;
    }
    let control = sample
        .iter()
        .filter(|&&b| (b < 9) || (13 < b && b < 32))
        .count();
    control * 20 < sample.len().max(1)
}

fn read_text(path: &Path) -> Result<(String, bool), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let truncated = bytes.len() > MAX_TEXT_BYTES;
    let slice = &bytes[..bytes.len().min(MAX_TEXT_BYTES)];
    let mut text = String::from_utf8_lossy(slice).into_owned();
    if truncated {
        if let Some(last) = text.rfind('\n') {
            if last > text.len() / 2 {
                text.truncate(last);
            }
        }
    }
    Ok((text, truncated))
}

fn load_preview(
    paths: &WorkspacePaths,
    objects: &dyn ObjectStore,
    attachment: &Attachment,
) -> LoadedPreview {
    let Some(path) = cached_attachment_path(paths, objects, attachment) else {
        return LoadedPreview {
            path: None,
            content: PreviewContent::Error(
                "Couldn't download this attachment. Check the object storage server and try again."
                    .into(),
            ),
            note: None,
        };
    };
    let metadata = std::fs::metadata(&path).ok();
    let size = metadata.as_ref().map(|m| m.len()).unwrap_or(0);
    let extension = extension(&attachment.name);

    if is_pdf(&extension) || extension.is_empty() && has_pdf_magic(&path) {
        if size > MAX_PDF_BYTES {
            return LoadedPreview {
                path: Some(path),
                content: PreviewContent::Unsupported(
                    "This PDF is too large to preview in the app.".into(),
                ),
                note: None,
            };
        }
        return load_pdf(paths, &path, size);
    }

    if let Some(format) = image_format(&extension) {
        if size > MAX_IMAGE_BYTES {
            return LoadedPreview {
                path: Some(path),
                content: PreviewContent::Unsupported(
                    "This image is too large to preview in the app.".into(),
                ),
                note: None,
            };
        }
        return match std::fs::read(&path) {
            Ok(bytes) => {
                let natural_width = image::ImageReader::new(Cursor::new(&bytes))
                    .with_guessed_format()
                    .ok()
                    .and_then(|reader| reader.into_dimensions().ok())
                    .map(|(width, _)| width);
                let image = Image::from_bytes(format, bytes);
                LoadedPreview {
                    path: Some(path),
                    content: PreviewContent::Image {
                        image: Arc::new(image),
                        natural_width,
                    },
                    note: None,
                }
            }
            Err(error) => LoadedPreview {
                path: Some(path),
                content: PreviewContent::Error(format!("Couldn't read the image: {error}")),
                note: None,
            },
        };
    }

    if is_markdown(&extension) {
        return match read_text(&path) {
            Ok((text, truncated)) => {
                let (blocks, _) = markdown::parse_mapped(&text);
                LoadedPreview {
                    path: Some(path),
                    content: PreviewContent::Markdown { blocks },
                    note: truncated.then(|| "Showing the first 512 KB of this file.".to_owned()),
                }
            }
            Err(message) => LoadedPreview {
                path: Some(path),
                content: PreviewContent::Error(message),
                note: None,
            },
        };
    }

    let text_like = is_text_extension(&extension) || {
        match std::fs::File::open(&path) {
            Ok(mut file) => {
                use std::io::Read;
                let mut sample = [0u8; 8192];
                let read = file.read(&mut sample).unwrap_or(0);
                read > 0 && looks_like_text(&sample[..read])
            }
            Err(_) => false,
        }
    };
    if text_like {
        return match read_text(&path) {
            Ok((text, truncated)) => LoadedPreview {
                path: Some(path),
                content: PreviewContent::Text(text),
                note: truncated.then(|| "Showing the first 512 KB of this file.".to_owned()),
            },
            Err(message) => LoadedPreview {
                path: Some(path),
                content: PreviewContent::Error(message),
                note: None,
            },
        };
    }

    let kind = if extension.is_empty() {
        "file".to_string()
    } else {
        format!(".{extension} file")
    };
    LoadedPreview {
        path: Some(path),
        content: PreviewContent::Unsupported(format!(
            "No in-app preview is available for this {kind} yet."
        )),
        note: None,
    }
}

fn has_pdf_magic(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 4];
    file.read_exact(&mut header).is_ok() && &header == b"%PDF"
}

fn load_pdf(paths: &WorkspacePaths, path: &Path, size: u64) -> LoadedPreview {
    let Some(library) = pdfium_library(paths) else {
        return LoadedPreview {
            path: Some(path.to_path_buf()),
            content: PreviewContent::Unsupported(
                "PDF preview is not available on this system.".into(),
            ),
            note: None,
        };
    };
    match render_pdf_async(&library, path) {
        Ok(rendered) => {
            let pages: Vec<Arc<Image>> = rendered
                .pages
                .into_iter()
                .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)))
                .collect();
            let note = (rendered.total_pages > pages.len()).then(|| {
                format!(
                    "Showing the first {} of {} pages of this PDF ({}).",
                    pages.len(),
                    rendered.total_pages,
                    format_size(size)
                )
            });
            LoadedPreview {
                path: Some(path.to_path_buf()),
                content: PreviewContent::Pdf {
                    pages,
                    total_pages: rendered.total_pages,
                },
                note,
            }
        }
        Err(message) => LoadedPreview {
            path: Some(path.to_path_buf()),
            content: PreviewContent::Error(message),
            note: None,
        },
    }
}

struct PdfRendered {
    pages: Vec<Vec<u8>>,
    total_pages: usize,
}

struct PdfJob {
    library: PathBuf,
    path: PathBuf,
    max_pages: usize,
    reply: Sender<Result<PdfRendered, String>>,
}

fn pdf_worker() -> &'static Mutex<Sender<PdfJob>> {
    static WORKER: OnceLock<Mutex<Sender<PdfJob>>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<PdfJob>();
        let _ = std::thread::Builder::new()
            .name("devspace-pdf".into())
            .spawn(move || {
                use pdfium_render::prelude::Pdfium;
                let mut pdfium: Option<Pdfium> = None;
                let mut failure: Option<String> = None;
                while let Ok(job) = receiver.recv() {
                    let result = if let Some(pdfium) = pdfium.as_ref() {
                        render_pdf(pdfium, &job.path, job.max_pages)
                    } else if let Some(message) = &failure {
                        Err(message.clone())
                    } else {
                        match Pdfium::bind_to_library(&job.library) {
                            Ok(bindings) => {
                                let loaded = Pdfium::new(bindings);
                                let result = render_pdf(&loaded, &job.path, job.max_pages);
                                pdfium = Some(loaded);
                                result
                            }
                            Err(error) => {
                                let message = format!("PDF preview couldn't start: {error}");
                                failure = Some(message.clone());
                                Err(message)
                            }
                        }
                    };
                    let _ = job.reply.send(result);
                }
            });
        Mutex::new(sender)
    })
}

fn render_pdf_async(library: &Path, path: &Path) -> Result<PdfRendered, String> {
    let (reply, receiver) = mpsc::channel();
    let sender = pdf_worker()
        .lock()
        .map_err(|_| "PDF preview is unavailable".to_string())?
        .clone();
    sender
        .send(PdfJob {
            library: library.to_path_buf(),
            path: path.to_path_buf(),
            max_pages: MAX_PDF_PAGES,
            reply,
        })
        .map_err(|_| "PDF preview is unavailable".to_string())?;
    receiver
        .recv()
        .map_err(|_| "PDF preview stopped unexpectedly".to_string())?
}

fn render_pdf(
    pdfium: &pdfium_render::prelude::Pdfium,
    path: &Path,
    max_pages: usize,
) -> Result<PdfRendered, String> {
    use pdfium_render::prelude::PdfRenderConfig;
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|error| format!("Couldn't open this PDF: {error}"))?;
    let total_pages = document.pages().len().max(0) as usize;
    let config = PdfRenderConfig::new()
        .set_target_width(PDF_PAGE_WIDTH)
        .set_maximum_height(PDF_PAGE_MAX_HEIGHT);
    let mut pages = Vec::new();
    for page in document.pages().iter().take(max_pages) {
        let bitmap = page
            .render_with_config(&config)
            .map_err(|error| format!("Couldn't render a PDF page: {error}"))?;
        let image = bitmap
            .as_image()
            .map_err(|error| format!("Couldn't convert a PDF page: {error}"))?;
        let mut cursor = Cursor::new(Vec::new());
        image
            .write_to(&mut cursor, image::ImageFormat::Png)
            .map_err(|error| format!("Couldn't encode a PDF page: {error}"))?;
        pages.push(cursor.into_inner());
    }
    Ok(PdfRendered { pages, total_pages })
}

fn pdfium_library(paths: &WorkspacePaths) -> Option<PathBuf> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        const DLL: &[u8] = include_bytes!("../../../assets/pdfium/pdfium.dll");
        let directory = paths.root().join("cache").join("pdfium");
        std::fs::create_dir_all(&directory).ok()?;
        let target = directory.join("pdfium.dll");
        let current = std::fs::metadata(&target).ok().map(|meta| meta.len());
        if current != Some(DLL.len() as u64) {
            let temp = directory.join("pdfium.tmp");
            std::fs::write(&temp, DLL).ok()?;
            if target.exists() {
                let _ = std::fs::remove_file(&target);
            }
            if std::fs::rename(&temp, &target).is_err() {
                let _ = std::fs::remove_file(&temp);
            }
        }
        if target.is_file() {
            Some(target)
        } else {
            None
        }
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        let _ = paths;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mini_pdf() -> Vec<u8> {
        let objects = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>\nendobj\n",
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for object in objects {
            offsets.push(pdf.len());
            pdf.push_str(object);
        }
        let xref = pdf.len();
        pdf.push_str("xref\n0 4\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.push_str(&format!("{offset:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        ));
        pdf.into_bytes()
    }

    #[test]
    fn pdf_pages_render_with_the_embedded_library() {
        let root = std::env::temp_dir().join(format!("devspace-pdf-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let paths = WorkspacePaths::new(root.clone());
        let Some(library) = pdfium_library(&paths) else {
            let _ = std::fs::remove_dir_all(&root);
            return;
        };
        let path = root.join("sample.pdf");
        std::fs::write(&path, mini_pdf()).unwrap();
        let rendered = render_pdf_async(&library, &path).unwrap();
        assert_eq!(rendered.total_pages, 1);
        assert_eq!(rendered.pages.len(), 1);
        assert!(rendered.pages[0].starts_with(b"\x89PNG"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_text_markdown_image_and_binary_attachments() {
        use devspace_core::{AttachmentId, ProjectId};
        use devspace_storage::MemoryObjectStore;

        let root =
            std::env::temp_dir().join(format!("devspace-preview-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let paths = WorkspacePaths::new(root.clone());
        let store = MemoryObjectStore::default();
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let cases: [(&str, &[u8]); 4] = [
            ("notes.md", b"# Hello\n\n- item\n"),
            ("config.json", b"{\"ok\": true}\n"),
            ("photo.png", png.as_slice()),
            ("archive.bin", &[0, 1, 2, 0, 3, 4]),
        ];
        for (name, bytes) in cases {
            let key = format!("abenson/attachments/{name}");
            store
                .put(&key, &mut &bytes[..], bytes.len() as u64)
                .unwrap();
            let attachment =
                Attachment::new(AttachmentId(1), ProjectId(1), name, &key, false, 0).unwrap();
            let loaded = load_preview(&paths, &store, &attachment);
            match name {
                "notes.md" => assert!(matches!(loaded.content, PreviewContent::Markdown { .. })),
                "config.json" => assert!(matches!(loaded.content, PreviewContent::Text(_))),
                "photo.png" => assert!(matches!(loaded.content, PreviewContent::Image { .. })),
                _ => assert!(matches!(loaded.content, PreviewContent::Unsupported(_))),
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_formats_and_sizes() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(extension("Report.PDF"), "pdf");
        assert_eq!(image_format("png"), Some(ImageFormat::Png));
        assert_eq!(image_format("jpeg"), Some(ImageFormat::Jpeg));
        assert_eq!(image_format("docx"), None);
        assert!(is_markdown("md"));
        assert!(is_text_extension("rs"));
        assert!(!looks_like_text(&[0, 1, 2, 3]));
        assert!(looks_like_text(b"hello world\n"));
    }
}
