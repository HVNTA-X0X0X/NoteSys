use crate::error::OcrError;
use crate::types::{BlockKind, OcrDocument, OcrPage};
use std::fmt::Write;

/// Render a full document into clean GitHub-Flavored Markdown.
pub fn to_markdown(doc: &OcrDocument) -> String {
    let mut out = String::new();
    let multi_page = doc.pages.len() > 1;
    for (pi, page) in doc.pages.iter().enumerate() {
        if multi_page && pi > 0 {
            if !out.ends_with("\n\n") {
                out.push_str("\n\n");
            }
            let _ = writeln!(out, "---\n");
        }
        append_page_markdown(page, &mut out);
    }
    out.trim().to_string()
}

pub fn page_to_markdown(page: &OcrPage) -> String {
    let mut out = String::new();
    append_page_markdown(page, &mut out);
    out.trim().to_string()
}

fn append_page_markdown(page: &OcrPage, out: &mut String) {
    let mut prev_was_list = false;
    for blk in &page.blocks {
        let is_list = matches!(blk.kind, BlockKind::ListItem { .. });
        if !out.is_empty() && !(prev_was_list && is_list) {
            out.push('\n');
        }
        match &blk.kind {
            BlockKind::Heading { level } => {
                let hashes = "#".repeat((*level).clamp(1, 6) as usize);
                let _ = writeln!(out, "{hashes} {}", blk.text.trim());
            }
            BlockKind::Paragraph => {
                let formatted = crate::math::wrap_inline_math(blk.text.trim());
                let _ = writeln!(out, "{formatted}");
            }
            BlockKind::ListItem { indent, .. } => {
                let pad = "  ".repeat(*indent as usize);
                let _ = writeln!(out, "{pad}{}", blk.text.trim());
            }
            BlockKind::Table { rows } => {
                if rows.is_empty() {
                    let _ = writeln!(out, "{}", blk.text.trim());
                } else {
                    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                    let mut widths = vec![3usize; cols];
                    for row in rows {
                        for (ci, cell) in row.iter().enumerate() {
                            widths[ci] = widths[ci].max(cell.trim().len());
                        }
                    }
                    for (ri, row) in rows.iter().enumerate() {
                        out.push('|');
                        for (ci, &w) in widths.iter().enumerate().take(cols) {
                            let val = row.get(ci).map(|s| s.trim()).unwrap_or("");
                            let _ = write!(out, " {:<w$} |", val, w = w);
                        }
                        out.push('\n');
                        if ri == 0 {
                            out.push('|');
                            for &w in &widths {
                                let _ = write!(out, " {} |", "-".repeat(w));
                            }
                            out.push('\n');
                        }
                    }
                }
            }
            BlockKind::Formula { latex } => {
                let expr = latex.as_deref().unwrap_or(blk.text.as_str()).trim();
                if expr.starts_with("$$") {
                    let _ = writeln!(out, "{expr}");
                } else {
                    let _ = writeln!(out, "$$\n{expr}\n$$");
                }
            }
            BlockKind::CodeBlock => {
                let _ = writeln!(out, "```\n{}\n```", blk.text.trim_end());
            }
        }
        prev_was_list = is_list;
    }
}

/// Render document as plain reading-order text.
pub fn to_plain_text(doc: &OcrDocument) -> String {
    let mut out = String::new();
    for (pi, page) in doc.pages.iter().enumerate() {
        if pi > 0 && !out.is_empty() {
            out.push_str("\n\n");
        }
        for blk in &page.blocks {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(blk.text.trim());
            out.push('\n');
        }
    }
    out.trim().to_string()
}

/// Serialize document to JSON.
pub fn to_json(doc: &OcrDocument, pretty: bool) -> Result<String, OcrError> {
    if pretty {
        Ok(serde_json::to_string_pretty(doc)?)
    } else {
        Ok(serde_json::to_string(doc)?)
    }
}

/// Export document in standard 12-column Tesseract TSV format:
/// `level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext`
pub fn to_tsv(doc: &OcrDocument) -> String {
    let mut out = String::from(
        "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n",
    );
    for (pi, page) in doc.pages.iter().enumerate() {
        let pnum = pi + 1;
        let _ = writeln!(
            out,
            "1\t{pnum}\t0\t0\t0\t0\t0\t0\t{}\t{}\t-1\t",
            page.width, page.height
        );
        for (bi, blk) in page.blocks.iter().enumerate() {
            let bnum = bi + 1;
            let bx = blk.bbox.x.round() as i32;
            let by = blk.bbox.y.round() as i32;
            let bw = blk.bbox.width.round() as i32;
            let bh = blk.bbox.height.round() as i32;
            let _ = writeln!(out, "2\t{pnum}\t{bnum}\t0\t0\t0\t{bx}\t{by}\t{bw}\t{bh}\t-1\t");
            let _ = writeln!(out, "3\t{pnum}\t{bnum}\t1\t0\t0\t{bx}\t{by}\t{bw}\t{bh}\t-1\t");

            for (li, line) in blk.lines.iter().enumerate() {
                let lnum = li + 1;
                let lx = line.bbox.x.round() as i32;
                let ly = line.bbox.y.round() as i32;
                let lw = line.bbox.width.round() as i32;
                let lh = line.bbox.height.round() as i32;
                let _ = writeln!(
                    out,
                    "4\t{pnum}\t{bnum}\t1\t{lnum}\t0\t{lx}\t{ly}\t{lw}\t{lh}\t-1\t"
                );

                let words: Vec<&str> = line.text.split_whitespace().collect();
                let total_chars: usize = words.iter().map(|w| w.len()).sum::<usize>().max(1);
                let mut cursor_x = line.bbox.x;
                for (wi, w) in words.iter().enumerate() {
                    let wnum = wi + 1;
                    let frac = w.len() as f32 / total_chars as f32;
                    let ww = (line.bbox.width * frac).max(1.0);
                    let conf_pct = (line.confidence * 100.0).clamp(0.0, 100.0);
                    let clean_w = w.replace(['\t', '\r', '\n'], " ");
                    let _ = writeln!(
                        out,
                        "5\t{pnum}\t{bnum}\t1\t{lnum}\t{wnum}\t{}\t{ly}\t{}\t{lh}\t{conf_pct:.2}\t{clean_w}",
                        cursor_x.round() as i32,
                        ww.round() as i32,
                    );
                    cursor_x += ww;
                }
            }
        }
    }
    out
}

/// Export document in W3C / Tesseract-compatible XHTML hOCR format.
pub fn to_hocr(doc: &OcrDocument) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">
<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="en" lang="en">
<head>
  <title>apex-ocr hOCR Output</title>
  <meta http-equiv="Content-Type" content="text/html;charset=utf-8" />
  <meta name="ocr-system" content="apex-ocr" />
  <meta name="ocr-capabilities" content="ocr_page ocr_carea ocr_par ocr_line ocrx_word" />
</head>
<body>
"#,
    );

    let mut global_block_id = 1usize;
    let mut global_line_id = 1usize;
    let mut global_word_id = 1usize;

    for (pi, page) in doc.pages.iter().enumerate() {
        let pnum = pi + 1;
        let _ = writeln!(
            out,
            r#"  <div class="ocr_page" id="page_{pnum}" title="bbox 0 0 {} {}; ppageno {pi}">"#,
            page.width, page.height
        );
        for blk in &page.blocks {
            let bid = global_block_id;
            global_block_id += 1;
            let bx1 = blk.bbox.x.round() as i32;
            let by1 = blk.bbox.y.round() as i32;
            let bx2 = blk.bbox.right().round() as i32;
            let by2 = blk.bbox.bottom().round() as i32;
            let _ = writeln!(
                out,
                r#"    <div class="ocr_carea" id="block_{bid}" title="bbox {bx1} {by1} {bx2} {by2}">"#
            );
            let _ = writeln!(
                out,
                r#"      <p class="ocr_par" id="par_{bid}" title="bbox {bx1} {by1} {bx2} {by2}">"#
            );
            for line in &blk.lines {
                let lid = global_line_id;
                global_line_id += 1;
                let lx1 = line.bbox.x.round() as i32;
                let ly1 = line.bbox.y.round() as i32;
                let lx2 = line.bbox.right().round() as i32;
                let ly2 = line.bbox.bottom().round() as i32;
                let lconf = (line.confidence * 100.0).round() as i32;
                let _ = writeln!(
                    out,
                    r#"        <span class="ocr_line" id="line_{lid}" title="bbox {lx1} {ly1} {lx2} {ly2}; x_wconf {lconf}">"#
                );

                let words: Vec<&str> = line.text.split_whitespace().collect();
                let total_chars: usize = words.iter().map(|w| w.len()).sum::<usize>().max(1);
                let mut cursor_x = line.bbox.x;
                for w in words {
                    let wid = global_word_id;
                    global_word_id += 1;
                    let frac = w.len() as f32 / total_chars as f32;
                    let ww = (line.bbox.width * frac).max(1.0);
                    let wx1 = cursor_x.round() as i32;
                    let wx2 = (cursor_x + ww).round() as i32;
                    cursor_x += ww;
                    let _ = writeln!(
                        out,
                        r#"          <span class="ocrx_word" id="word_{wid}" title="bbox {wx1} {ly1} {wx2} {ly2}; x_wconf {lconf}">{}</span>"#,
                        escape_html(w)
                    );
                }
                out.push_str("        </span>\n");
            }
            out.push_str("      </p>\n    </div>\n");
        }
        out.push_str("  </div>\n");
    }
    out.push_str("</body>\n</html>\n");
    out
}

/// Generate a standalone interactive HTML+SVG overlay viewer (FastOCR-inspired click-to-copy boxes
/// color-coded by recognition confidence).
pub fn to_html_overlay(page: &OcrPage, image_src: &str) -> String {
    let w = page.width.max(1);
    let h = page.height.max(1);
    let mut boxes_svg = String::new();
    for (idx, line) in page.raw_lines.iter().enumerate() {
        let color = if line.confidence >= 0.90 {
            "#10b981"
        } else if line.confidence >= 0.78 {
            "#f59e0b"
        } else {
            "#ef4444"
        };
        let escaped = escape_html(&line.text);
        let _ = writeln!(
            boxes_svg,
            r#"<rect class="ocr-box" data-idx="{idx}" data-text="{escaped}" data-conf="{:.2}" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" stroke="{color}" fill="{color}22" stroke-width="2" rx="3"><title>[{:.0}%] {escaped}</title></rect>"#,
            line.confidence * 100.0,
            line.bbox.x,
            line.bbox.y,
            line.bbox.width,
            line.bbox.height,
            line.confidence * 100.0
        );
    }

    let md_escaped = escape_html(&page_to_markdown(page));
    let img_escaped = escape_html(image_src);

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>apex-ocr Interactive Overlay</title>
<style>
  body {{ margin: 0; font-family: system-ui, sans-serif; background: #0f172a; color: #e2e8f0; display: grid; grid-template-columns: 1fr 420px; height: 100vh; }}
  .canvas {{ overflow: auto; padding: 16px; display: flex; justify-content: center; align-items: flex-start; }}
  .stack {{ position: relative; display: inline-block; max-width: 100%; }}
  .stack img {{ display: block; max-width: 100%; height: auto; border-radius: 6px; }}
  .stack svg {{ position: absolute; inset: 0; width: 100%; height: 100%; }}
  .ocr-box {{ cursor: pointer; transition: fill-opacity 120ms; }}
  .ocr-box:hover {{ stroke-width: 3; fill-opacity: 0.45; }}
  aside {{ border-left: 1px solid #1e293b; padding: 16px; overflow: auto; background: #111827; }}
  pre {{ white-space: pre-wrap; background: #0b1220; padding: 12px; border-radius: 6px; font-size: 13px; border: 1px solid #1e293b; }}
  .toast {{ position: fixed; bottom: 16px; left: 16px; background: #10b981; color: #06281e; padding: 8px 14px; border-radius: 6px; font-weight: 600; display: none; }}
</style>
</head>
<body>
<div class="canvas">
  <div class="stack">
    <img src="{img_escaped}" alt="OCR source" />
    <svg viewBox="0 0 {w} {h}" preserveAspectRatio="none">{boxes_svg}</svg>
  </div>
</div>
<aside>
  <h3>apex-ocr Markdown</h3>
  <p style="font-size:12px;color:#94a3b8;">Click any bounding box on the image to copy its text. Green &ge;90%, Amber &ge;78%, Red &lt;78%.</p>
  <pre id="md">{md_escaped}</pre>
</aside>
<div class="toast" id="toast">Copied!</div>
<script>
  const toast = document.getElementById('toast');
  document.querySelectorAll('.ocr-box').forEach(el => {{
    el.addEventListener('click', async () => {{
      const txt = el.dataset.text || '';
      try {{ await navigator.clipboard.writeText(txt); }} catch (_) {{}}
      toast.textContent = `Copied (${{el.dataset.conf}}%): ${{txt.slice(0, 48)}}`;
      toast.style.display = 'block';
      clearTimeout(window.__t);
      window.__t = setTimeout(() => toast.style.display = 'none', 1800);
    }});
  }});
</script>
</body>
</html>
"#
    )
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BBox, DocumentBlock, OcrPreset, Quad, TextLine, TimingReport};

    #[test]
    fn exports_valid_tsv_and_hocr() {
        let bbox = BBox::new(10.0, 20.0, 120.0, 24.0);
        let line = TextLine {
            text: "Hello World".to_string(),
            confidence: 0.95,
            bbox,
            quad: Quad::from_bbox(bbox),
            angle_deg: 0.0,
            escalated: false,
            is_formula_candidate: false,
        };
        let doc = OcrDocument {
            pages: vec![OcrPage {
                page_index: 0,
                width: 600,
                height: 400,
                skew_angle_deg: 0.0,
                detected_preset: OcrPreset::Screenshot,
                blocks: vec![DocumentBlock {
                    kind: BlockKind::Paragraph,
                    bbox,
                    text: "Hello World".to_string(),
                    confidence: 0.95,
                    lines: vec![line.clone()],
                    needs_escalation: false,
                }],
                raw_lines: vec![line],
                escalation_candidates: vec![],
                timing: TimingReport::default(),
            }],
            markdown: String::new(),
            plain_text: String::new(),
            total_timing: TimingReport::default(),
        };

        let tsv = to_tsv(&doc);
        let rows: Vec<&str> = tsv.lines().collect();
        assert_eq!(rows[0].split('\t').count(), 12);
        assert!(rows.iter().any(|r| r.ends_with("\tHello")));
        assert!(rows.iter().any(|r| r.ends_with("\tWorld")));

        let hocr = to_hocr(&doc);
        assert!(hocr.contains(r#"class="ocr_page""#));
        assert!(hocr.contains(r#"class="ocr_line""#));
        assert!(hocr.contains(r#"class="ocrx_word""#));
        assert!(hocr.contains("x_wconf 95"));
    }
}
