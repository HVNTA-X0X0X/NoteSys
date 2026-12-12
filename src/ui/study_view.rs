use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui, Vec2};

use crate::model::library::{Flashcard, FlashcardDeck};

use super::state::NoteSysApp;
use super::theme::*;

/// Full Spaced-Repetition Flashcards & Exam Prep Dashboard inside the Library.
pub fn show_study_decks_view(ui: &mut Ui, app: &mut NoteSysApp) {
    let stats = &app.library.exam_stats;
    let accuracy = if stats.total_reviewed > 0 {
        (stats.total_correct as f32 / stats.total_reviewed as f32) * 100.0
    } else {
        0.0
    };
    let reviewed = stats.total_reviewed as f32;
    let streak = stats.streak_days as f32;
    let flight_mins = app.study.flight.total_minutes as f32;

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Study Sets & Exam Prep")
                .font(super::nsm::role_font(notesys_design_system::nsm::TypeRole::Title))
                .color(text_primary()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let deck_count = app.library.flashcard_decks.len();
            let deck_label = if deck_count == 1 {
                "1 deck".to_owned()
            } else {
                format!("{deck_count} decks")
            };
            ui.label(
                RichText::new(deck_label)
                    .size(12.0)
                    .family(mono_family())
                    .color(text_muted()),
            );
        });
    });

    ui.add_space(12.0);
    // BoardUI + Nexus UI rolling KPI stat card row with Magic UI BlurFade entrance
    super::magic_ui::blur_fade(ui, egui::Id::new("study_kpi_blur_fade"), 0.0, 10.0, |ui| {
        ui.columns(4, |cols| {
            super::nsm::stat_card(
                &mut cols[0],
                egui::Id::new("study_kpi_reviewed"),
                "Cards Reviewed",
                reviewed,
                "",
                None,
                None,
            );
            super::nsm::stat_card(
                &mut cols[1],
                egui::Id::new("study_kpi_accuracy"),
                "Recall Accuracy",
                accuracy,
                "%",
                None,
                Some((accuracy / 100.0).clamp(0.0, 1.0)),
            );
            super::nsm::stat_card(
                &mut cols[2],
                egui::Id::new("study_kpi_streak"),
                "Study Streak",
                streak,
                "d",
                None,
                None,
            );
            super::nsm::stat_card(
                &mut cols[3],
                egui::Id::new("study_kpi_flight"),
                "Focus Flight",
                flight_mins,
                "m",
                None,
                None,
            );
        });
    });

    {
        let mut mastered = 0usize;
        let mut learning = 0usize;
        let mut unseen = 0usize;
        for deck in &app.library.flashcard_decks {
            for card in &deck.cards {
                if card.repetitions >= 3 {
                    mastered += 1;
                } else if card.repetitions > 0 {
                    learning += 1;
                } else {
                    unseen += 1;
                }
            }
        }
        let total_cards = mastered + learning + unseen;
        if total_cards > 0 {
            ui.add_space(8.0);
            let pal = design_palette();
            let total_f = total_cards as f32;
            super::nsm::stage_bar(
                ui,
                &[
                    (mastered as f32 / total_f, token_color(pal.success)),
                    (learning as f32 / total_f, accent_color()),
                    (unseen as f32 / total_f, border_subtle()),
                ],
                6.0,
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(RichText::new(format!("Mastered {mastered}")).size(11.0).family(mono_family()).color(token_color(pal.success)));
                ui.label(RichText::new(format!("Learning {learning}")).size(11.0).family(mono_family()).color(accent_color()));
                ui.label(RichText::new(format!("Unseen {unseen}")).size(11.0).family(mono_family()).color(text_muted()));
            });
        }
    }

    ui.add_space(8.0);
    egui::CollapsingHeader::new("Study Analytics & Mastery Charts")
        .id_salt("study_analytics_charts")
        .default_open(false)
        .show(ui, |ui| {
            let (mut mastered, mut learning, mut unseen) = (0usize, 0usize, 0usize);
            let mut scatter_pts: Vec<(f32, f32)> = Vec::new();
            let mut radar_axes: Vec<(String, f32)> = Vec::new();
            let mut daily = [0u32; 56];
            let now_utc = chrono::Utc::now();
            for deck in &app.library.flashcard_decks {
                let mut d_mast = 0usize;
                for card in &deck.cards {
                    if card.repetitions >= 3 { mastered += 1; d_mast += 1; } else if card.repetitions > 0 { learning += 1; } else { unseen += 1; }
                    if card.stability > 0.0 || card.difficulty > 0.0 {
                        scatter_pts.push(((card.difficulty / 10.0).clamp(0.0, 1.0), (card.stability / 30.0).clamp(0.0, 1.0)));
                    }
                    if let Some(last) = card.last_reviewed_at {
                        let age = (now_utc - last).num_days();
                        if (0..56).contains(&age) { daily[55 - age as usize] = daily[55 - age as usize].saturating_add(1); }
                    }
                }
                if !deck.cards.is_empty() && radar_axes.len() < 6 {
                    radar_axes.push((deck.title.chars().take(10).collect(), d_mast as f32 / deck.cards.len() as f32));
                }
            }
            ui.horizontal(|ui| { super::nsm::streak_badge(ui, app.library.exam_stats.streak_days); });
            ui.add_space(6.0);
            ui.columns(2, |cols| {
                super::nsm::contributions_heatmap_card(&mut cols[0], "Review Activity (8 Weeks)", Some("Daily reviews"), &daily);
                cols[0].add_space(8.0);
                super::nsm::donut_chart_card(&mut cols[0], "Card Mastery Breakdown", None, &[("Mastered", mastered as f32), ("Learning", learning as f32), ("Unseen", unseen as f32)]);
                super::nsm::funnel_chart_card(&mut cols[1], "Active Recall Funnel", None, &[("Total Cards", (mastered + learning + unseen) as f32), ("Reviewed", (mastered + learning) as f32), ("Mastered", mastered as f32)]);
                cols[1].add_space(8.0);
                super::nsm::scatter_chart_card(&mut cols[1], "FSRS Memory Curve", Some("Difficulty vs Stability"), &scatter_pts, "Difficulty", "Stability");
            });
            if radar_axes.len() >= 3 {
                ui.add_space(8.0);
                let borrowed: Vec<(&str, f32)> = radar_axes.iter().map(|(s, v)| (s.as_str(), *v)).collect();
                super::nsm::radar_chart_card(ui, "Deck Mastery Radar", None, &borrowed);
            }
        });

    ui.add_space(12.0);

    // If actively reviewing a deck or taking an exam quiz
    if app.study.quiz_mode {
        show_exam_quiz_runner(ui, app);
        return;
    }
    if app.study.reviewing {
        show_flashcard_reviewer(ui, app);
        return;
    }

    app.study.flight.show(ui);
    ui.add_space(12.0);

    // Create new deck bar
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.study.new_deck_title)
                .hint_text("New flashcard deck title...")
                .desired_width(260.0),
        );
        if super::nsm::button(ui, "study_create_deck", Some(super::icons::IconKind::Plus), "Create deck", super::nsm::ButtonVariant::Primary, 32.0).clicked() {
            let title = app.study.new_deck_title.trim().to_string();
            if !title.is_empty() {
                let deck = FlashcardDeck::new(title);
                app.study.selected_deck_id = Some(deck.id);
                app.library.flashcard_decks.push(deck);
                app.study.new_deck_title.clear();
                app.persist_library();
            }
        }
    });

    ui.add_space(14.0);

    // Two-column layout: Deck List on left, Selected Deck Editor & Study Launch on right
    ui.columns(2, |cols| {
        cols[0].label(RichText::new("Flashcard Decks").size(15.0).strong());
        cols[0].add_space(8.0);
        let mut clicked_deck = None;
        ScrollArea::vertical().id_salt("deck_list_scroll").show(&mut cols[0], |ui| {
            for deck in &app.library.flashcard_decks {
                let due_count = deck.cards.iter().filter(|c| c.is_due()).count();
                let selected = app.study.selected_deck_id == Some(deck.id);
                super::widgets::card_selected(ui, selected, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&deck.title).size(15.0).strong());
                                ui.label(
                                    RichText::new(format!(
                                        "{} cards · {} due now",
                                        deck.cards.len(),
                                        due_count
                                    ))
                                    .size(12.0)
                                    .color(text_secondary()),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button(if selected { "Selected" } else { "Select" }).clicked() {
                                    clicked_deck = Some(deck.id);
                                }
                            });
                        });
                    });
                ui.add_space(8.0);
            }
        });
        if let Some(id) = clicked_deck {
            app.study.selected_deck_id = Some(id);
        }

        // Right column: active deck detail & add card
        if let Some(sel_id) = app.study.selected_deck_id {
            if let Some(deck_idx) = app
                .library
                .flashcard_decks
                .iter()
                .position(|d| d.id == sel_id)
            {
                let deck_title = app.library.flashcard_decks[deck_idx].title.clone();
                let card_count = app.library.flashcard_decks[deck_idx].cards.len();

                cols[1].horizontal(|ui| {
                    ui.label(RichText::new(&deck_title).size(18.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if card_count > 0
                            && super::magic_ui::shimmer_button(
                                ui,
                                egui::Id::new(("study_start_recall", sel_id)),
                                Some(super::icons::IconKind::Play),
                                "Start Active Recall",
                                32.0,
                            )
                            .clicked()
                        {
                            app.study.reviewing = true;
                            app.study.current_card_idx = 0;
                            app.study.show_answer = false;
                        }
                        if card_count >= 2
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Exam Quiz").color(Color32::WHITE),
                                    )
                                    .fill(accent_color()),
                                )
                                .clicked()
                        {
                            start_exam_quiz(app, deck_idx);
                        }
                    });
                });

                cols[1].add_space(10.0);
                Frame::new()
                    .fill(bg_panel())
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(12))
                    .show(&mut cols[1], |ui| {
                        ui.label(RichText::new("Add Two-Part Flashcard").strong());
                        ui.add(
                            egui::TextEdit::multiline(&mut app.study.new_card_q)
                                .hint_text("Question (Top side)...")
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut app.study.new_card_a)
                                .hint_text("Answer (Bottom side)...")
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("+ Add Card").clicked() {
                                let q = app.study.new_card_q.trim().to_string();
                                let a = app.study.new_card_a.trim().to_string();
                                if !q.is_empty() && !a.is_empty() {
                                    app.library.flashcard_decks[deck_idx]
                                        .cards
                                        .push(Flashcard::new(q, a));
                                    app.study.new_card_q.clear();
                                    app.study.new_card_a.clear();
                                    app.persist_library();
                                }
                            }
                            if ui
                                .button("+ Bidirectional Pair (↔)")
                                .on_hover_text("Create both Q→A and A→Q cards with independent FSRS review schedules")
                                .clicked()
                            {
                                let q = app.study.new_card_q.trim().to_string();
                                let a = app.study.new_card_a.trim().to_string();
                                if !q.is_empty() && !a.is_empty() {
                                    let [fwd, rev] = Flashcard::bidirectional_pair(q, a, None, None);
                                    app.library.flashcard_decks[deck_idx].cards.push(fwd);
                                    app.library.flashcard_decks[deck_idx].cards.push(rev);
                                    app.study.new_card_q.clear();
                                    app.study.new_card_a.clear();
                                    app.persist_library();
                                }
                            }
                        });
                    });

                cols[1].add_space(10.0);
                let mut delete_card = None;
                let mut open_source = None;
                ScrollArea::vertical().id_salt("deck_cards_scroll").show(&mut cols[1], |ui| {
                    for (ci, card) in app.library.flashcard_decks[deck_idx].cards.iter().enumerate() {
                        super::widgets::card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("Q: {}", card.question_text)).strong());
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Trash, false, "Delete card", crate::ui::grid::COMPACT).clicked() {
                                            delete_card = Some(ci);
                                        }
                                    });
                                });
                                ui.label(RichText::new(format!("A: {}", card.answer_text)).color(text_secondary()));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Interval: {:.1}d · Ease: {:.2} · Reps: {}",
                                            card.interval_days, card.ease_factor, card.repetitions
                                        ))
                                        .size(11.0)
                                        .color(text_muted()),
                                    );
                                    if let (Some(nb_id), Some(page_idx)) = (card.source_notebook_id, card.source_page)
                                        && ui
                                            .small_button(format!("Page {}", page_idx + 1))
                                            .on_hover_text("Open notebook at source page")
                                            .clicked()
                                    {
                                        open_source = Some((nb_id, page_idx));
                                    }
                                });
                            });
                        ui.add_space(6.0);
                    }
                });
                if let Some(ci) = delete_card {
                    app.library.flashcard_decks[deck_idx].cards.remove(ci);
                    app.persist_library();
                }
                if let Some((nb_id, page_idx)) = open_source {
                    app.open_notebook_by_id(nb_id, Some(page_idx));
                }
            }
        } else {
            cols[1].add_space(40.0);
            cols[1].label(
                RichText::new("Select a deck on the left to review flashcards, run an interactive Exam Quiz, or add new cards.")
                    .color(text_muted()),
            );
        }
    });
}

fn show_flashcard_reviewer(ui: &mut Ui, app: &mut NoteSysApp) {
    let Some(sel_id) = app.study.selected_deck_id else {
        app.study.reviewing = false;
        return;
    };
    let Some(deck_idx) = app.library.flashcard_decks.iter().position(|d| d.id == sel_id) else {
        app.study.reviewing = false;
        return;
    };

    let total = app.library.flashcard_decks[deck_idx].cards.len();
    if total == 0 || app.study.current_card_idx >= total {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.label(RichText::new("Session Complete!").size(24.0).strong().color(ACCENT_SUCCESS));
            ui.add_space(12.0);
            if ui.button("Back to Decks").clicked() {
                app.study.reviewing = false;
            }
        });
        return;
    }

    let card = app.library.flashcard_decks[deck_idx].cards[app.study.current_card_idx].clone();

    ui.horizontal(|ui| {
        if ui.button("<- Exit Review").clicked() {
            app.study.reviewing = false;
        }
        ui.label(
            RichText::new(format!(
                "Card {} of {}",
                app.study.current_card_idx + 1,
                total
            ))
            .color(text_secondary()),
        );
        ui.separator();
        let mut use_fsrs = !app.study.use_sm2;
        if ui.checkbox(&mut use_fsrs, "FSRS v4").on_hover_text("Use FSRS stability/difficulty memory scheduling").changed() {
            app.study.use_sm2 = !use_fsrs;
        }
        if !app.study.use_sm2 && card.stability > 0.0 {
            let elapsed_days = card
                .last_reviewed_at
                .map_or(0.0, |t| (chrono::Utc::now() - t).num_seconds().max(0) as f32 / 86400.0);
            let ret = (card.retrievability(elapsed_days) * 100.0).round() as u32;
            ui.weak(format!("S: {:.1}d · D: {:.1} · R: {}%", card.stability, card.difficulty, ret));
        }
        if ui.small_button(if card.suspended { "Unsuspend" } else { "Suspend" }).clicked() {
            let c = &mut app.library.flashcard_decks[deck_idx].cards[app.study.current_card_idx];
            c.suspended = !c.suspended;
            app.persist_library();
        }
    });
    ui.add_space(18.0);

    ui.vertical_centered(|ui| {
        let q_tag = match card.cloze_index {
            Some(n) => format!("CLOZE C{n}"),
            None if !card.occlusion_masks.is_empty() => format!("OCCLUSION ({})", card.occlusion_masks.len()),
            None => "ACTIVE RECALL".into(),
        };
        let sched_badge = if app.study.use_sm2 { "SM-2" } else { "FSRS" };
        let elapsed_days = card
            .last_reviewed_at
            .map_or(0.0, |t| (chrono::Utc::now() - t).num_seconds().max(0) as f32 / 86400.0);
        let ret_pct = if card.stability > 0.0 {
            format!("{}%", (card.retrievability(elapsed_days) * 100.0).round() as u32)
        } else {
            "New".to_owned()
        };
        let int_str = format!("{:.1}d", card.interval_days);
        let ease_str = format!("{:.2}", card.ease_factor);
        let reps_str = card.repetitions.to_string();
        let serial_str = format!("#{:04}", app.study.current_card_idx + 1);
        let due_str = if card.is_due() { "Due now" } else { "Scheduled" };
        let deck_name = app.library.flashcard_decks[deck_idx].title.as_str();
        let flick_data = super::magic_ui::FlickCardData {
            eyebrow: &q_tag,
            badge: sched_badge,
            category: deck_name,
            title: &card.question_text,
            meta_left_label: "Status",
            meta_left_val: due_str,
            meta_right_label: "Recall",
            meta_right_val: &ret_pct,
            footer_left_label: "Repetitions",
            footer_left_val: &reps_str,
            footer_right: "Click or flick ->",
            back_header: "ANSWER",
            back_serial: &serial_str,
            back_body: &card.answer_text,
            back_stats: [
                ("Interval", &int_str),
                ("Ease", &ease_str),
                ("Reps", &reps_str),
                ("Recall", &ret_pct),
            ],
            back_footer: "Rate your recall below to schedule next review.",
        };
        let card_w = ui.available_width().clamp(280.0, 460.0);
        super::magic_ui::flick_card(
            ui,
            egui::Id::new(("study_flick_card", card.id)),
            &mut app.study.show_answer,
            &flick_data,
            card_w,
            340.0,
        );
        ui.add_space(16.0);

        if app.study.show_answer {
            if let (Some(nb_id), Some(page_idx)) = (card.source_notebook_id, card.source_page) {
                if ui.button(format!("Review source page {}", page_idx + 1)).clicked() {
                    app.study.reviewing = false;
                    app.open_notebook_by_id(nb_id, Some(page_idx));
                }
                ui.add_space(8.0);
            }
            let mut graded: Option<u8> = None;
            ui.horizontal(|ui| {
                let grade_btn = |ui: &mut Ui, label: &str, fill: Color32| {
                    ui.add(
                        egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
                            .fill(fill)
                            .corner_radius(CornerRadius::same(8))
                            .min_size(Vec2::new(88.0, 34.0)),
                    )
                };
                if grade_btn(ui, "Again (10m)", ACCENT_DANGER).clicked() {
                    graded = Some(0);
                }
                if grade_btn(ui, "Hard", status_warning()).clicked() {
                    graded = Some(1);
                }
                if grade_btn(ui, "Good", accent_color()).clicked() {
                    graded = Some(2);
                }
                if grade_btn(ui, "Easy", ACCENT_SUCCESS).clicked() {
                    graded = Some(3);
                }
            });
            if let Some(q) = graded {
                let c = &mut app.library.flashcard_decks[deck_idx].cards[app.study.current_card_idx];
                if app.study.use_sm2 {
                    c.grade(q);
                } else {
                    c.grade_fsrs(q, elapsed_days, 0.90);
                }
                app.library.exam_stats.total_reviewed += 1;
                if q >= 2 {
                    app.library.exam_stats.total_correct += 1;
                }
                if app.library.exam_stats.streak_days == 0 {
                    app.library.exam_stats.streak_days = 1;
                }
                app.study.current_card_idx += 1;
                app.study.show_answer = false;
                app.persist_library();
            }
        } else if super::magic_ui::shimmer_button(
            ui,
            egui::Id::new(("study_reveal_btn", card.id)),
            None,
            "Reveal Answer",
            36.0,
        )
        .clicked()
        {
            app.study.show_answer = true;
        }
    });
}

pub fn build_quiz_options_for_card(card_idx: usize, cards: &[Flashcard]) -> (Vec<String>, usize) {
    let c = &cards[card_idx];
    let mut options = vec![c.answer_text.clone()];
    // Prefer AI-generated plausible distractors when present.
    for w in &c.wrong_options {
        let wt = w.trim();
        if !wt.is_empty()
            && options.len() < 4
            && !options.iter().any(|o| o.eq_ignore_ascii_case(wt))
        {
            options.push(wt.to_string());
        }
    }
    // Fallback to other cards' answers in the deck if fewer than 4 options.
    for (j, other) in cards.iter().enumerate() {
        if j != card_idx
            && options.len() < 4
            && !options.iter().any(|o| o.eq_ignore_ascii_case(&other.answer_text))
        {
            options.push(other.answer_text.clone());
        }
    }
    let rot = card_idx % options.len().max(1);
    options.rotate_right(rot);
    (options, rot)
}

pub fn apply_wrong_quiz_answer(card: &mut Flashcard) {
    card.grade(0);
}

fn start_exam_quiz(app: &mut NoteSysApp, deck_idx: usize) {
    let cards = &app.library.flashcard_decks[deck_idx].cards;
    let mut questions = Vec::new();
    for (i, c) in cards.iter().enumerate() {
        let (options, correct_idx) = build_quiz_options_for_card(i, cards);
        questions.push(super::state::QuizQuestion {
            card_id: c.id,
            question: c.question_text.clone(),
            answer: c.answer_text.clone(),
            options,
            correct_idx,
            source_notebook_id: c.source_notebook_id,
            source_page: c.source_page,
        });
    }
    app.study.quiz_questions = questions;
    app.study.quiz_idx = 0;
    app.study.quiz_score = 0;
    app.study.quiz_selected = None;
    app.study.quiz_mode = true;
}

fn show_exam_quiz_runner(ui: &mut Ui, app: &mut NoteSysApp) {
    ui.horizontal(|ui| {
        if ui.button("<- Exit Exam Quiz").clicked() {
            app.study.quiz_mode = false;
        }
    });
    ui.add_space(16.0);

    let total = app.study.quiz_questions.len();
    if app.study.quiz_idx >= total {
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(format!(
                    "Exam Prep Complete: {} / {} ({:.0}%)",
                    app.study.quiz_score,
                    total,
                    (app.study.quiz_score as f32 / total.max(1) as f32) * 100.0
                ))
                .size(22.0)
                .strong()
                .color(ACCENT_SUCCESS),
            );
            ui.add_space(12.0);
            if ui.button("Done").clicked() {
                app.study.quiz_mode = false;
            }
        });
        return;
    }

    let q = app.study.quiz_questions[app.study.quiz_idx].clone();
    let correct = q.correct_idx;
    ui.label(
        RichText::new(format!("Question {} of {}", app.study.quiz_idx + 1, total))
            .color(text_secondary()),
    );
    ui.add_space(8.0);
    ui.label(RichText::new(&q.question).size(19.0).strong());
    ui.add_space(14.0);

    for (oi, opt) in q.options.iter().enumerate() {
        let (fill, fg, stroke) = match app.study.quiz_selected {
            Some(_) if oi == correct => (
                quiz_correct_fill(),
                Color32::WHITE,
                Stroke::NONE,
            ),
            Some(sel) if oi == sel => (
                quiz_wrong_fill(),
                Color32::WHITE,
                Stroke::NONE,
            ),
            _ => (
                card_fill(),
                text_primary(),
                Stroke::NONE,
            ),
        };
        if ui
            .add_sized(
                Vec2::new(560.0, 40.0),
                egui::Button::new(RichText::new(opt).color(fg))
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(8)),
            )
            .clicked()
            && app.study.quiz_selected.is_none()
        {
            app.study.quiz_selected = Some(oi);
            app.library.exam_stats.total_reviewed += 1;
            if oi == correct {
                app.study.quiz_score += 1;
                app.library.exam_stats.total_correct += 1;
            } else if let Some(sel_id) = app.study.selected_deck_id
                && let Some(deck) = app
                    .library
                    .flashcard_decks
                    .iter_mut()
                    .find(|d| d.id == sel_id)
                && let Some(card) = deck.cards.iter_mut().find(|c| c.id == q.card_id)
            {
                apply_wrong_quiz_answer(card);
            }
            app.persist_library();
        }
        ui.add_space(8.0);
    }

    let next_alpha = super::motion::tween(
        ui.ctx(),
        egui::Id::new(("quiz_next", app.study.quiz_idx)),
        if app.study.quiz_selected.is_some() { 1.0 } else { 0.0 },
        0.18,
        super::motion::EASE_OUT,
    );
    if let Some(sel) = app.study.quiz_selected {
        ui.scope(|ui| {
            ui.set_opacity(next_alpha.clamp(0.0, 1.0));
            ui.add_space(8.0);
            if sel != correct {
                ui.label(
                    RichText::new(format!("Correct answer: {}", q.answer))
                        .size(13.5)
                        .strong()
                        .color(ACCENT_SUCCESS),
                );
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if ui.button("Next Question ->").clicked() {
                    app.study.quiz_idx += 1;
                    app.study.quiz_selected = None;
                }
                if sel != correct
                    && let (Some(nb_id), Some(page_idx)) = (q.source_notebook_id, q.source_page)
                    && ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("Review page {}", page_idx + 1))
                                    .color(accent_color()),
                            )
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .clicked()
                {
                    app.study.quiz_mode = false;
                    app.open_notebook_by_id(nb_id, Some(page_idx));
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiz_prefers_ai_wrong_options_and_falls_back_to_deck_answers() {
        let mut c1 = Flashcard::new("What is F?", "m * a");
        c1.wrong_options = vec!["m / a".into(), "m + a".into(), "a / m".into()];
        let c2 = Flashcard::new("What is p?", "m * v");

        let deck = vec![c1, c2];
        let (opts0, corr0) = build_quiz_options_for_card(0, &deck);
        assert_eq!(opts0.len(), 4);
        assert_eq!(opts0[corr0], "m * a");
        assert!(opts0.contains(&"m / a".to_string()));
        assert!(!opts0.contains(&"m * v".to_string()), "AI distractors fill all 3 wrong slots");

        let (opts1, corr1) = build_quiz_options_for_card(1, &deck);
        assert_eq!(opts1.len(), 2);
        assert_eq!(opts1[corr1], "m * v");
        assert!(opts1.contains(&"m * a".to_string()));
    }

    #[test]
    fn wrong_quiz_answer_lowers_card_sm2_schedule_and_keeps_backlink() {
        let nb_id = uuid::Uuid::new_v4();
        let mut card = Flashcard::new("Q", "A");
        card.source_notebook_id = Some(nb_id);
        card.source_page = Some(4);
        card.grade(2);
        card.grade(2);
        assert!(card.repetitions >= 2 && card.interval_days >= 6.0);

        apply_wrong_quiz_answer(&mut card);
        assert_eq!(card.repetitions, 0);
        assert_eq!(card.interval_days, 0.0);
        assert_eq!(card.source_notebook_id, Some(nb_id));
        assert_eq!(card.source_page, Some(4));
    }
}
