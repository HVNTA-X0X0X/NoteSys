# NoteSys Centralized Design System

Single source of truth implemented in `crates/notesys-design-system/` (zero GUI-framework dependencies so both the current Egui shell and the Iced/WGPU shell share identical tokens).

## Modules
- `crates/notesys-design-system/src/tokens.rs`:
  - `ThemeMode`: `Light`, `DarkSoftGrey`, `DarkAmoled`, `DarkMidnight`, `HighContrast` (notebook paper colours remain independent of the UI theme).
  - `SemanticPalette`: centralized tokens for `app_bg`, `canvas_backdrop`, `surface_primary`, `surface_secondary`, `surface_elevated`, `border_subtle`, `border_strong`, `text_primary`, `text_secondary`, `text_muted`, `accent`/`accent_hover`/`accent_pressed`, `selection_fill`, `focus_ring`, `success`, `warning`, `danger`, `modal_scrim`.
  - `Oklch::to_rgba` perceptual colour conversion + WCAG 2.1 `relative_luminance`, `contrast_ratio`, `meets_wcag_aa_text`, `meets_wcag_aa_ui`, `meets_wcag_aaa_text`.
  - 4 logical-pixel spacing scale (`spacing::{XS..XXL}`), typography scale anchored at `PROSE_BASE = 16.0`, icon sizing on the 24×24 mask grid, `radii` + `concentric_radius(outer, padding)`, and `Density::{Compact, Comfortable, Touch}` hit-target floors (28 / 32 / 44 logical px).
- `crates/notesys-design-system/src/numbers.rs`:
  - Locale-aware grouped integers, decimals, percentages, binary byte sizes, fixed-width tabular clock strings, and extension-preserving `middle_truncate`.
- `crates/notesys-design-system/src/motion.rs`:
  - Analytical closed-form springs, cubic Bézier curves, 20-principle timing vocabulary, reduced/off motion modes, and `NotesyMotion`.

## Remaining Migration Work
- Migrate the remaining 177 hard-coded `Color32::from_rgb*` literals outside `src/ui/theme.rs` (audited in `docs/design/ANTI_SLOP_AUDIT.md`) onto `SemanticPalette`.
- Bind `SemanticPalette` directly into `iced::Theme` once the Iced shell crate is added and compiled against a resolved Cargo environment.
