//! Design memory for an egui app: checks that keep the written design (DESIGN.md) and the drawn icon
//! family true to the code, so a drift fails a test instead of reaching a screenshot.

use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The rounded set has exactly the icons of the original set (same names), so switching never loses one.
#[test]
fn the_soft_icon_set_matches_the_original_set() {
    let names = |d: &str| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(root().join(d)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    assert_eq!(names("assets/icons"), names("assets/icons_soft"), "run `cargo run -- --soften-icons`");
}

/// The icon family: one 24 grid, one colour, round joins, one of the two stroke weights.
/// Filled glyphs (small icons are filled) may use a thin outline.
#[test]
fn every_icon_is_drawn_to_the_family_rules() {
    let mut problems = Vec::new();
    let mut count = 0;
    for dir in [root().join("assets/icons"), root().join("assets/icons_soft")] {
    for e in std::fs::read_dir(&dir).expect("icons folder").flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("svg") {
            continue;
        }
        count += 1;
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let svg = std::fs::read_to_string(&path).unwrap();
        let has = |s: &str| svg.contains(s);
        if !has("viewBox=\"0 0 24 24\"") {
            problems.push(format!("{name}: not on the 24 x 24 grid"));
        }
        if !has("stroke=\"#000\"") {
            problems.push(format!("{name}: strokes must be the single mask colour #000"));
        }
        for bad in ["<image", "<linearGradient", "<radialGradient", "style=", "<text", "opacity="] {
            if has(bad) {
                problems.push(format!("{name}: uses {bad}, which cannot be recoloured as a mask"));
            }
        }
        let filled = has("fill=\"#000\"");
        if !filled && !has("stroke-linecap=\"round\"") {
            problems.push(format!("{name}: stroked icons need round caps"));
        }
        if !has("stroke-linejoin=\"round\"") {
            problems.push(format!("{name}: needs round joins"));
        }
        let widths: Vec<&str> = svg.split("stroke-width=\"").skip(1).filter_map(|r| r.split('"').next()).collect();
        for w in &widths {
            let ok = matches!(*w, "1.6" | "1.7") || (filled && *w == "1.2");
            if !ok {
                problems.push(format!("{name}: stroke width {w} is not one of the family's weights (1.6 toolbar, 1.7 general)"));
            }
        }
        if widths.is_empty() {
            problems.push(format!("{name}: no stroke width"));
        }
    }
    }
    assert!(count >= 120, "only {count} icons found");
    assert!(problems.is_empty(), "icon family problems:\n{}", problems.join("\n"));
}

fn hex(c: egui::Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// The token table, measured from the live theme (light and dark) rather than typed.
fn token_table() -> String {
    use crate::ui::theme::*;
    type TokenRow = (&'static str, fn() -> egui::Color32);
    let rows: [TokenRow; 17] = [
        ("text", text_primary),
        ("text, secondary", text_secondary),
        ("text, muted", text_muted),
        ("icon", icon_fg),
        ("card", card_fill),
        ("soft fill", fill_soft),
        ("control fill", fill_control),
        ("border", border_subtle),
        ("panel", bg_panel),
        ("popover", bg_popover),
        ("sidebar", bg_library_sidebar),
        ("canvas backdrop", bg_canvas_backdrop),
        ("tab bar", tab_bar_bg),
        ("toolbar", toolbar_bg),
        ("active tab", tab_active_bg),
        ("segmented track", seg_track),
        ("segmented pill", seg_pill),
    ];
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _look = crate::appearance::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::appearance::set(crate::appearance::Appearance::default());
    set_accent_rgb([0, 122, 255]);
    set_vibrancy(1.0);
    let mut out = String::from("| token | light | dark |\n|---|---|---|\n");
    let mut cols: Vec<[String; 2]> = Vec::new();
    for dark in [false, true] {
        set_dark(dark);
        for (i, (_, f)) in rows.iter().enumerate() {
            if cols.len() <= i {
                cols.push([String::new(), String::new()]);
            }
            cols[i][dark as usize] = hex(f());
        }
    }
    for (i, (name, _)) in rows.iter().enumerate() {
        out.push_str(&format!("| {name} | `{}` | `{}` |\n", cols[i][0], cols[i][1]));
    }
    set_dark(false);
    out.push_str(&format!("\nDefault accent `{}` (with vibrancy 1.0). Grid unit {} pt; control {} pt; compact {} pt.\n", hex(accent_color()), crate::ui::grid::U, crate::ui::grid::CONTROL, crate::ui::grid::COMPACT));
    out
}

const BEGIN: &str = "<!-- tokens:begin (generated: UPDATE_DESIGN=1 cargo test design_md) -->";
const END: &str = "<!-- tokens:end -->";

/// DESIGN.md carries a table generated from the theme; it must match the code (measure, don't describe).
#[test]
fn design_md_token_table_matches_the_theme() {
    let path = root().join("DESIGN.md");
    let doc = std::fs::read_to_string(&path).expect("DESIGN.md");
    let (a, b) = (doc.find(BEGIN).expect("begin marker"), doc.find(END).expect("end marker"));
    let fresh = format!("{BEGIN}\n{}\n{END}", token_table());
    let current = &doc[a..b + END.len()];
    if current != fresh {
        if std::env::var_os("UPDATE_DESIGN").is_some() {
            std::fs::write(&path, format!("{}{}{}", &doc[..a], fresh, &doc[b + END.len()..])).unwrap();
        } else {
            panic!("DESIGN.md's token table is out of date: run `UPDATE_DESIGN=1 cargo test design_md` and commit it");
        }
    }
}

/// The UI uses opaque surfaces without desktop capture dependencies.
#[test]
fn material_modes_and_safety_checks() {
    let r = root();
    for file in ["blur.rs", "liquid_glass.rs", "glass_thumb.rs", "mica.rs"] {
        assert!(!r.join("src/ui").join(file).exists(), "legacy material module: {file}");
    }
    fn walk_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk_rs(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk_rs(&r.join("src"), &mut files);
    for f in files {
        if f.ends_with("design_check.rs") {
            continue;
        }
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(!s.contains("GraphicsCaptureSession"), "no heavy WinRT capture in {}", f.display());
        assert!(!s.contains("mod blur"), "unexpected `mod blur` in {}", f.display());
    }
}

/// Notebook AI must remain completely excised across source and documentation.
#[test]
fn notebook_ai_completely_excised() {
    let r = root();
    for removed in [
        "src/engine/ai.rs",
        "src/ui/ai_ui.rs",
        "src/cloud/ai_provider.rs",
        "docs/GET_API_KEYS.md",
    ] {
        assert!(!r.join(removed).exists(), "{removed} must remain deleted");
    }
    fn walk_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk_rs(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk_rs(&r.join("src"), &mut files);
    for f in files {
        if f.ends_with("design_check.rs") {
            continue;
        }
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(!s.contains("Notebook AI"), "stale Notebook AI reference in {}", f.display());
        assert!(!s.contains("SettingsPage::Ai"), "stale SettingsPage::Ai in {}", f.display());
        assert!(!s.contains("ai_ui"), "stale ai_ui in {}", f.display());
        assert!(!s.contains("ai_provider"), "stale ai_provider in {}", f.display());
    }
}


/// Guard against generic AI-UI regressions: no placeholder copy, no unimplemented stubs in UI,
/// and no defaulting unknown commands to `IconKind::Sparkles`.
#[test]
fn anti_slop_and_icon_semantics_guard() {
    let r = root();
    let icons_rs = std::fs::read_to_string(r.join("src/ui/icons.rs")).unwrap();
    assert!(
        !icons_rs.contains("unwrap_or(IconKind::Sparkles)"),
        "Unknown actions must not fall back to IconKind::Sparkles"
    );
    let mut stack = vec![r.join("src/ui")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("design_check.rs") {
                let s = std::fs::read_to_string(&p).unwrap();
                assert!(!s.to_ascii_lowercase().contains("lorem ipsum"), "Lorem ipsum in {}", p.display());
                assert!(!s.contains("unimplemented!("), "unimplemented!() in {}", p.display());
                assert!(!s.contains("todo!("), "todo!() in {}", p.display());
            }
        }
    }
}


/// Local Impeccable/Unslop audit: prevent new hard-coded `Color32::from_rgb*` leaks in `src/ui/`
/// outside the centralized design system, and verify every semantic palette meets WCAG AA.
#[test]
fn impeccable_design_system_contrast_and_color_budget() {
    use notesys_design_system::tokens::{SemanticPalette, ThemeMode};

    for mode in [
        ThemeMode::Light,
        ThemeMode::Graphite,
        ThemeMode::DarkAmoled,
        ThemeMode::Midnight,
        ThemeMode::HighContrast,
    ] {
        let p = SemanticPalette::for_theme(mode);
        assert!(p.text_primary.meets_wcag_aa_text(p.surface_primary));
        assert!(p.text_secondary.meets_wcag_aa_text(p.surface_primary));
        assert!(p.accent.meets_wcag_aa_ui(p.surface_primary));
    }

    // Track hard-coded RGB literals across `src/ui/` so debt only goes down from the tightened v0.6.0 ceiling (210).
    let mut stack = vec![root().join("src/ui")];
    let mut rgb_literals = 0usize;
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("design_check.rs") {
                let s = std::fs::read_to_string(&p).unwrap();
                rgb_literals += s.matches("Color32::from_rgb").count();
            }
        }
    }
    assert!(
        rgb_literals <= 210,
        "Hard-coded Color32::from_rgb* count in src/ui/ regressed to {rgb_literals} (v0.6.0 ceiling: 210)"
    );
}
