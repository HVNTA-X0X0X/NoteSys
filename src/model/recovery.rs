//! Rolling local archive snapshots. Protected notes never leave plaintext history.

use std::{fs, io, path::{Path, PathBuf}};
use chrono::{DateTime, Utc};

const INTERVAL_SECONDS: i64 = 300;
const KEEP: usize = 12;
const MAX_SNAPSHOT_BYTES: u64 = 128 * 1024 * 1024;

fn directory(archive: &Path) -> Option<PathBuf> {
    let id = archive.file_stem()?.to_str()?;
    uuid::Uuid::parse_str(id).ok()?;
    Some(archive.parent()?.join(".recovery").join(id))
}

pub struct Snapshot {
    pub timestamp: DateTime<Utc>,
    pub path: PathBuf,
}

pub fn snapshots(archive: &Path) -> Vec<Snapshot> {
    let mut entries: Vec<_> = directory(archive).and_then(|folder| fs::read_dir(folder).ok())
        .into_iter().flatten().flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !entry.file_type().ok()?.is_file() || path.extension()? != archive.extension()? {
                return None;
            }
            let stamp = path.file_stem()?.to_str()?.parse().ok()?;
            Some(Snapshot { timestamp: DateTime::from_timestamp_millis(stamp)?, path })
        })
        .collect();
    entries.sort_unstable_by_key(|item| std::cmp::Reverse(item.timestamp));
    entries
}

pub fn capture(archive: &Path, now: DateTime<Utc>) -> io::Result<()> {
    let (Some(folder), Some(ext)) = (directory(archive), archive.extension()) else { return Ok(()) };
    let Ok(metadata) = archive.metadata() else { return Ok(()) };
    if !metadata.is_file() || metadata.len() > MAX_SNAPSHOT_BYTES {
        return Ok(());
    }
    let previous = snapshots(archive);
    if previous.first().is_some_and(|item| {
        now.signed_duration_since(item.timestamp).num_seconds() < INTERVAL_SECONDS
    }) {
        return Ok(());
    }

    fs::create_dir_all(&folder)?;
    let target = folder.join(now.timestamp_millis().to_string()).with_extension(ext);
    // The live archive is replaced atomically. Linking its old inode avoids a full file copy.
    if fs::hard_link(archive, &target).is_err() {
        let mut temp = tempfile::NamedTempFile::new_in(&folder)?;
        io::copy(&mut fs::File::open(archive)?, &mut temp)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(&target).map_err(|error| error.error)?;
    }
    for item in previous.into_iter().skip(KEEP - 1) {
        fs::remove_file(item.path)?;
    }
    Ok(())
}

pub fn clear(archive: &Path) -> io::Result<()> {
    let Some(folder) = directory(archive) else { return Ok(()) };
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_archive_saves_keep_a_restorable_copy_and_lock_clears_it() {
        use super::super::archive::{NotebookAssets, load_notes_archive, lock_notes_archive_with,
            save_notes_archive, save_notes_archive_incremental};
        use super::super::document::Notebook;
        let temp = tempfile::tempdir().unwrap();
        let mut note = Notebook::new_text_document("History", None);
        let path = temp.path().join(format!("{}.notesysnote", note.id));
        let assets = NotebookAssets::default();
        note.flow_text = "Older version".into();
        save_notes_archive(&path, &note, &assets).unwrap();
        note.flow_text = "Current version".into();
        save_notes_archive_incremental(&path, &note, &assets.files, None).unwrap();
        let snapshots = snapshots(&path);
        assert_eq!(snapshots.len(), 1);
        assert_eq!(load_notes_archive(&snapshots[0].path).unwrap().0.flow_text, "Older version");
        lock_notes_archive_with(&path, "example", super::super::lock::KdfParams::TEST).unwrap();
        assert!(!snapshots[0].path.exists());
    }

    #[test]
    fn snapshots_keep_previous_bytes_throttle_and_rotate() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(format!("{}.notesysnote", uuid::Uuid::new_v4()));
        let now = DateTime::from_timestamp(1_750_000_000, 0).unwrap();
        super::super::archive::write_file_atomically(&path, b"before").unwrap();
        capture(&path, now).unwrap();
        super::super::archive::write_file_atomically(&path, b"after").unwrap();
        capture(&path, now + chrono::TimeDelta::seconds(1)).unwrap();
        let history = snapshots(&path);
        assert_eq!(history.len(), 1);
        assert_eq!(fs::read(&history[0].path).unwrap(), b"before");
        for i in 1..=KEEP {
            capture(&path, now + chrono::TimeDelta::seconds(i as i64 * 300)).unwrap();
        }
        assert_eq!(snapshots(&path).len(), KEEP);
        clear(&path).unwrap();
        assert!(snapshots(&path).is_empty());
    }
}
