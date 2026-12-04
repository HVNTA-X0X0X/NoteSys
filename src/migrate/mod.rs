//! Everything from GoodNotes into NoteSys.
//!
//! The pipeline has four steps, each a plain function so it can be tested without the app:
//!
//! 1. [`scan`]: walk the dropped files and folders, classify what is found (`.goodnotes`, a ZIP of
//!    exports, a PDF, an existing `.notesysnote`) and remember each item's folder path, so a folder
//!    hierarchy comes across as NoteSys folders.
//! 2. [`convert`]: extract pages, backgrounds, text and assets into a [`Notebook`] (see
//!    [`goodnotes`] for what GoodNotes files do and do not give up).
//! 3. [`write_note`]: encode to `.notesysnote`, write atomically, never overwrite (`"Title (Migrated 1)"`),
//!    optionally archive the original.
//! 4. [`Report`]: what was converted, which folders were kept, how many assets, every warning.

pub mod goodnotes;
pub mod proto;

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::model::archive::{NotebookAssets, encode_notesysnote, write_file_atomically};
use crate::model::document::Notebook;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SourceKind {
    GoodNotes,
    Pdf,
    NoteSys,
    Markdown,
    Csv,
    Inkside,
    Xopp,
    OfficeOrText,
}

/// One thing to convert.
#[derive(Debug, Clone)]
pub struct Job {
    pub src: PathBuf,
    /// Folder names from the dropped root down to this item (empty: the folder you are in).
    pub folders: Vec<String>,
    pub kind: SourceKind,
    /// The file name as the user knows it, e.g. `Lecture 4.goodnotes`.
    pub display: String,
}

impl Job {
    pub fn title(&self) -> String {
        Path::new(&self.display).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| self.display.clone())
    }
}

#[derive(Default)]
pub struct Scan {
    pub jobs: Vec<Job>,
    pub skipped: Vec<String>,
    /// Folders made by unpacking ZIPs; they live as long as the scan does.
    temp: Vec<tempfile::TempDir>,
}

const MAX_DEPTH: usize = 12;
const MAX_JOBS: usize = 20_000;
/// Total size a ZIP of exports may unpack to.
const MAX_UNPACKED: u64 = 8 << 30;

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || name == "__MACOSX" || name.eq_ignore_ascii_case("thumbs.db")
}

/// Classify and collect everything under `paths`.
pub fn scan(paths: &[PathBuf]) -> Scan {
    let mut out = Scan::default();
    for p in paths {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if p.is_dir() && ext_of(p) != "goodnotes" {
            walk(p, &[name], &mut out, 0);
        } else {
            add_item(p, Vec::new(), &mut out, 0);
        }
    }
    out
}

fn walk(dir: &Path, folders: &[String], out: &mut Scan, depth: usize) {
    if depth > MAX_DEPTH {
        out.skipped.push(format!("{} (too deep)", dir.display()));
        return;
    }
    let mut kids: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    kids.sort();
    for k in kids {
        let name = k.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if hidden(&name) || fs::symlink_metadata(&k).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        if k.is_dir() && ext_of(&k) != "goodnotes" {
            let mut f = folders.to_vec();
            f.push(name);
            walk(&k, &f, out, depth + 1);
        } else {
            add_item(&k, folders.to_vec(), out, depth);
        }
        if out.jobs.len() >= MAX_JOBS {
            out.skipped.push("more than 20,000 items; the rest was not scanned".into());
            return;
        }
    }
}

fn add_item(p: &Path, folders: Vec<String>, out: &mut Scan, depth: usize) {
    let display = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match ext_of(p).as_str() {
        "goodnotes" => out.jobs.push(Job { src: p.to_path_buf(), folders, kind: SourceKind::GoodNotes, display }),
        "pdf" => out.jobs.push(Job { src: p.to_path_buf(), folders, kind: SourceKind::Pdf, display }),
        "notesysnote" => out.jobs.push(Job { src: p.to_path_buf(), folders, kind: SourceKind::NoteSys, display }),
        "inkside" => out.jobs.push(Job { src: p.to_path_buf(), folders, kind: SourceKind::Inkside, display }),
        "xopp" => out.jobs.push(Job { src: p.to_path_buf(), folders, kind: SourceKind::Xopp, display }),
        "md" | "markdown" | "csv" => {
            let kind = if ext_of(p) == "csv" { SourceKind::Csv } else { SourceKind::Markdown };
            out.jobs.push(Job { src: p.to_path_buf(), folders, kind, display });
        }
        "docx" | "pptx" | "ppt" | "xlsx" | "json" | "txt" | "rtf" => {
            out.jobs.push(Job { src: p.to_path_buf(), folders, kind: SourceKind::OfficeOrText, display });
        }
        "zip" => {
            if goodnotes::is_package(p) {
                out.jobs.push(Job { src: p.to_path_buf(), folders, kind: SourceKind::GoodNotes, display });
            } else if depth < MAX_DEPTH {
                // A ZIP of exports (folders of .goodnotes / PDF files): unpack and walk it.
                match unpack(p) {
                    Ok(dir) => {
                        let mut f = folders;
                        f.push(p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
                        walk(dir.path(), &f, out, depth + 1);
                        out.temp.push(dir);
                    }
                    Err(e) => out.skipped.push(format!("{display}: {e}")),
                }
            }
        }
        _ => out.skipped.push(format!("{display} (unsupported file type)")),
    }
}

/// Unpack a ZIP into a temporary folder, refusing paths that escape it and absurd sizes.
fn unpack(zip_path: &Path) -> Result<tempfile::TempDir, String> {
    let mut z = zip::ZipArchive::new(fs::File::open(zip_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut total = 0u64;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        // `enclosed_name` is None for absolute paths and `..` escapes.
        let Some(rel) = f.enclosed_name() else { continue };
        if rel.components().any(|c| hidden(&c.as_os_str().to_string_lossy())) {
            continue;
        }
        let target = dir.path().join(&rel);
        if f.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        let remaining = MAX_UNPACKED.saturating_sub(total);
        if remaining == 0 {
            return Err("it unpacks to more than 8 GiB".into());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(&target).map_err(|e| e.to_string())?;
        let written = std::io::copy(&mut std::io::Read::take(&mut f, remaining + 1), &mut out).map_err(|e| e.to_string())?;
        if written > remaining {
            let _ = fs::remove_file(&target);
            return Err("it unpacks to more than 8 GiB".into());
        }
        total = total.saturating_add(written);
    }
    Ok(dir)
}

/// A converted note, not yet written.
pub struct Converted {
    pub job: Job,
    pub notebook: Notebook,
    pub assets: NotebookAssets,
    pub warnings: Vec<String>,
    pub asset_count: usize,
}

fn file_times(p: &Path) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
    let md = fs::metadata(p).ok();
    let conv = |t: Option<std::time::SystemTime>| t.map(DateTime::<Utc>::from);
    (conv(md.as_ref().and_then(|m| m.created().ok())), conv(md.as_ref().and_then(|m| m.modified().ok())))
}

/// Step 2: extract one item into a notebook (timestamps are kept from the source file).
pub fn convert(job: &Job) -> Result<Converted, String> {
    let (mut nb, assets, warnings) = match job.kind {
        SourceKind::GoodNotes => {
            let c = goodnotes::convert(&job.src, &job.title())?;
            (c.notebook, c.assets, c.warnings)
        }
        SourceKind::Pdf => {
            let (mut nb, assets) = crate::engine::pdf_io::import_pdf_file(&job.src, None, "Personal".into())?;
            nb.title = job.title();
            (nb, assets, vec![])
        }
        SourceKind::Inkside | SourceKind::Xopp | SourceKind::Markdown | SourceKind::Csv | SourceKind::OfficeOrText => {
            let (nb, assets) = crate::engine::formats::import_any_document(&job.src, None, "Personal")?;
            (nb, assets, Vec::new())
        }
        SourceKind::NoteSys => {
            let (nb, assets) = crate::model::archive::decode_notesysnote(&fs::read(&job.src).map_err(|e| e.to_string())?)?;
            (nb, assets, vec![])
        }
    };
    let (created, modified) = file_times(&job.src);
    if job.kind != SourceKind::NoteSys {
        // Keep the source's dates (the earlier of the two as "created").
        if let (Some(c), Some(m)) = (created.or(modified), modified.or(created)) {
            nb.created_at = c.min(m);
            nb.modified_at = m;
        }
        nb.id = Uuid::new_v4();
    } else {
        // A note dropped in again is a copy, never an overwrite of the one in the library.
        nb.id = Uuid::new_v4();
    }
    let asset_count = assets.files.len();
    Ok(Converted { job: job.clone(), notebook: nb, assets, warnings, asset_count })
}

/// What was written for one note.
#[derive(Debug, Clone)]
pub struct Written {
    pub id: Uuid,
    pub title: String,
    pub folders: Vec<String>,
    pub file: PathBuf,
    pub size: u64,
    /// e.g. `Lecture 4.notesysnote`, for messages.
    pub out_name: String,
    pub display: String,
    pub warnings: Vec<String>,
    pub asset_count: usize,
}

/// Pick a title that is not taken: `Title`, then `Title (Migrated 1)`, `Title (Migrated 2)` ...
pub fn unique_title(title: &str, taken: &dyn Fn(&str) -> bool) -> String {
    if !taken(title) {
        return title.to_string();
    }
    (1..).map(|n| format!("{title} (Migrated {n})")).find(|t| !taken(t)).unwrap_or_else(|| title.to_string())
}

/// Step 3: encode and write one converted note into `dir`, atomically. `taken` says whether a title
/// is already used in the target folder. The original is copied to `originals` when given.
pub fn write_note(mut c: Converted, dir: &Path, originals: Option<&Path>, taken: &dyn Fn(&[String], &str) -> bool) -> Result<Written, String> {
    let folders = c.job.folders.clone();
    let title = unique_title(&c.notebook.title, &|t| taken(&folders, t));
    c.notebook.title = title.clone();
    let bytes = encode_notesysnote(&c.notebook, &c.assets)?;
    // Read it back before trusting it.
    crate::model::archive::decode_notesysnote(&bytes).map_err(|e| format!("the converted note did not verify: {e}"))?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("{}.{}", c.notebook.id, crate::model::archive::NATIVE_EXT));
    write_file_atomically(&file, &bytes)?;
    if let Some(o) = originals {
        // Keeping the source is a convenience: a failure here is not a failed conversion.
        if fs::create_dir_all(o).is_ok() {
            let target = o.join(format!("{}-{}", &c.notebook.id.to_string()[..8], c.job.display));
            let _ = if c.job.src.is_dir() { Ok(0) } else { fs::copy(&c.job.src, target) };
        }
    }
    Ok(Written { id: c.notebook.id, out_name: format!("{title}.notesysnote"), title, folders, file, size: bytes.len() as u64, display: c.job.display, warnings: c.warnings, asset_count: c.asset_count })
}

/// Step 4: the summary.
#[derive(Debug, Default, Clone)]
pub struct Report {
    pub converted: Vec<Written>,
    pub failed: Vec<(String, String)>,
    pub retry_jobs: Vec<Job>,
    pub skipped: Vec<String>,
}

impl Report {
    pub fn folders(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for w in &self.converted {
            for i in 1..=w.folders.len() {
                out.insert(w.folders[..i].join(" / "));
            }
        }
        out
    }
    pub fn assets(&self) -> usize {
        self.converted.iter().map(|w| w.asset_count).sum()
    }
    pub fn warnings(&self) -> Vec<String> {
        self.converted.iter().flat_map(|w| w.warnings.iter().map(move |m| format!("{}: {m}", w.display))).chain(self.failed.iter().map(|(n, e)| format!("{n}: could not be converted ({e})"))).chain(self.skipped.iter().map(|s| format!("skipped {s}"))).collect()
    }
    /// One line for a toast.
    pub fn headline(&self) -> String {
        match (self.converted.as_slice(), self.failed.len()) {
            ([w], 0) => format!("Converted '{}' -> '{}' \u{2713}", w.display, w.out_name),
            ([], 0) => "Nothing to convert".to_string(),
            (c, 0) => format!("Converted {} notes \u{2713}", c.len()),
            (c, f) => format!("Converted {} notes, {f} failed", c.len()),
        }
    }
}

/// Convert everything in `scan` into `dir`. `existing` lists (folder path, title) pairs already in the library.
pub fn run(scan: &Scan, dir: &Path, originals: Option<&Path>, existing: &HashSet<(Vec<String>, String)>) -> Report {
    let mut report = Report { skipped: scan.skipped.clone(), ..Default::default() };
    let mut used: HashSet<(Vec<String>, String)> = existing.clone();
    for job in &scan.jobs {
        match convert(job).and_then(|c| write_note(c, dir, originals, &|f, t| used.contains(&(f.to_vec(), t.to_string())))) {
            Ok(w) => {
                used.insert((w.folders.clone(), w.title.clone()));
                report.converted.push(w);
            }
            Err(e) => {
                report.failed.push((job.display.clone(), e));
                // Jobs from a temporary extracted ZIP cannot be replayed after this batch.
                if !scan.temp.iter().any(|dir| job.src.starts_with(dir.path())) {
                    report.retry_jobs.push(job.clone());
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::goodnotes::tests::synthetic_package;
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("GoodNotes Export");
        fs::create_dir_all(root.join("Physics/Year 2")).unwrap();
        fs::create_dir_all(root.join("__MACOSX")).unwrap();
        synthetic_package(&root.join("Physics"), "Lecture 4.goodnotes", true);
        synthetic_package(&root.join("Physics/Year 2"), "Lecture 4.goodnotes", false);
        fs::copy(root.join("Physics/bg.pdf"), root.join("Annotated.pdf")).unwrap();
        fs::write(root.join("notes.bin"), "x").unwrap();
        fs::write(root.join(".DS_Store"), "x").unwrap();
        fs::write(root.join("__MACOSX/junk.goodnotes"), "x").unwrap();
        d
    }

    #[test]
    fn vault_exports_keep_folders_markdown_properties_and_csv_content() {
        use std::io::Write as _;

        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("Workspace.zip");
        let mut archive = zip::ZipWriter::new(fs::File::create(&file).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("Science/Cell.md", options).unwrap();
        archive.write_all(b"---\ntags: [biology]\n---\nSee [[Tissue]].").unwrap();
        archive.start_file("Science/Experiments.csv", options).unwrap();
        archive.write_all(b"Trial,Result\n001,Pass\n").unwrap();
        archive.finish().unwrap();

        let scanned = scan(&[file]);
        assert_eq!(scanned.jobs.len(), 2);
        assert!(scanned.jobs.iter().all(|job| job.folders == ["Workspace", "Science"]));
        let markdown = scanned.jobs.iter().find(|job| job.kind == SourceKind::Markdown).unwrap();
        let note = convert(markdown).unwrap().notebook;
        assert_eq!(note.frontmatter["tags"], "biology");
        assert_eq!(note.flow_text, "See [[Tissue]].");
        let csv = scanned.jobs.iter().find(|job| job.kind == SourceKind::Csv).unwrap();
        let table = convert(csv).unwrap().notebook.databases.remove(0);
        assert_eq!(table.rows[0].cells[&table.properties[0].id].text, "001");
    }

    #[test]
    fn scanning_maps_the_folder_hierarchy_and_skips_junk() {
        let d = tree();
        let s = scan(&[d.path().join("GoodNotes Export")]);
        let mut got: Vec<(String, Vec<String>, SourceKind)> = s.jobs.iter().map(|j| (j.display.clone(), j.folders.clone(), j.kind)).collect();
        got.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
        let root = "GoodNotes Export".to_string();
        assert_eq!(got.len(), 4, "{got:?}"); // two packages, the exported bg.pdf next to them, Annotated.pdf
        assert!(got.contains(&("Annotated.pdf".into(), vec![root.clone()], SourceKind::Pdf)));
        assert!(got.contains(&("Lecture 4.goodnotes".into(), vec![root.clone(), "Physics".into()], SourceKind::GoodNotes)));
        assert!(got.contains(&("Lecture 4.goodnotes".into(), vec![root.clone(), "Physics".into(), "Year 2".into()], SourceKind::GoodNotes)));
        assert!(s.skipped.iter().any(|m| m.contains("notes.bin")));
        assert!(!s.jobs.iter().any(|j| j.display.contains("junk")), "__MACOSX is ignored");
    }

    #[test]
    fn a_zip_of_exports_is_unpacked_and_a_goodnotes_zip_is_one_note() {
        let d = tree();
        // zip the whole tree
        let zpath = d.path().join("export.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&zpath).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for e in ["Physics/Lecture 4.goodnotes", "Annotated.pdf"] {
            z.start_file(format!("Backup/{e}"), o).unwrap();
            z.write_all(&fs::read(d.path().join("GoodNotes Export").join(e)).unwrap()).unwrap();
        }
        z.start_file("../../evil.pdf", o).unwrap(); // path escape: must be ignored
        z.write_all(b"%PDF").unwrap();
        z.finish().unwrap();
        let s = scan(std::slice::from_ref(&zpath));
        assert_eq!(s.jobs.len(), 2, "{:?}", s.jobs.iter().map(|j| (&j.display, &j.folders)).collect::<Vec<_>>());
        assert!(s.jobs.iter().all(|j| j.folders[0] == "export"));
        assert!(!d.path().join("evil.pdf").exists());
        // a package renamed to .zip is still one note
        let p = synthetic_package(d.path(), "pkg.goodnotes", false);
        let renamed = d.path().join("pkg.zip");
        fs::rename(p, &renamed).unwrap();
        let s2 = scan(&[renamed]);
        assert_eq!((s2.jobs.len(), s2.jobs[0].kind), (1, SourceKind::GoodNotes));
        use std::io::Write;
    }

    #[test]
    fn running_the_pipeline_writes_notes_never_overwrites_and_reports() {
        let d = tree();
        let out = d.path().join("library");
        let originals = d.path().join("originals");
        let s = scan(&[d.path().join("GoodNotes Export")]);
        let mut existing = HashSet::new();
        existing.insert((vec!["GoodNotes Export".to_string(), "Physics".to_string()], "Lecture 4".to_string()));
        let r = run(&s, &out, Some(&originals), &existing);
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.converted.len(), 4);
        // the title already in that folder became "(Migrated 1)"; the same title in another folder did not
        let physics: Vec<&Written> = r.converted.iter().filter(|w| w.folders == ["GoodNotes Export", "Physics"]).collect();
        assert_eq!(physics[0].title, "Lecture 4 (Migrated 1)");
        assert!(r.converted.iter().any(|w| w.folders.len() == 3 && w.title == "Lecture 4"));
        // every written file is a verified .notesysnote with a fresh id
        let ids: HashSet<Uuid> = r.converted.iter().map(|w| w.id).collect();
        assert_eq!(ids.len(), 4);
        for w in &r.converted {
            let (nb, _) = crate::model::archive::decode_notesysnote(&fs::read(&w.file).unwrap()).unwrap();
            assert_eq!((nb.id, nb.title.as_str()), (w.id, w.title.as_str()));
        }
        assert_eq!(fs::read_dir(&out).unwrap().count(), 4, "no temporary files left");
        assert!(fs::read_dir(&originals).unwrap().count() >= 3, "originals archived");
        assert!(r.folders().contains("GoodNotes Export / Physics / Year 2"));
        assert!(r.assets() >= 8);
        assert!(r.warnings().iter().any(|w| w.contains("Lecture 4.goodnotes") && w.contains("NOT converted")));
        // running again with the first run's titles taken never reuses a name
        let mut again = existing.clone();
        again.extend(r.converted.iter().map(|w| (w.folders.clone(), w.title.clone())));
        let r2 = run(&s, &out, None, &again);
        assert!(r2.converted.iter().any(|w| w.title == "Lecture 4 (Migrated 2)"), "{:?}", r2.converted.iter().map(|w| &w.title).collect::<Vec<_>>());
    }

    #[test]
    fn a_broken_file_fails_alone_and_a_note_dropped_again_becomes_a_copy() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("bad.goodnotes"), b"not a zip").unwrap();
        let (nb, a) = (Notebook::quick_scratchpad(None), NotebookAssets::default());
        let n = d.path().join("mine.notesysnote");
        fs::write(&n, encode_notesysnote(&nb, &a).unwrap()).unwrap();
        let s = scan(&[d.path().join("bad.goodnotes"), n]);
        let r = run(&s, &d.path().join("lib"), None, &HashSet::new());
        assert_eq!((r.converted.len(), r.failed.len()), (1, 1));
        assert!(r.failed[0].0 == "bad.goodnotes");
        assert_ne!(r.converted[0].id, nb.id, "a copy, not the same id");
        assert!(r.headline().contains("failed"));
    }

    #[test]
    fn headlines_read_like_the_toast_in_the_brief() {
        let w = Written { id: Uuid::new_v4(), title: "Lecture 4".into(), folders: vec![], file: PathBuf::new(), size: 1, out_name: "Lecture 4.notesysnote".into(), display: "Lecture 4.goodnotes".into(), warnings: vec![], asset_count: 0 };
        let r = Report { converted: vec![w], ..Default::default() };
        assert_eq!(r.headline(), "Converted 'Lecture 4.goodnotes' -> 'Lecture 4.notesysnote' \u{2713}");
    }
}
