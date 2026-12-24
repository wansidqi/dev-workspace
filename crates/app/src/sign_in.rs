//! The Google sign-in gate: shown in place of the workspace until an account
//! is signed in. The browser sign-in and profile lookup run on background
//! tasks; the UI thread only owns the form, the waiting state and the result.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devspace_google::{self as google, GoogleConfig, GoogleUser};
use devspace_storage::{GoogleCredentials, Secret};
use gpui::{div, prelude::*, px, Context, Entity, SharedString, Window};

use crate::settings::SettingsStore;
use crate::state::AppState;
use crate::text_input::TextInput;
use crate::theme::{GlassTheme, TypeScale};
use crate::ui::{button, icon, notice, spinner, ButtonKind, Icon};

/// How long the browser may take before the waiting listener gives up.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// Called after the account has been signed in; the root resets its views.
pub type SignedInHandler = Box<dyn Fn(&mut Window, &mut gpui::App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Saving credentials, opening the browser and starting the listener.
    Starting,
    /// Waiting for Google to redirect the browser back.
    Waiting,
    /// Exchanging the code and reading the Google profile.
    Finishing,
}

impl Stage {
    fn busy(self) -> bool {
        self != Stage::Idle
    }
}

pub struct SignInView {
    state: Entity<AppState>,
    settings: Entity<SettingsStore>,
    theme: GlassTheme,
    client_id_input: Entity<TextInput>,
    client_secret_input: Entity<TextInput>,
    /// Set once configured via `.env`, `storage.txt`, the keychain, or the
    /// fields on this screen.
    config: Option<GoogleConfig>,
    stage: Stage,
    /// Result of the last attempt: (message, is_error).
    message: Option<(String, bool)>,
    /// Bumped by cancel and each new attempt so an old task cannot sign in.
    generation: u64,
    /// Called after the account has been signed in (the root resets its views
    /// and remembers the account on this computer).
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
        let client_id_input = cx.new(|cx| TextInput::new(cx, "Google OAuth client id", theme));
        let client_secret_input = cx.new(|cx| TextInput::new(cx, "Client secret", theme));
        client_secret_input.update(cx, |input, _| input.masked = true);
        Self {
            state,
            settings,
            theme,
            client_id_input,
            client_secret_input,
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

    fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        self.stage = Stage::Idle;
        self.message = Some((message, true));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.stage = Stage::Idle;
        self.message = Some(("Sign-in cancelled".into(), false));
        cx.notify();
    }

    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stage.busy() {
            return;
        }
        // A configured client comes from the data directory or the keychain;
        // otherwise the fields on this screen are used and saved to the
        // keychain so the next launch does not ask again.
        let mut save_new = false;
        let config = match &self.config {
            Some(existing) => GoogleConfig {
                client_id: existing.client_id.clone(),
                client_secret: existing.client_secret.clone(),
            },
            None => {
                let client_id = self.client_id_input.read(cx).content.trim().to_owned();
                let client_secret = self.client_secret_input.read(cx).content.trim().to_owned();
                if client_id.is_empty() || client_secret.is_empty() {
                    self.message = Some((
                        "Enter the Google OAuth client id and client secret first.".into(),
                        true,
                    ));
                    cx.notify();
                    return;
                }
                save_new = true;
                GoogleConfig {
                    client_id,
                    client_secret: Secret::new(client_secret),
                }
            }
        };
        self.generation += 1;
        let generation = self.generation;
        self.stage = Stage::Starting;
        self.message = None;
        cx.notify();

        let saved_id = config.client_id.clone();
        let saved_secret = config.client_secret.clone();
        let start_config = GoogleConfig {
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
        };
        let config_for_complete = GoogleConfig {
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
        };
        cx.spawn_in(window, async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn(async move {
                    if save_new {
                        devspace_storage::save_google_credentials(
                            &saved_id,
                            saved_secret.as_str(),
                        )?;
                    }
                    let session = google::start(&start_config).map_err(|e| e.to_string())?;
                    let auth_url = session.auth_url().to_owned();
                    Ok::<_, String>((session, auth_url))
                })
                .await;
            let (session, auth_url) = match started {
                Ok(value) => value,
                Err(message) => {
                    let _ = this.update(cx, |this, cx| this.fail(message, cx));
                    return;
                }
            };
            if let Err(message) = crate::external::open_url(&auth_url) {
                let _ = this.update(cx, |this, cx| this.fail(message, cx));
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.stage = Stage::Waiting;
                    cx.notify();
                }
            });
            let result = cx
                .background_executor()
                .spawn(async move {
                    google::complete(&config_for_complete, session, SIGN_IN_TIMEOUT)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                match result {
                    Ok(user) => this.finish(user, save_new, config, window, cx),
                    Err(message) => this.fail(message, cx),
                }
            });
        })
        .detach();
    }

    fn finish(
        &mut self,
        user: GoogleUser,
        save_new: bool,
        config: GoogleConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stage = Stage::Finishing;
        cx.notify();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let result = self.state.update(cx, |state, cx| {
            let result = state.sign_in_google(&user.sub, &user.email, &user.name, now);
            cx.notify();
            result
        });
        match result {
            Ok(account) => {
                if save_new {
                    self.config = Some(config);
                }
                self.stage = Stage::Idle;
                self.message = None;
                let sub = account.google_sub.clone();
                self.settings.update(cx, |store, cx| {
                    store.update(cx, |s| {
                        s.google_sub = Some(sub);
                        s.last_project = None;
                        s.last_task = None;
                    });
                    store.save_now();
                });
                for input in [&self.client_id_input, &self.client_secret_input] {
                    input.update(cx, |input, cx| input.reset(window, cx));
                }
                if let Some(done) = &self.on_signed_in {
                    done(window, cx);
                }
            }
            Err(message) => self.fail(message, cx),
        }
    }

    fn field(
        &self,
        theme: &GlassTheme,
        label: &'static str,
        input: &Entity<TextInput>,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(theme.space_1)
            .child(
                div()
                    .t_small()
                    .t_strong()
                    .text_color(theme.text_secondary)
                    .child(label),
            )
            .child(div().w_full().child(input.clone()))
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
            Stage::Finishing => ("Signing you in…", "Reading your Google profile."),
            Stage::Idle => ("", ""),
        };

        let mut form = div().flex().flex_col().gap(theme.space_4);
        if !configured {
            form = form
                .child(div().t_small().text_color(theme.text_secondary).child(
                    "Create a Desktop app OAuth client in Google Cloud Console \
                             (APIs & Services → Credentials), then paste its client id and \
                             secret here. They are kept in your system keychain.",
                ))
                .child(self.field(&theme, "OAuth client id", &self.client_id_input))
                .child(self.field(&theme, "Client secret", &self.client_secret_input));
        }
        if busy {
            form = form.child(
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
                    )
                    .child(
                        button(&theme, "signin-cancel", ButtonKind::Ghost, None, "Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    ),
            );
        } else {
            form = form.child(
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
            form = form.child(notice(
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
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.space_5)
                    .w_full()
                    .max_w(px(420.0))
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
                                    .size(px(36.0))
                                    .rounded(theme.radius_md)
                                    .bg(theme.accent)
                                    .child(icon(Icon::Terminal, 20.0, theme.accent_fg)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .t_code()
                                            .t_small()
                                            .text_color(theme.text_muted)
                                            .child("devspace"),
                                    )
                                    .child(
                                        div()
                                            .t_title()
                                            .text_color(theme.text_primary)
                                            .child("Sign in"),
                                    ),
                            ),
                    )
                    .child(div().t_body().text_color(theme.text_secondary).child(
                        "Use your Google account. Each account has its own projects, \
                                 tasks, notes, files, credentials and timesheet.",
                    ))
                    .child(form),
            )
    }
}
