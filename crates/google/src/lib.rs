//! Google sign-in for the desktop app: OAuth 2.0 authorization code with PKCE
//! and a loopback redirect. The user's browser signs in with Google; the
//! callback arrives on `http://127.0.0.1:<port>`, and this crate
//! exchanges the code and reads the account's profile (`sub`, email, name).
//!
//! Plain blocking HTTP (`ureq`), meant to run on a background task. The OAuth
//! tokens stay in this process and are wiped when done; errors never contain
//! the client secret or tokens.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use chacha20poly1305::aead::rand_core::{OsRng, RngCore};
use ureq::serde_json::{self, Value};
use zeroize::Zeroizing;

mod encoding;
mod id_token;

pub use id_token::verify_id_token;

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const USER_AGENT: &str = "devspace";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Largest callback request head we accept.
const MAX_REQUEST_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GoogleError {
    #[error("Google sign-in is not configured. Enter a Desktop app OAuth client id and secret.")]
    NotConfigured,
    #[error("{0}")]
    Invalid(String),
    #[error("Google didn't accept the sign-in. Try again.")]
    Unauthorized,
    #[error("Google didn't accept the sign-in: {0}")]
    Api(String),
    #[error("couldn't reach Google: {0}")]
    Network(String),
    #[error("You cancelled the Google sign-in.")]
    Denied,
    #[error("Google sign-in was cancelled or timed out. Try again.")]
    Cancelled,
    #[error("Google sign-in returned an unexpected response. Try again.")]
    StateMismatch,
    #[error("That Google account's email address is not verified.")]
    UnverifiedEmail,
}

/// The OAuth client of a Google "Desktop app" OAuth client.
pub struct GoogleConfig {
    pub client_id: String,
    /// Google issues a secret even for installed apps; PKCE is what protects
    /// the exchange, but Google still expects the secret in the token request.
    pub client_secret: Zeroizing<String>,
}

/// The signed-in Google account's profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleUser {
    pub sub: String,
    pub email: String,
    pub name: String,
}

/// An in-progress sign-in: a loopback listener waiting for Google's redirect.
pub struct AuthSession {
    listener: TcpListener,
    redirect_uri: String,
    state: String,
    code_verifier: String,
    auth_url: String,
}

/// The authorization code captured from the loopback redirect, with what the
/// server needs to finish the exchange ([`finish`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthCode {
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
}

impl AuthSession {
    /// The Google authorization page to open in the user's browser.
    pub fn auth_url(&self) -> &str {
        &self.auth_url
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Waits for the browser callback, validates the state and returns the
    /// authorization code. Other requests (for example `/favicon.ico`) are
    /// answered and ignored.
    fn wait_for_code(self, timeout: Duration) -> Result<AuthCode, GoogleError> {
        let deadline = Instant::now() + timeout;
        loop {
            if Instant::now() >= deadline {
                return Err(GoogleError::Cancelled);
            }
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let Some(request) = read_request(&mut stream) else {
                        continue;
                    };
                    let mut parts = request.lines().next().unwrap_or("").split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let target = parts.next().unwrap_or("");
                    if method != "GET" {
                        respond(&mut stream, "405 Method Not Allowed", PAGE_FAILED);
                        continue;
                    }
                    let (path, query) = target.split_once('?').unwrap_or((target, ""));
                    if path != "/" && path != "/callback" {
                        respond(&mut stream, "404 Not Found", PAGE_NOT_FOUND);
                        continue;
                    }
                    let mut code = None;
                    let mut state = None;
                    let mut error = None;
                    let mut error_description = None;
                    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
                        match key.as_ref() {
                            "code" => code = Some(value.into_owned()),
                            "state" => state = Some(value.into_owned()),
                            "error" => error = Some(value.into_owned()),
                            "error_description" => error_description = Some(value.into_owned()),
                            _ => {}
                        }
                    }
                    if let Some(error) = error {
                        respond(&mut stream, "200 OK", PAGE_FAILED);
                        if error == "access_denied" {
                            return Err(GoogleError::Denied);
                        }
                        let detail = error_description.unwrap_or(error);
                        return Err(GoogleError::Api(detail));
                    }
                    if state.as_deref() != Some(self.state.as_str()) {
                        respond(&mut stream, "400 Bad Request", PAGE_FAILED);
                        return Err(GoogleError::StateMismatch);
                    }
                    let Some(code) = code.filter(|c| !c.is_empty()) else {
                        respond(&mut stream, "400 Bad Request", PAGE_FAILED);
                        return Err(GoogleError::StateMismatch);
                    };
                    respond(&mut stream, "200 OK", PAGE_SIGNED_IN);
                    return Ok(AuthCode {
                        code,
                        code_verifier: self.code_verifier,
                        redirect_uri: self.redirect_uri,
                    });
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => return Err(GoogleError::Network(format!("callback listener: {e}"))),
            }
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while buf.len() < MAX_REQUEST_BYTES {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.windows(2).any(|w| w == b"\n\n")
                {
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                break;
            }
            Err(_) => return None,
        }
    }
    (!buf.is_empty()).then(|| String::from_utf8_lossy(&buf).into_owned())
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

const PAGE_SIGNED_IN: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Signed in</title></head>\
<body style=\"font-family:system-ui,sans-serif;display:flex;min-height:100vh;align-items:center;justify-content:center;background:#101216;color:#e8eaf0\">\
<div style=\"text-align:center\"><h1 style=\"font-size:20px\">Signed in to Devspace</h1>\
<p style=\"color:#a4a9b8\">You can close this tab and return to the app.</p></div></body></html>";

const PAGE_FAILED: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Sign-in failed</title></head>\
<body style=\"font-family:system-ui,sans-serif;display:flex;min-height:100vh;align-items:center;justify-content:center;background:#101216;color:#e8eaf0\">\
<div style=\"text-align:center\"><h1 style=\"font-size:20px\">Sign-in didn't finish</h1>\
<p style=\"color:#a4a9b8\">Return to Devspace and try again.</p></div></body></html>";

const PAGE_NOT_FOUND: &str =
    "<!doctype html><html><body><p>Not found. Return to Devspace.</p></body></html>";

/// Builds the authorization URL and starts a loopback listener on an ephemeral
/// port. The caller opens [`AuthSession::auth_url`] in the browser.
pub fn start(config: &GoogleConfig) -> Result<AuthSession, GoogleError> {
    if config.client_id.trim().is_empty() || config.client_secret.trim().is_empty() {
        return Err(GoogleError::NotConfigured);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| GoogleError::Network(format!("could not start the sign-in listener: {e}")))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| GoogleError::Network(format!("could not start the sign-in listener: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| GoogleError::Network(format!("could not start the sign-in listener: {e}")))?
        .port();
    // Google's installed-app redirect is a bare loopback origin with an
    // optional port and no path; `/callback` makes consent reject the request.
    let redirect_uri = format!("http://127.0.0.1:{port}");
    let state = encoding::base64url(&random_bytes(32));
    let code_verifier = encoding::base64url(&random_bytes(32));
    let code_challenge = encoding::base64url(&encoding::sha256(code_verifier.as_bytes()));

    let mut url = url::Url::parse(AUTH_URL)
        .map_err(|e| GoogleError::Invalid(format!("authorization URL: {e}")))?;
    url.query_pairs_mut()
        .append_pair("client_id", config.client_id.trim())
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email profile")
        .append_pair("code_challenge", &code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state)
        .append_pair("prompt", "select_account");
    // `query_pairs_mut` form-encodes spaces in `scope` as `+`; Google's
    // account chooser rejects that form and expects `%20`.
    let auth_url = url.as_str().replace('+', "%20");
    Ok(AuthSession {
        listener,
        redirect_uri,
        state,
        code_verifier,
        auth_url,
    })
}

/// Waits for the browser redirect and returns the authorization code. The
/// desktop app sends it to its DevSpace server, which runs [`finish`] and
/// creates a sign-in session. Blocks, so call it on a background task.
pub fn wait_for_code(session: AuthSession, timeout: Duration) -> Result<AuthCode, GoogleError> {
    session.wait_for_code(timeout)
}

/// Finishes a sign-in: exchanges `auth` for tokens and reads the Google
/// profile. Used by the server after a desktop sign-in.
pub fn finish(config: &GoogleConfig, auth: &AuthCode) -> Result<GoogleUser, GoogleError> {
    let agent = agent();
    let token = exchange_code(&agent, config, auth)?;
    fetch_user(&agent, &token)
}

/// Runs the whole browser sign-in: waits for the redirect, exchanges the code
/// and returns the Google profile. Blocks, so call it on a background task.
pub fn complete(
    config: &GoogleConfig,
    session: AuthSession,
    timeout: Duration,
) -> Result<GoogleUser, GoogleError> {
    let auth = wait_for_code(session, timeout)?;
    finish(config, &auth)
}

// ---- device flow (mobile sign-in with a limited-input-devices client) ----

const DEVICE_CODE_URL: &str = "https://oauth2.googleapis.com/device/code";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// A started device login: show `user_code` and send the user to
/// `verification_url`; poll Google with `poll_device`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceLogin {
    /// Kept zeroized: it authorises polling until the login finishes.
    pub device_code: Zeroizing<String>,
    pub user_code: String,
    pub verification_url: String,
    /// Minimum seconds between polls.
    pub interval: u64,
    pub expires_in: u64,
}

/// One poll result for a device login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    /// The user has not approved yet; poll again after the interval.
    Pending,
    /// Polling too fast; wait longer before the next poll.
    SlowDown,
    /// Approved: the Google profile is ready.
    Ready(GoogleUser),
    /// The user refused the sign-in.
    Denied,
    /// The code expired before approval; start a new login.
    Expired,
}

fn parse_device_login(value: &Value) -> Result<DeviceLogin, GoogleError> {
    let device_code = value
        .get("device_code")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(|t| Zeroizing::new(t.to_owned()))
        .ok_or_else(|| GoogleError::Api("Google did not return a device code".into()))?;
    let user_code = value
        .get("user_code")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| GoogleError::Api("Google did not return a user code".into()))?
        .to_owned();
    let verification_url = value
        .get("verification_url")
        .or_else(|| value.get("verification_uri"))
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .unwrap_or("https://www.google.com/device")
        .to_owned();
    Ok(DeviceLogin {
        device_code,
        user_code,
        verification_url,
        interval: value.get("interval").and_then(Value::as_u64).unwrap_or(5),
        expires_in: value
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(1800),
    })
}

/// Starts a Google OAuth device login. The client must be an OAuth client of
/// type "TVs and Limited Input devices". Blocks on HTTPS.
pub fn start_device(config: &GoogleConfig) -> Result<DeviceLogin, GoogleError> {
    if config.client_id.trim().is_empty() || config.client_secret.trim().is_empty() {
        return Err(GoogleError::NotConfigured);
    }
    let agent = agent();
    let response = agent
        .post(DEVICE_CODE_URL)
        .set("Accept", "application/json")
        .send_form(&[
            ("client_id", config.client_id.trim()),
            ("scope", "openid email profile"),
        ]);
    let value = finish_json(response)?;
    parse_device_login(&value)
}

/// One poll of a device login. `Pending`/`SlowDown` mean call again after a
/// pause; the result is `Ready` once the user approved in their browser.
pub fn poll_device(config: &GoogleConfig, device_code: &str) -> Result<DevicePoll, GoogleError> {
    let agent = agent();
    let response = agent
        .post(TOKEN_URL)
        .set("Accept", "application/json")
        .send_form(&[
            ("client_id", config.client_id.trim()),
            ("client_secret", config.client_secret.as_str()),
            ("device_code", device_code),
            ("grant_type", DEVICE_GRANT),
        ]);
    // Pending/denied/expired come back as an HTTP 400 with a JSON `error`
    // field, so read the body on both success and status errors.
    let value: Value = match response {
        Ok(response) => response
            .into_json::<Value>()
            .map_err(|e| GoogleError::Network(e.to_string()))?,
        Err(ureq::Error::Status(_, response)) => {
            let body = response.into_string().unwrap_or_default();
            serde_json::from_str(&body).unwrap_or(Value::Null)
        }
        Err(e) => return Err(network(e)),
    };
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Ok(match error {
            "authorization_pending" => DevicePoll::Pending,
            "slow_down" => DevicePoll::SlowDown,
            "access_denied" => DevicePoll::Denied,
            "expired_token" => DevicePoll::Expired,
            other => return Err(GoogleError::Api(format!("Google answered: {other}"))),
        });
    }
    let Some(token) = value
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    else {
        return Err(GoogleError::Api(
            "Google did not return an access token".into(),
        ));
    };
    let token = Zeroizing::new(token.to_owned());
    let user = fetch_user(&agent, &token)?;
    Ok(DevicePoll::Ready(user))
}

fn random_bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; len];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
}

fn network(e: ureq::Error) -> GoogleError {
    GoogleError::Network(match e {
        ureq::Error::Transport(t) => t.kind().to_string(),
        ureq::Error::Status(code, _) => format!("Google answered with status {code}"),
    })
}

fn api_error(status: u16, body: &str) -> GoogleError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let error = parsed
        .as_ref()
        .and_then(|v| v.get("error"))
        .and_then(Value::as_str);
    let description = parsed
        .as_ref()
        .and_then(|v| v.get("error_description"))
        .and_then(Value::as_str)
        .or(error);
    match description {
        Some(detail) => GoogleError::Api(format!("{detail} (HTTP {status})")),
        None if status == 401 => GoogleError::Unauthorized,
        None => GoogleError::Api(format!("Google answered with HTTP {status}")),
    }
}

fn finish_json(result: Result<ureq::Response, ureq::Error>) -> Result<Value, GoogleError> {
    match result {
        Ok(response) => response
            .into_json::<Value>()
            .map_err(|e| GoogleError::Network(e.to_string())),
        Err(ureq::Error::Status(status, response)) => {
            let body = response.into_string().unwrap_or_default();
            Err(api_error(status, &body))
        }
        Err(e) => Err(network(e)),
    }
}

fn exchange_code(
    agent: &ureq::Agent,
    config: &GoogleConfig,
    auth: &AuthCode,
) -> Result<Zeroizing<String>, GoogleError> {
    let response = agent
        .post(TOKEN_URL)
        .set("Accept", "application/json")
        .send_form(&[
            ("client_id", config.client_id.trim()),
            ("client_secret", config.client_secret.as_str()),
            ("code", &auth.code),
            ("code_verifier", &auth.code_verifier),
            ("redirect_uri", &auth.redirect_uri),
            ("grant_type", "authorization_code"),
        ]);
    let value = finish_json(response)?;
    value
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(|token| Zeroizing::new(token.to_owned()))
        .ok_or_else(|| GoogleError::Api("Google did not return an access token".into()))
}

fn fetch_user(agent: &ureq::Agent, token: &str) -> Result<GoogleUser, GoogleError> {
    let response = agent
        .get(USERINFO_URL)
        .set("Accept", "application/json")
        .set("Authorization", &format!("Bearer {token}"))
        .call();
    let value = finish_json(response)?;
    parse_user(&value)
}

/// Turns a Google userinfo response into the profile we store.
pub fn parse_user(value: &Value) -> Result<GoogleUser, GoogleError> {
    if value.get("email_verified").and_then(Value::as_bool) == Some(false) {
        return Err(GoogleError::UnverifiedEmail);
    }
    let sub = value
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| GoogleError::Api("Google didn't say which account signed in".into()))?;
    if sub.len() > 255 || !sub.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(GoogleError::Api(
            "Google returned an unusable account id".into(),
        ));
    }
    let email = value
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 320 && !s.chars().any(char::is_control))
        .ok_or_else(|| GoogleError::Api("Google didn't share an email address".into()))?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(|s| {
            s.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect::<String>()
        })
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(200).collect::<String>())
        .unwrap_or_else(|| {
            email
                .split('@')
                .next()
                .unwrap_or(email)
                .chars()
                .take(200)
                .collect()
        });
    Ok(GoogleUser {
        sub: sub.to_owned(),
        email: email.to_owned(),
        name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> GoogleConfig {
        GoogleConfig {
            client_id: "client-id.apps.googleusercontent.com".into(),
            client_secret: Zeroizing::new("client-secret".into()),
        }
    }

    #[test]
    fn sha256_and_base64url_match_known_vectors() {
        let digest = encoding::sha256(b"abc");
        assert_eq!(
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            encoding::sha256(b"")
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(encoding::base64url(b""), "");
        assert_eq!(encoding::base64url(b"f"), "Zg");
        assert_eq!(encoding::base64url(b"fo"), "Zm8");
        assert_eq!(encoding::base64url(b"foo"), "Zm9v");
        assert_eq!(encoding::base64url(&[0xfb, 0xff]), "-_8");
        // RFC 7636 appendix B example.
        let challenge = encoding::base64url(&encoding::sha256(
            b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
        ));
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn base64url_decode_round_trips_and_rejects_junk() {
        assert_eq!(encoding::base64url_decode("").as_deref(), Some(&[][..]));
        assert_eq!(encoding::base64url_decode("Zg").unwrap(), b"f");
        assert_eq!(encoding::base64url_decode("Zm8").unwrap(), b"fo");
        assert_eq!(encoding::base64url_decode("Zm9v").unwrap(), b"foo");
        let bytes: Vec<u8> = (0u8..=255).collect();
        assert_eq!(
            encoding::base64url_decode(&encoding::base64url(&bytes)).unwrap(),
            bytes
        );
        for junk in ["Z", "Zm9v=", "Zm 9v", "Zm9v\n", "Zm+v", "Zm/v"] {
            assert_eq!(encoding::base64url_decode(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn authorization_url_has_pkce_state_and_loopback_redirect() {
        let session = start(&config()).unwrap();
        let url = url::Url::parse(session.auth_url()).unwrap();
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            query.get("client_id").map(String::as_str),
            Some("client-id.apps.googleusercontent.com")
        );
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some(session.redirect_uri())
        );
        assert!(session.redirect_uri().starts_with("http://127.0.0.1:"));
        assert!(!session.redirect_uri().contains("/callback"));
        assert!(!session.auth_url().contains('+'));
        assert!(session
            .auth_url()
            .contains("scope=openid%20email%20profile"));
        assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            query.get("scope").map(String::as_str),
            Some("openid email profile")
        );
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(query.get("code_challenge").map(|s| s.len()), Some(43));
        assert_eq!(query.get("state").map(|s| s.len()), Some(43));
    }

    #[test]
    fn empty_credentials_are_refused() {
        let mut cfg = config();
        cfg.client_id = "  ".into();
        assert!(matches!(start(&cfg), Err(GoogleError::NotConfigured)));
        cfg.client_id = "id".into();
        cfg.client_secret = Zeroizing::new("".into());
        assert!(matches!(start(&cfg), Err(GoogleError::NotConfigured)));
    }

    #[test]
    fn callback_accepts_the_matching_state_and_ignores_other_paths() {
        let session = start(&config()).unwrap();
        let redirect = session.redirect_uri().to_owned();
        let auth_url = url::Url::parse(session.auth_url()).unwrap();
        let state = auth_url
            .query_pairs()
            .find(|(k, _)| k == "state")
            .unwrap()
            .1
            .into_owned();
        let port: u16 = session
            .redirect_uri()
            .rsplit_once(':')
            .unwrap()
            .1
            .parse()
            .unwrap();
        let request = format!(
            "GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n\
             GET /?code=the-code&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
        // Two separate connections, as a browser makes them.
        std::thread::spawn(move || {
            let mut first = TcpStream::connect(("127.0.0.1", port)).unwrap();
            first
                .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
            let mut reply = [0u8; 64];
            let _ = first.read(&mut reply);
            let mut second = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let (_, callback) = request
                .split_once("\r\n\r\n")
                .unwrap_or(("", request.as_str()));
            second.write_all(callback.as_bytes()).unwrap();
            let _ = second.read(&mut reply);
        });
        let code = session.wait_for_code(Duration::from_secs(5)).unwrap();
        assert_eq!(code.code, "the-code");
        assert_eq!(code.redirect_uri, redirect);
    }

    #[test]
    fn callback_rejects_a_wrong_state_and_denial() {
        for (query, expected) in [
            ("code=x&state=wrong", GoogleError::StateMismatch),
            ("error=access_denied&state=STATE", GoogleError::Denied),
            ("state=STATE", GoogleError::StateMismatch),
        ] {
            let session = start(&config()).unwrap();
            let state = url::Url::parse(session.auth_url())
                .unwrap()
                .query_pairs()
                .find(|(k, _)| k == "state")
                .unwrap()
                .1
                .into_owned();
            let query = query.replace("STATE", &state);
            let sent = query.clone();
            let port: u16 = session
                .redirect_uri()
                .rsplit_once(':')
                .unwrap()
                .1
                .parse()
                .unwrap();
            let quit = std::thread::spawn(move || {
                let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                stream
                    .write_all(format!("GET /?{sent} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                    .unwrap();
                let mut reply = [0u8; 64];
                let _ = stream.read(&mut reply);
            });
            let error = match session.wait_for_code(Duration::from_secs(5)) {
                Ok(_) => panic!("callback should have been rejected: {query}"),
                Err(error) => error,
            };
            assert_eq!(error, expected, "query {query}");
            quit.join().unwrap();
        }
    }

    #[test]
    fn profile_requires_a_subject_and_verified_email_and_falls_back_to_email_name() {
        let ok: Value = serde_json::from_str(
            r#"{"sub":"123","email":"ann@example.com","email_verified":true}"#,
        )
        .unwrap();
        assert_eq!(
            parse_user(&ok).unwrap(),
            GoogleUser {
                sub: "123".into(),
                email: "ann@example.com".into(),
                name: "ann".into(),
            }
        );
        let unverified: Value = serde_json::from_str(
            r#"{"sub":"123","email":"ann@example.com","email_verified":false}"#,
        )
        .unwrap();
        assert!(matches!(
            parse_user(&unverified),
            Err(GoogleError::UnverifiedEmail)
        ));
        let missing: Value = serde_json::from_str(r#"{"email":"a@b.c"}"#).unwrap();
        assert!(parse_user(&missing).is_err());
        let no_email: Value = serde_json::from_str(r#"{"sub":"1"}"#).unwrap();
        assert!(parse_user(&no_email).is_err());
    }

    #[test]
    fn a_short_timeout_cancels_the_wait() {
        let session = start(&config()).unwrap();
        assert!(matches!(
            session.wait_for_code(Duration::from_millis(30)),
            Err(GoogleError::Cancelled)
        ));
    }

    #[test]
    fn device_login_parsing_reads_google_answers() {
        let value: Value = serde_json::from_str(
            r#"{"device_code":"dev","user_code":"ABCD-EFGH","verification_url":"https://www.google.com/device","interval":5,"expires_in":1800}"#,
        )
        .unwrap();
        let login = parse_device_login(&value).unwrap();
        assert_eq!(login.device_code.as_str(), "dev");
        assert_eq!(login.user_code, "ABCD-EFGH");
        assert_eq!(login.verification_url, "https://www.google.com/device");
        assert_eq!(login.interval, 5);
        assert_eq!(login.expires_in, 1800);

        let minimal: Value =
            serde_json::from_str(r#"{"device_code":"d","user_code":"U"}"#).unwrap();
        let login = parse_device_login(&minimal).unwrap();
        assert_eq!(login.interval, 5, "default interval");
        assert_eq!(
            login.verification_url, "https://www.google.com/device",
            "default verification URL"
        );
        assert!(parse_device_login(&serde_json::json!({"user_code":"U"})).is_err());
        assert!(parse_device_login(&serde_json::json!({"device_code":"d"})).is_err());
    }
}
