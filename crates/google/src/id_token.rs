//! Verification of Google ID tokens (the JWT returned by Sign in with Google
//! on Android via Credential Manager). The signature is checked locally
//! against Google's published RSA keys (JWKS), then the issuer, audience,
//! expiry and nonce claims are validated before the profile is trusted.
//! Errors never echo the token or key material.

use std::time::{SystemTime, UNIX_EPOCH};

use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use serde_json::Value;

use crate::encoding;
use crate::{agent, finish_json, parse_user, GoogleError, GoogleUser};

const CERTS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
/// ID tokens are short-lived JWTs; anything this large is not one.
const MAX_TOKEN_BYTES: usize = 16 * 1024;

/// Verifies a Google ID token for `audience` (the Web application OAuth
/// client ID the token was issued to) and, when given, the `nonce` the
/// sign-in started with. Fetches Google's current signing keys; call on a
/// background task. Returns the account profile.
pub fn verify_id_token(
    id_token: &str,
    audience: &str,
    nonce: Option<&str>,
) -> Result<GoogleUser, GoogleError> {
    if audience.trim().is_empty() {
        return Err(GoogleError::NotConfigured);
    }
    let agent = agent();
    let response = agent
        .get(CERTS_URL)
        .set("Accept", "application/json")
        .call();
    let jwks = finish_json(response)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    verify_id_token_with_keys(id_token, audience, nonce, &jwks, now)
}

/// [`verify_id_token`] against already-fetched keys at a given time (tests).
pub(crate) fn verify_id_token_with_keys(
    id_token: &str,
    audience: &str,
    nonce: Option<&str>,
    jwks: &Value,
    now: i64,
) -> Result<GoogleUser, GoogleError> {
    let token = id_token.trim();
    if token.is_empty() || token.len() > MAX_TOKEN_BYTES {
        return Err(GoogleError::Unauthorized);
    }
    let mut parts = token.splitn(3, '.');
    let (header_part, payload_part, signature_part) =
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(h), Some(p), Some(s), None)
                if !h.is_empty() && !p.is_empty() && !s.is_empty() =>
            {
                (h, p, s)
            }
            _ => return Err(GoogleError::Unauthorized),
        };
    let header = decode_json(header_part)?;
    if header.get("alg").and_then(Value::as_str) != Some("RS256") {
        return Err(GoogleError::Unauthorized);
    }
    let kid = header
        .get("kid")
        .and_then(Value::as_str)
        .filter(|k| !k.is_empty() && k.len() <= 128)
        .ok_or(GoogleError::Unauthorized)?;
    let key = jwks
        .get("keys")
        .and_then(Value::as_array)
        .and_then(|keys| {
            keys.iter().find(|key| {
                key.get("kid").and_then(Value::as_str) == Some(kid)
                    && key
                        .get("kty")
                        .and_then(Value::as_str)
                        .is_none_or(|v| v == "RSA")
                    && key
                        .get("use")
                        .and_then(Value::as_str)
                        .is_none_or(|v| v == "sig")
                    && key
                        .get("alg")
                        .and_then(Value::as_str)
                        .is_none_or(|v| v == "RS256")
            })
        })
        .ok_or(GoogleError::Unauthorized)?;
    let modulus = decode_part(key, "n")?;
    let exponent = decode_part(key, "e")?;
    // `ring` verifies RSA keys in RSAPublicKey form: SEQUENCE { n, e }.
    let public_key = rsa_public_key_der(&modulus, &exponent);
    let signature = encoding::base64url_decode(signature_part).ok_or(GoogleError::Unauthorized)?;
    let signing_input = format!("{header_part}.{payload_part}");
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &public_key)
        .verify(signing_input.as_bytes(), &signature)
        .map_err(|_| GoogleError::Unauthorized)?;

    let claims = decode_json(payload_part)?;
    validate_claims(&claims, audience, nonce, now)?;
    let verified = matches!(claims.get("email_verified"), Some(Value::Bool(true)))
        || claims.get("email_verified").and_then(Value::as_str) == Some("true");
    if !verified {
        return Err(GoogleError::UnverifiedEmail);
    }
    parse_user(&claims)
}

/// Claim checks Google's own guidance requires before trusting an ID token:
/// issuer, audience, expiry (and not-before/issued-at sanity), and the
/// sign-in nonce when one was supplied.
fn validate_claims(
    claims: &Value,
    audience: &str,
    nonce: Option<&str>,
    now: i64,
) -> Result<(), GoogleError> {
    let issuer = claims.get("iss").and_then(Value::as_str);
    if !matches!(
        issuer,
        Some("https://accounts.google.com" | "accounts.google.com")
    ) {
        return Err(GoogleError::Unauthorized);
    }
    if claims.get("aud").and_then(Value::as_str) != Some(audience) {
        return Err(GoogleError::Unauthorized);
    }
    let exp = claims
        .get("exp")
        .and_then(Value::as_i64)
        .ok_or(GoogleError::Unauthorized)?;
    if exp <= now {
        return Err(GoogleError::Unauthorized);
    }
    if let Some(iat) = claims.get("iat").and_then(Value::as_i64) {
        if iat > now + 300 {
            return Err(GoogleError::Unauthorized);
        }
    }
    if let Some(nbf) = claims.get("nbf").and_then(Value::as_i64) {
        if nbf > now + 60 {
            return Err(GoogleError::Unauthorized);
        }
    }
    if let Some(expected) = nonce {
        if claims.get("nonce").and_then(Value::as_str) != Some(expected) {
            return Err(GoogleError::Unauthorized);
        }
    }
    Ok(())
}

fn decode_part(key: &Value, field: &str) -> Result<Vec<u8>, GoogleError> {
    let text = key
        .get(field)
        .and_then(Value::as_str)
        .ok_or(GoogleError::Unauthorized)?;
    encoding::base64url_decode(text).ok_or(GoogleError::Unauthorized)
}

fn decode_json(part: &str) -> Result<Value, GoogleError> {
    let bytes = encoding::base64url_decode(part).ok_or(GoogleError::Unauthorized)?;
    serde_json::from_slice(&bytes).map_err(|_| GoogleError::Unauthorized)
}

/// Builds the DER RSAPublicKey (`SEQUENCE { modulus INTEGER, exponent
/// INTEGER }`) for an RSA key from its JWK components, the form `ring`
/// verifies RS256 with.
fn rsa_public_key_der(modulus: &[u8], exponent: &[u8]) -> Vec<u8> {
    let mut rsa_key = der_integer(modulus);
    rsa_key.extend_from_slice(&der_integer(exponent));
    der(0x30, &rsa_key)
}

fn der_integer(unsigned: &[u8]) -> Vec<u8> {
    let mut content = unsigned.to_vec();
    // JWK integers are unsigned; DER INTEGER is signed, so a key whose top
    // bit is set needs a leading zero to stay positive.
    if content.first().is_none_or(|b| b & 0x80 != 0) {
        content.insert(0, 0x00);
    }
    der(0x02, &content)
}

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let len = content.len();
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let mut len_bytes = Vec::new();
        let mut rest = len;
        while rest > 0 {
            len_bytes.push((rest & 0xFF) as u8);
            rest >>= 8;
        }
        len_bytes.reverse();
        out.push(0x80 | len_bytes.len() as u8);
        out.extend_from_slice(&len_bytes);
    }
    out.extend_from_slice(content);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_N: &str = "tawx69xqyaYwnTxby1-ioG30jVPPq7e-N9W6TG0HwvG_xjFCVE4DQe9cpRt08IolFAbHvdw1X7qKVOg1PA_JsZjbTZE7dg99F62IdQqlgzR_q15fHmwAflz9XYkfZoiS8MJ_qg3jzkcIwTHsRltZdvZpFZJfOlCNcN0Rq52ZECdNaMoq0OK8k6gVIl7abBSHBgshI-rktuNL2yJhPluadei15svw0ukTZTiQ9dTK12qLah8inqas2-JRkrSSLZYmIdGvz9jhYN5z3dgU6c0m5u-Zs-cTUGJ-AfbLbKM8S8WcUSD6F2S6PqKw5DwJ0T9WDguk7hJzdSvMg9NzhVtHQw";
    const TEST_TOKEN: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6InRlc3Qta2V5LTEiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2FjY291bnRzLmdvb2dsZS5jb20iLCJhdWQiOiJ0ZXN0LXdlYi1jbGllbnQuYXBwcy5nb29nbGV1c2VyY29udGVudC5jb20iLCJleHAiOjQxMDI0NDQ4MDAsImlhdCI6MTcwMDAwMDAwMCwibm9uY2UiOiJ0ZXN0LW5vbmNlIiwic3ViIjoiMTIzNDU2Nzg5MCIsImVtYWlsIjoiYW5uQGV4YW1wbGUuY29tIiwiZW1haWxfdmVyaWZpZWQiOnRydWUsIm5hbWUiOiJBbm4gRXhhbXBsZSJ9.OJ2ihnW74TrXPMQlyquR21iU_zeba6NE4BxgnRLDP7azcd-X8XqTv3SNrkE_rEPoQ6a2EBpph55JokIRhU2jSpnvGjg1A_AilxpkpuXNgzaGBYHzda0rJ4LXFOiYTN_sKwTN4jaF_vnVEIYEtHqiHBISLfCAn4FRTY7r5USWrXMKLFKnc5BNUB_XpTHnBD7Eo58RWXy_UkuHaa4rCmRMhRSGCShTQ0wGdbYsQRaeHhCl7LuoPy0Dd4UuFdIn5B7zabVpInnYzQVnv25hZOMNiLe7sC7ShDcJjtn0kQkVW8RH7kPjW3k3KMW2RIk58nwVwAI8B2Zvfxkh5N58q2jmLA";
    const AUDIENCE: &str = "test-web-client.apps.googleusercontent.com";

    fn jwks() -> Value {
        serde_json::json!({
            "keys": [{
                "kty": "RSA", "kid": "test-key-1", "use": "sig", "alg": "RS256",
                "n": TEST_N, "e": "AQAB"
            }]
        })
    }

    #[test]
    fn verifies_a_google_signed_token() {
        let user = verify_id_token_with_keys(
            TEST_TOKEN,
            AUDIENCE,
            Some("test-nonce"),
            &jwks(),
            1_800_000_000,
        )
        .unwrap();
        assert_eq!(
            user,
            GoogleUser {
                sub: "1234567890".into(),
                email: "ann@example.com".into(),
                name: "Ann Example".into(),
            }
        );
    }

    #[test]
    fn rejects_wrong_audience_nonce_expiry_and_tampering() {
        let now = 1_800_000_000;
        assert!(matches!(
            verify_id_token_with_keys(TEST_TOKEN, "other-client", Some("test-nonce"), &jwks(), now),
            Err(GoogleError::Unauthorized)
        ));
        assert!(matches!(
            verify_id_token_with_keys(TEST_TOKEN, AUDIENCE, Some("wrong-nonce"), &jwks(), now),
            Err(GoogleError::Unauthorized)
        ));
        assert!(matches!(
            verify_id_token_with_keys(
                TEST_TOKEN,
                AUDIENCE,
                Some("test-nonce"),
                &jwks(),
                4_102_444_801
            ),
            Err(GoogleError::Unauthorized)
        ));
        // Flip a payload character: the signature no longer matches.
        let mut chars: Vec<char> = TEST_TOKEN.chars().collect();
        let payload_start = TEST_TOKEN.find('.').unwrap() + 1;
        chars[payload_start + 10] = if chars[payload_start + 10] == 'A' {
            'B'
        } else {
            'A'
        };
        let tampered: String = chars.into_iter().collect();
        assert!(
            verify_id_token_with_keys(&tampered, AUDIENCE, Some("test-nonce"), &jwks(), now)
                .is_err()
        );
        // Unknown kid: rebuild the header with a different `kid`.
        let header = encoding::base64url(
            serde_json::json!({"alg": "RS256", "kid": "other-key", "typ": "JWT"})
                .to_string()
                .as_bytes(),
        );
        let rest = TEST_TOKEN.split_once('.').unwrap().1;
        let other_kid = format!("{header}.{rest}");
        assert!(
            verify_id_token_with_keys(&other_kid, AUDIENCE, Some("test-nonce"), &jwks(), now)
                .is_err()
        );
    }

    #[test]
    fn rsa_public_key_der_encodes_a_small_key() {
        // SEQUENCE(INTEGER 0x0080 sign-padded, INTEGER 3).
        let expected = vec![
            0x30, 0x07, // SEQUENCE, 7 bytes
            0x02, 0x02, 0x00, 0x80, // INTEGER 128 (sign-padded)
            0x02, 0x01, 0x03, // INTEGER 3
        ];
        assert_eq!(rsa_public_key_der(&[0x80], &[0x03]), expected);
    }
}
