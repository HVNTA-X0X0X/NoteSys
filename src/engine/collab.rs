//! Collaborative ink & object CRDT engine (CollaNote / Freeform shared multi-editor core).
//!
//! Operates completely offline (with local multi-editor simulation) and preserves single-user
//! offline editing. Every stroke, transform, delete, and comment carries a deterministic Lamport
//! `OpId` so concurrent edits from multiple editors converge identically regardless of arrival order.

use std::collections::{BTreeMap, HashMap, HashSet};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::ink::{RgbaColor, Stroke};

pub type AuthorId = Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct OpId {
    pub clock: u64,
    pub author: AuthorId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CollabOpKind {
    AddStroke { page_id: Uuid, stroke: Stroke },
    DeleteStroke { page_id: Uuid, stroke_id: Uuid },
    TranslateStroke { page_id: Uuid, stroke_id: Uuid, dx: f32, dy: f32 },
    RecolorStroke { page_id: Uuid, stroke_id: Uuid, color: RgbaColor },
    AddComment { page_id: Uuid, id: Uuid, x_mm: f32, y_mm: f32, text: String },
    SetBlockText { block_id: Uuid, text: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollabOp {
    pub id: OpId,
    pub kind: CollabOpKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteCursor {
    pub author: AuthorId,
    pub display_name: String,
    pub page_id: Uuid,
    pub x_mm: f32,
    pub y_mm: f32,
    pub pen_down: bool,
    pub color: RgbaColor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollabComment {
    pub id: Uuid,
    pub author: AuthorId,
    pub page_id: Uuid,
    pub x_mm: f32,
    pub y_mm: f32,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct CollabDoc {
    pub local_author: AuthorId,
    pub clock: u64,
    pub ops: BTreeMap<OpId, CollabOp>,
    pub remote_cursors: HashMap<AuthorId, RemoteCursor>,
    pub hidden_authors: HashSet<AuthorId>,
}

impl CollabDoc {
    pub fn new(local_author: AuthorId) -> Self {
        Self {
            local_author,
            clock: 0,
            ops: BTreeMap::new(),
            remote_cursors: HashMap::new(),
            hidden_authors: HashSet::new(),
        }
    }

    pub fn emit(&mut self, kind: CollabOpKind) -> CollabOp {
        self.clock += 1;
        let op = CollabOp {
            id: OpId { clock: self.clock, author: self.local_author },
            kind,
        };
        self.ops.insert(op.id, op.clone());
        op
    }

    pub fn merge_remote(&mut self, incoming: &[CollabOp]) -> usize {
        let mut applied = 0usize;
        for op in incoming {
            self.clock = self.clock.max(op.id.clock);
            if let std::collections::btree_map::Entry::Vacant(slot) = self.ops.entry(op.id) {
                slot.insert(op.clone());
                applied += 1;
            }
        }
        applied
    }

    pub fn materialize_strokes(&self, page_id: Uuid) -> Vec<Stroke> {
        let mut strokes: Vec<(Uuid, AuthorId, Stroke)> = Vec::new();
        let mut index_by_id: rustc_hash::FxHashMap<Uuid, usize> = rustc_hash::FxHashMap::default();
        let mut tombstones: HashSet<Uuid> = HashSet::new();
        for op in self.ops.values() {
            match &op.kind {
                CollabOpKind::AddStroke { page_id: pid, stroke } if *pid == page_id => {
                    index_by_id.entry(stroke.id).or_insert_with(|| {
                        let idx = strokes.len();
                        strokes.push((stroke.id, op.id.author, stroke.clone()));
                        idx
                    });
                }
                CollabOpKind::DeleteStroke { page_id: pid, stroke_id } if *pid == page_id => {
                    tombstones.insert(*stroke_id);
                }
                CollabOpKind::TranslateStroke { page_id: pid, stroke_id, dx, dy } if *pid == page_id => {
                    if let Some(&idx) = index_by_id.get(stroke_id) {
                        strokes[idx].2.translate(*dx, *dy);
                    }
                }
                CollabOpKind::RecolorStroke { page_id: pid, stroke_id, color } if *pid == page_id => {
                    if let Some(&idx) = index_by_id.get(stroke_id) {
                        strokes[idx].2.color = *color;
                    }
                }
                _ => {}
            }
        }
        strokes
            .into_iter()
            .filter(|(id, author, _)| !tombstones.contains(id) && !self.hidden_authors.contains(author))
            .map(|(_, _, s)| s)
            .collect()
    }

    pub fn materialize_block_text(&self, block_id: Uuid) -> Option<&str> {
        self.ops.values().rev().find_map(|op| match &op.kind {
            CollabOpKind::SetBlockText { block_id: bid, text } if *bid == block_id => Some(text.as_str()),
            _ => None,
        })
    }

    pub fn materialize_comments(&self, page_id: Uuid) -> Vec<CollabComment> {
        self.ops
            .values()
            .filter_map(|op| match &op.kind {
                CollabOpKind::AddComment { page_id: pid, id, x_mm, y_mm, text }
                    if *pid == page_id && !self.hidden_authors.contains(&op.id.author) =>
                {
                    Some(CollabComment {
                        id: *id,
                        author: op.id.author,
                        page_id: *pid,
                        x_mm: *x_mm,
                        y_mm: *y_mm,
                        text: text.clone(),
                    })
                }
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ink::{PenTool, StrokeSample};

    fn sample_stroke(x: f32) -> Stroke {
        Stroke::new(
            PenTool::BallpointPen,
            RgbaColor::rgb(20, 20, 20),
            0.5,
            vec![
                StrokeSample { x, y: 10.0, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: x + 10.0, y: 12.0, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 20 },
            ],
        )
    }

    #[test]
    fn two_simulated_editors_converge_without_data_loss() {
        let page = Uuid::new_v4();
        let block = Uuid::new_v4();
        let mut alice = CollabDoc::new(Uuid::new_v4());
        let mut bob = CollabDoc::new(Uuid::new_v4());

        let s_a = sample_stroke(10.0);
        let s_b = sample_stroke(50.0);
        let op_a1 = alice.emit(CollabOpKind::AddStroke { page_id: page, stroke: s_a.clone() });
        let op_a2 = alice.emit(CollabOpKind::SetBlockText { block_id: block, text: "Draft A".into() });
        let op_b1 = bob.emit(CollabOpKind::AddStroke { page_id: page, stroke: s_b.clone() });
        let op_b2 = bob.emit(CollabOpKind::RecolorStroke { page_id: page, stroke_id: s_b.id, color: RgbaColor::rgb(220, 38, 38) });

        alice.merge_remote(&[op_b2.clone(), op_b1.clone()]);
        bob.merge_remote(&[op_a1.clone(), op_a2.clone()]);

        let sa = alice.materialize_strokes(page);
        let sb = bob.materialize_strokes(page);
        assert_eq!(sa.len(), 2);
        assert_eq!(sb.len(), 2);
        assert_eq!(sa.iter().map(|s| s.id).collect::<Vec<_>>(), sb.iter().map(|s| s.id).collect::<Vec<_>>());
        assert_eq!(alice.materialize_block_text(block), bob.materialize_block_text(block));

        alice.hidden_authors.insert(bob.local_author);
        assert_eq!(alice.materialize_strokes(page).len(), 1);
    }
}
