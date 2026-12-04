//! Interactive Academic Notation Sheet (C022 — 100% deterministic, zero AI/ML, zero idle RAM):
//! * MathML: evaluate manually entered expressions & export Presentation MathML (`engine::math::expr_to_mathml`)
//! * Chemistry: parse manual formulas & validate atom + net-charge conservation (`engine::notation::validate_chem_reaction`)
//! * Music Staff: author manual notes, inspect semitone intervals & export MusicXML 3.1 (`engine::notation::MusicStaff`)

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, RichText, Stroke, Vec2};

use crate::engine::notation::{Clef, MusicNote, MusicStaff, NoteDuration, PitchStep, validate_chem_reaction};
use super::state::NoteSysApp;
use super::theme::*;

static OPEN: AtomicBool = AtomicBool::new(false);

pub fn open() {
    OPEN.store(true, Ordering::Relaxed);
}

#[derive(Clone)]
struct NotationState {
    tab: u8, // 0 = MathML, 1 = Chemistry, 2 = Music Staff
    math_expr: String,
    chem_expr: String,
    staff: MusicStaff,
    pick_step: PitchStep,
    pick_alter: i8,
    pick_octave: u8,
    pick_dur: NoteDuration,
}

impl Default for NotationState {
    fn default() -> Self {
        let mut staff = MusicStaff::new("Study Motif", Clef::Treble);
        staff.notes.push(MusicNote::new(PitchStep::C, 0, 4, NoteDuration::Quarter));
        staff.notes.push(MusicNote::new(PitchStep::E, 0, 4, NoteDuration::Quarter));
        staff.notes.push(MusicNote::new(PitchStep::G, 0, 4, NoteDuration::Half));
        Self {
            tab: 0,
            math_expr: "(x^2 + 1) / sqrt(2)".into(),
            chem_expr: "2 H2 + O2 -> 2 H2O".into(),
            staff,
            pick_step: PitchStep::C,
            pick_alter: 0,
            pick_octave: 4,
            pick_dur: NoteDuration::Quarter,
        }
    }
}

pub fn show(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !OPEN.load(Ordering::Relaxed) {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        OPEN.store(false, Ordering::Relaxed);
        return;
    }

    let state_id = egui::Id::new("notesys_academic_notation_state");
    let mut st = ctx.data(|d| d.get_temp::<NotationState>(state_id)).unwrap_or_default();
    let mut close = false;
    let mut insert_text: Option<String> = None;

    egui::Area::new(egui::Id::new("notesys_academic_notation_sheet"))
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
                    ui.set_width(580.0);
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new("Academic Notation (Deterministic · Offline)").size(15.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if super::widgets::tab(ui, "MathML", st.tab == 0).clicked() { st.tab = 0; }
                        if super::widgets::tab(ui, "Chemistry", st.tab == 1).clicked() { st.tab = 1; }
                        if super::widgets::tab(ui, "Music Staff / MusicXML", st.tab == 2).clicked() { st.tab = 2; }
                    });
                    ui.separator();
                    ui.add_space(4.0);

                    match st.tab {
                        0 => {
                            ui.label("Manual mathematical expression:");
                            ui.add(
                                egui::TextEdit::singleline(&mut st.math_expr)
                                    .desired_width(f32::INFINITY)
                                    .code_editor(),
                            );
                            ui.add_space(6.0);
                            match crate::engine::math::expr_to_mathml(&st.math_expr) {
                                Ok(ml) => {
                                    ui.label(RichText::new("Presentation MathML:").size(12.0).color(text_secondary()));
                                    let mut ro = ml.as_str();
                                    ui.add_sized([ui.available_width(), 90.0], egui::TextEdit::multiline(&mut ro).code_editor());
                                    ui.horizontal(|ui| {
                                        if ui.button("Copy MathML").clicked() {
                                            ctx.copy_text(ml.clone());
                                            app.notify("Copied Presentation MathML to clipboard");
                                        }
                                        if !app.open_docs.is_empty() && ui.button("Insert Expression on Page").clicked() {
                                            insert_text = Some(st.math_expr.trim().to_string());
                                        }
                                    });
                                }
                                Err(err) => {
                                    ui.colored_label(ACCENT_DANGER, format!("Parse error: {err}"));
                                }
                            }
                        }
                        1 => {
                            ui.label("Manual chemical reaction (supports ions e.g. Fe^2+ + 2 OH^- -> Fe(OH)2):");
                            ui.add(
                                egui::TextEdit::singleline(&mut st.chem_expr)
                                    .desired_width(f32::INFINITY)
                                    .code_editor(),
                            );
                            ui.add_space(6.0);
                            match validate_chem_reaction(&st.chem_expr) {
                                Ok(res) => {
                                    if res.balanced {
                                        super::widgets::status_pill(
                                            ui,
                                            &format!("Balanced (net charge {:+})", res.left_charge),
                                            status_success_text(),
                                        );
                                    } else {
                                        super::widgets::status_pill(ui, "Unbalanced", ACCENT_DANGER);
                                        for d in &res.diagnostics {
                                            ui.colored_label(ACCENT_DANGER, format!("• {d}"));
                                        }
                                    }
                                    ui.add_space(4.0);
                                    let summary = res
                                        .left_atoms
                                        .iter()
                                        .map(|(el, n)| format!("{el}: {n} → {}", res.right_atoms.get(el).copied().unwrap_or(0)))
                                        .collect::<Vec<_>>()
                                        .join("   ");
                                    ui.monospace(summary);
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if ui.button("Copy Reaction").clicked() {
                                            ctx.copy_text(st.chem_expr.trim().to_string());
                                            app.notify("Copied chemical reaction");
                                        }
                                        if !app.open_docs.is_empty() && ui.button("Insert Text on Page").clicked() {
                                            insert_text = Some(st.chem_expr.trim().to_string());
                                        }
                                        if !app.open_docs.is_empty()
                                            && ui.button("Insert Water (H₂O) Molecule Diagram").clicked()
                                            && let Some(doc) = app.active_doc_mut()
                                            && doc.active_page < doc.notebook.pages.len()
                                        {
                                            let p = doc.active_page;
                                            doc.push_undo_snapshot(p);
                                            use crate::model::document::{CanvasNotationKind, CanvasNotationObject, ChemAtomNode, ChemBondEdge};
                                            doc.notebook.pages[p].canvas_notations.push(CanvasNotationObject {
                                                id: uuid::Uuid::new_v4(),
                                                x: 36.0,
                                                y: 42.0,
                                                width: 64.0,
                                                height: 44.0,
                                                kind: CanvasNotationKind::ChemMolecule {
                                                    title: st.chem_expr.trim().to_string(),
                                                    atoms: vec![
                                                        ChemAtomNode { symbol: "O".into(), nx: 0.50, ny: 0.34 },
                                                        ChemAtomNode { symbol: "H".into(), nx: 0.24, ny: 0.72 },
                                                        ChemAtomNode { symbol: "H".into(), nx: 0.76, ny: 0.72 },
                                                    ],
                                                    bonds: vec![
                                                        ChemBondEdge { a: 0, b: 1, order: 1 },
                                                        ChemBondEdge { a: 0, b: 2, order: 1 },
                                                    ],
                                                },
                                                layer_id: doc.notebook.active_layer_id,
                                            });
                                            doc.notebook.touch();
                                            doc.dirty = true;
                                            app.notify("Inserted graphical Chemistry Molecule on page");
                                            close = true;
                                        }
                                    });
                                }
                                Err(err) => {
                                    ui.colored_label(ACCENT_DANGER, err);
                                }
                            }
                        }
                        _ => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Title");
                                ui.add(egui::TextEdit::singleline(&mut st.staff.title).desired_width(150.0));
                                ui.label("Clef");
                                for (c, lbl) in [(Clef::Treble, "Treble"), (Clef::Bass, "Bass"), (Clef::Alto, "Alto")] {
                                    if ui.selectable_label(st.staff.clef == c, lbl).clicked() {
                                        st.staff.clef = c;
                                    }
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for step in [PitchStep::C, PitchStep::D, PitchStep::E, PitchStep::F, PitchStep::G, PitchStep::A, PitchStep::B] {
                                    if ui.selectable_label(st.pick_step == step, step.as_str()).clicked() {
                                        st.pick_step = step;
                                    }
                                }
                                ui.separator();
                                for (alt, lbl) in [(-1i8, "♭"), (0, "♮"), (1, "♯")] {
                                    if ui.selectable_label(st.pick_alter == alt, lbl).clicked() {
                                        st.pick_alter = alt;
                                    }
                                }
                                ui.add(egui::DragValue::new(&mut st.pick_octave).range(1..=7).prefix("Oct "));
                                for (dur, lbl) in [
                                    (NoteDuration::Whole, "1"),
                                    (NoteDuration::Half, "1/2"),
                                    (NoteDuration::Quarter, "1/4"),
                                    (NoteDuration::Eighth, "1/8"),
                                ] {
                                    if ui.selectable_label(st.pick_dur == dur, lbl).clicked() {
                                        st.pick_dur = dur;
                                    }
                                }
                                if ui.button("+ Note").clicked() {
                                    st.staff.notes.push(MusicNote::new(st.pick_step, st.pick_alter, st.pick_octave, st.pick_dur));
                                }
                                if !st.staff.notes.is_empty() && ui.small_button("Pop").clicked() {
                                    st.staff.notes.pop();
                                }
                            });
                            ui.add_space(4.0);
                            let note_line = st
                                .staff
                                .notes
                                .iter()
                                .enumerate()
                                .map(|(i, n)| {
                                    let acc = match n.alter { -1 => "♭", 1 => "♯", _ => "" };
                                    let iv = if i > 0 {
                                        format!(" ({:+} st)", st.staff.notes[i - 1].interval_semitones(n))
                                    } else {
                                        String::new()
                                    };
                                    format!("{}{}{}{}", n.step.as_str(), acc, n.octave, iv)
                                })
                                .collect::<Vec<_>>()
                                .join(" · ");
                            ui.monospace(if note_line.is_empty() { "(empty staff)".into() } else { note_line });
                            ui.add_space(6.0);
                            let xml = st.staff.to_musicxml();
                            ui.horizontal(|ui| {
                                if !app.open_docs.is_empty()
                                    && ui.button("Insert 5-Line Staff on Page").clicked()
                                    && let Some(doc) = app.active_doc_mut()
                                    && doc.active_page < doc.notebook.pages.len()
                                {
                                    let p = doc.active_page;
                                    doc.push_undo_snapshot(p);
                                    doc.notebook.pages[p].canvas_notations.push(crate::model::document::CanvasNotationObject {
                                        id: uuid::Uuid::new_v4(),
                                        x: 24.0,
                                        y: 44.0,
                                        width: 148.0,
                                        height: 36.0,
                                        kind: crate::model::document::CanvasNotationKind::MusicStaff(st.staff.clone()),
                                        layer_id: doc.notebook.active_layer_id,
                                    });
                                    doc.notebook.touch();
                                    doc.dirty = true;
                                    app.notify("Inserted graphical 5-line Music Staff on page");
                                    close = true;
                                }
                                if ui.button("Copy MusicXML 3.1").clicked() {
                                    ctx.copy_text(xml.clone());
                                    app.notify("Copied MusicXML 3.1 to clipboard");
                                }
                                if ui.button("Export .musicxml…").clicked()
                                    && let Some(path) = rfd::FileDialog::new()
                                        .set_file_name(format!("{}.musicxml", st.staff.title))
                                        .add_filter("MusicXML", &["musicxml", "xml"])
                                        .save_file()
                                {
                                    match crate::model::archive::write_file_atomically(&path, xml.as_bytes()) {
                                        Ok(()) => app.notify("Exported MusicXML 3.1"),
                                        Err(e) => app.notify(format!("Export failed: {e}")),
                                    }
                                }
                            });
                        }
                    }
                });
        });

    if let Some(txt) = insert_text {
        if app.insert_text_box_into_active_page(txt, None) {
            app.notify("Inserted notation onto active page");
            close = true;
        }
    }
    ctx.data_mut(|d| d.insert_temp(state_id, st));
    if close {
        OPEN.store(false, Ordering::Relaxed);
    }
}
