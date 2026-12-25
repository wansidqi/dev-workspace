//! The "Files" section of the project page: attachments that belong to the
//! project itself rather than to a task. Same open and
//! remove rules as the task page's Attachments tab.

use crate::theme::TypeScale;
use devspace_core::AttachmentId;
use gpui::{div, prelude::*, px, Context, Entity, PathPromptOptions, SharedString, Window};

use crate::attach_flow::{attach_notice, attach_paths};
use crate::attachment_preview::AttachmentPreview;
use crate::date::format_date;
use crate::state::AppState;
use crate::theme::GlassTheme;
use crate::ui::{button, icon, icon_button, notice, ButtonKind, Icon};

pub struct ProjectFiles {
    state: Entity<AppState>,
    theme: GlassTheme,
    /// Shared in-app attachment preview modal.
    preview: Entity<AttachmentPreview>,
    /// Copy picked files into the workspace (true) or only link their path.
    /// Result of the last action: (message, is_error).
    notice: Option<(String, bool)>,
    /// Row under the pointer, to show its actions.
    hovered: Option<u64>,
}

impl ProjectFiles {
    pub fn new(
        state: Entity<AppState>,
        theme: GlassTheme,
        preview: Entity<AttachmentPreview>,
    ) -> Self {
        Self {
            state,
            theme,
            preview,
            notice: None,
            hovered: None,
        }
    }

    fn add_files(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach files".into()),
        });
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let (added, failure) = attach_paths(&state, None, paths, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = Some(attach_notice(added, failure));
                cx.notify();
            });
        })
        .detach();
    }

    fn open_file(&mut self, id: AttachmentId, window: &mut Window, cx: &mut Context<Self>) {
        let attachment = self
            .state
            .read(cx)
            .attachments
            .iter()
            .find(|attachment| attachment.id == id)
            .cloned();
        if let Some(attachment) = attachment {
            self.preview
                .update(cx, |preview, cx| preview.open(&attachment, window, cx));
            self.notice = None;
        } else {
            self.notice = Some(("That file is missing or outside the workspace".into(), true));
        }
        cx.notify();
    }
}

impl Render for ProjectFiles {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = crate::theme::current(cx);
        let theme = self.theme;
        let files = self.state.read(cx).project_attachments();

        div()
            .flex()
            .flex_col()
            .gap(theme.space_1)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.space_2)
                    .pb(theme.space_1)
                    .child(
                        button(
                            &theme,
                            "project-attach-files",
                            ButtonKind::Secondary,
                            Some(Icon::Plus),
                            "Add files",
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.add_files(cx))),
                    ),
            )
            .when_some(self.notice.clone(), |el, (message, is_error)| {
                el.child(
                    div()
                        .px(theme.space_1)
                        .child(notice(&theme, message, is_error)),
                )
            })
            .when(files.is_empty(), |el| {
                el.child(
                    div()
                        .px(theme.space_2)
                        .t_small()
                        .text_color(theme.text_secondary)
                        .child("No files yet. Added files are uploaded to your storage."),
                )
            })
            .children(files.into_iter().map(|file| {
                let id = file.id;
                let key = id.0 as u64;
                let hovered = self.hovered == Some(key);
                div()
                    .id(("project-file", key))
                    .flex()
                    .items_center()
                    .gap(theme.space_2)
                    .min_h(px(40.0))
                    .px(theme.space_2)
                    .rounded(theme.radius_md)
                    .cursor_pointer()
                    .when(hovered, |d| d.bg(theme.surface_hover))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        let next = if *over {
                            Some(key)
                        } else if this.hovered == Some(key) {
                            None
                        } else {
                            this.hovered
                        };
                        if next != this.hovered {
                            this.hovered = next;
                            cx.notify();
                        }
                    }))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_file(id, window, cx)),
                    )
                    .child(icon(Icon::Paperclip, 15.0, theme.text_muted))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .t_body()
                                    .text_color(theme.text_primary)
                                    .truncate()
                                    .child(SharedString::from(file.name.clone())),
                            )
                            .child(
                                div()
                                    .t_small()
                                    .t_code()
                                    .text_color(theme.text_muted)
                                    .child(format_date(file.created_at)),
                            ),
                    )
                    .when(hovered, |d| {
                        d.child(
                            div().flex().flex_none().items_center().child(
                                icon_button(
                                    &theme,
                                    Icon::Trash,
                                    ("project-file-remove", key),
                                    theme.danger,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.state.update(cx, |state, cx| {
                                            state.remove_attachment(id);
                                            cx.notify();
                                        });
                                        cx.stop_propagation();
                                    },
                                )),
                            ),
                        )
                    })
            }))
    }
}
