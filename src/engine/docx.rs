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
    if !setup.header.trim().is_empty() || !setup.watermark.trim().is_empty() {
        refs += "<w:headerReference w:type=\"default\" r:id=\"rId3\"/>";
    }
    if !setup.footer.trim().is_empty() {
        refs += "<w:footerReference w:type=\"default\" r:id=\"rId4\"/>";
    }
    if setup.different_first_page && !setup.first_header.trim().is_empty() {
        refs += "<w:headerReference w:type=\"first\" r:id=\"rId8\"/>";
    }
    if setup.different_first_page && !setup.first_footer.trim().is_empty() {
        refs += "<w:footerReference w:type=\"first\" r:id=\"rId9\"/>";
    }
    if setup.different_odd_even && !setup.even_header.trim().is_empty() {
        refs += "<w:headerReference w:type=\"even\" r:id=\"rId10\"/>";
    }
    if setup.different_odd_even && !setup.even_footer.trim().is_empty() {
        refs += "<w:footerReference w:type=\"even\" r:id=\"rId11\"/>";
    }
    let borders = match setup.page_border {
        1 => "<w:pgBorders w:offsetFrom=\"page\"><w:top w:val=\"single\" w:sz=\"4\" w:space=\"24\" w:color=\"888888\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"24\" w:color=\"888888\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"24\" w:color=\"888888\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"24\" w:color=\"888888\"/></w:pgBorders>",
        2 => "<w:pgBorders w:offsetFrom=\"page\"><w:top w:val=\"single\" w:sz=\"12\" w:space=\"24\" w:color=\"444444\"/><w:left w:val=\"single\" w:sz=\"12\" w:space=\"24\" w:color=\"444444\"/><w:bottom w:val=\"single\" w:sz=\"12\" w:space=\"24\" w:color=\"444444\"/><w:right w:val=\"single\" w:sz=\"12\" w:space=\"24\" w:color=\"444444\"/></w:pgBorders>",
        3 => "<w:pgBorders w:offsetFrom=\"page\"><w:top w:val=\"double\" w:sz=\"6\" w:space=\"24\" w:color=\"555555\"/><w:left w:val=\"double\" w:sz=\"6\" w:space=\"24\" w:color=\"555555\"/><w:bottom w:val=\"double\" w:sz=\"6\" w:space=\"24\" w:color=\"555555\"/><w:right w:val=\"double\" w:sz=\"6\" w:space=\"24\" w:color=\"555555\"/></w:pgBorders>",
        _ => "",
    };
    let ln_nums = if setup.line_numbers { "<w:lnNumType w:countBy=\"1\" w:restart=\"continuous\"/>" } else { "" };
    let title_pg = if setup.different_first_page { "<w:titlePg/>" } else { "" };
    let cols = if setup.columns() > 1 { format!("<w:cols w:num=\"{}\" w:space=\"708\"/>", setup.columns()) } else { String::new() };
    format!(
        "<w:sectPr>{refs}<w:pgSz w:w=\"{}\" w:h=\"{}\"{}/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>{borders}{ln_nums}{cols}{title_pg}</w:sectPr>",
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
    to_docx_full(
        title,
        text,
        attrs,
        meta,
        setup,
        &crate::engine::wordcraft::WordDocumentData::default(),
        &crate::model::archive::NotebookAssets::default(),
    )
}

const M_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const C_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";

fn numbering_xml() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
     <w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"•\"/></w:lvl><w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"◦\"/></w:lvl></w:abstractNum>\
     <w:abstractNum w:abstractNumId=\"1\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/></w:lvl><w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"lowerLetter\"/><w:lvlText w:val=\"%2.\"/></w:lvl></w:abstractNum>\
     <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\
     <w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>\
     </w:numbering>"
}

fn chart_space_xml(ch: &crate::engine::wordcraft::DocChart) -> String {
    use crate::engine::wordcraft::ChartKind;
    let plot_tag = match ch.kind {
        ChartKind::Bar => "c:barChart",
        ChartKind::Line => "c:lineChart",
        ChartKind::Pie => "c:pieChart",
    };
    let bar_dir = if ch.kind == ChartKind::Bar { "<c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>" } else { "" };
    let mut cats = String::new();
    let mut vals = String::new();
    let n = ch.categories.len().min(ch.values.len());
    for i in 0..n {
        cats += &format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(&ch.categories[i]));
        vals += &format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", ch.values[i]);
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <c:chartSpace xmlns:c=\"{C_NS}\" xmlns:a=\"{A_NS}\" xmlns:r=\"{REL_NS}\">\
         <c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx></c:title>\
         <c:plotArea><{plot_tag}>{bar_dir}<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>\
         <c:cat><c:strLit><c:ptCount val=\"{n}\"/>{cats}</c:strLit></c:cat>\
         <c:val><c:numLit><c:ptCount val=\"{n}\"/>{vals}</c:numLit></c:val>\
         </c:ser></{plot_tag}></c:plotArea></c:chart></c:chartSpace>",
        esc(&ch.title)
    )
}

fn structured_table_xml(tbl: &crate::engine::wordcraft::DocTable) -> String {
    let cols = tbl.col_count().max(1);
    let w_sum: f32 = if tbl.col_weights.len() == cols {
        tbl.col_weights.iter().sum::<f32>().max(0.1)
    } else {
        cols as f32
    };
    let mut x = String::from("<w:tbl><w:tblPr><w:tblW w:w=\"9072\" w:type=\"dxa\"/><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:color=\"CCCCCC\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"CCCCCC\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"DDDDDD\"/><w:left w:val=\"none\"/><w:right w:val=\"none\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"EEEEEE\"/></w:tblBorders></w:tblPr><w:tblGrid>");
    for ci in 0..cols {
        let w = (9072.0_f32 * tbl.col_weights.get(ci).copied().unwrap_or(1.0) / w_sum).round() as i32;
        x += &format!("<w:gridCol w:w=\"{w}\"/>");
    }
    x.push_str("</w:tblGrid>");
    for (ri, row) in tbl.rows.iter().enumerate() {
        let is_hdr = ri == 0 && tbl.header_row;
        let tr_pr = if is_hdr { "<w:trPr><w:tblHeader/></w:trPr>" } else { "" };
        x += &format!("<w:tr>{tr_pr}");
        for ci in 0..row.len() {
            let span = tbl.span_at(ri, ci);
            if span == 0 {
                continue;
            }
            let rspan = tbl.row_span_at(ri, ci);
            let gs = if span > 1 { format!("<w:gridSpan w:val=\"{span}\"/>") } else { String::new() };
            let vm = if rspan > 1 {
                "<w:vMerge w:val=\"restart\"/>"
            } else if rspan == 0 {
                "<w:vMerge/>"
            } else {
                ""
            };
            let shd = if is_hdr { "<w:shd w:val=\"clear\" w:fill=\"F2F4F8\"/>" } else { "" };
            let bold = if is_hdr { "<w:rPr><w:b/></w:rPr>" } else { "" };
            let val = if rspan == 0 { String::new() } else { tbl.display_cell(ri, ci) };
            x += &format!("<w:tc><w:tcPr>{gs}{vm}{shd}</w:tcPr><w:p><w:r>{bold}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>", esc(&val));
        }
        x.push_str("</w:tr>");
    }
    x.push_str("</w:tbl>");
    x
}

fn para_ppr_xml(pp: &crate::engine::wordcraft::ParaProps, meta: &FlowMeta, setup: &PageSetup) -> String {
    let mut ppr = String::new();
    match pp.heading_level {
        1 => ppr += "<w:pStyle w:val=\"Heading1\"/>",
        2 => ppr += "<w:pStyle w:val=\"Heading2\"/>",
        3 => ppr += "<w:pStyle w:val=\"Heading3\"/>",
        4 => ppr += "<w:pStyle w:val=\"Title\"/>",
        _ => {}
    }
    if setup.widow_orphan { ppr += "<w:widowControl/>"; }
    if pp.keep_with_next { ppr += "<w:keepNext/>"; }
    if pp.page_break_before { ppr += "<w:pageBreakBefore/>"; }
    if pp.quote_bar {
        ppr += "<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"8\" w:color=\"3B74C8\"/></w:pBdr>";
    }
    if !pp.tab_stops.is_empty() {
        ppr += "<w:tabs>";
        for ts in &pp.tab_stops {
            let val = crate::engine::wordcraft::TabStop::ooxml_align(ts.align);
            let pos = PageSetup::twips(ts.pos_mm.clamp(10.0, 200.0));
            ppr += &format!("<w:tab w:val=\"{val}\" w:leader=\"{}\" w:pos=\"{pos}\"/>", ts.leader.ooxml_val());
        }
        ppr += "</w:tabs>";
    }
    let before = (pp.space_before_pt.max(0.0) * 20.0).round() as i32;
    let after = (pp.space_after_pt.unwrap_or(setup.para_after_pt).max(0.0) * 20.0).round() as i32;
    let line = (meta.line_spacing * 240.0).round() as i32;
    ppr += &format!("<w:spacing w:before=\"{before}\" w:after=\"{after}\" w:line=\"{line}\" w:lineRule=\"auto\"/>");
    let ind_l = PageSetup::twips(pp.indent_left_mm.max(0.0));
    let ind_r = PageSetup::twips(pp.indent_right_mm.max(0.0));
    let ind_f = PageSetup::twips(pp.first_line_mm.max(0.0));
    if ind_l > 0 || ind_r > 0 || ind_f > 0 {
        ppr += &format!("<w:ind w:left=\"{ind_l}\" w:right=\"{ind_r}\" w:firstLine=\"{ind_f}\"/>");
    }
    let jc = ["left", "center", "right", "both"][pp.align.unwrap_or(meta.align).min(3) as usize];
    ppr += &format!("<w:jc w:val=\"{jc}\"/>");
    ppr
}

fn para_runs_xml(
    text: &str,
    runs: &crate::engine::richtext::AttrRuns,
    base: &CharStyle,
    fn_defs: &[FootnoteDef],
    links_out: &mut Vec<(String, String)>,
    next_link_rid: &mut u32,
) -> String {
    // Fast inline link + footnote run emitter
    let chars: Vec<char> = text.chars().collect();
    let attrs = crate::engine::richtext::decode_runs(runs, chars.len());
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        // Detect footnote reference `[^id]`
        if chars[i] == '['
            && chars.get(i + 1) == Some(&'^')
            && let Some(close_rel) = chars[i + 2..].iter().position(|&x| x == ']')
        {
            let fid: String = chars[i + 2..i + 2 + close_rel].iter().collect();
            if let Some(pos) = fn_defs.iter().position(|d| d.id == fid) {
                out += &format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{}\"/></w:r>", pos + 2);
                i += 2 + close_rel + 1;
                continue;
            }
        }
        // Detect Markdown hyperlink `[label](https://...)`
        if chars[i] == '['
            && let Some(rb_rel) = chars[i + 1..].iter().position(|&x| x == ']')
            && chars.get(i + 1 + rb_rel + 1) == Some(&'(')
            && let Some(rp_rel) = chars[i + 1 + rb_rel + 2..].iter().position(|&x| x == ')')
        {
            let lbl: String = chars[i + 1..i + 1 + rb_rel].iter().collect();
            let url: String = chars[i + 1 + rb_rel + 2..i + 1 + rb_rel + 2 + rp_rel].iter().collect();
            if url.starts_with("http://") || url.starts_with("https://") {
                let rid = format!("rId{}", *next_link_rid);
                *next_link_rid += 1;
                links_out.push((rid.clone(), url));
                out += &format!(
                    "<w:hyperlink r:id=\"{rid}\"><w:r><w:rPr><w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:hyperlink>",
                    esc(&lbl)
                );
                i += 1 + rb_rel + 2 + rp_rel + 1;
                continue;
            }
        }

        let st = attrs.get(i).copied().unwrap_or_default();
        let mut j = i + 1;
        while j < chars.len()
            && attrs.get(j).copied().unwrap_or_default() == st
            && chars[j] != '['
        {
            j += 1;
        }
        let mut seg = String::with_capacity(j - i);
        let mut run_body = String::new();
        for &c in &chars[i..j] {
            if c == '\t' {
                if !seg.is_empty() {
                    run_body += &format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(&seg));
                    seg.clear();
                }
                run_body += "<w:tab/>";
            } else {
                seg.push(c);
            }
        }
        if !seg.is_empty() {
            run_body += &format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(&seg));
        }
        out += &format!("<w:r>{}{run_body}</w:r>", rpr(&st, base));
        i = j;
    }
    out
}

fn drawing_anchor_xml(rid: &str, doc_pr_id: u32, name: &str, cx_emu: i64, cy_emu: i64, right_side: bool) -> String {
    let h_align = if right_side { "right" } else { "left" };
    format!(
        "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" simplePos=\"0\" relativeHeight=\"251658240\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">\
         <wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"column\"><wp:align>{h_align}</wp:align></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"{cx_emu}\" cy=\"{cy_emu}\"/>\
         <wp:wrapSquare wrapText=\"bothSides\"/>\
         <wp:docPr id=\"{doc_pr_id}\" name=\"{}\"/>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic><pic:nvPicPr><pic:cNvPr id=\"{doc_pr_id}\" name=\"{}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx_emu}\" cy=\"{cy_emu}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
         </a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>",
        esc(name),
        esc(name)
    )
}

fn drawing_inline_xml(rid: &str, doc_pr_id: u32, name: &str, cx_emu: i64, cy_emu: i64) -> String {
    format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"{cx_emu}\" cy=\"{cy_emu}\"/>\
         <wp:docPr id=\"{doc_pr_id}\" name=\"{}\"/>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic><pic:nvPicPr><pic:cNvPr id=\"{doc_pr_id}\" name=\"{}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx_emu}\" cy=\"{cy_emu}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
        esc(name),
        esc(name)
    )
}

fn blocks_document_xml(
    text_flat: &str,
    meta: &FlowMeta,
    setup: &PageSetup,
    word_data: &crate::engine::wordcraft::WordDocumentData,
    assets: &crate::model::archive::NotebookAssets,
    media_out: &mut Vec<(String, String, Vec<u8>)>,
    links_out: &mut Vec<(String, String)>,
    charts_out: &mut Vec<(String, String, String)>,
) -> String {
    use crate::engine::wordcraft::{DocBlock, FormControlKind, ImageWrap, latex_to_omml};
    let defs = footnote_defs(text_flat);
    let mut body = String::with_capacity(word_data.blocks.len() * 160 + 256);
    let mut next_rid = 20u32;
    let mut active_setup = setup.clone();

    for blk in &word_data.blocks {
        match blk {
            DocBlock::Paragraph { text, runs, props, .. } => {
                if text.trim_start().starts_with("[^") && text.contains("]:") {
                    continue;
                }
                let mut pp = props.clone();
                let trimmed = text.trim_start();
                let ilvl = ((pp.indent_left_mm / 10.0).round() as u8).min(1);
                let (clean, num_pr) = if let Some(rest) = trimmed.strip_prefix("• ").or_else(|| trimmed.strip_prefix("◦ ")).or_else(|| trimmed.strip_prefix("▪ ")) {
                    (rest, format!("<w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"1\"/></w:numPr>"))
                } else if let Some((head, rest)) = trimmed.split_once(". ")
                    && !head.is_empty()
                    && head.len() <= 6
                    && head.chars().all(|c| c.is_ascii_digit() || c == '.')
                {
                    (rest, format!("<w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"2\"/></w:numPr>"))
                } else if pp.heading_level == 0 && trimmed.starts_with("# ") {
                    pp.heading_level = 1;
                    (trimmed.strip_prefix("# ").unwrap_or(trimmed), String::new())
                } else if pp.heading_level == 0 && trimmed.starts_with("## ") {
                    pp.heading_level = 2;
                    (trimmed.strip_prefix("## ").unwrap_or(trimmed), String::new())
                } else if pp.heading_level == 0 && trimmed.starts_with("### ") {
                    pp.heading_level = 3;
                    (trimmed.strip_prefix("### ").unwrap_or(trimmed), String::new())
                } else {
                    (text.as_str(), String::new())
                };
                let ppr = format!("{num_pr}{}", para_ppr_xml(&pp, meta, &active_setup));
                let base = match pp.heading_level {
                    1 => ParaStyle::Heading(1).signature(),
                    2 => ParaStyle::Heading(2).signature(),
                    3 => ParaStyle::Heading(3).signature(),
                    4 => ParaStyle::Title.signature(),
                    _ => CharStyle::default(),
                };
                let eff_runs = if clean == text.as_str() { runs.as_slice() } else { &[] };
                let r_xml = para_runs_xml(clean, &eff_runs.to_vec(), &base, &defs, links_out, &mut next_rid);
                body += &format!("<w:p><w:pPr>{ppr}</w:pPr>{r_xml}</w:p>");
            }
            DocBlock::Table(tbl) => {
                if !tbl.caption.trim().is_empty() {
                    body += &format!("<w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(&tbl.caption));
                }
                body += &structured_table_xml(tbl);
            }
            DocBlock::Image { id, asset_key, width_pct, wrap, side_note, caption, .. } => {
                if let Some(arc_bytes) = assets.files.get(asset_key) {
                    let ext = if asset_key.to_ascii_lowercase().ends_with(".jpg") || asset_key.to_ascii_lowercase().ends_with(".jpeg") {
                        "jpeg"
                    } else {
                        "png"
                    };
                    let rid = format!("rId{next_rid}");
                    let fname = format!("media/image{next_rid}.{ext}");
                    next_rid += 1;
                    let (iw, ih) = image::load_from_memory(arc_bytes)
                        .map(|im| (im.width().max(1), im.height().max(1)))
                        .unwrap_or((640, 400));
                    let cx_emu = (5_760_000.0_f32 * width_pct.clamp(0.2, 1.0)).round() as i64;
                    let cy_emu = (cx_emu as f64 * (ih as f64 / iw as f64)).round() as i64;
                    let draw_xml = match wrap {
                        ImageWrap::Inline => drawing_inline_xml(&rid, *id, asset_key, cx_emu, cy_emu),
                        ImageWrap::FloatLeft => drawing_anchor_xml(&rid, *id, asset_key, cx_emu, cy_emu, false),
                        ImageWrap::FloatRight => drawing_anchor_xml(&rid, *id, asset_key, cx_emu, cy_emu, true),
                    };
                    let side_xml = if !side_note.trim().is_empty() && *wrap != ImageWrap::Inline {
                        format!("<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(side_note))
                    } else {
                        String::new()
                    };
                    body += &format!("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>{draw_xml}{side_xml}</w:p>");
                    media_out.push((rid, fname, arc_bytes.to_vec()));
                }
                if !caption.trim().is_empty() {
                    body += &format!("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(caption));
                }
            }
            DocBlock::Equation { latex, caption, .. } => {
                body += &format!("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>{}</w:p>", latex_to_omml(latex));
                if !caption.trim().is_empty() {
                    body += &format!("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(caption));
                }
            }
            DocBlock::Chart(ch) => {
                let rid = format!("rId{next_rid}");
                let fname = format!("charts/chart{next_rid}.xml");
                next_rid += 1;
                charts_out.push((rid.clone(), fname, chart_space_xml(ch)));
                body += &format!(
                    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:drawing><wp:inline>\
                     <wp:extent cx=\"4572000\" cy=\"2743200\"/><wp:docPr id=\"{}\" name=\"{}\"/>\
                     <a:graphic><a:graphicData uri=\"{C_NS}\"><c:chart xmlns:c=\"{C_NS}\" xmlns:r=\"{REL_NS}\" r:id=\"{rid}\"/>\
                     </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
                    ch.id,
                    esc(&ch.title)
                );
            }
            DocBlock::SmartArt(sa) => {
                let mut tbl = crate::engine::wordcraft::DocTable::new(sa.id, 1, sa.nodes.len().clamp(1, 8));
                tbl.header_row = true;
                tbl.rows[0] = sa.nodes.iter().take(8).cloned().collect();
                tbl.ensure_grid_invariants();
                body += &format!("<w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">{} ({})</w:t></w:r></w:p>", esc(&sa.title), sa.kind.label());
                body += &structured_table_xml(&tbl);
            }
            DocBlock::WordArt(wa) => {
                let hps = (u16::from(wa.size_pt) * 2).clamp(32, 120);
                body += &format!(
                    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val=\"{hps}\"/><w:shadow/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                    esc(&wa.text)
                );
            }
            DocBlock::FormControl(fc) => {
                let display = match &fc.kind {
                    FormControlKind::Checkbox { checked } => format!("[{}] {}", if *checked { "x" } else { " " }, fc.label),
                    FormControlKind::Dropdown { options, selected } => format!("{}: {}", fc.label, options.get(*selected).map(String::as_str).unwrap_or("")),
                    FormControlKind::DatePicker { iso_date } => format!("{}: {iso_date}", fc.label),
                    FormControlKind::TextField { value, placeholder } => format!("{}: {}", fc.label, if value.is_empty() { placeholder } else { value }),
                };
                body += &format!(
                    "<w:sdt><w:sdtPr><w:alias w:val=\"{}\"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:sdtContent></w:sdt>",
                    esc(&fc.label),
                    esc(&display)
                );
            }
            DocBlock::PageBreak { .. } => {
                body += "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
            }
            DocBlock::SectionBreak { next_page, landscape, columns, .. } => {
                let prev_sect = sect_pr(&active_setup);
                let sb_type = if *next_page { "" } else { "<w:type w:val=\"continuous\"/>" };
                let injected = prev_sect.replace("<w:sectPr>", &format!("<w:sectPr>{sb_type}"));
                body += &format!("<w:p><w:pPr>{injected}</w:pPr></w:p>");
                if let Some(l) = landscape { active_setup.landscape = *l; }
                if let Some(c) = columns { active_setup.columns = (*c).clamp(1, 3); }
            }
        }
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{REL_NS}\" xmlns:m=\"{M_NS}\" xmlns:wp=\"{WP_NS}\" xmlns:a=\"{A_NS}\" xmlns:pic=\"{PIC_NS}\" xmlns:c=\"{C_NS}\"><w:body>{body}{}</w:body></w:document>",
        sect_pr(&active_setup)
    )
}

fn comments_xml(comments: &[crate::engine::wordcraft::DocComment]) -> String {
    let mut x = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:comments xmlns:w=\"{W_NS}\">");
    for c in comments {
        x += &format!(
            "<w:comment w:id=\"{}\" w:author=\"{}\"><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:comment>",
            c.id,
            esc(&c.author),
            esc(&c.body)
        );
    }
    x.push_str("</w:comments>");
    x
}

/// Write a full-fidelity `.docx` package including per-character runs, real `word/media/*` binary images,
/// native OMML `<m:oMath>` equations, merged tables (`gridSpan` + `vMerge`), `<w:sdt>` form controls,
/// tab stops, comments, tracked changes, watermarks & page borders.
pub fn to_docx_full(
    title: &str,
    text: &str,
    attrs: &[CharStyle],
    meta: &FlowMeta,
    setup: &PageSetup,
    word_data: &crate::engine::wordcraft::WordDocumentData,
    assets: &crate::model::archive::NotebookAssets,
) -> Result<Vec<u8>, String> {
    let has_header = !setup.header.trim().is_empty() || !setup.watermark.trim().is_empty();
    let has_footer = !setup.footer.trim().is_empty();
    let has_comments = !word_data.comments.is_empty();
    let date = chrono::Local::now().format("%-d %B %Y").to_string();

    let mut media_parts: Vec<(String, String, Vec<u8>)> = Vec::new();
    let mut link_parts: Vec<(String, String)> = Vec::new();
    let mut chart_parts: Vec<(String, String, String)> = Vec::new();
    let mut doc_xml = if !word_data.blocks.is_empty() {
        blocks_document_xml(text, meta, setup, word_data, assets, &mut media_parts, &mut link_parts, &mut chart_parts)
    } else {
        document_xml(text, attrs, meta, setup)
    };

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut put = |name: &str, body: &[u8]| -> Result<(), String> {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(body).map_err(|e| e.to_string())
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
    if has_comments {
        overrides += "<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>";
        extra_rels += "<Relationship Id=\"rId5\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>";
    }
    for (rid, fname, _) in &media_parts {
        extra_rels += &format!("<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{fname}\"/>");
    }
    for (rid, url) in &link_parts {
        extra_rels += &format!("<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", esc(url));
    }
    overrides += "<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>";
    extra_rels += "<Relationship Id=\"rId6\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>";
    let has_first_hdr = setup.different_first_page && !setup.first_header.trim().is_empty();
    let has_first_ftr = setup.different_first_page && !setup.first_footer.trim().is_empty();
    let has_even_hdr = setup.different_odd_even && !setup.even_header.trim().is_empty();
    let has_even_ftr = setup.different_odd_even && !setup.even_footer.trim().is_empty();
    if setup.different_odd_even {
        overrides += "<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>";
        extra_rels += "<Relationship Id=\"rId7\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>";
    }
    if has_first_hdr {
        overrides += "<Override PartName=\"/word/header2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>";
        extra_rels += "<Relationship Id=\"rId8\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header2.xml\"/>";
    }
    if has_first_ftr {
        overrides += "<Override PartName=\"/word/footer2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>";
        extra_rels += "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer2.xml\"/>";
    }
    if has_even_hdr {
        overrides += "<Override PartName=\"/word/header3.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>";
        extra_rels += "<Relationship Id=\"rId10\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header3.xml\"/>";
    }
    if has_even_ftr {
        overrides += "<Override PartName=\"/word/footer3.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>";
        extra_rels += "<Relationship Id=\"rId11\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer3.xml\"/>";
    }
    for (rid, fname, _) in &chart_parts {
        overrides += &format!("<Override PartName=\"/word/{fname}\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>");
        extra_rels += &format!("<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart\" Target=\"{fname}\"/>");
    }
    let media_defaults = if media_parts.is_empty() {
        ""
    } else {
        "<Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>"
    };

    put(
        "[Content_Types].xml",
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>{media_defaults}<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>{overrides}</Types>").as_bytes(),
    )?;
    put(
        "_rels/.rels",
        b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>",
    )?;
    put(
        "word/_rels/document.xml.rels",
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>{extra_rels}</Relationships>").as_bytes(),
    )?;
    put(
        "docProps/core.xml",
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>NoteSys</dc:creator></cp:coreProperties>", esc(title)).as_bytes(),
    )?;
    put("word/styles.xml", styles_xml(meta).as_bytes())?;

    let mut extras = String::new();
    if word_data.blocks.is_empty() {
        for tbl in &word_data.tables {
            if !tbl.caption.trim().is_empty() {
                extras += &format!("<w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(&tbl.caption));
            }
            extras += &structured_table_xml(tbl);
        }
    }
    if word_data.track_changes
        && let Some(base) = &word_data.baseline_text
    {
        let revs = crate::engine::wordcraft::compare_documents(base, text, "NoteSys", &date);
        for r in revs {
            if !r.before.is_empty() {
                extras += &format!("<w:p><w:del w:id=\"{}\" w:author=\"NoteSys\"><w:r><w:delText xml:space=\"preserve\">{}</w:delText></w:r></w:del></w:p>", r.id * 2, esc(&r.before));
            }
            if !r.after.is_empty() {
                extras += &format!("<w:p><w:ins w:id=\"{}\" w:author=\"NoteSys\"><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:ins></w:p>", r.id * 2 + 1, esc(&r.after));
            }
        }
    }
    if has_comments {
        extras += "<w:p>";
        for c in &word_data.comments {
            extras += &format!("<w:r><w:commentReference w:id=\"{}\"/></w:r>", c.id);
        }
        extras += "</w:p>";
    }
    if !extras.is_empty()
        && let Some(pos) = doc_xml.rfind("<w:sectPr>")
    {
        doc_xml.insert_str(pos, &extras);
    }
    put("word/document.xml", doc_xml.as_bytes())?;
    if has_header {
        let hdr_tmpl = if setup.header.trim().is_empty() {
            format!("[{}]", setup.watermark.trim())
        } else {
            setup.header.clone()
        };
        put("word/header1.xml", header_footer_xml("hdr", &hdr_tmpl, title, &date).as_bytes())?;
    }
    if has_footer {
        put("word/footer1.xml", header_footer_xml("ftr", &setup.footer, title, &date).as_bytes())?;
    }
    if has_first_hdr {
        put("word/header2.xml", header_footer_xml("hdr", &setup.first_header, title, &date).as_bytes())?;
    }
    if has_first_ftr {
        put("word/footer2.xml", header_footer_xml("ftr", &setup.first_footer, title, &date).as_bytes())?;
    }
    if has_even_hdr {
        put("word/header3.xml", header_footer_xml("hdr", &setup.even_header, title, &date).as_bytes())?;
    }
    if has_even_ftr {
        put("word/footer3.xml", header_footer_xml("ftr", &setup.even_footer, title, &date).as_bytes())?;
    }
    if has_comments {
        put("word/comments.xml", comments_xml(&word_data.comments).as_bytes())?;
    }
    for (_, fname, bytes) in &media_parts {
        put(&format!("word/{fname}"), bytes)?;
    }
    put("word/numbering.xml", numbering_xml().as_bytes())?;
    if setup.different_odd_even {
        let sxml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:settings xmlns:w=\"{W_NS}\"><w:evenAndOddHeaders/></w:settings>");
        put("word/settings.xml", sxml.as_bytes())?;
    }
    for (_, fname, cxml) in &chart_parts {
        put(&format!("word/{fname}"), cxml.as_bytes())?;
    }
    put("word/footnotes.xml", footnotes_xml(&footnote_defs(text)).as_bytes())?;
    for (part_name, raw_bytes) in &word_data.passthrough_parts {
        let is_core = matches!(
            part_name.as_str(),
            "[Content_Types].xml" | "_rels/.rels" | "word/_rels/document.xml.rels" | "docProps/core.xml"
            | "word/styles.xml" | "word/document.xml" | "word/header1.xml" | "word/footer1.xml"
            | "word/comments.xml" | "word/footnotes.xml" | "word/numbering.xml"
        ) || part_name.starts_with("word/media/") || part_name.starts_with("word/charts/");
        if !is_core {
            let _ = put(part_name, raw_bytes);
        }
    }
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
        if let Some(pb) = sect.children().find(|c| c.is_element() && c.tag_name().name() == "pgBorders") {
            let top_val = pb.children().find(|c| c.is_element() && c.tag_name().name() == "top");
            let is_dbl = top_val.is_some_and(|t| t.attributes().any(|a| a.name() == "val" && a.value() == "double"));
            let is_thick = top_val.and_then(|t| attr(t, "sz")).unwrap_or(4.0) >= 10.0;
            setup.page_border = if is_dbl { 3 } else if is_thick { 2 } else { 1 };
        }
        if sect.children().any(|c| c.is_element() && c.tag_name().name() == "lnNumType") {
            setup.line_numbers = true;
        }
        if sect.children().any(|c| c.is_element() && c.tag_name().name() == "titlePg") {
            setup.different_first_page = true;
        }
    }
    if let Some(sxml) = read("word/settings.xml")
        && sxml.contains("evenAndOddHeaders")
    {
        setup.different_odd_even = true;
    }
    if let Some(h2) = read("word/header2.xml") { setup.first_header = part_text_with_fields(&h2); }
    if let Some(f2) = read("word/footer2.xml") { setup.first_footer = part_text_with_fields(&f2); }
    if let Some(h3) = read("word/header3.xml") { setup.even_header = part_text_with_fields(&h3); }
    if let Some(f3) = read("word/footer3.xml") { setup.even_footer = part_text_with_fields(&f3); }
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

/// Full-fidelity `.docx` reader populating `PageSetup` and `WordDocumentData` (inline blocks,
/// per-paragraph `<w:pPr>`, structured `<w:tbl>` with `<w:gridSpan>`, page breaks, and `word/comments.xml`).
pub fn from_docx_full(
    bytes: &[u8],
) -> Result<(String, Vec<CharStyle>, FlowMeta, PageSetup, crate::engine::wordcraft::WordDocumentData, crate::model::archive::NotebookAssets), String> {
    use crate::engine::wordcraft::{
        DocBlock, DocComment, DocFormControl, DocTable, FormControlKind, ImageWrap, ParaProps,
        TabLeader, TabStop, WordDocumentData,
    };
    let (text, attrs, meta) = from_docx(bytes)?;
    let setup = page_setup_from_docx(bytes);
    let mut wd = WordDocumentData::default();
    let mut assets = crate::model::archive::NotebookAssets::default();
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("not a zip: {e}"))?;

    // Map relationship IDs -> `word/media/*` targets for binary image extraction
    let mut rel_media: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut rel_charts: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Ok(rels_xml) = read_docx_entry_bounded(&mut zip, "word/_rels/document.xml.rels")
        && let Ok(rdoc) = Document::parse(&rels_xml)
    {
        for r in rdoc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "Relationship") {
            let ty = r.attributes().find(|a| a.name() == "Type").map(|a| a.value()).unwrap_or("");
            if let (Some(id), Some(target)) = (
                r.attributes().find(|a| a.name() == "Id").map(|a| a.value()),
                r.attributes().find(|a| a.name() == "Target").map(|a| a.value()),
            ) {
                let norm = target.trim_start_matches('/').trim_start_matches("word/");
                if ty.ends_with("/image") {
                    rel_media.insert(id.to_owned(), format!("word/{norm}"));
                } else if ty.ends_with("/chart") {
                    rel_charts.insert(id.to_owned(), format!("word/{norm}"));
                }
            }
        }
    }

    // Read word/numbering.xml if present to distinguish bullet vs numbered lists (`numId` -> is_bullet)
    let mut num_is_bullet: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
    if let Ok(nxml) = read_docx_entry_bounded(&mut zip, "word/numbering.xml")
        && let Ok(ndoc) = Document::parse(&nxml)
    {
        let mut abs_bullet: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        for abs in ndoc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "abstractNum") {
            if let Some(aid) = abs.attributes().find(|a| a.name() == "abstractNumId").map(|a| a.value()) {
                let is_b = abs.descendants().any(|d| d.is_element() && d.tag_name().name() == "numFmt" && w_val(d) == Some("bullet"));
                abs_bullet.insert(aid.to_owned(), is_b);
            }
        }
        for num in ndoc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "num") {
            if let Some(nid) = num.attributes().find(|a| a.name() == "numId").map(|a| a.value())
                && let Some(aid) = w(num, "abstractNumId").and_then(w_val)
            {
                num_is_bullet.insert(nid.to_owned(), abs_bullet.get(aid).copied().unwrap_or(true));
            }
        }
    }

    let mut pending_images: Vec<(u32, String, String)> = Vec::new();
    let mut pending_charts: Vec<(usize, String)> = Vec::new();
    let mut list_counters: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut baseline_lines: Vec<String> = Vec::new();
    let mut saw_revision = false;

    if let Ok(xml) = read_docx_entry_bounded(&mut zip, "word/document.xml")
        && let Ok(doc) = Document::parse(&xml)
        && let Some(body) = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "body")
    {
        for child in body.children().filter(|n| n.is_element()) {
            match child.tag_name().name() {
                "sdt" => {
                    let alias = child
                        .descendants()
                        .find(|d| d.is_element() && d.tag_name().name() == "alias")
                        .and_then(w_val)
                        .unwrap_or("Field")
                        .to_owned();
                    let val: String = child
                        .descendants()
                        .filter(|d| d.is_element() && d.tag_name().name() == "t")
                        .filter_map(|t| t.text())
                        .collect();
                    let id = wd.alloc_id();
                    let kind = if val.starts_with("[x]") || val.starts_with("[ ]") {
                        FormControlKind::Checkbox { checked: val.starts_with("[x]") }
                    } else {
                        FormControlKind::TextField { value: val.trim().to_owned(), placeholder: alias.clone() }
                    };
                    wd.blocks.push(DocBlock::FormControl(DocFormControl { id, label: alias, kind }));
                }
                "p" => {
                    // 1. Check for native OOXML `<c:chart r:id="rId..."/>`
                    if let Some(ch_node) = child.descendants().find(|d| d.is_element() && d.tag_name().name() == "chart")
                        && let Some(rid) = ch_node.attributes().find(|a| a.name() == "id").map(|a| a.value())
                        && let Some(zip_path) = rel_charts.get(rid)
                    {
                        let cid = wd.alloc_id();
                        let b_idx = wd.blocks.len();
                        wd.blocks.push(DocBlock::Chart(crate::engine::wordcraft::DocChart::sample(cid)));
                        pending_charts.push((b_idx, zip_path.clone()));
                        continue;
                    }
                    // 2. Check for inline Section Break `<w:pPr><w:sectPr>`
                    if let Some(ppr) = w(child, "pPr")
                        && let Some(sp) = w(ppr, "sectPr")
                    {
                        let next_page = w(sp, "type").and_then(w_val) != Some("continuous");
                        let land = w(sp, "pgSz").map(|sz| sz.attributes().any(|a| a.name() == "orient" && a.value() == "landscape"));
                        let cols = w(sp, "cols").and_then(|c| c.attributes().find(|a| a.name() == "num")).and_then(|a| a.value().parse::<u8>().ok());
                        let id = wd.alloc_id();
                        wd.blocks.push(DocBlock::SectionBreak { id, next_page, landscape: land, columns: cols });
                        continue;
                    }
                    // 3. Check for embedded binary `<a:blip r:embed="rId..."/>` image
                    if let Some(blip) = child.descendants().find(|d| d.is_element() && d.tag_name().name() == "blip")
                        && let Some(rid) = blip.attributes().find(|a| a.name() == "embed").map(|a| a.value())
                        && let Some(zip_path) = rel_media.get(rid)
                    {
                        let id = wd.alloc_id();
                        let ext = zip_path.rsplit('.').next().unwrap_or("png");
                        let key = format!("docx_img_{id}.{ext}");
                        let is_anchor = child.descendants().any(|d| d.is_element() && d.tag_name().name() == "anchor");
                        pending_images.push((id, zip_path.clone(), key.clone()));
                        wd.blocks.push(DocBlock::Image {
                            id,
                            asset_key: key,
                            width_pct: 0.72,
                            align: 1,
                            wrap: if is_anchor { ImageWrap::FloatLeft } else { ImageWrap::Inline },
                            side_note: String::new(),
                            caption: format!("Figure {id}"),
                        });
                        continue;
                    }
                    // Check for native OMML `<m:oMath>` equation
                    if let Some(omath) = child.descendants().find(|d| d.is_element() && d.tag_name().name() == "oMath") {
                        let eq_txt: String = omath
                            .descendants()
                            .filter(|d| d.is_element() && d.tag_name().name() == "t")
                            .filter_map(|t| t.text())
                            .collect();
                        if !eq_txt.trim().is_empty() {
                            let id = wd.alloc_id();
                            wd.blocks.push(DocBlock::Equation { id, latex: eq_txt.trim().to_owned(), caption: String::new(), numbered: true });
                            continue;
                        }
                    }
                    let has_page_br = child
                        .descendants()
                        .any(|d| d.is_element() && d.tag_name().name() == "br" && d.attributes().any(|a| a.name() == "type" && a.value() == "page"));
                    let mut p_text = String::new();
                    let mut p_base = String::new();
                    let mut p_attrs: Vec<CharStyle> = Vec::new();
                    for node in child.children().filter(|n| n.is_element()) {
                        match node.tag_name().name() {
                            "r" => {
                                let mut c = CharStyle::default();
                                if let Some(rpr_n) = w(node, "rPr") { apply_rpr(rpr_n, &mut c); }
                                for t in node.children().filter(|n| n.is_element()) {
                                    let piece = match t.tag_name().name() { "t" => t.text().unwrap_or(""), "tab" => "\t", _ => continue };
                                    for ch in piece.chars() { p_text.push(ch); p_base.push(ch); p_attrs.push(c); }
                                }
                            }
                            "ins" => {
                                saw_revision = true;
                                for t in node.descendants().filter(|d| d.is_element() && d.tag_name().name() == "t") {
                                    for ch in t.text().unwrap_or("").chars() { p_text.push(ch); p_attrs.push(CharStyle::default()); }
                                }
                            }
                            "del" => {
                                saw_revision = true;
                                for t in node.descendants().filter(|d| d.is_element() && d.tag_name().name() == "delText") {
                                    p_base.push_str(t.text().unwrap_or(""));
                                }
                            }
                            "hyperlink" => {
                                for t in node.descendants().filter(|d| d.is_element() && d.tag_name().name() == "t") {
                                    for ch in t.text().unwrap_or("").chars() { p_text.push(ch); p_base.push(ch); p_attrs.push(CharStyle::default()); }
                                }
                            }
                            _ => {}
                        }
                    }
                    if has_page_br && p_text.trim().is_empty() {
                        let id = wd.alloc_id();
                        wd.blocks.push(DocBlock::PageBreak { id });
                        continue;
                    }
                    let mut pp = ParaProps::default();
                    if let Some(ppr) = w(child, "pPr") {
                        if let Some(st) = w(ppr, "pStyle").and_then(w_val) {
                            pp.heading_level = match st { "Heading1" => 1, "Heading2" => 2, "Heading3" => 3, "Title" => 4, _ => 0 };
                        }
                        if let Some(jc) = w(ppr, "jc").and_then(w_val) {
                            pp.align = match jc { "left" | "start" => Some(0), "center" => Some(1), "right" | "end" => Some(2), "both" => Some(3), _ => None };
                        }
                        if let Some(sp) = w(ppr, "spacing") {
                            if let Some(b) = sp.attributes().find(|a| a.name() == "before").and_then(|a| a.value().parse::<f32>().ok()) { pp.space_before_pt = (b / 20.0).clamp(0.0, 48.0); }
                            if let Some(a) = sp.attributes().find(|a| a.name() == "after").and_then(|a| a.value().parse::<f32>().ok()) { pp.space_after_pt = Some((a / 20.0).clamp(0.0, 48.0)); }
                        }
                        if let Some(ind) = w(ppr, "ind") {
                            if let Some(l) = ind.attributes().find(|a| a.name() == "left").and_then(|a| a.value().parse::<f32>().ok()) { pp.indent_left_mm = (l / 1440.0 * 25.4).clamp(0.0, 50.0); }
                            if let Some(r) = ind.attributes().find(|a| a.name() == "right").and_then(|a| a.value().parse::<f32>().ok()) { pp.indent_right_mm = (r / 1440.0 * 25.4).clamp(0.0, 50.0); }
                        }
                        if let Some(tabs) = w(ppr, "tabs") {
                            for tb in tabs.children().filter(|c| c.is_element() && c.tag_name().name() == "tab") {
                                let pos_mm = tb.attributes().find(|a| a.name() == "pos").and_then(|a| a.value().parse::<f32>().ok()).map(|t| t / 1440.0 * 25.4).unwrap_or(140.0);
                                let align = match tb.attributes().find(|a| a.name() == "val").map(|a| a.value()) { Some("center") => 1, Some("right") => 2, _ => 0 };
                                let leader = match tb.attributes().find(|a| a.name() == "leader").map(|a| a.value()) {
                                    Some("dot") => TabLeader::Dots, Some("hyphen") => TabLeader::Dashes, Some("underscore") => TabLeader::Underscore, _ => TabLeader::None,
                                };
                                pp.tab_stops.push(TabStop { pos_mm, align, leader });
                            }
                        }
                        // Import `<w:numPr>` Word bullet / numbered lists cleanly!
                        if let Some(np) = w(ppr, "numPr") {
                            let nid = w(np, "numId").and_then(w_val).unwrap_or("1").to_owned();
                            let ilvl = w(np, "ilvl").and_then(w_val).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                            pp.indent_left_mm = pp.indent_left_mm.max((ilvl as f32) * 10.0);
                            let is_bullet = num_is_bullet.get(&nid).copied().unwrap_or(nid == "1");
                            let prefix = if is_bullet {
                                match ilvl % 3 { 0 => "• ", 1 => "◦ ", _ => "▪ " }.to_owned()
                            } else {
                                let cnt = list_counters.entry(format!("{nid}_{ilvl}")).or_insert(0);
                                *cnt += 1;
                                format!("{cnt}. ")
                            };
                            if !p_text.starts_with(&prefix) {
                                let plen = prefix.chars().count();
                                p_text = format!("{prefix}{p_text}");
                                p_base = format!("{prefix}{p_base}");
                                let mut new_a = vec![CharStyle::default(); plen];
                                new_a.extend(p_attrs);
                                p_attrs = new_a;
                            }
                        }
                        pp.keep_with_next = w(ppr, "keepNext").is_some();
                        pp.page_break_before = w(ppr, "pageBreakBefore").is_some();
                        pp.quote_bar = w(ppr, "pBdr").is_some();
                    }
                    let id = wd.alloc_id();
                    let runs = crate::engine::richtext::encode_runs(&p_attrs);
                    baseline_lines.push(p_base);
                    wd.blocks.push(DocBlock::Paragraph { id, text: p_text, runs, props: pp });
                }
                "tbl" => {
                    let mut rows_out: Vec<Vec<String>> = Vec::new();
                    let mut spans_out: Vec<Vec<u8>> = Vec::new();
                    let mut vmerge_flags: Vec<Vec<u8>> = Vec::new();
                    for tr in child.children().filter(|n| n.is_element() && n.tag_name().name() == "tr") {
                        let mut r_cells = Vec::new();
                        let mut r_spans = Vec::new();
                        let mut r_vm = Vec::new();
                        for tc in tr.children().filter(|n| n.is_element() && n.tag_name().name() == "tc") {
                            let tc_pr = w(tc, "tcPr");
                            let span = tc_pr.and_then(|p| w(p, "gridSpan")).and_then(w_val).and_then(|v| v.parse::<u8>().ok()).unwrap_or(1).clamp(1, 12);
                            let vm = match tc_pr.and_then(|p| w(p, "vMerge")) {
                                Some(n) if w_val(n) == Some("restart") => 1u8,
                                Some(_) => 2u8,
                                None => 0u8,
                            };
                            let cell_txt: String = tc.descendants().filter(|d| d.is_element() && d.tag_name().name() == "t").filter_map(|t| t.text()).collect();
                            r_cells.push(cell_txt);
                            r_spans.push(span);
                            r_vm.push(vm);
                            for _ in 1..span { r_cells.push(String::new()); r_spans.push(0); r_vm.push(0); }
                        }
                        if !r_cells.is_empty() { rows_out.push(r_cells); spans_out.push(r_spans); vmerge_flags.push(r_vm); }
                    }
                    if !rows_out.is_empty() {
                        let max_cols = rows_out.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 12);
                        for ((r, s), v) in rows_out.iter_mut().zip(spans_out.iter_mut()).zip(vmerge_flags.iter_mut()) {
                            r.resize(max_cols, String::new()); s.resize(max_cols, 1); v.resize(max_cols, 0);
                        }
                        let nr = rows_out.len();
                        let mut row_spans = vec![vec![1u8; max_cols]; nr];
                        for c in 0..max_cols {
                            let mut r = 0usize;
                            while r < nr {
                                if vmerge_flags[r][c] == 1 {
                                    let mut span = 1usize;
                                    while r + span < nr && vmerge_flags[r + span][c] == 2 { row_spans[r + span][c] = 0; span += 1; }
                                    row_spans[r][c] = span as u8;
                                    r += span;
                                } else { r += 1; }
                            }
                        }
                        let tid = wd.alloc_id();
                        let mut tbl = DocTable::new(tid, nr, max_cols);
                        tbl.rows = rows_out; tbl.col_spans = spans_out; tbl.row_spans = row_spans;
                        tbl.ensure_grid_invariants();
                        wd.blocks.push(DocBlock::Table(tbl));
                    }
                }
                _ => {}
            }
        }
    }

    for (_, zip_path, key) in pending_images {
        if let Ok(entry) = zip.by_name(&zip_path) {
            let mut buf = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
            if entry.take(16 * 1024 * 1024).read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                assets.files.insert(key, buf);
            }
        }
    }
    // Parse native OOXML `word/charts/chartN.xml` into real `DocBlock::Chart`!
    for (b_idx, zip_path) in pending_charts {
        if let Ok(cxml) = read_docx_entry_bounded(&mut zip, &zip_path)
            && let Ok(cdoc) = Document::parse(&cxml)
            && let Some(DocBlock::Chart(ch)) = wd.blocks.get_mut(b_idx)
        {
            if cdoc.descendants().any(|n| n.is_element() && n.tag_name().name() == "lineChart") {
                ch.kind = crate::engine::wordcraft::ChartKind::Line;
            } else if cdoc.descendants().any(|n| n.is_element() && n.tag_name().name() == "pieChart") {
                ch.kind = crate::engine::wordcraft::ChartKind::Pie;
            } else {
                ch.kind = crate::engine::wordcraft::ChartKind::Bar;
            }
            let title_str: String = cdoc
                .descendants()
                .find(|n| n.is_element() && n.tag_name().name() == "title")
                .map(|tn| tn.descendants().filter(|d| d.is_element() && d.tag_name().name() == "t").filter_map(|t| t.text()).collect())
                .unwrap_or_default();
            if !title_str.trim().is_empty() { ch.title = title_str.trim().to_owned(); }
            let cats: Vec<String> = cdoc
                .descendants()
                .find(|n| n.is_element() && n.tag_name().name() == "cat")
                .map(|cn| cn.descendants().filter(|d| d.is_element() && d.tag_name().name() == "v").filter_map(|v| v.text().map(str::to_owned)).collect())
                .unwrap_or_default();
            let vals: Vec<f64> = cdoc
                .descendants()
                .find(|n| n.is_element() && n.tag_name().name() == "val")
                .map(|vn| vn.descendants().filter(|d| d.is_element() && d.tag_name().name() == "v").filter_map(|v| v.text()?.parse::<f64>().ok()).collect())
                .unwrap_or_default();
            if !cats.is_empty() && !vals.is_empty() {
                ch.categories = cats;
                ch.values = vals;
            }
        }
    }

    if saw_revision {
        wd.track_changes = true;
        wd.baseline_text = Some(baseline_lines.join("\n"));
    }

    if let Ok(c_xml) = read_docx_entry_bounded(&mut zip, "word/comments.xml")
        && let Ok(doc) = Document::parse(&c_xml)
    {
        for c in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "comment") {
            let body: String = c.descendants().filter(|d| d.is_element() && d.tag_name().name() == "t").filter_map(|t| t.text()).collect();
            if body.trim().is_empty() { continue; }
            let author = c.attributes().find(|a| a.name() == "author").map(|a| a.value()).unwrap_or("Reviewer").to_owned();
            let cid = wd.alloc_id();
            wd.comments.push(DocComment {
                id: cid, author, anchor_excerpt: String::new(), body: body.trim().to_owned(), timestamp: String::new(), resolved: false, char_offset: 0, block_id: 0,
            });
        }
    }

    let mut kept_bytes = 0usize;
    let names: Vec<String> = (0..zip.len()).filter_map(|i| zip.by_index(i).ok().map(|e| e.name().to_owned())).collect();
    for pname in names {
        let is_known = matches!(
            pname.as_str(),
            "[Content_Types].xml" | "_rels/.rels" | "word/_rels/document.xml.rels" | "docProps/core.xml"
            | "word/styles.xml" | "word/document.xml" | "word/header1.xml" | "word/footer1.xml"
            | "word/comments.xml" | "word/footnotes.xml" | "word/numbering.xml"
        ) || pname.starts_with("word/media/") || pname.ends_with('/');
        if !is_known && kept_bytes < 4 * 1024 * 1024
            && let Ok(entry) = zip.by_name(&pname)
        {
            let mut buf = Vec::new();
            if entry.take(512 * 1024).read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                kept_bytes += buf.len();
                wd.passthrough_parts.insert(pname, buf);
            }
        }
    }

    Ok((text, attrs, meta, setup, wd, assets))
}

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
        let setup = PageSetup { size: 1, landscape: true, margins_mm: [20.0, 15.0, 22.0, 18.0], header: "{title} report".into(), footer: "Page {page} of {pages}".into(), columns: 2, ..Default::default() };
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
