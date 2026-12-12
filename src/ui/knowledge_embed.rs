//! Extracted NSM-native Notion/Obsidian Knowledge helpers:
//! - Hover-revealed Notion page header (Cover, Icon, Title, Subtitle)
//! - Compact NSM inline Properties & Backlink metrics bar
//! - Obsidian `![[TargetNote#Heading]]` vault transclusion resolver
//! - Interactive 1-hop Local Graph widget for the Knowledge Inspector

use egui::{CornerRadius, Frame, Id, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use notesys_design_system::tokens::ObsidianNotionPalette;
use uuid::Uuid;

use super::icons::IconKind;
use super::nsm::{self, ButtonVariant};
use super::state::NoteSysApp;
use super::theme::*;

/// Resolve an Obsidian `![[TargetNote]]` or `![[TargetNote#Heading]]` transclusion across open docs & vault.
pub fn resolve_vault_embed(app: &NoteSysApp, target: &str) -> Option<(String, String)> {
    let base = target.split('#').next().unwrap_or(target);
    let name = base.strip_suffix(".md").unwrap_or(base).replace("%20", " ");
    if let Some(open_d) = app.open_docs.iter().find(|d| d.notebook.title.eq_ignore_ascii_case(&name)) {
        let mut excerpt: String = open_d
            .notebook
            .flow_text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(4)
            .collect::<Vec<_>>()
            .join("\n");
        if excerpt.is_empty() {
            excerpt = open_d
                .notebook
                .pages
                .iter()
                .flat_map(|p| p.blocks.iter())
                .map(|b| b.text.trim())
                .filter(|t| !t.is_empty())
                .take(4)
                .collect::<Vec<_>>()
                .join("\n");
        }
        return Some((open_d.notebook.title.clone(), excerpt));
    }
    app.library
        .notebooks
        .iter()
        .find(|n| {
            !n.trashed
                && !n.locked
                && n.workspace == app.library.active_workspace
                && n.title.eq_ignore_ascii_case(&name)
        })
        .map(|n| (n.title.clone(), n.search_corpus.chars().take(240).collect()))
}

/// Notion/AppFlowy-style page header: clean cover banner, hover-revealed `+ Icon / + Cover / + Subtitle`
/// actions (invisible at rest), bold title, and quiet subtitle. Returns `true` if metadata changed.
pub fn show_notion_page_header(
    ui: &mut Ui,
    nb: &mut crate::model::document::Notebook,
    obs: ObsidianNotionPalette,
    kb_accent: egui::Color32,
    inner_w: f32,
) -> bool {
    let mut dirty = false;
    // Track full header hover (including cover banner) so `Icon / Cover / Subtitle` reveal cleanly with 0.0 px jump
    let hdr_rect_id = Id::new(("kb_hdr_rect", nb.id));
    let sub_open_id = Id::new(("kb_hdr_sub_open", nb.id));
    let prev_hdr_rect = ui.data(|d| d.get_temp::<Rect>(hdr_rect_id));
    let hovering_hdr = prev_hdr_rect.is_some_and(|r| ui.rect_contains_pointer(r.expand(6.0)));
    let mut sub_open = ui.data(|d| d.get_temp::<bool>(sub_open_id)).unwrap_or(false);
    let hdr_start = ui.cursor().top();

    let cover_key = nb.page_cover.clone().unwrap_or_default();
    if !cover_key.is_empty() && cover_key != "none" {
        let cover_col = match cover_key.as_str() {
            "slate" => token_color(obs.surface_elevated),
            "deep" => kb_accent.gamma_multiply(0.28),
            "warm" => status_warning().gamma_multiply(0.22),
            "crimson" => ACCENT_DANGER.gamma_multiply(0.20),
            "subtle" => token_color(obs.callout_bg),
            _ => kb_accent.gamma_multiply(0.16),
        };
        let (cov_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 48.0), Sense::hover());
        ui.painter().rect_filled(cov_r, CornerRadius::same(12), cover_col);
        ui.painter().rect_stroke(cov_r, CornerRadius::same(12), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
        ui.add_space(6.0);
    }

    ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        if hovering_hdr || ui.ctx().memory(|m| m.any_popup_open()) {
            ui.menu_button(RichText::new("Icon ▾").size(11.0).color(text_muted()), |ui| {
                for (sym, lbl) in [
                    ("◆", "Diamond"),
                    ("★", "Star"),
                    ("✓", "Checklist"),
                    ("⚡", "Idea"),
                    ("◎", "Target"),
                    ("✎", "Draft"),
                    ("§", "Reference"),
                ] {
                    if ui.button(format!("{sym}  {lbl}")).clicked() {
                        nb.page_icon = Some(sym.to_owned());
                        dirty = true;
                        ui.close_menu();
                    }
                }
                if nb.page_icon.is_some() && ui.button("Clear icon").clicked() {
                    nb.page_icon = None;
                    dirty = true;
                    ui.close_menu();
                }
            });
            ui.menu_button(RichText::new("Cover ▾").size(11.0).color(text_muted()), |ui| {
                if ui.selectable_label(cover_key.is_empty() || cover_key == "none", "No Cover").clicked() {
                    nb.page_cover = None;
                    dirty = true;
                    ui.close_menu();
                }
                for (k, lbl) in [
                    ("accent", "Accent Glow"),
                    ("deep", "Deep Tint"),
                    ("warm", "Amber Dusk"),
                    ("crimson", "Ruby Rose"),
                    ("slate", "Slate"),
                    ("subtle", "Minimal Paper"),
                ] {
                    if ui.selectable_label(cover_key == k, lbl).clicked() {
                        nb.page_cover = Some(k.to_owned());
                        dirty = true;
                        ui.close_menu();
                    }
                }
            });
            if nb.page_subtitle.is_none()
                && !sub_open
                && ui.add(egui::Button::new(RichText::new("+ Subtitle").size(11.0).color(text_muted())).frame(false)).clicked()
            {
                sub_open = true;
                ui.data_mut(|d| d.insert_temp(sub_open_id.with("focus"), true));
            }
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(icon_glyph) = nb.page_icon.as_deref().filter(|s| !s.is_empty()) {
            ui.label(RichText::new(icon_glyph).size(24.0).color(kb_accent));
        }
        ui.label(
            RichText::new(&nb.title)
                .size(26.0)
                .family(semibold_family())
                .color(token_color(obs.text_primary)),
        );
    });

    let mut sub_buf = nb.page_subtitle.clone().unwrap_or_default();
    if sub_open || !sub_buf.is_empty() {
        let te = ui.add(
            egui::TextEdit::singleline(&mut sub_buf)
                .id(sub_open_id.with("te"))
                .hint_text("Add a subtitle or page summary…")
                .font(egui::FontId::proportional(13.5))
                .frame(false)
                .desired_width(inner_w),
        );
        if ui.data(|d| d.get_temp::<bool>(sub_open_id.with("focus"))).unwrap_or(false) {
            te.request_focus();
            ui.data_mut(|d| d.remove::<bool>(sub_open_id.with("focus")));
        }
        if te.has_focus() {
            sub_open = true;
        }
        if te.changed() {
            nb.page_subtitle = if sub_buf.trim().is_empty() { None } else { Some(sub_buf.clone()) };
            dirty = true;
        }
        if te.lost_focus() && sub_buf.trim().is_empty() {
            sub_open = false;
        }
    }
    ui.data_mut(|d| d.insert_temp(sub_open_id, sub_open));

    let hdr_end = ui.cursor().top();
    let hdr_rect = Rect::from_min_max(
        Pos2::new(ui.min_rect().left(), hdr_start),
        Pos2::new(ui.min_rect().left() + inner_w, hdr_end.max(hdr_start + 44.0)),
    );
    ui.data_mut(|d| d.insert_temp(hdr_rect_id, hdr_rect));

    dirty
}

/// Render NSM-styled collapsible inline page properties + Obsidian backlink/word metrics bar.
#[allow(clippy::too_many_arguments)]
pub fn show_inline_properties_bar(
    ui: &mut Ui,
    nb: &mut crate::model::document::Notebook,
    obs: ObsidianNotionPalette,
    kb_accent: egui::Color32,
    inner_w: f32,
    bl_cnt: usize,
    words: usize,
    read_mins: usize,
) -> bool {
    let mut dirty = false;
    let fm_cnt = nb.frontmatter.len();
    let props_open_id = Id::new(("kb_inline_props_open", nb.id));
    let mut props_open = ui.data(|d| d.get_temp::<bool>(props_open_id)).unwrap_or(fm_cnt > 0);

    Frame::new()
        .fill(token_color(obs.callout_bg))
        .stroke(Stroke::new(1.0_f32, token_color(obs.border)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width((inner_w - 24.0).max(160.0));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let plbl = if props_open {
                    format!("▾ Properties ({fm_cnt})")
                } else {
                    format!("▸ Properties ({fm_cnt})")
                };
                if ui.add(egui::Button::new(RichText::new(plbl).size(12.0).family(semibold_family()).color(kb_accent)).frame(false)).clicked() {
                    props_open = !props_open;
                    ui.data_mut(|d| d.insert_temp(props_open_id, props_open));
                }
                ui.label(RichText::new("·").color(text_muted()));
                ui.label(RichText::new(format!("{bl_cnt} backlinks")).size(11.5).color(text_secondary()));
                ui.label(RichText::new("·").color(text_muted()));
                ui.label(RichText::new(format!("{words} words · ~{read_mins}m")).size(11.5).color(text_muted()));
            });
            if props_open {
                ui.add_space(6.0);
                let mut rm_key: Option<String> = None;
                let mut edit_pair: Option<(String, String)> = None;
                for (k, v) in &nb.frontmatter {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            Vec2::new(104.0, 22.0),
                            egui::Label::new(RichText::new(k).size(11.5).family(semibold_family()).color(text_muted())).truncate(),
                        );
                        let mut val_buf = v.clone();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut val_buf)
                                    .id(props_open_id.with(("val", k)))
                                    .frame(false)
                                    .desired_width((inner_w - 170.0).max(100.0)),
                            )
                            .changed()
                        {
                            edit_pair = Some((k.clone(), val_buf));
                        }
                        if ui.add(egui::Button::new(RichText::new("×").size(12.0).color(text_muted())).frame(false)).on_hover_text("Remove property").clicked() {
                            rm_key = Some(k.clone());
                        }
                    });
                }
                if let Some((k, v)) = edit_pair {
                    nb.frontmatter.insert(k, v);
                    dirty = true;
                }
                if let Some(k) = rm_key {
                    nb.frontmatter.remove(&k);
                    dirty = true;
                }
                let nk_id = props_open_id.with("new_k");
                let nv_id = props_open_id.with("new_v");
                let mut nk = ui.data(|d| d.get_temp::<String>(nk_id)).unwrap_or_default();
                let mut nv = ui.data(|d| d.get_temp::<String>(nv_id)).unwrap_or_default();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut nk).hint_text("+ Property").desired_width(104.0));
                    ui.add(egui::TextEdit::singleline(&mut nv).hint_text("Value").desired_width(136.0));
                    if nsm::button(ui, ("kb_prop_add", nb.id), Some(IconKind::Plus), "Add", ButtonVariant::Secondary, 24.0).clicked()
                        && !nk.trim().is_empty()
                    {
                        nb.frontmatter.insert(nk.trim().to_owned(), nv.trim().to_owned());
                        nk.clear();
                        nv.clear();
                        dirty = true;
                    }
                });
                ui.data_mut(|d| {
                    d.insert_temp(nk_id, nk);
                    d.insert_temp(nv_id, nv);
                });
            }
        });

    if dirty {
        nb.yaml_raw = crate::engine::vault::serialize_frontmatter(&nb.frontmatter, &nb.yaml_raw);
    }
    dirty
}

/// Interactive 1-hop Obsidian Local Graph painted inside the NSM Knowledge Inspector.
/// Returns `(Option<Uuid> to jump to, bool open_global_graph)`.
pub fn show_local_mini_graph(
    ui: &mut Ui,
    active_title: &str,
    backlinks: &[(String, Option<Uuid>)],
    outgoing: &[(String, Option<Uuid>)],
) -> (Option<Uuid>, bool) {
    let mut jump: Option<Uuid> = None;
    let mut open_global = false;

    let pal = design_palette();
    let accent = accent_color();
    let w = ui.available_width().max(180.0);
    let h = 192.0;

    Frame::new()
        .fill(token_color(pal.surface_primary))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new((w - 10.0).max(160.0), h), Sense::click());
            let painter = ui.painter_at(rect);
            let center = rect.center();

            // Place up to 6 unique neighbor nodes cleanly around an ellipse
            let mut neighbors: Vec<(&str, Option<Uuid>, bool)> = Vec::new();
            for (t, id) in backlinks.iter().take(4) {
                neighbors.push((t.as_str(), *id, true));
            }
            for (t, id) in outgoing.iter().take(4) {
                if !neighbors.iter().any(|(nt, _, _)| nt.eq_ignore_ascii_case(t)) {
                    neighbors.push((t.as_str(), *id, false));
                }
            }

            let rx = (rect.width() * 0.36).max(46.0);
            let ry = (rect.height() * 0.34).max(40.0);
            let pointer = resp.hover_pos();
            let clicked = resp.clicked();

            let total = neighbors.len().max(1);
            let mut node_positions: Vec<(Pos2, &str, Option<Uuid>, bool)> = Vec::with_capacity(neighbors.len());
            for (idx, (label, id, is_back)) in neighbors.into_iter().enumerate() {
                let angle = (idx as f32 / total as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let pos = Pos2::new(center.x + rx * angle.cos(), center.y + ry * angle.sin());
                painter.line_segment(
                    [center, pos],
                    Stroke::new(1.25_f32, if is_back { accent.gamma_multiply(0.45) } else { border_subtle() }),
                );
                node_positions.push((pos, label, id, is_back));
            }

            // Neighbor nodes
            for (pos, label, id, is_back) in node_positions {
                let hov = pointer.is_some_and(|p| p.distance(pos) <= 16.0);
                let r = if hov { 7.0 } else { 5.0 };
                let col = if hov {
                    accent
                } else if is_back {
                    accent.gamma_multiply(0.75)
                } else {
                    text_secondary()
                };
                painter.circle_filled(pos, r, col);
                let short: String = if label.chars().count() > 14 {
                    format!("{}…", label.chars().take(13).collect::<String>())
                } else {
                    label.to_owned()
                };
                painter.text(
                    Pos2::new(pos.x, pos.y + 13.0),
                    egui::Align2::CENTER_TOP,
                    short,
                    egui::FontId::proportional(10.0),
                    if hov { text_primary() } else { text_muted() },
                );
                if clicked && hov && let Some(nid) = id {
                    jump = Some(nid);
                }
            }

            // Active center node with subtle accent ring
            painter.circle_filled(center, 12.0, accent.gamma_multiply(0.18));
            painter.circle_filled(center, 7.0, accent);
            let c_short: String = if active_title.chars().count() > 18 {
                format!("{}…", active_title.chars().take(17).collect::<String>())
            } else {
                active_title.to_owned()
            };
            painter.text(
                Pos2::new(center.x, center.y + 16.0),
                egui::Align2::CENTER_TOP,
                c_short,
                egui::FontId::new(10.5, semibold_family()),
                text_primary(),
            );
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} in · {} out", backlinks.len(), outgoing.len())).size(11.5).color(text_muted()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if nsm::button(ui, "kb_insp_open_graph", Some(IconKind::GraphNetwork), "Global Graph", ButtonVariant::Secondary, 26.0).clicked() {
                open_global = true;
            }
        });
    });

    (jump, open_global)
}
