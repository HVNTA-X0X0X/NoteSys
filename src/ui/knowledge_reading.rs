use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::theme::{
    ACCENT_DANGER, accent_color, border_subtle, card_fill, design_palette, fill_soft,
    semibold_family, status_warning, text_muted, text_primary, text_secondary, token_color,
};

struct Fragment {
    text: RichText,
    target: Option<String>,
    task_idx: Option<usize>,
    is_soft_break: bool,
}

#[derive(Default)]
struct Paragraph {
    fragments: Vec<Fragment>,
    title: String,
    heading: Option<HeadingLevel>,
    bold: u32,
    italic: u32,
    strike: u32,
    quote: u32,
    code: bool,
    target: Option<String>,
}

fn callout_style(kind: &str) -> (&'static str, &'static str, Color32) {
    let pal = design_palette();
    match kind {
        "tip" | "hint" | "important" => ("✦", "Tip", token_color(pal.success)),
        "warning" | "caution" | "attention" => ("▲", "Warning", status_warning()),
        "danger" | "bug" | "error" | "fail" => ("✕", "Alert", ACCENT_DANGER),
        "question" | "faq" | "help" => ("?", "Question", accent_color()),
        "quote" | "cite" => ("“", "Quote", text_secondary()),
        "info" | "todo" => ("ℹ", "Info", accent_color()),
        _ => ("◆", "Note", accent_color()),
    }
}

impl Paragraph {
    fn text(&mut self, text: &str, inline_code: bool) {
        if self.heading.is_some() {
            self.title.push_str(text);
        }
        let mut label = RichText::new(text);
        if let Some(level) = self.heading {
            label = label
                .size(28.0 - 2.5 * (level as u8).saturating_sub(1) as f32)
                .family(semibold_family())
                .color(text_primary());
        }
        if self.bold > 0 {
            label = label.strong();
        }
        if self.italic > 0 {
            label = label.italics();
        }
        if self.strike > 0 {
            label = label.strikethrough();
        }
        if self.code || inline_code {
            label = label.monospace().background_color(fill_soft());
        }
        self.fragments.push(Fragment {
            text: label,
            target: self.target.clone(),
            task_idx: None,
            is_soft_break: false,
        });
    }

    fn soft_break(&mut self) {
        self.fragments.push(Fragment {
            text: RichText::new(" "),
            target: None,
            task_idx: None,
            is_soft_break: true,
        });
    }

    fn task_marker(&mut self, idx: usize, done: bool) {
        self.fragments.push(Fragment {
            text: RichText::new(if done { "☑ " } else { "☐ " })
                .size(14.0)
                .color(if done { accent_color() } else { text_secondary() }),
            target: None,
            task_idx: Some(idx),
            is_soft_break: false,
        });
    }

    fn render(
        &mut self,
        ui: &mut Ui,
        anchor: Option<&str>,
        selected: &mut Option<String>,
        toggled_task: &mut Option<usize>,
    ) -> bool {
        if self.fragments.is_empty() {
            return false;
        }

        // Styled fenced code block card
        if self.code {
            let mut full = String::new();
            for f in self.fragments.drain(..) {
                full.push_str(f.text.text());
            }
            Frame::new()
                .fill(fill_soft())
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 8.0).max(120.0));
                    ui.label(
                        RichText::new(full.trim_end_matches('\n'))
                            .monospace()
                            .size(12.5)
                            .color(text_primary()),
                    );
                });
            ui.add_space(8.0);
            self.title.clear();
            return false;
        }

        // Detect Obsidian Callout header across pulldown_cmark's split `[` / `!note` / `]` tokens:
        // joins line 1 up to the first SoftBreak so `> [!note] Optional Title` always parses cleanly.
        let callout_hdr = if self.quote > 0 {
            let break_pos = self.fragments.iter().position(|f| f.is_soft_break);
            let line1_end = break_pos.unwrap_or(self.fragments.len());
            let mut line1 = String::new();
            for f in &self.fragments[..line1_end] {
                line1.push_str(f.text.text());
            }
            let raw = line1.trim_start();
            if let Some(rest) = raw.strip_prefix("[!")
                && let Some(end_br) = rest.find(']')
            {
                let kind = rest[..end_br].trim().to_ascii_lowercase();
                let after = rest[end_br + 1..].trim().to_owned();
                let drain_end = break_pos.map_or(line1_end, |p| p + 1);
                Some((kind, after, drain_end))
            } else {
                None
            }
        } else {
            None
        };

        if let Some((kind, custom_title, drain_end)) = callout_hdr {
            let (glyph, default_title, col) = callout_style(&kind);
            let hdr_title = if custom_title.is_empty() {
                default_title.to_owned()
            } else {
                custom_title
            };
            let _ = self.fragments.drain(..drain_end);
            Frame::new()
                .fill(col.gamma_multiply(0.10))
                .stroke(Stroke::new(1.0_f32, col.gamma_multiply(0.32)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 8.0).max(120.0));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(glyph).size(13.5).strong().color(col));
                        ui.label(
                            RichText::new(hdr_title)
                                .size(13.5)
                                .family(semibold_family())
                                .color(col),
                        );
                    });
                    if !self.fragments.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for fragment in self.fragments.drain(..) {
                                if let Some(t_idx) = fragment.task_idx {
                                    if ui
                                        .add(egui::Button::new(fragment.text).frame(false))
                                        .on_hover_text("Toggle task")
                                        .clicked()
                                    {
                                        *toggled_task = Some(t_idx);
                                    }
                                } else if let Some(target) = fragment.target {
                                    if ui
                                        .link(fragment.text.color(accent_color()))
                                        .on_hover_text(&target)
                                        .clicked()
                                    {
                                        *selected = Some(target);
                                    }
                                } else {
                                    ui.label(fragment.text);
                                }
                            }
                        });
                    }
                });
            ui.add_space(8.0);
            self.title.clear();
            return false;
        }

        let quote = self.quote;
        let mut body = |ui: &mut Ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for fragment in self.fragments.drain(..) {
                    if let Some(t_idx) = fragment.task_idx {
                        if ui
                            .add(egui::Button::new(fragment.text).frame(false))
                            .on_hover_text("Toggle task")
                            .clicked()
                        {
                            *toggled_task = Some(t_idx);
                        }
                    } else if let Some(target) = fragment.target {
                        if ui
                            .link(fragment.text.color(accent_color()))
                            .on_hover_text(&target)
                            .clicked()
                        {
                            *selected = Some(target);
                        }
                    } else {
                        ui.label(fragment.text);
                    }
                }
            })
            .response
        };
        let response = if quote == 0 {
            body(ui)
        } else {
            let inner = Frame::new()
                .inner_margin(Margin { left: 12, right: 0, top: 0, bottom: 0 })
                .show(ui, body);
            let rect = inner.response.rect;
            ui.painter().line_segment(
                [rect.left_top(), rect.left_bottom()],
                Stroke::new(2.0_f32, accent_color()),
            );
            inner.response
        };
        if self.heading.is_none() {
            ui.add_space(4.0);
        }
        let title = self.title.trim();
        let found = self.heading.is_some()
            && anchor.is_some_and(|anchor| {
                title.to_lowercase() == anchor.to_lowercase()
                    || title.to_lowercase().replace(' ', "-") == anchor.to_lowercase()
            });
        if found {
            response.scroll_to_me(Some(egui::Align::TOP));
        }
        self.title.clear();
        found
    }
}

/// Render Markdown in Reading / Split preview mode, returning `(clicked_link, anchor_found)`.
#[allow(dead_code)]
pub fn show(ui: &mut Ui, text: &str, anchor: Option<&str>) -> (Option<String>, bool) {
    let (link, found, _toggled) = show_interactive(ui, text, anchor);
    (link, found)
}

/// Render Markdown with Obsidian callouts, code cards, tables, clickable checkboxes, and
/// `![[Note#Heading]]` transclusion badges. Returns `(clicked_link, anchor_found, toggled_task_index)`.
pub fn show_interactive(
    ui: &mut Ui,
    text: &str,
    anchor: Option<&str>,
) -> (Option<String>, bool, Option<usize>) {
    show_interactive_with_resolver(ui, text, anchor, &|_| None)
}

/// Like [`show_interactive`], with a vault resolver that embeds live previews for `![[Note]]` transclusions.
pub fn show_interactive_with_resolver(
    ui: &mut Ui,
    text: &str,
    anchor: Option<&str>,
    resolve_embed: &dyn Fn(&str) -> Option<(String, String)>,
) -> (Option<String>, bool, Option<usize>) {
    let options = Options::ENABLE_WIKILINKS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES;
    let mut paragraph = Paragraph::default();
    let mut selected = None;
    let mut found = false;
    let mut toggled_task = None;
    let mut task_counter = 0usize;
    let mut heading_counter = 0usize;
    let mut table_counter = 0usize;
    let mut collapsed_under_level: Option<u8> = None;
    let mut lists = Vec::new();

    // Table & embed state
    let mut in_embed = false;
    let mut in_table = false;
    let mut in_table_head = false;
    let mut table_rows: Vec<(bool, Vec<String>)> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_cell = String::new();

    for event in Parser::new_ext(text, options) {
        if in_embed {
            if matches!(event, Event::End(TagEnd::Image)) {
                in_embed = false;
            }
            continue;
        }
        if in_table {
            match event {
                Event::Start(Tag::TableHead) => {
                    in_table_head = true;
                    cur_row.clear();
                }
                Event::End(TagEnd::TableHead) => {
                    if !cur_row.is_empty() {
                        table_rows.push((true, std::mem::take(&mut cur_row)));
                    }
                    in_table_head = false;
                }
                Event::Start(Tag::TableRow) => cur_row.clear(),
                Event::End(TagEnd::TableRow) => {
                    if !cur_row.is_empty() {
                        table_rows.push((in_table_head, std::mem::take(&mut cur_row)));
                    }
                }
                Event::Start(Tag::TableCell) => cur_cell.clear(),
                Event::End(TagEnd::TableCell) => cur_row.push(std::mem::take(&mut cur_cell)),
                Event::Text(t) | Event::Code(t) => cur_cell.push_str(&t),
                Event::End(TagEnd::Table) => {
                    in_table = false;
                    if collapsed_under_level.is_some() {
                        table_rows.clear();
                    } else if !table_rows.is_empty() {
                        Frame::new()
                            .fill(card_fill())
                            .stroke(Stroke::new(1.0_f32, border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                let tbl_idx = table_counter;
                                table_counter += 1;
                                egui::Grid::new(ui.id().with(("kb_md_tbl", tbl_idx)))
                                    .striped(true)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
                                        for (is_hdr, cells) in &table_rows {
                                            for cell in cells {
                                                let rt = if *is_hdr {
                                                    RichText::new(cell)
                                                        .size(12.5)
                                                        .family(semibold_family())
                                                        .color(text_primary())
                                                } else {
                                                    RichText::new(cell).size(12.5).color(text_secondary())
                                                };
                                                ui.label(rt);
                                            }
                                            ui.end_row();
                                        }
                                    });
                            });
                        ui.add_space(8.0);
                        table_rows.clear();
                    }
                }
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(Tag::Table(_)) => {
                if collapsed_under_level.is_some() {
                    paragraph.fragments.clear();
                    paragraph.title.clear();
                } else {
                    found |= paragraph.render(ui, anchor, &mut selected, &mut toggled_task);
                }
                in_table = true;
                table_rows.clear();
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                // Obsidian transclusion `![[TargetNote]]` or `![[TargetNote#Heading]]`
                in_embed = true;
                if collapsed_under_level.is_some() {
                    paragraph.fragments.clear();
                    paragraph.title.clear();
                    continue;
                }
                let target = dest_url.into_string();
                found |= paragraph.render(ui, anchor, &mut selected, &mut toggled_task);
                Frame::new()
                    .fill(fill_soft())
                    .stroke(Stroke::new(1.0_f32, accent_color().gamma_multiply(0.35)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_min_width((ui.available_width() - 8.0).max(120.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("↗ Embed").size(10.5).strong().color(accent_color()));
                            if ui.link(RichText::new(&target).size(12.5).family(semibold_family())).clicked() {
                                selected = Some(target.clone());
                            }
                        });
                        if let Some((_title, excerpt)) = resolve_embed(&target)
                            && !excerpt.trim().is_empty()
                        {
                            ui.add_space(4.0);
                            ui.label(RichText::new(excerpt).size(12.0).color(text_secondary()));
                        } else {
                            ui.label(RichText::new("Embedded note preview").size(11.0).color(text_muted()));
                        }
                    });
                ui.add_space(8.0);
            }
            Event::Start(Tag::Heading { level, .. }) => {
                paragraph.heading = Some(level);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                paragraph.quote += 1;
            }
            Event::Start(Tag::Strong) => {
                paragraph.bold += 1;
            }
            Event::Start(Tag::Emphasis) => {
                paragraph.italic += 1;
            }
            Event::Start(Tag::Strikethrough) => {
                paragraph.strike += 1;
            }
            Event::Start(Tag::CodeBlock(_)) => {
                paragraph.code = true;
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                paragraph.target = Some(dest_url.into_string());
            }
            Event::Start(Tag::List(start)) => {
                lists.push(start);
            }
            Event::Start(Tag::Item) => {
                if let Some(Some(number)) = lists.last_mut() {
                    paragraph.text(&format!("{number}.  "), false);
                    *number += 1;
                } else {
                    paragraph.text("•  ", false);
                }
            }
            Event::End(TagEnd::Strong) => {
                paragraph.bold = paragraph.bold.saturating_sub(1);
            }
            Event::End(TagEnd::Emphasis) => {
                paragraph.italic = paragraph.italic.saturating_sub(1);
            }
            Event::End(TagEnd::Strikethrough) => {
                paragraph.strike = paragraph.strike.saturating_sub(1);
            }
            Event::End(TagEnd::Link) => {
                paragraph.target = None;
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                paragraph.quote = paragraph.quote.saturating_sub(1);
            }
            Event::End(TagEnd::Heading(lvl)) => {
                let h_lvl = lvl as u8;
                let h_idx = heading_counter;
                heading_counter += 1;
                if collapsed_under_level.is_some_and(|c| h_lvl <= c) {
                    collapsed_under_level = None;
                }
                if collapsed_under_level.is_none() {
                    let fold_id = ui.id().with(("kb_md_heading_fold", h_idx));
                    let mut folded = ui.data(|d| d.get_temp::<bool>(fold_id)).unwrap_or(false);
                    ui.horizontal(|ui| {
                        let chev = if folded { "▸" } else { "▾" };
                        if ui.add(egui::Button::new(RichText::new(chev).size(13.0).color(text_muted())).frame(false)).on_hover_text("Toggle section").clicked() {
                            folded = !folded;
                            ui.data_mut(|d| d.insert_temp(fold_id, folded));
                        }
                        found |= paragraph.render(ui, anchor, &mut selected, &mut toggled_task);
                    });
                    ui.add_space(8.0);
                    if folded {
                        collapsed_under_level = Some(h_lvl);
                    }
                } else {
                    paragraph.fragments.clear();
                    paragraph.title.clear();
                }
                paragraph.heading = None;
                paragraph.code = false;
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::CodeBlock) => {
                if collapsed_under_level.is_some() {
                    paragraph.fragments.clear();
                    paragraph.title.clear();
                } else {
                    found |= paragraph.render(ui, anchor, &mut selected, &mut toggled_task);
                }
                paragraph.heading = None;
                paragraph.code = false;
            }
            Event::Text(text) => paragraph.text(&text, false),
            Event::Code(text) => paragraph.text(&text, true),
            Event::SoftBreak => paragraph.soft_break(),
            Event::HardBreak => {
                if collapsed_under_level.is_some() {
                    paragraph.fragments.clear();
                } else {
                    paragraph.render(ui, None, &mut selected, &mut toggled_task);
                }
            }
            Event::Rule => {
                if collapsed_under_level.is_none() {
                    ui.separator();
                }
            }
            Event::TaskListMarker(done) => {
                if paragraph
                    .fragments
                    .last()
                    .is_some_and(|f| f.text.text() == "•  ")
                {
                    paragraph.fragments.pop();
                }
                paragraph.task_marker(task_counter, done);
                task_counter += 1;
            }
            _ => {}
        }
    }
    if collapsed_under_level.is_none() {
        paragraph.render(ui, None, &mut selected, &mut toggled_task);
    }
    (selected, found, toggled_task)
}

/// Toggle the `nth` Markdown task checkbox (`- [ ]` <-> `- [x]`) in-place.
pub fn toggle_markdown_task(text: &str, nth: usize) -> Option<String> {
    let mut count = 0usize;
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        let indent_len = line.len() - trimmed.len();
        let is_unchecked = trimmed.starts_with("- [ ] ") || trimmed.starts_with("* [ ] ");
        let is_checked = trimmed.starts_with("- [x] ")
            || trimmed.starts_with("- [X] ")
            || trimmed.starts_with("* [x] ")
            || trimmed.starts_with("* [X] ");
        if (is_unchecked || is_checked) && !changed {
            if count == nth {
                out.push_str(&line[..indent_len]);
                let bullet = &trimmed[..2];
                out.push_str(bullet);
                out.push_str(if is_unchecked { "[x] " } else { "[ ] " });
                out.push_str(&trimmed[6..]);
                changed = true;
                continue;
            }
            count += 1;
        }
        out.push_str(line);
    }
    changed.then_some(out)
}
