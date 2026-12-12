//! Reading a GoodNotes document (`.goodnotes`) and converting it to native NoteSys pages.
//!
//! A `.goodnotes` file is a ZIP (on a Mac it can also be an unpacked folder) holding:
//! * `index.events.pb` — CRDT document/page graph ordering all pages (`f54`) and mapping each page
//!   to its exact PDF attachment + 1-based page number + GoodNotes canvas dimensions (`f2`);
//! * `notes/<uuid>` — per-page length-delimited Protobuf stream of freehand strokes (`f7` with
//!   Apple `bv41`/`bv4-` LZ4-compressed `tpl\0` vector paths), snapped shapes (`f7.f9`), typed
//!   text boxes (`f21`), placed images (`f1`), and erased/deleted CRDT tombstones (`f3 == 1`);
//! * `attachments/<uuid>` — untouched PDFs, PNG/JPEG images, and audio recordings;
//! * `search/<uuid>` and `thumbnail.jpg` — searchable text blobs and cover thumbnail.
//!
//! When `index.events.pb` and `bv41` markups are present (GoodNotes 6), every page is rebuilt in
//! exact reading order with multi-PDF backgrounds and fully editable native NoteSys strokes,
//! highlighters, shapes, text boxes, and images, then saved as a `.notesysnote` archive.
//! Older/unrecognized packages fall back gracefully without silently discarding data.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use super::proto;
use crate::model::archive::NotebookAssets;
use crate::model::document::{CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme};
use crate::model::ink::{Aabb, OcrSpan, PageImage, PenTool, RgbaColor, Stroke, StrokeSample, TextBox};

/// Where a package's files are read from: a ZIP or an unpacked folder.
pub enum Source {
    Zip(zip::ZipArchive<fs::File>),
    Dir(std::path::PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
}

/// Size limit for one file read out of a package.
const MAX_FILE: u64 = 1 << 30;
/// Safety cap on a single decompressed Apple `bv41` LZ4 payload (32 MiB).
const MAX_BV4_OUT: usize = 32 * 1024 * 1024;
/// Millimeters per typographic PDF point (`25.4 / 72.0`).
const MM_PER_PT: f32 = 25.4 / 72.0;
/// GoodNotes 6 default units per millimeter on A4 (`1090 / 209.89`).
const GN_UNITS_PER_MM: f32 = 5.1948;

impl Source {
    pub fn open(path: &Path) -> Result<Source, String> {
        if path.is_dir() {
            return Ok(Source::Dir(path.to_path_buf()));
        }
        let f = fs::File::open(path).map_err(|e| e.to_string())?;
        zip::ZipArchive::new(f).map(Source::Zip).map_err(|e| format!("not a readable GoodNotes package: {e}"))
    }

    pub fn entries(&mut self) -> Vec<Entry> {
        match self {
            Source::Zip(z) => (0..z.len())
                .filter_map(|i| {
                    z.by_index_raw(i)
                        .ok()
                        .filter(|f| !f.is_dir())
                        .map(|f| Entry { name: f.name().to_string(), size: f.size() })
                })
                .collect(),
            Source::Dir(root) => {
                let mut out = Vec::new();
                let mut stack = vec![root.clone()];
                while let Some(d) = stack.pop() {
                    for e in fs::read_dir(&d).into_iter().flatten().flatten() {
                        let p = e.path();
                        if p.is_dir() {
                            stack.push(p);
                        } else if let (Ok(rel), Ok(md)) = (p.strip_prefix(&*root), e.metadata()) {
                            out.push(Entry { name: rel.to_string_lossy().replace('\\', "/"), size: md.len() });
                        }
                    }
                }
                out.sort_by(|a, b| a.name.cmp(&b.name));
                out
            }
        }
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        match self {
            Source::Zip(z) => {
                let f = z.by_name(name).map_err(|e| e.to_string())?;
                let mut buf = Vec::new();
                f.take(MAX_FILE).read_to_end(&mut buf).map_err(|e| e.to_string())?;
                Ok(buf)
            }
            Source::Dir(root) => {
                if name.split('/').any(|c| c == ".." || c.is_empty()) {
                    return Err("unsafe name".into());
                }
                fs::read(root.join(name)).map_err(|e| e.to_string())
            }
        }
    }
}

/// Whether `path` looks like a GoodNotes package (rather than any other ZIP).
pub fn is_package(path: &Path) -> bool {
    let Ok(mut src) = Source::open(path) else { return false };
    let names: Vec<String> = src.entries().into_iter().map(|e| e.name).collect();
    names.iter().any(|n| {
        n == "index.notes.pb"
            || n.ends_with("/index.notes.pb")
            || n == "index.attachments.pb"
            || n.ends_with("/index.attachments.pb")
            || n == "index.events.pb"
            || n.ends_with("/index.events.pb")
            || n == "document.info.pb"
            || n.ends_with("/document.info.pb")
            || n == "schema.pb"
            || n.ends_with("/schema.pb")
    }) || (names.iter().any(|n| n.starts_with("notes/") || n.contains("/notes/"))
        && names.iter().any(|n| n.starts_with("attachments/") || n.contains("/attachments/")))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Pdf,
    Png,
    Jpeg,
    Other,
}

pub fn sniff(b: &[u8]) -> Kind {
    if b.starts_with(b"%PDF") {
        Kind::Pdf
    } else if b.starts_with(b"\x89PNG") {
        Kind::Png
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Kind::Jpeg
    } else {
        Kind::Other
    }
}

/// What was found and done, for the import report.
#[cfg(test)]
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Stats {
    pub page_files: usize,
    pub pdf_pages: usize,
    pub strokes: usize,
    pub text_boxes: usize,
    pub images: usize,
}

pub struct Converted {
    pub notebook: Notebook,
    pub assets: NotebookAssets,
    pub warnings: Vec<String>,
    #[cfg(test)]
    pub stats: Stats,
}

fn blank_a4() -> Page {
    Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White)
}

// -------------------------------------------------------------------------------------------------
// Pure-Rust Apple COMPRESSION_LZ4 (`bv41` / `bv4-` / `bv4$`) & Protobuf Wire Reader
// -------------------------------------------------------------------------------------------------

/// Decompress Apple's `COMPRESSION_LZ4` framed stream (`bv41` LZ4 block, `bv4-` raw block,
/// `bv4$` end-of-stream marker). Returns `None` on malformed or oversized input.
fn decompress_bv4(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= data.len() {
        let magic = &data[i..i + 4];
        if magic == b"bv4$" {
            return Some(out);
        } else if magic == b"bv4-" {
            if i + 8 > data.len() {
                return None;
            }
            let raw_len = u32::from_le_bytes(data[i + 4..i + 8].try_into().ok()?) as usize;
            i += 8;
            if i.checked_add(raw_len)? > data.len() || out.len().checked_add(raw_len)? > MAX_BV4_OUT {
                return None;
            }
            out.extend_from_slice(&data[i..i + raw_len]);
            i += raw_len;
        } else if magic == b"bv41" {
            if i + 12 > data.len() {
                return None;
            }
            let raw_len = u32::from_le_bytes(data[i + 4..i + 8].try_into().ok()?) as usize;
            let comp_len = u32::from_le_bytes(data[i + 8..i + 12].try_into().ok()?) as usize;
            i += 12;
            if i.checked_add(comp_len)? > data.len() || out.len().checked_add(raw_len)? > MAX_BV4_OUT {
                return None;
            }
            let src = &data[i..i + comp_len];
            i += comp_len;
            let block_start = out.len();
            out.reserve(raw_len);
            let mut j = 0usize;
            while j < src.len() {
                let token = src[j];
                j += 1;
                let mut lit_len = (token >> 4) as usize;
                if lit_len == 15 {
                    loop {
                        if j >= src.len() {
                            return None;
                        }
                        let b = src[j] as usize;
                        j += 1;
                        lit_len = lit_len.checked_add(b)?;
                        if b != 255 {
                            break;
                        }
                    }
                }
                if j.checked_add(lit_len)? > src.len() || out.len().checked_add(lit_len)? > MAX_BV4_OUT {
                    return None;
                }
                out.extend_from_slice(&src[j..j + lit_len]);
                j += lit_len;
                if j >= src.len() {
                    break;
                }
                if j + 2 > src.len() {
                    return None;
                }
                let offset = u16::from_le_bytes([src[j], src[j + 1]]) as usize;
                j += 2;
                if offset == 0 || offset > out.len() - block_start {
                    return None;
                }
                let mut match_len = ((token & 0x0f) as usize) + 4;
                if (token & 0x0f) == 15 {
                    loop {
                        if j >= src.len() {
                            return None;
                        }
                        let b = src[j] as usize;
                        j += 1;
                        match_len = match_len.checked_add(b)?;
                        if b != 255 {
                            break;
                        }
                    }
                }
                if out.len().checked_add(match_len)? > MAX_BV4_OUT {
                    return None;
                }
                let copy_from = out.len() - offset;
                for k in 0..match_len {
                    let byte = out[copy_from + k];
                    out.push(byte);
                }
            }
            if out.len() - block_start != raw_len {
                return None;
            }
        } else {
            return None;
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[derive(Debug, Clone, Copy)]
enum WireVal<'a> {
    Varint(u64),
    Fixed64,
    Fixed32(u32),
    Bytes(&'a [u8]),
}

impl<'a> WireVal<'a> {
    fn as_u64(self) -> Option<u64> {
        match self {
            WireVal::Varint(v) => Some(v),
            _ => None,
        }
    }

    fn as_f32(self) -> Option<f32> {
        match self {
            WireVal::Fixed32(bits) => {
                let v = f32::from_bits(bits);
                v.is_finite().then_some(v)
            }
            _ => None,
        }
    }

    fn as_bytes(self) -> Option<&'a [u8]> {
        match self {
            WireVal::Bytes(b) => Some(b),
            _ => None,
        }
    }

    fn as_str(self) -> Option<&'a str> {
        std::str::from_utf8(self.as_bytes()?).ok()
    }
}

fn read_varint(buf: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, &byte) in buf.iter().enumerate().take(10) {
        v |= ((byte & 0x7f) as u64) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

fn parse_pb_fields(buf: &[u8]) -> Option<Vec<(u32, WireVal<'_>)>> {
    let mut p = 0usize;
    let mut out = Vec::new();
    while p < buf.len() {
        let (tag, n) = read_varint(&buf[p..])?;
        p += n;
        let field = (tag >> 3) as u32;
        if field == 0 {
            return None;
        }
        match tag & 7 {
            0 => {
                let (v, n) = read_varint(&buf[p..])?;
                p += n;
                out.push((field, WireVal::Varint(v)));
            }
            1 => {
                if p + 8 > buf.len() {
                    return None;
                }
                p += 8;
                out.push((field, WireVal::Fixed64));
            }
            2 => {
                let (len, n) = read_varint(&buf[p..])?;
                p += n;
                let len = len as usize;
                if p.checked_add(len)? > buf.len() {
                    return None;
                }
                out.push((field, WireVal::Bytes(&buf[p..p + len])));
                p += len;
            }
            5 => {
                if p + 4 > buf.len() {
                    return None;
                }
                let v = u32::from_le_bytes(buf[p..p + 4].try_into().ok()?);
                p += 4;
                out.push((field, WireVal::Fixed32(v)));
            }
            _ => return None,
        }
    }
    Some(out)
}

fn parse_delimited_messages(buf: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p < buf.len() {
        let Some((len, n)) = read_varint(&buf[p..]) else { break };
        p += n;
        let len = len as usize;
        if len == 0 || p.checked_add(len).is_none_or(|end| end > buf.len()) {
            break;
        }
        out.push(&buf[p..p + len]);
        p += len;
    }
    out
}

fn pb_get<'a>(fields: &[(u32, WireVal<'a>)], num: u32) -> Option<WireVal<'a>> {
    fields.iter().rev().find(|(f, _)| *f == num).map(|(_, v)| *v)
}

fn pb_xy(buf: &[u8]) -> Option<(f32, f32)> {
    let fs = parse_pb_fields(buf)?;
    let x = pb_get(&fs, 1).and_then(WireVal::as_f32).unwrap_or(0.0);
    let y = pb_get(&fs, 2).and_then(WireVal::as_f32).unwrap_or(0.0);
    Some((x, y))
}

fn pb_rgba(buf: &[u8]) -> RgbaColor {
    let Some(fs) = parse_pb_fields(buf) else {
        return RgbaColor { r: 20, g: 22, b: 26, a: 255 };
    };
    let r = pb_get(&fs, 1).and_then(WireVal::as_f32).unwrap_or(0.0);
    let g = pb_get(&fs, 2).and_then(WireVal::as_f32).unwrap_or(0.0);
    let b = pb_get(&fs, 3).and_then(WireVal::as_f32).unwrap_or(0.0);
    let a = pb_get(&fs, 4).and_then(WireVal::as_f32).unwrap_or(1.0);
    let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    RgbaColor { r: to_u8(r), g: to_u8(g), b: to_u8(b), a: to_u8(a) }
}

/// GoodNotes 6 links each `f54` page UUID `X` to its markup file at `notes/<X + 1>`.
fn uuid_plus_one(u: &str) -> Option<String> {
    let parsed = uuid::Uuid::parse_str(u.trim()).ok()?;
    let next = uuid::Uuid::from_u128(parsed.as_u128().wrapping_add(1));
    Some(next.to_string().to_uppercase())
}

// -------------------------------------------------------------------------------------------------
// GoodNotes 6 `index.events.pb` Page Graph & `notes/<uuid>` Markup Decoders
// -------------------------------------------------------------------------------------------------

struct GnPageRef {
    attachment_id: String,
    pdf_page_1based: usize,
    gn_w: f32,
    gn_h: f32,
}

struct GnPageEntry {
    page_id: String,
    ref_id: String,
    rank: String,
    order: usize,
}

struct GnEventGraph {
    page_refs: HashMap<String, GnPageRef>,
    pages: Vec<GnPageEntry>,
}

fn parse_event_graph(bytes: &[u8]) -> Option<GnEventGraph> {
    let mut page_refs: HashMap<String, GnPageRef> = HashMap::new();
    let mut page_map: HashMap<String, GnPageEntry> = HashMap::new();
    let mut deleted_pages: HashSet<String> = HashSet::new();

    for (order, raw_msg) in parse_delimited_messages(bytes).into_iter().enumerate() {
        let Some(outer) = parse_pb_fields(raw_msg) else { continue };
        // f2: Page background reference (PDF attachment + 1-based page number + GN dimensions)
        if let Some(f2_bytes) = pb_get(&outer, 2).and_then(WireVal::as_bytes)
            && let Some(f2) = parse_pb_fields(f2_bytes)
            && let Some(ref_id) = pb_get(&f2, 2).and_then(WireVal::as_str)
        {
            let att_id = pb_get(&f2, 4).and_then(WireVal::as_str).unwrap_or("").to_uppercase();
            let pdf_pg = pb_get(&f2, 5).and_then(WireVal::as_u64).unwrap_or(1) as usize;
            let (gn_w, gn_h) = pb_get(&f2, 8)
                .and_then(WireVal::as_bytes)
                .and_then(pb_xy)
                .filter(|(w, h)| *w > 1.0 && *h > 1.0)
                .unwrap_or((1090.0, 1543.0));
            page_refs.insert(
                ref_id.to_uppercase(),
                GnPageRef { attachment_id: att_id, pdf_page_1based: pdf_pg.max(1), gn_w, gn_h },
            );
        }
        // f54: Document page entry with fractional LexoRank ordering
        if let Some(f54_bytes) = pb_get(&outer, 54).and_then(WireVal::as_bytes)
            && let Some(f54) = parse_pb_fields(f54_bytes)
            && let Some(page_id) = pb_get(&f54, 2).and_then(WireVal::as_str)
        {
            let pid_up = page_id.to_uppercase();
            let ref_id = pb_get(&f54, 3)
                .and_then(WireVal::as_bytes)
                .and_then(parse_pb_fields)
                .and_then(|fs| pb_get(&fs, 1))
                .and_then(WireVal::as_str)
                .unwrap_or("")
                .to_uppercase();
            let rank = pb_get(&f54, 4)
                .and_then(WireVal::as_bytes)
                .and_then(parse_pb_fields)
                .and_then(|fs| pb_get(&fs, 1))
                .and_then(WireVal::as_str)
                .unwrap_or("")
                .to_owned();
            // Tombstone check if a page delete flag exists on f54
            if pb_get(&f54, 6).and_then(WireVal::as_u64) == Some(1) {
                deleted_pages.insert(pid_up);
            } else {
                page_map.insert(
                    pid_up.clone(),
                    GnPageEntry { page_id: pid_up, ref_id, rank, order },
                );
            }
        }
    }

    let mut pages: Vec<GnPageEntry> = page_map
        .into_values()
        .filter(|p| !deleted_pages.contains(&p.page_id))
        .collect();
    if pages.is_empty() {
        return None;
    }
    pages.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.order.cmp(&b.order)));
    Some(GnEventGraph { page_refs, pages })
}

struct DecodedTplStroke {
    width_gn: f32,
    subpaths: Vec<Vec<(f32, f32)>>,
}

/// Decode GoodNotes 6 TPL binary vector path (`tpl\0` + `vuA(v)A(S(uu))A(S(uuuu))vA(f)`).
fn decode_tpl_stroke(raw: &[u8]) -> Option<DecodedTplStroke> {
    if raw.len() < 16 || &raw[0..4] != b"tpl\0" {
        return None;
    }
    let nul = raw[8..].iter().position(|&b| b == 0)? + 8;
    let fmt = std::str::from_utf8(&raw[8..nul]).ok()?;
    if fmt != "vuA(v)A(S(uu))A(S(uuuu))vA(f)" {
        return None;
    }
    let mut pos = nul + 1;
    let read_u16 = |p: &mut usize| -> Option<u16> {
        if *p + 2 > raw.len() {
            return None;
        }
        let v = u16::from_le_bytes([raw[*p], raw[*p + 1]]);
        *p += 2;
        Some(v)
    };
    let read_u32 = |p: &mut usize| -> Option<u32> {
        if *p + 4 > raw.len() {
            return None;
        }
        let v = u32::from_le_bytes(raw[*p..*p + 4].try_into().ok()?);
        *p += 4;
        Some(v)
    };
    let read_f32 = |p: &mut usize| -> Option<f32> {
        let bits = read_u32(p)?;
        let v = f32::from_bits(bits);
        v.is_finite().then_some(v)
    };

    let _ver = read_u16(&mut pos)?;
    let width_gn = read_f32(&mut pos)?;
    let n_cmd = read_u32(&mut pos)? as usize;
    if n_cmd > 200_000 {
        return None;
    }
    let mut cmds = Vec::with_capacity(n_cmd);
    for _ in 0..n_cmd {
        cmds.push(read_u16(&mut pos)?);
    }

    let n_p2 = read_u32(&mut pos)? as usize;
    if n_p2 > 200_000 {
        return None;
    }
    let mut p2 = Vec::with_capacity(n_p2);
    for _ in 0..n_p2 {
        let x = read_f32(&mut pos)?;
        let y = read_f32(&mut pos)?;
        p2.push((x, y));
    }

    let n_p4 = read_u32(&mut pos)? as usize;
    if n_p4 > 200_000 {
        return None;
    }
    let mut p4 = Vec::with_capacity(n_p4);
    for _ in 0..n_p4 {
        let cx = read_f32(&mut pos)?;
        let cy = read_f32(&mut pos)?;
        let ex = read_f32(&mut pos)?;
        let ey = read_f32(&mut pos)?;
        p4.push((cx, cy, ex, ey));
    }

    let mut subpaths: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let mut i2 = 0usize;
    let mut i4 = 0usize;

    for cmd in cmds {
        match cmd {
            0 => {
                if !cur.is_empty() {
                    subpaths.push(std::mem::take(&mut cur));
                }
                if let Some(&pt) = p2.get(i2) {
                    i2 += 1;
                    cur.push(pt);
                }
            }
            1 => {
                if let Some(&(cx, cy, ex, ey)) = p4.get(i4) {
                    i4 += 1;
                    if let Some(&(sx, sy)) = cur.last() {
                        let chord = (ex - sx).hypot(ey - sy);
                        let steps = if chord > 12.0 { 4 } else if chord > 4.0 { 2 } else { 1 };
                        for s in 1..=steps {
                            let t = s as f32 / steps as f32;
                            let inv = 1.0 - t;
                            let qx = inv * inv * sx + 2.0 * inv * t * cx + t * t * ex;
                            let qy = inv * inv * sy + 2.0 * inv * t * cy + t * t * ey;
                            cur.push((qx, qy));
                        }
                    } else {
                        cur.push((ex, ey));
                    }
                }
            }
            _ => {}
        }
    }
    if !cur.is_empty() {
        subpaths.push(cur);
    }

    Some(DecodedTplStroke { width_gn, subpaths })
}

fn push_gn_stroke(
    page: &mut Page,
    pts_gn: &[(f32, f32)],
    dx: f32,
    dy: f32,
    sx: f32,
    sy: f32,
    tool: PenTool,
    color: RgbaColor,
    width_gn: f32,
) -> bool {
    if pts_gn.is_empty() {
        return false;
    }
    let scale = (sx + sy) * 0.5;
    let base_width_mm = (width_gn * scale).clamp(0.18, 25.0);
    let mut samples: Vec<StrokeSample> = Vec::with_capacity(pts_gn.len().max(2));
    for (idx, &(gx, gy)) in pts_gn.iter().enumerate() {
        let x = (gx + dx) * sx;
        let y = (gy + dy) * sy;
        if x.is_finite() && y.is_finite() {
            samples.push(StrokeSample {
                x,
                y,
                pressure: 0.65,
                tilt_x: 0.0,
                tilt_y: 0.0,
                timestamp_ms: idx as u64 * 4,
            });
        }
    }
    if samples.is_empty() {
        return false;
    }
    if samples.len() == 1 {
        let mut s2 = samples[0];
        s2.x += 0.05;
        samples.push(s2);
    }
    page.strokes.push(Stroke::new(tool, color, base_width_mm, samples));
    true
}

#[derive(Default)]
struct PageDecodeCounts {
    strokes: usize,
    text_boxes: usize,
    images: usize,
}

/// Decode a GoodNotes 6 `notes/<uuid>` file directly onto `page` (strokes, snapped shapes,
/// typed text boxes, and placed images), filtering out CRDT tombstones.
fn decode_note_markups(
    bytes: &[u8],
    page: &mut Page,
    gn_w: f32,
    gn_h: f32,
    att_lookup: &HashMap<String, String>,
    src: &mut Source,
    assets: &mut NotebookAssets,
    img_asset_cache: &mut HashMap<String, String>,
) -> PageDecodeCounts {
    let mut counts = PageDecodeCounts::default();
    if bytes.is_empty() {
        return counts;
    }
    let sx = page.width_mm / gn_w.max(1.0);
    let sy = page.height_mm / gn_h.max(1.0);
    let avg_scale = (sx + sy) * 0.5;

    let raw_msgs = parse_delimited_messages(bytes);
    let mut tombstones: HashSet<String> = HashSet::new();
    let mut objects: Vec<(u32, &[u8])> = Vec::new();

    for raw in raw_msgs {
        let Some(fs) = parse_pb_fields(raw) else { continue };
        if fs.len() > 1 {
            // CRDT header record: f1 = object UUID, f3 == 1 => tombstone (deleted/erased)
            if pb_get(&fs, 3).and_then(WireVal::as_u64) == Some(1)
                && let Some(uid) = pb_get(&fs, 1).and_then(WireVal::as_str)
            {
                tombstones.insert(uid.to_uppercase());
            }
        } else if let [(tag, WireVal::Bytes(payload))] = fs.as_slice()
            && matches!(*tag, 1 | 7 | 21)
        {
            objects.push((*tag, *payload));
        }
    }

    for (tag, payload) in objects {
        let Some(obj) = parse_pb_fields(payload) else { continue };
        let uid = pb_get(&obj, 1).and_then(WireVal::as_str).unwrap_or("").to_uppercase();
        if !uid.is_empty() && tombstones.contains(&uid) {
            continue;
        }

        match tag {
            // f7: Freehand stroke or snapped parametric shape (f9)
            // Note: f14 == 1 is present on live strokes in GoodNotes 6 (e.g. Chemieskript_RG_und_ChemGGW.goodnotes);
            // deleted/erased strokes are already filtered via CRDT `tombstones` above.
            7 => {
                let color = pb_get(&obj, 4)
                    .and_then(WireVal::as_bytes)
                    .map(pb_rgba)
                    .unwrap_or(RgbaColor { r: 20, g: 22, b: 26, a: 255 });
                let tool = if pb_get(&obj, 5).and_then(WireVal::as_u64) == Some(1) {
                    PenTool::Highlighter
                } else {
                    PenTool::BallpointPen
                };
                let (dx, dy) = pb_get(&obj, 6)
                    .and_then(WireVal::as_bytes)
                    .filter(|b| !b.is_empty())
                    .and_then(pb_xy)
                    .unwrap_or((0.0, 0.0));

                let mut added_any = false;
                if let Some(f2_raw) = pb_get(&obj, 2).and_then(WireVal::as_bytes)
                    && let Some(dec) = decompress_bv4(f2_raw)
                    && let Some(tpl) = decode_tpl_stroke(&dec)
                {
                    for sp in &tpl.subpaths {
                        if push_gn_stroke(page, sp, dx, dy, sx, sy, tool, color, tpl.width_gn) {
                            counts.strokes += 1;
                            added_any = true;
                        }
                    }
                }

                // Parametric snapped shapes (f9) when path was replaced by a clean geometric object
                if !added_any
                    && let Some(f9_bytes) = pb_get(&obj, 9).and_then(WireVal::as_bytes)
                    && !f9_bytes.is_empty()
                    && let Some(f9) = parse_pb_fields(f9_bytes)
                {
                    let w_gn = pb_get(&f9, 15).and_then(WireVal::as_f32).unwrap_or(2.0);
                    // f9.f1: straight line / polyline (repeated f1 points)
                    if let Some(poly_bytes) = pb_get(&f9, 1).and_then(WireVal::as_bytes)
                        && let Some(poly_fs) = parse_pb_fields(poly_bytes)
                    {
                        let pts: Vec<(f32, f32)> = poly_fs
                            .iter()
                            .filter(|(n, _)| *n == 1)
                            .filter_map(|(_, v)| v.as_bytes().and_then(pb_xy))
                            .collect();
                        if pts.len() >= 2 && push_gn_stroke(page, &pts, dx, dy, sx, sy, tool, color, w_gn) {
                            counts.strokes += 1;
                        }
                    } else if let Some(arc_bytes) = pb_get(&f9, 2).and_then(WireVal::as_bytes)
                        && let Some(arc_fs) = parse_pb_fields(arc_bytes)
                        && let (Some(p0), Some(pc), Some(p1)) = (
                            pb_get(&arc_fs, 1).and_then(WireVal::as_bytes).and_then(pb_xy),
                            pb_get(&arc_fs, 2).and_then(WireVal::as_bytes).and_then(pb_xy),
                            pb_get(&arc_fs, 3).and_then(WireVal::as_bytes).and_then(pb_xy),
                        )
                    {
                        // f9.f2: quadratic curved arc
                        let mut pts = Vec::with_capacity(17);
                        for s in 0..=16 {
                            let t = s as f32 / 16.0;
                            let inv = 1.0 - t;
                            pts.push((
                                inv * inv * p0.0 + 2.0 * inv * t * pc.0 + t * t * p1.0,
                                inv * inv * p0.1 + 2.0 * inv * t * pc.1 + t * t * p1.1,
                            ));
                        }
                        if push_gn_stroke(page, &pts, dx, dy, sx, sy, tool, color, w_gn) {
                            counts.strokes += 1;
                        }
                    } else if let Some(oval_bytes) = pb_get(&f9, 3).and_then(WireVal::as_bytes)
                        && let Some(oval_fs) = parse_pb_fields(oval_bytes)
                        && let (Some(tl), Some(sz)) = (
                            pb_get(&oval_fs, 1).and_then(WireVal::as_bytes).and_then(pb_xy),
                            pb_get(&oval_fs, 2).and_then(WireVal::as_bytes).and_then(pb_xy),
                        )
                    {
                        // f9.f3: ellipse / circle defined by top-left + width/height
                        let cx = tl.0 + sz.0 * 0.5;
                        let cy = tl.1 + sz.1 * 0.5;
                        let rx = sz.0.abs() * 0.5;
                        let ry = sz.1.abs() * 0.5;
                        if rx > 0.2 && ry > 0.2 {
                            let steps = 36usize;
                            let mut pts = Vec::with_capacity(steps + 1);
                            for s in 0..=steps {
                                let a = (s as f32 / steps as f32) * std::f32::consts::TAU;
                                pts.push((cx + rx * a.cos(), cy + ry * a.sin()));
                            }
                            if push_gn_stroke(page, &pts, dx, dy, sx, sy, tool, color, w_gn) {
                                counts.strokes += 1;
                            }
                        }
                    }
                }
            }

            // f21: Typed text box
            21 => {
                if pb_get(&obj, 4).and_then(WireVal::as_u64) == Some(1) {
                    continue;
                }
                let (px, py) = pb_get(&obj, 20)
                    .and_then(WireVal::as_bytes)
                    .and_then(parse_pb_fields)
                    .and_then(|f20| pb_get(&f20, 1))
                    .and_then(WireVal::as_bytes)
                    .and_then(pb_xy)
                    .unwrap_or((40.0, 40.0));
                let Some(f32_bytes) = pb_get(&obj, 32).and_then(WireVal::as_bytes) else { continue };
                let Some(f32_fs) = parse_pb_fields(f32_bytes) else { continue };
                let (bw, bh) = pb_get(&f32_fs, 2)
                    .and_then(WireVal::as_bytes)
                    .and_then(pb_xy)
                    .unwrap_or((300.0, 60.0));

                let mut font_sz_gn = 24.0_f32;
                let mut text_color = RgbaColor { r: 20, g: 22, b: 26, a: 255 };
                if let Some(f5_bytes) = pb_get(&f32_fs, 5).and_then(WireVal::as_bytes)
                    && let Some(f5_fs) = parse_pb_fields(f5_bytes)
                    && let Some(st_bytes) = pb_get(&f5_fs, 1).and_then(WireVal::as_bytes)
                    && let Some(st_fs) = parse_pb_fields(st_bytes)
                {
                    if let Some(fsz) = pb_get(&st_fs, 40).and_then(WireVal::as_f32)
                        && fsz > 2.0
                    {
                        font_sz_gn = fsz;
                    }
                    if let Some(col_b) = pb_get(&st_fs, 3).and_then(WireVal::as_bytes) {
                        text_color = pb_rgba(col_b);
                    }
                }

                let mut text = String::new();
                if let Some(f1_bytes) = pb_get(&f32_fs, 1).and_then(WireVal::as_bytes)
                    && let Some(f1_fs) = parse_pb_fields(f1_bytes)
                    && let Some(bv4_txt) = pb_get(&f1_fs, 2).and_then(WireVal::as_bytes)
                    && let Some(dec) = decompress_bv4(bv4_txt)
                    && let Some(runs) = parse_pb_fields(&dec)
                {
                    for (rf, rv) in runs {
                        if rf == 1
                            && let Some(rb) = rv.as_bytes()
                            && let Some(rfs) = parse_pb_fields(rb)
                            && let Some(s) = pb_get(&rfs, 1).and_then(WireVal::as_str)
                        {
                            text.push_str(s);
                        }
                    }
                }

                let clean = text.replace(['\u{2028}', '\u{2029}'], "\n");
                if !clean.trim().is_empty() {
                    let font_size_pt = (font_sz_gn * avg_scale / MM_PER_PT).clamp(7.0, 48.0);
                    page.text_boxes.push(TextBox {
                        id: uuid::Uuid::new_v4(),
                        x: (px * sx).clamp(-page.width_mm * 0.25, page.width_mm),
                        y: (py * sy).clamp(-page.height_mm * 0.25, page.height_mm),
                        width: (bw * sx).clamp(16.0, page.width_mm * 1.1),
                        height: (bh * sy).clamp(10.0, page.height_mm * 2.0),
                        text: clean,
                        font_size_pt,
                        color: text_color,
                        ..Default::default()
                    });
                    counts.text_boxes += 1;
                }
            }

            // f1: Placed image referencing `attachments/<uuid>`
            1 => {
                let Some(att_id) = pb_get(&obj, 4).and_then(WireVal::as_str) else { continue };
                let att_up = att_id.to_uppercase();
                let Some(rect_bytes) = pb_get(&obj, 2).and_then(WireVal::as_bytes) else { continue };
                let Some(rect_fs) = parse_pb_fields(rect_bytes) else { continue };
                let Some((ix, iy)) = pb_get(&rect_fs, 1).and_then(WireVal::as_bytes).and_then(pb_xy) else { continue };
                let Some((iw, ih)) = pb_get(&rect_fs, 2).and_then(WireVal::as_bytes).and_then(pb_xy) else { continue };
                if iw <= 1.0 || ih <= 1.0 {
                    continue;
                }

                let asset_key = if let Some(existing) = img_asset_cache.get(&att_up) {
                    existing.clone()
                } else {
                    let Some(entry_name) = att_lookup.get(&att_up) else { continue };
                    let Ok(img_bytes) = src.read(entry_name) else { continue };
                    let ext = match sniff(&img_bytes) {
                        Kind::Png => "png",
                        Kind::Jpeg => "jpg",
                        _ => continue,
                    };
                    let key = format!("img_{}.{ext}", att_up.to_lowercase());
                    assets.files.insert(key.clone(), img_bytes);
                    img_asset_cache.insert(att_up, key.clone());
                    key
                };

                page.images.push(PageImage {
                    id: uuid::Uuid::new_v4(),
                    asset_name: asset_key,
                    x: ix * sx,
                    y: iy * sy,
                    width: iw * sx,
                    height: ih * sy,
                    ..Default::default()
                });
                counts.images += 1;
            }

            _ => {}
        }
    }

    counts
}

/// Read PDF page dimensions `(width_mm, height_mm)` for every page using zero-copy `hayro`.
fn pdf_page_dims_mm(bytes: &[u8]) -> Vec<(f32, f32)> {
    let arc = Arc::new(bytes.to_vec());
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hayro::hayro_syntax::Pdf::new(arc).ok()
    }))
    .ok()
    .flatten();
    let Some(pdf) = parsed else { return Vec::new() };
    pdf.pages()
        .iter()
        .map(|p| {
            let (w_pt, h_pt) = p.render_dimensions();
            if w_pt.is_finite() && h_pt.is_finite() && w_pt > 1.0 && h_pt > 1.0 {
                (w_pt * MM_PER_PT, h_pt * MM_PER_PT)
            } else {
                (210.0, 297.0)
            }
        })
        .collect()
}

/// Build a NoteSys notebook from a GoodNotes package.
pub fn convert(path: &Path, title: &str) -> Result<Converted, String> {
    let mut src = Source::open(path)?;
    let entries = src.entries();
    let mut warnings = Vec::new();
    let mut assets = NotebookAssets::default();

    let page_files: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.name.starts_with("notes/") || e.name.contains("/notes/"))
        .collect();
    let non_empty_page_files = page_files.iter().filter(|e| e.size > 0).count();
    let attachments: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.name.starts_with("attachments/") || e.name.contains("/attachments/"))
        .collect();
    let search_files: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.name.starts_with("search/") || e.name.contains("/search/"))
        .collect();

    if let Some(thumb) = entries.iter().find(|e| e.name == "thumbnail.jpg" || e.name.ends_with("/thumbnail.jpg"))
        && let Ok(tbytes) = src.read(&thumb.name)
    {
        assets.files.insert("goodnotes_thumbnail.jpg".to_owned(), tbytes);
    }

    // Lookup maps: UPPERCASE UUID (with and without extension) -> ZIP entry name
    let mut note_lookup: HashMap<String, String> = HashMap::new();
    let mut ordered_note_entries: Vec<String> = Vec::new();
    for pf in &page_files {
        if pf.size > 0 {
            ordered_note_entries.push(pf.name.clone());
        }
        if let Some(stem) = pf.name.rsplit('/').next() {
            let up = stem.to_uppercase();
            note_lookup.insert(up.clone(), pf.name.clone());
            if let Some((base, _ext)) = up.rsplit_once('.') {
                note_lookup.entry(base.to_owned()).or_insert_with(|| pf.name.clone());
            }
        }
    }
    ordered_note_entries.sort();
    let mut att_lookup: HashMap<String, String> = HashMap::new();
    for a in &attachments {
        if let Some(stem) = a.name.rsplit('/').next() {
            att_lookup.insert(stem.to_uppercase(), a.name.clone());
        }
    }

    let mut total_strokes = 0usize;
    let mut total_text_boxes = 0usize;
    let mut total_images = 0usize;
    let mut pdf_pages = 0usize;
    let mut nb: Notebook;

    // ---- Fast, native GoodNotes 6 path: full event graph + multi-PDF + markups
    let event_graph = entries
        .iter()
        .find(|e| e.name == "index.events.pb" || e.name.ends_with("/index.events.pb"))
        .and_then(|e| src.read(&e.name).ok())
        .and_then(|b| parse_event_graph(&b));

    if let Some(graph) = event_graph {
        // Count how often each PDF attachment is referenced so the primary PDF gets `"source.pdf"`.
        let mut att_counts: HashMap<String, usize> = HashMap::new();
        for pg in &graph.pages {
            if let Some(pr) = graph.page_refs.get(&pg.ref_id)
                && !pr.attachment_id.is_empty()
            {
                *att_counts.entry(pr.attachment_id.clone()).or_insert(0) += 1;
            }
        }
        let primary_att = att_counts
            .iter()
            .max_by_key(|(_, c)| *c)
            .map(|(k, _)| k.clone());

        let mut pdf_asset_keys: HashMap<String, Option<String>> = HashMap::new();
        let mut pdf_dims_cache: HashMap<String, Vec<(f32, f32)>> = HashMap::new();

        for att_id in att_counts.keys() {
            let Some(entry_name) = att_lookup.get(att_id) else { continue };
            let Ok(bytes) = src.read(entry_name) else { continue };
            if sniff(&bytes) != Kind::Pdf {
                continue;
            }
            let dims = pdf_page_dims_mm(&bytes);
            let is_primary = primary_att.as_deref() == Some(att_id.as_str());
            let key = if is_primary {
                "source.pdf".to_owned()
            } else {
                format!("gn_pdf_{}.pdf", att_id.to_lowercase())
            };
            assets.files.insert(key.clone(), bytes);
            pdf_asset_keys.insert(att_id.clone(), if is_primary { None } else { Some(key) });
            pdf_dims_cache.insert(att_id.clone(), dims);
        }

        nb = Notebook::new(title, None, CoverStyle::NoCover, PaperSize::Custom, PaperTemplate::Blank, PaperTheme::White);
        nb.pages.clear();
        nb.is_pdf_document = !pdf_asset_keys.is_empty();

        let mut img_asset_cache: HashMap<String, String> = HashMap::new();
        for (pg_idx, pg) in graph.pages.iter().enumerate() {
            let mut page = Page::new(PaperSize::Custom, PaperTemplate::Blank, PaperTheme::White);
            let (gn_w, gn_h) = if let Some(pr) = graph.page_refs.get(&pg.ref_id) {
                let mut w_mm = (pr.gn_w / GN_UNITS_PER_MM).clamp(50.0, 1200.0);
                let mut h_mm = (pr.gn_h / GN_UNITS_PER_MM).clamp(50.0, 1600.0);
                if let Some(asset_opt) = pdf_asset_keys.get(&pr.attachment_id) {
                    let p_idx = pr.pdf_page_1based.saturating_sub(1);
                    if let Some(dims) = pdf_dims_cache.get(&pr.attachment_id)
                        && let Some(&(pw, ph)) = dims.get(p_idx)
                    {
                        if (pr.gn_w > pr.gn_h) != (pw > ph) {
                            w_mm = ph;
                            h_mm = pw;
                            page.rotation_deg = 90;
                        } else {
                            w_mm = pw;
                            h_mm = ph;
                        }
                    }
                    page.pdf_asset = asset_opt.clone();
                    page.pdf_page_index = Some(p_idx);
                    pdf_pages += 1;
                }
                page.width_mm = w_mm;
                page.height_mm = h_mm;
                (pr.gn_w, pr.gn_h)
            } else {
                page.width_mm = 210.0;
                page.height_mm = 297.0;
                (1090.0, 1543.0)
            };

            // Locate per-page markup file (`notes/<page_id + 1>` in GoodNotes 6, `notes/<page_id>`,
            // or positional fallback when a ZIP export re-keyed note filenames).
            let note_entry = uuid_plus_one(&pg.page_id)
                .and_then(|u| note_lookup.get(&u))
                .or_else(|| note_lookup.get(&pg.page_id))
                .or_else(|| ordered_note_entries.get(pg_idx))
                .cloned();
            if let Some(ref ne) = note_entry
                && let Ok(nbytes) = src.read(ne)
            {
                let c = decode_note_markups(
                    &nbytes,
                    &mut page,
                    gn_w,
                    gn_h,
                    &att_lookup,
                    &mut src,
                    &mut assets,
                    &mut img_asset_cache,
                );
                total_strokes += c.strokes;
                total_text_boxes += c.text_boxes;
                total_images += c.images;
            }
            nb.pages.push(page);
        }

        // Preserve any non-PDF/non-placed audio or binary attachments untouched.
        for a in &attachments {
            let Some(stem) = a.name.rsplit('/').next() else { continue };
            let up = stem.to_uppercase();
            if pdf_asset_keys.contains_key(&up) || img_asset_cache.contains_key(&up) {
                continue;
            }
            if a.size <= MAX_FILE
                && let Ok(bytes) = src.read(&a.name)
                && sniff(&bytes) == Kind::Other
            {
                assets.files.insert(format!("goodnotes_attachments/{stem}"), bytes);
            }
        }
    } else {
        // ---- Legacy / synthetic package fallback (no `index.events.pb`)
        let mut pdfs: Vec<(String, Vec<u8>)> = Vec::new();
        let mut images: Vec<(String, Vec<u8>, Kind)> = Vec::new();
        for a in &attachments {
            if a.size > MAX_FILE {
                warnings.push(format!("{} is larger than 1 GiB and was skipped.", a.name));
                continue;
            }
            let Ok(bytes) = src.read(&a.name) else {
                warnings.push(format!("{} could not be read.", a.name));
                continue;
            };
            match sniff(&bytes) {
                Kind::Pdf => pdfs.push((a.name.clone(), bytes)),
                k @ (Kind::Png | Kind::Jpeg) => images.push((a.name.clone(), bytes, k)),
                Kind::Other => {
                    assets.files.insert(
                        format!("goodnotes_attachments/{}", a.name.rsplit('/').next().unwrap_or(&a.name)),
                        bytes,
                    );
                }
            }
        }
        pdfs.sort_by_key(|p| std::cmp::Reverse(p.1.len()));

        if let Some((name, bytes)) = pdfs.first() {
            let tmp = tempfile::Builder::new().suffix(".pdf").tempfile().map_err(|e| e.to_string())?;
            fs::write(tmp.path(), bytes).map_err(|e| e.to_string())?;
            match crate::engine::pdf_io::import_pdf_file(tmp.path(), None, "Personal".into()) {
                Ok((mut n, a)) => {
                    pdf_pages = n.pages.len();
                    assets = merge_assets(a, assets);
                    // Decode any GoodNotes 5 / fallback per-page markups onto imported PDF pages
                    let mut img_asset_cache: HashMap<String, String> = HashMap::new();
                    for (idx, ne) in ordered_note_entries.iter().enumerate() {
                        if let Some(page) = n.pages.get_mut(idx)
                            && let Ok(nbytes) = src.read(ne)
                        {
                            let gn_w = (page.width_mm * GN_UNITS_PER_MM).max(100.0);
                            let gn_h = (page.height_mm * GN_UNITS_PER_MM).max(100.0);
                            let c = decode_note_markups(
                                &nbytes,
                                page,
                                gn_w,
                                gn_h,
                                &att_lookup,
                                &mut src,
                                &mut assets,
                                &mut img_asset_cache,
                            );
                            total_strokes += c.strokes;
                            total_text_boxes += c.text_boxes;
                            total_images += c.images;
                        }
                    }
                    nb = n;
                }
                Err(e) => {
                    warnings.push(format!(
                        "The PDF {name} could not be imported ({e}); the page structure was rebuilt as blank pages."
                    ));
                    nb = Notebook::new(title, None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
                }
            }
            for (extra, b) in pdfs.iter().skip(1) {
                assets.files.insert(
                    format!("goodnotes_attachments/{}", extra.rsplit('/').next().unwrap_or(extra)),
                    b.clone(),
                );
                warnings.push(format!(
                    "The document has another PDF ({extra}); it was kept inside the note but not shown as pages."
                ));
            }
            for (iname, b, _) in &images {
                assets.files.insert(
                    format!("goodnotes_attachments/{}", iname.rsplit('/').next().unwrap_or(iname)),
                    b.clone(),
                );
            }
            if !images.is_empty() {
                warnings.push(format!(
                    "{} picture(s) in the document could not be placed on pages (GoodNotes' page layout is not decoded) and were kept inside the note.",
                    images.len()
                ));
            }
        } else {
            nb = Notebook::new(title, None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
            nb.pages.clear();
            for (iname, b, kind) in &images {
                let Ok(dim) = image::load_from_memory(b).map(|i| (i.width() as f32, i.height() as f32)) else {
                    warnings.push(format!("{iname} is not a readable picture."));
                    continue;
                };
                let mut page = blank_a4();
                let w = page.width_mm;
                let key = format!("img_{}.{}", uuid::Uuid::new_v4(), if *kind == Kind::Png { "png" } else { "jpg" });
                assets.files.insert(key.clone(), b.clone());
                let h = (w * dim.1 / dim.0.max(1.0)).min(page.height_mm);
                page.images.push(PageImage {
                    asset_name: key,
                    x: 0.0,
                    y: 0.0,
                    width: h * dim.0 / dim.1.max(1.0),
                    height: h,
                    ..Default::default()
                });
                nb.pages.push(page);
            }
            if nb.pages.is_empty() {
                for _ in 0..page_files.len().max(1) {
                    nb.pages.push(blank_a4());
                }
                warnings.push(
                    "This document has no PDF or picture backgrounds; blank pages were created, one per page file."
                        .into(),
                );
            }
        }
    }

    nb.title = title.to_string();
    nb.default_template = PaperTemplate::Blank;

    // ---- readable text, kept searchable; raw index/page files kept inside the archive
    let mut text: Vec<String> = Vec::new();
    let mut raw_total = 0usize;
    for e in entries.iter().filter(|e| {
        e.name.ends_with("index.notes.pb")
            || e.name.ends_with("index.attachments.pb")
            || e.name.ends_with("index.search.pb")
            || page_files.iter().any(|p| p.name == e.name)
            || search_files.iter().any(|s| s.name == e.name)
    }) {
        let Ok(bytes) = src.read(&e.name) else { continue };
        for s in proto::strings(&bytes) {
            if !text.contains(&s) {
                text.push(s);
            }
        }
        if raw_total < 64 * 1024 * 1024 {
            raw_total += bytes.len();
            assets.files.insert(format!("goodnotes_raw/{}", e.name.replace('/', "__")), bytes);
        }
    }
    if let Some(first) = nb.pages.first_mut() {
        for (i, line) in text.iter().take(500).enumerate() {
            first.ocr_spans.push(OcrSpan {
                text: line.clone(),
                bounds: Aabb {
                    min_x: 10.0,
                    min_y: 10.0 + i as f32 * 0.01,
                    max_x: 200.0,
                    max_y: 14.0 + i as f32 * 0.01,
                },
                confidence: 0.0,
            });
        }
    }

    let total_decoded = total_strokes + total_text_boxes + total_images;
    if non_empty_page_files > 0 && total_decoded == 0 {
        warnings.push(format!(
            "Handwriting strokes in {} page file(s) were NOT converted: unrecognized GoodNotes stroke format. {} The original page files are kept inside the note.",
            non_empty_page_files,
            if pdf_pages > 0 { "The imported PDF pages and any text were kept." } else { "Pictures and any text were kept." }
        ));
    }

    Ok(Converted {
        notebook: nb,
        assets,
        warnings,
        #[cfg(test)]
        stats: Stats {
            page_files: page_files.len(),
            pdf_pages,
            strokes: total_strokes,
            text_boxes: total_text_boxes,
            images: total_images,
        },
    })
}

fn merge_assets(mut base: NotebookAssets, extra: NotebookAssets) -> NotebookAssets {
    for (k, v) in extra.files {
        if !base.files.contains_key(&k) {
            base.files.insert(k, v);
        }
    }
    base
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    /// A package shaped like a legacy GoodNotes layout without `index.events.pb`, with a real PDF.
    pub fn synthetic_package(dir: &Path, name: &str, with_pdf: bool) -> std::path::PathBuf {
        let path = dir.join(name);
        let f = fs::File::create(&path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let index = [
            super::super::proto::tests::field(1, b"Lecture 4: Thermodynamics"),
            super::super::proto::tests::field(2, b"page ordering block"),
        ]
        .concat();
        z.start_file("index.notes.pb", o).unwrap();
        z.write_all(&index).unwrap();
        for i in 0..2 {
            z.start_file(format!("notes/{}", uuid::Uuid::new_v4()), o).unwrap();
            z.write_all(
                &[
                    super::super::proto::tests::field(1, format!("handwritten label {i}").as_bytes()),
                    vec![0x08, 0x01, 0x10, 0x02],
                ]
                .concat(),
            )
            .unwrap();
        }
        if with_pdf {
            let mut nb = Notebook::new("src", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Dotted, PaperTheme::White);
            nb.pages.push(blank_a4());
            let p = dir.join("bg.pdf");
            crate::engine::pdf_io::export_pdf_layers(&p, &nb, &NotebookAssets::default(), &[0, 1], Default::default()).unwrap();
            z.start_file(format!("attachments/{}", uuid::Uuid::new_v4()), o).unwrap();
            z.write_all(&fs::read(&p).unwrap()).unwrap();
        }
        z.start_file("attachments/voice.m4a", o).unwrap();
        z.write_all(b"\x00\x00\x00\x18ftypM4A fake audio").unwrap();
        z.finish().unwrap();
        path
    }

    fn pb_varint(mut v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        while v >= 0x80 {
            out.push((v as u8 & 0x7f) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
        out
    }

    fn pb_f32(num: u64, val: f32) -> Vec<u8> {
        let mut out = pb_varint((num << 3) | 5);
        out.extend_from_slice(&val.to_le_bytes());
        out
    }

    fn pb_u64(num: u64, val: u64) -> Vec<u8> {
        let mut out = pb_varint((num << 3) | 0);
        out.extend_from_slice(&pb_varint(val));
        out
    }

    fn pb_delimited(msg: &[u8]) -> Vec<u8> {
        let mut out = pb_varint(msg.len() as u64);
        out.extend_from_slice(msg);
        out
    }

    fn wrap_bv4_raw(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(raw.len() + 12);
        out.extend_from_slice(b"bv4-");
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(raw);
        out.extend_from_slice(b"bv4$");
        out
    }

    fn build_tpl(width: f32, p0: (f32, f32), quad: (f32, f32, f32, f32)) -> Vec<u8> {
        let fmt = b"vuA(v)A(S(uu))A(S(uuuu))vA(f)\0";
        let mut body = Vec::new();
        body.extend_from_slice(&2u16.to_le_bytes());
        body.extend_from_slice(&width.to_le_bytes());
        body.extend_from_slice(&2u32.to_le_bytes()); // 2 cmds: moveTo + quadTo
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes()); // 1 p2
        body.extend_from_slice(&p0.0.to_le_bytes());
        body.extend_from_slice(&p0.1.to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes()); // 1 p4
        body.extend_from_slice(&quad.0.to_le_bytes());
        body.extend_from_slice(&quad.1.to_le_bytes());
        body.extend_from_slice(&quad.2.to_le_bytes());
        body.extend_from_slice(&quad.3.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes()); // tail_v
        body.extend_from_slice(&0u32.to_le_bytes()); // 0 f_arr
        let total = 8 + fmt.len() + body.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"tpl\0");
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(fmt);
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn uuid_plus_one_increments_128bit_uuid() {
        assert_eq!(
            uuid_plus_one("67DC3999-870E-4AC6-91A4-0C4E4F970D9D").as_deref(),
            Some("67DC3999-870E-4AC6-91A4-0C4E4F970D9E")
        );
    }

    #[test]
    fn bv4_decompresses_raw_and_lz4_blocks() {
        // Uncompressed bv4- frame
        let raw = wrap_bv4_raw(b"Hello GoodNotes 6!");
        assert_eq!(decompress_bv4(&raw).as_deref(), Some(&b"Hello GoodNotes 6!"[..]));
        // Real LZ4 bv41 block encoding "ABCDABCDABCD" (4 literals "ABCD" + match offset=4 len=8)
        let mut lz4 = Vec::new();
        lz4.extend_from_slice(b"bv41");
        lz4.extend_from_slice(&12u32.to_le_bytes()); // raw_len = 12
        let comp = [0x44u8, b'A', b'B', b'C', b'D', 0x04, 0x00]; // lit=4, match=4+4=8, off=4
        lz4.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        lz4.extend_from_slice(&comp);
        lz4.extend_from_slice(b"bv4$");
        assert_eq!(decompress_bv4(&lz4).as_deref(), Some(&b"ABCDABCDABCD"[..]));
    }

    #[test]
    fn goodnotes6_decodes_strokes_highlights_shapes_text_images_and_skips_tombstones() {
        use super::super::proto::tests::field;

        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("History.goodnotes");
        let mut z = zip::ZipWriter::new(fs::File::create(&pkg).unwrap());
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

        let att_pdf = "74057A4C-154F-4CBE-BDA0-6B6EB10F4DD3";
        let att_img = "E3F61D03-74E7-4277-A308-5D5A99A691B2";
        let ref_id = "14EB3F7F-BDC5-46AD-8EFB-3E5C46F6ADE7";
        let page_id = "2090602E-C6A4-43F1-8C5E-E75D086A83B8";
        let note_id = "2090602E-C6A4-43F1-8C5E-E75D086A83B9";

        // 1. Real 1-page PDF attachment + PNG attachment
        let nb_bg = Notebook::new("bg", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let bg_pdf = dir.path().join("bg.pdf");
        crate::engine::pdf_io::export_pdf_layers(&bg_pdf, &nb_bg, &NotebookAssets::default(), &[0], Default::default()).unwrap();
        z.start_file(format!("attachments/{att_pdf}"), o).unwrap();
        z.write_all(&fs::read(&bg_pdf).unwrap()).unwrap();

        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(32, 32, image::Rgba([20, 120, 220, 255])))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        z.start_file(format!("attachments/{att_img}"), o).unwrap();
        z.write_all(&png).unwrap();

        // 2. index.events.pb with f2 (background ref) + f54 (page entry)
        let f2_inner = [
            field(2, ref_id.as_bytes()),
            field(4, att_pdf.as_bytes()),
            pb_u64(5, 1),
            field(8, &[pb_f32(1, 1090.0), pb_f32(2, 1543.0)].concat()),
        ]
        .concat();
        let ev_f2 = [field(1, ref_id.as_bytes()), field(2, &f2_inner)].concat();

        let f54_inner = [
            field(2, page_id.as_bytes()),
            field(3, &field(1, ref_id.as_bytes())),
            field(4, &field(1, b"4B9Gw01")),
        ]
        .concat();
        let ev_f54 = [field(1, page_id.as_bytes()), field(54, &f54_inner)].concat();

        let mut events_bytes = pb_delimited(&ev_f2);
        events_bytes.extend_from_slice(&pb_delimited(&ev_f54));
        z.start_file("index.events.pb", o).unwrap();
        z.write_all(&events_bytes).unwrap();

        // 3. notes/<note_id>: 1 live yellow highlighter, 1 erased tombstone stroke, 1 snapped ellipse, 1 text box, 1 image
        let mut note_bytes = Vec::new();
        // Live highlighter stroke
        let hl_uid = "11111111-1111-1111-1111-111111111111";
        let hl_tpl = wrap_bv4_raw(&build_tpl(11.95, (100.0, 200.0), (200.0, 200.0, 300.0, 200.0)));
        let hl_color = [pb_f32(1, 1.0), pb_f32(2, 1.0), pb_f32(4, 0.5)].concat();
        let hl_obj = [
            field(1, hl_uid.as_bytes()),
            field(2, &hl_tpl),
            field(4, &hl_color),
            pb_u64(5, 1),
        ]
        .concat();
        note_bytes.extend_from_slice(&pb_delimited(&field(7, &hl_obj)));

        // Erased tombstone stroke (must be skipped!)
        let dead_uid = "22222222-2222-2222-2222-222222222222";
        let dead_hdr = [field(1, dead_uid.as_bytes()), pb_u64(3, 1)].concat();
        let dead_obj = [field(1, dead_uid.as_bytes()), field(2, &hl_tpl), pb_u64(14, 1)].concat();
        note_bytes.extend_from_slice(&pb_delimited(&dead_hdr));
        note_bytes.extend_from_slice(&pb_delimited(&field(7, &dead_obj)));

        // Snapped ellipse shape (f9.f3)
        let ell_uid = "33333333-3333-3333-3333-333333333333";
        let f9_oval = [
            field(1, &[pb_f32(1, 400.0), pb_f32(2, 500.0)].concat()),
            field(2, &[pb_f32(1, 120.0), pb_f32(2, 60.0)].concat()),
        ]
        .concat();
        let f9_msg = [field(3, &f9_oval), pb_f32(15, 1.9)].concat();
        let ell_obj = [
            field(1, ell_uid.as_bytes()),
            field(4, &pb_f32(4, 1.0)),
            field(9, &f9_msg),
        ]
        .concat();
        note_bytes.extend_from_slice(&pb_delimited(&field(7, &ell_obj)));

        // Typed text box (f21)
        let tb_uid = "44444444-4444-4444-4444-444444444444";
        let runs_pb = field(1, &field(1, "Erster Weltkrieg\u{2028}Notizen".as_bytes()));
        let tb_f32 = [
            field(1, &field(2, &wrap_bv4_raw(&runs_pb))),
            field(2, &[pb_f32(1, 500.0), pb_f32(2, 80.0)].concat()),
            field(5, &field(1, &pb_f32(40, 24.0))),
        ]
        .concat();
        let tb_obj = [
            field(1, tb_uid.as_bytes()),
            field(20, &field(1, &[pb_f32(1, 68.0), pb_f32(2, 74.0)].concat())),
            field(32, &tb_f32),
        ]
        .concat();
        note_bytes.extend_from_slice(&pb_delimited(&field(21, &tb_obj)));

        // Placed image (f1)
        let img_uid = "55555555-5555-5555-5555-555555555555";
        let img_rect = [
            field(1, &[pb_f32(1, 100.0), pb_f32(2, 300.0)].concat()),
            field(2, &[pb_f32(1, 200.0), pb_f32(2, 200.0)].concat()),
        ]
        .concat();
        let img_obj = [
            field(1, img_uid.as_bytes()),
            field(2, &img_rect),
            field(4, att_img.as_bytes()),
        ]
        .concat();
        note_bytes.extend_from_slice(&pb_delimited(&field(1, &img_obj)));

        z.start_file(format!("notes/{note_id}"), o).unwrap();
        z.write_all(&note_bytes).unwrap();
        z.finish().unwrap();

        let c = convert(&pkg, "History").unwrap();
        assert_eq!(c.notebook.pages.len(), 1);
        assert_eq!(c.stats.strokes, 2, "1 live highlighter + 1 snapped ellipse; tombstone skipped");
        assert_eq!(c.stats.text_boxes, 1);
        assert_eq!(c.stats.images, 1);
        assert!(c.warnings.is_empty(), "clean GoodNotes 6 import should have no warnings: {:?}", c.warnings);
        assert_eq!(c.notebook.pages[0].strokes[0].tool, PenTool::Highlighter);
        assert_eq!(c.notebook.pages[0].text_boxes[0].text, "Erster Weltkrieg\nNotizen");
        assert_eq!(c.notebook.pages[0].images.len(), 1);

        // Full .notesysnote round-trip verification
        let encoded = crate::model::archive::encode_notesysnote(&c.notebook, &c.assets).unwrap();
        let (decoded, dec_assets) = crate::model::archive::decode_notesysnote(&encoded).unwrap();
        assert_eq!(decoded.pages[0].strokes.len(), 2);
        assert_eq!(decoded.pages[0].text_boxes.len(), 1);
        assert_eq!(decoded.pages[0].images.len(), 1);
        assert!(dec_assets.files.contains_key("source.pdf"));
    }

    #[test]
    fn a_package_with_a_pdf_becomes_its_pages_and_keeps_everything_else() {
        let dir = tempfile::tempdir().unwrap();
        let p = synthetic_package(dir.path(), "Lecture 4.goodnotes", true);
        assert!(is_package(&p));
        let c = convert(&p, "Lecture 4").unwrap();
        assert_eq!(c.notebook.title, "Lecture 4");
        assert_eq!(c.notebook.pages.len(), 2, "one page per PDF page");
        assert_eq!(c.stats.pdf_pages, 2);
        assert_eq!(c.stats.page_files, 2);
        assert!(c.assets.files.keys().any(|k| k.starts_with("goodnotes_raw/notes__")), "raw page files are kept");
        assert!(c.assets.files.keys().any(|k| k == "goodnotes_attachments/voice.m4a"), "audio kept");
        let texts: Vec<&str> = c.notebook.pages[0].ocr_spans.iter().map(|s| s.text.as_str()).collect();
        assert!(texts.contains(&"Lecture 4: Thermodynamics") && texts.contains(&"handwritten label 0"), "{texts:?}");
        assert!(c.warnings.iter().any(|w| w.contains("NOT converted")), "the missing stroke decoding is reported: {:?}", c.warnings);
        // and it survives the new file format
        let bytes = crate::model::archive::encode_notesysnote(&c.notebook, &c.assets).unwrap();
        let (back, a) = crate::model::archive::decode_notesysnote(&bytes).unwrap();
        assert_eq!(back.pages.len(), 2);
        assert!(a.files.len() >= 3);
    }

    #[test]
    fn a_package_without_backgrounds_keeps_its_page_count() {
        let dir = tempfile::tempdir().unwrap();
        let p = synthetic_package(dir.path(), "x.goodnotes", false);
        let c = convert(&p, "x").unwrap();
        assert_eq!(c.notebook.pages.len(), 2);
        assert!(c.warnings.iter().any(|w| w.contains("blank pages")));
    }

    #[test]
    fn pictures_become_pages_when_there_is_no_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("pics.goodnotes");
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(40, 20, image::Rgba([200, 30, 30, 255])))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        z.start_file("index.notes.pb", o).unwrap();
        z.write_all(&[1, 2, 3]).unwrap();
        z.start_file("attachments/a.png", o).unwrap();
        z.write_all(&png).unwrap();
        z.finish().unwrap();
        let c = convert(&p, "pics").unwrap();
        assert_eq!(c.notebook.pages.len(), 1);
        assert_eq!(c.notebook.pages[0].images.len(), 1);
        assert!(c.assets.files.keys().any(|k| k.starts_with("img_")));
    }

    #[test]
    fn unpacked_folder_packages_and_non_packages_are_handled() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Mac.goodnotes");
        fs::create_dir_all(folder.join("notes")).unwrap();
        fs::write(folder.join("index.notes.pb"), super::super::proto::tests::field(1, b"Folder style package")).unwrap();
        fs::write(folder.join("notes/p1"), [9, 9]).unwrap();
        assert!(Source::open(&folder).is_ok());
        let c = convert(&folder, "Mac").unwrap();
        assert_eq!(c.notebook.pages.len(), 1);
        fs::write(
            dir.path().join("plain.zip"),
            b"PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        )
        .unwrap();
        assert!(!is_package(&dir.path().join("plain.zip")));
        assert!(convert(&dir.path().join("missing.goodnotes"), "m").is_err());
    }
}
