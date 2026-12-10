use smallvec::SmallVec;
use crate::model::ink::{Aabb, Stroke};

const MAX_ITEMS_PER_NODE: usize = 16;
const MAX_DEPTH: usize = 7;

/// Spatial Quadtree indexing stroke indices by AABB for O(log n) viewport culling,
/// eraser hit-testing, and lasso selection even on pages with 10,000+ strokes.
#[derive(Debug, Clone)]
pub struct StrokeQuadtree {
    bounds: Aabb,
    depth: u8,
    items: SmallVec<[(usize, Aabb); MAX_ITEMS_PER_NODE]>,
    children: Option<Box<[StrokeQuadtree; 4]>>,
}

impl StrokeQuadtree {
    pub fn build(page_w: f32, page_h: f32, strokes: &[Stroke]) -> Self {
        let bounds = Aabb {
            min_x: -50.0,
            min_y: -50.0,
            max_x: page_w + 50.0,
            max_y: page_h + 50.0,
        };
        let bounds = strokes.iter().filter(|s| s.aabb.is_valid()).fold(bounds, |area, stroke| area.union(&stroke.aabb));
        let mut tree = Self::new_node(bounds, 0);
        for (idx, stroke) in strokes.iter().enumerate() {
            if stroke.aabb.is_valid() {
                tree.insert(idx, stroke.aabb);
            }
        }
        tree
    }

    /// Is `a` entirely inside the area this tree indexes? (A stroke outside it cannot be inserted.)
    #[inline]
    pub fn covers(&self, a: &Aabb) -> bool {
        a.min_x >= self.bounds.min_x && a.min_y >= self.bounds.min_y && a.max_x <= self.bounds.max_x && a.max_y <= self.bounds.max_y
    }

    #[inline]
    fn new_node(bounds: Aabb, depth: u8) -> Self {
        Self {
            bounds,
            depth,
            items: SmallVec::new(),
            children: None,
        }
    }

    pub fn insert(&mut self, index: usize, aabb: Aabb) {
        if !self.bounds.intersects(&aabb) {
            return;
        }
        self.insert_unchecked(index, aabb);
    }

    fn insert_unchecked(&mut self, index: usize, aabb: Aabb) {
        if self.children.is_some() {
            if let Some(q) = self.child_quadrant(&aabb)
                && let Some(children) = self.children.as_mut()
            {
                children[q].insert_unchecked(index, aabb);
                return;
            }
            self.items.push((index, aabb));
            return;
        }

        self.items.push((index, aabb));
        if self.items.len() > MAX_ITEMS_PER_NODE && (self.depth as usize) < MAX_DEPTH {
            self.subdivide();
        }
    }

    #[inline]
    fn child_quadrant(&self, aabb: &Aabb) -> Option<usize> {
        let (cx, cy) = self.bounds.center();
        let top = aabb.max_y <= cy;
        let bottom = aabb.min_y >= cy;
        let left = aabb.max_x <= cx;
        let right = aabb.min_x >= cx;

        if top && left {
            Some(0)
        } else if top && right {
            Some(1)
        } else if bottom && left {
            Some(2)
        } else if bottom && right {
            Some(3)
        } else {
            None
        }
    }

    fn subdivide(&mut self) {
        let (cx, cy) = self.bounds.center();
        let b = self.bounds;
        let d = self.depth + 1;
        let mut children = Box::new([
            Self::new_node(
                Aabb {
                    min_x: b.min_x,
                    min_y: b.min_y,
                    max_x: cx,
                    max_y: cy,
                },
                d,
            ),
            Self::new_node(
                Aabb {
                    min_x: cx,
                    min_y: b.min_y,
                    max_x: b.max_x,
                    max_y: cy,
                },
                d,
            ),
            Self::new_node(
                Aabb {
                    min_x: b.min_x,
                    min_y: cy,
                    max_x: cx,
                    max_y: b.max_y,
                },
                d,
            ),
            Self::new_node(
                Aabb {
                    min_x: cx,
                    min_y: cy,
                    max_x: b.max_x,
                    max_y: b.max_y,
                },
                d,
            ),
        ]);

        let existing = std::mem::take(&mut self.items);
        for (idx, aabb) in existing {
            if let Some(q) = self.child_quadrant(&aabb) {
                children[q].insert_unchecked(idx, aabb);
            } else {
                self.items.push((idx, aabb));
            }
        }
        self.children = Some(children);
    }

    #[inline(always)]
    fn contains_aabb(outer: &Aabb, inner: &Aabb) -> bool {
        outer.min_x <= inner.min_x
            && outer.min_y <= inner.min_y
            && outer.max_x >= inner.max_x
            && outer.max_y >= inner.max_y
    }

    #[inline]
    fn collect_all(&self, out: &mut Vec<usize>) {
        out.extend(self.items.iter().map(|&(idx, _)| idx));
        if let Some(children) = self.children.as_ref() {
            for child in children.iter() {
                child.collect_all(out);
            }
        }
    }

    /// Query all candidate stroke indices whose AABB intersects `region`.
    /// When `region` fully encloses a quadtree node, collects the entire subtree without
    /// redundant per-stroke AABB intersection checks.
    #[inline]
    pub fn query(&self, region: &Aabb, out: &mut Vec<usize>) {
        if !self.bounds.intersects(region) {
            return;
        }
        if Self::contains_aabb(region, &self.bounds) {
            self.collect_all(out);
            return;
        }
        for &(idx, ref aabb) in &self.items {
            if aabb.intersects(region) {
                out.push(idx);
            }
        }
        if let Some(children) = self.children.as_ref() {
            for child in children.iter() {
                child.query(region, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadtree_full_containment_fast_path_matches_exact_set() {
        let mut tree = StrokeQuadtree::new_node(
            Aabb { min_x: 0.0, min_y: 0.0, max_x: 200.0, max_y: 200.0 },
            0,
        );
        for i in 0..80usize {
            let x = (i % 10) as f32 * 18.0 + 4.0;
            let y = (i / 10) as f32 * 22.0 + 4.0;
            tree.insert(i, Aabb { min_x: x, min_y: y, max_x: x + 8.0, max_y: y + 8.0 });
        }
        let mut all = Vec::new();
        tree.query(&Aabb { min_x: -10.0, min_y: -10.0, max_x: 250.0, max_y: 250.0 }, &mut all);
        all.sort_unstable();
        assert_eq!(all, (0..80usize).collect::<Vec<_>>());

        let mut sub = Vec::new();
        tree.query(&Aabb { min_x: 0.0, min_y: 0.0, max_x: 25.0, max_y: 30.0 }, &mut sub);
        assert!(sub.contains(&0) && sub.contains(&1));
        assert!(!sub.contains(&79));
    }
}
