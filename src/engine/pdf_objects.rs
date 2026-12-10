//! Preserve the original PDF painting operators and resources under the annotation layer.
use super::pdf_io::PT_PER_MM;
use crate::model::{archive::NotebookAssets, document::Page};
use lopdf::{Document, Object, ObjectId, Stream, dictionary};
use std::collections::{BTreeMap, HashMap};

fn inherited<'a>(doc: &'a Document, mut id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut seen = std::collections::HashSet::new();
    while seen.insert(id) {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(obj) = dict.get(key) {
            return Some(obj);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

pub(super) struct Geometry {
    bbox: [f32; 4],
    matrix: [f32; 6],
    pub size: [f32; 2],
}

impl Geometry {
    pub fn read(doc: &Document, id: ObjectId) -> Option<Self> {
        let bounds = inherited(doc, id, b"CropBox").or_else(|| inherited(doc, id, b"MediaBox"))?;
        let arr = doc.dereference(bounds).ok()?.1.as_array().ok()?;
        let mut b = [0.; 4];
        for (i, n) in b.iter_mut().enumerate() {
            *n = arr.get(i)?.as_float().ok()?;
        }
        let [x, y, r, t] = b;
        let (w, h) = (r - x, t - y);
        if w <= 0. || h <= 0. {
            return None;
        }
        let rotation = inherited(doc, id, b"Rotate")
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0)
            .rem_euclid(360);
        let (mut matrix, mut size) = match rotation {
            90 => ([0., -1., 1., 0., -y, r], [h, w]),
            180 => ([-1., 0., 0., -1., r, t], [w, h]),
            270 => ([0., 1., -1., 0., t, -x], [h, w]),
            _ => ([1., 0., 0., 1., -x, -y], [w, h]),
        };
        let unit = doc
            .get_dictionary(id)
            .ok()?
            .get(b"UserUnit")
            .ok()
            .and_then(|o| o.as_float().ok())
            .filter(|u| *u > 0.)
            .unwrap_or(1.);
        for v in matrix.iter_mut().chain(size.iter_mut()) {
            *v *= unit;
        }
        Some(Self {
            bbox: b,
            matrix,
            size,
        })
    }
    pub fn point_mm(&self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.matrix;
        (
            (a * x + c * y + e) / PT_PER_MM,
            (self.size[1] - (b * x + d * y + f)) / PT_PER_MM,
        )
    }
}

#[derive(Default)]
pub(super) struct SourceForms {
    forms: HashMap<String, BTreeMap<usize, ObjectId>>,
}
impl SourceForms {
    pub fn get(
        &mut self,
        out: &mut Document,
        page: &Page,
        assets: &NotebookAssets,
        needed: &std::collections::HashSet<(String, usize)>,
    ) -> Result<Option<ObjectId>, String> {
        let Some(index) = page.pdf_page_index else {
            return Ok(None);
        };
        let key = page.pdf_asset.as_deref().unwrap_or("source.pdf");
        if !self.forms.contains_key(key) {
            let bytes = assets
                .files
                .get(key)
                .ok_or_else(|| format!("Missing PDF asset {key}"))?;
            let mut src = Document::load_mem(bytes).map_err(|e| e.to_string())?;
            src.renumber_objects_with(out.max_id + 1);
            out.max_id = out.max_id.max(src.max_id);
            let mut forms = BTreeMap::new();
            for (i, id) in src.get_pages().into_values().enumerate() {
                if !needed.contains(&(key.to_owned(), i)) {
                    continue;
                }
                let g = Geometry::read(&src, id)
                    .ok_or_else(|| format!("Invalid PDF page box on page {}", i + 1))?;
                let mut dict = dictionary! {
                    "Type"=>"XObject", "Subtype"=>"Form",
                    "BBox"=>g.bbox.map(Object::Real).to_vec(),
                    "Matrix"=>g.matrix.map(Object::Real).to_vec(),
                };
                if let Some(res) = inherited(&src, id, b"Resources") {
                    dict.set("Resources", res.clone());
                }
                if let Ok(group) = src.get_dictionary(id).and_then(|d| d.get(b"Group")) {
                    dict.set("Group", group.clone());
                }
                let mut data = Vec::new();
                for stream_id in src.get_page_contents(id) {
                    let stream = src
                        .get_object(stream_id)
                        .and_then(Object::as_stream)
                        .map_err(|e| e.to_string())?;
                    if stream.dict.has(b"Filter") {
                        data.extend(stream.decompressed_content().map_err(|e| e.to_string())?);
                    } else {
                        data.extend_from_slice(&stream.content);
                    }
                    data.push(b'\n');
                }
                forms.insert(i, out.add_object(Stream::new(dict, data)));
            }
            out.objects.append(&mut src.objects);
            self.forms.insert(key.into(), forms);
        }
        self.forms[key]
            .get(&index)
            .copied()
            .map(Some)
            .ok_or_else(|| format!("Missing source page {}", index + 1))
    }
}
