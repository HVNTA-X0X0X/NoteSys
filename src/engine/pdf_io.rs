use std::collections::BTreeMap;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::fs;
use std::path::Path;

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat, dictionary};

use crate::model::archive::NotebookAssets;
use crate::model::document::{
    CoverStyle, Notebook, OutlineItem, Page, PaperSize, PaperTemplate, PaperTheme, PdfLink,
    PdfTextSpan,
};
use crate::model::ink::{Aabb, PenTool, Stroke, VectorShape};

pub(super) const PT_PER_MM: f32 = 72.0 / 25.4;
const MM_PER_PT: f32 = 25.4 / 72.0;

/// Import a PDF document from disk, preserving native page dimensions, text layers,
/// nested PDF bookmarks (Outline), and interactive page-to-page `/Link` annotations.
pub fn import_pdf_file(
    path: &Path,
    folder_id: Option<uuid::Uuid>,
    workspace: String,
) -> Result<(Notebook, NotebookAssets), String> {
    import_pdf_file_with_progress(path, folder_id, workspace, |_, _| {})
}

pub fn import_pdf_file_with_progress(
    path: &Path,
    folder_id: Option<uuid::Uuid>,
    workspace: String,
    mut progress: impl FnMut(usize, usize),
) -> Result<(Notebook, NotebookAssets), String> {
    const MAX_PDF_IMPORT_BYTES: u64 = 512 * 1024 * 1024;
    if let Ok(meta) = fs::metadata(path)
        && meta.len() > MAX_PDF_IMPORT_BYTES
    {
        return Err("PDF exceeds 512 MiB safety limit.".to_owned());
    }
    let raw_bytes = std::sync::Arc::new(fs::read(path).map_err(|e| format!("Failed to read PDF: {e}"))?);

    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported PDF")
        .to_string();

    let mut nb = Notebook::new(
        title,
        folder_id,
        CoverStyle::NoCover,
        PaperSize::Custom,
        PaperTemplate::Blank,
        PaperTheme::White,
    );
    nb.workspace = workspace;
    nb.is_pdf_document = true;
    nb.pages.clear();

    let hayro_pdf = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hayro::hayro_syntax::Pdf::new(std::sync::Arc::clone(&raw_bytes)).ok()
    }))
    .ok()
    .flatten();

    // Fast path for large PDFs (> 8 MiB or > 80 pages): use zero-copy hayro page geometry
    // instead of loading the entire object graph into lopdf, keeping import & open instant.
    let hayro_page_count = hayro_pdf.as_ref().map_or(0, |p| p.pages().len());
    let fast_large_path = cfg!(not(test))
        && hayro_pdf.is_some()
        && (raw_bytes.len() > 2 * 1024 * 1024 || hayro_page_count > 32);

    if fast_large_path && let Some(ref hp) = hayro_pdf {
        let total = hp.pages().len();
        progress(0, total);
        for (idx, p) in hp.pages().iter().enumerate() {
            let (w_pt, h_pt) = p.render_dimensions();
            let (w_mm, h_mm) = if w_pt.is_finite() && h_pt.is_finite() && w_pt > 1.0 && h_pt > 1.0 {
                (w_pt * MM_PER_PT, h_pt * MM_PER_PT)
            } else {
                (210.0, 297.0)
            };
            let mut page = Page::new(PaperSize::Custom, PaperTemplate::Blank, PaperTheme::White);
            page.width_mm = w_mm;
            page.height_mm = h_mm;
            page.pdf_page_index = Some(idx);
            nb.pages.push(page);
            if idx + 1 == total || (idx + 1).is_multiple_of(16) {
                progress(idx + 1, total);
            }
        }
    } else {
        let doc = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Document::load_mem(&raw_bytes)))
            .map_err(|_| "PDF parser encountered a malformed structure.".to_owned())?
            .map_err(|e| format!("Invalid PDF file: {e}"))?;

        // Map PDF Page ObjectId -> 0-based page index for resolving internal links & outlines
        let pages_map: BTreeMap<u32, ObjectId> = doc.get_pages();
        let skip_eager_text = pages_map.len() > 12;
        let mut obj_to_index: BTreeMap<ObjectId, usize> = BTreeMap::new();
        for (idx, (&_page_num, &page_id)) in pages_map.iter().enumerate() {
            obj_to_index.insert(page_id, idx);
        }

        let named = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            named_destinations(&doc, &obj_to_index)
        }))
        .unwrap_or_default();
        progress(0, pages_map.len());
        for (idx, (&page_num, &page_id)) in pages_map.iter().enumerate() {
            let geometry = super::pdf_objects::Geometry::read(&doc, page_id)
                .ok_or_else(|| format!("Invalid dimensions on PDF page {page_num}"))?;
            let [w_pt, h_pt] = geometry.size;
            let (w_mm, h_mm) = if w_pt.is_finite() && h_pt.is_finite() && w_pt > 1.0 && h_pt > 1.0 {
                (w_pt * MM_PER_PT, h_pt * MM_PER_PT)
            } else {
                (210.0, 297.0)
            };

            let mut page = Page::new(PaperSize::Custom, PaperTemplate::Blank, PaperTheme::White);
            page.width_mm = w_mm;
            page.height_mm = h_mm;
            page.pdf_page_index = Some(idx);

            // For very large PDFs (>150 pages), skip eager per-page text extraction during import so
            // opening stays instant and memory stays bounded.
            let real_spans = if skip_eager_text {
                Vec::new()
            } else {
                hayro_pdf
                    .as_ref()
                    .and_then(|p| {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            super::pdf_text::extract_spans(p, idx, (w_mm, h_mm))
                        }))
                        .ok()
                    })
                    .unwrap_or_default()
            };
            if !real_spans.is_empty() {
                page.pdf_text_spans = std::sync::Arc::new(real_spans);
            } else if !skip_eager_text
                && let Ok(Ok(text)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    doc.extract_text(&[page_num])
                }))
            {
                let mut cursor_y = 18.0f32;
                let spans = std::sync::Arc::make_mut(&mut page.pdf_text_spans);
                for line in text.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        cursor_y += 4.5;
                        continue;
                    }
                    spans.push(PdfTextSpan {
                        x_mm: 16.0,
                        y_mm: cursor_y,
                        font_size_pt: 10.5,
                        text: trimmed.to_string(),
                        ..Default::default()
                    });
                    cursor_y += 5.4;
                }
            }

            // Extract interactive internal & external `/Link` annotations
            let links = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                extract_page_links(&doc, page_id, &geometry, &obj_to_index, &named)
            }))
            .unwrap_or_default();
            page.pdf_links = std::sync::Arc::new(links);

            nb.pages.push(page);
            progress(idx + 1, pages_map.len());
        }

        // Extract nested PDF bookmarks / Table of Contents
        nb.outline = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            extract_pdf_outline(&doc, &obj_to_index, &named)
        }))
        .unwrap_or_default();
        nb.layers = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            extract_pdf_ocgs(&doc)
        }))
        .unwrap_or_default();
        nb.active_layer_id = nb.layers.first().map(|l| l.id);
    }

    if nb.pages.is_empty() {
        nb.pages.push(Page::new(
            PaperSize::A4,
            PaperTemplate::Blank,
            PaperTheme::White,
        ));
    }

    let mut assets = NotebookAssets::default();
    assets.files.insert_arc("source.pdf".to_string(), raw_bytes);

    Ok((nb, assets))
}

fn extract_page_links(
    doc: &Document,
    page_id: ObjectId,
    geometry: &super::pdf_objects::Geometry,
    obj_to_index: &BTreeMap<ObjectId, usize>,
    named: &BTreeMap<Vec<u8>, usize>,
) -> Vec<PdfLink> {
    let mut links = Vec::new();
    let Ok(page_dict) = doc.get_dictionary(page_id) else {
        return links;
    };
    let Ok(annots_obj) = page_dict.get(b"Annots") else {
        return links;
    };
    let annots_arr = match annots_obj {
        Object::Array(a) => a.clone(),
        Object::Reference(r) => match doc.get_object(*r) {
            Ok(Object::Array(a)) => a.clone(),
            _ => return links,
        },
        _ => return links,
    };

    for item in annots_arr {
        let annot_dict = match item {
            Object::Dictionary(d) => d,
            Object::Reference(r) => match doc.get_dictionary(r) {
                Ok(d) => d.clone(),
                Err(_) => continue,
            },
            _ => continue,
        };

        let is_link = annot_dict
            .get(b"Subtype")
            .ok()
            .and_then(|o| o.as_name().ok())
            .map(|n| n == b"Link")
            .unwrap_or(false);
        if !is_link {
            continue;
        }

        let Some(rect) = annot_dict
            .get(b"Rect")
            .ok()
            .and_then(|o| o.as_array().ok())
            .and_then(|a| {
                if a.len() < 4 {
                    return None;
                }
                let f = |o: &Object| match o {
                    Object::Real(v) => *v,
                    Object::Integer(v) => *v as f32,
                    _ => 0.0,
                };
                let (x0, y0) = geometry.point_mm(f(&a[0]), f(&a[1]));
                let (x1, y1) = geometry.point_mm(f(&a[2]), f(&a[3]));
                Some(Aabb {
                    min_x: x0.min(x1),
                    min_y: y0.min(y1),
                    max_x: x0.max(x1),
                    max_y: y0.max(y1),
                })
            })
        else {
            continue;
        };

        let mut target_page = None;
        let mut external_uri = None;

        if let Ok(dest) = annot_dict.get(b"Dest") {
            target_page = resolve_dest_page(doc, dest, obj_to_index, named);
        }

        if let Ok(action_obj) = annot_dict.get(b"A") {
            let action_dict = match action_obj {
                Object::Dictionary(d) => Some(d),
                Object::Reference(r) => doc.get_dictionary(*r).ok(),
                _ => None,
            };
            if let Some(ad) = action_dict {
                if let Ok(d) = ad.get(b"D") {
                    target_page =
                        target_page.or_else(|| resolve_dest_page(doc, d, obj_to_index, named));
                }
                if let Ok(uri_obj) = ad.get(b"URI")
                    && let Ok(bytes) = uri_obj.as_str()
                {
                    external_uri = Some(String::from_utf8_lossy(bytes).to_string());
                }
            }
        }

        if target_page.is_some() || external_uri.is_some() {
            links.push(PdfLink {
                rect,
                target_page_index: target_page,
                external_uri,
            });
        }
    }

    links
}

fn named_destinations(
    doc: &Document,
    pages: &BTreeMap<ObjectId, usize>,
) -> BTreeMap<Vec<u8>, usize> {
    let mut result = BTreeMap::new();
    let Ok(cat) = doc.catalog() else {
        return result;
    };
    if let Ok(dict) = cat
        .get(b"Dests")
        .and_then(|o| doc.dereference(o))
        .and_then(|(_, o)| o.as_dict())
    {
        for (key, dest) in dict {
            if let Some(p) = resolve_dest_page(doc, dest, pages, &result) {
                result.insert(key.clone(), p);
            }
        }
    }
    let root = cat
        .get(b"Names")
        .and_then(|o| doc.dereference(o))
        .and_then(|(_, o)| o.as_dict())
        .and_then(|d| d.get(b"Dests"));
    let mut pending: Vec<_> = root.into_iter().collect();
    let mut seen = HashSet::default();
    while let Some(node) = pending.pop() {
        let Ok((id, object)) = doc.dereference(node) else {
            continue;
        };
        if id.is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let Ok(dict) = object.as_dict() else { continue };
        if let Ok(names) = dict
            .get(b"Names")
            .and_then(|o| doc.dereference(o))
            .and_then(|(_, o)| o.as_array())
        {
            for pair in names.as_chunks::<2>().0 {
                if let Ok(key) = pair[0].as_str()
                    && let Some(p) = resolve_dest_page(doc, &pair[1], pages, &result)
                {
                    result.insert(key.to_vec(), p);
                }
            }
        }
        if let Ok(kids) = dict.get(b"Kids").and_then(Object::as_array) {
            pending.extend(kids);
        }
    }
    result
}

fn resolve_dest_page(
    doc: &Document,
    dest: &Object,
    obj_to_index: &BTreeMap<ObjectId, usize>,
    named: &BTreeMap<Vec<u8>, usize>,
) -> Option<usize> {
    let mut value = doc.dereference(dest).ok()?.1;
    if let Object::Dictionary(dict) = value {
        value = doc.dereference(dict.get(b"D").ok()?).ok()?.1;
    }
    let arr = match value {
        Object::String(name, _) | Object::Name(name) => return named.get(name).copied(),
        Object::Array(a) => a,
        _ => return None,
    };
    match arr.first()? {
        Object::Reference(page_ref) => obj_to_index.get(page_ref).copied(),
        Object::Integer(i) => usize::try_from(*i).ok(),
        _ => None,
    }
}

fn decode_ocg_name(bytes: &[u8]) -> String {
    if bytes.starts_with(b"\xFE\xFF") && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).to_string()
    }
}

fn extract_pdf_ocgs(doc: &Document) -> Vec<crate::model::layers::DocLayer> {
    let Ok(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let Ok(oc_obj) = catalog.get(b"OCProperties") else {
        return Vec::new();
    };
    let oc_dict = match oc_obj {
        Object::Reference(id) => match doc.get_dictionary(*id) {
            Ok(d) => d,
            Err(_) => return Vec::new(),
        },
        Object::Dictionary(d) => d,
        _ => return Vec::new(),
    };
    let mut base_on = true;
    let mut on_ids: HashSet<ObjectId> = HashSet::default();
    let mut off_ids: HashSet<ObjectId> = HashSet::default();
    if let Ok(d_obj) = oc_dict.get(b"D") {
        let d_dict = match d_obj {
            Object::Reference(id) => doc.get_dictionary(*id).ok(),
            Object::Dictionary(d) => Some(d),
            _ => None,
        };
        if let Some(d) = d_dict {
            if let Ok(bs) = d.get(b"BaseState").and_then(|o| o.as_name()) {
                base_on = bs != b"OFF";
            }
            if let Ok(arr) = d.get(b"ON").and_then(|o| o.as_array()) {
                for item in arr {
                    if let Ok(id) = item.as_reference() {
                        on_ids.insert(id);
                    }
                }
            }
            if let Ok(arr) = d.get(b"OFF").and_then(|o| o.as_array()) {
                for item in arr {
                    if let Ok(id) = item.as_reference() {
                        off_ids.insert(id);
                    }
                }
            }
        }
    }
    let Ok(ocgs_arr) = oc_dict.get(b"OCGs").and_then(|o| o.as_array()) else {
        return Vec::new();
    };
    let mut layers = Vec::new();
    for item in ocgs_arr {
        if let Ok(id) = item.as_reference()
            && let Ok(dict) = doc.get_dictionary(id)
        {
            let name = dict
                .get(b"Name")
                .ok()
                .and_then(|o| o.as_str().ok())
                .map(decode_ocg_name)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Layer {}", layers.len() + 1));
            let visible = if off_ids.contains(&id) {
                false
            } else if on_ids.contains(&id) {
                true
            } else {
                base_on
            };
            let mut layer = crate::model::layers::DocLayer::new(name);
            layer.visible = visible;
            layers.push(layer);
        }
    }
    layers
}

fn extract_pdf_outline(
    doc: &Document,
    obj_to_index: &BTreeMap<ObjectId, usize>,
    named: &BTreeMap<Vec<u8>, usize>,
) -> Vec<OutlineItem> {
    let Ok(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let Ok(outlines_ref) = catalog.get(b"Outlines").and_then(Object::as_reference) else {
        return Vec::new();
    };
    let Ok(outlines_dict) = doc.get_dictionary(outlines_ref) else {
        return Vec::new();
    };
    let Ok(first_ref) = outlines_dict.get(b"First").and_then(Object::as_reference) else {
        return Vec::new();
    };
    walk_outline_siblings(doc, first_ref, obj_to_index, named, 0)
}

fn walk_outline_siblings(
    doc: &Document,
    first: ObjectId,
    obj_to_index: &BTreeMap<ObjectId, usize>,
    named: &BTreeMap<Vec<u8>, usize>,
    depth: usize,
) -> Vec<OutlineItem> {
    if depth > 6 {
        return Vec::new();
    }
    let mut items = Vec::new();
    let mut current = Some(first);
    let mut guard = 0usize;

    while let Some(id) = current {
        guard += 1;
        if guard > 500 {
            break;
        }
        let Ok(dict) = doc.get_dictionary(id) else {
            break;
        };
        let title = dict
            .get(b"Title")
            .ok()
            .and_then(|o| o.as_str().ok())
            .map(|b| String::from_utf8_lossy(b).to_string())
            .unwrap_or_else(|| "Section".to_string());

        let mut page_index = 0usize;
        if let Ok(dest) = dict.get(b"Dest")
            && let Some(p) = resolve_dest_page(doc, dest, obj_to_index, named)
        {
            page_index = p;
        } else if let Ok(action_obj) = dict.get(b"A") {
            let ad = match action_obj {
                Object::Dictionary(d) => Some(d),
                Object::Reference(r) => doc.get_dictionary(*r).ok(),
                _ => None,
            };
            if let Some(d) = ad
                && let Ok(dest) = d.get(b"D")
                && let Some(p) = resolve_dest_page(doc, dest, obj_to_index, named)
            {
                page_index = p;
            }
        }

        let children = dict
            .get(b"First")
            .ok()
            .and_then(|o| o.as_reference().ok())
            .map(|c| walk_outline_siblings(doc, c, obj_to_index, named, depth + 1))
            .unwrap_or_default();

        items.push(OutlineItem {
            title,
            page_index,
            children,
        });

        current = dict.get(b"Next").ok().and_then(|o| o.as_reference().ok());
    }

    items
}

/// Export selected pages of a notebook to a standard, watermark-free **Vector PDF**.
/// Every stroke is emitted as smooth cubic Bezier PDF curves (`c` operator), preserving infinite sharpness.
pub fn export_notebook_to_pdf(
    path: &Path,
    nb: &Notebook,
    assets: &NotebookAssets,
    page_indices: &[usize],
) -> Result<(), String> {
    export_pdf_layers(path, nb, assets, page_indices, ExportLayers::default())
}

/// How hard embedded pictures are squeezed when exporting a PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PdfQuality {
    /// Pictures are stored as they are (lossless).
    Original,
    /// Long edge at most 2000 px, JPEG 82: a big saving, no visible change on a tablet.
    #[default]
    Balanced,
    /// Long edge at most 1200 px, JPEG 62: the smallest file, for e-mail and uploads.
    Small,
}

impl PdfQuality {
    /// (longest picture edge in px, JPEG quality); `None` keeps pictures lossless.
    fn limits(self) -> Option<(u32, u8)> {
        match self {
            Self::Original => None,
            Self::Balanced => Some((2000, 82)),
            Self::Small => Some((1200, 62)),
        }
    }
}

/// Shrink and re-encode one picture for the chosen quality. Returns `(width, height, rgb, jpeg)`:
/// `jpeg` is `Some` when the pixels were compressed to JPEG (only for pictures without transparency).
pub fn squeeze_image(rgba: image::RgbaImage, quality: PdfQuality) -> (u32, u32, image::RgbaImage, Option<Vec<u8>>) {
    let Some((max_edge, q)) = quality.limits() else {
        let (w, h) = rgba.dimensions();
        return (w, h, rgba, None);
    };
    let (w, h) = rgba.dimensions();
    let rgba = if w.max(h) > max_edge {
        let k = max_edge as f32 / w.max(h) as f32;
        image::imageops::resize(&rgba, ((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        rgba
    };
    let (w, h) = rgba.dimensions();
    let raw = rgba.as_raw();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in raw.as_chunks::<4>().0 {
        if px[3] < 255 {
            return (w, h, rgba, None);
        }
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
    match image::ImageEncoder::write_image(enc, &rgb, w, h, image::ExtendedColorType::Rgb8) {
        Ok(()) => (w, h, rgba, Some(out)),
        Err(_) => (w, h, rgba, None),
    }
}

fn flate_compress(raw: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(raw).ok()?;
    enc.finish().ok()
}

/// Checks if raw image bytes are already a baseline 8-bit 3-component RGB JPEG within limits.
fn baseline_rgb_jpeg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 16 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if i + 2 > bytes.len() {
            return None;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            return None;
        }
        if marker == 0xC0 && seg_len >= 8 {
            let precision = bytes[i + 2];
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let comps = bytes[i + 7];
            if precision == 8 && comps == 3 && w > 0 && h > 0 {
                return Some((w, h));
            }
            return None;
        }
        if (0xC1..=0xC3).contains(&marker) || (0xC5..=0xCF).contains(&marker) {
            return None;
        }
        i += seg_len;
    }
    None
}

fn content_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[derive(Debug, Clone, Copy)]
pub struct ExportLayers {
    pub background: bool,
    pub annotations: bool,
    pub searchable_ink: bool,
    pub quality: PdfQuality,
}

impl Default for ExportLayers {
    fn default() -> Self {
        Self { background: true, annotations: true, searchable_ink: false, quality: PdfQuality::default() }
    }
}

pub fn export_pdf_layers(path: &Path, nb: &Notebook, assets: &NotebookAssets, page_indices: &[usize], layers: ExportLayers) -> Result<(), String> {
    let bytes = export_pdf_layers_to_bytes(nb, assets, page_indices, layers)?;
    fs::write(path, bytes).map_err(|e| format!("Failed to export PDF: {e}"))?;
    Ok(())
}

pub fn export_pdf_layers_to_bytes(nb: &Notebook, assets: &NotebookAssets, page_indices: &[usize], layers: ExportLayers) -> Result<Vec<u8>, String> {
    let mut doc = Document::with_version(if nb.layers.is_empty() { "1.4" } else { "1.5" });
    let pages_id = doc.new_object_id();
    let mut xobj_dedup: HashMap<(u64, usize, u8), lopdf::ObjectId> = HashMap::default();
    let mut ocg_tags: HashMap<uuid::Uuid, String> = HashMap::default();
    let mut ocg_props = Dictionary::new();
    let mut ocg_all_refs: Vec<Object> = Vec::new();
    let mut ocg_on_refs: Vec<Object> = Vec::new();
    let mut ocg_off_refs: Vec<Object> = Vec::new();
    for (i, layer) in nb.layers.iter().enumerate() {
        let ocg_id = doc.add_object(dictionary! {
            "Type" => "OCG",
            "Name" => Object::string_literal(layer.name.as_bytes()),
        });
        let tag = format!("OC{i}");
        ocg_props.set(tag.as_bytes().to_vec(), Object::Reference(ocg_id));
        ocg_tags.insert(layer.id, tag);
        let obj_ref = Object::Reference(ocg_id);
        ocg_all_refs.push(obj_ref.clone());
        let vis = if let Some(fid) = nb.focus_layer_id {
            layer.id == fid
        } else {
            layer.visible
        };
        if vis {
            ocg_on_refs.push(obj_ref);
        } else {
            ocg_off_refs.push(obj_ref);
        }
    }

    let font_regular_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Font".to_vec())),
        ("Subtype", Object::Name(b"Type1".to_vec())),
        ("BaseFont", Object::Name(b"Helvetica".to_vec())),
    ]));
    let font_bold_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Font".to_vec())),
        ("Subtype", Object::Name(b"Type1".to_vec())),
        ("BaseFont", Object::Name(b"Helvetica-Bold".to_vec())),
    ]));

    // Translucent ExtGState for Highlighter underlay (~36% opacity)
    let gs_hl_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"ExtGState".to_vec())),
        ("CA", Object::Real(0.36)),
        ("ca", Object::Real(0.36)),
    ]));
    let gs_opaque_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"ExtGState".to_vec())),
        ("CA", Object::Real(1.0)),
        ("ca", Object::Real(1.0)),
    ]));

    let gs_fill_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"ExtGState".to_vec())),
        ("CA", Object::Real(1.0)),
        ("ca", Object::Real(0.19)),
    ]));

    let base_resources = Dictionary::from_iter(vec![
        (
            "Font",
            Object::Dictionary(Dictionary::from_iter(vec![
                ("F1", Object::Reference(font_regular_id)),
                ("F2", Object::Reference(font_bold_id)),
            ])),
        ),
        (
            "ExtGState",
            Object::Dictionary(Dictionary::from_iter(vec![
                ("GS_HL", Object::Reference(gs_hl_id)),
                ("GS_OP", Object::Reference(gs_opaque_id)),
                ("GS_FILL", Object::Reference(gs_fill_id)),
            ])),
        ),
    ]);
    let mut sources = super::pdf_objects::SourceForms::default();
    let needed = page_indices
        .iter()
        .filter_map(|&i| nb.pages.get(i))
        .filter_map(|p| {
            Some((
                p.pdf_asset.clone().unwrap_or_else(|| "source.pdf".into()),
                p.pdf_page_index?,
            ))
        })
        .collect();
    let mut ids = BTreeMap::new();
    for &i in page_indices {
        ids.entry(i).or_insert_with(|| doc.new_object_id());
    }
    let mut page_refs: Vec<Object> = Vec::new();
    for &idx in page_indices {
        let Some(page) = nb.pages.get(idx) else {
            continue;
        };
        let mut page = std::borrow::Cow::Borrowed(page);
        if !layers.annotations {
            page.to_mut().clear_annotations();
        }
        if !layers.background {
            let page = page.to_mut();
            page.template = PaperTemplate::Blank;
            page.theme = PaperTheme::White;
            page.background_asset = None;
            page.pdf_page_index = None;
            page.pdf_links = std::sync::Arc::new(Vec::new());
        }
        let page = page.as_ref();
        let (w_mm, h_mm) = page.effective_dimensions_mm();
        let w_pt = w_mm * PT_PER_MM;
        let h_pt = h_mm * PT_PER_MM;

        let mut ops: Vec<Operation> = Vec::new();

        // 1. Paper background fill
        let bg = page.margin_fill.unwrap_or_else(|| page.theme.bg_color());
        ops.push(Operation::new("rg", rgb_operands(bg.r, bg.g, bg.b)));
        ops.push(Operation::new(
            "re",
            vec![0.0.into(), 0.0.into(), w_pt.into(), h_pt.into()],
        ));
        ops.push(Operation::new("f", vec![]));

        // Watermarks placed BELOW content
        for wm in &page.watermarks {
            if !wm.above_content {
                emit_watermark_pdf(&mut ops, wm, w_pt, h_pt);
            }
        }

        // 2. Paper template vector geometry
        emit_template_ops(&mut ops, page, w_mm, h_mm, h_pt);

        let mut resources = base_resources.clone();
        let mut objects = Dictionary::new();
        if let Some(form) = sources.get(&mut doc, page, assets, &needed)? {
            objects.set("Background", form);
            // A turned page: the source page is drawn through the matching quarter-turn matrix.
            let (w0, h0) = (page.width_mm * PT_PER_MM, page.height_mm * PT_PER_MM);
            let turn: Option<[f32; 6]> = match page.rotation_deg % 360 {
                90 => Some([0.0, -1.0, 1.0, 0.0, 0.0, w0]),
                180 => Some([-1.0, 0.0, 0.0, -1.0, w0, h0]),
                270 => Some([0.0, 1.0, -1.0, 0.0, h0, 0.0]),
                _ => None,
            };
            if let Some(m) = turn {
                ops.push(Operation::new("q", vec![]));
                ops.push(Operation::new("cm", m.iter().map(|v| Object::from(*v)).collect()));
            }
            ops.push(Operation::new(
                "Do",
                vec![Object::Name(b"Background".to_vec())],
            ));
            if turn.is_some() {
                ops.push(Operation::new("Q", vec![]));
            }
        }
        let paper = page
            .background_asset
            .as_ref()
            .map(|key| crate::model::ink::PageImage {
                id: page.id,
                asset_name: key.clone(),
                // Unrotated size, centred on the turned page, then turned by the page's rotation.
                x: (w_mm - page.width_mm) / 2.0,
                y: (h_mm - page.height_mm) / 2.0,
                width: page.width_mm,
                height: page.height_mm,
                rotation_deg: page.rotation_deg as f32,
                ..Default::default()
            });
        for (i, img) in paper.iter().chain(&page.images).enumerate() {
            let bytes = assets
                .files
                .get(&img.asset_name)
                .ok_or_else(|| format!("Missing image {}", img.asset_name))?;
            let q_key = layers.quality as u8;
            let key = (content_hash(bytes), bytes.len(), q_key);
            let name = format!("Image{i}");
            let xobj_id = if let Some(&existing_id) = xobj_dedup.get(&key) {
                existing_id
            } else {
                let max_ok = layers.quality.limits().map(|(m, _)| m).unwrap_or(u32::MAX);
                let id = if let Some((jw, jh)) = baseline_rgb_jpeg_dims(bytes)
                    && jw.max(jh) <= max_ok
                {
                    let dict = lopdf::dictionary! {
                        "Type"=>"XObject","Subtype"=>"Image","Width"=>jw as i64,"Height"=>jh as i64,
                        "BitsPerComponent"=>8,"ColorSpace"=>"DeviceRGB","Filter"=>"DCTDecode",
                    };
                    doc.add_object(Stream::new(dict, bytes.clone()))
                } else {
                    let rgba = image::load_from_memory(bytes)
                        .map_err(|e| e.to_string())?
                        .to_rgba8();
                    let (w, h, rgba, jpeg) = squeeze_image(rgba, layers.quality);
                    let mut dict = lopdf::dictionary! {
                        "Type"=>"XObject","Subtype"=>"Image","Width"=>w as i64,"Height"=>h as i64,
                        "BitsPerComponent"=>8,"ColorSpace"=>"DeviceRGB",
                    };
                    if let Some(jpg) = jpeg {
                        dict.set("Filter", "DCTDecode");
                        doc.add_object(Stream::new(dict, jpg))
                    } else {
                        let raw = rgba.as_raw();
                        let cap = (w * h) as usize;
                        let mut rgb = Vec::with_capacity(cap * 3);
                        let mut alpha = Vec::with_capacity(cap);
                        let mut has_alpha = false;
                        for px in raw.as_chunks::<4>().0 {
                            rgb.push(px[0]);
                            rgb.push(px[1]);
                            rgb.push(px[2]);
                            alpha.push(px[3]);
                            if px[3] < 255 {
                                has_alpha = true;
                            }
                        }
                        if has_alpha {
                            let mut mask = dict.clone();
                            mask.set("ColorSpace", "DeviceGray");
                            let smask_stream = if let Some(comp) = flate_compress(&alpha) {
                                mask.set("Filter", "FlateDecode");
                                Stream::new(mask, comp)
                            } else {
                                Stream::new(mask, alpha)
                            };
                            dict.set("SMask", doc.add_object(smask_stream));
                        }
                        let main_stream = if let Some(comp) = flate_compress(&rgb) {
                            dict.set("Filter", "FlateDecode");
                            Stream::new(dict, comp)
                        } else {
                            Stream::new(dict, rgb)
                        };
                        doc.add_object(main_stream)
                    }
                };
                xobj_dedup.insert(key, id);
                id
            };
            objects.set(name.as_bytes(), Object::Reference(xobj_id));
            ops.push(Operation::new("q", vec![]));
            ops.push(Operation::new(
                "cm",
                vec![
                    (img.width * PT_PER_MM).into(),
                    0.into(),
                    0.into(),
                    (img.height * PT_PER_MM).into(),
                    (img.x * PT_PER_MM).into(),
                    (h_pt - (img.y + img.height) * PT_PER_MM).into(),
                ],
            ));
            ops.push(Operation::new("Do", vec![Object::Name(name.into_bytes())]));
            ops.push(Operation::new("Q", vec![]));
        }
        resources.set("XObject", objects);
        if !ocg_props.is_empty() {
            resources.set("Properties", ocg_props.clone());
        }
        let resources_id = doc.add_object(resources);
        // 4. Highlighter strokes FIRST (underlay pass with translucent ExtGState)
        ops.push(Operation::new("gs", vec![Object::Name(b"GS_HL".to_vec())]));
        ops.push(Operation::new("J", vec![1.into()])); // round cap
        ops.push(Operation::new("j", vec![1.into()])); // round join
        for stroke in page
            .strokes
            .iter()
            .filter(|s| s.tool == PenTool::Highlighter)
        {
            let opened = begin_ocg(&mut ops, stroke.layer_id, &ocg_tags);
            emit_vector_stroke(&mut ops, stroke, h_pt);
            end_ocg(&mut ops, opened);
        }

        // 5. Opaque pen strokes as smooth cubic Bezier PDF vector curves
        ops.push(Operation::new("gs", vec![Object::Name(b"GS_OP".to_vec())]));
        for stroke in page
            .strokes
            .iter()
            .filter(|s| s.tool != PenTool::Highlighter)
        {
            let opened = begin_ocg(&mut ops, stroke.layer_id, &ocg_tags);
            emit_vector_stroke(&mut ops, stroke, h_pt);
            end_ocg(&mut ops, opened);
        }

        // 6. Geometric Vector Shapes
        for shape in &page.shapes {
            let opened = begin_ocg(&mut ops, shape.layer_id, &ocg_tags);
            emit_vector_shape(&mut ops, shape, h_pt);
            end_ocg(&mut ops, opened);
        }

        // 7. Rich Text Boxes
        for tb in &page.text_boxes {
            let opened_tb = begin_ocg(&mut ops, tb.layer_id, &ocg_tags);
            if let Some(bg_c) = tb.background {
                ops.push(Operation::new("rg", rgb_operands(bg_c.r, bg_c.g, bg_c.b)));
                ops.push(Operation::new(
                    "re",
                    vec![
                        (tb.x * PT_PER_MM).into(),
                        (h_pt - (tb.y + tb.height) * PT_PER_MM).into(),
                        (tb.width * PT_PER_MM).into(),
                        (tb.height * PT_PER_MM).into(),
                    ],
                ));
                ops.push(Operation::new("f", vec![]));
            }
            ops.push(Operation::new(
                "rg",
                rgb_operands(tb.color.r, tb.color.g, tb.color.b),
            ));
            let font_name = if tb.bold { "F2" } else { "F1" };
            let mut line_y = h_pt - (tb.y + 4.0) * PT_PER_MM;
            for line in tb.text.lines() {
                emit_pdf_text(
                    &mut ops,
                    font_name,
                    tb.font_size_pt,
                    (tb.x + 1.5) * PT_PER_MM,
                    line_y,
                    line,
                );
                line_y -= tb.font_size_pt * 1.25;
            }
            end_ocg(&mut ops, opened_tb);
        }

        // 8. Sticky Notes
        for sn in &page.sticky_notes {
            let opened_sn = begin_ocg(&mut ops, sn.layer_id, &ocg_tags);
            ops.push(Operation::new(
                "rg",
                rgb_operands(sn.color.r, sn.color.g, sn.color.b),
            ));
            ops.push(Operation::new(
                "re",
                vec![
                    (sn.x * PT_PER_MM).into(),
                    (h_pt - (sn.y + sn.height) * PT_PER_MM).into(),
                    (sn.width * PT_PER_MM).into(),
                    (sn.height * PT_PER_MM).into(),
                ],
            ));
            ops.push(Operation::new("f", vec![]));
            ops.push(Operation::new("rg", rgb_operands(30, 30, 35)));
            let mut line_y = h_pt - (sn.y + 5.0) * PT_PER_MM;
            for line in sn.text.lines() {
                emit_pdf_text(&mut ops, "F1", 10.0, (sn.x + 2.5) * PT_PER_MM, line_y, line);
                line_y -= 13.0;
            }
            end_ocg(&mut ops, opened_sn);
        }

        // 9. Unrevealed Occlusion Tape strips
        for strip in &page.tape_strips {
            if strip.revealed || strip.points.len() < 2 {
                continue;
            }
            let opened_tp = begin_ocg(&mut ops, strip.layer_id, &ocg_tags);
            ops.push(Operation::new(
                "RG",
                rgb_operands(strip.color.r, strip.color.g, strip.color.b),
            ));
            ops.push(Operation::new(
                "w",
                vec![(strip.width_mm * PT_PER_MM).into()],
            ));
            let first = strip.points[0];
            ops.push(Operation::new(
                "m",
                vec![
                    (first.0 * PT_PER_MM).into(),
                    (h_pt - first.1 * PT_PER_MM).into(),
                ],
            ));
            for &(x, y) in strip.points.iter().skip(1) {
                ops.push(Operation::new(
                    "l",
                    vec![(x * PT_PER_MM).into(), (h_pt - y * PT_PER_MM).into()],
                ));
            }
            ops.push(Operation::new("S", vec![]));
            end_ocg(&mut ops, opened_tp);
        }

        // 9b. Scaled Vector Measurements
        for m in &page.measurements {
            let opened_m = begin_ocg(&mut ops, m.layer_id, &ocg_tags);
            emit_measurement_pdf(&mut ops, page, m, h_pt);
            end_ocg(&mut ops, opened_m);
        }

        // 9c. Watermarks ABOVE content + Permanently applied Area/Text Redactions
        for wm in &page.watermarks {
            if wm.above_content {
                emit_watermark_pdf(&mut ops, wm, w_pt, h_pt);
            }
        }
        for red in &page.redactions {
            if !red.applied {
                continue;
            }
            let x = red.rect_mm[0].min(red.rect_mm[2]) * PT_PER_MM;
            let top = red.rect_mm[1].min(red.rect_mm[3]);
            let rw = (red.rect_mm[2] - red.rect_mm[0]).abs() * PT_PER_MM;
            let rh = (red.rect_mm[3] - red.rect_mm[1]).abs() * PT_PER_MM;
            let y = h_pt - top * PT_PER_MM - rh;
            ops.push(Operation::new("rg", rgb_operands(red.fill_color.r, red.fill_color.g, red.fill_color.b)));
            ops.push(Operation::new("re", vec![x.into(), y.into(), rw.into(), rh.into()]));
            ops.push(Operation::new("f", vec![]));
            if !red.overlay_text.is_empty() {
                ops.push(Operation::new("rg", rgb_operands(255, 255, 255)));
                emit_pdf_text(&mut ops, "F1", 8.5, x + 2.0, y + rh * 0.35, &red.overlay_text);
            }
        }

        if layers.searchable_ink && layers.annotations {
            ops.push(Operation::new("q", vec![]));
            for span in &page.recognized_ink {
                let start = ops.len();
                emit_pdf_text(&mut ops, "F1", 10.0, span.bounds.min_x * PT_PER_MM,
                              h_pt - span.bounds.max_y * PT_PER_MM, &span.text);
                ops.insert(start + 1, Operation::new("Tr", vec![3.into()]));
            }
            ops.push(Operation::new("Q", vec![]));
        }
        let content = Content { operations: ops };
        let content_bytes = content.encode().map_err(|e| e.to_string())?;
        let content_id = doc.add_object(Stream::new(Dictionary::new(), content_bytes));

        let page_id = ids[&idx];
        let mut page_dict = Dictionary::from_iter(vec![
            ("Type", Object::Name(b"Page".to_vec())),
            ("Parent", Object::Reference(pages_id)),
            (
                "MediaBox",
                Object::Array(vec![0.0.into(), 0.0.into(), w_pt.into(), h_pt.into()]),
            ),
            ("Resources", Object::Reference(resources_id)),
            ("Contents", Object::Reference(content_id)),
        ]);
        let mut links = Vec::new();
        for link in page.pdf_links.iter() {
            let r = link.rect;
            let mut annot = lopdf::dictionary! {
                "Type"=>"Annot","Subtype"=>"Link","Border"=>vec![0.into(),0.into(),0.into()],
                "Rect"=>[r.min_x*PT_PER_MM,h_pt-r.max_y*PT_PER_MM,r.max_x*PT_PER_MM,h_pt-r.min_y*PT_PER_MM].map(Object::Real).to_vec()
            };
            if let Some(target) = link.target_page_index.and_then(|i| ids.get(&i)) {
                annot.set(
                    "Dest",
                    vec![Object::Reference(*target), Object::Name(b"Fit".to_vec())],
                );
            } else if let Some(uri) = &link.external_uri {
                annot.set(
                    "A",
                    lopdf::dictionary! {"S"=>"URI","URI"=>Object::string_literal(uri.as_bytes())},
                );
            } else {
                continue;
            }
            links.push(Object::Reference(doc.add_object(annot)));
        }
        page_dict.set("Annots", links);
        doc.objects.insert(page_id, Object::Dictionary(page_dict));
        page_refs.push(Object::Reference(page_id));
    }

    let pages_dict = Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Pages".to_vec())),
        ("Count", Object::Integer(page_refs.len() as i64)),
        ("Kids", Object::Array(page_refs)),
    ]);
    doc.objects.insert(pages_id, Object::Dictionary(pages_dict));

    let catalog_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Catalog".to_vec())),
        ("Pages", Object::Reference(pages_id)),
    ]));
    doc.trailer.set("Root", Object::Reference(catalog_id));
    fn add_outline(
        doc: &mut Document,
        entries: &[OutlineItem],
        ids: &BTreeMap<usize, ObjectId>,
        parent: Option<u32>,
    ) {
        for item in entries {
            let next = ids
                .get(&item.page_index)
                .map(|&id| {
                    doc.add_bookmark(
                        lopdf::Bookmark::new(item.title.clone(), [0., 0., 0.], 0, id),
                        parent,
                    )
                })
                .or(parent);
            add_outline(doc, &item.children, ids, next);
        }
    }
    add_outline(&mut doc, &nb.outline, &ids, None);
    if let Some(outline) = doc.build_outline() {
        doc.get_dictionary_mut(catalog_id)
            .map_err(|e| e.to_string())?
            .set("Outlines", outline);
    }
    if !ocg_all_refs.is_empty() {
        let mut d_dict = dictionary! {
            "BaseState" => "ON",
            "Order" => Object::Array(ocg_all_refs.clone()),
        };
        if !ocg_on_refs.is_empty() {
            d_dict.set("ON", Object::Array(ocg_on_refs));
        }
        if !ocg_off_refs.is_empty() {
            d_dict.set("OFF", Object::Array(ocg_off_refs));
        }
        let oc_props = dictionary! {
            "OCGs" => Object::Array(ocg_all_refs),
            "D" => Object::Dictionary(d_dict),
        };
        doc.get_dictionary_mut(catalog_id)
            .map_err(|e| e.to_string())?
            .set("OCProperties", Object::Dictionary(oc_props));
    }
    doc.prune_objects();
    doc.compress();
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| format!("Failed to export PDF: {e}"))?;
    Ok(out)
}

fn rgb_operands(r: u8, g: u8, b: u8) -> Vec<Object> {
    vec![
        (r as f32 / 255.0).into(),
        (g as f32 / 255.0).into(),
        (b as f32 / 255.0).into(),
    ]
}

/// Encode UTF-8 text into WinAnsi (Windows-1252) bytes for PDF Type1 streams, preserving
/// Latin-1 accented characters and common typographic punctuation instead of dropping them.
fn encode_winansi(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let b = match ch {
            '\u{0020}'..='\u{007E}' | '\u{00A0}'..='\u{00FF}' => ch as u8,
            '€' => 0x80,
            '‚' => 0x82,
            'ƒ' => 0x83,
            '„' => 0x84,
            '…' => 0x85,
            '†' => 0x86,
            '‡' => 0x87,
            '‰' => 0x89,
            'Š' => 0x8A,
            '‹' => 0x8B,
            'Œ' => 0x8C,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '™' => 0x99,
            'š' => 0x9A,
            '›' => 0x9B,
            'œ' => 0x9C,
            'Ÿ' => 0x9F,
            c if c.is_control() => continue,
            _ => b'?',
        };
        out.push(b);
    }
    out
}

fn emit_pdf_text(
    ops: &mut Vec<Operation>,
    font: &str,
    size_pt: f32,
    x_pt: f32,
    y_pt: f32,
    text: &str,
) {
    let encoded = encode_winansi(text);
    ops.push(Operation::new("BT", vec![]));
    ops.push(Operation::new(
        "Tf",
        vec![Object::Name(font.as_bytes().to_vec()), size_pt.into()],
    ));
    ops.push(Operation::new("Td", vec![x_pt.into(), y_pt.into()]));
    ops.push(Operation::new(
        "Tj",
        vec![Object::String(encoded, StringFormat::Literal)],
    ));
    ops.push(Operation::new("ET", vec![]));
}

/// Emit a vector stroke as smooth Catmull-Rom -> Cubic Bezier PDF curve segments (`c`).
fn emit_vector_stroke(ops: &mut Vec<Operation>, stroke: &Stroke, page_h_pt: f32) {
    if stroke.samples.is_empty() {
        return;
    }
    let c = stroke.color;
    ops.push(Operation::new("RG", rgb_operands(c.r, c.g, c.b)));
    let width = |i| {
        2. * PT_PER_MM
            * super::smoothing::compute_sample_radius_mm(
                stroke.tool,
                stroke.base_width_mm,
                &stroke.samples,
                i,
            )
    };
    ops.push(Operation::new("w", vec![width(0).into()]));

    let pt =
        |x_mm: f32, y_mm: f32| -> (f32, f32) { (x_mm * PT_PER_MM, page_h_pt - y_mm * PT_PER_MM) };

    let first = pt(stroke.samples[0].x, stroke.samples[0].y);
    ops.push(Operation::new("m", vec![first.0.into(), first.1.into()]));

    if stroke.samples.len() == 1 {
        ops.push(Operation::new(
            "l",
            vec![(first.0 + 0.1).into(), first.1.into()],
        ));
    } else if stroke.samples.len() == 2 {
        let p1 = pt(stroke.samples[1].x, stroke.samples[1].y);
        ops.push(Operation::new("l", vec![p1.0.into(), p1.1.into()]));
    } else {
        // Convert Catmull-Rom segments into exact cubic Bezier control points
        let n = stroke.samples.len();
        for i in 0..n - 1 {
            let p0 = pt(
                stroke.samples[i.saturating_sub(1)].x,
                stroke.samples[i.saturating_sub(1)].y,
            );
            let p1 = pt(stroke.samples[i].x, stroke.samples[i].y);
            let p2 = pt(
                stroke.samples[(i + 1).min(n - 1)].x,
                stroke.samples[(i + 1).min(n - 1)].y,
            );
            let p3 = pt(
                stroke.samples[(i + 2).min(n - 1)].x,
                stroke.samples[(i + 2).min(n - 1)].y,
            );

            let c1x = p1.0 + (p2.0 - p0.0) / 6.0;
            let c1y = p1.1 + (p2.1 - p0.1) / 6.0;
            let c2x = p2.0 - (p3.0 - p1.0) / 6.0;
            let c2y = p2.1 - (p3.1 - p1.1) / 6.0;

            // Translucent highlighter paths must be painted as one unit to avoid darker joins.
            let variable = !stroke.tool.is_highlighter();
            if variable {
                ops.push(Operation::new(
                    "w",
                    vec![((width(i) + width(i + 1)) * 0.5).into()],
                ));
                ops.push(Operation::new("m", vec![p1.0.into(), p1.1.into()]));
            }
            ops.push(Operation::new(
                "c",
                vec![
                    c1x.into(),
                    c1y.into(),
                    c2x.into(),
                    c2y.into(),
                    p2.0.into(),
                    p2.1.into(),
                ],
            ));
            if variable {
                ops.push(Operation::new("S", vec![]));
            }
        }
    }
    ops.push(Operation::new("S", vec![]));
}

fn emit_vector_shape(ops: &mut Vec<Operation>, shape: &VectorShape, page_h_pt: f32) {
    use crate::model::shapes::outline;
    if shape.points.len() < 2 {
        return;
    }
    let sc = shape.stroke_color;
    ops.push(Operation::new("RG", rgb_operands(sc.r, sc.g, sc.b)));
    ops.push(Operation::new("w", vec![(shape.stroke_width_mm * PT_PER_MM).max(0.5).into()]));
    ops.push(Operation::new("J", vec![1.into()])); // round caps
    ops.push(Operation::new("j", vec![1.into()])); // round joins
    let to_pt = |p: (f32, f32)| -> (f32, f32) { (p.0 * PT_PER_MM, page_h_pt - p.1 * PT_PER_MM) };
    for path in outline(shape) {
        let Some(first) = path.pts.first() else { continue };
        let f = to_pt(*first);
        ops.push(Operation::new("m", vec![f.0.into(), f.1.into()]));
        for p in path.pts.iter().skip(1) {
            let q = to_pt(*p);
            ops.push(Operation::new("l", vec![q.0.into(), q.1.into()]));
        }
        // Filled shapes draw the translucent fill under the stroke in one operator.
        let fill_col = shape.fill_color.filter(|_| path.fill && path.closed);
        let filled = fill_col.is_some();
        if let Some(fc) = fill_col {
            ops.push(Operation::new("rg", rgb_operands(fc.r, fc.g, fc.b)));
            ops.push(Operation::new("gs", vec![Object::Name(b"GS_FILL".to_vec())]));
        }
        let op = match (path.closed, filled) {
            (true, true) => "b",
            (true, false) => "s",
            (false, _) => "S",
        };
        ops.push(Operation::new(op, vec![]));
        if filled {
            ops.push(Operation::new("gs", vec![Object::Name(b"GS_OP".to_vec())]));
        }
    }
}

fn begin_ocg(
    ops: &mut Vec<Operation>,
    layer_id: Option<uuid::Uuid>,
    ocg_tags: &HashMap<uuid::Uuid, String>,
) -> bool {
    if let Some(lid) = layer_id
        && let Some(tag) = ocg_tags.get(&lid)
    {
        ops.push(Operation::new(
            "BDC",
            vec![
                Object::Name(b"OC".to_vec()),
                Object::Name(tag.as_bytes().to_vec()),
            ],
        ));
        true
    } else {
        false
    }
}

fn end_ocg(ops: &mut Vec<Operation>, opened: bool) {
    if opened {
        ops.push(Operation::new("EMC", vec![]));
    }
}

fn emit_watermark_pdf(
    ops: &mut Vec<Operation>,
    wm: &crate::model::document::WatermarkSpec,
    w_pt: f32,
    h_pt: f32,
) {
    let Some(txt) = wm.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    ops.push(Operation::new("q", vec![]));
    let (s, c) = (-wm.rotation_deg).to_radians().sin_cos();
    let cx = w_pt * 0.5;
    let cy = h_pt * 0.5;
    ops.push(Operation::new(
        "cm",
        vec![c.into(), s.into(), (-s).into(), c.into(), cx.into(), cy.into()],
    ));
    let blend = |v: u8| {
        let a = wm.opacity.clamp(0.08, 0.9);
        (v as f32 * a + 255.0 * (1.0 - a)).round() as u8
    };
    ops.push(Operation::new(
        "rg",
        rgb_operands(blend(wm.color.r), blend(wm.color.g), blend(wm.color.b)),
    ));
    let est_w = txt.len() as f32 * wm.font_size_pt * 0.28;
    emit_pdf_text(ops, "F2", wm.font_size_pt.clamp(12.0, 96.0), -est_w, -wm.font_size_pt * 0.3, txt);
    ops.push(Operation::new("Q", vec![]));
}

fn emit_measurement_pdf(
    ops: &mut Vec<Operation>,
    page: &Page,
    m: &crate::model::measurements::Measurement,
    page_h_pt: f32,
) {
    use crate::model::measurements::MeasurementKind;
    if m.points.is_empty() {
        return;
    }
    let y_pt = |y_mm: f32| page_h_pt - y_mm * PT_PER_MM;
    ops.push(Operation::new(
        "RG",
        rgb_operands(m.color.r, m.color.g, m.color.b),
    ));
    ops.push(Operation::new(
        "w",
        vec![(m.stroke_width_mm.max(0.2) * PT_PER_MM).into()],
    ));
    match m.kind {
        MeasurementKind::Count => {
            for &(px, py) in &m.points {
                let cx = px * PT_PER_MM;
                let cy = y_pt(py);
                let r = 3.0 * PT_PER_MM;
                ops.push(Operation::new(
                    "re",
                    vec![(cx - r).into(), (cy - r).into(), (r * 2.0).into(), (r * 2.0).into()],
                ));
                ops.push(Operation::new("S", vec![]));
            }
        }
        MeasurementKind::RectangleArea => {
            if m.points.len() >= 2 {
                let (a, b) = (m.points[0], m.points[1]);
                let x = a.0.min(b.0) * PT_PER_MM;
                let top = a.1.min(b.1);
                let w = (b.0 - a.0).abs() * PT_PER_MM;
                let h = (b.1 - a.1).abs() * PT_PER_MM;
                ops.push(Operation::new(
                    "re",
                    vec![x.into(), (page_h_pt - (top * PT_PER_MM + h)).into(), w.into(), h.into()],
                ));
                ops.push(Operation::new("S", vec![]));
            }
        }
        MeasurementKind::LinearLength
        | MeasurementKind::PolylineLength
        | MeasurementKind::Perimeter
        | MeasurementKind::PolygonArea
        | MeasurementKind::Volume => {
            if m.points.len() >= 2 {
                ops.push(Operation::new(
                    "m",
                    vec![(m.points[0].0 * PT_PER_MM).into(), y_pt(m.points[0].1).into()],
                ));
                for &(px, py) in m.points.iter().skip(1) {
                    ops.push(Operation::new(
                        "l",
                        vec![(px * PT_PER_MM).into(), y_pt(py).into()],
                    ));
                }
                let closed = matches!(
                    m.kind,
                    MeasurementKind::Perimeter | MeasurementKind::PolygonArea | MeasurementKind::Volume
                );
                ops.push(Operation::new(if closed { "s" } else { "S" }, vec![]));
            }
        }
    }
    if m.show_caption {
        let anchor = crate::engine::measure::measurement_anchor_mm(m);
        let label_pos = m.leader_anchor_mm.unwrap_or((anchor.0 + 3.0, anchor.1 - 3.0));
        if m.leader_anchor_mm.is_some() {
            ops.push(Operation::new(
                "m",
                vec![(anchor.0 * PT_PER_MM).into(), y_pt(anchor.1).into()],
            ));
            ops.push(Operation::new(
                "l",
                vec![(label_pos.0 * PT_PER_MM).into(), y_pt(label_pos.1).into()],
            ));
            ops.push(Operation::new("S", vec![]));
        }
        let (_, cap) = crate::engine::measure::evaluate_measurement(page, m);
        ops.push(Operation::new("rg", rgb_operands(m.color.r, m.color.g, m.color.b)));
        emit_pdf_text(&mut *ops, "F1", 9.5, label_pos.0 * PT_PER_MM, y_pt(label_pos.1), &cap);
    }
}

fn emit_template_ops(ops: &mut Vec<Operation>, page: &Page, w_mm: f32, h_mm: f32, h_pt: f32) {
    use crate::model::templates::{Prim, geometry};
    let lc = page.theme.line_color();
    let mc = page.theme.margin_color();
    let y = |mm: f32| h_pt - mm * PT_PER_MM;
    let mut light = true;
    ops.push(Operation::new("RG", rgb_operands(lc.r, lc.g, lc.b)));
    ops.push(Operation::new("w", vec![0.45.into()]));
    for prim in geometry(page.template, w_mm, h_mm).iter() {
        // Colour changes only when the weight of the primitive changes.
        let want_light = match prim {
            Prim::Line { heavy, .. } | Prim::Rect { heavy, .. } => !*heavy,
            Prim::Dot { .. } => true,
            Prim::Text { .. } => false,
        };
        if want_light != light {
            light = want_light;
            let c = if light { lc } else { mc };
            ops.push(Operation::new("RG", rgb_operands(c.r, c.g, c.b)));
        }
        match prim {
            Prim::Line { a, b, .. } => {
                ops.push(Operation::new("m", vec![(a.0 * PT_PER_MM).into(), y(a.1).into()]));
                ops.push(Operation::new("l", vec![(b.0 * PT_PER_MM).into(), y(b.1).into()]));
                ops.push(Operation::new("S", vec![]));
            }
            Prim::Rect { min, max, .. } => {
                ops.push(Operation::new(
                    "re",
                    vec![(min.0 * PT_PER_MM).into(), y(max.1).into(), ((max.0 - min.0) * PT_PER_MM).into(), ((max.1 - min.1) * PT_PER_MM).into()],
                ));
                ops.push(Operation::new("S", vec![]));
            }
            Prim::Dot { p, r } => {
                // A filled square of the dot's diameter: crisp at any zoom and cheap.
                ops.push(Operation::new("rg", rgb_operands(lc.r, lc.g, lc.b)));
                ops.push(Operation::new(
                    "re",
                    vec![((p.0 - r) * PT_PER_MM).into(), y(p.1 + r).into(), (2.0 * r * PT_PER_MM).into(), (2.0 * r * PT_PER_MM).into()],
                ));
                ops.push(Operation::new("f", vec![]));
            }
            Prim::Text { p, s, size } => {
                ops.push(Operation::new("rg", rgb_operands(mc.r, mc.g, mc.b)));
                // `size` is the cap height in mm; Helvetica's em is about 1.4x that.
                emit_pdf_text(ops, "F1", size * PT_PER_MM * 1.4, p.0 * PT_PER_MM, y(p.1) - size * PT_PER_MM * 0.5, s);
            }
        }
    }
}

#[cfg(test)]
mod preservation_tests {
    use super::*;
    #[test]
    fn imported_vector_graphics_links_and_outline_survive_range_export() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("source.pdf");
        let result = dir.path().join("annotated.pdf");
        let mut doc = Document::with_version("1.4");
        let pages = doc.new_object_id();
        let p1 = doc.new_object_id();
        let p2 = doc.new_object_id();
        let stream = doc.add_object(Stream::new(
            Dictionary::new(),
            b"1 0 0 rg 25 25 50 50 re f".to_vec(),
        ));
        let annotation=doc.add_object(dictionary!{"Subtype"=>"Link","Rect"=>vec![25.into(),25.into(),75.into(),75.into()],"Dest"=>Object::string_literal("last")});
        doc.objects.insert(p1,dictionary!{"Type"=>"Page","Parent"=>pages,"Contents"=>stream,"Annots"=>vec![annotation.into()]}.into());
        doc.objects.insert(
            p2,
            dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream}.into(),
        );
        doc.objects.insert(pages,dictionary!{"Type"=>"Pages","Kids"=>vec![p1.into(),p2.into()],"Count"=>2,"MediaBox"=>vec![10.into(),15.into(),110.into(),115.into()]}.into());
        let dests=doc.add_object(dictionary!{"Names"=>vec![Object::string_literal("last"),Object::Array(vec![p2.into(),Object::Name(b"Fit".to_vec())])]});
        let root = doc.add_object(
            dictionary! {"Type"=>"Catalog","Pages"=>pages,"Names"=>dictionary!{"Dests"=>dests}},
        );
        doc.trailer.set("Root", root);
        doc.save(&raw).unwrap();
        let (mut nb, assets) = import_pdf_file(&raw, None, "Test".into()).unwrap();
        assert!((nb.pages[0].width_mm - 100. * MM_PER_PT).abs() < 0.001);
        nb.outline.push(OutlineItem {
            title: "Diagram".into(),
            page_index: 0,
            children: vec![],
        });
        export_notebook_to_pdf(&result, &nb, &assets, &[1, 0]).unwrap();
        let (reopened, _) = import_pdf_file(&result, None, "Test".into()).unwrap();
        assert_eq!(reopened.pages[1].pdf_links[0].target_page_index, Some(0));
        assert_eq!(reopened.outline[0].page_index, 1);
        let pdf = hayro::hayro_syntax::Pdf::new(std::sync::Arc::new(fs::read(result).unwrap())).unwrap();
        let pix = hayro::render(
            &pdf.pages()[1],
            &hayro::RenderCache::new(),
            &Default::default(),
            &Default::default(),
        );
        let red = pix
            .data_as_u8_slice()
            .chunks_exact(4)
            .filter(|p| p[0] > 220 && p[1] < 20 && p[2] < 20)
            .count();
        assert!(
            red > 2300 && red < 2700,
            "source vector rectangle occupied {red} pixels"
        );
    }
}


/// Render one page of a notebook to a PNG, `width_px` wide, by exporting it through the vector PDF
/// writer and rasterising that. The preview is therefore exactly what Export PDF produces: true
/// template, true stroke widths, real text and shapes, at any resolution. Used for the library
/// cards, so they stay sharp on high-DPI displays.
pub fn render_page_preview_png(nb: &Notebook, assets: &NotebookAssets, page_index: usize, width_px: u32) -> Result<Vec<u8>, String> {
    render_page_png(nb, assets, page_index, width_px, ExportLayers::default())
}

/// Wrap a single PDF page decode/render call in `catch_unwind` so a malformed stream
/// fails only that page instead of crashing the whole process.
pub fn safe_render_page<F, T>(page_idx: usize, render_fn: F) -> Result<T, String>
where
    F: FnOnce() -> Result<T, String>,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(render_fn)) {
        Ok(res) => res,
        Err(_) => Err(format!("Renderer panicked while decoding page {}", page_idx + 1)),
    }
}

/// Plan safe PDF rasterization dimensions and scale *before* allocating a pixel buffer inside
/// `hayro::render`. Rejects non-finite/empty page boxes and caps output at 4096 px / 16.7M pixels.
pub(crate) fn plan_pdf_render_scale(w: f32, h: f32, target_px: u16) -> Option<(f32, usize, usize)> {
    bounded_pdf_scale(w, h, w.max(h), f32::from(target_px.clamp(64, 4096)))
}

fn bounded_pdf_scale(w: f32, h: f32, reference: f32, pixels: f32) -> Option<(f32, usize, usize)> {
    const MAX_DIM_PX: f64 = 4096.0;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (w, h) = (f64::from(w), f64::from(h));
    let scale = (f64::from(pixels) / f64::from(reference))
        .min(8.0).min(MAX_DIM_PX / w).min(MAX_DIM_PX / h);
    let width = (w * scale).round().clamp(1.0, MAX_DIM_PX) as usize;
    let height = (h * scale).round().clamp(1.0, MAX_DIM_PX) as usize;
    Some((scale as f32, width, height))
}

pub fn render_page_rgb(nb: &Notebook, assets: &NotebookAssets, page_index: usize, width_px: u32, layers: ExportLayers) -> Result<image::RgbImage, String> {
    use hayro::{RenderCache, RenderSettings, hayro_syntax::Pdf};
    if page_index >= nb.pages.len() {
        return Err("page index out of range".into());
    }
    let bytes = export_pdf_layers_to_bytes(nb, assets, &[page_index], layers)?;
    let pdf = Pdf::new(std::sync::Arc::new(bytes)).map_err(|e| format!("preview PDF unreadable: {e:?}"))?;
    let page = pdf.pages().first().ok_or("preview PDF has no page")?;
    let (w, h) = page.render_dimensions();
    let (scale, width, height) = bounded_pdf_scale(w, h, w, width_px.clamp(32, 4096) as f32)
        .ok_or_else(|| "invalid PDF page dimensions".to_string())?;
    let settings = RenderSettings {
        x_scale: scale,
        y_scale: scale,
        width: Some(width as u16),
        height: Some(height as u16),
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        ..Default::default()
    };
    let bitmap = safe_render_page(page_index, || {
        Ok(hayro::render(page, &RenderCache::new(), &Default::default(), &settings))
    })?;
    let (bw, bh) = (bitmap.width() as u32, bitmap.height() as u32);
    // The bitmap is premultiplied; the page is opaque (white background), so alpha is 255.
    let mut rgb = Vec::with_capacity((bw * bh * 3) as usize);
    for px in bitmap.data_as_u8_slice().chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }
    image::RgbImage::from_raw(bw, bh, rgb).ok_or_else(|| "rendered RGB buffer size mismatch".to_string())
}

/// Fast direct-from-PDF cover thumbnail renderer using `hayro` only (zero `lopdf` parsing),
/// used when saving large PDF notebooks so saving stays instant.
pub fn render_pdf_asset_thumb_png(
    pdf_bytes: std::sync::Arc<Vec<u8>>,
    pdf_page_idx: usize,
    width_px: u32,
) -> Result<Vec<u8>, String> {
    use hayro::{RenderCache, RenderSettings, hayro_syntax::Pdf};
    use image::ImageEncoder as _;
    let pdf = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Pdf::new(pdf_bytes)))
        .map_err(|_| "PDF thumbnail parser panicked".to_owned())?
        .map_err(|e| format!("PDF thumbnail unreadable: {e:?}"))?;
    let page = pdf.pages().get(pdf_page_idx).ok_or("PDF page index out of range")?;
    let (w, h) = page.render_dimensions();
    let (scale, width, height) = bounded_pdf_scale(w, h, w, width_px.clamp(32, 1024) as f32)
        .ok_or_else(|| "invalid PDF page dimensions".to_string())?;
    let settings = RenderSettings {
        x_scale: scale,
        y_scale: scale,
        width: Some(width as u16),
        height: Some(height as u16),
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        ..Default::default()
    };
    let bitmap = safe_render_page(pdf_page_idx, || {
        Ok(hayro::render(page, &RenderCache::new(), &Default::default(), &settings))
    })?;
    let (bw, bh) = (bitmap.width() as u32, bitmap.height() as u32);
    let mut rgb = Vec::with_capacity((bw * bh * 3) as usize);
    for px in bitmap.data_as_u8_slice().chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(&rgb, bw, bh, image::ExtendedColorType::Rgb8)
    .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(out)
}

pub fn render_page_png(nb: &Notebook, assets: &NotebookAssets, page_index: usize, width_px: u32, layers: ExportLayers) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;
    let rgb = render_page_rgb(nb, assets, page_index, width_px, layers)?;
    let (bw, bh) = rgb.dimensions();
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(rgb.as_raw(), bw, bh, image::ExtendedColorType::Rgb8)
    .map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::model::document::{Notebook, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample};

    fn notebook(template: PaperTemplate) -> Notebook {
        let mut nb = Notebook::new("Preview", None, crate::model::document::CoverStyle::ALL[0], PaperSize::A4, template, PaperTheme::White);
        let samples: Vec<StrokeSample> = (0..40)
            .map(|i| StrokeSample { x: 40.0 + i as f32 * 3.0, y: 120.0, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i * 8 })
            .collect();
        nb.pages[0].strokes.push(Stroke::new(PenTool::BallpointPen, RgbaColor::rgb(0, 0, 0), 1.2, samples));
        nb
    }

    fn decode(png: &[u8]) -> image::RgbaImage {
        image::load_from_memory(png).unwrap().to_rgba8()
    }

    #[test]
    fn preview_is_high_resolution_and_shows_ink() {
        let nb = notebook(PaperTemplate::Blank);
        let png = render_page_preview_png(&nb, &NotebookAssets::default(), 0, 360).unwrap();
        let img = decode(&png);
        assert_eq!(img.width(), 360);
        assert!((img.height() as f32 - 360.0 * 297.0 / 210.0).abs() < 3.0, "A4 aspect, got {}", img.height());
        // The stroke is at y = 120 mm of 297 mm.
        let y = (120.0 / 297.0 * img.height() as f32) as u32;
        let dark = (0..img.width()).filter(|&x| img.get_pixel(x, y)[0] < 80).count();
        assert!(dark > 100, "ink row has {dark} dark pixels");
        // Everything away from the ink is paper white.
        assert_eq!(img.get_pixel(5, 5).0, [255, 255, 255, 255]);
    }

    #[test]
    fn export_layers_hide_ink_and_paper_independently() {
        let nb = notebook(PaperTemplate::RuledNarrow);
        let assets = NotebookAssets::default();
        let marks = |background, annotations| {
            let image = decode(&render_page_png(&nb, &assets, 0, 280,
                ExportLayers { background, annotations, searchable_ink: false, quality: PdfQuality::Original }).unwrap());
            image.pixels().filter(|p| p[0] < 245).count()
        };
        assert_eq!(marks(false, false), 0);
        assert!(marks(false, true) > 50);
        assert!(marks(true, false) > 50);
        assert_eq!(nb.pages[0].strokes.len(), 1);
    }

    #[test]
    fn preview_reflects_the_template() {
        let blank = decode(&render_page_preview_png(&notebook(PaperTemplate::Blank), &NotebookAssets::default(), 0, 240).unwrap());
        let ruled = decode(&render_page_preview_png(&notebook(PaperTemplate::RuledNarrow), &NotebookAssets::default(), 0, 240).unwrap());
        let non_white = |im: &image::RgbaImage| im.pixels().filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250).count();
        assert!(non_white(&ruled) > non_white(&blank) * 2, "ruled paper draws its lines");
    }

    #[test]
    fn out_of_range_page_is_an_error_not_a_panic() {
        assert!(render_page_preview_png(&notebook(PaperTemplate::Blank), &NotebookAssets::default(), 9, 100).is_err());
    }

    #[test]
    fn every_template_reaches_the_pdf_and_the_svg_with_the_same_geometry() {
        use crate::model::templates::{Prim, geometry};
        let non_white = |im: &image::RgbaImage| im.pixels().filter(|p| p[0] < 245 || p[1] < 245 || p[2] < 245).count();
        let mut blank_pixels = 0;
        for t in PaperTemplate::ALL {
            let mut nb = Notebook::new("T", None, crate::model::document::CoverStyle::ALL[0], PaperSize::A4, t, PaperTheme::White);
            nb.pages[0].strokes.clear();
            let png = render_page_preview_png(&nb, &NotebookAssets::default(), 0, 420).unwrap();
            let n = non_white(&decode(&png));
            if t == PaperTemplate::Blank {
                blank_pixels = n;
                continue;
            }
            assert!(n > blank_pixels + 150, "{t:?}: the PDF shows its template ({n} marks)");
            // The SVG carries every primitive the geometry has.
            let svg = crate::engine::svg_io::page_to_svg(&nb.pages[0], true);
            let g = geometry(t, 210.0, 297.0);
            let lines = g.iter().filter(|p| matches!(p, Prim::Line { .. })).count();
            let texts = g.iter().filter(|p| matches!(p, Prim::Text { .. })).count();
            assert_eq!(svg.matches("<line").count(), lines, "{t:?} lines in SVG");
            assert_eq!(svg.matches("<text").count(), texts, "{t:?} labels in SVG");
        }
    }
}

#[cfg(test)]
mod quality_tests {
    use super::*;

    fn noisy(w: u32, h: u32, alpha: u8) -> image::RgbaImage {
        image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 7 % 256) as u8, (y * 13 % 256) as u8, ((x + y) * 3 % 256) as u8, alpha]))
    }

    #[test]
    fn original_keeps_pixels_and_dimensions() {
        let (w, h, _, jpeg) = squeeze_image(noisy(300, 200, 255), PdfQuality::Original);
        assert_eq!((w, h), (300, 200));
        assert!(jpeg.is_none());
    }

    #[test]
    fn smaller_presets_shrink_big_pictures_and_save_bytes() {
        let big = noisy(3000, 2000, 255);
        let (bw, bh, _, bj) = squeeze_image(big.clone(), PdfQuality::Balanced);
        let (sw, sh, _, sj) = squeeze_image(big, PdfQuality::Small);
        assert_eq!((bw, bh), (2000, 1333));
        assert_eq!((sw, sh), (1200, 800));
        let (bj, sj) = (bj.expect("balanced jpeg"), sj.expect("small jpeg"));
        assert!(sj.len() < bj.len(), "smallest is smaller: {} vs {}", sj.len(), bj.len());
        assert!(bj.len() < 3000 * 2000 * 3 / 3, "far below the raw RGB size");
    }

    #[test]
    fn transparent_pictures_keep_their_alpha_instead_of_becoming_jpeg() {
        let (w, h, img, jpeg) = squeeze_image(noisy(400, 400, 120), PdfQuality::Small);
        assert_eq!((w, h), (400, 400));
        assert!(jpeg.is_none());
        assert_eq!(img.get_pixel(3, 3)[3], 120);
    }

    #[test]
    fn pdf_ocg_layers_and_measurements_round_trip() {
        use crate::model::layers::create_layer;
        use crate::model::measurements::{Measurement, MeasurementKind};

        let mut nb = Notebook::new("OCG", None, crate::model::document::CoverStyle::ALL[0], PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let l1 = create_layer(&mut nb, "Markup Layer", true);
        let l2 = create_layer(&mut nb, "Hidden Notes", false);
        nb.layers[1].visible = false;

        let mut m = Measurement::new(
            MeasurementKind::LinearLength,
            vec![(10.0, 20.0), (50.0, 20.0)],
            crate::model::ink::RgbaColor::rgb(200, 40, 40),
        );
        m.layer_id = Some(l1);
        nb.pages[0].measurements.push(m);

        let mut sh = VectorShape::simple(
            crate::model::ink::ShapeKind::Rectangle,
            vec![(20.0, 40.0), (60.0, 80.0)],
            crate::model::ink::RgbaColor::rgb(0, 0, 200),
            None,
            0.5,
        );
        sh.layer_id = Some(l2);
        nb.pages[0].shapes.push(sh);

        let dir = tempfile::tempdir().unwrap();
        let pdf_path = dir.path().join("layered.pdf");
        export_notebook_to_pdf(&pdf_path, &nb, &NotebookAssets::default(), &[0]).unwrap();

        let raw = std::fs::read(&pdf_path).unwrap();
        let ldoc = lopdf::Document::load_mem(&raw).unwrap();
        assert!(ldoc.catalog().unwrap().get(b"OCProperties").is_ok());
        let p0 = ldoc.get_pages()[&1];
        let content_bytes = ldoc.get_page_content(p0).unwrap();
        let content_text = String::from_utf8_lossy(&content_bytes);
        assert!(content_text.contains("/OC0 BDC"));
        assert!(content_text.contains("/OC1 BDC"));

        let (reimported, _) = import_pdf_file(&pdf_path, None, "OCG".into()).unwrap();
        assert_eq!(reimported.layers.len(), 2);
        assert_eq!(reimported.layers[0].name, "Markup Layer");
        assert!(reimported.layers[0].visible);
        assert_eq!(reimported.layers[1].name, "Hidden Notes");
        assert!(!reimported.layers[1].visible);
    }

    #[test]
    fn winansi_encoding_preserves_german_and_euro() {
        let encoded = encode_winansi("Übung € (Café)");
        assert!(encoded.contains(&0xDC)); // Ü
        assert!(encoded.contains(&0x80)); // €
        assert!(encoded.contains(&0xE9)); // é
    }

    #[test]
    fn p0_4_pdf_authoritative_open_small_large_300p_and_malformed() {
        // 1-page valid PDF
        let small = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\nxref\n0 4\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n0000000115 00000 n \ntrailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n190\n%%EOF\n".to_vec();
        let small_arc = std::sync::Arc::new(small.clone());
        let (_pdf1, meta1) = open_pdf_authoritative(std::sync::Arc::clone(&small_arc)).unwrap();
        assert_eq!(meta1.page_count, 1);
        assert_eq!(meta1.page_sizes_pt.len(), 1);
        assert_eq!(meta1.byte_len, small.len());

        // 300-page PDF metadata open (must validate & extract all 300 page dimensions without rasterizing)
        let mut buf = Vec::from(&b"%PDF-1.4\n"[..]);
        let mut offs = vec![0usize];
        let n = 300usize;
        let kids: String = (0..n).map(|i| format!("{} 0 R", 3 + i)).collect::<Vec<_>>().join(" ");
        let objs: Vec<String> = std::iter::once("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_owned())
            .chain(std::iter::once(format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} >>\nendobj\n")))
            .chain((0..n).map(|i| format!("{} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n", 3 + i)))
            .collect();
        for o in &objs {
            offs.push(buf.len());
            buf.extend_from_slice(o.as_bytes());
        }
        let xref = buf.len();
        buf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len()).as_bytes());
        for &off in &offs[1..] {
            buf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offs.len()).as_bytes());
        let big_arc = std::sync::Arc::new(buf.clone());
        let (_pdf300, meta300) = open_pdf_authoritative(std::sync::Arc::clone(&big_arc)).unwrap();
        assert_eq!(meta300.page_count, 300);
        assert_eq!(meta300.page_sizes_pt.len(), 300);
        assert_eq!(big_arc.as_slice(), buf.as_slice());

        // Malformed / truncated PDF
        let bad = std::sync::Arc::new(b"%PDF-1.4\ncorrupt".to_vec());
        assert!(open_pdf_authoritative(bad).is_err());
        assert!(open_pdf_authoritative(std::sync::Arc::new(Vec::new())).is_err());
    }
}

/// Metadata extracted once by `open_pdf_authoritative` without rasterizing pages (P0.2).
#[derive(Debug, Clone)]
pub struct PdfOpenMetadata {
    pub page_count: usize,
    pub page_sizes_pt: Vec<(f32, f32)>,
    pub byte_len: usize,
}

/// Typed error returned by `open_pdf_authoritative` (P0.2).
#[derive(Debug, Clone)]
pub struct PdfOpenError {
    pub message: String,
    pub byte_len: usize,
}

impl std::fmt::Display for PdfOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({} bytes)", self.message, self.byte_len)
    }
}

/// Single-pass authoritative PDF opener (P0.2): parses the PDF document once, validates structure,
/// and establishes page count + logical page dimensions without rasterizing any page.
pub fn open_pdf_authoritative(
    bytes: std::sync::Arc<Vec<u8>>,
) -> Result<(hayro::hayro_syntax::Pdf, PdfOpenMetadata), PdfOpenError> {
    let byte_len = bytes.len();
    if byte_len == 0 {
        return Err(PdfOpenError { message: "PDF file is empty.".to_owned(), byte_len });
    }
    let pdf = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hayro::hayro_syntax::Pdf::new(bytes)
    }))
    .map_err(|_| PdfOpenError { message: "PDF parser encountered a malformed structure.".to_owned(), byte_len })?
    .map_err(|e| PdfOpenError { message: format!("Invalid PDF structure: {e:?}"), byte_len })?;

    let pages = pdf.pages();
    let page_count = pages.len();
    if page_count == 0 {
        return Err(PdfOpenError { message: "PDF contains no readable pages.".to_owned(), byte_len });
    }
    let mut page_sizes_pt = Vec::with_capacity(page_count);
    for p in pages.iter() {
        let (w, h) = p.render_dimensions();
        if w.is_finite() && h.is_finite() && w > 1.0 && h > 1.0 {
            page_sizes_pt.push((w, h));
        } else {
            page_sizes_pt.push((595.28, 841.89));
        }
    }
    Ok((pdf, PdfOpenMetadata { page_count, page_sizes_pt, byte_len }))
}
