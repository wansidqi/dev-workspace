//! Google sign-in gate: shown in place of the workspace until a session is
//! signed in. The browser flow runs on the desktop (loopback listener from
//! `devspace-google`); the authorization code is sent to `devspace-server`,
//! which exchanges it with Google and returns a per-device session token.
//! The token is kept in the OS keychain and never logged.

use std::time::Duration;

use devspace_google::{self as google, GoogleConfig};
use devspace_storage::GoogleCredentials;
use gpui::{div, prelude::*, px, Context, Entity, SharedString, Window};

use crate::settings::SettingsStore;
use crate::state::AppState;
use crate::theme::{GlassTheme, TypeScale};
use crate::ui::{button, icon, notice, spinner, ButtonKind, Icon};

/// How long the browser may take before the waiting listener gives up.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// Called after the account has been signed in; the root resets its views.
pub type SignedInHandler = Box<dyn Fn(&mut Window, &mut gpui::App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Starting the loopback listener and opening the browser.
    Starting,
    /// Waiting for Google to redirect the browser back and finishing on the server.
    Waiting,
}

impl Stage {
    fn busy(self) -> bool {
        self != Stage::Idle
    }
}

pub struct SignInView {
    state: Entity<AppState>,
    #[allow(dead_code)]
    settings: Entity<SettingsStore>,
    theme: GlassTheme,
    /// Google OAuth desktop client from `.env` / `storage.txt` / keychain.
    config: Option<GoogleConfig>,
    stage: Stage,
    /// Result of the last attempt: (message, is_error).
    message: Option<(String, bool)>,
    /// Bumped by each new attempt so an old task cannot sign in.
    generation: u64,
    pub on_signed_in: Option<SignedInHandler>,
}

impl SignInView {
    pub fn new(
        cx: &mut Context<Self>,
        state: Entity<AppState>,
        settings: Entity<SettingsStore>,
        theme: GlassTheme,
        credentials: Option<GoogleCredentials>,
    ) -> Self {
        let _ = cx;
        Self {
            state,
            settings,
            theme,
            config: credentials.map(|c| GoogleConfig {
                client_id: c.client_id,
                client_secret: c.client_secret,
            }),
            stage: Stage::Idle,
            message: None,
            generation: 0,
            on_signed_in: None,
        }
    }

    /// Clears any leftover status when the workspace signs out.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.stage = Stage::Idle;
        self.message = None;
        cx.notify();
    }

    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stage.busy() {
            return;
        }
        let Some(config) = &self.config else {
            self.message = Some((
                "Google sign-in is not configured: set google_client_id and google_client_secret \
                 in .env or storage.txt in your data folder, then restart the app."
                    .into(),
                true,
            ));
            cx.notify();
            return;
        };
        let config = GoogleConfig {
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
        };
        let api = self.state.read(cx).api_client();
        self.generation += 1;
        let generation = self.generation;
        self.stage = Stage::Starting;
        self.message = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // Start the loopback listener off the UI thread, then open the
            // browser here (opening a URL is UI-adjacent), then wait for the
            // redirect and let the server finish the exchange.
            let started = cx
                .background_executor()
                .spawn(async move { google::start(&config) })
                .await;
            let session = match started {
                Ok(session) => session,
                Err(error) => {
                    let _ = this.update_in(cx, |this, _, cx| {
                        if this.generation == generation {
                            this.stage = Stage::Idle;
                            this.message = Some((error.to_string(), true));
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let auth_url = session.auth_url().to_owned();
            let opened = this.update_in(cx, |this, _window, cx| -> Result<(), ()> {
                if this.generation != generation {
                    return Err(());
                }
                this.stage = Stage::Waiting;
                cx.notify();
                match crate::external::open_url(&auth_url) {
                    Ok(()) => Ok(()),
                    Err(_) => {
                        this.stage = Stage::Idle;
                        this.message =
                            Some(("Couldn't open your browser for Google sign-in".into(), true));
                        cx.notify();
                        Err(())
                    }
                }
            });
            if !matches!(opened, Ok(Ok(()))) {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    let auth = google::wait_for_code(session, SIGN_IN_TIMEOUT)?;
                    api.google_desktop_sign_in(&auth.code, &auth.redirect_uri, &auth.code_verifier)
                        .map_err(|e| google::GoogleError::Api(e.message))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                this.stage = Stage::Idle;
                match result {
                    Ok(session) => {
                        let stored = devspace_storage::save_session_token(session.token.as_str());
                        this.state
                            .update(cx, |state, _| state.adopt_session(session));
                        if let Err(error) = stored {
                            this.message = Some((
                                format!(
                                    "Signed in, but the session couldn't be saved in the system \
                                     keychain ({error}); you'll need to sign in again next launch."
                                ),
                                false,
                            ));
                        }
                        if let Some(done) = &this.on_signed_in {
                            done(window, cx);
                        }
                    }
                    Err(error) => this.message = Some((error.to_string(), true)),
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
        let busy = self.stage.busy();
        let configured = self.config.is_some();
        let status = match self.stage {
            Stage::Starting => ("Opening your browser…", "Starting the Google sign-in."),
            Stage::Waiting => (
                "Waiting for Google…",
                "Finish signing in in your browser. This screen continues on its own.",
            ),
            Stage::Idle => ("", ""),
        };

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
                            .child("Sign in to DevSpace"),
                    ),
            );
        card = card.child(
            div()
                .t_small()
                .text_color(theme.text_secondary)
                .child(if configured {
                    "Sign in with your Google account. Each device gets its own session, which you \
                 can sign out from Settings."
                } else {
                    "Google sign-in isn't configured yet: add google_client_id and \
                 google_client_secret to .env or storage.txt in your data folder, then restart \
                 the app."
                }),
        );

        if busy {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_3)
                    .py(theme.space_2)
                    .child(spinner(&theme, 16.0, "signin-spinner"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .t_body()
                                    .t_strong()
                                    .text_color(theme.text_primary)
                                    .child(status.0),
                            )
                            .child(
                                div()
                                    .t_small()
                                    .text_color(theme.text_secondary)
                                    .child(status.1),
                            ),
                    ),
            );
        } else {
            card = card.child(
                button(
                    &theme,
                    "signin-google",
                    ButtonKind::Primary,
                    Some(Icon::Link),
                    "Sign in with Google",
                )
                .on_click(cx.listener(|this, _, window, cx| this.sign_in(window, cx))),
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
