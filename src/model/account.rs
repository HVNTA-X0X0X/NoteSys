//! The local NoteSys account: a name, a username, a profile picture and the day it was created.
//!
//! Everything lives in `Documents\NoteSys\profile`. The username and the join date are fixed when
//! the account is created: the UI never edits them, and a short integrity tag over both lets the
//! app notice if the file was changed by hand. (The tag is tamper-evidence, not a security
//! boundary: the account is local and private to this computer.)

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const NAME_MAX: usize = 40;
pub const USERNAME_MIN: usize = 3;
pub const USERNAME_MAX: usize = 24;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub username: String,
    pub joined: DateTime<Utc>,
    /// Whether the interactive introduction has been completed (or skipped).
    #[serde(default)]
    pub intro_done: bool,
    /// Integrity tag over `username` and `joined`.
    #[serde(default)]
    pub tag: String,
    /// Handwritten signature strokes `[nx_10000, ny_10000, t_ms]` played back dynamically on Settings open.
    #[serde(default)]
    pub signature_strokes: Vec<Vec<[i32; 3]>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AccountError {
    NameEmpty,
    NameTooLong,
    UsernameLength,
    UsernameChars,
    Io(String),
}

impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NameEmpty => write!(f, "Enter your name."),
            Self::NameTooLong => write!(f, "That name is too long ({NAME_MAX} characters at most)."),
            Self::UsernameLength => write!(f, "A username needs {USERNAME_MIN} to {USERNAME_MAX} characters."),
            Self::UsernameChars => write!(f, "Use letters, numbers, dots, dashes and underscores only."),
            Self::Io(e) => write!(f, "Could not save the account: {e}"),
        }
    }
}

/// Lower-cased username if it is acceptable.
pub fn clean_username(raw: &str) -> Result<String, AccountError> {
    let u = raw.trim().trim_start_matches('@').to_lowercase();
    if u.chars().count() < USERNAME_MIN || u.chars().count() > USERNAME_MAX {
        return Err(AccountError::UsernameLength);
    }
    if !u.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
        return Err(AccountError::UsernameChars);
    }
    Ok(u)
}

pub fn clean_name(raw: &str) -> Result<String, AccountError> {
    let n = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if n.is_empty() {
        return Err(AccountError::NameEmpty);
    }
    if n.chars().count() > NAME_MAX {
        return Err(AccountError::NameTooLong);
    }
    Ok(n)
}

/// Keyed FNV-1a over the fields that must not change.
fn tag_for(username: &str, joined: &DateTime<Utc>) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ 0x4e6f_7465_5379_7331; // "NoteSys1"
    for b in format!("notesys-account-v1|{username}|{}", joined.timestamp()).bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub fn profile_dir() -> PathBuf {
    let d = super::archive::app_data_dir().join("profile");
    let _ = fs::create_dir_all(&d);
    d
}

fn account_path(dir: &Path) -> PathBuf {
    dir.join("account.json")
}

pub fn avatar_path(dir: &Path) -> PathBuf {
    dir.join("avatar.png")
}

impl Account {
    /// A new account. `now` is the join date.
    pub fn new(name: &str, username: &str, now: DateTime<Utc>) -> Result<Self, AccountError> {
        let name = clean_name(name)?;
        let username = clean_username(username)?;
        let tag = tag_for(&username, &now);
        Ok(Self { name, username, joined: now, intro_done: false, tag, signature_strokes: Vec::new() })
    }

    /// False when the username or join date was edited outside the app.
    pub fn is_intact(&self) -> bool {
        self.tag == tag_for(&self.username, &self.joined)
    }

    pub fn initial(&self) -> char {
        self.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().next().unwrap_or(c)).unwrap_or('N')
    }

    pub fn load_from(dir: &Path) -> Option<Self> {
        let text = fs::read_to_string(account_path(dir)).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_to(&self, dir: &Path) -> Result<(), AccountError> {
        fs::create_dir_all(dir).map_err(|e| AccountError::Io(e.to_string()))?;
        let json = serde_json::to_string_pretty(self).map_err(|e| AccountError::Io(e.to_string()))?;
        // Write beside the target, then rename: a crash never leaves half an account file.
        let tmp = dir.join("account.json.tmp");
        fs::write(&tmp, json).map_err(|e| AccountError::Io(e.to_string()))?;
        fs::rename(&tmp, account_path(dir)).map_err(|e| AccountError::Io(e.to_string()))
    }

    pub fn load() -> Option<Self> {
        Self::load_from(&profile_dir())
    }

    pub fn save(&self) -> Result<(), AccountError> {
        self.save_to(&profile_dir())
    }

    /// Change the display name. The username and join date stay as they are.
    pub fn rename(&mut self, name: &str) -> Result<(), AccountError> {
        self.name = clean_name(name)?;
        Ok(())
    }
}

/// Square, 256 px PNG of any picture (centre-cropped), or `None` if it is not an image.
pub fn avatar_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h).max(1);
    let cropped = img.crop_imm((w - side) / 2, (h - side) / 2, side, side).resize_exact(256, 256, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::new();
    cropped.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

pub fn save_avatar_to(dir: &Path, bytes: &[u8]) -> Result<(), AccountError> {
    let png = avatar_png(bytes).ok_or_else(|| AccountError::Io("that file is not a picture".into()))?;
    fs::create_dir_all(dir).map_err(|e| AccountError::Io(e.to_string()))?;
    fs::write(avatar_path(dir), png).map_err(|e| AccountError::Io(e.to_string()))
}

pub fn load_avatar_from(dir: &Path) -> Option<Vec<u8>> {
    fs::read(avatar_path(dir)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn when() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 22, 12, 0, 0).unwrap()
    }

    #[test]
    fn usernames_are_lowercased_and_checked() {
        assert_eq!(clean_username("  @Ada.Lovelace_1 ").unwrap(), "ada.lovelace_1");
        assert_eq!(clean_username("ab"), Err(AccountError::UsernameLength));
        assert_eq!(clean_username(&"x".repeat(25)), Err(AccountError::UsernameLength));
        assert_eq!(clean_username("has space"), Err(AccountError::UsernameChars));
        assert_eq!(clean_username("caf\u{e9}"), Err(AccountError::UsernameChars));
    }

    #[test]
    fn names_are_tidied_and_bounded() {
        assert_eq!(clean_name("  Ada   Lovelace ").unwrap(), "Ada Lovelace");
        assert_eq!(clean_name("   "), Err(AccountError::NameEmpty));
        assert_eq!(clean_name(&"n".repeat(41)), Err(AccountError::NameTooLong));
    }

    #[test]
    fn the_username_and_join_date_are_locked_by_a_tag() {
        let mut a = Account::new("Ada", "ada", when()).unwrap();
        assert!(a.is_intact());
        a.rename("Ada L").unwrap();
        assert!(a.is_intact(), "the display name may change");
        let mut forged = a.clone();
        forged.username = "grace".into();
        assert!(!forged.is_intact());
        let mut backdated = a.clone();
        backdated.joined = when() - chrono::Duration::days(400);
        assert!(!backdated.is_intact());
    }

    #[test]
    fn an_account_survives_a_round_trip_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Account::new("Ada", "ada", when()).unwrap();
        a.intro_done = true;
        a.save_to(dir.path()).unwrap();
        let back = Account::load_from(dir.path()).unwrap();
        assert_eq!(a, back);
        assert!(back.is_intact());
        assert!(Account::load_from(&dir.path().join("nowhere")).is_none());
    }

    #[test]
    fn profile_pictures_become_square_256_pngs() {
        let img = image::RgbaImage::from_pixel(600, 300, image::Rgba([200, 30, 30, 255]));
        let mut src = Vec::new();
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut src), image::ImageFormat::Png).unwrap();
        let png = avatar_png(&src).unwrap();
        let out = image::load_from_memory(&png).unwrap();
        assert_eq!((out.width(), out.height()), (256, 256));
        let dir = tempfile::tempdir().unwrap();
        save_avatar_to(dir.path(), &src).unwrap();
        assert!(load_avatar_from(dir.path()).is_some());
        assert!(avatar_png(b"nope").is_none());
        assert!(save_avatar_to(dir.path(), b"nope").is_err());
    }

    #[test]
    fn the_initial_is_the_first_letter_of_the_name() {
        assert_eq!(Account::new("  zoe", "zoe", when()).unwrap().initial(), 'Z');
        assert_eq!(Account::new("\u{1f600} Mia", "mia", when()).unwrap().initial(), 'M');
    }
}
