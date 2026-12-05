use crate::error::OcrError;
use crate::types::{BlockKind, OcrDocument};
use flate2::Compression;
use flate2::write::DeflateEncoder;
use std::fmt::Write as _;
use std::io::Write as _;

/// Generate a valid Microsoft Word `.docx` (OOXML ZIP archive) from an `OcrDocument`
/// using pure-Rust `flate2` + `crc32fast` (zero external `zip` crate).
pub fn to_docx_bytes(doc: &OcrDocument) -> Result<Vec<u8>, OcrError> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

    let styles_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal">
    <w:name w:val="Normal"/>
    <w:rPr><w:sz w:val="22"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading1">
    <w:name w:val="heading 1"/>
    <w:pPr><w:spacing w:before="240" w:after="120"/></w:pPr>
    <w:rPr><w:b/><w:sz w:val="36"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading2">
    <w:name w:val="heading 2"/>
    <w:pPr><w:spacing w:before="200" w:after="100"/></w:pPr>
    <w:rPr><w:b/><w:sz w:val="28"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading3">
    <w:name w:val="heading 3"/>
    <w:pPr><w:spacing w:before="160" w:after="80"/></w:pPr>
    <w:rPr><w:b/><w:sz w:val="24"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Formula">
    <w:name w:val="Formula"/>
    <w:pPr><w:jc w:val="center"/><w:spacing w:before="120" w:after="120"/></w:pPr>
    <w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/><w:i/><w:sz w:val="24"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Code">
    <w:name w:val="Code"/>
    <w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/><w:sz w:val="20"/></w:rPr>
  </w:style>
</w:styles>"#;

    let document_xml = build_word_document_xml(doc);

    let entries: [(&str, &[u8]); 5] = [
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles_xml.as_bytes()),
        ("word/document.xml", document_xml.as_bytes()),
    ];

    write_zip_archive(&entries)
}

fn build_word_document_xml(doc: &OcrDocument) -> String {
    let mut body = String::new();
    for (pi, page) in doc.pages.iter().enumerate() {
        if pi > 0 {
            body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
        }
        for blk in &page.blocks {
            match &blk.kind {
                BlockKind::Heading { level } => {
                    let style = match (*level).clamp(1, 3) {
                        1 => "Heading1",
                        2 => "Heading2",
                        _ => "Heading3",
                    };
                    let _ = write!(
                        body,
                        r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
                        escape_xml(blk.text.trim())
                    );
                }
                BlockKind::Paragraph => {
                    let _ = write!(
                        body,
                        r#"<w:p><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
                        escape_xml(blk.text.trim())
                    );
                }
                BlockKind::ListItem { indent, .. } => {
                    let left_twips = 360 + (*indent as u32) * 360;
                    let _ = write!(
                        body,
                        r#"<w:p><w:pPr><w:ind w:left="{left_twips}"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
                        escape_xml(blk.text.trim())
                    );
                }
                BlockKind::Formula { latex } => {
                    let expr = latex.as_deref().unwrap_or(blk.text.as_str()).trim();
                    let _ = write!(
                        body,
                        r#"<w:p><w:pPr><w:pStyle w:val="Formula"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
                        escape_xml(expr)
                    );
                }
                BlockKind::CodeBlock => {
                    for line in blk.text.lines() {
                        let _ = write!(
                            body,
                            r#"<w:p><w:pPr><w:pStyle w:val="Code"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
                            escape_xml(line)
                        );
                    }
                }
                BlockKind::Table { rows } => {
                    body.push_str(
                        r#"<w:tbl><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="64748B"/><w:left w:val="single" w:sz="4" w:space="0" w:color="64748B"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="64748B"/><w:right w:val="single" w:sz="4" w:space="0" w:color="64748B"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="64748B"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="64748B"/></w:tblBorders></w:tblPr>"#,
                    );
                    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                    for (ri, row) in rows.iter().enumerate() {
                        body.push_str("<w:tr>");
                        for ci in 0..cols {
                            let val = row.get(ci).map(|s| s.trim()).unwrap_or("");
                            let bold = if ri == 0 { "<w:rPr><w:b/></w:rPr>" } else { "" };
                            let _ = write!(
                                body,
                                r#"<w:tc><w:p><w:r>{bold}<w:t xml:space="preserve">{}</w:t></w:r></w:p></w:tc>"#,
                                escape_xml(val)
                            );
                        }
                        body.push_str("</w:tr>");
                    }
                    body.push_str("</w:tbl>");
                }
            }
        }
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>{body}<w:sectPr/></w:body>
</w:document>"#
    )
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c >= ' ' || c == '\t' => out.push(c),
            _ => {}
        }
    }
    out
}

fn write_zip_archive(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, OcrError> {
    struct CentralRecord {
        name: Vec<u8>,
        crc: u32,
        comp_size: u32,
        uncomp_size: u32,
        local_offset: u32,
    }

    let mut out = Vec::with_capacity(16 * 1024);
    let mut central = Vec::with_capacity(entries.len());

    for &(name, raw) in entries {
        let local_offset = out.len() as u32;
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(raw);
        let crc = hasher.finalize();

        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw)?;
        let compressed = enc.finish()?;

        let name_bytes = name.as_bytes();
        let comp_size = compressed.len() as u32;
        let uncomp_size = raw.len() as u32;

        // Local file header (PK\x03\x04), version=20, method=8 (Deflate).
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_size.to_le_bytes());
        out.extend_from_slice(&uncomp_size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        central.push(CentralRecord {
            name: name_bytes.to_vec(),
            crc,
            comp_size,
            uncomp_size,
            local_offset,
        });
    }

    let central_start = out.len() as u32;
    for rec in &central {
        // Central directory file header (PK\x01\x02).
        out.extend_from_slice(&0x02014b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.comp_size.to_le_bytes());
        out.extend_from_slice(&rec.uncomp_size.to_le_bytes());
        out.extend_from_slice(&(rec.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&rec.local_offset.to_le_bytes());
        out.extend_from_slice(&rec.name);
    }
    let central_size = (out.len() as u32) - central_start;

    // End of central directory record (PK\x05\x06).
    let count = central.len() as u16;
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BBox, DocumentBlock, OcrPage, OcrPreset, TimingReport};
    use flate2::read::DeflateDecoder;
    use std::io::Read as _;

    #[test]
    fn generates_valid_docx_zip_with_headings_and_tables() {
        let doc = OcrDocument {
            pages: vec![OcrPage {
                page_index: 0,
                width: 800,
                height: 600,
                skew_angle_deg: 0.0,
                detected_preset: OcrPreset::Screenshot,
                blocks: vec![
                    DocumentBlock {
                        kind: BlockKind::Heading { level: 1 },
                        bbox: BBox::new(0.0, 0.0, 200.0, 30.0),
                        text: "Docx Export Title".to_string(),
                        confidence: 0.99,
                        lines: vec![],
                        needs_escalation: false,
                    },
                    DocumentBlock {
                        kind: BlockKind::Table {
                            rows: vec![
                                vec!["ColA".to_string(), "ColB".to_string()],
                                vec!["Val1".to_string(), "Val2".to_string()],
                            ],
                        },
                        bbox: BBox::new(0.0, 50.0, 200.0, 60.0),
                        text: String::new(),
                        confidence: 0.98,
                        lines: vec![],
                        needs_escalation: false,
                    },
                ],
                raw_lines: vec![],
                escalation_candidates: vec![],
                timing: TimingReport::default(),
            }],
            markdown: String::new(),
            plain_text: String::new(),
            total_timing: TimingReport::default(),
        };

        let bytes = to_docx_bytes(&doc).unwrap();
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        // Verify EOCD signature at end of archive.
        assert_eq!(&bytes[bytes.len() - 22..bytes.len() - 18], b"PK\x05\x06");

        // Walk local headers and decompress `word/document.xml` to verify XML payload & CRC32.
        let mut pos = 0usize;
        let mut found_doc_xml = false;
        while pos + 30 <= bytes.len() && &bytes[pos..pos + 4] == b"PK\x03\x04" {
            let crc = u32::from_le_bytes(bytes[pos + 14..pos + 18].try_into().unwrap());
            let comp_len = u32::from_le_bytes(bytes[pos + 18..pos + 22].try_into().unwrap()) as usize;
            let name_len = u16::from_le_bytes(bytes[pos + 26..pos + 28].try_into().unwrap()) as usize;
            let extra_len = u16::from_le_bytes(bytes[pos + 28..pos + 30].try_into().unwrap()) as usize;
            let name = std::str::from_utf8(&bytes[pos + 30..pos + 30 + name_len]).unwrap();
            let data_start = pos + 30 + name_len + extra_len;
            let comp_slice = &bytes[data_start..data_start + comp_len];

            let mut dec = DeflateDecoder::new(comp_slice);
            let mut inflated = Vec::new();
            dec.read_to_end(&mut inflated).unwrap();

            let mut hasher = crc32fast::Hasher::new();
            hasher.update(&inflated);
            assert_eq!(hasher.finalize(), crc);

            if name == "word/document.xml" {
                let xml = String::from_utf8(inflated).unwrap();
                assert!(xml.contains("Docx Export Title"));
                assert!(xml.contains("<w:tbl>"));
                assert!(xml.contains("Val2"));
                found_doc_xml = true;
            }
            pos = data_start + comp_len;
        }
        assert!(found_doc_xml);
    }
}
