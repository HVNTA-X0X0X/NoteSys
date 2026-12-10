//! Page setup for text documents: paper size, orientation, margins, columns, header and footer.
//!
//! Header and footer text may contain the fields `{page}`, `{pages}`, `{title}` and `{date}`.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSetup {
    /// 0 A4, 1 US Letter, 2 A5, 3 US Legal.
    pub size: u8,
    pub landscape: bool,
    /// Top, right, bottom, left in millimetres.
    pub margins_mm: [f32; 4],
    pub header: String,
    pub footer: String,
    /// 1 to 3 text columns.
    pub columns: u8,
    /// Optional diagonal page watermark (`""`, `"CONFIDENTIAL"`, `"DRAFT"`, `"SAMPLE"`, custom).
    #[serde(default)]
    pub watermark: String,
    /// Page border style: 0 None, 1 Hairline, 2 Box, 3 Double.
    #[serde(default)]
    pub page_border: u8,
    /// Show continuous line numbers in the left page gutter.
    #[serde(default)]
    pub line_numbers: bool,
    /// Enable automatic hyphenation hints on export/layout.
    #[serde(default)]
    pub hyphenation: bool,
    /// Paragraph spacing before/after in points (Word Layout > Paragraph).
    #[serde(default)]
    pub para_before_pt: f32,
    #[serde(default = "default_para_after_pt")]
    pub para_after_pt: f32,
    /// Paragraph left/right indent in millimetres.
    #[serde(default)]
    pub indent_left_mm: f32,
    #[serde(default)]
    pub indent_right_mm: f32,
    /// Suppress or use separate header/footer on Page 1 (`<w:titlePg/>`).
    #[serde(default)]
    pub different_first_page: bool,
    /// Use separate headers/footers on even vs odd pages (`<w:evenAndOddHeaders/>`).
    #[serde(default)]
    pub different_odd_even: bool,
    #[serde(default)]
    pub first_header: String,
    #[serde(default)]
    pub first_footer: String,
    #[serde(default)]
    pub even_header: String,
    #[serde(default)]
    pub even_footer: String,
    /// Enable Word widow/orphan pagination control (`<w:widowControl/>`).
    #[serde(default = "default_true")]
    pub widow_orphan: bool,
}

fn default_para_after_pt() -> f32 {
    8.0
}

fn default_true() -> bool {
    true
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            size: 0,
            landscape: false,
            margins_mm: [25.4; 4],
            header: String::new(),
            footer: String::new(),
            columns: 1,
            watermark: String::new(),
            page_border: 0,
            line_numbers: false,
            hyphenation: false,
            para_before_pt: 0.0,
            para_after_pt: 8.0,
            indent_left_mm: 0.0,
            indent_right_mm: 0.0,
            different_first_page: false,
            different_odd_even: false,
            first_header: String::new(),
            first_footer: String::new(),
            even_header: String::new(),
            even_footer: String::new(),
            widow_orphan: true,
        }
    }
}

pub const SIZE_NAMES: [&str; 4] = ["A4", "Letter", "A5", "Legal"];

impl PageSetup {
    /// Paper width and height in millimetres, orientation applied.
    pub fn paper_mm(&self) -> (f32, f32) {
        let (w, h) = match self.size {
            1 => (215.9, 279.4),
            2 => (148.0, 210.0),
            3 => (215.9, 355.6),
            _ => (210.0, 297.0),
        };
        if self.landscape { (h, w) } else { (w, h) }
    }

    /// Margins clamped so at least 40 mm of text area remains in each direction.
    pub fn safe_margins_mm(&self) -> [f32; 4] {
        let (w, h) = self.paper_mm();
        let mut m = self.margins_mm.map(|v| if v.is_finite() { v.clamp(5.0, 80.0) } else { 25.4 });
        let cap = |a: &mut f32, b: &mut f32, total: f32| {
            let room = (total - 40.0).max(10.0);
            if *a + *b > room {
                let k = room / (*a + *b);
                *a *= k;
                *b *= k;
            }
        };
        let (mut top, mut bottom) = (m[0], m[2]);
        cap(&mut top, &mut bottom, h);
        let (mut left, mut right) = (m[3], m[1]);
        cap(&mut left, &mut right, w);
        m = [top, right, bottom, left];
        m
    }

    pub fn columns(&self) -> u8 {
        self.columns.clamp(1, 3)
    }

    /// Millimetres to Word twentieths of a point.
    pub fn twips(mm: f32) -> i32 {
        (mm / 25.4 * 1440.0).round() as i32
    }

    /// Replace the header/footer fields.
    pub fn expand(template: &str, page: usize, pages: usize, title: &str, date: &str) -> String {
        template.replace("{pages}", &pages.to_string()).replace("{page}", &page.to_string()).replace("{title}", title).replace("{date}", date)
    }

    pub fn header_for_page(&self, page_num: usize) -> &str {
        if page_num == 1 && self.different_first_page {
            self.first_header.as_str()
        } else if page_num % 2 == 0 && self.different_odd_even {
            if self.even_header.trim().is_empty() { self.header.as_str() } else { self.even_header.as_str() }
        } else {
            self.header.as_str()
        }
    }

    pub fn footer_for_page(&self, page_num: usize) -> &str {
        if page_num == 1 && self.different_first_page {
            self.first_footer.as_str()
        } else if page_num % 2 == 0 && self.different_odd_even {
            if self.even_footer.trim().is_empty() { self.footer.as_str() } else { self.even_footer.as_str() }
        } else {
            self.footer.as_str()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_orientation() {
        let mut s = PageSetup::default();
        assert_eq!(s.paper_mm(), (210.0, 297.0));
        s.landscape = true;
        assert_eq!(s.paper_mm(), (297.0, 210.0));
        s.size = 1;
        assert_eq!(s.paper_mm(), (279.4, 215.9));
    }

    #[test]
    fn absurd_margins_still_leave_a_text_area() {
        let s = PageSetup { margins_mm: [500.0, 500.0, 500.0, 500.0], size: 2, ..Default::default() };
        let m = s.safe_margins_mm();
        let (w, h) = s.paper_mm();
        assert!(w - m[1] - m[3] >= 39.0 && h - m[0] - m[2] >= 39.0, "{m:?}");
        let n = PageSetup { margins_mm: [f32::NAN, 1.0, -4.0, 25.0], ..Default::default() }.safe_margins_mm();
        assert!(n.iter().all(|v| v.is_finite() && *v >= 5.0));
    }

    #[test]
    fn fields_expand() {
        assert_eq!(PageSetup::expand("{title} - page {page} of {pages} ({date})", 2, 9, "Plan", "1 Jan"), "Plan - page 2 of 9 (1 Jan)");
        assert_eq!(PageSetup::twips(25.4), 1440);
    }

    #[test]
    fn old_files_without_the_field_load_with_defaults() {
        let s: PageSetup = serde_json::from_str("{}").unwrap();
        assert_eq!(s, PageSetup::default());
        let c: PageSetup = serde_json::from_str(r#"{"columns": 9}"#).unwrap();
        assert_eq!(c.columns(), 3);
    }
}
