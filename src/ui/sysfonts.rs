//! Fonts installed on the computer: found once in the background, loaded into egui on demand.
//!
//! The app font and any text box can use any of them. Only the family name and the file are kept
//! here; the font data is read when a family is first used.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SysFont {
    pub family: String,
    pub path: PathBuf,
}

fn store() -> &'static RwLock<Vec<SysFont>> {
    static S: OnceLock<RwLock<Vec<SysFont>>> = OnceLock::new();
    S.get_or_init(|| RwLock::new(Vec::new()))
}

/// Directories that hold fonts on this platform.
pub fn font_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot")) {
            v.push(PathBuf::from(root).join("Fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(local).join("Microsoft").join("Windows").join("Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        v.push("/System/Library/Fonts".into());
        v.push("/Library/Fonts".into());
        if let Some(h) = dirs::home_dir() {
            v.push(h.join("Library/Fonts"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        v.push("/usr/share/fonts".into());
        v.push("/usr/local/share/fonts".into());
        if let Some(h) = dirs::home_dir() {
            v.push(h.join(".fonts"));
            v.push(h.join(".local/share/fonts"));
        }
    }
    v
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 4 {
                walk(&p, depth + 1, out);
            }
        } else if matches!(p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()).as_deref(), Some("ttf" | "otf")) {
            out.push(p);
        }
    }
}

/// (family, is_regular_style) from a font file's name table.
pub fn describe(bytes: &[u8]) -> Option<(String, bool)> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let name = |id: u16| face.names().into_iter().filter(|n| n.name_id == id).find_map(|n| n.to_string());
    let family = name(16).or_else(|| name(1))?;
    let style = name(17).or_else(|| name(2)).unwrap_or_default().to_ascii_lowercase();
    let regular = matches!(style.as_str(), "" | "regular" | "normal" | "book" | "roman" | "medium");
    (!family.trim().is_empty()).then(|| (family.trim().to_string(), regular))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct FontCache {
    sig: u64,
    fonts: Vec<SysFont>,
}

fn dir_signature(files: &[PathBuf]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ (files.len() as u64);
    for p in files {
        if let Ok(m) = std::fs::metadata(p) {
            let len = m.len();
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            h = h.wrapping_mul(0x100000001b3) ^ len ^ secs.rotate_left(19);
        }
    }
    h
}

fn be_u16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn decode_name_string(platform: u16, raw: &[u8]) -> Option<String> {
    if platform == 3 || platform == 0 {
        if raw.len() < 2 || !raw.len().is_multiple_of(2) {
            return None;
        }
        let u16s: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16(&u16s).ok()
    } else if platform == 1 {
        Some(raw.iter().map(|&b| b as char).collect())
    } else {
        None
    }
}

fn parse_sfnt_name_table(data: &[u8]) -> Option<(String, bool)> {
    if data.len() < 6 {
        return None;
    }
    let count = be_u16(&data[2..4]) as usize;
    let string_offset = be_u16(&data[4..6]) as usize;
    let records_end = 6usize.checked_add(count.checked_mul(12)?)?;
    if records_end > data.len() || string_offset > data.len() {
        return None;
    }
    let pick_best = |target_id: u16| -> Option<String> {
        let mut best_rank = u8::MAX;
        let mut best = None;
        for idx in 0..count {
            let rec = &data[6 + idx * 12..18 + idx * 12];
            let platform = be_u16(&rec[0..2]);
            let lang = be_u16(&rec[4..6]);
            let name_id = be_u16(&rec[6..8]);
            if name_id != target_id {
                continue;
            }
            let len = be_u16(&rec[8..10]) as usize;
            let off = string_offset.checked_add(be_u16(&rec[10..12]) as usize)?;
            let end = off.checked_add(len)?;
            if end > data.len() {
                continue;
            }
            let rank = match (platform, lang) {
                (3, 0x0409) => 0,
                (3, _) => 1,
                (0, _) => 2,
                (1, 0) => 3,
                (1, _) => 4,
                _ => continue,
            };
            if rank < best_rank
                && let Some(s) = decode_name_string(platform, &data[off..end])
                && !s.trim().is_empty()
            {
                best_rank = rank;
                best = Some(s);
                if rank == 0 {
                    break;
                }
            }
        }
        best
    };
    let family = pick_best(16).or_else(|| pick_best(1))?;
    let style = pick_best(17).or_else(|| pick_best(2)).unwrap_or_default().to_ascii_lowercase();
    let regular = matches!(style.as_str(), "" | "regular" | "normal" | "book" | "roman" | "medium");
    (!family.trim().is_empty()).then(|| (family.trim().to_string(), regular))
}

/// Read only the OpenType table directory + `name` table from disk instead of reading full font files.
fn describe_file(path: &Path) -> Option<(String, bool)> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr).ok()?;
    let tag = &hdr[0..4];
    let is_sfnt = tag == [0, 1, 0, 0] || tag == b"OTTO" || tag == b"true";
    if is_sfnt {
        let num_tables = be_u16(&hdr[4..6]) as usize;
        if num_tables > 0 && num_tables <= 256 {
            let mut dir = vec![0u8; num_tables * 16];
            if f.read_exact(&mut dir).is_ok() {
                for rec in dir.as_chunks::<16>().0 {
                    if &rec[0..4] == b"name" {
                        let off = be_u32(&rec[8..12]) as u64;
                        let len = (be_u32(&rec[12..16]) as usize).min(512 * 1024);
                        if len >= 6 && f.seek(SeekFrom::Start(off)).is_ok() {
                            let mut buf = vec![0u8; len];
                            if f.read_exact(&mut buf).is_ok()
                                && let Some(res) = parse_sfnt_name_table(&buf)
                            {
                                return Some(res);
                            }
                        }
                        break;
                    }
                }
            }
        }
    }
    let meta_len = f.metadata().map(|m| m.len()).unwrap_or(u64::MAX);
    if meta_len > 40_000_000 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    describe(&bytes)
}

fn scan() {
    let mut files = Vec::new();
    for d in font_dirs() {
        walk(&d, 0, &mut files);
    }
    files.sort();
    let sig = dir_signature(&files);
    let cache_path = crate::model::archive::app_data_dir().join("sysfonts_v1.json");
    if let Ok(bytes) = std::fs::read(&cache_path)
        && let Ok(cached) = serde_json::from_slice::<FontCache>(&bytes)
        && cached.sig == sig
    {
        if let Ok(mut w) = store().write() {
            *w = cached.fonts;
        }
        return;
    }
    let mut found: std::collections::BTreeMap<String, (PathBuf, bool)> = std::collections::BTreeMap::new();
    for f in files {
        let Some((family, regular)) = describe_file(&f) else { continue };
        match found.get(&family) {
            Some((_, true)) => {}
            _ if regular => {
                found.insert(family, (f, true));
            }
            None => {
                found.insert(family, (f, false));
            }
            _ => {}
        }
    }
    let list: Vec<SysFont> = found.into_iter().map(|(family, (path, _))| SysFont { family, path }).collect();
    if let Ok(json) = serde_json::to_vec(&FontCache { sig, fonts: list.clone() }) {
        let _ = std::fs::create_dir_all(cache_path.parent().unwrap_or_else(|| Path::new(".")));
        let _ = std::fs::write(&cache_path, json);
    }
    if let Ok(mut w) = store().write() {
        *w = list;
    }
}

/// Start finding fonts on a background thread (once).
pub fn start_scan() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_ok() {
        let _ = std::thread::Builder::new().name("font-scan".into()).spawn(scan);
    }
}

/// The fonts found so far (empty until the scan finishes), sorted by family.
pub fn list() -> Vec<SysFont> {
    store().read().map(|l| l.clone()).unwrap_or_default()
}

pub fn path_of(family: &str) -> Option<PathBuf> {
    store().read().ok()?.iter().find(|f| f.family == family).map(|f| f.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_font_describes_itself() {
        let bytes = include_bytes!("../../assets/fonts/NoteSysSans-Regular.ttf");
        let (family, regular) = describe(bytes).expect("name table");
        assert!(family.contains("NoteSys"), "{family}");
        assert!(regular);
        let semi = include_bytes!("../../assets/fonts/NoteSysSans-SemiBold.ttf");
        assert!(describe(semi).is_some());
    }

    #[test]
    fn garbage_is_not_a_font() {
        assert!(describe(b"not a font at all").is_none());
        assert!(describe(&[]).is_none());
    }
}
