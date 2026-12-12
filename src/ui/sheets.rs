//! Import and Export sheets (iPad-style modals shared by the library and the editor).
use egui::{CornerRadius, RichText, Sense, Stroke, Vec2};

use super::icons::IconKind;
use super::state::{ExportRangeMode, ImportSheet, InsertPosition, NoteSysApp};
use super::theme::*;
use super::widgets::{Trail, group, menu_item, section_label, segmented, sheet};

/// Open the import sheet; `into_current` pre-selects the "Current document" tab.
pub fn open_import(app: &mut NoteSysApp, into_current: bool) {
    app.import_sheet = Some(ImportSheet { path: None, into_current: into_current && !app.open_docs.is_empty(), position: 0 });
}

pub fn show_import_sheet(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(mut st) = app.import_sheet.clone() else { return };
    let has_doc = !app.open_docs.is_empty() && app.active_doc().is_some();
    let ready = st.path.is_some();
    let mut chosen: Option<std::path::PathBuf> = None;
    let out = sheet(ctx, "import_sheet", "Import to NoteSys", if ready { "Import" } else { "" }, 440.0, 520.0, |ui| {
        if has_doc {
            if segmented(ui, &mut st.into_current, &[(false, "New Document"), (true, "Current Document")])
                && st.into_current && st.path.as_ref().is_some_and(|p| {
                    !p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf") || e.eq_ignore_ascii_case("notes") || e.eq_ignore_ascii_case("notesysnote"))
                }) { st.path = None; }
            ui.add_space(8.0);
        }
        section_label(ui, "File");
        group(ui, "", "", |ui| {
            let (title, sub) = match &st.path {
                Some(p) => (
                    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    format!("{:.1} MB", std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) as f64 / 1_048_576.0),
                ),
                None => ("Choose a file\u{2026}".to_owned(), "PDF, .notes, .xopp, Word, PowerPoint or image".to_owned()),
            };
            if menu_item(ui, true, Some(IconKind::Page), &title, Some(&sub), Trail::Chevron).clicked() {
                let dlg = rfd::FileDialog::new();
                let dlg = if st.into_current { dlg.add_filter("PDF, NoteSys note or picture", &["pdf", "notes", "notesysnote", "png", "jpg", "jpeg", "tif", "tiff", "bmp", "gif"]) } else { dlg.add_filter("Documents & Images", &["pdf", "notes", "notesysnote", "xopp", "inkside", "goodnotes", "zip", "docx", "pptx", "doc", "txt", "md", "html", "htm", "rtf", "png", "jpg", "jpeg", "tif", "tiff"]) };
                chosen = dlg.pick_file();
            }
        });
        if st.into_current {
            section_label(ui, "Import location");
            group(ui, "", "", |ui| {
                for (i, l) in ["After Current Page", "Before Current Page", "End of Document"].iter().enumerate() {
                    if menu_item(ui, i == 0, None, l, None, Trail::Check(st.position as usize == i)).clicked() {
                        st.position = i as u8;
                    }
                }
            });
        } else {
            ui.add_space(8.0);
            ui.label(RichText::new("The file becomes a new document in the current folder.").size(11.5).color(text_muted()));
        }
    });
    if let Some(p) = chosen {
        st.path = Some(p);
    }
    if out.done && let Some(path) = st.path.clone() {
        app.import_sheet = None;
        if st.into_current {
            let at = match st.position {
                1 => InsertPosition::Before,
                2 => InsertPosition::LastPage,
                _ => InsertPosition::After,
            };
            app.import_pages_from_path(path, at);
        } else {
            app.import_file_from_path(path);
        }
    } else if out.cancel {
        app.import_sheet = None;
    } else {
        app.import_sheet = Some(st);
    }
}

pub fn show_export_sheet(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(mut st) = app.export_sheet.clone() else { return };
    let pages = app.active_doc().map(|d| d.notebook.pages.len()).unwrap_or(0);
    let title = if st.range == 1 { "Export This Page" } else if st.range == 0 { "Export All Pages" } else { "Export Selected Pages" };
    let out = sheet(ctx, "export_sheet", title, "Export", 460.0, 560.0, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let cw = (ui.available_width() - 24.0) / 4.0;
            for (i, (label, sub, icon)) in [("PDF", "Vector", IconKind::Page), ("Image", "PNG", IconKind::Image), ("NoteSys", ".notes", IconKind::Folder), ("SVG", "Editable", IconKind::Shapes)].into_iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(cw, 60.0), Sense::click());
                let on = st.format as usize == i;
                ui.painter().rect_filled(r, CornerRadius::same(12), if on { accent_color().gamma_multiply(0.14) } else { fill_soft() });
                if on {
                    ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
                }
                let fg = if on { accent_color() } else { text_primary() };
                let glyph = egui::Rect::from_center_size(r.right_bottom() - Vec2::splat(15.0), Vec2::splat(18.0));
                super::icons::paint_icon(ui.painter(), glyph, icon, fg);
                ui.painter().text(r.left_top() + Vec2::splat(8.0), egui::Align2::LEFT_TOP, label, egui::FontId::new(13.0, semibold_family()), fg);
                ui.painter().text(r.left_bottom() + Vec2::new(8.0, -8.0), egui::Align2::LEFT_BOTTOM, sub, egui::FontId::proportional(10.0), text_secondary());
                if resp.clicked() {
                    st.format = i as u8;
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let cw = (ui.available_width() - 24.0) / 4.0;
            for (fmt_id, label, sub, icon) in [
                (4u8, "JPEG", "Compressed", IconKind::Image),
                (5u8, "TIFF", "Archival", IconKind::Image),
                (6u8, "Reviews", "Markdown", IconKind::TextBox),
                (7u8, "Inkside", ".inkside", IconKind::Pen),
            ] {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(cw, 48.0), Sense::click());
                let on = st.format == fmt_id;
                ui.painter().rect_filled(r, CornerRadius::same(12), if on { accent_color().gamma_multiply(0.14) } else { fill_soft() });
                if on {
                    ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
                }
                let fg = if on { accent_color() } else { text_primary() };
                let glyph = egui::Rect::from_center_size(r.right_bottom() - Vec2::splat(12.0), Vec2::splat(16.0));
                super::icons::paint_icon(ui.painter(), glyph, icon, fg);
                ui.painter().text(r.left_top() + Vec2::splat(8.0), egui::Align2::LEFT_TOP, label, egui::FontId::new(12.5, semibold_family()), fg);
                ui.painter().text(r.left_bottom() + Vec2::new(8.0, -6.0), egui::Align2::LEFT_BOTTOM, sub, egui::FontId::proportional(10.0), text_secondary());
                if resp.clicked() {
                    st.format = fmt_id;
                }
            }
        });
        ui.add_space(8.0);
        {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
            let on = st.format == 8;
            ui.painter().rect_filled(r, CornerRadius::same(12), if on { accent_color().gamma_multiply(0.14) } else { fill_soft() });
            if on {
                ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
            }
            let fg = if on { accent_color() } else { text_primary() };
            let glyph = egui::Rect::from_center_size(egui::Pos2::new(r.left() + 20.0, r.center().y), Vec2::splat(18.0));
            super::icons::paint_icon(ui.painter(), glyph, IconKind::Page, fg);
            ui.painter().text(egui::Pos2::new(r.left() + 38.0, r.center().y - 7.0), egui::Align2::LEFT_CENTER, "Xournal++", egui::FontId::new(12.5, semibold_family()), fg);
            ui.painter().text(egui::Pos2::new(r.left() + 38.0, r.center().y + 8.0), egui::Align2::LEFT_CENTER, ".xopp (Editable Ink & Pages)", egui::FontId::proportional(10.0), text_secondary());
            if resp.clicked() {
                st.format = 8;
            }
        }
        if !matches!(st.format, 2 | 6 | 7 | 8) {
            section_label(ui, "Pages");
            group(ui, "", "", |ui| {
                for (i, l) in [format!("All pages ({pages})"), "Current page".to_owned(), "Custom range".to_owned()].iter().enumerate() {
                    if menu_item(ui, i == 0, None, l, None, Trail::Check(st.range as usize == i)).clicked() {
                        st.range = i as u8;
                    }
                }
            });
            if matches!(st.format, 0 | 1 | 4 | 5) {
                section_label(ui, "Options");
                group(ui, "", "", |ui| {
                    super::widgets::row(ui, true, "Include page background", |ui| super::widgets::switch(ui, &mut st.layers.background));
                    super::widgets::row(ui, false, "Include annotations", |ui| super::widgets::switch(ui, &mut st.layers.annotations));
                    if st.format == 0 && st.layers.annotations {
                        super::widgets::row(ui, false, "Compression", |ui| {
                            let mut q = st.layers.quality;
                            use crate::engine::pdf_io::PdfQuality as Q;
                            if super::widgets::segmented(ui, &mut q, &[(Q::Original, "Original"), (Q::Balanced, "Balanced"), (Q::Small, "Smallest")]) {
                                st.layers.quality = q;
                            }
                        });
                        super::widgets::row(ui, false, "Searchable recognized ink", |ui| super::widgets::switch(ui, &mut st.layers.searchable_ink).on_hover_text("Includes existing recognition results in the PDF text layer (WinAnsi / Latin-1)."));
                    }
                });
            }
            if st.range == 2 {
                ui.add_space(6.0);
                ui.add(egui::TextEdit::singleline(&mut app.export_range_text).hint_text("e.g. 1-3, 5").desired_width(ui.available_width()));
            }
        } else {
            ui.add_space(8.0);
            ui.label(RichText::new("A self-contained archive of the whole notebook, including audio and images.").size(11.5).color(text_muted()));
        }
    });
    if out.done {
        app.export_sheet = None;
        app.export_range_mode = match st.range {
            1 => ExportRangeMode::CurrentPage,
            2 => ExportRangeMode::CustomRange,
            _ => ExportRangeMode::AllPages,
        };
        match st.format {
            0 | 1 => app.export_rendered_pages(st.format == 1, st.layers),
            3 => app.export_active_svg(),
            4 => app.export_image_format(crate::engine::formats::ImageExportFormat::Jpeg, st.layers),
            5 => app.export_image_format(crate::engine::formats::ImageExportFormat::Tiff, st.layers),
            6 => app.export_text_reviews_file(true),
            7 => {
                if let Some(doc) = app.active_doc() {
                    let content = crate::engine::inkside::export_notebook_to_inkside(&doc.notebook);
                    let default_name = format!("{}.inkside", doc.notebook.title.replace(['/', '\\', ':'], "_"));
                    if let Some(dest) = rfd::FileDialog::new()
                        .set_file_name(&default_name)
                        .add_filter("Inkside document", &["inkside"])
                        .save_file()
                    {
                        match crate::model::archive::write_file_atomically(&dest, content.as_bytes()) {
                            Ok(()) => app.notify(format!("Exported {}", dest.display())),
                            Err(e) => app.notify(format!("Inkside export failed: {e}")),
                        }
                    }
                }
            }
            8 => app.export_active_xopp(),
            _ => app.export_active_notes_archive(),
        }
    } else if out.cancel {
        app.export_sheet = None;
    } else {
        app.export_sheet = Some(st);
    }
}

/// Toolbar customisation: drag rows to reorder, switch tools on or off.
pub fn show_toolbar_customize(ctx: &egui::Context, app: &mut NoteSysApp) {
    use super::state::{TOOLBAR_ITEMS, normalize_toolbar_order};
    if !app.toolbar_customize_open {
        return;
    }
    let mut order = normalize_toolbar_order(&app.tools.toolbar_order);
    let mut hidden = app.tools.toolbar_hidden.clone();
    let mut reset = false;
    let mut moved: Option<(usize, usize)> = None;
    let out = sheet(ctx, "toolbar_sheet", "Toolbar Customization", "Done", 400.0, 600.0, |ui| {
        ui.label(RichText::new("Drag the handle to reorder tools. Hidden tools stay available from their shortcuts.").size(11.5).color(text_muted()));
        ui.add_space(8.0);
        let dragging = egui::DragAndDrop::has_payload_of_type::<usize>(ui.ctx());
        group(ui, "", "", |ui| {
            for (pos, &item) in order.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click_and_drag());
                resp.dnd_set_drag_payload(pos);
                if dragging && resp.contains_pointer() {
                    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(2.0_f32, accent_color()));
                }
                if let Some(from) = resp.dnd_release_payload::<usize>() {
                    moved = Some((*from, pos));
                }
                // grip
                for dy in [-4.0_f32, 0.0, 4.0] {
                    for dx in [-2.5_f32, 2.5] {
                        ui.painter().circle_filled(egui::Pos2::new(rect.left() + 14.0 + dx, rect.center().y + dy), 1.2, text_muted());
                    }
                }
                let icon = [IconKind::Pen, IconKind::Eraser, IconKind::Highlighter, IconKind::Shapes, IconKind::Lasso, IconKind::Elements, IconKind::Image, IconKind::TextBox, IconKind::StickyNote, IconKind::Tape, IconKind::Laser, IconKind::Accessories][item as usize];
                super::icons::paint_icon(ui.painter(), egui::Rect::from_center_size(egui::Pos2::new(rect.left() + 44.0, rect.center().y), Vec2::splat(18.0)), icon, text_primary());
                ui.painter().text(egui::Pos2::new(rect.left() + 64.0, rect.center().y), egui::Align2::LEFT_CENTER, TOOLBAR_ITEMS[item as usize], egui::FontId::proportional(13.5), text_primary());
                let mut on = !hidden.contains(&item);
                let sw_rect = egui::Rect::from_center_size(egui::Pos2::new(rect.right() - 34.0, rect.center().y), Vec2::new(42.0, 24.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sw_rect));
                if super::widgets::switch(&mut child, &mut on).changed() {
                    if on {
                        hidden.retain(|h| *h != item);
                    } else {
                        hidden.push(item);
                    }
                }
                if pos + 1 < order.len() {
                    ui.painter().hline((rect.left() + 36.0)..=rect.right(), rect.bottom(), Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
                }
            }
        });
        ui.add_space(8.0);
        if ui.add(egui::Button::new(RichText::new("Reset to default").color(accent_color())).frame(false)).clicked() {
            reset = true;
        }
    });
    if let Some((from, to)) = moved && from != to && from < order.len() && to < order.len() {
        let item = order.remove(from);
        order.insert(to, item);
    }
    if reset {
        order = (0..TOOLBAR_ITEMS.len() as u8).collect();
        hidden.clear();
    }
    app.tools.toolbar_order = order;
    app.tools.toolbar_hidden = hidden;
    if out.done || out.cancel {
        app.toolbar_customize_open = false;
    }
}

/// Page Setup for text documents: paper, orientation, margins, columns, header and footer.
pub fn show_page_setup(ctx: &egui::Context, app: &mut NoteSysApp) {
    use crate::engine::pagesetup::SIZE_NAMES;
    if !app.page_setup_open {
        return;
    }
    let Some(doc) = app.open_docs.get(app.active_tab) else {
        app.page_setup_open = false;
        return;
    };
    let mut st = doc.notebook.page_setup.clone();
    let before = st.clone();
    let out = sheet(ctx, "page_setup_sheet", "Page Setup", "Done", 440.0, 600.0, |ui| {
        section_label(ui, "Paper");
        group(ui, "", "", |ui| {
            super::widgets::row(ui, true, "Size", |ui| {
                egui::ComboBox::from_id_salt("ps_size").selected_text(SIZE_NAMES[st.size.min(3) as usize]).show_ui(ui, |ui| {
                    for (i, n) in SIZE_NAMES.iter().enumerate() {
                        ui.selectable_value(&mut st.size, i as u8, *n);
                    }
                });
            });
            super::widgets::row(ui, false, "Orientation", |ui| {
                segmented(ui, &mut st.landscape, &[(false, "Portrait"), (true, "Landscape")]);
            });
            super::widgets::row(ui, false, "Columns", |ui| {
                let mut c = st.columns.clamp(1, 3);
                if segmented(ui, &mut c, &[(1u8, "1"), (2u8, "2"), (3u8, "3")]) {
                    st.columns = c;
                }
            });
        });
        ui.label(RichText::new("Columns apply to exported Word files; the editor shows one flowing column.").size(11.0).color(text_muted()));
        section_label(ui, "Margins (mm)");
        group(ui, "", "", |ui| {
            for (i, name) in ["Top", "Right", "Bottom", "Left"].iter().enumerate() {
                super::widgets::row(ui, i == 0, name, |ui| {
                    ui.add(egui::DragValue::new(&mut st.margins_mm[i]).range(5.0..=80.0).speed(0.5).suffix(" mm"));
                });
            }
        });
        section_label(ui, "Header and footer");
        ui.add(egui::TextEdit::singleline(&mut st.header).hint_text("Header, e.g. {title}").desired_width(ui.available_width()));
        ui.add_space(6.0);
        ui.add(egui::TextEdit::singleline(&mut st.footer).hint_text("Footer, e.g. Page {page} of {pages}").desired_width(ui.available_width()));
        ui.add_space(4.0);
        ui.label(RichText::new("Fields: {page}  {pages}  {title}  {date}").size(11.0).color(text_muted()));
        ui.add_space(8.0);
        if ui.add(egui::Button::new(RichText::new("Reset to defaults").color(accent_color())).frame(false)).clicked() {
            st = Default::default();
        }
    });
    if st != before && let Some(doc) = app.open_docs.get_mut(app.active_tab) {
        doc.notebook.page_setup = st;
        doc.notebook.touch();
        doc.dirty = true;
    }
    if out.done || out.cancel {
        app.page_setup_open = false;
    }
}

/// Settings-style navigation for tools with several sections. Narrow sheets use wrapping tabs.
pub fn section_navigation<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    selected: &mut T,
    sections: &[(T, super::icons::IconKind, &str)],
    body: impl FnOnce(&mut egui::Ui, T),
) {
    fn tabs<T: Copy + PartialEq>(
        ui: &mut egui::Ui,
        selected: &mut T,
        sections: &[(T, super::icons::IconKind, &str)],
        rail: bool,
    ) {
        for &(section, icon, label) in sections {
            let active = *selected == section;
            let family = if active { semibold_family() } else { egui::FontFamily::Proportional };
            let font = egui::FontId::new(FONT_ROW, family);
            let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text_primary());
            let width = if rail { ui.available_width() } else { galley.size().x + 46.0 };
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(width, MENU_ROW_HEIGHT * surface_density()),
                egui::Sense::click(),
            );
            let radius = ui.visuals().widgets.inactive.corner_radius;
            if active || response.hovered() {
                ui.painter().rect_filled(rect, radius, if active { sidebar_active() } else { toolbar_hover() });
            }
            if response.has_focus() {
                ui.painter().rect_stroke(rect, radius, Stroke::new(1.0_f32, accent_color()), egui::StrokeKind::Inside);
            }
            let left = rect.left() + 12.0;
            super::icons::paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(egui::pos2(left + 8.0, rect.center().y), egui::Vec2::splat(ICON_SIZE)),
                icon,
                if active { accent_color() } else { icon_fg() },
            );
            let text_pos = egui::pos2(left + 26.0, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(text_pos, galley, text_primary());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), active, label));
            if response.clicked() {
                *selected = section;
            }
        }
    }

    let width = ui.available_width();
    if width < 610.0 {
        ui.horizontal_wrapped(|ui| tabs(ui, selected, sections, false));
        ui.add_space(10.0);
        body(ui, *selected);
        return;
    }
    ui.horizontal_top(|ui| {
        super::widgets::context_card(ui, |ui| ui.vertical(|ui| {
            ui.set_width(152.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            tabs(ui, selected, sections, true);
        }));
        ui.add_space(8.0);
        let body_width = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(body_width);
            body(ui, *selected);
        });
    });
}

/// Unified NoteSys modal sheet matching Settings: centered elevated card, clean header with
/// accent "Done" action, background-matched buttons, and zero floating window title bars.
pub fn show_native_sheet(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    open: &mut bool,
    max_w: f32,
    body: impl FnOnce(&mut egui::Ui),
) {
    if !*open {
        return;
    }
    let screen = ctx.screen_rect();
    let w = max_w.min(screen.width() - 32.0).max(132.0);
    let h = (screen.height() - 40.0).clamp(140.0, 960.0);
    let dark = is_dark();
    super::surfaces::paint_modal_backdrop_blur(ctx, egui::Id::new(id), dark);
    let modal_bg = egui::Color32::from_black_alpha(if dark { 80 } else { 32 });
    let modal = egui::Modal::new(egui::Id::new(id))
        .backdrop_color(modal_bg)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 24, super::surfaces::Elevation::Sheet, egui::Margin::symmetric(16, 12), |ui| {
                ui.set_width(w - 36.0);
                ui.horizontal(|ui| {
                    ui.set_height(34.0);
                    ui.painter().text(
                        ui.max_rect().center(),
                        egui::Align2::CENTER_CENTER,
                        title,
                        egui::FontId::new(FONT_SHEET_TITLE, semibold_family()),
                        text_primary(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Done").size(FONT_SHEET_TITLE).color(accent_color())).frame(false))
                            .clicked()
                        {
                            *open = false;
                        }
                    });
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt((id, "scroll"))
                    .max_height((h - 68.0).min(780.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(w - 40.0);
                        body(ui);
                        ui.add_space(12.0);
                    });
            });
        });
    super::motion::pop_layer(ctx, modal.response.layer_id, egui::Id::new(id).with("enter"), screen.center(), 0.95);
    if modal.should_close() && !ctx.memory(|m| m.any_popup_open()) {
        *open = false;
    }
}

#[cfg(test)]
mod section_navigation_tests {
    use super::*;
    use crate::appearance::{Corners, Density, SurfaceLook};
    use crate::ui::icons::IconKind;

    #[test]
    fn section_navigation_fits_narrow_and_wide_surfaces() {
        let sections = [
            (0, IconKind::List, "Page Blocks"),
            (1, IconKind::Connector, "Links & Graph"),
            (2, IconKind::Table, "Databases"),
        ];
        for width in [320.0, 840.0] {
            let ctx = egui::Context::default();
            ctx.set_fonts(base_font_definitions());
            let mut calls = 0;
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0))),
                ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let look = SurfaceLook {
                        background: Some([21, 36, 72]),
                        accent: Some([90, 190, 250]),
                        corners: Some(Corners::Sharp),
                        density: Some(Density::Compact),
                    };
                    let mut chosen = 1;
                    super::super::theme::with_surface(ui, look, |ui| {
                        section_navigation(ui, &mut chosen, &sections, |ui, tab| {
                            assert_eq!(tab, 1);
                            assert!(ui.available_width() >= 250.0);
                            assert!(ui.available_width() <= width);
                            assert_eq!(surface_density(), Density::Compact.factor());
                            assert_eq!(text_primary(), egui::Color32::WHITE);
                            assert_eq!(ui.visuals().window_fill, egui::Color32::from_rgb(21, 36, 72));
                            calls += 1;
                        });
                    });
                });
            });
            assert_eq!(calls, 1);
            assert_eq!(surface_density(), 1.0);
        }
    }
}
