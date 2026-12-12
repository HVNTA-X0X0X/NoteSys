//! Three-way merge of a notebook edited on two computers.
//!
//! `base` is the copy both sides last agreed on, `local` is this computer's copy, `remote` is the
//! cloud's. The merge works page by page (pages have stable ids):
//!
//! * a page only one side changed takes that side's version;
//! * a page both sides changed keeps ours, and the cloud's version is added as an extra page right
//!   after it, so nothing anyone wrote is lost;
//! * a page one side deleted is deleted, unless the other side edited it, then it stays;
//! * pages added on either side are kept, placed where they were relative to their neighbours;
//! * notebook-level settings (title, cover, tags, ...) merge field by field, ours winning a clash.

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::model::archive::NotebookAssets;
use crate::model::document::{Notebook, Page};

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictKind {
    /// Both sides edited the page; the cloud version was kept as a copy.
    BothEdited { copy_id: Uuid },
    /// One side deleted the page, the other edited it; the page was kept.
    EditedVsDeleted,
    /// Both sides changed a notebook setting; ours was kept.
    Setting(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub page_id: Option<Uuid>,
    pub kind: ConflictKind,
}

pub struct Merged {
    pub notebook: Notebook,
    pub assets: NotebookAssets,
    pub conflicts: Vec<Conflict>,
}

fn page_hash(p: &Page) -> [u8; 32] {
    Sha256::digest(serde_json::to_vec(p).unwrap_or_default()).into()
}

/// Everything but the pages and bookkeeping, as JSON, for field-wise comparison.
fn settings_of(nb: &Notebook) -> serde_json::Map<String, Value> {
    match serde_json::to_value(nb) {
        Ok(Value::Object(mut m)) => {
            for k in ["pages", "deleted_pages", "modified_at", "revision"] {
                m.remove(k);
            }
            m
        }
        _ => Default::default(),
    }
}

fn restricted(order: &[Uuid], keep: &HashSet<Uuid>) -> Vec<Uuid> {
    order.iter().copied().filter(|i| keep.contains(i)).collect()
}

pub fn merge3(base: Option<&Notebook>, local: &Notebook, remote: &Notebook, local_assets: &NotebookAssets, remote_assets: &NotebookAssets) -> Merged {
    let mut conflicts = Vec::new();

    // ---- settings
    let (sl, sr) = (settings_of(local), settings_of(remote));
    let sb = base.map(settings_of);
    let mut merged_settings = sl.clone();
    for (k, rv) in &sr {
        let lv = sl.get(k);
        if lv == Some(rv) {
            continue;
        }
        let bv = sb.as_ref().and_then(|b| b.get(k));
        let local_unchanged = base.is_some() && lv == bv;
        let remote_unchanged = base.is_some() && Some(rv) == bv;
        if local_unchanged {
            merged_settings.insert(k.clone(), rv.clone());
        } else if !remote_unchanged {
            conflicts.push(Conflict { page_id: None, kind: ConflictKind::Setting(k.clone()) });
        }
    }
    let mut notebook = serde_json::from_value::<Notebook>({
        let mut full = serde_json::to_value(local).unwrap_or(Value::Null);
        if let Value::Object(m) = &mut full {
            for (k, v) in &merged_settings {
                m.insert(k.clone(), v.clone());
            }
        }
        full
    })
    .unwrap_or_else(|_| local.clone());

    // ---- pages
    fn by_id(nb: &Notebook) -> HashMap<Uuid, &Page> {
        nb.pages.iter().map(|p| (p.id, p)).collect()
    }
    let (lp, rp) = (by_id(local), by_id(remote));
    let bp: HashMap<Uuid, &Page> = base.map(by_id).unwrap_or_default();
    let all: Vec<Uuid> = {
        let mut seen = HashSet::new();
        local.pages.iter().chain(remote.pages.iter()).map(|p| p.id).filter(|i| seen.insert(*i)).collect()
    };
    let mut kept: HashMap<Uuid, Page> = HashMap::new();
    let mut copies: HashMap<Uuid, Page> = HashMap::new();
    for id in all {
        let (l, r, b) = (lp.get(&id).copied(), rp.get(&id).copied(), bp.get(&id).copied());
        match (l, r) {
            (Some(l), Some(r)) => {
                let (hl, hr) = (page_hash(l), page_hash(r));
                if hl == hr {
                    kept.insert(id, l.clone());
                } else if let Some(b) = b {
                    let hb = page_hash(b);
                    if hl == hb {
                        kept.insert(id, r.clone());
                    } else if hr == hb {
                        kept.insert(id, l.clone());
                    } else {
                        let mut copy = r.clone();
                        copy.id = Uuid::new_v4();
                        conflicts.push(Conflict { page_id: Some(id), kind: ConflictKind::BothEdited { copy_id: copy.id } });
                        kept.insert(id, l.clone());
                        copies.insert(id, copy);
                    }
                } else {
                    let mut copy = r.clone();
                    copy.id = Uuid::new_v4();
                    conflicts.push(Conflict { page_id: Some(id), kind: ConflictKind::BothEdited { copy_id: copy.id } });
                    kept.insert(id, l.clone());
                    copies.insert(id, copy);
                }
            }
            (Some(p), None) | (None, Some(p)) => {
                // Present on one side only: new there, or deleted on the other.
                match b {
                    Some(b) if page_hash(b) == page_hash(p) => {} // deleted by the other side, untouched here
                    Some(_) => {
                        conflicts.push(Conflict { page_id: Some(id), kind: ConflictKind::EditedVsDeleted });
                        kept.insert(id, p.clone());
                    }
                    None => {
                        kept.insert(id, p.clone());
                    }
                }
            }
            (None, None) => {}
        }
    }

    // ---- order: whichever side reordered wins; the other side's new pages slot in by neighbour
    let base_ids: Vec<Uuid> = base.map(|b| b.pages.iter().map(|p| p.id).collect()).unwrap_or_default();
    let reordered = |nb: &Notebook| -> bool {
        let ids: Vec<Uuid> = nb.pages.iter().map(|p| p.id).collect();
        let in_base: HashSet<Uuid> = base_ids.iter().copied().collect();
        let in_nb: HashSet<Uuid> = ids.iter().copied().collect();
        restricted(&ids, &in_base) != restricted(&base_ids, &in_nb)
    };
    let (primary, secondary) = if base.is_some() && !reordered(local) && reordered(remote) { (remote, local) } else { (local, remote) };
    let mut order: Vec<Uuid> = primary.pages.iter().map(|p| p.id).filter(|i| kept.contains_key(i)).collect();
    let mut prev: Option<Uuid> = None;
    for p in &secondary.pages {
        if !kept.contains_key(&p.id) {
            continue;
        }
        if order.contains(&p.id) {
            prev = Some(p.id);
            continue;
        }
        let at = prev.and_then(|pv| order.iter().position(|x| *x == pv)).map(|i| i + 1).unwrap_or(0);
        order.insert(at, p.id);
        prev = Some(p.id);
    }
    let mut pages = Vec::new();
    for id in order {
        if let Some(p) = kept.remove(&id) {
            pages.push(p);
        }
        if let Some(c) = copies.remove(&id) {
            pages.push(c);
        }
    }
    if pages.is_empty() {
        pages = local.pages.clone();
    }
    notebook.pages = pages;

    // ---- the rest
    let mut seen: HashSet<Uuid> = notebook.deleted_pages.iter().map(|d| d.page.id).collect();
    for d in &remote.deleted_pages {
        if seen.insert(d.page.id) && !notebook.pages.iter().any(|p| p.id == d.page.id) {
            notebook.deleted_pages.push(d.clone());
        }
    }
    notebook.modified_at = local.modified_at.max(remote.modified_at);
    notebook.revision = local.revision.max(remote.revision) + 1;

    let mut assets = local_assets.clone();
    for (name, bytes) in remote_assets.files.iter() {
        if !assets.files.contains_key(name) {
            assets.files.insert(name.clone(), bytes.clone());
        }
    }
    Merged { notebook, assets, conflicts }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, PaperSize, PaperTemplate, PaperTheme};

    fn nb(pages: usize) -> Notebook {
        let mut n = Notebook::new("Maths", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        while n.pages.len() < pages {
            n.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
        }
        n
    }

    /// "Edit" a page: any visible change to its content.
    fn edit(n: &mut Notebook, i: usize, w: f32) {
        n.pages[i].width_mm = w;
    }

    fn ids(n: &Notebook) -> Vec<Uuid> {
        n.pages.iter().map(|p| p.id).collect()
    }

    fn run(base: &Notebook, local: &Notebook, remote: &Notebook) -> Merged {
        merge3(Some(base), local, remote, &NotebookAssets::default(), &NotebookAssets::default())
    }

    #[test]
    fn edits_on_different_pages_both_survive() {
        let base = nb(3);
        let (mut local, mut remote) = (base.clone(), base.clone());
        edit(&mut local, 0, 111.0);
        edit(&mut remote, 2, 222.0);
        let m = run(&base, &local, &remote);
        assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
        assert_eq!(m.notebook.pages.len(), 3);
        assert_eq!(m.notebook.pages[0].width_mm, 111.0);
        assert_eq!(m.notebook.pages[2].width_mm, 222.0);
    }

    #[test]
    fn the_same_page_edited_on_both_sides_keeps_both_versions() {
        let base = nb(2);
        let (mut local, mut remote) = (base.clone(), base.clone());
        edit(&mut local, 1, 100.0);
        edit(&mut remote, 1, 200.0);
        let m = run(&base, &local, &remote);
        assert_eq!(m.notebook.pages.len(), 3, "our page plus the cloud's copy");
        assert_eq!(m.notebook.pages[1].width_mm, 100.0);
        assert_eq!(m.notebook.pages[2].width_mm, 200.0);
        let Some(Conflict { kind: ConflictKind::BothEdited { copy_id }, page_id: Some(pid) }) = m.conflicts.first().cloned() else { panic!("{:?}", m.conflicts) };
        assert_eq!(pid, base.pages[1].id);
        assert_eq!(m.notebook.pages[2].id, copy_id);
        assert_ne!(copy_id, pid);
    }

    #[test]
    fn deletions_apply_unless_the_other_side_edited_the_page() {
        let base = nb(3);
        // remote deletes page 0 untouched here; local deletes page 2 which remote edited
        let mut local = base.clone();
        let mut remote = base.clone();
        remote.pages.remove(0);
        local.pages.remove(2);
        edit(&mut remote, 1, 333.0); // remote's page index 1 is the base's page 2
        let m = run(&base, &local, &remote);
        assert_eq!(ids(&m.notebook), vec![base.pages[1].id, base.pages[2].id], "page 0 gone, edited page 2 kept");
        assert_eq!(m.notebook.pages[1].width_mm, 333.0);
        assert!(m.conflicts.iter().any(|c| c.kind == ConflictKind::EditedVsDeleted && c.page_id == Some(base.pages[2].id)));
    }

    #[test]
    fn pages_added_on_both_sides_are_kept_in_place() {
        let base = nb(2);
        let (mut local, mut remote) = (base.clone(), base.clone());
        let l_new = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let r_new = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        local.pages.insert(1, l_new.clone()); // after page 0
        remote.pages.push(r_new.clone()); // at the end
        let m = run(&base, &local, &remote);
        assert_eq!(ids(&m.notebook), vec![base.pages[0].id, l_new.id, base.pages[1].id, r_new.id]);
        assert!(m.conflicts.is_empty());
    }

    #[test]
    fn a_reorder_on_one_side_wins_over_an_untouched_order() {
        let base = nb(3);
        let local = base.clone();
        let mut remote = base.clone();
        remote.pages.reverse();
        let m = run(&base, &local, &remote);
        assert_eq!(ids(&m.notebook), vec![base.pages[2].id, base.pages[1].id, base.pages[0].id]);
        // And the other way round.
        let m2 = run(&base, &remote, &local);
        assert_eq!(ids(&m2.notebook), vec![base.pages[2].id, base.pages[1].id, base.pages[0].id]);
    }

    #[test]
    fn settings_merge_field_by_field() {
        let base = nb(1);
        let (mut local, mut remote) = (base.clone(), base.clone());
        local.title = "Renamed here".into();
        remote.favorite = true;
        let m = run(&base, &local, &remote);
        assert_eq!(m.notebook.title, "Renamed here");
        assert!(m.notebook.favorite, "the cloud's change to a different field is taken");
        assert!(m.conflicts.is_empty());
        // Both renamed it: ours wins and it is reported.
        let mut remote2 = base.clone();
        remote2.title = "Renamed there".into();
        let m2 = run(&base, &local, &remote2);
        assert_eq!(m2.notebook.title, "Renamed here");
        assert!(m2.conflicts.iter().any(|c| matches!(&c.kind, ConflictKind::Setting(k) if k == "title")));
    }

    #[test]
    fn without_a_base_both_sides_are_kept() {
        let (a, mut b) = (nb(2), nb(2));
        b.pages = a.pages.clone();
        edit(&mut b, 0, 77.0);
        let m = merge3(None, &a, &b, &NotebookAssets::default(), &NotebookAssets::default());
        assert_eq!(m.notebook.pages.len(), 3, "an unknown common ancestor must not drop the cloud's edit");
    }

    #[test]
    fn assets_from_both_sides_are_combined() {
        let base = nb(1);
        let (mut la, mut ra) = (NotebookAssets::default(), NotebookAssets::default());
        la.files.insert("img_a.png".into(), vec![1]);
        ra.files.insert("img_b.png".into(), vec![2]);
        ra.files.insert("img_a.png".into(), vec![9]);
        let m = merge3(Some(&base), &base, &base, &la, &ra);
        assert_eq!(m.assets.files.len(), 2);
        assert_eq!(m.assets.files.get("img_a.png"), Some(&vec![1]), "ours wins a name clash");
    }

    #[test]
    fn merging_identical_copies_changes_nothing() {
        let base = nb(3);
        let m = run(&base, &base, &base);
        assert_eq!(ids(&m.notebook), ids(&base));
        assert!(m.conflicts.is_empty());
        assert_eq!(m.notebook.revision, base.revision + 1);
    }
}
