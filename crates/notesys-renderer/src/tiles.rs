//! Bounded LRU tile cache for hardware/software page compositing.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};

use crate::viewport::Rect2D;

/// Zero-dependency fast FxHash-style hasher for integer-keyed tile caches.
#[derive(Clone, Copy, Debug, Default)]
pub struct FxBuildHasher;

#[derive(Clone, Copy, Debug, Default)]
pub struct FxHasher64 {
    hash: u64,
}

impl FxHasher64 {
    const K: u64 = 0x517cc1b727220a95;

    #[inline]
    fn mix(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(Self::K);
    }
}

impl Hasher for FxHasher64 {
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut i = 0;
        while i + 8 <= bytes.len() {
            let mut buf = [0u8; 8];
            buf.copy_from_slice(&bytes[i..i + 8]);
            self.mix(u64::from_ne_bytes(buf));
            i += 8;
        }
        while i < bytes.len() {
            self.mix(bytes[i] as u64);
            i += 1;
        }
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.mix(i as u64);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(i as u64);
    }

    #[inline]
    fn write_i16(&mut self, i: i16) {
        self.mix(i as u16 as u64);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.mix(i as u32 as u64);
    }
}

impl BuildHasher for FxBuildHasher {
    type Hasher = FxHasher64;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        FxHasher64::default()
    }
}

/// Stable key identifying one resolution-bucketed tile on a document page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub page_index: u32,
    pub zoom_bucket: i16,
    pub tx: i32,
    pub ty: i32,
}

#[derive(Debug, Clone)]
struct TileEntry<T> {
    bounds_page: Rect2D,
    bytes: usize,
    last_used: u64,
    payload: T,
}

/// Memory-bounded LRU tile cache supporting dirty-rect invalidation and page eviction.
#[derive(Debug)]
pub struct TileCache<T> {
    max_bytes: usize,
    used_bytes: usize,
    clock: u64,
    entries: HashMap<TileKey, TileEntry<T>, FxBuildHasher>,
}

impl<T> TileCache<T> {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1024),
            used_bytes: 0,
            clock: 0,
            entries: HashMap::with_hasher(FxBuildHasher),
        }
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, key: &TileKey) -> Option<&T> {
        self.clock = self.clock.wrapping_add(1);
        let stamp = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.last_used = stamp;
        Some(&entry.payload)
    }

    pub fn insert(&mut self, key: TileKey, bounds_page: Rect2D, bytes: usize, payload: T) {
        if let Some(old) = self.entries.remove(&key) {
            self.used_bytes = self.used_bytes.saturating_sub(old.bytes);
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(
            key,
            TileEntry {
                bounds_page,
                bytes,
                last_used: self.clock,
                payload,
            },
        );
        self.used_bytes = self.used_bytes.saturating_add(bytes);
        self.evict_over_budget();
    }

    /// Invalidate only tiles on `page_index` intersecting `dirty_page_rect`.
    pub fn invalidate_rect(&mut self, page_index: u32, dirty_page_rect: Rect2D) -> usize {
        let mut removed = 0usize;
        self.entries.retain(|key, entry| {
            if key.page_index == page_index && entry.bounds_page.intersects(dirty_page_rect) {
                self.used_bytes = self.used_bytes.saturating_sub(entry.bytes);
                removed += 1;
                false
            } else {
                true
            }
        });
        removed
    }

    /// Invalidate every tile for `page_index`.
    pub fn invalidate_page(&mut self, page_index: u32) {
        self.entries.retain(|key, entry| {
            if key.page_index == page_index {
                self.used_bytes = self.used_bytes.saturating_sub(entry.bytes);
                false
            } else {
                true
            }
        });
    }

    /// Clear all GPU/CPU tile handles (e.g. on WGPU device loss).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }

    fn evict_over_budget(&mut self) {
        while self.used_bytes > self.max_bytes && !self.entries.is_empty() {
            let Some((&oldest_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used) else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.used_bytes = self.used_bytes.saturating_sub(removed.bytes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_byte_budget_and_invalidates_only_affected_tiles() {
        let mut cache = TileCache::new(4096);
        let k0 = TileKey { page_index: 0, zoom_bucket: 2, tx: 0, ty: 0 };
        let k1 = TileKey { page_index: 0, zoom_bucket: 2, tx: 1, ty: 0 };
        let k2 = TileKey { page_index: 0, zoom_bucket: 2, tx: 2, ty: 0 };

        cache.insert(k0, Rect2D::from_xywh(0.0, 0.0, 100.0, 100.0), 2048, "t0");
        cache.insert(k1, Rect2D::from_xywh(100.0, 0.0, 100.0, 100.0), 2048, "t1");
        assert_eq!(cache.get(&k0), Some(&"t0"));
        cache.insert(k2, Rect2D::from_xywh(200.0, 0.0, 100.0, 100.0), 2048, "t2");
        assert!(cache.used_bytes() <= 4096);
        assert!(cache.get(&k1).is_none());
        assert_eq!(cache.get(&k0), Some(&"t0"));

        let removed = cache.invalidate_rect(0, Rect2D::new(10.0, 10.0, 30.0, 30.0));
        assert_eq!(removed, 1);
        assert!(cache.get(&k0).is_none());
        assert_eq!(cache.get(&k2), Some(&"t2"));
    }
}
