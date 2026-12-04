//! The Recycling Bin keeps deleted notebooks and folders for 30 days, then deletes them for good.
//!
//! The library stores *when* each item went into the bin; this module stamps new arrivals, forgets
//! restored items and tells the caller which ones have expired. Cloud copies follow the same rule
//! through the service's own trash (see `CloudProvider::trash`).

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::model::library::LibraryIndex;

pub const RETENTION_DAYS: i64 = 30;

#[derive(Debug, Default, PartialEq)]
pub struct Expired {
    pub notebooks: Vec<Uuid>,
    pub folders: Vec<Uuid>,
}

/// Bring the stamps in line with what is trashed now, and list what is past its 30 days.
pub fn reconcile(index: &mut LibraryIndex, now: DateTime<Utc>) -> Expired {
    let trashed: Vec<Uuid> = index.notebooks.iter().filter(|n| n.trashed).map(|n| n.id).chain(index.folders.iter().filter(|f| f.trashed).map(|f| f.id)).collect();
    for id in &trashed {
        index.trashed_at.entry(*id).or_insert(now);
    }
    // Restored or deleted items lose their stamp.
    index.trashed_at.retain(|id, _| trashed.contains(id));
    let cutoff = now - Duration::days(RETENTION_DAYS);
    let old = |id: &Uuid| index.trashed_at.get(id).is_some_and(|t| *t <= cutoff);
    Expired {
        notebooks: index.notebooks.iter().filter(|n| n.trashed && old(&n.id)).map(|n| n.id).collect(),
        folders: index.folders.iter().filter(|f| f.trashed && old(&f.id)).map(|f| f.id).collect(),
    }
}

/// "29 days left" / "Deleted tomorrow" / "Deleted today".
pub fn label(index: &LibraryIndex, id: Uuid, now: DateTime<Utc>) -> Option<String> {
    let t = index.trashed_at.get(&id)?;
    let hours = (*t + Duration::days(RETENTION_DAYS) - now).num_hours().max(0);
    Some(match hours {
        0..=23 => "Deleted today".to_string(),
        24..=47 => "Deleted tomorrow".to_string(),
        h => format!("{} days left", (h + 23) / 24),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::library::NotebookMeta;

    fn meta(trashed: bool) -> NotebookMeta {
        let nb = crate::model::document::Notebook::new("n", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        NotebookMeta {
            id: nb.id, title: nb.title, kind: nb.kind, workspace: nb.workspace, folder_id: None, cover: nb.cover, default_size: nb.default_size,
            default_template: nb.default_template, default_theme: nb.default_theme, page_count: 1, bookmarked_pages: vec![], favorite: false, trashed,
            is_pdf_document: false, created_at: nb.created_at, modified_at: nb.modified_at, file_size_bytes: 0, tags: vec![], search_corpus: String::new(), pos: None, locked: false,
        }
    }

    #[test]
    fn items_are_stamped_when_they_arrive_and_forgotten_when_restored() {
        let mut idx = LibraryIndex::default();
        let (a, b) = (meta(true), meta(false));
        let (ida, idb) = (a.id, b.id);
        idx.notebooks = vec![a, b];
        let now = Utc::now();
        assert_eq!(reconcile(&mut idx, now), Expired::default());
        assert_eq!(idx.trashed_at.get(&ida), Some(&now));
        assert!(!idx.trashed_at.contains_key(&idb));
        // The stamp is not renewed on later passes.
        reconcile(&mut idx, now + Duration::days(3));
        assert_eq!(idx.trashed_at.get(&ida), Some(&now));
        // Restoring clears it; trashing again starts a new 30 days.
        idx.notebooks[0].trashed = false;
        reconcile(&mut idx, now + Duration::days(4));
        assert!(idx.trashed_at.is_empty());
        idx.notebooks[0].trashed = true;
        reconcile(&mut idx, now + Duration::days(5));
        assert_eq!(idx.trashed_at.get(&ida), Some(&(now + Duration::days(5))));
    }

    #[test]
    fn exactly_thirty_days_in_the_bin_expires_an_item() {
        let mut idx = LibraryIndex::default();
        let a = meta(true);
        let id = a.id;
        idx.notebooks = vec![a];
        let t0 = Utc::now();
        reconcile(&mut idx, t0);
        assert!(reconcile(&mut idx, t0 + Duration::days(29) + Duration::hours(23)).notebooks.is_empty());
        assert_eq!(reconcile(&mut idx, t0 + Duration::days(30)).notebooks, vec![id]);
    }

    #[test]
    fn the_countdown_reads_naturally() {
        let mut idx = LibraryIndex::default();
        let a = meta(true);
        let id = a.id;
        idx.notebooks = vec![a];
        let t0 = Utc::now();
        reconcile(&mut idx, t0);
        assert_eq!(label(&idx, id, t0).unwrap(), "30 days left");
        assert_eq!(label(&idx, id, t0 + Duration::days(10)).unwrap(), "20 days left");
        assert_eq!(label(&idx, id, t0 + Duration::days(29)).unwrap(), "Deleted tomorrow");
        assert_eq!(label(&idx, id, t0 + Duration::days(29) + Duration::hours(12)).unwrap(), "Deleted today");
        assert_eq!(label(&idx, Uuid::new_v4(), t0), None);
    }

    #[test]
    fn a_library_saved_before_this_field_still_loads() {
        let old = r#"{"folders":[],"notebooks":[]}"#;
        let idx: LibraryIndex = serde_json::from_str(old).unwrap();
        assert!(idx.trashed_at.is_empty());
    }
}
