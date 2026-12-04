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

    group(ui, "Size, shape and icons", "Interface size applies on release so controls stay under your cursor.", |ui| {
        row(ui, true, "Interface size", |ui| {
            ui.horizontal(|ui| {
                let draft_id = egui::Id::new("look_ui_scale_draft");
                let mut shown = ui.data(|d| d.get_temp::<f32>(draft_id)).unwrap_or(a.ui_scale) * 100.0;
                let r = ui.add(super::widgets::LiquidSlider::new(&mut shown, 85.0..=150.0).suffix("%").fixed_decimals(0));
                if r.dragged() {
                    ui.data_mut(|d| d.insert_temp(draft_id, shown / 100.0));
                } else if r.drag_stopped() || r.changed() {
                    ui.data_mut(|d| d.remove::<f32>(draft_id));
                    a.ui_scale = shown / 100.0;
                }
            });
        });
        row(ui, false, "Corners", |ui| segmented(ui, &mut a.corners, &[(ap::Corners::Sharp, "Sharp"), (ap::Corners::Soft, "Soft"), (ap::Corners::Pill, "Round")]));
        row(ui, false, "Icon style", |ui| segmented(ui, &mut a.icon_shape, &[(ap::IconShape::Sharp, "Sharp"), (ap::IconShape::Soft, "Rounded")]));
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
            ui.add(egui::TextEdit::singleline(&mut name).desired_width(150.0).hint_text("Study, Meeting, Drawing\u{2026}"));
        });
        let items: Vec<String> = looks.items.iter().map(|(n, _)| n.clone()).collect();
        for n in items {
            row(ui, false, &n, |ui| {
                if ui.small_button("Delete").clicked() {
                    looks.remove(&n);
                    dirty = true;
                }
                if ui.small_button("Use").clicked()
                    && let Some(l) = looks.get(&n)
                {
                    *a = l;
                    app.notify(format!("Look \u{201c}{n}\u{201d} applied \u{2713}"));
                }
            });
        }
        row(ui, false, "Share", |ui| {
            if ui.small_button("Import\u{2026}").clicked()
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
            if ui.small_button("Export\u{2026}").clicked()
                && let Some(p) = rfd::FileDialog::new().set_file_name("my-look.json").save_file()
            {
                match std::fs::write(&p, a.to_json()) {
                    Ok(()) => app.notify("Look exported \u{2713}"),
                    Err(e) => app.notify(format!("Could not export: {e}")),
                }
            }
        });
        row(ui, false, "Everything", |ui| {
            if ui.small_button("Reset to the default look").clicked() {
                *a = Appearance::default();
            }
        });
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
            if ui.small_button("Reset the splash").clicked() {
                *s = ap::SplashLook::default();
            }
        });
    });
    let _ = rgb;

    if a != before {
        ap::set(a);
    }
}
