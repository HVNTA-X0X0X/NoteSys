//! Per-notebook password locking.
//!
//! A locked `.notes` file is the normal ZIP archive wrapped in an authenticated envelope:
//!
//! ```text
//! "NSLOCK01"                      8 bytes  magic
//! kdf_memory_kib  u32 LE          Argon2id memory cost
//! kdf_iterations  u32 LE          Argon2id time cost
//! kdf_lanes       u32 LE          Argon2id parallelism
//! salt                 16 bytes   random, per lock
//! nonce                12 bytes   random, fresh on every save
//! ciphertext + tag                ChaCha20-Poly1305 over the whole ZIP
//! ```
//!
//! * The key is derived from the password with Argon2id; the magic, KDF parameters and salt are
//!   bound into the AEAD as associated data, so none of them can be altered without detection.
//! * There is no stored password hash or verifier to attack offline beyond the AEAD tag itself:
//!   a wrong password simply fails authentication.
//! * Pages, ink, assets, thumbnails and the manifest are all inside the ciphertext. Nothing about
//!   a locked notebook's content is readable from the file.
//! * Once a notebook is unlocked in this session its derived key is held in memory only (and
//!   zeroed on drop) so saves re-encrypt transparently. Closing the app, or calling
//!   [`forget_key`], locks it again.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use zeroize::Zeroize;

pub const MAGIC: &[u8; 8] = b"NSLOCK01";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const HEADER_LEN: usize = 8 + 12 + SALT_LEN + NONCE_LEN;
const AAD_LEN: usize = 8 + 12 + SALT_LEN;

/// Error text for a file that is locked and has no key loaded.
pub const ERR_LOCKED: &str = "This notebook is locked.";
/// Error text for a wrong password (or a tampered file; the two are indistinguishable by design).
pub const ERR_BAD_PASSWORD: &str = "Wrong password.";

/// Argon2id cost settings. Stored in each file, so they can be raised later without breaking old
/// notebooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub iterations: u32,
    pub lanes: u32,
}

impl KdfParams {
    /// 64 MiB, 3 passes: about a quarter of a second on a laptop, painful to brute force.
    pub const STRONG: KdfParams = KdfParams { memory_kib: 64 * 1024, iterations: 3, lanes: 1 };
    /// Tiny cost for unit tests only.
    #[cfg(test)]
    pub const TEST: KdfParams = KdfParams { memory_kib: 8, iterations: 1, lanes: 1 };
}

/// A derived key plus the parameters needed to re-seal with it.
pub struct UnlockedKey {
    key: [u8; 32],
    salt: [u8; SALT_LEN],
    params: KdfParams,
}

impl Drop for UnlockedKey {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

impl Clone for UnlockedKey {
    fn clone(&self) -> Self {
        UnlockedKey { key: self.key, salt: self.salt, params: self.params }
    }
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| format!("No secure random source: {e}"))?;
    Ok(b)
}

fn derive(password: &str, salt: &[u8; SALT_LEN], p: KdfParams) -> Result<[u8; 32], String> {
    let params = Params::new(p.memory_kib, p.iterations, p.lanes, Some(32)).map_err(|e| e.to_string())?;
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Make a brand-new key for `password` (fresh random salt).
pub fn new_key(password: &str, params: KdfParams) -> Result<UnlockedKey, String> {
    if password.is_empty() {
        return Err("A password cannot be empty.".into());
    }
    let salt = random::<SALT_LEN>()?;
    let key = derive(password, &salt, params)?;
    Ok(UnlockedKey { key, salt, params })
}

fn aad(params: KdfParams, salt: &[u8; SALT_LEN]) -> [u8; AAD_LEN] {
    let mut a = [0u8; AAD_LEN];
    a[..8].copy_from_slice(MAGIC);
    a[8..12].copy_from_slice(&params.memory_kib.to_le_bytes());
    a[12..16].copy_from_slice(&params.iterations.to_le_bytes());
    a[16..20].copy_from_slice(&params.lanes.to_le_bytes());
    a[20..].copy_from_slice(salt);
    a
}

/// Encrypt `plain` (a whole `.notes` ZIP) under `key`. Every call uses a fresh nonce.
pub fn seal(plain: &[u8], key: &UnlockedKey) -> Result<Vec<u8>, String> {
    let nonce = random::<NONCE_LEN>()?;
    let a = aad(key.params, &key.salt);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&key.key));
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: plain, aad: &a })
        .map_err(|_| "Encryption failed.".to_string())?;
    let mut out = Vec::with_capacity(HEADER_LEN + ct.len());
    out.extend_from_slice(&a);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

struct Header {
    params: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
}

fn parse_header(bytes: &[u8]) -> Result<Header, String> {
    if bytes.len() < HEADER_LEN + 16 || &bytes[..8] != MAGIC {
        return Err("Not a locked notebook.".into());
    }
    let u = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let params = KdfParams { memory_kib: u(8), iterations: u(12), lanes: u(16) };
    // Refuse absurd settings from a hostile file before spending memory on them.
    if params.memory_kib > 1024 * 1024 || params.iterations == 0 || params.iterations > 64 || params.lanes == 0 || params.lanes > 16 {
        return Err("Unsupported lock settings.".into());
    }
    let salt: [u8; SALT_LEN] = bytes[20..20 + SALT_LEN].try_into().unwrap();
    let nonce: [u8; NONCE_LEN] = bytes[20 + SALT_LEN..HEADER_LEN].try_into().unwrap();
    Ok(Header { params, salt, nonce })
}

fn open_with(bytes: &[u8], h: &Header, key: &[u8; 32]) -> Result<Vec<u8>, String> {
    let a = aad(h.params, &h.salt);
    ChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(Nonce::from_slice(&h.nonce), Payload { msg: &bytes[HEADER_LEN..], aad: &a })
        .map_err(|_| ERR_BAD_PASSWORD.to_string())
}

/// Decrypt a locked file's bytes with `password`. Returns the ZIP bytes and the derived key.
pub fn open(bytes: &[u8], password: &str) -> Result<(Vec<u8>, UnlockedKey), String> {
    let h = parse_header(bytes)?;
    let mut key = derive(password, &h.salt, h.params)?;
    let plain = open_with(bytes, &h, &key);
    match plain {
        Ok(p) => Ok((p, UnlockedKey { key, salt: h.salt, params: h.params })),
        Err(e) => {
            key.zeroize();
            Err(e)
        }
    }
}

/// Decrypt with an already-derived key (no password work). Used for reloads in a session.
pub fn open_with_key(bytes: &[u8], key: &UnlockedKey) -> Result<Vec<u8>, String> {
    let h = parse_header(bytes)?;
    if h.salt != key.salt || h.params != key.params {
        return Err(ERR_BAD_PASSWORD.into());
    }
    open_with(bytes, &h, &key.key)
}

/// Does this byte buffer start with the lock magic?
pub fn is_locked_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[..8] == MAGIC
}

/// Does the file at `path` hold a locked notebook? Reads only the first 8 bytes.
pub fn is_locked_file(path: &Path) -> bool {
    let mut magic = [0u8; 8];
    fs::File::open(path).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && &magic == MAGIC
}

// ---- in-memory key registry (this session only) ------------------------------------------

fn registry() -> &'static Mutex<HashMap<PathBuf, UnlockedKey>> {
    static R: OnceLock<Mutex<HashMap<PathBuf, UnlockedKey>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(HashMap::new()))
}

fn norm(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Remember the key for `path` so saves keep the notebook encrypted.
pub fn remember_key(path: &Path, key: UnlockedKey) {
    registry().lock().unwrap_or_else(|e| e.into_inner()).insert(norm(path), key);
}

/// The session key for `path`, if the notebook has been unlocked (or newly locked) this session.
pub fn key_for(path: &Path) -> Option<UnlockedKey> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).get(&norm(path)).cloned()
}

/// Is the notebook at `path` protected, either on disk or because a lock is about to be applied?
pub fn is_protected(path: &Path) -> bool {
    is_locked_file(path) || key_for(path).is_some()
}

/// Drop the in-memory key: the notebook is locked again until the password is re-entered.
pub fn forget_key(path: &Path) {
    registry().lock().unwrap_or_else(|e| e.into_inner()).remove(&norm(path));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_right_password() {
        let k = new_key("correct horse", KdfParams::TEST).unwrap();
        let sealed = seal(b"PK\x03\x04 pretend zip", &k).unwrap();
        assert!(is_locked_bytes(&sealed));
        let (plain, _) = open(&sealed, "correct horse").unwrap();
        assert_eq!(plain, b"PK\x03\x04 pretend zip");
    }

    #[test]
    fn wrong_password_is_rejected() {
        let k = new_key("right", KdfParams::TEST).unwrap();
        let sealed = seal(b"secret", &k).unwrap();
        assert_eq!(open(&sealed, "wrong").err().unwrap(), ERR_BAD_PASSWORD);
        assert_eq!(open(&sealed, "Right").err().unwrap(), ERR_BAD_PASSWORD, "case matters");
        assert_eq!(open(&sealed, "right ").err().unwrap(), ERR_BAD_PASSWORD, "whitespace matters");
    }

    #[test]
    fn ciphertext_hides_the_plaintext() {
        let k = new_key("pw", KdfParams::TEST).unwrap();
        let plain = b"the quick brown fox jumps over the lazy dog".repeat(8);
        let sealed = seal(&plain, &k).unwrap();
        assert!(!sealed.windows(15).any(|w| w == &plain[..15]));
    }

    #[test]
    fn every_seal_uses_a_fresh_nonce() {
        let k = new_key("pw", KdfParams::TEST).unwrap();
        let a = seal(b"same", &k).unwrap();
        let b = seal(b"same", &k).unwrap();
        assert_ne!(a, b);
        assert_eq!(open_with_key(&a, &k).unwrap(), open_with_key(&b, &k).unwrap());
    }

    #[test]
    fn any_tampering_is_detected() {
        let k = new_key("pw", KdfParams::TEST).unwrap();
        let sealed = seal(b"important notes", &k).unwrap();
        for i in [0usize, 9, 13, 21, HEADER_LEN, sealed.len() - 1] {
            let mut bad = sealed.clone();
            bad[i] ^= 0x01;
            assert!(open(&bad, "pw").is_err(), "flip at byte {i} was not caught");
        }
        let truncated = &sealed[..sealed.len() - 3];
        assert!(open(truncated, "pw").is_err());
    }

    #[test]
    fn kdf_parameters_are_authenticated() {
        let k = new_key("pw", KdfParams::TEST).unwrap();
        let mut sealed = seal(b"x", &k).unwrap();
        sealed[12] = 2; // raise iterations from 1 to 2: a downgrade/upgrade attempt
        assert!(open(&sealed, "pw").is_err());
    }

    #[test]
    fn hostile_cost_settings_are_refused_before_hashing() {
        let k = new_key("pw", KdfParams::TEST).unwrap();
        let mut sealed = seal(b"x", &k).unwrap();
        sealed[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(open(&sealed, "pw").err().unwrap(), "Unsupported lock settings.");
    }

    #[test]
    fn empty_password_is_not_allowed() {
        assert!(new_key("", KdfParams::TEST).is_err());
    }

    #[test]
    fn unicode_passwords_work() {
        let k = new_key("pässwörd-日本語-🔒", KdfParams::TEST).unwrap();
        let sealed = seal(b"data", &k).unwrap();
        assert!(open(&sealed, "pässwörd-日本語-🔒").is_ok());
    }

    #[test]
    fn non_locked_files_are_not_mistaken_for_locked() {
        assert!(!is_locked_bytes(b"PK\x03\x04"));
        assert!(!is_locked_bytes(b"NSLOC"));
    }
}
