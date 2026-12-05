//! The brush library: imported Procreate brushes, stored on disk and registered in memory.
//!
//! * On disk: `<app data>/brushes/<uuid>/{brush.json, shape.png, grain.png}`.
//! * In notebooks: every brush a notebook's strokes use is copied into the `.notes` archive under
//!   `brushes/<uuid>/`, so a notebook looks the same on another computer. Embedded brushes are
//!   registered for the session but are not added to the library.
//! * A stroke that references a brush that cannot be found falls back to the HB pencil.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use uuid::Uuid;

use crate::engine::graphite::StampBrush;
use crate::engine::procreate;

#[derive(Default)]
struct Registry {
    map: HashMap<Uuid, Arc<StampBrush>>,
    /// Brushes whose `brush.json` was loaded at startup, awaiting lazy PNG decode (`shape.png`/`grain.png`) on first use.
    pending: HashMap<Uuid, PathBuf>,
    /// IDs saved in the user's library (as opposed to ones merely embedded in an open notebook).
    library: Vec<Uuid>,
}

fn reg() -> &'static RwLock<Registry> {
    static R: OnceLock<RwLock<Registry>> = OnceLock::new();
    R.get_or_init(|| RwLock::new(Registry::default()))
}

pub fn brushes_dir() -> PathBuf {
    super::archive::app_data_dir().join("brushes")
}

/// Result of an import, for telling the user what happened.
#[derive(Debug, Clone, Default)]
pub struct ImportReport {
    pub added: Vec<(Uuid, String)>,
    pub skipped: Vec<String>,
}

// ---- file form (shared by the disk library and notebook archives) -----------------------------

/// The files that make up one brush: `brush.json`, plus `shape.png` / `grain.png` when present.
pub fn to_files(brush: &StampBrush) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let mut light = brush.clone();
    let shape = light.shape_png.take();
    let grain = light.grain_png.take();
    let mut out = vec![("brush.json", serde_json::to_vec(&light).map_err(|e| e.to_string())?)];
    if let Some(s) = shape {
        out.push(("shape.png", s));
    }
    if let Some(g) = grain {
        out.push(("grain.png", g));
    }
    Ok(out)
}

pub fn from_files(files: &HashMap<String, Vec<u8>>) -> Option<StampBrush> {
    let mut b: StampBrush = serde_json::from_slice(files.get("brush.json")?).ok()?;
    b.shape_png = files.get("shape.png").cloned();
    b.grain_png = files.get("grain.png").cloned();
    b.hydrate();
    Some(b)
}

// ---- registry ---------------------------------------------------------------------------------

pub fn get(id: Uuid) -> Option<Arc<StampBrush>> {
    let dir_opt = {
        let r = reg().read().ok()?;
        if let Some(dir) = r.pending.get(&id) {
            Some(dir.clone())
        } else {
            return r.map.get(&id).cloned();
        }
    };
    if let Some(dir) = dir_opt {
        // Decode PNG textures outside the registry lock on first use.
        let shape_png = fs::read(dir.join("shape.png")).ok();
        let grain_png = fs::read(dir.join("grain.png")).ok();
        let mut r = reg().write().ok()?;
        if r.pending.remove(&id).is_some()
            && let Some(existing) = r.map.get(&id)
        {
            let mut hydrated = (**existing).clone();
            hydrated.shape_png = shape_png;
            hydrated.grain_png = grain_png;
            hydrated.hydrate();
            let arc = Arc::new(hydrated);
            r.map.insert(id, arc.clone());
            return Some(arc);
        }
        return r.map.get(&id).cloned();
    }
    None
}

pub fn contains(id: Uuid) -> bool {
    reg().read().map(|r| r.map.contains_key(&id)).unwrap_or(false)
}

/// The library brushes, in the order they were added.
pub fn list() -> Vec<(Uuid, String)> {
    let r = reg().read().unwrap_or_else(|e| e.into_inner());
    r.library.iter().filter_map(|id| r.map.get(id).map(|b| (*id, b.name.clone()))).collect()
}

/// Register a brush for this session only (used for brushes embedded in a notebook).
pub fn register_embedded(id: Uuid, brush: StampBrush) {
    let mut r = reg().write().unwrap_or_else(|e| e.into_inner());
    r.pending.remove(&id);
    r.map.entry(id).or_insert_with(|| Arc::new(brush));
}

fn save_dir(dir: &Path, brush: &StampBrush) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (name, bytes) in to_files(brush)? {
        fs::write(dir.join(name), bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn add_to_library_in(root: &Path, brush: StampBrush) -> Result<Uuid, String> {
    let id = Uuid::new_v4();
    save_dir(&root.join(id.to_string()), &brush)?;
    let mut r = reg().write().unwrap_or_else(|e| e.into_inner());
    r.pending.remove(&id);
    r.map.insert(id, Arc::new(brush));
    r.library.push(id);
    Ok(id)
}

/// Remove a brush from the library. Strokes that used it keep working inside notebooks that
/// embed it, and fall back to HB elsewhere.
pub fn remove_from_library(id: Uuid) {
    remove_from_library_in(&brushes_dir(), id)
}

pub(crate) fn remove_from_library_in(root: &Path, id: Uuid) {
    let _ = fs::remove_dir_all(root.join(id.to_string()));
    let mut r = reg().write().unwrap_or_else(|e| e.into_inner());
    r.pending.remove(&id);
    r.library.retain(|x| *x != id);
    // Keep the in-memory copy so open notebooks still draw it this session.
}

/// Load brush metadata for every brush saved in the library (call once at start-up).
/// PNG textures (`shape.png`/`grain.png`) are hydrated lazily on first `get(id)`.
pub fn load_library() {
    load_library_from(&brushes_dir())
}

pub(crate) fn load_library_from(root: &Path) {
    let Ok(rd) = fs::read_dir(root) else { return };
    let mut found: Vec<(std::time::SystemTime, Uuid, StampBrush, PathBuf)> = Vec::new();
    for e in rd.flatten() {
        let Ok(id) = Uuid::parse_str(&e.file_name().to_string_lossy()) else { continue };
        let dir = e.path();
        let json_path = dir.join("brush.json");
        let Ok(json_bytes) = fs::read(&json_path) else { continue };
        let Ok(b) = serde_json::from_slice::<StampBrush>(&json_bytes) else { continue };
        let t = fs::metadata(&json_path).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        found.push((t, id, b, dir));
    }
    found.sort_by_key(|f| f.0);
    let mut r = reg().write().unwrap_or_else(|e| e.into_inner());
    for (_, id, b, dir) in found {
        r.map.insert(id, Arc::new(b));
        r.pending.insert(id, dir);
        if !r.library.contains(&id) {
            r.library.push(id);
        }
    }
}

/// Import a `.brush` / `.brushset` file into the library.
pub fn import_file(path: &Path) -> Result<ImportReport, String> {
    import_file_into(path, &brushes_dir())
}

pub(crate) fn import_file_into(path: &Path, root: &Path) -> Result<ImportReport, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let (brushes, skipped) = procreate::import_bytes(&bytes).map_err(|e| e.to_string())?;
    let mut report = ImportReport { added: Vec::new(), skipped };
    for b in brushes {
        let name = b.name.clone();
        match add_to_library_in(root, b) {
            Ok(id) => report.added.push((id, name)),
            Err(e) => report.skipped.push(format!("{name}: {e}")),
        }
    }
    Ok(report)
}

#[cfg(test)]
pub(crate) fn forget_everywhere(id: Uuid) {
    let mut r = reg().write().unwrap();
    r.map.remove(&id);
    r.library.retain(|x| *x != id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::graphite::{Curve, PencilGrade};

    fn sample_brush(name: &str) -> StampBrush {
        let mut b = StampBrush { name: name.into(), spacing: 0.11, size_curve: Curve::line((0.1, 0.0), (0.9, 1.0)), ..Default::default() };
        b.grain_png = PencilGrade::Hb.brush().grain.as_ref().map(|g| g.encode_png());
        b.hydrate();
        b
    }

    #[test]
    fn files_round_trip_keeps_settings_and_textures() {
        let b = sample_brush("Round trip");
        let files: HashMap<String, Vec<u8>> = to_files(&b).unwrap().into_iter().map(|(n, v)| (n.to_string(), v)).collect();
        assert!(files.contains_key("grain.png") && !files.contains_key("shape.png"));
        // textures are stored as PNG files, not inside the JSON
        assert!(files["brush.json"].len() < 2000, "json is {} bytes", files["brush.json"].len());
        let back = from_files(&files).unwrap();
        assert_eq!(back.name, "Round trip");
        assert!((back.spacing - 0.11).abs() < 1e-6);
        assert!(back.grain.is_some());
    }

    #[test]
    fn library_persists_and_reloads_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let id = add_to_library_in(dir.path(), sample_brush("Persisted")).unwrap();
        assert!(dir.path().join(id.to_string()).join("brush.json").exists());
        assert!(list().iter().any(|(i, n)| *i == id && n == "Persisted"));
        // simulate a restart: forget it, then reload from disk
        {
            let mut r = reg().write().unwrap();
            r.map.remove(&id);
            r.library.retain(|x| *x != id);
        }
        assert!(get(id).is_none());
        load_library_from(dir.path());
        assert_eq!(get(id).unwrap().name, "Persisted");
    }

    #[test]
    fn removing_deletes_the_files_and_the_list_entry() {
        let dir = tempfile::tempdir().unwrap();
        let id = add_to_library_in(dir.path(), sample_brush("Gone")).unwrap();
        remove_from_library_in(dir.path(), id);
        assert!(!dir.path().join(id.to_string()).exists());
        assert!(!list().iter().any(|(i, _)| *i == id));
    }

    #[test]
    fn embedded_brushes_do_not_join_the_library() {
        let id = Uuid::new_v4();
        register_embedded(id, sample_brush("Embedded"));
        assert!(contains(id));
        assert!(!list().iter().any(|(i, _)| *i == id));
    }

    #[test]
    fn importing_a_real_brush_file_adds_it() {
        let dir = tempfile::tempdir().unwrap();
        let archive = include_bytes!("../../tests/fixtures/hb_pencil.archive");
        let zip_path = dir.path().join("hb.brush");
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            z.start_file("Brush.archive", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(archive).unwrap();
            z.finish().unwrap();
        }
        let lib = dir.path().join("lib");
        let report = import_file_into(&zip_path, &lib).unwrap();
        assert_eq!(report.added.len(), 1);
        assert_eq!(report.added[0].1, "STAEDTLER Tradition HB Pencil");
        assert!(report.skipped.is_empty());
        assert!(import_file_into(&dir.path().join("missing.brush"), &lib).is_err());
    }
}
