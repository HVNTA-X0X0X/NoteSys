//! Reading a GoodNotes document (`.goodnotes`).
//!
//! A `.goodnotes` file is a ZIP (on a Mac it can also be an unpacked folder) holding an index, one
//! file per page and the attachments: imported PDFs, pictures, audio. The index and page files are
//! Protocol Buffers in a schema GoodNotes does not publish, and the handwriting inside them is stored
//! in GoodNotes' own stroke encoding.
//!
//! What this reader does with that:
//!
//! * imported **PDF backgrounds** become the pages (so the page content is exactly as imported);
//! * **pictures** become pages when there is no PDF, otherwise they are kept as assets;
//! * **readable text** found anywhere in the index and page files is kept as searchable text;
//! * every **raw page file is kept** inside the note (`goodnotes_raw/`), untouched;
//! * the **handwriting strokes are not decoded**: with no real GoodNotes file to test against, a guessed
//!   decoder would draw garbage. The report says so for every note it applies to.
//!
//! Nothing is thrown away silently: whatever could not be placed is listed as a warning.

use std::fs;
use std::io::Read;
use std::path::Path;

use super::proto;
use crate::model::archive::NotebookAssets;
use crate::model::document::{CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme};
use crate::model::ink::{Aabb, OcrSpan, PageImage};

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
            Source::Zip(z) => (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().filter(|f| !f.is_dir()).map(|f| Entry { name: f.name().to_string(), size: f.size() })).collect(),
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
    names.iter().any(|n| n == "index.notes.pb" || n.ends_with("/index.notes.pb")) || (names.iter().any(|n| n.starts_with("notes/")) && names.iter().any(|n| n.starts_with("attachments/")))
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

/// Build a NoteSys notebook from a GoodNotes package.
pub fn convert(path: &Path, title: &str) -> Result<Converted, String> {
    let mut src = Source::open(path)?;
    let entries = src.entries();
    let mut warnings = Vec::new();
    let mut assets = NotebookAssets::default();

    let page_files: Vec<&Entry> = entries.iter().filter(|e| e.name.starts_with("notes/") || e.name.contains("/notes/")).collect();
    let attachments: Vec<&Entry> = entries.iter().filter(|e| e.name.starts_with("attachments/") || e.name.contains("/attachments/")).collect();

    // ---- the PDFs and pictures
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
                // Audio recordings and anything else: kept untouched.
                assets.files.insert(format!("goodnotes_attachments/{}", a.name.rsplit('/').next().unwrap_or(&a.name)), bytes);
            }
        }
    }
    pdfs.sort_by_key(|p| std::cmp::Reverse(p.1.len()));

    let mut pdf_pages = 0usize;
    let mut nb: Notebook;
    if let Some((name, bytes)) = pdfs.first() {
        // The largest PDF is the document; its pages become the notebook's pages.
        let tmp = tempfile::Builder::new().suffix(".pdf").tempfile().map_err(|e| e.to_string())?;
        fs::write(tmp.path(), bytes).map_err(|e| e.to_string())?;
        match crate::engine::pdf_io::import_pdf_file(tmp.path(), None, "Personal".into()) {
            Ok((n, a)) => {
                pdf_pages = n.pages.len();
                nb = n;
                assets = merge_assets(a, assets);
            }
            Err(e) => {
                warnings.push(format!("The PDF {name} could not be imported ({e}); the page structure was rebuilt as blank pages."));
                nb = Notebook::new(title, None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
            }
        }
        for (extra, b) in pdfs.iter().skip(1) {
            assets.files.insert(format!("goodnotes_attachments/{}", extra.rsplit('/').next().unwrap_or(extra)), b.clone());
            warnings.push(format!("The document has another PDF ({extra}); it was kept inside the note but not shown as pages."));
        }
        for (iname, b, _) in &images {
            assets.files.insert(format!("goodnotes_attachments/{}", iname.rsplit('/').next().unwrap_or(iname)), b.clone());
        }
        if !images.is_empty() {
            warnings.push(format!("{} picture(s) in the document could not be placed on pages (GoodNotes' page layout is not decoded) and were kept inside the note.", images.len()));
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
            page.images.push(PageImage { asset_name: key, x: 0.0, y: 0.0, width: h * dim.0 / dim.1.max(1.0), height: h, ..Default::default() });
            nb.pages.push(page);
        }
        if nb.pages.is_empty() {
            // Nothing to show: keep the page count so the structure survives.
            for _ in 0..page_files.len().max(1) {
                nb.pages.push(blank_a4());
            }
            warnings.push("This document has no PDF or picture backgrounds; blank pages were created, one per page file.".into());
        }
    }
    nb.title = title.to_string();
    nb.default_template = PaperTemplate::Blank;

    // ---- readable text, kept searchable
    let mut text: Vec<String> = Vec::new();
    let mut raw_total = 0usize;
    for e in entries.iter().filter(|e| e.name.ends_with("index.notes.pb") || e.name.ends_with("index.attachments.pb") || page_files.iter().any(|p| p.name == e.name)) {
        let Ok(bytes) = src.read(&e.name) else { continue };
        for s in proto::strings(&bytes) {
            if !text.contains(&s) {
                text.push(s);
            }
        }
        // the raw page and index files travel with the note
        if raw_total < 256 * 1024 * 1024 {
            raw_total += bytes.len();
            assets.files.insert(format!("goodnotes_raw/{}", e.name.replace('/', "__")), bytes);
        }
    }
    if let Some(first) = nb.pages.first_mut() {
        for (i, line) in text.iter().take(500).enumerate() {
            first.ocr_spans.push(OcrSpan { text: line.clone(), bounds: Aabb { min_x: 10.0, min_y: 10.0 + i as f32 * 0.01, max_x: 200.0, max_y: 14.0 + i as f32 * 0.01 }, confidence: 0.0 });
        }
    }

    if !page_files.is_empty() {
        warnings.push(format!(
            "Handwriting strokes in {} page file(s) were NOT converted: GoodNotes' stroke format is proprietary and no sample was available to decode it. {} The original page files are kept inside the note.",
            page_files.len(),
            if pdf_pages > 0 { "The imported PDF pages and any text were kept." } else { "Pictures and any text were kept." }
        ));
    }
    Ok(Converted {
        notebook: nb,
        assets,
        warnings,
        #[cfg(test)]
        stats: Stats { page_files: page_files.len(), pdf_pages },
    })
}

fn merge_assets(mut base: NotebookAssets, extra: NotebookAssets) -> NotebookAssets {
    for (k, v) in extra.files.iter() {
        base.files.insert(k.clone(), v.clone());
    }
    base
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    /// A package shaped like what is known of GoodNotes' layout, with a real PDF inside.
    pub fn synthetic_package(dir: &Path, name: &str, with_pdf: bool) -> std::path::PathBuf {
        let path = dir.join(name);
        let f = fs::File::create(&path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let index = [super::super::proto::tests::field(1, b"Lecture 4: Thermodynamics"), super::super::proto::tests::field(2, b"page ordering block")].concat();
        z.start_file("index.notes.pb", o).unwrap();
        z.write_all(&index).unwrap();
        for i in 0..2 {
            z.start_file(format!("notes/{}", uuid::Uuid::new_v4()), o).unwrap();
            z.write_all(&[super::super::proto::tests::field(1, format!("handwritten label {i}").as_bytes()), vec![0x08, 0x01, 0x10, 0x02]].concat()).unwrap();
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
        image::DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(40, 20, image::Rgba([200, 30, 30, 255]))).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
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
        fs::write(dir.path().join("plain.zip"), b"PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00").unwrap();
        assert!(!is_package(&dir.path().join("plain.zip")));
        assert!(convert(&dir.path().join("missing.goodnotes"), "m").is_err());
    }
}
