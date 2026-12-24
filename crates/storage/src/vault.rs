//! Encryption for the credentials vault.
//!
//! Secrets are sealed with XChaCha20-Poly1305. Its 24-byte nonce is large
//! enough to draw at random for every secret without a realistic chance of
//! reuse. The 32-byte key is derived with Argon2id from the user's PIN,
//! so it works on any computer and is never stored anywhere. The database
//! holds only the salt, the cost settings and an encrypted check value that
//! tells a wrong PIN apart ([`VaultRecord`]).
//!
//! Nothing here logs or formats a secret, and error messages never contain
//! one. Decrypted data comes back in [`Zeroizing`] so it is wiped on drop.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{rand_core::RngCore, Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

pub use zeroize::Zeroizing as Secret;

const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;

/// Digits in the PIN of a new vault. The user chose convenience: a million
/// possibilities can be searched by someone holding a copy of the database, so
/// the derivation below is made as costly as is comfortable.
pub const PIN_DIGITS: usize = 6;

/// Argon2id cost for new vaults: 256 MiB, 3 passes.
const MEMORY_KIB: u32 = 256 * 1024;
const PASSES: u32 = 3;
/// Limits on stored settings, so an edited row cannot exhaust the machine or
/// quietly weaken the derivation.
const MEMORY_RANGE: std::ops::RangeInclusive<u32> = 19 * 1024..=1024 * 1024;
const PASS_RANGE: std::ops::RangeInclusive<u32> = 2..=10;

/// What the check value is bound to.
const CHECK_BINDING: &[u8] = b"devspace-vault-check";
const CHECK_TEXT: &[u8] = b"devspace";

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// Encryption failed (should not happen with a valid key).
    #[error("could not encrypt the secret")]
    Encrypt,
    /// The ciphertext did not authenticate: wrong key, tampered data or a
    /// row whose binding does not match.
    #[error(
        "could not decrypt the secret: it was saved with another key or is damaged. \
         Edit it and type the secret again"
    )]
    Decrypt,
    #[error("wrong PIN")]
    WrongPin,
    #[error("the PIN must be {PIN_DIGITS} digits")]
    InvalidPin,
    #[error("the stored vault settings are not valid")]
    BadSettings,
}

/// What the database keeps about the vault. None of it is secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultRecord {
    pub salt: Vec<u8>,
    pub memory_kib: u32,
    pub passes: u32,
    pub nonce: Vec<u8>,
    pub check: Vec<u8>,
}

fn derive(
    pin: &str,
    salt: &[u8],
    memory_kib: u32,
    passes: u32,
) -> Result<Zeroizing<[u8; KEY_LEN]>, VaultError> {
    if salt.len() != SALT_LEN
        || !MEMORY_RANGE.contains(&memory_kib)
        || !PASS_RANGE.contains(&passes)
    {
        return Err(VaultError::BadSettings);
    }
    let params =
        Params::new(memory_kib, passes, 1, Some(KEY_LEN)).map_err(|_| VaultError::BadSettings)?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pin.as_bytes(), salt, key.as_mut())
        .map_err(|_| VaultError::BadSettings)?;
    Ok(key)
}

impl VaultRecord {
    /// Sets up a new vault. Deliberately slow: call it off the UI thread.
    pub fn create(pin: &str) -> Result<(Self, Vault), VaultError> {
        if pin.len() != PIN_DIGITS || !pin.bytes().all(|b| b.is_ascii_digit()) {
            return Err(VaultError::InvalidPin);
        }
        let mut salt = vec![0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let key = derive(pin, &salt, MEMORY_KIB, PASSES)?;
        let vault = Vault::from_key(&key);
        let sealed = vault.seal(CHECK_BINDING, CHECK_TEXT)?;
        let record = Self {
            salt,
            memory_kib: MEMORY_KIB,
            passes: PASSES,
            nonce: sealed.nonce,
            check: sealed.ciphertext,
        };
        Ok((record, vault))
    }

    /// Derives the key from `pin` and checks it. Deliberately slow:
    /// call it off the UI thread.
    pub fn unlock(&self, pin: &str) -> Result<Vault, VaultError> {
        let key = derive(pin, &self.salt, self.memory_kib, self.passes)?;
        let vault = Vault::from_key(&key);
        match vault.open_sealed(CHECK_BINDING, &self.nonce, &self.check) {
            Ok(text) if text.as_slice() == CHECK_TEXT => Ok(vault),
            _ => Err(VaultError::WrongPin),
        }
    }
}

/// A sealed secret: what the `credentials` row stores.
pub struct Sealed {
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

/// The unlocked vault: encrypts and decrypts secrets with the master key.
pub struct Vault {
    cipher: XChaCha20Poly1305,
}

impl Vault {
    /// Builds a vault from a raw key.
    pub fn from_key(key: &[u8; KEY_LEN]) -> Self {
        Self {
            cipher: XChaCha20Poly1305::new(key.into()),
        }
    }

    /// Seals `plaintext` under a fresh random nonce. `binding` is
    /// authenticated but not stored: decryption only works with the same
    /// binding, so a ciphertext copied into another row stops opening.
    pub fn seal(&self, binding: &[u8], plaintext: &[u8]) -> Result<Sealed, VaultError> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad: binding,
                },
            )
            .map_err(|_| VaultError::Encrypt)?;
        Ok(Sealed {
            nonce: nonce.to_vec(),
            ciphertext,
        })
    }

    /// Opens a secret sealed by [`Self::seal`] with the same `binding`.
    pub fn open_sealed(
        &self,
        binding: &[u8],
        nonce: &[u8],
        ciphertext: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        if nonce.len() != NONCE_LEN {
            return Err(VaultError::Decrypt);
        }
        self.cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: binding,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| VaultError::Decrypt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn vault() -> Vault {
        Vault::from_key(&[7; KEY_LEN])
    }

    #[test]
    fn round_trip_binding_and_wrong_key() {
        let sealed = vault().seal(b"row1", b"secret").unwrap();
        let open =
            |v: &Vault, binding: &[u8]| v.open_sealed(binding, &sealed.nonce, &sealed.ciphertext);
        assert_eq!(open(&vault(), b"row1").unwrap().as_slice(), b"secret");
        assert!(open(&vault(), b"row2").is_err());
        assert!(open(&Vault::from_key(&[8; KEY_LEN]), b"row1").is_err());
        assert!(vault()
            .open_sealed(b"row1", b"short", &sealed.ciphertext)
            .is_err());
    }

    #[test]
    fn a_nonce_is_never_reused() {
        let v = vault();
        let nonces: HashSet<Vec<u8>> = (0..200)
            .map(|_| v.seal(b"b", b"x").unwrap().nonce)
            .collect();
        assert_eq!(nonces.len(), 200);
    }

    #[test]
    fn the_same_pin_unlocks_and_another_does_not() {
        let (record, vault) = VaultRecord::create("481516").unwrap();
        let sealed = vault.seal(b"b", b"secret").unwrap();
        // What another computer does with only the stored record.
        let again = record.clone().unlock("481516").unwrap();
        let plain = again
            .open_sealed(b"b", &sealed.nonce, &sealed.ciphertext)
            .unwrap();
        assert_eq!(plain.as_slice(), b"secret");
        assert!(matches!(record.unlock("481517"), Err(VaultError::WrongPin)));
        let (other, _) = VaultRecord::create("481516").unwrap();
        assert_ne!(other.salt, record.salt);
    }

    #[test]
    fn other_pins_and_weakened_settings_are_refused() {
        for bad in ["12345", "1234567", "12345a", "", "١٢٣٤٥٦"] {
            assert!(
                matches!(VaultRecord::create(bad), Err(VaultError::InvalidPin)),
                "{bad:?}"
            );
        }
        let (mut record, _) = VaultRecord::create("000000").unwrap();
        record.memory_kib = 8;
        assert!(matches!(
            record.unlock("000000"),
            Err(VaultError::BadSettings)
        ));
    }
}
