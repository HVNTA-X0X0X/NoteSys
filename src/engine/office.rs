//! Editable text import from OOXML. Presentation order comes from relationships.
use crate::model::{
    document::{CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme},
    ink::{RgbaColor, TextBox},
};
use roxmltree::{Document, Node};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;
use zip::ZipArchive;

fn part(zip: &mut ZipArchive<File>, key: &str) -> Result<String, String> {
    let f = zip.by_name(key).map_err(|e| format!("{key}: {e}"))?;
    let mut text = String::new();
    f.take(32 * 1024 * 1024 + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > 32 * 1024 * 1024 {
        return Err(format!("XML part too large: {key}"));
    }
    Ok(text)
}
fn paragraphs(node: Node<'_, '_>) -> String {
    let mut lines = Vec::new();
    for p in node
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
    {
        let mut line = String::new();
        for child in p.descendants().filter(Node::is_element) {
            match child.tag_name().name() {
                "t" => line.push_str(child.text().unwrap_or("")),
                "tab" => line.push('\t'),
                "br" | "cr" => line.push('\n'),
                _ => {}
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}
fn resolve_part(target: &str) -> Option<String> {
    let mut result = if target.starts_with('/') {
        PathBuf::new()
    } else {
        PathBuf::from("ppt")
    };
    for part in Path::new(target.trim_start_matches('/')).components() {
        match part {
            Component::Normal(n) => result.push(n),
            Component::CurDir => {}
            Component::ParentDir if result.pop() => {}
            _ => return None,
        }
    }
    Some(result.to_string_lossy().replace('\\', "/"))
}
pub fn import(path: &Path, is_word: bool, folder: Option<Uuid>) -> Result<Notebook, String> {
    import_with_assets(path, is_word, folder).map(|(nb, _)| nb)
}

pub fn import_with_assets(
    path: &Path,
    is_word: bool,
    folder: Option<Uuid>,
) -> Result<(Notebook, crate::model::archive::NotebookAssets), String> {
    let mut zip =
        ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let title = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("Imported document");
    if is_word {
        let xml = part(&mut zip, "word/document.xml")?;
        let mut nb = Notebook::new_text_document(title, folder);
        if let Ok(bytes) = std::fs::read(path)
            && let Ok((text, attrs, meta, setup, wd, assets)) = super::docx::from_docx_full(&bytes)
        {
            nb.flow_text = text;
            nb.flow_attrs = super::richtext::encode_runs(&attrs);
            nb.flow_meta = meta;
            nb.page_setup = setup;
            nb.word_data = wd;
            return Ok((nb, assets));
        }
        match super::docx::parse_document(&xml) {
            Ok((text, attrs, meta)) => {
                nb.flow_text = text;
                nb.flow_attrs = super::richtext::encode_runs(&attrs);
                nb.flow_meta = meta;
            }
            Err(_) => {
                let tree = Document::parse(&xml).map_err(|e| e.to_string())?;
                nb.flow_text = paragraphs(tree.root());
                nb.flow_attrs.clear();
            }
        }
        return Ok((nb, crate::model::archive::NotebookAssets::default()));
    }
    let xml = part(&mut zip, "ppt/presentation.xml")?;
    let tree = Document::parse(&xml).map_err(|e| e.to_string())?;
    let rels = part(&mut zip, "ppt/_rels/presentation.xml.rels")?;
    let rels = Document::parse(&rels).map_err(|e| e.to_string())?;
    let targets: HashMap<_, _> = rels
        .descendants()
        .filter(|n| {
            n.attribute("Type").is_some_and(|v| v.ends_with("/slide"))
                && n.attribute("TargetMode") != Some("External")
        })
        .filter_map(|n| Some((n.attribute("Id")?, resolve_part(n.attribute("Target")?)?)))
        .collect();
    let mut nb = Notebook::new(
        title,
        folder,
        CoverStyle::NoCover,
        PaperSize::Custom,
        PaperTemplate::Blank,
        PaperTheme::White,
    );
    nb.pages.clear();
    let size = tree.descendants().find(|n| n.tag_name().name() == "sldSz");
    let mm = |n: Option<Node<'_, '_>>, key: &str, default: f32| {
        n.and_then(|v| v.attribute(key))
            .and_then(|v| v.parse::<f32>().ok())
            .map(|v| v / 36000.)
            .unwrap_or(default)
    };
    for slide in tree
        .descendants()
        .filter(|n| n.tag_name().name() == "sldId")
    {
        let id = slide
            .attributes()
            .find(|a| a.name() == "id" && a.namespace().is_some())
            .ok_or("Missing slide relationship")?
            .value();
        let sx = part(&mut zip, targets.get(id).ok_or("Missing slide target")?)?;
        let slide = Document::parse(&sx).map_err(|e| e.to_string())?;
        let mut page = Page::new(PaperSize::Custom, PaperTemplate::Blank, PaperTheme::White);
        page.width_mm = mm(size, "cx", 254.);
        page.height_mm = mm(size, "cy", 142.875);
        let mut y = 10.;
        for shape in slide.descendants().filter(|n| n.tag_name().name() == "sp") {
            let text = paragraphs(shape);
            if text.trim().is_empty() {
                continue;
            }
            let pos = shape.descendants().find(|n| n.tag_name().name() == "off");
            let ext = shape
                .descendants()
                .find(|n| n.tag_name().name() == "ext" && n.has_attribute("cx"));
            let h = mm(ext, "cy", 12. + text.lines().count() as f32 * 5.);
            let top = mm(pos, "y", y);
            page.text_boxes.push(TextBox {
                id: Uuid::new_v4(),
                x: mm(pos, "x", 10.),
                y: top,
                width: mm(ext, "cx", page.width_mm - 20.),
                height: h,
                text,
                font_size_pt: 14.,
                color: RgbaColor::rgb(34, 34, 34),
                ..Default::default()
            });
            y = top + h + 3.;
        }
        nb.pages.push(page);
    }
    if nb.pages.is_empty() {
        return Err("Presentation contains no slides".into());
    }
    Ok((nb, crate::model::archive::NotebookAssets::default()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_docx_exported_by_notesys_imports_with_its_styles_and_formatting() {
        use crate::engine::richtext::{BOLD, CharStyle, FlowMeta, decode_runs};
        use crate::engine::styles::{ParaStyle, outline};
        let mut text = String::from("Plan\nGoals\nShip it");
        let mut attrs: Vec<CharStyle> = Vec::new();
        attrs.extend("Plan".chars().map(|_| ParaStyle::Title.signature()));
        attrs.push(CharStyle::default());
        attrs.extend("Goals".chars().map(|_| ParaStyle::Heading(1).signature()));
        attrs.push(CharStyle::default());
        attrs.extend("Ship it".chars().map(|_| CharStyle { flags: BOLD, ..Default::default() }));
        let meta = FlowMeta { align: 3, line_spacing: 1.3, ..Default::default() };
        let bytes = crate::engine::docx::to_docx("Plan", &text, &attrs, &meta).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plan.docx");
        std::fs::write(&path, bytes).unwrap();
        let nb = import(&path, true, None).unwrap();
        assert_eq!(nb.flow_text, text);
        let back = decode_runs(&nb.flow_attrs, nb.flow_text.chars().count());
        assert_eq!(outline(&nb.flow_text, &back).len(), 2, "Title and Heading 1 survive as styles");
        assert!(back[back.len() - 1].has(BOLD), "bold survives");
        assert_eq!(nb.flow_meta.align, 3);
        text.clear();
    }

    use super::*;
    use std::io::Write;
    fn package(entries: &[(&str, &str)]) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        let mut z = zip::ZipWriter::new(f.as_file_mut());
        for &(k, text) in entries {
            z.start_file(k, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        f
    }
    #[test]
    fn word_keeps_paragraphs_tabs_and_unicode() {
        let f = package(&[(
            "word/document.xml",
            "<w:document xmlns:w='word'><w:p><w:r><w:t>Über</w:t><w:tab/><w:t>A&amp;B</w:t></w:r></w:p><w:p><w:t>Ω</w:t></w:p></w:document>",
        )]);
        let n = import(f.path(), true, None).unwrap();
        assert_eq!(n.flow_text, "Über\tA&B\nΩ");
    }
    #[test]
    fn presentation_uses_relationship_order_and_native_dimensions() {
        let f = package(&[
            (
                "ppt/presentation.xml",
                "<p xmlns:r='rel'><sldIdLst><sldId id='350' r:id='b'/><sldId id='100' r:id='a'/></sldIdLst><sldSz cx='9144000' cy='6858000'/></p>",
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                "<rels><r Id='a' Type='p/slide' Target='slides/slide1.xml'/><r Id='b' Type='p/slide' Target='slides/slide3.xml'/></rels>",
            ),
            (
                "ppt/slides/slide1.xml",
                "<sld><sp><p><t>Second</t></p></sp></sld>",
            ),
            (
                "ppt/slides/slide3.xml",
                "<sld><sp><p><t>First</t></p></sp></sld>",
            ),
        ]);
        let n = import(f.path(), false, None).unwrap();
        assert_eq!(n.pages[0].text_boxes[0].text, "First");
        assert_eq!(n.pages[1].width_mm, 254.);
        assert_eq!(n.pages[1].text_boxes[0].text, "Second");
    }
}
