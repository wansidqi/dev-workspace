//! The connect gate: shown in place of the workspace when the app cannot
//! reach `devspace-server` or its token is wrong. The account now comes from
//! the server (`GET /me`), so there is no Google sign-in here any more; the
//! server URL and token live in `storage.txt`/`.env` (see `HttpConfig`).

use gpui::{div, prelude::*, px, Context, Entity, SharedString, Window};

use crate::settings::SettingsStore;
use crate::state::AppState;
use crate::theme::{GlassTheme, TypeScale};
use crate::ui::{button, icon, notice, spinner, ButtonKind, Icon};

/// Called after the account has been signed in; the root resets its views.
pub type SignedInHandler = Box<dyn Fn(&mut Window, &mut gpui::App)>;

pub struct SignInView {
    state: Entity<AppState>,
    #[allow(dead_code)]
    settings: Entity<SettingsStore>,
    theme: GlassTheme,
    connecting: bool,
    /// Result of the last attempt: (message, is_error).
    message: Option<(String, bool)>,
    generation: u64,
    pub on_signed_in: Option<SignedInHandler>,
}

impl SignInView {
    pub fn new(
        cx: &mut Context<Self>,
        state: Entity<AppState>,
        settings: Entity<SettingsStore>,
        theme: GlassTheme,
    ) -> Self {
        let _ = cx;
        Self {
            state,
            settings,
            theme,
            connecting: false,
            message: None,
            generation: 0,
            on_signed_in: None,
        }
    }

    /// Clears any leftover status when the workspace signs out.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.connecting = false;
        self.message = None;
        cx.notify();
    }

    /// Asks the server who the token belongs to and opens that workspace.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.connecting {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        self.connecting = true;
        self.message = None;
        cx.notify();
        let api = self.state.read(cx).api_client();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.me() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                this.connecting = false;
                match result {
                    Ok(account) => {
                        this.state
                            .update(cx, |state, _| state.adopt_account(account));
                        if let Some(done) = &this.on_signed_in {
                            done(window, cx);
                        }
                    }
                    Err(error) => this.message = Some((error.message, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for SignInView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = crate::theme::current(cx);
        let theme = self.theme;

        let mut card = div()
            .flex()
            .flex_col()
            .gap(theme.space_4)
            .p(theme.space_6)
            .rounded(theme.radius_lg)
            .bg(theme.surface_solid)
            .border_1()
            .border_color(theme.border_light)
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_3)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(34.0))
                            .rounded(theme.radius_md)
                            .bg(theme.accent)
                            .child(icon(Icon::Terminal, 18.0, theme.accent_fg)),
                    )
                    .child(
                        div()
                            .t_title()
                            .t_strong()
                            .text_color(theme.text_primary)
                            .child("Connect to DevSpace"),
                    ),
            )
            .child(div().t_small().text_color(theme.text_secondary).child(
                "The app reads your workspace from the DevSpace server. Start it with \
                         `cargo run -p devspace-server` and set api_url (or api_bind), \
                         api_user and api_token in storage.txt or .env in your data folder.",
            ));

        if self.connecting {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_3)
                    .py(theme.space_2)
                    .child(spinner(&theme, 16.0, "signin-spinner"))
                    .child(
                        div()
                            .t_small()
                            .text_color(theme.text_secondary)
                            .child("Contacting the server…"),
                    ),
            );
        } else {
            card = card.child(
                button(
                    &theme,
                    "signin-retry",
                    ButtonKind::Primary,
                    Some(Icon::Link),
                    "Connect",
                )
                .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx))),
            );
        }
        if let Some((message, is_error)) = &self.message {
            card = card.child(notice(
                &theme,
                SharedString::from(message.clone()),
                *is_error,
            ));
        }

        div()
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .items_center()
            .justify_center()
            .px(theme.space_6)
            .py(theme.space_8)
            .child(div().w_full().max_w(px(440.0)).child(card))
    }
}
