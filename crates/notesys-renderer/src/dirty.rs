//! Incremental dirty-region tracking in page coordinates.

use crate::viewport::Rect2D;

const MAX_DIRTY_RECTS: usize = 16;

/// Tracks invalidated sub-regions of a page so single strokes or text edits never force full redraws.
#[derive(Debug, Default, Clone)]
pub struct DirtyRegionTracker {
    full_page: bool,
    rects: Vec<Rect2D>,
}

impl DirtyRegionTracker {
    pub fn mark_full_page(&mut self) {
        self.full_page = true;
        self.rects.clear();
    }

    pub fn mark_rect(&mut self, rect: Rect2D) {
        if self.full_page || rect.is_empty() {
            return;
        }
        for existing in &mut self.rects {
            if existing.expand(4.0).intersects(rect) {
                let merged = existing.union(rect);
                if merged.area() <= (existing.area() + rect.area()) * 1.6 + 64.0 {
                    *existing = merged;
                    return;
                }
            }
        }
        if self.rects.len() >= MAX_DIRTY_RECTS {
            let combined = self.rects.iter().copied().fold(rect, Rect2D::union);
            self.rects.clear();
            self.rects.push(combined);
        } else {
            self.rects.push(rect);
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.full_page || !self.rects.is_empty()
    }

    pub fn is_full_page(&self) -> bool {
        self.full_page
    }

    pub fn rects(&self) -> &[Rect2D] {
        &self.rects
    }

    pub fn take_all(&mut self) -> (bool, Vec<Rect2D>) {
        let full = std::mem::take(&mut self.full_page);
        let rects = std::mem::take(&mut self.rects);
        (full, rects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_nearby_stroke_rects_and_drains_cleanly() {
        let mut tracker = DirtyRegionTracker::default();
        tracker.mark_rect(Rect2D::new(10.0, 10.0, 20.0, 20.0));
        tracker.mark_rect(Rect2D::new(18.0, 12.0, 30.0, 22.0));
        assert_eq!(tracker.rects().len(), 1);
        assert_eq!(tracker.rects()[0], Rect2D::new(10.0, 10.0, 30.0, 22.0));
        let (full, drained) = tracker.take_all();
        assert!(!full);
        assert_eq!(drained.len(), 1);
        assert!(!tracker.is_dirty());
    }
}
