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
use egui::text::{CCursor, CCursorRange};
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

    fn family(&self, id: u8, flags: u8) -> FontFamily {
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
struct Snapshot {
    text: String,
    attrs: Vec<CharStyle>,
    cursor: (usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
            ribbon_tab: 0,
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
        }
    }

    /// Encode and flush deferred per-character formatting runs into `nb.flow_attrs` (called before save/export).
    pub fn flush_into_notebook(&mut self, nb: &mut crate::model::document::Notebook) {
        if self.attrs_dirty {
            nb.flow_attrs = encode_runs(&self.attrs);
            self.attrs_dirty = false;
        }
    }

    /// Insert finalized speech-to-text at the current caret (or end of text) with undo snapshot.
    pub fn insert_dictated(&mut self, nb: &mut crate::model::document::Notebook, phrase: &str) {
        let len = char_len(&nb.flow_text);
        self.attrs.resize(len, CharStyle::default());
        let pos = self.last_caret.min(len);
        let needs_space = pos > 0
            && nb
                .flow_text
                .chars()
                .nth(pos - 1)
                .is_some_and(|c| !c.is_whitespace())
            && !phrase.starts_with([',', '.', '!', '?', ';', ':']);
        let insert = if needs_space {
            format!(" {phrase}")
        } else {
            phrase.to_string()
        };
        self.replace_document_range(nb, pos..pos, &insert);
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
    ToCanvas,
    Speak,
    Dictate,
}

use crate::engine::styles::{ParaStyle, counts, new_table_text, next_footnote_number, outline, reading_time_label, toc_text};

const SIZES: [u8; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 48, 72];
const PALETTE: [[u8; 3]; 20] = [
    [0, 0, 0], [68, 68, 68], [136, 136, 136], [204, 204, 204], [255, 255, 255],
    [192, 0, 0], [255, 0, 0], [255, 140, 0], [255, 192, 0], [255, 235, 59],
    [0, 150, 70], [0, 200, 120], [0, 176, 240], [0, 112, 192], [0, 51, 153],
    [112, 48, 160], [200, 60, 180], [233, 30, 99], [121, 85, 72], [96, 125, 139],
];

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

    // ---- keyboard shortcuts (only while the page has focus)
    let mut acts: Vec<Act> = Vec::new();
    let inline_suggestion: Option<(usize, bool, String)> = if ctx.memory(|m| m.has_focus(edit_id)) {
        let cur_text = &app.open_docs[tab_idx].notebook.flow_text;
        
        egui::TextEdit::load_state(&ctx, edit_id)
            .and_then(|st| st.cursor.char_range())
            .filter(|r| r.primary.index == r.secondary.index)
            .and_then(|r| {
                let cidx = r.primary.index;
                let before: String = cur_text.chars().take(cidx).collect();
                crate::engine::intelligence::inline_math_suggestion(&before)
                    .map(|ans| (cidx, before.ends_with('='), ans))
            })
    } else {
        None
    };
    if ctx.memory(|m| m.has_focus(edit_id)) {
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::S) { acts.push(Act::Save); }
            if i.consume_key(Modifiers::COMMAND, Key::B) { acts.push(Act::Toggle(BOLD)); }
            if i.consume_key(Modifiers::COMMAND, Key::I) { acts.push(Act::Toggle(ITALIC)); }
            if i.consume_key(Modifiers::COMMAND, Key::U) { acts.push(Act::Toggle(UNDERLINE)); }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) { acts.push(Act::Redo); }
            else if i.consume_key(Modifiers::COMMAND, Key::Z) { acts.push(Act::Undo); }
            if i.consume_key(Modifiers::COMMAND, Key::Y) { acts.push(Act::Redo); }
            if i.consume_key(Modifiers::COMMAND, Key::H) { acts.push(Act::Replace); }
            if i.consume_key(Modifiers::COMMAND, Key::E) { acts.push(Act::Align(1)); }
            if i.consume_key(Modifiers::COMMAND, Key::L) { acts.push(Act::Align(0)); }
            if i.consume_key(Modifiers::COMMAND, Key::R) { acts.push(Act::Align(2)); }
            if i.consume_key(Modifiers::SHIFT, Key::Tab) { acts.push(Act::Outdent); }
            else if let Some((_, needs_space, ans)) = &inline_suggestion
                && i.consume_key(Modifiers::NONE, Key::Tab)
            {
                let ins = if *needs_space { format!(" {ans}") } else { ans.clone() };
                acts.push(Act::Insert(ins));
            }
        });
    }
    if app.open_docs[tab_idx].doc_search_open {
        app.open_docs[tab_idx].doc_search_open = false;
        acts.push(Act::Find);
    }

    // ---- ribbon
    let meta_now = app.open_docs[tab_idx].notebook.flow_meta;
    let text_len = char_len(&app.open_docs[tab_idx].notebook.flow_text);
    let cur = sess.style_at(text_len);
    let page_bg = paper_colors(meta_now.paper).0;
    let _ = page_bg;
    let tts_active = app.tts.is_active();
    let stt_active = app.stt.is_active();
    Frame::new()
        .fill(bg_canvas_backdrop())
        .inner_margin(Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ribbon(ui, doc_id, &mut sess, &app.font_book, &meta_now, cur, (tts_active, stt_active), &mut acts);
            if sess.find_open {
                find_bar(ui, &mut sess, &app.open_docs[tab_idx].notebook.flow_text, &mut acts);
            }
            ui.add_space(8.0);
            page(ui, app, tab_idx, &mut sess, edit_id, &mut acts, inline_suggestion.as_ref().map(|(c, _, a)| (*c, a.as_str())));
        });

    // ---- apply actions that need app-level access
    let mut summary_for: Option<usize> = None;
    let mut gen_cards = false;
    let mut to_canvas = false;
    let mut toggle_speak = false;
    let mut toggle_dictate = false;
    let mut save_native = false;
    let mut export: Option<&'static str> = None;
    for a in &acts {
        match a {
            Act::Summarize(n) => summary_for = Some(*n),
            Act::Cards => gen_cards = true,
            Act::ToCanvas => to_canvas = true,
            Act::Speak => toggle_speak = true,
            Act::Dictate => toggle_dictate = true,
            Act::Save => save_native = true,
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
    if toggle_speak {
        if app.tts.is_active() {
            app.tts.stop();
        } else {
            let text = &app.open_docs[tab_idx].notebook.flow_text;
            let (sa, sb) = (sess.sel.0.min(sess.sel.1), sess.sel.0.max(sess.sel.1));
            let slice = if sa < sb {
                text.chars().skip(sa).take(sb - sa).collect::<String>()
            } else if sess.last_caret > 0 && sess.last_caret < char_len(text) {
                text.chars().skip(sess.last_caret).collect::<String>()
            } else {
                text.clone()
            };
            let title = app.open_docs[tab_idx].notebook.title.clone();
            app.speak_text(&slice, &title);
        }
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
    if to_canvas {
        let d = &mut app.open_docs[tab_idx];
        d.notebook.kind = crate::model::document::DocumentKind::Notebook;
        d.dirty = true;
    }
    if let Some(kind) = export {
        sess.flush_into_notebook(&mut app.open_docs[tab_idx].notebook);
        let d = &app.open_docs[tab_idx];
        let (title, text, meta) = (d.notebook.title.clone(), d.notebook.flow_text.clone(), d.notebook.flow_meta);
        let (ext, body) = match kind {
            "rtf" => ("rtf", to_rtf(&text, &sess.attrs, &meta)),
            "html" => ("html", to_html(&title, &text, &sess.attrs, &meta)),
            "md" => ("md", crate::engine::docx::to_markdown(&text, &sess.attrs)),
            "docx" => match crate::engine::docx::to_docx_with(&title, &text, &sess.attrs, &meta, &app.open_docs[tab_idx].notebook.page_setup) {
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

/// A dropdown pill (icon, label, chevron) with a popup of rows.
fn menu_pill(ui: &mut Ui, id: &str, icon: super::icons::IconKind, label: &str, add: impl FnOnce(&mut Ui)) {
    let pid = ui.make_persistent_id(id);
    let r = super::icons::pill_button(ui, Some(icon), label, Some(super::icons::IconKind::ChevronDown), fill_control(), text_primary());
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
            ui.painter().rect_filled(rect, 6.0, Color32::from_rgb(c[0], c[1], c[2]));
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
        let mut c = if current == 0 { Color32::BLACK } else { let c = u32_rgb(current); Color32::from_rgb(c[0], c[1], c[2]) };
        if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
            *out = Some(rgb_u32([c.r(), c.g(), c.b()]));
        }
    });
}

/// Word-familiar NoteSys 9-tab ribbon with per-document IDs, Alt+1..=9 navigation, named Home
/// groups, width-aware quick actions, and a viewport-constrained formatting popover.
#[allow(clippy::too_many_arguments)]
fn ribbon(ui: &mut Ui, doc_id: uuid::Uuid, s: &mut EditorSession, fb: &FontBook, meta: &FlowMeta, cur: CharStyle, voice: (bool, bool), acts: &mut Vec<Act>) {
    let (tts_active, stt_active) = voice;
    let mut text_btn: Option<egui::Response> = None;

    // Keyboard tab navigation (Alt+1..=9)
    ui.ctx().input_mut(|i| {
        if i.modifiers.alt && !i.modifiers.ctrl && !i.modifiers.command {
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            for (idx, k) in keys.iter().enumerate() {
                if i.consume_key(Modifiers::ALT, *k) {
                    s.ribbon_tab = idx;
                    break;
                }
            }
        }
    });

    let avail_w = ui.available_width();
    let narrow = avail_w < 780.0;
    let tab_labels = ["File", "Home", "Insert", "Draw", "Design", "Layout", "References", "Review", "View"];
    let bar = Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .shadow(Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(26) })
        .show(ui, |ui| {
            let draw_quick_actions = |ui: &mut Ui, acts: &mut Vec<Act>| {
                if super::nsm::button(
                    ui,
                    ("rb_save", doc_id),
                    None,
                    "Save",
                    super::nsm::ButtonVariant::Primary,
                    28.0,
                )
                .on_hover_text("Save document (Ctrl+S)")
                .clicked()
                {
                    acts.push(Act::Save);
                }
                menu_pill(ui, &format!("rb_export_{doc_id}"), super::icons::IconKind::Export, "Export", |ui| {
                    use super::icons::{IconKind as I, menu_row};
                    if menu_row(ui, I::Export, "Word document (.docx)").clicked() { acts.push(Act::Export("docx")); }
                    if menu_row(ui, I::TextBox, "Markdown (.md)").clicked() { acts.push(Act::Export("md")); }
                    if menu_row(ui, I::Present, "Web page (.html)").clicked() { acts.push(Act::Export("html")); }
                    if menu_row(ui, I::Folder, "Rich text (.rtf)").clicked() { acts.push(Act::Export("rtf")); }
                    if menu_row(ui, I::List, "Plain text (.txt)").clicked() { acts.push(Act::Export("txt")); }
                });
                if ribbon_icon(ui, super::icons::IconKind::Redo, false, "Redo (Ctrl+Y)").clicked() { acts.push(Act::Redo); }
                if ribbon_icon(ui, super::icons::IconKind::Undo, false, "Undo (Ctrl+Z)").clicked() { acts.push(Act::Undo); }
            };

            if narrow {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        draw_quick_actions(ui, acts);
                    });
                });
                ui.add_space(4.0);
                egui::ScrollArea::horizontal()
                    .id_salt(("notesys_text_ribbon_scroll", doc_id))
                    .show(ui, |ui| {
                        super::nsm::tabs(
                            ui,
                            egui::Id::new(("notesys_text_ribbon_tabs", doc_id)),
                            &mut s.ribbon_tab,
                            &tab_labels,
                        );
                    });
            } else {
                ui.horizontal(|ui| {
                    super::nsm::tabs(
                        ui,
                        egui::Id::new(("notesys_text_ribbon_tabs", doc_id)),
                        &mut s.ribbon_tab,
                        &tab_labels,
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        draw_quick_actions(ui, acts);
                    });
                });
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let group_tag = |ui: &mut Ui, name: &str| {
                    ui.label(RichText::new(name).size(10.5).family(mono_family()).color(text_muted()));
                    ui.add_space(2.0);
                };
                match s.ribbon_tab {
                    0 => {
                        group_tag(ui, "File");
                        if rbtn(ui, "Save", false, "Save native NoteSys document (Ctrl+S)").clicked() { acts.push(Act::Save); }
                        ui.separator();
                        group_tag(ui, "Export");
                        if rbtn(ui, "Word (.docx)", false, "Export Microsoft Word document").clicked() { acts.push(Act::Export("docx")); }
                        if rbtn(ui, "Markdown (.md)", false, "Export Markdown").clicked() { acts.push(Act::Export("md")); }
                        if rbtn(ui, "HTML (.html)", false, "Export Web Page").clicked() { acts.push(Act::Export("html")); }
                        if rbtn(ui, "RTF (.rtf)", false, "Export Rich Text").clicked() { acts.push(Act::Export("rtf")); }
                        if rbtn(ui, "Plain Text (.txt)", false, "Export Plain Text").clicked() { acts.push(Act::Export("txt")); }
                        ui.separator();
                        if rbtn(ui, "Page Setup…", false, "Configure page size & margins").clicked() {
                            acts.push(Act::Insert("\u{1}pagesetup".into()));
                        }
                    }
                    1 => {
                        group_tag(ui, "Font");
                        let label = RichText::new("Aa  Font & Style").size(12.5).strong().color(if s.panel_open { Color32::WHITE } else { text_primary() });
                        let r = ui.add(egui::Button::new(label).fill(if s.panel_open { accent_color() } else { fill_control() }).corner_radius(CornerRadius::same(8)).min_size(Vec2::new(112.0, 28.0)));
                        if r.clicked() { s.panel_open = !s.panel_open; }
                        text_btn = Some(r);
                        let eff_size = if cur.size_pt == 0 { meta.default_size_pt } else { cur.size_pt };
                        if rbtn(ui, "A-", false, "Shrink font").clicked() { acts.push(Act::SizeDelta(-1)); }
                        ui.label(RichText::new(format!("{eff_size}pt")).size(12.0).monospace().color(text_secondary()));
                        if rbtn(ui, "A+", false, "Grow font").clicked() { acts.push(Act::SizeDelta(1)); }
                        if glyph_btn(ui, 0, cur.has(BOLD), "Bold (Ctrl+B)").clicked() { acts.push(Act::Toggle(BOLD)); }
                        if glyph_btn(ui, 1, cur.has(ITALIC), "Italic (Ctrl+I)").clicked() { acts.push(Act::Toggle(ITALIC)); }
                        if glyph_btn(ui, 2, cur.has(UNDERLINE), "Underline (Ctrl+U)").clicked() { acts.push(Act::Toggle(UNDERLINE)); }
                        if glyph_btn(ui, 3, cur.has(STRIKE), "Strikethrough").clicked() { acts.push(Act::Toggle(STRIKE)); }
                        ui.separator();
                        group_tag(ui, "Paragraph");
                        if ribbon_icon(ui, super::icons::IconKind::AlignLeft, meta.align == 0, "Align left (Ctrl+L)").clicked() { acts.push(Act::Align(0)); }
                        if ribbon_icon(ui, super::icons::IconKind::AlignCenter, meta.align == 1, "Align center (Ctrl+E)").clicked() { acts.push(Act::Align(1)); }
                        if ribbon_icon(ui, super::icons::IconKind::AlignRight, meta.align == 2, "Align right (Ctrl+R)").clicked() { acts.push(Act::Align(2)); }
                        ui.separator();
                        group_tag(ui, "Lists");
                        if ribbon_icon(ui, super::icons::IconKind::List, false, "Bulleted list").clicked() { acts.push(Act::Bullet); }
                        if ribbon_icon(ui, super::icons::IconKind::NumberList, false, "Numbered list").clicked() { acts.push(Act::Number); }
                        if ribbon_icon(ui, super::icons::IconKind::CheckList, false, "Checklist").clicked() { acts.push(Act::Check); }
                        if ribbon_icon(ui, super::icons::IconKind::IndentOut, false, "Decrease indent").clicked() { acts.push(Act::Outdent); }
                        if ribbon_icon(ui, super::icons::IconKind::IndentIn, false, "Increase indent").clicked() { acts.push(Act::Indent); }
                        ui.separator();
                        group_tag(ui, "Styles");
                        for (lbl, p) in [("H1", ParaStyle::Heading(1)), ("H2", ParaStyle::Heading(2)), ("Normal", ParaStyle::Normal), ("H3", ParaStyle::Heading(3)), ("Quote", ParaStyle::Quote), ("Code", ParaStyle::Code)] {
                            if rbtn(ui, RichText::new(lbl).size(12.0), false, lbl).clicked() {
                                acts.push(Act::Preset(p));
                            }
                        }
                        if rbtn(ui, RichText::new("Clear").size(12.0), false, "Clear character formatting").clicked() {
                            acts.push(Act::ClearFormat);
                        }
                    }
                    2 => {
                        if rbtn(ui, "Table 3×3", false, "Insert 3×3 table").clicked() { acts.push(Act::Insert("\u{1}table:3:3".into())); }
                        if rbtn(ui, "Table 5×4", false, "Insert 5×4 table").clicked() { acts.push(Act::Insert("\u{1}table:5:4".into())); }
                        if rbtn(ui, "Contents", false, "Insert Table of Contents").clicked() { acts.push(Act::Insert("\u{1}toc".into())); }
                        if rbtn(ui, "Footnote", false, "Insert Footnote").clicked() { acts.push(Act::Insert("\u{1}footnote".into())); }
                        if rbtn(ui, "Checkbox", false, "Insert task checkbox").clicked() { acts.push(Act::Insert("[ ] ".into())); }
                        if rbtn(ui, "Divider", false, "Insert horizontal divider").clicked() { acts.push(Act::Insert("\n\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\n".into())); }
                        ui.separator();
                        if rbtn(ui, "Date", false, "Insert today's date").clicked() { acts.push(Act::Insert(chrono::Local::now().format("%B %-d, %Y").to_string())); }
                        if rbtn(ui, "Time", false, "Insert current time").clicked() { acts.push(Act::Insert(chrono::Local::now().format("%H:%M").to_string())); }
                        if rbtn(ui, "© ® ™", false, "Insert symbols").clicked() { acts.push(Act::Insert("\u{a9} \u{ae} \u{2122}".into())); }
                    }
                    3 => {
                        if rbtn(ui, "Ink Canvas", false, "Switch to freehand Ink & Markup canvas").clicked() {
                            acts.push(Act::ToCanvas);
                        }
                    }
                    4 => {
                        ui.label(RichText::new("Paper").size(12.0).color(text_secondary()));
                        for (idx, name) in [(0u8, "White"), (1u8, "Warm Cream"), (2u8, "Dark Slate")] {
                            if rbtn(ui, RichText::new(name).size(12.0), meta.paper == idx, name).clicked() {
                                acts.push(Act::Paper(idx));
                            }
                        }
                    }
                    5 => {
                        ui.label(RichText::new("Line Spacing").size(12.0).color(text_secondary()));
                        let mut ls = meta.line_spacing.clamp(1.0, 2.4);
                        if ui.add(super::widgets::LiquidSlider::new(&mut ls, 1.0..=2.4).step_by(0.1).fixed_decimals(1).suffix("×").width(112.0)).changed() {
                            acts.push(Act::Spacing(ls));
                        }
                        ui.separator();
                        if ribbon_icon(ui, super::icons::IconKind::IndentOut, false, "Decrease indent").clicked() { acts.push(Act::Outdent); }
                        if ribbon_icon(ui, super::icons::IconKind::IndentIn, false, "Increase indent").clicked() { acts.push(Act::Indent); }
                        ui.separator();
                        if rbtn(ui, "Page Setup…", false, "Configure page size & margins").clicked() {
                            acts.push(Act::Insert("\u{1}pagesetup".into()));
                        }
                    }
                    6 => {
                        if rbtn(ui, "Table of Contents", false, "Insert Table of Contents").clicked() { acts.push(Act::Insert("\u{1}toc".into())); }
                        if rbtn(ui, "Insert Footnote", false, "Insert Footnote").clicked() { acts.push(Act::Insert("\u{1}footnote".into())); }
                        if rbtn(ui, "Date Stamp", false, "Insert citation date").clicked() { acts.push(Act::Insert(chrono::Local::now().format("%Y-%m-%d").to_string())); }
                    }
                    7 => {
                        if ribbon_icon(ui, super::icons::IconKind::Search, s.find_open && !s.replace_open, "Find (Ctrl+F)").clicked() { acts.push(Act::Find); }
                        if ribbon_icon(ui, super::icons::IconKind::Swap, s.replace_open, "Find & Replace (Ctrl+H)").clicked() { acts.push(Act::Replace); }
                        ui.separator();
                        if ribbon_icon(ui, if tts_active { super::icons::IconKind::Stop } else { super::icons::IconKind::Speaker }, tts_active, if tts_active { "Stop reading (Esc)" } else { "Read Aloud" }).clicked() { acts.push(Act::Speak); }
                        if ribbon_icon(ui, if stt_active { super::icons::IconKind::Stop } else { super::icons::IconKind::Mic }, stt_active, if stt_active { "Stop dictation (Esc)" } else { "Dictate" }).clicked() { acts.push(Act::Dictate); }
                        ui.separator();
                        if rbtn(ui, "Summarize", false, "Local document summary").clicked() { acts.push(Act::Summarize(4)); }
                        if rbtn(ui, "Shorten", false, "Brief 2-line summary").clicked() { acts.push(Act::Summarize(2)); }
                        if rbtn(ui, "Flashcards", false, "Generate study flashcards from Term: Definition lines").clicked() { acts.push(Act::Cards); }
                    }
                    _ => {
                        ui.label(RichText::new("Zoom").size(12.0).color(text_secondary()));
                        ui.add(super::widgets::LiquidSlider::new(&mut s.zoom, 0.6..=2.0).step_by(0.05).show_value(false).width(108.0));
                        if rbtn(ui, format!("{}%", (s.zoom * 100.0).round() as u32), false, "Reset zoom to 100%").clicked() {
                            s.zoom = 1.0;
                        }
                        ui.separator();
                        let tw_id = egui::Id::new(("text_editor_typewriter_mode", doc_id));
                        let mut tw = ui.ctx().data(|d| d.get_temp::<bool>(tw_id)).unwrap_or(false);
                        ui.label(RichText::new("Focus margin").size(12.0).color(text_secondary()));
                        if super::widgets::switch(ui, &mut tw).changed() {
                            ui.ctx().data_mut(|d| d.insert_temp(tw_id, tw));
                        }
                        let rm_id = egui::Id::new(("text_editor_read_mode", doc_id));
                        let mut rm = ui.ctx().data(|d| d.get_temp::<bool>(rm_id)).unwrap_or(false);
                        if rbtn(ui, "Read Mode (Page Flip)", rm, "Toggle Page Flip reading view").clicked() {
                            rm = !rm;
                            ui.ctx().data_mut(|d| d.insert_temp(rm_id, rm));
                        }
                    }
                }
            });
        });
    top_highlight(ui.painter(), bar.response.rect, 16.0, 46);

    // ---- Viewport-constrained Text drop-down panel (per-document ID)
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
                if sig.color != 0 { let c = u32_rgb(sig.color); t = t.color(Color32::from_rgb(c[0], c[1], c[2])); }
                if sig.has(BOLD) { t = t.strong(); }
                if sig.has(ITALIC) { t = t.italics(); }
                if sig.font == 1 { t = t.monospace(); }
                let mut b = egui::Button::new(t).corner_radius(9);
                if sig.bg != 0 { let c = u32_rgb(sig.bg); b = b.fill(Color32::from_rgb(c[0], c[1], c[2])); }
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
                if (ui.button("Next").clicked() || enter) && !matches.is_empty() {
                    s.match_idx = (s.match_idx + 1) % matches.len();
                    s.jump = Some(matches[s.match_idx]);
                }
                if ui.button("Prev").clicked() && !matches.is_empty() {
                    s.match_idx = (s.match_idx + matches.len() - 1) % matches.len();
                    s.jump = Some(matches[s.match_idx]);
                }
                ui.toggle_value(&mut s.match_case, "Aa").on_hover_text("Match case");
                ui.toggle_value(&mut s.whole_word, "ab").on_hover_text("Whole words");
                ui.toggle_value(&mut s.use_regex, ".*").on_hover_text("Regular expression (use $1 in Replace)");
                if s.replace_open {
                    ui.separator();
                    ui.label("Replace");
                    ui.add(egui::TextEdit::singleline(&mut s.replace).desired_width(150.0));
                    if ui.button("Replace").clicked() && !matches.is_empty() { acts.push(Act::Insert("\u{1}replace_one".into())); }
                    if ui.button("Replace all").clicked() { acts.push(Act::Insert("\u{1}replace_all".into())); }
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

fn page(ui: &mut Ui, app: &mut NoteSysApp, tab_idx: usize, s: &mut EditorSession, edit_id: egui::Id, acts: &mut Vec<Act>, inline_hint: Option<(usize, &str)>) {
    let ctx = ui.ctx().clone();
    let status_h = 30.0;
    let avail_h = (ui.available_height() - status_h).max(200.0);

    // ---- apply ribbon / shortcut actions that edit the document
    let mut new_sel: Option<(usize, usize)> = None;
    let mut touched = false;
    let mut acted = false;
    {
        let doc = &mut app.open_docs[tab_idx];
        let fb = &mut app.font_book;
        let acts_taken: Vec<Act> = std::mem::take(acts);
        for a in acts_taken {
            match &a {
                Act::Undo => {
                    if let Some(snap) = s.undo.pop_back() {
                        s.redo.push(Snapshot { text: doc.notebook.flow_text.clone(), attrs: s.attrs.clone(), cursor: s.sel });
                        doc.notebook.flow_text = snap.text;
                        s.attrs = snap.attrs;
                        new_sel = Some(snap.cursor);
                        touched = true;
                    }
                    continue;
                }
                Act::Redo => {
                    if let Some(snap) = s.redo.pop() {
                        s.undo.push_back(Snapshot { text: doc.notebook.flow_text.clone(), attrs: s.attrs.clone(), cursor: s.sel });
                        doc.notebook.flow_text = snap.text;
                        s.attrs = snap.attrs;
                        new_sel = Some(snap.cursor);
                        touched = true;
                    }
                    continue;
                }
                Act::Find => { s.find_open = true; s.replace_open = false; continue; }
                Act::Replace => { s.find_open = true; s.replace_open = true; continue; }
                Act::SelectAll => { new_sel = Some((0, char_len(&doc.notebook.flow_text))); continue; }
                Act::Align(v) => { doc.notebook.flow_meta.align = *v; touched = true; continue; }
                Act::Spacing(v) => { doc.notebook.flow_meta.line_spacing = *v; touched = true; continue; }
                Act::Paper(v) => { doc.notebook.flow_meta.paper = *v; touched = true; continue; }
                Act::Summarize(_) | Act::Cards | Act::ToCanvas | Act::Speak | Act::Dictate | Act::Save | Act::Export(_) => { acts.push(a.clone()); continue; }
                _ => {}
            }

            // ---- content-changing actions: snapshot first
            let text_len = char_len(&doc.notebook.flow_text);
            s.attrs.resize(text_len, CharStyle::default());
            let snap = Snapshot { text: doc.notebook.flow_text.clone(), attrs: s.attrs.clone(), cursor: s.sel };
            let (sa, sb) = (s.sel.0.min(text_len), s.sel.1.min(text_len));
            let collapsed = sa == sb;
            let mut changed = true;
            acted = true;

            match a.clone() {
                Act::Toggle(flag) => {
                    // Super- and subscript are mutually exclusive.
                    let clash = match flag { SUPER => SUB, SUB => SUPER, _ => 0 };
                    if collapsed {
                        let mut st = s.style_at(text_len);
                        st.flags ^= flag;
                        if st.has(flag) { st.flags &= !clash; }
                        s.typing = Some(st);
                        changed = false;
                    } else {
                        let all = s.attrs[sa..sb].iter().all(|c| c.has(flag));
                        modify_range(&mut s.attrs, sa, sb, |c| if all { c.flags &= !flag } else { c.flags = (c.flags | flag) & !clash });
                    }
                }
                Act::LetterSpacing(v) => {
                    if collapsed { let mut st = s.style_at(text_len); st.spacing = v; s.typing = Some(st); changed = false; }
                    else { modify_range(&mut s.attrs, sa, sb, |c| c.spacing = v); }
                }
                Act::ChangeCase(m) => {
                    let (a0, b0) = if collapsed { (0, text_len) } else { (sa, sb) };
                    change_case(&mut doc.notebook.flow_text, a0, b0, m);
                }
                Act::Size(v) => {
                    if collapsed { let mut st = s.style_at(text_len); st.size_pt = v; s.typing = Some(st); changed = false; }
                    else { modify_range(&mut s.attrs, sa, sb, |c| c.size_pt = v); }
                }
                Act::SizeDelta(d) => {
                    let def = doc.notebook.flow_meta.default_size_pt;
                    let bump = |c: &mut CharStyle| {
                        let cur = if c.size_pt == 0 { def } else { c.size_pt } as i16;
                        c.size_pt = (cur + d as i16).clamp(6, 96) as u8;
                    };
                    if collapsed { let mut st = s.style_at(text_len); bump(&mut st); s.typing = Some(st); changed = false; }
                    else { modify_range(&mut s.attrs, sa, sb, bump); }
                }
                Act::Font(id) => {
                    let mut w = BTreeSet::new();
                    w.insert(id);
                    fb.ensure(&ctx, &w);
                    if collapsed { let mut st = s.style_at(text_len); st.font = id; s.typing = Some(st); changed = false; }
                    else { modify_range(&mut s.attrs, sa, sb, |c| c.font = id); }
                }
                Act::Color(c) => {
                    if collapsed { let mut st = s.style_at(text_len); st.color = c; s.typing = Some(st); changed = false; }
                    else { modify_range(&mut s.attrs, sa, sb, |x| x.color = c); }
                }
                Act::Highlight(c) => {
                    if collapsed { let mut st = s.style_at(text_len); st.bg = c; s.typing = Some(st); changed = false; }
                    else { modify_range(&mut s.attrs, sa, sb, |x| x.bg = c); }
                }
                Act::ClearFormat => {
                    if collapsed { s.typing = Some(CharStyle::default()); changed = false; }
                    else { modify_range(&mut s.attrs, sa, sb, |x| *x = CharStyle::default()); }
                }
                Act::Preset(p) => {
                    let sig = p.signature();
                    for (la, lb) in lines_in(&doc.notebook.flow_text, sa, sb) {
                        modify_range(&mut s.attrs, la, lb, |c| { c.size_pt = sig.size_pt; c.flags = sig.flags; c.color = sig.color; c.font = sig.font; c.bg = sig.bg; });
                    }
                    if collapsed { s.typing = None; }
                }
                Act::Bullet | Act::Number | Act::Check => {
                    let lines = lines_in(&doc.notebook.flow_text, sa, sb);
                    let chars: Vec<char> = doc.notebook.flow_text.chars().collect();
                    let kind = match a { Act::Bullet => 0, Act::Number => 1, _ => 2 };
                    // Toggle off when every selected line already has this kind of marker.
                    let line_str = |(la, lb): (usize, usize)| chars[la..lb].iter().collect::<String>();
                    let all_on = lines.iter().all(|&l| match line_prefix(&line_str(l)) {
                        Some(("• ", _)) => kind == 0,
                        Some(("N. ", _)) => kind == 1,
                        Some(("[ ] ", _)) | Some(("[x] ", _)) => kind == 2,
                        _ => false,
                    });
                    let mut delta: isize = 0;
                    for (n, &(la, lb)) in lines.iter().enumerate() {
                        let la = (la as isize + delta) as usize;
                        let lb = (lb as isize + delta) as usize;
                        let cur_line: String = doc.notebook.flow_text.chars().skip(la).take(lb - la).collect();
                        let old = line_prefix(&cur_line).map(|p| p.1).unwrap_or(0);
                        let st = s.attrs.get(la).copied().unwrap_or_default();
                        let new_prefix = if all_on { String::new() } else { match kind { 0 => "• ".to_string(), 1 => format!("{}. ", n + 1), _ => "[ ] ".to_string() } };
                        replace_range(&mut doc.notebook.flow_text, &mut s.attrs, la, la + old, &new_prefix, st);
                        delta += new_prefix.chars().count() as isize - old as isize;
                    }
                    new_sel = Some(((sa as isize + delta.max(0)).max(0) as usize, (sb as isize + delta.max(0)).max(0) as usize));
                }
                Act::Indent => {
                    let lines = lines_in(&doc.notebook.flow_text, sa, sb);
                    let mut delta = 0usize;
                    for (la, _) in lines {
                        let st = s.attrs.get(la + delta).copied().unwrap_or_default();
                        replace_range(&mut doc.notebook.flow_text, &mut s.attrs, la + delta, la + delta, "\t", st);
                        delta += 1;
                    }
                    new_sel = Some((sa + 1, sb + delta));
                }
                Act::Outdent => {
                    let lines = lines_in(&doc.notebook.flow_text, sa, sb);
                    let mut removed = 0usize;
                    for (la, _) in lines {
                        let la = la - removed.min(la);
                        let chars: Vec<char> = doc.notebook.flow_text.chars().collect();
                        let n = if chars.get(la) == Some(&'\t') { 1 } else { chars[la.min(chars.len())..].iter().take(4).take_while(|c| **c == ' ').count() };
                        if n > 0 {
                            let st = s.attrs.get(la).copied().unwrap_or_default();
                            replace_range(&mut doc.notebook.flow_text, &mut s.attrs, la, la + n, "", st);
                            removed += n;
                        }
                    }
                    new_sel = Some((sa.saturating_sub(1), sb.saturating_sub(removed)));
                }
                Act::Insert(t) => {
                    if t == "\u{1}replace_all" {
                        let opts = FindOpts { match_case: s.match_case, whole_word: s.whole_word, regex: s.use_regex };
                        match replace_matches(&mut doc.notebook.flow_text, &mut s.attrs, &s.find, &s.replace, opts) {
                            Ok(n) => {
                                let msg = if n == 1 {
                                    "Replaced 1 occurrence".to_string()
                                } else {
                                    format!("Replaced {n} occurrences")
                                };
                                app.toast = Some((msg, Instant::now()));
                            }
                            Err(e) => { app.toast = Some((format!("Pattern error: {e}"), Instant::now())); changed = false; }
                        }
                    } else if t == "\u{1}pagesetup" {
                        app.page_setup_open = true;
                        changed = false;
                    } else if t == "\u{1}toc" {
                        let toc = toc_text(&outline(&doc.notebook.flow_text, &s.attrs));
                        if toc.is_empty() {
                            app.toast = Some(("Add headings (Heading 1-6) first, then insert the table of contents".into(), Instant::now()));
                            changed = false;
                        } else {
                            let body = format!("Table of Contents\n{toc}");
                            let st = s.style_at(text_len);
                            replace_range(&mut doc.notebook.flow_text, &mut s.attrs, sa, sb, &body, st);
                            let sig = ParaStyle::Heading(1).signature();
                            modify_range(&mut s.attrs, sa, sa + 17, |c| { c.size_pt = sig.size_pt; c.flags = sig.flags; c.color = sig.color; c.font = sig.font; c.bg = sig.bg; });
                            let end = sa + char_len(&body);
                            new_sel = Some((end, end));
                        }
                    } else if let Some(dims) = t.strip_prefix("\u{1}table:") {
                        let (r, c) = dims.split_once(':').map(|(a, b)| (a.parse().unwrap_or(3), b.parse().unwrap_or(3))).unwrap_or((3, 3));
                        let flow: Vec<char> = doc.notebook.flow_text.chars().collect();
                        let lead = if sa > 0 && flow.get(sa - 1) != Some(&'\n') { "\n" } else { "" };
                        let trail = if flow.get(sb).is_some_and(|c| *c != '\n') { "\n" } else { "" };
                        let table = new_table_text(r, c);
                        let body = format!("{lead}{table}{trail}");
                        let st = s.style_at(text_len);
                        replace_range(&mut doc.notebook.flow_text, &mut s.attrs, sa, sb, &body, st);
                        let sig = ParaStyle::Table.signature();
                        let a0 = sa + lead.len();
                        modify_range(&mut s.attrs, a0, a0 + char_len(&table), |c| { c.size_pt = sig.size_pt; c.flags = sig.flags; c.color = sig.color; c.font = sig.font; c.bg = sig.bg; });
                        // Put the caret in the first header cell.
                        new_sel = Some((a0 + 2, a0 + 2));
                    } else if t == "\u{1}footnote" {
                        let n = next_footnote_number(&doc.notebook.flow_text);
                        let marker = format!("[^{n}]");
                        let st = s.style_at(text_len);
                        replace_range(&mut doc.notebook.flow_text, &mut s.attrs, sa, sb, &marker, st);
                        let end = sa + char_len(&marker);
                        let total = char_len(&doc.notebook.flow_text);
                        let def = format!("\n[^{n}]: Footnote text");
                        replace_range(&mut doc.notebook.flow_text, &mut s.attrs, total, total, &def, CharStyle::default());
                        let _ = end;
                        let from = total + char_len(&def) - char_len("Footnote text");
                        new_sel = Some((from, from + char_len("Footnote text")));
                    } else if t == "\u{1}replace_one" {
                        let ms = find_matches(&doc.notebook.flow_text, &s.find, FindOpts { match_case: s.match_case, whole_word: s.whole_word, regex: s.use_regex }).unwrap_or_default();
                        if let Some(&(ma, mb)) = ms.get(s.match_idx.min(ms.len().saturating_sub(1))) {
                            let st = s.attrs.get(ma).copied().unwrap_or_default();
                            replace_range(&mut doc.notebook.flow_text, &mut s.attrs, ma, mb, &s.replace, st);
                            let end = ma + char_len(&s.replace);
                            new_sel = Some((end, end));
                        }
                    } else {
                        let st = s.style_at(text_len);
                        replace_range(&mut doc.notebook.flow_text, &mut s.attrs, sa, sb, &t, st);
                        let end = sa + char_len(&t);
                        new_sel = Some((end, end));
                    }
                }
                _ => { changed = false; }
            }

            if changed {
                s.undo.push_back(snap);
                if s.undo.len() > 200 { s.undo.pop_front(); }
                s.redo.clear();
                touched = true;
            }
        }
        if touched {
            s.prev_text.clear();
            s.prev_text.push_str(&doc.notebook.flow_text);
            s.attrs_rev = s.attrs_rev.wrapping_add(1);
            s.attrs_dirty = true;
            doc.notebook.touch();
            doc.dirty = true;
        }
    }
    if acted && new_sel.is_none() {
        new_sel = Some(s.sel);
    }
    if let Some((a, b)) = new_sel {
        let mut st = egui::TextEdit::load_state(&ctx, edit_id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
        st.store(&ctx, edit_id);
        s.sel = (a.min(b), a.max(b));
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }

    // ---- paper
    let meta = app.open_docs[tab_idx].notebook.flow_meta;
    let (paper, ink) = paper_colors(meta.paper);
    let z = s.zoom;
    let fb = &app.font_book;
    let empty_ranges: Arc<[(usize, usize)]> = Arc::new([]);
    let find_ranges: Arc<[(usize, usize)]> = if s.find_open {
        s.find_cached(&app.open_docs[tab_idx].notebook.flow_text).unwrap_or_else(|_| Arc::clone(&empty_ranges))
    } else {
        empty_ranges
    };
    let cur_match = if find_ranges.is_empty() { usize::MAX } else { s.match_idx.min(find_ranges.len() - 1) };

    let mut jump_rect: Option<egui::Rect> = None;
    let scroll_id = egui::Id::new(("text_editor_scroll", app.open_docs[tab_idx].notebook.id));
    let scroll_prog_id = scroll_id.with("progress");
    let scroll_top_req_id = scroll_id.with("scroll_top");
    let prev_prog = ui.ctx().data(|d| d.get_temp::<(f32, bool)>(scroll_prog_id)).unwrap_or((0.0, false));
    // Thin 2 pt accent reading progress bar pinned above the paper (0 repaints at rest).
    let (prog_bar_r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 2.0), Sense::hover());
    super::motion::paint_scroll_progress(ui.painter(), prog_bar_r, prev_prog.0, accent_color());

    let scroll_out = ScrollArea::vertical()
        .id_salt(scroll_id)
        .max_height((avail_h - 4.0).max(120.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if ui.ctx().data(|d| d.get_temp::<bool>(scroll_top_req_id)).unwrap_or(false) {
                ui.ctx().data_mut(|d| d.insert_temp(scroll_top_req_id, false));
                ui.scroll_to_rect(egui::Rect::from_min_size(ui.min_rect().min, Vec2::splat(1.0)), Some(Align::TOP));
            }
        ui.vertical_centered(|ui| {
            // Page setup: paper size and margins in millimetres at 96 dpi.
            let setup = app.open_docs[tab_idx].notebook.page_setup.clone();
            let (paper_w_mm, paper_h_mm) = setup.paper_mm();
            let mm_px = 96.0 / 25.4 * z;
            let page_w = (paper_w_mm * mm_px).min(ui.available_width() - 20.0).max(320.0);
            let mg = setup.safe_margins_mm();
            let m_of = |mm: f32| ((mm * mm_px) as i32).clamp(12, i8::MAX as i32) as i8;
            let (m_top, m_right, m_bottom, m_left) = (m_of(mg[0]), m_of(mg[1]), m_of(mg[2]), m_of(mg[3]));
            let margin = m_left;
            Frame::new()
                .fill(paper)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin { left: m_left, right: m_right, top: m_top, bottom: m_bottom })
                .shadow(Shadow { offset: [0, 10], blur: 34, spread: 2, color: Color32::from_black_alpha(90) })
                .show(ui, |ui| {
                    ui.set_width((page_w - m_left as f32 - m_right as f32).max(120.0));
                    let _ = margin;
                    let has_header = !setup.header.trim().is_empty();
                    let has_footer = !setup.footer.trim().is_empty();
                    let (doc_title, today) = if has_header || has_footer {
                        (
                            app.open_docs[tab_idx].notebook.title.clone(),
                            chrono::Local::now().format("%-d %B %Y").to_string(),
                        )
                    } else {
                        (String::new(), String::new())
                    };
                    if has_header {
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(crate::engine::pagesetup::PageSetup::expand(&setup.header, 1, 1, &doc_title, &today)).size(10.0 * z.max(0.8)).color(ink.gamma_multiply(0.55)));
                        });
                        ui.add_space(6.0);
                    }
                    ui.visuals_mut().text_cursor.stroke = Stroke::new(2.0_f32, accent_color());
                    ui.visuals_mut().selection.bg_fill = Color32::from_rgba_unmultiplied(38, 166, 184, 90);
                    let attrs = &s.attrs;
                    let ranges = &find_ranges;
                    let attrs_rev = s.attrs_rev;
                    let find_sig = if s.find_open {
                        let ac = accent_color();
                        let ac_sig = ((ac.r() as u64) << 16) | ((ac.g() as u64) << 8) | (ac.b() as u64);
                        text_sig(&s.find) ^ ((s.match_case as u64) << 1) ^ ((s.whole_word as u64) << 2) ^ ((s.use_regex as u64) << 3) ^ ac_sig
                    } else {
                        0
                    };
                    let dark_mode = super::theme::is_dark();
                    let ac_col = accent_color();
                    let galley_cache = &s.cached_galley;
                    let mut layouter = |ui: &Ui, text: &str, wrap: f32| -> Arc<egui::Galley> {
                        let key = GalleyCacheKey {
                            text_sig: text_sig(text),
                            text_len: text.len(),
                            attrs_rev,
                            wrap_bits: wrap.to_bits(),
                            zoom_bits: z.to_bits(),
                            ppp_bits: ui.ctx().pixels_per_point().to_bits(),
                            font_book_rev: fb.rev,
                            font_atlas_size: ui.ctx().fonts(|f| f.font_image_size()),
                            meta_align: meta.align,
                            meta_paper: meta.paper,
                            meta_font: meta.default_font,
                            meta_size: meta.default_size_pt,
                            meta_spacing_bits: meta.line_spacing.to_bits(),
                            find_sig,
                            cur_match,
                            dark: dark_mode,
                        };
                        if let Some((cached_key, cached_g)) = galley_cache.borrow().as_ref()
                            && *cached_key == key
                        {
                            return Arc::clone(cached_g);
                        }
                        let mut job = LayoutJob::default();
                        job.wrap.max_width = wrap;
                        job.halign = match meta.align { 1 => Align::Center, 2 => Align::RIGHT, _ => Align::LEFT };
                        job.justify = meta.align == 3;
                        let mut ci = text.char_indices().peekable();
                        let mut i = 0usize;
                        let mut r_idx = 0usize;
                        if ci.peek().is_none() {
                            let fpx = px(meta.default_size_pt, z);
                            job.append("", 0.0, TextFormat { font_id: FontId::new(fpx, fb.family(meta.default_font, 0)), color: ink, line_height: Some(fpx * 1.25 * meta.line_spacing), ..Default::default() });
                        }
                        while let Some(&(b0, _)) = ci.peek() {
                            let st = attrs.get(i).copied().unwrap_or_default();
                            while r_idx < ranges.len() && ranges[r_idx].1 <= i {
                                r_idx += 1;
                            }
                            let hl = (r_idx < ranges.len() && i >= ranges[r_idx].0 && i < ranges[r_idx].1).then_some(r_idx);
                            let hl_limit = match hl {
                                Some(r) => ranges[r].1,
                                None => ranges.get(r_idx).map(|r| r.0).unwrap_or(usize::MAX),
                            };
                            let _ = ci.next();
                            let mut j = i + 1;
                            while j < hl_limit && ci.peek().is_some() && attrs.get(j).copied().unwrap_or_default() == st {
                                let _ = ci.next();
                                j += 1;
                            }
                            let b1 = ci.peek().map(|&(b, _)| b).unwrap_or(text.len());
                            let font_id = if st.font == 0 { meta.default_font } else { st.font };
                            let size_pt = if st.size_pt == 0 { meta.default_size_pt } else { st.size_pt };
                            let script = st.has(SUPER) || st.has(SUB);
                            let fpx = px(size_pt, z) * if script { 0.65 } else { 1.0 };
                            let col = if st.color == 0 { ink } else { let c = u32_rgb(st.color); Color32::from_rgb(c[0], c[1], c[2]) };
                            let mut bg = if st.bg == 0 { Color32::TRANSPARENT } else { let c = u32_rgb(st.bg); Color32::from_rgb(c[0], c[1], c[2]) };
                            if let Some(h) = hl {
                                bg = if h == cur_match { ac_col.gamma_multiply(0.38) } else { ac_col.gamma_multiply(0.18) };
                            }
                            let line = Stroke::new((fpx / 14.0).max(1.0), col);
                            let fmt = TextFormat {
                                font_id: FontId::new(fpx, fb.family(font_id, st.flags)),
                                color: col,
                                background: bg,
                                italics: st.has(ITALIC) && !fb.loaded.contains(&font_id),
                                underline: if st.has(UNDERLINE) { line } else { Stroke::NONE },
                                strikethrough: if st.has(STRIKE) { line } else { Stroke::NONE },
                                line_height: Some(px(size_pt, z) * 1.25 * meta.line_spacing),
                                extra_letter_spacing: st.spacing as f32 / 10.0 * 1.3333 * z,
                                valign: if st.has(SUPER) { Align::TOP } else if st.has(SUB) { Align::BOTTOM } else { Align::Center },
                            };
                            job.append(&text[b0..b1], 0.0, fmt);
                            i = j;
                        }
                        let g = ui.fonts(|f| f.layout_job(job));
                        *galley_cache.borrow_mut() = Some((key, Arc::clone(&g)));
                        g
                    };

                    let doc = &mut app.open_docs[tab_idx];
                    let mut out = egui::TextEdit::multiline(&mut doc.notebook.flow_text)
                        .id(edit_id)
                        .layouter(&mut layouter)
                        .desired_width(f32::INFINITY)
                        .min_size(Vec2::new(0.0, ((paper_h_mm - mg[0] - mg[2]) * mm_px).max(300.0)))
                        .lock_focus(true)
                        .frame(false)
                        .show(ui);

                    if has_footer {
                        let page_h_px = ((paper_h_mm - mg[0] - mg[2]) * mm_px).max(100.0);
                        let pages = ((out.galley.size().y / page_h_px).ceil() as usize).max(1);
                        ui.add_space(8.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(crate::engine::pagesetup::PageSetup::expand(&setup.footer, 1, pages, &doc_title, &today)).size(10.0 * z.max(0.8)).color(ink.gamma_multiply(0.55)));
                        });
                    }

                    // ---- sync attributes after typing / paste / delete
                    if out.response.changed() {
                        let now = Instant::now();
                        const MAX_TEXT_UNDO_BYTES: usize = 24 * 1024 * 1024;
                        if now.duration_since(s.last_snap).as_millis() > 700 || s.undo.is_empty() {
                            s.undo.push_back(Snapshot { text: s.prev_text.clone(), attrs: s.attrs.clone(), cursor: s.sel });
                            let mut undo_bytes: usize = s
                                .undo
                                .iter()
                                .map(|sn| sn.text.len() + sn.attrs.len() * std::mem::size_of::<CharStyle>())
                                .sum();
                            while s.undo.len() > 200 || (s.undo.len() > 4 && undo_bytes > MAX_TEXT_UNDO_BYTES) {
                                if let Some(old) = s.undo.pop_front() {
                                    undo_bytes = undo_bytes.saturating_sub(
                                        old.text.len() + old.attrs.len() * std::mem::size_of::<CharStyle>(),
                                    );
                                }
                            }
                            s.redo.clear();
                        }
                        s.last_snap = now;
                        let typing = s.typing;
                        sync_attrs(&s.prev_text, &doc.notebook.flow_text, &mut s.attrs, typing);

                        // Auto-shorthand `[] ` -> `[ ] ` and Smart Enter list continuation (O(line_len), zero full-doc Vec<char>).
                        let caret = out.cursor_range.map(|r| r.primary.ccursor.index).unwrap_or(0);
                        let byte_at = |s: &str, ch: usize| s.char_indices().nth(ch).map(|(b, _)| b).unwrap_or(s.len());
                        let caret_byte = byte_at(&doc.notebook.flow_text, caret);
                        let before_caret = &doc.notebook.flow_text[..caret_byte];
                        let line_start_byte = before_caret.rfind('\n').map(|p| p + 1).unwrap_or(0);
                        let typed_prefix = &before_caret[line_start_byte..];
                        let shorthand = matches!(typed_prefix, "[] " | "- [] " | "* [] ").then(|| match typed_prefix {
                            "- [] " => "- [ ] ",
                            "* [] " => "* [ ] ",
                            _ => "[ ] ",
                        });
                        if let Some(new_pre) = shorthand {
                            let line_start = char_len(&before_caret[..line_start_byte]);
                            let st = s.attrs.get(line_start).copied().unwrap_or_default();
                            replace_range(&mut doc.notebook.flow_text, &mut s.attrs, line_start, caret, new_pre, st);
                            let end = line_start + char_len(new_pre);
                            out.state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
                            out.state.clone().store(&ctx, edit_id);
                        } else if caret > 0 && before_caret.ends_with('\n') && char_len(&doc.notebook.flow_text) == char_len(&s.prev_text) + 1 {
                            let prev_end_byte = caret_byte - 1;
                            let prev_start_byte = doc.notebook.flow_text[..prev_end_byte].rfind('\n').map(|p| p + 1).unwrap_or(0);
                            let prev_start = char_len(&doc.notebook.flow_text[..prev_start_byte]);
                            let line = doc.notebook.flow_text[prev_start_byte..prev_end_byte].to_string();
                            if let Some((pre, plen)) = line_prefix(&line) {
                                let st = s.attrs.get(prev_start).copied().unwrap_or_default();
                                if line.chars().count() == plen {
                                    // empty list item: end the list
                                    replace_range(&mut doc.notebook.flow_text, &mut s.attrs, prev_start, caret, "", st);
                                    out.state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(prev_start))));
                                } else {
                                    let next = match pre {
                                        "N. " => { let n: u32 = line.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0); format!("{}. ", n + 1) }
                                        "[x] " => "[ ] ".to_string(),
                                        p => p.to_string(),
                                    };
                                    replace_range(&mut doc.notebook.flow_text, &mut s.attrs, caret, caret, &next, st);
                                    out.state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(caret + char_len(&next)))));
                                }
                                out.state.clone().store(&ctx, edit_id);
                            }
                        }
                        s.prev_text.clear();
                        s.prev_text.push_str(&doc.notebook.flow_text);
                        s.attrs_rev = s.attrs_rev.wrapping_add(1);
                        s.attrs_dirty = true;
                        doc.notebook.touch();
                        doc.dirty = true;
                    } else if let Some(r) = out.cursor_range {
                        let caret = r.primary.ccursor.index;
                        if caret != s.last_caret && !out.response.changed() {
                            s.typing = None;
                        }
                    }
                    if out.response.has_focus() && let Some(r) = out.cursor_range {
                        s.last_caret = r.primary.ccursor.index;
                        let (a, b) = (r.primary.ccursor.index, r.secondary.ccursor.index);
                        s.sel = (a.min(b), a.max(b));
                    }
                    if let Some((caret_c, ans)) = inline_hint {
                        let cursor_rect = out
                            .galley
                            .pos_from_ccursor(CCursor::new(caret_c))
                            .translate(out.galley_pos.to_vec2());
                        egui::Area::new(egui::Id::new(("rt_math_hint", edit_id)))
                            .order(egui::Order::Tooltip)
                            .fixed_pos(egui::Pos2::new(cursor_rect.right() + 8.0, cursor_rect.top() - 2.0))
                            .show(&ctx, |ui| {
                                super::surfaces::frame(ui, 8, super::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(
                                            RichText::new(format!("= {ans}"))
                                                .size(12.0)
                                                .strong()
                                                .family(super::theme::mono_family())
                                                .color(accent_color()),
                                        );
                                        ui.label(RichText::new("Tab").size(10.5).color(text_muted()));
                                    });
                                });
                            });
                    }

                    // ---- paint accent selection box borders around Ctrl+F matches ----
                    if !find_ranges.is_empty() {
                        let ac = accent_color();
                        let off = out.galley_pos.to_vec2();
                        for (mi, &(a, b)) in find_ranges.iter().enumerate() {
                            let ra = out.galley.pos_from_ccursor(CCursor::new(a)).translate(off);
                            let rb = out.galley.pos_from_ccursor(CCursor::new(b)).translate(off);
                            let box_r = ra.union(rb).expand(1.5);
                            let is_cur = mi == cur_match;
                            ui.painter().rect_stroke(
                                box_r,
                                CornerRadius::same(4),
                                Stroke::new(if is_cur { 2.0_f32 } else { 1.0_f32 }, if is_cur { ac } else { ac.gamma_multiply(0.7) }),
                                egui::StrokeKind::Outside,
                            );
                        }
                    }

                    // ---- jump to find match
                    if let Some((a, b)) = s.jump.take() {
                        out.state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
                        out.state.clone().store(&ctx, edit_id);
                        let r = out.galley.pos_from_ccursor(CCursor::new(a)).translate(out.galley_pos.to_vec2());
                        jump_rect = Some(r);
                    }
                });
        });
        if let Some(r) = jump_rect {
            ui.scroll_to_rect(r, Some(Align::Center));
        }

        // summary card (from Review > Summarize)
        if !app.text_summary_output.is_empty() {
            ui.add_space(12.0);
            Frame::new().fill(card_fill()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Summary").strong().color(accent_color()));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Dismiss").clicked() { app.text_summary_output.clear(); }
                    });
                });
                ui.label(&app.text_summary_output);
            });
        }
    });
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
    super::nsm::scroll_progress_bar(ui, if graphemes == 0 { 0.0 } else { (s.last_caret as f32 / graphemes.max(1) as f32).clamp(0.0, 1.0) });
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        super::surfaces::frame(ui, 16, super::surfaces::Elevation::Pill, Margin::symmetric(12, 4), |ui| {
            let words_lbl = if c.words == 1 { "word" } else { "words" };
            let dir_tag = match dir {
                notesys_text::BaseDirection::Ltr => "LTR",
                notesys_text::BaseDirection::Rtl => "RTL",
            };
            super::nsm::dynamic_text(
                ui,
                egui::Id::new(("notesys_text_word_count", doc_id_status)),
                &format!("{} {words_lbl}", c.words),
                super::nsm::DynamicTextMode::Morph,
                12.0,
                text_secondary(),
            );
            let chars_lbl = if graphemes == 1 { "character" } else { "characters" };
            let sent_lbl = if c.sentences == 1 { "sentence" } else { "sentences" };
            let para_lbl = if c.paragraphs == 1 { "paragraph" } else { "paragraphs" };
            let line = format!(
                "\u{b7}   {} {chars_lbl}   \u{b7}   {} {sent_lbl}   \u{b7}   {} {para_lbl}   \u{b7}   {}   \u{b7}   {dir_tag}",
                graphemes, c.sentences, c.paragraphs, reading_time_label(c.reading_minutes)
            );
            ui.label(RichText::new(line).size(12.0).family(super::theme::mono_family()).color(text_secondary()));
            if app.auto_ocr_silent_job.is_some() || app.saver.any_busy() {
                ui.add_space(6.0);
                super::nsm::status_ticker(
                    ui,
                    egui::Id::new(("notesys_text_status_loading", doc_id_status)),
                    &["Syncing...", "Indexing..."],
                    false,
                );
            }
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let label = format!("{:.0}%", s.zoom * 100.0);
            let z_resp = ui.add(super::widgets::LiquidSlider::new(&mut s.zoom, 0.5..=2.0).show_value(false).text(label));
            if z_resp.double_clicked() {
                s.zoom = 1.0;
            }
            ui.label(RichText::new("Zoom").size(12.0).color(text_muted()));
            // One-click Copy document text with Morphicons copy -> check feedback
            let copy_id = egui::Id::new("text_editor_copy_btn");
            let now_t = ui.ctx().input(|i| i.time);
            let copied_until = ui.ctx().data(|d| d.get_temp::<f64>(copy_id)).unwrap_or(0.0);
            let copied_active = now_t < copied_until;
            let (cp_r, cp_resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            super::morph_icons::paint_morph_icon(
                ui,
                cp_r,
                copy_id,
                "copy",
                "check",
                copied_active,
                if copied_active { accent_color() } else { text_secondary() },
                notesys_design_system::morph_icon::SpringPreset::SNAPPY,
            );
            if cp_resp.on_hover_text("Copy document text").clicked() {
                ui.ctx().copy_text(app.open_docs[tab_idx].notebook.flow_text.clone());
                ui.ctx().data_mut(|d| d.insert_temp(copy_id, now_t + 1.5));
                app.notify("Copied document text to clipboard");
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
