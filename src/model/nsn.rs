//! The `.notesysnote` container: NoteSys' ultra-compact, integrity-verified file format.
//!
//! ```text
//! offset  size  field
//! 0       8     magic "NSYSNOTE"
//! 8       2     version, little endian (0x0100 = 1.0, 0x0200 = 2.0 compact)
//! 10      2     flags, little endian (bit 0: deflate, bit 1: LZX)
//! 12      ..    records, each:
//!                 u8   tag = 1 (entry):
//!                   u8   entry flags  0=raw, 1=deflate, 2=LZX (64 KiB window)
//!                   u16  name length, then UTF-8 name
//!                   u32  length before compression
//!                   u32  length as stored
//!                   u32  CRC-32 of content before compression
//!                   ..   stored bytes
//!                 u8   tag = 2 (dedup alias, compact v2 only):
//!                   u16  name length, then UTF-8 name
//!                   u16  target name length, then UTF-8 target name of an earlier identical entry
//!             then end marker: u8 tag 0xFF
//! end-32  32    SHA-256 of everything before it (header, records, end marker)
//! ```
//!
//! Also includes the `NSINK2` page-planar 2nd-order delta-varint binary ink codec (~10x-13x
//! smaller than JSON stroke samples while preserving exact Wacom 4096 pressure levels, 1/128 mm
//! coordinates, 1/16 deg tilt, and exact u64 millisecond timestamps).

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use super::ink::{Stroke, StrokeSample};

static DEFAULT_COMPACT_LZX: AtomicBool = AtomicBool::new(true);

#[allow(dead_code)]
pub fn set_default_compact_lzx(enabled: bool) {
    DEFAULT_COMPACT_LZX.store(enabled, Ordering::Relaxed);
}

pub fn default_compact_lzx() -> bool {
    DEFAULT_COMPACT_LZX.load(Ordering::Relaxed)
}

pub const MAGIC: [u8; 8] = *b"NSYSNOTE";
pub const VERSION: u16 = 0x0100;
pub const FLAG_DEFLATE: u16 = 1;
pub const HEADER_LEN: usize = 12;
const TAG_ENTRY: u8 = 1;
const TAG_DEDUP: u8 = 2;
const TAG_END: u8 = 0xFF;
const ENTRY_DEFLATED: u8 = 1;
const ENTRY_LZX: u8 = 2;
const COMPACT_VERSION: u16 = 0x0200;

fn encode_lzx(data: &[u8]) -> Result<Vec<u8>, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut packed = Vec::new();
        let mut encoder = lzxc::EncoderWriter::new(&mut packed, lzxc::WindowSize::KB64);
        encoder.write_all(data).map_err(|e| e.to_string())?;
        encoder.finish().map_err(|e| e.to_string())?;
        Ok(packed)
    }))
    .unwrap_or_else(|_| Err("LZX encoder panic".into()))
}

fn decode_lzx(mut frames: &[u8], len: usize) -> Result<Vec<u8>, String> {
    if len as u64 > MAX_ENTRY {
        return Err("LZX entry exceeds 512 MiB safety limit.".into());
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut decoder = lzxd::Lzxd::new(lzxd::WindowSize::KB64);
        let mut out = Vec::with_capacity(len.min(16 * 1024 * 1024));
        while out.len() < len {
            let size = frames.first_chunk::<2>().ok_or("Truncated LZX frame header")?;
            let size = usize::from(u16::from_be_bytes(*size));
            let chunk = frames.get(2..2 + size).ok_or("Truncated LZX frame")?;
            let expected = (len - out.len()).min(32768);
            let bytes = decoder.decompress_next(chunk, expected).map_err(|e| format!("LZX: {e}"))?;
            if bytes.len() != expected {
                return Err("Incorrect LZX frame length".into());
            }
            out.extend_from_slice(bytes);
            frames = &frames[2 + size..];
        }
        if !frames.is_empty() {
            return Err("Trailing LZX data".into());
        }
        Ok(out)
    }))
    .unwrap_or_else(|_| Err("Corrupted LZX stream".into()))
}

const MAX_NAME: usize = 1024;
const MAX_ENTRY: u64 = 512 * 1024 * 1024;

/// Whether `prefix` (the first bytes of a file) starts a NoteSys note.
pub fn has_magic(prefix: &[u8]) -> bool {
    prefix.len() >= 8 && prefix[..8] == MAGIC
}

fn header(flags: u16) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[..8].copy_from_slice(&MAGIC);
    h[8..10].copy_from_slice(&VERSION.to_le_bytes());
    h[10..12].copy_from_slice(&flags.to_le_bytes());
    h
}

/// An entry exactly as stored, for copying unchanged entries from a previous save.
#[derive(Debug, Clone)]
pub struct RawEntry {
    pub flags: u8,
    pub raw_len: u32,
    pub crc: u32,
    pub stored: Vec<u8>,
}

/// Writes a note to any `Write`, hashing as it goes so nothing has to be held in memory twice.
pub struct NsnWriter<W: Write> {
    w: W,
    hasher: Sha256,
    names: HashSet<String>,
    prefer_lzx: bool,
    enable_dedup: bool,
    /// `(raw_len, crc, sha256(raw))` -> first entry name for content-addressed deduplication.
    seen_raw: HashMap<(u32, u32, [u8; 32]), String>,
    /// `(flags, raw_len, crc, sha256(stored))` -> first entry name for zero-decompress raw dedup.
    seen_stored: HashMap<(u8, u32, u32, [u8; 32]), String>,
}

impl<W: Write> NsnWriter<W> {
    pub fn new(mut w: W) -> Result<Self, String> {
        let h = header(FLAG_DEFLATE);
        w.write_all(&h).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        hasher.update(h);
        Ok(Self {
            w,
            hasher,
            names: HashSet::default(),
            prefer_lzx: false,
            enable_dedup: false,
            seen_raw: HashMap::default(),
            seen_stored: HashMap::default(),
        })
    }

    pub fn new_compact(mut w: W) -> Result<Self, String> {
        let mut h = header(FLAG_DEFLATE | u16::from(ENTRY_LZX));
        h[8..10].copy_from_slice(&COMPACT_VERSION.to_le_bytes());
        w.write_all(&h).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        hasher.update(h);
        Ok(Self {
            w,
            hasher,
            names: HashSet::default(),
            prefer_lzx: true,
            enable_dedup: true,
            seen_raw: HashMap::default(),
            seen_stored: HashMap::default(),
        })
    }

    pub fn new_default(w: W) -> Result<Self, String> {
        if default_compact_lzx() {
            Self::new_compact(w)
        } else {
            Self::new(w)
        }
    }

    fn emit(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.hasher.update(bytes);
        self.w.write_all(bytes).map_err(|e| e.to_string())
    }

    fn validate_name(&mut self, name: &str) -> Result<(), String> {
        if name.is_empty() || name.len() > MAX_NAME {
            return Err(format!("bad entry name {name:?}"));
        }
        if !self.names.insert(name.to_string()) {
            return Err(format!("duplicate entry {name}"));
        }
        Ok(())
    }

    fn entry_header(&mut self, name: &str, flags: u8, raw_len: u32, stored_len: u32, crc: u32) -> Result<(), String> {
        self.validate_name(name)?;
        let mut h = Vec::with_capacity(16 + name.len());
        h.push(TAG_ENTRY);
        h.push(flags);
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(name.as_bytes());
        h.extend_from_slice(&raw_len.to_le_bytes());
        h.extend_from_slice(&stored_len.to_le_bytes());
        h.extend_from_slice(&crc.to_le_bytes());
        self.emit(&h)
    }

    fn emit_dedup(&mut self, name: &str, target: &str) -> Result<(), String> {
        self.validate_name(name)?;
        let mut h = Vec::with_capacity(5 + name.len() + target.len());
        h.push(TAG_DEDUP);
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(name.as_bytes());
        h.extend_from_slice(&(target.len() as u16).to_le_bytes());
        h.extend_from_slice(target.as_bytes());
        self.emit(&h)
    }

    /// Add an entry. In compact v2 mode, deduplicates identical blobs and picks the strictly
    /// smallest encoding among LZX, Deflate(best), and raw bytes.
    pub fn put(&mut self, name: &str, data: &[u8], compress: bool) -> Result<(), String> {
        if data.len() as u64 > MAX_ENTRY {
            return Err(format!("{name} is too large for the format"));
        }
        let raw_len = data.len() as u32;
        let crc = crc32fast::hash(data);
        if self.enable_dedup && data.len() >= 32 {
            let hash: [u8; 32] = Sha256::digest(data).into();
            if let Some(target) = self.seen_raw.get(&(raw_len, crc, hash)).cloned() {
                return self.emit_dedup(name, &target);
            }
            self.seen_raw.insert((raw_len, crc, hash), name.to_owned());
        }

        if compress && data.len() > 48 {
            let level = if data.len() > 8 * 1024 * 1024 {
                flate2::Compression::fast()
            } else if self.prefer_lzx {
                flate2::Compression::best()
            } else {
                flate2::Compression::new(6)
            };
            let mut enc = flate2::write::DeflateEncoder::new(Vec::with_capacity(data.len() / 2 + 16), level);
            enc.write_all(data).map_err(|e| e.to_string())?;
            let deflated = enc.finish().map_err(|e| e.to_string())?;

            let mut best_flags = 0u8;
            let mut best_bytes: Option<Vec<u8>> = None;
            let mut best_len = data.len();

            if deflated.len() < best_len {
                best_len = deflated.len();
                best_flags = ENTRY_DEFLATED;
                best_bytes = Some(deflated);
            }

            if self.prefer_lzx
                && data.len() >= 512
                && data.len() <= 8 * 1024 * 1024
                && let Ok(lzx) = encode_lzx(data)
                && lzx.len() < best_len
            {
                best_flags = ENTRY_LZX;
                best_bytes = Some(lzx);
            }

            if let Some(packed) = best_bytes {
                if self.enable_dedup && packed.len() >= 32 {
                    let sh: [u8; 32] = Sha256::digest(&packed).into();
                    self.seen_stored
                        .entry((best_flags, raw_len, crc, sh))
                        .or_insert_with(|| name.to_owned());
                }
                self.entry_header(name, best_flags, raw_len, packed.len() as u32, crc)?;
                return self.emit(&packed);
            }
        }
        if self.enable_dedup && data.len() >= 32 {
            let sh: [u8; 32] = Sha256::digest(data).into();
            self.seen_stored
                .entry((0, raw_len, crc, sh))
                .or_insert_with(|| name.to_owned());
        }
        self.entry_header(name, 0, raw_len, raw_len, crc)?;
        self.emit(data)
    }

    /// Add an entry copied from an earlier file without decompressing it when codec matches.
    pub fn put_raw(&mut self, name: &str, e: &RawEntry) -> Result<(), String> {
        if e.flags == ENTRY_LZX && !self.prefer_lzx {
            let data = decode_lzx(&e.stored, e.raw_len as usize)?;
            if crc32fast::hash(&data) != e.crc {
                return Err(format!("{name} is damaged"));
            }
            return self.put(name, &data, true);
        }
        if self.enable_dedup && e.stored.len() >= 32 {
            let sh: [u8; 32] = Sha256::digest(&e.stored).into();
            let key = (e.flags, e.raw_len, e.crc, sh);
            if let Some(target) = self.seen_stored.get(&key).cloned() {
                return self.emit_dedup(name, &target);
            }
            self.seen_stored.insert(key, name.to_owned());
        }
        self.entry_header(name, e.flags, e.raw_len, e.stored.len() as u32, e.crc)?;
        self.emit(&e.stored)
    }

    /// Write the end marker and the checksum; returns the underlying writer.
    pub fn finish(mut self) -> Result<W, String> {
        self.emit(&[TAG_END])?;
        let digest = self.hasher.clone().finalize();
        self.w.write_all(&digest).map_err(|e| e.to_string())?;
        self.w.flush().map_err(|e| e.to_string())?;
        Ok(self.w)
    }
}

#[derive(Debug, Clone, Copy)]
struct Meta {
    flags: u8,
    raw_len: u32,
    stored_len: u32,
    crc: u32,
    /// Offset of the stored bytes in the file.
    at: usize,
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn le32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Check the header: right magic, a version this program understands.
fn check_header(b: &[u8]) -> Result<u16, String> {
    if !has_magic(b) {
        return Err("This is not a NoteSys note (the file does not start with NSYSNOTE).".into());
    }
    let version = le16(b, 8).ok_or("The note is truncated.")?;
    if version >> 8 != VERSION >> 8 && version != COMPACT_VERSION {
        return Err(format!(
            "This note was written by a newer NoteSys (format {}.{}); update NoteSys to open it.",
            version >> 8,
            version & 0xff
        ));
    }
    Ok(le16(b, 10).unwrap_or(0))
}

/// A note read into memory, with its integrity already checked.
#[derive(Debug)]
pub struct NsnArchive {
    data: Vec<u8>,
    order: Vec<String>,
    index: HashMap<String, Meta>,
}

impl NsnArchive {
    /// Parse and verify. Fails on a wrong magic, an unknown major version, a truncated file or a
    /// checksum mismatch.
    pub fn parse(data: Vec<u8>) -> Result<NsnArchive, String> {
        check_header(&data)?;
        if data.len() < HEADER_LEN + 1 + 32 {
            return Err("The note is truncated.".into());
        }
        let body_end = data.len() - 32;
        let digest = Sha256::digest(&data[..body_end]);
        if digest.as_slice() != &data[body_end..] {
            return Err("The note is damaged or was not saved completely (checksum mismatch).".into());
        }
        let mut index = HashMap::default();
        let mut order = Vec::new();
        let mut p = HEADER_LEN;
        loop {
            match data.get(p) {
                Some(&TAG_END) => {
                    if p + 1 != body_end {
                        return Err("The note has unexpected data after its end.".into());
                    }
                    break;
                }
                Some(&TAG_ENTRY) => {
                    let flags = *data.get(p + 1).ok_or("The note is truncated.")?;
                    let nlen = le16(&data, p + 2).ok_or("The note is truncated.")? as usize;
                    let name = std::str::from_utf8(data.get(p + 4..p + 4 + nlen).ok_or("The note is truncated.")?)
                        .map_err(|_| "An entry has an invalid name.")?
                        .to_string();
                    let q = p + 4 + nlen;
                    let (raw_len, stored_len, crc) = (
                        le32(&data, q).ok_or("truncated")?,
                        le32(&data, q + 4).ok_or("truncated")?,
                        le32(&data, q + 8).ok_or("truncated")?,
                    );
                    let at = q + 12;
                    if at + stored_len as usize > body_end {
                        return Err("An entry runs past the end of the note.".into());
                    }
                    if index.insert(name.clone(), Meta { flags, raw_len, stored_len, crc, at }).is_some() {
                        return Err(format!("The note lists {name} twice."));
                    }
                    order.push(name);
                    p = at + stored_len as usize;
                }
                Some(&TAG_DEDUP) => {
                    let nlen = le16(&data, p + 1).ok_or("The note is truncated.")? as usize;
                    let name = std::str::from_utf8(data.get(p + 3..p + 3 + nlen).ok_or("The note is truncated.")?)
                        .map_err(|_| "An entry has an invalid name.")?
                        .to_string();
                    let q = p + 3 + nlen;
                    let tlen = le16(&data, q).ok_or("The note is truncated.")? as usize;
                    let target = std::str::from_utf8(data.get(q + 2..q + 2 + tlen).ok_or("The note is truncated.")?)
                        .map_err(|_| "A dedup target has an invalid name.")?;
                    let meta = *index.get(target).ok_or_else(|| format!("Missing dedup target {target}"))?;
                    if index.insert(name.clone(), meta).is_some() {
                        return Err(format!("The note lists {name} twice."));
                    }
                    order.push(name);
                    p = q + 2 + tlen;
                }
                _ => return Err("The note has an unknown record (it may come from a newer NoteSys).".into()),
            }
        }
        Ok(NsnArchive { data, order, index })
    }

    /// Filee compact export. Deduplicates identical entries and keeps the smallest representation.
    pub fn compact(&self, dest: impl Write) -> Result<(), String> {
        let mut writer = NsnWriter::new_compact(dest)?;
        let mut seen_raw: HashMap<(u32, u32, [u8; 32]), String> = HashMap::default();
        for name in self.names() {
            let m = self.index[name];
            let data = self.read(name)?;
            if data.len() >= 32 {
                let hash: [u8; 32] = Sha256::digest(&data).into();
                if let Some(target) = seen_raw.get(&(m.raw_len, m.crc, hash)).cloned() {
                    writer.emit_dedup(name, &target)?;
                    continue;
                }
                seen_raw.insert((m.raw_len, m.crc, hash), name.clone());
            }
            let old = &self.data[m.at..m.at + m.stored_len as usize];
            let mut packed = Vec::new();
            if data.len() >= 512 && m.flags != ENTRY_LZX {
                let mut encoder = lzxc::EncoderWriter::new(&mut packed, lzxc::WindowSize::KB64);
                encoder.write_all(&data).map_err(|e| e.to_string())?;
                encoder.finish().map_err(|e| e.to_string())?;
            }
            let (codec, bytes) = if !packed.is_empty() && packed.len() < old.len() {
                (ENTRY_LZX, packed.as_slice())
            } else {
                (m.flags, old)
            };
            writer.entry_header(name, codec, m.raw_len, bytes.len() as u32, m.crc)?;
            writer.emit(bytes)?;
        }
        writer.finish()?;
        Ok(())
    }

    pub fn names(&self) -> &[String] {
        &self.order
    }

    /// The content of an entry (decompressed and checked against its CRC).
    pub fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let m = self.index.get(name).ok_or_else(|| format!("The note has no {name}."))?;
        if u64::from(m.raw_len) > MAX_ENTRY || u64::from(m.stored_len) > MAX_ENTRY {
            return Err(format!("Entry `{name}` exceeds 512 MiB safety limit."));
        }
        let stored = &self.data[m.at..m.at + m.stored_len as usize];
        let out = if m.flags == ENTRY_LZX {
            decode_lzx(stored, m.raw_len as usize)?
        } else if m.flags == ENTRY_DEFLATED {
            let mut out = Vec::with_capacity((m.raw_len as usize).min(16 * 1024 * 1024));
            flate2::read::DeflateDecoder::new(stored)
                .take(m.raw_len as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|e| format!("{name}: {e}"))?;
            out
        } else {
            if m.flags != 0 {
                return Err(format!("Unsupported codec in {name}"));
            }
            stored.to_vec()
        };
        if out.len() != m.raw_len as usize || crc32fast::hash(&out) != m.crc {
            return Err(format!("{name} is damaged (length or CRC mismatch)."));
        }
        Ok(out)
    }

    pub fn size_of(&self, name: &str) -> Option<u64> {
        self.index.get(name).map(|m| m.raw_len as u64)
    }
}

/// The entries of an existing note file, found without reading their contents, so a save can copy
/// the unchanged ones across.
pub struct NsnPrev {
    file: File,
    index: HashMap<String, Meta>,
}

impl NsnPrev {
    pub fn open(path: &Path) -> Option<NsnPrev> {
        let mut file = File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        let mut head = [0u8; HEADER_LEN];
        file.read_exact(&mut head).ok()?;
        check_header(&head).ok()?;
        let mut index = HashMap::default();
        let mut p = HEADER_LEN as u64;
        let end = len.checked_sub(32)?;
        loop {
            file.seek(SeekFrom::Start(p)).ok()?;
            let mut tag = [0u8; 1];
            file.read_exact(&mut tag).ok()?;
            match tag[0] {
                TAG_END => break,
                TAG_ENTRY => {
                    let mut h = [0u8; 3];
                    file.read_exact(&mut h).ok()?;
                    let nlen = u16::from_le_bytes([h[1], h[2]]) as usize;
                    let mut nb = vec![0u8; nlen];
                    file.read_exact(&mut nb).ok()?;
                    let mut nums = [0u8; 12];
                    file.read_exact(&mut nums).ok()?;
                    let (raw_len, stored_len, crc) = (
                        u32::from_le_bytes(nums[0..4].try_into().ok()?),
                        u32::from_le_bytes(nums[4..8].try_into().ok()?),
                        u32::from_le_bytes(nums[8..12].try_into().ok()?),
                    );
                    let at = p + 1 + 3 + nlen as u64 + 12;
                    if at + stored_len as u64 > end {
                        return None;
                    }
                    index.insert(
                        String::from_utf8(nb).ok()?,
                        Meta { flags: h[0], raw_len, stored_len, crc, at: at as usize },
                    );
                    p = at + stored_len as u64;
                }
                TAG_DEDUP => {
                    let mut nlen_b = [0u8; 2];
                    file.read_exact(&mut nlen_b).ok()?;
                    let nlen = u16::from_le_bytes(nlen_b) as usize;
                    let mut nb = vec![0u8; nlen];
                    file.read_exact(&mut nb).ok()?;
                    let mut tlen_b = [0u8; 2];
                    file.read_exact(&mut tlen_b).ok()?;
                    let tlen = u16::from_le_bytes(tlen_b) as usize;
                    let mut tb = vec![0u8; tlen];
                    file.read_exact(&mut tb).ok()?;
                    let name = String::from_utf8(nb).ok()?;
                    let target = String::from_utf8(tb).ok()?;
                    let meta = *index.get(&target)?;
                    index.insert(name, meta);
                    p += 1 + 2 + nlen as u64 + 2 + tlen as u64;
                }
                _ => return None,
            }
        }
        Some(NsnPrev { file, index })
    }

    pub fn fingerprint(&self, name: &str) -> Option<(u32, u64)> {
        self.index.get(name).map(|m| (m.crc, m.raw_len as u64))
    }

    pub fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let raw = self.raw(name)?;
        let out = if raw.flags == ENTRY_LZX {
            decode_lzx(&raw.stored, raw.raw_len as usize).ok()?
        } else if raw.flags & ENTRY_DEFLATED != 0 {
            let mut out = Vec::with_capacity((raw.raw_len as usize).min(16 * 1024 * 1024));
            flate2::read::DeflateDecoder::new(&raw.stored[..])
                .take(raw.raw_len as u64 + 1)
                .read_to_end(&mut out)
                .ok()?;
            out
        } else {
            raw.stored
        };
        (out.len() == raw.raw_len as usize && crc32fast::hash(&out) == raw.crc).then_some(out)
    }

    pub fn raw(&mut self, name: &str) -> Option<RawEntry> {
        let m = *self.index.get(name)?;
        if u64::from(m.raw_len) > MAX_ENTRY || u64::from(m.stored_len) > MAX_ENTRY {
            return None;
        }
        let mut stored = vec![0u8; m.stored_len as usize];
        self.file.seek(SeekFrom::Start(m.at as u64)).ok()?;
        self.file.read_exact(&mut stored).ok()?;
        Some(RawEntry { flags: m.flags, raw_len: m.raw_len, crc: m.crc, stored })
    }
}

/// Streaming `.notesysnote` reader: verifies the trailing SHA-256 in 64 KiB chunks and builds the
/// entry index directly from disk without buffering the entire archive into a single `Vec<u8>`.
pub struct NsnFile {
    file: File,
    order: Vec<String>,
    index: HashMap<String, Meta>,
}

pub const ERR_CANCELLED: &str = "Notebook open cancelled.";

impl NsnFile {
    pub fn open(path: &Path) -> Result<NsnFile, String> {
        let never = AtomicBool::new(false);
        Self::open_cancellable(path, &never)
    }

    pub fn open_cancellable(path: &Path, cancel: &AtomicBool) -> Result<NsnFile, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err(ERR_CANCELLED.into());
        }
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        if len < (HEADER_LEN + 1 + 32) as u64 {
            return Err("The note is truncated.".into());
        }
        let mut head = [0u8; HEADER_LEN];
        file.read_exact(&mut head).map_err(|e| e.to_string())?;
        check_header(&head)?;

        // Stream SHA-256 verification in 64 KiB chunks with cooperative cancellation.
        let body_end = len - 32;
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let mut chunk = [0u8; 64 * 1024];
        let mut rem = body_end;
        while rem > 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(ERR_CANCELLED.into());
            }
            let want = (rem as usize).min(chunk.len());
            file.read_exact(&mut chunk[..want]).map_err(|e| e.to_string())?;
            hasher.update(&chunk[..want]);
            rem -= want as u64;
        }
        let mut expected_sig = [0u8; 32];
        file.read_exact(&mut expected_sig).map_err(|e| e.to_string())?;
        if hasher.finalize().as_slice() != &expected_sig[..] {
            return Err("The note is damaged or was not saved completely (checksum mismatch).".into());
        }

        // Index records by seeking past stored payloads without allocating them.
        let mut index = HashMap::default();
        let mut order = Vec::new();
        let mut p = HEADER_LEN as u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(ERR_CANCELLED.into());
            }
            file.seek(SeekFrom::Start(p)).map_err(|e| e.to_string())?;
            let mut tag = [0u8; 1];
            file.read_exact(&mut tag).map_err(|e| e.to_string())?;
            match tag[0] {
                TAG_END => {
                    if p + 1 != body_end {
                        return Err("The note has unexpected data after its end.".into());
                    }
                    break;
                }
                TAG_ENTRY => {
                    let mut h = [0u8; 3];
                    file.read_exact(&mut h).map_err(|_| "The note is truncated.".to_string())?;
                    let flags = h[0];
                    let nlen = u16::from_le_bytes([h[1], h[2]]) as usize;
                    if nlen == 0 || nlen > MAX_NAME {
                        return Err("An entry has an invalid name.".into());
                    }
                    let mut nb = vec![0u8; nlen];
                    file.read_exact(&mut nb).map_err(|_| "The note is truncated.".to_string())?;
                    let name = String::from_utf8(nb).map_err(|_| "An entry has an invalid name.".to_string())?;
                    let mut nums = [0u8; 12];
                    file.read_exact(&mut nums).map_err(|_| "The note is truncated.".to_string())?;
                    let raw_len = u32::from_le_bytes([nums[0], nums[1], nums[2], nums[3]]);
                    let stored_len = u32::from_le_bytes([nums[4], nums[5], nums[6], nums[7]]);
                    let crc = u32::from_le_bytes([nums[8], nums[9], nums[10], nums[11]]);
                    if u64::from(raw_len) > MAX_ENTRY {
                        return Err(format!("{name} is larger than the format allows."));
                    }
                    let at = p + 1 + 3 + nlen as u64 + 12;
                    let next = at.checked_add(u64::from(stored_len)).ok_or("The note is truncated.")?;
                    if next > body_end {
                        return Err("The note is truncated.".into());
                    }
                    if index.contains_key(&name) {
                        return Err(format!("Duplicate entry `{name}`."));
                    }
                    order.push(name.clone());
                    index.insert(name, Meta { flags, raw_len, stored_len, crc, at: at as usize });
                    p = next;
                }
                TAG_DEDUP => {
                    let mut nlen_b = [0u8; 2];
                    file.read_exact(&mut nlen_b).map_err(|_| "The note is truncated.".to_string())?;
                    let nlen = u16::from_le_bytes(nlen_b) as usize;
                    if nlen == 0 || nlen > MAX_NAME {
                        return Err("An entry has an invalid name.".into());
                    }
                    let mut nb = vec![0u8; nlen];
                    file.read_exact(&mut nb).map_err(|_| "The note is truncated.".to_string())?;
                    let name = String::from_utf8(nb).map_err(|_| "An entry has an invalid name.".to_string())?;
                    let mut tlen_b = [0u8; 2];
                    file.read_exact(&mut tlen_b).map_err(|_| "The note is truncated.".to_string())?;
                    let tlen = u16::from_le_bytes(tlen_b) as usize;
                    if tlen == 0 || tlen > MAX_NAME {
                        return Err("A deduplicated entry has an invalid target.".into());
                    }
                    let mut tb = vec![0u8; tlen];
                    file.read_exact(&mut tb).map_err(|_| "The note is truncated.".to_string())?;
                    let target = String::from_utf8(tb).map_err(|_| "A deduplicated entry has an invalid target.".to_string())?;
                    if index.contains_key(&name) {
                        return Err(format!("Duplicate entry `{name}`."));
                    }
                    let meta = *index.get(&target).ok_or_else(|| format!("Unknown dedup target `{target}`."))?;
                    order.push(name.clone());
                    index.insert(name, meta);
                    p += 1 + 2 + nlen as u64 + 2 + tlen as u64;
                }
                _ => return Err("The note contains an unknown record type.".into()),
            }
        }
        Ok(NsnFile { file, order, index })
    }

    pub fn names(&self) -> &[String] {
        &self.order
    }

    pub fn size_of(&self, name: &str) -> Option<u64> {
        self.index.get(name).map(|m| u64::from(m.raw_len))
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let m = *self.index.get(name).ok_or_else(|| format!("Missing entry `{name}`"))?;
        if u64::from(m.raw_len) > MAX_ENTRY || u64::from(m.stored_len) > MAX_ENTRY {
            return Err(format!("Entry `{name}` exceeds 512 MiB safety limit."));
        }
        let mut stored = vec![0u8; m.stored_len as usize];
        self.file.seek(SeekFrom::Start(m.at as u64)).map_err(|e| e.to_string())?;
        self.file.read_exact(&mut stored).map_err(|e| e.to_string())?;
        let out = if m.flags == ENTRY_LZX {
            decode_lzx(&stored, m.raw_len as usize)?
        } else if m.flags & ENTRY_DEFLATED != 0 {
            let mut out = Vec::with_capacity((m.raw_len as usize).min(16 * 1024 * 1024));
            flate2::read::DeflateDecoder::new(&stored[..])
                .take(u64::from(m.raw_len) + 1)
                .read_to_end(&mut out)
                .map_err(|e| e.to_string())?;
            out
        } else {
            stored
        };
        if out.len() != m.raw_len as usize || crc32fast::hash(&out) != m.crc {
            return Err(format!("Entry `{name}` is corrupted (CRC mismatch)."));
        }
        Ok(out)
    }
}

// =================================================================================================
// NSINK2: Ultra-compact page-planar 2nd-order delta-varint binary codec for stroke sample buffers
// =================================================================================================

const INK_MAGIC: &[u8; 6] = b"NSINK2";
const XY_SCALE: f64 = 128.0;       // 1/128 mm = 7.8 um (exact power-of-2)
const PRESSURE_SCALE: f64 = 4096.0; // Wacom AES 2.0 12-bit pressure (exact power-of-2)
const TILT_SCALE: f64 = 16.0;       // 1/16 degree (exact power-of-2)

#[inline]
fn write_uvar(buf: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        buf.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

#[inline]
fn write_ivar(buf: &mut Vec<u8>, v: i64) {
    let zz = ((v << 1) ^ (v >> 63)) as u64;
    write_uvar(buf, zz);
}

#[inline]
fn read_uvar(data: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut out = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *data.get(*pos).ok_or("Truncated ink varint")?;
        *pos += 1;
        if shift >= 64 {
            return Err("Ink varint overflow".into());
        }
        out |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Ok(out);
        }
        shift += 7;
    }
}

#[inline]
fn read_ivar(data: &[u8], pos: &mut usize) -> Result<i64, String> {
    let zz = read_uvar(data, pos)?;
    Ok(((zz >> 1) as i64) ^ -((zz & 1) as i64))
}

#[inline]
fn quant(v: f32, scale: f64) -> i64 {
    if v.is_finite() {
        (f64::from(v) * scale).round() as i64
    } else {
        0
    }
}

/// Encode every stroke's sample array on a page into the compact `NSINK2` planar binary format.
pub fn encode_page_ink(strokes: &[Stroke]) -> Vec<u8> {
    let total_samples: usize = strokes.iter().map(|s| s.samples.len()).sum();
    let mut buf = Vec::with_capacity(16 + strokes.len() * 2 + total_samples * 6);
    buf.extend_from_slice(INK_MAGIC);
    write_uvar(&mut buf, strokes.len() as u64);
    for s in strokes {
        write_uvar(&mut buf, s.samples.len() as u64);
    }

    // Plane 1: X (2nd-order delta)
    for s in strokes {
        let (mut prev, mut prev_d) = (0i64, 0i64);
        for pt in s.samples.iter() {
            let q = quant(pt.x, XY_SCALE);
            let d = q.wrapping_sub(prev);
            write_ivar(&mut buf, d.wrapping_sub(prev_d));
            prev = q;
            prev_d = d;
        }
    }
    // Plane 2: Y (2nd-order delta)
    for s in strokes {
        let (mut prev, mut prev_d) = (0i64, 0i64);
        for pt in s.samples.iter() {
            let q = quant(pt.y, XY_SCALE);
            let d = q.wrapping_sub(prev);
            write_ivar(&mut buf, d.wrapping_sub(prev_d));
            prev = q;
            prev_d = d;
        }
    }
    // Plane 3: Pressure (1st-order delta)
    for s in strokes {
        let mut prev = 0i64;
        for pt in s.samples.iter() {
            let q = quant(pt.pressure, PRESSURE_SCALE);
            write_ivar(&mut buf, q.wrapping_sub(prev));
            prev = q;
        }
    }
    // Plane 4: Tilt X/Y (omitted completely when all zero)
    let has_tilt = strokes
        .iter()
        .any(|s| s.samples.iter().any(|pt| pt.tilt_x != 0.0 || pt.tilt_y != 0.0));
    buf.push(u8::from(has_tilt));
    if has_tilt {
        for s in strokes {
            let mut prev = 0i64;
            for pt in s.samples.iter() {
                let q = quant(pt.tilt_x, TILT_SCALE);
                write_ivar(&mut buf, q.wrapping_sub(prev));
                prev = q;
            }
        }
        for s in strokes {
            let mut prev = 0i64;
            for pt in s.samples.iter() {
                let q = quant(pt.tilt_y, TILT_SCALE);
                write_ivar(&mut buf, q.wrapping_sub(prev));
                prev = q;
            }
        }
    }
    // Plane 5: Timestamps (exact u64, 2nd-order delta, omitted when all zero)
    let has_ts = strokes
        .iter()
        .any(|s| s.samples.iter().any(|pt| pt.timestamp_ms != 0));
    buf.push(u8::from(has_ts));
    if has_ts {
        for s in strokes {
            let (mut prev, mut prev_d) = (0i64, 0i64);
            for pt in s.samples.iter() {
                let ts = pt.timestamp_ms as i64;
                let d = ts.wrapping_sub(prev);
                write_ivar(&mut buf, d.wrapping_sub(prev_d));
                prev = ts;
                prev_d = d;
            }
        }
    }
    buf
}

/// Decode a page's `NSINK2` binary ink stream back into per-stroke sample vectors.
pub fn decode_page_ink(data: &[u8]) -> Result<Vec<Vec<StrokeSample>>, String> {
    if data.len() < INK_MAGIC.len() || &data[..INK_MAGIC.len()] != INK_MAGIC {
        return Err("Invalid compact ink stream header.".into());
    }
    let mut pos = INK_MAGIC.len();
    let stroke_count = read_uvar(data, &mut pos)? as usize;
    if stroke_count > data.len().min(1_000_000) {
        return Err("Compact ink stream declares too many strokes.".into());
    }
    let mut counts = Vec::with_capacity(stroke_count);
    let mut total_samples = 0usize;
    for _ in 0..stroke_count {
        let n = read_uvar(data, &mut pos)? as usize;
        total_samples = total_samples.saturating_add(n);
        if total_samples > data.len().saturating_mul(2).min(20_000_000) {
            return Err("Compact ink stream exceeds sample limit.".into());
        }
        counts.push(n);
    }

    let mut out: Vec<Vec<StrokeSample>> = counts
        .iter()
        .map(|&n| {
            vec![
                StrokeSample { x: 0.0, y: 0.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 };
                n
            ]
        })
        .collect();

    // Plane 1: X
    for samples in &mut out {
        let (mut prev, mut prev_d) = (0i64, 0i64);
        for pt in samples.iter_mut() {
            let dd = read_ivar(data, &mut pos)?;
            let d = prev_d.wrapping_add(dd);
            let q = prev.wrapping_add(d);
            pt.x = (q as f64 / XY_SCALE) as f32;
            prev = q;
            prev_d = d;
        }
    }
    // Plane 2: Y
    for samples in &mut out {
        let (mut prev, mut prev_d) = (0i64, 0i64);
        for pt in samples.iter_mut() {
            let dd = read_ivar(data, &mut pos)?;
            let d = prev_d.wrapping_add(dd);
            let q = prev.wrapping_add(d);
            pt.y = (q as f64 / XY_SCALE) as f32;
            prev = q;
            prev_d = d;
        }
    }
    // Plane 3: Pressure
    for samples in &mut out {
        let mut prev = 0i64;
        for pt in samples.iter_mut() {
            let d = read_ivar(data, &mut pos)?;
            let q = prev.wrapping_add(d);
            pt.pressure = (q as f64 / PRESSURE_SCALE) as f32;
            prev = q;
        }
    }
    // Plane 4: Tilt
    let has_tilt = *data.get(pos).ok_or("Truncated ink tilt flag")? != 0;
    pos += 1;
    if has_tilt {
        for samples in &mut out {
            let mut prev = 0i64;
            for pt in samples.iter_mut() {
                let d = read_ivar(data, &mut pos)?;
                let q = prev.wrapping_add(d);
                pt.tilt_x = (q as f64 / TILT_SCALE) as f32;
                prev = q;
            }
        }
        for samples in &mut out {
            let mut prev = 0i64;
            for pt in samples.iter_mut() {
                let d = read_ivar(data, &mut pos)?;
                let q = prev.wrapping_add(d);
                pt.tilt_y = (q as f64 / TILT_SCALE) as f32;
                prev = q;
            }
        }
    }
    // Plane 5: Timestamps
    let has_ts = *data.get(pos).ok_or("Truncated ink timestamp flag")? != 0;
    pos += 1;
    if has_ts {
        for samples in &mut out {
            let (mut prev, mut prev_d) = (0i64, 0i64);
            for pt in samples.iter_mut() {
                let dd = read_ivar(data, &mut pos)?;
                let d = prev_d.wrapping_add(dd);
                let ts = prev.wrapping_add(d);
                pt.timestamp_ms = ts as u64;
                prev = ts;
                prev_d = d;
            }
        }
    }
    if pos != data.len() {
        return Err("Trailing bytes in compact ink stream.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut w = NsnWriter::new(Vec::new()).unwrap();
        w.put("manifest.json", br#"{"title":"hello"}"#, true).unwrap();
        w.put("pages/a.json", &vec![b'x'; 5000], true).unwrap();
        w.put("assets/pic.png", &[1, 2, 3, 4, 5], false).unwrap();
        w.finish().unwrap()
    }

    #[test]
    fn a_note_round_trips_and_compresses() {
        let bytes = sample();
        assert_eq!(&bytes[..8], b"NSYSNOTE");
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0x0100);
        assert!(bytes.len() < 400, "5000 repeated bytes must compress: {}", bytes.len());
        let a = NsnArchive::parse(bytes).unwrap();
        assert_eq!(a.names(), ["manifest.json", "pages/a.json", "assets/pic.png"]);
        assert_eq!(a.read("manifest.json").unwrap(), br#"{"title":"hello"}"#);
        assert_eq!(a.read("pages/a.json").unwrap(), vec![b'x'; 5000]);
        assert_eq!(a.read("assets/pic.png").unwrap(), [1, 2, 3, 4, 5]);
        assert!(a.read("nope").is_err());
        assert_eq!(a.size_of("pages/a.json"), Some(5000));
    }

    #[test]
    fn foreign_truncated_and_tampered_files_are_refused() {
        let good = sample();
        assert!(NsnArchive::parse(b"PK\x03\x04 a zip".to_vec()).unwrap_err().contains("not a NoteSys note"));
        assert!(NsnArchive::parse(Vec::new()).is_err());
        for cut in 0..good.len() {
            assert!(NsnArchive::parse(good[..cut].to_vec()).is_err(), "accepted a file cut at {cut}");
        }
        for at in [0usize, 9, 12, 30, good.len() / 2, good.len() - 40, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 0x10;
            assert!(NsnArchive::parse(bad).is_err(), "accepted a flip at {at}");
        }
        let mut newer = good.clone();
        newer[9] = 0x03;
        let body = newer.len() - 32;
        let digest = Sha256::digest(&newer[..body]);
        newer[body..].copy_from_slice(&digest);
        assert!(NsnArchive::parse(newer).unwrap_err().contains("newer NoteSys"));
        let mut junk = good.clone();
        junk.extend_from_slice(b"extra");
        assert!(NsnArchive::parse(junk).is_err());
    }

    #[test]
    fn compact_export_round_trips_multiple_lzx_frames() {
        let data = b"ink and equations ".repeat(9000);
        let mut w = NsnWriter::new(Vec::new()).unwrap();
        w.put("page", &data, false).unwrap();
        let original = NsnArchive::parse(w.finish().unwrap()).unwrap();
        let mut compact = Vec::new();
        original.compact(&mut compact).unwrap();
        let result = NsnArchive::parse(compact).unwrap();
        assert_eq!(result.index["page"].flags, ENTRY_LZX);
        assert_eq!(result.read("page").unwrap(), data);
        assert!(decode_lzx(&[0, 9, 1], 64).is_err());
    }

    #[test]
    fn compact_writer_deduplicates_identical_assets_and_prev_reads_them() {
        let blob: Vec<u8> = (0..16_384u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        let mut w = NsnWriter::new_compact(Vec::new()).unwrap();
        w.put("assets/a.jpg", &blob, false).unwrap();
        w.put("assets/b.jpg", &blob, false).unwrap();
        w.put("assets/c.jpg", &blob, false).unwrap();
        let bytes = w.finish().unwrap();
        // 3 copies of an incompressible 16 KiB blob must take ~16 KiB, not 48 KiB!
        assert!(bytes.len() < blob.len() + 512, "dedup failed: {} B", bytes.len());
        let arch = NsnArchive::parse(bytes.clone()).unwrap();
        assert_eq!(arch.read("assets/a.jpg").unwrap(), blob);
        assert_eq!(arch.read("assets/b.jpg").unwrap(), blob);
        assert_eq!(arch.read("assets/c.jpg").unwrap(), blob);

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("dedup.notesysnote");
        std::fs::write(&p, &bytes).unwrap();
        let mut prev = NsnPrev::open(&p).unwrap();
        assert_eq!(prev.read("assets/c.jpg").unwrap(), blob);
    }

    #[test]
    fn compact_ink_codec_round_trips_and_shrinks_by_over_8x() {
        use super::super::ink::{PenTool, RgbaColor};
        let strokes: Vec<Stroke> = (0..100)
            .map(|k| {
                let samples: Vec<StrokeSample> = (0..40)
                    .map(|i| StrokeSample {
                        x: 10.0 + k as f32 + i as f32 * 0.5,
                        y: 20.0 + (i as f32 * 0.25).sin() * 4.0,
                        pressure: 0.5,
                        tilt_x: 12.0,
                        tilt_y: -3.5,
                        timestamp_ms: (k as u64) * 500 + (i as u64) * 4,
                    })
                    .collect();
                Stroke::new(PenTool::FountainPen, RgbaColor::rgb(10, 20, 30), 0.6, samples)
            })
            .collect();
        let json_len = serde_json::to_vec(&strokes).unwrap().len();
        let bin = encode_page_ink(&strokes);
        assert!(bin.len() * 8 < json_len, "expected >8x raw ink shrink: bin={} vs json={}", bin.len(), json_len);
        let decoded = decode_page_ink(&bin).unwrap();
        assert_eq!(decoded.len(), strokes.len());
        assert_eq!(decoded[0][7].pressure, 0.5);
        assert_eq!(decoded[0][7].tilt_x, 12.0);
        assert_eq!(decoded[0][7].tilt_y, -3.5);
        assert_eq!(decoded[0][7].timestamp_ms, 28);
        assert!((decoded[0][7].y - strokes[0].samples[7].y).abs() <= 0.01);
    }

    #[test]
    fn duplicate_names_and_oversized_names_are_rejected_when_writing() {
        let mut w = NsnWriter::new(Vec::new()).unwrap();
        w.put("a", b"1", false).unwrap();
        assert!(w.put("a", b"2", false).unwrap_err().contains("duplicate"));
        assert!(w.put("", b"2", false).is_err());
        assert!(w.put(&"n".repeat(2000), b"2", false).is_err());
    }

    #[test]
    fn a_corrupt_entry_is_caught_even_with_a_correct_file_checksum() {
        let mut w = NsnWriter::new(Vec::new()).unwrap();
        w.put_raw("x", &RawEntry { flags: 0, raw_len: 3, crc: 0xdead_beef, stored: b"abc".to_vec() }).unwrap();
        let a = NsnArchive::parse(w.finish().unwrap()).unwrap();
        assert!(a.read("x").unwrap_err().contains("damaged"));
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&vec![0u8; 100_000]).unwrap();
        let packed = enc.finish().unwrap();
        let mut w = NsnWriter::new(Vec::new()).unwrap();
        w.put_raw("bomb", &RawEntry { flags: ENTRY_DEFLATED, raw_len: 10, crc: 0, stored: packed }).unwrap();
        let a = NsnArchive::parse(w.finish().unwrap()).unwrap();
        assert!(a.read("bomb").is_err());
    }

    #[test]
    fn unchanged_entries_can_be_copied_from_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.notesysnote");
        std::fs::write(&p, sample()).unwrap();
        let mut prev = NsnPrev::open(&p).unwrap();
        assert_eq!(prev.fingerprint("pages/a.json"), Some((crc32fast::hash(&vec![b'x'; 5000]), 5000)));
        let raw = prev.raw("pages/a.json").unwrap();
        assert!(raw.stored.len() < 100 && raw.flags == ENTRY_DEFLATED);
        let mut w = NsnWriter::new(Vec::new()).unwrap();
        w.put_raw("pages/a.json", &raw).unwrap();
        let a = NsnArchive::parse(w.finish().unwrap()).unwrap();
        assert_eq!(a.read("pages/a.json").unwrap(), vec![b'x'; 5000]);
        assert!(NsnPrev::open(&dir.path().join("missing")).is_none());
        std::fs::write(dir.path().join("zip.bin"), b"PK\x03\x04").unwrap();
        assert!(NsnPrev::open(&dir.path().join("zip.bin")).is_none());
    }

    #[test]
    fn decode_page_ink_rejects_corrupt_header_counts_without_oom() {
        let mut bad = Vec::from(*INK_MAGIC);
        // Varint for 999_999 strokes inside a tiny 12-byte buffer must fail before huge Vec allocation.
        bad.extend_from_slice(&[0xff, 0xff, 0x3d, 0x01]);
        assert!(decode_page_ink(&bad).is_err());
    }
}
