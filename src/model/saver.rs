//! Saving without stalling the editor. A save is a *snapshot* handed to one background thread:
//! taking it costs the UI thread a clone of the page list (stroke samples and asset files are shared,
//! not copied); serializing, rendering thumbnails, compressing, writing and the final atomic rename
//! all happen on the worker. The file on disk is only ever replaced by a complete, synced file.
//!
//! * One job per notebook is ever queued: a newer snapshot replaces an older one that has not
//!   started yet, so a slow disk cannot build a backlog.
//! * Edits made while a save runs are not in that save; the caller keeps the document dirty and
//!   the next save picks them up.
//! * Failures come back as an `Outcome` with an error and leave the previous file untouched.
//! * Dropping the `Saver` finishes whatever is queued first.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::archive::{AssetMap, build_notebook_meta};
use super::document::Notebook;
use super::library::NotebookMeta;

pub struct Job {
    pub id: Uuid,
    pub path: PathBuf,
    pub notebook: Notebook,
    pub assets: AssetMap,
    /// `notebook.revision` when the snapshot was taken.
    pub rev: u64,
}

pub struct Saved {
    #[allow(dead_code)]
    pub size: u64,
    pub meta: NotebookMeta,
}

pub struct Outcome {
    pub id: Uuid,
    pub rev: u64,
    pub result: Result<Saved, String>,
    /// How long the worker took (not the UI thread).
    pub took: Duration,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    running: Option<Uuid>,
    done: Vec<Outcome>,
    forget: Vec<Uuid>,
    quit: bool,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

/// Called on the worker just before a job is written; tests use it to hold a save mid-flight.
pub type Hook = Arc<dyn Fn(&Job) + Send + Sync>;

pub struct Saver {
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl Saver {
    /// `wake` runs after every finished job (the app uses it to request a repaint).
    pub fn new(wake: Option<Box<dyn Fn() + Send + Sync>>) -> Self {
        Self::with_hook(wake, None)
    }

    pub fn with_hook(wake: Option<Box<dyn Fn() + Send + Sync>>, hook: Option<Hook>) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), cv: Condvar::new() });
        let s = shared.clone();
        let handle = match std::thread::Builder::new()
            .name("notesys-saver".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || worker(s, wake, hook))
        {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("[notesys-saver] Failed to spawn background save worker: {e}");
                None
            }
        };
        Self { shared, handle }
    }

    /// Queue a snapshot. A queued job for the same notebook that has not started is replaced.
    pub fn submit(&self, job: Job) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if self.handle.is_none() {
            st.done.push(Outcome {
                id: job.id,
                rev: job.rev,
                result: Err("Background save worker unavailable.".into()),
                took: Duration::ZERO,
            });
            return;
        }
        match st.queue.iter_mut().find(|j| j.id == job.id) {
            Some(slot) => *slot = job,
            None => st.queue.push_back(job),
        }
        drop(st);
        self.shared.cv.notify_all();
    }

    #[cfg(test)]
    pub fn is_busy(&self, id: Uuid) -> bool {
        let st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.running == Some(id) || st.queue.iter().any(|j| j.id == id)
    }

    pub fn any_busy(&self) -> bool {
        let st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.running.is_some() || !st.queue.is_empty()
    }

    /// Finished jobs since the last call.
    pub fn drain(&self) -> Vec<Outcome> {
        std::mem::take(&mut self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).done)
    }

    /// Drop a queued (not yet started) job for `id` and wait for a running one to finish, so a
    /// synchronous save that follows cannot be overwritten by an older snapshot. False on timeout.
    pub fn settle(&self, id: Uuid, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.retain(|j| j.id != id);
        while st.running == Some(id) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            st = self.shared.cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    /// Wait until `id` has no queued or running save on the single serialized worker.
    pub fn wait_for_doc(&self, id: Uuid, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.running == Some(id) || st.queue.iter().any(|j| j.id == id) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            st = self.shared.cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    /// Wait until nothing is queued or running. False on timeout.
    pub fn wait_all(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.running.is_some() || !st.queue.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            st = self.shared.cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    /// The notebook was closed: the worker may drop what it remembers about it.
    pub fn forget(&self, id: Uuid) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).forget.push(id);
        self.shared.cv.notify_all();
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).quit = true;
        self.shared.cv.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn worker(shared: Arc<Shared>, wake: Option<Box<dyn Fn() + Send + Sync>>, hook: Option<Hook>) {
    // What each notebook's assets and pages looked like at its last save: unchanged pages and
    // assets are skipped without JSON serialization or CRC32 hashing.
    let mut known: HashMap<Uuid, AssetMap> = HashMap::new();
    let mut known_pages: HashMap<Uuid, HashMap<Uuid, super::document::Page>> = HashMap::new();
    loop {
        let job = {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                for id in std::mem::take(&mut st.forget) {
                    known.remove(&id);
                    known_pages.remove(&id);
                }
                if let Some(j) = st.queue.pop_front() {
                    st.running = Some(j.id);
                    break Some(j);
                }
                if st.quit {
                    break None;
                }
                st = shared.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(job) = job else { return };
        if let Some(h) = &hook {
            h(&job);
        }
        let t0 = Instant::now();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let size = super::archive::save_notes_archive_incremental_with_pages(
                &job.path,
                &job.notebook,
                &job.assets,
                known.get(&job.id),
                known_pages.get(&job.id),
            )?;
            let meta = build_notebook_meta(&job.notebook, size);
            Ok::<Saved, String>(Saved { size, meta })
        }))
        .unwrap_or_else(|_| Err("internal error while saving".to_string()));
        if result.is_ok() {
            known.insert(job.id, job.assets);
            let page_map = job.notebook.pages.into_iter().map(|p| (p.id, p)).collect();
            known_pages.insert(job.id, page_map);
        }
        let outcome = Outcome {
            id: job.id,
            rev: job.rev,
            result,
            took: t0.elapsed(),
        };
        {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.done.push(outcome);
            st.running = None;
        }
        shared.cv.notify_all();
        if let Some(w) = &wake {
            w();
        }
    }
}

/// Writes the library index in the background. Only the newest snapshot is written; earlier ones
/// that have not started are skipped, so a burst of UI actions costs one write.
pub struct LibraryWriter {
    shared: Arc<(Mutex<LwState>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct LwState {
    pending: Option<super::library::LibraryIndex>,
    writing: bool,
    quit: bool,
    error: Option<String>,
}

impl LibraryWriter {
    pub fn new() -> Self {
        Self::with_target(None)
    }

    /// Write to `target` instead of the library index in the data folder (tests).
    pub fn with_target(target: Option<PathBuf>) -> Self {
        let shared = Arc::new((Mutex::new(LwState::default()), Condvar::new()));
        let s = shared.clone();
        let handle = std::thread::Builder::new()
            .name("notesys-library".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || lw_worker(s, target))
            .ok();
        Self { shared, handle }
    }

    pub fn write(&self, index: super::library::LibraryIndex) {
        let (m, cv) = &*self.shared;
        if self.handle.is_none() {
            // No worker thread (spawn failed): write right here rather than never.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::archive::save_library_index(&index)))
                .unwrap_or_else(|_| Err("internal error while writing the library index".to_string()));
            if let Err(e) = result {
                m.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
            }
            return;
        }
        m.lock().unwrap_or_else(|e| e.into_inner()).pending = Some(index);
        cv.notify_all();
    }

    /// Wait until everything handed over has reached the disk. Gives up after 15 s (a stalled
    /// network drive must not freeze the window) and reports that as an error.
    pub fn flush(&self) {
        self.flush_timeout(Duration::from_secs(15));
    }

    /// Like `flush`, with a deadline. False if the write did not finish in time.
    pub fn flush_timeout(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let (m, cv) = &*self.shared;
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        while st.pending.is_some() || st.writing {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                st.error.get_or_insert_with(|| "The library index is taking unusually long to save.".to_string());
                return false;
            }
            st = cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    pub fn take_error(&self) -> Option<String> {
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner()).error.take()
    }
}

impl Default for LibraryWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LibraryWriter {
    fn drop(&mut self) {
        let (m, cv) = &*self.shared;
        m.lock().unwrap_or_else(|e| e.into_inner()).quit = true;
        cv.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn lw_worker(shared: Arc<(Mutex<LwState>, Condvar)>, target: Option<PathBuf>) {
    let (m, cv) = &*shared;
    loop {
        let index = {
            let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(i) = st.pending.take() {
                    st.writing = true;
                    break Some(i);
                }
                if st.quit {
                    break None;
                }
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(index) = index else { return };
        // A panic must not kill this thread with `writing` set: `flush` would then wait forever.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &target {
            Some(p) => super::archive::save_library_index_to(p, &index),
            None => super::archive::save_library_index(&index),
        }))
        .unwrap_or_else(|_| Err("internal error while writing the library index".to_string()));
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        st.writing = false;
        if let Err(e) = result {
            st.error = Some(e);
        }
        drop(st);
        cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::archive::{NotebookAssets, load_notes_archive, save_notes_archive};
    use crate::model::document::{CoverStyle, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample};
    use std::io::Read;
    use std::sync::mpsc;

    fn notebook(pages: usize, strokes: usize) -> Notebook {
        let mut nb = Notebook::new("Saver test", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        while nb.pages.len() < pages {
            let mut p = nb.pages[0].clone();
            p.id = Uuid::new_v4();
            nb.pages.push(p);
        }
        for (pi, page) in nb.pages.iter_mut().enumerate() {
            for i in 0..strokes {
                page.strokes.push(stroke(10.0 + i as f32, 20.0 + pi as f32));
            }
        }
        nb
    }

    fn stroke(x: f32, y: f32) -> Stroke {
        let samples = (0..20).map(|k| StrokeSample { x: x + k as f32 * 0.5, y: y + (k as f32 * 0.3).sin(), pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: k * 8 }).collect();
        Stroke::new(PenTool::FountainPen, RgbaColor::rgb(10, 20, 30), 0.5, samples)
    }

    fn assets(n: usize) -> AssetMap {
        let mut a = AssetMap::default();
        for i in 0..n {
            a.insert(format!("img_{i}.png"), (0..4000u32).map(|v| ((v * 31 + i as u32) % 251) as u8).collect());
        }
        a
    }

    fn job(id: Uuid, path: &std::path::Path, nb: &Notebook, assets: &AssetMap) -> Job {
        Job { id, path: path.to_path_buf(), notebook: nb.clone(), assets: assets.clone(), rev: nb.revision }
    }

    fn pages_json(nb: &Notebook) -> Vec<String> {
        nb.pages.iter().map(|p| serde_json::to_string(p).unwrap()).collect()
    }

    /// The compressed bytes of every entry, by name.
    fn raw_entries(path: &std::path::Path) -> HashMap<String, Vec<u8>> {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut e = zip.by_index_raw(i).unwrap();
                let name = e.name().to_string();
                let mut b = Vec::new();
                e.read_to_end(&mut b).unwrap();
                (name, b)
            })
            .collect()
    }

    fn wait(saver: &Saver) -> Vec<Outcome> {
        assert!(saver.wait_all(Duration::from_secs(60)), "the saver finished in time");
        saver.drain()
    }

    #[test]
    fn a_background_save_round_trips_pages_strokes_assets_and_thumbnails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.notes");
        let nb = notebook(3, 25);
        let assets = assets(2);
        let saver = Saver::new(None);
        saver.submit(job(nb.id, &path, &nb, &assets));
        let out = wait(&saver);
        assert_eq!(out.len(), 1);
        let saved = out[0].result.as_ref().unwrap_or_else(|e| panic!("{e}"));
        assert!(saved.size > 0 && saved.meta.page_count == 3);
        let (loaded, loaded_assets) = load_notes_archive(&path).unwrap();
        assert_eq!(pages_json(&loaded), pages_json(&nb), "every page, stroke and sample comes back exactly");
        assert_eq!(loaded_assets.files.len(), 2);
        assert_eq!(loaded_assets.files.get("img_1.png"), assets.get("img_1.png"));
        let entries = raw_entries(&path);
        for p in &nb.pages {
            assert!(entries.contains_key(&format!("thumbnails/{}.png", p.id)), "thumbnail for each page");
        }
    }

    #[test]
    fn a_second_save_copies_unchanged_entries_byte_for_byte_and_rewrites_only_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.notes");
        let mut nb = notebook(4, 40);
        let mut a = assets(3);
        let saver = Saver::new(None);
        saver.submit(job(nb.id, &path, &nb, &a));
        wait(&saver);
        let first = raw_entries(&path);

        // Change one page and replace one asset.
        nb.pages[2].strokes.push(stroke(99.0, 99.0));
        a.insert("img_1.png".into(), vec![7u8; 5000]);
        saver.submit(job(nb.id, &path, &nb, &a));
        let out = wait(&saver);
        assert!(out[0].result.is_ok());
        let second = raw_entries(&path);

        for (i, p) in nb.pages.iter().enumerate() {
            let (page, thumb) = (format!("pages/{}.json", p.id), format!("thumbnails/{}.png", p.id));
            if i == 2 {
                assert_ne!(first[&page], second[&page], "the edited page was rewritten");
            } else {
                assert_eq!(first[&page], second[&page], "page {i} was copied across untouched");
                assert_eq!(first[&thumb], second[&thumb], "its thumbnail too");
            }
        }
        assert_eq!(first["assets/img_0.png"], second["assets/img_0.png"]);
        assert_ne!(first["assets/img_1.png"], second["assets/img_1.png"]);
        let (loaded, la) = load_notes_archive(&path).unwrap();
        assert_eq!(pages_json(&loaded), pages_json(&nb));
        assert_eq!(la.files.get("img_1.png").map(|v| v.len()), Some(5000));
    }

    #[test]
    fn a_file_written_by_the_original_writer_is_read_and_extended() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.notes");
        let mut nb = notebook(2, 10);
        let a = assets(1);
        save_notes_archive(&path, &nb, &NotebookAssets { files: a.clone() }).unwrap();
        let before = raw_entries(&path);
        nb.pages[1].strokes.push(stroke(5.0, 5.0));
        let size = crate::model::archive::save_notes_archive_incremental(&path, &nb, &a, None).unwrap();
        assert!(size > 0);
        let after = raw_entries(&path);
        assert_eq!(before[&format!("pages/{}.json", nb.pages[0].id)], after[&format!("pages/{}.json", nb.pages[0].id)]);
        assert_eq!(before.keys().collect::<std::collections::BTreeSet<_>>(), after.keys().collect::<std::collections::BTreeSet<_>>(), "same entries, same format");
        let (loaded, _) = load_notes_archive(&path).unwrap();
        assert_eq!(pages_json(&loaded), pages_json(&nb));
    }

    #[test]
    fn removed_pages_and_assets_leave_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.notes");
        let mut nb = notebook(3, 5);
        let mut a = assets(2);
        let saver = Saver::new(None);
        saver.submit(job(nb.id, &path, &nb, &a));
        wait(&saver);
        let gone = nb.pages.remove(1).id;
        a.remove("img_0.png");
        saver.submit(job(nb.id, &path, &nb, &a));
        wait(&saver);
        let e = raw_entries(&path);
        assert!(!e.contains_key(&format!("pages/{gone}.json")) && !e.contains_key(&format!("thumbnails/{gone}.png")) && !e.contains_key("assets/img_0.png"));
        assert!(e.contains_key("assets/img_1.png"));
    }

    /// A saver whose worker waits at the start of every job until `release` is called.
    fn gated() -> (Saver, mpsc::Sender<()>, mpsc::Receiver<Uuid>) {
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel::<Uuid>();
        let go_rx = Mutex::new(go_rx);
        let started_tx = Mutex::new(started_tx);
        let hook: Hook = Arc::new(move |job: &Job| {
            let _ = started_tx.lock().unwrap().send(job.id);
            let _ = go_rx.lock().unwrap().recv_timeout(Duration::from_secs(30));
        });
        (Saver::with_hook(None, Some(hook)), go_tx, started_rx)
    }

    #[test]
    fn edits_made_while_a_save_runs_are_not_in_it_and_land_in_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.notes");
        let mut nb = notebook(2, 10);
        let a = assets(1);
        let (saver, go, started) = gated();
        let snapshot_a = pages_json(&nb);
        saver.submit(job(nb.id, &path, &nb, &a));
        started.recv_timeout(Duration::from_secs(10)).expect("the save started");
        // The editor keeps going while the save is held mid-flight.
        nb.pages[0].strokes.push(stroke(1.0, 1.0));
        let snapshot_b = pages_json(&nb);
        assert!(!path.exists(), "nothing is half-written to the real path while the save runs");
        go.send(()).unwrap();
        assert!(saver.wait_all(Duration::from_secs(30)));
        let (on_disk, _) = load_notes_archive(&path).unwrap();
        assert_eq!(pages_json(&on_disk), snapshot_a, "the file is the snapshot, without the later edit");

        saver.submit(job(nb.id, &path, &nb, &a));
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        go.send(()).unwrap();
        assert!(saver.wait_all(Duration::from_secs(30)));
        let (on_disk, _) = load_notes_archive(&path).unwrap();
        assert_eq!(pages_json(&on_disk), snapshot_b, "the next save has the edit");
    }

    #[test]
    fn a_newer_snapshot_replaces_one_that_has_not_started() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (notebook(1, 3), notebook(1, 3));
        let (p1, p2) = (dir.path().join("1.notes"), dir.path().join("2.notes"));
        let a = assets(0);
        let (saver, go, started) = gated();
        saver.submit(job(first.id, &p1, &first, &a));
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        // While the first is held, three snapshots of the second notebook arrive.
        let mut nb = second.clone();
        for i in 0..3 {
            nb.pages[0].strokes.push(stroke(i as f32, 0.0));
            let mut j = job(nb.id, &p2, &nb, &a);
            j.rev = i + 1;
            saver.submit(j);
        }
        go.send(()).unwrap();
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        go.send(()).unwrap();
        assert!(saver.wait_all(Duration::from_secs(30)));
        let out = saver.drain();
        let for_second: Vec<_> = out.iter().filter(|o| o.id == second.id).collect();
        assert_eq!(for_second.len(), 1, "only the newest of the three was written");
        assert_eq!(for_second[0].rev, 3);
        let (on_disk, _) = load_notes_archive(&p2).unwrap();
        assert_eq!(on_disk.pages[0].strokes.len(), 3 + 3);
    }

    #[test]
    fn a_disk_error_part_way_is_reported_and_the_previous_file_is_left_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("e.notes");
        let mut nb = notebook(3, 8);
        let a = assets(1);
        let saver = Saver::new(None);
        saver.submit(job(nb.id, &path, &nb, &a));
        assert!(wait(&saver)[0].result.is_ok());
        let good = std::fs::read(&path).unwrap();

        nb.pages[0].strokes.push(stroke(3.0, 3.0));
        crate::model::archive::INJECT_FAILURE.lock().unwrap().insert(path.clone());
        saver.submit(job(nb.id, &path, &nb, &a));
        let out = wait(&saver);
        crate::model::archive::INJECT_FAILURE.lock().unwrap().remove(&path);
        assert!(out[0].result.as_ref().is_err_and(|e| e.contains("injected")));
        assert_eq!(std::fs::read(&path).unwrap(), good, "the old file is byte-for-byte what it was");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(leftovers, vec!["e.notes".to_string()], "no half-written temp file is left behind");

        // The next attempt works.
        saver.submit(job(nb.id, &path, &nb, &a));
        assert!(wait(&saver)[0].result.is_ok());
        assert_eq!(load_notes_archive(&path).unwrap().0.pages[0].strokes.len(), 9);
    }

    #[test]
    fn a_target_that_cannot_be_replaced_fails_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blocked.notes");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("keep.txt"), b"x").unwrap();
        let nb = notebook(1, 2);
        let saver = Saver::new(None);
        saver.submit(job(nb.id, &path, &nb, &assets(0)));
        let out = wait(&saver);
        assert!(out[0].result.is_err());
        assert!(path.join("keep.txt").exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "the temp file was cleaned up");
    }

    #[test]
    fn settle_drops_queued_work_and_waits_for_the_running_job() {
        let dir = tempfile::tempdir().unwrap();
        let nb = notebook(1, 3);
        let path = dir.path().join("s.notes");
        let (saver, go, started) = gated();
        let saver = Arc::new(saver);
        saver.submit(job(nb.id, &path, &nb, &assets(0)));
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let other = notebook(1, 1);
        saver.submit(job(other.id, &dir.path().join("o.notes"), &other, &assets(0)));
        let s2 = saver.clone();
        let id = nb.id;
        let waiter = std::thread::spawn(move || s2.settle(id, Duration::from_secs(20)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(saver.is_busy(nb.id), "still running while held");
        go.send(()).unwrap();
        assert!(waiter.join().unwrap(), "settle returned once the running job finished");
        assert!(!saver.is_busy(nb.id));
        // Dropping the queued job for the same notebook:
        let (saver2, go2, started2) = gated();
        saver2.submit(job(other.id, &dir.path().join("x.notes"), &other, &assets(0)));
        started2.recv_timeout(Duration::from_secs(10)).unwrap();
        let never = dir.path().join("never.notes");
        saver2.submit(job(nb.id, &never, &nb, &assets(0)));
        assert!(saver2.settle(nb.id, Duration::from_secs(5)), "nothing of nb is running, so it returns at once");
        assert!(!saver2.is_busy(nb.id), "and its queued snapshot is gone");
        go2.send(()).unwrap();
        assert!(saver2.wait_all(Duration::from_secs(20)));
        assert!(!never.exists(), "the dropped snapshot was never written");
    }

    #[test]
    fn dropping_the_saver_finishes_what_is_queued() {
        let dir = tempfile::tempdir().unwrap();
        let nb = notebook(2, 5);
        let path = dir.path().join("drop.notes");
        {
            let saver = Saver::new(None);
            saver.submit(job(nb.id, &path, &nb, &assets(1)));
        }
        assert_eq!(load_notes_archive(&path).unwrap().0.pages.len(), 2);
    }

    #[test]
    fn a_locked_notebook_stays_encrypted_through_a_background_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locked.notes");
        let nb = notebook(2, 5);
        let a = assets(1);
        save_notes_archive(&path, &nb, &NotebookAssets { files: a.clone() }).unwrap();
        crate::model::archive::lock_notes_archive_with(&path, "pw", crate::model::lock::KdfParams::TEST).unwrap();
        assert!(crate::model::lock::is_locked_file(&path));
        let mut nb2 = nb.clone();
        nb2.pages[0].strokes.push(stroke(2.0, 2.0));
        let saver = Saver::new(None);
        saver.submit(job(nb2.id, &path, &nb2, &a));
        assert!(wait(&saver)[0].result.is_ok());
        assert!(crate::model::lock::is_locked_file(&path), "still sealed on disk");
        let (loaded, _) = load_notes_archive(&path).unwrap();
        assert_eq!(loaded.pages[0].strokes.len(), 6);
        crate::model::lock::forget_key(&path);
    }

    #[test]
    fn asset_maps_share_files_instead_of_copying_them() {
        let a = assets(2);
        let b = a.clone();
        assert!(std::sync::Arc::ptr_eq(a.get_arc("img_0.png").unwrap(), b.get_arc("img_0.png").unwrap()));
        let mut c = b.clone();
        c.insert("img_0.png".into(), vec![1, 2, 3]);
        assert!(!std::sync::Arc::ptr_eq(a.get_arc("img_0.png").unwrap(), c.get_arc("img_0.png").unwrap()), "a replaced file is a new object");
        assert_eq!(a.get("img_0.png").map(|v| v.len()), Some(4000));
        let owned: Vec<(String, Vec<u8>)> = c.into_iter().collect();
        assert_eq!(owned.len(), 2);
    }

    #[test]
    fn the_library_writer_writes_only_the_newest_index_and_flushes() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("lib.json");
        let w = LibraryWriter::with_target(Some(target.clone()));
        let mut idx = crate::model::library::LibraryIndex::default();
        for i in 0..40 {
            idx.active_workspace = format!("ws-{i}");
            w.write(idx.clone());
        }
        w.flush();
        let on_disk: crate::model::library::LibraryIndex = serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
        assert_eq!(on_disk.active_workspace, "ws-39", "the last one written wins");
        assert!(w.take_error().is_none());
        // A target that cannot be written reports instead of panicking.
        let bad = LibraryWriter::with_target(Some(dir.path().to_path_buf()));
        bad.write(idx);
        bad.flush();
        assert!(bad.take_error().is_some());
    }
}
