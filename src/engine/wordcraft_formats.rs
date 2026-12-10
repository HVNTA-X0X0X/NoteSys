//! Clean-room pure-Rust specialty document formats & citation importers for NoteSys v0.5.2:
//! - EPUB 3.0 export & import (`export_epub`, `import_epub`)
//! - Microsoft WordML 2003 (`.xml`) export & import (`export_wordml2003`, `import_wordml2003`)
//! - Binary Word 97–2003 (`.doc`) OLE2 / CFB reader with strict bounds guards (`import_doc_binary`)
//! - BibTeX (`.bib`), CSL-JSON (`.json`), and Zotero Desktop Local API sync (`import_bibtex`,
//!   `import_csl_json`, `fetch_zotero_local_sources`)

use std::fmt::Write as _;
use std::io::{Cursor, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::engine::wordcraft::{
    CitationSource, DocBlock, DocTable, ParaProps, WordDocumentData,
};

fn esc_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

// ============================================================================
// 1. EPUB 3.0 Exporter & Importer
// ============================================================================

pub fn export_epub(title: &str, text: &str, word_data: &WordDocumentData) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // EPUB 3 spec requires `mimetype` first, uncompressed
    zip.start_file("mimetype", stored).map_err(|e| e.to_string())?;
    zip.write_all(b"application/epub+zip").map_err(|e| e.to_string())?;

    let mut body = String::with_capacity(4096);
    if !word_data.blocks.is_empty() {
        for blk in &word_data.blocks {
            match blk {
                DocBlock::Paragraph { text: pt, props, .. } => {
                    let hl = blk.heading_level();
                    if hl > 0 && hl <= 3 {
                        let clean = pt.trim_start_matches('#').trim_start();
                        let _ = write!(body, "<h{hl}>{}</h{hl}>\n", esc_xml(clean));
                    } else if props.quote_bar {
                        let _ = write!(body, "<blockquote><p>{}</p></blockquote>\n", esc_xml(pt));
                    } else {
                        let _ = write!(body, "<p>{}</p>\n", esc_xml(pt));
                    }
                }
                DocBlock::Table(tbl) => {
                    body.push_str("<table><tbody>\n");
                    for (ri, row) in tbl.rows.iter().enumerate() {
                        body.push_str("<tr>");
                        let tag = if ri == 0 && tbl.header_row { "th" } else { "td" };
                        for ci in 0..row.len() {
                            if tbl.span_at(ri, ci) == 0 || tbl.row_span_at(ri, ci) == 0 { continue; }
                            let _ = write!(body, "<{tag}>{}</{tag}>", esc_xml(&tbl.display_cell(ri, ci)));
                        }
                        body.push_str("</tr>\n");
                    }
                    body.push_str("</tbody></table>\n");
                }
                DocBlock::Equation { latex, .. } => {
                    let _ = write!(body, "<p class=\"math\"><code>{}</code></p>\n", esc_xml(latex));
                }
                DocBlock::Image { caption, .. } => {
                    let _ = write!(body, "<figure><figcaption>{}</figcaption></figure>\n", esc_xml(caption));
                }
                DocBlock::Chart(ch) => {
                    let _ = write!(body, "<p><strong>Chart: {}</strong></p>\n", esc_xml(&ch.title));
                }
                DocBlock::SmartArt(sa) => {
                    let items: Vec<String> = sa.nodes.iter().map(|s| esc_xml(s)).collect();
                    let _ = write!(body, "<aside><p><strong>{}</strong>: {}</p></aside>\n", esc_xml(&sa.title), items.join(" → "));
                }
                DocBlock::WordArt(wa) => {
                    let _ = write!(body, "<h1 class=\"wordart\">{}</h1>\n", esc_xml(&wa.text));
                }
                DocBlock::FormControl(fc) => {
                    let _ = write!(body, "<p>[Field: {}]</p>\n", esc_xml(&fc.label));
                }
                DocBlock::PageBreak { .. } | DocBlock::SectionBreak { next_page: true, .. } => {
                    body.push_str("<hr class=\"page-break\"/>\n");
                }
                DocBlock::SectionBreak { next_page: false, .. } => {}
            }
        }
    } else {
        for line in text.lines() {
            let _ = write!(body, "<p>{}</p>\n", esc_xml(line));
        }
    }

    let container_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
        <rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>";

    let opf_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"pub-id\">\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:identifier id=\"pub-id\">urn:uuid:notesys-epub</dc:identifier>\
         <dc:title>{}</dc:title><dc:language>en</dc:language>\
         </metadata>\
         <manifest>\
         <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\
         <item id=\"ch1\" href=\"chapter1.xhtml\" media-type=\"application/xhtml+xml\"/>\
         </manifest>\
         <spine><itemref idref=\"ch1\"/></spine></package>",
        esc_xml(title)
    );

    let nav_xhtml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\
         <head><title>{}</title></head><body><nav epub:type=\"toc\"><h1>Contents</h1>\
         <ol><li><a href=\"chapter1.xhtml\">{}</a></li></ol></nav></body></html>",
        esc_xml(title),
        esc_xml(title)
    );

    let ch1_xhtml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\">\
         <head><title>{}</title><style>body{{font-family:sans-serif;line-height:1.5;max-width:42em;margin:auto;}}table{{border-collapse:collapse;width:100%;}}td,th{{border:1px solid #ccc;padding:6px;}}</style></head>\
         <body>\n{body}</body></html>",
        esc_xml(title)
    );

    for (name, data) in [
        ("META-INF/container.xml", container_xml),
        ("OEBPS/content.opf", opf_xml.as_str()),
        ("OEBPS/nav.xhtml", nav_xhtml.as_str()),
        ("OEBPS/chapter1.xhtml", ch1_xhtml.as_str()),
    ] {
        zip.start_file(name, deflated).map_err(|e| e.to_string())?;
        zip.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

pub fn import_epub(bytes: &[u8]) -> Result<(String, WordDocumentData), String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Invalid EPUB zip: {e}"))?;
    let mut xhtml_names: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|e| e.name().to_owned()))
        .filter(|n| {
            let low = n.to_ascii_lowercase();
            (low.ends_with(".xhtml") || low.ends_with(".html") || low.ends_with(".htm"))
                && !low.ends_with("nav.xhtml")
                && !low.ends_with("toc.xhtml")
        })
        .collect();
    xhtml_names.sort();

    let mut wd = WordDocumentData::default();
    for name in xhtml_names.into_iter().take(64) {
        let mut xml = String::new();
        if let Ok(entry) = zip.by_name(&name) {
            let _ = entry.take(8 * 1024 * 1024).read_to_string(&mut xml);
        }
        if let Ok(doc) = roxmltree::Document::parse(&xml) {
            let body = doc.descendants().find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("body"));
            let root = body.unwrap_or_else(|| doc.root());
            for node in root.descendants().filter(|n| n.is_element()) {
                let tag = node.tag_name().name().to_ascii_lowercase();
                if matches!(tag.as_str(), "h1" | "h2" | "h3" | "p") {
                    if node.ancestors().skip(1).any(|a| a.is_element() && matches!(a.tag_name().name().to_ascii_lowercase().as_str(), "td" | "th")) {
                        continue;
                    }
                    let txt: String = node.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
                    let clean = txt.split_whitespace().collect::<Vec<_>>().join(" ");
                    if clean.is_empty() { continue; }
                    let hl = match tag.as_str() { "h1" => 1, "h2" => 2, "h3" => 3, _ => 0 };
                    let id = wd.alloc_id();
                    wd.blocks.push(DocBlock::Paragraph {
                        id,
                        text: clean,
                        runs: Vec::new(),
                        props: ParaProps { heading_level: hl, ..Default::default() },
                    });
                } else if tag == "table" {
                    let mut rows = Vec::new();
                    for tr in node.descendants().filter(|d| d.is_element() && d.tag_name().name().eq_ignore_ascii_case("tr")) {
                        let r: Vec<String> = tr
                            .children()
                            .filter(|c| c.is_element() && matches!(c.tag_name().name().to_ascii_lowercase().as_str(), "td" | "th"))
                            .map(|c| c.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>().trim().to_owned())
                            .collect();
                        if !r.is_empty() { rows.push(r); }
                    }
                    if !rows.is_empty() {
                        let cols = rows.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 12);
                        for r in &mut rows { r.resize(cols, String::new()); }
                        let tid = wd.alloc_id();
                        let mut tbl = DocTable::new(tid, rows.len(), cols);
                        tbl.rows = rows;
                        tbl.ensure_grid_invariants();
                        wd.blocks.push(DocBlock::Table(tbl));
                    }
                }
            }
        }
    }
    if wd.blocks.is_empty() {
        let id = wd.alloc_id();
        wd.blocks.push(DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
    }
    let flat = wd.flatten_blocks_to_flow();
    Ok((flat, wd))
}

// ============================================================================
// 2. Microsoft WordML 2003 (`.xml`) Exporter & Importer
// ============================================================================

pub fn export_wordml2003(title: &str, text: &str, word_data: &WordDocumentData) -> String {
    let mut body = String::with_capacity(4096);
    if !word_data.blocks.is_empty() {
        for blk in &word_data.blocks {
            match blk {
                DocBlock::Paragraph { text: pt, .. } => {
                    let hl = blk.heading_level();
                    let ppr = if hl > 0 && hl <= 3 { format!("<w:pPr><w:pStyle w:val=\"Heading{hl}\"/></w:pPr>") } else { String::new() };
                    let clean = if hl > 0 { pt.trim_start_matches('#').trim_start() } else { pt.as_str() };
                    let _ = write!(body, "<w:p>{ppr}<w:r><w:t>{}</w:t></w:r></w:p>", esc_xml(clean));
                }
                DocBlock::Table(tbl) => {
                    body.push_str("<w:tbl>");
                    for (ri, row) in tbl.rows.iter().enumerate() {
                        body.push_str("<w:tr>");
                        for ci in 0..row.len() {
                            if tbl.span_at(ri, ci) == 0 || tbl.row_span_at(ri, ci) == 0 { continue; }
                            let _ = write!(body, "<w:tc><w:p><w:r><w:t>{}</w:t></w:r></w:p></w:tc>", esc_xml(&tbl.display_cell(ri, ci)));
                        }
                        body.push_str("</w:tr>");
                    }
                    body.push_str("</w:tbl>");
                }
                DocBlock::WordArt(wa) => {
                    let _ = write!(body, "<w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr><w:r><w:t>{}</w:t></w:r></w:p>", esc_xml(&wa.text));
                }
                DocBlock::SmartArt(sa) => {
                    let _ = write!(body, "<w:p><w:r><w:t>{}: {}</w:t></w:r></w:p>", esc_xml(&sa.title), esc_xml(&sa.nodes.join(" -> ")));
                }
                DocBlock::Equation { latex, .. } => {
                    let _ = write!(body, "<w:p><w:r><w:t>{}</w:t></w:r></w:p>", esc_xml(latex));
                }
                DocBlock::PageBreak { .. } | DocBlock::SectionBreak { next_page: true, .. } => {
                    body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
                }
                _ => {}
            }
        }
    } else {
        for line in text.lines() {
            let _ = write!(body, "<w:p><w:r><w:t>{}</w:t></w:r></w:p>", esc_xml(line));
        }
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <?mso-application progid=\"Word.Document\"?>\n\
         <w:wordDocument xmlns:w=\"http://schemas.microsoft.com/office/word/2003/wordml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\">\
         <o:DocumentProperties><o:Title>{}</o:Title></o:DocumentProperties>\
         <w:body>{body}</w:body></w:wordDocument>",
        esc_xml(title)
    )
}

pub fn import_wordml2003(xml: &str) -> Result<(String, WordDocumentData), String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("WordML XML error: {e}"))?;
    let mut wd = WordDocumentData::default();
    if let Some(body) = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "body") {
        for child in body.children().filter(|n| n.is_element()) {
            match child.tag_name().name() {
                "p" => {
                    let txt: String = child.descendants().filter(|d| d.is_element() && d.tag_name().name() == "t").filter_map(|t| t.text()).collect();
                    let hl = child
                        .descendants()
                        .find(|d| d.is_element() && d.tag_name().name() == "pStyle")
                        .and_then(|s| s.attributes().find(|a| a.name() == "val"))
                        .map(|a| match a.value() { "Heading1" => 1, "Heading2" => 2, "Heading3" => 3, "Title" => 4, _ => 0 })
                        .unwrap_or(0);
                    let id = wd.alloc_id();
                    wd.blocks.push(DocBlock::Paragraph { id, text: txt, runs: Vec::new(), props: ParaProps { heading_level: hl, ..Default::default() } });
                }
                "tbl" => {
                    let mut rows = Vec::new();
                    for tr in child.children().filter(|c| c.is_element() && c.tag_name().name() == "tr") {
                        let r: Vec<String> = tr
                            .children()
                            .filter(|c| c.is_element() && c.tag_name().name() == "tc")
                            .map(|tc| tc.descendants().filter(|d| d.is_element() && d.tag_name().name() == "t").filter_map(|t| t.text()).collect())
                            .collect();
                        if !r.is_empty() { rows.push(r); }
                    }
                    if !rows.is_empty() {
                        let cols = rows.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 12);
                        for r in &mut rows { r.resize(cols, String::new()); }
                        let tid = wd.alloc_id();
                        let mut tbl = DocTable::new(tid, rows.len(), cols);
                        tbl.rows = rows;
                        tbl.ensure_grid_invariants();
                        wd.blocks.push(DocBlock::Table(tbl));
                    }
                }
                _ => {}
            }
        }
    }
    if wd.blocks.is_empty() {
        let id = wd.alloc_id();
        wd.blocks.push(DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
    }
    let flat = wd.flatten_blocks_to_flow();
    Ok((flat, wd))
}

// ============================================================================
// 3. Clean-Room Binary Word 97–2003 (`.doc`) OLE2 / CFB Reader
// ============================================================================

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const MAX_CFB_STREAM: usize = 16 * 1024 * 1024;

#[inline]
fn le_u16(b: &[u8], off: usize) -> u16 {
    b.get(off..off + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}
#[inline]
fn le_u32(b: &[u8], off: usize) -> u32 {
    b.get(off..off + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn cfb_sector_slice(bytes: &[u8], sec: u32, sec_size: usize) -> Option<&[u8]> {
    let start = (sec as usize).checked_add(1)?.checked_mul(sec_size)?;
    let end = start.checked_add(sec_size)?;
    bytes.get(start..end)
}

fn cfb_read_chain(bytes: &[u8], fat: &[u32], start_sec: u32, sec_size: usize, max_len: usize) -> Vec<u8> {
    let cap = max_len.min(MAX_CFB_STREAM);
    let mut out = Vec::with_capacity(cap.min(65536));
    let mut cur = start_sec;
    let mut steps = 0usize;
    while cur < 0xFFFFFFFA && out.len() < cap && steps < 65536 {
        let Some(slice) = cfb_sector_slice(bytes, cur, sec_size) else { break };
        let need = (cap - out.len()).min(slice.len());
        out.extend_from_slice(&slice[..need]);
        let Some(&next) = fat.get(cur as usize) else { break };
        if next == cur { break; }
        cur = next;
        steps += 1;
    }
    out
}

/// Reads a legacy Microsoft Word 97–2003 binary `.doc` file (OLE2/CFB container) into
/// `WordDocumentData` paragraphs & tables with strict sector/size bounds guards.
pub fn import_doc_binary(bytes: &[u8]) -> Result<(String, WordDocumentData), String> {
    if bytes.len() < 512 || bytes[..8] != CFB_MAGIC {
        // Handle Word 2003 XML saved with a `.doc` extension!
        if let Ok(s) = std::str::from_utf8(bytes) && s.trim_start().starts_with("<?xml") {
            return import_wordml2003(s);
        }
        return Err("Not a valid OLE2/CFB binary .doc file".to_owned());
    }
    let sec_shift = le_u16(bytes, 30);
    let sec_size = 1usize.checked_shl(u32::from(sec_shift)).filter(|&s| s == 512 || s == 4096).unwrap_or(512);
    let first_dir_sec = le_u32(bytes, 48);

    // Build FAT from DIFAT entries in header (offsets 76..512 -> 109 FAT sector indices)
    let mut fat: Vec<u32> = Vec::new();
    for i in 0..109 {
        let fsec = le_u32(bytes, 76 + i * 4);
        if fsec >= 0xFFFFFFFA { continue; }
        if let Some(s) = cfb_sector_slice(bytes, fsec, sec_size) {
            for chunk in s.chunks_exact(4) {
                fat.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
        }
    }

    let dir_bytes = cfb_read_chain(bytes, &fat, first_dir_sec, sec_size, 512 * 1024);
    let mut word_doc_stream: Option<(u32, usize)> = None;
    let mut table1_stream: Option<(u32, usize)> = None;
    let mut table0_stream: Option<(u32, usize)> = None;

    for entry in dir_bytes.chunks_exact(128) {
        let name_len = (le_u16(entry, 64) as usize).min(64);
        if name_len < 2 { continue; }
        let u16s: Vec<u16> = entry[..name_len - 2].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let name = String::from_utf16_lossy(&u16s);
        let start = le_u32(entry, 116);
        let size = le_u32(entry, 120) as usize;
        match name.as_str() {
            "WordDocument" => word_doc_stream = Some((start, size)),
            "1Table" => table1_stream = Some((start, size)),
            "0Table" => table0_stream = Some((start, size)),
            _ => {}
        }
    }

    let Some((wd_sec, wd_sz)) = word_doc_stream else {
        return Err("OLE2 container has no WordDocument stream".to_owned());
    };
    let wd_bytes = cfb_read_chain(bytes, &fat, wd_sec, sec_size, wd_sz.max(sec_size));
    if wd_bytes.len() < 64 {
        return Err("WordDocument stream truncated".to_owned());
    }

    // Parse Word FIB header (MS-DOC §2.5.1): flags bit 9 chooses 1Table vs 0Table; fcClx @ 418, lcbClx @ 422
    let flags = le_u16(&wd_bytes, 10);
    let use_1table = (flags & 0x0200) != 0;
    let mut raw_text = String::new();

    // Primary path: exact Piece Table (CLX) extraction from 1Table/0Table
    let table_info = if use_1table { table1_stream.or(table0_stream) } else { table0_stream.or(table1_stream) };
    if let Some((t_sec, t_sz)) = table_info
        && wd_bytes.len() >= 426
    {
        let fc_clx = le_u32(&wd_bytes, 418) as usize;
        let lcb_clx = le_u32(&wd_bytes, 422) as usize;
        let tbl_bytes = cfb_read_chain(bytes, &fat, t_sec, sec_size, t_sz.max(sec_size));
        if let Some(clx) = tbl_bytes.get(fc_clx..fc_clx.saturating_add(lcb_clx).min(tbl_bytes.len())) {
            let mut pos = 0usize;
            while pos < clx.len() {
                match clx[pos] {
                    1 => {
                        let cb = le_u16(clx, pos + 1) as usize;
                        pos = pos.saturating_add(3 + cb);
                    }
                    2 => {
                        let lcb = le_u32(clx, pos + 1) as usize;
                        let plc_start = pos + 5;
                        if let Some(plc) = clx.get(plc_start..plc_start.saturating_add(lcb).min(clx.len()))
                            && plc.len() >= 12
                        {
                            let n = (plc.len() - 4) / 12;
                            for i in 0..n {
                                let cp0 = le_u32(plc, i * 4);
                                let cp1 = le_u32(plc, (i + 1) * 4);
                                if cp1 <= cp0 { continue; }
                                let chars_n = (cp1 - cp0).min(1_000_000) as usize;
                                let pcd_off = (n + 1) * 4 + i * 8;
                                let fc_raw = le_u32(plc, pcd_off + 2);
                                let is_ansi = (fc_raw & 0x4000_0000) != 0;
                                let fc = (fc_raw & 0x3FFF_FFFF) as usize;
                                if is_ansi {
                                    let off = fc / 2;
                                    if let Some(sl) = wd_bytes.get(off..off.saturating_add(chars_n).min(wd_bytes.len())) {
                                        for &b in sl {
                                            raw_text.push(b as char);
                                        }
                                    }
                                } else if let Some(sl) = wd_bytes.get(fc..fc.saturating_add(chars_n * 2).min(wd_bytes.len())) {
                                    let u16s: Vec<u16> = sl.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                                    raw_text.push_str(&String::from_utf16_lossy(&u16s));
                                }
                            }
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
    }

    // Fallback when CLX is absent (older Word 6.0 / 95 streams): clean printable ASCII/UTF-16 runs
    if raw_text.trim().is_empty() {
        let fc_min = le_u32(&wd_bytes, 24) as usize;
        let fc_mac = (le_u32(&wd_bytes, 28) as usize).min(wd_bytes.len());
        if fc_min < fc_mac {
            for &b in &wd_bytes[fc_min..fc_mac] {
                if b == b'\r' || b == b'\n' || (b >= 32 && b < 127) {
                    raw_text.push(b as char);
                }
            }
        }
    }

    let mut wd = WordDocumentData::default();
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let flush_table = |wd: &mut WordDocumentData, rows: &mut Vec<Vec<String>>| {
        if rows.is_empty() { return; }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 12);
        for r in rows.iter_mut() { r.resize(cols, String::new()); }
        let tid = wd.alloc_id();
        let mut tbl = DocTable::new(tid, rows.len(), cols);
        tbl.rows = std::mem::take(rows);
        tbl.ensure_grid_invariants();
        wd.blocks.push(DocBlock::Table(tbl));
    };

    for seg in raw_text.split(['\r', '\n']) {
        if seg.contains('\x07') {
            let cells: Vec<String> = seg
                .split('\x07')
                .map(|c| c.chars().filter(|ch| !ch.is_control() || *ch == '\t').collect::<String>().trim().to_owned())
                .filter(|c| !c.is_empty())
                .collect();
            if !cells.is_empty() {
                table_rows.push(cells);
            }
            continue;
        }
        flush_table(&mut wd, &mut table_rows);
        let clean: String = seg.chars().filter(|ch| !ch.is_control() || *ch == '\t').collect();
        if !clean.trim().is_empty() {
            let id = wd.alloc_id();
            wd.blocks.push(DocBlock::Paragraph { id, text: clean, runs: Vec::new(), props: ParaProps::default() });
        }
    }
    flush_table(&mut wd, &mut table_rows);
    if wd.blocks.is_empty() {
        let id = wd.alloc_id();
        wd.blocks.push(DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
    }
    let flat = wd.flatten_blocks_to_flow();
    Ok((flat, wd))
}

// ============================================================================
// 4. BibTeX, CSL-JSON & Zotero Local API Sync
// ============================================================================

/// Parses BibTeX (`.bib`) entries into NoteSys `CitationSource` items.
pub fn import_bibtex(bib: &str, start_id: u32) -> Vec<CitationSource> {
    let mut out = Vec::new();
    let mut next_id = start_id.max(1);
    for raw_entry in bib.split('@').skip(1) {
        let Some(open) = raw_entry.find('{') else { continue };
        let body = &raw_entry[open + 1..];
        let mut author = String::new();
        let mut title = String::new();
        let mut year = String::new();
        let mut publisher = String::new();
        let mut url = String::new();

        for line in body.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().trim_end_matches(',').trim().trim_matches(|c| matches!(c, '{' | '}' | '"')).trim().to_owned();
                match key.as_str() {
                    "author" | "editor" => author = val,
                    "title" => title = val,
                    "year" => year = val,
                    "publisher" | "journal" | "booktitle" => if publisher.is_empty() { publisher = val; },
                    "url" | "doi" => if url.is_empty() { url = val; },
                    _ => {}
                }
            }
        }
        if !title.is_empty() {
            out.push(CitationSource { id: next_id, author, title, year, publisher, url });
            next_id += 1;
        }
    }
    out
}

/// Parses CSL-JSON / Zotero JSON export arrays into `CitationSource` items.
pub fn import_csl_json(json_str: &str, start_id: u32) -> Result<Vec<CitationSource>, String> {
    let val: serde_json::Value = serde_json::from_str(json_str).map_err(|e| format!("Invalid CSL/Zotero JSON: {e}"))?;
    let items = val.as_array().ok_or_else(|| "Expected JSON array of citation items".to_owned())?;
    let mut out = Vec::new();
    let mut next_id = start_id.max(1);
    for item in items {
        let data = item.get("data").unwrap_or(item);
        let title = data.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
        if title.is_empty() { continue; }
        let author = if let Some(arr) = data.get("author").or_else(|| data.get("creators")).and_then(|v| v.as_array()) {
            arr.first()
                .map(|a| {
                    let fam = a.get("family").or_else(|| a.get("lastName")).and_then(|v| v.as_str()).unwrap_or("");
                    let giv = a.get("given").or_else(|| a.get("firstName")).and_then(|v| v.as_str()).unwrap_or("");
                    if !fam.is_empty() && !giv.is_empty() { format!("{fam}, {giv}") } else { fam.to_owned() }
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        let year = data
            .get("issued")
            .and_then(|i| i.get("date-parts"))
            .and_then(|dp| dp.as_array())
            .and_then(|a| a.first())
            .and_then(|y| y.as_array())
            .and_then(|y| y.first())
            .map(|v| v.to_string().trim_matches('"').to_owned())
            .or_else(|| data.get("date").and_then(|v| v.as_str()).map(|s| s.chars().take(4).collect()))
            .unwrap_or_default();
        let publisher = data
            .get("publisher")
            .or_else(|| data.get("container-title"))
            .or_else(|| data.get("publicationTitle"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        let url = data.get("URL").or_else(|| data.get("url")).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        out.push(CitationSource { id: next_id, author, title, year, publisher, url });
        next_id += 1;
    }
    Ok(out)
}

/// Connects to Zotero Desktop's local HTTP API (`http://127.0.0.1:23119`) with a tight 1.5s timeout
/// so users with Zotero Desktop running can sync their library in one click without freezing the UI.
pub fn fetch_zotero_local_sources(start_id: u32) -> Result<Vec<CitationSource>, String> {
    let addr: SocketAddr = "127.0.0.1:23119".parse().map_err(|e: std::net::AddrParseError| e.to_string())?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(900))
        .map_err(|_| "Zotero Desktop local API not detected on port 23119 (open Zotero or import .bib / .json)".to_owned())?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(900)));
    stream
        .write_all(b"GET /api/users/0/items?format=json&limit=50 HTTP/1.1\r\nHost: 127.0.0.1:23119\r\nConnection: close\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut resp = Vec::new();
    stream.take(4 * 1024 * 1024).read_to_end(&mut resp).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&resp);
    let body = text.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or(&text);
    import_csl_json(body, start_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epub_wordml_bibtex_and_csl_roundtrip() {
        let mut wd = WordDocumentData::default();
        wd.ensure_blocks("# Chapter One\nHello EPUB and WordML");
        let epub = export_epub("Book", "", &wd).unwrap();
        assert!(epub.starts_with(b"PK"));
        let (ep_txt, ep_wd) = import_epub(&epub).unwrap();
        assert!(ep_txt.contains("Chapter One") && ep_wd.blocks.len() >= 2);

        let wml = export_wordml2003("Memo", "", &wd);
        let (wml_txt, _) = import_wordml2003(&wml).unwrap();
        assert!(wml_txt.contains("Hello EPUB and WordML"));

        let bib = "@book{knuth84,\n  author = {Knuth, Donald},\n  title = {The TeXbook},\n  year = {1984},\n  publisher = {Addison-Wesley},\n}";
        let srcs = import_bibtex(bib, 1);
        assert_eq!(srcs.len(), 1);
        assert_eq!(srcs[0].title, "The TeXbook");

        let csl = r#"[{"title":"Rust Systems","author":[{"family":"Klabnik","given":"Steve"}],"issued":{"date-parts":[[2023]]}}]"#;
        let cs = import_csl_json(csl, 10).unwrap();
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].author, "Klabnik, Steve");
    }
}
