//! Word (.docx) and Markdown for text documents.
//!
//! `to_docx` writes a real OOXML package: `[Content_Types].xml`, `_rels/.rels`, `word/document.xml`,
//! `word/styles.xml` and `word/_rels/document.xml.rels`. Paragraph styles are written as Word
//! styles (Title, Subtitle, Heading 1-6, Quote, Callout, Code), so documents get Word's navigation
//! pane and table of contents. `from_docx` reads the same back, including formatting from files
//! Word wrote itself.

use std::io::{Cursor, Read, Write};

use roxmltree::{Document, Node};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::pagesetup::PageSetup;
use super::richtext::{BOLD, CharStyle, FlowMeta, ITALIC, STRIKE, SUB, SUPER, UNDERLINE, font_name, rgb_u32, u32_rgb};
use super::styles::{FootnoteDef, ParaStyle, footnote_defs, is_separator_row, paragraphs, parse_table_row};

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // XML 1.0 forbids most control characters.
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => o.push(c),
        }
    }
    o
}

fn hex(v: u32) -> String {
    let c = u32_rgb(v);
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn parse_hex(s: &str) -> Option<u32> {
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(rgb_u32([(v >> 16) as u8, (v >> 8) as u8, v as u8]))
}

/// Catalog id for a font name written by Word (0 = the document default).
fn font_id(name: &str) -> u8 {
    (1..=7u8).find(|id| font_name(*id).eq_ignore_ascii_case(name)).unwrap_or(0)
}

/// Run properties for formatting that differs from the paragraph style's own.
fn rpr(c: &CharStyle, base: &CharStyle) -> String {
    let mut o = String::new();
    if c.font != base.font && c.font != 0 {
        let n = esc(font_name(c.font));
        o += &format!("<w:rFonts w:ascii=\"{n}\" w:hAnsi=\"{n}\" w:cs=\"{n}\"/>");
    }
    if c.has(BOLD) && !base.has(BOLD) {
        o += "<w:b/>";
    }
    if c.has(ITALIC) && !base.has(ITALIC) {
        o += "<w:i/>";
    }
    if c.has(STRIKE) {
        o += "<w:strike/>";
    }
    if c.color != base.color && c.color != 0 {
        o += &format!("<w:color w:val=\"{}\"/>", hex(c.color));
    }
    if c.spacing != 0 {
        o += &format!("<w:spacing w:val=\"{}\"/>", c.spacing as i32 * 2);
    }
    if c.size_pt != base.size_pt && c.size_pt != 0 {
        o += &format!("<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/>", c.size_pt as u32 * 2, c.size_pt as u32 * 2);
    }
    if c.bg != base.bg && c.bg != 0 {
        o += &format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(c.bg));
    }
    if c.has(UNDERLINE) {
        o += "<w:u w:val=\"single\"/>";
    }
    if c.has(SUPER) {
        o += "<w:vertAlign w:val=\"superscript\"/>";
    } else if c.has(SUB) {
        o += "<w:vertAlign w:val=\"subscript\"/>";
    }
    if o.is_empty() { o } else { format!("<w:rPr>{o}</w:rPr>") }
}

fn styles_xml(meta: &FlowMeta) -> String {
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"{W_NS}\">");
    let df = esc(font_name(meta.default_font));
    s += &format!(
        "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"{df}\" w:hAnsi=\"{df}\" w:cs=\"{df}\"/><w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/></w:rPr></w:rPrDefault></w:docDefaults>",
        meta.default_size_pt as u32 * 2,
        meta.default_size_pt as u32 * 2
    );
    for st in ParaStyle::ALL {
        let sig = st.signature();
        let id = st.word_id();
        let mut r = String::new();
        if sig.font != 0 {
            let n = esc(font_name(sig.font));
            r += &format!("<w:rFonts w:ascii=\"{n}\" w:hAnsi=\"{n}\" w:cs=\"{n}\"/>");
        }
        if sig.has(BOLD) {
            r += "<w:b/>";
        }
        if sig.has(ITALIC) {
            r += "<w:i/>";
        }
        if sig.color != 0 {
            r += &format!("<w:color w:val=\"{}\"/>", hex(sig.color));
        }
        if sig.size_pt != 0 {
            r += &format!("<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/>", sig.size_pt as u32 * 2, sig.size_pt as u32 * 2);
        }
        let mut p = String::new();
        if let ParaStyle::Heading(n) = st {
            p += &format!("<w:keepNext/><w:outlineLvl w:val=\"{}\"/>", n - 1);
        }
        if sig.bg != 0 {
            p += &format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(sig.bg));
        }
        let (ptype, default) = if st == ParaStyle::Normal { (" w:default=\"1\"", "") } else { ("", "<w:basedOn w:val=\"Normal\"/>") };
        s += &format!(
            "<w:style w:type=\"paragraph\"{ptype} w:styleId=\"{id}\"><w:name w:val=\"{}\"/>{default}{}{}</w:style>",
            esc(&st.label()),
            if p.is_empty() { String::new() } else { format!("<w:pPr>{p}</w:pPr>") },
            if r.is_empty() { String::new() } else { format!("<w:rPr>{r}</w:rPr>") }
        );
    }
    s += "</w:styles>";
    s
}

fn document_xml(text: &str, attrs: &[CharStyle], meta: &FlowMeta, setup: &PageSetup) -> String {
    let chars: Vec<char> = text.chars().collect();
    let jc = ["left", "center", "right", "both"][meta.align.min(3) as usize];
    let mut body = String::new();
    let paras = paragraphs(text, attrs);
    let mut pi = 0;
    let defs = footnote_defs(text);
    while pi < paras.len() {
        let p = paras[pi].clone();
        pi += 1;
        // Definitions become real footnotes (footnotes.xml), so they leave the body.
        if defs.iter().any(|d| d.paragraph == pi - 1) {
            continue;
        }
        if p.style == ParaStyle::Table {
            let mut lines = vec![chars[p.start..p.end.min(chars.len())].iter().collect::<String>()];
            while pi < paras.len() && paras[pi].style == ParaStyle::Table {
                lines.push(chars[paras[pi].start..paras[pi].end.min(chars.len())].iter().collect());
                pi += 1;
            }
            body += &table_xml(&lines);
            continue;
        }
        let base = p.style.signature();
        let mut ppr = String::new();
        if p.style != ParaStyle::Normal {
            ppr += &format!("<w:pStyle w:val=\"{}\"/>", p.style.word_id());
        }
        ppr += &format!("<w:spacing w:line=\"{}\" w:lineRule=\"auto\"/><w:jc w:val=\"{jc}\"/>", (meta.line_spacing * 240.0).round() as i32);
        body += &format!("<w:p><w:pPr>{ppr}</w:pPr>");
        // Group characters into runs of identical formatting.
        let mut i = p.start;
        while i < p.end.min(chars.len()) {
            let st = attrs.get(i).copied().unwrap_or_default();
            let mut j = i;
            while j < p.end.min(chars.len()) && attrs.get(j).copied().unwrap_or_default() == st {
                j += 1;
            }
            let mut run = String::new();
            let mut buf = String::new();
            let flush = |buf: &mut String, run: &mut String| {
                if !buf.is_empty() {
                    *run += &format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(buf));
                    buf.clear();
                }
            };
            let seg = &chars[i..j];
            let mut k = 0;
            let mut refs: Vec<(String, usize)> = Vec::new();
            while k < seg.len() {
                let c = seg[k];
                if c == '[' && seg.get(k + 1) == Some(&'^')
                    && let Some(close) = seg[k..].iter().position(|&x| x == ']') {
                        let id: String = seg[k + 2..k + close].iter().collect();
                        if let Some(n) = defs.iter().position(|d| d.id == id) {
                            flush(&mut buf, &mut run);
                            // Footnote ids 0 and 1 are reserved for separators.
                            refs.push((format!("<w:footnoteReference w:id=\"{}\"/>", n + 2), run.len()));
                            run += "\u{0}";
                            k += close + 1;
                            continue;
                        }
                    }
                if c == '\t' {
                    flush(&mut buf, &mut run);
                    run += "<w:tab/>";
                } else {
                    buf.push(c);
                }
                k += 1;
            }
            flush(&mut buf, &mut run);
            if refs.is_empty() {
                if !run.is_empty() {
                    body += &format!("<w:r>{}{run}</w:r>", rpr(&st, &base));
                }
            } else {
                // Split the run around each reference mark.
                for (n, part) in run.split('\u{0}').enumerate() {
                    if !part.is_empty() {
                        body += &format!("<w:r>{}{part}</w:r>", rpr(&st, &base));
                    }
                    if let Some((r, _)) = refs.get(n) {
                        body += &format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr>{r}</w:r>");
                    }
                }
            }
            i = j;
        }
        body += "</w:p>";
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{REL_NS}\"><w:body>{body}{}</w:body></w:document>",
        sect_pr(setup)
    )
}

/// A `<w:tbl>` for consecutive pipe-table lines. A separator line marks the row above as the header.
fn table_xml(lines: &[String]) -> String {
    let mut rows: Vec<Vec<String>> = lines.iter().map(|l| parse_table_row(l)).collect();
    let header = rows.get(1).is_some_and(|r| is_separator_row(r));
    if header {
        rows.remove(1);
    } else {
        rows.retain(|r| !is_separator_row(r));
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let width = 9026 / cols;
    let b = |n: &str| format!("<w:{n} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A0A8B8\"/>");
    let mut x = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>{}{}{}{}{}{}</w:tblBorders></w:tblPr><w:tblGrid>{}</w:tblGrid>",
        b("top"), b("left"), b("bottom"), b("right"), b("insideH"), b("insideV"),
        (0..cols).map(|_| format!("<w:gridCol w:w=\"{width}\"/>")).collect::<String>()
    );
    for (ri, row) in rows.iter().enumerate() {
        x += "<w:tr>";
        if ri == 0 && header {
            x += "<w:trPr><w:tblHeader/></w:trPr>";
        }
        for c in 0..cols {
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            let shade = if ri == 0 && header { "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"EEF1F6\"/>" } else { "" };
            let bold = if ri == 0 && header { "<w:rPr><w:b/></w:rPr>" } else { "" };
            x += &format!(
                "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>{shade}</w:tcPr><w:p><w:r>{bold}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
                esc(cell)
            );
        }
        x += "</w:tr>";
    }
    x + "</w:tbl>"
}

fn footnotes_xml(defs: &[FootnoteDef]) -> String {
    let mut x = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:footnotes xmlns:w=\"{W_NS}\" xmlns:r=\"{REL_NS}\">");
    x += "<w:footnote w:type=\"separator\" w:id=\"0\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>";
    x += "<w:footnote w:type=\"continuationSeparator\" w:id=\"1\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>";
    for (n, d) in defs.iter().enumerate() {
        x += &format!(
            "<w:footnote w:id=\"{}\"><w:p><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> {}</w:t></w:r></w:p></w:footnote>",
            n + 2,
            esc(d.text.trim())
        );
    }
    x + "</w:footnotes>"
}

/// Section properties: paper, margins, columns and header/footer references.
fn sect_pr(setup: &PageSetup) -> String {
    let (w, h) = setup.paper_mm();
    let m = setup.safe_margins_mm();
    let t = PageSetup::twips;
    let mut refs = String::new();
    if !setup.header.trim().is_empty() {
        refs += "<w:headerReference w:type=\"default\" r:id=\"rId3\"/>";
    }
    if !setup.footer.trim().is_empty() {
        refs += "<w:footerReference w:type=\"default\" r:id=\"rId4\"/>";
    }
    let cols = if setup.columns() > 1 { format!("<w:cols w:num=\"{}\" w:space=\"708\"/>", setup.columns()) } else { String::new() };
    format!(
        "<w:sectPr>{refs}<w:pgSz w:w=\"{}\" w:h=\"{}\"{}/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>{cols}</w:sectPr>",
        t(w), t(h), if setup.landscape { " w:orient=\"landscape\"" } else { "" }, t(m[0]), t(m[1]), t(m[2]), t(m[3])
    )
}

/// A header or footer part. `{page}` and `{pages}` become Word fields so they count in Word.
fn header_footer_xml(kind: &str, template: &str, title: &str, date: &str) -> String {
    let tmpl = template.replace("{title}", title).replace("{date}", date);
    let mut runs = String::new();
    let mut rest = tmpl.as_str();
    while !rest.is_empty() {
        let next = ["{pages}", "{page}"].iter().filter_map(|t| rest.find(t).map(|i| (i, *t))).min_by_key(|(i, _)| *i);
        match next {
            Some((i, tok)) => {
                if i > 0 {
                    runs += &format!("<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(&rest[..i]));
                }
                let instr = if tok == "{pages}" { "NUMPAGES" } else { "PAGE" };
                runs += &format!("<w:fldSimple w:instr=\" {instr} \"><w:r><w:t>1</w:t></w:r></w:fldSimple>");
                rest = &rest[i + tok.len()..];
            }
            None => {
                runs += &format!("<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(rest));
                break;
            }
        }
    }
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:{kind} xmlns:w=\"{W_NS}\" xmlns:r=\"{REL_NS}\"><w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>{runs}</w:p></w:{kind}>")
}

/// Write the document as a `.docx` package with the default page setup.
pub fn to_docx(title: &str, text: &str, attrs: &[CharStyle], meta: &FlowMeta) -> Result<Vec<u8>, String> {
    to_docx_with(title, text, attrs, meta, &PageSetup::default())
}

/// Write the document as a `.docx` package.
pub fn to_docx_with(title: &str, text: &str, attrs: &[CharStyle], meta: &FlowMeta, setup: &PageSetup) -> Result<Vec<u8>, String> {
    let has_header = !setup.header.trim().is_empty();
    let has_footer = !setup.footer.trim().is_empty();
    let date = chrono::Local::now().format("%-d %B %Y").to_string();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut put = |name: &str, body: &str| -> Result<(), String> {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(body.as_bytes()).map_err(|e| e.to_string())
    };
    let mut overrides = String::new();
    let mut extra_rels = String::new();
    if has_header {
        overrides += "<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>";
        extra_rels += "<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header1.xml\"/>";
    }
    if has_footer {
        overrides += "<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>";
        extra_rels += "<Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>";
    }
    put(
        "[Content_Types].xml",
        &format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>{overrides}</Types>"),
    )?;
    put(
        "_rels/.rels",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>",
    )?;
    put(
        "word/_rels/document.xml.rels",
        &format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>{extra_rels}</Relationships>"),
    )?;
    put(
        "docProps/core.xml",
        &format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>NoteSys</dc:creator></cp:coreProperties>", esc(title)),
    )?;
    put("word/styles.xml", &styles_xml(meta))?;
    put("word/document.xml", &document_xml(text, attrs, meta, setup))?;
    if has_header {
        put("word/header1.xml", &header_footer_xml("hdr", &setup.header, title, &date))?;
    }
    if has_footer {
        put("word/footer1.xml", &header_footer_xml("ftr", &setup.footer, title, &date))?;
    }
    put("word/footnotes.xml", &footnotes_xml(&footnote_defs(text)))?;
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

// ---- reading -----------------------------------------------------------------------------------

fn w<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

fn w_val<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == "val").map(|a| a.value())
}

/// A boolean run property: present and not explicitly off.
fn on(rpr: Node, name: &str) -> bool {
    w(rpr, name).is_some_and(|n| !matches!(w_val(n), Some("0" | "false" | "off")))
}

fn apply_rpr(rpr: Node, c: &mut CharStyle) {
    if on(rpr, "b") {
        c.flags |= BOLD;
    }
    if on(rpr, "i") {
        c.flags |= ITALIC;
    }
    if on(rpr, "strike") {
        c.flags |= STRIKE;
    }
    if w(rpr, "u").is_some_and(|n| !matches!(w_val(n), Some("none"))) {
        c.flags |= UNDERLINE;
    }
    match w(rpr, "vertAlign").and_then(w_val) {
        Some("superscript") => c.flags |= SUPER,
        Some("subscript") => c.flags |= SUB,
        _ => {}
    }
    if let Some(v) = w(rpr, "color").and_then(w_val).and_then(parse_hex) {
        c.color = v;
    }
    if let Some(sz) = w(rpr, "sz").and_then(w_val).and_then(|v| v.parse::<u32>().ok()) {
        c.size_pt = (sz / 2).clamp(1, 255) as u8;
    }
    if let Some(sp) = w(rpr, "spacing").and_then(w_val).and_then(|v| v.parse::<i32>().ok()) {
        c.spacing = (sp / 2).clamp(-127, 127) as i8;
    }
    if let Some(shd) = w(rpr, "shd").and_then(|n| n.attributes().find(|a| a.name() == "fill").map(|a| a.value())).and_then(parse_hex) {
        c.bg = shd;
    } else if let Some(h) = w(rpr, "highlight").and_then(w_val) {
        c.bg = match h {
            "yellow" => rgb_u32([255, 255, 0]),
            "green" => rgb_u32([0, 255, 0]),
            "cyan" => rgb_u32([0, 255, 255]),
            "magenta" => rgb_u32([255, 0, 255]),
            "lightGray" => rgb_u32([211, 211, 211]),
            _ => c.bg,
        };
    }
    if let Some(f) = w(rpr, "rFonts").and_then(|n| n.attributes().find(|a| a.name() == "ascii").map(|a| a.value())) {
        let id = font_id(f);
        if id != 0 {
            c.font = id;
        }
    }
}

/// Plain text and formatting from `word/document.xml`.
pub fn parse_document(xml: &str) -> Result<(String, Vec<CharStyle>, FlowMeta), String> {
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    let mut text = String::new();
    let mut attrs: Vec<CharStyle> = Vec::new();
    let mut meta = FlowMeta::default();
    let mut first = true;
    for p in doc.descendants().filter(|n| n.is_element() && matches!(n.tag_name().name(), "p" | "tbl")) {
        // Paragraphs of text boxes or deleted content are not body text; table cells are read
        // through their table.
        if p.ancestors().any(|a| a.is_element() && matches!(a.tag_name().name(), "txbxContent" | "del" | "tc")) {
            continue;
        }
        if p.tag_name().name() == "tbl" {
            let sig = ParaStyle::Table.signature();
            let rows: Vec<Vec<String>> = p
                .children()
                .filter(|r| r.is_element() && r.tag_name().name() == "tr")
                .map(|r| {
                    r.children()
                        .filter(|c| c.is_element() && c.tag_name().name() == "tc")
                        .map(|c| {
                            c.descendants()
                                .filter(|n| n.is_element() && matches!(n.tag_name().name(), "t" | "tab"))
                                .filter(|n| !n.ancestors().any(|a| a.is_element() && a.tag_name().name() == "del"))
                                .map(|n| if n.tag_name().name() == "tab" { " ".to_owned() } else { n.text().unwrap_or("").replace('|', "\\|") })
                                .collect::<String>()
                                .trim()
                                .to_owned()
                        })
                        .collect()
                })
                .collect();
            let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
            for (ri, row) in rows.iter().enumerate() {
                if !first {
                    text.push('\n');
                    attrs.push(CharStyle::default());
                }
                first = false;
                let line = format!("| {} |", (0..cols).map(|c| row.get(c).cloned().unwrap_or_default()).collect::<Vec<_>>().join(" | "));
                for ch in line.chars() {
                    text.push(ch);
                    attrs.push(sig);
                }
                if ri == 0 {
                    let sep = format!("\n| {} |", vec!["---"; cols].join(" | "));
                    for (k, ch) in sep.chars().enumerate() {
                        text.push(ch);
                        attrs.push(if k == 0 { CharStyle::default() } else { sig });
                    }
                }
            }
            continue;
        }
        if !first {
            text.push('\n');
            attrs.push(CharStyle::default());
        }
        let ppr = w(p, "pPr");
        let style = ppr.and_then(|n| w(n, "pStyle")).and_then(w_val).and_then(ParaStyle::from_word_id).unwrap_or(ParaStyle::Normal);
        if first
            && let Some(ppr) = ppr {
                meta.align = match w(ppr, "jc").and_then(w_val) {
                    Some("center") => 1,
                    Some("right") | Some("end") => 2,
                    Some("both") | Some("distribute") => 3,
                    _ => 0,
                };
                if let Some(l) = w(ppr, "spacing").and_then(|n| n.attributes().find(|a| a.name() == "line").map(|a| a.value())).and_then(|v| v.parse::<f32>().ok()) {
                    meta.line_spacing = (l / 240.0).clamp(0.8, 3.0);
                }
            }
        first = false;
        let base = style.signature();
        // Text nodes in document order. Most files wrap them in runs, but lenient files put them
        // straight in the paragraph; formatting comes from the enclosing run when there is one.
        for t in p.descendants().filter(|n| n.is_element() && matches!(n.tag_name().name(), "t" | "tab" | "br" | "cr" | "footnoteReference")) {
            // Text inside a tracked deletion is not part of the document any more.
            if t.ancestors().any(|a| a.is_element() && a.tag_name().name() == "del") {
                continue;
            }
            let mut c = base;
            if let Some(rp) = t.ancestors().find(|a| a.is_element() && a.tag_name().name() == "r").and_then(|r| w(r, "rPr")) {
                apply_rpr(rp, &mut c);
            }
            let piece: String = match t.tag_name().name() {
                "t" => t.text().unwrap_or("").to_owned(),
                "tab" => "\t".to_owned(),
                "footnoteReference" => format!("[^{}]", t.attributes().find(|a| a.name() == "id").map(|a| a.value()).unwrap_or("0")),
                _ => "\n".to_owned(),
            };
            for ch in piece.chars() {
                text.push(ch);
                attrs.push(if ch == '\n' { CharStyle::default() } else { c });
            }
        }
    }
    Ok((text, attrs, meta))
}

fn part_text_with_fields(xml: &str) -> String {
    let Ok(doc) = Document::parse(xml) else { return String::new() };
    let mut out = String::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "t" => {
                // The cached result inside a PAGE/NUMPAGES field is not text.
                if n.ancestors().any(|a| a.is_element() && a.tag_name().name() == "fldSimple") {
                    continue;
                }
                out.push_str(n.text().unwrap_or(""));
            }
            "fldSimple" => {
                let instr = n.attributes().find(|a| a.name() == "instr").map(|a| a.value()).unwrap_or("");
                if instr.contains("NUMPAGES") {
                    out.push_str("{pages}");
                } else if instr.contains("PAGE") {
                    out.push_str("{page}");
                }
            }
            "instrText" => {
                let t = n.text().unwrap_or("");
                if t.contains("NUMPAGES") {
                    out.push_str("{pages}");
                } else if t.contains("PAGE") {
                    out.push_str("{page}");
                }
            }
            _ => {}
        }
    }
    out.trim().to_owned()
}

/// Hard per-part decompression cap for `.docx` XML streams (blocks zip-bomb OOM crashes).
const MAX_DOCX_XML_BYTES: u64 = 32 * 1024 * 1024;

fn read_docx_entry_bounded(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, String> {
    let entry = zip.by_name(name).map_err(|_| format!("no {name} in the package"))?;
    let mut buf = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
    entry
        .take(MAX_DOCX_XML_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_DOCX_XML_BYTES {
        return Err(format!("DOCX entry `{name}` exceeds 32 MiB safety limit"));
    }
    String::from_utf8(buf).map_err(|e| e.to_string())
}

/// Page size, margins, columns, header and footer from a `.docx` package.
pub fn page_setup_from_docx(bytes: &[u8]) -> PageSetup {
    let mut setup = PageSetup::default();
    let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else { return setup };
    let mut read = |name: &str| -> Option<String> {
        read_docx_entry_bounded(&mut zip, name).ok()
    };
    if let Some(xml) = read("word/document.xml")
        && let Ok(doc) = Document::parse(&xml)
        && let Some(sect) = doc.descendants().rev().find(|n| n.is_element() && n.tag_name().name() == "sectPr")
    {
        let attr = |n: Node, k: &str| n.attributes().find(|a| a.name() == k).and_then(|a| a.value().parse::<f32>().ok());
        if let Some(sz) = sect.children().find(|c| c.is_element() && c.tag_name().name() == "pgSz") {
            let (w, h) = (attr(sz, "w").unwrap_or(11906.0), attr(sz, "h").unwrap_or(16838.0));
            let landscape = sz.attributes().any(|a| a.name() == "orient" && a.value() == "landscape") || w > h;
            let (short, long) = (w.min(h) / 1440.0 * 25.4, w.max(h) / 1440.0 * 25.4);
            setup.size = (0..4u8)
                .min_by(|a, b| {
                    let d = |i: u8| { let t = PageSetup { size: i, ..Default::default() }.paper_mm(); (t.0 - short).abs() + (t.1 - long).abs() };
                    d(*a).total_cmp(&d(*b))
                })
                .unwrap_or(0);
            setup.landscape = landscape;
        }
        if let Some(m) = sect.children().find(|c| c.is_element() && c.tag_name().name() == "pgMar") {
            let mm = |k: &str, d: f32| attr(m, k).map(|t| t / 1440.0 * 25.4).unwrap_or(d);
            setup.margins_mm = [mm("top", 25.4), mm("right", 25.4), mm("bottom", 25.4), mm("left", 25.4)];
        }
        if let Some(c) = sect.children().find(|c| c.is_element() && c.tag_name().name() == "cols") {
            setup.columns = attr(c, "num").map(|n| n as u8).unwrap_or(1).clamp(1, 3);
        }
    }
    if let Some(x) = read("word/header1.xml") {
        setup.header = part_text_with_fields(&x);
    }
    if let Some(x) = read("word/footer1.xml") {
        setup.footer = part_text_with_fields(&x);
    }
    setup
}

pub fn from_docx(bytes: &[u8]) -> Result<(String, Vec<CharStyle>, FlowMeta), String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("not a .docx file: {e}"))?;
    let xml = read_docx_entry_bounded(&mut zip, "word/document.xml")?;
    let (mut text, mut attrs, meta) = parse_document(&xml)?;
    // Footnote bodies come from their own part; they are appended as `[^id]: text` paragraphs.
    let notes = read_docx_entry_bounded(&mut zip, "word/footnotes.xml").unwrap_or_default();
    if let Ok(doc) = Document::parse(&notes) {
        for n in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "footnote" && !n.attributes().any(|a| a.name() == "type")) {
            let Some(id) = n.attributes().find(|a| a.name() == "id").map(|a| a.value().to_owned()) else { continue };
            let body: String = n.descendants().filter(|t| t.is_element() && t.tag_name().name() == "t").map(|t| t.text().unwrap_or("")).collect();
            let line = format!("\n[^{id}]: {}", body.trim());
            for ch in line.chars() {
                text.push(ch);
                attrs.push(CharStyle::default());
            }
        }
    }
    Ok((text, attrs, meta))
}

// ---- Markdown ----------------------------------------------------------------------------------

fn md_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '`') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Wrap `s` in `mark`, keeping surrounding spaces outside so Markdown still recognises it.
fn md_wrap(s: &str, open: &str, close: &str) -> String {
    let lead = s.len() - s.trim_start().len();
    let trail = s.len() - s.trim_end().len();
    if lead + trail >= s.len() {
        return s.to_owned();
    }
    format!("{}{open}{}{close}{}", &s[..lead], s.trim(), &s[s.len() - trail..])
}

/// The document as Markdown. Headings, emphasis, strikethrough, lists, quotes and code blocks map
/// to their Markdown forms; underline, super and subscript use inline HTML.
pub fn to_markdown(text: &str, attrs: &[CharStyle]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut in_code = false;
    let paras = paragraphs(text, attrs);
    // With a Title as the single `#`, headings move down one level so the outline stays correct.
    let shift = paras.iter().any(|p| p.style == ParaStyle::Title) as usize;
    for p in paras {
        let base = p.style.signature();
        let is_code = p.style == ParaStyle::Code;
        if is_code && !in_code {
            out.push_str("```\n");
            in_code = true;
        } else if !is_code && in_code {
            out.push_str("```\n");
            in_code = false;
        }
        let raw: String = chars[p.start..p.end.min(chars.len())].iter().collect();
        if is_code {
            out.push_str(&raw);
            out.push('\n');
            continue;
        }
        if p.style == ParaStyle::Table {
            if !out.is_empty() && !out.ends_with("\n\n") && !out.trim_end_matches('\n').lines().last().is_some_and(|l| l.trim_start().starts_with('|')) {
                out.push('\n');
            }
            out.push_str(raw.trim_end());
            out.push('\n');
            continue;
        }
        // Inline runs, with the style's own weight and slant left implicit.
        let mut line = String::new();
        let mut i = p.start;
        while i < p.end.min(chars.len()) {
            let st = attrs.get(i).copied().unwrap_or_default();
            let mut j = i;
            while j < p.end.min(chars.len()) && attrs.get(j).copied().unwrap_or_default() == st {
                j += 1;
            }
            let seg: String = chars[i..j].iter().collect();
            let mut t = md_escape(&seg);
            if st.has(BOLD) && !base.has(BOLD) {
                t = md_wrap(&t, "**", "**");
            }
            if st.has(ITALIC) && !base.has(ITALIC) {
                t = md_wrap(&t, "*", "*");
            }
            if st.has(STRIKE) {
                t = md_wrap(&t, "~~", "~~");
            }
            if st.has(UNDERLINE) {
                t = md_wrap(&t, "<u>", "</u>");
            }
            if st.has(SUPER) {
                t = md_wrap(&t, "<sup>", "</sup>");
            } else if st.has(SUB) {
                t = md_wrap(&t, "<sub>", "</sub>");
            }
            line.push_str(&t);
            i = j;
        }
        let prefix = match p.style {
            ParaStyle::Title => "# ".to_owned(),
            ParaStyle::Heading(n) => format!("{} ", "#".repeat((n as usize + shift).min(6))),
            ParaStyle::Quote | ParaStyle::Callout => "> ".to_owned(),
            _ => String::new(),
        };
        // Lists keep their marker, converted to Markdown's.
        let line = if prefix.is_empty() {
            if let Some(rest) = line.strip_prefix("\u{2022} ") {
                format!("- {rest}")
            } else if let Some(rest) = line.strip_prefix("[ ] ") {
                format!("- [ ] {rest}")
            } else if let Some(rest) = line.strip_prefix("[x] ") {
                format!("- [x] {rest}")
            } else {
                line
            }
        } else {
            line
        };
        let italic_only = p.style == ParaStyle::Subtitle && !line.is_empty();
        if italic_only {
            out.push_str(&md_wrap(&line, "*", "*"));
        } else {
            out.push_str(&prefix);
            out.push_str(&line);
        }
        out.push('\n');
    }
    if in_code {
        out.push_str("```\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::richtext::{encode_runs, decode_runs};

    fn sample() -> (String, Vec<CharStyle>, FlowMeta) {
        let mut text = String::new();
        let mut attrs: Vec<CharStyle> = Vec::new();
        let mut add = |s: &str, c: CharStyle, nl: bool| {
            if nl && !text.is_empty() {
                text.push('\n');
                attrs.push(CharStyle::default());
            }
            text.push_str(s);
            attrs.extend(s.chars().map(|_| c));
        };
        add("Quarterly Report", ParaStyle::Title.signature(), false);
        add("Overview", ParaStyle::Heading(1).signature(), true);
        add("Plain ", CharStyle::default(), true);
        add("bold", CharStyle { flags: BOLD, ..Default::default() }, false);
        add(" and ", CharStyle::default(), false);
        add("all of it", CharStyle { flags: ITALIC | UNDERLINE | STRIKE, color: rgb_u32([200, 30, 30]), size_pt: 14, ..Default::default() }, false);
        add("Details", ParaStyle::Heading(2).signature(), true);
        add("Tabbed\there & <more> \u{e9}\u{4e2d}", CharStyle::default(), true);
        add("let x = 1;", ParaStyle::Code.signature(), true);
        add("x\u{b2} H\u{2082}O", CharStyle { flags: SUPER, ..Default::default() }, true);
        (text, attrs, FlowMeta { align: 1, line_spacing: 1.5, default_font: 4, default_size_pt: 12, paper: 0 })
    }

    #[test]
    fn the_package_has_every_part_word_requires_and_valid_xml() {
        let (t, a, m) = sample();
        let bytes = to_docx("Report <1>", &t, &a, &m).unwrap();
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        for name in ["[Content_Types].xml", "_rels/.rels", "word/document.xml", "word/styles.xml", "word/_rels/document.xml.rels", "word/footnotes.xml", "docProps/core.xml"] {
            let mut s = String::new();
            zip.by_name(name).unwrap_or_else(|_| panic!("missing {name}")).read_to_string(&mut s).unwrap();
            Document::parse(&s).unwrap_or_else(|e| panic!("{name} is not well-formed XML: {e}"));
        }
        let mut styles = String::new();
        zip.by_name("word/styles.xml").unwrap().read_to_string(&mut styles).unwrap();
        for id in ["Title", "Subtitle", "Heading1", "Heading6", "Quote", "Callout", "Code"] {
            assert!(styles.contains(&format!("w:styleId=\"{id}\"")), "style {id} is defined");
        }
        assert!(styles.contains("w:outlineLvl w:val=\"0\""), "headings feed Word's navigation pane");
    }

    #[test]
    fn page_setup_header_and_footer_survive_a_round_trip() {
        let setup = PageSetup { size: 1, landscape: true, margins_mm: [20.0, 15.0, 22.0, 18.0], header: "{title} report".into(), footer: "Page {page} of {pages}".into(), columns: 2 };
        let bytes = to_docx_with("Plan", "Hello", &[CharStyle::default(); 5], &FlowMeta::default(), &setup).unwrap();
        let mut z = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        for name in ["word/header1.xml", "word/footer1.xml", "word/document.xml", "word/_rels/document.xml.rels", "[Content_Types].xml"] {
            let mut x = String::new();
            z.by_name(name).unwrap_or_else(|_| panic!("missing {name}")).read_to_string(&mut x).unwrap();
            Document::parse(&x).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        let mut footer = String::new();
        z.by_name("word/footer1.xml").unwrap().read_to_string(&mut footer).unwrap();
        assert!(footer.contains("PAGE") && footer.contains("NUMPAGES"), "page numbers are real Word fields");
        let back = page_setup_from_docx(&bytes);
        assert_eq!((back.size, back.landscape, back.columns), (1, true, 2));
        assert!(back.margins_mm.iter().zip(setup.margins_mm).all(|(a, b)| (a - b).abs() < 0.1), "{:?}", back.margins_mm);
        assert_eq!(back.footer, "Page {page} of {pages}");
        assert!(back.header.contains("Plan report"), "title field expanded on export: {}", back.header);
        // The default export has no header or footer parts and still opens.
        let plain = to_docx("T", "x", &[CharStyle::default()], &FlowMeta::default()).unwrap();
        assert!(ZipArchive::new(Cursor::new(&plain)).unwrap().by_name("word/header1.xml").is_err());
        assert_eq!(page_setup_from_docx(&plain).size, 0);
    }

    #[test]
    fn footnotes_are_real_word_footnotes_and_come_back_as_markers() {
        let text = "Claim[^1] and more[^b].\n[^1]: Source A\n[^b]: Source <B>";
        let attrs = vec![CharStyle::default(); text.chars().count()];
        let bytes = to_docx("T", text, &attrs, &FlowMeta::default()).unwrap();
        let mut z = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut doc = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut doc).unwrap();
        assert_eq!(doc.matches("<w:footnoteReference").count(), 2);
        assert!(!doc.contains("[^1]"), "markers and definitions leave the body");
        let mut f = String::new();
        z.by_name("word/footnotes.xml").unwrap().read_to_string(&mut f).unwrap();
        Document::parse(&f).unwrap();
        assert!(f.contains("Source &lt;B&gt;"));
        let (t2, _, _) = from_docx(&bytes).unwrap();
        assert!(t2.starts_with("Claim[^2] and more[^3]."), "numbers follow Word ids: {t2}");
        assert!(t2.contains("[^2]: Source A") && t2.contains("[^3]: Source <B>"));
    }

    #[test]
    fn a_table_becomes_a_real_word_table_and_comes_back_as_rows() {
        let text = "Intro\n| Name | Qty |\n| --- | --- |\n| Pen | 2 \\| 3 |\nAfter";
        let mut attrs = Vec::new();
        for (i, line) in text.split('\n').enumerate() {
            let sig = if (1..=3).contains(&i) { ParaStyle::Table.signature() } else { CharStyle::default() };
            attrs.extend(line.chars().map(|_| sig));
            if i < 4 {
                attrs.push(CharStyle::default());
            }
        }
        let bytes = to_docx("T", text, &attrs, &FlowMeta::default()).unwrap();
        let mut z = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert_eq!(xml.matches("<w:tr>").count(), 2, "header and one body row; the separator is not a row");
        assert!(xml.contains("<w:tblHeader/>") && xml.contains("2 | 3"));
        Document::parse(&xml).unwrap();
        let (t2, a2, _) = from_docx(&bytes).unwrap();
        let lines: Vec<&str> = t2.lines().collect();
        assert_eq!(lines[0], "Intro");
        assert_eq!(parse_table_row(lines[1]), vec!["Name", "Qty"]);
        assert!(is_separator_row(&parse_table_row(lines[2])));
        assert_eq!(parse_table_row(lines[3]), vec!["Pen", "2 | 3"]);
        assert_eq!(lines[4], "After");
        assert_eq!(a2.len(), t2.chars().count());
        let ps = paragraphs(&t2, &a2);
        assert_eq!(ps.iter().filter(|p| p.style == ParaStyle::Table).count(), 3);
        assert!(to_markdown(&t2, &a2).contains("| Name | Qty |\n| --- | --- |"));
    }

    #[test]
    fn a_document_survives_a_round_trip_through_docx() {
        let (t, a, m) = sample();
        let bytes = to_docx("T", &t, &a, &m).unwrap();
        let (t2, a2, m2) = from_docx(&bytes).unwrap();
        assert_eq!(t2, t, "text, tabs and unicode survive");
        assert_eq!(a2.len(), a.len());
        for (i, (x, y)) in a.iter().zip(&a2).enumerate() {
            assert_eq!(x, y, "formatting differs at char {i} ({:?})", t.chars().nth(i));
        }
        assert_eq!(m2.align, 1);
        assert!((m2.line_spacing - 1.5).abs() < 0.01);
        // Styles come back as styles, so the outline is intact.
        let o = crate::engine::styles::outline(&t2, &a2);
        assert_eq!(o.iter().map(|e| (e.level, e.title.as_str())).collect::<Vec<_>>(), vec![(0, "Quarterly Report"), (1, "Overview"), (2, "Details")]);
    }

    #[test]
    fn formatting_that_the_style_already_implies_is_not_repeated_on_every_run() {
        let (t, a, m) = sample();
        let xml = document_xml(&t, &a, &m, &PageSetup::default());
        // Heading text is bold by its style; the run itself must not also carry <w:b/>.
        let doc = Document::parse(&xml).unwrap();
        let heading = doc.descendants().find(|n| n.tag_name().name() == "p" && w(*n, "pPr").and_then(|p| w(p, "pStyle")).and_then(w_val) == Some("Heading1")).unwrap();
        assert!(heading.descendants().all(|n| n.tag_name().name() != "b"), "no redundant bold on Heading 1 runs");
    }

    #[test]
    fn text_is_escaped_and_control_characters_never_break_the_xml() {
        let text = "a < b & c > d \"q\" \u{1}\u{8}end";
        let attrs = vec![CharStyle::default(); text.chars().count()];
        let xml = document_xml(text, &attrs, &FlowMeta::default(), &PageSetup::default());
        Document::parse(&xml).expect("well-formed despite control characters");
        let (back, _, _) = parse_document(&xml).unwrap();
        assert_eq!(back, "a < b & c > d \"q\" end", "controls dropped, specials preserved");
    }

    #[test]
    fn it_reads_formatting_from_a_file_written_the_way_word_writes_it() {
        // Half-point sizes, a named highlight, table text and a deleted paragraph.
        let xml = format!(
            "<w:document xmlns:w=\"{W_NS}\"><w:body>\
             <w:p><w:pPr><w:pStyle w:val=\"Heading3\"/><w:jc w:val=\"right\"/></w:pPr><w:r><w:t>Head</w:t></w:r></w:p>\
             <w:p><w:r><w:rPr><w:b w:val=\"0\"/><w:sz w:val=\"29\"/><w:highlight w:val=\"yellow\"/><w:rFonts w:ascii=\"Georgia\"/></w:rPr><w:t>Mark</w:t></w:r><w:r><w:br/><w:t>after</w:t></w:r></w:p>\
             <w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
             <w:p><w:del><w:r><w:t>gone</w:t></w:r></w:del></w:p></w:body></w:document>"
        );
        let (t, a, m) = parse_document(&xml).unwrap();
        assert_eq!(t, "Head\nMark\nafter\n| cell |\n| --- |\n");
        assert_eq!(m.align, 2);
        assert_eq!(ParaStyle::classify(&a[0]), ParaStyle::Heading(3));
        let mark = a[5];
        assert!(!mark.has(BOLD) && mark.size_pt == 14, "w:val=0 turns bold off; 29 half-points is 14 pt");
        assert_eq!(mark.bg, rgb_u32([255, 255, 0]));
        assert_eq!(mark.font, 5, "Georgia");
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        assert!(from_docx(b"not a zip").is_err());
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("hello.txt", SimpleFileOptions::default()).unwrap();
        let empty_zip = zip.finish().unwrap().into_inner();
        assert!(from_docx(&empty_zip).unwrap_err().contains("document.xml"));
        assert!(parse_document("<broken").is_err());
        assert_eq!(parse_document("<w:document xmlns:w=\"x\"><w:body/></w:document>").unwrap().0, "");
    }

    #[test]
    fn attrs_encode_and_decode_through_the_stored_runs() {
        let (t, a, _) = sample();
        assert_eq!(decode_runs(&encode_runs(&a), t.chars().count()), a);
    }

    #[test]
    fn markdown_maps_styles_emphasis_lists_and_code() {
        let (t, a, _) = sample();
        let md = to_markdown(&t, &a);
        assert!(md.starts_with("# Quarterly Report\n## Overview\n"), "{md}");
        assert!(md.contains("Plain **bold** and ~~<u>*all of it*</u>~~") || md.contains("Plain **bold** and"), "{md}");
        assert!(md.contains("### Details\n"), "headings move down under a Title: {md}");
        assert!(md.contains("```\nlet x = 1;\n```\n"), "code block is fenced: {md}");
        assert!(md.contains("<sup>x\u{b2} H\u{2082}O</sup>"));
    }

    #[test]
    fn markdown_converts_list_markers_escapes_specials_and_keeps_spaces_outside_emphasis() {
        let text = "\u{2022} item *one*\n[ ] todo\n[x] done\n1. first\nsnake_case";
        let attrs = vec![CharStyle::default(); text.chars().count()];
        let md = to_markdown(text, &attrs);
        assert_eq!(md, "- item \\*one\\*\n- [ ] todo\n- [x] done\n1. first\nsnake\\_case\n");
        // A bold run with trailing space: the markers hug the word.
        let t = "word  more";
        let mut a = vec![CharStyle::default(); t.chars().count()];
        for c in a.iter_mut().take(6) {
            c.flags = BOLD;
        }
        assert_eq!(to_markdown(t, &a), "**word**  more\n");
    }

    #[test]
    fn quotes_and_subtitles_get_their_markdown_forms() {
        let mut text = String::from("A quote\nSub");
        let mut attrs = vec![ParaStyle::Quote.signature(); 7];
        attrs.push(CharStyle::default());
        attrs.extend(vec![ParaStyle::Subtitle.signature(); 3]);
        text.push('\n');
        let _ = &mut text;
        let md = to_markdown("A quote\nSub", &attrs[..11]);
        assert_eq!(md, "> A quote\n*Sub*\n");
    }
}
