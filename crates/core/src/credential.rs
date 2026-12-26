use crate::{CredentialId, ProjectId};

/// Longest label, in characters.
pub const MAX_CREDENTIAL_LABEL_CHARS: usize = 100;

/// Longest username or host, in characters. A URL with a path fits.
pub const MAX_CREDENTIAL_FIELD_CHARS: usize = 300;

/// Largest secret the vault accepts, in bytes. Room for a private key file,
/// small enough that a paste mistake is refused instead of stored.
pub const MAX_CREDENTIAL_VALUE_BYTES: usize = 32 * 1024;

/// Label of the reserved credential row that holds a project's unnamed
/// `.env` block.
pub const ENV_CREDENTIAL_LABEL: &str = ".env";

/// Prefix of the label that holds a named `.env` block (`.env:<name>`).
/// Labels using it are reserved for vault-managed env blocks.
pub const ENV_CREDENTIAL_PREFIX: &str = ".env:";

/// Longest name of a named `.env` block, in characters.
pub const MAX_ENV_BLOCK_NAME_CHARS: usize = 40;

/// Name shown for the unnamed default `.env` block.
pub const DEFAULT_ENV_BLOCK_NAME: &str = "Default";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialKind {
    Password,
    ApiKey,
    Token,
    SshKey,
    Other,
}

impl CredentialKind {
    /// Every kind, in the order the kind chip cycles through them.
    pub const ALL: [CredentialKind; 5] = [
        CredentialKind::Password,
        CredentialKind::ApiKey,
        CredentialKind::Token,
        CredentialKind::SshKey,
        CredentialKind::Other,
    ];

    /// Name shown on chips and badges.
    pub fn label(self) -> &'static str {
        match self {
            CredentialKind::Password => "Password",
            CredentialKind::ApiKey => "API key",
            CredentialKind::Token => "Token",
            CredentialKind::SshKey => "SSH key",
            CredentialKind::Other => "Other",
        }
    }

    /// The kind a click on the kind chip moves to, wrapping around.
    pub fn cycle(self) -> Self {
        let i = Self::ALL.iter().position(|k| *k == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// Metadata about a stored credential. The plaintext value never lives in
/// this struct or anywhere in `core` — decryption happens in `storage`,
/// just-in-time, and the result must be zeroized after use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialMeta {
    pub id: CredentialId,
    pub project_id: ProjectId,
    pub label: String,
    pub kind: CredentialKind,
    /// Optional account name or login. Stored in plain text (not a secret).
    pub username: String,
    /// Optional host, IP address or website link. Stored in plain text.
    pub host: String,
    pub created_at: i64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CredentialError {
    #[error("credential label must not be empty")]
    EmptyLabel,
    #[error("credential label is longer than {MAX_CREDENTIAL_LABEL_CHARS} characters")]
    LabelTooLong,
    #[error("credential label must not contain control characters")]
    LabelControlChar,
    #[error("the secret value must not be empty")]
    EmptyValue,
    #[error("the secret value is larger than {} KiB", MAX_CREDENTIAL_VALUE_BYTES / 1024)]
    ValueTooLarge,
    #[error("the {0} is longer than {MAX_CREDENTIAL_FIELD_CHARS} characters")]
    FieldTooLong(&'static str),
    #[error("the {0} must not contain control characters")]
    FieldControlChar(&'static str),
    #[error("the .env block is larger than {} KiB", MAX_CREDENTIAL_VALUE_BYTES / 1024)]
    EnvTooLarge,
    #[error("the .env block contains an invalid NUL character")]
    EnvNul,
    #[error("line {0}: expected KEY=VALUE")]
    EnvLineMissingEquals(usize),
    #[error(
        "line {0}: variable name must start with a letter or underscore and contain only \
         letters, digits and underscores"
    )]
    EnvLineInvalidKey(usize),
    #[error("labels starting with .env are reserved for environment variable blocks")]
    ReservedLabel,
    #[error("the .env block name is longer than {MAX_ENV_BLOCK_NAME_CHARS} characters")]
    EnvNameTooLong,
    #[error("the .env block name must not contain control characters")]
    EnvNameControlChar,
    #[error("the name {DEFAULT_ENV_BLOCK_NAME} is reserved for the unnamed .env block")]
    EnvNameReserved,
    #[error("row {0}: enter a variable name")]
    EnvRowMissingKey(usize),
    #[error(
        "row {0}: variable name must start with a letter or underscore and contain only \
         letters, digits and underscores"
    )]
    EnvRowInvalidKey(usize),
    #[error("row {0}: value must be a single line without NUL characters")]
    EnvRowInvalidValue(usize),
}

/// Checks a secret before it is stored. The message never includes the value.
pub fn validate_credential_value(value: &str) -> Result<(), CredentialError> {
    if value.is_empty() {
        return Err(CredentialError::EmptyValue);
    }
    if value.len() > MAX_CREDENTIAL_VALUE_BYTES {
        return Err(CredentialError::ValueTooLarge);
    }
    Ok(())
}

/// Trims and checks a credential label; used for new and renamed credentials
/// so both follow the same rule.
pub fn normalize_credential_label(label: &str) -> Result<String, CredentialError> {
    let label = label.trim().to_string();
    if label.is_empty() {
        return Err(CredentialError::EmptyLabel);
    }
    if label.chars().any(char::is_control) {
        return Err(CredentialError::LabelControlChar);
    }
    if label.chars().count() > MAX_CREDENTIAL_LABEL_CHARS {
        return Err(CredentialError::LabelTooLong);
    }
    if is_env_block_label(&label) {
        return Err(CredentialError::ReservedLabel);
    }
    Ok(label)
}

/// True when `label` belongs to a `.env` block rather than an ordinary
/// credential: `.env` itself or `.env:<name>`.
pub fn is_env_block_label(label: &str) -> bool {
    label == ENV_CREDENTIAL_LABEL
        || label
            .strip_prefix(ENV_CREDENTIAL_PREFIX)
            .is_some_and(|name| !name.is_empty())
}

/// Cleans up the name of a `.env` block. Empty or whitespace-only means the
/// unnamed default block and gives `None`.
pub fn normalize_env_block_name(name: &str) -> Result<Option<String>, CredentialError> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().any(char::is_control) {
        return Err(CredentialError::EnvNameControlChar);
    }
    if name.chars().count() > MAX_ENV_BLOCK_NAME_CHARS {
        return Err(CredentialError::EnvNameTooLong);
    }
    if name.eq_ignore_ascii_case(DEFAULT_ENV_BLOCK_NAME) {
        return Err(CredentialError::EnvNameReserved);
    }
    Ok(Some(name.to_string()))
}

/// The credential label that stores a `.env` block, given its normalized
/// name (`None` is the unnamed default block).
pub fn env_block_label(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{ENV_CREDENTIAL_PREFIX}{name}"),
        None => ENV_CREDENTIAL_LABEL.to_string(),
    }
}

/// The display name of a `.env` block label. Ordinary labels are not env
/// blocks; this still returns the default name for them.
pub fn env_block_display_name(label: &str) -> String {
    match label.strip_prefix(ENV_CREDENTIAL_PREFIX) {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => DEFAULT_ENV_BLOCK_NAME.to_string(),
    }
}

/// True when `key` can name an environment variable: ASCII letters, digits
/// and underscores, not starting with a digit.
pub fn is_valid_env_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    match bytes.next() {
        Some(b) if b.is_ascii_alphabetic() || b == b'_' => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Cleans up a `.env` block before storing it: line endings become `\n`, and
/// every non-empty, non-comment line must be `KEY=value` (an optional
/// `export ` prefix is accepted). Comments, blank lines and values are kept
/// as typed.
pub fn normalize_env_block(text: &str) -> Result<String, CredentialError> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.len() > MAX_CREDENTIAL_VALUE_BYTES {
        return Err(CredentialError::EnvTooLarge);
    }
    if normalized.contains('\0') {
        return Err(CredentialError::EnvNul);
    }
    for (index, raw) in normalized.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let assignment = match line.strip_prefix("export") {
            Some(rest) if rest.chars().next().is_some_and(char::is_whitespace) => rest.trim_start(),
            _ => line,
        };
        let Some((key, _)) = assignment.split_once('=') else {
            return Err(CredentialError::EnvLineMissingEquals(index + 1));
        };
        if !is_valid_env_key(key.trim()) {
            return Err(CredentialError::EnvLineInvalidKey(index + 1));
        }
    }
    Ok(normalized)
}

/// Splits a saved `.env` block into `(key, value)` rows for the structured
/// editor. Blank lines, comments and lines that are not assignments are
/// skipped, and an `export ` prefix is dropped.
pub fn env_block_rows(text: &str) -> Vec<(String, String)> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut rows = Vec::new();
    for raw in normalized.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let assignment = match line.strip_prefix("export") {
            Some(rest) if rest.chars().next().is_some_and(char::is_whitespace) => rest.trim_start(),
            _ => line,
        };
        let Some((key, value)) = assignment.split_once('=') else {
            continue;
        };
        rows.push((key.trim().to_string(), value.to_string()));
    }
    rows
}

/// Builds a `.env` block from structured editor rows, skipping rows whose key
/// and value are both empty. Errors name the row the user sees (1-based).
pub fn format_env_block_rows(rows: &[(String, String)]) -> Result<String, CredentialError> {
    let mut lines = Vec::new();
    for (index, (key, value)) in rows.iter().enumerate() {
        let row = index + 1;
        let key = key.trim();
        if key.is_empty() && value.is_empty() {
            continue;
        }
        if key.is_empty() {
            return Err(CredentialError::EnvRowMissingKey(row));
        }
        if !is_valid_env_key(key) {
            return Err(CredentialError::EnvRowInvalidKey(row));
        }
        if value.contains(['\n', '\r', '\0']) {
            return Err(CredentialError::EnvRowInvalidValue(row));
        }
        lines.push(format!("{key}={value}"));
    }
    let block = lines.join("\n");
    normalize_env_block(&block)
}

/// Trims an optional username or host. Empty is allowed; `name` only words
/// the error.
pub fn normalize_credential_field(
    value: &str,
    name: &'static str,
) -> Result<String, CredentialError> {
    let value = value.trim().to_string();
    if value.chars().any(char::is_control) {
        return Err(CredentialError::FieldControlChar(name));
    }
    if value.chars().count() > MAX_CREDENTIAL_FIELD_CHARS {
        return Err(CredentialError::FieldTooLong(name));
    }
    Ok(value)
}

impl CredentialMeta {
    pub fn new(
        id: CredentialId,
        project_id: ProjectId,
        label: impl Into<String>,
        kind: CredentialKind,
        now: i64,
    ) -> Result<Self, CredentialError> {
        let label = normalize_credential_label(&label.into())?;
        Ok(Self {
            id,
            project_id,
            label,
            kind,
            username: String::new(),
            host: String::new(),
            created_at: now,
        })
    }

    /// Metadata for a vault-managed `.env` block. `name` is `None` for the
    /// unnamed default block; `Some` names a block such as `frontend`. This is
    /// the only way to build metadata with a reserved `.env` label.
    pub fn new_env_block(
        id: CredentialId,
        project_id: ProjectId,
        name: Option<&str>,
        now: i64,
    ) -> Result<Self, CredentialError> {
        let name = match name {
            Some(name) => normalize_env_block_name(name)?,
            None => None,
        };
        Ok(Self {
            id,
            project_id,
            label: env_block_label(name.as_deref()),
            kind: CredentialKind::Other,
            username: String::new(),
            host: String::new(),
            created_at: now,
        })
    }

    /// Sets the optional plain-text username and host (empty clears them).
    pub fn with_contact(mut self, username: &str, host: &str) -> Result<Self, CredentialError> {
        self.username = normalize_credential_field(username, "username")?;
        self.host = normalize_credential_field(host, "host")?;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(label: &str) -> Result<CredentialMeta, CredentialError> {
        CredentialMeta::new(
            CredentialId(1),
            ProjectId(1),
            label,
            CredentialKind::Token,
            0,
        )
    }

    #[test]
    fn new_rejects_empty_label() {
        assert_eq!(meta("").unwrap_err(), CredentialError::EmptyLabel);
        assert_eq!(meta("   ").unwrap_err(), CredentialError::EmptyLabel);
    }

    #[test]
    fn label_is_trimmed_and_checked() {
        assert_eq!(meta("  prod db  ").unwrap().label, "prod db");
        assert_eq!(meta("a\nb").unwrap_err(), CredentialError::LabelControlChar);
        assert_eq!(
            meta(&"x".repeat(MAX_CREDENTIAL_LABEL_CHARS + 1)).unwrap_err(),
            CredentialError::LabelTooLong
        );
        assert!(meta(&"x".repeat(MAX_CREDENTIAL_LABEL_CHARS)).is_ok());
    }

    #[test]
    fn username_and_host_are_optional_trimmed_and_checked() {
        let m = meta("a").unwrap();
        assert!(m.username.is_empty() && m.host.is_empty());
        let m = m.with_contact("  root ", " https://x.test/login ").unwrap();
        assert_eq!(m.username, "root");
        assert_eq!(m.host, "https://x.test/login");
        assert_eq!(
            meta("a").unwrap().with_contact("a\nb", "").unwrap_err(),
            CredentialError::FieldControlChar("username")
        );
        assert_eq!(
            meta("a")
                .unwrap()
                .with_contact("", &"h".repeat(MAX_CREDENTIAL_FIELD_CHARS + 1))
                .unwrap_err(),
            CredentialError::FieldTooLong("host")
        );
    }

    #[test]
    fn value_limits() {
        assert_eq!(
            validate_credential_value("").unwrap_err(),
            CredentialError::EmptyValue
        );
        assert!(validate_credential_value("hunter2").is_ok());
        assert_eq!(
            validate_credential_value(&"x".repeat(MAX_CREDENTIAL_VALUE_BYTES + 1)).unwrap_err(),
            CredentialError::ValueTooLarge
        );
    }

    #[test]
    fn env_blocks_are_normalized_and_checked_line_by_line() {
        let input = "# database\r\nexport DB_HOST=localhost\r\nAPI_KEY=abc=def\r\n\r\n";
        assert_eq!(
            normalize_env_block(input).unwrap(),
            "# database\nexport DB_HOST=localhost\nAPI_KEY=abc=def\n\n"
        );
        assert!(normalize_env_block("").unwrap().is_empty());
        assert_eq!(
            normalize_env_block("NOT AN ASSIGNMENT").unwrap_err(),
            CredentialError::EnvLineMissingEquals(1)
        );
        assert_eq!(
            normalize_env_block("# ok\n1BAD=x").unwrap_err(),
            CredentialError::EnvLineInvalidKey(2)
        );
        assert_eq!(
            normalize_env_block("BAD KEY=x").unwrap_err(),
            CredentialError::EnvLineInvalidKey(1)
        );
        assert_eq!(
            normalize_env_block("A=1\0").unwrap_err(),
            CredentialError::EnvNul
        );
        let huge = format!("A={}", "x".repeat(MAX_CREDENTIAL_VALUE_BYTES));
        assert_eq!(
            normalize_env_block(&huge).unwrap_err(),
            CredentialError::EnvTooLarge
        );
        assert!(is_valid_env_key("_A1"));
        assert!(!is_valid_env_key(""));
    }

    #[test]
    fn env_rows_parse_and_format_with_row_errors() {
        assert_eq!(
            env_block_rows("# comment\nexport A=1\n\nB=two=three\nC=\n"),
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "two=three".to_string()),
                ("C".to_string(), String::new()),
            ]
        );
        assert_eq!(
            env_block_rows("A=1\r\nB=2"),
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "2".to_string())
            ]
        );

        let rows = vec![
            (" A ".to_string(), "1".to_string()),
            (String::new(), String::new()),
            ("B".to_string(), "two=three".to_string()),
        ];
        assert_eq!(format_env_block_rows(&rows).unwrap(), "A=1\nB=two=three");

        let bad_key = vec![
            ("A".to_string(), "1".to_string()),
            (String::new(), "orphan".to_string()),
        ];
        assert_eq!(
            format_env_block_rows(&bad_key).unwrap_err(),
            CredentialError::EnvRowMissingKey(2)
        );
        let invalid_key = vec![("BAD KEY".to_string(), "1".to_string())];
        assert_eq!(
            format_env_block_rows(&invalid_key).unwrap_err(),
            CredentialError::EnvRowInvalidKey(1)
        );
        let multiline = vec![("A".to_string(), "one\ntwo".to_string())];
        assert_eq!(
            format_env_block_rows(&multiline).unwrap_err(),
            CredentialError::EnvRowInvalidValue(1)
        );
    }

    #[test]
    fn env_block_labels_and_names_are_reserved_and_checked() {
        assert!(is_env_block_label(".env"));
        assert!(is_env_block_label(".env:frontend"));
        assert!(!is_env_block_label(".env.backup"));
        assert!(!is_env_block_label(".env:"));
        assert_eq!(meta(".env").unwrap_err(), CredentialError::ReservedLabel);
        assert_eq!(
            meta(".env:backend").unwrap_err(),
            CredentialError::ReservedLabel
        );

        assert_eq!(normalize_env_block_name("  ").unwrap(), None);
        assert_eq!(
            normalize_env_block_name("  backend  ").unwrap().as_deref(),
            Some("backend")
        );
        assert_eq!(
            normalize_env_block_name("a\nb").unwrap_err(),
            CredentialError::EnvNameControlChar
        );
        assert_eq!(
            normalize_env_block_name(&"x".repeat(MAX_ENV_BLOCK_NAME_CHARS + 1)).unwrap_err(),
            CredentialError::EnvNameTooLong
        );
        assert_eq!(
            normalize_env_block_name("default").unwrap_err(),
            CredentialError::EnvNameReserved
        );

        let id = CredentialId(4);
        let project = ProjectId(2);
        let default = CredentialMeta::new_env_block(id, project, None, 7).unwrap();
        assert_eq!(default.label, ".env");
        assert_eq!(env_block_display_name(&default.label), "Default");
        let named = CredentialMeta::new_env_block(id, project, Some(" frontend "), 7).unwrap();
        assert_eq!(named.label, ".env:frontend");
        assert_eq!(env_block_display_name(&named.label), "frontend");
    }

    #[test]
    fn kind_cycle_visits_every_kind_and_wraps() {
        let mut kind = CredentialKind::Password;
        let mut seen = Vec::new();
        for _ in 0..CredentialKind::ALL.len() {
            seen.push(kind);
            kind = kind.cycle();
        }
        assert_eq!(seen, CredentialKind::ALL);
        assert_eq!(kind, CredentialKind::Password);
    }
}
