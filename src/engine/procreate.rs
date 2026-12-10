//! Procreate brush import.
//!
//! A `.brush` file is a ZIP holding one brush: `Brush.archive` (an `NSKeyedArchiver` binary plist
//! of the brush settings), an optional `Shape.png` (the stamp footprint) and `Grain.png` (the paper
//! texture). A `.brushset` is a ZIP of many such brushes, one folder per brush (named by UUID) plus
//! a `brushset.plist` giving their order. Both are converted into [`StampBrush`].
//!
//! Only the settings that matter to the stamp engine are mapped; everything else Procreate stores
//! (colour dynamics, blend modes, smudge and so on) is ignored on purpose. The textures are
//! shrunk on import so a library of brushes stays small.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde_json::Value as J;

use crate::engine::graphite::{Curve, StampBrush, Tex};

/// Longest side kept for imported paper grain and stamp shapes.
const GRAIN_MAX: u32 = 512;
const SHAPE_MAX: u32 = 256;

/// Why an import failed or skipped a brush.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportError {
    NotAZip,
    NotABrushFile,
    BadArchive(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::NotAZip => write!(f, "That file is not a Procreate brush (it is not a ZIP archive)."),
            ImportError::NotABrushFile => write!(f, "No brushes were found in that file."),
            ImportError::BadArchive(e) => write!(f, "The brush settings could not be read: {e}"),
        }
    }
}

// --------------------------------------------------------------------------------------------
// NSKeyedArchiver decoding
// --------------------------------------------------------------------------------------------

/// Decode an `NSKeyedArchiver` binary plist into plain JSON, following the object references.
pub fn decode_keyed_archive(bytes: &[u8]) -> Result<serde_json::Map<String, J>, ImportError> {
    let root = plist::Value::from_reader(Cursor::new(bytes)).map_err(|e| ImportError::BadArchive(e.to_string()))?;
    let dict = root.as_dictionary().ok_or_else(|| ImportError::BadArchive("not a dictionary".into()))?;
    let objects = dict.get("$objects").and_then(|v| v.as_array()).ok_or_else(|| ImportError::BadArchive("no $objects".into()))?;
    let top = dict.get("$top").and_then(|v| v.as_dictionary()).ok_or_else(|| ImportError::BadArchive("no $top".into()))?;
    let root_ref = top.get("root").or_else(|| top.values().next()).ok_or_else(|| ImportError::BadArchive("no root object".into()))?;
    match resolve(objects, root_ref, 0) {
        J::Object(m) => Ok(m),
        _ => Err(ImportError::BadArchive("root is not an object".into())),
    }
}

fn resolve(objects: &[plist::Value], v: &plist::Value, depth: usize) -> J {
    if depth > 24 {
        return J::Null;
    }
    use plist::Value as P;
    match v {
        P::Uid(u) => match objects.get(u.get() as usize) {
            Some(o) => resolve(objects, o, depth + 1),
            None => J::Null,
        },
        P::Dictionary(d) => {
            // NSDictionary: parallel key/object arrays.
            if let (Some(P::Array(keys)), Some(P::Array(vals))) = (d.get("NS.keys"), d.get("NS.objects")) {
                let mut m = serde_json::Map::new();
                for (k, val) in keys.iter().zip(vals) {
                    if let J::String(k) = resolve(objects, k, depth + 1) {
                        m.insert(k, resolve(objects, val, depth + 1));
                    }
                }
                return J::Object(m);
            }
            // NSArray / NSSet
            if let Some(P::Array(vals)) = d.get("NS.objects") {
                return J::Array(vals.iter().map(|x| resolve(objects, x, depth + 1)).collect());
            }
            // NSDate
            if let Some(t) = d.get("NS.time").and_then(|t| t.as_real()) {
                return serde_json::Number::from_f64(t).map(J::Number).unwrap_or(J::Null);
            }
            let mut m = serde_json::Map::new();
            for (k, val) in d.iter() {
                if k != "$class" {
                    m.insert(k.clone(), resolve(objects, val, depth + 1));
                }
            }
            J::Object(m)
        }
        P::Array(a) => J::Array(a.iter().map(|x| resolve(objects, x, depth + 1)).collect()),
        P::String(s) if s == "$null" => J::Null,
        P::String(s) => J::String(s.clone()),
        P::Boolean(b) => J::Bool(*b),
        P::Integer(i) => i.as_signed().map(|n| J::Number(n.into())).or_else(|| i.as_unsigned().map(|n| J::Number(n.into()))).unwrap_or(J::Null),
        P::Real(r) => serde_json::Number::from_f64(*r).map(J::Number).unwrap_or(J::Null),
        _ => J::Null,
    }
}

// --------------------------------------------------------------------------------------------
// Settings -> StampBrush
// --------------------------------------------------------------------------------------------

fn num(m: &serde_json::Map<String, J>, k: &str) -> Option<f32> {
    m.get(k).and_then(|v| v.as_f64()).map(|v| v as f32)
}

fn flag(m: &serde_json::Map<String, J>, k: &str) -> bool {
    m.get(k).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Parse `"{0.25, 0.5}"` into a point.
pub fn parse_point(s: &str) -> Option<(f32, f32)> {
    let inner = s.trim().trim_start_matches('{').trim_end_matches('}');
    let (a, b) = inner.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

fn curve(m: &serde_json::Map<String, J>, k: &str) -> Option<Curve> {
    let pts = m.get(k)?.get("points")?.as_array()?;
    let mut out: Vec<(f32, f32)> = pts.iter().filter_map(|p| p.as_str().and_then(parse_point)).collect();
    if out.len() < 2 {
        return None;
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(Curve(out))
}

/// Procreate's `maxSize` is the brush's default size in slider units, and it differs wildly:
/// about 0.16 for a pencil, 2 to 5 for decorative stamps, 16 for fill patterns. Only the ratio to a
/// pencil means anything. It is compressed (power 0.6) and bounded so a stamp brush is clearly
/// bigger than a pencil line without a pattern brush swallowing the page.
pub fn stamp_size_scale(max_size: f32) -> f32 {
    if max_size <= 1e-6 {
        return 1.0;
    }
    (max_size / 0.18).clamp(0.5, 40.0).powf(0.6)
}

/// Build a brush from decoded settings and (optional) texture files.
pub fn brush_from_settings(m: &serde_json::Map<String, J>, shape_png: Option<&[u8]>, grain_png: Option<&[u8]>) -> StampBrush {
    let name = m.get("name").and_then(|n| n.as_str()).unwrap_or("Imported brush").trim().to_string();
    let spacing = num(m, "plotSpacing").unwrap_or(0.05).max(0.0);

    // --- textures, shrunk for storage ---
    let shape = shape_png.and_then(|b| Tex::decode(b, SHAPE_MAX));
    let grain = grain_png.and_then(|b| Tex::decode(b, GRAIN_MAX));

    // Pressure dynamics. Procreate's min/max size are in slider units that differ per brush; only
    // their ratio means anything, and the user's chosen pen width stays the nominal size.
    let (min_size, max_size) = (num(m, "minSize").unwrap_or(0.0), num(m, "maxSize").unwrap_or(0.0));
    let size_floor = if max_size > 1e-6 { (min_size / max_size).clamp(0.0, 1.0) } else { 0.0 };
    let size_curve = curve(m, "dynamicsPressureSizeCurve").unwrap_or_else(Curve::identity);
    let paint_opacity = num(m, "paintOpacity").unwrap_or(1.0).clamp(0.05, 1.0);
    let max_opacity = num(m, "maxOpacity").unwrap_or(1.0).clamp(0.05, 1.0);
    let flow_curve = {
        let c = curve(m, "dynamicsPressureOpacityCurve").unwrap_or_else(Curve::identity);
        let k = paint_opacity.min(max_opacity);
        Curve(c.0.into_iter().map(|(x, y)| (x, y * k)).collect())
    };

    // Tapers: the Apple Pencil set applies when it is in use, which is the case for a pen.
    let pencil_taper = num(m, "pencilTaperSize").unwrap_or(0.0) > 0.0
        || num(m, "pencilTaperStartLength").unwrap_or(0.0) > 0.0
        || num(m, "pencilTaperEndLength").unwrap_or(0.0) > 0.0;
    let (t_size, t_start, t_end, t_opacity) = if pencil_taper {
        (num(m, "pencilTaperSize"), num(m, "pencilTaperStartLength"), num(m, "pencilTaperEndLength"), num(m, "pencilTaperOpacity"))
    } else {
        (num(m, "taperSize"), num(m, "taperStartLength"), num(m, "taperEndLength"), num(m, "taperOpacity"))
    };

    let grain_depth = if grain.is_some() { num(m, "grainDepth").unwrap_or(1.0).clamp(0.0, 1.0) } else { 0.0 };
    let has_shape = shape.is_some();

    // How much one stamp should deposit so that the brush builds to solid at the same rate however
    // tightly its stamps are spaced: overlaps per diameter drive it. Stamps with big gaps (dots,
    // decorative shapes) go fully opaque in one hit.
    let overlaps = 1.0 / spacing.max(0.02);
    let mut deposit = 1.0 - 0.08f32.powf(1.0 / (overlaps * 0.5).max(0.5));
    // A bitmap footprint that is mostly dark leaves little ink per stamp; make up for it.
    if let Some(s) = &shape {
        deposit *= (0.45 / s.mean().max(0.05)).clamp(1.0, 3.0);
    }
    let deposit = deposit.clamp(0.03, 1.0);

    // Hard-edged brushes (fineliners, stamps) vs soft ones: a brush with no grain and a tiny
    // spacing is a clean line.
    let hardness = if has_shape { 0.5 } else if grain.is_none() { 0.92 } else { 0.15 };

    let mut b = StampBrush {
        name,
        spacing,
        jitter: num(m, "plotJitter").unwrap_or(0.0).clamp(0.0, 4.0),
        scatter: num(m, "shapeScatter").unwrap_or(0.0).clamp(0.0, 4.0),
        size_curve,
        size_floor,
        flow_curve,
        speed_size: num(m, "dynamicsSpeedSize").unwrap_or(0.0).clamp(0.0, 1.0),
        tilt_gradation: num(m, "dynamicsTiltGradation").unwrap_or(0.0).clamp(0.0, 1.0),
        deposit,
        hardness,
        width_scale: (if grain.is_some() && !has_shape { 1.65 } else { 1.0 }) * stamp_size_scale(max_size),
        shape_rotation: num(m, "shapeRotation").unwrap_or(0.0) * std::f32::consts::TAU,
        shape_azimuth: flag(m, "shapeAzimuth"),
        shape_oriented: flag(m, "oriented"),
        shape_roundness: num(m, "shapeRoundness").unwrap_or(1.0).clamp(0.05, 4.0),
        shape_inverted: flag(m, "shapeInverted"),
        shape_randomise: flag(m, "shapeRandomise"),
        grain_scale: num(m, "textureScale").unwrap_or(0.2).clamp(0.02, 12.0),
        grain_depth,
        grain_fixed: num(m, "textureMovement").unwrap_or(1.0) >= 0.5,
        taper_size: t_size.unwrap_or(0.0).clamp(0.0, 1.0),
        taper_start: t_start.unwrap_or(0.0).clamp(0.0, 1.0),
        taper_end: t_end.unwrap_or(0.0).clamp(0.0, 1.0),
        taper_opacity: t_opacity.unwrap_or(0.0).clamp(0.0, 1.0),
        ..Default::default()
    };
    b.shape_png = shape.as_ref().map(|t| t.encode_png());
    b.grain_png = grain.as_ref().map(|t| t.encode_png());
    b.shape = shape.map(std::sync::Arc::new);
    b.grain = grain.map(std::sync::Arc::new);
    b
}

// --------------------------------------------------------------------------------------------
// File import
// --------------------------------------------------------------------------------------------

struct Entry {
    files: BTreeMap<String, Vec<u8>>,
}

fn read_zip(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, ImportError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| ImportError::NotAZip)?;
    const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
    let mut total_read = 0u64;
    let mut out = BTreeMap::new();
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|_| ImportError::NotAZip)?;
        if f.is_dir() {
            continue;
        }
        // Skip anything that could escape a directory, and the "Reset" copy Procreate keeps.
        let name = f.name().replace('\\', "/");
        if name.contains("..") || name.starts_with('/') || name.starts_with("Reset/") || name.contains("/Reset/") {
            continue;
        }
        // Only brush data is read; previews, signatures and author pictures are not needed.
        let keep = name.ends_with("Brush.archive") || name.ends_with("Shape.png") || name.ends_with("Grain.png") || name.ends_with("brushset.plist");
        if !keep {
            continue;
        }
        let remaining = MAX_TOTAL_BYTES.saturating_sub(total_read);
        let limit = MAX_ENTRY_BYTES.min(remaining);
        if limit == 0 {
            return Err(ImportError::NotAZip);
        }
        let mut buf = Vec::with_capacity(f.size().min(1024 * 1024) as usize);
        f.take(limit + 1).read_to_end(&mut buf).map_err(|_| ImportError::NotAZip)?;
        if buf.len() as u64 > limit {
            return Err(ImportError::NotAZip);
        }
        total_read = total_read.saturating_add(buf.len() as u64);
        out.insert(name, buf);
    }
    Ok(out)
}

fn entry_brush(e: &Entry, prefix: &str) -> Result<StampBrush, ImportError> {
    let archive = e.files.get(&format!("{prefix}Brush.archive")).ok_or(ImportError::NotABrushFile)?;
    let settings = decode_keyed_archive(archive)?;
    Ok(brush_from_settings(
        &settings,
        e.files.get(&format!("{prefix}Shape.png")).map(|v| v.as_slice()),
        e.files.get(&format!("{prefix}Grain.png")).map(|v| v.as_slice()),
    ))
}

/// Import every brush in a `.brush` or `.brushset` file. A brush that cannot be read is skipped,
/// and reported in the second list so the user can be told.
pub fn import_bytes(bytes: &[u8]) -> Result<(Vec<StampBrush>, Vec<String>), ImportError> {
    let files = read_zip(bytes)?;
    let entry = Entry { files };
    let mut brushes = Vec::new();
    let mut skipped = Vec::new();

    if entry.files.contains_key("Brush.archive") {
        brushes.push(entry_brush(&entry, "")?);
        return Ok((brushes, skipped));
    }

    // A brush set: folders named by UUID, ordered by brushset.plist when present.
    let mut folders: Vec<String> = entry
        .files
        .keys()
        .filter_map(|k| k.strip_suffix("/Brush.archive").map(|p| p.to_string()))
        .filter(|p| !p.contains('/'))
        .collect();
    if let Some(order) = entry.files.get("brushset.plist").and_then(|b| plist::Value::from_reader(Cursor::new(b)).ok())
        && let Some(list) = order.as_dictionary().and_then(|d| d.get("brushes")).and_then(|v| v.as_array()) {
            let ids: Vec<&str> = list.iter().filter_map(|v| v.as_string()).collect();
            folders.sort_by_key(|f| ids.iter().position(|i| i == f).unwrap_or(usize::MAX));
        }
    for f in folders {
        match entry_brush(&entry, &format!("{f}/")) {
            Ok(b) => brushes.push(b),
            Err(e) => skipped.push(format!("{f}: {e}")),
        }
    }
    if brushes.is_empty() {
        return Err(ImportError::NotABrushFile);
    }
    Ok((brushes, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::graphite::{rasterise, Sample};

    // Two real (small) Brush.archive files, kept as fixtures.
    const HB_ARCHIVE: &[u8] = include_bytes!("../../tests/fixtures/hb_pencil.archive");
    const ROUND_ARCHIVE: &[u8] = include_bytes!("../../tests/fixtures/paper_pencil_round.archive");

    fn line() -> Vec<Sample> {
        (0..90).map(|i| Sample { x: 5.0 + i as f32 * 0.4, y: 10.0 + (i as f32 * 0.15).sin() * 0.5, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, t_ms: i as u64 * 8 }).collect()
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(Cursor::new(&mut buf));
            for (n, b) in files {
                z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(b).unwrap();
            }
            z.finish().unwrap();
        }
        buf
    }

    #[test]
    fn parses_point_strings() {
        assert_eq!(parse_point("{0.630278, 1.000000}"), Some((0.630278, 1.0)));
        assert_eq!(parse_point("{ 0 , 1 }"), Some((0.0, 1.0)));
        assert_eq!(parse_point("nope"), None);
    }

    #[test]
    fn decodes_a_real_procreate_archive() {
        let m = decode_keyed_archive(HB_ARCHIVE).unwrap();
        assert_eq!(m["name"], "STAEDTLER Tradition HB Pencil");
        assert!((m["plotSpacing"].as_f64().unwrap() - 0.02886).abs() < 1e-4);
        let c = curve(&m, "dynamicsPressureOpacityCurve").unwrap();
        assert_eq!(c.0.len(), 2);
        assert!((c.0[0].1 - 0.0838).abs() < 1e-3 && (c.0[1].0 - 0.6303).abs() < 1e-3);
    }

    #[test]
    fn stamp_brushes_are_scaled_up_but_pencils_are_not() {
        assert!((stamp_size_scale(0.157) - 1.0).abs() < 0.2, "a pencil keeps its size");
        assert!(stamp_size_scale(2.1) > 3.0, "decorative stamps are bigger");
        assert!(stamp_size_scale(16.0) <= 40f32.powf(0.6) + 1e-3, "patterns are bounded");
        assert_eq!(stamp_size_scale(0.0), 1.0);
    }

    #[test]
    fn maps_settings_onto_the_brush() {
        let m = decode_keyed_archive(HB_ARCHIVE).unwrap();
        let b = brush_from_settings(&m, None, None);
        assert_eq!(b.name, "STAEDTLER Tradition HB Pencil");
        assert!((b.spacing - 0.0289).abs() < 1e-3);
        assert!((b.jitter - 0.1677).abs() < 1e-3);
        assert!((b.speed_size - 0.2913).abs() < 1e-3);
        assert!(b.size_floor > 0.0 && b.size_floor < 0.2, "min/max ratio: {}", b.size_floor);
        assert_eq!(b.grain_depth, 0.0, "no grain file means no grain gating");
        // Pencil taper set is used: this pencil tapers at the end only.
        assert!(b.taper_end > 0.9 && b.taper_start == 0.0);
    }

    #[test]
    fn imported_brush_with_textures_renders_a_grainy_stroke() {
        let grain = include_bytes!("../../assets/brushes/hb_grain.png");
        let m = decode_keyed_archive(ROUND_ARCHIVE).unwrap();
        let b = brush_from_settings(&m, None, Some(grain));
        assert!(b.grain.is_some() && b.grain_png.is_some());
        let r = rasterise(&line(), 0.7, [10, 10, 10], 255, &b, 8.0, 4).unwrap();
        assert!(r.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 100), "stroke is visible");
    }

    #[test]
    fn single_brush_file_is_imported() {
        let zip = zip_of(&[("Brush.archive", HB_ARCHIVE), ("Reset/Brush.archive", ROUND_ARCHIVE), ("QuickLook/Thumbnail.png", b"x")]);
        let (b, skipped) = import_bytes(&zip).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].name, "STAEDTLER Tradition HB Pencil", "the Reset copy must be ignored");
        assert!(skipped.is_empty());
    }

    #[test]
    fn brush_set_is_imported_in_listed_order_and_bad_entries_are_skipped() {
        let order = br#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>brushes</key><array><string>BBB</string><string>AAA</string></array></dict></plist>"#;
        let zip = zip_of(&[("brushset.plist", order), ("AAA/Brush.archive", HB_ARCHIVE), ("BBB/Brush.archive", ROUND_ARCHIVE), ("CCC/Brush.archive", b"garbage")]);
        let (b, skipped) = import_bytes(&zip).unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].name, "Paper Pencil Sorta Round");
        assert_eq!(b[1].name, "STAEDTLER Tradition HB Pencil");
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].starts_with("CCC"));
    }

    #[test]
    fn non_brush_files_fail_cleanly() {
        assert_eq!(import_bytes(b"not a zip").err().unwrap(), ImportError::NotAZip);
        let empty = zip_of(&[("readme.txt", b"hi")]);
        assert_eq!(import_bytes(&empty).err().unwrap(), ImportError::NotABrushFile);
    }

    #[test]
    fn path_traversal_entries_are_ignored() {
        let zip = zip_of(&[("../evil/Brush.archive", HB_ARCHIVE), ("/abs/Brush.archive", HB_ARCHIVE)]);
        assert_eq!(import_bytes(&zip).err().unwrap(), ImportError::NotABrushFile);
    }

    /// Imports the real files you uploaded and renders every brush onto a sheet:
    /// `BRUSH_FILES="a.brush:b.brushset" BRUSH_SHEET=out.png cargo test brush_sheet -- --ignored`
    #[test]
    #[ignore]
    fn brush_sheet() {
        let (Ok(files), Ok(out)) = (std::env::var("BRUSH_FILES"), std::env::var("BRUSH_SHEET")) else { return };
        let mut brushes = Vec::new();
        for f in files.split(':') {
            let (b, skipped) = import_bytes(&std::fs::read(f).unwrap()).unwrap();
            eprintln!("{f}: {} brushes, {} skipped", b.len(), skipped.len());
            brushes.extend(b);
        }
        let ppm = 8.0;
        let row = 11.0f32;
        let (w, h) = (1500usize, (brushes.len() as f32 * row * ppm) as usize + 40);
        let mut canvas = vec![255u8; w * h * 3];
        for (i, b) in brushes.iter().enumerate() {
            let y0 = 6.0 + i as f32 * row;
            let s: Vec<Sample> = (0..110).map(|k| Sample { x: 4.0 + k as f32 * 1.0, y: y0 + (k as f32 * 0.11).sin() * 2.0, pressure: 0.4 + 0.5 * ((k as f32 * 0.05).sin().abs()), tilt_x: 0.0, tilt_y: 0.0, t_ms: k as u64 * 8 }).collect();
            if let Some(r) = rasterise(&s, 0.8, [25, 30, 45], 255, b, ppm, 7 + i as u64) {
                for yy in 0..r.height {
                    for xx in 0..r.width {
                        let (cx, cy) = (r.origin_px.0 as i32 + xx as i32, r.origin_px.1 as i32 + yy as i32);
                        if cx < 0 || cy < 0 || cx >= w as i32 || cy >= h as i32 {
                            continue;
                        }
                        let p = &r.rgba[(yy * r.width + xx) * 4..][..4];
                        let a = p[3] as f32 / 255.0;
                        let o = (cy as usize * w + cx as usize) * 3;
                        for c in 0..3 {
                            canvas[o + c] = (canvas[o + c] as f32 * (1.0 - a) + p[c] as f32 * a) as u8;
                        }
                    }
                }
            }
            eprintln!("{:2} {}", i, b.name);
        }
        image::save_buffer(out, &canvas, w as u32, h as u32, image::ColorType::Rgb8).unwrap();
    }
}
