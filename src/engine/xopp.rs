//! Xournal++ (`.xopp`) importer and exporter inspired by Xournal++ / `dot`.
//!
//! Parses gzipped or plain-UTF-8 Xournal++ XML pages, solid paper rulings,
//! pressure-weighted `<stroke>` paths, and `<text>` boxes cleanly into NoteSys
//! `Notebook` pages, and round-trips NoteSys pages back to gzipped `.xopp`.

use std::io::Write;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

use crate::model::archive::NotebookAssets;
use crate::model::document::{CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme};
use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample, TextBox};

const PT_TO_MM: f32 = 25.4 / 72.0;
const MM_TO_PT: f32 = 72.0 / 25.4;

fn parse_xopp_color(raw: Option<&str>) -> RgbaColor {
    let Some(s) = raw.map(str::trim) else {
        return RgbaColor::rgb(20, 22, 26);
    };
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 8
            && let Ok(v) = u32::from_str_radix(hex, 16)
        {
            return RgbaColor::new(
                ((v >> 24) & 0xFF) as u8,
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            );
        }
        if hex.len() == 6
            && let Ok(v) = u32::from_str_radix(hex, 16)
        {
            return RgbaColor::rgb(((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8);
        }
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => RgbaColor::rgb(20, 22, 26),
        "blue" => RgbaColor::rgb(0, 102, 255),
        "red" => RgbaColor::rgb(225, 36, 36),
        "green" => RgbaColor::rgb(0, 168, 84),
        "gray" | "grey" => RgbaColor::rgb(128, 128, 134),
        "lightblue" => RgbaColor::rgb(96, 178, 255),
        "lightgreen" => RgbaColor::rgb(100, 220, 130),
        "magenta" => RgbaColor::rgb(214, 51, 132),
        "orange" => RgbaColor::rgb(255, 132, 0),
        "yellow" => RgbaColor::rgb(255, 220, 0),
        "white" => RgbaColor::rgb(255, 255, 255),
        _ => RgbaColor::rgb(20, 22, 26),
    }
}

fn template_from_xopp_style(style: Option<&str>) -> PaperTemplate {
    match style.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "lined" | "ruled" => PaperTemplate::RuledWide,
        "graph" => PaperTemplate::Grid,
        "dotted" => PaperTemplate::Dotted,
        _ => PaperTemplate::Blank,
    }
}

fn xopp_style_from_template(t: PaperTemplate) -> &'static str {
    match t {
        PaperTemplate::RuledWide | PaperTemplate::RuledNarrow | PaperTemplate::LegalPad => "ruled",
        PaperTemplate::Grid | PaperTemplate::Ledger => "graph",
        PaperTemplate::Dotted | PaperTemplate::DottedFive | PaperTemplate::DottedSeven => "dotted",
        _ => "plain",
    }
}

fn is_dark_hex_or_name(raw: Option<&str>) -> bool {
    let c = parse_xopp_color(raw);
    let lum = 0.2126 * f32::from(c.r) + 0.7152 * f32::from(c.g) + 0.0722 * f32::from(c.b);
    raw.is_some() && lum < 72.0
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Parse a gzipped or plain-XML Xournal++ `.xopp` archive into a NoteSys `Notebook`.
pub fn import_xopp_bytes(bytes: &[u8], title: &str) -> Result<(Notebook, NotebookAssets), String> {
    let xml = if bytes.starts_with(&[0x1f, 0x8b]) {
        let decoder = GzDecoder::new(bytes);
        let raw = crate::model::import_safety::read_bounded(decoder, 128 * 1024 * 1024, "xopp")
            .map_err(|e| format!("Invalid gzip .xopp stream: {e}"))?;
        String::from_utf8(raw).map_err(|e| format!("Invalid UTF-8 .xopp XML: {e}"))?
    } else {
        if bytes.len() > 128 * 1024 * 1024 {
            return Err("xopp XML exceeds 128 MiB safety limit".into());
        }
        String::from_utf8(bytes.to_vec()).map_err(|e| format!("Invalid UTF-8 .xopp XML: {e}"))?
    };

    let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("Malformed .xopp XML: {e}"))?;
    let mut pages = Vec::new();
    let mut doc_title = if title.trim().is_empty() {
        "Imported Xournal++".to_string()
    } else {
        title.trim().to_string()
    };

    if let Some(title_node) = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "title")
        && let Some(t) = title_node.text().map(str::trim).filter(|s| !s.is_empty())
        && (title.trim().is_empty() || title == "Imported Document")
    {
        doc_title = t.to_string();
    }

    for page_node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "page")
    {
        let w_mm = page_node
            .attribute("width")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .map(|pt| (pt * PT_TO_MM).clamp(50.0, 2000.0))
            .unwrap_or(210.0);
        let h_mm = page_node
            .attribute("height")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .map(|pt| (pt * PT_TO_MM).clamp(50.0, 2000.0))
            .unwrap_or(297.0);

        let bg = page_node
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "background");
        let template = template_from_xopp_style(bg.and_then(|b| b.attribute("style")));
        let theme = if is_dark_hex_or_name(bg.and_then(|b| b.attribute("color"))) {
            PaperTheme::Dark
        } else {
            PaperTheme::White
        };

        let mut page = Page::new(PaperSize::Custom, template, theme);
        page.width_mm = w_mm;
        page.height_mm = h_mm;

        for layer_node in page_node
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "layer")
        {
            for child in layer_node.children().filter(|c| c.is_element()) {
                match child.tag_name().name() {
                    "stroke" => {
                        let tool_str = child.attribute("tool").unwrap_or("pen");
                        if tool_str.eq_ignore_ascii_case("eraser") {
                            continue;
                        }
                        let tool = if tool_str.eq_ignore_ascii_case("highlighter") {
                            PenTool::Highlighter
                        } else {
                            PenTool::FountainPen
                        };
                        let mut color = parse_xopp_color(child.attribute("color"));
                        if tool == PenTool::Highlighter && color.a == 255 {
                            color.a = 95;
                        }

                        let widths_pt: Vec<f32> = child
                            .attribute("width")
                            .unwrap_or("1.4")
                            .split_whitespace()
                            .filter_map(|t| t.parse::<f32>().ok())
                            .collect();
                        let base_pt = widths_pt.first().copied().unwrap_or(1.4).max(0.3);
                        let base_mm = (base_pt * PT_TO_MM).clamp(0.15, 24.0);

                        let coords: Vec<f32> = child
                            .text()
                            .unwrap_or("")
                            .split_whitespace()
                            .filter_map(|t| t.parse::<f32>().ok())
                            .collect();
                        if coords.len() < 2 {
                            continue;
                        }

                        let sample_count = coords.len() / 2;
                        let mut samples = Vec::with_capacity(sample_count);
                        for i in 0..sample_count {
                            let x = coords[i * 2] * PT_TO_MM;
                            let y = coords[i * 2 + 1] * PT_TO_MM;
                            let pressure = if widths_pt.len() > 1 {
                                let w = widths_pt
                                    .get(i)
                                    .or_else(|| widths_pt.last())
                                    .copied()
                                    .unwrap_or(base_pt);
                                (w / base_pt).clamp(0.15, 1.0)
                            } else {
                                0.55
                            };
                            samples.push(StrokeSample {
                                x,
                                y,
                                pressure,
                                tilt_x: 0.0,
                                tilt_y: 0.0,
                                timestamp_ms: i as u64 * 8,
                            });
                        }
                        if !samples.is_empty() {
                            page.strokes.push(Stroke::new(tool, color, base_mm, samples));
                        }
                    }
                    "text" => {
                        let txt = child.text().unwrap_or("").trim_end_matches('\0');
                        if txt.trim().is_empty() {
                            continue;
                        }
                        let x = child
                            .attribute("x")
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .unwrap_or(20.0)
                            * PT_TO_MM;
                        let y = child
                            .attribute("y")
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .unwrap_or(20.0)
                            * PT_TO_MM;
                        let size_pt = child
                            .attribute("size")
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .unwrap_or(12.0)
                            .clamp(6.0, 72.0);
                        let color = parse_xopp_color(child.attribute("color"));
                        let line_count = txt.lines().count().max(1) as f32;
                        let max_cols = txt.lines().map(|l| l.chars().count()).max().unwrap_or(12) as f32;
                        page.text_boxes.push(TextBox {
                            x,
                            y,
                            width: (max_cols * size_pt * 0.22 + 16.0).clamp(48.0, (w_mm - x).max(48.0)),
                            height: (line_count * size_pt * 0.48 + 10.0).clamp(16.0, 260.0),
                            text: txt.to_string(),
                            font_size_pt: size_pt,
                            color,
                            ..Default::default()
                        });
                    }
                    _ => {}
                }
            }
        }

        pages.push(page);
    }

    if pages.is_empty() {
        return Err("No <page> elements found in .xopp file".into());
    }

    let mut nb = Notebook::new(
        doc_title,
        None,
        CoverStyle::Navy,
        PaperSize::Custom,
        pages[0].template,
        pages[0].theme,
    );
    nb.pages = pages;
    Ok((nb, NotebookAssets::default()))
}

/// Export a NoteSys `Notebook` to a standard gzip-compressed Xournal++ `.xopp` byte buffer.
pub fn export_notebook_to_xopp_bytes(nb: &Notebook) -> Result<Vec<u8>, String> {
    let mut xml = String::with_capacity(4096);
    xml.push_str("<?xml version=\"1.0\" standalone=\"no\"?>\n");
    xml.push_str(concat!("<xournal creator=\"NoteSys v", env!("CARGO_PKG_VERSION"), "\" fileversion=\"4\">\n"));
    xml.push_str(&format!("<title>{}</title>\n", xml_escape(&nb.title)));

    for page in &nb.pages {
        let (w_mm, h_mm) = page.effective_dimensions_mm();
        let w_pt = w_mm * MM_TO_PT;
        let h_pt = h_mm * MM_TO_PT;
        let bg_color: String = match page.theme {
            PaperTheme::Dark => "#1c1c20ff".to_owned(),
            PaperTheme::Cream => "#fbf6e9ff".to_owned(),
            PaperTheme::White => "#ffffffff".to_owned(),
            PaperTheme::Custom { background, .. } => {
                format!("#{:02x}{:02x}{:02x}ff", background.r, background.g, background.b)
            }
        };
        let style = xopp_style_from_template(page.template);
        xml.push_str(&format!("<page width=\"{w_pt:.2}\" height=\"{h_pt:.2}\">\n"));
        xml.push_str(&format!(
            "<background type=\"solid\" color=\"{bg_color}\" style=\"{style}\"/>\n"
        ));
        xml.push_str("<layer>\n");

        for s in &page.strokes {
            use std::fmt::Write as _;
            if s.samples.is_empty() {
                continue;
            }
            let tool = if s.tool == PenTool::Highlighter {
                "highlighter"
            } else {
                "pen"
            };
            let base_pt = (s.base_width_mm * MM_TO_PT).max(0.3);
            let _ = write!(
                xml,
                "<stroke tool=\"{tool}\" color=\"#{:02x}{:02x}{:02x}{:02x}\" width=\"{base_pt:.2}",
                s.color.r, s.color.g, s.color.b, s.color.a
            );
            if s.samples.len() > 1 {
                for smp in &s.samples[1..] {
                    let wp = (base_pt * smp.pressure.clamp(0.15, 1.0)).max(0.2);
                    let _ = write!(xml, " {wp:.2}");
                }
            }
            xml.push_str("\">");
            for (i, smp) in s.samples.iter().enumerate() {
                if i > 0 {
                    xml.push(' ');
                }
                let _ = write!(xml, "{:.2} {:.2}", smp.x * MM_TO_PT, smp.y * MM_TO_PT);
            }
            xml.push_str("</stroke>\n");
        }

        for tb in &page.text_boxes {
            use std::fmt::Write as _;
            if tb.text.trim().is_empty() {
                continue;
            }
            let font_name = tb.font.as_deref().unwrap_or("Sans");
            let _ = writeln!(
                xml,
                "<text font=\"{}\" size=\"{:.1}\" x=\"{:.2}\" y=\"{:.2}\" color=\"#{:02x}{:02x}{:02x}{:02x}\">{}</text>",
                xml_escape(font_name),
                tb.font_size_pt.max(6.0),
                tb.x * MM_TO_PT,
                tb.y * MM_TO_PT,
                tb.color.r,
                tb.color.g,
                tb.color.b,
                tb.color.a,
                xml_escape(&tb.text),
            );
        }

        xml.push_str("</layer>\n</page>\n");
    }

    xml.push_str("</xournal>\n");
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xopp_export_and_import_roundtrips_strokes_highlighter_and_text() {
        let mut nb = Notebook::new(
            "Xournal Roundtrip",
            None,
            CoverStyle::Navy,
            PaperSize::A4,
            PaperTemplate::Grid,
            PaperTheme::White,
        );
        nb.pages[0].strokes.push(Stroke::new(
            PenTool::FountainPen,
            RgbaColor::rgb(0, 110, 240),
            0.8,
            vec![
                StrokeSample { x: 20.0, y: 30.0, pressure: 0.4, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 60.0, y: 45.0, pressure: 0.9, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 16 },
            ],
        ));
        nb.pages[0].strokes.push(Stroke::new(
            PenTool::Highlighter,
            RgbaColor::new(255, 224, 0, 110),
            5.0,
            vec![
                StrokeSample { x: 15.0, y: 80.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 95.0, y: 80.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 16 },
            ],
        ));
        nb.pages[0].text_boxes.push(TextBox {
            x: 25.0,
            y: 120.0,
            width: 80.0,
            height: 20.0,
            text: "Theorem 1 & Proof".into(),
            font_size_pt: 13.0,
            color: RgbaColor::rgb(20, 22, 26),
            ..Default::default()
        });

        let gz = export_notebook_to_xopp_bytes(&nb).expect("export .xopp");
        assert!(gz.starts_with(&[0x1f, 0x8b]), "must be gzipped");
        let (back, _) = import_xopp_bytes(&gz, "").expect("import .xopp");
        assert_eq!(back.title, "Xournal Roundtrip");
        assert_eq!(back.pages.len(), 1);
        assert_eq!(back.pages[0].template, PaperTemplate::Grid);
        assert_eq!(back.pages[0].strokes.len(), 2);
        assert_eq!(back.pages[0].strokes[1].tool, PenTool::Highlighter);
        assert_eq!(back.pages[0].text_boxes.len(), 1);
        assert_eq!(back.pages[0].text_boxes[0].text, "Theorem 1 & Proof");
    }

    #[test]
    fn xopp_accepts_uncompressed_xml_with_named_colors() {
        let raw = r#"<?xml version="1.0"?>
<xournal fileversion="4">
  <title>Physics Notes</title>
  <page width="595.28" height="841.89">
    <background type="solid" color="white" style="lined"/>
    <layer>
      <stroke tool="pen" color="blue" width="2.0 1.0">10 20 80 40</stroke>
      <text font="Sans" size="12" x="40" y="90" color="red">Hello XOPP</text>
    </layer>
  </page>
</xournal>"#;
        let (nb, _) = import_xopp_bytes(raw.as_bytes(), "").expect("parse plain xopp xml");
        assert_eq!(nb.pages[0].template, PaperTemplate::RuledWide);
        assert_eq!(nb.pages[0].strokes.len(), 1);
        assert!(nb.pages[0].strokes[0].samples[1].pressure < 0.6);
        assert_eq!(nb.pages[0].text_boxes[0].text, "Hello XOPP");
    }
}
