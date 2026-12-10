use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Utc};
use image::{ImageBuffer, Rgba};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::document::{
    AudioClip, CoverStyle, DocumentKind, Notebook, OutlineItem, Page, PaperSize, PaperTemplate,
    PaperTheme, ScrollDirection,
};
use super::library::{LibraryIndex, NotebookMeta};

/// Stored as `manifest.json` inside every `.notes` ZIP archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchiveManifest {
    pub format_version: u32,
    pub id: Uuid,
    pub title: String,
    #[serde(default)]
    pub kind: DocumentKind,
    #[serde(default = "default_ws")]
    pub workspace: String,
    pub folder_id: Option<Uuid>,
    pub cover: CoverStyle,
    pub default_size: PaperSize,
    pub default_template: PaperTemplate,
    pub default_theme: PaperTheme,
    pub scroll_direction: ScrollDirection,
    #[serde(default)]
    pub layout_mode: super::document::PageLayoutMode,
    pub favorite: bool,
    pub trashed: bool,
    pub created_at: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
    pub tags: Vec<String>,
    pub is_pdf_document: bool,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub flow_text: String,
    #[serde(default)]
    pub flow_attrs: crate::engine::richtext::AttrRuns,
    #[serde(default)]
    pub flow_meta: crate::engine::richtext::FlowMeta,
    #[serde(default)]
    pub page_setup: crate::engine::pagesetup::PageSetup,
    pub outline: Vec<OutlineItem>,
    pub audio_clips: Vec<AudioClip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_pages: Vec<crate::model::document::DeletedPage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<crate::model::layers::DocLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_layer_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_layer_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub frontmatter: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub yaml_raw: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub databases: Vec<super::document::DatabaseSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "crate::engine::wordcraft::WordDocumentData::is_default")]
    pub word_data: crate::engine::wordcraft::WordDocumentData,
    pub page_ids: Vec<Uuid>,
}

impl Default for ArchiveManifest {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            format_version: 1,
            id: Uuid::nil(),
            title: "Untitled".into(),
            kind: DocumentKind::Notebook,
            workspace: default_ws(),
            folder_id: None,
            cover: CoverStyle::Navy,
            default_size: PaperSize::A4,
            default_template: PaperTemplate::Blank,
            default_theme: PaperTheme::White,
            scroll_direction: ScrollDirection::Vertical,
            layout_mode: super::document::PageLayoutMode::Single,
            favorite: false,
            trashed: false,
            created_at: now,
            modified_at: now,
            tags: Vec::new(),
            is_pdf_document: false,
            revision: 1,
            flow_text: String::new(),
            flow_attrs: Vec::new(),
            flow_meta: Default::default(),
            page_setup: Default::default(),
            outline: Vec::new(),
            audio_clips: Vec::new(),
            deleted_pages: Vec::new(),
            layers: Vec::new(),
            active_layer_id: None,
            focus_layer_id: None,
            language: None,
            frontmatter: std::collections::BTreeMap::new(),
            yaml_raw: String::new(),
            databases: Vec::new(),
            page_icon: None,
            page_cover: None,
            page_subtitle: None,
            word_data: Default::default(),
            page_ids: Vec::new(),
        }
    }
}

fn default_ws() -> String {
    "Personal".into()
}

/// The binary files of a notebook, shared by reference: copying the map for the background saver
/// costs a pointer per file instead of the files themselves, and the saver can tell a file that has
/// not changed since its last save by identity.
#[derive(Debug, Clone, Default)]
pub struct AssetMap {
    inner: HashMap<String, std::sync::Arc<Vec<u8>>>,
    /// Optional on-disk archive path for on-demand streaming of untouched large assets (PDFs/images).
    backing_archive: Option<PathBuf>,
    /// Asset keys available inside `backing_archive` that have not yet been materialized into RAM.
    lazy_keys: std::collections::HashSet<String>,
}

impl AssetMap {
    pub fn insert(&mut self, name: String, bytes: Vec<u8>) -> Option<std::sync::Arc<Vec<u8>>> {
        self.lazy_keys.remove(&name);
        self.inner.insert(name, std::sync::Arc::new(bytes))
    }
    pub fn insert_arc(&mut self, name: String, bytes: std::sync::Arc<Vec<u8>>) -> Option<std::sync::Arc<Vec<u8>>> {
        self.lazy_keys.remove(&name);
        self.inner.insert(name, bytes)
    }
    pub fn set_backing_archive(&mut self, path: PathBuf, lazy_asset_keys: impl IntoIterator<Item = String>) {
        self.backing_archive = Some(path);
        for k in lazy_asset_keys {
            if !self.inner.contains_key(&k) {
                self.lazy_keys.insert(k);
            }
        }
    }
    /// Stream one lazy asset from the backing `.notes` archive on demand and cache it in RAM.
    pub fn materialize_lazy(&mut self, name: &str) -> Option<std::sync::Arc<Vec<u8>>> {
        if let Some(a) = self.inner.get(name) {
            return Some(std::sync::Arc::clone(a));
        }
        if !self.lazy_keys.contains(name) {
            return None;
        }
        let path = self.backing_archive.as_ref()?;
        let file = File::open(path).ok()?;
        let mut zip = ZipArchive::new(file).ok()?;
        let entry_name = format!("assets/{name}");
        let entry = zip.by_name(&entry_name).ok()?;
        const MAX_LAZY_ASSET: u64 = 512 * 1024 * 1024;
        let mut buf = Vec::with_capacity(entry.size().min(4 * 1024 * 1024) as usize);
        entry.take(MAX_LAZY_ASSET + 1).read_to_end(&mut buf).ok()?;
        if buf.len() as u64 > MAX_LAZY_ASSET {
            return None;
        }
        let arc = std::sync::Arc::new(buf);
        self.lazy_keys.remove(name);
        self.inner.insert(name.to_owned(), std::sync::Arc::clone(&arc));
        Some(arc)
    }
    /// Evict an unmodified asset from RAM back to its lazy on-disk backing archive to reclaim memory.
    pub fn evict_to_lazy(&mut self, name: &str) -> bool {
        if self.backing_archive.is_some() && self.inner.remove(name).is_some() {
            self.lazy_keys.insert(name.to_owned());
            true
        } else {
            false
        }
    }
    pub fn get(&self, name: &str) -> Option<&Vec<u8>> {
        self.inner.get(name).map(|a| a.as_ref())
    }
    pub fn get_arc(&self, name: &str) -> Option<&std::sync::Arc<Vec<u8>>> {
        self.inner.get(name)
    }
    pub fn remove(&mut self, name: &str) -> Option<std::sync::Arc<Vec<u8>>> {
        self.lazy_keys.remove(name);
        self.inner.remove(name)
    }
    pub fn contains_key(&self, name: &str) -> bool {
        self.inner.contains_key(name) || self.lazy_keys.contains(name)
    }
    pub fn len(&self) -> usize {
        self.inner.len() + self.lazy_keys.len()
    }
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty() && self.lazy_keys.is_empty()
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.inner.keys()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Vec<u8>)> {
        self.inner.iter().map(|(k, v)| (k, v.as_ref()))
    }
}

impl std::ops::Index<&str> for AssetMap {
    type Output = Vec<u8>;
    fn index(&self, name: &str) -> &Vec<u8> {
        &self.inner[name]
    }
}

impl Extend<(String, Vec<u8>)> for AssetMap {
    fn extend<T: IntoIterator<Item = (String, Vec<u8>)>>(&mut self, iter: T) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl FromIterator<(String, Vec<u8>)> for AssetMap {
    fn from_iter<T: IntoIterator<Item = (String, Vec<u8>)>>(iter: T) -> Self {
        let mut m = AssetMap::default();
        m.extend(iter);
        m
    }
}

impl IntoIterator for AssetMap {
    type Item = (String, Vec<u8>);
    type IntoIter = std::vec::IntoIter<(String, Vec<u8>)>;
    fn into_iter(self) -> Self::IntoIter {
        self.inner.into_iter().map(|(k, v)| (k, std::sync::Arc::try_unwrap(v).unwrap_or_else(|a| (*a).clone()))).collect::<Vec<_>>().into_iter()
    }
}

impl<'a> IntoIterator for &'a AssetMap {
    type Item = (&'a String, &'a Vec<u8>);
    type IntoIter = std::iter::Map<std::collections::hash_map::Iter<'a, String, std::sync::Arc<Vec<u8>>>, fn((&'a String, &'a std::sync::Arc<Vec<u8>>)) -> (&'a String, &'a Vec<u8>)>;
    fn into_iter(self) -> Self::IntoIter {
        fn deref<'a>((k, v): (&'a String, &'a std::sync::Arc<Vec<u8>>)) -> (&'a String, &'a Vec<u8>) {
            (k, v.as_ref())
        }
        self.inner.iter().map(deref as fn(_) -> _)
    }
}

/// Binary assets belonging to an open notebook (images, source.pdf, audio .wav).
#[derive(Debug, Clone, Default)]
pub struct NotebookAssets {
    /// Key is the filename inside `assets/`, e.g. `img_<uuid>.png`, `source.pdf`, `audio_<uuid>.wav`.
    pub files: AssetMap,
}

type AppDataDirCache = OnceLock<Mutex<Option<(Option<std::ffi::OsString>, PathBuf)>>>;

/// Where NoteSys keeps everything of the user's: `Documents\NoteSys` (notebooks, the library,
/// brushes, the profile). `NOTESYS_DATA_DIR` overrides it (portable installs, tests).
pub fn app_data_dir() -> PathBuf {
    static CACHE: AppDataDirCache = OnceLock::new();
    let env_val = std::env::var_os("NOTESYS_DATA_DIR");
    let mutex = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(g) = mutex.lock()
        && let Some((cached_env, cached_dir)) = g.as_ref()
        && *cached_env == env_val
    {
        return cached_dir.clone();
    }

    let local_base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let local = local_base.join("NoteSys");
    // One-time migration: the app was previously named FolioNotes and kept its data there.
    let legacy = local_base.join("FolioNotes");
    if !local.exists() && legacy.is_dir() {
        let _ = fs::rename(&legacy, &local);
    }
    let dir = match env_val.as_ref() {
        Some(p) => PathBuf::from(p),
        None => dirs::document_dir().map(|d| d.join("NoteSys")).unwrap_or_else(|| local.clone()),
    };
    // Older versions kept the library in the local app-data folder: copy it over once, leaving the
    // original untouched as a backup.
    if dir != local && !dir.join("library_index.json").exists() && local.join("library_index.json").exists() {
        let _ = copy_dir_all(&local, &dir);
    }
    let _ = fs::create_dir_all(dir.join("notebooks"));
    if let Ok(mut g) = mutex.lock() {
        *g = Some((env_val, dir.clone()));
    }
    dir
}

fn copy_dir_all(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else if !target.exists() {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn library_index_path() -> PathBuf {
    app_data_dir().join("library_index.json")
}

/// The extension of NoteSys' own note files.
pub const NATIVE_EXT: &str = "notesysnote";

/// Whether `path` is a `.notesysnote` file (it is then written in that container, not as a ZIP).
pub fn is_nsn_path(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(NATIVE_EXT))
}

/// Where a notebook lives: `<id>.notesysnote`, or the older `<id>.notes` ZIP while it has not been
/// converted yet (password-protected notebooks stay in the old form until unlocked).
pub fn notebook_archive_path(id: Uuid) -> PathBuf {
    let dir = app_data_dir().join("notebooks");
    let native = dir.join(format!("{id}.{NATIVE_EXT}"));
    if native.exists() {
        return native;
    }
    let legacy = dir.join(format!("{id}.notes"));
    if legacy.exists() { legacy } else { native }
}

/// Encode a notebook as a complete `.notesysnote` file in memory.
pub fn encode_notesysnote(nb: &Notebook, assets: &NotebookAssets) -> Result<Vec<u8>, String> {
    let mut w = super::nsn::NsnWriter::new(Vec::new())?;
    write_entries(&mut NsnSink(&mut w), Path::new(""), nb, &assets.files, None, None, None)?;
    w.finish()
}

/// Decode `.notesysnote` bytes. Fails cleanly on a foreign, truncated or altered file.
pub fn decode_notesysnote(bytes: &[u8]) -> Result<(Notebook, NotebookAssets), String> {
    if !super::nsn::has_magic(bytes) {
        return Err("This is not a NoteSys note (the file does not start with NSYSNOTE).".into());
    }
    load_from_bytes(bytes.to_vec())
}

/// Write `bytes` to `path` through a temporary file in the same folder, flushed to disk and then
/// renamed over the target, so a crash leaves either the old file or the new one, never half of one.
pub fn write_file_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomically(path, bytes)
}


/// Summary returned by [`compact_all_notebooks`] / [`compact_all_notebooks_in`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CompactLibraryReport {
    pub files_compacted: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// Re-encode every unlocked `.notesysnote` in the user's notebooks folder into the latest
/// ultra-compact format (planar binary ink, deduplicated assets, best-of LZX/Deflate-9, RGB cover).
/// Replaces a file only when read-back verification succeeds and the new file is smaller.
pub fn compact_all_notebooks() -> CompactLibraryReport {
    compact_all_notebooks_in(&app_data_dir().join("notebooks"))
}

pub fn compact_all_notebooks_in(dir: &Path) -> CompactLibraryReport {
    let mut report = CompactLibraryReport::default();
    let Ok(entries) = fs::read_dir(dir) else {
        return report;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_nsn_path(&path) || super::lock::is_locked_file(&path) {
            continue;
        }
        let before = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if before == 0 {
            continue;
        }
        let Ok((nb, assets)) = load_notes_archive(&path) else {
            continue;
        };
        let Ok(tmp) = tempfile::NamedTempFile::new_in(dir) else {
            continue;
        };
        let tmp_path = tmp.path().with_extension(NATIVE_EXT);
        drop(tmp);
        let save_ok = save_notes_archive(&tmp_path, &nb, &assets).is_ok();
        let after = fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(u64::MAX);
        if save_ok
            && after < before
            && load_notes_archive(&tmp_path).is_ok_and(|(back, _)| back.pages.len() == nb.pages.len())
            && fs::rename(&tmp_path, &path).is_ok()
        {
            report.files_compacted += 1;
            report.bytes_before = report.bytes_before.saturating_add(before);
            report.bytes_after = report.bytes_after.saturating_add(after);
        } else {
            let _ = fs::remove_file(&tmp_path);
        }
    }
    report
}

/// Convert every unlocked `.notes` ZIP in the notebooks folder to `.notesysnote`, once. The old file is
/// moved to `notebooks/legacy/` after the new one has been read back and checked. Returns how many
/// were converted.
pub fn migrate_legacy_notebooks() -> usize {
    migrate_legacy_notebooks_in(&app_data_dir().join("notebooks"))
}

pub fn migrate_legacy_notebooks_in(dir: &Path) -> usize {
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    let mut done = 0;
    for e in rd.filter_map(|e| e.ok()) {
        let old = e.path();
        if old.extension().is_none_or(|x| !x.eq_ignore_ascii_case("notes")) || super::lock::is_locked_file(&old) {
            continue;
        }
        let new = old.with_extension(NATIVE_EXT);
        if new.exists() {
            continue;
        }
        let Ok((nb, assets)) = load_notes_archive(&old) else { continue };
        let Ok(bytes) = encode_notesysnote(&nb, &assets) else { continue };
        // Only replace the old file once the new one reads back with the same pages.
        let Ok((back, _)) = decode_notesysnote(&bytes) else { continue };
        if back.pages.len() != nb.pages.len() || back.id != nb.id || write_atomically(&new, &bytes).is_err() {
            continue;
        }
        let legacy = dir.join("legacy");
        if fs::create_dir_all(&legacy).is_ok() && fs::rename(&old, legacy.join(old.file_name().unwrap_or_default())).is_ok() {
            done += 1;
        }
    }
    done
}

pub fn load_library_index() -> LibraryIndex {
    let path = library_index_path();
    if let Ok(data) = fs::read_to_string(&path)
        && let Ok(idx) = serde_json::from_str::<LibraryIndex>(&data)
    {
        return idx;
    }
    let idx = LibraryIndex::seed_defaults();
    let _ = save_library_index(&idx);
    idx
}

pub fn save_library_index(index: &LibraryIndex) -> Result<(), String> {
    save_library_index_to(&library_index_path(), index)
}

pub fn save_library_index_to(path: &Path, index: &LibraryIndex) -> Result<(), String> {
    let path = path.to_path_buf();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    tmp.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn build_notebook_meta(nb: &Notebook, file_size_bytes: u64) -> NotebookMeta {
    let locked = super::lock::is_protected(&notebook_archive_path(nb.id));
    let mut bookmarked_pages = Vec::new();
    let mut corpus = String::new();
    if !nb.flow_text.is_empty() {
        corpus.push_str(&nb.flow_text);
        corpus.push('\n');
    }
    let property_tags = nb.frontmatter.get("tags").into_iter().flat_map(|value| value.split([',', ' ']));
    for tag in nb.tags.iter().map(String::as_str).chain(property_tags) {
        let tag = tag.trim().trim_start_matches('#');
        if !tag.is_empty() {
            corpus.push_str(" #");
            corpus.push_str(tag);
        }
    }
    corpus.push('\n');
    for (idx, p) in nb.pages.iter().enumerate() {
        if p.bookmarked {
            bookmarked_pages.push(idx);
        }
        let text = p.searchable_text();
        if !text.is_empty() {
            corpus.push_str(&text);
            corpus.push(' ');
        }
    }
    for body in nb.databases.iter().flat_map(|database| database.rows.iter().map(|row| &row.body)) {
        corpus.push('\n');
        corpus.push_str(body);
    }
    NotebookMeta {
        id: nb.id,
        title: nb.title.clone(),
        kind: nb.kind,
        workspace: nb.workspace.clone(),
        folder_id: nb.folder_id,
        cover: nb.cover,
        default_size: nb.default_size,
        default_template: nb.default_template,
        default_theme: nb.default_theme,
        page_count: nb.pages.len(),
        bookmarked_pages,
        favorite: nb.favorite,
        trashed: nb.trashed,
        is_pdf_document: nb.is_pdf_document,
        created_at: nb.created_at,
        modified_at: nb.modified_at,
        file_size_bytes,
        tags: nb.tags.clone(),
        // The library index is plaintext on disk: a locked notebook contributes no text to it.
        search_corpus: if locked { String::new() } else { corpus },
        locked,
        pos: None,
    }
}

/// Test hook: a save of this exact path fails part-way through (after the first page).
#[cfg(test)]
pub(crate) static INJECT_FAILURE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashSet::new()));

/// Save a notebook and all embedded assets into a self-contained `.notes` ZIP file.
pub fn save_notes_archive(
    path: &Path,
    nb: &Notebook,
    assets: &NotebookAssets,
) -> Result<u64, String> {
    write_archive(path, nb, &assets.files, false, None, None)
}

/// As [`save_notes_archive`], but entries that did not change since the file on disk was written
/// (pages, their thumbnails, images, the source PDF) are copied across still compressed instead of
/// being serialized, rendered and deflated again. `known` is the asset map as of the previous save,
/// letting unchanged files be recognised by identity without hashing them. The result is the same
/// file format; a locked notebook is simply rewritten in full.
pub fn save_notes_archive_incremental(
    path: &Path,
    nb: &Notebook,
    assets: &AssetMap,
    known: Option<&AssetMap>,
) -> Result<u64, String> {
    write_archive(path, nb, assets, true, known, None)
}

/// Same as [`save_notes_archive_incremental`], also using `known_pages` to skip JSON serialization
/// and CRC32 hashing of unmodified pages via O(1)/pointer equality checks.
pub fn save_notes_archive_incremental_with_pages(
    path: &Path,
    nb: &Notebook,
    assets: &AssetMap,
    known: Option<&AssetMap>,
    known_pages: Option<&HashMap<Uuid, Page>>,
) -> Result<u64, String> {
    write_archive(path, nb, assets, true, known, known_pages)
}

fn is_already_compressed(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".pdf", ".mp3", ".ogg", ".m4a", ".zip", ".notes"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn page_structurally_equal(a: &Page, b: &Page) -> bool {
    if a.id != b.id
        || a.width_mm != b.width_mm
        || a.height_mm != b.height_mm
        || a.rotation_deg != b.rotation_deg
        || a.template != b.template
        || a.theme != b.theme
        || a.bookmarked != b.bookmarked
        || a.pdf_page_index != b.pdf_page_index
        || a.pdf_asset != b.pdf_asset
        || a.background_asset != b.background_asset
        || a.margin_fill != b.margin_fill
        || a.scale.real_units_per_mm.to_bits() != b.scale.real_units_per_mm.to_bits()
        || a.dirty_gen != b.dirty_gen
        || a.ink_rev != b.ink_rev
        || a.shape_rev != b.shape_rev
        || a.strokes.len() != b.strokes.len()
        || a.shapes.len() != b.shapes.len()
        || a.text_boxes.len() != b.text_boxes.len()
        || a.images.len() != b.images.len()
        || a.tape_strips.len() != b.tape_strips.len()
        || a.connector_links.len() != b.connector_links.len()
        || a.math_results.len() != b.math_results.len()
        || a.sticky_notes.len() != b.sticky_notes.len()
        || a.recognized_ink.len() != b.recognized_ink.len()
        || a.ocr_spans.len() != b.ocr_spans.len()
        || a.text_markups.len() != b.text_markups.len()
        || a.pdf_text_overrides.len() != b.pdf_text_overrides.len()
        || a.hyperlinks.len() != b.hyperlinks.len()
        || a.scale_viewports.len() != b.scale_viewports.len()
        || a.measurements.len() != b.measurements.len()
        || a.watermarks.len() != b.watermarks.len()
        || a.redactions.len() != b.redactions.len()
    {
        return false;
    }
    if !std::sync::Arc::ptr_eq(&a.pdf_text_spans, &b.pdf_text_spans) {
        return false;
    }
    if !std::sync::Arc::ptr_eq(&a.pdf_links, &b.pdf_links) {
        return false;
    }
    for (sa, sb) in a.strokes.iter().zip(&b.strokes) {
        if sa.id != sb.id
            || sa.tool != sb.tool
            || sa.color != sb.color
            || sa.base_width_mm != sb.base_width_mm
            || sa.z_layer != sb.z_layer
            || sa.pencil_grade != sb.pencil_grade
            || sa.brush != sb.brush
            || sa.audio_clip_id != sb.audio_clip_id
            || sa.audio_offset_ms != sb.audio_offset_ms
            || sa.group_id != sb.group_id
            || sa.layer_id != sb.layer_id
            || !std::sync::Arc::ptr_eq(&sa.samples, &sb.samples)
        {
            return false;
        }
    }
    a.blocks.is_empty()
        && b.blocks.is_empty()
        && a.shapes.is_empty()
        && a.text_boxes.is_empty()
        && a.images.is_empty()
        && a.tape_strips.is_empty()
        && a.connector_links.is_empty()
        && a.math_results.is_empty()
        && a.sticky_notes.is_empty()
        && a.recognized_ink.is_empty()
        && a.ocr_spans.is_empty()
        && a.text_markups.is_empty()
        && a.pdf_text_overrides.is_empty()
        && a.hyperlinks.is_empty()
        && a.scale_viewports.is_empty()
        && a.measurements.is_empty()
        && a.watermarks.is_empty()
        && a.redactions.is_empty()
}

/// The entries of the archive already on disk, for copying them across unchanged.
struct PrevArchive {
    zip: ZipArchive<File>,
    /// name -> (crc32 of the content, content length, position in the archive)
    index: HashMap<String, (u32, u64, usize)>,
}

impl PrevArchive {
    fn open(path: &Path) -> Option<Self> {
        let mut zip = ZipArchive::new(File::open(path).ok()?).ok()?;
        let mut index = HashMap::with_capacity(zip.len());
        for i in 0..zip.len() {
            let e = zip.by_index_raw(i).ok()?;
            index.insert(e.name().to_string(), (e.crc32(), e.size(), i));
        }
        Some(Self { zip, index })
    }

    fn same(&self, name: &str, crc: u32, len: u64) -> bool {
        self.index.get(name).is_some_and(|(c, l, _)| *c == crc && *l == len)
    }

    fn len_of(&self, name: &str) -> Option<u64> {
        self.index.get(name).map(|e| e.1)
    }

    /// Copy `name` across without decompressing it. `Ok(false)` when the old file has no such entry.
    fn copy<W: Write + std::io::Seek>(&mut self, name: &str, out: &mut ZipWriter<W>) -> Result<bool, String> {
        let Some(&(_, _, i)) = self.index.get(name) else { return Ok(false) };
        let entry = self.zip.by_index_raw(i).map_err(|e| e.to_string())?;
        out.raw_copy_file(entry).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

/// What the notebook is being written into: a ZIP (`.notes`) or a `.notesysnote` container.
trait EntrySink {
    fn is_nsn(&self) -> bool { false }
    fn put(&mut self, name: &str, data: &[u8], compress: bool) -> Result<(), String>;
    /// Copy `name` from the previous file unchanged. `Ok(false)` when it cannot be (no such entry, or
    /// the previous file is in the other format).
    fn copy_prev(&mut self, prev: &mut Prev, name: &str) -> Result<bool, String>;
}

struct ZipSink<'a, W: Write + std::io::Seek>(&'a mut ZipWriter<W>);

impl<W: Write + std::io::Seek> EntrySink for ZipSink<'_, W> {
    fn put(&mut self, name: &str, data: &[u8], compress: bool) -> Result<(), String> {
        let m = if compress { CompressionMethod::Deflated } else { CompressionMethod::Stored };
        self.0.start_file(name, SimpleFileOptions::default().compression_method(m)).map_err(|e| e.to_string())?;
        self.0.write_all(data).map_err(|e| e.to_string())
    }
    fn copy_prev(&mut self, prev: &mut Prev, name: &str) -> Result<bool, String> {
        match prev {
            Prev::Zip(p) => p.copy(name, self.0),
            Prev::Nsn(_) => Ok(false),
        }
    }
}

struct NsnSink<'a, W: Write>(&'a mut super::nsn::NsnWriter<W>);

impl<W: Write> EntrySink for NsnSink<'_, W> {
    fn is_nsn(&self) -> bool { true }
    fn put(&mut self, name: &str, data: &[u8], compress: bool) -> Result<(), String> {
        self.0.put(name, data, compress)
    }
    fn copy_prev(&mut self, prev: &mut Prev, name: &str) -> Result<bool, String> {
        match prev {
            Prev::Nsn(p) => match p.raw(name) {
                Some(raw) => self.0.put_raw(name, &raw).map(|_| true),
                None => Ok(false),
            },
            Prev::Zip(_) => Ok(false),
        }
    }
}

/// The previous save of the same file, in whichever format it is in.
enum Prev {
    Zip(PrevArchive),
    Nsn(super::nsn::NsnPrev),
}

impl Prev {
    /// Only a previous file in the format being written is useful.
    fn open(path: &Path, writing_nsn: bool) -> Option<Prev> {
        let mut magic = [0u8; 8];
        File::open(path).ok()?.read_exact(&mut magic).ok()?;
        let is_nsn = super::nsn::has_magic(&magic);
        match (is_nsn, writing_nsn) {
            (true, true) => super::nsn::NsnPrev::open(path).map(Prev::Nsn),
            (false, false) => PrevArchive::open(path).map(Prev::Zip),
            _ => None,
        }
    }
    fn same(&self, name: &str, crc: u32, len: u64) -> bool {
        match self {
            Prev::Zip(p) => p.same(name, crc, len),
            Prev::Nsn(p) => p.fingerprint(name) == Some((crc, len)),
        }
    }
    fn len_of(&self, name: &str) -> Option<u64> {
        match self {
            Prev::Zip(p) => p.len_of(name),
            Prev::Nsn(p) => p.fingerprint(name).map(|f| f.1),
        }
    }
}

fn write_entries(
    sink: &mut dyn EntrySink,
    #[allow(unused_variables)] path: &Path,
    nb: &Notebook,
    assets: &AssetMap,
    mut prev: Option<&mut Prev>,
    known: Option<&AssetMap>,
    known_pages: Option<&HashMap<Uuid, Page>>,
) -> Result<(), String> {

    let compact_nsn = sink.is_nsn();
    let binary_ink = compact_nsn && nb.pages.iter().any(|page| !page.strokes.is_empty());
    let manifest = ArchiveManifest {
        // Readers before binary ink support must reject this archive instead of opening empty strokes.
        format_version: if binary_ink { 2 } else { 1 },
        id: nb.id,
        title: nb.title.clone(),
        kind: nb.kind,
        workspace: nb.workspace.clone(),
        folder_id: nb.folder_id,
        cover: nb.cover,
        default_size: nb.default_size,
        default_template: nb.default_template,
        default_theme: nb.default_theme,
        scroll_direction: nb.scroll_direction,
        layout_mode: nb.layout_mode,
        favorite: nb.favorite,
        trashed: nb.trashed,
        created_at: nb.created_at,
        modified_at: nb.modified_at,
        tags: nb.tags.clone(),
        is_pdf_document: nb.is_pdf_document,
        revision: nb.revision,
        flow_text: nb.flow_text.clone(),
        flow_attrs: nb.flow_attrs.clone(),
        flow_meta: nb.flow_meta,
        page_setup: nb.page_setup.clone(),
        outline: nb.outline.clone(),
        audio_clips: nb.audio_clips.clone(),
        deleted_pages: nb.deleted_pages.clone(),
        layers: nb.layers.clone(),
        active_layer_id: nb.active_layer_id,
        focus_layer_id: nb.focus_layer_id,
        language: nb.language.clone(),
        frontmatter: nb.frontmatter.clone(),
        yaml_raw: nb.yaml_raw.clone(),
        databases: nb.databases.clone(),
        page_icon: nb.page_icon.clone(),
        page_cover: nb.page_cover.clone(),
        page_subtitle: nb.page_subtitle.clone(),
        word_data: nb.word_data.clone(),
        page_ids: nb.pages.iter().map(|p| p.id).collect(),
    };

    let manifest_bytes = if compact_nsn {
        serde_json::to_vec(&manifest).map_err(|e| e.to_string())?
    } else {
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?
    };
    sink.put("manifest.json", &manifest_bytes, true)?;

    let empty_samples: std::sync::Arc<Vec<super::ink::StrokeSample>> = std::sync::Arc::new(Vec::new());
    for (page_idx, page) in nb.pages.iter().enumerate() {
        #[cfg(test)]
        if page_idx == 1 && INJECT_FAILURE.lock().is_ok_and(|g| g.contains(path)) {
            return Err("injected disk error".into());
        }
        let entry_name = format!("pages/{}.json", page.id);
        let ink_name = format!("pages/{}.ink", page.id);
        let thumb_name = format!("thumbnails/{}.png", page.id);
        let need_ink = compact_nsn && !page.strokes.is_empty();
        // Compact .notesysnote embeds only page 0's cover thumbnail; .notes keeps every page thumbnail
        // for <=40-page notebooks and page 0 only for large notebooks so saves stay instant.
        let need_thumb = page_idx == 0 || (!compact_nsn && nb.pages.len() <= 40);

        let structurally_same = prev.is_some()
            && known_pages
                .and_then(|m| m.get(&page.id))
                .is_some_and(|old| page_structurally_equal(old, page))
            && (!need_ink || prev.as_deref().is_some_and(|p| p.len_of(&ink_name).is_some()));

        let mut have_thumb = !need_thumb;
        if structurally_same
            && let Some(p) = prev.as_deref_mut()
            && sink.copy_prev(p, &entry_name)?
        {
            if need_ink {
                let _ = sink.copy_prev(p, &ink_name)?;
            }
            if need_thumb {
                have_thumb = sink.copy_prev(p, &thumb_name)?;
            }
        } else {
            let page_bytes = if need_ink {
                let mut light = page.clone();
                for s in &mut light.strokes {
                    s.samples = empty_samples.clone();
                }
                serde_json::to_vec(&light).map_err(|e| e.to_string())?
            } else {
                serde_json::to_vec(page).map_err(|e| e.to_string())?
            };
            let unchanged = prev.as_deref().is_some_and(|p| {
                p.same(&entry_name, crc32fast::hash(&page_bytes), page_bytes.len() as u64)
            });
            if unchanged && let Some(p) = prev.as_deref_mut() {
                sink.copy_prev(p, &entry_name)?;
                if need_thumb && !need_ink {
                    have_thumb = sink.copy_prev(p, &thumb_name)?;
                }
            } else {
                sink.put(&entry_name, &page_bytes, true)?;
            }
            if need_ink {
                let ink_bytes = super::nsn::encode_page_ink(&page.strokes);
                let ink_same = prev.as_deref().is_some_and(|p| {
                    p.same(&ink_name, crc32fast::hash(&ink_bytes), ink_bytes.len() as u64)
                });
                if ink_same && let Some(p) = prev.as_deref_mut() {
                    sink.copy_prev(p, &ink_name)?;
                    if unchanged && need_thumb {
                        have_thumb = sink.copy_prev(p, &thumb_name)?;
                    }
                } else {
                    sink.put(&ink_name, &ink_bytes, true)?;
                }
            }
        }
        if have_thumb {
            continue;
        }
        // Middle-ground cover strategy: use full high-fidelity PDF preview when page 0 has a PDF,
        // embedded images, or text boxes (borrowing ONLY page-0 assets — zero AssetMap clone!),
        // and use the fast native thumbnail renderer for pure-ink/blank pages.
        let thumb = if page_idx == 0 && (page.pdf_page_index.is_some() || !page.images.is_empty() || !page.text_boxes.is_empty()) {
            let mut fast_pdf_thumb: Option<Result<Vec<u8>, String>> = None;
            if let Some(pdf_idx) = page.pdf_page_index {
                let pdf_key = page.pdf_asset.as_deref().unwrap_or("source.pdf");
                if let Some(arc) = assets.get_arc(pdf_key)
                    && ((page.strokes.is_empty() && page.images.is_empty() && page.text_boxes.is_empty())
                        || arc.len() > 4 * 1024 * 1024)
                {
                    fast_pdf_thumb = Some(crate::engine::pdf_io::render_pdf_asset_thumb_png(
                        std::sync::Arc::clone(arc),
                        pdf_idx,
                        280,
                    ));
                }
            }
            if let Some(res) = fast_pdf_thumb {
                res.or_else(|_| render_page_thumbnail_png(page, 220))
            } else {
                let mut page0_assets = NotebookAssets::default();
                if page.pdf_page_index.is_some() {
                    let pdf_key = page.pdf_asset.as_deref().unwrap_or("source.pdf");
                    if let Some(arc) = assets.get_arc(pdf_key) {
                        page0_assets.files.insert_arc(pdf_key.to_owned(), std::sync::Arc::clone(arc));
                    }
                }
                if let Some(bg_key) = page.background_asset.as_deref()
                    && let Some(arc) = assets.get_arc(bg_key)
                {
                    page0_assets.files.insert_arc(bg_key.to_owned(), std::sync::Arc::clone(arc));
                }
                for im in &page.images {
                    if let Some(arc) = assets.get_arc(&im.asset_name) {
                        page0_assets.files.insert_arc(im.asset_name.clone(), std::sync::Arc::clone(arc));
                    }
                }
                crate::engine::pdf_io::render_page_preview_png(nb, &page0_assets, 0, 280)
                    .or_else(|_| render_page_thumbnail_png(page, 220))
            }
        } else {
            render_page_thumbnail_png(page, 220)
        };
        if let Ok(png_bytes) = thumb {
            sink.put(&thumb_name, &png_bytes, false)?;
        }
    }

    // Brushes used by this notebook's strokes travel inside the file.
    let mut used: Vec<Uuid> = nb.pages.iter().flat_map(|p| p.strokes.iter().filter_map(|s| s.brush)).collect();
    used.sort();
    used.dedup();
    for id in used {
        if let Some(brush) = super::brushes::get(id)
            && let Ok(files) = super::brushes::to_files(&brush)
        {
            for (fname, bytes) in files {
                sink.put(&format!("brushes/{id}/{fname}"), &bytes, !is_already_compressed(fname))?;
            }
        }
    }

    for (name, arc) in assets.inner.iter() {
        let entry_name = format!("assets/{name}");
        let bytes: &Vec<u8> = arc;
        let reuse = match prev.as_deref() {
            Some(p) => {
                let same_object = known.and_then(|k| k.get_arc(name)).is_some_and(|k| std::sync::Arc::ptr_eq(k, arc)) && p.len_of(&entry_name) == Some(bytes.len() as u64);
                same_object || p.same(&entry_name, crc32fast::hash(bytes), bytes.len() as u64)
            }
            None => false,
        };
        if reuse && let Some(p) = prev.as_deref_mut() && sink.copy_prev(p, &entry_name)? {
            continue;
        }
        let try_compress = !is_already_compressed(name)
            || (compact_nsn && name.to_ascii_lowercase().ends_with(".pdf") && bytes.len() <= 8 * 1024 * 1024);
        sink.put(&entry_name, bytes, try_compress)?;
    }
    Ok(())
}

fn write_archive(
    path: &Path,
    nb: &Notebook,
    assets: &AssetMap,
    incremental: bool,
    known: Option<&AssetMap>,
    known_pages: Option<&HashMap<Uuid, Page>>,
) -> Result<u64, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let locked = super::lock::is_locked_file(path) || super::lock::key_for(path).is_some();
    let nsn = is_nsn_path(path);
    let mut prev = if incremental && !locked { Prev::open(path, nsn) } else { None };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;

    if locked && let Some(key) = super::lock::key_for(path) {
        // Locked notebook: build the file in memory and write the sealed bytes once to disk.
        let plain = if nsn {
            let mut w = super::nsn::NsnWriter::new_default(Vec::with_capacity(64 * 1024))?;
            write_entries(&mut NsnSink(&mut w), path, nb, assets, prev.as_mut(), known, known_pages)?;
            w.finish()?
        } else {
            let mut cursor = Cursor::new(Vec::with_capacity(64 * 1024));
            {
                let mut zip = ZipWriter::new(&mut cursor);
                write_entries(&mut ZipSink(&mut zip), path, nb, assets, prev.as_mut(), known, known_pages)?;
                zip.finish().map_err(|e| e.to_string())?;
            }
            cursor.into_inner()
        };
        drop(prev);
        let sealed = super::lock::seal(&plain, &key)?;
        tmp.write_all(&sealed).map_err(|e| e.to_string())?;
    } else {
        let bw = BufWriter::with_capacity(64 * 1024, tmp.as_file_mut().try_clone().map_err(|e| e.to_string())?);
        if nsn {
            let mut w = super::nsn::NsnWriter::new_default(bw)?;
            write_entries(&mut NsnSink(&mut w), path, nb, assets, prev.as_mut(), known, known_pages)?;
            let mut bw = w.finish()?;
            bw.flush().map_err(|e| e.to_string())?;
        } else {
            let mut zip = ZipWriter::new(bw);
            write_entries(&mut ZipSink(&mut zip), path, nb, assets, prev.as_mut(), known, known_pages)?;
            let mut bw = zip.finish().map_err(|e| e.to_string())?;
            bw.flush().map_err(|e| e.to_string())?;
        }
        drop(prev);
    }

    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    if incremental && !locked
        && let Err(error) = super::recovery::capture(path, chrono::Utc::now())
    {
        eprintln!("Could not keep a recovery snapshot: {error}");
    }
    tmp.persist(path).map_err(|e| e.to_string())?;
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    Ok(size)
}

/// Load a notebook and its binary assets from a `.notes` / `.notesysnote` archive.
pub fn load_notes_archive(path: &Path) -> Result<(Notebook, NotebookAssets), String> {
    let never = std::sync::atomic::AtomicBool::new(false);
    load_notes_archive_cancellable(path, &never)
}

/// Cancellable full notebook load: checks `cancel` during SHA-256 verification, page decoding,
/// and asset loading so cancelled opens stop worker CPU/RAM work immediately.
pub fn load_notes_archive_cancellable(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(Notebook, NotebookAssets), String> {
    load_notes_archive_skip_assets_cancellable(path, cancel, None)
}

/// Cancellable archive load that skips decoding assets already in `skip_assets`
/// (used during background hydration so large `source.pdf` payloads are not read twice).
pub fn load_notes_pages_only_cancellable(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    skip_assets: &std::collections::HashSet<String>,
) -> Result<(Notebook, NotebookAssets), String> {
    load_notes_archive_skip_assets_cancellable(path, cancel, Some(skip_assets))
}

fn load_notes_archive_skip_assets_cancellable(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    skip_assets: Option<&std::collections::HashSet<String>>,
) -> Result<(Notebook, NotebookAssets), String> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(super::nsn::ERR_CANCELLED.into());
    }
    if super::lock::is_locked_file(path) {
        let key = super::lock::key_for(path).ok_or_else(|| super::lock::ERR_LOCKED.to_string())?;
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(super::nsn::ERR_CANCELLED.into());
        }
        let plain = super::lock::open_with_key(&bytes, &key)?;
        return load_from_bytes_cancellable(plain, cancel, skip_assets);
    }
    load_from_file_cancellable(path, cancel, skip_assets)
}

/// Explicit authoritative document-open lifecycle states (P0.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OpenStage {
    Queued = 0,
    Reading = 1,
    Validating = 2,
    Initializing = 3,
    Ready = 4,
    Failed = 5,
    Cancelled = 6,
}

impl OpenStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Reading => "reading",
            Self::Validating => "validating",
            Self::Initializing => "initializing",
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Queued,
            1 => Self::Reading,
            2 => Self::Validating,
            3 => Self::Initializing,
            4 => Self::Ready,
            5 => Self::Failed,
            _ => Self::Cancelled,
        }
    }

    pub const fn is_legal_transition(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Queued, Self::Reading | Self::Failed | Self::Cancelled)
                | (Self::Reading, Self::Validating | Self::Failed | Self::Cancelled)
                | (Self::Validating, Self::Initializing | Self::Failed | Self::Cancelled)
                | (Self::Initializing, Self::Ready | Self::Failed | Self::Cancelled)
        )
    }
}

/// Typed error categories returned by the authoritative notebook opener (P0.1 / P0.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveOpenErrorCode {
    Locked,
    Cancelled,
    Io,
    MalformedArchive,
    UnsupportedVersion,
    LimitExceeded,
    IdMismatch,
    Internal,
}

/// Typed, stage-aware archive open failure (safe metadata only; never logs document contents/secrets).
#[derive(Debug, Clone)]
pub struct ArchiveOpenError {
    pub stage: OpenStage,
    pub code: ArchiveOpenErrorCode,
    pub message: String,
    pub file_size_bytes: Option<u64>,
}

impl std::fmt::Display for ArchiveOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.file_size_bytes {
            Some(sz) => write!(f, "[{}] {} ({} bytes)", self.stage.as_str(), self.message, sz),
            None => write!(f, "[{}] {}", self.stage.as_str(), self.message),
        }
    }
}

impl ArchiveOpenError {
    fn from_msg(stage: OpenStage, message: String, file_size_bytes: Option<u64>) -> Self {
        let code = if message == super::lock::ERR_LOCKED {
            ArchiveOpenErrorCode::Locked
        } else if message == super::nsn::ERR_CANCELLED {
            ArchiveOpenErrorCode::Cancelled
        } else if message.contains("Unsupported NoteSys archive version") {
            ArchiveOpenErrorCode::UnsupportedVersion
        } else if message.contains("safety limit") {
            ArchiveOpenErrorCode::LimitExceeded
        } else if message.contains("Archive ID mismatch") {
            ArchiveOpenErrorCode::IdMismatch
        } else {
            ArchiveOpenErrorCode::MalformedArchive
        };
        Self { stage, code, message, file_size_bytes }
    }
}

thread_local! {
    /// Authoritative notebook opens made on this thread (used by the P0.4 single-pass tests). Per
    /// thread, so tests running in parallel that also open notebooks cannot skew the count.
    pub static ARCHIVE_AUTHORITATIVE_OPEN_COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Single-pass authoritative notebook-open entry point (P0.1 / P0.3).
/// Acquires, validates, decodes, and builds the complete logical `Notebook` + `NotebookAssets`
/// before returning; never publishes a partial document and never re-opens the same archive.
pub fn open_notebook_authoritative(
    path: &Path,
    expected_id: Option<Uuid>,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_stage: impl FnMut(OpenStage),
) -> Result<(Notebook, NotebookAssets), ArchiveOpenError> {
    use std::sync::atomic::Ordering;

    let file_size_bytes = fs::metadata(path).ok().map(|m| m.len());
    if cancel.load(Ordering::Relaxed) {
        on_stage(OpenStage::Cancelled);
        return Err(ArchiveOpenError {
            stage: OpenStage::Cancelled,
            code: ArchiveOpenErrorCode::Cancelled,
            message: super::nsn::ERR_CANCELLED.into(),
            file_size_bytes,
        });
    }

    on_stage(OpenStage::Reading);
    ARCHIVE_AUTHORITATIVE_OPEN_COUNT.with(|c| c.set(c.get() + 1));

    let mut open_src = |src: &mut dyn EntrySource| -> Result<(Notebook, NotebookAssets), ArchiveOpenError> {
        if cancel.load(Ordering::Relaxed) {
            on_stage(OpenStage::Cancelled);
            return Err(ArchiveOpenError {
                stage: OpenStage::Cancelled,
                code: ArchiveOpenErrorCode::Cancelled,
                message: super::nsn::ERR_CANCELLED.into(),
                file_size_bytes,
            });
        }
        on_stage(OpenStage::Validating);
        let all_names = src.names();
        validate_archive_entries(&all_names)
            .map_err(|e| ArchiveOpenError::from_msg(OpenStage::Validating, e, file_size_bytes))?;
        let manifest_raw = src
            .read("manifest.json")
            .map_err(|e| ArchiveOpenError::from_msg(OpenStage::Validating, e, file_size_bytes))?;
        let manifest: ArchiveManifest = serde_json::from_slice(&manifest_raw)
            .map_err(|e| ArchiveOpenError::from_msg(OpenStage::Validating, e.to_string(), file_size_bytes))?;
        if !matches!(manifest.format_version, 1 | 2) {
            return Err(ArchiveOpenError {
                stage: OpenStage::Validating,
                code: ArchiveOpenErrorCode::UnsupportedVersion,
                message: "Unsupported NoteSys archive version. Update NoteSys to open this notebook.".into(),
                file_size_bytes,
            });
        }
        if manifest.page_ids.is_empty() {
            return Err(ArchiveOpenError {
                stage: OpenStage::Validating,
                code: ArchiveOpenErrorCode::MalformedArchive,
                message: "Missing archive page list".into(),
                file_size_bytes,
            });
        }
        if manifest.page_ids.len() > MAX_NOTEBOOK_PAGES {
            return Err(ArchiveOpenError {
                stage: OpenStage::Validating,
                code: ArchiveOpenErrorCode::LimitExceeded,
                message: format!("Notebook exceeds {MAX_NOTEBOOK_PAGES} page safety limit."),
                file_size_bytes,
            });
        }
        if let Some(exp) = expected_id
            && manifest.id != exp
        {
            return Err(ArchiveOpenError {
                stage: OpenStage::Validating,
                code: ArchiveOpenErrorCode::IdMismatch,
                message: format!("Archive ID mismatch (expected {exp}, found {}).", manifest.id),
                file_size_bytes,
            });
        }

        on_stage(OpenStage::Initializing);
        let (nb, assets) = load_notes_from_source(src, cancel, None).map_err(|e| {
            let st = if e == super::nsn::ERR_CANCELLED { OpenStage::Cancelled } else { OpenStage::Initializing };
            ArchiveOpenError::from_msg(st, e, file_size_bytes)
        })?;
        if let Some(exp) = expected_id
            && nb.id != exp
        {
            return Err(ArchiveOpenError {
                stage: OpenStage::Initializing,
                code: ArchiveOpenErrorCode::IdMismatch,
                message: format!("Archive ID mismatch (expected {exp}, found {}).", nb.id),
                file_size_bytes,
            });
        }
        on_stage(OpenStage::Ready);
        Ok((nb, assets))
    };

    let res = if super::lock::is_locked_file(path) {
        let Some(key) = super::lock::key_for(path) else {
            on_stage(OpenStage::Failed);
            return Err(ArchiveOpenError {
                stage: OpenStage::Failed,
                code: ArchiveOpenErrorCode::Locked,
                message: super::lock::ERR_LOCKED.into(),
                file_size_bytes,
            });
        };
        let bytes = fs::read(path).map_err(|e| ArchiveOpenError {
            stage: OpenStage::Reading,
            code: ArchiveOpenErrorCode::Io,
            message: e.to_string(),
            file_size_bytes,
        })?;
        if cancel.load(Ordering::Relaxed) {
            on_stage(OpenStage::Cancelled);
            return Err(ArchiveOpenError {
                stage: OpenStage::Cancelled,
                code: ArchiveOpenErrorCode::Cancelled,
                message: super::nsn::ERR_CANCELLED.into(),
                file_size_bytes,
            });
        }
        let plain = super::lock::open_with_key(&bytes, &key)
            .map_err(|e| ArchiveOpenError::from_msg(OpenStage::Reading, e, file_size_bytes))?;
        if super::nsn::has_magic(&plain) {
            let mut a = super::nsn::NsnArchive::parse(plain)
                .map_err(|e| ArchiveOpenError::from_msg(OpenStage::Reading, e, file_size_bytes))?;
            open_src(&mut a)
        } else {
            let mut z = ZipSource(ZipArchive::new(Cursor::new(plain)).map_err(|e| {
                ArchiveOpenError::from_msg(OpenStage::Reading, e.to_string(), file_size_bytes)
            })?);
            open_src(&mut z)
        }
    } else {
        let mut file = File::open(path).map_err(|e| ArchiveOpenError {
            stage: OpenStage::Reading,
            code: ArchiveOpenErrorCode::Io,
            message: e.to_string(),
            file_size_bytes,
        })?;
        let mut magic = [0u8; 8];
        let n = file.read(&mut magic).map_err(|e| ArchiveOpenError {
            stage: OpenStage::Reading,
            code: ArchiveOpenErrorCode::Io,
            message: e.to_string(),
            file_size_bytes,
        })?;
        if super::nsn::has_magic(&magic[..n]) {
            let mut nsn = super::nsn::NsnFile::open_cancellable(path, cancel)
                .map_err(|e| ArchiveOpenError::from_msg(OpenStage::Reading, e, file_size_bytes))?;
            open_src(&mut nsn)
        } else {
            drop(file);
            let file = File::open(path).map_err(|e| ArchiveOpenError {
                stage: OpenStage::Reading,
                code: ArchiveOpenErrorCode::Io,
                message: e.to_string(),
                file_size_bytes,
            })?;
            let mut z = ZipSource(ZipArchive::new(file).map_err(|e| {
                ArchiveOpenError::from_msg(OpenStage::Reading, e.to_string(), file_size_bytes)
            })?);
            open_src(&mut z)
        }
    };

    if let Err(ref err) = res {
        if err.code == ArchiveOpenErrorCode::Cancelled {
            on_stage(OpenStage::Cancelled);
        } else {
            on_stage(OpenStage::Failed);
        }
    }
    res
}

/// One progressive background hydration batch emitted after the initial editable page.
pub struct HydrationBatch {
    pub pages: Vec<Page>,
    pub assets: NotebookAssets,
    pub is_final: bool,
}

/// Decode ONLY the specified `missing_ids` pages and any uncached assets they reference,
/// without re-decoding already-hydrated pages or re-reading already-loaded assets.
pub fn load_missing_pages_from_archive(
    path: &Path,
    missing_ids: &std::collections::HashSet<Uuid>,
    skip_assets: &std::collections::HashSet<String>,
) -> Result<(Vec<Page>, NotebookAssets), String> {
    if missing_ids.is_empty() {
        return Ok((Vec::new(), NotebookAssets::default()));
    }
    let never = std::sync::atomic::AtomicBool::new(false);
    let run_on_src = |src: &mut dyn EntrySource| -> Result<(Vec<Page>, NotebookAssets), String> {
        let all_names = src.names();
        validate_archive_entries(&all_names)?;
        let manifest: ArchiveManifest =
            serde_json::from_slice(&src.read("manifest.json")?).map_err(|e| e.to_string())?;
        if !matches!(manifest.format_version, 1 | 2) {
            return Err("Unsupported NoteSys archive version. Update NoteSys to open this notebook.".into());
        }
        if manifest.page_ids.len() > MAX_NOTEBOOK_PAGES {
            return Err(format!("Notebook exceeds {MAX_NOTEBOOK_PAGES} page safety limit."));
        }
        let mut asset_entries: HashMap<String, String> = HashMap::new();
        for name in &all_names {
            if !name.ends_with('/')
                && let Some(key) = name.strip_prefix("assets/")
            {
                asset_entries.insert(key.to_owned(), name.clone());
            }
        }
        let mut loaded_keys = skip_assets.clone();
        let mut pages = Vec::with_capacity(missing_ids.len());
        let mut assets = NotebookAssets::default();
        let mut total_unpacked = 0usize;
        for pid in &manifest.page_ids {
            if !missing_ids.contains(pid) {
                continue;
            }
            let (page, bytes_used) = decode_single_page(src, manifest.format_version, *pid)?;
            total_unpacked = total_unpacked.saturating_add(bytes_used);
            if total_unpacked > MAX_ARCHIVE_TOTAL_BYTES {
                return Err("Archive exceeds 1024 MiB cumulative safety limit.".into());
            }
            let mut page_asset_keys = Vec::new();
            if let Some(ref k) = page.pdf_asset {
                page_asset_keys.push(k.clone());
            } else if page.pdf_page_index.is_some() {
                page_asset_keys.push("source.pdf".to_owned());
            }
            if let Some(ref k) = page.background_asset {
                page_asset_keys.push(k.clone());
            }
            for im in &page.images {
                page_asset_keys.push(im.asset_name.clone());
            }
            for key in page_asset_keys {
                if !loaded_keys.contains(&key)
                    && let Some(entry_name) = asset_entries.get(&key)
                {
                    let bytes = src.read(entry_name).map_err(|e| format!("Asset {key}: {e}"))?;
                    total_unpacked = total_unpacked.saturating_add(bytes.len());
                    if total_unpacked > MAX_ARCHIVE_TOTAL_BYTES {
                        return Err("Archive exceeds 1024 MiB cumulative safety limit.".into());
                    }
                    loaded_keys.insert(key.clone());
                    assets.files.insert(key, bytes);
                }
            }
            pages.push(page);
        }
        Ok((pages, assets))
    };

    if super::lock::is_locked_file(path) {
        let key = super::lock::key_for(path).ok_or_else(|| super::lock::ERR_LOCKED.to_string())?;
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let plain = super::lock::open_with_key(&bytes, &key)?;
        if super::nsn::has_magic(&plain) {
            let mut a = super::nsn::NsnArchive::parse(plain)?;
            return run_on_src(&mut a);
        }
        let mut z = ZipSource(ZipArchive::new(Cursor::new(plain)).map_err(|e| e.to_string())?);
        return run_on_src(&mut z);
    }
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 8];
    let n = file.read(&mut magic).map_err(|e| e.to_string())?;
    if super::nsn::has_magic(&magic[..n]) {
        let mut nsn = super::nsn::NsnFile::open_cancellable(path, &never)?;
        run_on_src(&mut nsn)
    } else {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut z = ZipSource(ZipArchive::new(file).map_err(|e| e.to_string())?);
        run_on_src(&mut z)
    }
}

/// Single-open progressive loader: opens & verifies the archive ONCE, emits the editable first
/// page immediately via `on_first_page`, and if more pages exist, hydrates them in prioritized
/// batches (nearest neighbors first) without re-decoding the initial page.
pub fn load_notebook_progressive_batched_cancellable(
    path: &Path,
    target_page_hint: Option<usize>,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_first_page: impl FnMut(Notebook, NotebookAssets, Vec<Uuid>) -> bool,
    mut on_batch: impl FnMut(HydrationBatch) -> bool,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(super::nsn::ERR_CANCELLED.into());
    }
    let mut run_on_src = |src: &mut dyn EntrySource| -> Result<(), String> {
        let (nb, assets, unhydrated, format_version, page_ids, target_idx) =
            load_first_page_with_meta(src, target_page_hint, cancel)?;
        let has_more = !unhydrated.is_empty();
        let mut total_unpacked: usize = assets.files.iter().map(|(_, v)| v.len()).sum();
        let mut loaded_keys: std::collections::HashSet<String> = if has_more {
            assets.files.keys().cloned().collect()
        } else {
            std::collections::HashSet::new()
        };
        if !on_first_page(nb, assets, unhydrated) || !has_more || cancel.load(Ordering::Relaxed) {
            return Ok(());
        }

        const BATCH_MAX_PAGES: usize = 16;
        const BATCH_MAX_BYTES: usize = 8 * 1024 * 1024;

        // Order remaining page indices by distance from `target_idx` so adjacent pages hydrate first.
        let mut order: Vec<usize> = (0..page_ids.len()).filter(|&i| i != target_idx).collect();
        order.sort_by_key(|&i| (i.abs_diff(target_idx), i));

        let all_names = src.names();
        let mut asset_entries: HashMap<String, String> = HashMap::new();
        for name in &all_names {
            if !name.ends_with('/')
                && let Some(key) = name.strip_prefix("assets/")
            {
                asset_entries.insert(key.to_owned(), name.clone());
            }
        }

        let mut pos = 0;
        while pos < order.len() {
            if cancel.load(Ordering::Relaxed) {
                return Err(super::nsn::ERR_CANCELLED.into());
            }
            let mut batch_pages = Vec::with_capacity(BATCH_MAX_PAGES.min(order.len() - pos));
            let mut batch_assets = NotebookAssets::default();
            let mut batch_bytes = 0usize;

            while pos < order.len() && batch_pages.len() < BATCH_MAX_PAGES && batch_bytes < BATCH_MAX_BYTES {
                if cancel.load(Ordering::Relaxed) {
                    return Err(super::nsn::ERR_CANCELLED.into());
                }
                let pid = page_ids[order[pos]];
                pos += 1;
                let (page, bytes_used) = decode_single_page(src, format_version, pid)?;
                total_unpacked = total_unpacked.saturating_add(bytes_used);
                if total_unpacked > MAX_ARCHIVE_TOTAL_BYTES {
                    return Err("Archive exceeds 1024 MiB cumulative safety limit.".into());
                }
                batch_bytes = batch_bytes.saturating_add(bytes_used);

                // Fetch any assets needed by this page that haven't been loaded yet.
                let mut page_asset_keys = Vec::new();
                if let Some(ref k) = page.pdf_asset {
                    page_asset_keys.push(k.clone());
                } else if page.pdf_page_index.is_some() {
                    page_asset_keys.push("source.pdf".to_owned());
                }
                if let Some(ref k) = page.background_asset {
                    page_asset_keys.push(k.clone());
                }
                for im in &page.images {
                    page_asset_keys.push(im.asset_name.clone());
                }
                for key in page_asset_keys {
                    if !loaded_keys.contains(&key)
                        && let Some(entry_name) = asset_entries.get(&key)
                    {
                        let bytes = src.read(entry_name).map_err(|e| format!("Asset {key}: {e}"))?;
                        total_unpacked = total_unpacked.saturating_add(bytes.len());
                        if total_unpacked > MAX_ARCHIVE_TOTAL_BYTES {
                            return Err("Archive exceeds 512 MiB cumulative safety limit.".into());
                        }
                        batch_bytes = batch_bytes.saturating_add(bytes.len());
                        loaded_keys.insert(key.clone());
                        batch_assets.files.insert(key, bytes);
                    }
                }
                batch_pages.push(page);
            }

            let more_pages = pos < order.len();
            if more_pages {
                if !on_batch(HydrationBatch {
                    pages: batch_pages,
                    assets: batch_assets,
                    is_final: false,
                }) {
                    return Ok(());
                }
            } else {
                // Attach any remaining archive assets (e.g. unreferenced audio/attachments) on the final batch.
                for (key, entry_name) in &asset_entries {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(super::nsn::ERR_CANCELLED.into());
                    }
                    if !loaded_keys.contains(key) {
                        let bytes = src.read(entry_name).map_err(|e| format!("Asset {key}: {e}"))?;
                        total_unpacked = total_unpacked.saturating_add(bytes.len());
                        if total_unpacked > MAX_ARCHIVE_TOTAL_BYTES {
                            return Err("Archive exceeds 512 MiB cumulative safety limit.".into());
                        }
                        loaded_keys.insert(key.clone());
                        batch_assets.files.insert(key.clone(), bytes);
                    }
                }
                let _ = on_batch(HydrationBatch {
                    pages: batch_pages,
                    assets: batch_assets,
                    is_final: true,
                });
            }
        }
        Ok(())
    };

    if super::lock::is_locked_file(path) {
        let key = super::lock::key_for(path).ok_or_else(|| super::lock::ERR_LOCKED.to_string())?;
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        if cancel.load(Ordering::Relaxed) {
            return Err(super::nsn::ERR_CANCELLED.into());
        }
        let plain = super::lock::open_with_key(&bytes, &key)?;
        if super::nsn::has_magic(&plain) {
            let mut a = super::nsn::NsnArchive::parse(plain)?;
            return run_on_src(&mut a);
        }
        let mut z = ZipSource(ZipArchive::new(Cursor::new(plain)).map_err(|e| e.to_string())?);
        return run_on_src(&mut z);
    }

    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 8];
    let n = file.read(&mut magic).map_err(|e| e.to_string())?;
    if super::nsn::has_magic(&magic[..n]) {
        let mut nsn = super::nsn::NsnFile::open_cancellable(path, cancel)?;
        run_on_src(&mut nsn)
    } else {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut z = ZipSource(ZipArchive::new(file).map_err(|e| e.to_string())?);
        run_on_src(&mut z)
    }
}

/// Single-open progressive loader: opens & verifies the archive ONCE, emits the editable first
/// page immediately via `on_first_page`, and if more pages exist, hydrates remaining pages
/// without re-decoding the initial page.
pub fn load_notebook_progressive_cancellable(
    path: &Path,
    target_page_hint: Option<usize>,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_first_page: impl FnMut(Notebook, NotebookAssets, Vec<Uuid>) -> bool,
) -> Result<Option<(Notebook, NotebookAssets)>, String> {
    let base_nb: std::cell::RefCell<Option<Notebook>> = std::cell::RefCell::new(None);
    let all_assets = std::cell::RefCell::new(NotebookAssets::default());
    let page_index: std::cell::RefCell<HashMap<Uuid, usize>> = std::cell::RefCell::new(HashMap::new());
    let mut had_more = false;
    load_notebook_progressive_batched_cancellable(
        path,
        target_page_hint,
        cancel,
        |nb, assets, unhydrated| {
            had_more = !unhydrated.is_empty();
            {
                let mut pidx = page_index.borrow_mut();
                for (idx, p) in nb.pages.iter().enumerate() {
                    pidx.insert(p.id, idx);
                }
            }
            if had_more {
                *base_nb.borrow_mut() = Some(nb.clone());
                let mut aa = all_assets.borrow_mut();
                for (k, v) in assets.files.iter() {
                    aa.files.insert(k.clone(), v.clone());
                }
            }
            on_first_page(nb, assets, unhydrated)
        },
        |batch| {
            if let Some(ref mut nb) = *base_nb.borrow_mut() {
                let pidx = page_index.borrow();
                for p in batch.pages {
                    if let Some(&idx) = pidx.get(&p.id) {
                        nb.pages[idx] = p;
                    }
                }
            }
            let mut aa = all_assets.borrow_mut();
            for (k, v) in batch.assets.files {
                if !aa.files.contains_key(&k) {
                    aa.files.insert(k, v);
                }
            }
            true
        },
    )?;
    if !had_more {
        return Ok(None);
    }
    Ok(base_nb.into_inner().map(|nb| (nb, all_assets.into_inner())))
}

/// Editable-first progressive open for large multi-page notebooks:
/// Decodes `manifest.json`, the single requested/remembered target page, and only the assets
/// required by that target page so the editor opens editable immediately while remaining pages
/// hydrate in the background.
pub fn load_notebook_first_page_cancellable(
    path: &Path,
    target_page_hint: Option<usize>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(Notebook, NotebookAssets, Vec<Uuid>), String> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(super::nsn::ERR_CANCELLED.into());
    }
    if super::lock::is_locked_file(path) {
        let key = super::lock::key_for(path).ok_or_else(|| super::lock::ERR_LOCKED.to_string())?;
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        if cancel.load(Ordering::Relaxed) {
            return Err(super::nsn::ERR_CANCELLED.into());
        }
        let plain = super::lock::open_with_key(&bytes, &key)?;
        if super::nsn::has_magic(&plain) {
            let mut a = super::nsn::NsnArchive::parse(plain)?;
            return load_first_page_from_source(&mut a, target_page_hint, cancel);
        }
        let mut z = ZipSource(ZipArchive::new(Cursor::new(plain)).map_err(|e| e.to_string())?);
        return load_first_page_from_source(&mut z, target_page_hint, cancel);
    }

    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 8];
    let n = file.read(&mut magic).map_err(|e| e.to_string())?;
    if super::nsn::has_magic(&magic[..n]) {
        let mut nsn = super::nsn::NsnFile::open_cancellable(path, cancel)?;
        load_first_page_from_source(&mut nsn, target_page_hint, cancel)
    } else {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut z = ZipSource(ZipArchive::new(file).map_err(|e| e.to_string())?);
        load_first_page_from_source(&mut z, target_page_hint, cancel)
    }
}

/// Open a locked notebook with its password and keep the key for the session (so saves stay
/// encrypted). Works on unlocked files too, which are simply loaded.
pub fn unlock_notes_archive(path: &Path, password: &str) -> Result<(Notebook, NotebookAssets), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if !super::lock::is_locked_bytes(&bytes) {
        return load_notes_archive(path);
    }
    let (plain, key) = super::lock::open(&bytes, password)?;
    let loaded = load_from_bytes(plain)?;
    super::lock::remember_key(path, key);
    Ok(loaded)
}

/// Protect an existing, unlocked notebook file with `password`.
pub fn lock_notes_archive(path: &Path, password: &str) -> Result<(), String> {
    lock_notes_archive_with(path, password, super::lock::KdfParams::STRONG)
}

pub(crate) fn lock_notes_archive_with(path: &Path, password: &str, params: super::lock::KdfParams) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if super::lock::is_locked_bytes(&bytes) {
        return Err("This notebook is already locked.".into());
    }
    let key = super::lock::new_key(password, params)?;
    let sealed = super::lock::seal(&bytes, &key)?;
    super::recovery::clear(path).map_err(|error| format!("Could not clear plaintext recovery history: {error}"))?;
    write_atomically(path, &sealed)?;
    super::lock::remember_key(path, key);
    Ok(())
}

/// Remove password protection. Needs the current password (not just a loaded key), so an
/// unattended, already-unlocked app cannot be used to strip the lock without it.
pub fn remove_notes_lock(path: &Path, password: &str) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let (plain, _key) = super::lock::open(&bytes, password)?;
    write_atomically(path, &plain)?;
    super::lock::forget_key(path);
    Ok(())
}

pub(crate) fn change_notes_password_with(path: &Path, old: &str, new: &str, params: super::lock::KdfParams) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let (plain, _old_key) = super::lock::open(&bytes, old)?;
    let key = super::lock::new_key(new, params)?;
    let sealed = super::lock::seal(&plain, &key)?;
    write_atomically(path, &sealed)?;
    super::lock::remember_key(path, key);
    Ok(())
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(bytes).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    // On Windows, antivirus or search indexers can briefly hold a sharing lock during rename.
    let mut pending = tmp;
    for delay_ms in [15u64, 30, 60] {
        match pending.persist(path) {
            Ok(_) => return Ok(()),
            Err(e) if e.error.kind() == std::io::ErrorKind::PermissionDenied => {
                pending = e.file;
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    pending.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

/// Where a notebook's entries are read from: a ZIP (`.notes`) or a `.notesysnote` container.
trait EntrySource {
    fn names(&mut self) -> Vec<String>;
    fn read(&mut self, name: &str) -> Result<Vec<u8>, String>;
    fn size(&mut self, name: &str) -> Option<u64>;
}

struct ZipSource<R: Read + std::io::Seek>(ZipArchive<R>);

impl<R: Read + std::io::Seek> EntrySource for ZipSource<R> {
    fn names(&mut self) -> Vec<String> {
        self.0.file_names().map(str::to_string).collect()
    }
    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        const MAX_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
        let f = self.0.by_name(name).map_err(|e| e.to_string())?;
        let hint = f.size().min(16 * 1024 * 1024) as usize;
        let mut buf = Vec::with_capacity(hint);
        f.take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        if buf.len() as u64 > MAX_ENTRY_BYTES {
            return Err(format!("Archive entry `{name}` exceeds 512 MiB safety limit."));
        }
        Ok(buf)
    }
    fn size(&mut self, name: &str) -> Option<u64> {
        self.0.by_name(name).ok().map(|f| f.size())
    }
}

impl EntrySource for super::nsn::NsnArchive {
    fn names(&mut self) -> Vec<String> {
        super::nsn::NsnArchive::names(self).to_vec()
    }
    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        super::nsn::NsnArchive::read(self, name)
    }
    fn size(&mut self, name: &str) -> Option<u64> {
        self.size_of(name)
    }
}

impl EntrySource for super::nsn::NsnFile {
    fn names(&mut self) -> Vec<String> {
        super::nsn::NsnFile::names(self).to_vec()
    }
    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        super::nsn::NsnFile::read(self, name)
    }
    fn size(&mut self, name: &str) -> Option<u64> {
        self.size_of(name)
    }
}

const MAX_ARCHIVE_ENTRIES: usize = 20_000;
const MAX_NOTEBOOK_PAGES: usize = 10_000;
const MAX_ARCHIVE_TOTAL_BYTES: usize = 1024 * 1024 * 1024;

fn validate_archive_entry_path(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('\0') {
        return Err("Invalid empty or NUL archive entry path.".into());
    }
    if name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return Err(format!("Unsafe archive entry path `{name}`."));
    }
    if name.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(format!("Path traversal in archive entry `{name}`."));
    }
    Ok(())
}

fn validate_archive_entries(names: &[String]) -> Result<(), String> {
    if names.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!("Archive exceeds {MAX_ARCHIVE_ENTRIES} entry safety limit."));
    }
    let mut seen = std::collections::HashSet::with_capacity(names.len());
    for name in names {
        validate_archive_entry_path(name)?;
        if !name.ends_with('/') && !seen.insert(name.as_str()) {
            return Err(format!("Duplicate archive entry `{name}`."));
        }
    }
    Ok(())
}

/// Open note bytes in whichever format they are (the first bytes tell).
fn load_from_bytes(bytes: Vec<u8>) -> Result<(Notebook, NotebookAssets), String> {
    let never = std::sync::atomic::AtomicBool::new(false);
    load_from_bytes_cancellable(bytes, &never, None)
}

fn load_from_bytes_cancellable(
    bytes: Vec<u8>,
    cancel: &std::sync::atomic::AtomicBool,
    skip_assets: Option<&std::collections::HashSet<String>>,
) -> Result<(Notebook, NotebookAssets), String> {
    if super::nsn::has_magic(&bytes) {
        let mut a = super::nsn::NsnArchive::parse(bytes)?;
        load_notes_from_source(&mut a, cancel, skip_assets)
    } else {
        load_notes_from_source(
            &mut ZipSource(ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?),
            cancel,
            skip_assets,
        )
    }
}

fn load_from_file_cancellable(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    skip_assets: Option<&std::collections::HashSet<String>>,
) -> Result<(Notebook, NotebookAssets), String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 8];
    let n = file.read(&mut magic).map_err(|e| e.to_string())?;
    if super::nsn::has_magic(&magic[..n]) {
        let mut nsn = super::nsn::NsnFile::open_cancellable(path, cancel)?;
        return load_notes_from_source(&mut nsn, cancel, skip_assets);
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    load_notes_from_source(
        &mut ZipSource(ZipArchive::new(file).map_err(|e| e.to_string())?),
        cancel,
        skip_assets,
    )
}

fn decode_single_page(
    src: &mut dyn EntrySource,
    format_version: u32,
    id: Uuid,
) -> Result<(Page, usize), String> {
    let page_buf = src.read(&format!("pages/{id}.json")).map_err(|e| format!("Page {id}: {e}"))?;
    let mut bytes_used = page_buf.len();
    let mut page: Page = serde_json::from_slice(&page_buf).map_err(|e| format!("Page {id}: {e}"))?;
    if !page.width_mm.is_finite() || page.width_mm <= 0.0 || !page.height_mm.is_finite() || page.height_mm <= 0.0 {
        page.width_mm = 210.0;
        page.height_mm = 297.0;
    }
    if page.id != id {
        return Err(format!("Invalid page identifier {id}"));
    }
    let ink_name = format!("pages/{id}.ink");
    if src.size(&ink_name).is_some() {
        let ink_buf = src.read(&ink_name).map_err(|e| format!("Page {id} ink: {e}"))?;
        bytes_used = bytes_used.saturating_add(ink_buf.len());
        let decoded = super::nsn::decode_page_ink(&ink_buf).map_err(|e| format!("Page {id} ink: {e}"))?;
        if decoded.len() != page.strokes.len() {
            return Err(format!("Page {id} ink stroke count mismatch"));
        }
        for (stroke, samples) in page.strokes.iter_mut().zip(decoded) {
            stroke.samples = std::sync::Arc::new(samples);
        }
    } else if format_version == 2 && !page.strokes.is_empty() {
        return Err(format!("Page {id} is missing its binary ink data"));
    }
    Ok((page, bytes_used))
}

fn load_first_page_from_source(
    src: &mut dyn EntrySource,
    target_page_hint: Option<usize>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(Notebook, NotebookAssets, Vec<Uuid>), String> {
    let (nb, assets, unhydrated, _, _, _) = load_first_page_with_meta(src, target_page_hint, cancel)?;
    Ok((nb, assets, unhydrated))
}

fn load_first_page_with_meta(
    src: &mut dyn EntrySource,
    target_page_hint: Option<usize>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(Notebook, NotebookAssets, Vec<Uuid>, u32, Vec<Uuid>, usize), String> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(super::nsn::ERR_CANCELLED.into());
    }
    let all_names = src.names();
    validate_archive_entries(&all_names)?;
    let manifest: ArchiveManifest = serde_json::from_slice(&src.read("manifest.json")?).map_err(|e| e.to_string())?;
    if !matches!(manifest.format_version, 1 | 2) {
        return Err("Unsupported NoteSys archive version. Update NoteSys to open this notebook.".into());
    }
    if manifest.page_ids.is_empty() {
        return Err("Missing archive page list".into());
    }
    if manifest.page_ids.len() > MAX_NOTEBOOK_PAGES {
        return Err(format!("Notebook exceeds {MAX_NOTEBOOK_PAGES} page safety limit."));
    }
    let target_idx = target_page_hint.unwrap_or(0).min(manifest.page_ids.len() - 1);
    let target_id = manifest.page_ids[target_idx];
    let (target_page, _) = decode_single_page(src, manifest.format_version, target_id)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(super::nsn::ERR_CANCELLED.into());
    }

    let mut needed_assets = std::collections::HashSet::new();
    if let Some(ref k) = target_page.pdf_asset {
        needed_assets.insert(k.clone());
    } else if target_page.pdf_page_index.is_some() {
        needed_assets.insert("source.pdf".to_owned());
    }
    if let Some(ref k) = target_page.background_asset {
        needed_assets.insert(k.clone());
    }
    for im in &target_page.images {
        needed_assets.insert(im.asset_name.clone());
    }

    let mut assets = NotebookAssets::default();
    let mut embedded: HashMap<Uuid, HashMap<String, Vec<u8>>> = HashMap::new();
    for name in src.names() {
        if cancel.load(Ordering::Relaxed) {
            return Err(super::nsn::ERR_CANCELLED.into());
        }
        if let Some(key) = name.strip_prefix("assets/") {
            if needed_assets.contains(key) {
                let bytes = src.read(&name).map_err(|e| format!("Asset {key}: {e}"))?;
                assets.files.insert(key.to_owned(), bytes);
            }
        } else if let Some(rest) = name.strip_prefix("brushes/")
            && let Some((id, file)) = rest.split_once('/')
            && let (Ok(id), true) = (Uuid::parse_str(id), matches!(file, "brush.json" | "shape.png" | "grain.png"))
            && !super::brushes::contains(id)
            && src.size(&name).is_some_and(|n| n <= 32 * 1024 * 1024)
            && let Ok(bytes) = src.read(&name)
        {
            embedded.entry(id).or_default().insert(file.to_string(), bytes);
        }
    }
    for (id, files) in embedded {
        if let Some(b) = super::brushes::from_files(&files) {
            super::brushes::register_embedded(id, b);
        }
    }

    let mut pages = Vec::with_capacity(manifest.page_ids.len());
    let mut unhydrated = Vec::with_capacity(manifest.page_ids.len().saturating_sub(1));
    let mut seen = std::collections::HashSet::with_capacity(manifest.page_ids.len());
    let mut target_opt = Some(target_page);
    for (idx, &pid) in manifest.page_ids.iter().enumerate() {
        if !seen.insert(pid) {
            return Err(format!("Invalid page identifier {pid}"));
        }
        if idx == target_idx {
            if let Some(tp) = target_opt.take() {
                pages.push(tp);
            }
        } else {
            let mut stub = Page::new(manifest.default_size, manifest.default_template, manifest.default_theme);
            stub.id = pid;
            pages.push(stub);
            unhydrated.push(pid);
        }
    }

    let format_version = manifest.format_version;
    let page_ids = manifest.page_ids;
    let nb = Notebook {
        id: manifest.id,
        title: manifest.title,
        kind: manifest.kind,
        workspace: manifest.workspace,
        folder_id: manifest.folder_id,
        cover: manifest.cover,
        default_size: manifest.default_size,
        default_template: manifest.default_template,
        default_theme: manifest.default_theme,
        scroll_direction: manifest.scroll_direction,
        layout_mode: manifest.layout_mode,
        favorite: manifest.favorite,
        trashed: manifest.trashed,
        created_at: manifest.created_at,
        modified_at: manifest.modified_at,
        tags: manifest.tags,
        is_pdf_document: manifest.is_pdf_document,
        revision: manifest.revision,
        flow_text: manifest.flow_text,
        flow_attrs: manifest.flow_attrs,
        flow_meta: manifest.flow_meta,
        page_setup: manifest.page_setup,
        outline: manifest.outline,
        audio_clips: manifest.audio_clips,
        deleted_pages: manifest.deleted_pages,
        layers: manifest.layers,
        active_layer_id: manifest.active_layer_id,
        focus_layer_id: manifest.focus_layer_id,
        language: manifest.language,
        frontmatter: manifest.frontmatter,
        yaml_raw: manifest.yaml_raw,
        databases: manifest.databases,
        page_icon: manifest.page_icon,
        page_cover: manifest.page_cover,
        page_subtitle: manifest.page_subtitle,
        word_data: manifest.word_data,
        pages,
    };

    Ok((nb, assets, unhydrated, format_version, page_ids, target_idx))
}

fn load_notes_from_source(
    src: &mut dyn EntrySource,
    cancel: &std::sync::atomic::AtomicBool,
    skip_assets: Option<&std::collections::HashSet<String>>,
) -> Result<(Notebook, NotebookAssets), String> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(super::nsn::ERR_CANCELLED.into());
    }
    let all_names = src.names();
    validate_archive_entries(&all_names)?;
    let manifest: ArchiveManifest = serde_json::from_slice(&src.read("manifest.json")?).map_err(|e| e.to_string())?;

    if !matches!(manifest.format_version, 1 | 2) {
        return Err("Unsupported NoteSys archive version. Update NoteSys to open this notebook.".into());
    }
    if manifest.page_ids.is_empty() {
        return Err("Missing archive page list".into());
    }
    if manifest.page_ids.len() > MAX_NOTEBOOK_PAGES {
        return Err(format!("Notebook exceeds {MAX_NOTEBOOK_PAGES} page safety limit."));
    }
    let mut total_unpacked: usize = 0;
    let mut account_bytes = |n: usize| -> Result<(), String> {
        total_unpacked = total_unpacked.saturating_add(n);
        if total_unpacked > MAX_ARCHIVE_TOTAL_BYTES {
            Err("Archive exceeds 1024 MiB cumulative safety limit.".into())
        } else {
            Ok(())
        }
    };
    let mut pages = Vec::with_capacity(manifest.page_ids.len());
    let mut seen = std::collections::HashSet::with_capacity(manifest.page_ids.len());
    for id in &manifest.page_ids {
        if cancel.load(Ordering::Relaxed) {
            return Err(super::nsn::ERR_CANCELLED.into());
        }
        if !seen.insert(*id) {
            return Err(format!("Invalid page identifier {id}"));
        }
        let (page, bytes_used) = decode_single_page(src, manifest.format_version, *id)?;
        account_bytes(bytes_used)?;
        pages.push(page);
    }
    let mut assets = NotebookAssets::default();
    let mut embedded: HashMap<Uuid, HashMap<String, Vec<u8>>> = HashMap::new();
    for name in src.names() {
        if cancel.load(Ordering::Relaxed) {
            return Err(super::nsn::ERR_CANCELLED.into());
        }
        if name.ends_with('/') {
            continue;
        }
        if let Some(key) = name.strip_prefix("assets/") {
            if skip_assets.is_some_and(|skip| skip.contains(key)) {
                continue;
            }
            let bytes = src.read(&name).map_err(|e| format!("Asset {key}: {e}"))?;
            account_bytes(bytes.len())?;
            assets.files.insert(key.to_owned(), bytes);
        } else if let Some(rest) = name.strip_prefix("brushes/")
            && let Some((id, file)) = rest.split_once('/')
            && let (Ok(id), true) = (Uuid::parse_str(id), matches!(file, "brush.json" | "shape.png" | "grain.png"))
            && !super::brushes::contains(id)
            && src.size(&name).is_some_and(|n| n <= 32 * 1024 * 1024)
            && let Ok(bytes) = src.read(&name)
        {
            embedded.entry(id).or_default().insert(file.to_string(), bytes);
        }
    }
    for (id, files) in embedded {
        if let Some(b) = super::brushes::from_files(&files) {
            super::brushes::register_embedded(id, b);
        }
    }

    let nb = Notebook {
        id: manifest.id,
        title: manifest.title,
        kind: manifest.kind,
        workspace: manifest.workspace,
        folder_id: manifest.folder_id,
        cover: manifest.cover,
        default_size: manifest.default_size,
        default_template: manifest.default_template,
        default_theme: manifest.default_theme,
        scroll_direction: manifest.scroll_direction,
        layout_mode: manifest.layout_mode,
        favorite: manifest.favorite,
        trashed: manifest.trashed,
        created_at: manifest.created_at,
        modified_at: manifest.modified_at,
        tags: manifest.tags,
        is_pdf_document: manifest.is_pdf_document,
        revision: manifest.revision,
        flow_text: manifest.flow_text,
        flow_attrs: manifest.flow_attrs,
        flow_meta: manifest.flow_meta,
        page_setup: manifest.page_setup,
        outline: manifest.outline,
        audio_clips: manifest.audio_clips,
        deleted_pages: manifest.deleted_pages,
        layers: manifest.layers,
        active_layer_id: manifest.active_layer_id,
        focus_layer_id: manifest.focus_layer_id,
        language: manifest.language,
        frontmatter: manifest.frontmatter,
        yaml_raw: manifest.yaml_raw,
        databases: manifest.databases,
        page_icon: manifest.page_icon,
        page_cover: manifest.page_cover,
        page_subtitle: manifest.page_subtitle,
        word_data: manifest.word_data,
        pages,
    };

    Ok((nb, assets))
}

/// Fast CPU rasterizer for generating `thumbnails/<uuid>.png`.
pub fn render_page_thumbnail_png(page: &Page, width_px: u32) -> Result<Vec<u8>, String> {
    let (w_mm, h_mm) = page.effective_dimensions_mm();
    let aspect = (h_mm / w_mm.max(1.0)).clamp(0.4, 2.5);
    let height_px = ((width_px as f32) * aspect).round().max(16.0) as u32;
    let bg = page.theme.bg_color();
    let mut img = ImageBuffer::from_pixel(width_px, height_px, Rgba([bg.r, bg.g, bg.b, 255]));

    let sx = width_px as f32 / w_mm.max(1.0);
    let sy = height_px as f32 / h_mm.max(1.0);

    // Draw simplified strokes onto the thumbnail. Each segment is clipped to the image first: a
    // corrupt or far-off-page point would otherwise make the line loop billions of times.
    let (wf, hf) = (width_px as f32, height_px as f32);
    for stroke in &page.strokes {
        let c = stroke.color;
        for w in stroke.samples.windows(2) {
            if let Some((x0, y0, x1, y1)) = clip_segment(w[0].x * sx, w[0].y * sy, w[1].x * sx, w[1].y * sy, wf, hf) {
                draw_bresenham(&mut img, x0, y0, x1, y1, [c.r, c.g, c.b, c.a]);
            }
        }
    }

    use image::ImageEncoder as _;
    let mut rgb = Vec::with_capacity((width_px * height_px * 3) as usize);
    for px in img.pixels() {
        rgb.extend_from_slice(&[px[0], px[1], px[2]]);
    }
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(&rgb, width_px, height_px, image::ExtendedColorType::Rgb8)
    .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Clip a segment to the `w` x `h` pixel rectangle (Liang–Barsky). None when it misses the image
/// or a coordinate is not finite.
fn clip_segment(x0: f32, y0: f32, x1: f32, y1: f32, w: f32, h: f32) -> Option<(i32, i32, i32, i32)> {
    let (dx, dy) = (x1 - x0, y1 - y0);
    if !(x0.is_finite() && y0.is_finite() && dx.is_finite() && dy.is_finite()) {
        return None;
    }
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [(-dx, x0), (dx, (w - 1.0) - x0), (-dy, y0), (dy, (h - 1.0) - y0)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }
    Some((
        (x0 + t0 * dx).round() as i32,
        (y0 + t0 * dy).round() as i32,
        (x0 + t1 * dx).round() as i32,
        (y0 + t1 * dy).round() as i32,
    ))
}

fn draw_bresenham(
    img: &mut ImageBuffer<Rgba<u8>, Vec<u8>>,
    mut x0: i32,
    mut y0: i32,
    x1: i32,
    y1: i32,
    rgba: [u8; 4],
) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    let alpha = rgba[3] as f32 / 255.0;

    loop {
        if x0 >= 0 && x0 < w && y0 >= 0 && y0 < h {
            let px = img.get_pixel_mut(x0 as u32, y0 as u32);
            px[0] = ((rgba[0] as f32 * alpha) + (px[0] as f32 * (1.0 - alpha))) as u8;
            px[1] = ((rgba[1] as f32 * alpha) + (px[1] as f32 * (1.0 - alpha))) as u8;
            px[2] = ((rgba[2] as f32 * alpha) + (px[2] as f32 * (1.0 - alpha))) as u8;
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}


/// PNG bytes of a notebook's first-page thumbnail (stored in the archive), for library previews.
pub fn load_first_thumbnail_png(id: Uuid) -> Option<Vec<u8>> {
    let path = notebook_archive_path(id);
    // A locked notebook never shows its content in the library; the card draws a lock instead.
    if super::lock::is_locked_file(&path) {
        return None;
    }
    let first_of = |manifest: &[u8]| -> Option<String> {
        let m: serde_json::Value = serde_json::from_slice(manifest).ok()?;
        Some(m.get("page_ids")?.as_array()?.first()?.as_str()?.to_string())
    };
    if is_nsn_path(&path) {
        // Read just the two entries needed, without checking the whole file.
        let mut nsn = super::nsn::NsnPrev::open(&path)?;
        let first = first_of(&nsn.read("manifest.json")?)?;
        return nsn.read(&format!("thumbnails/{first}.png"));
    }
    let file = fs::File::open(path).ok()?;
    let mut zip = ZipSource(zip::ZipArchive::new(file).ok()?);
    let first = first_of(&zip.read("manifest.json").ok()?)?;
    zip.read(&format!("thumbnails/{first}.png")).ok()
}

#[cfg(test)]
mod archive_validation_tests {
    use super::*;
    #[test]
    fn a_damaged_page_is_reported_with_its_identifier() {
        let tmp=tempfile::tempdir().unwrap();
        let path=tmp.path().join("original.notes");
        let nb=Notebook::quick_scratchpad(None);
        save_notes_archive(&path,&nb,&NotebookAssets::default()).unwrap();
        let mut original=ZipArchive::new(File::open(path).unwrap()).unwrap();
        let mut manifest=String::new();
        original.by_name("manifest.json").unwrap().read_to_string(&mut manifest).unwrap();
        let bad=tmp.path().join("damaged.notes");
        let mut zip=ZipWriter::new(File::create(&bad).unwrap());
        zip.start_file("manifest.json",SimpleFileOptions::default()).unwrap();
        zip.write_all(manifest.as_bytes()).unwrap();
        zip.finish().unwrap();
        let error=load_notes_archive(&bad).unwrap_err();
        assert!(error.contains(&nb.pages[0].id.to_string()));
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use crate::model::lock::{self, KdfParams, ERR_BAD_PASSWORD, ERR_LOCKED};

    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Notebook) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nb.notes");
        let mut nb = Notebook::quick_scratchpad(None);
        nb.title = "Top secret thesis".into();
        save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();
        (dir, path, nb)
    }

    #[test]
    fn locked_file_contains_no_readable_content() {
        let (_d, path, nb) = fixture();
        lock_notes_archive_with(&path, "pw", KdfParams::TEST).unwrap();
        let raw = fs::read(&path).unwrap();
        assert!(lock::is_locked_bytes(&raw));
        let hay = String::from_utf8_lossy(&raw);
        assert!(!hay.contains("Top secret thesis"), "title leaked");
        assert!(!hay.contains("manifest.json"), "zip directory leaked");
        assert!(!hay.contains(&nb.pages[0].id.to_string()), "page id leaked");
        lock::forget_key(&path);
    }

    #[test]
    fn locked_notebook_cannot_be_opened_without_the_password() {
        let (_d, path, _) = fixture();
        lock_notes_archive_with(&path, "pw", KdfParams::TEST).unwrap();
        lock::forget_key(&path); // as after an app restart
        assert_eq!(load_notes_archive(&path).err().unwrap(), ERR_LOCKED);
        assert_eq!(unlock_notes_archive(&path, "nope").err().unwrap(), ERR_BAD_PASSWORD);
        assert!(lock::key_for(&path).is_none(), "a failed attempt must not leave a key behind");
    }

    #[test]
    fn unlock_then_save_keeps_the_file_encrypted() {
        let (_d, path, nb) = fixture();
        lock_notes_archive_with(&path, "pw", KdfParams::TEST).unwrap();
        lock::forget_key(&path);
        let (mut opened, assets) = unlock_notes_archive(&path, "pw").unwrap();
        assert_eq!(opened.title, "Top secret thesis");
        assert_eq!(opened.pages.len(), nb.pages.len());
        opened.title = "Edited while unlocked".into();
        save_notes_archive(&path, &opened, &assets).unwrap();
        assert!(lock::is_locked_file(&path), "saving must not strip the lock");
        assert!(!String::from_utf8_lossy(&fs::read(&path).unwrap()).contains("Edited while unlocked"));
        // reopen in-session without re-typing the password, then after a 'restart'
        assert_eq!(load_notes_archive(&path).unwrap().0.title, "Edited while unlocked");
        lock::forget_key(&path);
        assert_eq!(unlock_notes_archive(&path, "pw").unwrap().0.title, "Edited while unlocked");
        lock::forget_key(&path);
    }

    #[test]
    fn removing_the_lock_needs_the_password() {
        let (_d, path, _) = fixture();
        lock_notes_archive_with(&path, "pw", KdfParams::TEST).unwrap();
        assert_eq!(remove_notes_lock(&path, "wrong").err().unwrap(), ERR_BAD_PASSWORD);
        assert!(lock::is_locked_file(&path));
        remove_notes_lock(&path, "pw").unwrap();
        assert!(!lock::is_locked_file(&path));
        assert!(lock::key_for(&path).is_none());
        assert_eq!(load_notes_archive(&path).unwrap().0.title, "Top secret thesis");
    }

    #[test]
    fn changing_the_password_invalidates_the_old_one() {
        let (_d, path, _) = fixture();
        lock_notes_archive_with(&path, "old", KdfParams::TEST).unwrap();
        assert_eq!(change_notes_password_with(&path, "bad", "new", KdfParams::TEST).err().unwrap(), ERR_BAD_PASSWORD);
        change_notes_password_with(&path, "old", "new", KdfParams::TEST).unwrap();
        lock::forget_key(&path);
        assert_eq!(unlock_notes_archive(&path, "old").err().unwrap(), ERR_BAD_PASSWORD);
        assert!(unlock_notes_archive(&path, "new").is_ok());
        lock::forget_key(&path);
    }

    #[test]
    fn locking_twice_is_refused_and_does_not_corrupt() {
        let (_d, path, _) = fixture();
        lock_notes_archive_with(&path, "pw", KdfParams::TEST).unwrap();
        assert!(lock_notes_archive_with(&path, "other", KdfParams::TEST).is_err());
        lock::forget_key(&path);
        assert!(unlock_notes_archive(&path, "pw").is_ok());
        lock::forget_key(&path);
    }

    #[test]
    fn locked_notebooks_hide_their_text_from_the_library_index() {
        let id = uuid::Uuid::new_v4();
        let mut nb = Notebook::quick_scratchpad(None);
        nb.id = id;
        nb.flow_text = "confidential budget numbers".into();
        let path = notebook_archive_path(id);
        // Simulate a protected notebook by registering a key for its library path.
        lock::remember_key(&path, lock::new_key("pw", KdfParams::TEST).unwrap());
        let meta = build_notebook_meta(&nb, 0);
        lock::forget_key(&path);
        assert!(meta.locked);
        assert!(meta.search_corpus.is_empty(), "index would leak locked text");
        let open_meta = build_notebook_meta(&nb, 0);
        assert!(!open_meta.locked);
        assert!(open_meta.search_corpus.contains("confidential"));
    }
}

#[cfg(test)]
mod brush_embed_tests {
    use super::*;
    use crate::engine::graphite::{Curve, StampBrush};
    use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample};

    #[test]
    fn notebook_carries_its_brushes_to_another_computer() {
        let lib = tempfile::tempdir().unwrap();
        let brush = StampBrush { name: "Portable brush".into(), spacing: 0.37, size_curve: Curve::identity(), ..Default::default() };
        let id = crate::model::brushes::add_to_library_in(lib.path(), brush).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nb.notes");
        let mut nb = Notebook::quick_scratchpad(None);
        let samples = vec![StrokeSample { x: 5.0, y: 5.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }, StrokeSample { x: 9.0, y: 6.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 }];
        let mut stroke = Stroke::new(PenTool::Pencil, RgbaColor::rgb(0, 0, 0), 0.7, samples);
        stroke.brush = Some(id);
        nb.pages[0].strokes.push(stroke);
        save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();

        // "Another computer": the brush is not in the library or the registry.
        crate::model::brushes::forget_everywhere(id);
        assert!(!crate::model::brushes::contains(id));
        let (loaded, _) = load_notes_archive(&path).unwrap();
        assert!(crate::model::brushes::contains(id), "embedded brush must be restored on load");
        assert_eq!(loaded.pages[0].strokes[0].brush, Some(id));
        assert!((crate::model::brushes::get(id).unwrap().spacing - 0.37).abs() < 1e-6);
        assert!(!crate::model::brushes::list().iter().any(|(i, _)| *i == id), "embedded brushes stay out of the library");
    }

    #[test]
    fn notebooks_without_imported_brushes_embed_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plain.notes");
        save_notes_archive(&path, &Notebook::quick_scratchpad(None), &NotebookAssets::default()).unwrap();
        let mut zip = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        assert!((0..zip.len()).all(|i| !zip.by_index(i).unwrap().name().starts_with("brushes/")));
    }
}

#[cfg(test)]
mod notesysnote_tests {
    use super::*;
    use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample};

    fn note() -> (Notebook, NotebookAssets) {
        let mut nb = Notebook::quick_scratchpad(None);
        nb.title = "Lecture 4".into();
        nb.tags = vec!["physics".into()];
        let samples: Vec<StrokeSample> = (0..50).map(|i| StrokeSample { x: 10.0 + i as f32, y: 20.0 + (i as f32 * 0.3).sin() * 5.0, pressure: 0.5, tilt_x: 12.0, tilt_y: 3.0, timestamp_ms: i * 8 }).collect();
        nb.pages[0].strokes.push(Stroke::new(PenTool::FountainPen, RgbaColor::rgb(10, 20, 30), 0.6, samples));
        let mut a = NotebookAssets::default();
        a.files.insert("img_x.png".into(), vec![137, 80, 78, 71, 1, 2, 3]);
        (nb, a)
    }

    #[test]
    fn a_thumbnail_of_a_stroke_with_absurd_coordinates_is_made_at_once() {
        // Before: an unclipped line from -3e9 to +3e9 pixels looped for minutes (or forever).
        let mut nb = Notebook::quick_scratchpad(None);
        let pt = |x: f32, y: f32| StrokeSample { x, y, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 };
        let samples = vec![pt(-1.0e9, -1.0e9), pt(1.0e9, 1.0e9), pt(f32::NAN, 3.0), pt(f32::INFINITY, 4.0), pt(f32::MAX, -f32::MAX), pt(20.0, 30.0), pt(60.0, 90.0)];
        nb.pages[0].strokes.push(Stroke::new(PenTool::FountainPen, RgbaColor::rgb(10, 20, 30), 0.6, samples));
        let t0 = std::time::Instant::now();
        let png = render_page_thumbnail_png(&nb.pages[0], 240).expect("thumbnail");
        assert!(t0.elapsed() < std::time::Duration::from_secs(2), "took {:?}", t0.elapsed());
        assert!(png.starts_with(&[137, 80, 78, 71]));
        assert_eq!(clip_segment(-10.0, 5.0, 300.0, 5.0, 240.0, 100.0), Some((0, 5, 239, 5)));
        assert_eq!(clip_segment(-10.0, -10.0, -5.0, -5.0, 240.0, 100.0), None);
    }

    #[test]
    fn knowledge_attachment_survives_an_archive_round_trip() {
        use crate::model::document::{BlockKind, PageBlock};
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("attachment.notesysnote");
        let mut note = Notebook::new_text_document("Example", None);
        let mut block = PageBlock::new(BlockKind::File);
        block.text = "test.txt".into();
        block.detail = "block-example".into();
        let mut assets = NotebookAssets::default();
        assets.files.insert(block.detail.clone(), b"local attachment".to_vec());
        note.pages[0].blocks.push(block.clone());
        save_notes_archive(&path, &note, &assets).unwrap();
        let (note, assets) = load_notes_archive(&path).unwrap();
        assert_eq!(note.pages[0].blocks[0], block);
        assert_eq!(assets.files.get(&block.detail).map(Vec::as_slice), Some(b"local attachment".as_slice()));
    }

    #[test]
    fn page_blocks_survive_incremental_save() {
        use crate::model::document::{BlockKind, PageBlock};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blocks.notesysnote");
        let mut note = Notebook::quick_scratchpad(None);
        let assets = NotebookAssets::default();
        save_notes_archive(&path, &note, &assets).unwrap();
        let page = &mut note.pages[0];
        let known = HashMap::from([(page.id, page.clone())]);
        let mut block = PageBlock::new(BlockKind::Task);
        block.text = "Revise cell division".into();
        block.checked = true;
        page.blocks.push(block);
        page.bump_dirty();
        save_notes_archive_incremental_with_pages(&path, &note, &assets.files, Some(&assets.files), Some(&known)).unwrap();
        let (loaded, _) = load_notes_archive(&path).unwrap();
        assert!(loaded.pages[0].blocks[0].checked);
        assert!(loaded.pages[0].searchable_text().contains("Revise cell division"));
    }

    #[test]
    fn a_note_survives_encode_and_decode_with_ink_and_assets() {
        let (nb, a) = note();
        let bytes = encode_notesysnote(&nb, &a).unwrap();
        assert_eq!(&bytes[..8], b"NSYSNOTE");
        let (back, ba) = decode_notesysnote(&bytes).unwrap();
        assert_eq!((back.id, back.title.as_str(), back.tags.clone()), (nb.id, "Lecture 4", vec!["physics".to_string()]));
        let s = &back.pages[0].strokes[0];
        assert_eq!(s.samples.len(), 50);
        assert_eq!((s.samples[7].pressure, s.samples[7].tilt_x, s.samples[7].timestamp_ms), (0.5, 12.0, 56));
        assert_eq!(ba.files.get("img_x.png"), a.files.get("img_x.png"));
    }

    #[test]
    fn foreign_damaged_and_cut_notes_fail_cleanly() {
        let (nb, a) = note();
        let bytes = encode_notesysnote(&nb, &a).unwrap();
        assert!(decode_notesysnote(b"PK\x03\x04zip").unwrap_err().contains("not a NoteSys note"));
        let mut flipped = bytes.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 1;
        assert!(decode_notesysnote(&flipped).unwrap_err().contains("checksum"));
        assert!(decode_notesysnote(&bytes[..bytes.len() - 7]).is_err());
    }

    #[test]
    fn saving_to_a_notesysnote_path_writes_the_container_and_resaves_incrementally() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("n.notesysnote");
        let (mut nb, a) = note();
        save_notes_archive(&path, &nb, &a).unwrap();
        assert!(super::super::nsn::has_magic(&fs::read(&path).unwrap()));
        assert_eq!(load_notes_archive(&path).unwrap().0.pages[0].strokes.len(), 1);
        // an incremental save after an edit keeps everything and is still a valid file
        let known: HashMap<Uuid, Page> = nb.pages.iter().map(|p| (p.id, p.clone())).collect();
        nb.title = "Renamed".into();
        save_notes_archive_incremental_with_pages(&path, &nb, &a.files, Some(&a.files), Some(&known)).unwrap();
        let (back, _) = load_notes_archive(&path).unwrap();
        assert_eq!((back.title.as_str(), back.pages[0].strokes.len()), ("Renamed", 1));
        // the first page thumbnail is readable without loading the note
        let mut prev = super::super::nsn::NsnPrev::open(&path).unwrap();
        assert!(prev.read(&format!("thumbnails/{}.png", nb.pages[0].id)).is_some());
        // no temporary files are left behind
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_leaves_the_previous_file_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("n.notesysnote");
        let (nb, a) = note();
        save_notes_archive(&path, &nb, &a).unwrap();
        let before = fs::read(&path).unwrap();
        INJECT_FAILURE.lock().unwrap().insert(path.clone());
        let mut two = nb.clone();
        two.pages.push(two.pages[0].clone());
        two.pages[1].id = Uuid::new_v4();
        let r = save_notes_archive(&path, &two, &a);
        INJECT_FAILURE.lock().unwrap().remove(&path);
        assert!(r.is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(load_notes_archive(&path).is_ok());
    }

    #[test]
    fn a_locked_note_is_sealed_and_opens_with_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("n.notesysnote");
        let (nb, a) = note();
        save_notes_archive(&path, &nb, &a).unwrap();
        lock_notes_archive_with(&path, "pw", super::super::lock::KdfParams::TEST).unwrap();
        assert!(super::super::lock::is_locked_file(&path));
        let (back, _) = unlock_notes_archive(&path, "pw").unwrap();
        assert_eq!(back.title, "Lecture 4");
        // saving keeps it sealed
        save_notes_archive(&path, &back, &a).unwrap();
        assert!(super::super::lock::is_locked_file(&path));
    }

    #[test]
    fn old_zip_notebooks_are_converted_once_and_kept_in_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let (nb, a) = note();
        let old = dir.path().join(format!("{}.notes", nb.id));
        save_notes_archive(&old, &nb, &a).unwrap();
        assert!(!super::super::nsn::has_magic(&fs::read(&old).unwrap()));
        assert_eq!(migrate_legacy_notebooks_in(dir.path()), 1);
        let new = dir.path().join(format!("{}.notesysnote", nb.id));
        assert_eq!(load_notes_archive(&new).unwrap().0.title, "Lecture 4");
        assert!(!old.exists() && dir.path().join("legacy").join(old.file_name().unwrap()).exists());
        assert_eq!(migrate_legacy_notebooks_in(dir.path()), 0, "nothing left to convert");
    }

    #[test]
    fn incremental_save_persists_text_markups_and_ocr_spans() {
        use crate::model::ink::{OcrSpan, TextMarkup, TextMarkupKind};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inc_markups.notesysnote");
        let (mut nb, a) = note();
        save_notes_archive(&path, &nb, &a).unwrap();

        let known: HashMap<Uuid, Page> = nb.pages.iter().map(|p| (p.id, p.clone())).collect();
        nb.pages[0].text_markups.push(TextMarkup {
            id: Uuid::new_v4(),
            kind: TextMarkupKind::Highlight,
            quads_mm: vec![[10.0, 20.0, 60.0, 26.0]],
            color: RgbaColor::rgb(255, 224, 0),
            opacity: 1.0,
            text_excerpt: "highlighted note".into(),
            note: String::new(),
            author: String::new(),
            created_at: Utc::now(),
            replies: Vec::new(),
            layer_id: None,
            custom_fields: HashMap::new(),
        });
        nb.pages[0].ocr_spans.push(OcrSpan {
            text: "OCR line".into(),
            bounds: crate::model::ink::Aabb::from_rect(5.0, 5.0, 30.0, 8.0),
            confidence: 0.9,
        });
        nb.touch();

        save_notes_archive_incremental_with_pages(&path, &nb, &a.files, Some(&a.files), Some(&known))
            .unwrap();
        let (loaded, _) = load_notes_archive(&path).unwrap();
        assert_eq!(loaded.pages[0].text_markups.len(), 1);
        assert_eq!(loaded.pages[0].ocr_spans.len(), 1);
        assert_eq!(loaded.pages[0].text_markups[0].text_excerpt, "highlighted note");
    }

    #[test]
    fn multipage_handwritten_notesysnote_is_compact_and_preserves_ink() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dense.notesysnote");
        let mut nb = Notebook::quick_scratchpad(None);
        for p_idx in 0..8 {
            if p_idx > 0 {
                nb.pages.push(Page::new(nb.default_size, PaperTemplate::RuledNarrow, PaperTheme::White));
            }
            for k in 0..30 {
                let samples: Vec<StrokeSample> = (0..35)
                    .map(|i| StrokeSample {
                        x: 15.0 + k as f32 * 4.0 + i as f32 * 0.4,
                        y: 25.0 + (i as f32 * 0.2).sin() * 6.0,
                        pressure: 0.5,
                        tilt_x: 0.0,
                        tilt_y: 0.0,
                        timestamp_ms: (p_idx as u64) * 50_000 + (k as u64) * 400 + (i as u64) * 4,
                    })
                    .collect();
                nb.pages[p_idx].strokes.push(Stroke::new(PenTool::FountainPen, RgbaColor::rgb(20, 24, 30), 0.55, samples));
            }
        }
        let size = save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();
        // 8 pages x 30 strokes x 35 samples = 8,400 samples (was ~500+ KB in JSON + 8 PNGs; now well under 65 KB!)
        assert!(size < 65_000, "dense 8-page .notesysnote should be ultra-compact, got {size} bytes");
        let (loaded, _) = load_notes_archive(&path).unwrap();
        assert_eq!(loaded.pages.len(), 8);
        assert_eq!(loaded.pages[7].strokes.len(), 30);
        assert_eq!(loaded.pages[7].strokes[0].samples.len(), 35);
        assert_eq!(loaded.pages[7].strokes[0].samples[5].pressure, 0.5);
        // Only page 0 stores a cover thumbnail; pages 1..7 omit redundant thumbnails
        let prev = super::super::nsn::NsnPrev::open(&path).unwrap();
        assert!(prev.fingerprint(&format!("thumbnails/{}.png", nb.pages[0].id)).is_some());
        assert!(prev.fingerprint(&format!("thumbnails/{}.png", nb.pages[1].id)).is_none());
    }

    #[test]
    fn minimal_legacy_json_deserializes_with_serde_defaults() {
        let m: ArchiveManifest = serde_json::from_str(r#"{"format_version":1}"#).expect("minimal manifest");
        assert_eq!(m.format_version, 1);
        assert_eq!(m.workspace, "Personal");

        let p: Page = serde_json::from_str("{}").expect("minimal page");
        assert!(p.width_mm > 0.0 && p.height_mm > 0.0);

        let nb: Notebook = serde_json::from_str(r#"{"title":"Legacy"}"#).expect("minimal notebook");
        assert_eq!(nb.title, "Legacy");
    }

    #[test]
    fn progressive_batched_load_decodes_each_page_once_and_prioritizes_neighbors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("batched.notesysnote");
        let mut nb = Notebook::quick_scratchpad(None);
        for _ in 1..25 {
            nb.pages.push(Page::new(nb.default_size, PaperTemplate::Blank, PaperTheme::White));
        }
        let target_id = nb.pages[10].id;
        let expected_ids: Vec<Uuid> = nb.pages.iter().map(|p| p.id).collect();
        save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut first_ids = Vec::new();
        let mut batch_ids = Vec::new();
        let mut saw_final = false;
        load_notebook_progressive_batched_cancellable(
            &path,
            Some(10),
            &cancel,
            |first_nb, _, unhydrated| {
                first_ids.push(first_nb.pages[10].id);
                assert_eq!(unhydrated.len(), 24);
                true
            },
            |batch| {
                if batch.is_final {
                    saw_final = true;
                }
                for p in batch.pages {
                    batch_ids.push(p.id);
                }
                true
            },
        )
        .unwrap();

        assert!(saw_final);
        assert_eq!(first_ids, vec![target_id]);
        // Target page 10 must NEVER be decoded twice in hydration batches.
        assert!(!batch_ids.contains(&target_id));
        assert_eq!(batch_ids.len(), 24);
        // Immediate neighbors (9 and 11) must be decoded before distant pages (e.g. 0 or 24).
        assert!(batch_ids[..2].contains(&expected_ids[9]));
        assert!(batch_ids[..2].contains(&expected_ids[11]));
    }

    #[test]
    fn archive_validates_paths_and_loads_only_missing_pages() {
        assert!(validate_archive_entry_path("../secret.txt").is_err());
        assert!(validate_archive_entry_path("/abs/path").is_err());
        assert!(validate_archive_entry_path("C:\\win\\path").is_err());
        assert!(validate_archive_entry_path("pages/ok.json").is_ok());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.notesysnote");
        let mut nb = Notebook::quick_scratchpad(None);
        for _ in 1..6 {
            nb.pages.push(Page::new(nb.default_size, PaperTemplate::Blank, PaperTheme::White));
        }
        save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();

        let missing: std::collections::HashSet<Uuid> =
            [nb.pages[2].id, nb.pages[4].id].into_iter().collect();
        let skip = std::collections::HashSet::new();
        let (pages, _) = load_missing_pages_from_archive(&path, &missing, &skip).unwrap();
        assert_eq!(pages.len(), 2);
        assert!(pages.iter().any(|p| p.id == nb.pages[2].id));
        assert!(pages.iter().any(|p| p.id == nb.pages[4].id));
    }

    #[test]
    fn endurance_50_rapid_progressive_open_and_cancel_cycles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("endurance.notesysnote");
        let mut nb = Notebook::quick_scratchpad(None);
        for _ in 1..20 {
            nb.pages.push(Page::new(nb.default_size, PaperTemplate::Blank, PaperTheme::White));
        }
        save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();

        for round in 0..50 {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let res = load_notebook_progressive_batched_cancellable(
                &path,
                Some(round % 20),
                &cancel,
                |_, _, _| {
                    // Cancel mid-open on every even cycle.
                    if round % 2 == 0 {
                        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        return false;
                    }
                    true
                },
                |_| true,
            );
            assert!(res.is_ok(), "round {round} failed: {res:?}");
        }
    }

    #[test]
    fn p0_4_authoritative_open_5_100_500_pages_single_pass() {
        use std::sync::atomic::AtomicBool;
        let dir = tempfile::tempdir().unwrap();
        for &count in &[5usize, 100, 500] {
            let path = dir.path().join(format!("nb_{count}.notesysnote"));
            let mut nb = Notebook::quick_scratchpad(None);
            nb.title = format!("Sync {count}");
            for _ in 1..count {
                nb.pages.push(Page::new(nb.default_size, PaperTemplate::Blank, PaperTheme::White));
            }
            save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();

            let before = ARCHIVE_AUTHORITATIVE_OPEN_COUNT.with(|c| c.get());
            let cancel = AtomicBool::new(false);
            let mut stages = Vec::new();
            let (loaded, _assets) =
                open_notebook_authoritative(&path, Some(nb.id), &cancel, |s| stages.push(s)).unwrap();
            let after = ARCHIVE_AUTHORITATIVE_OPEN_COUNT.with(|c| c.get());
            assert_eq!(after - before, 1, "expected single authoritative open pass");
            assert_eq!(loaded.id, nb.id);
            assert_eq!(loaded.title, format!("Sync {count}"));
            assert_eq!(loaded.pages.len(), count);
            assert_eq!(
                stages,
                vec![OpenStage::Reading, OpenStage::Validating, OpenStage::Initializing, OpenStage::Ready]
            );
        }
    }

    #[test]
    fn p0_4_authoritative_open_malformed_truncated_unsupported_and_id_mismatch() {
        use std::sync::atomic::AtomicBool;
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);

        // 1. Corrupt bytes
        let corrupt = dir.path().join("corrupt.notesysnote");
        std::fs::write(&corrupt, b"not a valid archive").unwrap();
        let err = open_notebook_authoritative(&corrupt, None, &cancel, |_| {}).unwrap_err();
        assert_eq!(err.code, ArchiveOpenErrorCode::MalformedArchive);

        // 2. Truncated valid archive
        let trunc = dir.path().join("trunc.notesysnote");
        let nb = Notebook::quick_scratchpad(None);
        save_notes_archive(&trunc, &nb, &NotebookAssets::default()).unwrap();
        let raw = std::fs::read(&trunc).unwrap();
        std::fs::write(&trunc, &raw[..raw.len() / 2]).unwrap();
        let err = open_notebook_authoritative(&trunc, None, &cancel, |_| {}).unwrap_err();
        assert_eq!(err.code, ArchiveOpenErrorCode::MalformedArchive);

        // 3. Expected ID mismatch
        let valid = dir.path().join("valid.notesysnote");
        save_notes_archive(&valid, &nb, &NotebookAssets::default()).unwrap();
        let err = open_notebook_authoritative(&valid, Some(Uuid::new_v4()), &cancel, |_| {}).unwrap_err();
        assert_eq!(err.code, ArchiveOpenErrorCode::IdMismatch);

        // 4. Unsupported manifest version
        let unsup = dir.path().join("unsup.notesysnote");
        {
            let file = File::create(&unsup).unwrap();
            let mut z = ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("manifest.json", opts).unwrap();
            let m = format!(r#"{{"format_version":99,"id":"{}","page_ids":["{}"]}}"#, nb.id, nb.pages[0].id);
            std::io::Write::write_all(&mut z, m.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        let err = open_notebook_authoritative(&unsup, None, &cancel, |_| {}).unwrap_err();
        assert_eq!(err.code, ArchiveOpenErrorCode::UnsupportedVersion);

        // 5. Pre-cancelled open
        let cancelled = AtomicBool::new(true);
        let err = open_notebook_authoritative(&valid, Some(nb.id), &cancelled, |_| {}).unwrap_err();
        assert_eq!(err.code, ArchiveOpenErrorCode::Cancelled);
    }
}
