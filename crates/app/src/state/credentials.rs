//! Credentials-vault helpers of `AppState`, in their own file (a child module
//! of `state`, so it can use the private fields).
//!
//! Only metadata lives in `AppState::credentials`. Secret operations send the
//! vault PIN in `X-Vault-Pin` for that one HTTP call; the server derives the
//! key per request, so this process never holds the encryption key. A secret
//! is decrypted just in time by [`AppState::reveal_credential`] and comes back
//! in a wrapper that wipes it when dropped. Nothing here logs a value.

use super::{now, AppState};
use devspace_core::{
    env_block_display_name, env_block_label, is_env_block_label, normalize_env_block,
    normalize_env_block_name, CredentialId, CredentialKind, CredentialMeta, DEFAULT_ENV_BLOCK_NAME,
};
use devspace_storage::new_id;

/// A secret value; wiped when dropped.
pub type Secret<T> = devspace_api::Secret<T>;

impl AppState {
    /// The PIN entered for this run, or a message asking for it.
    fn unlocked_pin(&self) -> Result<&Secret<String>, String> {
        self.vault_pin
            .as_ref()
            .ok_or_else(|| "Unlock the vault with your PIN first".to_string())
    }

    pub fn vault_unlocked(&self) -> bool {
        self.vault_pin.is_some()
    }

    /// Whether a vault PIN has been set on the server yet (`false` means the
    /// next unlock chooses one).
    pub fn vault_has_pin(&self) -> Result<bool, String> {
        self.api.vault_has_pin().map_err(|e| e.message)
    }

    /// Keeps the PIN for the rest of this run. The caller has already
    /// verified or created the vault on the server with it.
    pub fn open_vault(&mut self, pin: Secret<String>) {
        self.vault_pin = Some(pin);
    }

    /// Reloads the selected project's credential metadata. Secrets are not read.
    pub(super) fn reload_credentials(&mut self) {
        let Some(project) = self.selected_project else {
            self.credentials.clear();
            return;
        };
        self.credentials = self.api.list_credentials(project).unwrap_or_default();
    }

    /// Stores a new encrypted credential on the selected project.
    pub fn add_credential(
        &mut self,
        label: &str,
        kind: CredentialKind,
        username: &str,
        host: &str,
        value: &str,
    ) -> Result<CredentialId, String> {
        let project = self
            .selected_project
            .ok_or_else(|| "Select a project first".to_string())?;
        let id = CredentialId(new_id());
        let meta = CredentialMeta::new(id, project, label, kind, now())
            .and_then(|m| m.with_contact(username, host))
            .map_err(|e| e.to_string())?;
        let pin = self.unlocked_pin()?.clone();
        self.api
            .add_credential(&meta, value, pin.as_str())
            .map_err(|e| e.message)?;
        self.credentials.push(meta);
        Ok(id)
    }

    /// Decrypts one credential of the selected project. The caller owns the
    /// returned secret and should drop it as soon as it is no longer shown.
    pub fn reveal_credential(&mut self, id: CredentialId) -> Result<Secret<String>, String> {
        if !self.credentials.iter().any(|c| c.id == id) {
            return Err("That credential is not in this project".into());
        }
        let pin = self.unlocked_pin()?.clone();
        self.api
            .reveal_credential(id, pin.as_str())
            .map_err(|e| e.message)?
            .ok_or_else(|| "That credential no longer exists".to_string())
    }

    /// Replaces the secret of a credential of the selected project.
    pub fn replace_credential_value(
        &mut self,
        id: CredentialId,
        value: &str,
    ) -> Result<(), String> {
        if !self.credentials.iter().any(|c| c.id == id) {
            return Err("That credential is not in this project".into());
        }
        let pin = self.unlocked_pin()?.clone();
        match self.api.replace_credential_value(id, value, pin.as_str()) {
            Ok(true) => Ok(()),
            Ok(false) => Err("That credential no longer exists".into()),
            Err(e) => Err(e.message),
        }
    }

    /// Changes the label, kind, username and host of a credential of the
    /// selected project, and its secret too when `new_value` is given.
    pub fn edit_credential(
        &mut self,
        id: CredentialId,
        label: &str,
        kind: CredentialKind,
        contact: (&str, &str),
        new_value: Option<&str>,
    ) -> Result<(), String> {
        let (username, host) = contact;
        if !self.credentials.iter().any(|c| c.id == id) {
            return Err("That credential is not in this project".into());
        }
        // Validate the value first so a bad one leaves the label unchanged.
        if let Some(value) = new_value {
            devspace_core::validate_credential_value(value).map_err(|e| e.to_string())?;
        }
        let label = devspace_core::normalize_credential_label(label).map_err(|e| e.to_string())?;
        let username = devspace_core::normalize_credential_field(username, "username")
            .map_err(|e| e.to_string())?;
        let host =
            devspace_core::normalize_credential_field(host, "host").map_err(|e| e.to_string())?;
        if let Some(value) = new_value {
            self.replace_credential_value(id, value)?;
        }
        match self
            .api
            .update_credential_meta(id, &label, kind, &username, &host)
        {
            Ok(true) => {
                if let Some(c) = self.credentials.iter_mut().find(|c| c.id == id) {
                    c.label = label;
                    c.kind = kind;
                    c.username = username;
                    c.host = host;
                }
                Ok(())
            }
            Ok(false) => Err("That credential no longer exists".into()),
            Err(e) => Err(e.message),
        }
    }

    /// Deletes a credential of the selected project.
    pub fn delete_credential(&mut self, id: CredentialId) {
        if !self.credentials.iter().any(|c| c.id == id) {
            return;
        }
        if self.api.delete_credential(id).is_ok() {
            self.credentials.retain(|c| c.id != id);
        }
    }

    /// The selected project's `.env` blocks, in creation order.
    pub fn env_blocks(&self) -> Vec<CredentialMeta> {
        self.credentials
            .iter()
            .filter(|c| is_env_block_label(&c.label))
            .cloned()
            .collect()
    }

    fn env_block_id(&self, id: CredentialId) -> Option<CredentialId> {
        self.credentials
            .iter()
            .find(|c| c.id == id && is_env_block_label(&c.label))
            .map(|c| c.id)
    }

    /// Refuses a name already used by another `.env` block of the project.
    fn ensure_env_name_free(
        &self,
        name: Option<&str>,
        except: Option<CredentialId>,
    ) -> Result<(), String> {
        let display = name.unwrap_or(DEFAULT_ENV_BLOCK_NAME);
        let clash = self.credentials.iter().any(|c| {
            is_env_block_label(&c.label)
                && Some(c.id) != except
                && env_block_display_name(&c.label).eq_ignore_ascii_case(display)
        });
        if clash {
            return Err(format!("A .env block named {display} already exists"));
        }
        Ok(())
    }

    /// Decrypts one `.env` block of the selected project.
    pub fn reveal_env_block(&mut self, id: CredentialId) -> Result<Option<Secret<String>>, String> {
        if self.env_block_id(id).is_none() {
            return Ok(None);
        }
        self.reveal_credential(id).map(Some)
    }

    /// Encrypts and stores a `.env` block. `editing` is the block being
    /// changed, or `None` for a new one. An empty block removes the one being
    /// edited; a new block must have content. An empty `name` is the unnamed
    /// default block.
    pub fn save_env_block(
        &mut self,
        editing: Option<CredentialId>,
        name: &str,
        content: &str,
    ) -> Result<(), String> {
        let name = normalize_env_block_name(name).map_err(|e| e.to_string())?;
        let normalized = normalize_env_block(content).map_err(|e| e.to_string())?;
        let empty = normalized.trim().is_empty();

        if let Some(id) = editing {
            if self.env_block_id(id).is_none() {
                return Err("That .env block no longer exists".into());
            }
            if empty {
                return self.delete_env_block(id);
            }
            self.ensure_env_name_free(name.as_deref(), Some(id))?;
            let label = env_block_label(name.as_deref());
            let current_label = self
                .credentials
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.label.clone())
                .unwrap_or_default();
            // Replace the value first; the label was validated above.
            self.replace_credential_value(id, &normalized)?;
            if label != current_label {
                match self.api.rename_env_block(id, &label) {
                    Ok(true) => {
                        if let Some(c) = self.credentials.iter_mut().find(|c| c.id == id) {
                            c.label = label;
                            c.kind = CredentialKind::Other;
                            c.username.clear();
                            c.host.clear();
                        }
                    }
                    Ok(false) => return Err("That .env block no longer exists".into()),
                    Err(e) => return Err(e.message),
                }
            }
            Ok(())
        } else {
            if empty {
                return Err("Enter at least one KEY=value line".into());
            }
            self.ensure_env_name_free(name.as_deref(), None)?;
            let project = self
                .selected_project
                .ok_or_else(|| "Select a project first".to_string())?;
            let id = CredentialId(new_id());
            let meta = CredentialMeta::new_env_block(id, project, name.as_deref(), now())
                .map_err(|e| e.to_string())?;
            let pin = self.unlocked_pin()?.clone();
            self.api
                .add_credential(&meta, &normalized, pin.as_str())
                .map_err(|e| e.message)?;
            self.credentials.push(meta);
            Ok(())
        }
    }

    /// Deletes one `.env` block of the selected project.
    pub fn delete_env_block(&mut self, id: CredentialId) -> Result<(), String> {
        if self.env_block_id(id).is_none() {
            return Ok(());
        }
        self.api.delete_credential(id).map_err(|e| e.message)?;
        self.credentials.retain(|c| c.id != id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestServer;

    /// A state with the vault created and unlocked on the test server.
    fn unlocked(server: &TestServer) -> AppState {
        let mut state = server.state();
        state.api.vault_create("123456").unwrap();
        state.open_vault(Secret::new("123456".to_owned()));
        state.create_project("P");
        state
    }

    #[test]
    fn a_locked_vault_refuses_and_a_new_pin_is_saved_once() {
        let server = TestServer::new();
        let mut state = server.state();
        state.create_project("P");
        assert!(state
            .add_credential("a", CredentialKind::Token, "", "", "x")
            .is_err());
        assert!(!state.vault_has_pin().unwrap());
        state.api.vault_create("123456").unwrap();
        assert!(state.vault_has_pin().unwrap());
        assert!(
            state.api.vault_unlock("000000").is_err(),
            "wrong PIN refused"
        );
        state.open_vault(Secret::new("123456".to_owned()));
        assert!(state.vault_unlocked());
        assert!(state
            .add_credential("a", CredentialKind::Token, "", "", "x")
            .is_ok());
    }

    #[test]
    fn add_reveal_and_delete_round_trip() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        let id = state
            .add_credential("  prod db  ", CredentialKind::Password, "", "", "hunter2")
            .unwrap();
        assert_eq!(state.credentials[0].label, "prod db");
        assert_eq!(state.reveal_credential(id).unwrap().as_str(), "hunter2");

        // Survives a reselect (metadata reloads from the database).
        let project = state.selected_project.unwrap();
        state.select_project(project);
        assert_eq!(state.credentials.len(), 1);
        assert_eq!(state.reveal_credential(id).unwrap().as_str(), "hunter2");

        state.replace_credential_value(id, "rotated").unwrap();
        assert_eq!(state.reveal_credential(id).unwrap().as_str(), "rotated");

        state.delete_credential(id);
        assert!(state.credentials.is_empty());
        assert!(state.reveal_credential(id).is_err());
    }

    #[test]
    fn edit_changes_label_kind_and_optionally_value() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        let id = state
            .add_credential("old", CredentialKind::Password, "", "", "pw")
            .unwrap();
        state
            .edit_credential(
                id,
                "  new name ",
                CredentialKind::ApiKey,
                ("root", " 10.0.0.1 "),
                None,
            )
            .unwrap();
        assert_eq!(state.credentials[0].label, "new name");
        assert_eq!(state.credentials[0].kind, CredentialKind::ApiKey);
        assert_eq!(state.credentials[0].username, "root");
        assert_eq!(state.credentials[0].host, "10.0.0.1");
        assert_eq!(state.reveal_credential(id).unwrap().as_str(), "pw");

        state
            .edit_credential(
                id,
                "new name",
                CredentialKind::ApiKey,
                ("root", "10.0.0.1"),
                Some("pw2"),
            )
            .unwrap();
        assert_eq!(state.reveal_credential(id).unwrap().as_str(), "pw2");

        // A bad label changes nothing, including the value.
        assert!(state
            .edit_credential(id, " ", CredentialKind::Token, ("", ""), Some("pw3"))
            .is_err());
        assert_eq!(state.reveal_credential(id).unwrap().as_str(), "pw2");
        assert_eq!(state.credentials[0].label, "new name");
    }

    #[test]
    fn bad_input_is_refused_without_storing_anything() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        assert!(state
            .add_credential("", CredentialKind::Token, "", "", "x")
            .is_err());
        assert!(state
            .add_credential("a", CredentialKind::Token, "", "", "")
            .is_err());
        assert!(state.credentials.is_empty());
        // The error text never carries the value.
        let err = state
            .add_credential("", CredentialKind::Token, "", "", "super-secret-value")
            .unwrap_err();
        assert!(!err.contains("super-secret-value"));
    }

    #[test]
    fn credentials_are_per_project() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        let a = state.selected_project.unwrap();
        let id = state
            .add_credential("a-key", CredentialKind::ApiKey, "", "", "aaa")
            .unwrap();
        state.create_project("Q");
        assert!(state.credentials.is_empty());
        // Another project's credential cannot be revealed or deleted from here.
        assert!(state.reveal_credential(id).is_err());
        state.delete_credential(id);
        state.select_project(a);
        assert_eq!(state.reveal_credential(id).unwrap().as_str(), "aaa");
    }

    #[test]
    fn env_block_round_trip_validation_and_clear() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        assert!(state.env_blocks().is_empty());

        state
            .save_env_block(None, "", "DB_URL=postgres://host/name\r\n\r\nAPI_KEY=abc")
            .unwrap();
        assert!(!state.env_blocks().is_empty());
        let blocks = state.env_blocks();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].label, ".env");
        let id = blocks[0].id;
        assert_eq!(
            state.reveal_env_block(id).unwrap().unwrap().as_str(),
            "DB_URL=postgres://host/name\n\nAPI_KEY=abc"
        );

        // An individual credential stays separate and untouched.
        let key = state
            .add_credential("legacy key", CredentialKind::Token, "", "", "old-secret")
            .unwrap();
        assert_eq!(state.reveal_credential(key).unwrap().as_str(), "old-secret");
        assert_eq!(state.env_blocks().len(), 1);
        assert!(state.reveal_env_block(key).unwrap().is_none());

        state
            .save_env_block(Some(id), "", "API_KEY=rotated")
            .unwrap();
        assert_eq!(
            state.reveal_env_block(id).unwrap().unwrap().as_str(),
            "API_KEY=rotated"
        );
        // A broken line is refused and the previous block is untouched.
        let err = state
            .save_env_block(Some(id), "", "NOT_A_PAIR")
            .unwrap_err();
        assert!(err.contains("line 1"));
        assert_eq!(
            state.reveal_env_block(id).unwrap().unwrap().as_str(),
            "API_KEY=rotated"
        );

        // Survives a reselect (metadata reloads from the database).
        let project = state.selected_project.unwrap();
        state.select_project(project);
        assert_eq!(
            state.reveal_env_block(id).unwrap().unwrap().as_str(),
            "API_KEY=rotated"
        );

        // Saving an empty block removes only that .env row.
        state.save_env_block(Some(id), "", "  \n").unwrap();
        assert!(state.env_blocks().is_empty());
        assert!(state.reveal_env_block(id).unwrap().is_none());
        assert_eq!(state.reveal_credential(key).unwrap().as_str(), "old-secret");
    }

    #[test]
    fn named_env_blocks_round_trip_rename_and_delete() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        state
            .save_env_block(None, "frontend", "NEXT_PUBLIC_API=http://x")
            .unwrap();
        state
            .save_env_block(None, "backend", "DB_HOST=localhost")
            .unwrap();
        state.save_env_block(None, "", "SHARED=1").unwrap();
        let blocks = state.env_blocks();
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].label, ".env:frontend");
        assert_eq!(blocks[1].label, ".env:backend");
        assert_eq!(blocks[2].label, ".env");
        let frontend = blocks[0].id;
        let backend = blocks[1].id;
        assert_eq!(
            state.reveal_env_block(frontend).unwrap().unwrap().as_str(),
            "NEXT_PUBLIC_API=http://x"
        );
        assert_eq!(
            state.reveal_env_block(backend).unwrap().unwrap().as_str(),
            "DB_HOST=localhost"
        );

        // Names are unique per project, ignoring case.
        let err = state.save_env_block(None, "Frontend", "X=1").unwrap_err();
        assert!(err.contains("already exists"));
        assert_eq!(state.env_blocks().len(), 3);

        // Editing can rename a block and replace its content together.
        state
            .save_env_block(Some(backend), "api", "DB_HOST=db")
            .unwrap();
        let blocks = state.env_blocks();
        assert_eq!(blocks[1].label, ".env:api");
        assert_eq!(
            state.reveal_env_block(backend).unwrap().unwrap().as_str(),
            "DB_HOST=db"
        );
        // Renaming onto an existing name changes neither name nor content.
        let err = state
            .save_env_block(Some(backend), "frontend", "X=1")
            .unwrap_err();
        assert!(err.contains("already exists"));
        assert_eq!(state.env_blocks()[1].label, ".env:api");
        assert_eq!(
            state.reveal_env_block(backend).unwrap().unwrap().as_str(),
            "DB_HOST=db"
        );

        // Survives a reselect (labels reload from the database).
        let project = state.selected_project.unwrap();
        state.select_project(project);
        assert_eq!(state.env_blocks()[1].label, ".env:api");

        // Deleting one leaves the rest.
        state.delete_env_block(frontend).unwrap();
        assert_eq!(state.env_blocks().len(), 2);
        assert!(state.reveal_env_block(frontend).unwrap().is_none());
        assert_eq!(
            state.reveal_env_block(backend).unwrap().unwrap().as_str(),
            "DB_HOST=db"
        );
    }

    #[test]
    fn env_block_is_per_project() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        let a = state.selected_project.unwrap();
        state.save_env_block(None, "frontend", "A=1").unwrap();
        let first = state.env_blocks()[0].id;
        state.create_project("Q");
        assert!(state.env_blocks().is_empty());
        assert!(state.reveal_env_block(first).unwrap().is_none());
        // The same name can be used in another project.
        state.save_env_block(None, "frontend", "C=3").unwrap();
        state.save_env_block(None, "", "Q=2").unwrap();
        assert_eq!(state.env_blocks().len(), 2);
        state.select_project(a);
        assert_eq!(state.env_blocks().len(), 1);
        assert_eq!(
            state.reveal_env_block(first).unwrap().unwrap().as_str(),
            "A=1"
        );
    }

    #[test]
    fn a_normal_credential_cannot_use_an_env_block_label() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        assert!(state
            .add_credential(".env", CredentialKind::Other, "", "", "x")
            .is_err());
        assert!(state
            .add_credential(".env:frontend", CredentialKind::Other, "", "", "x")
            .is_err());
        let key = state
            .add_credential("key", CredentialKind::Token, "", "", "secret")
            .unwrap();
        assert!(state
            .edit_credential(key, ".env:frontend", CredentialKind::Token, ("", ""), None)
            .is_err());
        assert_eq!(state.credentials[0].label, "key");
    }

    #[test]
    fn ids_never_repeat_after_a_delete() {
        let server = TestServer::new();
        let mut state = unlocked(&server);
        let first = state
            .add_credential("one", CredentialKind::Other, "", "", "1")
            .unwrap();
        let second = state
            .add_credential("two", CredentialKind::Other, "", "", "2")
            .unwrap();
        state.delete_credential(second);
        let third = state
            .add_credential("three", CredentialKind::Other, "", "", "3")
            .unwrap();
        assert!(first.0 < second.0 && second.0 < third.0);
    }
}
