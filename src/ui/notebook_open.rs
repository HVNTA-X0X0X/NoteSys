//! Responsive, cancellable, editable-first notebook opener with:
//! - Persistent remembered last-viewed page across restarts (`Prefs::last_viewed_pages`)
//! - Editable-first opening for large archives (decodes manifest + target page + target assets first,
//!   then hydrates remaining pages & assets in the background with cooperative cancellation)
//! - Queued multi-notebook batch opens for Subject Workspace restore (never cancels earlier tabs)
//! - Pending split-view restoration and queued Quick Capture Inbox appends (zero lost entries)
//! - Thumbnail preview + Cancel HUD while a large notebook opens.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use egui::{Align2, Color32, Context, CornerRadius, Id, Margin, Order, Pos2, Rect, RichText, Stroke, TextureHandle, Vec2};
use rustc_hash::FxHashMap;
use uuid::Uuid;

use crate::model::archive::{
    NotebookAssets, load_notebook_first_page_cancellable, load_notes_archive,
    load_notes_archive_cancellable, notebook_archive_path,
};
use crate::model::document::Notebook;

use super::icons::IconKind;
use super::nsm::{ButtonVariant, button};
use super::surfaces::{Elevation, frame};
use super::theme::{
    accent_color, border_subtle, design_palette, mono_family, semibold_family, text_muted,
    text_primary, token_color,
};

const ASYNC_OPEN_MIN_BYTES: u64 = 256 * 1024;

#[derive(Clone)]
pub struct PendingInboxCapture {
    pub notebook_id: Uuid,
    pub text: String,
    pub hh_mm: String,
}

pub enum OpenOutcome {
    FirstPageReady {
        generation: u64,
        expected_id: Uuid,
        target_page: Option<usize>,
        notebook: Box<Notebook>,
        assets: NotebookAssets,
        unhydrated_pages: Vec<Uuid>,
        activate_tab: bool,
    },
    Hydrated {
        generation: u64,
        expected_id: Uuid,
        notebook: Box<Notebook>,
        assets: NotebookAssets,
    },
    Locked {
        generation: u64,
        id: Uuid,
        target_page: Option<usize>,
    },
    Failed {
        generation: u64,
        id: Uuid,
        title: String,
        error: String,
    },
}

struct OpenRequest {
    id: Uuid,
    title: String,
    requested_page: Option<usize>,
    path: PathBuf,
    activate_tab: bool,
}

struct PendingOpen {
    generation: u64,
    id: Uuid,
    title: String,
    target_page: Option<usize>,
    started: Instant,
    cancel: Arc<AtomicBool>,
    rx: Receiver<OpenOutcome>,
    hydrating_only: bool,
}

#[derive(Default)]
pub struct NotebookOpener {
    next_gen: u64,
    pending: Option<PendingOpen>,
    queue: VecDeque<OpenRequest>,
    hydrations: FxHashMap<Uuid, (u64, Arc<AtomicBool>, Receiver<OpenOutcome>)>,
    last_pages: FxHashMap<Uuid, usize>,
    pending_inbox_captures: Vec<PendingInboxCapture>,
    pending_split_id: Option<Uuid>,
    last_error: Option<(String, String)>,
}

impl NotebookOpener {
    pub fn load_persisted_pages(&mut self, map: &BTreeMap<String, usize>) {
        for (k, &page) in map {
            if let Ok(id) = Uuid::parse_str(k) {
                self.last_pages.insert(id, page);
            }
        }
    }

    pub fn export_persisted_pages(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for (&id, &page) in &self.last_pages {
            out.insert(id.to_string(), page);
            if out.len() >= 256 {
                break;
            }
        }
        out
    }

    #[inline]
    pub fn resolve_target_page(&self, id: Uuid, requested: Option<usize>, page_count: usize) -> usize {
        let raw = requested
            .or_else(|| self.last_pages.get(&id).copied())
            .unwrap_or(0);
        raw.min(page_count.saturating_sub(1))
    }

    #[inline]
    pub fn remember_page(&mut self, id: Uuid, page: usize) {
        self.last_pages.insert(id, page);
    }

    #[inline]
    pub fn remembered_page(&self, id: Uuid) -> Option<usize> {
        self.last_pages.get(&id).copied()
    }

    #[inline]
    pub fn is_busy(&self) -> bool {
        self.pending.is_some() || !self.queue.is_empty()
    }

    #[allow(dead_code)]
    #[inline]
    pub fn is_hydrating(&self, id: Uuid) -> bool {
        self.hydrations.contains_key(&id)
    }

    pub fn enqueue_inbox_capture(&mut self, notebook_id: Uuid, text: String, hh_mm: String) {
        self.pending_inbox_captures.push(PendingInboxCapture {
            notebook_id,
            text,
            hh_mm,
        });
    }

    pub fn take_inbox_captures(&mut self, notebook_id: Uuid) -> Vec<PendingInboxCapture> {
        let mut matched = Vec::new();
        let mut kept = Vec::with_capacity(self.pending_inbox_captures.len());
        for item in self.pending_inbox_captures.drain(..) {
            if item.notebook_id == notebook_id {
                matched.push(item);
            } else {
                kept.push(item);
            }
        }
        self.pending_inbox_captures = kept;
        matched
    }

    pub fn set_pending_split(&mut self, split_id: Option<Uuid>) {
        self.pending_split_id = split_id;
    }

    #[inline]
    pub fn pending_split(&self) -> Option<Uuid> {
        self.pending_split_id
    }

    pub fn clear_pending_split(&mut self) {
        self.pending_split_id = None;
    }

    pub fn cancel(&mut self) {
        if let Some(p) = self.pending.take() {
            p.cancel.store(true, Ordering::Relaxed);
        }
        self.queue.clear();
    }

    pub fn cancel_hydration(&mut self, id: Uuid) {
        if let Some((_, cancel, _)) = self.hydrations.remove(&id) {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn should_load_async(path: &std::path::Path) -> bool {
        if cfg!(test) {
            return false;
        }
        std::fs::metadata(path)
            .map(|m| m.len() >= ASYNC_OPEN_MIN_BYTES)
            .unwrap_or(false)
    }

    pub fn start_async(
        &mut self,
        id: Uuid,
        title: String,
        requested_page: Option<usize>,
        path: PathBuf,
    ) {
        self.cancel();
        self.last_error = None;
        self.spawn_open(OpenRequest {
            id,
            title,
            requested_page,
            path,
            activate_tab: true,
        });
    }

    pub fn enqueue_batch(
        &mut self,
        id: Uuid,
        title: String,
        requested_page: Option<usize>,
        path: PathBuf,
        activate_tab: bool,
    ) {
        if self.pending.as_ref().is_some_and(|p| p.id == id)
            || self.queue.iter().any(|q| q.id == id)
        {
            return;
        }
        let req = OpenRequest {
            id,
            title,
            requested_page,
            path,
            activate_tab,
        };
        if self.pending.is_none() {
            self.spawn_open(req);
        } else {
            self.queue.push_back(req);
        }
    }

    fn spawn_open(&mut self, req: OpenRequest) {
        self.next_gen = self.next_gen.wrapping_add(1).max(1);
        let generation = self.next_gen;
        let id = req.id;
        let title = req.title;
        let target_page = req.requested_page.or_else(|| self.last_pages.get(&id).copied());
        let activate_tab = req.activate_tab;
        let path = req.path;

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let title_worker = title.clone();
        let (tx, rx) = mpsc::channel();

        let _ = std::thread::Builder::new()
            .name("notesys-open".into())
            .spawn(move || {
                if cancel_worker.load(Ordering::Relaxed) {
                    return;
                }
                match load_notebook_first_page_cancellable(&path, target_page, &cancel_worker) {
                    Ok((nb, assets, unhydrated_pages)) => {
                        if cancel_worker.load(Ordering::Relaxed) {
                            return;
                        }
                        if nb.id != id {
                            let _ = tx.send(OpenOutcome::Failed {
                                generation,
                                id,
                                title: title_worker,
                                error: format!("Archive ID mismatch (expected {id}, found {}).", nb.id),
                            });
                            return;
                        }
                        let has_more = !unhydrated_pages.is_empty();
                        if tx
                            .send(OpenOutcome::FirstPageReady {
                                generation,
                                expected_id: id,
                                target_page,
                                notebook: Box::new(nb),
                                assets,
                                unhydrated_pages,
                                activate_tab,
                            })
                            .is_err()
                        {
                            return;
                        }
                        if has_more && !cancel_worker.load(Ordering::Relaxed) {
                            if let Ok((full_nb, full_assets)) =
                                load_notes_archive_cancellable(&path, &cancel_worker)
                            {
                                if !cancel_worker.load(Ordering::Relaxed) && full_nb.id == id {
                                    let _ = tx.send(OpenOutcome::Hydrated {
                                        generation,
                                        expected_id: id,
                                        notebook: Box::new(full_nb),
                                        assets: full_assets,
                                    });
                                }
                            }
                        }
                    }
                    Err(e) if e == crate::model::nsn::ERR_CANCELLED => {}
                    Err(e) if e == crate::model::lock::ERR_LOCKED => {
                        let _ = tx.send(OpenOutcome::Locked {
                            generation,
                            id,
                            target_page,
                        });
                    }
                    Err(error) => {
                        let _ = tx.send(OpenOutcome::Failed {
                            generation,
                            id,
                            title: title_worker,
                            error,
                        });
                    }
                }
            });

        self.pending = Some(PendingOpen {
            generation,
            id,
            title,
            target_page,
            started: Instant::now(),
            cancel,
            rx,
            hydrating_only: false,
        });
    }

    pub fn poll(&mut self) -> Vec<OpenOutcome> {
        let mut outcomes = Vec::new();
        if let Some(pending) = self.pending.take() {
            let mut keep_pending = Some(pending);
            if let Some(ref p) = keep_pending {
                match p.rx.try_recv() {
                    Ok(outcome) => match &outcome {
                        OpenOutcome::FirstPageReady {
                            generation,
                            expected_id,
                            unhydrated_pages,
                            ..
                        } => {
                            let p_owned = keep_pending.take();
                            if !unhydrated_pages.is_empty()
                                && let Some(mut po) = p_owned
                            {
                                po.hydrating_only = true;
                                self.hydrations.insert(*expected_id, (*generation, po.cancel, po.rx));
                            }
                            outcomes.push(outcome);
                        }
                        OpenOutcome::Failed { title, error, .. } => {
                            self.last_error = Some((title.clone(), error.clone()));
                            keep_pending = None;
                            outcomes.push(outcome);
                        }
                        _ => {
                            keep_pending = None;
                            outcomes.push(outcome);
                        }
                    },
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if let Some(p_owned) = keep_pending.take() {
                            if !p_owned.hydrating_only {
                                let err = "Notebook loader stopped unexpectedly.".to_owned();
                                self.last_error = Some((p_owned.title.clone(), err.clone()));
                                outcomes.push(OpenOutcome::Failed {
                                    generation: p_owned.generation,
                                    id: p_owned.id,
                                    title: p_owned.title,
                                    error: err,
                                });
                            }
                        }
                    }
                }
            }
            self.pending = keep_pending;
        }

        if self.pending.is_none()
            && let Some(next_req) = self.queue.pop_front()
        {
            self.spawn_open(next_req);
        }

        let mut finished_ids = Vec::new();
        for (&id, (_, _, rx)) in &self.hydrations {
            match rx.try_recv() {
                Ok(outcome) => {
                    outcomes.push(outcome);
                    finished_ids.push(id);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    finished_ids.push(id);
                }
            }
        }
        for id in finished_ids {
            self.hydrations.remove(&id);
        }
        outcomes
    }

    pub fn show_hud(&mut self, ctx: &Context, thumb: Option<&TextureHandle>) {
        if let Some(pending) = self.pending.as_ref() {
            let elapsed_ms = pending.started.elapsed().as_millis();
            let title = pending.title.clone();
            let page_hint = pending.target_page.map(|p| format!("Page {}", p + 1));
            let queued_more = self.queue.len();
            let mut cancel_now = false;
            if elapsed_ms >= 60 {
                egui::Area::new(Id::new("notesys_open_progress_hud"))
                    .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -24.0))
                    .order(Order::Foreground)
                    .show(ctx, |ui| {
                        frame(ui, 16, Elevation::Popover, Margin::symmetric(16, 12), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                if let Some(tex) = thumb {
                                    let (tr, _) = ui.allocate_exact_size(Vec2::new(32.0, 44.0), egui::Sense::hover());
                                    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                                    ui.painter().image(tex.id(), tr, uv, Color32::WHITE);
                                    ui.painter().rect_stroke(
                                        tr,
                                        CornerRadius::same(4),
                                        Stroke::new(1.0_f32, border_subtle()),
                                        egui::StrokeKind::Inside,
                                    );
                                } else {
                                    let (orb_r, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                                    super::orb::paint_thinking(
                                        ui.painter(),
                                        orb_r,
                                        ui.ctx().input(|i| i.time) as f32,
                                        accent_color(),
                                    );
                                }
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!("Opening {title}…"))
                                            .size(13.0)
                                            .family(semibold_family())
                                            .color(text_primary()),
                                    );
                                    let sub = match (page_hint.as_deref(), queued_more) {
                                        (Some(h), 0) => format!("Opening directly to {h}"),
                                        (Some(h), n) => format!("{h} · +{n} more queued"),
                                        (None, 0) => "Preparing editable page".to_owned(),
                                        (None, n) => format!("+{n} more queued"),
                                    };
                                    ui.label(
                                        RichText::new(sub)
                                            .size(11.5)
                                            .family(mono_family())
                                            .color(text_muted()),
                                    );
                                });
                                if button(
                                    ui,
                                    "cancel_nb_open",
                                    Some(IconKind::Close),
                                    "Cancel",
                                    ButtonVariant::Secondary,
                                    28.0,
                                )
                                .clicked()
                                {
                                    cancel_now = true;
                                }
                            });
                        });
                    });
            }
            if cancel_now || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.cancel();
            } else {
                crate::perf::request_repaint_tier(crate::perf::RepaintTier::ClockOrSpinner);
            }
            return;
        }

        if !self.hydrations.is_empty() {
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::ClockOrSpinner);
        }

        if let Some((title, err)) = self.last_error.clone() {
            let mut dismiss = false;
            egui::Area::new(Id::new("notesys_open_error_hud"))
                .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -24.0))
                .order(Order::Foreground)
                .show(ctx, |ui| {
                    frame(ui, 16, Elevation::Popover, Margin::symmetric(16, 12), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("Could not open {title}"))
                                        .size(13.0)
                                        .family(semibold_family())
                                        .color(token_color(design_palette().danger)),
                                );
                                ui.label(RichText::new(&err).size(11.5).color(text_muted()));
                            });
                            if button(
                                ui,
                                "dismiss_nb_err",
                                None,
                                "Dismiss",
                                ButtonVariant::Ghost,
                                28.0,
                            )
                            .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
                });
            if dismiss {
                self.last_error = None;
            }
        }
    }

    #[inline]
    pub fn pending_notebook_id(&self) -> Option<Uuid> {
        self.pending.as_ref().map(|p| p.id)
    }

    pub fn load_verified_sync(&mut self, id: Uuid, title: &str) -> Result<(Notebook, NotebookAssets), String> {
        let path = notebook_archive_path(id);
        let (nb, assets) = load_notes_archive(&path)?;
        if nb.id != id {
            let err = format!("Archive ID mismatch (expected {id}, found {}).", nb.id);
            self.last_error = Some((title.to_owned(), err.clone()));
            return Err(err);
        }
        Ok((nb, assets))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_page_prefers_explicit_request_and_persists_across_restart() {
        let mut opener = NotebookOpener::default();
        let id = Uuid::new_v4();
        assert_eq!(opener.resolve_target_page(id, None, 10), 0);
        opener.remember_page(id, 6);
        assert_eq!(opener.resolve_target_page(id, None, 10), 6);
        assert_eq!(opener.resolve_target_page(id, Some(2), 10), 2);
        assert_eq!(opener.resolve_target_page(id, Some(99), 10), 9);

        let exported = opener.export_persisted_pages();
        let mut restarted = NotebookOpener::default();
        restarted.load_persisted_pages(&exported);
        assert_eq!(restarted.resolve_target_page(id, None, 10), 6);
    }

    #[test]
    fn batch_queue_preserves_workspace_opens_and_inbox_captures() {
        let mut opener = NotebookOpener::default();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        opener.enqueue_batch(a, "Chem".into(), None, PathBuf::from("nonexistent_a.notes"), false);
        opener.enqueue_batch(b, "Math".into(), None, PathBuf::from("nonexistent_b.notes"), true);
        opener.set_pending_split(Some(b));
        assert!(opener.is_busy());
        assert_eq!(opener.pending_split(), Some(b));

        opener.enqueue_inbox_capture(a, "Review thermodynamics".into(), "14:30".into());
        assert_eq!(opener.take_inbox_captures(b).len(), 0);
        let caps = opener.take_inbox_captures(a);
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].text, "Review thermodynamics");

        opener.cancel();
        assert!(!opener.is_busy());
    }
}
