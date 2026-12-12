//! Word-style rich text editor for "Text Document" notebooks.
//!
//! Real per-character formatting (bold / italic / underline / strike, font, size, colour,
//! highlight), styles, lists, find & replace, undo/redo, zoom, word count and RTF / HTML / TXT export.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use egui::epaint::text::{FontData, FontFamily, FontId, LayoutJob, TextFormat};
use egui::{Align, Color32, CornerRadius, Frame, Key, Margin, Modifiers, RichText, ScrollArea, Sense, Shadow, Stroke, Ui, Vec2};

use crate::engine::intelligence::{generate_flashcards_from_notebook, local_summarize};
use crate::engine::richtext::*;
use crate::model::library::FlashcardDeck;

use super::motion;
use super::state::NoteSysApp;
use super::theme::*;

// ------------------------------------------------------------------------------------------
// Fonts
// ------------------------------------------------------------------------------------------

/// id, display name, candidate file names for [regular, bold, italic, bold-italic].
/// Windows names first, then metric-compatible Linux equivalents.
type FontFiles = [&'static [&'static str]; 4];
const CATALOG: &[(u8, &str, FontFiles)] = &[
    (8, "NoteSys Sans", [&[], &[], &[], &[]]),
    (9, "SF Pro Text", [&["SF-Pro-Text-Regular.otf"], &["SF-Pro-Text-Bold.otf"], &["SF-Pro-Text-RegularItalic.otf"], &["SF-Pro-Text-BoldItalic.otf"]]),
    (10, "SF Pro Display", [&["SF-Pro-Display-Regular.otf"], &["SF-Pro-Display-Bold.otf"], &["SF-Pro-Display-RegularItalic.otf"], &["SF-Pro-Display-BoldItalic.otf"]]),
    (2, "Calibri", [&["calibri.ttf", "Carlito-Regular.ttf"], &["calibrib.ttf", "Carlito-Bold.ttf"], &["calibrii.ttf", "Carlito-Italic.ttf"], &["calibriz.ttf", "Carlito-BoldItalic.ttf"]]),
    (3, "Arial", [&["arial.ttf", "LiberationSans-Regular.ttf"], &["arialbd.ttf", "LiberationSans-Bold.ttf"], &["ariali.ttf", "LiberationSans-Italic.ttf"], &["arialbi.ttf", "LiberationSans-BoldItalic.ttf"]]),
    (4, "Times New Roman", [&["times.ttf", "LiberationSerif-Regular.ttf"], &["timesbd.ttf", "LiberationSerif-Bold.ttf"], &["timesi.ttf", "LiberationSerif-Italic.ttf"], &["timesbi.ttf", "LiberationSerif-BoldItalic.ttf"]]),
    (5, "Georgia", [&["georgia.ttf", "DejaVuSerif.ttf"], &["georgiab.ttf", "DejaVuSerif-Bold.ttf"], &["georgiai.ttf", "DejaVuSerif-Italic.ttf"], &["georgiaz.ttf", "DejaVuSerif-BoldItalic.ttf"]]),
    (6, "Segoe UI", [&["segoeui.ttf", "DejaVuSans.ttf"], &["segoeuib.ttf", "DejaVuSans-Bold.ttf"], &["segoeuii.ttf", "DejaVuSans-Oblique.ttf"], &["segoeuiz.ttf", "DejaVuSans-BoldOblique.ttf"]]),
    (1, "Consolas", [&["consola.ttf", "LiberationMono-Regular.ttf"], &["consolab.ttf", "LiberationMono-Bold.ttf"], &["consolai.ttf", "LiberationMono-Italic.ttf"], &["consolaz.ttf", "LiberationMono-BoldItalic.ttf"]]),
];

fn font_dirs() -> Vec<PathBuf> {
    let mut v = super::theme::sf_dirs();
    if let Ok(w) = std::env::var("WINDIR") {
        v.push(PathBuf::from(w).join("Fonts"));
    }
    v.push(PathBuf::from("C:\\Windows\\Fonts"));
    for d in [
        "/usr/share/fonts/truetype/crosextra",
        "/usr/share/fonts/truetype/liberation",
        "/usr/share/fonts/truetype/dejavu",
        "/usr/share/fonts/TTF",
        "/Library/Fonts",
        "/System/Library/Fonts/Supplemental",
    ] {
        v.push(PathBuf::from(d));
    }
    v
}

#[derive(Default)]
pub struct FontBook {
    scanned: bool,
    paths: BTreeMap<u8, [Option<PathBuf>; 4]>,
    families: BTreeMap<u8, [FontFamily; 4]>,
    /// Fonts registered with egui and safe to lay out with.
    loaded: BTreeSet<u8>,
    /// Fonts handed to `set_fonts` this frame; egui applies them from the next frame.
    pending: BTreeSet<u8>,
    /// Monotonic generation bumped whenever egui's font definitions are updated or reset.
    pub rev: u64,
}

impl FontBook {
    /// Forget registered fonts (egui's font set was replaced); they are re-registered on demand.
    pub fn reset(&mut self) {
        self.loaded.clear();
        self.pending.clear();
        self.families.clear();
        self.rev = self.rev.wrapping_add(1);
    }

    fn scan(&mut self) {
        if self.scanned {
            return;
        }
        self.scanned = true;
        let dirs = font_dirs();
        for (id, _, files) in CATALOG {
            let mut found: [Option<PathBuf>; 4] = Default::default();
            for (v, cands) in files.iter().enumerate() {
                'outer: for name in cands.iter() {
                    for d in &dirs {
                        let p = d.join(name);
                        if p.exists() {
                            found[v] = Some(p);
                            break 'outer;
                        }
                    }
                }
            }
            if found[0].is_some() {
                self.paths.insert(*id, found);
            }
        }
    }

    fn available(&self, id: u8) -> bool {
        id == 8 || self.paths.contains_key(&id)
    }

    /// Load any of `wanted` that are not yet registered with egui.
    fn ensure(&mut self, ctx: &egui::Context, wanted: &BTreeSet<u8>) {
        self.scan();
        // Fonts submitted on an earlier frame are live now — bump `rev` so GalleyCacheKey refreshes.
        if !self.pending.is_empty() {
            while let Some(id) = self.pending.pop_first() {
                self.loaded.insert(id);
            }
            self.rev = self.rev.wrapping_add(1);
        }
        let missing: Vec<u8> = wanted.iter().copied().filter(|i| self.available(*i) && !self.loaded.contains(i)).collect();
        if missing.is_empty() {
            return;
        }
        self.pending.extend(missing);
        ctx.request_repaint();
        let all: BTreeSet<u8> = self.loaded.union(&self.pending).copied().collect();
        let mut defs = super::theme::base_font_definitions();
        let base: Vec<String> = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
        for id in all {
            if id == 8 {
                // Embedded NoteSys Sans - all variants share the regular master.
                let fams: [FontFamily; 4] = std::array::from_fn(|v| FontFamily::Name(format!("f8_{v}").into()));
                for fam in &fams {
                    defs.families.insert(fam.clone(), vec!["NoteSysSans".to_string()]);
                }
                self.families.entry(id).or_insert(fams);
                continue;
            }
            let Some(files) = self.paths.get(&id) else { continue };
            let mut names: [Option<String>; 4] = Default::default();
            for (v, p) in files.iter().enumerate() {
                if let Some(p) = p
                    && let Ok(bytes) = std::fs::read(p)
                {
                    let n = format!("notesys_f{id}_{v}");
                    defs.font_data.insert(n.clone(), Arc::new(FontData::from_owned(bytes)));
                    names[v] = Some(n);
                }
            }
            let mut fams = [
                FontFamily::Proportional,
                FontFamily::Proportional,
                FontFamily::Proportional,
                FontFamily::Proportional,
            ];
            for v in 0..4usize {
                let pick = names[v]
                    .clone()
                    .or_else(|| if v == 3 { names[1].clone().or(names[2].clone()) } else { None })
                    .or_else(|| names[0].clone());
                if let Some(n) = pick {
                    let mut fam = vec![n];
                    fam.extend(base.iter().cloned());
                    let handle = FontFamily::Name(format!("f{id}_{v}").into());
                    defs.families.insert(handle.clone(), fam);
                    fams[v] = handle;
                }
            }
            self.families.entry(id).or_insert(fams);
        }
        ctx.set_fonts(defs);
        self.rev = self.rev.wrapping_add(1);
    }

    pub(crate) fn is_loaded(&self, id: u8) -> bool {
        self.loaded.contains(&id)
    }

    pub(crate) fn family(&self, id: u8, flags: u8) -> FontFamily {
        if self.loaded.contains(&id)
            && let Some(fams) = self.families.get(&id)
        {
            let v = (flags & BOLD != 0) as usize | (((flags & ITALIC != 0) as usize) << 1);
            fams[v].clone()
        } else if id == 1 {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        }
    }

    fn name_of(id: u8) -> &'static str {
        CATALOG.iter().find(|c| c.0 == id).map(|c| c.1).unwrap_or("Default")
    }
}

// ------------------------------------------------------------------------------------------
// Session state
// ------------------------------------------------------------------------------------------

#[derive(Clone)]
#[allow(dead_code)]
struct Snapshot {
    text: String,
    attrs: Vec<CharStyle>,
    cursor: (usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
struct GalleyCacheKey {
    text_sig: u64,
    text_len: usize,
    attrs_rev: u64,
    wrap_bits: u32,
    zoom_bits: u32,
    ppp_bits: u32,
    font_book_rev: u64,
    font_atlas_size: [usize; 2],
    meta_align: u8,
    meta_paper: u8,
    meta_font: u8,
    meta_size: u8,
    meta_spacing_bits: u32,
    find_sig: u64,
    cur_match: usize,
    dark: bool,
}

#[allow(dead_code)]
pub struct EditorSession {
    attrs: Vec<CharStyle>,
    attrs_rev: u64,
    attrs_dirty: bool,
    prev_text: String,
    typing: Option<CharStyle>,
    sel: (usize, usize),
    last_caret: usize,
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    last_snap: Instant,
    panel_open: bool,
    ribbon_tab: usize,
    ribbon_collapsed: bool,
    find_open: bool,
    replace_open: bool,
    find: String,
    replace: String,
    match_case: bool,
    whole_word: bool,
    use_regex: bool,
    match_idx: usize,
    jump: Option<(usize, usize)>,
    zoom: f32,
    initialised: bool,
    cached_find_key: (u64, usize, u64, usize, bool, bool, bool),
    cached_find_res: Result<Arc<[(usize, usize)]>, String>,
    cached_counts_key: (u64, usize),
    cached_counts: Option<(crate::engine::styles::Counts, usize, notesys_text::BaseDirection)>,
    cached_galley: RefCell<Option<(GalleyCacheKey, Arc<egui::Galley>)>>,
    wc: crate::engine::wordcraft::WordCraftState,
}

fn text_sig(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    s.hash(&mut h);
    h.finish()
}

impl EditorSession {
    fn find_cached(&mut self, text: &str) -> Result<Arc<[(usize, usize)]>, &str> {
        let sig = text_sig(text);
        let find_hash = text_sig(&self.find);
        let key = (sig, text.len(), find_hash, self.find.len(), self.match_case, self.whole_word, self.use_regex);
        if self.cached_find_key != key {
            let opts = FindOpts {
                match_case: self.match_case,
                whole_word: self.whole_word,
                regex: self.use_regex,
            };
            self.cached_find_res = find_matches(text, &self.find, opts).map(Arc::from);
            self.cached_find_key = key;
        }
        self.cached_find_res.as_ref().map(Arc::clone).map_err(|e| e.as_str())
    }

    fn counts_cached(&mut self, text: &str) -> (crate::engine::styles::Counts, usize, notesys_text::BaseDirection) {
        let key = (text_sig(text), text.len());
        if self.cached_counts_key != key {
            self.cached_counts = None;
            self.cached_counts_key = key;
        }
        *self.cached_counts.get_or_insert_with(|| {
            (
                counts(text),
                notesys_text::grapheme_count(text),
                notesys_text::detect_base_direction(text),
            )
        })
    }

    fn new() -> Self {
        Self {
            attrs: Vec::new(),
            attrs_rev: 1,
            attrs_dirty: false,
            prev_text: String::new(),
            typing: None,
            sel: (0, 0),
            last_caret: 0,
            undo: VecDeque::new(),
            redo: Vec::new(),
            last_snap: Instant::now(),
            panel_open: std::env::var("NOTESYS_PANEL").is_ok(),
            ribbon_tab: 1,
            ribbon_collapsed: false,
            find_open: false,
            replace_open: false,
            find: String::new(),
            replace: String::new(),
            match_case: false,
            whole_word: false,
            use_regex: false,
            match_idx: 0,
            jump: None,
            zoom: 1.0,
            initialised: false,
            cached_find_key: (0, 0, 0, 0, false, false, false),
            cached_find_res: Ok(Arc::from([])),
            cached_counts_key: (0, 0),
            cached_counts: None,
            cached_galley: RefCell::new(None),
            wc: crate::engine::wordcraft::WordCraftState::default(),
        }
    }

    /// Encode and flush deferred per-character formatting runs into `nb.flow_attrs` (called before save/export).
    pub fn flush_into_notebook(&mut self, nb: &mut crate::model::document::Notebook) {
        if self.attrs_dirty {
            nb.flow_attrs = encode_runs(&self.attrs);
            self.attrs_dirty = false;
        }
    }

    /// Insert finalized speech-to-text directly into the active Block-Flow paragraph with Undo snapshot!
    pub fn insert_dictated(&mut self, nb: &mut crate::model::document::Notebook, phrase: &str) {
        use crate::engine::wordcraft::DocBlock;
        nb.word_data.ensure_blocks_with_attrs(&nb.flow_text, &nb.flow_attrs);
        self.wc.push_block_undo(&nb.word_data.blocks);
        let bi = self.wc.active_block_idx.min(nb.word_data.blocks.len().saturating_sub(1));
        if !matches!(nb.word_data.blocks.get(bi), Some(DocBlock::Paragraph { .. })) {
            let id = nb.word_data.alloc_id();
            self.wc.active_block_idx = nb.word_data.insert_block_after(
                bi,
                DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: Default::default() },
            );
        }
        let target_bi = self.wc.active_block_idx;
        if let Some(DocBlock::Paragraph { text, runs, .. }) = nb.word_data.blocks.get_mut(target_bi) {
            let p_len = char_len(text);
            let mut pa = decode_runs(runs, p_len);
            let pos = self.wc.active_sel.1.min(p_len);
            let needs_space = pos > 0
                && text.chars().nth(pos - 1).is_some_and(|c| !c.is_whitespace())
                && !phrase.starts_with([',', '.', '!', '?', ';', ':']);
            let insert = if needs_space { format!(" {phrase}") } else { phrase.to_owned() };
            let st = self.wc.typing_style.or_else(|| pa.get(pos.saturating_sub(1)).copied()).unwrap_or_default();
            replace_range(text, &mut pa, pos, pos, &insert, st);
            *runs = encode_runs(&pa);
            let new_c = pos + char_len(&insert);
            self.wc.active_sel = (new_c, new_c);
            self.wc.focus_block_req = Some((target_bi, new_c));
        }
        let (ft, fa) = nb.word_data.flatten_blocks_with_attrs();
        nb.flow_text = ft;
        self.attrs = fa;
        nb.flow_attrs = encode_runs(&self.attrs);
        self.prev_text.clone_from(&nb.flow_text);
        self.attrs_rev = self.attrs_rev.wrapping_add(1);
        self.attrs_dirty = false;
        self.cached_counts_key = (0, 0);
        nb.touch();
    }

    pub fn replace_document_range(
        &mut self, nb: &mut crate::model::document::Notebook, range: std::ops::Range<usize>, insert: &str,
    ) {
        let len = char_len(&nb.flow_text);
        if !self.initialised {
            self.attrs = decode_runs(&nb.flow_attrs, len);
            self.initialised = true;
        }
        self.attrs.resize(len, CharStyle::default());
        let style = self.style_at(len);
        self.undo.push_back(Snapshot {
            text: nb.flow_text.clone(),
            attrs: self.attrs.clone(),
            cursor: self.sel,
        });
        while self.undo.len() > 80 {
            let _ = self.undo.pop_front();
        }
        self.redo.clear();
        replace_range(&mut nb.flow_text, &mut self.attrs, range.start, range.end, insert, style);
        let new_pos = range.start + char_len(insert);
        self.last_caret = new_pos;
        self.sel = (new_pos, new_pos);
        self.jump = Some((new_pos, new_pos));
        self.prev_text = nb.flow_text.clone();
        self.attrs_rev = self.attrs_rev.wrapping_add(1);
        self.attrs_dirty = true;
    }

    fn style_at(&self, text_len: usize) -> CharStyle {
        if let Some(t) = self.typing {
            return t;
        }
        let (a, b) = self.sel;
        let idx = if a != b { a.min(b) } else if a > 0 { a - 1 } else { 0 };
        self.attrs.get(idx.min(text_len.saturating_sub(1))).copied().unwrap_or_default()
    }
}

#[derive(Clone)]
#[allow(dead_code)]
enum Act {
    Toggle(u8),
    Size(u8),
    SizeDelta(i8),
    Font(u8),
    Color(u32),
    Highlight(u32),
    ClearFormat,
    Preset(ParaStyle),
    Bullet,
    Number,
    Check,
    Indent,
    Outdent,
    Align(u8),
    Spacing(f32),
    Paper(u8),
    Undo,
    Redo,
    SelectAll,
    Find,
    Replace,
    Insert(String),
    LetterSpacing(i8),
    ChangeCase(u8),
    Save,
    Export(&'static str),
    Summarize(usize),
    Cards,
    Dictate,
    SortAlpha(bool),
    FormatPainter,
    ApplyAutoFormat,
    TranslateDoc,
    InsertGridTable(usize, usize),
    InsertImage,
    InsertEquation,
    InsertChart,
    InsertFormControl(u8),
    PrintDoc,
    PastePlain,
    DropCap,
    InsertSmartArt,
    InsertWordArt,
    DeleteCrossSel,
}

use crate::engine::styles::{ParaStyle, counts, next_footnote_number, outline, reading_time_label, toc_text};

const SIZES: [u8; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 48, 72];
const PALETTE: [[u8; 3]; 20] = [
    [0, 0, 0], [68, 68, 68], [136, 136, 136], [204, 204, 204], [255, 255, 255],
    [192, 0, 0], [255, 0, 0], [255, 140, 0], [255, 192, 0], [255, 235, 59],
    [0, 150, 70], [0, 200, 120], [0, 176, 240], [0, 112, 192], [0, 51, 153],
    [112, 48, 160], [200, 60, 180], [233, 30, 99], [121, 85, 72], [96, 125, 139],
];

#[inline]
fn rgb_c32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn paper_colors(paper: u8) -> (Color32, Color32) {
    match paper {
        1 => (Color32::from_rgb(250, 244, 228), Color32::from_rgb(42, 36, 28)),
        2 => (Color32::from_rgb(30, 33, 42), Color32::from_rgb(226, 230, 238)),
        _ => (Color32::WHITE, Color32::from_rgb(28, 30, 36)),
    }
}

fn px(pt: u8, zoom: f32) -> f32 {
    pt as f32 * 1.3333 * zoom
}

// ------------------------------------------------------------------------------------------
// Entry point
// ------------------------------------------------------------------------------------------

pub fn show_text_document_editor(ui: &mut Ui, app: &mut NoteSysApp, tab_idx: usize) {
    let ctx = ui.ctx().clone();
    let Some(doc_id) = app.open_docs.get(tab_idx).map(|d| d.notebook.id) else { return };
    let mut sess = app.text_sessions.remove(&doc_id).unwrap_or_else(EditorSession::new);
    let edit_id = egui::Id::new(("rich_edit", doc_id));

    // ---- one-time init from the stored document
    {
        let doc = &mut app.open_docs[tab_idx];
        if !sess.initialised {
            sess.attrs = decode_runs(&doc.notebook.flow_attrs, char_len(&doc.notebook.flow_text));
            sess.prev_text = doc.notebook.flow_text.clone();
            sess.initialised = true;
        }
        // Make sure fonts the document uses are loaded.
        let mut wanted: BTreeSet<u8> = BTreeSet::new();
        wanted.insert(doc.notebook.flow_meta.default_font);
        wanted.insert(1);
        for a in &sess.attrs {
            if a.font != 0 {
                wanted.insert(a.font);
            }
        }
        // While the Text panel is open, load every installed font so the picker can show each
        // family in its own typeface.
        if sess.panel_open {
            wanted.extend(CATALOG.iter().map(|c| c.0));
        }
        app.font_book.ensure(&ctx, &wanted);
    }

    // ---- keyboard shortcuts (wired to the ACTUAL focused Block-Flow paragraph ID!)
    let mut acts: Vec<Act> = Vec::new();
    let active_blk_eid = app.open_docs[tab_idx]
        .notebook
        .word_data
        .blocks
        .get(sess.wc.active_block_idx)
        .map(|b| super::wordcraft_panels::block_edit_id(doc_id, b.id()))
        .unwrap_or(edit_id);
    let block_focused = ctx.memory(|m| m.has_focus(active_blk_eid));

    let inline_suggestion: Option<(usize, bool, String)> = if block_focused
        && let Some(crate::engine::wordcraft::DocBlock::Paragraph { text, .. }) =
            app.open_docs[tab_idx].notebook.word_data.blocks.get(sess.wc.active_block_idx)
    {
        egui::TextEdit::load_state(&ctx, active_blk_eid)
            .and_then(|st| st.cursor.char_range())
            .filter(|r| r.primary.index == r.secondary.index)
            .and_then(|r| {
                let cidx = r.primary.index;
                let before: String = text.chars().take(cidx).collect();
                crate::engine::intelligence::inline_math_suggestion(&before)
                    .map(|ans| (cidx, before.ends_with('='), ans))
            })
    } else {
        None
    };

    let has_cross_sel = sess.wc.cross_sel.is_some_and(|c| c.spans_multiple_blocks());
    let mut copy_cross_text: Option<String> = None;
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::COMMAND, Key::S) { acts.push(Act::Save); }
        if i.consume_key(Modifiers::COMMAND, Key::P) { acts.push(Act::PrintDoc); }
        if i.consume_key(Modifiers::COMMAND, Key::H) { acts.push(Act::Replace); }
        if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::V) { acts.push(Act::PastePlain); }
        if has_cross_sel {
            if i.consume_key(Modifiers::COMMAND, Key::C) {
                if let Some(cs) = sess.wc.cross_sel {
                    copy_cross_text = Some(cs.extract_text(&app.open_docs[tab_idx].notebook.word_data.blocks));
                }
            } else if i.consume_key(Modifiers::COMMAND, Key::X) {
                if let Some(cs) = sess.wc.cross_sel {
                    copy_cross_text = Some(cs.extract_text(&app.open_docs[tab_idx].notebook.word_data.blocks));
                    acts.push(Act::DeleteCrossSel);
                }
            } else if i.consume_key(Modifiers::NONE, Key::Backspace) || i.consume_key(Modifiers::NONE, Key::Delete) {
                acts.push(Act::DeleteCrossSel);
            } else if i.consume_key(Modifiers::COMMAND, Key::B) {
                acts.push(Act::Toggle(BOLD));
            } else if i.consume_key(Modifiers::COMMAND, Key::I) {
                acts.push(Act::Toggle(ITALIC));
            } else if i.consume_key(Modifiers::COMMAND, Key::U) {
                acts.push(Act::Toggle(UNDERLINE));
            }
        }
        if block_focused && !has_cross_sel {
            if i.consume_key(Modifiers::COMMAND, Key::B) { acts.push(Act::Toggle(BOLD)); }
            if i.consume_key(Modifiers::COMMAND, Key::I) { acts.push(Act::Toggle(ITALIC)); }
            if i.consume_key(Modifiers::COMMAND, Key::U) { acts.push(Act::Toggle(UNDERLINE)); }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) { acts.push(Act::Redo); }
            else if i.consume_key(Modifiers::COMMAND, Key::Z) { acts.push(Act::Undo); }
            if i.consume_key(Modifiers::COMMAND, Key::Y) { acts.push(Act::Redo); }
            if i.consume_key(Modifiers::COMMAND, Key::E) { acts.push(Act::Align(1)); }
            if i.consume_key(Modifiers::COMMAND, Key::L) { acts.push(Act::Align(0)); }
            if i.consume_key(Modifiers::COMMAND, Key::R) { acts.push(Act::Align(2)); }
            if i.consume_key(Modifiers::COMMAND, Key::Enter) { acts.push(Act::Insert("\n\x0C\n".into())); }
            if i.consume_key(Modifiers::SHIFT, Key::Tab) { acts.push(Act::Outdent); }
            else if let Some((_, needs_space, ans)) = &inline_suggestion
                && i.consume_key(Modifiers::NONE, Key::Tab)
            {
                let ins = if *needs_space { format!(" {ans}") } else { ans.clone() };
                acts.push(Act::Insert(ins));
            }
        }
    });
    if let Some(txt) = copy_cross_text {
        ctx.copy_text(txt);
    }
    if app.open_docs[tab_idx].doc_search_open {
        app.open_docs[tab_idx].doc_search_open = false;
        acts.push(Act::Find);
    }

    // ---- ribbon: compute live `cur` style from the ACTIVE Block-Flow paragraph & typing state!
    let meta_now = app.open_docs[tab_idx].notebook.flow_meta;
    let cur = sess.wc.typing_style.unwrap_or_else(|| {
        if let Some(crate::engine::wordcraft::DocBlock::Paragraph { text, runs, .. }) =
            app.open_docs[tab_idx].notebook.word_data.blocks.get(sess.wc.active_block_idx)
        {
            let plen = char_len(text);
            let dec = decode_runs(runs, plen);
            let (a, b) = sess.wc.active_sel;
            let idx = if a != b { a.min(b) } else { a.saturating_sub(1) };
            dec.get(idx.min(plen.saturating_sub(1))).copied().unwrap_or_default()
        } else {
            CharStyle::default()
        }
    });
    let page_bg = paper_colors(meta_now.paper).0;
    let _ = page_bg;
    let stt_active = app.stt.is_active();
    Frame::new()
        .fill(bg_canvas_backdrop())
        .inner_margin(Margin::symmetric(20, 12))
        .show(ui, |ui| {
            let mut setup_dirty = false;
            if sess.wc.focus_mode {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if super::widgets::tool_chip(ui, "Exit Focus", true).clicked() {
                            sess.wc.focus_mode = false;
                        }
                    });
                });
            } else {
                let doc_ref = &mut app.open_docs[tab_idx];
                let doc_title = doc_ref.notebook.title.clone();
                setup_dirty = ribbon(
                    ui,
                    doc_id,
                    &doc_title,
                    &mut sess,
                    &app.font_book,
                    &meta_now,
                    &mut doc_ref.notebook.page_setup,
                    &mut doc_ref.notebook.word_data,
                    cur,
                    stt_active,
                    &mut acts,
                );
            }
            if sess.wc.hf_editor_open && !sess.wc.focus_mode {
                setup_dirty |= super::wordcraft_panels::show_hf_inline_bar(
                    ui,
                    &mut app.open_docs[tab_idx].notebook.page_setup,
                    &mut sess.wc.hf_editor_open,
                );
            }
            if setup_dirty {
                app.open_docs[tab_idx].dirty = true;
            }
            if sess.find_open {
                find_bar(ui, &mut sess, &app.open_docs[tab_idx].notebook.flow_text, &mut acts);
            }
            ui.add_space(8.0);
            page(ui, app, tab_idx, &mut sess, edit_id, &mut acts, inline_suggestion.as_ref().map(|(c, _, a)| (*c, a.as_str())));
        });

    // ---- apply actions that need app-level access
    let mut summary_for: Option<usize> = None;
    let mut gen_cards = false;
    let mut toggle_dictate = false;
    let mut save_native = false;
    let mut open_translate = false;
    let mut ins_grid_tbl: Option<(usize, usize)> = None;
    let mut ins_image = false;
    let mut ins_eq = false;
    let mut ins_chart = false;
    let mut ins_smartart = false;
    let mut ins_wordart = false;
    let mut ins_form: Option<u8> = None;
    let mut print_doc = false;
    let mut export: Option<&'static str> = None;
    for a in &acts {
        match a {
            Act::Summarize(n) => summary_for = Some(*n),
            Act::Cards => gen_cards = true,
            Act::Dictate => toggle_dictate = true,
            Act::Save => save_native = true,
            Act::TranslateDoc => open_translate = true,
            Act::InsertGridTable(r, c) => ins_grid_tbl = Some((*r, *c)),
            Act::InsertImage => ins_image = true,
            Act::InsertEquation => ins_eq = true,
            Act::InsertChart => ins_chart = true,
            Act::InsertSmartArt => ins_smartart = true,
            Act::InsertWordArt => ins_wordart = true,
            Act::InsertFormControl(k) => ins_form = Some(*k),
            Act::PrintDoc => print_doc = true,
            Act::Export(k) => export = Some(k),
            _ => {}
        }
    }
    if save_native {
        sess.flush_into_notebook(&mut app.open_docs[tab_idx].notebook);
        app.open_docs[tab_idx].dirty = true;
        app.save_open_doc_async(tab_idx);
        app.notify("Saving…");
    }
    if toggle_dictate {
        app.toggle_dictation();
    }
    if let Some(n) = summary_for {
        app.text_summary_output = local_summarize(&app.open_docs[tab_idx].notebook.flow_text, n);
    }
    if gen_cards {
        let cards = generate_flashcards_from_notebook(&app.open_docs[tab_idx].notebook);
        let count = cards.len();
        if count > 0 {
            let mut deck = FlashcardDeck::new(format!("{} — Study Deck", app.open_docs[tab_idx].notebook.title));
            deck.cards = cards;
            app.library.flashcard_decks.push(deck);
            app.persist_library();
            app.notify(format!("Generated {count} flashcards in Study & Decks!"));
        } else {
            app.notify("Add 'Term: Definition' lines to auto-generate flashcards.");
        }
    }
    if open_translate {
        let sample = app.open_docs[tab_idx].notebook.flow_text.clone();
        app.open_translate(Some(sample));
    }
    if let Some((r, c)) = ins_grid_tbl {
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
        sess.wc.push_block_undo(&doc.notebook.word_data.blocks);
        let tid = doc.notebook.word_data.alloc_id();
        sess.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
            sess.wc.active_block_idx,
            crate::engine::wordcraft::DocBlock::Table(crate::engine::wordcraft::DocTable::new(tid, r, c)),
        );
        let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
        doc.notebook.flow_text = ft;
        sess.attrs = fa;
        sess.attrs_dirty = true;
        doc.notebook.touch();
        doc.dirty = true;
        app.notify(format!("Inserted inline {r}×{c} formula table"));
    }
    if ins_image {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg"])
            .pick_file()
            && let Ok(bytes) = std::fs::read(&path)
        {
            let doc = &mut app.open_docs[tab_idx];
            doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
            sess.wc.push_block_undo(&doc.notebook.word_data.blocks);
            let oid = doc.notebook.word_data.alloc_id();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png");
            let key = format!("word_img_{oid}.{ext}");
            doc.assets.files.insert(key.clone(), bytes);
            let cap = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Figure").to_owned();
            sess.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
                sess.wc.active_block_idx,
                crate::engine::wordcraft::DocBlock::Image {
                    id: oid,
                    asset_key: key,
                    width_pct: 0.72,
                    align: 1,
                    wrap: crate::engine::wordcraft::ImageWrap::Inline,
                    side_note: String::new(),
                    caption: format!("Figure {oid}: {cap}"),
                },
            );
            let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
            doc.notebook.flow_text = ft;
            sess.attrs = fa;
            sess.attrs_dirty = true;
            doc.notebook.touch();
            doc.dirty = true;
            app.notify("Inserted inline image");
        }
    }
    if ins_eq {
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
        sess.wc.push_block_undo(&doc.notebook.word_data.blocks);
        let oid = doc.notebook.word_data.alloc_id();
        sess.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
            sess.wc.active_block_idx,
            crate::engine::wordcraft::DocBlock::Equation {
                id: oid,
                latex: r"rac{-b \pm \sqrt{b^2 - 4ac}}{2a}".to_owned(),
                caption: String::new(),
                numbered: true,
            },
        );
        let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
        doc.notebook.flow_text = ft;
        sess.attrs = fa;
        sess.attrs_dirty = true;
        doc.notebook.touch();
        doc.dirty = true;
        app.notify("Inserted rendered LaTeX equation");
    }
    if ins_chart {
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
        sess.wc.push_block_undo(&doc.notebook.word_data.blocks);
        let cid = doc.notebook.word_data.alloc_id();
        sess.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
            sess.wc.active_block_idx,
            crate::engine::wordcraft::DocBlock::Chart(crate::engine::wordcraft::DocChart::sample(cid)),
        );
        let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
        doc.notebook.flow_text = ft;
        sess.attrs = fa;
        sess.attrs_dirty = true;
        doc.notebook.touch();
        doc.dirty = true;
        app.notify("Inserted interactive vector chart");
    }
    if ins_smartart {
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
        sess.wc.push_block_undo(&doc.notebook.word_data.blocks);
        let sid = doc.notebook.word_data.alloc_id();
        sess.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
            sess.wc.active_block_idx,
            crate::engine::wordcraft::DocBlock::SmartArt(crate::engine::wordcraft::DocSmartArt::sample(sid)),
        );
        let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
        doc.notebook.flow_text = ft;
        sess.attrs = fa;
        sess.attrs_dirty = true;
        doc.notebook.touch();
        doc.dirty = true;
        app.notify("Inserted SmartArt diagram");
    }
    if ins_wordart {
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
        sess.wc.push_block_undo(&doc.notebook.word_data.blocks);
        let wid = doc.notebook.word_data.alloc_id();
        sess.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
            sess.wc.active_block_idx,
            crate::engine::wordcraft::DocBlock::WordArt(crate::engine::wordcraft::DocWordArt::sample(wid)),
        );
        let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
        doc.notebook.flow_text = ft;
        sess.attrs = fa;
        sess.attrs_dirty = true;
        doc.notebook.touch();
        doc.dirty = true;
        app.notify("Inserted WordArt header");
    }
    if let Some(fk) = ins_form {
        use crate::engine::wordcraft::{DocBlock, DocFormControl, FormControlKind};
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
        sess.wc.push_block_undo(&doc.notebook.word_data.blocks);
        let fid = doc.notebook.word_data.alloc_id();
        let fc = match fk {
            0 => DocFormControl { id: fid, label: "Approved".into(), kind: FormControlKind::Checkbox { checked: false } },
            1 => DocFormControl { id: fid, label: "Status".into(), kind: FormControlKind::Dropdown { options: vec!["Draft".into(), "In Review".into(), "Final".into()], selected: 0 } },
            2 => DocFormControl { id: fid, label: "Date".into(), kind: FormControlKind::DatePicker { iso_date: chrono::Local::now().format("%Y-%m-%d").to_string() } },
            _ => DocFormControl { id: fid, label: "Reviewer".into(), kind: FormControlKind::TextField { value: String::new(), placeholder: "Enter name…".into() } },
        };
        sess.wc.active_block_idx = doc.notebook.word_data.insert_block_after(sess.wc.active_block_idx, DocBlock::FormControl(fc));
        let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
        doc.notebook.flow_text = ft;
        sess.attrs = fa;
        sess.attrs_dirty = true;
        doc.notebook.touch();
        doc.dirty = true;
        app.notify("Inserted form content control");
    }
    if print_doc {
        let d = &app.open_docs[tab_idx];
        let pdf_bytes = crate::engine::wordcraft::export_text_document_pdf(
            &d.notebook.title,
            &d.notebook.flow_text,
            &d.notebook.flow_meta,
            &d.notebook.page_setup,
            &d.notebook.word_data,
            &d.assets,
        );
        let tmp_path = std::env::temp_dir().join(format!("notesys_print_{}.pdf", d.notebook.id));
        match std::fs::write(&tmp_path, &pdf_bytes).map_err(|e| e.to_string()).and_then(|()| notesys_print::print_pdf(&tmp_path)) {
            Ok(()) => app.notify("Sent document to system printer"),
            Err(e) => app.notify(format!("Print: {e}")),
        }
    }
    if let Some(kind) = export {
        sess.flush_into_notebook(&mut app.open_docs[tab_idx].notebook);
        let d = &app.open_docs[tab_idx];
        let (title, text, meta) = (d.notebook.title.clone(), d.notebook.flow_text.clone(), d.notebook.flow_meta);
        let (ext, body) = match kind {
            "rtf" => ("rtf", to_rtf(&text, &sess.attrs, &meta)),
            "html" => ("html", to_html(&title, &text, &sess.attrs, &meta)),
            "md" => ("md", crate::engine::docx::to_markdown(&text, &sess.attrs)),
            "pdf" => {
                let bytes = crate::engine::wordcraft::export_text_document_pdf(
                    &title,
                    &text,
                    &meta,
                    &d.notebook.page_setup,
                    &d.notebook.word_data,
                    &d.assets,
                );
                if let Some(path) = rfd::FileDialog::new().set_file_name(format!("{title}.pdf")).add_filter("PDF", &["pdf"]).save_file() {
                    match std::fs::write(&path, bytes) {
                        Ok(()) => app.notify(format!("Exported {}", path.display())),
                        Err(e) => app.notify(format!("Export failed: {e}")),
                    }
                }
                app.text_sessions.insert(doc_id, sess);
                return;
            }
            "epub" => match crate::engine::wordcraft_formats::export_epub(&title, &text, &d.notebook.word_data) {
                Ok(bytes) => {
                    if let Some(path) = rfd::FileDialog::new().set_file_name(format!("{title}.epub")).add_filter("EPUB", &["epub"]).save_file() {
                        match std::fs::write(&path, bytes) {
                            Ok(()) => app.notify(format!("Exported {}", path.display())),
                            Err(e) => app.notify(format!("Export failed: {e}")),
                        }
                    }
                    app.text_sessions.insert(doc_id, sess);
                    return;
                }
                Err(e) => {
                    app.notify(format!("Export failed: {e}"));
                    app.text_sessions.insert(doc_id, sess);
                    return;
                }
            },
            "wordml" => ("xml", crate::engine::wordcraft_formats::export_wordml2003(&title, &text, &d.notebook.word_data)),
            "odt" => match crate::engine::wordcraft::export_odt(&title, &text, &d.notebook.word_data) {
                Ok(bytes) => {
                    if let Some(path) = rfd::FileDialog::new().set_file_name(format!("{title}.odt")).add_filter("OpenDocument", &["odt"]).save_file() {
                        match std::fs::write(&path, bytes) {
                            Ok(()) => app.notify(format!("Exported {}", path.display())),
                            Err(e) => app.notify(format!("Export failed: {e}")),
                        }
                    }
                    app.text_sessions.insert(doc_id, sess);
                    return;
                }
                Err(e) => {
                    app.notify(format!("Export failed: {e}"));
                    app.text_sessions.insert(doc_id, sess);
                    return;
                }
            },
            "docx" => match crate::engine::docx::to_docx_full(&title, &text, &sess.attrs, &meta, &d.notebook.page_setup, &d.notebook.word_data, &d.assets) {
                Ok(bytes) => {
                    if let Some(path) = rfd::FileDialog::new().set_file_name(format!("{title}.docx")).add_filter("docx", &["docx"]).save_file() {
                        match std::fs::write(&path, bytes) {
                            Ok(()) => app.notify(format!("Exported {}", path.display())),
                            Err(e) => app.notify(format!("Export failed: {e}")),
                        }
                    }
                    app.text_sessions.insert(doc_id, sess);
                    return;
                }
                Err(e) => {
                    app.notify(format!("Export failed: {e}"));
                    app.text_sessions.insert(doc_id, sess);
                    return;
                }
            },
            _ => ("txt", text),
        };
        if let Some(path) = rfd::FileDialog::new().set_file_name(format!("{title}.{ext}")).add_filter(ext, &[ext]).save_file() {
            match std::fs::write(&path, body) {
                Ok(()) => app.notify(format!("Exported {}", path.display())),
                Err(e) => app.notify(format!("Export failed: {e}")),
            }
        }
    }

    app.text_sessions.insert(doc_id, sess);
}

// ------------------------------------------------------------------------------------------
// Ribbon
// ------------------------------------------------------------------------------------------

/// Icon button for the ribbon (32 px, selectable).
fn ribbon_icon(ui: &mut Ui, icon: super::icons::IconKind, selected: bool, tip: &str) -> egui::Response {
    super::icons::dark_icon_button(ui, icon, selected, tip, super::grid::CONTROL)
}

/// Typographic button: the letter is the icon (B bold, I italic, U underline, S strike, x2 / x-2).
fn glyph_btn(ui: &mut Ui, kind: u8, selected: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(super::grid::CONTROL), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 8, toolbar_active_pill());
    } else if resp.hovered() {
        p.rect_filled(rect, 8, toolbar_hover());
    }
    let col = if selected { accent_color() } else { icon_fg() };
    let c = rect.center();
    let big = FontId::new(17.0, super::theme::semibold_family());
    match kind {
        0 => { p.text(c, egui::Align2::CENTER_CENTER, "B", big, col); }
        1 => {
            let mut job = egui::text::LayoutJob::default();
            job.append("I", 0.0, egui::text::TextFormat { font_id: FontId::new(17.0, egui::FontFamily::Proportional), color: col, italics: true, ..Default::default() });
            let g = ui.fonts(|f| f.layout_job(job));
            p.galley(c - g.size() * 0.5, g, col);
        }
        2 => {
            p.text(c - Vec2::new(0.0, 1.0), egui::Align2::CENTER_CENTER, "U", FontId::new(16.0, egui::FontFamily::Proportional), col);
            p.hline(c.x - 5.0..=c.x + 5.0, c.y + 9.0, Stroke::new(1.5_f32, col));
        }
        3 => {
            p.text(c, egui::Align2::CENTER_CENTER, "S", FontId::new(16.0, egui::FontFamily::Proportional), col);
            p.hline(c.x - 6.0..=c.x + 6.0, c.y, Stroke::new(1.5_f32, col));
        }
        4 => {
            p.text(c - Vec2::new(3.0, 1.0), egui::Align2::CENTER_CENTER, "x", FontId::new(16.0, egui::FontFamily::Proportional), col);
            p.text(c + Vec2::new(6.0, 5.0), egui::Align2::CENTER_CENTER, "2", FontId::new(9.0, egui::FontFamily::Proportional), col);
        }
        _ => {
            p.text(c - Vec2::new(3.0, -1.0), egui::Align2::CENTER_CENTER, "x", FontId::new(16.0, egui::FontFamily::Proportional), col);
            p.text(c + Vec2::new(6.0, -6.0), egui::Align2::CENTER_CENTER, "2", FontId::new(9.0, egui::FontFamily::Proportional), col);
        }
    }
    resp.on_hover_text(tip)
}

/// A uniform 28 px dropdown pill (icon, label, chevron) matching Save/Editing/Comments chrome.
fn menu_pill(ui: &mut Ui, id: &str, icon: super::icons::IconKind, label: &str, add: impl FnOnce(&mut Ui)) {
    let pid = ui.make_persistent_id(id);
    let font = FontId::proportional(12.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text_primary());
    let w = (galley.size().x + 44.0).max(76.0);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if r.is_pointer_button_down_on() || r.hovered() {
            fill_soft()
        } else {
            fill_control()
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(8),
            fill,
            Stroke::new(1.0_f32, border_subtle()),
            egui::StrokeKind::Inside,
        );
        super::icons::paint_icon(
            ui.painter(),
            egui::Rect::from_center_size(egui::pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(13.0)),
            icon,
            text_primary(),
        );
        ui.painter().galley(
            egui::pos2(rect.left() + 25.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_primary(),
        );
        super::icons::paint_icon(
            ui.painter(),
            egui::Rect::from_center_size(egui::pos2(rect.right() - 12.0, rect.center().y), Vec2::splat(11.0)),
            super::icons::IconKind::ChevronDown,
            text_secondary(),
        );
    }
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(pid));
    }
    egui::popup_below_widget(ui, pid, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(230.0);
        add(ui);
    });
}

fn rbtn(ui: &mut Ui, label: impl Into<egui::WidgetText>, selected: bool, tip: &str) -> egui::Response {
    ui.add(egui::Button::new(label).selected(selected).min_size(Vec2::new(30.0, 28.0)).corner_radius(8)).on_hover_text(tip)
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).size(11.5).family(super::theme::semibold_family()).color(text_secondary()));
    ui.add_space(2.0);
}

fn swatches(ui: &mut Ui, current: u32, none_label: &str, out: &mut Option<u32>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
        for c in PALETTE.iter() {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
            let v = rgb_u32(*c);
            ui.painter().rect_filled(rect, 6.0, rgb_c32(*c));
            ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0_f32, Color32::from_black_alpha(46)), egui::StrokeKind::Inside);
            if current == v {
                ui.painter().rect_stroke(rect.expand(1.5), 7.0, Stroke::new(2.0_f32, text_primary()), egui::StrokeKind::Outside);
            } else if resp.hovered() {
                ui.painter().rect_stroke(rect, 6.0, Stroke::new(2.0_f32, accent_color()), egui::StrokeKind::Outside);
            }
            if resp.clicked() {
                *out = Some(v);
            }
        }
        if ui.add(egui::Button::new(RichText::new(none_label).size(11.0)).corner_radius(8)).clicked() {
            *out = Some(0);
        }
        let mut c = if current == 0 { Color32::BLACK } else { rgb_c32(u32_rgb(current)) };
        if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
            *out = Some(rgb_u32([c.r(), c.g(), c.b()]));
        }
    });
}

/// Word-familiar NoteSys 9-tab ribbon with per-document IDs, Alt+1..=9 navigation, named Home
/// groups, width-aware quick actions, and a viewport-constrained formatting popover.
#[allow(clippy::too_many_arguments)]
fn word_big_btn(
    ui: &mut Ui,
    icon: super::icons::IconKind,
    label: &str,
    selected: bool,
    tip: &str,
) -> egui::Response {
    let fg = if selected { accent_color() } else { text_primary() };
    let bg = if selected {
        accent_color().gamma_multiply(0.14)
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, accent_color().gamma_multiply(0.45))
    } else {
        Stroke::NONE
    };
    let w = (label.len() as f32 * 5.8 + 16.0).clamp(44.0, 74.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = super::motion::hover_fade(ui.ctx(), resp.id.with("wb_hov"), resp.hovered());
        let hover_bg = if selected {
            bg
        } else if hov > 0.01 {
            fill_soft().gamma_multiply(hov)
        } else {
            bg
        };
        let draw_rect = rect.translate(Vec2::new(0.0, -1.0 * hov));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(8),
            hover_bg,
            stroke,
            egui::StrokeKind::Inside,
        );
        let icon_pos = egui::pos2(draw_rect.center().x, draw_rect.top() + 15.0);
        super::icons::paint_icon(
            ui.painter(),
            egui::Rect::from_center_size(icon_pos, Vec2::splat(15.0)),
            icon,
            fg,
        );
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(10.5),
            if selected { fg } else { text_secondary() },
        );
        let text_pos = egui::pos2(
            draw_rect.center().x - galley.size().x * 0.5,
            draw_rect.bottom() - galley.size().y - 3.0,
        );
        ui.painter().galley(text_pos, galley, text_secondary());
    }
    super::kit_widgets::track_tooltip(&resp, tip);
    resp.on_hover_text(tip)
}

fn word_small_btn(
    ui: &mut Ui,
    icon: Option<super::icons::IconKind>,
    label: &str,
    selected: bool,
    tip: &str,
) -> egui::Response {
    let fg = if selected { accent_color() } else { text_primary() };
    let bg = if selected { accent_color().gamma_multiply(0.14) } else { fill_soft() };
    let stroke = if selected {
        Stroke::new(1.0_f32, accent_color().gamma_multiply(0.45))
    } else {
        Stroke::new(1.0_f32, border_subtle())
    };
    let w = (label.len() as f32 * 6.4 + if icon.is_some() { 30.0 } else { 16.0 }).clamp(34.0, 148.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if resp.hovered() && !selected {
            fill_control()
        } else {
            bg
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        let mut x = rect.left() + 8.0;
        if let Some(ic) = icon {
            super::icons::paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(egui::pos2(x + 6.0, rect.center().y), Vec2::splat(12.5)),
                ic,
                fg,
            );
            x += 16.0;
        }
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(11.5),
            fg,
        );
        let text_x = if icon.is_some() {
            x
        } else {
            rect.center().x - galley.size().x * 0.5
        };
        ui.painter().galley(
            egui::pos2(text_x, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    super::kit_widgets::track_tooltip(&resp, tip);
    resp.on_hover_text(tip)
}

fn word_ribbon_group(ui: &mut Ui, title: &str, add_body: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
            let body_resp = ui
                .allocate_ui_with_layout(
                    Vec2::new(0.0, 52.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                        add_body(ui);
                    },
                )
                .response;
            let title_galley = ui.painter().layout_no_wrap(
                title.to_owned(),
                egui::FontId::proportional(10.0),
                text_muted(),
            );
            let lbl_w = body_resp.rect.width().max(title_galley.size().x + 8.0);
            let (lbl_rect, _) = ui.allocate_exact_size(Vec2::new(lbl_w, 14.0), egui::Sense::hover());
            let pos = egui::pos2(
                lbl_rect.center().x - title_galley.size().x * 0.5,
                lbl_rect.center().y - title_galley.size().y * 0.5,
            );
            ui.painter().galley(pos, title_galley, text_muted());
        });
        let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(6.0, 62.0), egui::Sense::hover());
        let x = sep_rect.center().x;
        ui.painter().line_segment(
            [egui::pos2(x, sep_rect.top() + 4.0), egui::pos2(x, sep_rect.bottom() - 4.0)],
            Stroke::new(1.0_f32, border_subtle()),
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn ribbon(
    ui: &mut Ui,
    doc_id: uuid::Uuid,
    doc_title: &str,
    s: &mut EditorSession,
    fb: &FontBook,
    meta: &FlowMeta,
    setup: &mut crate::engine::pagesetup::PageSetup,
    wd: &mut crate::engine::wordcraft::WordDocumentData,
    cur: CharStyle,
    stt_active: bool,
    acts: &mut Vec<Act>,
) -> bool {
    use crate::engine::wordcraft::{
        CitationStyle, DocStyleSet, DocViewMode, EditingMode, MarkupMode, QUICK_SYMBOLS, WordDrawer,
        format_bibliography,
    };

    let mut setup_dirty = false;
    let mut text_btn: Option<egui::Response> = None;
    if ui.input(|i| i.modifiers.alt && !i.modifiers.ctrl && !i.modifiers.mac_cmd) {
        let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (idx, k) in keys.into_iter().enumerate() {
            if ui.input(|i| i.key_pressed(k)) {
                s.ribbon_tab = idx;
            }
        }
    }

    let avail_w = ui.available_width();
    let narrow = avail_w < 860.0;
    let tab_labels = ["File", "Home", "Insert", "Design", "Layout", "References", "Mailings", "Review", "View"];
    s.ribbon_tab = s.ribbon_tab.min(tab_labels.len() - 1);

    Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .shadow(Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(18) })
        .show(ui, |ui| {
            // MS Word 2026 Quick Access + Document Title + Tell-Me Search + Mode/Share Strip
            ui.horizontal(|ui| {
                ui.set_height(28.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                if ribbon_icon(ui, super::icons::IconKind::Check, false, "Save document (Ctrl+S)").clicked() {
                    acts.push(Act::Save);
                }
                if ribbon_icon(ui, super::icons::IconKind::Undo, false, "Undo (Ctrl+Z)").clicked() {
                    acts.push(Act::Undo);
                }
                if ribbon_icon(ui, super::icons::IconKind::Redo, false, "Redo (Ctrl+Y)").clicked() {
                    acts.push(Act::Redo);
                }
                if !narrow {
                    ui.add_space(6.0);
                    let doc_title = if doc_title.trim().is_empty() { "Untitled Document" } else { doc_title.trim() };
                    ui.add(egui::Label::new(
                        RichText::new(doc_title)
                            .size(12.5)
                            .family(super::theme::semibold_family())
                            .color(text_primary()),
                    ).truncate());
                    ui.add_space(10.0);
                    if super::nsm::search_trigger(ui, ("word_tell_me", doc_id), "Tell me what you want to do…", "Ctrl+K").clicked() {
                        super::command_palette::toggle(ui.ctx());
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if super::nsm::button(
                        ui,
                        ("rb_save", doc_id),
                        None,
                        "Save",
                        super::nsm::ButtonVariant::Primary,
                        26.0,
                    )
                    .on_hover_text("Save document (Ctrl+S)")
                    .clicked()
                    {
                        acts.push(Act::Save);
                    }
                    menu_pill(ui, &format!("rb_export_{doc_id}"), super::icons::IconKind::Export, "Export", |ui| {
                        use super::icons::{IconKind as I, menu_row};
                        if menu_row(ui, I::Export, "Word document (.docx)").clicked() { acts.push(Act::Export("docx")); }
                        if menu_row(ui, I::Print, "Vector PDF (.pdf)").clicked() { acts.push(Act::Export("pdf")); }
                        if menu_row(ui, I::Page, "OpenDocument (.odt)").clicked() { acts.push(Act::Export("odt")); }
                        if menu_row(ui, I::Bookmark, "EPUB eBook (.epub)").clicked() { acts.push(Act::Export("epub")); }
                        if menu_row(ui, I::Page, "WordML 2003 (.xml)").clicked() { acts.push(Act::Export("wordml")); }
                        if menu_row(ui, I::TextBox, "Markdown (.md)").clicked() { acts.push(Act::Export("md")); }
                        if menu_row(ui, I::Present, "Web page (.html)").clicked() { acts.push(Act::Export("html")); }
                        if menu_row(ui, I::Folder, "Rich text (.rtf)").clicked() { acts.push(Act::Export("rtf")); }
                        if menu_row(ui, I::List, "Plain text (.txt)").clicked() { acts.push(Act::Export("txt")); }
                    });
                    let mode_lbl = s.wc.editing_mode.label();
                    if super::widgets::tool_chip(ui, mode_lbl, s.wc.editing_mode != EditingMode::Editing)
                        .on_hover_text("Cycle Editing / Reviewing / Viewing mode")
                        .clicked()
                    {
                        s.wc.editing_mode = match s.wc.editing_mode {
                            EditingMode::Editing => {
                                wd.track_changes = true;
                                wd.read_only = false;
                                setup_dirty = true;
                                EditingMode::Reviewing
                            }
                            EditingMode::Reviewing => {
                                wd.read_only = true;
                                setup_dirty = true;
                                EditingMode::Viewing
                            }
                            EditingMode::Viewing => {
                                wd.read_only = false;
                                setup_dirty = true;
                                EditingMode::Editing
                            }
                        };
                    }
                    let c_lbl = if wd.comments.is_empty() {
                        "Comments".to_owned()
                    } else {
                        format!("Comments ({})", wd.comments.len())
                    };
                    if super::widgets::tool_chip(ui, &c_lbl, s.wc.drawer == WordDrawer::Comments).clicked() {
                        s.wc.drawer = if s.wc.drawer == WordDrawer::Comments { WordDrawer::None } else { WordDrawer::Comments };
                    }
                    if ribbon_icon(
                        ui,
                        if s.ribbon_collapsed {
                            super::icons::IconKind::ChevronDown
                        } else {
                            super::icons::IconKind::ChevronUp
                        },
                        s.ribbon_collapsed,
                        if s.ribbon_collapsed { "Expand Ribbon" } else { "Collapse Ribbon" },
                    )
                    .clicked()
                    {
                        s.ribbon_collapsed = !s.ribbon_collapsed;
                    }
                });
            });
            ui.add_space(4.0);
            // Keep NoteSys sliding Tab Pill intact
            egui::ScrollArea::horizontal()
                .id_salt(("notesys_text_ribbon_scroll", doc_id))
                .show(ui, |ui| {
                    super::nsm::tabs_compact(
                        ui,
                        egui::Id::new(("notesys_text_ribbon_tabs", doc_id)),
                        &mut s.ribbon_tab,
                        &tab_labels,
                        780.0,
                    );
                });

            // Spring slide + collapse animation for MS Word 2026 Fluent ribbon body
            let anim_id = egui::Id::new(("word_ribbon_anim", doc_id));
            let (mut prev_tab, mut slide_spring, mut collapse_spring) = ui.ctx().data(|d| {
                d.get_temp::<(usize, super::kit_widgets::Spring1D, super::kit_widgets::Spring1D)>(anim_id)
            }).unwrap_or_else(|| (
                s.ribbon_tab,
                super::kit_widgets::Spring1D::new(0.0, 340.0, 28.0),
                super::kit_widgets::Spring1D::new(if s.ribbon_collapsed { 0.0 } else { 1.0 }, 320.0, 28.0),
            ));
            let reduced = super::motion::reduced(ui.ctx());
            if s.ribbon_tab != prev_tab {
                if !reduced {
                    slide_spring.value = if s.ribbon_tab > prev_tab { 26.0 } else { -26.0 };
                    slide_spring.velocity = 0.0;
                }
                prev_tab = s.ribbon_tab;
            }
            let dt = ui.ctx().input(|i| i.stable_dt);
            let mut animating = false;
            if reduced {
                slide_spring.value = 0.0;
                collapse_spring.value = if s.ribbon_collapsed { 0.0 } else { 1.0 };
            } else {
                animating |= slide_spring.step(0.0, dt);
                animating |= collapse_spring.step(if s.ribbon_collapsed { 0.0 } else { 1.0 }, dt);
            }
            if animating {
                crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
            }
            ui.ctx().data_mut(|d| d.insert_temp(anim_id, (prev_tab, slide_spring, collapse_spring)));

            let open_t = collapse_spring.value.clamp(0.0, 1.0);
            if open_t > 0.02 {
            ui.add_space(4.0 * open_t);
            let body_h = 72.0 * open_t;
            let fade_alpha = (1.0 - (slide_spring.value.abs() / 30.0)).clamp(0.35, 1.0) * open_t;
            egui::ScrollArea::horizontal()
                .id_salt(("notesys_ribbon_body_scroll", doc_id, s.ribbon_tab))
                .max_height(body_h)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
            ui.set_opacity(fade_alpha);
            if slide_spring.value.abs() > 0.25 {
                ui.add_space(slide_spring.value.max(0.0));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                let _close_ribbon_check = true;
                match s.ribbon_tab {
                    0 => {
                        word_ribbon_group(ui, "Document", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Check, "Save", false, "Save native NoteSys document (Ctrl+S)").clicked() { acts.push(Act::Save); }
                            if word_big_btn(ui, super::icons::IconKind::Print, "Print", false, "Print document via system printer (Ctrl+P)").clicked() { acts.push(Act::PrintDoc); }
                            if word_big_btn(ui, super::icons::IconKind::Page, "Page Setup", false, "Configure page size, margins, headers & footers").clicked() {
                                acts.push(Act::Insert("\u{1}pagesetup".into()));
                            }
                            if word_big_btn(ui, super::icons::IconKind::ReadOnly, if wd.read_only { "Protected" } else { "Protect" }, wd.read_only, "Toggle read-only document protection").clicked() {
                                wd.read_only = !wd.read_only;
                                s.wc.editing_mode = if wd.read_only { EditingMode::Viewing } else { EditingMode::Editing };
                                setup_dirty = true;
                            }
                        });
                        word_ribbon_group(ui, "Export", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, Some(super::icons::IconKind::Export), "Word (.docx)", false, "Export Microsoft Word (.docx)").clicked() { acts.push(Act::Export("docx")); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Print), "PDF (.pdf)", false, "Export multi-page Vector PDF").clicked() { acts.push(Act::Export("pdf")); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Page), "ODT (.odt)", false, "Export ODF 1.2 OpenDocument Text").clicked() { acts.push(Act::Export("odt")); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Bookmark), "EPUB (.epub)", false, "Export EPUB 3.0 eBook").clicked() { acts.push(Act::Export("epub")); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Page), "WordML", false, "Export WordML 2003 XML").clicked() { acts.push(Act::Export("wordml")); }
                                });
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, Some(super::icons::IconKind::TextBox), "Markdown (.md)", false, "Export Markdown (.md)").clicked() { acts.push(Act::Export("md")); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Present), "HTML (.html)", false, "Export Web Page (.html)").clicked() { acts.push(Act::Export("html")); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Folder), "RTF (.rtf)", false, "Export Rich Text (.rtf)").clicked() { acts.push(Act::Export("rtf")); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::List), "Plain Text (.txt)", false, "Export Plain Text (.txt)").clicked() { acts.push(Act::Export("txt")); }
                                });
                            });
                        });
                    }
                    1 => {
                        word_ribbon_group(ui, "Clipboard", |ui| {
                            let fp_armed = s.wc.format_painter.is_some();
                            if word_big_btn(ui, super::icons::IconKind::Paste, "Paste", false, "Paste plain text only (Ctrl+Shift+V)").clicked() {
                                acts.push(Act::PastePlain);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                if word_small_btn(ui, Some(super::icons::IconKind::Highlighter), "Format Painter", fp_armed, "Copy formatting from current selection and apply to next").clicked() {
                                    acts.push(Act::FormatPainter);
                                }
                                if word_small_btn(ui, Some(super::icons::IconKind::Eraser), "Clear Format", false, "Clear formatting").clicked() {
                                    acts.push(Act::ClearFormat);
                                }
                            });
                        });
                        word_ribbon_group(ui, "Font", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    let label = RichText::new("Aa  Font & Style").size(11.5).strong().color(if s.panel_open { Color32::WHITE } else { text_primary() });
                                    let r = ui.add(egui::Button::new(label).fill(if s.panel_open { accent_color() } else { fill_control() }).corner_radius(CornerRadius::same(4)).min_size(Vec2::new(104.0, 24.0)));
                                    if r.clicked() { s.panel_open = !s.panel_open; }
                                    text_btn = Some(r);
                                    let eff_font = if cur.font == 0 { meta.default_font } else { cur.font };
                                    egui::ComboBox::from_id_salt(("rb_home_font", doc_id))
                                        .width(104.0)
                                        .selected_text(FontBook::name_of(eff_font))
                                        .show_ui(ui, |ui| {
                                            for (id, name, _) in CATALOG {
                                                if (fb.available(*id) || *id == 1)
                                                    && ui.selectable_label(eff_font == *id, *name).clicked()
                                                {
                                                    acts.push(Act::Font(*id));
                                                }
                                            }
                                        });
                                    let eff_size = if cur.size_pt == 0 { meta.default_size_pt } else { cur.size_pt };
                                    egui::ComboBox::from_id_salt(("rb_home_fsize", doc_id))
                                        .width(52.0)
                                        .selected_text(format!("{eff_size}"))
                                        .show_ui(ui, |ui| {
                                            for sz in [8u8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72] {
                                                if ui.selectable_label(eff_size == sz, format!("{sz} pt")).clicked() {
                                                    acts.push(Act::Size(sz));
                                                }
                                            }
                                        });
                                    if word_small_btn(ui, None, "A-", false, "Shrink font").clicked() { acts.push(Act::SizeDelta(-1)); }
                                    if word_small_btn(ui, None, "A+", false, "Grow font").clicked() { acts.push(Act::SizeDelta(1)); }
                                });
                                ui.horizontal(|ui| {
                                    if glyph_btn(ui, 0, cur.has(BOLD), "Bold (Ctrl+B)").clicked() { acts.push(Act::Toggle(BOLD)); }
                                    if glyph_btn(ui, 1, cur.has(ITALIC), "Italic (Ctrl+I)").clicked() { acts.push(Act::Toggle(ITALIC)); }
                                    if glyph_btn(ui, 2, cur.has(UNDERLINE), "Underline (Ctrl+U)").clicked() { acts.push(Act::Toggle(UNDERLINE)); }
                                    if glyph_btn(ui, 3, cur.has(STRIKE), "Strikethrough").clicked() { acts.push(Act::Toggle(STRIKE)); }
                                    if glyph_btn(ui, 4, cur.has(SUB), "Subscript").clicked() { acts.push(Act::Toggle(SUB)); }
                                    if glyph_btn(ui, 5, cur.has(SUPER), "Superscript").clicked() { acts.push(Act::Toggle(SUPER)); }
                                    // MS Word Font Color ("A" + color bar) with GPU color_picker popover
                                    let fg_col = if cur.color != 0 {
                                        rgb_c32(u32_rgb(cur.color))
                                    } else {
                                        text_primary()
                                    };
                                    let fg_pid = ui.make_persistent_id(("rb_font_color_pop", doc_id));
                                    let (fg_r, fg_resp) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
                                    ui.painter().rect_filled(fg_r, CornerRadius::same(4), if fg_resp.hovered() { fill_control() } else { fill_soft() });
                                    ui.painter().rect_stroke(fg_r, CornerRadius::same(4), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
                                    ui.painter().text(egui::pos2(fg_r.center().x, fg_r.center().y - 2.0), egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(12.5), text_primary());
                                    ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(fg_r.left() + 5.0, fg_r.bottom() - 5.0), Vec2::new(fg_r.width() - 10.0, 2.5)), 1.0, fg_col);
                                    let fg_resp = fg_resp.on_hover_text("Font color");
                                    if fg_resp.clicked() {
                                        ui.memory_mut(|m| m.toggle_popup(fg_pid));
                                    }
                                    egui::popup_below_widget(ui, fg_pid, &fg_resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                                        let [r, g, b] = if cur.color != 0 { u32_rgb(cur.color) } else { [24, 24, 28] };
                                        let mut hsva = super::kit_widgets::Hsva::from_rgb(r, g, b, 255);
                                        if super::kit_widgets::color_picker(ui, &mut hsva) {
                                            let c = hsva.to_color32();
                                            acts.push(Act::Color(rgb_u32([c.r(), c.g(), c.b()])));
                                        }
                                        if ui.small_button("Automatic").clicked() {
                                            acts.push(Act::Color(0));
                                        }
                                    });
                                    // MS Word Text Highlight Color with GPU color_picker popover
                                    let hl_col = if cur.bg != 0 {
                                        rgb_c32(u32_rgb(cur.bg))
                                    } else {
                                        Color32::YELLOW
                                    };
                                    let hl_pid = ui.make_persistent_id(("rb_hl_color_pop", doc_id));
                                    let (hl_r, hl_resp) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
                                    ui.painter().rect_filled(hl_r, CornerRadius::same(4), if hl_resp.hovered() { fill_control() } else { fill_soft() });
                                    ui.painter().rect_stroke(hl_r, CornerRadius::same(4), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
                                    ui.painter().text(egui::pos2(hl_r.center().x, hl_r.center().y - 2.0), egui::Align2::CENTER_CENTER, "ab", egui::FontId::proportional(11.0), text_primary());
                                    ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(hl_r.left() + 5.0, hl_r.bottom() - 5.0), Vec2::new(hl_r.width() - 10.0, 2.5)), 1.0, hl_col);
                                    let hl_resp = hl_resp.on_hover_text("Text highlight color");
                                    if hl_resp.clicked() {
                                        ui.memory_mut(|m| m.toggle_popup(hl_pid));
                                    }
                                    egui::popup_below_widget(ui, hl_pid, &hl_resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                                        let [r, g, b] = if cur.bg != 0 { u32_rgb(cur.bg) } else { [255, 235, 59] };
                                        let mut hsva = super::kit_widgets::Hsva::from_rgb(r, g, b, 255);
                                        if super::kit_widgets::color_picker(ui, &mut hsva) {
                                            let c = hsva.to_color32();
                                            acts.push(Act::Highlight(rgb_u32([c.r(), c.g(), c.b()])));
                                        }
                                        if ui.small_button("No Color").clicked() {
                                            acts.push(Act::Highlight(0));
                                        }
                                    });
                                    if ribbon_icon(ui, super::icons::IconKind::Eraser, false, "Clear formatting").clicked() { acts.push(Act::ClearFormat); }
                                });
                            });
                        });
                        word_ribbon_group(ui, "Paragraph", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if ribbon_icon(ui, super::icons::IconKind::List, false, "Bulleted list").clicked() { acts.push(Act::Bullet); }
                                    if ribbon_icon(ui, super::icons::IconKind::NumberList, false, "Numbered list").clicked() { acts.push(Act::Number); }
                                    egui::ComboBox::from_id_salt(("rb_list_scheme", doc_id))
                                        .width(64.0)
                                        .selected_text(s.wc.list_scheme.label())
                                        .show_ui(ui, |ui| {
                                            for sc in crate::engine::wordcraft::ListScheme::ALL {
                                                ui.selectable_value(&mut s.wc.list_scheme, sc, sc.label());
                                            }
                                        });
                                    if ribbon_icon(ui, super::icons::IconKind::CheckList, false, "Checklist").clicked() { acts.push(Act::Check); }
                                    if ribbon_icon(ui, super::icons::IconKind::IndentOut, false, "Decrease indent").clicked() { acts.push(Act::Outdent); }
                                    if ribbon_icon(ui, super::icons::IconKind::IndentIn, false, "Increase indent").clicked() { acts.push(Act::Indent); }
                                    if word_small_btn(ui, None, "A→Z", false, "Sort selected lines alphabetically").clicked() { acts.push(Act::SortAlpha(true)); }
                                    if word_small_btn(ui, None, "¶", s.wc.show_invisibles, "Show/Hide formatting marks").clicked() { s.wc.show_invisibles = !s.wc.show_invisibles; }
                                });
                                ui.horizontal(|ui| {
                                    if ribbon_icon(ui, super::icons::IconKind::AlignLeft, meta.align == 0, "Align left (Ctrl+L)").clicked() { acts.push(Act::Align(0)); }
                                    if ribbon_icon(ui, super::icons::IconKind::AlignCenter, meta.align == 1, "Center (Ctrl+E)").clicked() { acts.push(Act::Align(1)); }
                                    if ribbon_icon(ui, super::icons::IconKind::AlignRight, meta.align == 2, "Align right (Ctrl+R)").clicked() { acts.push(Act::Align(2)); }
                                    if ribbon_icon(ui, super::icons::IconKind::AlignJustify, meta.align == 3, "Justify").clicked() { acts.push(Act::Align(3)); }
                                });
                            });
                        });
                        word_ribbon_group(ui, "Styles", |ui| {
                            let (th_hdr, _) = wd.theme.colors();
                            let th_hdr_col = rgb_c32([th_hdr[0], th_hdr[1], th_hdr[2]]);
                            Frame::new()
                                .fill(fill_control())
                                .stroke(Stroke::new(1.0_f32, border_subtle()))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                                        for (lbl, p, sz, is_bold, use_theme) in [
                                            ("Normal", ParaStyle::Normal, 11.5_f32, false, false),
                                            ("Heading 1", ParaStyle::Heading(1), 13.5, true, true),
                                            ("Heading 2", ParaStyle::Heading(2), 12.5, true, true),
                                            ("Heading 3", ParaStyle::Heading(3), 12.0, true, false),
                                            ("Title", ParaStyle::Title, 14.0, true, true),
                                            ("Quote", ParaStyle::Quote, 11.5, false, false),
                                            ("Code", ParaStyle::Code, 11.0, false, false),
                                        ] {
                                            let (card_r, card_resp) = ui.allocate_exact_size(Vec2::new(56.0, 42.0), Sense::click());
                                            let hov = super::motion::hover_fade(ui.ctx(), card_resp.id.with("st_hov"), card_resp.hovered());
                                            let bg = if hov > 0.01 { fill_soft().gamma_multiply(0.85 + 0.15 * hov) } else { fill_soft() };
                                            ui.painter().rect(
                                                card_r,
                                                CornerRadius::same(4),
                                                bg,
                                                Stroke::new(1.0_f32, if hov > 0.1 { accent_color().gamma_multiply(hov * 0.7) } else { border_subtle() }),
                                                egui::StrokeKind::Inside,
                                            );
                                            let mut sample_font = if matches!(p, ParaStyle::Code) {
                                                egui::FontId::new(sz * 0.85, mono_family())
                                            } else {
                                                egui::FontId::new(sz * 0.9, if is_bold { super::theme::semibold_family() } else { egui::FontFamily::Proportional })
                                            };
                                            let sample_col = if use_theme && !is_dark() { th_hdr_col } else { text_primary() };
                                            let _ = &mut sample_font;
                                            ui.painter().text(
                                                egui::pos2(card_r.center().x, card_r.top() + 14.0),
                                                egui::Align2::CENTER_CENTER,
                                                "AaBbCc",
                                                sample_font,
                                                sample_col,
                                            );
                                            ui.painter().text(
                                                egui::pos2(card_r.center().x, card_r.bottom() - 8.0),
                                                egui::Align2::CENTER_CENTER,
                                                lbl,
                                                egui::FontId::proportional(9.5),
                                                text_secondary(),
                                            );
                                            super::kit_widgets::track_tooltip(&card_resp, lbl);
                                            if card_resp.on_hover_text(format!("Apply {lbl} style")).clicked() {
                                                acts.push(Act::Preset(p));
                                            }
                                        }
                                    });
                                });
                        });
                        word_ribbon_group(ui, "Editing", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Search, "Find", s.find_open && !s.replace_open, "Find (Ctrl+F)").clicked() { acts.push(Act::Find); }
                            if word_big_btn(ui, super::icons::IconKind::Swap, "Replace", s.replace_open, "Replace (Ctrl+H)").clicked() { acts.push(Act::Replace); }
                        });
                        word_ribbon_group(ui, "Voice", |ui| {
                            if word_big_btn(
                                ui,
                                if stt_active { super::icons::IconKind::Stop } else { super::icons::IconKind::Mic },
                                if stt_active { "Stop" } else { "Dictate" },
                                stt_active,
                                if stt_active { "Stop Dictation (Esc)" } else { "Dictate (Ctrl+Shift+M)" },
                            ).clicked() {
                                acts.push(Act::Dictate);
                            }
                            let mut ac = crate::engine::autocorrect::global_options();
                            if word_big_btn(ui, super::icons::IconKind::Sparkles, "Editor", ac.enabled, "Toggle local Autocorrect & Proofing").clicked() {
                                ac.enabled = !ac.enabled;
                                crate::engine::autocorrect::set_global_options(ac);
                            }
                        });
                    }
                    2 => {
                        word_ribbon_group(ui, "Pages", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Page, "Cover Page", false, "Insert structured Cover Page").clicked() {
                                acts.push(Act::Insert(format!("# Document Title\nSubtitle\n\nAuthor · {}\n\n────────────────────────────────────────\n\n", chrono::Local::now().format("%B %-d, %Y"))));
                            }
                            if word_big_btn(ui, super::icons::IconKind::AddPage, "Page Break", false, "Insert manual page break (Ctrl+Enter)").clicked() {
                                s.wc.push_block_undo(&wd.blocks);
                                let id = wd.alloc_id();
                                s.wc.active_block_idx = wd.insert_block_after(
                                    s.wc.active_block_idx,
                                    crate::engine::wordcraft::DocBlock::PageBreak { id },
                                );
                                setup_dirty = true;
                            }
                        });
                        word_ribbon_group(ui, "Tables & Media", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, Some(super::icons::IconKind::DatabaseGrid), "Table 3×3", false, "Insert editable formula table").clicked() { acts.push(Act::InsertGridTable(3, 3)); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Grid), "Table 5×4", false, "Insert 5×4 formula table").clicked() { acts.push(Act::InsertGridTable(5, 4)); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Image), "Picture…", false, "Embed PNG/JPEG image with wrap & caption").clicked() { acts.push(Act::InsertImage); }
                                });
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, Some(super::icons::IconKind::Radial), "Chart", false, "Insert interactive Bar / Line / Pie chart").clicked() { acts.push(Act::InsertChart); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::GraphNetwork), "SmartArt", false, "Insert Process / Cycle / Hierarchy / Matrix diagram").clicked() { acts.push(Act::InsertSmartArt); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Sparkles), "WordArt", false, "Insert styled WordArt display text").clicked() { acts.push(Act::InsertWordArt); }
                                    menu_pill(ui, &format!("rb_fc_{doc_id}"), super::icons::IconKind::CheckList, "Form", |ui| {
                                        if super::widgets::tool_chip(ui, "Checkbox", false).clicked() { acts.push(Act::InsertFormControl(0)); ui.close_menu(); }
                                        if super::widgets::tool_chip(ui, "Dropdown", false).clicked() { acts.push(Act::InsertFormControl(1)); ui.close_menu(); }
                                        if super::widgets::tool_chip(ui, "Date Picker", false).clicked() { acts.push(Act::InsertFormControl(2)); ui.close_menu(); }
                                        if super::widgets::tool_chip(ui, "Text Field", false).clicked() { acts.push(Act::InsertFormControl(3)); ui.close_menu(); }
                                    });
                                });
                            });
                        });
                        word_ribbon_group(ui, "Links", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Connector, "Link", false, "Insert hyperlink template").clicked() { acts.push(Act::Insert("[Link text](https://)".into())); }
                            if word_big_btn(ui, super::icons::IconKind::Bookmark, "Bookmark", false, "Insert bookmark anchor").clicked() { acts.push(Act::Insert("[#section-anchor]".into())); }
                            if word_big_btn(ui, super::icons::IconKind::StickyNote, "Comment", s.wc.drawer == WordDrawer::Comments, "Add comment in right pane").clicked() {
                                s.wc.drawer = WordDrawer::Comments;
                            }
                        });
                        word_ribbon_group(ui, "Header & Footer", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::SplitView, "Header/Footer", s.wc.hf_editor_open, "Edit document header & footer").clicked() {
                                s.wc.hf_editor_open = !s.wc.hf_editor_open;
                            }
                            if word_big_btn(ui, super::icons::IconKind::NumberList, "Page #", setup.footer.contains("{page}"), "Add page numbers to footer").clicked()
                                && !setup.footer.contains("{page}")
                            {
                                if !setup.footer.is_empty() { setup.footer.push_str("  ·  "); }
                                setup.footer.push_str("Page {page} of {pages}");
                                setup_dirty = true;
                            }
                        });
                        word_ribbon_group(ui, "Text & Symbols", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, Some(super::icons::IconKind::TextBox), "Callout", false, "Insert callout block").clicked() { acts.push(Act::Insert("\n> Note: ".into())); }
                                    if word_small_btn(ui, None, "Drop Cap", false, "Enlarge first letter of active paragraph").clicked() { acts.push(Act::DropCap); }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Pen), "Signature", false, "Insert signature block").clicked() {
                                        acts.push(Act::Insert(format!("\n\n____________________________\nSignature · {}\n", chrono::Local::now().format("%Y-%m-%d"))));
                                    }
                                });
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Date & Time", false, "Insert current date & time").clicked() {
                                        acts.push(Act::Insert(chrono::Local::now().format("%B %-d, %Y · %H:%M").to_string()));
                                    }
                                    if word_small_btn(ui, None, "π Equation", false, "Insert live rendered LaTeX equation").clicked() { acts.push(Act::InsertEquation); }
                                    menu_pill(ui, &format!("rb_sym_{doc_id}"), super::icons::IconKind::Sparkles, "Symbol", |ui| {
                                        ui.set_min_width(220.0);
                                        ui.horizontal_wrapped(|ui| {
                                            for &(sym, tip) in QUICK_SYMBOLS {
                                                if super::widgets::tool_chip(ui, sym, false).on_hover_text(tip).clicked() {
                                                    acts.push(Act::Insert(sym.to_owned()));
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                    });
                                });
                            });
                        });
                    }
                    3 => {
                        word_ribbon_group(ui, "Themes", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    for th in crate::engine::wordcraft::DocTheme::ALL.iter().take(4) {
                                        if word_small_btn(ui, None, th.label(), wd.theme == *th, "Apply document color theme to headings & accents").clicked() {
                                            wd.theme = *th;
                                            setup_dirty = true;
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    for th in crate::engine::wordcraft::DocTheme::ALL.iter().skip(4) {
                                        if word_small_btn(ui, None, th.label(), wd.theme == *th, "Apply document color theme to headings & accents").clicked() {
                                            wd.theme = *th;
                                            setup_dirty = true;
                                        }
                                    }
                                });
                            });
                        });
                        word_ribbon_group(ui, "Style Sets", |ui| {
                            for set in DocStyleSet::ALL {
                                if word_small_btn(ui, None, set.label(), wd.style_set == set, "Apply document style set").clicked() {
                                    wd.style_set = set;
                                    let (sz, ls, after, mgs) = set.defaults();
                                    acts.push(Act::Spacing(ls));
                                    acts.push(Act::Size(sz));
                                    setup.para_after_pt = after;
                                    setup.margins_mm = mgs;
                                    setup_dirty = true;
                                }
                            }
                        });
                        word_ribbon_group(ui, "Spacing", |ui| {
                            for (lbl, ls) in [("Compact", 1.0f32), ("Normal", 1.15), ("Open", 1.5), ("Double", 2.0)] {
                                if word_small_btn(ui, None, lbl, (meta.line_spacing - ls).abs() < 0.04, "Paragraph line spacing").clicked() {
                                    acts.push(Act::Spacing(ls));
                                }
                            }
                        });
                        word_ribbon_group(ui, "Page Background", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    for (lbl, val) in [("None", ""), ("DRAFT", "DRAFT"), ("CONFIDENTIAL", "CONFIDENTIAL"), ("SAMPLE", "SAMPLE")] {
                                        if word_small_btn(ui, None, lbl, setup.watermark == val, "Toggle page watermark").clicked() {
                                            setup.watermark = val.to_owned();
                                            setup_dirty = true;
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    for (idx, name) in [(0u8, "White"), (1u8, "Warm Cream"), (2u8, "Dark Slate")] {
                                        if word_small_btn(ui, None, name, meta.paper == idx, name).clicked() { acts.push(Act::Paper(idx)); }
                                    }
                                    for (idx, name) in [(0u8, "No Border"), (1u8, "Hairline"), (2u8, "Box"), (3u8, "Double")] {
                                        if word_small_btn(ui, None, name, setup.page_border == idx, "Page border style").clicked() {
                                            setup.page_border = idx;
                                            setup_dirty = true;
                                        }
                                    }
                                });
                            });
                        });
                    }
                    4 => {
                        word_ribbon_group(ui, "Margins", |ui| {
                            for (lbl, m) in [("Normal", [25.4; 4]), ("Narrow", [12.7; 4]), ("Moderate", [25.4, 19.1, 25.4, 19.1]), ("Wide", [25.4, 50.8, 25.4, 50.8])] {
                                let on = (setup.margins_mm[1] - m[1]).abs() < 0.5 && (setup.margins_mm[0] - m[0]).abs() < 0.5;
                                if word_small_btn(ui, None, lbl, on, "Apply margin preset").clicked() {
                                    setup.margins_mm = m;
                                    setup_dirty = true;
                                }
                            }
                        });
                        word_ribbon_group(ui, "Page Setup", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, Some(super::icons::IconKind::Page), if setup.landscape { "Landscape" } else { "Portrait" }, setup.landscape, "Toggle page orientation").clicked() {
                                        setup.landscape = !setup.landscape;
                                        setup_dirty = true;
                                    }
                                    for (idx, name) in crate::engine::pagesetup::SIZE_NAMES.iter().enumerate() {
                                        if word_small_btn(ui, None, *name, setup.size == idx as u8, "Paper size").clicked() {
                                            setup.size = idx as u8;
                                            setup_dirty = true;
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    for cols in 1u8..=3 {
                                        if word_small_btn(ui, None, &format!("{cols} Col"), setup.columns() == cols, "Text columns").clicked() {
                                            setup.columns = cols;
                                            setup_dirty = true;
                                        }
                                    }
                                    menu_pill(ui, &format!("rb_brk_{doc_id}"), super::icons::IconKind::AddPage, "Breaks", |ui| {
                                        if super::widgets::tool_chip(ui, "Page Break", false).clicked() {
                                            s.wc.push_block_undo(&wd.blocks);
                                            let id = wd.alloc_id();
                                            s.wc.active_block_idx = wd.insert_block_after(s.wc.active_block_idx, crate::engine::wordcraft::DocBlock::PageBreak { id });
                                            setup_dirty = true;
                                            ui.close_menu();
                                        }
                                        if super::widgets::tool_chip(ui, "Section (Next Page)", false).clicked() {
                                            s.wc.push_block_undo(&wd.blocks);
                                            let id = wd.alloc_id();
                                            s.wc.active_block_idx = wd.insert_block_after(s.wc.active_block_idx, crate::engine::wordcraft::DocBlock::SectionBreak { id, next_page: true, landscape: None, columns: None });
                                            setup_dirty = true;
                                            ui.close_menu();
                                        }
                                        if super::widgets::tool_chip(ui, "Section (Landscape)", false).clicked() {
                                            s.wc.push_block_undo(&wd.blocks);
                                            let id = wd.alloc_id();
                                            s.wc.active_block_idx = wd.insert_block_after(s.wc.active_block_idx, crate::engine::wordcraft::DocBlock::SectionBreak { id, next_page: true, landscape: Some(true), columns: None });
                                            setup_dirty = true;
                                            ui.close_menu();
                                        }
                                        if super::widgets::tool_chip(ui, "Section (Continuous · 2 Col)", false).clicked() {
                                            s.wc.push_block_undo(&wd.blocks);
                                            let id = wd.alloc_id();
                                            s.wc.active_block_idx = wd.insert_block_after(s.wc.active_block_idx, crate::engine::wordcraft::DocBlock::SectionBreak { id, next_page: false, landscape: None, columns: Some(2) });
                                            setup_dirty = true;
                                            ui.close_menu();
                                        }
                                    });
                                });
                            });
                        });
                        word_ribbon_group(ui, "Paragraph & Flow", |ui| {
                            if word_small_btn(ui, None, "Line #", setup.line_numbers, "Show continuous line numbers").clicked() {
                                setup.line_numbers = !setup.line_numbers;
                                setup_dirty = true;
                            }
                            if word_small_btn(ui, None, "Hyphenation", setup.hyphenation, "Enable automatic hyphenation hints").clicked() {
                                setup.hyphenation = !setup.hyphenation;
                                setup_dirty = true;
                            }
                            if word_small_btn(ui, None, "Widow/Orphan", setup.widow_orphan, "Prevent stranded lines across page breaks").clicked() {
                                setup.widow_orphan = !setup.widow_orphan;
                                setup_dirty = true;
                            }
                            if word_small_btn(ui, None, "Paragraph…", s.wc.drawer == WordDrawer::Paragraph, "Per-paragraph alignment, spacing & indents").clicked() {
                                s.wc.drawer = if s.wc.drawer == WordDrawer::Paragraph { WordDrawer::None } else { WordDrawer::Paragraph };
                            }
                            if word_small_btn(ui, None, "Page Setup…", false, "Full page setup dialog").clicked() {
                                acts.push(Act::Insert("\u{1}pagesetup".into()));
                            }
                        });
                    }
                    5 => {
                        word_ribbon_group(ui, "Table of Contents", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::List, "Contents", false, "Insert Table of Contents from headings").clicked() {
                                acts.push(Act::Insert("\u{1}toc".into()));
                            }
                        });
                        word_ribbon_group(ui, "Footnotes", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Bookmark, "Footnote", false, "Insert numbered footnote").clicked() {
                                acts.push(Act::Insert("\u{1}footnote".into()));
                            }
                            if word_small_btn(ui, None, "Endnote", false, "Insert endnote reference").clicked() {
                                acts.push(Act::Insert(" [endnote] ".into()));
                            }
                        });
                        word_ribbon_group(ui, "Citations", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    let prev_cs = wd.citation_style;
                                    egui::ComboBox::from_id_salt(("rb_cite_style", doc_id))
                                        .width(92.0)
                                        .selected_text(wd.citation_style.label())
                                        .show_ui(ui, |ui| {
                                            for st in CitationStyle::ALL {
                                                ui.selectable_value(&mut wd.citation_style, st, st.label());
                                            }
                                        });
                                    if wd.citation_style != prev_cs { setup_dirty = true; }
                                    if word_small_btn(ui, None, "Manage Sources", s.wc.drawer == WordDrawer::Sources, "Manage bibliography sources").clicked() {
                                        s.wc.drawer = if s.wc.drawer == WordDrawer::Sources { WordDrawer::None } else { WordDrawer::Sources };
                                    }
                                });
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Insert Citation", false, "Insert inline citation for first source").clicked() {
                                        if let Some(src) = wd.sources.first() {
                                            acts.push(Act::Insert(format!(" {}", src.format_inline(wd.citation_style, 1))));
                                        } else {
                                            s.wc.drawer = WordDrawer::Sources;
                                        }
                                    }
                                    if word_small_btn(ui, None, "Bibliography", false, "Insert formatted Bibliography").clicked() {
                                        let bib = format_bibliography(&wd.sources, wd.citation_style);
                                        if bib.is_empty() { s.wc.drawer = WordDrawer::Sources; } else { acts.push(Act::Insert(bib)); }
                                    }
                                });
                            });
                        });
                        word_ribbon_group(ui, "Captions & Index", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Caption", false, "Insert figure/table caption").clicked() { acts.push(Act::Insert("\nFigure 1: Caption description\n".into())); }
                                    if word_small_btn(ui, None, "Table of Figures", false, "Insert Table of Figures").clicked() { acts.push(Act::Insert("\u{1}tof".into())); }
                                    if word_small_btn(ui, None, "Mark Entry", false, "Mark index term").clicked() { acts.push(Act::Insert(" [index:Term]".into())); }
                                });
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Insert Index", false, "Generate alphabetical index").clicked() { acts.push(Act::Insert("\u{1}index".into())); }
                                    if word_small_btn(ui, None, "Cross-ref", s.wc.drawer == WordDrawer::CrossRef, "Insert live cross-reference to Heading/Bookmark/Table/Figure").clicked() {
                                        s.wc.drawer = if s.wc.drawer == WordDrawer::CrossRef { WordDrawer::None } else { WordDrawer::CrossRef };
                                    }
                                    if word_small_btn(ui, None, "Mark Citation", false, "Mark citation for Table of Authorities").clicked() { acts.push(Act::Insert(" [toa:Authority]".into())); }
                                    if word_small_btn(ui, None, "Authorities", false, "Insert Table of Authorities").clicked() { acts.push(Act::Insert("\u{1}toa".into())); }
                                });
                            });
                        });
                    }
                    6 => {
                        word_ribbon_group(ui, "Create", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Page, "Envelopes", s.wc.drawer == WordDrawer::Envelopes, "Format mailing envelope or 3×2 label sheet").clicked() {
                                s.wc.drawer = if s.wc.drawer == WordDrawer::Envelopes { WordDrawer::None } else { WordDrawer::Envelopes };
                            }
                            if word_big_btn(ui, super::icons::IconKind::TextBox, "Letter", false, "Insert mail-merge letter template").clicked() {
                                acts.push(Act::Insert("Dear «FirstName» «LastName»,\n\nThank you for connecting with «Company».\n\nBest regards,\n".into()));
                            }
                        });
                        word_ribbon_group(ui, "Mail Merge", |ui| {
                            if word_small_btn(ui, Some(super::icons::IconKind::DatabaseGrid), "Recipients (CSV)", s.wc.drawer == WordDrawer::MailMerge, "Edit CSV recipient list & merge fields").clicked() {
                                s.wc.drawer = if s.wc.drawer == WordDrawer::MailMerge { WordDrawer::None } else { WordDrawer::MailMerge };
                            }
                            if word_small_btn(ui, None, "Greeting Line", false, "Insert greeting merge fields").clicked() {
                                acts.push(Act::Insert("Dear «FirstName» «LastName»,\n".into()));
                            }
                            for hdr in s.wc.mail_table.headers.iter().take(4) {
                                if word_small_btn(ui, None, &format!("«{hdr}»"), false, "Insert merge field").clicked() {
                                    acts.push(Act::Insert(format!("«{hdr}»")));
                                }
                            }
                            if word_small_btn(ui, None, if s.wc.mail_preview { "Preview: On" } else { "Preview Results" }, s.wc.mail_preview, "Preview merged record in Mail Merge drawer").clicked() {
                                s.wc.mail_preview = !s.wc.mail_preview;
                                if s.wc.mail_preview { s.wc.drawer = WordDrawer::MailMerge; }
                            }
                        });
                    }
                    7 => {
                        word_ribbon_group(ui, "Proofing", |ui| {
                            let mut ac = crate::engine::autocorrect::global_options();
                            if word_big_btn(ui, super::icons::IconKind::Sparkles, if ac.enabled { "Autocorrect" } else { "Spellcheck" }, ac.enabled, "Toggle local sentence-cached Autocorrect").clicked() {
                                ac.enabled = !ac.enabled;
                                crate::engine::autocorrect::set_global_options(ac);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Smart Quotes", s.wc.smart_autoformat, "AutoFormat curly quotes, em-dashes & symbols").clicked() {
                                        s.wc.smart_autoformat = !s.wc.smart_autoformat;
                                        if s.wc.smart_autoformat { acts.push(Act::ApplyAutoFormat); }
                                    }
                                    if word_small_btn(ui, None, "Thesaurus", s.wc.drawer == WordDrawer::Thesaurus, "Look up synonyms").clicked() {
                                        s.wc.drawer = if s.wc.drawer == WordDrawer::Thesaurus { WordDrawer::None } else { WordDrawer::Thesaurus };
                                    }
                                });
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Accessibility", s.wc.drawer == WordDrawer::Accessibility, "Run WCAG & structure accessibility check").clicked() {
                                        s.wc.drawer = if s.wc.drawer == WordDrawer::Accessibility { WordDrawer::None } else { WordDrawer::Accessibility };
                                    }
                                    if word_small_btn(ui, Some(super::icons::IconKind::Translate), "Translate", false, "Open local translator").clicked() { acts.push(Act::TranslateDoc); }
                                });
                            });
                        });
                        word_ribbon_group(ui, "Tracking", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Pen, "Track Changes", wd.track_changes, "Track document revisions").clicked() {
                                wd.track_changes = !wd.track_changes;
                                if wd.track_changes { s.wc.drawer = WordDrawer::Reviewing; }
                                setup_dirty = true;
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                let prev_mm = wd.markup_mode;
                                egui::ComboBox::from_id_salt(("rb_markup_mode", doc_id))
                                    .width(96.0)
                                    .selected_text(wd.markup_mode.label())
                                    .show_ui(ui, |ui| {
                                        for m in MarkupMode::ALL {
                                            ui.selectable_value(&mut wd.markup_mode, m, m.label());
                                        }
                                    });
                                if wd.markup_mode != prev_mm { setup_dirty = true; }
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Reviewing Pane", s.wc.drawer == WordDrawer::Reviewing, "Review, Accept or Reject tracked changes").clicked() {
                                        s.wc.drawer = if s.wc.drawer == WordDrawer::Reviewing { WordDrawer::None } else { WordDrawer::Reviewing };
                                    }
                                    if word_small_btn(ui, None, "Compare", s.wc.drawer == WordDrawer::Compare, "Compare against a revised text").clicked() {
                                        s.wc.drawer = if s.wc.drawer == WordDrawer::Compare { WordDrawer::None } else { WordDrawer::Compare };
                                    }
                                });
                            });
                        });
                        word_ribbon_group(ui, "Study", |ui| {
                            if word_big_btn(ui, super::icons::IconKind::Lightbulb, "Summarize", false, "Local document summary").clicked() { acts.push(Act::Summarize(4)); }
                            if word_big_btn(ui, super::icons::IconKind::Flashcards, "Flashcards", false, "Generate study flashcards from Term: Definition lines").clicked() { acts.push(Act::Cards); }
                        });
                    }
                    _ => {
                        word_ribbon_group(ui, "Views", |ui| {
                            for vm in DocViewMode::ALL {
                                if word_small_btn(ui, Some(super::icons::IconKind::ReadOnly), vm.label(), s.wc.view_mode == vm, "Switch document layout mode").clicked() {
                                    s.wc.view_mode = vm;
                                    let rm_id = egui::Id::new(("text_editor_read_mode", doc_id));
                                    ui.ctx().data_mut(|d| d.insert_temp(rm_id, vm == DocViewMode::ReadMode));
                                }
                            }
                            if word_big_btn(ui, super::icons::IconKind::Present, "Focus", s.wc.focus_mode, "Distraction-free full focus mode").clicked() {
                                s.wc.focus_mode = !s.wc.focus_mode;
                            }
                            if word_small_btn(ui, None, "Switch Page", meta.paper == 2, "Toggle Dark Slate / White page surface").clicked() {
                                acts.push(Act::Paper(if meta.paper == 2 { 0 } else { 2 }));
                            }
                        });
                        word_ribbon_group(ui, "Show", |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Ruler", s.wc.show_ruler, "Show horizontal cm & margin ruler").clicked() { s.wc.show_ruler = !s.wc.show_ruler; }
                                    if word_small_btn(ui, None, "Gridlines", s.wc.show_gridlines, "Show subtle page alignment gridlines").clicked() { s.wc.show_gridlines = !s.wc.show_gridlines; }
                                    if word_small_btn(ui, None, "Navigation Pane", s.wc.show_nav_pane, "Show left Headings & Bookmarks sidebar").clicked() { s.wc.show_nav_pane = !s.wc.show_nav_pane; }
                                });
                                ui.horizontal(|ui| {
                                    if word_small_btn(ui, None, "Side to Side", s.wc.side_by_side, "Two-page book spread layout").clicked() { s.wc.side_by_side = !s.wc.side_by_side; }
                                    if word_small_btn(ui, None, "Split", s.wc.split_pane, "Split viewport to reference top of document while editing").clicked() { s.wc.split_pane = !s.wc.split_pane; }
                                });
                            });
                        });
                        word_ribbon_group(ui, "Zoom", |ui| {
                            ui.add(super::widgets::LiquidSlider::new(&mut s.zoom, 0.6..=2.0).step_by(0.05).show_value(false).width(96.0));
                            if word_small_btn(ui, None, &format!("{}%", (s.zoom * 100.0).round() as u32), false, "Reset zoom to 100%").clicked() {
                                s.zoom = 1.0;
                            }
                            if word_small_btn(ui, None, "Page Width", false, "Fit page to viewport width").clicked() {
                                s.zoom = 1.25;
                            }
                        });
                    }
                }
            });
            });
            }
        });

    let ctx = ui.ctx().clone();
    let pid = egui::Id::new(("notesys_text_panel", doc_id));
    let t = motion::tween(&ctx, pid.with("open"), s.panel_open as u8 as f32, if s.panel_open { 0.18 } else { 0.10 }, motion::EASE_OUT);
    let rise = motion::tween_move(&ctx, pid.with("rise"), s.panel_open as u8 as f32, if s.panel_open { 0.18 } else { 0.10 }, motion::EASE_OUT);
    if t > 0.01 && let Some(btn) = text_btn {
        let screen = ctx.screen_rect();
        let panel_w = 720.0_f32.min((screen.width() - 32.0).max(280.0));
        let panel_max_h = (screen.height() - btn.rect.bottom() - 28.0).clamp(180.0, 520.0);
        let raw_x = btn.rect.left();
        let clamped_x = raw_x.clamp(screen.left() + 12.0, (screen.right() - panel_w - 12.0).max(screen.left() + 12.0));
        let pos = egui::pos2(clamped_x, btn.rect.bottom() + 8.0 - 10.0 * (1.0 - rise));
        let area = egui::Area::new(pid)
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .interactable(s.panel_open)
            .show(&ctx, |ui| {
                ui.set_opacity(t);
                Frame::new()
                    .fill(card_fill())
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(16, 12))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .shadow(Shadow { offset: [0, 14], blur: 40, spread: 2, color: Color32::from_black_alpha(48) })
                    .show(ui, |ui| {
                        ui.set_width(panel_w - 32.0);
                        ScrollArea::vertical().max_height(panel_max_h).show(ui, |ui| {
                            text_panel(ui, s, fb, meta, cur, acts);
                        });
                    });
            });
        let clicked_out = s.panel_open
            && ui.input(|i| i.pointer.any_pressed())
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| !area.response.rect.contains(p) && !btn.rect.contains(p));
        if clicked_out || (s.panel_open && ui.input(|i| i.key_pressed(Key::Escape))) {
            s.panel_open = false;
        }
    }
    setup_dirty
}

fn text_panel(ui: &mut Ui, s: &mut EditorSession, fb: &FontBook, meta: &FlowMeta, cur: CharStyle, acts: &mut Vec<Act>) {
    let _ = &s;
    super::widgets::bouncy_label(ui, "text_panel_title", "Text", 19.0, text_primary(), super::theme::display_family());
    ui.columns(2, |cols| {
        {
            let ui = &mut cols[0];
        section(ui, "Font");
        ui.horizontal_wrapped(|ui| {
            let eff_font = if cur.font == 0 { meta.default_font } else { cur.font };
            egui::ComboBox::from_id_salt("rt_font").width(150.0).selected_text(FontBook::name_of(eff_font)).show_ui(ui, |ui| {
                for (id, name, _) in CATALOG {
                    if fb.available(*id) || *id == 1 {
                        // Each family is drawn in its own typeface, so the list is its own preview.
                        let label = RichText::new(*name).size(16.0).family(fb.family(*id, 0));
                        if ui.selectable_label(eff_font == *id, label).clicked() {
                            acts.push(Act::Font(*id));
                        }
                    }
                }
            });
            let eff_size = if cur.size_pt == 0 { meta.default_size_pt } else { cur.size_pt };
            egui::ComboBox::from_id_salt("rt_size").width(56.0).selected_text(format!("{eff_size}")).show_ui(ui, |ui| {
                for sz in SIZES {
                    if ui.selectable_label(eff_size == sz, format!("{sz}")).clicked() { acts.push(Act::Size(sz)); }
                }
            });
            if rbtn(ui, "A+", false, "Grow font").clicked() { acts.push(Act::SizeDelta(1)); }
            if rbtn(ui, "A-", false, "Shrink font").clicked() { acts.push(Act::SizeDelta(-1)); }
        });
        {
            // Live specimen in the selected family, weight, slant and size (capped for the panel).
            let eff_font = if cur.font == 0 { meta.default_font } else { cur.font };
            let eff_size = if cur.size_pt == 0 { meta.default_size_pt } else { cur.size_pt };
            let mut flags = 0u8;
            if cur.has(BOLD) { flags |= BOLD; }
            if cur.has(ITALIC) { flags |= ITALIC; }
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
            ui.painter().rect_filled(rect, 12, fill_soft());
            ui.painter().text(
                egui::Pos2::new(rect.left() + 12.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                "The quick brown fox 0123",
                egui::FontId::new((eff_size as f32).clamp(10.0, 24.0), fb.family(eff_font, flags)),
                text_primary(),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if glyph_btn(ui, 0, cur.has(BOLD), "Bold").clicked() { acts.push(Act::Toggle(BOLD)); }
            if glyph_btn(ui, 1, cur.has(ITALIC), "Italic").clicked() { acts.push(Act::Toggle(ITALIC)); }
            if glyph_btn(ui, 2, cur.has(UNDERLINE), "Underline").clicked() { acts.push(Act::Toggle(UNDERLINE)); }
            if glyph_btn(ui, 3, cur.has(STRIKE), "Strikethrough").clicked() { acts.push(Act::Toggle(STRIKE)); }
            if glyph_btn(ui, 4, cur.has(SUB), "Subscript").clicked() { acts.push(Act::Toggle(SUB)); }
            if glyph_btn(ui, 5, cur.has(SUPER), "Superscript").clicked() { acts.push(Act::Toggle(SUPER)); }
            if ribbon_icon(ui, super::icons::IconKind::Eraser, false, "Clear all formatting").clicked() { acts.push(Act::ClearFormat); }
        });

        section(ui, "TEXT COLOUR");
        let mut pick = None;
        swatches(ui, cur.color, "Auto", &mut pick);
        if let Some(c) = pick { acts.push(Act::Color(c)); }
        section(ui, "HIGHLIGHT");
        let mut pick = None;
        swatches(ui, cur.bg, "None", &mut pick);
        if let Some(c) = pick { acts.push(Act::Highlight(c)); }

        section(ui, "CHANGE CASE");
        ui.horizontal_wrapped(|ui| {
            for (name, m) in [("ABC", 0u8), ("abc", 1), ("Abc Def", 2), ("Abc def", 3), ("aBC", 4)] {
                if rbtn(ui, name, false, "Change case of the selection").clicked() { acts.push(Act::ChangeCase(m)); }
            }
        });


        }
        {
            let ui = &mut cols[1];
        section(ui, "SPACING");
        ui.horizontal(|ui| {
            ui.label(RichText::new("Letters").color(text_secondary()));
            let mut v = cur.spacing as f32 / 10.0;
            if ui.add(super::widgets::LiquidSlider::new(&mut v, -2.0..=10.0).suffix(" pt").fixed_decimals(1)).changed() {
                acts.push(Act::LetterSpacing((v * 10.0).round() as i8));
            }
        });
        ui.horizontal(|ui| {
            for (name, v) in [("Tight", -5i8), ("Normal", 0), ("Wide", 15), ("Extra", 30)] {
                if rbtn(ui, name, cur.spacing == v, "Letter spacing preset").clicked() { acts.push(Act::LetterSpacing(v)); }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Lines  ").color(text_secondary()));
            let mut ls = meta.line_spacing;
            if ui.add(super::widgets::LiquidSlider::new(&mut ls, 0.8..=3.0).fixed_decimals(2)).changed() { acts.push(Act::Spacing(ls)); }
        });
        ui.horizontal(|ui| {
            for sp in [1.0f32, 1.15, 1.5, 2.0] {
                if rbtn(ui, format!("{sp}"), (meta.line_spacing - sp).abs() < 0.01, "Line spacing").clicked() { acts.push(Act::Spacing(sp)); }
            }
        });

        section(ui, "PARAGRAPH");
        ui.horizontal(|ui| {
            for (i, (icon, tip)) in [(super::icons::IconKind::AlignLeft, "Align left (Ctrl+L)"), (super::icons::IconKind::AlignCenter, "Center (Ctrl+E)"), (super::icons::IconKind::AlignRight, "Right (Ctrl+R)"), (super::icons::IconKind::AlignJustify, "Justify")].into_iter().enumerate() {
                if ribbon_icon(ui, icon, meta.align == i as u8, tip).clicked() { acts.push(Act::Align(i as u8)); }
            }
        });
        ui.horizontal(|ui| {
            if ribbon_icon(ui, super::icons::IconKind::List, false, "Bulleted list").clicked() { acts.push(Act::Bullet); }
            if ribbon_icon(ui, super::icons::IconKind::NumberList, false, "Numbered list").clicked() { acts.push(Act::Number); }
            if ribbon_icon(ui, super::icons::IconKind::CheckList, false, "Checklist").clicked() { acts.push(Act::Check); }
            if ribbon_icon(ui, super::icons::IconKind::IndentOut, false, "Decrease indent (Shift+Tab)").clicked() { acts.push(Act::Outdent); }
            if ribbon_icon(ui, super::icons::IconKind::IndentIn, false, "Increase indent (Tab)").clicked() { acts.push(Act::Indent); }
        });

        section(ui, "STYLES");
        ui.horizontal_wrapped(|ui| {
            // Each style is drawn as it will look: its weight, slant, colour and shading.
            for st in ParaStyle::ALL {
                let sig = st.signature();
                let size = if sig.size_pt == 0 { 12.5 } else { (9.5 + sig.size_pt as f32 * 0.28).clamp(11.0, 18.0) };
                let mut t = RichText::new(st.label()).size(size);
                if sig.color != 0 { t = t.color(rgb_c32(u32_rgb(sig.color))); }
                if sig.has(BOLD) { t = t.strong(); }
                if sig.has(ITALIC) { t = t.italics(); }
                if sig.font == 1 { t = t.monospace(); }
                let mut b = egui::Button::new(t).corner_radius(CornerRadius::same(8));
                if sig.bg != 0 { b = b.fill(rgb_c32(u32_rgb(sig.bg))); }
                if ui.add(b).clicked() { acts.push(Act::Preset(st)); }
            }
        });

        section(ui, "Page");
        ui.horizontal(|ui| {
            for (i, n) in ["White", "Cream", "Dark"].iter().enumerate() {
                if rbtn(ui, *n, meta.paper == i as u8, "Page colour").clicked() { acts.push(Act::Paper(i as u8)); }
            }
        });

        }
    });
}

fn find_bar(ui: &mut Ui, s: &mut EditorSession, text: &str, acts: &mut Vec<Act>) {
    ui.add_space(6.0);
    Frame::new()
        .fill(fill_soft())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let (matches, find_err): (Arc<[(usize, usize)]>, Option<String>) = match s.find_cached(text) {
                Ok(m) => (m, None),
                Err(e) => (Arc::from([]), Some(e.to_owned())),
            };
            ui.horizontal(|ui| {
                ui.label("Find");
                let r = ui.add(egui::TextEdit::singleline(&mut s.find).desired_width(180.0));
                if r.changed() { s.match_idx = 0; }
                ui.label(RichText::new(if let Some(e) = &find_err { e.clone() } else if s.find.is_empty() { String::new() } else if matches.is_empty() { "No results".into() } else { format!("{} of {}", s.match_idx.min(matches.len() - 1) + 1, matches.len()) }).color(text_secondary()));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (super::widgets::tool_chip(ui, "Next", false).clicked() || enter) && !matches.is_empty() {
                    s.match_idx = (s.match_idx + 1) % matches.len();
                    s.jump = Some(matches[s.match_idx]);
                }
                if super::widgets::tool_chip(ui, "Prev", false).clicked() && !matches.is_empty() {
                    s.match_idx = (s.match_idx + matches.len() - 1) % matches.len();
                    s.jump = Some(matches[s.match_idx]);
                }
                if super::widgets::tool_chip(ui, "Aa", s.match_case).on_hover_text("Match case").clicked() { s.match_case = !s.match_case; }
                if super::widgets::tool_chip(ui, "ab", s.whole_word).on_hover_text("Whole words").clicked() { s.whole_word = !s.whole_word; }
                if super::widgets::tool_chip(ui, ".*", s.use_regex).on_hover_text("Regular expression").clicked() { s.use_regex = !s.use_regex; }
                if s.replace_open {
                    ui.separator();
                    ui.label("Replace");
                    ui.add(egui::TextEdit::singleline(&mut s.replace).desired_width(150.0));
                    if super::widgets::tool_chip(ui, "Replace", false).clicked() && !matches.is_empty() { acts.push(Act::Insert("\u{1}replace_one".into())); }
                    if super::widgets::tool_chip(ui, "Replace All", true).clicked() { acts.push(Act::Insert("\u{1}replace_all".into())); }
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Close, false, "Close", 32.0).clicked() { s.find_open = false; s.replace_open = false; }
                });
            });
        });
}

// ------------------------------------------------------------------------------------------
// The page + edit logic
// ------------------------------------------------------------------------------------------

fn page(ui: &mut Ui, app: &mut NoteSysApp, tab_idx: usize, s: &mut EditorSession, edit_id: egui::Id, acts: &mut Vec<Act>, _inline_hint: Option<(usize, &str)>) {
    let _ = edit_id;
    let status_h = 56.0;
    let avail_h = (ui.available_height() - status_h).max(160.0);

    // Ensure unified Block-Flow model is hydrated with exact per-character runs before running any action
    {
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
        if s.wc.active_block_idx >= doc.notebook.word_data.blocks.len() {
            s.wc.active_block_idx = doc.notebook.word_data.blocks.len().saturating_sub(1);
        }
    }

    // ---- apply ALL ribbon / shortcut actions directly on the unified Block-Flow Rich Model
    let mut touched = false;
    {
        use crate::engine::wordcraft::DocBlock;
        let doc = &mut app.open_docs[tab_idx];
        let fb = &mut app.font_book;
        let ctx = ui.ctx().clone();
        let acts_taken: Vec<Act> = std::mem::take(acts);

        for a in acts_taken {
            match &a {
                Act::Undo => {
                    if let Some((prev_blocks, prev_idx)) = s.wc.block_undo.pop_back() {
                        s.wc.block_redo.push((doc.notebook.word_data.blocks.clone(), s.wc.active_block_idx));
                        doc.notebook.word_data.blocks = prev_blocks;
                        s.wc.active_block_idx = prev_idx.min(doc.notebook.word_data.blocks.len().saturating_sub(1));
                        touched = true;
                    }
                    continue;
                }
                Act::Redo => {
                    if let Some((next_blocks, next_idx)) = s.wc.block_redo.pop() {
                        s.wc.block_undo.push_back((doc.notebook.word_data.blocks.clone(), s.wc.active_block_idx));
                        doc.notebook.word_data.blocks = next_blocks;
                        s.wc.active_block_idx = next_idx.min(doc.notebook.word_data.blocks.len().saturating_sub(1));
                        touched = true;
                    }
                    continue;
                }
                Act::Find => { s.find_open = true; s.replace_open = false; continue; }
                Act::Replace => { s.find_open = true; s.replace_open = true; continue; }
                Act::DeleteCrossSel => {
                    if let Some(cs) = s.wc.cross_sel.take() {
                        s.wc.push_block_undo(&doc.notebook.word_data.blocks);
                        let (nb, nc) = cs.delete_and_merge(&mut doc.notebook.word_data.blocks);
                        s.wc.focus_block_req = Some((nb, nc));
                        touched = true;
                    }
                    continue;
                }
                Act::SelectAll => {
                    if let Some(DocBlock::Paragraph { text, .. }) = doc.notebook.word_data.blocks.get(s.wc.active_block_idx) {
                        s.wc.active_sel = (0, char_len(text));
                    }
                    continue;
                }
                Act::Align(v) => {
                    doc.notebook.flow_meta.align = *v;
                    if let Some(DocBlock::Paragraph { props, .. }) = doc.notebook.word_data.blocks.get_mut(s.wc.active_block_idx) {
                        props.align = Some(*v);
                    }
                    touched = true;
                    continue;
                }
                Act::Spacing(v) => { doc.notebook.flow_meta.line_spacing = *v; touched = true; continue; }
                Act::Paper(v) => { doc.notebook.flow_meta.paper = *v; touched = true; continue; }
                Act::Summarize(_) | Act::Cards | Act::Dictate | Act::Save | Act::TranslateDoc
                | Act::InsertGridTable(_, _) | Act::InsertImage | Act::InsertEquation
                | Act::InsertChart | Act::InsertSmartArt | Act::InsertWordArt | Act::InsertFormControl(_) | Act::PrintDoc | Act::Export(_) => {
                    acts.push(a.clone());
                    continue;
                }
                _ => {}
            }

            let before_blocks = doc.notebook.word_data.blocks.clone();
            let mut changed = true;

            if let Some(cs) = s.wc.cross_sel.filter(|c| c.spans_multiple_blocks()) {
                match &a {
                    Act::Toggle(flag) => {
                        let f = *flag;
                        cs.format_range(&mut doc.notebook.word_data.blocks, |c| c.flags ^= f);
                        s.wc.push_block_undo(&before_blocks);
                        touched = true;
                        continue;
                    }
                    Act::Color(col) => {
                        let c_val = *col;
                        cs.format_range(&mut doc.notebook.word_data.blocks, |c| c.color = c_val);
                        s.wc.push_block_undo(&before_blocks);
                        touched = true;
                        continue;
                    }
                    Act::Highlight(bg) => {
                        let bg_val = *bg;
                        cs.format_range(&mut doc.notebook.word_data.blocks, |c| c.bg = bg_val);
                        s.wc.push_block_undo(&before_blocks);
                        touched = true;
                        continue;
                    }
                    Act::ClearFormat => {
                        cs.format_range(&mut doc.notebook.word_data.blocks, |c| *c = CharStyle::default());
                        s.wc.push_block_undo(&before_blocks);
                        touched = true;
                        continue;
                    }
                    _ => {}
                }
            }

            // Handle document-wide Insert actions first
            if let Act::Insert(t) = &a {
                if t == "\u{1}pagesetup" {
                    app.page_setup_open = true;
                    continue;
                } else if t == "\u{1}replace_all" {
                    let opts = FindOpts { match_case: s.match_case, whole_word: s.whole_word, regex: s.use_regex };
                    let mut total_rep = 0usize;
                    for blk in &mut doc.notebook.word_data.blocks {
                        if let DocBlock::Paragraph { text, runs, .. } = blk {
                            let mut pa = decode_runs(runs, char_len(text));
                            if let Ok(n) = replace_matches(text, &mut pa, &s.find, &s.replace, opts) {
                                total_rep += n;
                                *runs = encode_runs(&pa);
                            }
                        }
                    }
                    app.toast = Some((format!("Replaced {total_rep} occurrences"), Instant::now()));
                    if total_rep > 0 {
                        s.wc.push_block_undo(&before_blocks);
                        touched = true;
                    }
                    continue;
                } else if t == "\u{1}toc" {
                    let toc = toc_text(&outline(&doc.notebook.flow_text, &s.attrs));
                    if toc.is_empty() {
                        app.toast = Some(("Add headings (Heading 1-3) first, then insert the Table of Contents".into(), Instant::now()));
                    } else {
                        s.wc.push_block_undo(&before_blocks);
                        let id = doc.notebook.word_data.alloc_id();
                        s.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
                            s.wc.active_block_idx,
                            DocBlock::Paragraph {
                                id,
                                text: format!("Table of Contents\n{toc}"),
                                runs: Vec::new(),
                                props: crate::engine::wordcraft::ParaProps::default(),
                            },
                        );
                        touched = true;
                    }
                    continue;
                } else if t == "\u{1}tof" {
                    s.wc.push_block_undo(&before_blocks);
                    let id = doc.notebook.word_data.alloc_id();
                    let body = crate::engine::wordcraft::table_of_figures_text(&doc.notebook.flow_text);
                    s.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
                        s.wc.active_block_idx,
                        DocBlock::Paragraph { id, text: body.trim().to_owned(), runs: Vec::new(), props: Default::default() },
                    );
                    touched = true;
                    continue;
                } else if t == "\u{1}replace_one" {
                    let opts = FindOpts { match_case: s.match_case, whole_word: s.whole_word, regex: s.use_regex };
                    let mut replaced_it = false;
                    for (bi, blk) in doc.notebook.word_data.blocks.iter_mut().enumerate() {
                        if let DocBlock::Paragraph { text, runs, .. } = blk
                            && let Ok(ms) = find_matches(text, &s.find, opts)
                            && let Some(&(ma, mb)) = ms.first()
                        {
                            let mut pa = decode_runs(runs, char_len(text));
                            let st = pa.get(ma).copied().unwrap_or_default();
                            replace_range(text, &mut pa, ma, mb, &s.replace, st);
                            *runs = encode_runs(&pa);
                            s.wc.focus_block_req = Some((bi, ma + char_len(&s.replace)));
                            replaced_it = true;
                            break;
                        }
                    }
                    if replaced_it {
                        s.wc.push_block_undo(&before_blocks);
                        touched = true;
                    }
                    continue;
                } else if t == "\u{1}toa" {
                    s.wc.push_block_undo(&before_blocks);
                    let id = doc.notebook.word_data.alloc_id();
                    let body = crate::engine::wordcraft::generate_table_of_authorities(&doc.notebook.flow_text);
                    s.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
                        s.wc.active_block_idx,
                        DocBlock::Paragraph { id, text: body.trim().to_owned(), runs: Vec::new(), props: Default::default() },
                    );
                    touched = true;
                    continue;
                } else if t == "\u{1}index" {
                    s.wc.push_block_undo(&before_blocks);
                    let id = doc.notebook.word_data.alloc_id();
                    let body = crate::engine::wordcraft::generate_index_text(&doc.notebook.flow_text);
                    s.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
                        s.wc.active_block_idx,
                        DocBlock::Paragraph { id, text: body.trim().to_owned(), runs: Vec::new(), props: Default::default() },
                    );
                    touched = true;
                    continue;
                } else if t == "\u{1}footnote" {
                    s.wc.push_block_undo(&before_blocks);
                    let n = next_footnote_number(&doc.notebook.flow_text);
                    if let Some(DocBlock::Paragraph { text, runs, .. }) = doc.notebook.word_data.blocks.get_mut(s.wc.active_block_idx) {
                        let mut pa = decode_runs(runs, char_len(text));
                        let end = char_len(text);
                        replace_range(text, &mut pa, end, end, &format!("[^{n}]"), CharStyle::default());
                        *runs = encode_runs(&pa);
                    }
                    let id = doc.notebook.word_data.alloc_id();
                    doc.notebook.word_data.blocks.push(DocBlock::Paragraph {
                        id,
                        text: format!("[^{n}]: Footnote text"),
                        runs: Vec::new(),
                        props: Default::default(),
                    });
                    touched = true;
                    continue;
                } else if t.contains('\x0C') {
                    s.wc.push_block_undo(&before_blocks);
                    let id = doc.notebook.word_data.alloc_id();
                    s.wc.active_block_idx = doc.notebook.word_data.insert_block_after(s.wc.active_block_idx, DocBlock::PageBreak { id });
                    touched = true;
                    continue;
                }
            }

            // Ensure active block is a Paragraph before applying character/paragraph edits
            if !matches!(doc.notebook.word_data.blocks.get(s.wc.active_block_idx), Some(DocBlock::Paragraph { .. })) {
                let id = doc.notebook.word_data.alloc_id();
                s.wc.active_block_idx = doc.notebook.word_data.insert_block_after(
                    s.wc.active_block_idx,
                    DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: Default::default() },
                );
            }

            let prev_para_text: Option<String> = if s.wc.active_block_idx > 0
                && let Some(DocBlock::Paragraph { text: pt, .. }) = doc.notebook.word_data.blocks.get(s.wc.active_block_idx - 1)
            {
                Some(pt.clone())
            } else {
                None
            };

            if let Some(DocBlock::Paragraph { text, runs, props, .. }) = doc.notebook.word_data.blocks.get_mut(s.wc.active_block_idx) {
                let p_len = char_len(text);
                let mut pa = decode_runs(runs, p_len);
                let (raw_a, raw_b) = (s.wc.active_sel.0.min(p_len), s.wc.active_sel.1.min(p_len));
                let collapsed = raw_a == raw_b;
                let (sa, sb) = if collapsed { (0, p_len) } else { (raw_a, raw_b) };
                let cur_caret_style = s.wc.typing_style
                    .or_else(|| pa.get(raw_a.saturating_sub(1).min(p_len.saturating_sub(1))).copied())
                    .unwrap_or_default();

                match a.clone() {
                    Act::Toggle(flag) => {
                        let clash = match flag { SUPER => SUB, SUB => SUPER, _ => 0 };
                        if collapsed {
                            let mut st = cur_caret_style;
                            st.flags ^= flag;
                            if st.has(flag) { st.flags &= !clash; }
                            s.wc.typing_style = Some(st);
                            changed = false;
                        } else {
                            let all = sa < sb && pa[sa..sb].iter().all(|c| c.has(flag));
                            modify_range(&mut pa, sa, sb, |c| if all { c.flags &= !flag } else { c.flags = (c.flags | flag) & !clash });
                        }
                    }
                    Act::LetterSpacing(v) => {
                        if collapsed { let mut st = cur_caret_style; st.spacing = v; s.wc.typing_style = Some(st); changed = false; }
                        else { modify_range(&mut pa, sa, sb, |c| c.spacing = v); }
                    }
                    Act::ChangeCase(m) => change_case(text, sa, sb, m),
                    Act::SortAlpha(asc) => {
                        let sorted = crate::engine::wordcraft::sort_lines_alpha(text, asc);
                        let first_st = pa.first().copied().unwrap_or_default();
                        replace_range(text, &mut pa, 0, p_len, &sorted, first_st);
                    }
                    Act::FormatPainter => {
                        if let Some(painted) = s.wc.format_painter.take() {
                            if collapsed { s.wc.typing_style = Some(painted); changed = false; }
                            else { modify_range(&mut pa, sa, sb, |c| *c = painted); }
                        } else {
                            s.wc.format_painter = Some(cur_caret_style);
                            changed = false;
                        }
                    }
                    Act::ApplyAutoFormat => {
                        if let Some(af) = crate::engine::wordcraft::apply_autoformat_pass(text) {
                            let prev = text.clone();
                            *text = af;
                            sync_attrs(&prev, text, &mut pa, None);
                        } else {
                            changed = false;
                        }
                    }
                    Act::Size(v) => {
                        if collapsed { let mut st = cur_caret_style; st.size_pt = v; s.wc.typing_style = Some(st); changed = false; }
                        else { modify_range(&mut pa, sa, sb, |c| c.size_pt = v); }
                    }
                    Act::SizeDelta(d) => {
                        let def = doc.notebook.flow_meta.default_size_pt;
                        let bump = |c: &mut CharStyle| {
                            let cur = if c.size_pt == 0 { def } else { c.size_pt } as i16;
                            c.size_pt = (cur + d as i16).clamp(6, 96) as u8;
                        };
                        if collapsed { let mut st = cur_caret_style; bump(&mut st); s.wc.typing_style = Some(st); changed = false; }
                        else { modify_range(&mut pa, sa, sb, bump); }
                    }
                    Act::Font(id) => {
                        let mut w = BTreeSet::new();
                        w.insert(id);
                        fb.ensure(&ctx, &w);
                        if collapsed { let mut st = cur_caret_style; st.font = id; s.wc.typing_style = Some(st); changed = false; }
                        else { modify_range(&mut pa, sa, sb, |c| c.font = id); }
                    }
                    Act::Color(c) => {
                        if collapsed { let mut st = cur_caret_style; st.color = c; s.wc.typing_style = Some(st); changed = false; }
                        else { modify_range(&mut pa, sa, sb, |x| x.color = c); }
                    }
                    Act::Highlight(c) => {
                        if collapsed { let mut st = cur_caret_style; st.bg = c; s.wc.typing_style = Some(st); changed = false; }
                        else { modify_range(&mut pa, sa, sb, |x| x.bg = c); }
                    }
                    Act::ClearFormat => {
                        if collapsed {
                            s.wc.typing_style = Some(CharStyle::default());
                            modify_range(&mut pa, 0, p_len, |x| *x = CharStyle::default());
                        } else {
                            modify_range(&mut pa, sa, sb, |x| *x = CharStyle::default());
                        }
                        props.heading_level = 0;
                        props.quote_bar = false;
                    }
                    Act::DropCap => {
                        if p_len > 0 {
                            modify_range(&mut pa, 0, 1, |c| {
                                c.size_pt = 36;
                                c.flags |= BOLD;
                            });
                        } else {
                            changed = false;
                        }
                    }
                    Act::PastePlain => {
                        if let Ok(mut cb) = arboard::Clipboard::new()
                            && let Ok(clip) = cb.get_text()
                            && !clip.is_empty()
                        {
                            let clean = clip.replace("\r\n", "\n").replace('\r', "\n");
                            let pos = raw_b.min(p_len);
                            replace_range(text, &mut pa, raw_a.min(p_len), pos, &clean, CharStyle::default());
                            let end = raw_a.min(p_len) + char_len(&clean);
                            s.wc.focus_block_req = Some((s.wc.active_block_idx, end));
                        } else {
                            changed = false;
                        }
                    }
                    Act::Preset(p) => {
                        let sig = p.signature();
                        modify_range(&mut pa, 0, p_len, |c| {
                            c.size_pt = sig.size_pt; c.flags = sig.flags; c.color = sig.color; c.font = sig.font; c.bg = sig.bg;
                        });
                        props.heading_level = match p {
                            ParaStyle::Heading(1) => 1,
                            ParaStyle::Heading(2) => 2,
                            ParaStyle::Heading(3) => 3,
                            ParaStyle::Title => 4,
                            _ => 0,
                        };
                        props.quote_bar = matches!(p, ParaStyle::Quote);
                        s.wc.typing_style = None;
                    }
                    Act::Bullet | Act::Number | Act::Check => {
                        let prefix: String = match a {
                            Act::Bullet => {
                                let d = (props.indent_left_mm / 10.0).round() as usize;
                                match d % 3 { 0 => "• ", 1 => "◦ ", _ => "▪ " }.to_owned()
                            }
                            Act::Number => {
                                prev_para_text
                                    .as_deref()
                                    .and_then(|pt| crate::engine::wordcraft::next_list_marker(pt, props.indent_left_mm, s.wc.list_scheme))
                                    .unwrap_or_else(|| crate::engine::wordcraft::format_list_marker(1, props.indent_left_mm, s.wc.list_scheme))
                            }
                            _ => "[ ] ".to_owned(),
                        };
                        if let Some((_, old_len)) = line_prefix(text) {
                            replace_range(text, &mut pa, 0, old_len, "", CharStyle::default());
                        } else {
                            let first_st = pa.first().copied().unwrap_or_default();
                            replace_range(text, &mut pa, 0, 0, &prefix, first_st);
                        }
                    }
                    Act::Indent => {
                        props.indent_left_mm = (props.indent_left_mm + 10.0).min(50.0);
                    }
                    Act::Outdent => {
                        props.indent_left_mm = (props.indent_left_mm - 10.0).max(0.0);
                    }
                    Act::Insert(t) => {
                        let pos = raw_b.min(p_len);
                        let st = pa.get(pos.saturating_sub(1)).copied().unwrap_or_default();
                        replace_range(text, &mut pa, raw_a.min(p_len), pos, &t, st);
                        let end = raw_a.min(p_len) + char_len(&t);
                        s.wc.active_sel = (end, end);
                    }
                    _ => { changed = false; }
                }

                if changed {
                    *runs = encode_runs(&pa);
                }
            }

            if changed {
                s.wc.push_block_undo(&before_blocks);
                touched = true;
            }
        }

        if touched {
            let (ft, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
            doc.notebook.flow_text = ft;
            s.attrs = fa;
            s.prev_text.clone_from(&doc.notebook.flow_text);
            s.attrs_rev = s.attrs_rev.wrapping_add(1);
            s.attrs_dirty = true;
            s.cached_counts_key = (0, 0);
            s.cached_galley.borrow_mut().take();
            doc.notebook.touch();
            doc.dirty = true;
        }
    }

    // ---- paper
    if app.open_docs[tab_idx].notebook.word_data.track_changes && app.open_docs[tab_idx].notebook.word_data.baseline_text.is_none() {
        app.open_docs[tab_idx].notebook.word_data.baseline_text = Some(app.open_docs[tab_idx].notebook.flow_text.clone());
    }
    // Mouse Ctrl+Wheel & trackpad pinch zoom directly in Text Documents (+ Ctrl+0 reset)
    let (zd, ctrl_down, wheel_y, hover_pos, reset_zoom) = ui.ctx().input(|i| {
        let sd = if i.smooth_scroll_delta != Vec2::ZERO {
            i.smooth_scroll_delta.y
        } else {
            i.raw_scroll_delta.y
        };
        let ctrl = i.modifiers.ctrl || i.modifiers.command;
        (i.zoom_delta(), ctrl, sd, i.pointer.hover_pos(), ctrl && i.key_pressed(Key::Num0))
    });
    let over_text_doc = hover_pos.is_some_and(|p| ui.max_rect().contains(p));
    if reset_zoom {
        s.zoom = 1.0;
    } else if over_text_doc && (zd != 1.0 || (ctrl_down && wheel_y.abs() > 0.1)) {
        let factor = if zd != 1.0 {
            zd
        } else {
            (1.0 + wheel_y * 0.0025).clamp(0.85, 1.18)
        };
        s.zoom = (s.zoom * factor).clamp(0.5, 2.0);
        ui.ctx().request_repaint();
    }

    let meta = app.open_docs[tab_idx].notebook.flow_meta;
    let (paper, ink) = paper_colors(meta.paper);
    let z = s.zoom;
    let scroll_id = egui::Id::new(("text_editor_scroll", app.open_docs[tab_idx].notebook.id));
    let scroll_prog_id = scroll_id.with("progress");
    let scroll_top_req_id = scroll_id.with("scroll_top");
    let prev_prog = ui.ctx().data(|d| d.get_temp::<(f32, bool)>(scroll_prog_id)).unwrap_or((0.0, false));
    // Thin 2 pt accent reading progress bar pinned above the paper (0 repaints at rest).
    let (prog_bar_r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 2.0), Sense::hover());
    super::motion::paint_scroll_progress(ui.painter(), prog_bar_r, prev_prog.0, accent_color());

    let show_nav = s.wc.show_nav_pane && !s.wc.focus_mode && ui.available_width() > 680.0;
    let show_drawer = s.wc.drawer != crate::engine::wordcraft::WordDrawer::None && !s.wc.focus_mode && ui.available_width() > 740.0;
    let center_w = (ui.available_width()
        - if show_nav { 232.0 } else { 0.0 }
        - if show_drawer { 288.0 } else { 0.0 })
        .max(300.0);
    let mut drawer_insert: Option<String> = None;
    let mut drawer_replace_doc: Option<String> = None;
    let mut nav_block: Option<usize> = None;
    let mut nav_jump: Option<(usize, usize)> = None;
    let mut close_nav = false;
    let mut est_total_pages: usize = 1;

    let scroll_out = ui.horizontal_top(|ui| {
        if show_nav {
            super::wordcraft_panels::show_nav_pane(
                ui,
                &app.open_docs[tab_idx].notebook.flow_text,
                &s.attrs,
                &app.open_docs[tab_idx].notebook.word_data,
                avail_h,
                &mut nav_block,
                &mut nav_jump,
                &mut close_nav,
            );
            ui.add_space(8.0);
        }

        let center_scroll = ui.allocate_ui_with_layout(
            Vec2::new(center_w, (avail_h - 6.0).max(120.0)),
            egui::Layout::top_down(Align::Center),
            |ui| {
                ScrollArea::vertical()
                    .id_salt(scroll_id)
                    .max_height((avail_h - 6.0).max(120.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if ui.ctx().data(|d| d.get_temp::<bool>(scroll_top_req_id)).unwrap_or(false) {
                            ui.ctx().data_mut(|d| d.insert_temp(scroll_top_req_id, false));
                            ui.scroll_to_rect(egui::Rect::from_min_size(ui.min_rect().min, Vec2::splat(1.0)), Some(Align::TOP));
                        }
        ui.vertical_centered(|ui| {
            let setup = app.open_docs[tab_idx].notebook.page_setup.clone();
            let (paper_w_mm, paper_h_mm) = setup.paper_mm();
            let mm_px = 96.0 / 25.4 * z;
            let web_or_draft = matches!(s.wc.view_mode, crate::engine::wordcraft::DocViewMode::WebLayout | crate::engine::wordcraft::DocViewMode::Draft);
            let page_w = if web_or_draft {
                (ui.available_width() - 24.0).max(320.0)
            } else {
                (paper_w_mm * mm_px).min(ui.available_width() - 20.0).max(320.0)
            };
            let mg = setup.safe_margins_mm();
            let m_of = |mm: f32| ((mm * mm_px) as i32).clamp(12, i8::MAX as i32) as i8;
            let (m_top, m_right, m_bottom, m_left) = if web_or_draft {
                (20i8, 24i8, 20i8, 24i8)
            } else {
                (m_of(mg[0]), m_of(mg[1]), m_of(mg[2]), m_of(mg[3]))
            };
            let doc_id_cur = app.open_docs[tab_idx].notebook.id;
            if s.wc.show_ruler && !s.wc.focus_mode && !web_or_draft && s.wc.view_mode != crate::engine::wordcraft::DocViewMode::Outline {
                let doc_r = &mut app.open_docs[tab_idx];
                let active_pp = match doc_r.notebook.word_data.blocks.get_mut(s.wc.active_block_idx) {
                    Some(crate::engine::wordcraft::DocBlock::Paragraph { props, .. }) => Some(props),
                    _ => None,
                };
                if super::wordcraft_panels::paint_ruler(ui, page_w, &mut doc_r.notebook.page_setup, active_pp, m_left as f32, m_right as f32, paper_w_mm) {
                    doc_r.dirty = true;
                }
                ui.add_space(4.0);
            }
            if s.wc.split_pane && !s.wc.focus_mode {
                Frame::new()
                    .fill(fill_soft())
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(12))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.set_width((page_w - 24.0).max(240.0));
                        ui.horizontal(|ui| {
                            super::widgets::all_caps_label(ui, "SPLIT REFERENCE PANE", 10.0, text_muted());
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if super::widgets::tool_chip(ui, "Close Split", false).clicked() { s.wc.split_pane = false; }
                            });
                        });
                        ScrollArea::vertical().id_salt(("wc_split_ref", doc_id_cur)).max_height(136.0).show(ui, |ui| {
                            ui.label(RichText::new(&app.open_docs[tab_idx].notebook.flow_text).size(12.0).color(text_secondary()));
                        });
                    });
                ui.add_space(8.0);
            }
            let is_outline_mode = s.wc.view_mode == crate::engine::wordcraft::DocViewMode::Outline;
            let setup_live = app.open_docs[tab_idx].notebook.page_setup.clone();
            let doc = &mut app.open_docs[tab_idx];
            doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &doc.notebook.flow_attrs);
            let blk_dirty = if is_outline_mode {
                est_total_pages = 1;
                super::wordcraft_panels::show_outline_view(ui, &mut doc.notebook.word_data, &mut s.wc)
            } else {
                let find_q = if s.find_open { s.find.as_str() } else { "" };
                let (d, pages_n) = super::wordcraft_panels::show_block_flow_document(
                    ui,
                    doc_id_cur,
                    &doc.notebook.title,
                    &app.font_book,
                    &meta,
                    &setup_live,
                    &mut doc.notebook.word_data,
                    &mut doc.assets,
                    &mut s.wc,
                    find_q,
                    s.match_case,
                    paper,
                    ink,
                    page_w,
                    paper_h_mm * mm_px,
                    (m_top, m_right, m_bottom, m_left),
                    z,
                    web_or_draft,
                );
                est_total_pages = pages_n;
                d
            };
            if blk_dirty {
                let (flat, fa) = doc.notebook.word_data.flatten_blocks_with_attrs();
                doc.notebook.flow_text = flat;
                s.attrs = fa;
                s.prev_text.clone_from(&doc.notebook.flow_text);
                s.attrs_rev = s.attrs_rev.wrapping_add(1);
                s.attrs_dirty = true;
                s.cached_counts_key = (0, 0);
                s.cached_galley.borrow_mut().take();
                doc.notebook.touch();
                doc.dirty = true;
            }
        });


        if !app.text_summary_output.is_empty() {
            ui.add_space(12.0);
            Frame::new().fill(card_fill()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Summary").strong().color(accent_color()));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if super::widgets::tool_chip(ui, "Dismiss", false).clicked() { app.text_summary_output.clear(); }
                    });
                });
                ui.label(&app.text_summary_output);
            });
        }
                    })
            },
        ).inner;
        super::magic_ui::paint_progressive_blur(
            ui.painter(),
            center_scroll.inner_rect,
            super::magic_ui::BlurEdge::Top,
            bg_canvas_backdrop(),
            14.0,
        );

        if show_drawer {
            ui.add_space(8.0);
            let sel_excerpt = {
                if let Some(crate::engine::wordcraft::DocBlock::Paragraph { text, .. }) =
                    app.open_docs[tab_idx].notebook.word_data.blocks.get(s.wc.active_block_idx)
                {
                    let (a, b) = s.wc.active_sel;
                    if a < b {
                        text.chars().skip(a).take((b - a).min(80)).collect::<String>()
                    } else {
                        text.chars().take(60).collect::<String>()
                    }
                } else {
                    String::new()
                }
            };
            let author_name = app.account.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| "Author".to_owned());
            let doc_title = app.open_docs[tab_idx].notebook.title.clone();
            let paper_rgb = [paper.r(), paper.g(), paper.b()];
            let doc_ref = &mut app.open_docs[tab_idx];
            if super::wordcraft_panels::show_word_drawer(
                ui,
                &doc_title,
                &author_name,
                &doc_ref.notebook.flow_text,
                &s.attrs,
                paper_rgb,
                s.last_caret,
                &sel_excerpt,
                avail_h,
                &mut doc_ref.notebook.word_data,
                &mut s.wc,
                &mut drawer_insert,
                &mut drawer_replace_doc,
            ) {
                doc_ref.notebook.touch();
                doc_ref.dirty = true;
            }
        }
        center_scroll
    }).inner;

    if close_nav {
        s.wc.show_nav_pane = false;
    }
    if let Some(bi) = nav_block {
        s.wc.active_block_idx = bi;
    }
    if let Some((ja, _)) = nav_jump.or_else(|| s.jump.take()) {
        // Map global character offset -> exact (block_idx, local_char_offset) for Find Next/Prev & Bookmark jumps!
        let mut off = 0usize;
        for (bi, blk) in app.open_docs[tab_idx].notebook.word_data.blocks.iter().enumerate() {
            let blen = match blk {
                crate::engine::wordcraft::DocBlock::Paragraph { text, .. } => char_len(text),
                crate::engine::wordcraft::DocBlock::Table(t) => char_len(&t.caption),
                crate::engine::wordcraft::DocBlock::Image { caption, .. } => char_len(caption),
                crate::engine::wordcraft::DocBlock::Equation { latex, .. } => char_len(latex) + 4,
                crate::engine::wordcraft::DocBlock::Chart(c) => char_len(&c.title),
                crate::engine::wordcraft::DocBlock::SmartArt(sa) => char_len(&sa.title),
                crate::engine::wordcraft::DocBlock::WordArt(wa) => char_len(&wa.text),
                crate::engine::wordcraft::DocBlock::FormControl(f) => char_len(&f.label),
                crate::engine::wordcraft::DocBlock::PageBreak { .. }
                | crate::engine::wordcraft::DocBlock::SectionBreak { .. } => 1,
            };
            if ja <= off + blen {
                s.wc.focus_block_req = Some((bi, ja.saturating_sub(off)));
                break;
            }
            off += blen + 1;
        }
    }
    if let Some(ins) = drawer_insert {
        acts.push(Act::Insert(ins));
    }
    if let Some(full_new) = drawer_replace_doc {
        let doc = &mut app.open_docs[tab_idx];
        doc.notebook.flow_text = full_new;
        doc.notebook.word_data.blocks.clear();
        doc.notebook.word_data.ensure_blocks(&doc.notebook.flow_text);
        let nlen = char_len(&doc.notebook.flow_text);
        s.attrs.resize(nlen, CharStyle::default());
        s.prev_text.clone_from(&doc.notebook.flow_text);
        s.attrs_rev = s.attrs_rev.wrapping_add(1);
        s.attrs_dirty = true;
        s.cached_counts_key = (0, 0);
        s.cached_galley.borrow_mut().take();
        doc.notebook.touch();
        doc.dirty = true;
    }
    let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
    let prog = if max_scroll > 1.0 { (scroll_out.state.offset.y / max_scroll).clamp(0.0, 1.0) } else { 0.0 };
    let show_back_to_top = scroll_out.state.offset.y > scroll_out.inner_rect.height() * 1.5;
    ui.ctx().data_mut(|d| d.insert_temp(scroll_prog_id, (prog, show_back_to_top)));
    if show_back_to_top {
        let btn_rect = egui::Rect::from_min_size(
            egui::pos2(scroll_out.inner_rect.right() - 116.0, scroll_out.inner_rect.bottom() - 40.0),
            Vec2::new(104.0, 28.0),
        );
        egui::Area::new(scroll_id.with("back_to_top"))
            .order(egui::Order::Foreground)
            .fixed_pos(btn_rect.min)
            .show(ui.ctx(), |ui| {
                super::surfaces::frame(ui, 16, super::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                    if ui.small_button("Top").on_hover_text("Back to top").clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(scroll_top_req_id, true));
                    }
                });
            });
    }

    // ---- status bar: Word-exact 26px bar with Kokonut dynamic_text word count & Read Mode toggle
    let doc_id_status = app.open_docs[tab_idx].notebook.id;
    let (c, graphemes, dir) = s.counts_cached(&app.open_docs[tab_idx].notebook.flow_text);
    let rm_id = egui::Id::new(("text_editor_read_mode", doc_id_status));
    let read_mode = ui.ctx().data(|d| d.get_temp::<bool>(rm_id)).unwrap_or(false);
    if read_mode {
        let spread_id = egui::Id::new(("text_editor_read_spread", doc_id_status));
        let mut spread = ui.ctx().data(|d| d.get_temp::<usize>(spread_id)).unwrap_or(0);
        let chunks: Vec<&str> = app.open_docs[tab_idx]
            .notebook
            .flow_text
            .split("\n\n")
            .filter(|p| !p.trim().is_empty())
            .take(12)
            .collect();
        let preview_pages = if chunks.is_empty() { vec!["Empty document"] } else { chunks };
        super::nsm::page_flip(ui, egui::Id::new(("notesys_text_page_flip", doc_id_status)), &preview_pages, &mut spread);
        ui.ctx().data_mut(|d| d.insert_temp(spread_id, spread));
    }
    {
        use crate::engine::autocorrect::AutocorrectPipeline;
        thread_local! {
            static DOC_AUTOCORRECT: std::cell::RefCell<(AutocorrectPipeline, (uuid::Uuid, u64, crate::engine::autocorrect::CheckOptions), Vec<crate::engine::autocorrect::TextFix>)> =
                std::cell::RefCell::new((AutocorrectPipeline::default(), (uuid::Uuid::nil(), 0, crate::engine::autocorrect::CheckOptions::default()), Vec::new()));
        }
        let ac_opts = crate::engine::autocorrect::global_options();
        if ac_opts.enabled {
            let fp = AutocorrectPipeline::fingerprint(&app.open_docs[tab_idx].notebook.flow_text);
            let key = (doc_id_status, fp, ac_opts);
            let fixes = DOC_AUTOCORRECT.with(|cell| {
                let mut g = cell.borrow_mut();
                if g.1 != key {
                    g.0.options = ac_opts;
                    g.2 = g.0.check(&app.open_docs[tab_idx].notebook.flow_text);
                    g.1 = key;
                }
                g.2.clone()
            });
            if !fixes.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    ui.label(RichText::new(format!("Autocorrect ({})", fixes.len())).size(11.5).strong().color(accent_color()));
                    let mut ac_changed = false;
                    if fixes.len() > 1 && super::widgets::tool_chip(ui, "Fix All", true).clicked()
                        && AutocorrectPipeline::apply_all(&mut app.open_docs[tab_idx].notebook.flow_text, &fixes) > 0
                    {
                        ac_changed = true;
                    }
                    for fix in fixes.iter().take(3) {
                        if super::widgets::tool_chip(ui, &format!("{} → {}", fix.original, fix.replacement), false)
                            .on_hover_text(format!("{}: {}", fix.category.label(), fix.reason))
                            .clicked()
                            && AutocorrectPipeline::apply_fix(&mut app.open_docs[tab_idx].notebook.flow_text, fix)
                        {
                            ac_changed = true;
                        }
                    }
                    if ac_changed {
                        let doc = &mut app.open_docs[tab_idx];
                        let new_len = char_len(&doc.notebook.flow_text);
                        s.attrs.resize(new_len, CharStyle::default());
                        let enc = encode_runs(&s.attrs);
                        doc.notebook.flow_attrs = enc.clone();
                        doc.notebook.word_data.blocks.clear();
                        doc.notebook.word_data.ensure_blocks_with_attrs(&doc.notebook.flow_text, &enc);
                        s.prev_text.clone_from(&doc.notebook.flow_text);
                        s.attrs_dirty = true;
                        s.attrs_rev = s.attrs_rev.wrapping_add(1);
                        s.cached_counts_key = (0, 0);
                        s.cached_galley.borrow_mut().take();
                        doc.dirty = true;
                    }
                });
                ui.add_space(2.0);
            }
        }
    }
    let blk_cnt = app.open_docs[tab_idx].notebook.word_data.blocks.len().max(1);
    let blk_prog = ((s.wc.active_block_idx + 1) as f32 / blk_cnt as f32).clamp(0.0, 1.0);
    if blk_cnt > 1 || est_total_pages > 1 {
        super::nsm::scroll_progress_bar(ui, blk_prog);
        ui.add_space(2.0);
    }
    let status_total_w = ui.available_width();
    let right_lane_w = 384.0_f32.min((status_total_w * 0.50).max(200.0));
    let left_lane_w = (status_total_w - right_lane_w - 12.0).max(120.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.allocate_ui_with_layout(Vec2::new(left_lane_w, 30.0), egui::Layout::left_to_right(Align::Center), |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Pill, Margin::symmetric(12, 4), |ui| {
                let words_lbl = if c.words == 1 { "word" } else { "words" };
                let dir_tag = match dir { notesys_text::BaseDirection::Ltr => "LTR", notesys_text::BaseDirection::Rtl => "RTL" };
                let tc_tag = if app.open_docs[tab_idx].notebook.word_data.track_changes { "  \u{b7}  Tracking" } else { "" };
                let cur_page = ((s.wc.active_block_idx.saturating_mul(est_total_pages)) / blk_cnt.max(1))
                    .min(est_total_pages.saturating_sub(1))
                    + 1;
                let line = if left_lane_w < 540.0 {
                    format!("Page {cur_page} of {est_total_pages}  \u{b7}  {} {words_lbl}{tc_tag}", c.words)
                } else {
                    format!("Page {cur_page} of {est_total_pages}  \u{b7}  {} {words_lbl}  \u{b7}  {} chars  \u{b7}  {}  \u{b7}  {dir_tag}{tc_tag}", c.words, graphemes, reading_time_label(c.reading_minutes))
                };
                ui.add(egui::Label::new(RichText::new(line).size(11.5).family(super::theme::mono_family()).color(text_secondary())).truncate());
                if app.ocr.is_busy() || app.saver.any_busy() {
                    ui.add_space(6.0);
                    super::nsm::status_ticker(ui, egui::Id::new(("notesys_text_status_loading", doc_id_status)), &["Syncing...", "Indexing..."], false);
                }
            });
        });
        ui.allocate_ui_with_layout(Vec2::new(right_lane_w, 30.0), egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if super::widgets::tool_chip(ui, "+", false).on_hover_text("Zoom in").clicked() {
                s.zoom = (s.zoom + 0.1).clamp(0.5, 2.0);
            }
            let mut zoom_str = super::kit_widgets::StackStr::<16>::new();
            let _ = core::fmt::Write::write_fmt(&mut zoom_str, format_args!("{:.0}%", s.zoom * 100.0));
            let z_resp = ui.add(super::widgets::LiquidSlider::new(&mut s.zoom, 0.5..=2.0).show_value(false).width(72.0).text(zoom_str.as_str()));
            if z_resp.double_clicked() { s.zoom = 1.0; }
            if super::widgets::tool_chip(ui, "-", false).on_hover_text("Zoom out").clicked() {
                s.zoom = (s.zoom - 0.1).clamp(0.5, 2.0);
            }
            let copy_id = egui::Id::new("text_editor_copy_btn");
            let now_t = ui.ctx().input(|i| i.time);
            let copied_until = ui.ctx().data(|d| d.get_temp::<f64>(copy_id)).unwrap_or(0.0);
            let copied_active = now_t < copied_until;
            let (cp_r, cp_resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            super::morph_icons::paint_morph_icon(ui, cp_r, copy_id, "copy", "check", copied_active, if copied_active { accent_color() } else { text_secondary() }, notesys_design_system::morph_icon::SpringPreset::SNAPPY);
            if cp_resp.on_hover_text("Copy document text").clicked() {
                ui.ctx().copy_text(app.open_docs[tab_idx].notebook.flow_text.clone());
                ui.ctx().data_mut(|d| d.insert_temp(copy_id, now_t + 1.5));
                app.notify("Copied document text to clipboard");
            }
            if right_lane_w >= 280.0 {
                use crate::engine::wordcraft::DocViewMode;
                for (lbl, vm) in [("Web", DocViewMode::WebLayout), ("Print", DocViewMode::PrintLayout), ("Read", DocViewMode::ReadMode)] {
                    if super::widgets::tool_chip(ui, lbl, s.wc.view_mode == vm).clicked() {
                        s.wc.view_mode = vm;
                        let rm_id = egui::Id::new(("text_editor_read_mode", doc_id_status));
                        ui.ctx().data_mut(|d| d.insert_temp(rm_id, vm == DocViewMode::ReadMode));
                    }
                }
                if super::widgets::tool_chip(ui, "Focus", s.wc.focus_mode).clicked() {
                    s.wc.focus_mode = !s.wc.focus_mode;
                }
            }
        });
    });
}

/// Validate UTF-8 byte run boundaries before laying out through the current egui font cache.
pub fn editor_galley(
    ui: &egui::Ui,
    text: &str,
    wrap_width: f32,
    default: &TextFormat,
    runs: &[(std::ops::Range<usize>, TextFormat)],
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    job.text.push_str(text);
    job.sections.reserve(runs.len().saturating_add(1));
    let mut cursor = 0;
    for (range, format) in runs {
        if range.start < cursor
            || range.start >= range.end
            || range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            job.sections.clear();
            cursor = 0;
            break;
        }
        if cursor < range.start {
            job.sections.push(egui::text::LayoutSection {
                leading_space: 0.0,
                byte_range: cursor..range.start,
                format: default.clone(),
            });
        }
        job.sections.push(egui::text::LayoutSection {
            leading_space: 0.0,
            byte_range: range.clone(),
            format: format.clone(),
        });
        cursor = range.end;
    }
    if cursor < text.len() || text.is_empty() {
        job.sections.push(egui::text::LayoutSection {
            leading_space: 0.0,
            byte_range: cursor..text.len(),
            format: default.clone(),
        });
    }
    ui.fonts(|fonts| fonts.layout_job(job))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};

    #[test]
    fn invalid_style_boundaries_fall_back_to_complete_text() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let default = TextFormat::simple(FontId::proportional(13.0), Color32::BLACK);
                let galley = editor_galley(ui, "Aé🙂B", 100.0, &default, &[(2..3, default.clone())]);
                assert_eq!(galley.job.text, "Aé🙂B");
                assert_eq!(galley.job.sections.len(), 1);
                assert_eq!(galley.job.sections[0].byte_range, 0..8);
            });
        });
    }

    #[test]
    fn flush_into_notebook_encodes_dirty_attrs_and_clears_flag() {
        let mut nb = Notebook::new(
            "Notes",
            None,
            CoverStyle::Navy,
            PaperSize::A4,
            PaperTemplate::Blank,
            PaperTheme::White,
        );
        nb.flow_text = "Hello world".to_string();
        let mut sess = EditorSession::new();
        sess.initialised = true;
        sess.attrs = vec![
            CharStyle { flags: BOLD, ..Default::default() },
            CharStyle { flags: BOLD, ..Default::default() },
            CharStyle { flags: ITALIC, ..Default::default() },
        ];
        sess.attrs_dirty = true;

        sess.flush_into_notebook(&mut nb);

        assert!(!sess.attrs_dirty);
        assert_eq!(nb.flow_attrs.len(), 2);
        let decoded = decode_runs(&nb.flow_attrs, char_len(&nb.flow_text));
        assert_eq!(decoded[0].flags, BOLD);
        assert_eq!(decoded[2].flags, ITALIC);
    }

    #[test]
    fn galley_cache_key_invalidates_when_font_atlas_resizes() {
        let base = GalleyCacheKey {
            text_sig: 42,
            text_len: 12,
            attrs_rev: 1,
            wrap_bits: 500.0_f32.to_bits(),
            zoom_bits: 1.0_f32.to_bits(),
            ppp_bits: 1.0_f32.to_bits(),
            font_book_rev: 1,
            font_atlas_size: [1024, 512],
            meta_align: 0,
            meta_paper: 0,
            meta_font: 8,
            meta_size: 12,
            meta_spacing_bits: 1.2_f32.to_bits(),
            find_sig: 0,
            cur_match: 0,
            dark: true,
        };
        let resized = GalleyCacheKey {
            font_atlas_size: [1024, 1024],
            ..base
        };
        assert_ne!(base, resized, "font atlas resize must invalidate cached galley");
    }
}
