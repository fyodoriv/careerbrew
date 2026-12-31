//! Byte-level vault codec; no production key, filesystem, or policy routing.

use base64::engine::{general_purpose, DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use fernet::Fernet;

pub mod atomic;
pub mod backup;
pub mod bulk;
pub mod canon;
pub mod capture;
pub mod checkout;
pub mod cli;
pub mod clock;
pub mod damaged;
pub mod data;
pub mod events;
pub mod helpers;
pub mod json_yaml;
pub mod keyfile;
pub mod lesson_scores;
pub mod lock;
pub mod pyyaml_read;
pub mod receipts;
pub mod restic;
pub mod secrets;
pub mod settings;
mod snapshot_stage;
pub mod snapshots;
pub mod store;
pub mod sync;
pub mod synthetic;
mod synthetic_bulk;
pub mod synthetic_transfer;
pub mod test_home;
pub mod transfer;
pub mod write_mark;

pub const MAGIC: &[u8] = b"CBV1\n";

#[derive(Debug)]
pub struct VaultError;

fn cipher(key: Option<&str>) -> Result<Fernet, VaultError> {
    key.and_then(Fernet::new).ok_or(VaultError)
}

pub fn seal(key: &str, plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
    let token = cipher(Some(key))?.encrypt(plaintext);
    let mut result = Vec::with_capacity(MAGIC.len() + token.len());
    result.extend_from_slice(MAGIC);
    result.extend_from_slice(token.as_bytes());
    Ok(result)
}

fn python_token_bytes(token: &[u8]) -> Result<Vec<u8>, VaultError> {
    // Python's non-validating URL-safe decoder ignores nonalphabet bytes but
    // still requires enough padding. Authentication remains Fernet's job.
    let mut filtered = Vec::with_capacity(token.len());
    let mut pads = 0;
    let mut complete = false;
    for &byte in token {
        let position = filtered.len() % 4;
        if byte == b'=' {
            if position >= 2 {
                pads += 1;
                if position + pads >= 4 {
                    complete = true;
                    break;
                }
            }
            continue;
        }
        let byte = match byte {
            b'-' => b'+',
            b'_' => b'/',
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' => byte,
            _ => continue,
        };
        pads = 0;
        filtered.push(byte);
    }
    let required = (4 - filtered.len() % 4) % 4;
    if required == 3 || (required != 0 && !complete) {
        return Err(VaultError);
    }
    filtered.extend(std::iter::repeat_n(b'=', required));
    let decoder = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    decoder.decode(&filtered).map_err(|_| VaultError)
}

pub fn open(key: Option<&str>, data: &[u8]) -> Result<Vec<u8>, VaultError> {
    let Some(token) = data.strip_prefix(MAGIC) else {
        return Ok(data.to_vec());
    };
    let decoded = python_token_bytes(token)?;
    let canonical = general_purpose::URL_SAFE.encode(decoded);
    decrypt_like_python(&cipher(key)?, &canonical)
}

/// Decrypts the way Python's `Fernet.decrypt(token)` does with no TTL.
///
/// Python then skips every time check. The crate's `decrypt` rejects a token
/// stamped more than 60 s ahead of the clock, so this passes the crate a
/// "current time" no earlier than the token's own stamp. The MAC, IV and
/// cipher checks stay the crate's own.
pub fn decrypt_like_python(cipher: &fernet::Fernet, token: &str) -> Result<Vec<u8>, VaultError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| VaultError)?
        .as_secs();
    let raw = general_purpose::URL_SAFE
        .decode(token)
        .map_err(|_| VaultError)?;
    let stamp = raw
        .get(1..9)
        .and_then(|b| <[u8; 8]>::try_from(b).ok())
        .map_or(0, u64::from_be_bytes);
    // The crate adds 60 s to this clock without an overflow check. Keep the
    // sum in range, so a stamp near u64::MAX cannot panic a debug build.
    let clock = now.max(stamp).min(u64::MAX - 60);
    cipher
        .decrypt_at_time(token, None, clock)
        .map_err(|_| VaultError)
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    /// The vectors keep no plaintext, so it is written here. Old sealed files
    /// must still open after Python is gone, noisy tokens included.
    #[test]
    fn the_fixed_vectors_open_to_their_plaintext() {
        // Read at run time: an embedded file must be an input of the native build.
        let vectors = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../xtask/tests/fixtures/depvec/fernet.json"
        );
        let file = std::fs::read_to_string(vectors).unwrap();
        let set: serde_json::Value = serde_json::from_str(&file).unwrap();
        let text = "caf\u{e9} \u{2603}";
        let rust_text = format!("{text} rust");
        let expected = [
            ("open-python-token", "hello from python"),
            ("open-python-token-unicode", text),
            ("open-python-token-empty", ""),
            ("open-rust-token", "sealed by rust"),
            ("open-rust-token-unicode", &rust_text),
            ("open-old-plaintext-record", "goal: promotion\nready: yes\n"),
            ("open-old-token-2020", "old record"),
            ("open-key-file-with-newline", "hello from python"),
            ("open-future-token", "future"),
            ("open-appended-after-padding", "padded"),
        ];
        let mut opened = 0;
        for vector in set["vectors"].as_array().unwrap() {
            if vector["op"] != "open" {
                continue;
            }
            let id = vector["id"].as_str().unwrap();
            let key = vector["input"]["cipher_file"].as_str().unwrap().trim();
            let data = vector["input"]["data"].as_str().unwrap().as_bytes();
            let got = super::open(Some(key), data);
            let Some((_, want)) = expected.iter().find(|(name, _)| *name == id) else {
                assert!(got.is_err(), "{id} must be refused");
                continue;
            };
            assert_eq!(got.unwrap(), want.as_bytes(), "{id}");
            opened += 1;
            if data.starts_with(super::MAGIC) {
                // A line end or other bytes added by an editor.
                for noise in ["\n", "\r\n", " \n"] {
                    let (head, tail) = data.split_at(data.len() / 2);
                    for noisy in [
                        [data, noise.as_bytes()].concat(),
                        [head, noise.as_bytes(), tail].concat(),
                    ] {
                        assert_eq!(
                            super::open(Some(key), &noisy).unwrap(),
                            want.as_bytes(),
                            "{id}"
                        );
                    }
                }
            }
        }
        assert_eq!(opened, expected.len());
    }

    #[test]
    fn plaintext_needs_no_key() {
        assert!(matches!(open(None, b"CBV1"), Ok(bytes) if bytes == b"CBV1"));
    }

    #[test]
    fn seal_and_open_use_the_expected_envelope() {
        let sealed = seal(KEY, b"synthetic").unwrap();
        assert!(sealed.starts_with(MAGIC));
        assert!(matches!(open(Some(KEY), &sealed), Ok(bytes) if bytes == b"synthetic"));
    }

    #[test]
    fn malformed_envelope_refuses_without_a_value() {
        assert!(open(Some(KEY), b"CBV1\n!").is_err());
    }

    #[test]
    fn a_stamp_near_the_u64_limit_opens_or_fails_without_overflow() {
        let cipher = fernet::Fernet::new(KEY).unwrap();
        let token = cipher.encrypt_at_time(b"synthetic", u64::MAX);
        assert!(matches!(decrypt_like_python(&cipher, &token), Ok(b) if b == b"synthetic"));
        let mut raw = general_purpose::URL_SAFE.decode(&token).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 1;
        let tampered = general_purpose::URL_SAFE.encode(raw);
        assert!(decrypt_like_python(&cipher, &tampered).is_err());
    }
}
