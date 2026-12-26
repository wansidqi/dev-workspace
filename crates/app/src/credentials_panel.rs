//! The credentials vault view: per-project secrets, encrypted at rest (see
//! `devspace-storage::vault`). Opened from the sidebar, replaces the main
//! content.
//!
//! Secrets are decrypted only when the user asks. A revealed value hides
//! itself after [`REVEAL_FOR`], when the project changes, and when the view
//! closes; a copied value is removed from the clipboard after [`CLIPBOARD_FOR`]
//! if the clipboard still holds it. This screen is never see-through.

use crate::theme::TypeScale;
use std::time::Duration;

use devspace_core::{
    env_block_display_name, is_env_block_label, CredentialId, CredentialKind, CredentialMeta,
    ProjectId,
};
use devspace_storage::{Secret, VaultRecord};
use gpui::{
    div, prelude::*, px, relative, ClipboardItem, Context, Entity, FocusHandle, MouseButton,
    SharedString, Window,
};

use crate::date::format_date;
use crate::icon_button;
use crate::state::AppState;
use crate::text_input::TextInput;
use crate::theme::{GlassTheme, CODE_FONT};
use crate::ui::{self, icon, ButtonKind, Icon};

/// How long a revealed secret stays on screen.
const REVEAL_FOR: Duration = Duration::from_secs(15);
/// How long a copied secret stays on the clipboard.
const CLIPBOARD_FOR: Duration = Duration::from_secs(30);

type CloseHandler = Box<dyn Fn(&mut Window, &mut gpui::App)>;

/// The one secret currently shown.
struct Revealed {
    id: CredentialId,
    value: Secret<String>,
}

/// One key/value row in the `.env` editor.
struct EnvRow {
    key_input: Entity<TextInput>,
    value_input: Entity<TextInput>,
}

pub struct CredentialsPanel {
    state: Entity<AppState>,
    theme: GlassTheme,
    label_input: Entity<TextInput>,
    username_input: Entity<TextInput>,
    host_input: Entity<TextInput>,
    value_input: Entity<TextInput>,
    pin_input: Entity<TextInput>,
    /// The pin typed again, when choosing one.
    repeat_input: Entity<TextInput>,
    /// The key is being derived.
    unlocking: bool,
    /// The name, username and host inputs shown in place of a row's text
    /// while editing it. Separate from the add form so that stays put.
    rename_input: Entity<TextInput>,
    edit_username: Entity<TextInput>,
    edit_host: Entity<TextInput>,
    /// A new password for the credential being edited; empty keeps the old one.
    edit_value: Entity<TextInput>,
    /// The kind chosen for the credential being edited.
    edit_kind: CredentialKind,
    /// Kind given to the credential being added; the chip cycles it.
    kind: CredentialKind,
    /// The new-credential form is open. Closed by default so the saved list
    /// stays the focus of the screen.
    adding: bool,
    /// Focus for the view itself when no form input owns it.
    focus: FocusHandle,
    /// Result of the last action: (message, is_error).
    notice: Option<(String, bool)>,
    revealed: Option<Revealed>,
    /// Credential waiting for a second click on ✕.
    confirm_delete: Option<CredentialId>,
    /// Credential whose row is being edited in place.
    editing: Option<CredentialId>,
    /// Bumped whenever the revealed secret changes, so an old auto-hide timer
    /// cannot hide a newer reveal.
    epoch: u64,
    /// The name of the `.env` block being added or edited.
    env_name_input: Entity<TextInput>,
    /// The `.env` block as multiline `KEY=value` text in bulk mode.
    env_bulk_input: Entity<TextInput>,
    /// True when the `.env` editor is in bulk text mode instead of rows.
    env_bulk: bool,
    /// The key/value rows of the `.env` block while adding or editing it.
    env_rows: Vec<EnvRow>,
    /// The `.env` block being edited; `None` while adding a new one.
    env_edit_id: Option<CredentialId>,
    /// The `.env` editor is open.
    env_editing: bool,
    /// The decrypted `.env` block shown after Reveal, and which block it is.
    env_revealed: Option<(CredentialId, Secret<String>)>,
    /// The `.env` block waiting for a second click on delete.
    env_confirm_delete: Option<CredentialId>,
    /// Auto-hide epoch for the `.env` reveal, separate from individual rows.
    env_epoch: u64,
    /// Project the view last rendered for; a change hides any revealed secret.
    shown_project: Option<ProjectId>,
    pub on_close: Option<CloseHandler>,
}

impl CredentialsPanel {
    pub fn new(cx: &mut Context<Self>, state: Entity<AppState>, theme: GlassTheme) -> Self {
        let plain = |cx: &mut Context<Self>, placeholder: &'static str| {
            cx.new(|cx| {
                let mut input = TextInput::new(cx, placeholder, theme);
                // A failed save must not wipe what was typed.
                input.keep_on_confirm = true;
                input
            })
        };
        let label_input = plain(cx, "Label, e.g. production database");
        let username_input = plain(cx, "Username (optional)");
        let host_input = plain(cx, "Host, IP or link (optional)");
        let value_input = plain(cx, "Secret value");
        value_input.update(cx, |input, _| input.masked = true);
        let pin_input = plain(cx, "6-digit PIN");
        let repeat_input = plain(cx, "Type it again");
        for input in [&pin_input, &repeat_input] {
            input.update(cx, |input, _| input.masked = true);
            let me = cx.weak_entity();
            input.update(cx, |input, _| {
                input.on_confirm = Some(Box::new(move |_text, window, cx| {
                    let me = me.clone();
                    // Deferred: this input is mid-update and gets reset.
                    window.defer(cx, move |window, cx| {
                        me.update(cx, |this, cx| this.unlock(window, cx)).ok();
                    });
                }));
            });
        }
        let rename_input = plain(cx, "Label");
        let edit_username = plain(cx, "Username (optional)");
        let edit_host = plain(cx, "Host, IP or link (optional)");
        let edit_value = plain(cx, "New password (empty keeps the current one)");
        edit_value.update(cx, |input, _| input.masked = true);
        let env_name_input = plain(cx, "Name, e.g. frontend (empty for default)");
        let cancel_me = cx.weak_entity();
        env_name_input.update(cx, |input, _| {
            input.on_cancel = Some(Box::new(move |window, cx| {
                let me = cancel_me.clone();
                window.defer(cx, move |window, cx| {
                    me.update(cx, |this, cx| this.env_cancel_edit(window, cx))
                        .ok();
                });
            }));
        });
        let env_bulk_input = cx.new(|cx| {
            let mut input = TextInput::new(cx, "KEY=value", theme);
            input.multiline = true;
            input.min_rows = 6;
            input.keep_on_confirm = true;
            input
        });
        let cancel_me = cx.weak_entity();
        env_bulk_input.update(cx, |input, _| {
            input.on_cancel = Some(Box::new(move |window, cx| {
                let me = cancel_me.clone();
                window.defer(cx, move |window, cx| {
                    me.update(cx, |this, cx| this.env_cancel_edit(window, cx))
                        .ok();
                });
            }));
        });

        // Enter walks through the add form's boxes, then the last one saves.
        let me = cx.entity();
        value_input.update(cx, |input, _| {
            input.on_confirm = Some(Box::new(move |_value, window, cx| {
                me.update(cx, |this, cx| this.save(window, cx));
            }));
        });
        for (from, to) in [
            (&label_input, &username_input),
            (&username_input, &host_input),
            (&host_input, &value_input),
        ] {
            let next = to.clone();
            from.update(cx, |input, _| {
                input.on_confirm = Some(Box::new(move |_text, window, cx| {
                    let handle = next.read(cx).focus_handle.clone();
                    window.focus(&handle, cx);
                }));
            });
        }
        // Escape cancels the new-credential form, like the edit rows.
        for input in [&label_input, &username_input, &host_input, &value_input] {
            let cancel_me = cx.weak_entity();
            input.update(cx, |input, _| {
                input.on_cancel = Some(Box::new(move |window, cx| {
                    let me = cancel_me.clone();
                    window.defer(cx, move |window, cx| {
                        me.update(cx, |this, cx| this.cancel_add(window, cx)).ok();
                    });
                }));
            });
        }
        // While editing a row, Enter saves and Escape cancels. Both run
        // deferred: the pressed input is mid-update, and saving or cancelling
        // resets it, so the panel must not touch it from inside the handler.
        for input in [&rename_input, &edit_username, &edit_host, &edit_value] {
            let save_me = cx.weak_entity();
            let cancel_me = cx.weak_entity();
            input.update(cx, |input, _| {
                input.on_confirm = Some(Box::new(move |_text, window, cx| {
                    let me = save_me.clone();
                    window.defer(cx, move |window, cx| {
                        me.update(cx, |this, cx| this.save_edit(window, cx)).ok();
                    });
                }));
                input.on_cancel = Some(Box::new(move |window, cx| {
                    let me = cancel_me.clone();
                    window.defer(cx, move |window, cx| {
                        me.update(cx, |this, cx| this.cancel_edit(window, cx)).ok();
                    });
                }));
            });
        }
        Self {
            state,
            theme,
            label_input,
            username_input,
            host_input,
            value_input,
            pin_input,
            repeat_input,
            unlocking: false,
            rename_input,
            edit_username,
            edit_host,
            edit_value,
            edit_kind: CredentialKind::Password,
            kind: CredentialKind::Password,
            adding: false,
            focus: cx.focus_handle(),
            notice: None,
            revealed: None,
            confirm_delete: None,
            editing: None,
            epoch: 0,
            env_name_input,
            env_bulk_input,
            env_bulk: false,
            env_rows: Vec::new(),
            env_edit_id: None,
            env_editing: false,
            env_revealed: None,
            env_confirm_delete: None,
            env_epoch: 0,
            shown_project: None,
            on_close: None,
        }
    }

    /// A fresh key/value row for the `.env` editor.
    fn new_env_row(theme: GlassTheme, cx: &mut Context<Self>) -> EnvRow {
        let text_input = |cx: &mut Context<Self>, placeholder: &'static str| {
            cx.new(|cx| {
                let mut input = TextInput::new(cx, placeholder, theme);
                input.keep_on_confirm = true;
                input
            })
        };
        let key_input = text_input(cx, "KEY");
        let value_input = text_input(cx, "value");
        let value_handle = value_input.read(cx).focus_handle.clone();
        key_input.update(cx, |input, _| {
            input.on_confirm = Some(Box::new(move |_text, window, cx| {
                window.focus(&value_handle, cx);
            }));
        });
        let me = cx.weak_entity();
        for input in [&key_input, &value_input] {
            let me = me.clone();
            input.update(cx, |input, _| {
                input.on_cancel = Some(Box::new(move |window, cx| {
                    let me = me.clone();
                    window.defer(cx, move |window, cx| {
                        me.update(cx, |this, cx| this.env_cancel_edit(window, cx))
                            .ok();
                    });
                }));
            });
        }
        EnvRow {
            key_input,
            value_input,
        }
    }

    /// Appends an empty row to the `.env` editor and focuses its key field.
    fn env_add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = Self::new_env_row(self.theme, cx);
        let handle = row.key_input.read(cx).focus_handle.clone();
        self.env_rows.push(row);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Removes one row from the `.env` editor, keeping at least one row.
    fn env_remove_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.env_rows.len() {
            self.env_rows.remove(index);
        }
        if self.env_rows.is_empty() {
            let row = Self::new_env_row(self.theme, cx);
            self.env_rows.push(row);
        }
        cx.notify();
    }

    /// Switches the `.env` editor between key/value rows and bulk text.
    fn env_switch_mode(&mut self, bulk: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.env_bulk == bulk {
            return;
        }
        if bulk {
            let mut lines = Vec::new();
            for row in &self.env_rows {
                let key = row.key_input.read(cx).content.trim().to_string();
                let value = row.value_input.read(cx).content.to_string();
                if key.is_empty() && value.is_empty() {
                    continue;
                }
                lines.push(format!("{key}={value}"));
            }
            self.env_bulk_input
                .update(cx, |input, _| input.set_text_at_end(lines.join("\n")));
            self.env_bulk = true;
            let handle = self.env_bulk_input.read(cx).focus_handle.clone();
            window.focus(&handle, cx);
        } else {
            let text = self.env_bulk_input.read(cx).content.to_string();
            let normalized = match devspace_core::normalize_env_block(&text) {
                Ok(text) => text,
                Err(e) => {
                    self.notice = Some((e.to_string(), true));
                    cx.notify();
                    return;
                }
            };
            self.env_bulk = false;
            self.env_rows.clear();
            for (key, value) in devspace_core::env_block_rows(&normalized) {
                let row = Self::new_env_row(self.theme, cx);
                row.key_input
                    .update(cx, |input, _| input.set_text_selected(key));
                row.value_input
                    .update(cx, |input, _| input.set_text_at_end(value));
                self.env_rows.push(row);
            }
            if self.env_rows.is_empty() {
                self.env_rows.push(Self::new_env_row(self.theme, cx));
            }
            self.notice = None;
            let handle = self.env_rows[0].key_input.read(cx).focus_handle.clone();
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    /// Opens the `.env` editor for a new block.
    fn env_start_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.env_edit_id = None;
        self.env_editing = true;
        self.env_bulk = false;
        self.env_revealed = None;
        self.env_confirm_delete = None;
        self.notice = None;
        self.env_epoch += 1;
        self.env_name_input
            .update(cx, |input, _| input.set_text_selected(""));
        self.env_bulk_input
            .update(cx, |input, cx| input.reset(window, cx));
        self.env_rows.clear();
        self.env_rows.push(Self::new_env_row(self.theme, cx));
        let handle = self.env_name_input.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Opens the `.env` editor with one block's name and saved content.
    fn env_start_edit(&mut self, id: CredentialId, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.state.update(cx, |state, _| state.reveal_env_block(id));
        match result {
            Ok(Some(existing)) => {
                let name = self
                    .state
                    .read(cx)
                    .credentials
                    .iter()
                    .find(|c| c.id == id)
                    .and_then(|m| m.label.strip_prefix(devspace_core::ENV_CREDENTIAL_PREFIX))
                    .unwrap_or("")
                    .to_string();
                self.env_edit_id = Some(id);
                self.env_bulk = false;
                self.env_name_input
                    .update(cx, |input, _| input.set_text_selected(name));
                self.env_bulk_input
                    .update(cx, |input, _| input.set_text_at_end(existing.to_string()));
                self.env_rows.clear();
                for (key, value) in devspace_core::env_block_rows(existing.as_str()) {
                    let row = Self::new_env_row(self.theme, cx);
                    row.key_input
                        .update(cx, |input, _| input.set_text_selected(key));
                    row.value_input
                        .update(cx, |input, _| input.set_text_at_end(value));
                    self.env_rows.push(row);
                }
                if self.env_rows.is_empty() {
                    self.env_rows.push(Self::new_env_row(self.theme, cx));
                }
                self.env_editing = true;
                self.env_revealed = None;
                self.env_confirm_delete = None;
                self.notice = None;
                self.env_epoch += 1;
                let handle = self.env_rows[0].key_input.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
            }
            Ok(None) => {
                self.notice = Some(("That .env block no longer exists".into(), true));
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    fn env_cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.env_editing = false;
        self.env_edit_id = None;
        self.env_bulk = false;
        self.env_name_input
            .update(cx, |input, cx| input.reset(window, cx));
        self.env_bulk_input
            .update(cx, |input, cx| input.reset(window, cx));
        self.env_rows.clear();
        self.notice = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn env_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.env_name_input.read(cx).content.to_string();
        let content = if self.env_bulk {
            let text = self.env_bulk_input.read(cx).content.to_string();
            match devspace_core::normalize_env_block(&text) {
                Ok(text) => text,
                Err(e) => {
                    self.notice = Some((e.to_string(), true));
                    cx.notify();
                    return;
                }
            }
        } else {
            let rows: Vec<(String, String)> = self
                .env_rows
                .iter()
                .map(|row| {
                    (
                        row.key_input.read(cx).content.to_string(),
                        row.value_input.read(cx).content.to_string(),
                    )
                })
                .collect();
            match devspace_core::format_env_block_rows(&rows) {
                Ok(content) => content,
                Err(e) => {
                    self.notice = Some((e.to_string(), true));
                    cx.notify();
                    return;
                }
            }
        };
        let editing = self.env_edit_id;
        let was_empty = content.trim().is_empty();
        let result = self.state.update(cx, |state, cx| {
            let result = state.save_env_block(editing, &name, &content);
            cx.notify();
            result
        });
        match result {
            Ok(()) => {
                self.env_editing = false;
                self.env_edit_id = None;
                self.env_bulk = false;
                self.env_name_input
                    .update(cx, |input, cx| input.reset(window, cx));
                self.env_bulk_input
                    .update(cx, |input, cx| input.reset(window, cx));
                self.env_rows.clear();
                self.env_revealed = None;
                self.env_confirm_delete = None;
                self.env_epoch += 1;
                window.focus(&self.focus, cx);
                self.notice = Some((
                    if was_empty {
                        "Environment variables removed".into()
                    } else {
                        "Environment variables saved and encrypted".into()
                    },
                    false,
                ));
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    fn env_hide_revealed(&mut self, cx: &mut Context<Self>) {
        self.env_revealed = None;
        self.env_epoch += 1;
        cx.notify();
    }

    fn env_reveal(&mut self, id: CredentialId, cx: &mut Context<Self>) {
        self.env_confirm_delete = None;
        let result = self.state.update(cx, |state, _| state.reveal_env_block(id));
        match result {
            Ok(Some(value)) => {
                self.env_epoch += 1;
                let epoch = self.env_epoch;
                self.env_revealed = Some((id, value));
                self.notice = None;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(REVEAL_FOR).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.env_epoch == epoch {
                            this.env_hide_revealed(cx);
                        }
                    });
                })
                .detach();
            }
            Ok(None) => {
                self.env_revealed = None;
                self.notice = Some(("That .env block no longer exists".into(), true));
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    /// Copies secret text to the clipboard and clears it after the timeout if
    /// it is still what the clipboard holds.
    fn copy_secret(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.notice = Some((
            format!(
                "Copied; the clipboard clears in {}s",
                CLIPBOARD_FOR.as_secs()
            ),
            false,
        ));
        cx.spawn(async move |_this, cx| {
            cx.background_executor().timer(CLIPBOARD_FOR).await;
            cx.update(|cx| {
                // Only clear what we put there, not something copied since.
                let still_ours = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .is_some_and(|current| current == text);
                if still_ours {
                    cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                }
            });
        })
        .detach();
    }

    /// Copies one revealed `.env` value.
    fn env_copy_value(&mut self, value: String, cx: &mut Context<Self>) {
        self.env_confirm_delete = None;
        self.copy_secret(value, cx);
        cx.notify();
    }

    fn env_copy(&mut self, id: CredentialId, cx: &mut Context<Self>) {
        self.env_confirm_delete = None;
        let result = self.state.update(cx, |state, _| state.reveal_env_block(id));
        match result {
            Ok(Some(value)) => self.copy_secret(value.to_string(), cx),
            Ok(None) => {
                self.notice = Some(("That .env block no longer exists".into(), true));
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    fn env_delete(&mut self, id: CredentialId, cx: &mut Context<Self>) {
        if self.env_confirm_delete != Some(id) {
            self.env_confirm_delete = Some(id);
            cx.notify();
            return;
        }
        self.env_confirm_delete = None;
        let result = self.state.update(cx, |state, cx| {
            let result = state.delete_env_block(id);
            cx.notify();
            result
        });
        match result {
            Ok(()) => {
                if self.env_edit_id == Some(id) {
                    self.env_editing = false;
                    self.env_edit_id = None;
                    self.env_bulk = false;
                    self.env_name_input.update(cx, |input, cx| {
                        input.set_text_selected("");
                        cx.notify();
                    });
                    self.env_bulk_input.update(cx, |input, cx| {
                        input.set_text_selected("");
                        cx.notify();
                    });
                    self.env_rows.clear();
                }
                if self
                    .env_revealed
                    .as_ref()
                    .is_some_and(|(shown, _)| *shown == id)
                {
                    self.env_revealed = None;
                    self.env_epoch += 1;
                }
                self.notice = Some(("Environment variables deleted".into(), false));
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    /// Turns a row's name, username and host into inputs holding their values.
    fn start_edit(&mut self, id: CredentialId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meta) = self
            .state
            .read(cx)
            .credentials
            .iter()
            .find(|c| c.id == id)
            .cloned()
        else {
            return;
        };
        self.confirm_delete = None;
        self.editing = Some(id);
        self.edit_kind = meta.kind;
        self.rename_input
            .update(cx, |i, _| i.set_text_selected(meta.label));
        self.edit_username
            .update(cx, |i, _| i.set_text_selected(meta.username));
        self.edit_host
            .update(cx, |i, _| i.set_text_selected(meta.host));
        let handle = self.rename_input.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
        self.notice = None;
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.reset_edit_inputs(window, cx);
        self.notice = None;
        cx.notify();
    }

    fn reset_edit_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [
            &self.rename_input,
            &self.edit_username,
            &self.edit_host,
            &self.edit_value,
        ] {
            input.update(cx, |i, cx| i.reset(window, cx));
        }
    }

    /// Saves the edited name, username and host; kind and secret stay.
    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing else {
            return;
        };
        let label = self.rename_input.read(cx).content.to_string();
        let username = self.edit_username.read(cx).content.to_string();
        let host = self.edit_host.read(cx).content.to_string();
        let new_value = self.edit_value.read(cx).content.to_string();
        let kind = self.edit_kind;
        let result = self.state.update(cx, |state, cx| {
            // An empty password box keeps the current secret.
            let value = (!new_value.is_empty()).then_some(new_value.as_str());
            let r = state.edit_credential(id, &label, kind, (&username, &host), value);
            cx.notify();
            r
        });
        match result {
            Ok(()) => {
                self.editing = None;
                self.reset_edit_inputs(window, cx);
                // A shown secret may be the old one.
                self.revealed = None;
                self.epoch += 1;
                self.notice = Some(("Changes saved".into(), false));
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    /// Hides the revealed single credential without touching the `.env` block.
    fn hide_revealed(&mut self, cx: &mut Context<Self>) {
        self.revealed = None;
        self.confirm_delete = None;
        self.epoch += 1;
        cx.notify();
    }

    /// Clears the new-credential inputs without a window (project switch,
    /// leaving the view), so no typed secret lingers hidden.
    fn clear_add_inputs(&mut self, cx: &mut Context<Self>) {
        for input in [
            &self.label_input,
            &self.username_input,
            &self.host_input,
            &self.value_input,
        ] {
            input.update(cx, |input, cx| {
                input.set_text_selected("");
                cx.notify();
            });
        }
    }

    /// Opens the new-credential form with empty inputs and focuses its name.
    fn start_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = true;
        self.notice = None;
        self.confirm_delete = None;
        self.editing = None;
        self.clear_add_inputs(cx);
        self.kind = CredentialKind::Password;
        let handle = self.label_input.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Closes the new-credential form, discarding what was typed.
    fn cancel_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.adding {
            return;
        }
        self.adding = false;
        self.notice = None;
        for input in [
            &self.label_input,
            &self.username_input,
            &self.host_input,
            &self.value_input,
        ] {
            input.update(cx, |input, cx| input.reset(window, cx));
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Wipes every revealed secret, any pending delete confirmation and the
    /// `.env` editor.
    pub fn hide_secrets(&mut self, cx: &mut Context<Self>) {
        self.adding = false;
        self.clear_add_inputs(cx);
        self.revealed = None;
        self.confirm_delete = None;
        self.epoch += 1;
        self.env_revealed = None;
        self.env_confirm_delete = None;
        self.env_editing = false;
        self.env_edit_id = None;
        self.env_bulk = false;
        self.env_name_input.update(cx, |input, cx| {
            input.set_text_selected("");
            cx.notify();
        });
        self.env_bulk_input.update(cx, |input, cx| {
            input.set_text_selected("");
            cx.notify();
        });
        self.env_rows.clear();
        self.env_epoch += 1;
        cx.notify();
    }

    /// Clears the whole form after an account switch, including typed secrets
    /// and a revealed value.
    pub fn reset_for_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.revealed = None;
        self.confirm_delete = None;
        self.editing = None;
        self.adding = false;
        self.unlocking = false;
        self.kind = CredentialKind::Password;
        self.edit_kind = CredentialKind::Password;
        self.notice = None;
        self.shown_project = None;
        self.epoch += 1;
        self.env_revealed = None;
        self.env_confirm_delete = None;
        self.env_editing = false;
        self.env_edit_id = None;
        self.env_bulk = false;
        self.env_epoch += 1;
        for input in [
            &self.label_input,
            &self.username_input,
            &self.host_input,
            &self.value_input,
            &self.pin_input,
            &self.repeat_input,
            &self.rename_input,
            &self.edit_username,
            &self.edit_host,
            &self.edit_value,
            &self.env_name_input,
            &self.env_bulk_input,
        ] {
            input.update(cx, |input, cx| input.reset(window, cx));
        }
        self.env_rows.clear();
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = self.label_input.read(cx).content.to_string();
        let username = self.username_input.read(cx).content.to_string();
        let host = self.host_input.read(cx).content.to_string();
        let value = self.value_input.read(cx).content.to_string();
        let kind = self.kind;
        let result = self.state.update(cx, |state, cx| {
            let r = state
                .add_credential(&label, kind, &username, &host, &value)
                .map(|_| ());
            cx.notify();
            r
        });
        match result {
            Ok(()) => {
                for input in [
                    &self.label_input,
                    &self.username_input,
                    &self.host_input,
                    &self.value_input,
                ] {
                    input.update(cx, |i, cx| i.reset(window, cx));
                }
                self.adding = false;
                self.kind = CredentialKind::Password;
                window.focus(&self.focus, cx);
                self.notice = Some(("Saved and encrypted".into(), false));
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    /// Derives the key from the typed pin, off the UI thread.
    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlocking {
            return;
        }
        let record = match self.state.read(cx).vault_record() {
            Ok(record) => record,
            Err(message) => {
                self.notice = Some((message, true));
                cx.notify();
                return;
            }
        };
        let pin = Secret::new(self.pin_input.read(cx).content.to_string());
        if pin.is_empty() {
            return;
        }
        if record.is_none() {
            let repeat = Secret::new(self.repeat_input.read(cx).content.to_string());
            if repeat.is_empty() {
                let handle = self.repeat_input.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
                return;
            }
            if *repeat != *pin {
                self.notice = Some(("The two PINs differ".into(), true));
                cx.notify();
                return;
            }
        }
        self.unlocking = true;
        self.notice = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        match record {
                            Some(record) => record.unlock(&pin).map(|vault| (vault, None)),
                            None => VaultRecord::create(&pin)
                                .map(|(record, vault)| (vault, Some(record))),
                        }
                    })
                    .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.unlocking = false;
                let opened = result.map_err(|e| e.to_string()).and_then(|(vault, new)| {
                    this.state
                        .update(cx, |state, _| state.open_vault(vault, new.as_ref()))
                });
                match opened {
                    Ok(()) => {
                        for input in [&this.pin_input, &this.repeat_input] {
                            input.update(cx, |i, cx| i.reset(window, cx));
                        }
                        this.notice = Some(("Vault unlocked".into(), false));
                    }
                    Err(message) => this.notice = Some((message, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks for the pin, or has the user choose one the first time.
    fn unlock_form(&self, choosing: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let (title, hint) = if choosing {
            (
                "Choose a 6-digit PIN",
                "It unlocks your credentials on every computer and is not stored anywhere: if you \
                 forget it, they cannot be recovered.",
            )
        } else {
            (
                "Vault locked",
                "Enter your PIN. It is asked once each time the app starts.",
            )
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(460.0))
            .gap(theme.space_3)
            .p(theme.space_4)
            .rounded(theme.radius_lg)
            .bg(theme.surface_raised)
            .border_1()
            .border_color(theme.border_light)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_2)
                    .child(icon(Icon::Lock, 14.0, theme.accent))
                    .child(
                        div()
                            .t_body()
                            .t_strong()
                            .text_color(theme.text_primary)
                            .child(title),
                    ),
            )
            .child(div().t_small().text_color(theme.text_secondary).child(hint))
            .child(self.field("PIN", &self.pin_input))
            .when(choosing, |el| {
                el.child(self.field("REPEAT PIN", &self.repeat_input))
            })
            .child(
                div().flex().child(
                    ui::button(
                        &theme,
                        "cred-unlock",
                        ButtonKind::Primary,
                        Some(Icon::Lock),
                        if self.unlocking {
                            "Working…"
                        } else if choosing {
                            "Set PIN"
                        } else {
                            "Unlock"
                        },
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
                ),
            )
            .into_any_element()
    }

    fn reveal(&mut self, id: CredentialId, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let result = self
            .state
            .update(cx, |state, _| state.reveal_credential(id));
        match result {
            Ok(value) => {
                self.epoch += 1;
                let epoch = self.epoch;
                self.revealed = Some(Revealed { id, value });
                self.notice = None;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(REVEAL_FOR).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.epoch == epoch {
                            this.hide_revealed(cx);
                        }
                    });
                })
                .detach();
            }
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    fn copy(&mut self, id: CredentialId, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let result = self
            .state
            .update(cx, |state, _| state.reveal_credential(id));
        match result {
            Ok(value) => self.copy_secret(value.to_string(), cx),
            Err(message) => self.notice = Some((message, true)),
        }
        cx.notify();
    }

    /// Copies a username or host. Not a secret, so no auto-clear.
    fn copy_plain(&mut self, what: &str, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.notice = Some((format!("{what} copied"), false));
        cx.notify();
    }

    /// A username or host on a row's meta line, with its own copy button.
    fn plain_field(
        &self,
        id: (&'static str, u64),
        what: &'static str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let owned = text.to_string();
        div()
            .flex()
            .items_center()
            .gap(theme.space_1)
            .min_w(px(0.0))
            .child(
                div()
                    .flex_none()
                    .t_micro()
                    .text_color(theme.text_muted)
                    .child(what.to_uppercase()),
            )
            .child(
                div()
                    .truncate()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(text.to_string())),
            )
            .child(
                ui::icon_button(&theme, Icon::Copy, id, theme.text_primary)
                    .flex_none()
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.copy_plain(what, owned.clone(), cx)),
                    ),
            )
            .into_any_element()
    }

    fn delete(&mut self, id: CredentialId, cx: &mut Context<Self>) {
        if self.confirm_delete != Some(id) {
            self.confirm_delete = Some(id);
            cx.notify();
            return;
        }
        self.confirm_delete = None;
        if self.revealed.as_ref().is_some_and(|r| r.id == id) {
            self.revealed = None;
            self.epoch += 1;
        }
        self.state.update(cx, |state, cx| {
            state.delete_credential(id);
            cx.notify();
        });
        self.notice = Some(("Deleted".into(), false));
        cx.notify();
    }

    fn row(&self, meta: &CredentialMeta, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let id = meta.id;
        let uid = id.0 as u64;
        let shown = self
            .revealed
            .as_ref()
            .filter(|r| r.id == id)
            .map(|r| SharedString::from(r.value.to_string()));
        let confirming = self.confirm_delete == Some(id);
        let is_shown = shown.is_some();
        if self.editing == Some(id) {
            return self.edit_row(meta, cx);
        }
        div()
            .flex()
            .flex_col()
            .gap(theme.space_2)
            .px(theme.space_2)
            .py(theme.space_3)
            .border_b_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_3)
                    .child(icon(Icon::Key, 16.0, theme.text_muted))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.space_1)
                                    .child(
                                        div()
                                            .t_body()
                                            .t_strong()
                                            .text_color(theme.text_primary)
                                            .truncate()
                                            .child(SharedString::from(meta.label.clone())),
                                    )
                                    .child(
                                        ui::icon_button(
                                            &theme,
                                            Icon::Pencil,
                                            ("cred-edit", uid),
                                            theme.text_primary,
                                        )
                                        .flex_none()
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.start_edit(id, window, cx)
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_x(theme.space_4)
                                    .gap_y(theme.space_1)
                                    .t_small()
                                    .t_code()
                                    .text_color(theme.text_muted)
                                    .when(!meta.username.is_empty(), |el| {
                                        el.child(self.plain_field(
                                            ("cred-user-copy", uid),
                                            "Username",
                                            &meta.username,
                                            cx,
                                        ))
                                    })
                                    .when(!meta.host.is_empty(), |el| {
                                        el.child(self.plain_field(
                                            ("cred-host-copy", uid),
                                            "Host",
                                            &meta.host,
                                            cx,
                                        ))
                                    })
                                    // The secret itself is never drawn here, only
                                    // what kind it is; Reveal shows it below.
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(theme.space_1)
                                            .child(
                                                div()
                                                    .t_micro()
                                                    .text_color(theme.text_muted)
                                                    .child(meta.kind.label().to_uppercase()),
                                            )
                                            .child(
                                                div()
                                                    .text_color(theme.text_secondary)
                                                    .child("••••••••"),
                                            ),
                                    )
                                    .child(format!("added {}", format_date(meta.created_at))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(theme.space_1)
                            .child(
                                ui::button(
                                    &theme,
                                    ("cred-reveal", uid),
                                    ButtonKind::Secondary,
                                    Some(if is_shown { Icon::EyeOff } else { Icon::Eye }),
                                    if is_shown { "Hide" } else { "Reveal" },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if this.revealed.as_ref().is_some_and(|r| r.id == id) {
                                            this.hide_revealed(cx);
                                        } else {
                                            this.reveal(id, cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                ui::button(
                                    &theme,
                                    ("cred-copy", uid),
                                    ButtonKind::Ghost,
                                    Some(Icon::Copy),
                                    "Copy",
                                )
                                .on_click(cx.listener(move |this, _, _, cx| this.copy(id, cx))),
                            )
                            .child(if confirming {
                                ui::button(
                                    &theme,
                                    ("cred-delete", uid),
                                    ButtonKind::Danger,
                                    Some(Icon::Trash),
                                    "Click again to delete",
                                )
                                .on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx)))
                                .into_any_element()
                            } else {
                                icon_button(&theme, "✕", ("cred-delete", uid))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.delete(id, cx)),
                                    )
                                    .into_any_element()
                            }),
                    ),
            )
            .when_some(shown, |el, value| {
                el.child(
                    div()
                        .ml(px(28.0))
                        .px(theme.space_3)
                        .py(theme.space_2)
                        .rounded(theme.radius_md)
                        .bg(theme.surface_sunken)
                        .border_1()
                        .border_color(theme.border_light)
                        .font_family(CODE_FONT)
                        .t_body()
                        .text_color(theme.text_primary)
                        .child(value),
                )
            })
            .into_any_element()
    }
}

impl CredentialsPanel {
    /// A form field: a small uppercase label over its input.
    fn field(&self, label: &'static str, input: &Entity<TextInput>) -> gpui::Div {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .gap(theme.space_1)
            .min_w(px(0.0))
            .child(
                div()
                    .t_micro()
                    .t_code()
                    .text_color(theme.text_muted)
                    .child(label),
            )
            .child(input.clone())
    }

    /// The TYPE choice (password, API key, token, SSH key, other), shared by
    /// the new-credential form and the edit card. `editing` picks which of the
    /// two selections a click changes.
    fn kind_field(&self, kind: CredentialKind, editing: bool, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let scope = if editing {
            "cred-edit-kind"
        } else {
            "cred-kind"
        };
        div()
            .flex()
            .flex_col()
            .gap(theme.space_1)
            .child(
                div()
                    .t_micro()
                    .t_code()
                    .text_color(theme.text_muted)
                    .child("TYPE"),
            )
            .child(
                ui::segmented(&theme).children(CredentialKind::ALL.iter().map(|&k| {
                    ui::segment(&theme, (scope, k as u64), k.label(), k == kind).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if editing {
                                this.edit_kind = k;
                            } else {
                                this.kind = k;
                            }
                            cx.notify();
                        }),
                    )
                })),
            )
    }

    /// The new-credential form, shown in a modal over the vault view.
    fn add_form(&self, kind: CredentialKind, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        div()
            .id("cred-add-modal")
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(720.0))
            .max_h_full()
            .overflow_y_scroll()
            .gap(theme.space_3)
            .p(theme.space_5)
            .rounded(theme.radius_lg)
            .bg(theme.surface_solid)
            .border_1()
            .border_color(theme.border_strong)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme.space_2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.space_2)
                            .child(icon(Icon::Plus, 14.0, theme.accent))
                            .child(
                                div()
                                    .t_body()
                                    .t_strong()
                                    .text_color(theme.text_primary)
                                    .child("New credential"),
                            ),
                    )
                    .child(
                        ui::icon_button(&theme, Icon::X, "cred-add-close", theme.text_primary)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.cancel_add(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.space_3)
                    .child(
                        self.field("NAME", &self.label_input)
                            .flex_1()
                            .min_w(px(180.0)),
                    )
                    .child(
                        self.field("USERNAME", &self.username_input)
                            .flex_1()
                            .min_w(px(180.0)),
                    )
                    .child(
                        self.field("HOST OR LINK", &self.host_input)
                            .flex_1()
                            .min_w(px(180.0)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.space_3)
                    .child(
                        self.field("PASSWORD OR SECRET", &self.value_input)
                            .flex_1()
                            .min_w(px(260.0)),
                    )
                    .child(self.kind_field(kind, false, cx).flex_none()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.space_2)
                    .child(
                        ui::button(
                            &theme,
                            "cred-save",
                            ButtonKind::Primary,
                            Some(Icon::Plus),
                            "Save credential",
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
                    .child(
                        ui::button(&theme, "cred-cancel", ButtonKind::Ghost, None, "Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.cancel_add(window, cx)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(160.0))
                            .text_right()
                            .t_small()
                            .t_code()
                            .text_color(theme.text_muted)
                            .child("Enter next field · Ctrl+S save · Esc cancel"),
                    ),
            )
            .into_any_element()
    }

    /// The credential being edited, in place: a compact card with labelled
    /// fields (name, username, host or link, new password) and Save / Cancel.
    fn edit_row(&self, meta: &CredentialMeta, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let uid = meta.id.0 as u64;
        div()
            .flex()
            .items_start()
            .gap(theme.space_3)
            .px(theme.space_2)
            .py(theme.space_3)
            .border_b_1()
            .border_color(theme.border_subtle)
            .child(div().mt(px(2.0)).child(icon(Icon::Key, 16.0, theme.accent)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .max_w(px(720.0))
                    .gap(theme.space_3)
                    .p(theme.space_4)
                    .rounded(theme.radius_md)
                    .bg(theme.surface_raised)
                    .border_1()
                    .border_color(theme.border_light)
                    .child(self.field("NAME", &self.rename_input))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(theme.space_3)
                            .child(
                                self.field("USERNAME", &self.edit_username)
                                    .flex_1()
                                    .min_w(px(200.0)),
                            )
                            .child(
                                self.field("HOST OR LINK", &self.edit_host)
                                    .flex_1()
                                    .min_w(px(200.0)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.space_1)
                            .child(self.field("PASSWORD", &self.edit_value))
                            .child(
                                div()
                                    .t_small()
                                    .text_color(theme.text_muted)
                                    .child("Leave empty to keep the current password."),
                            ),
                    )
                    .child(self.kind_field(self.edit_kind, true, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.space_2)
                            .child(
                                ui::button(
                                    &theme,
                                    ("cred-edit-save", uid),
                                    ButtonKind::Primary,
                                    Some(Icon::Check),
                                    "Save",
                                )
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.save_edit(window, cx)),
                                ),
                            )
                            .child(
                                ui::button(
                                    &theme,
                                    ("cred-edit-cancel", uid),
                                    ButtonKind::Ghost,
                                    None,
                                    "Cancel",
                                )
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)),
                                ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_right()
                                    .t_small()
                                    .t_code()
                                    .text_color(theme.text_muted)
                                    .child("Ctrl+S save · Esc cancel"),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl CredentialsPanel {
    fn env_editor_card(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let mode_toggle = ui::segmented(&theme).children([
            ui::segment(
                &theme,
                ("cred-env-mode", 0u64),
                "One by one",
                !self.env_bulk,
            )
            .on_click(cx.listener(|this, _, window, cx| this.env_switch_mode(false, window, cx))),
            ui::segment(&theme, ("cred-env-mode", 1u64), "Bulk text", self.env_bulk).on_click(
                cx.listener(|this, _, window, cx| this.env_switch_mode(true, window, cx)),
            ),
        ]);
        let hint = if self.env_bulk {
            "Paste or type KEY=value lines, one per line. Lines starting with # are \
             comments. Leave the name empty for the default block."
        } else {
            "Add one row per variable. Leave the name empty for the default block. \
             Empty rows are ignored; values are visible while editing and encrypted \
             when saved."
        };
        let variables = if self.env_bulk {
            self.field("ENVIRONMENT VARIABLES (.env)", &self.env_bulk_input)
                .t_code()
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(theme.space_2)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.space_2)
                        .child(
                            div()
                                .flex_1()
                                .t_micro()
                                .t_code()
                                .text_color(theme.text_muted)
                                .child("KEY"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .t_micro()
                                .t_code()
                                .text_color(theme.text_muted)
                                .child("VALUE"),
                        )
                        .child(div().w(px(28.0))),
                )
                .children(self.env_rows.iter().enumerate().map(|(ix, row)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.space_2)
                        .child(div().flex_1().min_w(px(0.0)).child(row.key_input.clone()))
                        .child(div().flex_1().min_w(px(0.0)).child(row.value_input.clone()))
                        .child(if self.env_rows.len() > 1 {
                            ui::icon_button(
                                &theme,
                                Icon::Trash,
                                ("cred-env-remove-row", ix as u64),
                                theme.text_primary,
                            )
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.env_remove_row(ix, cx)),
                            )
                            .into_any_element()
                        } else {
                            div().w(px(28.0)).into_any_element()
                        })
                }))
                .child(
                    div().flex().child(
                        ui::button(
                            &theme,
                            "cred-env-add-row",
                            ButtonKind::Secondary,
                            Some(Icon::Plus),
                            "Add variable",
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.env_add_row(window, cx))),
                    ),
                )
                .into_any_element()
        };
        div()
            .id("cred-env-modal")
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(820.0))
            .max_h_full()
            .overflow_y_scroll()
            .gap(theme.space_3)
            .p(theme.space_5)
            .rounded(theme.radius_lg)
            .bg(theme.surface_solid)
            .border_1()
            .border_color(theme.border_strong)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme.space_2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.space_2)
                            .child(icon(Icon::Pencil, 14.0, theme.accent))
                            .child(
                                div()
                                    .t_body()
                                    .t_strong()
                                    .text_color(theme.text_primary)
                                    .child(if self.env_edit_id.is_some() {
                                        "Edit .env block"
                                    } else {
                                        "Add .env block"
                                    }),
                            ),
                    )
                    .child(
                        ui::icon_button(&theme, Icon::X, "cred-env-close", theme.text_primary)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.env_cancel_edit(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .max_w(px(760.0))
                    .t_small()
                    .text_color(theme.text_secondary)
                    .child(hint),
            )
            .child(self.field("NAME (OPTIONAL)", &self.env_name_input))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.space_2)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(theme.space_2)
                            .child(
                                div()
                                    .t_micro()
                                    .t_code()
                                    .text_color(theme.text_muted)
                                    .child("VARIABLES (.env)"),
                            )
                            .child(mode_toggle),
                    )
                    .child(variables),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_2)
                    .child(
                        ui::button(
                            &theme,
                            "cred-env-save",
                            ButtonKind::Primary,
                            Some(Icon::Check),
                            "Save",
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.env_save(window, cx))),
                    )
                    .child(
                        ui::button(&theme, "cred-env-cancel", ButtonKind::Ghost, None, "Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.env_cancel_edit(window, cx)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_right()
                            .t_small()
                            .t_code()
                            .text_color(theme.text_muted)
                            .child("Ctrl+S save, Esc cancel"),
                    ),
            )
            .into_any_element()
    }

    /// One `.env` block row: name, actions and the revealed text when shown.
    fn env_block_row(&self, meta: &CredentialMeta, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let id = meta.id;
        let uid = id.0 as u64;
        let name = env_block_display_name(&meta.label);
        let shown = self
            .env_revealed
            .as_ref()
            .filter(|(shown, _)| *shown == id)
            .map(|(_, value)| {
                let raw = value.to_string();
                let rows = devspace_core::env_block_rows(&raw);
                (rows, raw)
            });
        let is_shown = shown.is_some();
        let confirming = self.env_confirm_delete == Some(id);
        div()
            .flex()
            .flex_col()
            .gap(theme.space_2)
            .py(theme.space_3)
            .border_t_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_3)
                    .child(icon(Icon::Terminal, 15.0, theme.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .t_body()
                            .t_strong()
                            .text_color(theme.text_primary)
                            .truncate()
                            .child(SharedString::from(name)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(theme.space_1)
                            .child(
                                ui::button(
                                    &theme,
                                    ("cred-env-reveal", uid),
                                    ButtonKind::Secondary,
                                    Some(if is_shown { Icon::EyeOff } else { Icon::Eye }),
                                    if is_shown { "Hide" } else { "Reveal" },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if this
                                            .env_revealed
                                            .as_ref()
                                            .is_some_and(|(shown, _)| *shown == id)
                                        {
                                            this.env_hide_revealed(cx);
                                        } else {
                                            this.env_reveal(id, cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                ui::button(
                                    &theme,
                                    ("cred-env-edit", uid),
                                    ButtonKind::Ghost,
                                    Some(Icon::Pencil),
                                    "Edit",
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| this.env_start_edit(id, window, cx),
                                )),
                            )
                            .child(
                                ui::button(
                                    &theme,
                                    ("cred-env-copy", uid),
                                    ButtonKind::Ghost,
                                    Some(Icon::Copy),
                                    "Copy",
                                )
                                .on_click(cx.listener(move |this, _, _, cx| this.env_copy(id, cx))),
                            )
                            .child(if confirming {
                                ui::button(
                                    &theme,
                                    ("cred-env-delete", uid),
                                    ButtonKind::Danger,
                                    Some(Icon::Trash),
                                    "Click again to delete",
                                )
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.env_delete(id, cx)),
                                )
                                .into_any_element()
                            } else {
                                ui::icon_button(
                                    &theme,
                                    Icon::Trash,
                                    ("cred-env-delete", uid),
                                    theme.text_primary,
                                )
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.env_delete(id, cx)),
                                )
                                .into_any_element()
                            }),
                    ),
            )
            .when_some(shown, |el, (rows, raw)| {
                if rows.is_empty() {
                    el.child(
                        div()
                            .w_full()
                            .px(theme.space_3)
                            .py(theme.space_2)
                            .rounded(theme.radius_md)
                            .bg(theme.surface_sunken)
                            .border_1()
                            .border_color(theme.border_light)
                            .font_family(CODE_FONT)
                            .t_body()
                            .text_color(theme.text_primary)
                            .line_height(relative(1.5))
                            .whitespace_normal()
                            .child(SharedString::from(raw)),
                    )
                } else {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.space_1)
                            .w_full()
                            .px(theme.space_3)
                            .py(theme.space_2)
                            .rounded(theme.radius_md)
                            .bg(theme.surface_sunken)
                            .border_1()
                            .border_color(theme.border_light)
                            .children(rows.into_iter().enumerate().map(|(ix, (key, value))| {
                                let copy_id = gpui::ElementId::Name(
                                    format!("cred-env-copy-value-{uid}-{ix}").into(),
                                );
                                let value_for_copy = value.clone();
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.space_2)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .items_baseline()
                                            .gap(theme.space_2)
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .max_w(px(200.0))
                                                    .truncate()
                                                    .t_code()
                                                    .t_small()
                                                    .text_color(theme.text_muted)
                                                    .child(SharedString::from(key)),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .font_family(CODE_FONT)
                                                    .t_small()
                                                    .text_color(theme.text_primary)
                                                    .whitespace_normal()
                                                    .child(SharedString::from(value)),
                                            ),
                                    )
                                    .child(
                                        ui::icon_button(
                                            &theme,
                                            Icon::Copy,
                                            copy_id,
                                            theme.text_primary,
                                        )
                                        .flex_none()
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.env_copy_value(value_for_copy.clone(), cx)
                                            }),
                                        ),
                                    )
                            })),
                    )
                }
            })
            .into_any_element()
    }

    /// The list of `.env` blocks and the button that adds another one. Sits
    /// below the individual credentials as the vault's secondary group.
    fn env_list_card(&self, blocks: &[CredentialMeta], cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.space_3)
            .p(theme.space_4)
            .rounded(theme.radius_lg)
            .bg(theme.surface_raised)
            .border_1()
            .border_color(theme.border_light)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(theme.space_2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.space_2)
                            .child(icon(Icon::Terminal, 15.0, theme.accent))
                            .child(
                                div()
                                    .t_body()
                                    .t_strong()
                                    .text_color(theme.text_primary)
                                    .child("Environment variables (.env)"),
                            ),
                    )
                    .child(
                        ui::button(
                            &theme,
                            "cred-env-add",
                            ButtonKind::Secondary,
                            Some(Icon::Plus),
                            "Add .env block",
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.env_start_add(window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .max_w(px(760.0))
                    .t_small()
                    .text_color(theme.text_secondary)
                    .child(
                        "Encrypted blocks of KEY=value lines, one per category (for example \
                         frontend, backend, database). Each block stays hidden until you \
                         reveal it. Individual credentials above stay separate.",
                    ),
            )
            .when(!blocks.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .children(blocks.iter().map(|meta| self.env_block_row(meta, cx))),
                )
            })
            .into_any_element()
    }

    fn env_section(&self, blocks: &[CredentialMeta], cx: &mut Context<Self>) -> gpui::AnyElement {
        self.env_list_card(blocks, cx)
    }

    /// Wraps a form card in the dimmed, centered modal backdrop. Clicking the
    /// backdrop outside the card closes the open form.
    fn modal_overlay(&self, content: gpui::AnyElement, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let backdrop = div()
            .id("cred-modal-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(theme.space_4)
            .bg(theme.scrim)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.env_editing {
                        this.env_cancel_edit(window, cx);
                    } else if this.adding {
                        this.cancel_add(window, cx);
                    }
                }),
            )
            .child(crate::motion::enter(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .max_w_full()
                    .max_h_full()
                    .child(content),
                "cred-modal-enter",
                crate::motion::STANDARD,
            ));
        crate::motion::enter_by(backdrop, "cred-modal-fade", crate::motion::FAST, 0.0)
            .into_any_element()
    }

    /// The primary group: saved individual credentials. New credentials are
    /// added from the modal opened by the header button.
    fn credentials_region(
        &self,
        creds: &[CredentialMeta],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        if creds.is_empty() {
            return ui::empty_state(
                &theme,
                Icon::Key,
                "No individual credentials yet",
                "Press New credential to add a password, token or key. The .env blocks are stored separately.",
                None,
            )
            .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.space_4)
            .when(!creds.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme.space_2)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme.space_2)
                                .px(theme.space_2)
                                .child(icon(Icon::Key, 15.0, theme.accent))
                                .child(
                                    div()
                                        .t_body()
                                        .t_strong()
                                        .text_color(theme.text_primary)
                                        .child("Individual credentials"),
                                )
                                .child(
                                    div()
                                        .t_small()
                                        .t_code()
                                        .text_color(theme.text_muted)
                                        .child(creds.len().to_string()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .border_t_1()
                                .border_color(theme.border_subtle)
                                .children(creds.iter().map(|meta| self.row(meta, cx))),
                        ),
                )
            })
            .into_any_element()
    }

    /// Encryption and editing notes, kept quiet at the foot of the view.
    fn security_note(&self) -> gpui::AnyElement {
        let theme = self.theme;
        div()
            .flex()
            .items_start()
            .gap(theme.space_3)
            .px(theme.space_2)
            .py(theme.space_2)
            .child(
                div()
                    .mt(px(2.0))
                    .child(icon(Icon::Lock, 14.0, theme.text_muted)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .max_w(px(860.0))
                    .t_small()
                    .text_color(theme.text_secondary)
                    .child(
                        "Encrypted with a key made from your PIN, which is not \
                         stored anywhere. Values are never logged. The .env \
                         blocks are separate from individual credentials. \
                         The pencil beside a name edits it in place: name, username, \
                         host or link, and a new password if you type one. \
                         Username and host are not encrypted.",
                    ),
            )
            .into_any_element()
    }
}

impl gpui::Focusable for CredentialsPanel {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        if self.state.read(cx).vault_unlocked() {
            if self.env_editing {
                if self.env_bulk {
                    self.env_bulk_input.read(cx).focus_handle.clone()
                } else if self.env_edit_id.is_some() {
                    self.env_rows
                        .first()
                        .map(|row| row.key_input.read(cx).focus_handle.clone())
                        .unwrap_or_else(|| self.env_name_input.read(cx).focus_handle.clone())
                } else {
                    self.env_name_input.read(cx).focus_handle.clone()
                }
            } else if self.adding {
                self.label_input.read(cx).focus_handle.clone()
            } else {
                self.focus.clone()
            }
        } else {
            self.pin_input.read(cx).focus_handle.clone()
        }
    }
}

impl Render for CredentialsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = crate::theme::current(cx);
        let theme = self.theme;
        let (project, creds, env_blocks, project_name) = {
            let state = self.state.read(cx);
            let name = state
                .selected_project
                .and_then(|id| state.projects.iter().find(|p| p.id == id))
                .map(|p| p.name.clone());
            let creds = state
                .credentials
                .iter()
                .filter(|c| !is_env_block_label(&c.label))
                .cloned()
                .collect::<Vec<_>>();
            (state.selected_project, creds, state.env_blocks(), name)
        };
        // Switching project hides whatever was revealed or edited for the old one.
        if project != self.shown_project {
            self.shown_project = project;
            self.revealed = None;
            self.confirm_delete = None;
            self.epoch += 1;
            self.adding = false;
            self.clear_add_inputs(cx);
            self.kind = CredentialKind::Password;
            self.env_revealed = None;
            self.env_confirm_delete = None;
            self.env_editing = false;
            self.env_edit_id = None;
            self.env_bulk = false;
            self.env_name_input.update(cx, |input, cx| {
                input.set_text_selected("");
                cx.notify();
            });
            self.env_bulk_input.update(cx, |input, cx| {
                input.set_text_selected("");
                cx.notify();
            });
            self.env_rows.clear();
            self.env_epoch += 1;
        }
        let unlocked = self.state.read(cx).vault_unlocked();
        // Only looked up while locked, to word the form.
        let choosing = !unlocked && matches!(self.state.read(cx).vault_record(), Ok(None));
        let new_credential = (unlocked && project.is_some() && !self.adding).then(|| {
            ui::button(
                &theme,
                "cred-new",
                ButtonKind::Primary,
                Some(Icon::Plus),
                "New credential",
            )
            .on_click(cx.listener(|this, _, window, cx| this.start_add(window, cx)))
            .into_any_element()
        });
        let kind = self.kind;
        let modal = if self.env_editing {
            Some(self.modal_overlay(self.env_editor_card(cx), cx))
        } else if self.adding {
            Some(self.modal_overlay(self.add_form(kind, cx), cx))
        } else {
            None
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .track_focus(&self.focus)
            // Ctrl+S (Cmd+S) saves what is being edited, or the new credential.
            // Escape is handled by the form inputs themselves.
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key != "s" || !event.keystroke.modifiers.secondary() {
                    return;
                }
                if this.env_editing {
                    this.env_save(window, cx);
                } else if this.editing.is_some() {
                    this.save_edit(window, cx);
                } else if this.adding {
                    this.save(window, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .child(ui::page_header(
                &theme,
                "Credentials",
                project_name.map(|n| format!("Secrets for {n}").into()),
                Some(
                    ui::back_button(&theme, "cred-back")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.hide_secrets(cx);
                            if let Some(close) = &this.on_close {
                                close(window, cx);
                            }
                        }))
                        .into_any_element(),
                ),
                new_credential,
            ))
            .child(
                div()
                    .id("cred-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap(theme.space_5)
                    .px(theme.space_6)
                    .py(theme.space_5)
                    .overflow_y_scroll()
                    .when_some(self.notice.clone(), |el, (message, is_error)| {
                        el.child(ui::notice(&theme, message, is_error))
                    })
                    .when(project.is_none(), |el| {
                        el.child(ui::empty_state(
                            &theme,
                            Icon::Key,
                            "No project selected",
                            "Select a project to manage its credentials.",
                            None,
                        ))
                    })
                    .when(project.is_some(), |el| {
                        el.child(if unlocked {
                            div()
                                .flex()
                                .flex_col()
                                .w_full()
                                .gap(theme.space_5)
                                .child(self.credentials_region(&creds, cx))
                                .child(self.env_section(&env_blocks, cx))
                                .child(self.security_note())
                                .into_any_element()
                        } else {
                            self.unlock_form(choosing, cx)
                        })
                    }),
            )
            .when_some(modal, |el, modal| el.child(modal))
    }
}

impl crate::Root {
    /// Shows or hides the credentials vault in place of the main content.
    /// Either way, nothing revealed stays on screen.
    pub(crate) fn toggle_credentials_view(&mut self, cx: &mut Context<Self>) {
        self.credentials_panel
            .update(cx, |panel, cx| panel.hide_secrets(cx));
        if self.credentials_open {
            self.credentials_open = false;
        } else {
            self.open_history = None;
            self.open_changes = None;
            self.open_task = None;
            self.open_note = None;
            self.settings_open = false;
            self.run_open = false;
            self.timesheet_open = false;
            self.docs_open = false;
            self.credentials_open = true;
        }
        cx.notify();
    }

    /// Sidebar row that opens the credentials vault.
    pub(crate) fn credentials_sidebar_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.nav_row(
            crate::NAV_CREDENTIALS,
            self.credentials_open,
            None,
            |this, cx| this.toggle_credentials_view(cx),
            cx,
        )
    }
}
