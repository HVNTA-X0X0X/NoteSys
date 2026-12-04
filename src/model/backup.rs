//! Whole-library backup / restore as one ZIP (library index + every notebook archive).
//! The "single-file library backup" idea is from nebo-rs (MIT); this version zips NoteSys'
//! own on-disk layout so nothing is converted and nothing can be lost in translation.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::archive::app_data_dir;

#[derive(Debug, Clone)]
pub struct BackupSummary {
    pub files: usize,
    pub bytes: u64,
}

/// Non-destructive preview of a NoteSys backup ZIP before overwriting user data (C003).
#[derive(Debug, Clone)]
pub struct BackupPreview {
    pub path: std::path::PathBuf,
    pub notebook_count: usize,
    pub has_library_index: bool,
    pub total_bytes: u64,
    pub entries: Vec<(String, u64)>,
}

const MAX_BACKUP_RESTORE_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB safety limit

/// Inspect a backup ZIP safely without writing anything to disk.
pub fn preview_backup(src: &Path) -> Result<BackupPreview, String> {
    let mut ar = ZipArchive::new(File::open(src).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if ar.by_name("NOTESYS_BACKUP").is_err() && ar.by_name("FOLIO_BACKUP").is_err() {
        return Err("Not a NoteSys library backup".into());
    }
    let mut entries = Vec::new();
    let mut notebook_count = 0usize;
    let mut has_library_index = false;
    let mut total_bytes = 0u64;
    for i in 0..ar.len() {
        let f = ar.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().to_string();
        let allowed = name == "library_index.json" || (name.starts_with("notebooks/") && name.ends_with(".notes"));
        if !allowed || name.contains("..") || name.starts_with('/') {
            continue;
        }
        if name == "library_index.json" {
            has_library_index = true;
        } else {
            notebook_count += 1;
        }
        total_bytes = total_bytes.saturating_add(f.size());
        entries.push((name, f.size()));
    }
    Ok(BackupPreview {
        path: src.to_path_buf(),
        notebook_count,
        has_library_index,
        total_bytes,
        entries,
    })
}

fn add_dir<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    root: &Path,
    dir: &Path,
    stored: SimpleFileOptions,
    deflated: SimpleFileOptions,
    sum: &mut BackupSummary,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let rel = path.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        if entry.file_type().map_err(|e| e.to_string())?.is_symlink() { continue; }
        if path.is_dir() {
            add_dir(zip, root, &path, stored, deflated, sum)?;
        } else if rel.ends_with(".notes") || rel.ends_with(".json") {
            let opts = if rel.ends_with(".notes") { stored } else { deflated };
            let mut file = File::open(&path).map_err(|e| e.to_string())?;
            zip.start_file(&rel, opts).map_err(|e| e.to_string())?;
            let copied = std::io::copy(&mut file, zip).map_err(|e| e.to_string())?;
            sum.files += 1;
            sum.bytes += copied;
        }
    }
    Ok(())
}

pub fn backup_library(dest: &Path) -> Result<BackupSummary, String> {
    let root = app_data_dir();
    let tmp = tempfile::NamedTempFile::new_in(dest.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    let writer = BufWriter::with_capacity(64 * 1024, tmp.as_file().try_clone().map_err(|e| e.to_string())?);
    let mut zip = ZipWriter::new(writer);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut sum = BackupSummary { files: 0, bytes: 0 };
    zip.start_file("NOTESYS_BACKUP", deflated).map_err(|e| e.to_string())?;
    zip.write_all(b"NoteSys library backup v1").map_err(|e| e.to_string())?;
    add_dir(&mut zip, &root, &root, stored, deflated, &mut sum)?;
    let writer = zip.finish().map_err(|e| e.to_string())?;
    writer.into_inner().map_err(|e| e.to_string())?.sync_all().map_err(|e| e.to_string())?;
    tmp.persist(dest).map_err(|e| e.to_string())?;
    Ok(sum)
}

fn is_safe_backup_entry(name: &str) -> bool {
    if name.contains("..") || name.starts_with('/') || name.contains('\\') || name.contains(':') || name.contains('\0') {
        return false;
    }
    if name == "library_index.json" {
        return true;
    }
    if let Some(file) = name.strip_prefix("notebooks/") {
        return !file.is_empty()
            && !file.contains('/')
            && (file.ends_with(".notes") || file.ends_with(".notesysnote"));
    }
    false
}

/// Staged, rollback-safe library restore: validates all entries in staging first, snapshots
/// overwritten files for automatic rollback on any error, and cleans up temp folders on drop.
pub fn restore_library(src: &Path) -> Result<BackupSummary, String> {
    restore_library_into(src, &app_data_dir())
}

pub fn restore_library_into(src: &Path, root: &Path) -> Result<BackupSummary, String> {
    let mut ar = ZipArchive::new(File::open(src).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if ar.by_name("NOTESYS_BACKUP").is_err() && ar.by_name("FOLIO_BACKUP").is_err() {
        return Err("Not a NoteSys library backup".into());
    }
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let stage = tempfile::Builder::new().prefix(".restore_stage_").tempdir_in(root).map_err(|e| e.to_string())?;
    let mut staged_rel_paths: Vec<String> = Vec::new();
    let mut sum = BackupSummary { files: 0, bytes: 0 };

    for i in 0..ar.len() {
        let f = ar.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().to_string();
        if !is_safe_backup_entry(&name) {
            continue;
        }
        let remaining = MAX_BACKUP_RESTORE_BYTES.saturating_sub(sum.bytes);
        if remaining == 0 {
            return Err("Backup exceeds 2 GiB safety limit".into());
        }
        let mut buf = Vec::new();
        f.take(remaining + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        if buf.len() as u64 > remaining {
            return Err("Backup exceeds 2 GiB safety limit".into());
        }
        if name == "library_index.json" {
            serde_json::from_slice::<super::library::LibraryIndex>(&buf)
                .map_err(|e| format!("Backup library_index.json is invalid: {e}"))?;
        }
        let staged_out = stage.path().join(&name);
        if let Some(p) = staged_out.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        super::archive::write_file_atomically(&staged_out, &buf)?;
        staged_rel_paths.push(name);
        sum.files += 1;
        sum.bytes = sum.bytes.saturating_add(buf.len() as u64);
    }

    if staged_rel_paths.is_empty() {
        return Err("Backup contained no restorable NoteSys files".into());
    }

    let rollback = tempfile::Builder::new().prefix(".restore_rollback_").tempdir_in(root).map_err(|e| e.to_string())?;
    let mut committed: Vec<(String, bool)> = Vec::with_capacity(staged_rel_paths.len());

    for rel in &staged_rel_paths {
        let live = root.join(rel);
        let had_prev = live.is_file();
        if had_prev {
            let bak = rollback.path().join(rel);
            if let Some(p) = bak.parent() {
                let _ = fs::create_dir_all(p);
            }
            if let Err(e) = fs::copy(&live, &bak) {
                rollback_committed(root, rollback.path(), &committed);
                return Err(format!("Could not snapshot existing file {rel}: {e}"));
            }
        }
        if let Some(p) = live.parent()
            && let Err(e) = fs::create_dir_all(p)
        {
            rollback_committed(root, rollback.path(), &committed);
            return Err(e.to_string());
        }
        let staged = stage.path().join(rel);
        let commit_res = fs::read(&staged)
            .map_err(|e| e.to_string())
            .and_then(|bytes| super::archive::write_file_atomically(&live, &bytes));
        if let Err(e) = commit_res {
            rollback_committed(root, rollback.path(), &committed);
            return Err(format!("Restore failed while committing {rel} (rolled back): {e}"));
        }
        committed.push((rel.clone(), had_prev));
    }
    Ok(sum)
}

fn rollback_committed(root: &Path, rollback_dir: &Path, committed: &[(String, bool)]) {
    for (rel, had_prev) in committed.iter().rev() {
        let live = root.join(rel);
        if *had_prev {
            let bak = rollback_dir.join(rel);
            if let Ok(bytes) = fs::read(&bak) {
                let _ = super::archive::write_file_atomically(&live, &bytes);
            }
        } else {
            let _ = fs::remove_file(&live);
        }
    }
}

#[cfg(test)]
mod fault_injection_tests {
    use super::*;

    #[test]
    fn rejects_non_backup_zip_and_path_traversal_entries() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.zip");
        {
            let mut z = ZipWriter::new(File::create(&bad).unwrap());
            z.start_file("random.txt", SimpleFileOptions::default()).unwrap();
            z.write_all(b"not a backup").unwrap();
            z.finish().unwrap();
        }
        assert!(preview_backup(&bad).is_err());

        let traversal = dir.path().join("trav.zip");
        {
            let mut z = ZipWriter::new(File::create(&traversal).unwrap());
            z.start_file("NOTESYS_BACKUP", SimpleFileOptions::default()).unwrap();
            z.write_all(b"v1").unwrap();
            z.start_file("notebooks/../../evil.notes", SimpleFileOptions::default()).unwrap();
            z.write_all(b"evil").unwrap();
            z.start_file("library_index.json", SimpleFileOptions::default()).unwrap();
            z.write_all(b"{}").unwrap();
            z.finish().unwrap();
        }
        let prev = preview_backup(&traversal).unwrap();
        assert!(prev.has_library_index);
        assert_eq!(prev.notebook_count, 0, "traversal entry must be rejected");
    }

    #[test]
    fn truncated_corrupt_zip_fails_cleanly_without_panic() {
        let dir = tempfile::tempdir().unwrap();
        let truncated = dir.path().join("cut.zip");
        fs::write(&truncated, b"PK\x03\x04truncated_mid_write").unwrap();
        assert!(preview_backup(&truncated).is_err());
        assert!(restore_library(&truncated).is_err());
    }
}
