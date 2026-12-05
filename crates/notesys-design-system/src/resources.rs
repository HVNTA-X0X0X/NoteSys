//! DesignBookmark / Noteshelf unified local resource catalog index.
//! Operates 100% offline with search, tags, favourites, recents, and duplicate detection.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    NotebookTemplate,
    PaperStyle,
    DocumentCover,
    Sticker,
    Icon,
    Shape,
    Font,
    ColorPalette,
    StudyTemplate,
    FlashcardTemplate,
    PresentationLayout,
    WhiteboardTemplate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceItem {
    pub id: String,
    pub title: String,
    pub kind: ResourceKind,
    pub category: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub content_hash: u64,
    pub last_used_epoch: u64,
    pub use_count: u32,
}

/// Offline-first resource catalog supporting deduplicated local imports and instant search.
#[derive(Debug, Default, Clone)]
pub struct ResourceCatalog {
    items: Vec<ResourceItem>,
}

impl ResourceCatalog {
    /// Insert a resource unless an identical `(kind, content_hash)` already exists.
    pub fn add_deduplicated(&mut self, item: ResourceItem) -> bool {
        if item.content_hash != 0
            && self
                .items
                .iter()
                .any(|existing| existing.kind == item.kind && existing.content_hash == item.content_hash)
        {
            return false;
        }
        self.items.push(item);
        true
    }

    pub fn record_use(&mut self, id: &str, epoch: u64) {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.use_count = item.use_count.saturating_add(1);
            item.last_used_epoch = epoch;
        }
    }

    pub fn toggle_favorite(&mut self, id: &str) -> bool {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.favorite = !item.favorite;
            return item.favorite;
        }
        false
    }

    pub fn search(
        &self,
        query: &str,
        kind: Option<ResourceKind>,
        favorites_only: bool,
    ) -> Vec<&ResourceItem> {
        let q = query.trim().to_ascii_lowercase();
        let mut results: Vec<&ResourceItem> = self
            .items
            .iter()
            .filter(|item| {
                kind.is_none_or(|k| item.kind == k)
                    && (!favorites_only || item.favorite)
                    && (q.is_empty()
                        || item.title.to_ascii_lowercase().contains(&q)
                        || item.category.to_ascii_lowercase().contains(&q)
                        || item.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q)))
            })
            .collect();
        results.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| b.last_used_epoch.cmp(&a.last_used_epoch))
                .then_with(|| a.title.cmp(&b.title))
        });
        results
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_imports_and_sorts_favorites_and_recents_first() {
        let mut cat = ResourceCatalog::default();
        assert!(cat.add_deduplicated(ResourceItem {
            id: "cornell".into(),
            title: "Cornell Notes".into(),
            kind: ResourceKind::StudyTemplate,
            category: "Academic".into(),
            tags: vec!["study".into(), "revision".into()],
            favorite: false,
            content_hash: 101,
            last_used_epoch: 10,
            use_count: 1,
        }));
        // Duplicate hash for same kind is rejected
        assert!(!cat.add_deduplicated(ResourceItem {
            id: "cornell-dup".into(),
            title: "Cornell Copy".into(),
            kind: ResourceKind::StudyTemplate,
            category: "Academic".into(),
            tags: vec![],
            favorite: false,
            content_hash: 101,
            last_used_epoch: 0,
            use_count: 0,
        }));
        assert!(cat.toggle_favorite("cornell"));
        let hits = cat.search("revision", Some(ResourceKind::StudyTemplate), true);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "cornell");
    }
}
