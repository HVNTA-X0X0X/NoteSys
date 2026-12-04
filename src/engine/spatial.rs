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

    /// Query all candidate stroke indices whose AABB intersects `region`.
    pub fn query(&self, region: &Aabb, out: &mut Vec<usize>) {
        if !self.bounds.intersects(region) {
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
