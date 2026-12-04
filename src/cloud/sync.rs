//! Keeping a notebook file and its cloud copy in step.
//!
//! For every (service, notebook) pair the program remembers what the cloud copy looked like (`rev`)
//! and what the local file looked like (its SHA-256) the last time they were known to agree, and a
//! copy of that agreed file (the merge base). Comparing both to today decides what to do:
//!
//! | local changed | cloud changed | action                                  |
//! |---------------|---------------|-----------------------------------------|
//! | no            | no            | nothing                                 |
//! | yes           | no            | upload (refused if the cloud moved on)  |
//! | no            | yes           | download                                |
//! | yes           | yes           | three-way merge, then upload            |

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::merge::{Conflict, merge3};
use super::provider::{CloudProvider, RemoteFile};
use super::{CloudError, Result};
use crate::model::archive::{load_notes_archive, save_notes_archive};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncRecord {
    pub remote_id: String,
    pub remote_name: String,
    /// The cloud copy's version marker at the last sync.
    pub base_rev: String,
    /// SHA-256 (hex) of the local file at the last sync.
    pub base_hash: String,
    pub last_sync: DateTime<Utc>,
}

/// What a sync did.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Nothing,
    Uploaded,
    Downloaded,
    /// Both sides had changes and were merged.
    Merged,
    /// The cloud copy was deleted elsewhere and ours is unchanged: the link was dropped, the local file kept.
    RemoteGone,
    /// The cloud copy kept changing underneath the upload, so ours was saved beside it under this name.
    ConflictCopy(String),
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub action: Action,
    pub conflicts: Vec<Conflict>,
    /// The local file was rewritten: an open copy must be reloaded.
    pub local_changed: bool,
}

/// Persistent sync bookkeeping, one JSON file plus the merge bases.
pub struct SyncStore {
    dir: PathBuf,
    records: HashMap<String, SyncRecord>,
}

fn key(provider: &str, notebook: Uuid) -> String {
    format!("{provider}/{notebook}")
}

pub fn hash_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl SyncStore {
    pub fn open(dir: &Path) -> SyncStore {
        let records = fs::read(dir.join("sync_state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        SyncStore { dir: dir.to_path_buf(), records }
    }

    fn save(&self) -> Result<()> {
        let b = serde_json::to_vec_pretty(&self.records).map_err(|e| CloudError::Data(e.to_string()))?;
        let tmp = self.dir.join("sync_state.json.tmp");
        fs::create_dir_all(&self.dir).and_then(|_| fs::write(&tmp, b)).and_then(|_| fs::rename(&tmp, self.dir.join("sync_state.json"))).map_err(|e| CloudError::Data(format!("cannot save the sync state: {e}")))
    }

    pub fn record(&self, provider: &str, notebook: Uuid) -> Option<&SyncRecord> {
        self.records.get(&key(provider, notebook))
    }

    #[cfg(test)]
    pub fn is_synced(&self, notebook: Uuid) -> bool {
        self.records.keys().any(|k| k.ends_with(&notebook.to_string()))
    }

    pub fn forget(&mut self, provider: &str, notebook: Uuid) -> Result<()> {
        self.records.remove(&key(provider, notebook));
        let _ = fs::remove_file(self.base_path(provider, notebook));
        self.save()
    }

    fn base_path(&self, provider: &str, notebook: Uuid) -> PathBuf {
        self.dir.join("base").join(provider).join(format!("{notebook}.notes"))
    }

    fn commit(&mut self, provider: &str, notebook: Uuid, remote: &RemoteFile, local_bytes: &[u8]) -> Result<()> {
        let bp = self.base_path(provider, notebook);
        if let Some(p) = bp.parent() {
            fs::create_dir_all(p).map_err(|e| CloudError::Data(e.to_string()))?;
        }
        fs::write(&bp, local_bytes).map_err(|e| CloudError::Data(format!("cannot keep the merge base: {e}")))?;
        self.records.insert(key(provider, notebook), SyncRecord { remote_id: remote.id.clone(), remote_name: remote.name.clone(), base_rev: remote.rev.clone(), base_hash: hash_hex(local_bytes), last_sync: Utc::now() });
        self.save()
    }

    fn backup_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| CloudError::Data(e.to_string()))?;
    }
    let tmp = path.with_extension("notes.sync");
    fs::write(&tmp, bytes).and_then(|_| fs::rename(&tmp, path)).map_err(|e| CloudError::Data(format!("cannot write {}: {e}", path.display())))
}

/// Keep a copy of the local file before a sync replaces it, so a bad merge can always be undone.
fn backup_local(store: &SyncStore, notebook: Uuid, bytes: &[u8]) {
    let d = store.backup_dir();
    if fs::create_dir_all(&d).is_ok() {
        let _ = fs::write(d.join(format!("{notebook}-{}.notes", Utc::now().format("%Y%m%d-%H%M%S%3f"))), bytes);
        // Keep the five newest per notebook.
        let prefix = notebook.to_string();
        if let Ok(rd) = fs::read_dir(&d) {
            let mut mine: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix))).collect();
            mine.sort();
            while mine.len() > 5 {
                let _ = fs::remove_file(mine.remove(0));
            }
        }
    }
}

/// Bring `local_path` (the notebook `notebook`'s `.notes` file) and its cloud copy in step.
/// `name` is the file name used in the cloud, e.g. `Maths.notes`.
pub fn sync_notebook(provider: &dyn CloudProvider, store: &mut SyncStore, notebook: Uuid, name: &str, local_path: &Path) -> Result<Outcome> {
    for attempt in 0..2 {
        match sync_once(provider, store, notebook, name, local_path) {
            // The cloud copy moved while we were working: look again once.
            Err(CloudError::Conflict) if attempt == 0 => continue,
            // Still in conflict after a second look: never overwrite the other copy, keep both.
            Err(CloudError::Conflict) => return conflict_copy(provider, name, local_path),
            other => return other,
        }
    }
    Err(CloudError::Conflict)
}

/// Overwrite the cloud copy directly with the latest saved local file on close/exit (no merge or conflict copy).
pub fn push_overwrite_notebook(
    provider: &dyn CloudProvider,
    store: &mut SyncStore,
    notebook: Uuid,
    name: &str,
    local_path: &Path,
) -> Result<Outcome> {
    let pid = provider.id();
    let local = fs::read(local_path).map_err(|e| CloudError::Data(e.to_string()))?;
    for attempt in 0..2 {
        let remotes = provider.list()?;
        let record = store.record(pid, notebook).cloned();
        let remote = remotes
            .iter()
            .find(|f| record.as_ref().is_some_and(|r| r.remote_id == f.id))
            .or_else(|| remotes.iter().find(|f| f.name == name))
            .cloned();
        match provider.upload(name, &local, remote.as_ref()) {
            Ok(up) => {
                store.commit(pid, notebook, &up, &local)?;
                return Ok(Outcome { action: Action::Uploaded, conflicts: vec![], local_changed: false });
            }
            Err(CloudError::Conflict) if attempt == 0 => continue,
            Err(e) => return Err(e),
        }
    }
    Err(CloudError::Conflict)
}

/// `Note Title (Conflict Copy).notesysnote`, or `(Conflict Copy 2)` ... when that name is taken.
pub fn conflict_name(name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    let first = format!("{stem} (Conflict Copy){ext}");
    if !taken(&first) {
        return first;
    }
    (2..).map(|n| format!("{stem} (Conflict Copy {n}){ext}")).find(|c| !taken(c)).unwrap_or(first)
}

fn conflict_copy(provider: &dyn CloudProvider, name: &str, local_path: &Path) -> Result<Outcome> {
    let local = fs::read(local_path).map_err(|e| CloudError::Data(e.to_string()))?;
    let existing: Vec<String> = provider.list()?.into_iter().map(|f| f.name).collect();
    let copy = conflict_name(name, &|n| existing.iter().any(|e| e == n));
    provider.upload(&copy, &local, None)?;
    Ok(Outcome { action: Action::ConflictCopy(copy), conflicts: vec![], local_changed: false })
}

fn sync_once(provider: &dyn CloudProvider, store: &mut SyncStore, notebook: Uuid, name: &str, local_path: &Path) -> Result<Outcome> {
    let pid = provider.id();
    let local = fs::read(local_path).ok();
    let record = store.record(pid, notebook).cloned();
    let remotes = provider.list()?;
    let remote = remotes.iter().find(|f| record.as_ref().is_some_and(|r| r.remote_id == f.id)).or_else(|| remotes.iter().find(|f| f.name == name)).cloned();
    let done = |action, conflicts, local_changed| Ok(Outcome { action, conflicts, local_changed });

    let Some(local) = local else {
        // Nothing here: fetch the cloud copy if there is one.
        let Some(r) = remote else { return Err(CloudError::Data("there is nothing to sync: no local file and no cloud copy".into())) };
        let bytes = provider.download(&r)?;
        write_atomic(local_path, &bytes)?;
        store.commit(pid, notebook, &r, &bytes)?;
        return done(Action::Downloaded, vec![], true);
    };
    let local_hash = hash_hex(&local);

    let Some(remote) = remote else {
        return match record {
            Some(rec) if rec.base_hash == local_hash => {
                // Deleted in the cloud, untouched here: stop syncing, keep the file.
                store.forget(pid, notebook)?;
                done(Action::RemoteGone, vec![], false)
            }
            _ => {
                let up = provider.upload(name, &local, None)?;
                store.commit(pid, notebook, &up, &local)?;
                done(Action::Uploaded, vec![], false)
            }
        };
    };

    let Some(rec) = record else {
        // First contact with a cloud copy that already exists.
        let rbytes = provider.download(&remote)?;
        if rbytes == local {
            store.commit(pid, notebook, &remote, &local)?;
            return done(Action::Nothing, vec![], false);
        }
        return merge_and_upload(provider, store, notebook, name, local_path, &local, &remote, &rbytes, None);
    };

    let local_changed = rec.base_hash != local_hash;
    let remote_changed = rec.base_rev != remote.rev;
    match (local_changed, remote_changed) {
        (false, false) => done(Action::Nothing, vec![], false),
        (true, false) => {
            let up = provider.upload(name, &local, Some(&remote))?;
            store.commit(pid, notebook, &up, &local)?;
            done(Action::Uploaded, vec![], false)
        }
        (false, true) => {
            let bytes = provider.download(&remote)?;
            backup_local(store, notebook, &local);
            write_atomic(local_path, &bytes)?;
            store.commit(pid, notebook, &remote, &bytes)?;
            done(Action::Downloaded, vec![], true)
        }
        (true, true) => {
            let rbytes = provider.download(&remote)?;
            let base = fs::read(store.base_path(pid, notebook)).ok();
            merge_and_upload(provider, store, notebook, name, local_path, &local, &remote, &rbytes, base.as_deref())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn merge_and_upload(provider: &dyn CloudProvider, store: &mut SyncStore, notebook: Uuid, name: &str, local_path: &Path, local: &[u8], remote: &RemoteFile, rbytes: &[u8], base: Option<&[u8]>) -> Result<Outcome> {
    let pid = provider.id();
    // The merge works on files: put the three copies side by side in a scratch folder.
    let tmp = tempfile::tempdir().map_err(|e| CloudError::Data(e.to_string()))?;
    let put = |n: &str, b: &[u8]| -> Result<PathBuf> {
        let p = tmp.path().join(n);
        fs::write(&p, b).map_err(|e| CloudError::Data(e.to_string()))?;
        Ok(p)
    };
    let (lp, rp) = (put("local.notes", local)?, put("remote.notes", rbytes)?);
    let load = |p: &Path| load_notes_archive(p).map_err(|e| CloudError::Data(format!("cannot read a copy of the notebook for merging: {e}")));
    let (ln, la) = match load(&lp) {
        Ok(v) => v,
        Err(e) => return Err(keep_cloud_copy_aside(local_path, rbytes, e)),
    };
    let (rn, ra) = match load(&rp) {
        Ok(v) => v,
        Err(e) => return Err(keep_cloud_copy_aside(local_path, rbytes, e)),
    };
    let base_nb = match base {
        Some(b) => load(&put("base.notes", b)?).ok().map(|(n, _)| n),
        None => None,
    };
    let merged = merge3(base_nb.as_ref(), &ln, &rn, &la, &ra);
    let out = tmp.path().join("merged.notesysnote");
    save_notes_archive(&out, &merged.notebook, &merged.assets).map_err(|e| CloudError::Data(format!("cannot write the merged notebook: {e}")))?;
    let bytes = fs::read(&out).map_err(|e| CloudError::Data(e.to_string()))?;
    let up = provider.upload(name, &bytes, Some(remote))?;
    backup_local(store, notebook, local);
    write_atomic(local_path, &bytes)?;
    store.commit(pid, notebook, &up, &bytes)?;
    Ok(Outcome { action: Action::Merged, conflicts: merged.conflicts, local_changed: true })
}

/// A copy that cannot be merged (locked with a password, damaged) is saved next to the local file
/// under a clearly different name; nothing is overwritten.
fn keep_cloud_copy_aside(local_path: &Path, rbytes: &[u8], cause: CloudError) -> CloudError {
    let stem = local_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "notebook".into());
    let aside = local_path.with_file_name(format!("{stem} (cloud copy {}).notes", Utc::now().format("%Y-%m-%d %H%M")));
    match fs::write(&aside, rbytes) {
        Ok(()) => CloudError::Data(format!("{cause}. The cloud version was saved as {} and nothing was overwritten.", aside.display())),
        Err(e) => CloudError::Data(format!("{cause}. It could not be saved aside either: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::provider::LocalFolder;
    use super::*;
    use crate::model::archive::NotebookAssets;
    use crate::model::document::{CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme};

    struct Rig {
        _tmp: tempfile::TempDir,
        provider: LocalFolder,
        store: SyncStore,
        local: PathBuf,
        id: Uuid,
        nb: Notebook,
    }

    fn rig() -> Rig {
        let tmp = tempfile::tempdir().unwrap();
        let provider = LocalFolder::new(&tmp.path().join("cloud"), "Test cloud");
        let store = SyncStore::open(&tmp.path().join("state"));
        let mut nb = Notebook::new("Sync me", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
        let local = tmp.path().join("local").join("sync-me.notes");
        fs::create_dir_all(local.parent().unwrap()).unwrap();
        save_notes_archive(&local, &nb, &NotebookAssets::default()).unwrap();
        Rig { _tmp: tmp, provider, store, local, id: nb.id, nb }
    }

    impl Rig {
        fn sync(&mut self) -> Outcome {
            sync_notebook(&self.provider, &mut self.store, self.id, "Sync me.notes", &self.local).unwrap()
        }
        fn edit_local(&mut self, page: usize, w: f32) {
            let (mut nb, a) = load_notes_archive(&self.local).unwrap();
            nb.pages[page].width_mm = w;
            save_notes_archive(&self.local, &nb, &a).unwrap();
        }
        /// Another computer edits the cloud copy.
        fn edit_remote(&mut self, page: usize, w: f32) {
            let f = self.provider.list().unwrap().remove(0);
            let bytes = self.provider.download(&f).unwrap();
            let p = self._tmp.path().join("other.notes");
            fs::write(&p, bytes).unwrap();
            let (mut nb, a) = load_notes_archive(&p).unwrap();
            nb.pages[page].width_mm = w;
            save_notes_archive(&p, &nb, &a).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
            self.provider.upload(&f.name, &fs::read(&p).unwrap(), Some(&f)).unwrap();
        }
        fn local_pages(&self) -> Vec<f32> {
            load_notes_archive(&self.local).unwrap().0.pages.iter().map(|p| p.width_mm).collect()
        }
    }

    #[test]
    fn a_first_sync_uploads_and_an_unchanged_one_does_nothing() {
        let mut r = rig();
        assert_eq!(r.sync().action, Action::Uploaded);
        assert_eq!(r.provider.list().unwrap().len(), 1);
        assert!(r.store.is_synced(r.id));
        assert_eq!(r.sync().action, Action::Nothing);
    }

    #[test]
    fn a_local_edit_is_uploaded_and_a_cloud_edit_is_downloaded() {
        let mut r = rig();
        r.sync();
        r.edit_local(0, 150.0);
        assert_eq!(r.sync().action, Action::Uploaded);
        let f = r.provider.list().unwrap().remove(0);
        assert_eq!(f.size, fs::metadata(&r.local).unwrap().len());
        r.edit_remote(1, 175.0);
        let o = r.sync();
        assert_eq!(o.action, Action::Downloaded);
        assert!(o.local_changed);
        assert_eq!(r.local_pages()[1], 175.0);
        assert_eq!(r.sync().action, Action::Nothing);
        assert!(r.store.backup_dir().read_dir().unwrap().count() >= 1, "the replaced local file is kept as a backup");
    }

    #[test]
    fn edits_on_both_sides_are_merged_not_overwritten() {
        let mut r = rig();
        r.sync();
        r.edit_local(0, 111.0);
        r.edit_remote(1, 222.0);
        let o = r.sync();
        assert_eq!(o.action, Action::Merged);
        assert!(o.conflicts.is_empty(), "{:?}", o.conflicts);
        assert_eq!(r.local_pages(), vec![111.0, 222.0]);
        // The merged result is also what the cloud holds now.
        let f = r.provider.list().unwrap().remove(0);
        assert_eq!(hash_hex(&r.provider.download(&f).unwrap()), hash_hex(&fs::read(&r.local).unwrap()));
        assert_eq!(r.sync().action, Action::Nothing);
    }

    #[test]
    fn the_same_page_edited_twice_keeps_both_versions() {
        let mut r = rig();
        r.sync();
        r.edit_local(0, 111.0);
        r.edit_remote(0, 222.0);
        let o = r.sync();
        assert_eq!(o.action, Action::Merged);
        assert_eq!(o.conflicts.len(), 1);
        assert_eq!(r.local_pages(), vec![111.0, 222.0, r.nb.pages[1].width_mm], "our page, the cloud's copy, then the untouched page");
    }

    #[test]
    fn a_cloud_copy_deleted_elsewhere_stops_syncing_but_keeps_the_file() {
        let mut r = rig();
        r.sync();
        let f = r.provider.list().unwrap().remove(0);
        r.provider.trash(&f).unwrap();
        let o = r.sync();
        assert_eq!(o.action, Action::RemoteGone);
        assert!(r.local.exists());
        assert!(!r.store.is_synced(r.id));
        // And if we had edited it meanwhile, it is simply uploaded again.
        r.edit_local(0, 99.0);
        assert_eq!(r.sync().action, Action::Uploaded);
    }

    #[test]
    fn linking_to_an_existing_cloud_copy_without_a_base_merges_and_a_missing_local_file_downloads() {
        let mut r = rig();
        r.sync();
        // A new computer: same cloud, no history here, and a different local file.
        let mut other = SyncStore::open(&r._tmp.path().join("state2"));
        let p2 = r._tmp.path().join("second.notes");
        let o = sync_notebook(&r.provider, &mut other, r.id, "Sync me.notes", &p2).unwrap();
        assert_eq!(o.action, Action::Downloaded, "nothing local yet: just fetch");
        assert_eq!(fs::read(&p2).unwrap(), fs::read(&r.local).unwrap());
        // Same notebook edited here before linking: merged, nothing lost.
        let mut third = SyncStore::open(&r._tmp.path().join("state3"));
        let p3 = r._tmp.path().join("third.notes");
        fs::copy(&r.local, &p3).unwrap();
        let (mut nb, a) = load_notes_archive(&p3).unwrap();
        nb.pages[0].width_mm = 123.0;
        save_notes_archive(&p3, &nb, &a).unwrap();
        let o = sync_notebook(&r.provider, &mut third, r.id, "Sync me.notes", &p3).unwrap();
        assert_eq!(o.action, Action::Merged);
        assert_eq!(load_notes_archive(&p3).unwrap().0.pages[0].width_mm, 123.0);
    }

    #[test]
    fn an_unreadable_cloud_copy_is_saved_aside_and_nothing_is_overwritten() {
        let mut r = rig();
        r.sync();
        r.edit_local(0, 42.0);
        // Corrupt the cloud copy behind the store's back.
        let f = r.provider.list().unwrap().remove(0);
        std::thread::sleep(std::time::Duration::from_millis(15));
        r.provider.upload(&f.name, b"this is not a notebook", Some(&f)).unwrap();
        let before = fs::read(&r.local).unwrap();
        let e = sync_notebook(&r.provider, &mut r.store, r.id, "Sync me.notes", &r.local).unwrap_err();
        assert!(e.to_string().contains("cloud copy"), "{e}");
        assert_eq!(fs::read(&r.local).unwrap(), before, "the local file is untouched");
        assert!(fs::read_dir(r.local.parent().unwrap()).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().contains("(cloud copy")));
    }

    #[test]
    fn only_the_five_newest_backups_are_kept() {
        let r = rig();
        for i in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(4));
            backup_local(&r.store, r.id, &[i]);
        }
        assert_eq!(r.store.backup_dir().read_dir().unwrap().count(), 5);
    }

    #[test]
    fn state_survives_a_restart() {
        let mut r = rig();
        r.sync();
        let reopened = SyncStore::open(&r._tmp.path().join("state"));
        assert!(reopened.record("folder", r.id).is_some());
        assert!(reopened.base_path("folder", r.id).exists());
    }
}

#[cfg(test)]
mod conflict_copy_tests {
    use super::*;

    #[test]
    fn conflict_names_follow_the_brief_and_never_repeat() {
        let taken = |n: &str| n == "Note Title (Conflict Copy).notesysnote";
        assert_eq!(conflict_name("Note Title.notesysnote", &|_| false), "Note Title (Conflict Copy).notesysnote");
        assert_eq!(conflict_name("Note Title.notesysnote", &taken), "Note Title (Conflict Copy 2).notesysnote");
        assert_eq!(conflict_name("plain", &|_| false), "plain (Conflict Copy)");
    }

    /// A provider whose conditional upload always loses the race.
    struct Racing(super::super::provider::LocalFolder);
    impl CloudProvider for Racing {
        fn id(&self) -> &'static str { "folder" }
        fn list(&self) -> Result<Vec<RemoteFile>> { self.0.list() }
        fn download(&self, f: &RemoteFile) -> Result<Vec<u8>> { self.0.download(f) }
        fn upload(&self, name: &str, data: &[u8], existing: Option<&RemoteFile>) -> Result<RemoteFile> {
            if existing.is_some() { Err(CloudError::Conflict) } else { self.0.upload(name, data, None) }
        }
        fn trash(&self, f: &RemoteFile) -> Result<()> { self.0.trash(f) }
        fn share_link(&self, f: &RemoteFile) -> Result<String> { self.0.share_link(f) }
    }

    #[test]
    fn a_note_that_keeps_conflicting_is_saved_beside_the_cloud_copy() {
        use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};
        let tmp = tempfile::tempdir().unwrap();
        let inner = super::super::provider::LocalFolder::new(&tmp.path().join("cloud"), "t");
        let nb = Notebook::new("Race", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let local = tmp.path().join("race.notesysnote");
        crate::model::archive::save_notes_archive(&local, &nb, &crate::model::archive::NotebookAssets::default()).unwrap();
        let mut theirs = nb.clone();
        theirs.pages[0].width_mm = 123.0;
        let theirs_bytes = crate::model::archive::encode_notesysnote(&theirs, &crate::model::archive::NotebookAssets::default()).unwrap();
        inner.upload("Race.notesysnote", &theirs_bytes, None).unwrap();
        let p = Racing(inner);
        let mut store = SyncStore::open(&tmp.path().join("state"));
        let o = sync_notebook(&p, &mut store, nb.id, "Race.notesysnote", &local).unwrap();
        assert_eq!(o.action, Action::ConflictCopy("Race (Conflict Copy).notesysnote".into()));
        let names: Vec<String> = p.list().unwrap().into_iter().map(|f| f.name).collect();
        assert!(names.contains(&"Race.notesysnote".to_string()) && names.contains(&"Race (Conflict Copy).notesysnote".to_string()), "{names:?}");
        assert_eq!(p.download(&p.list().unwrap().into_iter().find(|f| f.name == "Race.notesysnote").unwrap()).unwrap(), theirs_bytes, "the cloud copy is untouched");
    }

    #[test]
    fn push_overwrite_notebook_replaces_remote_with_latest_local() {
        use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};
        let tmp = tempfile::tempdir().unwrap();
        let p = super::super::provider::LocalFolder::new(&tmp.path().join("cloud"), "t");
        let mut nb = Notebook::new("Overwrite", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let local = tmp.path().join("overwrite.notesysnote");

        // Initial remote version differs from local edit
        let mut remote_nb = nb.clone();
        remote_nb.pages[0].width_mm = 111.0;
        let remote_bytes = crate::model::archive::encode_notesysnote(&remote_nb, &crate::model::archive::NotebookAssets::default()).unwrap();
        p.upload("Overwrite.notesysnote", &remote_bytes, None).unwrap();

        // Latest closed local version
        nb.pages[0].width_mm = 222.0;
        crate::model::archive::save_notes_archive(&local, &nb, &crate::model::archive::NotebookAssets::default()).unwrap();
        let expected = fs::read(&local).unwrap();

        let mut store = SyncStore::open(&tmp.path().join("state"));
        let outcome = push_overwrite_notebook(&p, &mut store, nb.id, "Overwrite.notesysnote", &local).unwrap();
        assert_eq!(outcome.action, Action::Uploaded);
        let remote_now = p.list().unwrap().into_iter().find(|f| f.name == "Overwrite.notesysnote").unwrap();
        assert_eq!(p.download(&remote_now).unwrap(), expected);
    }
}
