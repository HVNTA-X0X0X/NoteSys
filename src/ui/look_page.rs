//! Settings > Appearance > Look & feel, and Splash screen: every option of `crate::appearance`.

use egui::{Color32, RichText, Ui};

use super::theme::*;
use super::widgets::{group, row, segmented, switch};
use crate::appearance::{self as ap, Appearance};

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn colour_edit(ui: &mut Ui, c: &mut [u8; 3]) -> bool {
    ui.color_edit_button_srgb(c).changed()
}

/// An optional colour: a switch for "use my own", then the picker.
fn optional_colour(ui: &mut Ui, value: &mut Option<[u8; 3]>, default: [u8; 3]) -> bool {
    let mut changed = false;
    let mut on = value.is_some();
    if switch(ui, &mut on).changed() {
        *value = if on { Some(value.unwrap_or(default)) } else { None };
        changed = true;
    }
    if let Some(c) = value {
        changed |= colour_edit(ui, c);
    }
    changed
}

fn slider_row(ui: &mut Ui, first: bool, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, suffix: &str, scale: f32) -> bool {
    row(ui, first, label, |ui| {
        ui.horizontal(|ui| {
            let mut shown = *value * scale;
            let r = ui.add(
                super::widgets::LiquidSlider::new(&mut shown, range.start() * scale..=range.end() * scale)
                    .suffix(suffix)
                    .fixed_decimals(if scale == 100.0 { 0 } else { 1 }),
            );
            if r.changed() {
                *value = shown / scale;
            }
            r.changed()
        })
        .inner
    })
}

fn surface_options(ui: &mut Ui, title: &str, look: &mut ap::SurfaceLook, default_color: [u8; 3]) {
    ui.push_id(title, |ui| {
        group(ui, title, "", |ui| {
            row(ui, true, "Background", |ui| {
                optional_colour(ui, &mut look.background, default_color);
            });
            row(ui, false, "Accent", |ui| {
                let accent = accent_color();
                optional_colour(ui, &mut look.accent, [accent.r(), accent.g(), accent.b()]);
            });
            row(ui, false, "Corners", |ui| {
                segmented(ui, &mut look.corners, &[
                    (None, "App"), (Some(ap::Corners::Sharp), "Sharp"),
                    (Some(ap::Corners::Soft), "Soft"), (Some(ap::Corners::Pill), "Round"),
                ]);
            });
            row(ui, false, "Spacing", |ui| {
                segmented(ui, &mut look.density, &[
                    (None, "App"), (Some(ap::Density::Compact), "Compact"),
                    (Some(ap::Density::Comfortable), "Standard"), (Some(ap::Density::Spacious), "Spacious"),
                ]);
            });
            row(ui, false, "Use app appearance", |ui| {
                if ui.add_enabled(*look != ap::SurfaceLook::default(), egui::Button::new("Reset")).clicked() {
                    *look = ap::SurfaceLook::default();
                }
            });
        });
    });
}

/// Settings > Appearance > Look & feel.
pub fn page(ui: &mut Ui, app: &mut crate::ui::state::NoteSysApp) {
    let mut a = ap::get();
    let before = a.clone();

    group(ui, "Colour", "The accent colour and light / dark are under Appearance. These change the bars and surfaces.", |ui| {
        row(ui, true, "Toolbar", |ui| segmented(ui, &mut a.toolbar, &[(ap::BarStyle::Navy, "Navy"), (ap::BarStyle::Accent, "Accent"), (ap::BarStyle::White, "White"), (ap::BarStyle::Black, "Black")]));
        row(ui, false, "Tab bar", |ui| segmented(ui, &mut a.tab_bar, &[(ap::BarStyle::Navy, "Navy"), (ap::BarStyle::Accent, "Accent"), (ap::BarStyle::White, "White"), (ap::BarStyle::Black, "Black")]));
        row(ui, false, "Dark mode", |ui| segmented(ui, &mut a.dark_flavour, &[(ap::DarkFlavour::Amoled, "AMOLED"), (ap::DarkFlavour::Soft, "Graphite"), (ap::DarkFlavour::Midnight, "Midnight"), (ap::DarkFlavour::HighContrast, "High Contrast")]));
        row(ui, false, "Behind the page", |ui| {
            optional_colour(ui, &mut a.canvas_backdrop, [236, 236, 240]);
        });
        row(ui, false, "Dark at night", |ui| {
            switch(ui, &mut a.schedule);
        });
        if a.schedule {
            row(ui, false, "From / until", |ui| {
                ui.add(egui::DragValue::new(&mut a.dark_to_hour).range(0..=23).suffix(":00"));
                ui.label("until");
                ui.add(egui::DragValue::new(&mut a.dark_from_hour).range(0..=23).suffix(":00"));
                ui.label("dark from");
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(60));
        }
    });

    let menu = super::surfaces::default_surface_fill(super::theme::app_is_dark());
    let default_surface = [menu.r(), menu.g(), menu.b()];
    surface_options(ui, "Menus & Popovers", &mut a.menus, default_surface);
    surface_options(ui, "Settings & Tool Panels", &mut a.settings, default_surface);

    group(ui, "Layout", "Density changes spacing and control height together.", |ui| {
        row(ui, true, "Density", |ui| segmented(ui, &mut a.density, &[(ap::Density::Compact, "Compact"), (ap::Density::Comfortable, "Comfortable"), (ap::Density::Spacious, "Spacious")]));
        row(ui, false, "Left-handed", |ui| {
            switch(ui, &mut a.left_handed);
        });
    });

    group(ui, "Homescreen & Surfaces", "Customise the homescreen colours, card surfaces, grid layout, and Notesy companion across the entire app.", |ui| {
        row(ui, true, "Homescreen background", |ui| {
            optional_colour(ui, &mut a.home_bg, if is_dark() { [18, 18, 22] } else { [248, 248, 252] });
        });
        row(ui, false, "Sidebar background", |ui| {
            optional_colour(ui, &mut a.sidebar_bg, if is_dark() { [14, 14, 18] } else { [242, 242, 247] });
        });
        row(ui, false, "Cards", |ui| {
            optional_colour(ui, &mut a.card_bg, if is_dark() { [28, 28, 32] } else { [255, 255, 255] });
        });
        row(ui, false, "Homescreen card size", |ui| {
            segmented(
                ui,
                &mut a.home_grid,
                &[
                    (ap::HomeGridDensity::Compact, "Compact"),
                    (ap::HomeGridDensity::Standard, "Standard"),
                    (ap::HomeGridDensity::Large, "Large"),
                ],
            )
        });
        row(ui, false, "Grid columns", |ui| {
            segmented(
                ui,
                &mut a.home_columns,
                &[(0, "Auto"), (3, "3"), (4, "4"), (5, "5"), (6, "6")],
            )
        });
        row(ui, false, "Show Notesy mascot", |ui| {
            switch(ui, &mut a.show_notesy_mascot);
        });
    });

    group(ui, "Shape and icons", "Customize corner geometry and icon stroke styling.", |ui| {
        row(ui, true, "Corners", |ui| segmented(ui, &mut a.corners, &[(ap::Corners::Sharp, "Sharp"), (ap::Corners::Soft, "Soft"), (ap::Corners::Pill, "Round")]));
        row(ui, false, "NoteSys icons", |ui| segmented(ui, &mut a.icon_pack_style, &[
            (ap::IconPackStyle::Outline, "Outline"),
            (ap::IconPackStyle::Duotone, "Duotone"),
            (ap::IconPackStyle::Soft, "Soft"),
            (ap::IconPackStyle::Contrast, "Contrast"),
        ]));
        row(ui, false, "Legacy corner style", |ui| segmented(ui, &mut a.icon_shape, &[(ap::IconShape::Sharp, "Sharp"), (ap::IconShape::Soft, "Rounded")]));
        row(ui, false, "Icon weight", |ui| segmented(ui, &mut a.icon_weight, &[(ap::IconWeight::Light, "Light"), (ap::IconWeight::Regular, "Regular"), (ap::IconWeight::Bold, "Bold")]));
    });

    group(ui, "Motion and feedback", "Reduced: no slides or bounces, only short fades. Off: everything snaps. The Windows animation setting is always respected.", |ui| {
        row(ui, true, "Animations", |ui| segmented(ui, &mut a.motion, &[(ap::MotionLevel::Full, "Full"), (ap::MotionLevel::Reduced, "Reduced"), (ap::MotionLevel::Off, "Off")]));
        slider_row(ui, false, "Speed", &mut a.motion_time_scale, 0.5..=1.5, "\u{d7}", 1.0);
        row(ui, false, "Save indicator on tabs", |ui| {
            switch(ui, &mut a.save_orb);
        });
        if a.save_orb {
            slider_row(ui, false, "Keep the green check for", &mut a.check_seconds, 0.5..=6.0, " s", 1.0);
        }
    });

    if a.liquid_glass_enabled {
        group(ui, "Liquid Glass Material", "Optical refraction style for glass surfaces.", |ui| {
            row(ui, true, "Glass look", |ui| {
                segmented(
                    ui,
                    &mut a.liquid_glass_look,
                    &[
                        (ap::LiquidGlassLook::FrostVeil, "Frost Veil"),
                        (ap::LiquidGlassLook::ClearCrystal, "Clear Crystal"),
                        (ap::LiquidGlassLook::DeepDome, "Deep Dome"),
                        (ap::LiquidGlassLook::PrismWarp, "Prism Warp"),
                    ],
                );
            });
        });
    }

    saved_looks(ui, app, &mut a);

    if a != before {
        ap::set(a);
    }
}

/// Named looks, export / import, reset.
fn saved_looks(ui: &mut Ui, app: &mut crate::ui::state::NoteSysApp, a: &mut Appearance) {
    let dir = ap::dir();
    let id = egui::Id::new("looks_state");
    let mut looks: ap::Looks = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| ap::Looks::load(&dir));
    let mut name: String = ui.data(|d| d.get_temp(id.with("name"))).unwrap_or_default();
    let mut dirty = false;
    group(ui, "Saved looks", "Keep a look for studying, meetings or drawing, and switch with one click. A look is everything on this page and the splash screen.", |ui| {
        row(ui, true, "Save this look as", |ui| {
            if ui.add_enabled(!name.trim().is_empty(), egui::Button::new("Save")).clicked() {
                looks.put(&name, a.clone());
                name.clear();
                dirty = true;
            }
            ui.add(egui::TextEdit::singleline(&mut name).desired_width(204.0).hint_text("Study, Meeting, Drawing\u{2026}"));
        });
        let items: Vec<String> = looks.items.iter().map(|(n, _)| n.clone()).collect();
        for n in items {
            row(ui, false, &n, |ui| {
                if super::nsm::button(ui, ("look_del", &n), None, "Delete", super::nsm::ButtonVariant::Danger, 26.0).clicked() {
                    looks.remove(&n);
                    dirty = true;
                }
                if super::nsm::button(ui, ("look_use", &n), None, "Apply", super::nsm::ButtonVariant::Secondary, 26.0).clicked()
                    && let Some(l) = looks.get(&n)
                {
                    *a = l;
                    app.notify(format!("Look \u{201c}{n}\u{201d} applied \u{2713}"));
                }
            });
        }
        row(ui, false, "Share", |ui| {
            if super::nsm::button(ui, "look_import", Some(super::icons::IconKind::Import), "Import", super::nsm::ButtonVariant::Secondary, 26.0).clicked()
                && let Some(p) = rfd::FileDialog::new().add_filter("NoteSys look", &["json"]).pick_file()
            {
                match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| Appearance::from_json(&t)) {
                    Ok(l) => {
                        *a = l;
                        app.notify("Look imported \u{2713}");
                    }
                    Err(e) => app.notify(format!("Could not import: {e}")),
                }
            }
            if super::nsm::button(ui, "look_export", Some(super::icons::IconKind::Export), "Export", super::nsm::ButtonVariant::Secondary, 26.0).clicked()
                && let Some(p) = rfd::FileDialog::new().set_file_name("my-look.json").save_file()
            {
                match std::fs::write(&p, a.to_json()) {
                    Ok(()) => app.notify("Look exported \u{2713}"),
                    Err(e) => app.notify(format!("Could not export: {e}")),
                }
            }
        });
        row(ui, false, "Everything", |ui| {
            if super::nsm::hold_button(
                ui,
                egui::Id::new("look_hold_reset"),
                "Hold to reset look",
                super::theme::token_color(super::theme::design_palette().danger),
            ) {
                *a = Appearance::default();
                app.notify("Reset to default NoteSys look");
            }
        });
    });
    ui.add_space(8.0);
    egui::CollapsingHeader::new("NSM UI Live Component Studio")
        .id_salt("nsminimal_live_gallery")
        .default_open(false)
        .show(ui, |ui| {
            show_nsminimal_gallery(ui);
        });
    if dirty {
        let _ = looks.save(&dir);
    }
    ui.data_mut(|d| {
        d.insert_temp(id, looks);
        d.insert_temp(id.with("name"), name);
    });
}

/// Live miniature preview of the launch splash card inside Settings > Splash screen.
fn splash_mini_preview(ui: &mut Ui, s: &ap::SplashLook) {
    let w = ui.available_width().min(420.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 168.0), egui::Sense::hover());
    let card = egui::Rect::from_center_size(rect.center(), egui::vec2(w.min(280.0), 152.0));
    let rad = (s.corner * 0.35).min(30.0);
    let top = rgb(s.background);
    let bottom = rgb(s.background_foot.unwrap_or(s.background));
    let accent = s.accent.map(rgb).unwrap_or_else(accent_color);
    let title_col = rgb(s.title_color);
    let p = ui.painter();
    p.rect_filled(card, rad, top);
    if bottom != top {
        let mut mesh = egui::Mesh::default();
        let r = card;
        mesh.colored_vertex(r.left_top(), top);
        mesh.colored_vertex(r.right_top(), top);
        mesh.colored_vertex(r.right_bottom(), bottom);
        mesh.colored_vertex(r.left_bottom(), bottom);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.with_clip_rect(card).add(mesh);
    }
    p.rect_stroke(card, rad, egui::Stroke::new(1.2_f32, accent.gamma_multiply(0.6)), egui::StrokeKind::Inside);
    if s.show_glow {
        p.circle_filled(egui::Pos2::new(card.center().x, card.center().y - 26.0), 32.0, accent.gamma_multiply(0.28));
    }
    crate::brand::paint_emblem(p, egui::Rect::from_center_size(egui::Pos2::new(card.center().x, card.center().y - 26.0), egui::vec2(46.0, 46.0)));
    if !s.title.is_empty() {
        p.text(
            egui::Pos2::new(card.center().x, card.center().y + 16.0),
            egui::Align2::CENTER_CENTER,
            &s.title,
            egui::FontId::new(17.0, super::theme::semibold_family()),
            title_col,
        );
    }
    if !s.tagline.is_empty() {
        p.text(
            egui::Pos2::new(card.center().x, card.center().y + 34.0),
            egui::Align2::CENTER_CENTER,
            &s.tagline,
            egui::FontId::proportional(10.0),
            title_col.gamma_multiply(0.7),
        );
    }
    if s.show_progress {
        let bar = egui::Rect::from_center_size(egui::Pos2::new(card.center().x, card.center().y + 50.0), egui::vec2(72.0, 3.0));
        p.rect_filled(bar, 2.0, title_col.gamma_multiply(0.22));
        p.rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * 0.65, 3.0)), 2.0, accent);
    }
    if s.show_version {
        p.text(
            egui::Pos2::new(card.center().x, card.bottom() - 10.0),
            egui::Align2::CENTER_CENTER,
            crate::brand::APP_VERSION,
            egui::FontId::proportional(9.0),
            title_col.gamma_multiply(0.55),
        );
    }
}

/// Settings > Appearance > Splash screen.
pub fn splash_page(ui: &mut Ui, app: &mut crate::ui::state::NoteSysApp) {
    let mut a = ap::get();
    let before = a.clone();
    let s = &mut a.splash;

    splash_mini_preview(ui, s);

    group(ui, "", "", |ui| {
        row(ui, true, "Preview", |ui| {
            if super::widgets::action_button(ui, Some(super::icons::IconKind::Present), "Play Splash", true).clicked() {
                app.settings_open = false;
                app.started = std::time::Instant::now();
            }
        });
        row(ui, false, "Style", |ui| segmented(ui, &mut s.style, &[(ap::SplashStyle::Morph, "Grow"), (ap::SplashStyle::Fade, "Fade"), (ap::SplashStyle::None, "None")]));
        row(ui, false, "Speed", |ui| segmented(ui, &mut s.timing, &[(ap::SplashTiming::Snappy, "Snappy"), (ap::SplashTiming::Default, "Default"), (ap::SplashTiming::Slow, "Slow")]));
    });

    group(ui, "Presets", "Start from one and change what you like.", |ui| {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for n in ap::SplashLook::PRESETS {
                if super::widgets::action_button(ui, None, n, false).clicked()
                    && let Some(p) = ap::SplashLook::preset(n)
                {
                    let (style, timing) = (s.style, s.timing);
                    *s = ap::SplashLook { style, timing, ..p };
                }
            }
        });
        ui.add_space(8.0);
    });

    group(ui, "Colours", "", |ui| {
        row(ui, true, "Background", |ui| {
            colour_edit(ui, &mut s.background);
        });
        row(ui, false, "Gradient to", |ui| {
            optional_colour(ui, &mut s.background_foot, [20, 24, 48]);
        });
        row(ui, false, "Accent (glow, edge, bar)", |ui| {
            optional_colour(ui, &mut s.accent, [10, 132, 255]);
            if s.accent.is_none() {
                ui.label(RichText::new("follows the app accent").size(12.0).color(text_muted()));
            }
        });
        row(ui, false, "Text", |ui| {
            colour_edit(ui, &mut s.title_color);
        });
    });

    group(ui, "Text and icon", "A long line is shortened to fit the card.", |ui| {
        row(ui, true, "Title", |ui| {
            ui.add(egui::TextEdit::singleline(&mut s.title).desired_width(220.0).char_limit(40));
        });
        row(ui, false, "Tagline", |ui| {
            ui.add(egui::TextEdit::singleline(&mut s.tagline).desired_width(220.0).char_limit(80));
        });
        row(ui, false, "Show the version", |ui| {
            switch(ui, &mut s.show_version);
        });
        row(ui, false, "Show the progress bar", |ui| {
            switch(ui, &mut s.show_progress);
        });
        row(ui, false, "Glow behind the icon", |ui| {
            switch(ui, &mut s.show_glow);
        });
        row(ui, false, "Icon lands in the title bar", |ui| {
            switch(ui, &mut s.icon_to_title_bar);
        });
        slider_row(ui, false, "Card corners", &mut s.corner, 0.0..=90.0, " pt", 1.0);
    });

    group(ui, "", "", |ui| {
        row(ui, true, "Splash only", |ui| {
            if super::nsm::button(ui, "splash_reset", None, "Reset splash", super::nsm::ButtonVariant::Ghost, 26.0).clicked() {
                *s = ap::SplashLook::default();
            }
        });
    });
    let _ = rgb;

    if a != before {
        ap::set(a);
    }

    // Kokonut Unsaved-Changes Bar connected to real Appearance session baseline
    let base_id = egui::Id::new("look_page_session_baseline");
    let baseline = ui.ctx().data_mut(|d| {
        if let Some(b) = d.get_temp::<Appearance>(base_id) {
            b
        } else {
            d.insert_temp(base_id, before.clone());
            before.clone()
        }
    });
    let current = ap::get();
    let changed_fields = usize::from(current != baseline);
    if let Some(save) = super::nsm::unsaved_bar(ui, "look_unsaved_bar", changed_fields) {
        if save {
            ui.ctx().data_mut(|d| d.insert_temp(base_id, current));
            app.notify("Appearance saved");
        } else {
            ap::set(baseline);
            app.notify("Reverted appearance changes");
        }
    }
}


/// Live interactive component gallery rendering the actual Rust NSM UI primitives used in NoteSys.
fn show_nsminimal_gallery(ui: &mut Ui) {
    use super::icons::IconKind;
    use super::nsm;
    use notesys_design_system::nsm::{ButtonSize, ControlStatus, FieldValidity};

    let gid = egui::Id::new("nsm_gallery_state");
    let mut seg_val = ui.ctx().data(|d| d.get_temp::<u8>(gid.with("seg"))).unwrap_or(0);
    let mut slosh_val = ui.ctx().data(|d| d.get_temp::<f32>(gid.with("slosh"))).unwrap_or(0.62);
    let mut dock_sel = ui.ctx().data(|d| d.get_temp::<usize>(gid.with("dock"))).unwrap_or(0);
    let mut sample_field = ui
        .ctx()
        .data(|d| d.get_temp::<String>(gid.with("field")))
        .unwrap_or_else(|| "Physics Lecture 04".to_owned());
    let mut unsaved = ui.ctx().data(|d| d.get_temp::<usize>(gid.with("unsaved"))).unwrap_or(2);

    nsm::card(ui, Some("Interactive Primitives"), Some("Every control below runs on live Rust tokens and springs."), |ui| {
        let _ = nsm::breadcrumb(ui, &["Library", "Physics", "Thermodynamics"]);
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let _ = nsm::button(ui, "gal_pri", Some(IconKind::Check), "Primary", nsm::ButtonVariant::Primary, 32.0);
            let _ = nsm::button(ui, "gal_sec", Some(IconKind::Pen), "Secondary", nsm::ButtonVariant::Secondary, 32.0);
            let _ = nsm::button(ui, "gal_gh", None, "Ghost", nsm::ButtonVariant::Ghost, 32.0);
            let _ = nsm::icon_button(ui, "gal_ic", IconKind::Sparkles, true, ButtonSize::Md, "Active icon button");
            nsm::status_badge(ui, ControlStatus::Success, "Synced");
            nsm::status_badge(ui, ControlStatus::Loading, "Indexing");
        });
        ui.add_space(8.0);

        nsm::button_group(ui, "gal_grp", &mut seg_val, &[(0u8, "Compact"), (1, "Default"), (2, "Spacious")]);
        ui.add_space(8.0);

        nsm::field(
            ui,
            "Notebook title",
            Some("Used for archive metadata and local search"),
            if sample_field.trim().is_empty() {
                FieldValidity::Invalid
            } else {
                FieldValidity::Valid
            },
            if sample_field.trim().is_empty() {
                Some("Enter a title before saving.")
            } else {
                None
            },
            |ui| {
                ui.add(egui::TextEdit::singleline(&mut sample_field).frame(false).desired_width(ui.available_width()));
            },
        );
        ui.add_space(8.0);

        nsm::slosh_slider_demo(ui, gid.with("slosh_w"), &mut slosh_val, 0.0..=1.0);
        ui.add_space(6.0);
        nsm::liquid_progress(ui, gid.with("liq_w"), "Local cache budget", slosh_val);
        ui.add_space(6.0);
        nsm::meter(ui, "Storage headroom", "42% used", 0.42);
        ui.add_space(6.0);
        nsm::stage_bar(ui, &[(0.55, accent_color()), (0.25, super::theme::token_color(super::theme::design_palette().success)), (0.20, super::theme::border_subtle())], 6.0);
        ui.add_space(6.0);
        nsm::checklist_ring(ui, gid.with("chk_w"), "Onboarding readiness", 3, 4);
        ui.add_space(6.0);
        let _ = nsm::task_row(ui, "gal_task_ok", "Index 120 handwritten pages", ControlStatus::Success, Some("42 ms"));
        ui.add_space(4.0);
        let _ = nsm::task_row(ui, "gal_task_err", "Export offline PDF bundle", ControlStatus::Error, Some("Disk full"));
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            nsm::odometer(ui, gid.with("odo_w"), 1500, false, 16.0);
            ui.add_space(12.0);
            if let Some(picked) = nsm::tool_dock(
                ui,
                gid.with("dock_w"),
                &[
                    (IconKind::Pen, "Pen", dock_sel == 0),
                    (IconKind::Highlighter, "Highlighter", dock_sel == 1),
                    (IconKind::Eraser, "Eraser", dock_sel == 2),
                    (IconKind::Lasso, "Lasso", dock_sel == 3),
                ],
            ) {
                dock_sel = picked;
            }
        });
        ui.add_space(8.0);
        let _ = nsm::dropzone(ui, "gal_drop", "Drop PDFs or .notes files here", "Local-first · stays on this PC", false);
        ui.add_space(8.0);
        if let Some(save) = nsm::unsaved_bar(ui, "gal_unsaved", unsaved) {
            unsaved = if save { 0 } else { 2 };
        }
        ui.add_space(8.0);
        nsm::divider(ui, Some("Controls, Analytics & Motion"));
        ui.add_space(6.0);
        let mut g_tab = ui.ctx().data(|d| d.get_temp::<usize>(gid.with("gtab"))).unwrap_or(0);
        nsm::tabs(ui, gid.with("gtab_bar"), &mut g_tab, &["Inputs", "Charts", "Motion & Media"]);
        ui.ctx().data_mut(|d| d.insert_temp(gid.with("gtab"), g_tab));
        ui.add_space(8.0);
        match g_tab {
            0 => {
                let mut g_chk = ui.ctx().data(|d| d.get_temp::<bool>(gid.with("gchk"))).unwrap_or(true);
                let mut g_rad = ui.ctx().data(|d| d.get_temp::<u8>(gid.with("grad"))).unwrap_or(0);
                let mut g_num = ui.ctx().data(|d| d.get_temp::<f32>(gid.with("gnum"))).unwrap_or(25.0);
                let mut g_otp = ui.ctx().data(|d| d.get_temp::<String>(gid.with("gotp"))).unwrap_or_else(|| "4821".to_owned());
                let mut g_hr = ui.ctx().data(|d| d.get_temp::<u8>(gid.with("ghr"))).unwrap_or(9);
                let mut g_min = ui.ctx().data(|d| d.get_temp::<u8>(gid.with("gmin"))).unwrap_or(30);
                let mut g_tags = ui.ctx().data(|d| d.get_temp::<Vec<String>>(gid.with("gtags"))).unwrap_or_else(|| vec!["Physics".into(), "Exam".into()]);
                let mut g_tdraft = ui.ctx().data(|d| d.get_temp::<String>(gid.with("gtd"))).unwrap_or_default();
                let mut g_ac = ui.ctx().data(|d| d.get_temp::<String>(gid.with("gac"))).unwrap_or_default();
                let mut g_star = ui.ctx().data(|d| d.get_temp::<u8>(gid.with("gstar"))).unwrap_or(4);
                let mut g_sw = ui.ctx().data(|d| d.get_temp::<usize>(gid.with("gsw"))).unwrap_or(0);
                let mut g_dial = ui.ctx().data(|d| d.get_temp::<f32>(gid.with("gdial"))).unwrap_or(15.0);
                let _ = nsm::alert_banner(ui, "gal_alert", ControlStatus::Success, "Offline-first workspace", "All controls run natively in Rust.", false);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let _ = nsm::checkbox(ui, "gal_chk", &mut g_chk, "Sync local vault");
                    nsm::number_field(ui, "gal_num", &mut g_num, 5.0..=180.0, 5.0, "m");
                    nsm::time_field(ui, "gal_time", &mut g_hr, &mut g_min);
                    nsm::star_rating(ui, "gal_star", &mut g_star, 5);
                    let _ = nsm::copy_button(ui, gid.with("gcp"), "NoteSys NSM UI", "Copy");
                    nsm::avatar_group(ui, &['N', 'S', 'M'], 12.0);
                });
                ui.add_space(6.0);
                nsm::radio_group(ui, "gal_rad", &mut g_rad, &[(0u8, "Standard PDF", "Vector strokes preserved"), (1, "Flattened", "Maximum compatibility")]);
                ui.add_space(6.0);
                nsm::token_input(ui, "gal_toks", &mut g_tags, &mut g_tdraft, "Add tag…");
                ui.add_space(6.0);
                nsm::autocomplete(ui, "gal_ac", &mut g_ac, &["Chemistry", "Physics", "Calculus", "French"], "Autocomplete subject…");
                ui.add_space(6.0);
                nsm::otp_field(ui, gid.with("gotp_f"), &mut g_otp, 6);
                ui.add_space(6.0);
                nsm::password_strength(ui, &sample_field);
                ui.add_space(6.0);
                let pal = super::theme::design_palette();
                nsm::swatch_fan(ui, "gal_sw", &[super::theme::accent_color(), super::theme::token_color(pal.success), super::theme::token_color(pal.warning), super::theme::token_color(pal.danger)], &mut g_sw);
                ui.add_space(6.0);
                nsm::detent_dial(ui, gid.with("gdial_w"), &mut g_dial, -45.0..=45.0, "°");
                ui.add_space(6.0);
                let _ = nsm::slide_to_confirm(ui, gid.with("gslide"), "Slide to confirm action", super::theme::token_color(pal.danger));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    nsm::spinner(ui, 18.0);
                    nsm::skeleton(ui, egui::vec2(140.0, 16.0), 4);
                    let _ = nsm::link_button(ui, "gal_lnk", Some(IconKind::Page), "Documentation");
                });
                ui.add_space(6.0);
                let _ = nsm::tree_view(ui, gid.with("gtree"), &[(0, "Semester 5", true), (1, "Physics.notes", false)], Some(1));
                ui.add_space(6.0);
                nsm::notification_center(ui, &[(ControlStatus::Success, "Saved Physics.notes", "12 ms"), (ControlStatus::Idle, "Vault indexed", "42 notes")]);
                ui.ctx().data_mut(|d| {
                    d.insert_temp(gid.with("gchk"), g_chk); d.insert_temp(gid.with("grad"), g_rad); d.insert_temp(gid.with("gnum"), g_num);
                    d.insert_temp(gid.with("gotp"), g_otp); d.insert_temp(gid.with("ghr"), g_hr); d.insert_temp(gid.with("gmin"), g_min);
                    d.insert_temp(gid.with("gtags"), g_tags); d.insert_temp(gid.with("gtd"), g_tdraft); d.insert_temp(gid.with("gac"), g_ac);
                    d.insert_temp(gid.with("gstar"), g_star); d.insert_temp(gid.with("gsw"), g_sw); d.insert_temp(gid.with("gdial"), g_dial);
                });
            }
            1 => {
                use super::nsm::charts as ch;
                ch::area_chart_card(ui, gid.with("ch_a"), "Weekly Study Minutes", Some("+18%"), &[25.0, 40.0, 35.0, 60.0, 55.0, 75.0, 68.0], &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
                ui.add_space(6.0);
                ch::line_chart_card(ui, "Recall vs Target", None, ("Recall", &[62.0, 70.0, 78.0, 84.0, 91.0]), Some(("Target", &[75.0, 75.0, 80.0, 85.0, 90.0])));
                ui.add_space(6.0);
                ch::bar_list_card(ui, "Pages by Subject", None, &[("Physics", 42.0), ("Chemistry", 31.0), ("Math", 28.0), ("French", 19.0)]);
                ui.add_space(6.0);
                ch::combo_chart_card(ui, "Sessions & Retention", None, &[4.0, 6.0, 5.0, 8.0, 7.0], &[5.0, 5.8, 6.2, 7.1, 7.6]);
                ui.add_space(6.0);
                ch::sankey_chart_card(ui, "Knowledge Flow", None, &[("Lectures", "Notes", 24.0), ("Notes", "Flashcards", 18.0), ("Flashcards", "Mastered", 14.0)]);
            }
            _ => {
                use super::nsm::motion as mm;
                let mut g_flip = ui.ctx().data(|d| d.get_temp::<bool>(gid.with("gflip"))).unwrap_or(false);
                let mut g_stack = ui.ctx().data(|d| d.get_temp::<usize>(gid.with("gstack"))).unwrap_or(0);
                let mut g_ws = ui.ctx().data(|d| d.get_temp::<f32>(gid.with("gws"))).unwrap_or(0.15);
                let mut g_we = ui.ctx().data(|d| d.get_temp::<f32>(gid.with("gwe"))).unwrap_or(0.85);
                let mut g_wp = ui.ctx().data(|d| d.get_temp::<f32>(gid.with("gwp"))).unwrap_or(0.45);
                let mut g_foc = ui.ctx().data(|d| d.get_temp::<(f32, f32)>(gid.with("gfoc"))).unwrap_or((0.5, 0.5));
                let mut g_ang = ui.ctx().data(|d| d.get_temp::<f32>(gid.with("gang"))).unwrap_or(0.0);
                ui.horizontal_wrapped(|ui| {
                    mm::kinetic_text(ui, gid.with("kt_sf"), "ZRH NRT", mm::KineticTextStyle::SplitFlap, 14.0);
                    mm::kinetic_text(ui, gid.with("kt_sp"), "E = mc^2", mm::KineticTextStyle::Spoiler, 13.0);
                    mm::kinetic_text(ui, gid.with("kt_enc"), "Encrypted preview", mm::KineticTextStyle::Encrypted, 12.0);
                    mm::kinetic_text(ui, gid.with("kt_sq"), "Handwritten underline", mm::KineticTextStyle::Squiggly, 13.0);
                });
                ui.add_space(6.0);
                nsm::aspect_ratio(ui, ui.available_width().min(280.0), 3.2, |ui, r| {
                    mm::paint_ambient_backdrop(ui.painter(), r, mm::BackdropStyle::TopoContours, ui.ctx().input(|i| i.time) as f32, super::motion::reduced(ui.ctx()));
                });
                ui.add_space(6.0);
                mm::flip_card(ui, gid.with("gflip_c"), &mut g_flip, |ui| { ui.label(RichText::new("Front — Click to flip").strong()); }, |ui| { ui.label(RichText::new("Back — Active Recall Answer").color(super::theme::accent_color())); });
                ui.add_space(6.0);
                mm::card_stack(ui, gid.with("gstack_c"), &mut g_stack, 3, |ui, idx| { ui.label(RichText::new(format!("Card {} in stack", idx + 1)).size(12.5)); });
                ui.add_space(6.0);
                mm::wave_trimmer(ui, gid.with("gwave"), &[0.3, 0.7, 0.5, 0.9, 0.4, 0.8, 0.6, 0.2, 0.7, 0.95, 0.5, 0.3], &mut g_ws, &mut g_we, &mut g_wp);
                ui.add_space(6.0);
                mm::photo_adjuster(ui, gid.with("gphoto"), &mut g_foc, &mut g_ang);
                ui.add_space(6.0);
                nsm::carousel(ui, gid.with("gcar"), 4, 110.0, |ui, idx| { nsm::card(ui, Some(&format!("Slide {}", idx + 1)), None, |ui| { ui.label(RichText::new("Template").size(11.0).color(super::theme::text_muted())); }); });
                ui.add_space(6.0);
                mm::console_log_view(ui, gid.with("glog"), &["+ Synced 12 pages locally", "  0 GPU idle wakeups", "- Removed 2 stale cache tiles"]);
                ui.ctx().data_mut(|d| {
                    d.insert_temp(gid.with("gflip"), g_flip); d.insert_temp(gid.with("gstack"), g_stack);
                    d.insert_temp(gid.with("gws"), g_ws); d.insert_temp(gid.with("gwe"), g_we); d.insert_temp(gid.with("gwp"), g_wp);
                    d.insert_temp(gid.with("gfoc"), g_foc); d.insert_temp(gid.with("gang"), g_ang);
                });
            }
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(gid.with("seg"), seg_val);
            d.insert_temp(gid.with("slosh"), slosh_val);
            d.insert_temp(gid.with("dock"), dock_sel);
            d.insert_temp(gid.with("field"), sample_field);
            d.insert_temp(gid.with("unsaved"), unsaved);
        });
    });
    ui.add_space(28.0);
}
