//! Unified WordCraft / MS Word 2026 NSM UI Studio for NoteSys v0.5.2:
//! - Horizontal cm & margin Ruler
//! - Unified Native Multi-Page Block-Flow Rich Canvas (`show_block_flow_document`) with:
//!   - Automatic vertical overflow pagination (`paginate_blocks`) + `keep_with_next` + page-bottom Footnotes
//!   - True per-character rich formatting (`BOLD/ITALIC/UNDERLINE/STRIKE/SUPER/SUB/Font/Size/Color/Highlight`)
//!   - Live `Ctrl+F` highlights, wavy proofreading underlines, `¶`/`·`/`→` invisibles & tab dot-leaders
//!   - Inline Word-level Track Changes redlines (`AllMarkup` / `Original`) + left margin bars & Comment badges
//!   - Interactive Structured Grid Tables (`Merge →`, `Merge ↓`, `Split`, column weights & Word/Excel formulas)
//!   - Interactive Vector Charts (`Bar`, `Line`, `Pie`), Form Content Controls, Images (with Float wrap) & LaTeX Equations
//! - Collapsible Hierarchical Outline View (`show_outline_view`)
//! - Left Navigation Pane + Unified Right NSM Drawer

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Shadow, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::engine::autocorrect::{AutocorrectPipeline, FixCategory, TextFix};
use crate::engine::pagesetup::PageSetup;
use crate::engine::richtext::{
    BOLD, CharStyle, FlowMeta, ITALIC, STRIKE, SUB, SUPER, UNDERLINE, char_len, decode_runs,
    encode_runs, sync_attrs, u32_rgb,
};
use crate::engine::styles::outline;
use crate::engine::wordcraft::{
    A11ySeverity, ChartKind, CitationSource, CitationStyle, CrossBlockSelection, DocBlock,
    DocChart, DocComment, DocFormControl, DocSmartArt, DocTable, DocTableStyle, DocWordArt,
    FormControlKind, ImageWrap, InlineDiffOp, MailMergeTable, MarkupMode, PageBlockSlice,
    ParaProps, SmartArtKind, TabLeader, TabStop, WordArtStyle, WordCraftState, WordDocumentData,
    WordDrawer, accept_single_revision, check_accessibility_with_runs, collect_cross_ref_targets,
    compare_documents, envelope_text, extract_bookmarks, format_bibliography,
    inline_word_diff, lookup_synonyms, next_list_marker, paginate_blocks, reject_single_revision,
};
use crate::model::archive::NotebookAssets;

use super::icons::{IconKind, dark_icon_button};
use super::theme::*;
use super::widgets::{all_caps_label, status_pill, tool_chip};

/// Interactive horizontal cm & margin ruler:
/// - Drag left/right accent handles to resize page margins live
/// - Drag inner indent marker to adjust active paragraph's left indent
/// - Double-click anywhere on the ruler track to add/clear a Tab Stop at that cm coordinate
pub fn paint_ruler(
    ui: &mut Ui,
    page_w: f32,
    setup: &mut PageSetup,
    active_para_props: Option<&mut ParaProps>,
    m_left_px: f32,
    m_right_px: f32,
    paper_w_mm: f32,
) -> bool {
    let mut dirty = false;
    let (rect, _) = ui.allocate_exact_size(vec2(page_w, 20.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), fill_soft());
    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);

    let inner = Rect::from_min_max(
        pos2((rect.left() + m_left_px).min(rect.center().x), rect.top() + 2.0),
        pos2((rect.right() - m_right_px).max(rect.center().x), rect.bottom() - 2.0),
    );
    p.rect_filled(inner, CornerRadius::same(2), card_fill());

    let total_cm = (paper_w_mm / 10.0).max(5.0);
    let px_per_cm = page_w / total_cm;
    let max_cm = total_cm.floor() as i32;
    let tick_col = text_muted();
    for cm in 1..max_cm {
        let x = rect.left() + cm as f32 * px_per_cm;
        if x < rect.left() + 6.0 || x > rect.right() - 6.0 { continue; }
        p.line_segment([pos2(x, rect.bottom() - 5.0), pos2(x, rect.bottom() - 1.0)], Stroke::new(1.0_f32, tick_col));
        if px_per_cm >= 22.0 || cm % 2 == 0 {
            p.text(pos2(x, rect.top() + 7.0), Align2::CENTER_CENTER, format!("{cm}"), FontId::monospace(8.5), tick_col);
        }
        let half_x = x - px_per_cm * 0.5;
        if half_x > rect.left() + 4.0 {
            p.line_segment([pos2(half_x, rect.bottom() - 3.0), pos2(half_x, rect.bottom() - 1.0)], Stroke::new(1.0_f32, tick_col.gamma_multiply(0.55)));
        }
    }

    let ac = accent_color();
    let mm_per_px = paper_w_mm / page_w.max(1.0);
    let lh_r = Rect::from_center_size(pos2(inner.left(), rect.center().y), vec2(12.0, 18.0));
    let lh = ui.interact(lh_r, ui.id().with("wc_ruler_left"), Sense::drag());
    if lh.dragged() {
        setup.margins_mm[3] = (setup.margins_mm[3] + lh.drag_delta().x * mm_per_px).clamp(8.0, 65.0);
        dirty = true;
    }
    let rh_r = Rect::from_center_size(pos2(inner.right(), rect.center().y), vec2(12.0, 18.0));
    let rh = ui.interact(rh_r, ui.id().with("wc_ruler_right"), Sense::drag());
    if rh.dragged() {
        setup.margins_mm[1] = (setup.margins_mm[1] - rh.drag_delta().x * mm_per_px).clamp(8.0, 65.0);
        dirty = true;
    }
    let lh = lh.on_hover_cursor(egui::CursorIcon::ResizeHorizontal).on_hover_text("Drag left margin");
    let rh = rh.on_hover_cursor(egui::CursorIcon::ResizeHorizontal).on_hover_text("Drag right margin");
    p.circle_filled(pos2(inner.left(), rect.center().y), if lh.hovered() || lh.dragged() { 4.2 } else { 3.2 }, ac);
    p.circle_filled(pos2(inner.right(), rect.center().y), if rh.hovered() || rh.dragged() { 4.2 } else { 3.2 }, ac);

    if let Some(pp) = active_para_props {
        let ind_x = (inner.left() + pp.indent_left_mm / mm_per_px).clamp(inner.left(), inner.right() - 12.0);
        let ih_r = Rect::from_center_size(pos2(ind_x, rect.top() + 5.0), vec2(10.0, 10.0));
        let ih = ui.interact(ih_r, ui.id().with("wc_ruler_indent"), Sense::drag());
        if ih.dragged() {
            pp.indent_left_mm = (pp.indent_left_mm + ih.drag_delta().x * mm_per_px).clamp(0.0, 50.0);
            dirty = true;
        }
        let _ = ih.on_hover_cursor(egui::CursorIcon::ResizeHorizontal).on_hover_text("Drag paragraph left indent");
        p.rect_filled(Rect::from_center_size(pos2(ind_x, rect.top() + 5.0), vec2(6.0, 5.0)), CornerRadius::same(1), text_primary());

        // Paint existing custom tab stops on the ruler track + double-click track to add a tab stop
        for ts in &pp.tab_stops {
            let tx = (rect.left() + ts.pos_mm / mm_per_px).clamp(inner.left() + 4.0, inner.right() - 4.0);
            p.line_segment([pos2(tx, rect.bottom() - 7.0), pos2(tx, rect.bottom() - 2.0)], Stroke::new(1.6_f32, ac));
            p.line_segment([pos2(tx, rect.bottom() - 2.0), pos2(tx + 4.0, rect.bottom() - 2.0)], Stroke::new(1.6_f32, ac));
        }
        let track_resp = ui.interact(inner, ui.id().with("wc_ruler_tabs"), Sense::click());
        if track_resp.double_clicked()
            && let Some(pos) = track_resp.interact_pointer_pos()
        {
            let mm = ((pos.x - rect.left()) * mm_per_px).clamp(15.0, paper_w_mm - 15.0);
            pp.tab_stops = vec![TabStop { pos_mm: mm, align: 2, leader: TabLeader::Dots }];
            dirty = true;
        }
    }
    dirty
}

/// Paints subtle alignment gridlines, page borders, and diagonal watermark onto a physical page rect.
pub fn paint_page_decorations(
    painter: &egui::Painter,
    page_rect: Rect,
    setup: &PageSetup,
    ink: Color32,
    show_gridlines: bool,
) {
    if show_gridlines {
        let step = 24.0_f32;
        let gc = ink.gamma_multiply(0.06);
        let mut x = page_rect.left() + step;
        while x < page_rect.right() {
            painter.line_segment([pos2(x, page_rect.top()), pos2(x, page_rect.bottom())], Stroke::new(1.0_f32, gc));
            x += step;
        }
        let mut y = page_rect.top() + step;
        while y < page_rect.bottom() {
            painter.line_segment([pos2(page_rect.left(), y), pos2(page_rect.right(), y)], Stroke::new(1.0_f32, gc));
            y += step;
        }
    }

    match setup.page_border {
        1 => { painter.rect_stroke(page_rect.shrink(12.0), CornerRadius::same(4), Stroke::new(1.0_f32, ink.gamma_multiply(0.28)), egui::StrokeKind::Inside); }
        2 => { painter.rect_stroke(page_rect.shrink(12.0), CornerRadius::same(4), Stroke::new(2.0_f32, ink.gamma_multiply(0.42)), egui::StrokeKind::Inside); }
        3 => {
            painter.rect_stroke(page_rect.shrink(10.0), CornerRadius::same(4), Stroke::new(1.0_f32, ink.gamma_multiply(0.42)), egui::StrokeKind::Inside);
            painter.rect_stroke(page_rect.shrink(15.0), CornerRadius::same(4), Stroke::new(1.0_f32, ink.gamma_multiply(0.28)), egui::StrokeKind::Inside);
        }
        _ => {}
    }

    let wm = setup.watermark.trim();
    if !wm.is_empty() {
        let wm_size = (page_rect.width() * 0.11).clamp(28.0, 64.0);
        painter.text(page_rect.center(), Align2::CENTER_CENTER, wm, FontId::new(wm_size, semibold_family()), ink.gamma_multiply(0.09));
    }
}

/// Paints crisp wavy proofreading underlines beneath autocorrect fixes in a paragraph galley.
pub fn paint_wavy_underlines(
    painter: &egui::Painter,
    galley: &egui::Galley,
    galley_pos: Pos2,
    text: &str,
    fixes: &[TextFix],
) {
    if fixes.is_empty() { return; }
    let off = galley_pos.to_vec2();
    for fix in fixes.iter().take(24) {
        if fix.range.end > text.len() || !text.is_char_boundary(fix.range.start) || !text.is_char_boundary(fix.range.end) {
            continue;
        }
        let ca = text[..fix.range.start].chars().count();
        let cb = ca + text[fix.range.clone()].chars().count();
        let ra = galley.pos_from_ccursor(egui::text::CCursor::new(ca)).translate(off);
        let rb = galley.pos_from_ccursor(egui::text::CCursor::new(cb)).translate(off);
        if (ra.bottom() - rb.bottom()).abs() > 8.0 || rb.right() <= ra.left() + 2.0 { continue; }
        let col = match fix.category {
            FixCategory::Spelling => ACCENT_DANGER,
            FixCategory::Grammar => accent_color(),
            _ => status_warning(),
        };
        let y = ra.bottom() - 1.0;
        let mut x = ra.left();
        let mut up = true;
        let step = 3.0_f32;
        let mut pts = Vec::with_capacity((((rb.right() - ra.left()) / step) as usize).clamp(2, 64));
        while x <= rb.right() {
            pts.push(pos2(x, if up { y - 1.2 } else { y + 1.2 }));
            x += step;
            up = !up;
        }
        if pts.len() >= 2 {
            painter.add(egui::Shape::line(pts, Stroke::new(1.2_f32, col)));
        }
    }
}

/// Inline Header & Footer quick editor bar (Insert > Header & Footer).
pub fn show_hf_inline_bar(ui: &mut Ui, setup: &mut PageSetup, open: &mut bool) -> bool {
    let mut dirty = false;
    ui.add_space(4.0);
    Frame::new()
        .fill(fill_soft())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Header").size(11.5).strong().color(text_secondary()));
                if ui.add(egui::TextEdit::singleline(&mut setup.header).hint_text("{title} · {date}").desired_width(180.0)).changed() { dirty = true; }
                ui.label(RichText::new("Footer").size(11.5).strong().color(text_secondary()));
                if ui.add(egui::TextEdit::singleline(&mut setup.footer).hint_text("Page {page} of {pages}").desired_width(180.0)).changed() { dirty = true; }
                if tool_chip(ui, "+ Page #", false).clicked() && !setup.footer.contains("{page}") {
                    if !setup.footer.is_empty() { setup.footer.push_str("  ·  "); }
                    setup.footer.push_str("Page {page} of {pages}");
                    dirty = true;
                }
                if tool_chip(ui, "Diff. 1st Page", setup.different_first_page).clicked() {
                    setup.different_first_page = !setup.different_first_page;
                    dirty = true;
                }
                if tool_chip(ui, "Odd/Even", setup.different_odd_even).clicked() {
                    setup.different_odd_even = !setup.different_odd_even;
                    dirty = true;
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if dark_icon_button(ui, IconKind::Close, false, "Close Header & Footer bar", 24.0).clicked() { *open = false; }
                });
            });
            if setup.different_first_page {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("1st Header").size(11.0).strong().color(accent_color()));
                    if ui.add(egui::TextEdit::singleline(&mut setup.first_header).hint_text("Leave blank to hide on Page 1").desired_width(172.0)).changed() { dirty = true; }
                    ui.label(RichText::new("1st Footer").size(11.0).strong().color(accent_color()));
                    if ui.add(egui::TextEdit::singleline(&mut setup.first_footer).hint_text("First-page footer…").desired_width(172.0)).changed() { dirty = true; }
                });
            }
            if setup.different_odd_even {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Even Header").size(11.0).strong().color(accent_color()));
                    if ui.add(egui::TextEdit::singleline(&mut setup.even_header).hint_text("Even-page header…").desired_width(172.0)).changed() { dirty = true; }
                    ui.label(RichText::new("Even Footer").size(11.0).strong().color(accent_color()));
                    if ui.add(egui::TextEdit::singleline(&mut setup.even_footer).hint_text("Even-page footer…").desired_width(172.0)).changed() { dirty = true; }
                });
            }
        });
    dirty
}

/// Left Navigation Pane (View > Navigation Pane): clickable Headings outline + Bookmarks.
pub fn show_nav_pane(
    ui: &mut Ui,
    text: &str,
    attrs: &[CharStyle],
    word_data: &WordDocumentData,
    avail_h: f32,
    active_block_out: &mut Option<usize>,
    jump_out: &mut Option<(usize, usize)>,
    close_out: &mut bool,
) {
    Frame::new()
        .fill(bg_panel())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.set_width(216.0);
            ui.set_min_height((avail_h - 24.0).max(180.0));
            ui.horizontal(|ui| {
                all_caps_label(ui, "NAVIGATION", 10.5, text_muted());
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if dark_icon_button(ui, IconKind::Close, false, "Close Navigation Pane", 24.0).clicked() { *close_out = true; }
                });
            });
            ui.add_space(4.0);
            ScrollArea::vertical().id_salt("wc_nav_pane_scroll").max_height((avail_h - 72.0).max(140.0)).show(ui, |ui| {
                ui.label(RichText::new("Headings").size(12.0).strong().color(text_primary()));
                ui.add_space(4.0);
                let mut any_h = false;
                for (bi, blk) in word_data.blocks.iter().enumerate() {
                    let hl = blk.heading_level();
                    if hl > 0
                        && let DocBlock::Paragraph { text: pt, .. } = blk
                    {
                        let title = pt.trim_start_matches('#').trim();
                        if !title.is_empty() {
                            any_h = true;
                            let indent = (hl.saturating_sub(1).min(3) as f32) * 12.0;
                            ui.horizontal(|ui| {
                                ui.add_space(indent);
                                if ui.add(egui::Button::new(RichText::new(title).size(12.0).color(text_secondary())).frame(false)).clicked() {
                                    *active_block_out = Some(bi);
                                }
                            });
                        }
                    }
                }
                if !any_h {
                    for h in outline(text, attrs) {
                        any_h = true;
                        let indent = (h.level.saturating_sub(1) as f32) * 12.0;
                        ui.horizontal(|ui| {
                            ui.add_space(indent);
                            if ui.add(egui::Button::new(RichText::new(&h.title).size(12.0).color(text_secondary())).frame(false)).clicked() {
                                *jump_out = Some((h.start, h.start));
                            }
                        });
                    }
                }
                if !any_h {
                    ui.label(RichText::new("Apply Heading 1–3 styles to navigate sections here.").size(11.5).color(text_muted()));
                }
                let bms = extract_bookmarks(text);
                if !bms.is_empty() {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.label(RichText::new("Bookmarks").size(12.0).strong().color(text_primary()));
                    for (name, pos) in bms {
                        if ui.add(egui::Button::new(RichText::new(format!("#{name}")).size(11.5).color(accent_color())).frame(false)).clicked() {
                            *jump_out = Some((pos, pos));
                        }
                    }
                }
            });
        });
}

/// Renders ONE structured editable Word Grid Table (or a mid-table split page slice with repeating header row 0!).
pub fn render_inline_table(ui: &mut Ui, tbl: &mut DocTable, row_range: Option<(usize, usize)>, read_only: bool, delete_out: &mut bool) -> bool {
    tbl.ensure_grid_invariants();
    let mut dirty = false;
    let border_col = match tbl.style {
        DocTableStyle::Minimal => border_subtle().gamma_multiply(0.45),
        DocTableStyle::Accent => accent_color().gamma_multiply(0.45),
        _ => border_subtle(),
    };
    let sel_key = ui.id().with(("wc_tbl_sel_cell", tbl.id));
    let mut sel_cell = ui.ctx().data(|d| d.get_temp::<(usize, usize)>(sel_key)).unwrap_or((0, 0));

    Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, border_col))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if read_only {
                    ui.label(RichText::new(&tbl.caption).size(12.0).strong().color(text_primary()));
                } else {
                    if ui.add(egui::TextEdit::singleline(&mut tbl.caption).frame(false).desired_width(132.0).font(FontId::new(12.0, semibold_family()))).changed() {
                        dirty = true;
                    }
                    if tool_chip(ui, "+ Row", false).clicked() { tbl.add_row(); dirty = true; }
                    if tbl.rows.len() > 1 && tool_chip(ui, "− Row", false).clicked() { tbl.delete_last_row(); dirty = true; }
                    if tool_chip(ui, "+ Col", false).clicked() { tbl.add_col(); dirty = true; }
                    if tbl.col_count() > 1 && tool_chip(ui, "− Col", false).clicked() { tbl.delete_last_col(); dirty = true; }
                    if tool_chip(ui, "Merge →", false).on_hover_text("Merge right").clicked() && tbl.merge_right(sel_cell.0, sel_cell.1) { dirty = true; }
                    if tool_chip(ui, "Merge ↓", false).on_hover_text("Merge vertically down (vMerge)").clicked() && tbl.merge_down(sel_cell.0, sel_cell.1) { dirty = true; }
                    if (tbl.span_at(sel_cell.0, sel_cell.1) > 1 || tbl.row_span_at(sel_cell.0, sel_cell.1) > 1)
                        && tool_chip(ui, "Split", false).clicked()
                        && tbl.split_cell(sel_cell.0, sel_cell.1)
                    {
                        dirty = true;
                    }
                    if tool_chip(ui, "W−", false).on_hover_text("Narrow column").clicked() { tbl.adjust_col_weight(sel_cell.1, -0.25); dirty = true; }
                    if tool_chip(ui, "W+", false).on_hover_text("Widen column").clicked() { tbl.adjust_col_weight(sel_cell.1, 0.25); dirty = true; }
                    if tool_chip(ui, tbl.style.label(), false).clicked() {
                        tbl.style = match tbl.style {
                            DocTableStyle::Modern => DocTableStyle::Grid,
                            DocTableStyle::Grid => DocTableStyle::Minimal,
                            DocTableStyle::Minimal => DocTableStyle::Accent,
                            DocTableStyle::Accent => DocTableStyle::Modern,
                        };
                        dirty = true;
                    }
                    if tool_chip(ui, "Header", tbl.header_row).clicked() { tbl.header_row = !tbl.header_row; dirty = true; }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if dark_icon_button(ui, IconKind::Trash, false, "Delete table", 22.0).clicked() { *delete_out = true; }
                    });
                }
            });
            ui.add_space(6.0);
            let cols = tbl.col_count().max(1);
            let w_sum: f32 = tbl.col_weights.iter().sum::<f32>().max(0.1);
            let total_w = (ui.available_width() - (cols as f32 * 6.0)).max(160.0);
            let row_cnt = tbl.rows.len();
            let (r_start, r_end) = row_range.map_or((0, row_cnt), |(a, b)| (a.min(row_cnt), b.min(row_cnt)));
            let mut visible_rows: Vec<(usize, bool)> = Vec::with_capacity((r_end - r_start) + 1);
            // Repeat header row 0 automatically on continuation pages!
            if r_start > 0 && tbl.header_row && row_cnt > 0 {
                visible_rows.push((0, true));
            }
            for ri in r_start..r_end {
                visible_rows.push((ri, false));
            }
            if r_start > 0 {
                ui.label(RichText::new(format!("{} (continued · rows {}–{})", tbl.caption, r_start + 1, r_end)).size(10.5).italics().color(text_muted()));
                ui.add_space(2.0);
            }
            for (ri, is_repeated_hdr) in visible_rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for ci in 0..cols {
                        let span = tbl.span_at(ri, ci);
                        if span == 0 { continue; }
                        let rspan = tbl.row_span_at(ri, ci);
                        let span_end = (ci + span as usize).min(cols);
                        let w_frac: f32 = tbl.col_weights[ci..span_end].iter().sum::<f32>() / w_sum;
                        let cell_w = (total_w * w_frac + ((span.saturating_sub(1)) as f32 * 4.0)).max(48.0);
                        let is_hdr = ri == 0 && tbl.header_row;
                        let is_sel = !read_only && sel_cell == (ri, ci);
                        let bg = if rspan == 0 {
                            fill_soft().gamma_multiply(0.28)
                        } else if is_hdr {
                            if tbl.style == DocTableStyle::Accent { accent_color().gamma_multiply(0.18) } else { fill_soft() }
                        } else if tbl.banded_rows && ri % 2 == 1 {
                            fill_soft().gamma_multiply(0.45)
                        } else {
                            Color32::TRANSPARENT
                        };
                        Frame::new()
                            .fill(bg)
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(8, 4))
                            .stroke(Stroke::new(if is_sel { 1.4_f32 } else { 1.0_f32 }, if is_sel { accent_color() } else { border_col.gamma_multiply(0.75) }))
                            .show(ui, |ui| {
                                ui.set_width((cell_w - 16.0).max(32.0));
                                if rspan == 0 {
                                    ui.label(RichText::new("↳ merged").size(10.0).italics().color(text_muted()));
                                } else {
                                    let is_formula = tbl.rows[ri][ci].trim().starts_with('=');
                                    let computed = if is_formula { Some(tbl.display_cell(ri, ci)) } else { None };
                                    if read_only || is_repeated_hdr {
                                        let txt = computed.as_deref().unwrap_or(tbl.rows[ri][ci].as_str());
                                        let rt = if is_repeated_hdr { RichText::new(txt).size(12.0).strong().color(text_primary()) } else { RichText::new(txt).size(12.0).color(text_primary()) };
                                        ui.label(rt);
                                    } else {
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(&mut tbl.rows[ri][ci])
                                                .frame(false)
                                                .desired_width((cell_w - 20.0).max(28.0))
                                                .font(if is_hdr { FontId::new(12.0, semibold_family()) } else { FontId::proportional(12.0) })
                                                .hint_text(if ri > 0 { "=SUM(ABOVE)" } else { "Header" }),
                                        );
                                        if resp.has_focus() || resp.clicked() { sel_cell = (ri, ci); }
                                        if resp.changed() { dirty = true; }
                                        if let Some(val) = computed {
                                            ui.label(RichText::new(format!("= {val}")).size(10.5).family(mono_family()).color(accent_color()));
                                        }
                                    }
                                }
                            });
                    }
                });
                ui.add_space(4.0);
            }
        });
    ui.ctx().data_mut(|d| d.insert_temp(sel_key, sel_cell));
    dirty
}

/// Renders an interactive Vector Chart (`Bar`, `Line`, `Pie`) with inline data editing (Insert > Chart).
pub fn render_inline_chart(ui: &mut Ui, ch: &mut DocChart, read_only: bool, delete_out: &mut bool) -> bool {
    let mut dirty = false;
    Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if read_only {
                    ui.label(RichText::new(&ch.title).size(12.5).strong().color(text_primary()));
                } else {
                    if ui.add(egui::TextEdit::singleline(&mut ch.title).frame(false).desired_width(180.0).font(FontId::new(12.5, semibold_family()))).changed() {
                        dirty = true;
                    }
                    for k in ChartKind::ALL {
                        if tool_chip(ui, k.label(), ch.kind == k).clicked() { ch.kind = k; dirty = true; }
                    }
                    if ch.values.len() < 8 && tool_chip(ui, "+ Point", false).clicked() {
                        let n = ch.values.len() + 1;
                        ch.categories.push(format!("Item {n}"));
                        ch.values.push(50.0);
                        dirty = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if dark_icon_button(ui, IconKind::Trash, false, "Delete chart", 22.0).clicked() { *delete_out = true; }
                    });
                }
            });
            ui.add_space(6.0);

            let (plot_r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(180.0), 132.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(plot_r, CornerRadius::same(8), fill_soft());
            let ac = accent_color();
            let max_v = ch.values.iter().copied().fold(1.0_f64, f64::max).max(1e-6);
            let n = ch.values.len().max(1);
            let inner = plot_r.shrink2(vec2(16.0, 18.0));

            match ch.kind {
                ChartKind::Bar => {
                    let slot = inner.width() / n as f32;
                    for (i, &val) in ch.values.iter().enumerate() {
                        let frac = (val.max(0.0) / max_v) as f32;
                        let bh = (frac * (inner.height() - 18.0)).max(3.0);
                        let bx = inner.left() + i as f32 * slot + slot * 0.2;
                        let bw = (slot * 0.6).max(8.0);
                        let br = Rect::from_min_max(pos2(bx, inner.bottom() - 14.0 - bh), pos2(bx + bw, inner.bottom() - 14.0));
                        p.rect_filled(br, CornerRadius::same(4), ac.gamma_multiply(0.88));
                        if let Some(cat) = ch.categories.get(i) {
                            p.text(pos2(br.center().x, inner.bottom() - 2.0), Align2::CENTER_CENTER, cat, FontId::proportional(10.0), text_secondary());
                        }
                    }
                }
                ChartKind::Line => {
                    let step = if n > 1 { inner.width() / (n - 1) as f32 } else { 0.0 };
                    let mut pts = Vec::with_capacity(n);
                    for (i, &val) in ch.values.iter().enumerate() {
                        let frac = (val.max(0.0) / max_v) as f32;
                        let x = inner.left() + i as f32 * step;
                        let y = inner.bottom() - 14.0 - frac * (inner.height() - 18.0);
                        pts.push(pos2(x, y));
                        if let Some(cat) = ch.categories.get(i) {
                            p.text(pos2(x, inner.bottom() - 2.0), Align2::CENTER_CENTER, cat, FontId::proportional(10.0), text_secondary());
                        }
                    }
                    if pts.len() >= 2 {
                        p.add(egui::Shape::line(pts.clone(), Stroke::new(2.0_f32, ac)));
                    }
                    for pt in pts {
                        p.circle_filled(pt, 3.5, ac);
                    }
                }
                ChartKind::Pie => {
                    let total: f64 = ch.values.iter().map(|v| v.max(0.0)).sum::<f64>().max(1e-6);
                    let ctr = pos2(inner.left() + inner.height() * 0.6, inner.center().y);
                    let rad = (inner.height() * 0.44).max(24.0);
                    let mut ang = -std::f32::consts::FRAC_PI_2;
                    for (i, &val) in ch.values.iter().enumerate() {
                        let sweep = ((val.max(0.0) / total) as f32) * std::f32::consts::TAU;
                        let segs = ((sweep * 14.0).ceil() as usize).max(3);
                        let mut poly = Vec::with_capacity(segs + 2);
                        poly.push(ctr);
                        for k in 0..=segs {
                            let a = ang + sweep * (k as f32 / segs as f32);
                            poly.push(pos2(ctr.x + rad * a.cos(), ctr.y + rad * a.sin()));
                        }
                        let shade = (1.0 - (i as f32 * 0.14)).clamp(0.32, 1.0);
                        p.add(egui::Shape::convex_polygon(poly, ac.gamma_multiply(shade), Stroke::new(1.0_f32, card_fill())));
                        ang += sweep;
                    }
                    let mut ly = inner.top() + 8.0;
                    for (i, cat) in ch.categories.iter().take(5).enumerate() {
                        let v = ch.values.get(i).copied().unwrap_or(0.0);
                        p.text(pos2(ctr.x + rad + 20.0, ly), Align2::LEFT_CENTER, format!("{cat}: {v:.0}"), FontId::proportional(11.0), text_secondary());
                        ly += 18.0;
                    }
                }
            }

            if !read_only {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for i in 0..ch.categories.len().min(ch.values.len()) {
                        if ui.add(egui::TextEdit::singleline(&mut ch.categories[i]).desired_width(48.0)).changed() { dirty = true; }
                        if ui.add(egui::DragValue::new(&mut ch.values[i]).speed(1.0)).changed() { dirty = true; }
                    }
                });
            }
        });
    dirty
}

/// Renders an interactive MS Word Content Control (`Checkbox`, `Dropdown`, `DatePicker`, `TextField`).
pub fn render_inline_form_control(ui: &mut Ui, fc: &mut DocFormControl, read_only: bool, delete_out: &mut bool) -> bool {
    let mut dirty = false;
    Frame::new()
        .fill(fill_soft())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if read_only {
                    ui.label(RichText::new(&fc.label).size(12.0).strong().color(text_primary()));
                } else if ui.add(egui::TextEdit::singleline(&mut fc.label).frame(false).desired_width(120.0).font(FontId::new(12.0, semibold_family()))).changed() {
                    dirty = true;
                }
                match &mut fc.kind {
                    FormControlKind::Checkbox { checked } => {
                        if ui.add_enabled(!read_only, egui::Checkbox::new(checked, "")).changed() { dirty = true; }
                    }
                    FormControlKind::Dropdown { options, selected } => {
                        let cur = options.get(*selected).map(String::as_str).unwrap_or("Select…");
                        egui::ComboBox::from_id_salt(("wc_fc_dd", fc.id)).selected_text(cur).show_ui(ui, |ui| {
                            for (i, opt) in options.iter().enumerate() {
                                if ui.selectable_value(selected, i, opt).changed() { dirty = true; }
                            }
                        });
                    }
                    FormControlKind::DatePicker { iso_date } => {
                        if ui.add_enabled(!read_only, egui::TextEdit::singleline(iso_date).hint_text("YYYY-MM-DD").desired_width(104.0)).changed() {
                            dirty = true;
                        }
                    }
                    FormControlKind::TextField { value, placeholder } => {
                        if ui.add_enabled(!read_only, egui::TextEdit::singleline(value).hint_text(placeholder.as_str()).desired_width(200.0)).changed() {
                            dirty = true;
                        }
                    }
                }
                if !read_only {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if dark_icon_button(ui, IconKind::Trash, false, "Remove control", 22.0).clicked() { *delete_out = true; }
                    });
                }
            });
        });
    dirty
}

/// Renders an interactive Vector SmartArt diagram (`Process`, `Cycle`, `Hierarchy`, `Matrix`).
pub fn render_inline_smartart(ui: &mut Ui, sa: &mut DocSmartArt, read_only: bool, delete_out: &mut bool) -> bool {
    let mut dirty = false;
    Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if read_only {
                    ui.label(RichText::new(&sa.title).size(12.5).strong().color(text_primary()));
                } else {
                    if ui.add(egui::TextEdit::singleline(&mut sa.title).frame(false).desired_width(150.0).font(FontId::new(12.5, semibold_family()))).changed() { dirty = true; }
                    for k in SmartArtKind::ALL {
                        if tool_chip(ui, k.label(), sa.kind == k).clicked() { sa.kind = k; dirty = true; }
                    }
                    if sa.nodes.len() < 6 && tool_chip(ui, "+ Node", false).clicked() {
                        sa.nodes.push(format!("Step {}", sa.nodes.len() + 1));
                        dirty = true;
                    }
                    if sa.nodes.len() > 2 && tool_chip(ui, "− Node", false).clicked() {
                        sa.nodes.pop();
                        dirty = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if dark_icon_button(ui, IconKind::Trash, false, "Delete SmartArt", 22.0).clicked() { *delete_out = true; }
                    });
                }
            });
            ui.add_space(8.0);
            let ac = accent_color();
            let n = sa.nodes.len().max(1);
            match sa.kind {
                SmartArtKind::Process | SmartArtKind::Cycle => {
                    ui.horizontal_wrapped(|ui| {
                        for (i, node) in sa.nodes.iter_mut().enumerate() {
                            if i > 0 {
                                ui.label(RichText::new(if sa.kind == SmartArtKind::Cycle { "↻" } else { "→" }).size(14.0).strong().color(ac));
                            }
                            Frame::new()
                                .fill(ac.gamma_multiply(0.14))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(12, 8))
                                .stroke(Stroke::new(1.0_f32, ac.gamma_multiply(0.45)))
                                .show(ui, |ui| {
                                    if read_only {
                                        ui.label(RichText::new(node.as_str()).size(12.0).strong().color(text_primary()));
                                    } else if ui.add(egui::TextEdit::singleline(node).frame(false).desired_width(84.0).font(FontId::new(12.0, semibold_family()))).changed() {
                                        dirty = true;
                                    }
                                });
                        }
                    });
                }
                SmartArtKind::Hierarchy => {
                    if let Some(root_lbl) = sa.nodes.first_mut() {
                        ui.vertical_centered(|ui| {
                            Frame::new().fill(ac.gamma_multiply(0.20)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(16, 8)).stroke(Stroke::new(1.2_f32, ac)).show(ui, |ui| {
                                if read_only { ui.label(RichText::new(root_lbl.as_str()).size(12.5).strong()); }
                                else if ui.add(egui::TextEdit::singleline(root_lbl).frame(false).desired_width(120.0).font(FontId::new(12.5, semibold_family()))).changed() { dirty = true; }
                            });
                        });
                        ui.add_space(6.0);
                    }
                    if n > 1 {
                        ui.columns((n - 1).min(4), |cols| {
                            for (ci, node) in sa.nodes.iter_mut().skip(1).take(4).enumerate() {
                                Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).stroke(Stroke::new(1.0_f32, border_subtle())).show(&mut cols[ci], |ui| {
                                    if read_only { ui.label(RichText::new(node.as_str()).size(11.5)); }
                                    else if ui.add(egui::TextEdit::singleline(node).frame(false).desired_width(f32::INFINITY)).changed() { dirty = true; }
                                });
                            }
                        });
                    }
                }
                SmartArtKind::Matrix => {
                    ui.columns(2, |cols| {
                        for (i, node) in sa.nodes.iter_mut().enumerate() {
                            Frame::new().fill(ac.gamma_multiply(0.10 + (i % 2) as f32 * 0.06)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).stroke(Stroke::new(1.0_f32, border_subtle())).show(&mut cols[i % 2], |ui| {
                                if read_only { ui.label(RichText::new(node.as_str()).size(12.0).strong()); }
                                else if ui.add(egui::TextEdit::singleline(node).frame(false).desired_width(f32::INFINITY)).changed() { dirty = true; }
                            });
                            cols[i % 2].add_space(4.0);
                        }
                    });
                }
            }
        });
    dirty
}

/// Renders styled WordArt typographic display text (`Shadow`, `Outline`, `Banner`, `Editorial`).
pub fn render_inline_wordart(ui: &mut Ui, wa: &mut DocWordArt, read_only: bool, delete_out: &mut bool) -> bool {
    let mut dirty = false;
    let ac = accent_color();
    let fill = match wa.style {
        WordArtStyle::AccentBanner => ac.gamma_multiply(0.16),
        _ => Color32::TRANSPARENT,
    };
    let stroke = match wa.style {
        WordArtStyle::Outline => Stroke::new(1.5_f32, ac),
        WordArtStyle::AccentBanner => Stroke::new(1.0_f32, ac.gamma_multiply(0.55)),
        _ => Stroke::NONE,
    };
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(stroke)
        .show(ui, |ui| {
            let sz = f32::from(wa.size_pt.clamp(16, 48));
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), sz * 1.45), Sense::hover());
            let font = FontId::new(sz, semibold_family());
            if wa.style == WordArtStyle::Shadow {
                ui.painter().text(r.center() + vec2(2.0, 2.5), Align2::CENTER_CENTER, &wa.text, font.clone(), Color32::from_black_alpha(64));
            }
            let fg = match wa.style {
                WordArtStyle::EditorialSerif => text_primary(),
                _ => ac,
            };
            ui.painter().text(r.center(), Align2::CENTER_CENTER, &wa.text, font, fg);
            if !read_only {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add(egui::TextEdit::singleline(&mut wa.text).desired_width(200.0).hint_text("WordArt text…")).changed() { dirty = true; }
                    for st in WordArtStyle::ALL {
                        if tool_chip(ui, st.label(), wa.style == st).clicked() { wa.style = st; dirty = true; }
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if dark_icon_button(ui, IconKind::Trash, false, "Delete WordArt", 22.0).clicked() { *delete_out = true; }
                    });
                });
            }
        });
    dirty
}

/// Word-style Collapsible Hierarchical Outline View (`View > Outline`).
pub fn show_outline_view(ui: &mut Ui, word_data: &mut WordDocumentData, wc: &mut WordCraftState) -> bool {
    let mut dirty = false;
    let mut move_req: Option<(usize, isize)> = None;
    let mut cur_collapsed_level: Option<u8> = None;

    Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                all_caps_label(ui, "DOCUMENT OUTLINE VIEW", 11.0, text_muted());
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if tool_chip(ui, "Expand All", false).clicked() { wc.collapsed_outline_ids.clear(); }
                });
            });
            ui.add_space(8.0);
            for bi in 0..word_data.blocks.len() {
                let hl = word_data.blocks[bi].heading_level();
                let bid = word_data.blocks[bi].id();
                if let Some(cl) = cur_collapsed_level {
                    if hl > 0 && hl <= cl { cur_collapsed_level = None; } else { continue; }
                }
                let is_collapsed = wc.collapsed_outline_ids.contains(&bid);
                if hl > 0 && is_collapsed { cur_collapsed_level = Some(hl); }

                let indent = match hl { 1 => 0.0, 2 => 20.0, 3 => 40.0, 4 => 0.0, _ => 56.0 };
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    if hl > 0 {
                        if tool_chip(ui, if is_collapsed { "▸" } else { "▾" }, is_collapsed).clicked() {
                            if is_collapsed { wc.collapsed_outline_ids.retain(|&id| id != bid); } else { wc.collapsed_outline_ids.push(bid); }
                        }
                    } else {
                        ui.label(RichText::new("•").size(12.0).color(text_muted()));
                    }
                    match &mut word_data.blocks[bi] {
                        DocBlock::Paragraph { text, props, .. } => {
                            let sz = match hl { 1 => 16.0, 2 => 14.0, 3 => 13.0, 4 => 18.0, _ => 12.5 };
                            if ui.add(egui::TextEdit::singleline(text).frame(false).desired_width(360.0).font(FontId::new(sz, if hl > 0 { semibold_family() } else { egui::FontFamily::Proportional }))).changed() {
                                dirty = true;
                            }
                            if tool_chip(ui, "←", false).on_hover_text("Promote").clicked() { props.heading_level = if props.heading_level <= 1 { 1 } else { props.heading_level - 1 }; dirty = true; }
                            if tool_chip(ui, "→", false).on_hover_text("Demote").clicked() { props.heading_level = (props.heading_level + 1).min(3); dirty = true; }
                        }
                        DocBlock::Table(t) => { ui.label(RichText::new(format!("[Table: {} ({}×{})]", t.caption, t.rows.len(), t.col_count())).size(12.0).color(accent_color())); }
                        DocBlock::Image { caption, .. } => { ui.label(RichText::new(format!("[Image: {caption}]")).size(12.0).color(accent_color())); }
                        DocBlock::Equation { latex, .. } => { ui.label(RichText::new(format!("[Equation: {latex}]")).size(12.0).family(mono_family()).color(accent_color())); }
                        DocBlock::Chart(c) => { ui.label(RichText::new(format!("[Chart: {}]", c.title)).size(12.0).color(accent_color())); }
                        DocBlock::SmartArt(s) => { ui.label(RichText::new(format!("[SmartArt: {}]", s.title)).size(12.0).color(accent_color())); }
                        DocBlock::WordArt(w) => { ui.label(RichText::new(format!("[WordArt: {}]", w.text)).size(12.0).strong().color(accent_color())); }
                        DocBlock::FormControl(f) => { ui.label(RichText::new(format!("[Field: {}]", f.label)).size(12.0).color(accent_color())); }
                        DocBlock::PageBreak { .. } => { ui.label(RichText::new("─── Page Break ───").size(11.0).color(text_muted())); }
                        DocBlock::SectionBreak { next_page, .. } => { ui.label(RichText::new(if *next_page { "═══ Section Break (Next Page) ═══" } else { "═══ Section Break (Continuous) ═══" }).size(11.0).color(accent_color())); }
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if bi + 1 < word_data.blocks.len() && tool_chip(ui, "↓", false).clicked() { move_req = Some((bi, 1)); }
                        if bi > 0 && tool_chip(ui, "↑", false).clicked() { move_req = Some((bi, -1)); }
                    });
                });
                ui.add_space(4.0);
            }
        });
    if let Some((idx, d)) = move_req && word_data.move_block(idx, d).is_some() { dirty = true; }
    dirty
}

/// Returns the deterministic egui widget Id for paragraph block `blk_id` (shared with `text_editor.rs` shortcuts!).
#[inline]
pub fn block_edit_id(doc_id: uuid::Uuid, blk_id: u32) -> egui::Id {
    egui::Id::new(("wc_blk_p", doc_id, blk_id))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ParaGalleyKey {
    blk_id: u32,
    text_hash: u64,
    text_len: usize,
    runs_hash: u64,
    wrap_bits: u32,
    zoom_bits: u32,
    ppp_bits: u32,
    fb_rev: u64,
    find_hash: u64,
    flags_packed: u32,
}

#[inline]
fn fast_hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

#[inline]
fn hash_runs(runs: &crate::engine::richtext::AttrRuns) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &(len, style) in runs {
        h ^= len as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
        let packed = (style.font as u64)
            | ((style.size_pt as u64) << 8)
            | ((style.flags as u64) << 16)
            | ((style.spacing as u8 as u64) << 24)
            | ((style.color as u64) << 32);
        h ^= packed ^ (style.bg as u64).rotate_left(17);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

/// UNIFIED Native Multi-Page Block-Flow Rich Document Canvas!
/// Zero-stutter per-paragraph Galley Caching, real FontBook typefaces, seamless Enter-split &
/// Backspace-merge across paragraph blocks, debounced typing Undo, caret-safe AutoFormat,
/// editable AllMarkup inline redlines, side-by-side book view, and page-bottom footnotes.
#[allow(clippy::too_many_arguments)]
pub fn show_block_flow_document(
    ui: &mut Ui,
    doc_id: uuid::Uuid,
    doc_title: &str,
    fb: &super::text_editor::FontBook,
    meta: &FlowMeta,
    setup: &PageSetup,
    word_data: &mut WordDocumentData,
    assets: &mut NotebookAssets,
    wc: &mut WordCraftState,
    find_query: &str,
    find_match_case: bool,
    paper: Color32,
    ink: Color32,
    page_w: f32,
    paper_h_px: f32,
    margins_px: (i8, i8, i8, i8),
    zoom: f32,
    web_or_draft: bool,
) -> (bool, usize) {
    let mut dirty = false;
    let read_only = word_data.read_only;
    let (m_top, m_right, m_bottom, m_left) = margins_px;
    let today = chrono::Local::now().format("%-d %B %Y").to_string();
    let has_header = !setup.header.trim().is_empty();
    let has_footer = !setup.footer.trim().is_empty();
    let side_by_side = wc.side_by_side && !web_or_draft && ui.available_width() > 760.0;
    let eff_page_w = if side_by_side {
        ((ui.available_width() - 28.0) * 0.5).min(page_w).max(300.0)
    } else {
        page_w
    };
    let inner_w = (eff_page_w - m_left as f32 - m_right as f32).max(160.0);
    let body_h = (paper_h_px - m_top as f32 - m_bottom as f32).max(240.0);

    let pages = if web_or_draft {
        let all_idx: Vec<usize> = (0..word_data.blocks.len()).collect();
        let all_slices: Vec<PageBlockSlice> = all_idx.iter().copied().map(PageBlockSlice::whole).collect();
        vec![crate::engine::wordcraft::PageSlice {
            column_slices: vec![all_slices],
            block_indices: all_idx,
            landscape: setup.landscape,
            columns: 1,
            footnotes: Vec::new(),
        }]
    } else {
        paginate_blocks(&word_data.blocks, body_h, inner_w, meta, setup, zoom)
    };
    let total_pages = pages.len().max(1);

    let baseline_lines: Vec<String> = word_data
        .baseline_text
        .as_deref()
        .map(|b| b.lines().map(str::to_owned).collect())
        .unwrap_or_default();

    let ac_opts = crate::engine::autocorrect::global_options();
    let find_low = if !find_query.is_empty() && !find_match_case {
        find_query.to_ascii_lowercase()
    } else {
        String::new()
    };
    let find_hash = if find_query.is_empty() {
        0
    } else {
        fast_hash_bytes(find_query.as_bytes()) ^ (u64::from(find_match_case) << 63)
    };
    let now_time = ui.ctx().input(|i| i.time);
    let dark_now = is_dark();
    let ppp_bits = ui.ctx().pixels_per_point().to_bits();

    let mut delete_idx: Option<usize> = None;
    let mut move_req: Option<(usize, isize)> = None;
    let mut add_para_after: Option<usize> = None;
    let mut add_para_before: Option<usize> = None;
    let mut dup_idx: Option<usize> = None;
    let mut toggle_fmt_req: Option<(usize, u8)> = None;
    let mut split_req: Option<(usize, usize)> = None;
    let mut merge_prev_req: Option<usize> = None;
    let mut nav_focus_delta: Option<(usize, isize)> = None;
    let mut pending_undo_snap: Option<(usize, String, crate::engine::richtext::AttrRuns)> = None;
    let mut delete_range_req: Option<(usize, usize)> = None;
    let mut bold_range_req: Option<(usize, usize)> = None;
    let mut delete_cross_req: Option<CrossBlockSelection> = None;
    let mut bold_cross_req: Option<CrossBlockSelection> = None;
    let primary_down = ui.input(|i| i.pointer.primary_down());
    if !primary_down {
        wc.drag_origin = None;
    }
    let mut eq_counter = 0usize;
    let mut line_counter = 0usize;
    let (theme_hdr_rgb, theme_acc_rgb) = word_data.theme.colors();
    let theme_hdr_col = Color32::from_rgba_unmultiplied(theme_hdr_rgb[0], theme_hdr_rgb[1], theme_hdr_rgb[2], 255);
    let theme_acc_col = Color32::from_rgba_unmultiplied(theme_acc_rgb[0], theme_acc_rgb[1], theme_acc_rgb[2], 255);

    // Apply any pending focus+caret jump request (e.g. after Enter-split, Backspace-merge, or Find jump)
    if let Some((target_bi, caret_c)) = wc.focus_block_req.take()
        && let Some(blk) = word_data.blocks.get(target_bi)
    {
        wc.active_block_idx = target_bi;
        wc.active_sel = (caret_c, caret_c);
        let eid = block_edit_id(doc_id, blk.id());
        let mut st = egui::TextEdit::load_state(ui.ctx(), eid).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(caret_c))));
        st.store(ui.ctx(), eid);
        ui.ctx().memory_mut(|m| m.request_focus(eid));
    }

    if let Some(cs) = wc.cross_sel.filter(|c| c.spans_multiple_blocks()) {
        let ((b0, c0), (b1, c1)) = cs.ordered();
        Frame::new()
            .fill(fill_soft())
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 4))
            .stroke(Stroke::new(1.0_f32, accent_color().gamma_multiply(0.55)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Cross-paragraph selection (B{}:{} → B{}:{})", b0 + 1, c0, b1 + 1, c1)).size(11.5).strong().color(accent_color()));
                    if tool_chip(ui, "Copy", false).clicked() {
                        ui.ctx().copy_text(cs.extract_text(&word_data.blocks));
                    }
                    if !read_only && tool_chip(ui, "Bold", false).clicked() {
                        bold_cross_req = Some(cs);
                    }
                    if !read_only && tool_chip(ui, "Delete & Merge", false).clicked() {
                        delete_cross_req = Some(cs);
                    }
                    if tool_chip(ui, "Clear", false).clicked() {
                        wc.cross_sel = None;
                    }
                });
            });
        ui.add_space(6.0);
    }

    if let Some((ra, rb)) = wc.block_range_sel {
        let (lo, hi) = (ra.min(rb), ra.max(rb).min(word_data.blocks.len().saturating_sub(1)));
        Frame::new()
            .fill(fill_soft())
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 4))
            .stroke(Stroke::new(1.0_f32, accent_color().gamma_multiply(0.45)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Selected blocks {}–{}", lo + 1, hi + 1)).size(11.5).strong().color(accent_color()));
                    if tool_chip(ui, "Copy Range", false).clicked() {
                        let joined: String = word_data.blocks[lo..=hi]
                            .iter()
                            .filter_map(|b| match b {
                                DocBlock::Paragraph { text, .. } => Some(text.as_str()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.ctx().copy_text(joined);
                    }
                    if !read_only && tool_chip(ui, "Bold Range", false).clicked() {
                        bold_range_req = Some((lo, hi));
                    }
                    if !read_only && tool_chip(ui, "Delete Range", false).clicked() {
                        delete_range_req = Some((lo, hi));
                    }
                    if tool_chip(ui, "Clear", false).clicked() {
                        wc.block_range_sel = None;
                    }
                });
            });
        ui.add_space(6.0);
    }

    let mut render_one_page = |ui: &mut Ui,
                               page_idx: usize,
                               slice: &crate::engine::wordcraft::PageSlice,
                               word_data: &mut WordDocumentData,
                               assets: &mut NotebookAssets,
                               wc: &mut WordCraftState| {
        let page_land = !web_or_draft && slice.landscape != setup.landscape;
        let this_inner_w = if page_land && !side_by_side {
            (inner_w * 1.28).min(ui.available_width() - 48.0).max(inner_w)
        } else {
            inner_w
        };
        let this_body_h = if page_land { (body_h * 0.74).max(220.0) } else { body_h };
        let hdr_tmpl = setup.header_for_page(page_idx + 1);
        let ftr_tmpl = setup.footer_for_page(page_idx + 1);
        let _ = (has_header, has_footer);

        let page_frame = Frame::new()
            .fill(paper)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin { left: m_left, right: m_right, top: m_top, bottom: m_bottom })
            .shadow(Shadow { offset: [0, 8], blur: 28, spread: 2, color: Color32::from_black_alpha(72) })
            .show(ui, |ui| {
                ui.set_width(this_inner_w);
                if !web_or_draft { ui.set_min_height(this_body_h); }

                if !hdr_tmpl.trim().is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(PageSetup::expand(hdr_tmpl, page_idx + 1, total_pages, doc_title, &today)).size(10.0 * zoom.max(0.8)).color(ink.gamma_multiply(0.55)));
                    });
                    ui.add_space(8.0);
                }

                let mut render_block_list = |ui: &mut Ui,
                                             blk_slices: &[PageBlockSlice],
                                             word_data: &mut WordDocumentData,
                                             assets: &mut NotebookAssets,
                                             wc: &mut WordCraftState| {
                    let ac_col = accent_color();
                    let block_count = word_data.blocks.len();
                    for &bslice in blk_slices {
                        let bi = bslice.block_idx;
                        let _is_active = wc.active_block_idx == bi;
                        let in_range_sel = wc.block_range_sel.is_some_and(|(a, b)| bi >= a.min(b) && bi <= a.max(b));
                        let blk_id = word_data.blocks[bi].id();

                        match &mut word_data.blocks[bi] {
                            DocBlock::Paragraph { text, runs, props, .. } => {
                                if props.space_before_pt > 0.0 {
                                    ui.add_space(props.space_before_pt * zoom.clamp(0.7, 1.5));
                                }
                                let ind_l = (props.indent_left_mm * 3.78 * zoom).clamp(0.0, 140.0);
                                let ind_r = (props.indent_right_mm * 3.78 * zoom).clamp(0.0, 140.0);
                                let eff_align = props.align.unwrap_or(meta.align);
                                let hl = if props.heading_level > 0 {
                                    props.heading_level
                                } else {
                                    let tr = text.trim_start();
                                    if tr.starts_with("# ") { 1 } else if tr.starts_with("## ") { 2 } else if tr.starts_with("### ") { 3 } else { 0 }
                                };
                                let base_pt = match hl {
                                    1 => meta.default_size_pt as f32 + 7.0,
                                    2 => meta.default_size_pt as f32 + 4.0,
                                    3 => meta.default_size_pt as f32 + 2.0,
                                    4 => meta.default_size_pt as f32 + 12.0,
                                    _ => meta.default_size_pt as f32,
                                };
                                let pt_px = base_pt * 1.333 * zoom;
                                let def_fam = fb.family(meta.default_font, if hl > 0 { BOLD } else { 0 });
                                let base_font = FontId::new(pt_px, def_fam);

                                let show_original = word_data.track_changes && word_data.markup_mode == MarkupMode::Original;
                                let is_revised = word_data.track_changes && baseline_lines.get(bi).is_some_and(|b| b != text);
                                let show_inline_redlines = is_revised && word_data.markup_mode == MarkupMode::AllMarkup;

                                // In `AllMarkup`, paint an inline redline diff strip ABOVE the still-editable paragraph!
                                if show_inline_redlines {
                                    let old_s = baseline_lines.get(bi).map(String::as_str).unwrap_or("");
                                    let mut rjob = egui::text::LayoutJob::default();
                                    let small_f = FontId::proportional((pt_px * 0.78).clamp(10.0, 13.0));
                                    for op in inline_word_diff(old_s, text) {
                                        match op {
                                            InlineDiffOp::Equal(s) => rjob.append(s, 0.0, egui::TextFormat { font_id: small_f.clone(), color: ink.gamma_multiply(0.65), ..Default::default() }),
                                            InlineDiffOp::Delete(s) => rjob.append(s, 0.0, egui::TextFormat { font_id: small_f.clone(), color: ACCENT_DANGER, strikethrough: Stroke::new(1.1_f32, ACCENT_DANGER), ..Default::default() }),
                                            InlineDiffOp::Insert(s) => rjob.append(s, 0.0, egui::TextFormat { font_id: small_f.clone(), color: ACCENT_SUCCESS, underline: Stroke::new(1.1_f32, ACCENT_SUCCESS), ..Default::default() }),
                                        }
                                    }
                                    Frame::new()
                                        .fill(paper.lerp_to_gamma(ACCENT_DANGER, 0.08))
                                        .stroke(Stroke::new(1.0_f32, ACCENT_DANGER.gamma_multiply(0.28)))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.label(rjob);
                                        });
                                }

                                let eid = block_edit_id(doc_id, blk_id);
                                let has_focus_before = ui.ctx().memory(|m| m.has_focus(eid));
                                // Consume seamless Enter-split, Backspace-merge, and Up/Down cross-block navigation BEFORE TextEdit handles them!
                                if has_focus_before && !read_only {
                                    let cur_range = egui::TextEdit::load_state(ui.ctx(), eid).and_then(|st| st.cursor.char_range());
                                    if let Some(cr) = cur_range && cr.primary.index == cr.secondary.index {
                                        let cpos = cr.primary.index;
                                        let p_len = char_len(text);
                                        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                                            split_req = Some((bi, cpos));
                                        } else if cpos == 0 && bi > 0 && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)) {
                                            merge_prev_req = Some(bi);
                                        } else if cpos == 0 && bi > 0 && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                                            nav_focus_delta = Some((bi, -1));
                                        } else if cpos >= p_len && bi + 1 < block_count && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                                            nav_focus_delta = Some((bi, 1));
                                        }
                                    }
                                }

                                let p_frame = ui.horizontal(|ui| {
                                    if ind_l > 0.5 { ui.add_space(ind_l); }
                                    let avail = (ui.available_width() - ind_r).max(80.0);
                                    ui.allocate_ui_with_layout(Vec2::new(avail, 0.0), egui::Layout::top_down(Align::Min), |ui| {
                                        if show_original {
                                            let orig = baseline_lines.get(bi).map(String::as_str).unwrap_or(text.as_str());
                                            ui.label(RichText::new(orig).font(base_font.clone()).color(ink));
                                        } else {
                                            let prev_text = text.clone();
                                            let halign = match eff_align { 1 => Align::Center, 2 => Align::RIGHT, _ => Align::LEFT };
                                            let show_inv = wc.show_invisibles;
                                            let active_tab_stop = props.tab_stops.first().copied();
                                            let runs_hash = hash_runs(runs);
                                            let ts_bits = active_tab_stop.map_or(0u32, |t| ((t.pos_mm.round() as u32) << 4) | (t.align as u32) | ((t.leader as u32) << 2));
                                            let flags_packed = (eff_align as u32)
                                                | ((hl as u32) << 4)
                                                | ((show_inv as u32) << 8)
                                                | ((dark_now as u32) << 9)
                                                | ((meta.default_font as u32) << 10)
                                                | ((meta.default_size_pt as u32) << 18)
                                                ^ ts_bits.rotate_left(13);

                                            let mut layouter = |ui: &Ui, s: &str, wrap_w: f32| -> std::sync::Arc<egui::Galley> {
                                                let gkey = ParaGalleyKey {
                                                    blk_id,
                                                    text_hash: fast_hash_bytes(s.as_bytes()),
                                                    text_len: s.len(),
                                                    runs_hash,
                                                    wrap_bits: wrap_w.to_bits(),
                                                    zoom_bits: zoom.to_bits(),
                                                    ppp_bits,
                                                    fb_rev: fb.rev,
                                                    find_hash,
                                                    flags_packed,
                                                };
                                                thread_local! {
                                                    static GALLEY_CACHE: std::cell::RefCell<rustc_hash::FxHashMap<ParaGalleyKey, std::sync::Arc<egui::Galley>>> =
                                                        std::cell::RefCell::new(rustc_hash::FxHashMap::default());
                                                }
                                                if let Some(hit) = GALLEY_CACHE.with(|c| c.borrow().get(&gkey).cloned()) {
                                                    return hit;
                                                }
                                                let decoded = decode_runs(runs, char_len(s));
                                                let mut job = egui::text::LayoutJob::default();
                                                job.wrap.max_width = wrap_w.min(avail);
                                                job.halign = halign;
                                                job.justify = eff_align == 3;
                                                let q_len = find_query.chars().count();
                                                let chars: Vec<char> = s.chars().collect();
                                                let mut match_mask = if q_len > 0 { vec![false; chars.len()] } else { Vec::new() };
                                                if q_len > 0 && !s.is_empty() {
                                                    if find_match_case {
                                                        for (b_idx, _) in s.match_indices(find_query) {
                                                            let c0 = s[..b_idx].chars().count();
                                                            for m in match_mask.iter_mut().skip(c0).take(q_len) { *m = true; }
                                                        }
                                                    } else {
                                                        let low = s.to_ascii_lowercase();
                                                        for (b_idx, _) in low.match_indices(&find_low) {
                                                            let c0 = low[..b_idx].chars().count();
                                                            for m in match_mask.iter_mut().skip(c0).take(q_len) { *m = true; }
                                                        }
                                                    }
                                                }
                                                if chars.is_empty() {
                                                    job.append("", 0.0, egui::TextFormat { font_id: base_font.clone(), color: ink, line_height: Some(pt_px * 1.26 * meta.line_spacing), ..Default::default() });
                                                }
                                                let mut i = 0usize;
                                                while i < chars.len() {
                                                    let st = decoded.get(i).copied().unwrap_or_default();
                                                    let m_on = match_mask.get(i).copied().unwrap_or(false);
                                                    let mut j = i + 1;
                                                    while j < chars.len()
                                                        && decoded.get(j).copied().unwrap_or_default() == st
                                                        && match_mask.get(j).copied().unwrap_or(false) == m_on
                                                    {
                                                        j += 1;
                                                    }
                                                    let seg: String = chars[i..j].iter().collect();
                                                    let eff_font = if st.font == 0 { meta.default_font } else { st.font };
                                                    let eff_flags = if hl > 0 { st.flags | BOLD } else { st.flags };
                                                    let eff_sz = if st.size_pt > 0 { st.size_pt as f32 * 1.333 * zoom } else { pt_px };
                                                    let script = st.has(SUPER) || st.has(SUB);
                                                    let fpx = eff_sz * if script { 0.68 } else { 1.0 };
                                                    let fam = fb.family(eff_font, eff_flags);
                                                    let col = if st.color != 0 {
                                                        let c = u32_rgb(st.color);
                                                        Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 255)
                                                    } else if hl > 0 && meta.paper != 2 {
                                                        theme_hdr_col
                                                    } else {
                                                        ink
                                                    };
                                                    let bg = if m_on {
                                                        ac_col.gamma_multiply(0.32)
                                                    } else if st.bg != 0 {
                                                        let c = u32_rgb(st.bg);
                                                        Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 160)
                                                    } else {
                                                        Color32::TRANSPARENT
                                                    };
                                                    let line_s = Stroke::new((fpx / 14.0).max(1.0), col);
                                                    let fmt = egui::TextFormat {
                                                        font_id: FontId::new(fpx, fam),
                                                        color: col,
                                                        background: bg,
                                                        italics: st.has(ITALIC) && !fb.is_loaded(eff_font),
                                                        underline: if st.has(UNDERLINE) { line_s } else { Stroke::NONE },
                                                        strikethrough: if st.has(STRIKE) { line_s } else { Stroke::NONE },
                                                        line_height: Some(eff_sz * 1.26 * meta.line_spacing),
                                                        extra_letter_spacing: st.spacing as f32 / 10.0 * 1.333 * zoom,
                                                        valign: if st.has(SUPER) { Align::TOP } else if st.has(SUB) { Align::BOTTOM } else { Align::Center },
                                                    };
                                                    // Keep exact 1:1 character count with `text` so TextEdit CCursor never drifts!
                                                    let display = if show_inv {
                                                        seg.replace(' ', "·").replace('\t', "→")
                                                    } else {
                                                        seg
                                                    };
                                                    job.append(&display, 0.0, fmt);
                                                    i = j;
                                                }
                                                if show_inv {
                                                    job.append(" ¶", 0.0, egui::TextFormat { font_id: base_font.clone(), color: ac_col.gamma_multiply(0.55), ..Default::default() });
                                                }
                                                let g = ui.fonts(|f| f.layout_job(job));
                                                GALLEY_CACHE.with(|c| {
                                                    let mut m = c.borrow_mut();
                                                    if m.len() > 512 { m.clear(); }
                                                    m.insert(gkey, std::sync::Arc::clone(&g));
                                                });
                                                g
                                            };

                                            // Mid-paragraph page split without duplicating lines:
                                            // When unfocused, both Page 1 (0..l1) and continuation pages (l0..l1) paint rich clipped slices of the cached galley;
                                            // clicking any slice focuses the live TextEdit on Page 1 cleanly!
                                            if let Some((l0, l1)) = bslice.line_range {
                                                if l0 > 0 {
                                                    if has_focus_before {
                                                        ui.label(RichText::new("↳ editing full paragraph on previous page…").size(9.5).italics().color(text_muted()));
                                                    } else {
                                                        let full_g = layouter(ui, text, avail);
                                                        let end_r = l1.min(full_g.rows.len());
                                                        if l0 < end_r {
                                                            let y0 = full_g.rows[l0].rect.top();
                                                            let y1 = full_g.rows[end_r - 1].rect.bottom();
                                                            let h = (y1 - y0).max(16.0);
                                                            ui.label(RichText::new("↳ continued from previous page").size(9.5).italics().color(text_muted()));
                                                            let (clip_r, resp) = ui.allocate_exact_size(vec2(avail, h), Sense::click());
                                                            ui.painter().with_clip_rect(clip_r).galley(pos2(clip_r.left(), clip_r.top() - y0), full_g, ink);
                                                            if resp.clicked() {
                                                                wc.focus_block_req = Some((bi, char_len(text)));
                                                            }
                                                        }
                                                    }
                                                    return;
                                                } else if !has_focus_before {
                                                    let full_g = layouter(ui, text, avail);
                                                    let end_r = l1.min(full_g.rows.len());
                                                    if end_r > 0 && end_r < full_g.rows.len() {
                                                        let h = full_g.rows[end_r - 1].rect.bottom().max(16.0);
                                                        let (clip_r, resp) = ui.allocate_exact_size(vec2(avail, h), Sense::click());
                                                        ui.painter().with_clip_rect(clip_r).galley(clip_r.min, full_g, ink);
                                                        if resp.clicked() {
                                                            wc.focus_block_req = Some((bi, 0));
                                                        }
                                                        return;
                                                    }
                                                }
                                            }
                                            let mut out = egui::TextEdit::multiline(text)
                                                .id(eid)
                                                .frame(false)
                                                .interactive(!read_only)
                                                .layouter(&mut layouter)
                                                .desired_width(avail)
                                                .desired_rows(1)
                                                .hint_text(if bi == 0 { "Start writing…" } else { "" })
                                                .show(ui);

                                            // Paint crisp ruler tab-stop leaders (Dots / Dashes / Underscore) directly across each `\t` span with zero caret drift!
                                            if let Some(ts) = active_tab_stop
                                                && ts.leader != TabLeader::None
                                                && !wc.show_invisibles
                                                && text.contains('\t')
                                            {
                                                let off = out.galley_pos.to_vec2();
                                                let ldr_col = ink.gamma_multiply(0.42);
                                                for (cidx, ch) in text.chars().enumerate() {
                                                    if ch == '\t' {
                                                        let ra = out.galley.pos_from_ccursor(egui::text::CCursor::new(cidx)).translate(off);
                                                        let rb = out.galley.pos_from_ccursor(egui::text::CCursor::new(cidx + 1)).translate(off);
                                                        let x0 = ra.left() + 2.0;
                                                        let x1 = rb.left() - 2.0;
                                                        let y = ra.bottom() - 3.5;
                                                        if x1 > x0 + 4.0 && (ra.bottom() - rb.bottom()).abs() < 6.0 {
                                                            match ts.leader {
                                                                TabLeader::Dots => {
                                                                    let mut x = x0;
                                                                    while x < x1 {
                                                                        ui.painter().circle_filled(pos2(x, y), 0.9, ldr_col);
                                                                        x += 4.0;
                                                                    }
                                                                }
                                                                TabLeader::Dashes => {
                                                                    let mut x = x0;
                                                                    while x + 3.0 < x1 {
                                                                        ui.painter().line_segment([pos2(x, y), pos2((x + 3.5).min(x1), y)], Stroke::new(1.0_f32, ldr_col));
                                                                        x += 6.0;
                                                                    }
                                                                }
                                                                TabLeader::Underscore => {
                                                                    ui.painter().line_segment([pos2(x0, y + 1.5), pos2(x1, y + 1.5)], Stroke::new(1.0_f32, ldr_col));
                                                                }
                                                                TabLeader::None => {}
                                                            }
                                                        }
                                                    }
                                                }
                                            }

                                            if let Some(ptr) = ui.ctx().pointer_latest_pos() && out.response.rect.expand(4.0).contains(ptr) {
                                                let c_at_ptr = out.galley.cursor_from_pos(ptr - out.galley_pos).ccursor.index;
                                                if ui.input(|i| i.pointer.primary_pressed()) {
                                                    wc.drag_origin = Some((bi, c_at_ptr));
                                                    wc.cross_sel = None;
                                                } else if primary_down
                                                    && let Some((ob, oc)) = wc.drag_origin
                                                    && ob != bi
                                                {
                                                    wc.cross_sel = Some(CrossBlockSelection {
                                                        anchor_block: ob,
                                                        anchor_char: oc,
                                                        focus_block: bi,
                                                        focus_char: c_at_ptr,
                                                    });
                                                }
                                            }
                                            if let Some(cs) = wc.cross_sel.filter(|c| c.spans_multiple_blocks()) {
                                                let ((b0, c0), (b1, c1)) = cs.ordered();
                                                if bi >= b0 && bi <= b1 {
                                                    let plen = char_len(text);
                                                    let sa = if bi == b0 { c0.min(plen) } else { 0 };
                                                    let sb = if bi == b1 { c1.min(plen) } else { plen };
                                                    if sa < sb {
                                                        let off = out.galley_pos.to_vec2();
                                                        let ra = out.galley.pos_from_ccursor(egui::text::CCursor::new(sa)).translate(off);
                                                        let rb = out.galley.pos_from_ccursor(egui::text::CCursor::new(sb)).translate(off);
                                                        ui.painter().rect_filled(ra.union(rb), CornerRadius::same(2), ac_col.gamma_multiply(0.24));
                                                    }
                                                }
                                            }

                                            if out.response.clicked() && ui.input(|i| i.modifiers.shift) {
                                                wc.block_range_sel = Some((wc.active_block_idx, bi));
                                            }
                                            if out.response.has_focus() || out.response.clicked() {
                                                if wc.active_block_idx != bi {
                                                    if !ui.input(|i| i.modifiers.shift) {
                                                        wc.block_range_sel = None;
                                                    }
                                                    wc.active_block_idx = bi;
                                                    wc.typing_style = None;
                                                }
                                                if let Some(cr) = out.cursor_range {
                                                    let a = cr.primary.ccursor.index;
                                                    let b = cr.secondary.ccursor.index;
                                                    if (a.min(b), a.max(b)) != wc.active_sel && !out.response.changed() {
                                                        wc.typing_style = None;
                                                    }
                                                    wc.active_sel = (a.min(b), a.max(b));
                                                }
                                            }
                                            if !read_only {
                                                super::widgets::clean_context_menu(&out.response, ("wc_ctx", bi), |ui| {
                                                    ui.set_min_width(162.0);
                                                    egui::Frame::new()
                                                        .fill(fill_soft())
                                                        .corner_radius(CornerRadius::same(6))
                                                        .inner_margin(Margin::symmetric(5, 3))
                                                        .stroke(Stroke::new(1.0_f32, border_subtle()))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                ui.spacing_mut().item_spacing.x = 2.5;
                                                                if ui.add(egui::Button::new(RichText::new("B").strong().size(10.5)).min_size(Vec2::splat(19.0)).corner_radius(CornerRadius::same(4))).on_hover_text("Bold (Ctrl+B)").clicked() {
                                                                    toggle_fmt_req = Some((bi, BOLD));
                                                                    ui.close_menu();
                                                                }
                                                                if ui.add(egui::Button::new(RichText::new("I").italics().size(10.5)).min_size(Vec2::splat(19.0)).corner_radius(CornerRadius::same(4))).on_hover_text("Italic (Ctrl+I)").clicked() {
                                                                    toggle_fmt_req = Some((bi, ITALIC));
                                                                    ui.close_menu();
                                                                }
                                                                if ui.add(egui::Button::new(RichText::new("U").underline().size(10.5)).min_size(Vec2::splat(19.0)).corner_radius(CornerRadius::same(4))).on_hover_text("Underline (Ctrl+U)").clicked() {
                                                                    toggle_fmt_req = Some((bi, UNDERLINE));
                                                                    ui.close_menu();
                                                                }
                                                                if ui.add(egui::Button::new(RichText::new("S").strikethrough().size(10.5)).min_size(Vec2::splat(19.0)).corner_radius(CornerRadius::same(4))).on_hover_text("Strikethrough").clicked() {
                                                                    toggle_fmt_req = Some((bi, STRIKE));
                                                                    ui.close_menu();
                                                                }
                                                                ui.separator();
                                                                if super::icons::dark_icon_button(ui, IconKind::StickyNote, false, "Add Comment", 19.0).clicked() {
                                                                    wc.active_block_idx = bi;
                                                                    wc.drawer = WordDrawer::Comments;
                                                                    ui.close_menu();
                                                                }
                                                                if super::icons::dark_icon_button(ui, IconKind::Copy, false, "Copy", 19.0).clicked() {
                                                                    let sel_text = {
                                                                        let (a, b) = wc.active_sel;
                                                                        let chars: Vec<char> = text.chars().collect();
                                                                        if a < b && b <= chars.len() { chars[a..b].iter().collect() } else { text.clone() }
                                                                    };
                                                                    ui.ctx().copy_text(sel_text);
                                                                    ui.close_menu();
                                                                }
                                                            });
                                                        });
                                                    ui.add_space(4.0);
                                                    super::widgets::menu_title(ui, "Paragraph");
                                                    if super::widgets::cmd_row(ui, IconKind::Copy, "Copy", false).clicked() {
                                                        let sel_text = {
                                                            let (a, b) = wc.active_sel;
                                                            let chars: Vec<char> = text.chars().collect();
                                                            if a < b && b <= chars.len() {
                                                                chars[a..b].iter().collect()
                                                            } else {
                                                                text.clone()
                                                            }
                                                        };
                                                        ui.ctx().copy_text(sel_text);
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::Cut, "Cut", false).clicked() {
                                                        let (a, b) = wc.active_sel;
                                                        let chars: Vec<char> = text.chars().collect();
                                                        let (lo, hi) = if a < b && b <= chars.len() { (a, b) } else { (0, chars.len()) };
                                                        let cut_s: String = chars[lo..hi].iter().collect();
                                                        ui.ctx().copy_text(cut_s);
                                                        let mut attrs_mut = decode_runs(runs, chars.len());
                                                        crate::engine::richtext::replace_range(text, &mut attrs_mut, lo, hi, "", Default::default());
                                                        *runs = encode_runs(&attrs_mut);
                                                        dirty = true;
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::Paste, "Paste", false).clicked() {
                                                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                                                        wc.focus_block_req = Some((bi, wc.active_sel.0));
                                                        ui.ctx().memory_mut(|m| m.request_focus(eid));
                                                        ui.close_menu();
                                                    }
                                                    ui.separator();
                                                    if super::widgets::cmd_row(ui, IconKind::TextBox, "Bold  (Ctrl+B)", false).clicked() {
                                                        toggle_fmt_req = Some((bi, BOLD));
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::TextBox, "Italic  (Ctrl+I)", false).clicked() {
                                                        toggle_fmt_req = Some((bi, ITALIC));
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::TextBox, "Underline  (Ctrl+U)", false).clicked() {
                                                        toggle_fmt_req = Some((bi, UNDERLINE));
                                                        ui.close_menu();
                                                    }
                                                    ui.separator();
                                                    if super::widgets::cmd_row(ui, IconKind::Plus, "Insert Paragraph Above", false).clicked() {
                                                        add_para_before = Some(bi);
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::Plus, "Insert Paragraph Below", false).clicked() {
                                                        add_para_after = Some(bi);
                                                        ui.close_menu();
                                                    }
                                                    if bi > 0 && super::widgets::cmd_row(ui, IconKind::ChevronUp, "Move Up", false).clicked() {
                                                        move_req = Some((bi, -1));
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::ChevronDown, "Move Down", false).clicked() {
                                                        move_req = Some((bi, 1));
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::Duplicate, "Duplicate Block", false).clicked() {
                                                        dup_idx = Some(bi);
                                                        ui.close_menu();
                                                    }
                                                    if super::widgets::cmd_row(ui, IconKind::StickyNote, "Add Comment", false).clicked() {
                                                        wc.active_block_idx = bi;
                                                        wc.drawer = WordDrawer::Comments;
                                                        ui.close_menu();
                                                    }
                                                    ui.separator();
                                                    if super::widgets::cmd_row(ui, IconKind::Trash, "Delete Block", true).clicked() {
                                                        delete_idx = Some(bi);
                                                        ui.close_menu();
                                                    }
                                                });
                                            }
                                            if setup.line_numbers {
                                                let ln_col = ink.gamma_multiply(0.38);
                                                for row in &out.galley.rows {
                                                    line_counter += 1;
                                                    let y = out.galley_pos.y + row.rect.center().y;
                                                    ui.painter().text(pos2(out.galley_pos.x - 10.0, y), Align2::RIGHT_CENTER, format!("{line_counter}"), FontId::monospace(9.0 * zoom.max(0.8)), ln_col);
                                                }
                                            }
                                            // Memoized per-paragraph wavy proofreading underlines (0 work on unchanged frames!)
                                            if ac_opts.enabled && !text.trim().is_empty() && !show_inv {
                                                thread_local! {
                                                    static BLK_AC: std::cell::RefCell<(AutocorrectPipeline, rustc_hash::FxHashMap<(u32, u64, crate::engine::autocorrect::CheckOptions), Vec<TextFix>>)> =
                                                        std::cell::RefCell::new((AutocorrectPipeline::default(), rustc_hash::FxHashMap::default()));
                                                }
                                                let fp = AutocorrectPipeline::fingerprint(text);
                                                let fixes = BLK_AC.with(|c| {
                                                    let mut g = c.borrow_mut();
                                                    let key = (blk_id, fp, ac_opts);
                                                    if let Some(cached) = g.1.get(&key) {
                                                        cached.clone()
                                                    } else {
                                                        g.0.options = ac_opts;
                                                        let f = g.0.check(text);
                                                        if g.1.len() > 256 { g.1.clear(); }
                                                        g.1.insert(key, f.clone());
                                                        f
                                                    }
                                                });
                                                paint_wavy_underlines(ui.painter(), &out.galley, out.galley_pos, text, &fixes);
                                            }
                                            if out.response.changed() {
                                                // Record deferred Undo snapshot (zero E0502 borrow conflict with &mut word_data.blocks[bi]!)
                                                if (now_time - wc.last_type_snap_t > 0.7 || wc.block_undo.is_empty()) && pending_undo_snap.is_none() {
                                                    pending_undo_snap = Some((bi, prev_text.clone(), runs.clone()));
                                                    wc.last_type_snap_t = now_time;
                                                }
                                                let mut attrs_mut = decode_runs(runs, char_len(&prev_text));
                                                sync_attrs(&prev_text, text, &mut attrs_mut, wc.typing_style);
                                                // Caret-safe local AutoFormat (only replaces punctuation immediately before caret & shifts CCursor!)
                                                if wc.smart_autoformat
                                                    && let Some(cr) = out.cursor_range
                                                    && cr.primary.ccursor.index == cr.secondary.ccursor.index
                                                {
                                                    let caret = cr.primary.ccursor.index;
                                                    if caret > 0 {
                                                        let c_byte = text.char_indices().nth(caret).map(|(b, _)| b).unwrap_or(text.len());
                                                        let just = &text[..c_byte];
                                                        let repl: Option<(usize, &str)> = if just.ends_with("---") { Some((3, "\u{2014}")) }
                                                        else if just.ends_with("...") { Some((3, "\u{2026}")) }
                                                        else if just.ends_with("(c)") || just.ends_with("(C)") { Some((3, "\u{00A9}")) }
                                                        else if just.ends_with("(r)") || just.ends_with("(R)") { Some((3, "\u{00AE}")) }
                                                        else if just.ends_with("(tm)") || just.ends_with("(TM)") { Some((4, "\u{2122}")) }
                                                        else if let Some(last_c) = just.chars().next_back().filter(|c| *c == '"' || *c == '\'') {
                                                            let prev_c = just[..just.len() - last_c.len_utf8()].chars().next_back();
                                                            crate::engine::wordcraft::smart_quote(prev_c, last_c).map(|q| (1, q))
                                                        } else { None };
                                                        if let Some((del_c, ins_s)) = repl && caret >= del_c {
                                                            let start_c = caret - del_c;
                                                            let st = attrs_mut.get(start_c).copied().unwrap_or_default();
                                                            crate::engine::richtext::replace_range(text, &mut attrs_mut, start_c, caret, ins_s, st);
                                                            let new_c = start_c + char_len(ins_s);
                                                            out.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(new_c))));
                                                            out.state.clone().store(ui.ctx(), eid);
                                                            wc.active_sel = (new_c, new_c);
                                                        }
                                                    }
                                                }
                                                *runs = encode_runs(&attrs_mut);
                                                dirty = true;
                                            }
                                        }
                                    });
                                });

                                let pr = p_frame.response.rect;
                                if in_range_sel {
                                    ui.painter().rect_filled(pr.expand2(vec2(4.0, 1.0)), CornerRadius::same(4), ac_col.gamma_multiply(0.14));
                                }
                                if props.quote_bar {
                                    ui.painter().line_segment([pos2(pr.left() + ind_l - 6.0, pr.top() + 2.0), pos2(pr.left() + ind_l - 6.0, pr.bottom() - 2.0)], Stroke::new(3.0_f32, theme_acc_col));
                                }
                                if is_revised && word_data.markup_mode != MarkupMode::NoMarkup {
                                    ui.painter().line_segment([pos2(pr.left() - 8.0, pr.top()), pos2(pr.left() - 8.0, pr.bottom())], Stroke::new(2.4_f32, ACCENT_DANGER));
                                }
                                if let Some(c) = word_data.comments.iter().find(|c| !c.resolved && c.block_id == blk_id) {
                                    let badge = Rect::from_center_size(pos2(pr.right() + 10.0, pr.center().y), vec2(18.0, 18.0));
                                    let r = ui.interact(badge, ui.id().with(("wc_bm_c", c.id)), Sense::click());
                                    ui.painter().rect_filled(badge, CornerRadius::same(4), ac_col);
                                    ui.painter().text(badge.center(), Align2::CENTER_CENTER, format!("{}", c.id), FontId::monospace(9.5), Color32::WHITE);
                                    if r.on_hover_text(format!("{}: {}", c.author, c.body)).clicked() { wc.drawer = WordDrawer::Comments; }
                                }
                                ui.add_space(props.space_after_pt.unwrap_or(setup.para_after_pt).clamp(2.0, 36.0) * 0.65);
                            }
                            DocBlock::Table(tbl) => {
                                let mut del_tbl = false;
                                if render_inline_table(ui, tbl, bslice.row_range, read_only, &mut del_tbl) { dirty = true; }
                                if del_tbl { delete_idx = Some(bi); }
                                ui.add_space(8.0);
                            }
                            DocBlock::Image { id, asset_key, width_pct, wrap, side_note, caption, .. } => {
                                let obj_id = *id;
                                Frame::new()
                                    .fill(fill_soft())
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(12))
                                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                                    .show(ui, |ui| {
                                        let tex_id = egui::Id::new(("wc_blk_img", obj_id, asset_key.as_str()));
                                        // `Some(None)` remembers an undecodable image so it is not re-decoded every frame.
                                        let tex = ui.ctx().data(|d| d.get_temp::<Option<egui::TextureHandle>>(tex_id)).unwrap_or_else(|| {
                                            let bytes = assets.files.materialize_lazy(asset_key)?;
                                            let th = image::load_from_memory(&bytes).ok().map(|img| img.into_rgba8()).and_then(|img| {
                                                let ci = crate::engine::pdf_view::safe_color_image_rgba([img.width() as usize, img.height() as usize], img.as_raw())?;
                                                crate::engine::pdf_view::safe_load_texture(ui.ctx(), format!("wc_bimg_{obj_id}"), ci, egui::TextureOptions::LINEAR)
                                            });
                                            ui.ctx().data_mut(|d| d.insert_temp(tex_id, th.clone()));
                                            th
                                        });
                                        let paint_pic = |ui: &mut Ui, max_w: f32| {
                                            if let Some(th) = &tex {
                                                let sz = th.size_vec2();
                                                let w = max_w.max(84.0);
                                                let h = w * (sz.y / sz.x.max(1.0));
                                                ui.image(egui::load::SizedTexture::new(th.id(), vec2(w, h)));
                                            }
                                        };
                                        match *wrap {
                                            ImageWrap::Inline => { ui.vertical_centered(|ui| { paint_pic(ui, ui.available_width() * width_pct.clamp(0.2, 1.0)); }); }
                                            ImageWrap::FloatLeft => {
                                                ui.columns(2, |cs| {
                                                    let w = cs[0].available_width() * width_pct.clamp(0.4, 1.0);
                                                    paint_pic(&mut cs[0], w);
                                                    if cs[1].add(egui::TextEdit::multiline(side_note).frame(false).interactive(!read_only).hint_text("Wrapped text beside figure…").desired_rows(4)).changed() { dirty = true; }
                                                });
                                            }
                                            ImageWrap::FloatRight => {
                                                ui.columns(2, |cs| {
                                                    if cs[0].add(egui::TextEdit::multiline(side_note).frame(false).interactive(!read_only).hint_text("Wrapped text beside figure…").desired_rows(4)).changed() { dirty = true; }
                                                    let w = cs[1].available_width() * width_pct.clamp(0.4, 1.0);
                                                    paint_pic(&mut cs[1], w);
                                                });
                                            }
                                        }
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            if read_only {
                                                ui.label(RichText::new(caption.as_str()).size(11.5).italics().color(text_secondary()));
                                            } else {
                                                if ui.add(egui::TextEdit::singleline(caption).frame(false).hint_text("Figure caption…").desired_width(180.0)).changed() { dirty = true; }
                                                for w_opt in ImageWrap::ALL {
                                                    if tool_chip(ui, w_opt.label(), *wrap == w_opt).clicked() { *wrap = w_opt; dirty = true; }
                                                }
                                                if ui.add(super::widgets::LiquidSlider::new(width_pct, 0.25..=1.0).show_value(false).width(72.0)).changed() { dirty = true; }
                                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                                    if dark_icon_button(ui, IconKind::Trash, false, "Remove image", 22.0).clicked() { delete_idx = Some(bi); }
                                                });
                                            }
                                        });
                                    });
                                ui.add_space(8.0);
                            }
                            DocBlock::Equation { id, latex, caption, numbered } => {
                                if *numbered { eq_counter += 1; }
                                let eq_n = eq_counter;
                                let obj_id = *id;
                                Frame::new()
                                    .fill(fill_soft())
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(12))
                                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                                    .show(ui, |ui| {
                                        let fg = text_primary();
                                        let cache_key = egui::Id::new(("wc_blk_eq", obj_id));
                                        let sig = (latex.clone(), dark_now);
                                        // Failures are cached per source too, so an invalid equation is not re-rasterized every frame.
                                        let tex = ui.ctx().data(|d| d.get_temp::<((String, bool), Option<egui::TextureHandle>)>(cache_key))
                                            .filter(|(k, _)| *k == sig)
                                            .map(|(_, t)| t)
                                            .unwrap_or_else(|| {
                                                let col = crate::model::ink::RgbaColor::rgb(fg.r(), fg.g(), fg.b());
                                                let th = crate::engine::latex_svg::rasterize_latex_to_png(latex, col, 1.4).ok()
                                                    .and_then(|(png, _, _)| image::load_from_memory(&png).ok())
                                                    .and_then(|img| {
                                                        let img = img.into_rgba8();
                                                        let ci = crate::engine::pdf_view::safe_color_image_rgba([img.width() as usize, img.height() as usize], img.as_raw())?;
                                                        crate::engine::pdf_view::safe_load_texture(ui.ctx(), format!("wc_beq_{obj_id}"), ci, egui::TextureOptions::LINEAR)
                                                    });
                                                ui.ctx().data_mut(|d| d.insert_temp(cache_key, (sig, th.clone())));
                                                th
                                            });
                                        ui.horizontal(|ui| {
                                            if let Some(th) = tex {
                                                let sz = th.size_vec2();
                                                let sc = (ui.available_width() * 0.78 / sz.x.max(1.0)).min(0.65);
                                                ui.image(egui::load::SizedTexture::new(th.id(), sz * sc));
                                            } else {
                                                ui.label(RichText::new(latex.as_str()).size(14.0).family(mono_family()).color(text_primary()));
                                            }
                                            if *numbered {
                                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                                    ui.label(RichText::new(format!("({eq_n})")).size(12.0).family(mono_family()).color(text_muted()));
                                                });
                                            }
                                        });
                                        if !read_only {
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                if ui.add(egui::TextEdit::singleline(latex).desired_width(220.0).font(FontId::monospace(11.5))).changed() { dirty = true; }
                                                if ui.add(egui::TextEdit::singleline(caption).frame(false).desired_width(120.0).hint_text("Caption…")).changed() { dirty = true; }
                                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                                    if dark_icon_button(ui, IconKind::Trash, false, "Delete equation", 22.0).clicked() { delete_idx = Some(bi); }
                                                });
                                            });
                                        }
                                    });
                                ui.add_space(8.0);
                            }
                            DocBlock::Chart(ch) => {
                                let mut del_ch = false;
                                if render_inline_chart(ui, ch, read_only, &mut del_ch) { dirty = true; }
                                if del_ch { delete_idx = Some(bi); }
                                ui.add_space(8.0);
                            }
                            DocBlock::SmartArt(sa) => {
                                let mut del_sa = false;
                                if render_inline_smartart(ui, sa, read_only, &mut del_sa) { dirty = true; }
                                if del_sa { delete_idx = Some(bi); }
                                ui.add_space(8.0);
                            }
                            DocBlock::WordArt(wa) => {
                                let mut del_wa = false;
                                if render_inline_wordart(ui, wa, read_only, &mut del_wa) { dirty = true; }
                                if del_wa { delete_idx = Some(bi); }
                                ui.add_space(8.0);
                            }
                            DocBlock::FormControl(fc) => {
                                let mut del_fc = false;
                                if render_inline_form_control(ui, fc, read_only, &mut del_fc) { dirty = true; }
                                if del_fc { delete_idx = Some(bi); }
                                ui.add_space(6.0);
                            }
                            DocBlock::PageBreak { .. } => {
                                if !read_only {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("─── Page Break ───").size(10.0).family(mono_family()).color(text_muted()));
                                        if tool_chip(ui, "Remove Break", false).clicked() { delete_idx = Some(bi); }
                                    });
                                }
                            }
                            DocBlock::SectionBreak { next_page, landscape, columns, .. } => {
                                if !read_only {
                                    let desc = format!(
                                        "═══ Section ({}{}{}) ═══",
                                        if *next_page { "Next Page" } else { "Continuous" },
                                        match landscape { Some(true) => " · Landscape", Some(false) => " · Portrait", None => "" },
                                        match columns { Some(c) => format!(" · {c} Col"), None => String::new() }
                                    );
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(desc).size(10.0).family(mono_family()).color(ac_col));
                                        if tool_chip(ui, "Remove", false).clicked() { delete_idx = Some(bi); }
                                    });
                                }
                            }
                        }

                        if let Some((sbi, old_t, old_r)) = pending_undo_snap.take() {
                            let mut snap = word_data.blocks.clone();
                            if let Some(DocBlock::Paragraph { text: st, runs: sr, .. }) = snap.get_mut(sbi) {
                                *st = old_t;
                                *sr = old_r;
                            }
                            wc.push_block_undo(&snap);
                        }
                    }
                };

                let page_cols = if web_or_draft { 1 } else { (slice.columns as usize).clamp(1, 3) };
                if page_cols <= 1 || slice.column_slices.len() <= 1 {
                    if let Some(col0) = slice.column_slices.first() {
                        render_block_list(ui, col0, word_data, assets, wc);
                    }
                } else {
                    ui.columns(page_cols, |col_uis| {
                        for (ci, col_ui) in col_uis.iter_mut().enumerate() {
                            if let Some(bucket) = slice.column_slices.get(ci) && !bucket.is_empty() {
                                render_block_list(col_ui, bucket, word_data, assets, wc);
                            }
                        }
                    });
                }

                if !slice.footnotes.is_empty() {
                    ui.add_space(12.0);
                    let (sep_r, _) = ui.allocate_exact_size(vec2((this_inner_w * 0.35).max(80.0), 2.0), Sense::hover());
                    ui.painter().hline(sep_r.x_range(), sep_r.center().y, Stroke::new(1.0_f32, ink.gamma_multiply(0.32)));
                    ui.add_space(4.0);
                    for (fid, fbody) in &slice.footnotes {
                        ui.label(RichText::new(format!("{fid}. {fbody}")).size(10.0 * zoom.max(0.8)).color(ink.gamma_multiply(0.72)));
                    }
                }

                if !ftr_tmpl.trim().is_empty() {
                    ui.add_space(12.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(PageSetup::expand(ftr_tmpl, page_idx + 1, total_pages, doc_title, &today)).size(10.0 * zoom.max(0.8)).color(ink.gamma_multiply(0.55)));
                    });
                }
            });
        paint_page_decorations(ui.painter(), page_frame.response.rect, setup, ink, wc.show_gridlines);
    };

    if side_by_side && pages.len() > 1 {
        let mut pi = 0usize;
        while pi < pages.len() {
            if pi > 0 { ui.add_space(16.0); }
            ui.horizontal_top(|ui| {
                render_one_page(ui, pi, &pages[pi], word_data, assets, wc);
                if pi + 1 < pages.len() {
                    ui.add_space(12.0);
                    render_one_page(ui, pi + 1, &pages[pi + 1], word_data, assets, wc);
                }
            });
            pi += 2;
        }
    } else {
        for (page_idx, slice) in pages.iter().enumerate() {
            if page_idx > 0 { ui.add_space(16.0); }
            render_one_page(ui, page_idx, slice, word_data, assets, wc);
        }
    }

    if let Some(cs) = bold_cross_req {
        wc.push_block_undo(&word_data.blocks);
        cs.format_range(&mut word_data.blocks, |c| c.flags ^= BOLD);
        dirty = true;
    } else if let Some(cs) = delete_cross_req {
        wc.push_block_undo(&word_data.blocks);
        let (nb, nc) = cs.delete_and_merge(&mut word_data.blocks);
        wc.cross_sel = None;
        wc.focus_block_req = Some((nb, nc));
        dirty = true;
    } else if let Some((lo, hi)) = bold_range_req {
        wc.push_block_undo(&word_data.blocks);
        for blk in word_data.blocks.iter_mut().skip(lo).take(hi.saturating_sub(lo) + 1) {
            if let DocBlock::Paragraph { text, runs, .. } = blk {
                let mut pa = decode_runs(runs, char_len(text));
                for c in &mut pa { c.flags ^= BOLD; }
                *runs = encode_runs(&pa);
            }
        }
        dirty = true;
    } else if let Some((lo, hi)) = delete_range_req {
        wc.push_block_undo(&word_data.blocks);
        let end = (hi + 1).min(word_data.blocks.len());
        if lo < end { word_data.blocks.drain(lo..end); }
        if word_data.blocks.is_empty() {
            let id = word_data.alloc_id();
            word_data.blocks.push(DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
        }
        wc.active_block_idx = lo.min(word_data.blocks.len().saturating_sub(1));
        wc.block_range_sel = None;
        dirty = true;
    } else if let Some((bi, cpos)) = split_req
        && let Some(DocBlock::Paragraph { text, runs, props, .. }) = word_data.blocks.get(bi).cloned()
    {
        wc.push_block_undo(&word_data.blocks);
        let p_len = char_len(&text);
        let split_c = cpos.min(p_len);
        let byte_pos = text.char_indices().nth(split_c).map(|(b, _)| b).unwrap_or(text.len());
        let left_t = text[..byte_pos].to_owned();
        let right_raw = text[byte_pos..].to_owned();
        let full_a = decode_runs(&runs, p_len);
        let left_runs = encode_runs(&full_a[..split_c]);
        let mut right_a = full_a[split_c..].to_vec();

        // Check if splitting an empty list item -> end list cleanly instead of spawning empty bullet!
        let next_pre = next_list_marker(&left_t, props.indent_left_mm, wc.list_scheme);
        if let Some(_pre) = next_pre
            && left_t.trim().len() <= 5
            && right_raw.is_empty()
            && crate::engine::richtext::line_prefix(&left_t).is_some_and(|(_, plen)| char_len(&left_t) == plen)
        {
            if let Some(DocBlock::Paragraph { text: cur_t, runs: cur_r, .. }) = word_data.blocks.get_mut(bi) {
                cur_t.clear();
                cur_r.clear();
            }
            wc.focus_block_req = Some((bi, 0));
        } else {
            let (mut new_text, mut new_caret) = (right_raw, 0usize);
            if let Some(pre) = next_list_marker(&left_t, props.indent_left_mm, wc.list_scheme) {
                let plen = char_len(&pre);
                new_text = format!("{pre}{new_text}");
                let mut pre_a = vec![CharStyle::default(); plen];
                pre_a.extend(right_a);
                right_a = pre_a;
                new_caret = plen;
            }
            if let Some(DocBlock::Paragraph { text: cur_t, runs: cur_r, .. }) = word_data.blocks.get_mut(bi) {
                *cur_t = left_t;
                *cur_r = left_runs;
            }
            let new_id = word_data.alloc_id();
            let mut next_props = props;
            next_props.heading_level = 0; // Enter after Heading creates Normal body paragraph like MS Word!
            next_props.page_break_before = false;
            let new_idx = word_data.insert_block_after(
                bi,
                DocBlock::Paragraph { id: new_id, text: new_text, runs: encode_runs(&right_a), props: next_props },
            );
            wc.focus_block_req = Some((new_idx, new_caret));
        }
        dirty = true;
    } else if let Some(bi) = merge_prev_req
        && bi > 0
        && let Some(DocBlock::Paragraph { text: cur_t, runs: cur_r, .. }) = word_data.blocks.get(bi).cloned()
    {
        if matches!(word_data.blocks.get(bi - 1), Some(DocBlock::Paragraph { .. })) {
            wc.push_block_undo(&word_data.blocks);
            let mut join_caret = 0usize;
            if let Some(DocBlock::Paragraph { text: prev_t, runs: prev_r, .. }) = word_data.blocks.get_mut(bi - 1) {
                let prev_len = char_len(prev_t);
                join_caret = prev_len;
                let mut merged_a = decode_runs(prev_r, prev_len);
                merged_a.extend(decode_runs(&cur_r, char_len(&cur_t)));
                prev_t.push_str(&cur_t);
                *prev_r = encode_runs(&merged_a);
            }
            word_data.blocks.remove(bi);
            wc.focus_block_req = Some((bi - 1, join_caret));
            dirty = true;
        }
    } else if let Some((bi, delta)) = nav_focus_delta {
        let mut target = bi as isize + delta;
        while target >= 0 && (target as usize) < word_data.blocks.len() {
            if let Some(DocBlock::Paragraph { text, .. }) = word_data.blocks.get(target as usize) {
                let c = if delta < 0 { char_len(text) } else { 0 };
                wc.focus_block_req = Some((target as usize, c));
                break;
            }
            target += delta;
        }
    } else if let Some(before) = add_para_before {
        wc.push_block_undo(&word_data.blocks);
        let id = word_data.alloc_id();
        let pos = before.min(word_data.blocks.len());
        word_data.blocks.insert(pos, DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
        wc.focus_block_req = Some((pos, 0));
        dirty = true;
    } else if let Some(after) = add_para_after {
        wc.push_block_undo(&word_data.blocks);
        let id = word_data.alloc_id();
        let ni = word_data.insert_block_after(after, DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
        wc.focus_block_req = Some((ni, 0));
        dirty = true;
    } else if let Some(di) = dup_idx
        && let Some(mut cloned) = word_data.blocks.get(di).cloned()
    {
        wc.push_block_undo(&word_data.blocks);
        let new_id = word_data.alloc_id();
        match &mut cloned {
            DocBlock::Paragraph { id, .. }
            | DocBlock::Image { id, .. }
            | DocBlock::Equation { id, .. }
            | DocBlock::PageBreak { id }
            | DocBlock::SectionBreak { id, .. } => *id = new_id,
            DocBlock::Table(t) => t.id = new_id,
            DocBlock::Chart(c) => c.id = new_id,
            DocBlock::SmartArt(s) => s.id = new_id,
            DocBlock::WordArt(w) => w.id = new_id,
            DocBlock::FormControl(f) => f.id = new_id,
        }
        let ni = word_data.insert_block_after(di, cloned);
        wc.focus_block_req = Some((ni, 0));
        dirty = true;
    } else if let Some((bi, flag)) = toggle_fmt_req
        && bi < word_data.blocks.len()
    {
        let before = word_data.blocks.clone();
        if let Some(DocBlock::Paragraph { text, runs, .. }) = word_data.blocks.get_mut(bi) {
            let plen = char_len(text);
            let (a, b) = wc.active_sel;
            let (lo, hi) = if a < b && b <= plen { (a, b) } else { (0, plen) };
            let mut pa = decode_runs(runs, plen);
            for ch in pa.iter_mut().skip(lo).take(hi.saturating_sub(lo)) {
                ch.flags ^= flag;
            }
            *runs = encode_runs(&pa);
            wc.push_block_undo(&before);
            dirty = true;
        }
    } else if let Some((idx, d)) = move_req {
        wc.push_block_undo(&word_data.blocks);
        if let Some(next) = word_data.move_block(idx, d) {
            wc.active_block_idx = next;
            dirty = true;
        }
    } else if let Some(idx) = delete_idx
        && idx < word_data.blocks.len()
    {
        wc.push_block_undo(&word_data.blocks);
        word_data.blocks.remove(idx);
        if word_data.blocks.is_empty() {
            let id = word_data.alloc_id();
            word_data.blocks.push(DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
        }
        wc.active_block_idx = wc.active_block_idx.min(word_data.blocks.len().saturating_sub(1));
        dirty = true;
    }

    (dirty, total_pages)
}

/// Unified right-hand NSM Drawer operating directly on persisted `WordDocumentData`.
#[allow(clippy::too_many_arguments)]
pub fn show_word_drawer(
    ui: &mut Ui,
    doc_title: &str,
    author_name: &str,
    text: &str,
    attrs: &[CharStyle],
    paper_rgb: [u8; 3],
    caret_char: usize,
    sel_excerpt: &str,
    avail_h: f32,
    word_data: &mut WordDocumentData,
    wc: &mut WordCraftState,
    insert_out: &mut Option<String>,
    replace_doc_out: &mut Option<String>,
) -> bool {
    if wc.drawer == WordDrawer::None { return false; }
    let mut data_dirty = false;
    let header_title = match wc.drawer {
        WordDrawer::None => return false,
        WordDrawer::Comments => "COMMENTS",
        WordDrawer::Reviewing => "TRACK CHANGES",
        WordDrawer::Accessibility => "ACCESSIBILITY (WCAG)",
        WordDrawer::Sources => "CITATIONS & SOURCES",
        WordDrawer::MailMerge => "MAIL MERGE",
        WordDrawer::Compare => "COMPARE DOCUMENTS",
        WordDrawer::Thesaurus => "THESAURUS",
        WordDrawer::Paragraph => "PARAGRAPH & TABS",
        WordDrawer::CrossRef => "CROSS-REFERENCES",
        WordDrawer::Envelopes => "ENVELOPES & LABELS",
    };

    Frame::new()
        .fill(bg_panel())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.set_width(276.0);
            ui.set_min_height((avail_h - 24.0).max(180.0));
            ui.horizontal(|ui| {
                all_caps_label(ui, header_title, 10.5, text_muted());
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if dark_icon_button(ui, IconKind::Close, false, "Close panel", 24.0).clicked() { wc.drawer = WordDrawer::None; }
                });
            });
            ui.add_space(6.0);
            ScrollArea::vertical().id_salt(("wc_drawer_scroll", header_title)).max_height((avail_h - 76.0).max(140.0)).show(ui, |ui| {
                match wc.drawer {
                    WordDrawer::None => {}
                    WordDrawer::Comments => {
                        if !sel_excerpt.trim().is_empty() {
                            ui.label(RichText::new(format!("On: \u{201C}{}\u{201D}", crate::engine::memory_graph::safe_utf8_prefix(sel_excerpt.trim(), 48))).size(11.0).italics().color(text_muted()));
                        }
                        ui.add(egui::TextEdit::multiline(&mut wc.draft_comment).desired_rows(2).desired_width(f32::INFINITY).hint_text("Add a persistent review comment…"));
                        ui.add_space(4.0);
                        if super::nsm::button(ui, "wc_add_comment", Some(IconKind::Plus), "Post Comment", super::nsm::ButtonVariant::Primary, 28.0).clicked()
                            && !wc.draft_comment.trim().is_empty()
                        {
                            let id = word_data.alloc_id();
                            let active_bid = word_data.blocks.get(wc.active_block_idx).map_or(0, DocBlock::id);
                            word_data.comments.insert(0, DocComment {
                                id,
                                author: author_name.to_owned(),
                                anchor_excerpt: crate::engine::memory_graph::safe_utf8_prefix(sel_excerpt.trim(), 40).to_owned(),
                                body: wc.draft_comment.trim().to_owned(),
                                timestamp: chrono::Local::now().format("%H:%M").to_string(),
                                resolved: false,
                                char_offset: caret_char,
                                block_id: active_bid,
                            });
                            wc.draft_comment.clear();
                            data_dirty = true;
                        }
                        if !word_data.comments.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if tool_chip(ui, "Prev", false).clicked() {
                                    wc.active_comment_nav = wc.active_comment_nav.saturating_sub(1);
                                    if let Some(c) = word_data.comments.get(wc.active_comment_nav)
                                        && let Some(bi) = word_data.blocks.iter().position(|b| b.id() == c.block_id)
                                    {
                                        wc.focus_block_req = Some((bi, 0));
                                    }
                                }
                                if tool_chip(ui, "Next", false).clicked() {
                                    wc.active_comment_nav = (wc.active_comment_nav + 1) % word_data.comments.len();
                                    if let Some(c) = word_data.comments.get(wc.active_comment_nav)
                                        && let Some(bi) = word_data.blocks.iter().position(|b| b.id() == c.block_id)
                                    {
                                        wc.focus_block_req = Some((bi, 0));
                                    }
                                }
                                ui.label(RichText::new(format!("{}/{}", wc.active_comment_nav.min(word_data.comments.len() - 1) + 1, word_data.comments.len())).size(10.5).family(mono_family()).color(text_muted()));
                            });
                        }
                        ui.add_space(6.0);
                        let mut del_cid = None;
                        for c in &mut word_data.comments {
                            Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&c.author).size(11.5).strong().color(text_primary()));
                                    ui.label(RichText::new(&c.timestamp).size(10.5).color(text_muted()));
                                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                        if dark_icon_button(ui, IconKind::Trash, false, "Delete comment", 22.0).clicked() { del_cid = Some(c.id); }
                                        if tool_chip(ui, if c.resolved { "Reopen" } else { "Resolve" }, c.resolved).clicked() { c.resolved = !c.resolved; data_dirty = true; }
                                    });
                                });
                                if !c.anchor_excerpt.is_empty() {
                                    ui.label(RichText::new(format!("\u{201C}{}\u{201D}", c.anchor_excerpt)).size(10.5).italics().color(accent_color()));
                                }
                                let body_rt = if c.resolved { RichText::new(&c.body).size(12.0).strikethrough().color(text_muted()) } else { RichText::new(&c.body).size(12.0).color(text_secondary()) };
                                ui.label(body_rt);
                            });
                            ui.add_space(4.0);
                        }
                        if let Some(id) = del_cid { word_data.comments.retain(|c| c.id != id); data_dirty = true; }
                    }
                    WordDrawer::Reviewing => {
                        ui.horizontal_wrapped(|ui| {
                            if tool_chip(ui, if word_data.track_changes { "Tracking: On" } else { "Tracking: Off" }, word_data.track_changes).clicked() {
                                word_data.track_changes = !word_data.track_changes;
                                if word_data.track_changes && word_data.baseline_text.is_none() { word_data.baseline_text = Some(text.to_owned()); }
                                data_dirty = true;
                            }
                            for m in MarkupMode::ALL {
                                if tool_chip(ui, m.label(), word_data.markup_mode == m).clicked() { word_data.markup_mode = m; data_dirty = true; }
                            }
                        });
                        ui.add_space(6.0);
                        let base_owned = word_data.baseline_text.clone();
                        let base = base_owned.as_deref().unwrap_or(text);
                        let revs = compare_documents(base, text, author_name, "now");
                        ui.horizontal_wrapped(|ui| {
                            if super::nsm::button(ui, "wc_accept_all", Some(IconKind::Check), "Accept All", super::nsm::ButtonVariant::Primary, 26.0).clicked() {
                                word_data.baseline_text = Some(text.to_owned());
                                data_dirty = true;
                            }
                            if super::nsm::button(ui, "wc_reject_all", Some(IconKind::Undo), "Reject All", super::nsm::ButtonVariant::Secondary, 26.0).clicked()
                                && let Some(orig) = word_data.baseline_text.clone()
                            {
                                *replace_doc_out = Some(orig);
                                data_dirty = true;
                            }
                        });
                        ui.add_space(6.0);
                        if revs.is_empty() {
                            ui.label(RichText::new("No pending tracked changes.").size(12.0).color(text_muted()));
                        } else {
                            ui.horizontal(|ui| {
                                if tool_chip(ui, "Prev Change", false).clicked() {
                                    wc.active_change_nav = wc.active_change_nav.saturating_sub(1);
                                    let li = revs[wc.active_change_nav.min(revs.len() - 1)].line_idx;
                                    wc.focus_block_req = Some((li.min(word_data.blocks.len().saturating_sub(1)), 0));
                                }
                                if tool_chip(ui, "Next Change", false).clicked() {
                                    wc.active_change_nav = (wc.active_change_nav + 1) % revs.len();
                                    let li = revs[wc.active_change_nav].line_idx;
                                    wc.focus_block_req = Some((li.min(word_data.blocks.len().saturating_sub(1)), 0));
                                }
                            });
                            ui.add_space(4.0);
                            let mut accept_one: Option<usize> = None;
                            let mut reject_one: Option<usize> = None;
                            for (ri, r) in revs.iter().take(24).enumerate() {
                                Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        status_pill(ui, &format!("{} · L{}", r.kind.label(), r.line_idx + 1), accent_color());
                                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                            if tool_chip(ui, "Reject", false).clicked() { reject_one = Some(ri); }
                                            if tool_chip(ui, "Accept", true).clicked() { accept_one = Some(ri); }
                                        });
                                    });
                                    if !r.before.is_empty() { ui.label(RichText::new(&r.before).size(11.5).strikethrough().color(ACCENT_DANGER)); }
                                    if !r.after.is_empty() { ui.label(RichText::new(&r.after).size(11.5).color(text_primary())); }
                                });
                                ui.add_space(4.0);
                            }
                            if let Some(idx) = accept_one {
                                word_data.baseline_text = Some(accept_single_revision(base, &revs[idx]));
                                data_dirty = true;
                            } else if let Some(idx) = reject_one {
                                *replace_doc_out = Some(reject_single_revision(text, &revs[idx]));
                                data_dirty = true;
                            }
                        }
                    }
                    WordDrawer::Accessibility => {
                        let findings = check_accessibility_with_runs(text, attrs, paper_rgb, doc_title);
                        if findings.is_empty() {
                            status_pill(ui, "WCAG AA Passed · 0 issues", ACCENT_SUCCESS);
                        } else {
                            status_pill(ui, &format!("{} findings", findings.len()), status_warning());
                            ui.add_space(6.0);
                            for f in &findings {
                                let col = match f.severity { A11ySeverity::Error => ACCENT_DANGER, A11ySeverity::Warning => status_warning(), A11ySeverity::Tip => accent_color() };
                                Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        status_pill(ui, f.severity.label(), col);
                                        ui.label(RichText::new(f.rule).size(12.0).strong().color(text_primary()));
                                    });
                                    ui.label(RichText::new(&f.detail).size(11.5).color(text_secondary()));
                                });
                                ui.add_space(4.0);
                            }
                        }
                    }
                    WordDrawer::Sources => {
                        ui.horizontal_wrapped(|ui| {
                            for st in CitationStyle::ALL {
                                if tool_chip(ui, st.label(), word_data.citation_style == st).clicked() { word_data.citation_style = st; data_dirty = true; }
                            }
                        });
                        ui.add_space(6.0);
                        ui.add(egui::TextEdit::singleline(&mut wc.draft_src_author).hint_text("Author (Last, First)").desired_width(f32::INFINITY));
                        ui.add(egui::TextEdit::singleline(&mut wc.draft_src_title).hint_text("Title").desired_width(f32::INFINITY));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut wc.draft_src_year).hint_text("Year").desired_width(64.0));
                            ui.add(egui::TextEdit::singleline(&mut wc.draft_src_pub).hint_text("Publisher").desired_width(172.0));
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if super::nsm::button(ui, "wc_add_src", Some(IconKind::Plus), "Add Source", super::nsm::ButtonVariant::Primary, 26.0).clicked()
                                && !wc.draft_src_title.trim().is_empty()
                            {
                                let id = word_data.alloc_id();
                                word_data.sources.push(CitationSource {
                                    id,
                                    author: wc.draft_src_author.trim().to_owned(),
                                    title: wc.draft_src_title.trim().to_owned(),
                                    year: wc.draft_src_year.trim().to_owned(),
                                    publisher: wc.draft_src_pub.trim().to_owned(),
                                    url: String::new(),
                                });
                                wc.draft_src_author.clear(); wc.draft_src_title.clear(); wc.draft_src_year.clear(); wc.draft_src_pub.clear();
                                data_dirty = true;
                            }
                            if tool_chip(ui, "Insert Bibliography", false).clicked() {
                                *insert_out = Some(format_bibliography(&word_data.sources, word_data.citation_style));
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if tool_chip(ui, "Import .bib / .json…", false).on_hover_text("Import BibTeX or Zotero CSL-JSON").clicked()
                                && let Some(path) = rfd::FileDialog::new().add_filter("Citations", &["bib", "json"]).pick_file()
                                && let Ok(raw) = std::fs::read_to_string(&path)
                            {
                                let start_id = word_data.alloc_id();
                                let imported = if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")) {
                                    crate::engine::wordcraft_formats::import_csl_json(&raw, start_id).unwrap_or_default()
                                } else {
                                    crate::engine::wordcraft_formats::import_bibtex(&raw, start_id)
                                };
                                if !imported.is_empty() {
                                    word_data.next_id = word_data.next_id.max(start_id + imported.len() as u32);
                                    word_data.sources.extend(imported);
                                    data_dirty = true;
                                }
                            }
                            if tool_chip(ui, "Sync Zotero", false).on_hover_text("Fetch citations from Zotero Desktop local API (port 23119)").clicked() {
                                let start_id = word_data.alloc_id();
                                if let Ok(items) = crate::engine::wordcraft_formats::fetch_zotero_local_sources(start_id) && !items.is_empty() {
                                    word_data.next_id = word_data.next_id.max(start_id + items.len() as u32);
                                    word_data.sources.extend(items);
                                    data_dirty = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        let mut del_sid = None;
                        for (idx, src) in word_data.sources.iter().enumerate() {
                            Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                                ui.label(RichText::new(&src.title).size(12.0).strong().color(text_primary()));
                                ui.label(RichText::new(format!("{} ({})", src.author, src.year)).size(11.0).color(text_muted()));
                                ui.horizontal(|ui| {
                                    if tool_chip(ui, &format!("Cite {}", src.format_inline(word_data.citation_style, idx + 1)), false).clicked() {
                                        *insert_out = Some(format!(" {}", src.format_inline(word_data.citation_style, idx + 1)));
                                    }
                                    if dark_icon_button(ui, IconKind::Trash, false, "Remove source", 22.0).clicked() { del_sid = Some(src.id); }
                                });
                            });
                            ui.add_space(4.0);
                        }
                        if let Some(id) = del_sid { word_data.sources.retain(|s| s.id != id); data_dirty = true; }
                    }
                    WordDrawer::MailMerge => {
                        if word_data.mail_csv.is_empty() {
                            word_data.mail_csv = "FirstName,LastName,Email,Company\nAlex,Rivera,alex@example.com,Helvetia Lab\nLina,Keller,lina@example.com,Zurich Studio".to_owned();
                            wc.mail_table = MailMergeTable::from_csv(&word_data.mail_csv);
                        }
                        ui.label(RichText::new("CSV Recipients (saved with document)").size(11.5).color(text_secondary()));
                        if ui.add(egui::TextEdit::multiline(&mut word_data.mail_csv).desired_rows(5).desired_width(f32::INFINITY).font(FontId::monospace(11.0))).changed() {
                            wc.mail_table = MailMergeTable::from_csv(&word_data.mail_csv);
                            wc.mail_record = wc.mail_record.min(wc.mail_table.rows.len().saturating_sub(1));
                            data_dirty = true;
                        }
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for hdr in &wc.mail_table.headers {
                                if tool_chip(ui, &format!("\u{00AB}{hdr}\u{00BB}"), false).clicked() { *insert_out = Some(format!("\u{00AB}{hdr}\u{00BB}")); }
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut wc.mail_filter_query).hint_text("Filter recipients…").desired_width(148.0));
                            if tool_chip(ui, if wc.mail_sort_asc { "Sort A→Z" } else { "Sort Z→A" }, wc.mail_sort_col.is_some()).clicked() {
                                if wc.mail_sort_col.is_none() { wc.mail_sort_col = Some(0); wc.mail_sort_asc = true; }
                                else { wc.mail_sort_asc = !wc.mail_sort_asc; }
                            }
                        });
                        if tool_chip(ui, "+ Insert IF Rule", false).on_hover_text("Insert conditional IF...THEN...ELSE merge rule").clicked() {
                            let f = wc.mail_table.headers.first().map(String::as_str).unwrap_or("Company");
                            *insert_out = Some(format!("{{{{IF {f} == \"\" THEN \"Valued Guest\" ELSE \"Partner\"}}}}"));
                        }
                        ui.add_space(4.0);
                        let filtered = wc.mail_table.filtered_indices(None, &wc.mail_filter_query, wc.mail_sort_col, wc.mail_sort_asc);
                        let row_cnt = filtered.len();
                        wc.mail_record = wc.mail_record.min(row_cnt.saturating_sub(1));
                        ui.horizontal(|ui| {
                            if tool_chip(ui, if wc.mail_preview { "Preview: On" } else { "Preview: Off" }, wc.mail_preview).clicked() { wc.mail_preview = !wc.mail_preview; }
                            if row_cnt > 0 {
                                if tool_chip(ui, "Prev", false).clicked() { wc.mail_record = wc.mail_record.saturating_sub(1); }
                                ui.label(RichText::new(format!("{}/{}", wc.mail_record + 1, row_cnt)).size(11.5).family(mono_family()));
                                if tool_chip(ui, "Next", false).clicked() { wc.mail_record = (wc.mail_record + 1) % row_cnt; }
                            }
                        });
                        if wc.mail_preview && let Some(&actual_idx) = filtered.get(wc.mail_record) {
                            ui.add_space(6.0);
                            let preview = wc.mail_table.render_record(text, actual_idx);
                            Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                                ui.label(RichText::new(crate::engine::memory_graph::safe_utf8_prefix(&preview, 360)).size(11.5).color(text_primary()));
                            });
                        }
                        ui.add_space(6.0);
                        if super::nsm::button(ui, "wc_finish_merge", Some(IconKind::Check), "Finish & Merge Filtered", super::nsm::ButtonVariant::Primary, 28.0).clicked() && row_cnt > 0 {
                            *replace_doc_out = Some(wc.mail_table.merge_indices(text, &filtered));
                            wc.mail_preview = false;
                        }
                    }
                    WordDrawer::Compare => {
                        ui.horizontal_wrapped(|ui| {
                            if super::nsm::button(ui, "wc_cmp_file", Some(IconKind::Import), "Open .docx / .odt / .txt…", super::nsm::ButtonVariant::Secondary, 26.0).clicked()
                                && let Some(path) = rfd::FileDialog::new().add_filter("Documents", &["docx", "odt", "txt", "md"]).pick_file()
                                && let Ok(bytes) = std::fs::read(&path)
                            {
                                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                                wc.compare_text = match ext.as_str() {
                                    "docx" => crate::engine::docx::from_docx(&bytes).map(|(t, _, _)| t).unwrap_or_default(),
                                    "odt" => crate::engine::wordcraft::import_odt(&bytes).map(|(t, _)| t).unwrap_or_default(),
                                    _ => String::from_utf8_lossy(&bytes).into_owned(),
                                };
                            }
                            if !wc.compare_text.trim().is_empty() && tool_chip(ui, "Combine", true).on_hover_text("Load compared text as tracked revision").clicked() {
                                word_data.track_changes = true;
                                word_data.baseline_text = Some(text.to_owned());
                                *replace_doc_out = Some(wc.compare_text.clone());
                                data_dirty = true;
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new("Or paste revised text to compare:").size(11.5).color(text_secondary()));
                        ui.add(egui::TextEdit::multiline(&mut wc.compare_text).desired_rows(5).desired_width(f32::INFINITY).hint_text("Paste second version…"));
                        ui.add_space(6.0);
                        if !wc.compare_text.trim().is_empty() {
                            let diffs = compare_documents(text, &wc.compare_text, author_name, "Compare");
                            status_pill(ui, &format!("{} differences", diffs.len()), accent_color());
                            ui.add_space(4.0);
                            for d in diffs.iter().take(20) {
                                Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                                    status_pill(ui, &format!("{} · L{}", d.kind.label(), d.line_idx + 1), accent_color());
                                    if !d.before.is_empty() { ui.label(RichText::new(&d.before).size(11.0).strikethrough().color(ACCENT_DANGER)); }
                                    if !d.after.is_empty() { ui.label(RichText::new(&d.after).size(11.0).color(text_primary())); }
                                });
                                ui.add_space(4.0);
                            }
                        }
                    }
                    WordDrawer::Thesaurus => {
                        if wc.thesaurus_word.is_empty() && !sel_excerpt.trim().is_empty() {
                            wc.thesaurus_word = sel_excerpt.split_whitespace().next().unwrap_or("").to_owned();
                        }
                        ui.add(egui::TextEdit::singleline(&mut wc.thesaurus_word).hint_text("Look up synonyms…").desired_width(f32::INFINITY));
                        ui.add_space(6.0);
                        let syns = lookup_synonyms(&wc.thesaurus_word);
                        if syns.is_empty() {
                            ui.label(RichText::new("Type a common word (e.g. important, show, create, result, clear, fast).").size(11.5).color(text_muted()));
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for &syn in syns {
                                    if tool_chip(ui, syn, false).clicked() { *insert_out = Some(syn.to_owned()); }
                                }
                            });
                        }
                    }
                    WordDrawer::Paragraph => {
                        let bi = wc.active_block_idx;
                        ui.label(RichText::new(format!("Active Block #{}", bi + 1)).size(12.0).strong().color(text_primary()));
                        ui.add_space(4.0);
                        if let Some(DocBlock::Paragraph { props, .. }) = word_data.blocks.get_mut(bi) {
                            let before = props.clone();
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Align:").size(11.5).color(text_secondary()));
                                for (lbl, val) in [("Auto", None), ("Left", Some(0)), ("Center", Some(1)), ("Right", Some(2)), ("Justify", Some(3))] {
                                    if tool_chip(ui, lbl, props.align == val).clicked() { props.align = val; }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Style:").size(11.5).color(text_secondary()));
                                for (lbl, hl) in [("Body", 0u8), ("H1", 1), ("H2", 2), ("H3", 3), ("Title", 4)] {
                                    if tool_chip(ui, lbl, props.heading_level == hl).clicked() { props.heading_level = hl; }
                                }
                            });
                            ui.add(super::widgets::LiquidSlider::new(&mut props.space_before_pt, 0.0..=36.0).suffix(" pt").text("Before"));
                            let mut after_v = props.space_after_pt.unwrap_or(8.0);
                            if ui.add(super::widgets::LiquidSlider::new(&mut after_v, 0.0..=36.0).suffix(" pt").text("After")).changed() {
                                props.space_after_pt = Some(after_v);
                            }
                            ui.add(super::widgets::LiquidSlider::new(&mut props.indent_left_mm, 0.0..=40.0).suffix(" mm").text("Left"));
                            ui.add(super::widgets::LiquidSlider::new(&mut props.indent_right_mm, 0.0..=40.0).suffix(" mm").text("Right"));
                            ui.checkbox(&mut props.keep_with_next, "Keep with next paragraph");
                            ui.checkbox(&mut props.page_break_before, "Page break before");
                            ui.checkbox(&mut props.quote_bar, "Left callout border");
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);
                            all_caps_label(ui, "TAB STOP ALIGN & LEADER", 10.0, text_muted());
                            let cur_ts = props.tab_stops.first().copied().unwrap_or_default();
                            let has_ts = !props.tab_stops.is_empty();
                            ui.horizontal_wrapped(|ui| {
                                for al in 0u8..4 {
                                    if tool_chip(ui, TabStop::align_label(al), has_ts && cur_ts.align == al).clicked() {
                                        props.tab_stops = vec![TabStop { pos_mm: cur_ts.pos_mm, align: al, leader: cur_ts.leader }];
                                    }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                for ldr in TabLeader::ALL {
                                    if tool_chip(ui, ldr.label(), has_ts && cur_ts.leader == ldr).clicked() {
                                        if ldr == TabLeader::None {
                                            props.tab_stops.clear();
                                        } else {
                                            props.tab_stops = vec![TabStop { pos_mm: cur_ts.pos_mm, align: cur_ts.align, leader: ldr }];
                                        }
                                    }
                                }
                            });
                            if *props != before {
                                data_dirty = true;
                            }
                        } else {
                            ui.label(RichText::new("Select a paragraph block to edit alignment, spacing, indents & tab leaders.").size(11.5).color(text_muted()));
                        }
                    }
                    WordDrawer::CrossRef => {
                        let targets = collect_cross_ref_targets(&word_data.blocks);
                        if targets.is_empty() {
                            ui.label(RichText::new("Add Headings, Bookmarks, Tables, Figures, or Equations to insert live cross-references.").size(11.5).color(text_muted()));
                        } else {
                            for (label, insert_str) in targets {
                                Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&label).size(11.5).color(text_primary()));
                                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                            if tool_chip(ui, "Insert", true).clicked() {
                                                *insert_out = Some(format!(" {insert_str}"));
                                            }
                                        });
                                    });
                                });
                                ui.add_space(4.0);
                            }
                        }
                    }
                    WordDrawer::Envelopes => {
                        ui.label(RichText::new("Return Address").size(11.5).strong().color(text_primary()));
                        ui.add(egui::TextEdit::multiline(&mut wc.envelope_sender).desired_rows(3).desired_width(f32::INFINITY));
                        ui.add_space(6.0);
                        ui.label(RichText::new("Delivery Address").size(11.5).strong().color(text_primary()));
                        ui.add(egui::TextEdit::multiline(&mut wc.envelope_recipient).desired_rows(3).desired_width(f32::INFINITY));
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if super::nsm::button(ui, "wc_ins_env", Some(IconKind::Plus), "Add Envelope", super::nsm::ButtonVariant::Primary, 26.0).clicked() {
                                *insert_out = Some(envelope_text(&wc.envelope_sender, &wc.envelope_recipient));
                            }
                            if tool_chip(ui, "3×2 Label Sheet", false).clicked() {
                                let lbl = wc.envelope_recipient.trim();
                                let mut sheet = String::new();
                                for _ in 0..3 {
                                    sheet.push_str(&format!("{lbl}  |  {lbl}
────────────────────────────
"));
                                }
                                *insert_out = Some(sheet);
                            }
                        });
                    }
                }
            });
        });
    data_dirty
}
