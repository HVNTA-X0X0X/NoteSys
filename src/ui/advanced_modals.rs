//! Zero-idle-RAM floating sheets for P0–P4 NoteSys v3.8.6 capabilities:
//! * C004: Keybinding Remapper & Accessibility Shortcuts
//! * C005: Page Reformat (A4 ↔ A5 / Letter) with Live Overflow Preview
//! * C012: Interactive Image Occlusion Mask Editor & Manual Rubric Exam Builder
//! * C013: Multi-Document Collapse-to-Compare Reading Workspace
//! * C019: Sanitized Offline Web Clipper (with SHA-256 deduplication)
//! * C020: Live LAN Peer-to-Peer CRDT Collaboration Room

use std::sync::atomic::{AtomicU8, Ordering};
use egui::{Align2, Color32, CornerRadius, FontId, Frame, Key, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use super::state::NoteSysApp;
use super::theme::*;

/// 0 = Closed, 1 = Keybindings, 2 = PageReformat, 3 = OcclusionAndRubric, 4 = PdfCompare, 5 = WebClipper, 6 = LanCollab
static ACTIVE_SHEET: AtomicU8 = AtomicU8::new(0);

pub fn open_keybindings() { ACTIVE_SHEET.store(1, Ordering::Relaxed); }
pub fn open_page_reformat() { ACTIVE_SHEET.store(2, Ordering::Relaxed); }
pub fn open_occlusion_rubric() { ACTIVE_SHEET.store(3, Ordering::Relaxed); }
pub fn open_pdf_compare() { ACTIVE_SHEET.store(4, Ordering::Relaxed); }
pub fn open_web_clipper() { ACTIVE_SHEET.store(5, Ordering::Relaxed); }
pub fn open_lan_collab() { ACTIVE_SHEET.store(6, Ordering::Relaxed); }

pub fn show(ctx: &egui::Context, app: &mut NoteSysApp) {
    let mode = ACTIVE_SHEET.load(Ordering::Relaxed);
    if mode == 0 {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        ACTIVE_SHEET.store(0, Ordering::Relaxed);
        return;
    }

    let mut close = false;
    egui::Area::new(egui::Id::new("notesys_v386_advanced_sheet"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(bg_popover())
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .shadow(egui::Shadow {
                    offset: [0, 14],
                    blur: 36,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(640.0);
                    match mode {
                        1 => show_keybindings(ui, app, &mut close),
                        2 => show_page_reformat(ui, app, &mut close),
                        3 => show_occlusion_and_rubric(ui, app, &mut close),
                        4 => show_multi_doc_compare(ui, app, &mut close),
                        5 => show_web_clipper(ui, app, &mut close),
                        6 => show_lan_collab(ui, app, &mut close),
                        _ => close = true,
                    }
                });
        });

    if close {
        ACTIVE_SHEET.store(0, Ordering::Relaxed);
    }
}

fn header_bar(ui: &mut egui::Ui, title: &str, close: &mut bool) {
    ui.horizontal(|ui| {
        ui.strong(RichText::new(title).size(15.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("×").clicked() {
                *close = true;
            }
        });
    });
    ui.separator();
    ui.add_space(4.0);
}

fn show_keybindings(ui: &mut egui::Ui, app: &mut NoteSysApp, close: &mut bool) {
    use crate::model::keybindings::{KeyAction, KeybindingMap};
    header_bar(ui, "Keyboard Shortcuts & Remapper (C004)", close);
    let id = egui::Id::new("notesys_keybindings_state");
    let mut km = ui.data(|d| d.get_temp::<KeybindingMap>(id)).unwrap_or_else(KeybindingMap::load_default_file);

    let conflicts = km.conflicts();
    if !conflicts.is_empty() {
        for (a, b, combo) in &conflicts {
            ui.colored_label(ACCENT_DANGER, format!("Conflict on {combo}: {} vs {}", a.label(), b.label()));
        }
        ui.add_space(4.0);
    }
    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
        for &act in KeyAction::ALL {
            if let Some(combo) = km.bindings.get_mut(&act) {
                ui.horizontal(|ui| {
                    ui.label(act.label());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(egui::TextEdit::singleline(&mut combo.key).desired_width(42.0));
                        ui.checkbox(&mut combo.alt, "Alt");
                        ui.checkbox(&mut combo.shift, "Shift");
                        ui.checkbox(&mut combo.ctrl, "Ctrl");
                    });
                });
            }
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("Save Keybindings").clicked() {
            match km.save_default_file() {
                Ok(()) => app.notify("Saved custom keyboard shortcuts"),
                Err(e) => app.notify(format!("Save failed: {e}")),
            }
        }
        if ui.button("Reset Defaults").clicked() {
            km = KeybindingMap::default();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, km));
}

fn show_page_reformat(ui: &mut egui::Ui, app: &mut NoteSysApp, close: &mut bool) {
    use crate::model::pageops::{PageReformatPolicy, apply_page_reformat, preview_page_reformat};
    header_bar(ui, "Page Reformat & Overflow Preview (C005 / G015)", close);
    let size_id = egui::Id::new("reformat_target_size");
    let pol_id = egui::Id::new("reformat_policy");
    let mut target: (f32, f32) = ui.data(|d| d.get_temp(size_id)).unwrap_or((148.0, 210.0)); // A5 default
    let mut pol: u8 = ui.data(|d| d.get_temp(pol_id)).unwrap_or(1);

    ui.horizontal_wrapped(|ui| {
        ui.label("Target size:");
        if ui.selectable_label((target.0 - 148.0).abs() < 1.0, "A5 (148×210 mm)").clicked() { target = (148.0, 210.0); }
        if ui.selectable_label((target.0 - 210.0).abs() < 1.0, "A4 (210×297 mm)").clicked() { target = (210.0, 297.0); }
        if ui.selectable_label((target.0 - 215.9).abs() < 1.0, "US Letter (216×279 mm)").clicked() { target = (215.9, 279.4); }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Policy:");
        if ui.selectable_label(pol == 0, "Preserve Coordinates").clicked() { pol = 0; }
        if ui.selectable_label(pol == 1, "Scale to Fit").clicked() { pol = 1; }
        if ui.selectable_label(pol == 2, "Reflow Handwriting").clicked() { pol = 2; }
    });
    ui.add_space(6.0);

    if let Some(doc) = app.active_doc()
        && let Some(pg) = doc.notebook.pages.get(doc.active_page)
    {
        let prev = preview_page_reformat(pg, target.0, target.1);
        ui.label(format!(
            "Current: {:.0}×{:.0} mm → Target: {:.0}×{:.0} mm (recommended scale {:.0}%)",
            prev.old_size_mm.0,
            prev.old_size_mm.1,
            prev.new_size_mm.0,
            prev.new_size_mm.1,
            prev.recommended_scale * 100.0
        ));
        if prev.total_overflow() > 0 {
            ui.colored_label(
                ACCENT_DANGER,
                format!(
                    "Overflow warning if unscaled: {} strokes, {} boxes, {} images, {} shapes extend past new bounds.",
                    prev.overflowing_strokes, prev.overflowing_boxes, prev.overflowing_images, prev.overflowing_shapes
                ),
            );
        } else {
            super::widgets::status_pill(ui, "Zero overflow detected", status_success_text());
        }
        ui.add_space(8.0);
        if ui.button("Apply Reformat to Active Page").clicked()
            && let Some(doc_mut) = app.active_doc_mut()
            && doc_mut.active_page < doc_mut.notebook.pages.len()
        {
            let p = doc_mut.active_page;
            doc_mut.push_undo_snapshot(p);
            let policy = match pol {
                0 => PageReformatPolicy::PreserveCoords,
                2 => PageReformatPolicy::ReflowInk,
                _ => PageReformatPolicy::ScaleToFit,
            };
            apply_page_reformat(&mut doc_mut.notebook.pages[p], target.0, target.1, policy);
            doc_mut.invalidate_quadtree(p);
            doc_mut.notebook.touch();
            doc_mut.dirty = true;
            app.notify("Reformatted page (undoable via Ctrl+Z)");
            *close = true;
        }
    } else {
        ui.weak("Open a notebook page to preview reformatting.");
    }
    ui.data_mut(|d| {
        d.insert_temp(size_id, target);
        d.insert_temp(pol_id, pol);
    });
}

#[derive(Clone, Default)]
struct OcclusionRubricState {
    tab: u8,
    masks: Vec<[f32; 4]>,
    drag_start: Option<Pos2>,
    rubric_topic: String,
    rubric_q: String,
    rubric_steps: String,
    rubric_points: u8,
}

fn show_occlusion_and_rubric(ui: &mut egui::Ui, app: &mut NoteSysApp, close: &mut bool) {
    header_bar(ui, "Image Occlusion Editor & Manual Rubric Exam Builder (C012)", close);
    let id = egui::Id::new("notesys_occlusion_rubric_state");
    let mut st = ui.data(|d| d.get_temp::<OcclusionRubricState>(id)).unwrap_or_else(|| OcclusionRubricState {
        rubric_points: 4,
        ..Default::default()
    });
    ui.horizontal(|ui| {
        if super::widgets::tab(ui, "Image Occlusion Masks", st.tab == 0).clicked() { st.tab = 0; }
        if super::widgets::tab(ui, "Manual Rubric Card", st.tab == 1).clicked() { st.tab = 1; }
    });
    ui.add_space(6.0);
    if st.tab == 0 {
        ui.weak("Drag rectangles on the diagram canvas below to author normalized Image Occlusion masks (zero AI).");
        let canvas_size = Vec2::new(580.0, 220.0);
        let (rect, resp) = ui.allocate_exact_size(canvas_size, Sense::drag());
        let p = ui.painter();
        p.rect_filled(rect, 8.0, bg_library_sidebar());
        p.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
        if resp.drag_started() {
            st.drag_start = resp.interact_pointer_pos();
        }
        if let (Some(a), Some(b)) = (st.drag_start, resp.interact_pointer_pos()) {
            let live = Rect::from_two_pos(a, b).intersect(rect);
            p.rect_filled(live, 3.0, accent_color().gamma_multiply(0.35));
            p.rect_stroke(live, 3.0, Stroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
            if resp.drag_stopped() && live.width() > 8.0 && live.height() > 8.0 {
                st.masks.push([
                    (live.left() - rect.left()) / rect.width(),
                    (live.top() - rect.top()) / rect.height(),
                    live.width() / rect.width(),
                    live.height() / rect.height(),
                ]);
                st.drag_start = None;
            }
        }
        for (mi, m) in st.masks.iter().enumerate() {
            let mr = Rect::from_min_size(
                Pos2::new(rect.left() + m[0] * rect.width(), rect.top() + m[1] * rect.height()),
                Vec2::new(m[2] * rect.width(), m[3] * rect.height()),
            );
            p.rect_filled(mr, 3.0, Color32::from_rgb(245, 190, 50).gamma_multiply(0.85));
            p.text(mr.center(), Align2::CENTER_CENTER, format!("#{}", mi + 1), FontId::proportional(12.0), Color32::BLACK);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if !st.masks.is_empty() && ui.button("Clear Masks").clicked() { st.masks.clear(); }
            if !st.masks.is_empty() && ui.button(format!("Save {} Occlusion Mask(s) as Card", st.masks.len())).clicked() {
                if app.library.flashcard_decks.is_empty() {
                    app.library.flashcard_decks.push(crate::model::library::FlashcardDeck::new("Image Occlusion Deck"));
                }
                let mut card = crate::model::library::Flashcard::new(
                    format!("Image Occlusion ({} masked regions)", st.masks.len()),
                    "Reveal each numbered occlusion mask in Study Decks",
                );
                card.occlusion_masks = st
                    .masks
                    .iter()
                    .enumerate()
                    .map(|(i, m)| crate::model::library::OcclusionMask {
                        x: m[0],
                        y: m[1],
                        w: m[2],
                        h: m[3],
                        label: format!("Region {}", i + 1),
                    })
                    .collect();
                app.library.flashcard_decks[0].cards.push(card);
                app.persist_library();
                st.masks.clear();
                app.notify("Saved Image Occlusion card to Study Decks");
            }
        });
    } else {
        ui.horizontal(|ui| {
            ui.label("Topic");
            ui.add(egui::TextEdit::singleline(&mut st.rubric_topic).hint_text("e.g. Organic Chemistry").desired_width(220.0));
            ui.label("Max Points");
            ui.add(egui::DragValue::new(&mut st.rubric_points).range(1..=20));
        });
        ui.label("Exam Question Prompt:");
        ui.add(egui::TextEdit::multiline(&mut st.rubric_q).desired_rows(2).desired_width(f32::INFINITY));
        ui.label("Manual Marking Rubric / Multi-Step Solution (one step per line):");
        ui.add(egui::TextEdit::multiline(&mut st.rubric_steps).desired_rows(4).desired_width(f32::INFINITY));
        ui.add_space(6.0);
        if ui.button("+ Save Rubric Exam Card").clicked() && !st.rubric_q.trim().is_empty() {
            if app.library.flashcard_decks.is_empty() {
                app.library.flashcard_decks.push(crate::model::library::FlashcardDeck::new("Exam Rubric Deck"));
            }
            let title_q = if st.rubric_topic.trim().is_empty() {
                format!("[{} pts] {}", st.rubric_points, st.rubric_q.trim())
            } else {
                format!("[{} · {} pts] {}", st.rubric_topic.trim(), st.rubric_points, st.rubric_q.trim())
            };
            let card = crate::model::library::Flashcard::new(title_q, st.rubric_steps.trim().to_string());
            app.library.flashcard_decks[0].cards.push(card);
            app.persist_library();
            st.rubric_q.clear();
            st.rubric_steps.clear();
            app.notify("Saved manual rubric exam card");
        }
    }
    ui.data_mut(|d| d.insert_temp(id, st));
}

fn show_multi_doc_compare(ui: &mut egui::Ui, app: &mut NoteSysApp, close: &mut bool) {
    header_bar(ui, "Multi-Document Collapse-to-Compare Reading View (C013 / G030)", close);
    let q_id = egui::Id::new("pdf_compare_filter");
    let col_id = egui::Id::new("pdf_compare_collapse");
    let mut filter: String = ui.data(|d| d.get_temp(q_id)).unwrap_or_default();
    let mut collapse_irrelevant: bool = ui.data(|d| d.get_temp(col_id)).unwrap_or(true);

    ui.horizontal(|ui| {
        ui.label("Passage filter:");
        ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Filter passages across open PDFs & notes…").desired_width(260.0));
        ui.checkbox(&mut collapse_irrelevant, "Collapse irrelevant pages");
    });
    ui.add_space(6.0);
    let needle = filter.trim().to_ascii_lowercase();
    let mut jump: Option<(usize, usize)> = None;
    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
        if app.open_docs.is_empty() {
            ui.weak("Open 1 or more PDFs / notebooks to compare distant passages side-by-side.");
        }
        for (ti, doc) in app.open_docs.iter().enumerate() {
            ui.strong(&doc.notebook.title);
            let mut hidden = 0usize;
            for (pi, pg) in doc.notebook.pages.iter().enumerate() {
                let txt = pg.searchable_text();
                let matches = needle.is_empty() || txt.to_ascii_lowercase().contains(&needle);
                if !matches && collapse_irrelevant {
                    hidden += 1;
                    continue;
                }
                if hidden > 0 {
                    ui.weak(format!("   ⋯ {hidden} non-matching page(s) collapsed (view-only, PDF untouched) ⋯"));
                    hidden = 0;
                }
                let snippet: String = txt.chars().take(160).collect();
                ui.horizontal(|ui| {
                    if ui.small_button(format!("p. {}", pi + 1)).clicked() {
                        jump = Some((ti, pi));
                    }
                    ui.label(if snippet.trim().is_empty() { "(ink / diagram page)" } else { snippet.trim() });
                });
            }
            if hidden > 0 {
                ui.weak(format!("   ⋯ {hidden} non-matching page(s) collapsed ⋯"));
            }
            ui.separator();
        }
    });
    if let Some((ti, pi)) = jump {
        app.active_tab = ti;
        if let Some(d) = app.open_docs.get_mut(ti) {
            d.go_to_page(pi);
        }
        app.screen = super::state::AppScreen::Workspace;
        *close = true;
    }
    ui.data_mut(|d| {
        d.insert_temp(q_id, filter);
        d.insert_temp(col_id, collapse_irrelevant);
    });
}

fn show_web_clipper(ui: &mut egui::Ui, app: &mut NoteSysApp, close: &mut bool) {
    header_bar(ui, "Offline Sanitized Web Clipper (C019 / G042)", close);
    let url_id = egui::Id::new("web_clip_url");
    let html_id = egui::Id::new("web_clip_html");
    let mut url: String = ui.data(|d| d.get_temp(url_id)).unwrap_or_default();
    let mut html: String = ui.data(|d| d.get_temp(html_id)).unwrap_or_default();

    ui.horizontal(|ui| {
        ui.label("Source URL");
        ui.add(egui::TextEdit::singleline(&mut url).hint_text("https://…").desired_width(360.0));
        if ui.button("Load .html file…").clicked()
            && let Some(p) = rfd::FileDialog::new().add_filter("HTML", &["html", "htm"]).pick_file()
            && let Ok(raw) = std::fs::read_to_string(&p)
        {
            html = raw;
            if url.is_empty() {
                url = p.display().to_string();
            }
        }
    });
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::multiline(&mut html)
            .desired_rows(7)
            .desired_width(f32::INFINITY)
            .hint_text("Paste raw HTML or article text here — scripts & styles are stripped safely offline…"),
    );
    ui.add_space(6.0);
    if ui.add_enabled(!html.trim().is_empty(), egui::Button::new("Clip into Sanitized Knowledge Note")).clicked() {
        let clip = crate::engine::web_clipper::clip_html(&url, &html);
        let mut nb = crate::model::document::Notebook::new_text_document(&clip.title, app.current_folder_id);
        nb.workspace = app.library.active_workspace.clone();
        nb.flow_text = clip.markdown;
        app.create_and_open_notebook(nb, Default::default());
        app.notify(format!("Clipped '{}' (SHA-256: {}…)", clip.title, &clip.content_sha256[..12]));
        url.clear();
        html.clear();
        *close = true;
    }
    ui.data_mut(|d| {
        d.insert_temp(url_id, url);
        d.insert_temp(html_id, html);
    });
}

fn show_lan_collab(ui: &mut egui::Ui, app: &mut NoteSysApp, close: &mut bool) {
    header_bar(ui, "LAN Peer-to-Peer CRDT Collaboration (C020 / G044)", close);
    let addr_id = egui::Id::new("lan_collab_addr");
    let pin_id = egui::Id::new("lan_collab_pin");
    let mut addr: String = ui.data(|d| d.get_temp(addr_id)).unwrap_or_else(|| "127.0.0.1:17555".into());
    let mut pin: String = ui.data(|d| d.get_temp(pin_id)).unwrap_or_else(|| "1234".into());

    ui.horizontal(|ui| {
        ui.label("Room PIN");
        ui.add(egui::TextEdit::singleline(&mut pin).desired_width(90.0));
        ui.label("Host Addr");
        ui.add(egui::TextEdit::singleline(&mut addr).desired_width(170.0));
    });
    ui.add_space(6.0);
    if let Some(sess) = &app.lan_collab {
        super::widgets::status_pill(
            ui,
            &format!("Connected on {} · {} peer(s)", sess.local_addr, sess.peer_count()),
            status_success_text(),
        );
        if ui.button("Disconnect LAN Room").clicked() {
            app.lan_collab = None;
            app.notify("Disconnected from LAN collaboration room");
        }
    } else {
        ui.horizontal(|ui| {
            if ui.button("Host LAN Room (Port 17555)").clicked() {
                match crate::engine::collab_lan::LanCollabSession::host(17555, &pin) {
                    Ok(s) => {
                        let a = s.local_addr;
                        app.lan_collab = Some(s);
                        app.notify(format!("Hosting LAN CRDT room on {a}"));
                    }
                    Err(e) => app.notify(e),
                }
            }
            if ui.button("Join LAN Room").clicked() {
                match crate::engine::collab_lan::LanCollabSession::join(&addr, &pin) {
                    Ok(s) => {
                        app.lan_collab = Some(s);
                        app.notify(format!("Joined LAN CRDT room at {addr}"));
                    }
                    Err(e) => app.notify(e),
                }
            }
        });
    }
    ui.data_mut(|d| {
        d.insert_temp(addr_id, addr);
        d.insert_temp(pin_id, pin);
    });
}
