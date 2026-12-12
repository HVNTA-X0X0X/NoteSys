//! The master password and the privacy settings around it.
//!
//! Matches the flow in the reference app: one password protects every locked document, it can be
//! changed or deleted from Document Privacy settings, an optional hint appears only after three
//! failed attempts, locked documents re-lock after a timeout, and locked documents can be hidden
//! from search and blurred in the library.
//!
//! The password itself is never stored. `lock.json` holds a verifier (a known string sealed with a
//! key derived from the password, so it can only be opened with the right password), the hint, and
//! the privacy settings. Each locked notebook is still encrypted individually by `model::lock`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::lock::{self, KdfParams};

const VERIFIER_PLAINTEXT: &[u8] = b"NoteSys master password v1";

/// Failed attempts before the hint is shown.
pub const HINT_AFTER_FAILURES: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    pub auto_lock_minutes: u32,
    pub hide_locked_in_search: bool,
    pub blur_locked_in_library: bool,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self { auto_lock_minutes: 2, hide_locked_in_search: true, blur_locked_in_library: true }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    /// base64-free: raw sealed bytes as a number array would be large, so hex.
    verifier_hex: Option<String>,
    hint: Option<String>,
    privacy: PrivacySettings,
}

/// The master password state for this app.
#[derive(Debug, Clone)]
pub struct MasterLock {
    path: PathBuf,
    stored: Stored,
    /// Failed unlock attempts since the app started or since the last success.
    failures: u32,
    params: KdfParams,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

impl MasterLock {
    /// Load from `<app data>/lock.json` (a missing or damaged file means "no password set").
    pub fn load() -> Self {
        Self::load_from(super::archive::app_data_dir().join("lock.json"), KdfParams::STRONG)
    }

    pub(crate) fn load_from(path: PathBuf, params: KdfParams) -> Self {
        let stored = fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, stored, failures: 0, params }
    }

    fn save(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.stored).map_err(|e| e.to_string())?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn is_set(&self) -> bool {
        self.stored.verifier_hex.is_some()
    }

    pub fn privacy(&self) -> &PrivacySettings {
        &self.stored.privacy
    }

    pub fn set_privacy(&mut self, p: PrivacySettings) -> Result<(), String> {
        self.stored.privacy = p;
        self.save()
    }

    /// Create the master password. `repeat` must match; an empty hint means none.
    pub fn create(&mut self, password: &str, repeat: &str, hint: &str) -> Result<(), String> {
        if self.is_set() {
            return Err("A password already exists. Change it from Document Privacy.".into());
        }
        validate_new(password, repeat)?;
        self.store(password, hint)
    }

    fn store(&mut self, password: &str, hint: &str) -> Result<(), String> {
        let key = lock::new_key(password, self.params)?;
        let sealed = lock::seal(VERIFIER_PLAINTEXT, &key)?;
        let hint = hint.trim();
        self.stored.verifier_hex = Some(hex(&sealed));
        self.stored.hint = if hint.is_empty() { None } else { Some(hint.to_string()) };
        self.failures = 0;
        self.save()
    }

    /// Check a password. Failures are counted so the hint can appear; success resets the count.
    pub fn verify(&mut self, password: &str) -> bool {
        let ok = self
            .stored
            .verifier_hex
            .as_deref()
            .and_then(unhex)
            .is_some_and(|v| lock::open(&v, password).is_ok_and(|(plain, _)| plain == VERIFIER_PLAINTEXT));
        if ok {
            self.failures = 0;
        } else {
            self.failures = self.failures.saturating_add(1);
        }
        ok
    }

    /// The hint, only once enough wrong passwords have been entered.
    pub fn hint_if_due(&self) -> Option<&str> {
        if self.failures >= HINT_AFTER_FAILURES { self.stored.hint.as_deref() } else { None }
    }

    /// Remove the master password (it must have been verified; locked notebooks must already be
    /// unlocked by the caller, see [`delete_password_everywhere`]).
    pub fn delete(&mut self, password: &str) -> Result<(), String> {
        if !self.verify(password) {
            return Err(lock::ERR_BAD_PASSWORD.into());
        }
        self.stored.verifier_hex = None;
        self.stored.hint = None;
        self.failures = 0;
        self.save()
    }
}

fn validate_new(password: &str, repeat: &str) -> Result<(), String> {
    if password.is_empty() {
        return Err("Enter a password.".into());
    }
    if password != repeat {
        return Err("The two passwords do not match.".into());
    }
    Ok(())
}

/// Change the password and re-encrypt every locked notebook in `paths` under the new one.
/// Nothing changes if the old password is wrong. A notebook that fails to re-encrypt is reported.
pub fn change_password_everywhere(m: &mut MasterLock, paths: &[PathBuf], old: &str, new: &str, repeat: &str, hint: &str) -> Result<Vec<String>, String> {
    if !m.verify(old) {
        return Err(lock::ERR_BAD_PASSWORD.into());
    }
    validate_new(new, repeat)?;
    let mut failed = Vec::new();
    for p in paths.iter().filter(|p| lock::is_locked_file(p)) {
        if let Err(e) = super::archive::change_notes_password_with(p, old, new, m.params) {
            failed.push(format!("{}: {e}", p.display()));
        }
    }
    m.store(new, hint)?;
    Ok(failed)
}

/// Delete the master password and take the lock off every locked notebook in `paths`.
pub fn delete_password_everywhere(m: &mut MasterLock, paths: &[PathBuf], password: &str) -> Result<Vec<String>, String> {
    if !m.verify(password) {
        return Err(lock::ERR_BAD_PASSWORD.into());
    }
    let mut failed = Vec::new();
    for p in paths.iter().filter(|p| lock::is_locked_file(p)) {
        if let Err(e) = super::archive::remove_notes_lock(p, password) {
            failed.push(format!("{}: {e}", p.display()));
        }
    }
    // Only drop the password if every notebook could be opened, so nothing is stranded.
    if !failed.is_empty() {
        return Ok(failed);
    }
    m.delete(password)?;
    Ok(failed)
}

/// Tracks when each unlocked notebook was last used, to re-lock after the configured timeout.
#[derive(Debug, Default)]
pub struct AutoLock {
    last_used: std::collections::HashMap<PathBuf, Instant>,
}

impl AutoLock {
    /// Record activity in an unlocked notebook.
    pub fn touch(&mut self, path: &Path) {
        self.last_used.insert(path.to_path_buf(), Instant::now());
    }

    /// Notebooks idle for longer than `minutes` (0 = every tracked one). Their keys are
    /// forgotten here; the caller should close their tabs.
    pub fn expire(&mut self, minutes: u32) -> Vec<PathBuf> {
        self.expire_at(Instant::now(), minutes)
    }

    pub(crate) fn expire_at(&mut self, now: Instant, minutes: u32) -> Vec<PathBuf> {
        let limit = Duration::from_secs(minutes as u64 * 60);
        let due: Vec<PathBuf> = self.last_used.iter().filter(|(_, t)| minutes == 0 || now.duration_since(**t) >= limit).map(|(p, _)| p.clone()).collect();
        for p in &due {
            self.last_used.remove(p);
            lock::forget_key(p);
        }
        due
    }

    pub fn forget(&mut self, path: &Path) {
        self.last_used.remove(path);
    }

    pub fn is_empty(&self) -> bool {
        self.last_used.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::Notebook;

    fn fresh() -> (tempfile::TempDir, MasterLock) {
        let dir = tempfile::tempdir().unwrap();
        let m = MasterLock::load_from(dir.path().join("lock.json"), KdfParams::TEST);
        (dir, m)
    }

    #[test]
    fn no_password_until_one_is_created() {
        let (_d, m) = fresh();
        assert!(!m.is_set());
    }

    #[test]
    fn create_requires_matching_non_empty_passwords() {
        let (_d, mut m) = fresh();
        assert_eq!(m.create("", "", "").unwrap_err(), "Enter a password.");
        assert_eq!(m.create("abc", "abd", "").unwrap_err(), "The two passwords do not match.");
        assert!(!m.is_set());
        m.create("abc", "abc", "my dog").unwrap();
        assert!(m.is_set());
        assert!(m.create("x", "x", "").is_err(), "cannot create twice");
    }

    #[test]
    fn verify_accepts_only_the_right_password() {
        let (_d, mut m) = fresh();
        m.create("s3cret", "s3cret", "").unwrap();
        assert!(m.verify("s3cret"));
        assert!(!m.verify("S3cret"));
        assert!(!m.verify(""));
    }

    #[test]
    fn password_is_not_written_to_disk() {
        let (d, mut m) = fresh();
        m.create("hunter2-unique-token", "hunter2-unique-token", "a hint").unwrap();
        let raw = fs::read_to_string(d.path().join("lock.json")).unwrap();
        assert!(!raw.contains("hunter2-unique-token"));
        assert!(raw.contains("a hint"), "the hint is stored in the clear by design");
    }

    #[test]
    fn hint_appears_only_after_three_failures() {
        let (_d, mut m) = fresh();
        m.create("pw", "pw", "first pet").unwrap();
        assert_eq!(m.hint_if_due(), None);
        for _ in 0..2 {
            assert!(!m.verify("no"));
            assert_eq!(m.hint_if_due(), None, "not yet");
        }
        assert!(!m.verify("no"));
        assert_eq!(m.hint_if_due(), Some("first pet"));
        assert!(m.verify("pw"));
        assert_eq!(m.hint_if_due(), None, "success resets the count");
    }

    #[test]
    fn empty_hint_means_no_hint() {
        let (_d, mut m) = fresh();
        m.create("pw", "pw", "   ").unwrap();
        for _ in 0..5 {
            m.verify("x");
        }
        assert_eq!(m.hint_if_due(), None);
    }

    #[test]
    fn state_survives_a_restart() {
        let (d, mut m) = fresh();
        m.create("pw", "pw", "h").unwrap();
        m.set_privacy(PrivacySettings { auto_lock_minutes: 15, hide_locked_in_search: false, blur_locked_in_library: true }).unwrap();
        let mut again = MasterLock::load_from(d.path().join("lock.json"), KdfParams::TEST);
        assert!(again.is_set() && again.verify("pw"));
        assert_eq!(again.privacy().auto_lock_minutes, 15);
        assert!(!again.privacy().hide_locked_in_search);
    }

    #[test]
    fn defaults_match_the_reference_app() {
        let p = PrivacySettings::default();
        assert_eq!(p.auto_lock_minutes, 2);
        assert!(p.hide_locked_in_search && p.blur_locked_in_library);
    }

    #[test]
    fn damaged_file_means_no_password_not_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("lock.json"), b"{ not json").unwrap();
        assert!(!MasterLock::load_from(dir.path().join("lock.json"), KdfParams::TEST).is_set());
    }

    fn locked_notebook(dir: &Path, name: &str, pw: &str) -> PathBuf {
        let path = dir.join(name);
        let mut nb = Notebook::quick_scratchpad(None);
        nb.title = name.into();
        crate::model::archive::save_notes_archive(&path, &nb, &Default::default()).unwrap();
        crate::model::archive::lock_notes_archive_with(&path, pw, KdfParams::TEST).unwrap();
        lock::forget_key(&path);
        path
    }

    #[test]
    fn changing_the_password_re_encrypts_every_locked_notebook() {
        let (d, mut m) = fresh();
        m.create("old", "old", "").unwrap();
        let a = locked_notebook(d.path(), "a.notes", "old");
        let b = locked_notebook(d.path(), "b.notes", "old");
        assert!(change_password_everywhere(&mut m, &[a.clone(), b.clone()], "wrong", "new", "new", "").is_err());
        let failed = change_password_everywhere(&mut m, &[a.clone(), b.clone()], "old", "new", "new", "").unwrap();
        assert!(failed.is_empty());
        for p in [&a, &b] {
            lock::forget_key(p);
            assert!(crate::model::archive::unlock_notes_archive(p, "old").is_err());
            assert!(crate::model::archive::unlock_notes_archive(p, "new").is_ok());
            lock::forget_key(p);
        }
        assert!(m.verify("new") && !m.verify("old"));
    }

    #[test]
    fn deleting_the_password_unlocks_every_notebook() {
        let (d, mut m) = fresh();
        m.create("pw", "pw", "").unwrap();
        let a = locked_notebook(d.path(), "a.notes", "pw");
        assert!(delete_password_everywhere(&mut m, std::slice::from_ref(&a), "nope").is_err());
        assert!(lock::is_locked_file(&a), "a wrong password must change nothing");
        let failed = delete_password_everywhere(&mut m, std::slice::from_ref(&a), "pw").unwrap();
        assert!(failed.is_empty());
        assert!(!lock::is_locked_file(&a));
        assert!(!m.is_set());
        assert!(crate::model::archive::load_notes_archive(&a).is_ok());
    }

    #[test]
    fn password_is_kept_if_a_notebook_cannot_be_unlocked() {
        let (d, mut m) = fresh();
        m.create("pw", "pw", "").unwrap();
        // locked with a different password: cannot be opened with the master one
        let odd = locked_notebook(d.path(), "odd.notes", "other");
        let failed = delete_password_everywhere(&mut m, std::slice::from_ref(&odd), "pw").unwrap();
        assert_eq!(failed.len(), 1);
        assert!(m.is_set(), "do not strand a locked notebook by deleting its password");
        assert!(lock::is_locked_file(&odd));
    }

    #[test]
    fn auto_lock_expires_idle_notebooks_and_forgets_their_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = locked_notebook(dir.path(), "x.notes", "pw");
        crate::model::archive::unlock_notes_archive(&path, "pw").unwrap();
        assert!(lock::key_for(&path).is_some());
        let mut al = AutoLock::default();
        al.touch(&path);
        assert!(al.expire_at(Instant::now(), 2).is_empty(), "just used: stays unlocked");
        let later = Instant::now() + Duration::from_secs(3 * 60);
        assert_eq!(al.expire_at(later, 2), vec![path.clone()]);
        assert!(lock::key_for(&path).is_none(), "the key must be wiped from memory");
        assert!(al.expire_at(later, 2).is_empty(), "already expired");
    }

    #[test]
    fn zero_minutes_locks_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let path = locked_notebook(dir.path(), "z.notes", "pw");
        crate::model::archive::unlock_notes_archive(&path, "pw").unwrap();
        let mut al = AutoLock::default();
        al.touch(&path);
        assert_eq!(al.expire_at(Instant::now(), 0).len(), 1);
        assert!(lock::key_for(&path).is_none());
    }
}
