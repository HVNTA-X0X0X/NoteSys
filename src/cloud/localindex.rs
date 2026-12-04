//! What stays on this computer: recently opened notebooks, pins, folders watched for new files and
//! the tags used to find things. None of it is uploaded.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_RECENTS: usize = 30;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub notebook: Uuid,
    pub opened: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitoredFolder {
    pub path: PathBuf,
    #[serde(default)]
    pub recursive: bool,
    /// Add what is found to the library without asking.
    #[serde(default)]
    pub auto_import: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LocalIndex {
    #[serde(default)]
    pub recents: Vec<Recent>,
    #[serde(default)]
    pub pins: Vec<Uuid>,
    #[serde(default)]
    pub monitored: Vec<MonitoredFolder>,
    /// Files already offered or imported from the monitored folders: path -> (size, modified seconds).
    #[serde(default)]
    pub seen: BTreeMap<String, (u64, i64)>,
    #[serde(default)]
    pub tags: BTreeMap<Uuid, BTreeSet<String>>,
}

/// File types a monitored folder brings in.
pub const WATCHED_EXTENSIONS: &[&str] = &["notes", "pdf"];

impl LocalIndex {
    pub fn load(dir: &Path) -> LocalIndex {
        fs::read(dir.join("local_index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let b = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        fs::create_dir_all(dir)?;
        let tmp = dir.join("local_index.json.tmp");
        fs::write(&tmp, b)?;
        fs::rename(tmp, dir.join("local_index.json"))
    }

    // ---- recents

    pub fn touch_recent(&mut self, id: Uuid, now: DateTime<Utc>) {
        self.recents.retain(|r| r.notebook != id);
        self.recents.insert(0, Recent { notebook: id, opened: now });
        self.recents.truncate(MAX_RECENTS);
    }

    pub fn forget_notebook(&mut self, id: Uuid) {
        self.recents.retain(|r| r.notebook != id);
        self.pins.retain(|p| *p != id);
        self.tags.remove(&id);
    }

    // ---- pins

    /// Pin or unpin; returns whether it is pinned now.
    pub fn toggle_pin(&mut self, id: Uuid) -> bool {
        if let Some(i) = self.pins.iter().position(|p| *p == id) {
            self.pins.remove(i);
            false
        } else {
            self.pins.insert(0, id);
            true
        }
    }

    pub fn is_pinned(&self, id: Uuid) -> bool {
        self.pins.contains(&id)
    }

    // ---- tags

    /// Tags are case-insensitive words without commas or surrounding space.
    pub fn normalise_tag(tag: &str) -> Option<String> {
        let t = tag.trim().trim_start_matches('#').replace(',', " ");
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        (!t.is_empty() && t.chars().count() <= 40).then_some(t)
    }

    pub fn add_tag(&mut self, id: Uuid, tag: &str) -> bool {
        match Self::normalise_tag(tag) {
            Some(t) => self.tags.entry(id).or_default().insert(t),
            None => false,
        }
    }

    #[cfg(test)]
    pub fn remove_tag(&mut self, id: Uuid, tag: &str) -> bool {
        let Some(t) = Self::normalise_tag(tag) else { return false };
        let removed = self.tags.get_mut(&id).is_some_and(|s| s.remove(&t));
        if self.tags.get(&id).is_some_and(|s| s.is_empty()) {
            self.tags.remove(&id);
        }
        removed
    }

    #[cfg(test)]
    pub fn tags_of(&self, id: Uuid) -> Vec<String> {
        self.tags.get(&id).map(|s| s.iter().cloned().collect()).unwrap_or_default()
    }

    /// Every tag in use with how many notebooks carry it, most used first.
    pub fn tag_counts(&self) -> Vec<(String, usize)> {
        let mut m: BTreeMap<&str, usize> = BTreeMap::new();
        for s in self.tags.values() {
            for t in s {
                *m.entry(t).or_default() += 1;
            }
        }
        let mut v: Vec<(String, usize)> = m.into_iter().map(|(k, c)| (k.to_string(), c)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Notebooks that carry every one of `wanted`.
    pub fn with_tags(&self, wanted: &[String]) -> Vec<Uuid> {
        let wanted: Vec<String> = wanted.iter().filter_map(|t| Self::normalise_tag(t)).collect();
        self.tags.iter().filter(|(_, s)| wanted.iter().all(|w| s.contains(w))).map(|(id, _)| *id).collect()
    }

    // ---- monitored folders

    pub fn add_monitored(&mut self, path: &Path, recursive: bool, auto_import: bool) -> bool {
        if self.monitored.iter().any(|m| m.path == path) {
            return false;
        }
        self.monitored.push(MonitoredFolder { path: path.to_path_buf(), recursive, auto_import });
        true
    }

    pub fn remove_monitored(&mut self, path: &Path) {
        self.monitored.retain(|m| m.path != path);
    }

    /// Files in the monitored folders that are new or changed since the last scan. They are marked
    /// as seen, so each is reported once.
    pub fn scan_monitored(&mut self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut live: HashSet<String> = HashSet::new();
        for m in self.monitored.clone() {
            let mut stack = vec![m.path.clone()];
            let mut visited = 0usize;
            while let Some(d) = stack.pop() {
                let Ok(rd) = fs::read_dir(&d) else { continue };
                for e in rd.filter_map(|e| e.ok()) {
                    visited += 1;
                    if visited > 50_000 {
                        break;
                    }
                    let p = e.path();
                    let Ok(md) = e.metadata() else { continue };
                    let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
                    if hidden {
                        continue;
                    }
                    if md.is_dir() {
                        if m.recursive {
                            stack.push(p);
                        }
                        continue;
                    }
                    let ext_ok = p.extension().is_some_and(|x| WATCHED_EXTENSIONS.contains(&x.to_string_lossy().to_lowercase().as_str()));
                    if !ext_ok {
                        continue;
                    }
                    let stamp = (md.len(), md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0));
                    let k = p.to_string_lossy().into_owned();
                    live.insert(k.clone());
                    if self.seen.get(&k) != Some(&stamp) {
                        self.seen.insert(k, stamp);
                        found.push(p);
                    }
                }
            }
        }
        // Forget files that were removed, so a file put back later is offered again.
        self.seen.retain(|k, _| live.contains(k) || !self.monitored.iter().any(|m| Path::new(k).starts_with(&m.path)));
        found.sort();
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recents_are_newest_first_without_duplicates_and_capped() {
        let mut ix = LocalIndex::default();
        let ids: Vec<Uuid> = (0..40).map(|_| Uuid::new_v4()).collect();
        let t = Utc::now();
        for id in &ids {
            ix.touch_recent(*id, t);
        }
        assert_eq!(ix.recents.len(), MAX_RECENTS);
        assert_eq!(ix.recents[0].notebook, ids[39]);
        ix.touch_recent(ids[35], t);
        assert_eq!(ix.recents[0].notebook, ids[35]);
        assert_eq!(ix.recents.iter().filter(|r| r.notebook == ids[35]).count(), 1);
    }

    #[test]
    fn pins_toggle() {
        let mut ix = LocalIndex::default();
        let id = Uuid::new_v4();
        assert!(ix.toggle_pin(id));
        assert!(ix.is_pinned(id));
        assert!(!ix.toggle_pin(id));
        assert!(!ix.is_pinned(id));
    }

    #[test]
    fn tags_are_normalised_searched_and_counted() {
        let mut ix = LocalIndex::default();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        assert!(ix.add_tag(a, " #Physics "));
        assert!(!ix.add_tag(a, "physics"), "same tag in another case is the same tag");
        assert!(ix.add_tag(a, "exam, prep"));
        assert!(ix.add_tag(b, "physics"));
        assert!(!ix.add_tag(b, "   "));
        assert_eq!(ix.tags_of(a), vec!["exam prep", "physics"]);
        assert_eq!(ix.tag_counts(), vec![("physics".to_string(), 2), ("exam prep".to_string(), 1)]);
        assert_eq!(ix.with_tags(&["Physics".into()]).len(), 2);
        assert_eq!(ix.with_tags(&["physics".into(), "exam prep".into()]), vec![a]);
        assert!(ix.remove_tag(b, "PHYSICS"));
        assert!(!ix.tags.contains_key(&b), "an empty tag set is dropped");
        ix.forget_notebook(a);
        assert!(ix.tags.is_empty());
    }

    #[test]
    fn monitored_folders_report_each_new_or_changed_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(dir.path().join("a.notes"), b"1").unwrap();
        fs::write(dir.path().join("b.pdf"), b"22").unwrap();
        fs::write(dir.path().join("c.txt"), b"x").unwrap();
        fs::write(dir.path().join(".hidden.notes"), b"x").unwrap();
        fs::write(sub.join("d.notes"), b"3").unwrap();
        let mut ix = LocalIndex::default();
        assert!(ix.add_monitored(dir.path(), false, false));
        assert!(!ix.add_monitored(dir.path(), true, true), "no duplicates");
        let first = ix.scan_monitored();
        assert_eq!(first.len(), 2, "{first:?}");
        assert!(ix.scan_monitored().is_empty(), "reported once");
        // Changed file is reported again; a file in a sub-folder only when recursive.
        fs::write(dir.path().join("a.notes"), b"longer now").unwrap();
        assert_eq!(ix.scan_monitored(), vec![dir.path().join("a.notes")]);
        ix.monitored[0].recursive = true;
        assert_eq!(ix.scan_monitored(), vec![sub.join("d.notes")]);
        // Removed and put back: offered again.
        fs::remove_file(sub.join("d.notes")).unwrap();
        assert!(ix.scan_monitored().is_empty());
        fs::write(sub.join("d.notes"), b"3").unwrap();
        assert_eq!(ix.scan_monitored(), vec![sub.join("d.notes")]);
        ix.remove_monitored(dir.path());
        assert!(ix.scan_monitored().is_empty());
    }

    #[test]
    fn the_index_round_trips_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut ix = LocalIndex::default();
        let id = Uuid::new_v4();
        ix.touch_recent(id, Utc::now());
        ix.toggle_pin(id);
        ix.add_tag(id, "x");
        ix.add_monitored(dir.path(), true, false);
        ix.save(dir.path()).unwrap();
        assert_eq!(LocalIndex::load(dir.path()), ix);
        assert_eq!(LocalIndex::load(&dir.path().join("missing")), LocalIndex::default());
    }
}
