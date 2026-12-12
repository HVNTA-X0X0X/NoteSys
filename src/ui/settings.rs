//! Settings sheet in GoodNotes' format: centred sheet, title with a blue "Done", inset-grouped
//! rounded lists, sub-pages with a back chevron (Stylus & Palm Rejection > Sensitivity ...).

use egui::{Align2, Color32, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};

use crate::engine::smoothing::SmoothLevel;

use super::icons::IconKind;
use super::state::NoteSysApp;
use super::theme::*;
use super::widgets::{action_button, action_button_colored, check_row, group, nav_row, nav_row_icon, row, row_icon, switch};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    Main,
    Stylus,
    Calibration,
    Sensitivity,
    Editing,
    Appearance,
    Look,
    SplashScreen,
    Backup,
    AppLanguage,
    Language,
    Handwriting,
    Troubleshooting,
    Account,
    Privacy,
    Cloud,
}

impl SettingsPage {
    fn title(self) -> &'static str {
        use crate::i18n::{Key, t};
        match self {
            Self::Main => t(Key::Settings),
            Self::Stylus => t(Key::StylusPalm),
            Self::Calibration => "Calibration",
            Self::Sensitivity => "Sensitivity",
            Self::Editing => t(Key::DocumentEditing),
            Self::Appearance => t(Key::Appearance),
            Self::Look => "Look & feel",
            Self::SplashScreen => "Splash screen",
            Self::Backup => t(Key::BackupWorkspaces),
            Self::AppLanguage => t(Key::AppLanguage),
            Self::Language => t(Key::DocumentLanguage),
            Self::Handwriting => t(Key::HandwritingRecognition),
            Self::Troubleshooting => t(Key::Troubleshooting),
            Self::Account => t(Key::Account),
            Self::Privacy => t(Key::DocumentPrivacy),
            Self::Cloud => t(Key::CloudSync),
        }
    }
    fn parent(self) -> Option<SettingsPage> {
        match self {
            Self::Main => None,
            Self::Sensitivity => Some(Self::Stylus),
            Self::Calibration => Some(Self::Stylus),
            Self::Look | Self::SplashScreen => Some(Self::Appearance),
            _ => Some(Self::Main),
        }
    }
}

pub fn show_settings_sheet(ctx: &egui::Context, app: &mut NoteSysApp) {
    let was_open_id = egui::Id::new("settings_was_open_sig_replay");
    if !app.settings_open {
        ctx.data_mut(|d| {
            d.insert_temp(was_open_id, false);
            d.insert_temp(egui::Id::new("profile_sig_editing"), false);
        });
        return;
    }
    let was_open = ctx.data(|d| d.get_temp::<bool>(was_open_id)).unwrap_or(false);
    if !was_open {
        let now = ctx.input(|i| i.time);
        ctx.data_mut(|d| {
            d.insert_temp(was_open_id, true);
            d.insert_temp(egui::Id::new("profile_sig_replay_start"), now);
        });
    }
    let screen = ctx.screen_rect();
    // Big enough that most pages fit without scrolling: nearly the whole window height.
    let w = 820.0f32.min(screen.width() - 32.0).max(132.0);
    let h = (screen.height() - 40.0).clamp(140.0, 824.0);
    let dark = is_dark();
    super::surfaces::paint_modal_backdrop_blur(ctx, egui::Id::new("settings_sheet"), dark);
    let modal_bg = Color32::from_black_alpha(if dark { 92 } else { 36 });
    let sheet = egui::Modal::new(egui::Id::new("settings_sheet"))
        .backdrop_color(modal_bg)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 24, super::surfaces::Elevation::Sheet, Margin::symmetric(16, 12), |ui| {
                    let inner_w = (w - 36.0).max(120.0);
                    ui.set_width(inner_w);
                    header(ui, app);
                    ui.add_space(8.0);
                    let body_h = (h - 76.0).clamp(120.0, 748.0);
                    let use_split_rail = inner_w >= 620.0;

                    let render_page_body = |ui: &mut Ui, app: &mut NoteSysApp, content_w: f32| {
                        ScrollArea::vertical()
                            .id_salt("settings_body_scroll")
                            .max_height(body_h)
                            .min_scrolled_height(body_h)
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                            .show(ui, |ui| {
                                ui.set_width((content_w - 8.0).max(120.0));
                                match app.settings_page {
                                    SettingsPage::Main => main_page(ui, app),
                                    SettingsPage::Stylus => stylus_page(ui, app),
                                    SettingsPage::Calibration => super::calibration::page(ui, app),
                                    SettingsPage::Sensitivity => sensitivity_page(ui, app),
                                    SettingsPage::Editing => editing_page(ui, app),
                                    SettingsPage::Appearance => appearance_page(ui, app),
                                    SettingsPage::Look => super::look_page::page(ui, app),
                                    SettingsPage::SplashScreen => super::look_page::splash_page(ui, app),
                                    SettingsPage::Backup => backup_page(ui, app),
                                    SettingsPage::AppLanguage => app_language_page(ui, app),
                                    SettingsPage::Language => language_page(ui, app),
                                    SettingsPage::Handwriting => handwriting_page(ui, app),
                                    SettingsPage::Troubleshooting => troubleshooting_page(ui, app),
                                    SettingsPage::Account => account_page(ui, app),
                                    SettingsPage::Privacy => privacy_page(ui, app),
                                    SettingsPage::Cloud => super::cloud_page::page(ui, app),
                                }
                                ui.add_space(20.0);
                            });
                    };

                    if use_split_rail {
                        let rail_w = 184.0_f32;
                        let content_w = (inner_w - rail_w - 20.0).max(240.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.vertical(|ui| {
                                ui.set_width(rail_w);
                                ui.spacing_mut().item_spacing.y = 4.0;
                                let nav_items = [
                                    (SettingsPage::Main, IconKind::Gear, "Overview"),
                                    (SettingsPage::Appearance, IconKind::Sparkles, "Appearance"),
                                    (SettingsPage::Stylus, IconKind::Pen, "Stylus & Ink"),
                                    (SettingsPage::Editing, IconKind::TextBox, "Editing & Lang"),
                                    (SettingsPage::Cloud, IconKind::Cloud, "Sync & Backup"),
                                    (SettingsPage::Privacy, IconKind::ReadOnly, "Privacy & Account"),
                                    (SettingsPage::Troubleshooting, IconKind::Lightbulb, "Diagnostics"),
                                ];
                                for (target, icon, label) in nav_items {
                                    let active = app.settings_page == target
                                        || app.settings_page.parent() == Some(target);
                                    if super::nsm::nav_item(
                                        ui,
                                        ("settings_rail", label),
                                        icon,
                                        label,
                                        active,
                                        None,
                                    )
                                    .clicked()
                                    {
                                        if target == SettingsPage::Main && app.settings_page != SettingsPage::Main {
                                            let now = ui.ctx().input(|i| i.time);
                                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("profile_sig_replay_start"), now));
                                        } else if target != SettingsPage::Main {
                                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("profile_sig_editing"), false));
                                        }
                                        app.settings_page = target;
                                    }
                                }
                            });
                            let sep_x = ui.cursor().left();
                            let sep_top = ui.cursor().top();
                            ui.painter().vline(
                                sep_x,
                                sep_top..=(sep_top + body_h),
                                Stroke::new(1.0_f32, border_subtle()),
                            );
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.set_width(content_w);
                                render_page_body(ui, app, content_w);
                            });
                        });
                    } else {
                        render_page_body(ui, app, inner_w);
                    }
                });
        });
    super::motion::pop_layer(ctx, sheet.response.layer_id, egui::Id::new("settings_sheet_enter"), screen.center(), 0.95);
    if sheet.should_close() && !ctx.memory(|m| m.any_popup_open()) {
        app.settings_open = false;
        app.settings_page = SettingsPage::Main;
    }
}

fn header(ui: &mut Ui, app: &mut NoteSysApp) {
    let page = app.settings_page;
    ui.horizontal(|ui| {
        ui.set_height(34.0);
        let center = ui.max_rect().center();
        if let Some(parent) = page.parent()
            && ui.add(egui::Button::new(RichText::new(crate::i18n::back_label()).size(FONT_SHEET_TITLE).color(accent_color())).frame(false)).clicked() {
                app.settings_page = parent;
            }
        ui.painter().text(center, Align2::CENTER_CENTER, page.title(), egui::FontId::new(FONT_SHEET_TITLE, semibold_family()), text_primary());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let done = ui.add(
                egui::Button::new(RichText::new(crate::i18n::t(crate::i18n::Key::Done)).size(FONT_SHEET_TITLE).strong().color(accent_color())).frame(false),
            );
            if done.clicked() {
                app.settings_open = false;
                app.settings_page = SettingsPage::Main;
            }
        });
    });
}

fn main_page(ui: &mut Ui, app: &mut NoteSysApp) {
    ui.add_space(16.0);
    if let Some(acct) = app.account.clone() {
        // Flick Card — port of Kokonut UI "Flick Card" by @dorianbaffier (MIT, kokonutui.com).
        let handle = format!("@{}", acct.username);
        let joined = acct.joined.format("%d %b %Y").to_string();
        let notebooks = app.library.notebooks.len().to_string();
        let decks = app.library.flashcard_decks.len().to_string();
        let flights = app.study.flight.log.len().to_string();
        let streak = format!("{}d", app.library.exam_stats.streak_days);
        let avail = ui.available_size();
        let card_w = (avail.x - 64.0).clamp(320.0, 560.0);
        let card_h = (avail.y - 128.0).clamp(340.0, 480.0);
        let content = super::kokonut_suite::FlickPassContent {
            label: "Profile pass",
            eyebrow: "NoteSys profile",
            badge: "LOCAL",
            kicker: &handle,
            title: &acct.name,
            avatar_tex: app.avatar_tex.as_ref(),
            avatar_initial: acct.initial(),
            fields: [("Joined", &joined), ("Notebooks", &notebooks), ("Workspace", &app.library.active_workspace)],
            holder: ("Storage", "On this device"),
            number: super::kokonut_suite::flick_pass_number(&acct.username),
            back_eyebrow: "Profile code",
            stats: [("Notes", &notebooks), ("Decks", &decks), ("Flights", &flights), ("Streak", &streak)],
            footer: "Stored only on this device. Drag, click or press Enter to turn the card over.",
        };
        let card_id = egui::Id::new("settings_overview_profile_card");
        let sig_edit_id = egui::Id::new("profile_sig_editing");
        let sig_replay_id = egui::Id::new("profile_sig_replay_start");
        let sig_draw_t0_id = egui::Id::new("profile_sig_draw_t0");
        let mut sig_editing = ui.ctx().data(|d| d.get_temp::<bool>(sig_edit_id)).unwrap_or(false);
        ui.ctx().data_mut(|d| d.insert_temp(card_id.with("lock_flip"), sig_editing));

        let mut edit = false;
        let mut clear_sig = false;
        let mut replay_sig = false;
        let mut save_sig_to_disk = false;
        let mut new_strokes_out: Option<Vec<Vec<[i32; 3]>>> = None;
        let existing_strokes = acct.signature_strokes.clone();

        ui.vertical_centered(|ui| {
            let card_resp = super::kokonut_suite::flick_card_sized(
                ui,
                card_id,
                &content,
                notesys_design_system::kokonut_extra::FlickAxis::Y,
                card_w,
                card_h,
            );

            if !card_resp.flipped {
                let root = card_resp.response.rect;
                let pad = 20.0_f32;
                let av_diam = (card_h * 0.155).clamp(48.0, 68.0);
                let header_bottom = root.top() + pad + 20.5 + 22.0 + av_diam + 12.0;
                let fields_top = root.bottom() - pad - 36.5 - 16.5 - 16.5 - 36.5 - 12.0 - 36.5 - 10.0;
                if fields_top - header_bottom >= 36.0 {
                    let sig_rect = Rect::from_min_max(
                        Pos2::new(root.left() + pad, header_bottom),
                        Pos2::new(root.right() - pad, fields_top),
                    );
                    let painter = ui.painter().with_clip_rect(sig_rect);
                    let dark = is_dark();
                    let accent = accent_color();
                    let ink_col = if dark { Color32::from_gray(242) } else { Color32::from_gray(24) };
                    let base_y = sig_rect.bottom() - 10.0;
                    if sig_editing {
                        painter.rect(
                            sig_rect,
                            egui::CornerRadius::same(8),
                            accent.gamma_multiply(if dark { 0.08 } else { 0.05 }),
                            Stroke::new(1.25_f32, accent.gamma_multiply(0.55)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    painter.line_segment(
                        [Pos2::new(sig_rect.left() + 8.0, base_y), Pos2::new(sig_rect.right() - 8.0, base_y)],
                        Stroke::new(1.0_f32, border_subtle().gamma_multiply(if sig_editing { 0.7 } else { 0.35 })),
                    );

                    let mut strokes_live = existing_strokes;
                    if sig_editing {
                        let sig_resp = ui.interact(sig_rect, card_id.with("sig_pad"), Sense::click_and_drag());
                        if sig_resp.hovered() || sig_resp.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                        let now_s = ui.ctx().input(|i| i.time);
                        if sig_resp.drag_started() {
                            if let Some(pos) = sig_resp.interact_pointer_pos() {
                                let t0 = if strokes_live.is_empty() {
                                    ui.ctx().data_mut(|d| d.insert_temp(sig_draw_t0_id, now_s));
                                    now_s
                                } else {
                                    ui.ctx().data(|d| d.get_temp::<f64>(sig_draw_t0_id)).unwrap_or_else(|| {
                                        let last_ms = strokes_live
                                            .iter()
                                            .flat_map(|s| s.iter().map(|p| p[2]))
                                            .max()
                                            .unwrap_or(0) as f64;
                                        let base = now_s - (last_ms + 160.0) / 1000.0;
                                        ui.ctx().data_mut(|d| d.insert_temp(sig_draw_t0_id, base));
                                        base
                                    })
                                };
                                let t_ms = ((now_s - t0).max(0.0) * 1000.0) as i32;
                                let nx = (((pos.x - sig_rect.left()) / sig_rect.width().max(1.0)).clamp(0.0, 1.0) * 10000.0) as i32;
                                let ny = (((pos.y - sig_rect.top()) / sig_rect.height().max(1.0)).clamp(0.0, 1.0) * 10000.0) as i32;
                                strokes_live.push(vec![[nx, ny, t_ms]]);
                                new_strokes_out = Some(strokes_live.clone());
                            }
                        } else if sig_resp.dragged() {
                            if let Some(pos) = sig_resp.interact_pointer_pos() {
                                let t0 = ui.ctx().data(|d| d.get_temp::<f64>(sig_draw_t0_id)).unwrap_or(now_s);
                                let t_ms = ((now_s - t0).max(0.0) * 1000.0) as i32;
                                let nx = (((pos.x - sig_rect.left()) / sig_rect.width().max(1.0)).clamp(0.0, 1.0) * 10000.0) as i32;
                                let ny = (((pos.y - sig_rect.top()) / sig_rect.height().max(1.0)).clamp(0.0, 1.0) * 10000.0) as i32;
                                if let Some(cur) = strokes_live.last_mut() {
                                    let append = cur.last().is_none_or(|p| (p[0] - nx).abs() + (p[1] - ny).abs() > 35);
                                    if append {
                                        cur.push([nx, ny, t_ms]);
                                        new_strokes_out = Some(strokes_live.clone());
                                    }
                                }
                            }
                        }
                        if sig_resp.drag_stopped() {
                            save_sig_to_disk = true;
                        }
                    }

                    if strokes_live.is_empty() {
                        let hint = if sig_editing {
                            "Draw your signature here…"
                        } else {
                            "SIGNATURE · Click \"Sign card\" below to add yours"
                        };
                        painter.text(
                            Pos2::new(sig_rect.center().x, base_y - 12.0),
                            Align2::CENTER_CENTER,
                            hint,
                            egui::FontId::proportional(11.0),
                            text_muted().gamma_multiply(if sig_editing { 0.85 } else { 0.55 }),
                        );
                    } else {
                        let now_s = ui.ctx().input(|i| i.time);
                        let replay_start = ui.ctx().data(|d| d.get_temp::<f64>(sig_replay_id)).unwrap_or(now_s - 10.0);
                        let reduced = super::motion::reduced(ui.ctx());
                        let max_t_ms = strokes_live
                            .iter()
                            .flat_map(|s| s.iter().map(|p| p[2]))
                            .max()
                            .unwrap_or(0)
                            .max(1) as f32;
                        let target_ms = max_t_ms.clamp(650.0, 2200.0);
                        let elapsed_ms = if sig_editing || reduced {
                            max_t_ms + 1.0
                        } else {
                            let raw = ((now_s - replay_start).max(0.0) * 1000.0) as f32;
                            (raw / target_ms) * max_t_ms
                        };
                        let animating = !sig_editing && !reduced && elapsed_ms < max_t_ms;
                        if animating {
                            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
                        }

                        let to_pos = |pt: [i32; 3]| -> Pos2 {
                            Pos2::new(
                                sig_rect.left() + (pt[0] as f32 / 10000.0) * sig_rect.width(),
                                sig_rect.top() + (pt[1] as f32 / 10000.0) * sig_rect.height(),
                            )
                        };
                        let mut active_tip: Option<Pos2> = None;
                        for stroke in &strokes_live {
                            if stroke.is_empty() || (stroke[0][2] as f32) > elapsed_ms {
                                break;
                            }
                            if stroke.len() == 1 {
                                let p = to_pos(stroke[0]);
                                painter.circle_filled(p, 1.4, ink_col);
                                active_tip = Some(p);
                                continue;
                            }
                            let mut pts: Vec<Pos2> = Vec::with_capacity(stroke.len());
                            pts.push(to_pos(stroke[0]));
                            for w in stroke.windows(2) {
                                let t0 = w[0][2] as f32;
                                let t1 = w[1][2] as f32;
                                if t1 <= elapsed_ms {
                                    let p1 = to_pos(w[1]);
                                    pts.push(p1);
                                    active_tip = Some(p1);
                                } else if t0 < elapsed_ms {
                                    let frac = ((elapsed_ms - t0) / (t1 - t0).max(1.0)).clamp(0.0, 1.0);
                                    let p0 = to_pos(w[0]);
                                    let p1 = to_pos(w[1]);
                                    let interp = p0 + (p1 - p0) * frac;
                                    pts.push(interp);
                                    active_tip = Some(interp);
                                    break;
                                } else {
                                    break;
                                }
                            }
                            if pts.len() >= 3 {
                                // Single-pass Chaikin corner-cutting for silky fountain-pen curves
                                let mut smooth = Vec::with_capacity(pts.len() * 2);
                                smooth.push(pts[0]);
                                for pair in pts.windows(2) {
                                    smooth.push(pair[0].lerp(pair[1], 0.25));
                                    smooth.push(pair[0].lerp(pair[1], 0.75));
                                }
                                if let Some(&last) = pts.last() {
                                    smooth.push(last);
                                }
                                painter.add(egui::Shape::line(smooth, Stroke::new(2.2_f32, ink_col)));
                            } else if pts.len() == 2 {
                                painter.add(egui::Shape::line(pts, Stroke::new(2.2_f32, ink_col)));
                            }
                        }
                        if animating && let Some(tip) = active_tip {
                            painter.circle_filled(tip, 4.5, accent.gamma_multiply(0.32));
                            painter.circle_filled(tip, 2.2, accent);
                        }
                    }
                }
            }

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let sign_lbl = if sig_editing { "Done signing" } else if acct.signature_strokes.is_empty() { "Sign card" } else { "Edit signature" };
                let sign_var = if sig_editing { super::nsm::ButtonVariant::Primary } else { super::nsm::ButtonVariant::Secondary };
                if super::nsm::button(ui, "overview_sign_card", Some(IconKind::Pen), sign_lbl, sign_var, 30.0).clicked() {
                    sig_editing = !sig_editing;
                    ui.ctx().data_mut(|d| d.insert_temp(sig_edit_id, sig_editing));
                    if !sig_editing {
                        save_sig_to_disk = true;
                        replay_sig = true;
                    }
                }
                if !acct.signature_strokes.is_empty() {
                    if super::nsm::button(ui, "overview_clear_sig", Some(IconKind::Trash), "Clear", super::nsm::ButtonVariant::Ghost, 30.0).clicked() {
                        clear_sig = true;
                    }
                }
                edit = super::nsm::button(ui, "overview_edit_profile", None, "Edit profile", super::nsm::ButtonVariant::Secondary, 30.0)
                    .clicked();
            });
        });

        if let Some(strokes) = new_strokes_out {
            if let Some(acct_mut) = app.account.as_mut() {
                acct_mut.signature_strokes = strokes;
            }
        }
        if save_sig_to_disk {
            if let Some(acct_mut) = app.account.as_mut() {
                let _ = acct_mut.save();
            }
        }
        if clear_sig {
            ui.ctx().data_mut(|d| d.remove::<f64>(sig_draw_t0_id));
            if let Some(acct_mut) = app.account.as_mut() {
                acct_mut.signature_strokes.clear();
                let _ = acct_mut.save();
            }
        }
        if replay_sig {
            let now = ui.ctx().input(|i| i.time);
            ui.ctx().data_mut(|d| d.insert_temp(sig_replay_id, now));
        }
        if edit {
            app.settings_page = SettingsPage::Account;
        }
    } else {
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No local profile yet.").size(15.0).color(text_secondary()));
            ui.add_space(8.0);
            if super::nsm::button(
                ui,
                "overview_create_acct",
                None,
                "Create Profile",
                super::nsm::ButtonVariant::Primary,
                32.0,
            )
            .clicked()
            {
                app.onboarding = Default::default();
                app.settings_open = false;
            }
        });
    }
}

/// Document Privacy: when locked notebooks close themselves, what the library shows of them, and
/// changing or deleting the password.
fn privacy_page(ui: &mut Ui, app: &mut NoteSysApp) {
    let mut p = app.master.privacy().clone();
    group(ui, "", "Locked notebooks close and ask for the password again after this much time without use.", |ui| {
        row(ui, true, "Auto-Lock Documents After", |ui| {
            super::nsm::button_group(ui, "set_autolock", &mut p.auto_lock_minutes, &[(0u32, "Now"), (1, "1m"), (2, "2m"), (5, "5m"), (15, "15m"), (60, "1h")]);
        });
        row(ui, false, "Hide Locked Documents in Search Indexing", |ui| {
            switch(ui, &mut p.hide_locked_in_search);
        });
        row(ui, false, "Blur Locked Documents in Library", |ui| {
            switch(ui, &mut p.blur_locked_in_library);
        });
    });
    let now = app.master.privacy().clone();
    if (p.auto_lock_minutes, p.hide_locked_in_search, p.blur_locked_in_library) != (now.auto_lock_minutes, now.hide_locked_in_search, now.blur_locked_in_library)
        && let Err(e) = app.master.set_privacy(p) {
            app.notify(e);
        }
    if !app.master.is_set() {
        ui.add_space(14.0);
        ui.label(RichText::new("There is no password yet. Choose Add Lock on a notebook to create one.").size(14.0).color(text_secondary()));
        return;
    }
    let ctx = ui.ctx().clone();
    let get = |k: &str| ctx.data(|d| d.get_temp::<String>(egui::Id::new(("privacy", k)))).unwrap_or_default();
    let put = |k: &str, v: String| ctx.data_mut(|d| d.insert_temp(egui::Id::new(("privacy", k)), v));
    let mode: u8 = ctx.data(|d| d.get_temp(egui::Id::new("privacy_mode"))).unwrap_or(0);
    let msg = get("msg");
    group(ui, "Password", "A forgotten password cannot be recovered.", |ui| {
        row(ui, true, "Change Password", |ui| {
            if ui.add(egui::Button::new(RichText::new(if mode == 1 { "Cancel" } else { "Change\u{2026}" }).color(accent_color())).corner_radius(16)).clicked() {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("privacy_mode"), if mode == 1 { 0u8 } else { 1u8 }));
                put("msg", String::new());
            }
        });
        row(ui, false, "Delete Password", |ui| {
            if ui.add(egui::Button::new(RichText::new(if mode == 2 { "Cancel" } else { "Delete\u{2026}" }).color(ACCENT_DANGER)).corner_radius(16)).clicked() {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("privacy_mode"), if mode == 2 { 0u8 } else { 2u8 }));
                put("msg", String::new());
            }
        });
    });
    let field = |ui: &mut Ui, key: &str, label: &str, secret: bool| {
        let mut v = get(key);
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(15.0).color(text_secondary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(egui::TextEdit::singleline(&mut v).password(secret).desired_width(300.0));
            });
        });
        put(key, v.clone());
        v
    };
    if mode == 1 {
        ui.add_space(8.0);
        let (old, new, again, hint) = (field(ui, "old", "Current password", true), field(ui, "new", "New password", true), field(ui, "again", "Repeat new password", true), field(ui, "hint", "Hint (optional)", false));
        if ui.add(egui::Button::new(RichText::new("Change Password").color(Color32::WHITE)).fill(accent_color()).corner_radius(16)).clicked() {
            let paths = app.all_notebook_paths();
            match crate::model::masterlock::change_password_everywhere(&mut app.master, &paths, &old, &new, &again, &hint) {
                Ok(failed) if failed.is_empty() => {
                    for k in ["old", "new", "again", "hint", "msg"] {
                        put(k, String::new());
                    }
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("privacy_mode"), 0u8));
                    app.notify("Password changed");
                }
                Ok(failed) => put("msg", format!("{} notebook(s) could not be re-encrypted.", failed.len())),
                Err(e) => put("msg", e),
            }
        }
    }
    if mode == 2 {
        ui.add_space(8.0);
        ui.label(RichText::new("This takes the lock off every locked notebook and removes the password.").size(14.0).color(text_secondary()));
        let pw = field(ui, "del", "Password", true);
        if ui.add(egui::Button::new(RichText::new("Delete Password").color(Color32::WHITE)).fill(ACCENT_DANGER).corner_radius(16)).clicked() {
            let paths = app.all_notebook_paths();
            match crate::model::masterlock::delete_password_everywhere(&mut app.master, &paths, &pw) {
                Ok(failed) if failed.is_empty() => {
                    put("del", String::new());
                    put("msg", String::new());
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("privacy_mode"), 0u8));
                    let ids: Vec<_> = app.library.notebooks.iter().map(|m| m.id).collect();
                    for id in ids {
                        app.refresh_lock_meta(id);
                    }
                    app.notify("Password Deleted");
                }
                Ok(failed) => put("msg", format!("{} notebook(s) could not be unlocked, so the password was kept.", failed.len())),
                Err(e) => put("msg", e),
            }
        }
    }
    if !msg.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(msg).size(13.5).color(ACCENT_DANGER));
    }
}

/// The rounded card at the top of Settings: picture, name, @username.
#[allow(dead_code)]
fn account_card(ui: &mut Ui, app: &NoteSysApp) -> bool {
    let Some(acct) = &app.account else { return false };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 84.0), egui::Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 12.0, card_fill());
    if resp.hovered() {
        p.rect_filled(rect, 12.0, toolbar_hover());
    }
    let c = Pos2::new(rect.left() + 16.0 + 28.0, rect.center().y);
    super::onboarding::paint_avatar(p, c, 28.0, app.avatar_tex.as_ref(), acct.initial());
    p.text(Pos2::new(c.x + 28.0 + 14.0, rect.center().y - 11.0), Align2::LEFT_CENTER, &acct.name, egui::FontId::new(20.0, semibold_family()), text_primary());
    p.text(Pos2::new(c.x + 28.0 + 14.0, rect.center().y + 12.0), Align2::LEFT_CENTER, format!("@{}  \u{b7}  Account, picture and name", acct.username), egui::FontId::proportional(14.0), text_muted());
    super::svg_icons::paint_named(p, Rect::from_center_size(Pos2::new(rect.right() - 24.0, rect.center().y), Vec2::splat(20.0)), "chevron_right", text_muted());
    resp.clicked()
}

fn account_page(ui: &mut Ui, app: &mut NoteSysApp) {
    use crate::model::account;
    let Some(acct) = app.account.clone() else {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No account on this computer yet.").size(17.0).color(text_secondary()));
            ui.add_space(10.0);
            if ui.add(egui::Button::new(RichText::new("Create account").color(Color32::WHITE)).fill(accent_color()).corner_radius(16)).clicked() {
                app.onboarding = Default::default();
                app.settings_open = false;
            }
        });
        return;
    };
    let err_id = egui::Id::new("account_page_error");
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(112.0), egui::Sense::hover());
        super::onboarding::paint_avatar(ui.painter(), r.center(), 56.0, app.avatar_tex.as_ref(), acct.initial());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() / 2.0 - 108.0).max(0.0));
            if ui.add(egui::Button::new(RichText::new(if app.avatar_tex.is_some() { "Change picture\u{2026}" } else { "Add picture\u{2026}" }).color(accent_color())).corner_radius(16)).clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file() {
                    let result = std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| account::save_avatar_to(&account::profile_dir(), &b).map_err(|e| e.to_string()));
                    match result {
                        Ok(()) => {
                            app.avatar_checked = false;
                            app.avatar_tex = None;
                            ui.ctx().data_mut(|d| d.remove::<String>(err_id));
                        }
                        Err(e) => ui.ctx().data_mut(|d| d.insert_temp(err_id, e)),
                    }
                }
            if app.avatar_tex.is_some() && ui.add(egui::Button::new(RichText::new("Remove").color(ACCENT_DANGER)).corner_radius(16)).clicked() {
                let _ = std::fs::remove_file(account::avatar_path(&account::profile_dir()));
                app.avatar_tex = None;
                app.avatar_checked = true;
            }
        });
    });
    group(ui, "Profile", "Your username and join date were fixed when the account was created and cannot be changed.", |ui| {
        row(ui, true, "Name", |ui| {
            if app.account_sheet_name.is_empty() {
                app.account_sheet_name = acct.name.clone();
            }
            let r = ui.add(egui::TextEdit::singleline(&mut app.account_sheet_name).font(egui::FontId::proportional(17.0)).horizontal_align(egui::Align::RIGHT).frame(false).desired_width(300.0));
            if r.lost_focus() && app.account_sheet_name != acct.name {
                let mut next = acct.clone();
                match next.rename(&app.account_sheet_name).and_then(|_| next.save()) {
                    Ok(()) => {
                        app.account_sheet_name = next.name.clone();
                        app.account = Some(next);
                        ui.ctx().data_mut(|d| d.remove::<String>(err_id));
                    }
                    Err(e) => {
                        ui.ctx().data_mut(|d| d.insert_temp(err_id, e.to_string()));
                        app.account_sheet_name = acct.name.clone();
                    }
                }
            }
        });
        row(ui, false, "Username", |ui| {
            let (lr, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
            super::svg_icons::paint_named(ui.painter(), lr, "lock", text_muted());
            ui.label(RichText::new(format!("@{}", acct.username)).size(17.0).color(text_muted()));
        });
        row(ui, false, "Member since", |ui| {
            let (lr, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
            super::svg_icons::paint_named(ui.painter(), lr, "lock", text_muted());
            ui.label(RichText::new(acct.joined.with_timezone(&chrono::Local).format("%-d %B %Y").to_string()).size(17.0).color(text_muted()));
        });
    });
    if let Some(e) = ui.ctx().data(|d| d.get_temp::<String>(err_id)) {
        ui.add_space(4.0);
        ui.label(RichText::new(e).size(13.5).color(ACCENT_DANGER));
    }
    let intact = acct.is_intact();
    group(ui, "On this computer", "Notebooks, your profile and backups live in this folder. Nothing is sent anywhere.", |ui| {
        row(ui, true, "Data folder", |ui| {
            if ui.add(egui::Button::new(RichText::new("Show").color(accent_color())).corner_radius(16)).clicked() {
                open_folder(&crate::model::archive::app_data_dir());
            }
            ui.label(RichText::new(crate::model::archive::app_data_dir().display().to_string()).size(12.5).color(text_muted()));
        });
        row(ui, false, "Account file", |ui| {
            ui.label(RichText::new(if intact { "Verified" } else { "Changed outside NoteSys" }).size(15.0).color(if intact { ACCENT_SUCCESS } else { ACCENT_DANGER }));
        });
    });
    if !intact {
        ui.add_space(4.0);
        ui.label(RichText::new("The username or join date in account.json does not match its seal, so they cannot be trusted.").size(13.0).color(ACCENT_DANGER));
    }
    group(ui, "Introduction", "", |ui| {
        row(ui, true, "Take the tour again", |ui| {
            if ui.add(egui::Button::new(RichText::new("Start").color(accent_color())).corner_radius(16)).clicked() {
                app.settings_open = false;
                app.settings_page = SettingsPage::Main;
                super::onboarding::start_tour(ui.ctx(), app);
            }
        });
    });
}

pub(super) fn open_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

/// Languages offered for handwriting recognition ("Auto Detect" first), as in the GPUI build.
pub const RECOGNITION_LANGUAGES: &[&str] = &[
    "Auto Detect",
    "All Installed Scripts (Multi-Language)",
    "English (US)",
    "English (UK)",
    "Deutsch",
    "Français",
    "Español",
    "Italiano",
    "Português (Brasil)",
    "Português (Portugal)",
    "Nederlands",
    "Polski",
    "Svenska",
    "Dansk",
    "Suomi",
    "Norsk",
    "Čeština",
    "Română",
    "Magyar",
    "Türkçe",
    "Tiếng Việt (Vietnamese)",
    "Bahasa Indonesia (Indonesian)",
    "Català (Catalan)",
    "Hrvatski (Croatian)",
    "中文 (Chinese)",
    "日本語 (Japanese)",
    "한국어 (Korean)",
    "Русский (Russian)",
    "Українська (Ukrainian)",
    "Български (Bulgarian)",
    "Српски (Serbian)",
    "Ελληνικά (Greek)",
    "العربية (Arabic)",
    "فارسی (Persian)",
    "اردو (Urdu)",
    "हिन्दी (Hindi)",
    "मराठी (Marathi)",
    "नेपाली (Nepali)",
    "संस्कृतम् (Sanskrit)",
    "தமிழ் (Tamil)",
    "తెలుగు (Telugu)",
    "ไทย (Thai)",
];


fn app_language_page(ui: &mut Ui, app: &mut NoteSysApp) {
    use crate::i18n::{Key, Locale, active, system_locale, t};

    let active_loc = active();
    let sys_loc = system_locale();
    let filter_id = egui::Id::new("settings_app_lang_filter");
    let mut filter = ui.data(|d| d.get_temp::<String>(filter_id)).unwrap_or_default();

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut filter)
                .hint_text(t(Key::Search))
                .desired_width(260.0),
        );
        ui.label(
            RichText::new(format!(
                "{} · {} · {}",
                active_loc.bcp47(),
                active_loc.format_date_short(2026, 3, 4),
                active_loc.format_decimal(1234.50, 2),
            ))
            .size(12.5)
            .color(text_secondary()),
        );
    });
    ui.add_space(6.0);

    let needle = filter.trim().to_ascii_lowercase();
    group(ui, "", "Automatically matches your operating system language by default. Switching scripts loads native system fallback fonts on demand.", |ui| {
        let auto_label = format!("{} — {}", t(Key::SystemDefault), sys_loc.native_name());
        if check_row(ui, true, &auto_label, app.tools.app_language.is_none()) {
            app.tools.app_language = None;
            crate::i18n::set_preference(None);
            if crate::i18n::active().needs_wide_fonts() {
                app.wide_glyphs_dirty = true;
            }
        }
        for loc in Locale::ALL {
            if !needle.is_empty()
                && !loc.native_name().to_ascii_lowercase().contains(&needle)
                && !loc.bcp47().to_ascii_lowercase().contains(&needle)
            {
                continue;
            }
            let selected = app.tools.app_language.as_deref() == Some(loc.bcp47());
            let row_label = format!("{}  [{}]", loc.native_name(), loc.bcp47());
            if check_row(ui, false, &row_label, selected) {
                app.tools.app_language = Some(loc.bcp47().to_owned());
                crate::i18n::set_preference(Some(loc.bcp47()));
                if loc.needs_wide_fonts() {
                    app.wide_glyphs_dirty = true;
                }
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(filter_id, filter));
}

fn language_page(ui: &mut Ui, app: &mut NoteSysApp) {
    ui.add_space(8.0);
    ui.label(RichText::new("The language your handwriting is written in. Used to search and understand your notes.").size(13.0).color(text_secondary()));
    ui.add_space(6.0);
    group(ui, "", "", |ui| {
        for (i, lang) in RECOGNITION_LANGUAGES.iter().enumerate() {
            if super::widgets::check_row(ui, i == 0, lang, app.tools.recognition_language == *lang) {
                app.tools.recognition_language = lang.to_string();
            }
        }
    });
}

fn handwriting_page(ui: &mut Ui, app: &mut NoteSysApp) {
    group(ui, "", "Notebooks become searchable automatically when these options are enabled. Locked notebooks are never indexed.", |ui| {
        row_icon(ui, true, Some(IconKind::Search), "Manual Handwriting & Text OCR", |ui| {
            ui.label(RichText::new("On demand only (no background auto-OCR)").size(12.0).color(text_secondary()));
        });
    });
    group(ui, "", "", |ui| {
        let lang = app.tools.recognition_language.clone();
        if nav_row_icon(ui, true, Some(IconKind::Translate), "Document Language", &lang) {
            app.settings_page = SettingsPage::Language;
        }
    });
    let dir = crate::ocr::ocr_dir();
    let (ready, installed, pack) = crate::ocr::model_pack_status(&dir, &app.tools.recognition_language);
    group(
        ui,
        "Text recognition (Apex OCR)",
        "Right-click a page in the Pages panel and choose Recognize Text. Apex OCR runs on-device ONNX models (DirectML / CPU fallback) for printed text, tables, math formulas, and handwriting.",
        |ui| {
            row(ui, true, "Memory budget", |ui| {
                use apex_ocr_core::MemoryBudget;
                super::nsm::button_group(
                    ui,
                    "set_ocr_budget",
                    &mut app.ocr_budget,
                    &[
                        (MemoryBudget::UltraLow256MB, "256 MB"),
                        (MemoryBudget::IGpu512MB, "512 MB"),
                        (MemoryBudget::Balanced, "Balanced"),
                    ],
                );
            });
            row(ui, false, "Engine status", |ui| {
                let status = if ready {
                    format!("Ready ({pack})")
                } else {
                    format!("Pack '{pack}' not installed")
                };
                ui.label(
                    RichText::new(status)
                        .size(12.5)
                        .color(if ready { status_success_text() } else { text_secondary() }),
                );
            });
            let downloading = app.ocr_download_rx.is_some();
            let selected_pack = if pack == "auto" { "latin".to_string() } else { pack.clone() };
            let spawn_dl = |app: &mut NoteSysApp, ctx: &egui::Context, task: Box<dyn FnOnce() -> Result<String, String> + Send>| {
                let wake_ctx = ctx.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                app.ocr_download_rx = Some(rx);
                std::thread::Builder::new()
                    .name("notesys-ocr-download".into())
                    .spawn(move || {
                        let res = task();
                        let _ = tx.send(res);
                        wake_ctx.request_repaint();
                    })
                    .ok();
            };

            let prompt_id = ui.make_persistent_id("ocr_pack_download_confirmation");
            let mut pending = ui.data(|data| data.get_temp::<String>(prompt_id));
            row(ui, false, "Language packs", |ui| {
                let dl_sel = if downloading { "Downloading…".into() } else { format!("Download '{selected_pack}' Pack") };
                if ui.add_enabled(!downloading && pending.is_none(), egui::Button::new(RichText::new(dl_sel).color(accent_color())).corner_radius(16)).clicked() {
                    pending = Some(selected_pack.clone());
                }
                if ui
                    .add_enabled(
                        !downloading,
                        egui::Button::new(RichText::new("Download ALL Languages (11 packs)").color(accent_color())).corner_radius(16),
                    )
                    .on_hover_text("Installs all 11 global script packs covering 50+ languages (Latin, CJK, Korean, Cyrillic, Greek, Arabic, Hindi, Tamil, Telugu, Thai).")
                    .clicked()
                {
                    let dl_dir = dir.clone();
                    spawn_dl(app, ui.ctx(), Box::new(move || {
                        apex_ocr_core::models::download_all_ocr_packs(
                            &dl_dir,
                            apex_ocr_core::DetTier::Mobile,
                            true,
                            false,
                        )
                        .map(|n| format!("Installed all {n} global Apex OCR language packs"))
                        .map_err(|e| e.to_string())
                    }));
                }
                if ui
                    .add(egui::Button::new(RichText::new("Open folder").color(accent_color())).corner_radius(16))
                    .clicked()
                {
                    open_folder(&dir);
                }
            });
            if let Some(target) = pending {
                use super::motion_components::{BannerEvent, morph_action_banner};
                let subtitle = format!("Download the '{target}' language pack for offline text recognition.");
                match morph_action_banner(ui, "ocr_pack_download_banner", "Offline OCR", &subtitle, "Download") {
                    BannerEvent::Accepted => {
                        let dl_dir = dir.clone();
                        let pack = target.clone();
                        spawn_dl(app, ui.ctx(), Box::new(move || {
                            apex_ocr_core::models::download_models(
                                &dl_dir, &pack, apex_ocr_core::DetTier::Mobile, true, false,
                            ).map(|_| format!("Installed '{pack}' Apex OCR language pack")).map_err(|e| e.to_string())
                        }));
                        ui.data_mut(|data| data.insert_temp(prompt_id, target));
                    }
                    BannerEvent::Waiting => ui.data_mut(|data| data.insert_temp(prompt_id, target)),
                    BannerEvent::Dismissed => ui.data_mut(|data| data.remove::<String>(prompt_id)),
                }
            }
            {
                use notesys_design_system::nsm::ControlStatus;
                let has_fn = apex_ocr_core::models::resolve_formulanet_model_paths(&dir).is_present();
                let has_p2t = apex_ocr_core::models::resolve_math_model_paths(&dir).is_present();
                let has_hw = apex_ocr_core::models::resolve_handwriting_model_paths(&dir).is_present();
                let st_for = |ok: bool| {
                    if downloading {
                        ControlStatus::Loading
                    } else if ok {
                        ControlStatus::Success
                    } else {
                        ControlStatus::Idle
                    }
                };
                let _ = super::nsm::task_row(ui, "ocr_fn", "PP-FormulaNet+M (Offline Math LaTeX)", st_for(has_fn), Some(if has_fn { "Installed" } else { "Optional" }));
                ui.add_space(4.0);
                let _ = super::nsm::task_row(ui, "ocr_p2t", "Pix2Text MFR (Offline Lite Math)", st_for(has_p2t), Some(if has_p2t { "Installed" } else { "Optional" }));
                ui.add_space(4.0);
                let _ = super::nsm::task_row(ui, "ocr_hw", "TrOCR (Offline Handwriting)", st_for(has_hw), Some(if has_hw { "Installed" } else { "Optional" }));
                ui.add_space(6.0);
            }
            row(ui, false, "Offline Math & Handwriting", |ui| {
                let has_fn = apex_ocr_core::models::resolve_formulanet_model_paths(&dir).is_present();
                let has_p2t = apex_ocr_core::models::resolve_math_model_paths(&dir).is_present();
                let has_hw = apex_ocr_core::models::resolve_handwriting_model_paths(&dir).is_present();
                if ui
                    .add_enabled(
                        !downloading,
                        egui::Button::new(RichText::new(if has_fn { "PP-FormulaNet+M ✓" } else { "Install PP-FormulaNet+M (All Math)" }).color(accent_color())).corner_radius(16),
                    )
                    .on_hover_text("Single-graph SOTA ONNX math recognizer for printed, handwritten, matrix, calculus, physics & chemistry LaTeX.")
                    .clicked()
                {
                    let dl_dir = dir.clone();
                    spawn_dl(app, ui.ctx(), Box::new(move || {
                        apex_ocr_core::models::download_formulanet_models(&dl_dir, false)
                            .map(|_| "Installed PP-FormulaNet+M Math LaTeX engine".to_string())
                            .map_err(|e| e.to_string())
                    }));
                }
                if ui
                    .add_enabled(
                        !downloading,
                        egui::Button::new(RichText::new(if has_p2t { "Pix2Text MFR ✓" } else { "Install Pix2Text MFR (Lite)" }).color(accent_color())).corner_radius(16),
                    )
                    .clicked()
                {
                    let dl_dir = dir.clone();
                    spawn_dl(app, ui.ctx(), Box::new(move || {
                        apex_ocr_core::models::download_math_models(&dl_dir, false)
                            .map(|_| "Installed Pix2Text MFR 1.5 Math engine".to_string())
                            .map_err(|e| e.to_string())
                    }));
                }
                if ui
                    .add_enabled(
                        !downloading,
                        egui::Button::new(RichText::new(if has_hw { "TrOCR Handwriting ✓" } else { "Install TrOCR Handwriting" }).color(accent_color())).corner_radius(16),
                    )
                    .clicked()
                {
                    let dl_dir = dir.clone();
                    spawn_dl(app, ui.ctx(), Box::new(move || {
                        apex_ocr_core::models::download_handwriting_models(&dl_dir, false)
                            .map(|_| "Installed KV-cached TrOCR Handwriting engine".to_string())
                            .map_err(|e| e.to_string())
                    }));
                }
            });
            if !installed.is_empty() {
                ui.label(
                    RichText::new(format!("Installed packs: {}", installed.join(", ")))
                        .size(12.0)
                        .color(text_secondary()),
                );
            }
            ui.label(RichText::new(dir.display().to_string()).size(12.0).color(text_muted()));
        },
    );
}

fn troubleshooting_page(ui: &mut Ui, app: &mut NoteSysApp) {
    group(ui, "Cache & Thumbnails", "Clears cached previews, rendered ink tiles, and temporary UI caches without touching your notes.", |ui| {
        if nav_row(ui, true, "Clear Cache", "Thumbnails, PDF & ink tiles") {
            app.lib_thumbs.clear();
            app.ink_cache.clear();
            app.trim_memory_caches(ui.ctx(), true);
            super::backdrop_blur::clear();
            log_info!("settings", "Cleared NoteSys thumbnail, PDF, ink, and backdrop blur caches");
            app.notify("Cache cleared");
        }
        if nav_row(ui, false, "Regenerate Thumbnails", "") {
            app.lib_thumbs.clear();
            log_info!("settings", "Requested library thumbnail regeneration");
            app.notify("Library previews will be rebuilt");
        }
    });
    group(ui, "Performance", "Pages with hundreds of strokes are rendered once in the background and drawn as pictures, so writing and scrolling stay smooth. Turn this off to always draw every stroke directly.", |ui| {
        row(ui, true, "Fast ink on dense pages", |ui| {
            let mut on = app.ink_cache.enabled;
            if switch(ui, &mut on).changed() {
                app.ink_cache.enabled = on;
                if !on {
                    app.ink_cache.clear();
                }
            }
        });
    });
    ui.add_space(8.0);
    {
        let save_ms: Vec<f32> = app.save_log.iter().map(|d| d.as_secs_f32() * 1000.0).collect();
        super::nsm::uptime_sparkline_card(ui, "Background Autosave Latency", &save_ms, 50.0);
    }
    super::nsm::card(
        ui,
        Some("Storage & Compression"),
        Some("Planar binary ink, asset deduplication, and best-of LZX/Deflate-9 with read-back verification."),
        |ui| {
            let total_bytes: u64 = app.library.notebooks.iter().map(|n| n.file_size_bytes).sum();
            let mb = total_bytes as f64 / (1024.0 * 1024.0);
            let frac = (mb / 2048.0).clamp(0.02, 1.0) as f32;
            super::nsm::meter(
                ui,
                "Local Library Footprint",
                &format!("{mb:.1} MB ({} notebooks)", app.library.notebooks.len()),
                frac,
            );
            ui.add_space(6.0);
            if nav_row(ui, true, "Compact All Notebooks Now", "") {
                if app.saver.any_busy() {
                    app.notify("Wait for the current notebook saves to finish, then compact again");
                    return;
                }
                let rep = crate::model::archive::compact_all_notebooks();
                if rep.files_compacted == 0 {
                    app.notify("All notebooks are already at maximum compactness");
                } else {
                    let saved_kb = rep.bytes_before.saturating_sub(rep.bytes_after) as f64 / 1024.0;
                    app.notify(format!(
                        "Compacted {} notebook(s), saved {:.1} KB",
                        rep.files_compacted, saved_kb
                    ));
                }
            }
        },
    );
}

fn appearance_page(ui: &mut Ui, app: &mut NoteSysApp) {
    group(ui, "Theme", "Automatic follows the Windows app mode. Pages keep their own paper colour in every mode.", |ui| {
        row(ui, true, "Interface", |ui| {
            let mut m = app.tools.theme_mode;
            if super::nsm::button_group(ui, "settings_theme_group", &mut m, &[(0u8, "Auto"), (1, "Light"), (2, "Dark")]) {
                let want_dark = match m {
                    1 => false,
                    2 => true,
                    _ => app.os_dark,
                };
                if want_dark != is_dark() {
                    let origin = ui.ctx().pointer_interact_pos().unwrap_or_else(|| ui.min_rect().center());
                    super::magic_ui::trigger_theme_reveal(ui.ctx(), origin, want_dark);
                }
                app.tools.theme_mode = m;
                let mut a = crate::appearance::get();
                if m == 1 {
                    a.menus.background = None;
                    a.settings.background = None;
                    a.card_bg = None;
                    a.sidebar_bg = None;
                    a.home_bg = None;
                    crate::appearance::set(a);
                }
            }
        });
        row(ui, false, "Density", |ui| {
            let mut a = crate::appearance::get();
            let prev = a.density;
            if super::nsm::button_group(
                ui,
                "settings_density_picker",
                &mut a.density,
                &[
                    (crate::appearance::Density::Compact, "Compact"),
                    (crate::appearance::Density::Comfortable, "Default"),
                    (crate::appearance::Density::Spacious, "Spacious"),
                ],
            ) && a.density != prev
            {
                crate::appearance::set(a);
            }
        });
        row(ui, false, "NoteSys Icons", |ui| {
            let mut a = crate::appearance::get();
            let prev = a.icon_pack_style;
            if super::nsm::button_group(
                ui,
                "settings_notesys_icon_style",
                &mut a.icon_pack_style,
                &[
                    (crate::appearance::IconPackStyle::Outline, "Outline"),
                    (crate::appearance::IconPackStyle::Duotone, "Duotone"),
                    (crate::appearance::IconPackStyle::Soft, "Soft"),
                    (crate::appearance::IconPackStyle::Contrast, "Contrast"),
                ],
            ) && a.icon_pack_style != prev
            {
                crate::appearance::set(a);
            }
        });
    });
    group(ui, "Accent color", "Applies across buttons, switches, active sidebar pills, and selection rings.", |ui| {
        const ACCENTS: [([u8; 3], &str); 8] = [
            ([22, 125, 197], "Blue"),
            ([88, 86, 214], "Indigo"),
            ([175, 82, 222], "Purple"),
            ([255, 45, 85], "Pink"),
            ([255, 94, 58], "Coral"),
            ([255, 149, 0], "Amber"),
            ([52, 199, 89], "Green"),
            ([0, 180, 216], "Teal"),
        ];
        row(ui, true, "Presets", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                if let Some(win) = app.os_accent_cached {
                    let (r, sw) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    ui.painter().circle_filled(r.center(), 8.0, Color32::from_rgb(win[0], win[1], win[2]));
                    ui.painter().circle_stroke(r.center(), 8.0, Stroke::new(1.5_f32, text_primary()));
                    if sw.on_hover_text("Match Windows accent").clicked() {
                        app.tools.accent_color = win;
                    }
                }
                for (rgb, name) in ACCENTS {
                    let selected = app.tools.accent_color == rgb;
                    let (r, sw) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    ui.painter().circle_filled(r.center(), 8.0, col);
                    if selected {
                        ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(2.0_f32, text_primary()));
                    }
                    if sw.on_hover_text(name).clicked() {
                        app.tools.accent_color = rgb;
                    }
                }
            });
        });
        row(ui, false, "Custom color", |ui| {
            if ui.add(egui::Button::new(RichText::new("Reset").size(12.0))).clicked() {
                app.tools.accent_color = [22, 125, 197];
            }
            ui.color_edit_button_srgb(&mut app.tools.accent_color);
        });
    });
    group(ui, "App font", "Pick any font installed on this computer for the whole interface. NoteSys Sans is the default.", |ui| {
        row(ui, true, "Font", |ui| {
            let current = app.tools.ui_font.clone().unwrap_or_else(|| "NoteSys Sans (default)".to_string());
            egui::ComboBox::from_id_salt("ui_font_combo").width(260.0).selected_text(current).show_ui(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut app.font_filter).hint_text("Search fonts"));
                let filter = app.font_filter.to_lowercase();
                if ui.selectable_label(app.tools.ui_font.is_none(), "NoteSys Sans (default)").clicked() {
                    app.tools.ui_font = None;
                }
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    let fonts = super::sysfonts::list();
                    if fonts.is_empty() {
                        ui.label("Looking for installed fonts...");
                    }
                    for f in fonts.iter().filter(|f| {
                        filter.is_empty()
                            || (if filter.is_ascii() {
                                f.family
                                    .as_bytes()
                                    .windows(filter.len())
                                    .any(|w| w.eq_ignore_ascii_case(filter.as_bytes()))
                            } else {
                                f.family.to_lowercase().contains(&filter)
                            })
                    }) {
                        if ui.selectable_label(app.tools.ui_font.as_deref() == Some(f.family.as_str()), &f.family).clicked() {
                            app.tools.ui_font = Some(f.family.clone());
                        }
                    }
                });
            });
        });
    });
    group(ui, "Color vibrancy", "Makes the accent, toolbar and highlights more or less vivid. Ink colors on your pages are never changed.", |ui| {
        row(ui, false, "Vibrancy", |ui| {
            ui.add(super::widgets::LiquidSlider::new(&mut app.tools.vibrancy, 0.4..=2.0).fixed_decimals(2));
            if ui.add(egui::Button::new(RichText::new("Reset").size(12.0))).clicked() {
                app.tools.vibrancy = 1.3;
            }
        });
    });
    ui.add_space(4.0);
    ui.label(RichText::new("Dark mode darkens the app only. Pages always keep their own paper colour.").size(11.5).color(text_muted()));
    group(ui, "Display", "Reduce motion swaps slides and bounces for short fades.", |ui| {
        row(ui, true, "Reduce motion", |ui| {
            switch(ui, &mut app.tools.reduce_motion);
        });
        row(ui, false, "Low-power mode", |ui| {
            if switch(ui, &mut app.tools.low_power).changed() {
                crate::perf::set_low_power(app.tools.low_power);
                app.ink_cache.clear();
            }
        });
        row(ui, false, "Auto-upscale low-res images (Upscayl)", |ui| {
            if switch(ui, &mut app.tools.auto_upscale_images).changed() {
                crate::engine::upscayl::set_auto_upscale_enabled(app.tools.auto_upscale_images);
            }
        });
        row(ui, false, "Interface size", |ui| {
            let draft_id = egui::Id::new("settings_ui_scale_draft");
            let mut val = ui.data(|d| d.get_temp::<f32>(draft_id)).unwrap_or(app.tools.ui_scale);
            let r = ui.add(super::widgets::LiquidSlider::new(&mut val, 0.85..=1.5).fixed_decimals(2).show_value(true));
            if r.dragged() {
                ui.data_mut(|d| d.insert_temp(draft_id, val));
            } else if r.drag_stopped() || r.changed() {
                ui.data_mut(|d| d.remove::<f32>(draft_id));
                app.tools.ui_scale = val;
                let mut look = crate::appearance::get();
                look.ui_scale = val;
                crate::appearance::set(look);
            }
            for (lbl, pct) in [("85%", 0.85_f32), ("100%", 1.0), ("125%", 1.25), ("150%", 1.5)] {
                if ui.small_button(lbl).clicked() {
                    ui.data_mut(|d| d.remove::<f32>(draft_id));
                    app.tools.ui_scale = pct;
                    let mut look = crate::appearance::get();
                    look.ui_scale = pct;
                    crate::appearance::set(look);
                }
            }
        });
        let mut look_lg = crate::appearance::get();
        let mut lg_changed = false;
        row(ui, false, "Liquid Glass transparency (0% = off)", |ui| {
            ui.horizontal(|ui| {
                let mut pct = look_lg.glass_transparency.clamp(0.0, 1.0) * 100.0;
                if ui
                    .add(
                        super::widgets::LiquidSlider::new(&mut pct, 0.0..=100.0)
                            .suffix("%")
                            .fixed_decimals(0),
                    )
                    .changed()
                {
                    look_lg.glass_transparency = (pct / 100.0).clamp(0.0, 1.0);
                    look_lg.liquid_glass_enabled = look_lg.glass_transparency > 0.005;
                    lg_changed = true;
                }
            });
        });
        if look_lg.glass_transparency > 0.005 {
            row(ui, false, "Glass processing", |ui| {
                use crate::appearance::GlassProcessing as GP;
                let mut mode = look_lg.glass_processing;
                if super::nsm::button_group(
                    ui,
                    "settings_glass_processing",
                    &mut mode,
                    &[(GP::Clear, "Clear"), (GP::Blur, "Blur")],
                ) {
                    look_lg.glass_processing = mode;
                    lg_changed = true;
                }
            });
            row(ui, false, "Dynamic light/dark switching", |ui| {
                if switch(ui, &mut look_lg.glass_dynamic_switching)
                    .on_hover_text("When off, Liquid Glass strictly follows the system/app theme.")
                    .changed()
                {
                    lg_changed = true;
                }
            });
        }
        if lg_changed {
            crate::appearance::set(look_lg);
        }
    });
    ui.add_space(8.0);
    egui::CollapsingHeader::new(RichText::new("Look & Feel").size(14.0).family(semibold_family()))
        .id_salt("appearance_inline_look")
        .default_open(false)
        .show(ui, |ui| {
            super::look_page::page(ui, app);
        });
    ui.add_space(4.0);
    egui::CollapsingHeader::new(RichText::new("Splash Screen").size(14.0).family(semibold_family()))
        .id_salt("appearance_inline_splash")
        .default_open(false)
        .show(ui, |ui| {
            super::look_page::splash_page(ui, app);
        });
}

/// A live preview: a deliberately shaky line, drawn raw (grey) and through the chosen feel (ink).
fn feel_preview(ui: &mut Ui, feel: crate::engine::smoothing_core::WritingFeel, stab: f32) {
    use crate::engine::smoothing_core::{FeelState, feel_step};
    use crate::model::ink::StrokeSample;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 84.0), Sense::hover());
    ui.painter().rect_filled(rect.shrink2(Vec2::new(0.0, 6.0)), 10.0, super::theme::fill_soft());
    let n = 90;
    let w = rect.width() - 32.0;
    let raw: Vec<StrokeSample> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            let jitter = (((i * 7919) % 13) as f32 - 6.0) * 0.55 + (((i * 104729) % 7) as f32 - 3.0) * 0.4;
            StrokeSample { x: t * 100.0, y: 18.0 + (t * std::f32::consts::TAU * 1.5).sin() * 8.0 + jitter, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 * 8 }
        })
        .collect();
    let mut out = vec![raw[0]];
    let mut st = FeelState::default();
    for r in raw.iter().skip(1) {
        let last = *out.last().unwrap_or(r);
        out.push(feel_step(feel, &mut st, &last, r, stab));
    }
    let to = |s: &StrokeSample| Pos2::new(rect.left() + 16.0 + s.x / 100.0 * w, rect.top() + 14.0 + s.y * 1.6);
    ui.painter().add(egui::Shape::line(raw.iter().map(to).collect(), Stroke::new(1.0_f32, text_muted().gamma_multiply(0.7))));
    ui.painter().add(egui::Shape::line(out.iter().map(to).collect(), Stroke::new(2.2_f32, accent_color())));
}

fn stylus_page(ui: &mut Ui, app: &mut NoteSysApp) {
    group(ui, "Pen", "When on, only the stylus (or mouse) writes. Fingers scroll and pinch-zoom.", |ui| {
        row(ui, true, "Stylus only", |ui| {
            switch(ui, &mut app.tools.strict_palm_rejection);
        });
        row(ui, false, "Single finger panning", |ui| {
            switch(ui, &mut app.tools.finger_pans);
        });
        row(ui, false, "Pressure sensitivity", |ui| {
            switch(ui, &mut app.tools.pressure_enabled);
        });
        row(ui, false, "Pressure curve", |ui| {
            let mut c = app.tools.pressure_curve;
            use crate::engine::input::PressureCurve as P;
            if super::nsm::button_group(ui, "set_pressure_curve", &mut c, &[(P::Linear, "Linear"), (P::Soft, "Soft"), (P::Firm, "Firm"), (P::Exponential, "Wide"), (P::Custom, "Custom")]) {
                app.tools.pressure_curve = c;
            }
        });
    });
    group(ui, "Writing feel", "How the pen's movement is smoothed while you write. The preview shows each feel on the same shaky line.", |ui| {
        row(ui, true, "Feel", |ui| {
            let mut f = app.tools.writing_feel;
            use crate::engine::smoothing_core::WritingFeel as F;
            if super::nsm::button_group(ui, "set_writing_feel", &mut f, &[(F::Balanced, "Balanced"), (F::ArithmeticMean, "Mean"), (F::SpringMass, "Spring"), (F::CubicSpline, "Spline"), (F::MidpointBezier, "Midpoint"), (F::Direct, "Direct")]) {
                app.tools.writing_feel = f;
                crate::engine::smoothing_core::set_midpoint_bezier_mode(f == F::MidpointBezier);
                crate::engine::smoothing::stroke_cache_clear();
            }
        });
        feel_preview(ui, app.tools.writing_feel, app.tools.pen_stabilization);
    });
    group(ui, "Palm rejection", "Touches that land while the stylus writes or hovers are ignored. Higher sensitivity ignores them for longer and needs a bigger swipe before a finger scrolls.", |ui| {
        row(ui, true, "Sensitivity", |ui| {
            let mut sens = app.tools.palm_sensitivity.min(2) as f32;
            let labels = ["Low", "Medium", "High"];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(super::widgets::LiquidSlider::new(&mut sens, 0.0..=2.0).fixed_decimals(0).show_value(false).width(140.0)).changed() {
                    app.tools.palm_sensitivity = (sens.round() as u8).min(2);
                }
                ui.label(RichText::new(labels[app.tools.palm_sensitivity.min(2) as usize]).size(12.5).family(semibold_family()).color(text_primary()));
            });
        });
    });
    group(ui, "Gestures", "", |ui| {
        row(ui, true, "Two-finger tap undoes, three-finger tap redoes", |ui| {
            switch(ui, &mut app.tools.tap_gestures);
        });
    });
    ui.add_space(6.0);
    let cal_status = if app.pen.native_seen { "AES 2.0 Calibration & Telemetry (Pen detected)" } else { "AES 2.0 Calibration & Telemetry" };
    egui::CollapsingHeader::new(RichText::new(cal_status).size(14.0).family(semibold_family()))
        .id_salt("stylus_inline_calibration")
        .default_open(false)
        .show(ui, |ui| {
            super::calibration::page(ui, app);
        });
}

fn sensitivity_page(ui: &mut Ui, app: &mut NoteSysApp) {
    group(ui, "", "Low suits a steady hand; High is for resting your whole palm while you write.", |ui| {
        for (i, name) in ["Low", "Medium", "High"].iter().enumerate() {
            if check_row(ui, i == 0, name, app.tools.palm_sensitivity == i as u8) {
                app.tools.palm_sensitivity = i as u8;
            }
        }
    });
}

fn editing_page(ui: &mut Ui, app: &mut NoteSysApp) {
    group(ui, "Document Editing", "", |ui| {
        row(ui, true, "Pull to Add Page", |ui| {
            switch(ui, &mut app.tools.pull_to_add_page);
        });
        row(ui, false, "Show Page Number", |ui| {
            switch(ui, &mut app.tools.show_page_number);
        });
        row(ui, false, "Default Scrolling Direction", |ui| {
            let mut horiz = app.tools.default_scroll_horizontal;
            if super::nsm::button_group(ui, "set_scroll_dir", &mut horiz, &[(false, "Vertical"), (true, "Horizontal")]) {
                app.tools.default_scroll_horizontal = horiz;
            }
        });
        row(ui, false, "Show Hover Preview", |ui| {
            switch(ui, &mut app.tools.show_hover_preview);
        });
        row(ui, false, "Math Assist: answer after =", |ui| {
            switch(ui, &mut app.tools.math_inline);
        });
        row(ui, false, "Ink smoothing", |ui| {
            let mut l = app.tools.ink_smoothing;
            if super::nsm::button_group(ui, "set_ink_smooth", &mut l, &[(SmoothLevel::None, "Off"), (SmoothLevel::Subtle, "Low"), (SmoothLevel::Medium, "Med"), (SmoothLevel::High, "High")]) {
                app.tools.ink_smoothing = l;
            }
        });
    });
    group(ui, "Toolbar", "", |ui| {
        row(ui, true, "Undo and Redo Position", |ui| {
            let mut right = app.tools.undo_redo_right;
            if super::nsm::button_group(ui, "set_undo_pos", &mut right, &[(false, "Left"), (true, "Right")]) {
                app.tools.undo_redo_right = right;
            }
        });
        row(ui, false, "Sidebar Position", |ui| {
            let mut right = app.sidebar_right;
            if super::nsm::button_group(ui, "set_sidebar_pos", &mut right, &[(false, "Left"), (true, "Right")]) {
                app.sidebar_right = right;
            }
        });
    });
    group(ui, "Zoom Window & Opening", "When activated, documents always open as new tabs.", |ui| {
        row(ui, true, "Zoom Window Auto Advance", |ui| {
            switch(ui, &mut app.tools.zoom_auto_advance);
        });
        row(ui, false, "Automatically Open New Imported Documents", |ui| {
            switch(ui, &mut app.tools.auto_open_imported);
        });
        row(ui, false, "Open Documents as New Tabs", |ui| {
            switch(ui, &mut app.tools.open_docs_as_tabs);
        });
    });
    group(ui, "Autocorrect & Voice Dictation", "100% local sentence-cached SymSpell + Soundex proofreading and Handy speech-to-text dictation.", |ui| {
        let mut opts = crate::engine::autocorrect::global_options();
        let before = opts;
        row(ui, true, "Real-time Autocorrect", |ui| {
            switch(ui, &mut opts.enabled);
        });
        row(ui, false, "English Variant", |ui| {
            super::nsm::button_group(
                ui,
                "set_ac_variant",
                &mut opts.variant,
                &[
                    (crate::engine::autocorrect::EnglishVariant::Us, "US"),
                    (crate::engine::autocorrect::EnglishVariant::Uk, "UK"),
                ],
            );
        });
        row(ui, false, "Correction Level", |ui| {
            super::nsm::button_group(
                ui,
                "set_ac_level",
                &mut opts.level,
                &[
                    (crate::engine::autocorrect::CheckLevel::Light, "Light"),
                    (crate::engine::autocorrect::CheckLevel::Standard, "Standard"),
                    (crate::engine::autocorrect::CheckLevel::Thorough, "Thorough"),
                ],
            );
        });
        row(ui, false, "Casual Mode (keep lowercase)", |ui| {
            switch(ui, &mut opts.casual);
        });
        if opts != before {
            crate::engine::autocorrect::set_global_options(opts);
        }
        let mut fillers = crate::engine::stt::dictation_remove_fillers();
        row(ui, false, "Dictation: Remove Filler Words", |ui| {
            if switch(ui, &mut fillers).changed() {
                crate::engine::stt::set_dictation_remove_fillers(fillers);
            }
        });
        row(ui, false, "Dictation: Custom Vocabulary", |ui| {
            let cw_id = egui::Id::new("set_stt_custom_words_buf");
            let mut buf = ui.ctx().data(|d| d.get_temp::<String>(cw_id)).unwrap_or_else(|| {
                crate::engine::stt::dictation_custom_words().join(", ")
            });
            let resp = ui.add(
                egui::TextEdit::singleline(&mut buf)
                    .hint_text("NoteSys, Notesy, Matura...")
                    .desired_width(180.0),
            );
            if resp.changed() {
                let words: Vec<String> = buf
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                crate::engine::stt::set_dictation_custom_words(words);
            }
            ui.ctx().data_mut(|d| d.insert_temp(cw_id, buf));
        });
        row(ui, false, "Voice Dictation (Ctrl+Shift+M)", |ui| {
            let active = app.stt.is_active();
            if super::nsm::button(
                ui,
                "set_toggle_dictation",
                Some(IconKind::Mic),
                if active { "Stop Dictation" } else { "Start Dictation" },
                if active { super::nsm::ButtonVariant::Danger } else { super::nsm::ButtonVariant::Secondary },
                28.0,
            )
            .clicked()
            {
                app.toggle_dictation();
            }
        });
        let hist = crate::engine::stt::recent_dictation_history();
        if !hist.is_empty() {
            row(ui, false, "Recent Dictations", |ui| {
                if super::widgets::tool_chip(ui, "Clear History", false).clicked() {
                    crate::engine::stt::clear_dictation_history();
                }
            });
            for entry in hist.iter().take(4) {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.label(RichText::new(&entry.timestamp).size(11.0).family(super::theme::mono_family()).color(text_muted()));
                    ui.add(egui::Label::new(RichText::new(&entry.text).size(12.0).color(text_secondary())).truncate());
                    if super::widgets::tool_chip(ui, "Copy", false).clicked() {
                        ui.ctx().copy_text(entry.text.clone());
                        app.notify("Copied dictated snippet");
                    }
                });
            }
        }
    });
    group(ui, "Gestures & shape snapping", "", |ui| {
        row(ui, true, "Draw & hold to snap shapes", |ui| {
            switch(ui, &mut app.tools.draw_and_hold);
        });
        row(ui, false, "Hold delay", |ui| {
            let mut ms = app.tools.hold_snap_ms as f32;
            if ui.add(super::widgets::LiquidSlider::new(&mut ms, 250.0..=900.0).suffix(" ms").fixed_decimals(0)).changed() {
                app.tools.hold_snap_ms = ms as u64;
            }
        });
        row(ui, false, "Circle to lasso", |ui| {
            switch(ui, &mut app.tools.circle_to_lasso);
        });
    });
    #[cfg(debug_assertions)]
    group(ui, "Developer", "Debug builds only: fills the library with worst-case data (break-ui).", |ui| {
        row(ui, true, "Worst-case library data", |ui| {
            switch(ui, &mut app.lib_stress);
        });
    });
}

fn backup_page(ui: &mut Ui, app: &mut NoteSysApp) {
    group(ui, "Library", "One ZIP with every notebook and folder.", |ui| {
        row_icon(ui, true, Some(IconKind::Export), "Back up library", |ui| {
            if action_button(ui, Some(IconKind::Export), "Back up\u{2026}", false).clicked() {
                app.backup_library_dialog();
            }
        });
        row_icon(ui, false, Some(IconKind::Import), "Restore from backup", |ui| {
            if action_button(ui, Some(IconKind::Import), "Restore\u{2026}", false).clicked() {
                app.restore_library_dialog();
            }
        });
    });
    group(ui, "Automatic backup", "Keeps a daily ZIP of saved changes in your chosen folder. A synced folder can store the backup on another device.", |ui| {
        row_icon(ui, true, Some(IconKind::Folder), "Destination", |ui| {
            if action_button(ui, Some(IconKind::Folder), "Choose folder\u{2026}", false).clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                app.set_backup_folder(Some(path));
            }
        });
        if let Some(folder) = app.backup_folder.clone() {
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new(folder.display().to_string()).size(FONT_SUBTITLE).color(text_secondary())).wrap());
            ui.add_space(10.0);
            if action_button_colored(ui, Some(IconKind::Close), "Turn off automatic backup", false, false).clicked() {
                app.set_backup_folder(None);
            }
            ui.add_space(10.0);
        }
    });
    group(ui, "Workspaces", "", |ui| {
        let names = app.library.workspaces.clone();
        for (i, n) in names.iter().enumerate() {
            row(ui, i == 0, n, |ui| {
                if *n == app.library.active_workspace {
                    let (cr, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    super::svg_icons::paint_named(ui.painter(), cr, "check", accent_color());
                }
            });
        }
        row(ui, names.is_empty(), "New workspace", |ui| {
            if action_button(ui, Some(IconKind::Plus), "Add", true).clicked() && !app.new_workspace_name.trim().is_empty() {
                let name = app.new_workspace_name.trim().to_string();
                if !app.library.workspaces.contains(&name) {
                    app.library.workspaces.push(name);
                    app.persist_library();
                }
                app.new_workspace_name.clear();
            }
            ui.add_space(8.0);
            ui.add(egui::TextEdit::singleline(&mut app.new_workspace_name).hint_text("Name").desired_width(130.0));
        });
    });
}
