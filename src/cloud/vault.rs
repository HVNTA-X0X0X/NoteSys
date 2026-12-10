//! The credential vault: OAuth tokens, client IDs and WebDAV passwords, encrypted at rest.
//!
//! * Windows: the whole vault is sealed with DPAPI (`CryptProtectData`), so only this Windows user
//!   on this computer can open it. No password prompt, nothing in plain text on disk.
//! * Elsewhere (development builds, tests): ChaCha20-Poly1305 with a random key kept next to it in a
//!   file readable only by the owner. That protects against the vault file being copied alone, not
//!   against someone who can read the whole profile.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(test)]
use chacha20poly1305::aead::{Aead, KeyInit};
#[cfg(test)]
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

use super::{CloudError, Result};

const MAGIC: &[u8; 4] = b"NSV1";

/// Seals and opens bytes.
pub trait Protector: Send + Sync {
    fn id(&self) -> u8;
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>>;
    fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>>;
}

/// ChaCha20-Poly1305 with a key file.
#[cfg(test)]
pub struct KeyFileProtector {
    key_path: PathBuf,
}

#[cfg(test)]
impl KeyFileProtector {
    pub fn new(dir: &Path) -> Self {
        Self { key_path: dir.join("vault.key") }
    }

    fn key(&self) -> Result<[u8; 32]> {
        if let Ok(b) = fs::read(&self.key_path)
            && b.len() == 32
        {
            let mut k = [0u8; 32];
            k.copy_from_slice(&b);
            return Ok(k);
        }
        let k: [u8; 32] = super::random_bytes();
        if let Some(p) = self.key_path.parent() {
            let _ = fs::create_dir_all(p);
        }
        fs::write(&self.key_path, k).map_err(|e| CloudError::Data(format!("cannot create the vault key: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.key_path, fs::Permissions::from_mode(0o600));
        }
        Ok(k)
    }
}

#[cfg(test)]
impl Protector for KeyFileProtector {
    fn id(&self) -> u8 {
        1
    }
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let k = self.key()?;
        let nonce: [u8; 12] = super::random_bytes();
        let ct = ChaCha20Poly1305::new(Key::from_slice(&k)).encrypt(Nonce::from_slice(&nonce), plain).map_err(|_| CloudError::Data("encryption failed".into()))?;
        let mut out = nonce.to_vec();
        out.extend(ct);
        Ok(out)
    }
    fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() < 12 + 16 {
            return Err(CloudError::Data("the vault is damaged".into()));
        }
        let k = self.key()?;
        ChaCha20Poly1305::new(Key::from_slice(&k)).decrypt(Nonce::from_slice(&sealed[..12]), &sealed[12..]).map_err(|_| CloudError::Auth("the vault cannot be opened (wrong key or damaged)".into()))
    }
}

/// Windows Data Protection API, scoped to the current user.
#[cfg(windows)]
pub struct Dpapi;

#[cfg(windows)]
impl Dpapi {
    const ENTROPY: &'static [u8] = b"NoteSys cloud vault v1";
}

#[cfg(windows)]
impl Protector for Dpapi {
    fn id(&self) -> u8 {
        2
    }
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData};
        let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: Self::ENTROPY.len() as u32, pbData: Self::ENTROPY.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: the blobs point at live buffers; on success `out` is a LocalAlloc'd buffer that is copied and freed below.
        let ok = unsafe { CryptProtectData(&input, std::ptr::null(), &entropy, std::ptr::null(), std::ptr::null(), 0, &mut out) };
        if ok == 0 || out.pbData.is_null() {
            return Err(CloudError::Data("Windows could not encrypt the vault".into()));
        }
        // SAFETY: `out` describes `cbData` valid bytes allocated by DPAPI.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: the buffer was allocated by DPAPI with LocalAlloc.
        unsafe { LocalFree(out.pbData as *mut _) };
        Ok(v)
    }
    fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};
        let input = CRYPT_INTEGER_BLOB { cbData: sealed.len() as u32, pbData: sealed.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: Self::ENTROPY.len() as u32, pbData: Self::ENTROPY.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: as in `protect`.
        let ok = unsafe { CryptUnprotectData(&input, std::ptr::null_mut(), &entropy, std::ptr::null(), std::ptr::null(), 0, &mut out) };
        if ok == 0 || out.pbData.is_null() {
            return Err(CloudError::Auth("the vault cannot be opened by this Windows user".into()));
        }
        // SAFETY: `out` describes `cbData` valid bytes allocated by DPAPI.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: allocated by DPAPI with LocalAlloc.
        unsafe { LocalFree(out.pbData as *mut _) };
        Ok(v)
    }
}

/// The protector for this platform.
pub fn default_protector(dir: &Path) -> Box<dyn Protector> {
    #[cfg(windows)]
    {
        let _ = dir;
        Box::new(Dpapi)
    }
    #[cfg(all(not(windows), test))]
    {
        Box::new(KeyFileProtector::new(dir))
    }
    #[cfg(all(not(windows), not(test)))]
    {
        struct UnsupportedProtector;
        impl Protector for UnsupportedProtector {
            fn id(&self) -> u8 { 0 }
            fn protect(&self, _plain: &[u8]) -> Result<Vec<u8>> {
                Err(CloudError::Unsupported("The cloud vault requires Windows DPAPI".into()))
            }
            fn unprotect(&self, _sealed: &[u8]) -> Result<Vec<u8>> {
                Err(CloudError::Unsupported("The cloud vault requires Windows DPAPI".into()))
            }
        }
        let _ = dir;
        Box::new(UnsupportedProtector)
    }
}

/// Named secrets, kept encrypted in one file.
pub struct Vault {
    path: PathBuf,
    protector: Box<dyn Protector>,
    items: BTreeMap<String, String>,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Vault(path={}, entries={})", self.path.display(), self.items.len())
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        for v in self.items.values_mut() {
            v.zeroize();
        }
    }
}

impl Vault {
    /// Open (or start) the vault in `dir`.
    pub fn open(dir: &Path) -> Result<Vault> {
        Vault::open_with(dir, default_protector(dir))
    }

    pub fn open_with(dir: &Path, protector: Box<dyn Protector>) -> Result<Vault> {
        let path = dir.join("vault.bin");
        let items = match fs::read(&path) {
            Ok(b) if b.len() > 5 && &b[..4] == MAGIC => {
                if b[4] != protector.id() {
                    return Err(CloudError::Auth("the vault was made on another system".into()));
                }
                let mut plain = protector.unprotect(&b[5..])?;
                let parsed = serde_json::from_slice(&plain).map_err(|e| CloudError::Data(format!("the vault is damaged: {e}")));
                zeroize::Zeroize::zeroize(&mut plain);
                parsed?
            }
            Ok(_) => return Err(CloudError::Data("the vault file is not recognised".into())),
            Err(_) => BTreeMap::new(),
        };
        Ok(Vault { path, protector, items })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.items.get(name).map(String::as_str)
    }

    pub fn set(&mut self, name: &str, value: &str) -> Result<()> {
        self.items.insert(name.to_string(), value.to_string());
        self.save()
    }

    pub fn remove(&mut self, name: &str) -> Result<()> {
        if self.items.remove(name).is_some() {
            self.save()?;
        }
        Ok(())
    }

    pub fn clear_all(&mut self) -> Result<()> {
        use zeroize::Zeroize;
        for v in self.items.values_mut() {
            v.zeroize();
        }
        self.items.clear();
        self.save()
    }

    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        self.items.keys().cloned().collect()
    }

    fn save(&self) -> Result<()> {
        let mut plain = serde_json::to_vec(&self.items).map_err(|e| CloudError::Data(e.to_string()))?;
        let sealed = self.protector.protect(&plain);
        zeroize::Zeroize::zeroize(&mut plain);
        let sealed = sealed?;
        let mut out = MAGIC.to_vec();
        out.push(self.protector.id());
        out.extend(sealed);
        let tmp = self.path.with_extension("tmp");
        if let Some(p) = self.path.parent() {
            let _ = fs::create_dir_all(p);
        }
        fs::write(&tmp, out).and_then(|_| fs::rename(&tmp, &self.path)).map_err(|e| CloudError::Data(format!("cannot save the vault: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_survive_a_reopen_and_are_not_in_plain_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = Vault::open(dir.path()).unwrap();
        v.set("google/refresh", "1//super-secret-refresh-token").unwrap();
        v.set("webdav/pass", "hunter2").unwrap();
        let raw = fs::read(dir.path().join("vault.bin")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("super-secret"), "token stored in plain text");
        assert!(!String::from_utf8_lossy(&raw).contains("hunter2"));
        let v2 = Vault::open(dir.path()).unwrap();
        assert_eq!(v2.get("google/refresh"), Some("1//super-secret-refresh-token"));
        assert_eq!(v2.get("webdav/pass"), Some("hunter2"));
        assert_eq!(v2.names(), vec!["google/refresh", "webdav/pass"]);
    }

    #[test]
    fn removing_forgets_and_tampering_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = Vault::open(dir.path()).unwrap();
        v.set("a", "1").unwrap();
        v.remove("a").unwrap();
        assert!(Vault::open(dir.path()).unwrap().get("a").is_none());
        v.set("b", "2").unwrap();
        let p = dir.path().join("vault.bin");
        let mut raw = fs::read(&p).unwrap();
        let n = raw.len();
        raw[n - 3] ^= 0x55;
        fs::write(&p, raw).unwrap();
        assert!(Vault::open(dir.path()).is_err(), "a changed vault must not open");
    }

    #[test]
    fn a_copy_of_the_vault_alone_cannot_be_opened() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        Vault::open_with(a.path(), Box::new(KeyFileProtector::new(a.path())))
            .unwrap()
            .set("k", "v")
            .unwrap();
        fs::copy(a.path().join("vault.bin"), b.path().join("vault.bin")).unwrap();
        assert!(
            Vault::open_with(b.path(), Box::new(KeyFileProtector::new(b.path()))).is_err(),
            "without the key file the copy must stay sealed"
        );
        #[cfg(windows)]
        assert!(
            Vault::open_with(b.path(), Box::new(Dpapi)).is_err(),
            "protector mismatch must be rejected"
        );
    }
}
