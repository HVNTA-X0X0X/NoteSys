//! Multi-format document import (.txt, .html, .rtf, .doc, .tif/.tiff, .png/.jpg/.docx/.pdf)
//! and export (PNG, JPEG, TIFF images + Markdown / Plain-Text Review summaries).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use image::ImageEncoder as _;
use uuid::Uuid;

use crate::engine::pdf_io::{ExportLayers, render_page_png};
use crate::engine::richtext::{CharStyle, char_len, encode_runs};
use crate::model::archive::{NotebookAssets, load_notes_archive};
use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageExportFormat {
    Jpeg,
    Tiff,
}

impl ImageExportFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Tiff => "tif",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG Image",
            Self::Tiff => "TIFF Image",
        }
    }
}

pub fn encode_image_bytes(img: &image::DynamicImage, fmt: ImageExportFormat) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match fmt {
        ImageExportFormat::Jpeg => {
            let rgb = img.to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
                .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
                .map_err(|e| e.to_string())?;
        }
        ImageExportFormat::Tiff => {
            let rgba = img.to_rgba8();
            image::codecs::tiff::TiffEncoder::new(std::io::Cursor::new(&mut out))
                .write_image(rgba.as_raw(), rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

pub fn export_pages_as_images(
    nb: &Notebook,
    assets: &NotebookAssets,
    indices: &[usize],
    width_px: u32,
    fmt: ImageExportFormat,
    layers: ExportLayers,
    out_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let stem: String = nb
        .title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let stem = if stem.is_empty() { "NoteSys" } else { &stem };
    let mut created = Vec::new();
    for &p_idx in indices {
        let png = render_page_png(nb, assets, p_idx, width_px, layers)?;
        let dyn_img = image::load_from_memory(&png).map_err(|e| e.to_string())?;
        let encoded = encode_image_bytes(&dyn_img, fmt)?;
        let path = out_dir.join(format!("{stem}_p{:03}.{}", p_idx + 1, fmt.ext()));
        std::fs::write(&path, encoded).map_err(|e| e.to_string())?;
        created.push(path);
    }
    Ok(created)
}

/// Export all text reviews (Highlight/Underline/Strikeout/Squiggly + Sticky Notes + Overrides +
/// Measurement captions + Annotation replies) as Markdown or clean plain text.
pub fn export_text_reviews(nb: &Notebook, markdown: bool) -> String {
    let mut out = String::new();
    if markdown {
        let _ = writeln!(out, "# {} — Text Reviews & Annotations\n", nb.title);
    } else {
        let _ = writeln!(out, "{} — Text Reviews & Annotations\n", nb.title);
    }
    for (p_idx, page) in nb.pages.iter().enumerate() {
        let has_any = !page.text_markups.is_empty()
            || !page.sticky_notes.is_empty()
            || !page.pdf_text_overrides.is_empty()
            || !page.measurements.is_empty();
        if !has_any {
            continue;
        }
        if markdown {
            let _ = writeln!(out, "## Page {}\n", p_idx + 1);
        } else {
            let _ = writeln!(out, "--- Page {} ---", p_idx + 1);
        }
        for tm in &page.text_markups {
            let prefix = if markdown { "- **" } else { "* " };
            let sep = if markdown { "**: " } else { ": " };
            let _ = write!(out, "{prefix}{}{sep}{}", tm.kind.label(), tm.text_excerpt.trim());
            if !tm.note.trim().is_empty() {
                let _ = write!(out, " (Note: {})", tm.note.trim());
            }
            out.push('\n');
            for r in &tm.replies {
                let _ = writeln!(out, "  - {}: {}", r.author, r.body);
            }
        }
        for ov in &page.pdf_text_overrides {
            let _ = writeln!(out, "- [Text Edit] {}", ov.replacement_text.trim());
        }
        for sn in &page.sticky_notes {
            let _ = writeln!(out, "- [Sticky Note] {}", sn.text.trim());
            for c in &sn.comments {
                let _ = writeln!(out, "  - {}: {}", c.author, c.body);
            }
        }
        for m in &page.measurements {
            let (_, cap) = crate::engine::measure::evaluate_measurement(page, m);
            let _ = writeln!(out, "- [Measure {}] {cap}", m.kind.label());
            for r in &m.replies {
                let _ = writeln!(out, "  - {}: {}", r.author, r.body);
            }
        }
        out.push('\n');
    }
    out
}

/// Strip HTML/XHTML tags cleanly into plain paragraphs & decode common HTML entities.
pub fn html_to_plain_text(html: &str) -> String {
    let mut cleaned = String::with_capacity(html.len());
    let lower = html.to_lowercase();
    let mut i = 0;
    let bytes = html.as_bytes();
    while i < bytes.len() {
        if lower[i..].starts_with("<script")
            && let Some(end) = lower[i..].find("</script>") {
                i += end + 9;
                continue;
            }
        if lower[i..].starts_with("<style")
            && let Some(end) = lower[i..].find("</style>") {
                i += end + 8;
                continue;
            }
        if bytes[i] == b'<'
            && let Some(rel) = html[i..].find('>') {
                let tag = lower[i + 1..i + rel].trim();
                let name = tag.split_whitespace().next().unwrap_or("");
                if matches!(name, "br" | "br/" | "/p" | "p" | "/div" | "/li" | "/tr" | "/h1" | "/h2" | "/h3" | "/h4" | "/h5" | "/h6") {
                    if !cleaned.ends_with('\n') {
                        cleaned.push('\n');
                    }
                } else if name == "li" {
                    cleaned.push_str("• ");
                }
                i += rel + 1;
                continue;
            }
        let Some(ch) = html[i..].chars().next() else { break };
        cleaned.push(ch);
        i += ch.len_utf8();
    }
    decode_html_entities(&cleaned).trim().to_string()
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

/// Group-aware RTF text extractor skipping metadata destinations (`fonttbl`, `colortbl`, `stylesheet`, `\*`).
pub fn rtf_to_plain_text(rtf: &str) -> String {
    let bytes = rtf.as_bytes();
    let mut i = 0usize;
    let mut skip_depth: Option<usize> = None;
    let mut depth = 0usize;
    let mut out = String::new();

    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                depth += 1;
                if skip_depth.is_none() && i + 2 < bytes.len() && bytes[i + 1] == b'\\' && bytes[i + 2] == b'*' {
                    skip_depth = Some(depth);
                }
                i += 1;
            }
            b'}' => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                match bytes[i] {
                    b'\\' | b'{' | b'}' => {
                        if skip_depth.is_none() {
                            out.push(bytes[i] as char);
                        }
                        i += 1;
                    }
                    b'\'' if i + 2 < bytes.len() => {
                        let hex = &rtf[i + 1..i + 3];
                        if skip_depth.is_none()
                            && let Ok(v) = u8::from_str_radix(hex, 16)
                        {
                            out.push(v as char);
                        }
                        i += 3;
                    }
                    b'\n' | b'\r' => {
                        if skip_depth.is_none() {
                            out.push('\n');
                        }
                        i += 1;
                    }
                    _ => {
                        let start = i;
                        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let word = &rtf[start..i];
                        let neg = if i < bytes.len() && bytes[i] == b'-' { i += 1; true } else { false };
                        let nstart = i;
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        let num: Option<i32> = if i > nstart {
                            rtf[nstart..i].parse::<i32>().ok().map(|n| if neg { -n } else { n })
                        } else {
                            None
                        };
                        if i < bytes.len() && bytes[i] == b' ' {
                            i += 1;
                        }
                        if matches!(word, "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "object") && skip_depth.is_none() {
                            skip_depth = Some(depth);
                        } else if skip_depth.is_none() {
                            match word {
                                "par" | "line" => out.push('\n'),
                                "tab" => out.push('\t'),
                                "emdash" => out.push('\u{2014}'),
                                "endash" => out.push('\u{2013}'),
                                "u" => {
                                    if let Some(code) = num
                                        && let Some(ch) = char::from_u32(code as u32)
                                    {
                                        out.push(ch);
                                        if i < bytes.len() && bytes[i] == b'?' {
                                            i += 1;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            c => {
                if skip_depth.is_none() {
                    let slice = &rtf[i..];
                    let ch = slice.chars().next().unwrap_or(c as char);
                    out.push(ch);
                    i += ch.len_utf8();
                } else {
                    i += 1;
                }
            }
        }
    }
    out.trim().to_string()
}

/// Extract readable paragraphs from legacy binary Word (`.doc`) OLE2 streams or plain fallback.
pub fn legacy_doc_to_plain_text(raw: &[u8]) -> String {
    if raw.starts_with(b"{\\rtf") {
        return rtf_to_plain_text(&String::from_utf8_lossy(raw));
    }
    if let Ok(text) = std::str::from_utf8(raw)
        && text.trim_start().starts_with('<')
    {
        return html_to_plain_text(text);
    }
    let mut best_runs: Vec<String> = Vec::new();
    // Try UTF-16LE runs first (typical Word 97-2003 Fib text stream)
    let mut cur = String::new();
    for ch in raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])) {
        if (0x20..=0x7E).contains(&ch) || ch == b'\r' as u16 || ch == b'\t' as u16 {
            cur.push(if ch == b'\r' as u16 { '\n' } else { ch as u8 as char });
        } else {
            let trimmed = cur.trim();
            if trimmed.len() >= 12
                && trimmed.chars().filter(|c| c.is_alphabetic()).count() >= 6
                && !trimmed.contains("Root Entry")
                && !trimmed.contains("WordDocument")
            {
                best_runs.push(trimmed.to_string());
            }
            cur.clear();
        }
    }
    if best_runs.is_empty() {
        let mut ascii = String::new();
        for &b in raw {
            if (0x20..=0x7E).contains(&b) || b == b'\r' || b == b'\n' || b == b'\t' {
                ascii.push(if b == b'\r' { '\n' } else { b as char });
            } else {
                let t = ascii.trim();
                if t.len() >= 12 && t.chars().filter(|c| c.is_alphabetic()).count() >= 6 && !t.contains("Microsoft Word") {
                    best_runs.push(t.to_string());
                }
                ascii.clear();
            }
        }
    }
    best_runs.join("\n\n")
}

fn flow_nb_from_text(title: &str, text: String, folder: Option<Uuid>, workspace: &str) -> Notebook {
    let mut nb = Notebook::new_text_document(title, folder);
    nb.workspace = workspace.to_string();
    let count = char_len(&text);
    nb.flow_text = text;
    nb.flow_attrs = encode_runs(&vec![CharStyle::default(); count]);
    nb.touch();
    nb
}

/// Unified multi-format importer supporting `.pdf`, `.notes`, images (incl. `.tif`/`.tiff`), `.docx`/`.pptx`, `.doc`, `.txt`, `.html`/`.htm`, `.rtf`.
pub fn import_any_document(
    path: &Path,
    folder: Option<Uuid>,
    workspace: &str,
) -> Result<(Notebook, NotebookAssets), String> {
    use crate::model::import_safety::{ImportKind, MAX_IMPORT_FILE_BYTES, validate_import_file};
    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if meta.len() > MAX_IMPORT_FILE_BYTES {
        return Err(format!("File {} exceeds 512 MiB import limit", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "pdf" => validate_import_file(path, ImportKind::Pdf, MAX_IMPORT_FILE_BYTES)?,
        "notes" | "docx" | "pptx" | "odt" | "epub" => validate_import_file(path, ImportKind::ZipArchive, MAX_IMPORT_FILE_BYTES)?,
        "png" => validate_import_file(path, ImportKind::Png, MAX_IMPORT_FILE_BYTES)?,
        "jpg" | "jpeg" => validate_import_file(path, ImportKind::Jpeg, MAX_IMPORT_FILE_BYTES)?,
        "tif" | "tiff" => validate_import_file(path, ImportKind::Tiff, MAX_IMPORT_FILE_BYTES)?,
        "bmp" => validate_import_file(path, ImportKind::Bmp, MAX_IMPORT_FILE_BYTES)?,
        "gif" => validate_import_file(path, ImportKind::Gif, MAX_IMPORT_FILE_BYTES)?,
        _ => {}
    }
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported Document")
        .to_string();

    match ext.as_str() {
        "pdf" => crate::engine::pdf_io::import_pdf_file(path, folder, workspace.to_string()),
        "notes" => {
            let (mut nb, assets) = load_notes_archive(path)?;
            nb.id = Uuid::new_v4();
            nb.folder_id = folder;
            nb.workspace = workspace.to_string();
            Ok((nb, assets))
        }
        "docx" | "pptx" => {
            let (mut nb, assets) = crate::engine::office::import_with_assets(path, ext == "docx", folder)?;
            nb.workspace = workspace.to_string();
            Ok((nb, assets))
        }
        "odt" | "epub" | "doc" | "xml" => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let (flat, wd) = match ext.as_str() {
                "odt" => crate::engine::wordcraft::import_odt(&bytes)?,
                "epub" => crate::engine::wordcraft_formats::import_epub(&bytes)?,
                "doc" => crate::engine::wordcraft_formats::import_doc_binary(&bytes).unwrap_or_else(|_| {
                    let text = legacy_doc_to_plain_text(&bytes);
                    (text, Default::default())
                }),
                _ => {
                    let s = String::from_utf8_lossy(&bytes);
                    crate::engine::wordcraft_formats::import_wordml2003(&s)?
                }
            };
            let mut nb = Notebook::new_text_document(title, folder);
            nb.workspace = workspace.to_string();
            nb.flow_text = flat;
            nb.flow_attrs.clear();
            nb.word_data = wd;
            Ok((nb, NotebookAssets::default()))
        }
        "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "gif" => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let orig_img = image::load_from_memory(&bytes).map_err(|e| format!("Image decode: {e}"))?;
            let orig_dims = (orig_img.width(), orig_img.height());
            let img = super::prepare_import_image(orig_img);
            let dims = (img.width(), img.height());
            let upscaled = dims != orig_dims;

            // Keep original JPEG/PNG untouched when unchanged, or pick the compact RGB/JPEG representation.
            let (ext_out, stored_bytes) = if !upscaled && matches!(ext.as_str(), "jpg" | "jpeg") {
                ("jpg", bytes)
            } else {
                let rgba = img.to_rgba8();
                let opaque = rgba.pixels().all(|p| p[3] == 255);
                if opaque {
                    let mut rgb = Vec::with_capacity((dims.0 * dims.1 * 3) as usize);
                    for p in rgba.pixels() {
                        rgb.extend_from_slice(&[p[0], p[1], p[2]]);
                    }
                    let mut best_png = Vec::new();
                    image::codecs::png::PngEncoder::new_with_quality(
                        &mut best_png,
                        image::codecs::png::CompressionType::Best,
                        image::codecs::png::FilterType::Adaptive,
                    )
                    .write_image(&rgb, dims.0, dims.1, image::ExtendedColorType::Rgb8)
                    .map_err(|e| e.to_string())?;

                    let mut jpg_buf = Vec::new();
                    let jpg_ok = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg_buf, 88)
                        .encode(&rgb, dims.0, dims.1, image::ExtendedColorType::Rgb8)
                        .is_ok();
                    if jpg_ok && jpg_buf.len() * 2 < best_png.len() {
                        ("jpg", jpg_buf)
                    } else if !upscaled && ext == "png" && bytes.len() <= best_png.len() {
                        ("png", bytes)
                    } else {
                        ("png", best_png)
                    }
                } else {
                    let mut best_png = Vec::new();
                    image::codecs::png::PngEncoder::new_with_quality(
                        &mut best_png,
                        image::codecs::png::CompressionType::Best,
                        image::codecs::png::FilterType::Adaptive,
                    )
                    .write_image(rgba.as_raw(), dims.0, dims.1, image::ExtendedColorType::Rgba8)
                    .map_err(|e| e.to_string())?;
                    if !upscaled && ext == "png" && bytes.len() <= best_png.len() {
                        ("png", bytes)
                    } else {
                        ("png", best_png)
                    }
                }
            };
            let mut nb = Notebook::new(title, folder, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
            nb.workspace = workspace.to_string();
            // The page is the picture itself, edge to edge: no paper, no margins.
            let asset_name = format!("img_{}.{ext_out}", Uuid::new_v4());
            nb.pages[0] = crate::model::document::Page::image_page(asset_name.clone(), dims.0 as f32, dims.1 as f32);
            let mut assets = NotebookAssets::default();
            assets.files.insert(asset_name, stored_bytes);
            Ok((nb, assets))
        }
        "inkside" => {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let nb = super::inkside::parse_inkside_to_notebook(&text, &title, folder, workspace);
            Ok((nb, NotebookAssets::default()))
        }
        "xopp" => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let (mut nb, assets) = super::xopp::import_xopp_bytes(&bytes, &title)?;
            nb.folder_id = folder;
            nb.workspace = workspace.to_string();
            Ok((nb, assets))
        }
        "md" | "markdown" => {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let mut note = super::knowledge_files::markdown_note(&title, &text, folder);
            note.workspace = workspace.to_owned();
            Ok((note, NotebookAssets::default()))
        }
        "csv" => {
            let database = super::knowledge_files::read_csv(path)?;
            let mut note = Notebook::new_text_document(title, folder);
            note.workspace = workspace.to_owned();
            note.databases.push(database);
            Ok((note, NotebookAssets::default()))
        }
        "xlsx" => {
            let mut note = Notebook::new_text_document(title, folder);
            note.workspace = workspace.to_owned();
            note.databases = super::knowledge_files::read_xlsx(path)?;
            Ok((note, NotebookAssets::default()))
        }
        "json" => {
            let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
            let data: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            let text = serde_json::to_string_pretty(&data).map_err(|error| error.to_string())?;
            Ok((flow_nb_from_text(&title, text, folder, workspace), NotebookAssets::default()))
        }
        "ppt" => Err("Legacy PowerPoint binary. Save it as .pptx before importing.".into()),
        "txt" => {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            Ok((flow_nb_from_text(&title, text, folder, workspace), NotebookAssets::default()))
        }
        "html" | "htm" => {
            let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let text = html_to_plain_text(&raw);
            Ok((flow_nb_from_text(&title, text, folder, workspace), NotebookAssets::default()))
        }
        "rtf" => {
            let raw = std::fs::read(path).map_err(|e| e.to_string())?;
            let text = rtf_to_plain_text(&String::from_utf8_lossy(&raw));
            Ok((flow_nb_from_text(&title, text, folder, workspace), NotebookAssets::default()))
        }
        _ => Err(format!("Unsupported format: .{ext}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ink::{RgbaColor, TextMarkup, TextMarkupKind};

    #[test]
    fn html_rtf_doc_txt_and_tiff_round_trip() {
        let dir = tempfile::tempdir().unwrap();

        let txt_p = dir.path().join("notes.txt");
        std::fs::write(&txt_p, "Plain line one\nLine two").unwrap();
        let (txt_nb, _) = import_any_document(&txt_p, None, "Default").unwrap();
        assert_eq!(txt_nb.flow_text, "Plain line one\nLine two");

        let html_p = dir.path().join("doc.html");
        std::fs::write(&html_p, "<html><head><style>p{}</style></head><body><h1>Title</h1><p>A &amp; B</p></body></html>").unwrap();
        let (html_nb, _) = import_any_document(&html_p, None, "Default").unwrap();
        assert!(html_nb.flow_text.contains("Title") && html_nb.flow_text.contains("A & B"));

        let rtf_p = dir.path().join("doc.rtf");
        std::fs::write(&rtf_p, r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}Hello {\b World}\par Second line}").unwrap();
        let (rtf_nb, _) = import_any_document(&rtf_p, None, "Default").unwrap();
        assert_eq!(rtf_nb.flow_text, "Hello World\nSecond line");

        // Legacy binary .doc UTF-16LE run extraction
        let doc_p = dir.path().join("legacy.doc");
        let mut raw = vec![0xD0, 0xCF, 0x11, 0xE0, 0x00, 0x00];
        for ch in "Legacy Document Clause".encode_utf16() {
            raw.extend_from_slice(&ch.to_le_bytes());
        }
        raw.extend_from_slice(&[0u8; 8]);
        std::fs::write(&doc_p, raw).unwrap();
        let (doc_nb, _) = import_any_document(&doc_p, None, "Default").unwrap();
        assert!(doc_nb.flow_text.contains("Legacy Document Clause"));

        // TIFF encode & re-import
        let tif_p = dir.path().join("scan.tif");
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64, 48, image::Rgba([20, 80, 160, 255])));
        let tif_bytes = encode_image_bytes(&img, ImageExportFormat::Tiff).unwrap();
        std::fs::write(&tif_p, &tif_bytes).unwrap();
        let (tif_nb, tif_assets) = import_any_document(&tif_p, None, "Default").unwrap();
        // A picture opens as a page that is just the picture: no paper, shaped like the picture (64 x 48).
        assert!(tif_nb.pages[0].images.is_empty());
        let key = tif_nb.pages[0].background_asset.clone().expect("the picture is the page");
        assert!(tif_assets.files.contains_key(&key));
        let (w, h) = tif_nb.pages[0].effective_dimensions_mm();
        assert!((w / h - 64.0 / 48.0).abs() < 0.01, "{w} x {h}");

        // Text reviews export
        let mut review_nb = Notebook::new("Rev", None, CoverStyle::Bright, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        review_nb.pages[0].text_markups.push(TextMarkup {
            id: Uuid::new_v4(),
            kind: TextMarkupKind::Highlight,
            quads_mm: vec![[10.0, 10.0, 40.0, 16.0]],
            color: RgbaColor::rgb(255, 220, 40),
            opacity: 0.4,
            text_excerpt: "Key Term".into(),
            note: "Verify definition".into(),
            author: String::new(),
            created_at: chrono::Utc::now(),
            replies: Vec::new(),
            layer_id: None,
            custom_fields: Default::default(),
        });
        let md = export_text_reviews(&review_nb, true);
        assert!(md.contains("Key Term") && md.contains("Verify definition"));
    }
}
