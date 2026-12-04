use egui::{RichText, Ui};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

struct Fragment {
    text: RichText,
    target: Option<String>,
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

impl Paragraph {
    fn text(&mut self, text: &str, inline_code: bool) {
        if self.heading.is_some() {
            self.title.push_str(text);
        }
        let mut label = RichText::new(text);
        if let Some(level) = self.heading {
            label = label.size(30.0 - 2.5 * (level as u8 - 1) as f32).strong();
        }
        if self.bold > 0 { label = label.strong(); }
        if self.italic > 0 { label = label.italics(); }
        if self.strike > 0 { label = label.strikethrough(); }
        if self.code || inline_code { label = label.monospace(); }
        self.fragments.push(Fragment { text: label, target: self.target.clone() });
    }

    fn render(&mut self, ui: &mut Ui, anchor: Option<&str>, selected: &mut Option<String>) -> bool {
        if self.fragments.is_empty() { return false; }
        let quote = self.quote;
        let mut body = |ui: &mut Ui| ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for fragment in self.fragments.drain(..) {
                if let Some(target) = fragment.target {
                    if ui.link(fragment.text.color(super::theme::accent_color())).on_hover_text(&target).clicked() {
                        *selected = Some(target);
                    }
                } else {
                    ui.label(fragment.text);
                }
            }
        }).response;
        let response = if quote == 0 { body(ui) } else {
            let inner = egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 0, top: 0, bottom: 0 })
                .show(ui, body);
            let rect = inner.response.rect;
            ui.painter().line_segment([rect.left_top(), rect.left_bottom()], egui::Stroke::new(2.0_f32, super::theme::accent_color()));
            inner.response
        };
        ui.add_space(if self.heading.is_some() { 8.0 } else { 4.0 });
        let title = self.title.trim();
        let found = self.heading.is_some() && anchor.is_some_and(|anchor| {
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

pub fn show(ui: &mut Ui, text: &str, anchor: Option<&str>) -> (Option<String>, bool) {
    let options = Options::ENABLE_WIKILINKS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut paragraph = Paragraph::default();
    let mut selected = None;
    let mut found = false;
    let mut lists = Vec::new();
    for event in Parser::new_ext(text, options) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => { paragraph.heading = Some(level); }
            Event::Start(Tag::BlockQuote(_)) => { paragraph.quote += 1; }
            Event::Start(Tag::Strong) => { paragraph.bold += 1; }
            Event::Start(Tag::Emphasis) => { paragraph.italic += 1; }
            Event::Start(Tag::Strikethrough) => { paragraph.strike += 1; }
            Event::Start(Tag::CodeBlock(_)) => { paragraph.code = true; }
            Event::Start(Tag::Link { dest_url, .. }) => { paragraph.target = Some(dest_url.into_string()); }
            Event::Start(Tag::List(start)) => { lists.push(start); }
            Event::Start(Tag::Item) => {
                if let Some(Some(number)) = lists.last_mut() {
                    paragraph.text(&format!("{number}.  "), false);
                    *number += 1;
                } else {
                    paragraph.text("•  ", false);
                }
            }
            Event::End(TagEnd::Strong) => { paragraph.bold -= 1; }
            Event::End(TagEnd::Emphasis) => { paragraph.italic -= 1; }
            Event::End(TagEnd::Strikethrough) => { paragraph.strike -= 1; }
            Event::End(TagEnd::Link) => { paragraph.target = None; }
            Event::End(TagEnd::List(_)) => { lists.pop(); }
            Event::End(TagEnd::BlockQuote(_)) => { paragraph.quote -= 1; }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_) | TagEnd::CodeBlock) => {
                found |= paragraph.render(ui, anchor, &mut selected);
                paragraph.heading = None;
                paragraph.code = false;
            }
            Event::Text(text) => paragraph.text(&text, false),
            Event::Code(text) => paragraph.text(&text, true),
            Event::SoftBreak => paragraph.text(" ", false),
            Event::HardBreak => { paragraph.render(ui, None, &mut selected); }
            Event::Rule => { ui.separator(); }
            Event::TaskListMarker(done) => paragraph.text(if done { "☑  " } else { "☐  " }, false),
            _ => {}
        }
    }
    paragraph.render(ui, None, &mut selected);
    (selected, found)
}
